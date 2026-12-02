#![allow(clippy::expect_used, clippy::panic)]

use common_enums::MitCategory;
use hyperswitch_masking::{ExposeInterface, Secret};

use super::transformers::*;

#[test]
fn eci_maps_to_converge_values_after_stripping_leading_zeros() {
    for (eci, expected) in [
        (Some("05"), 5),
        (Some("5"), 5),
        (Some("02"), 5),
        (Some("06"), 6),
        (Some("01"), 6),
        (Some(" 06 "), 6),
        (Some("07"), 7),
        (Some("03"), 7),
        (Some("00"), 7),
        (Some("0"), 7),
        (Some(""), 7),
        (None, 7),
    ] {
        assert_eq!(
            get_converge_eci(eci).expect("supported ECI"),
            expected,
            "eci {eci:?}"
        );
    }
}

#[test]
fn unknown_eci_is_refused() {
    for eci in ["04", "08", "9", "AB"] {
        assert!(get_converge_eci(Some(eci)).is_err(), "eci {eci}");
    }
}

#[test]
fn mit_category_maps_to_cof_indicator() {
    for (category, expected) in [
        (None, "M01"),
        (Some(MitCategory::Unscheduled), "M01"),
        (Some(MitCategory::Recurring), "M02"),
        (Some(MitCategory::Subscription), "M03"),
        (Some(MitCategory::Installment), "M04"),
        (Some(MitCategory::Resubmission), "M08"),
    ] {
        let indicator = CofIndicator::from(category.clone());
        assert_eq!(
            serde_json::to_value(indicator).expect("serialize indicator"),
            serde_json::json!(expected),
            "{category:?}"
        );
    }
    assert_eq!(
        serde_json::to_value(CofIndicator::ConsumerAdHoc).expect("serialize indicator"),
        serde_json::json!("C01")
    );
}

#[test]
fn fit_to_length_keeps_the_tail() {
    assert_eq!(fit_to_length("short", 25), "short");
    assert_eq!(fit_to_length("exactly5", 8), "exactly5");
    // Over the limit: the leading characters go, the unique tail stays.
    assert_eq!(
        fit_to_length("pay_abcdefghij_1234567890", 17),
        "efghij_1234567890"
    );
    assert_eq!(fit_to_length("ééééé", 3), "ééé");
    assert_eq!(fit_to_length("", 3), "");
}

fn approved(token_response: Option<&str>, token: Option<&str>) -> PaymentResponse {
    PaymentResponse {
        ssl_result: SslResult::Approved,
        ssl_txn_id: "txn-1".to_string(),
        ssl_result_message: "APPROVAL".to_string(),
        ssl_token: token.map(|t| Secret::new(t.to_string())),
        ssl_approval_code: Some("CVI877".to_string()),
        ssl_transaction_type: None,
        ssl_cvv2_response: None,
        ssl_avs_response: None,
        ssl_token_response: token_response.map(str::to_string),
        ssl_ps2000_data: Some("A7540760482850875100A".to_string()),
        ssl_oar_data: Some("010012345600000000001".to_string()),
    }
}

#[test]
fn saved_card_token_requires_a_stored_token() {
    assert_eq!(
        get_saved_card_token(&approved(Some("SUCCESS"), Some("4421912014039990"))).as_deref(),
        Some("4421912014039990")
    );
    // SetupMandate and Authorize report no mandate in these cases.
    assert_eq!(
        get_saved_card_token(&approved(Some("FAILURE"), Some("4421912014039990"))),
        None
    );
    assert_eq!(get_saved_card_token(&approved(Some("SUCCESS"), None)), None);
    assert_eq!(get_saved_card_token(&approved(None, None)), None);
}

#[test]
fn saved_card_mandate_keeps_cit_data_for_mit() {
    let mandate = get_saved_card_mandate(&approved(Some("SUCCESS"), Some("4421912014039990")))
        .expect("mandate");
    let metadata: ElavonMandateMetadata =
        serde_json::from_value(mandate.mandate_metadata.expect("metadata").expose())
            .expect("metadata shape");
    assert_eq!(
        metadata.ssl_ps2000_data.as_deref(),
        Some("A7540760482850875100A")
    );
    assert_eq!(
        metadata.ssl_oar_data.as_deref(),
        Some("010012345600000000001")
    );
    assert_eq!(metadata.ssl_approval_code.as_deref(), Some("CVI877"));
}

#[test]
fn google_pay_payload_carries_token_and_billing_address() {
    use domain_types::{
        payment_address::AddressDetails,
        payment_method_data::{
            GooglePayPaymentMethodInfo, GooglePayWalletData, GpayEncryptedTokenizationData,
            GpayTokenizationData, WalletData,
        },
    };

    let wallet = WalletData::GooglePay(Box::new(GooglePayWalletData {
        pm_type: "CARD".to_string(),
        description: "Visa 1111".to_string(),
        info: GooglePayPaymentMethodInfo {
            card_network: "VISA".to_string(),
            card_details: "1111".to_string(),
            assurance_details: None,
        },
        tokenization_data: GpayTokenizationData::Encrypted(GpayEncryptedTokenizationData {
            token_type: "PAYMENT_GATEWAY".to_string(),
            token: r#"{"signature":"sig","protocolVersion":"ECv2"}"#.to_string(),
        }),
    }));
    let billing = AddressDetails {
        line1: Some(Secret::new("1 Test St".to_string())),
        zip: Some(Secret::new("12345".to_string())),
        country: Some(common_enums::CountryAlpha2::US),
        ..Default::default()
    };

    let payload = get_google_pay_payload(&wallet, Some(&billing)).expect("encrypted Google Pay");
    let json: serde_json::Value = serde_json::from_str(&payload.expose()).expect("payload is JSON");
    let field = |path: &str| {
        json.pointer(path)
            .and_then(|v| v.as_str())
            .map(str::to_string)
    };
    assert_eq!(
        field("/paymentMethodData/tokenizationData/token").as_deref(),
        Some(r#"{"signature":"sig","protocolVersion":"ECv2"}"#)
    );
    let address = "/paymentMethodData/info/billingAddress";
    assert_eq!(
        field(&format!("{address}/countryCode")).as_deref(),
        Some("US")
    );
    assert_eq!(
        field(&format!("{address}/address1")).as_deref(),
        Some("1 Test St")
    );
    assert_eq!(
        field(&format!("{address}/postalCode")).as_deref(),
        Some("12345")
    );
    // Absent address parts are left out rather than sent empty.
    assert!(json.pointer(&format!("{address}/locality")).is_none());
    assert!(json.pointer(&format!("{address}/sortingCode")).is_none());
}

#[test]
fn cvv_indicator_serializes_as_converge_code() {
    assert_eq!(
        serde_json::to_string(&CvvIndicator::Present).expect("serializes"),
        "1"
    );
    assert_eq!(
        serde_json::to_string(&CvvIndicator::Bypassed).expect("serializes"),
        "0"
    );
}
