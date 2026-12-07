use super::*;

#[test]
#[allow(clippy::expect_used)]
fn exact_decimal_conversion_and_signature_bytes() {
    let converter = StringMajorUnitWithTwoDecimalsForConnector;
    for (currency, minor, wire) in [
        (enums::Currency::MYR, 5240, "52.40"),
        (enums::Currency::MYR, -1, "-0.01"),
        (enums::Currency::MYR, 0, "0.00"),
        (enums::Currency::JPY, 1234, "1234.00"),
        (enums::Currency::KWD, 12340, "12.34"),
        (enums::Currency::MYR, i64::MAX, "92233720368547758.07"),
        (enums::Currency::MYR, i64::MIN, "-92233720368547758.08"),
    ] {
        let money = Money {
            amount: MinorUnit::new(minor),
            currency,
        };
        let amount = converter.convert(&money).expect("exact amount conversion");
        assert_eq!(
            serde_json::to_value(&amount).expect("amount serialization"),
            wire
        );
        let mut signed = Vec::new();
        crate::crypto::update_signature(&[&amount], |bytes| signed.extend_from_slice(bytes));
        assert_eq!(signed, wire.as_bytes());
        assert_eq!(
            converter
                .convert_back(amount, currency)
                .expect("amount round trip"),
            money
        );
    }
    assert!(converter
        .convert(&Money {
            amount: MinorUnit::new(12341),
            currency: enums::Currency::KWD
        })
        .is_err());
}

#[test]
fn parser_rejects_malformed_and_overflowing_amounts() {
    for amount in [
        "",
        "1",
        "1.0",
        "1.000",
        "+1.00",
        ".00",
        "1.a0",
        "1.00.00",
        "170141183460469231731687303715884105728.00",
    ] {
        assert!(
            amount.parse::<StringMajorUnitWithTwoDecimals>().is_err(),
            "{amount}"
        );
    }
}

#[test]
#[allow(clippy::expect_used)]
fn amount_conversion_in_connector_decimals() {
    /// Keeps every default
    struct DefaultDecimals;
    impl ConnectorCurrencyDecimals for DefaultDecimals {}

    /// Writes UGX with two decimals and accepts only whole units of UGX and ISK
    struct OverriddenDecimals;
    impl ConnectorCurrencyDecimals for OverriddenDecimals {
        fn number_of_digits_after_decimal_point(
            &self,
            currency: enums::Currency,
        ) -> Result<u8, enums::CurrencyError> {
            match currency {
                enums::Currency::UGX => Ok(2),
                _ => currency.number_of_digits_after_decimal_point(),
            }
        }
        fn is_whole_units_only(&self, currency: enums::Currency) -> bool {
            matches!(currency, enums::Currency::UGX | enums::Currency::ISK)
        }
    }

    let money = |amount: i64, currency: enums::Currency| {
        Money::from_minor_unit(MinorUnit::new(amount), currency)
    };
    let overridden = MinorUnitInConnectorDecimals::new(OverriddenDecimals);

    // UGX is rescaled from zero to two decimals and back
    let ugx = overridden
        .convert(&money(5, enums::Currency::UGX))
        .expect("UGX conversion");
    assert_eq!(ugx, MinorUnit::new(500));
    assert_eq!(
        overridden
            .convert_back(ugx, enums::Currency::UGX)
            .expect("UGX conversion back"),
        money(5, enums::Currency::UGX)
    );
    assert!(overridden
        .convert_back(MinorUnit::new(550), enums::Currency::UGX)
        .is_err());

    // ISK keeps its digits but rejects fractional amounts
    assert_eq!(
        overridden
            .convert(&money(1000, enums::Currency::ISK))
            .expect("whole ISK conversion"),
        MinorUnit::new(1000)
    );
    assert!(overridden
        .convert(&money(1045, enums::Currency::ISK))
        .is_err());

    // Currencies that are not overridden are unchanged
    assert_eq!(
        overridden
            .convert(&money(1045, enums::Currency::USD))
            .expect("USD conversion"),
        MinorUnit::new(1045)
    );

    // The defaults leave every amount unchanged
    let default = MinorUnitInConnectorDecimals::new(DefaultDecimals);
    for (amount, currency) in [
        (1045, enums::Currency::USD),
        (5, enums::Currency::JPY),
        (5, enums::Currency::UGX),
        (1045, enums::Currency::ISK),
    ] {
        let converted = default
            .convert(&money(amount, currency))
            .expect("default conversion");
        assert_eq!(converted, MinorUnit::new(amount));
        assert_eq!(
            default
                .convert_back(converted, currency)
                .expect("default conversion back"),
            money(amount, currency)
        );
    }
}
