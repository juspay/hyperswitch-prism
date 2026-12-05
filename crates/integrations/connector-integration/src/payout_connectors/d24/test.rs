#![allow(clippy::expect_used)]

use common_enums::{BankType, CountryAlpha2, Currency, PayoutStatus};
use common_utils::types::FloatMajorUnit;
use domain_types::payouts::payout_method_data::LocalBankTransferPayout;
use domain_types::payouts::payouts_types::PayoutCustomer;
use domain_types::router_data::ConnectorSpecificConfig;
use hyperswitch_masking::{PeekInterface, Secret};

use super::transformers::{
    account_type_code, build_cashout_account_fields, cashout_phone, json_value_to_string,
    map_cashout_status, pix_key_type, validate_cancel_status, validate_cashout_country,
    validate_cashout_requirements, validator_signature_message, CashoutValidationData,
    D24BankAccountEligibilityRequest, D24EligibilityBankAccount, D24EligibilityRequest,
    D24EligibilityResponse, D24KeyType, D24PayoutAuthType, D24PayoutErrorBody,
    D24PayoutErrorResponse, D24PayoutGetResponse, D24PayoutRequest, D24PayoutResponse,
    D24PayoutStatusRequest, D24PayoutVoidRequest, D24PayoutVoidResponse,
};

#[test]
fn cashout_country_validation_rejects_unimplemented_destinations() {
    assert!(validate_cashout_country(CountryAlpha2::BR).is_ok());
    assert!(validate_cashout_country(CountryAlpha2::CR).is_ok());
    assert!(validate_cashout_country(CountryAlpha2::US).is_err());
}

#[test]
fn cashout_phone_uses_international_format_without_duplicating_prefix() {
    let mut customer = PayoutCustomer {
        name: None,
        email: None,
        merchant_customer_id: None,
        connector_customer_id: None,
        phone_number: Some(Secret::new("12345678".to_owned())),
        phone_country_code: Some("502".to_owned()),
        date_of_birth: None,
    };
    assert_eq!(
        cashout_phone(CountryAlpha2::GT, Some(&customer))
            .as_ref()
            .map(|p| p.peek().as_str()),
        Some("+50212345678")
    );
    customer.phone_number = Some(Secret::new("+50212345678".to_owned()));
    assert_eq!(
        cashout_phone(CountryAlpha2::GT, Some(&customer))
            .as_ref()
            .map(|p| p.peek().as_str()),
        Some("+50212345678")
    );
    customer.phone_number = Some(Secret::new("12345678".to_owned()));
    customer.phone_country_code = None;
    assert_eq!(
        cashout_phone(CountryAlpha2::GT, Some(&customer))
            .as_ref()
            .map(|p| p.peek().as_str()),
        Some("12345678")
    );
    assert!(cashout_phone(CountryAlpha2::GT, None).is_none());
}

#[test]
fn parses_flat_cashout_error() {
    let response: D24PayoutErrorResponse = serde_json::from_str(
        r#"{"code":511,"message":"External ID already used","reason_code":"DUPLICATE"}"#,
    )
    .expect("flat D24 error should parse");

    let D24PayoutErrorBody {
        code,
        message,
        reason_code,
        ..
    } = response.body();
    assert_eq!(
        code.as_ref().and_then(json_value_to_string),
        Some("511".to_string())
    );
    assert_eq!(message.as_deref(), Some("External ID already used"));
    assert_eq!(
        reason_code.as_ref().and_then(json_value_to_string),
        Some("DUPLICATE".to_string())
    );
}

#[test]
fn parses_nested_status_error() {
    let response: D24PayoutErrorResponse = serde_json::from_str(
        r#"{"error":{"code":"CASHOUT_NOT_FOUND","message":"Cashout was not found","details":{"id":42}}}"#,
    )
    .expect("nested D24 error should parse");

    assert_eq!(
        response.body().code.as_ref().and_then(json_value_to_string),
        Some("CASHOUT_NOT_FOUND".to_string())
    );
    assert_eq!(
        response.body().message.as_deref(),
        Some("Cashout was not found")
    );
    assert!(response.body().details.is_some());
}

#[test]
fn cashout_credentials_use_existing_d24_auth_fields() {
    let config = ConnectorSpecificConfig::D24 {
        api_key: Secret::new("cashout-login".to_owned()),
        key1: Secret::new("cashout-pass".to_owned()),
        api_secret: Secret::new("cashout-signature".to_owned()),
        validator_login: None,
        validator_signature: None,
        base_url: None,
    };

    let auth =
        D24PayoutAuthType::try_from(&config).expect("D24 auth fields should map to cashouts");
    assert_eq!(auth.login.peek(), "cashout-login");
    assert_eq!(auth.pass.peek(), "cashout-pass");
    assert_eq!(auth.signature.peek(), "cashout-signature");
}

#[test]
fn cashout_request_masks_sensitive_values_in_debug() {
    let request = D24PayoutRequest {
        login: Secret::new("cashout-login".to_owned()),
        pass: Secret::new("cashout-pass".to_owned()),
        external_id: "payout-123".to_owned(),
        country: CountryAlpha2::MX,
        amount: FloatMajorUnit::zero(),
        currency: Currency::MXN,
        document_id: Secret::new("document-123".to_owned()),
        document_type: Some("RFC".to_owned()),
        beneficiary_name: Secret::new("Beneficiary".to_owned()),
        beneficiary_lastname: Some(Secret::new("Surname".to_owned())),
        email: None,
        phone: None,
        address: Some(Secret::new("Secret Street 123".to_owned())),
        bank_code: Some("072".to_owned()),
        bank_account: Secret::new("021790064060296642".to_owned()),
        bank_branch: None,
        account_type: Some("C".to_owned()),
        notification_url: "https://merchant.test/d24/webhook".to_owned(),
        comments: None,
        response_type: "json".to_owned(),
    };

    let debug = format!("{request:?}");
    assert!(!debug.contains("cashout-login"));
    assert!(!debug.contains("cashout-pass"));
    assert!(!debug.contains("021790064060296642"));
    assert!(!debug.contains("Secret Street 123"));
    assert_eq!(
        serde_json::to_value(request)
            .expect("cashout request should serialize")
            .get("bank_code")
            .and_then(serde_json::Value::as_str),
        Some("072")
    );
}

#[test]
fn additional_country_bank_accounts_follow_documented_formats() {
    let cases = [
        (CountryAlpha2::AR, Currency::ARS, "0123456789012345678901"),
        (CountryAlpha2::BO, Currency::BOB, "12345"),
        (CountryAlpha2::GT, Currency::GTQ, "12345"),
        (CountryAlpha2::CA, Currency::CAD, "12345"),
        (CountryAlpha2::CO, Currency::COP, "12345678"),
        (CountryAlpha2::EC, Currency::USD, "12345"),
        (CountryAlpha2::PY, Currency::PYG, "12345"),
        (CountryAlpha2::PE, Currency::PEN, "00219300153895206813"),
        (
            CountryAlpha2::CR,
            Currency::CRC,
            "cr05 0152 0200 1026 2840 66",
        ),
    ];
    let phone = Secret::new("+50212345678".to_owned());
    let email = Secret::new("person@example.com".to_owned());
    let address = Secret::new("Street 123".to_owned());
    for (country, currency, raw_account) in cases {
        let bank = LocalBankTransferPayout {
            bank_code: Some("001".to_owned()),
            bank_account_number: Some(Secret::new(raw_account.to_owned())),
            bank_branch: Some(Secret::new("12345".to_owned())),
            bank_account_type: Some(BankType::Checking),
            beneficiary_lastname: Some(Secret::new("Surname".to_owned())),
            document_type: Some("ID".to_owned()),
            ..Default::default()
        };
        let (account, branch) =
            build_cashout_account_fields(country, &bank, Some(&phone), Some(&email))
                .expect("account should map");
        assert!(
            validate_cashout_requirements(CashoutValidationData {
                country,
                currency,
                bank: &bank,
                account: &account,
                branch: branch.as_ref(),
                phone: Some(&phone),
                address: Some(&address),
            })
            .is_ok(),
            "{country}"
        );
        if country == CountryAlpha2::CR {
            assert_eq!(account.peek(), "CR05015202001026284066");
        }
        assert!(validate_cashout_requirements(CashoutValidationData {
            country,
            currency: Currency::JPY,
            bank: &bank,
            account: &account,
            branch: branch.as_ref(),
            phone: Some(&phone),
            address: Some(&address),
        })
        .is_err());
        let invalid_account = Secret::new("invalid".to_owned());
        assert!(validate_cashout_requirements(CashoutValidationData {
            country,
            currency,
            bank: &bank,
            account: &invalid_account,
            branch: branch.as_ref(),
            phone: Some(&phone),
            address: Some(&address),
        })
        .is_err());
        if country == CountryAlpha2::CO {
            assert!(validate_cashout_requirements(CashoutValidationData {
                country,
                currency,
                bank: &bank,
                account: &account,
                branch: branch.as_ref(),
                phone: None,
                address: Some(&address),
            })
            .is_ok());
            assert!(validate_cashout_requirements(CashoutValidationData {
                country,
                currency,
                bank: &bank,
                account: &account,
                branch: branch.as_ref(),
                phone: Some(&phone),
                address: None,
            })
            .is_err());
        }
        if country == CountryAlpha2::GT {
            let bad_phone = Secret::new("12345678".to_owned());
            assert!(validate_cashout_requirements(CashoutValidationData {
                country,
                currency,
                bank: &bank,
                account: &account,
                branch: branch.as_ref(),
                phone: Some(&bad_phone),
                address: Some(&address),
            })
            .is_err());
        }
    }
}

#[test]
fn additional_rails_map_empty_account_and_selected_key() {
    let phone = Secret::new("+573104028587".to_owned());
    let email = Secret::new("person@example.com".to_owned());
    for (country, code) in [
        (CountryAlpha2::CA, "10000"),
        (CountryAlpha2::CO, "10003"),
        (CountryAlpha2::CO, "20000"),
        (CountryAlpha2::CO, "20001"),
        (CountryAlpha2::CO, "20002"),
        (CountryAlpha2::PE, "901"),
        (CountryAlpha2::PE, "902"),
    ] {
        let bank = LocalBankTransferPayout {
            bank_code: Some(code.to_owned()),
            document_id: Some(Secret::new("document".to_owned())),
            ..Default::default()
        };
        let (account, branch) =
            build_cashout_account_fields(country, &bank, Some(&phone), Some(&email))
                .expect("rail should map");
        assert_eq!(account.peek(), "");
        if code == "10000" || code.starts_with("2000") {
            assert_eq!(branch.as_ref().map(|value| value.peek().as_str()), Some(""));
        }
    }
    let bank = LocalBankTransferPayout {
        bank_code: Some("20003".to_owned()),
        bank_account_number: Some(Secret::new("random-key".to_owned())),
        ..Default::default()
    };
    let (account, branch) = build_cashout_account_fields(CountryAlpha2::CO, &bank, None, None)
        .expect("Colombian random key should map");
    assert_eq!(account.peek(), "random-key");
    assert_eq!(branch.as_ref().map(|value| value.peek().as_str()), Some(""));
    let bank = LocalBankTransferPayout {
        bank_code: Some("10000".to_owned()),
        ..Default::default()
    };
    assert!(build_cashout_account_fields(CountryAlpha2::CA, &bank, None, None).is_err());
    for (country, code) in [
        (CountryAlpha2::PE, "901"),
        (CountryAlpha2::PE, "902"),
        (CountryAlpha2::CO, "20000"),
        (CountryAlpha2::CO, "20001"),
        (CountryAlpha2::CO, "20002"),
    ] {
        let bank = LocalBankTransferPayout {
            bank_code: Some(code.to_owned()),
            ..Default::default()
        };
        assert!(build_cashout_account_fields(country, &bank, None, None).is_err());
    }
}

#[test]
fn cashout_response_accepts_connector_id() {
    let response: D24PayoutResponse =
        serde_json::from_str(r#"{"cashout_id":"8405147"}"#).expect("response should parse");
    assert_eq!(response.cashout_id.as_deref(), Some("8405147"));
}

#[test]
fn maps_documented_cashout_statuses() {
    let cases = [
        ("0", PayoutStatus::Pending),
        ("1", PayoutStatus::Success),
        ("2", PayoutStatus::Cancelled),
        ("3", PayoutStatus::Failure),
        ("4", PayoutStatus::Initiated),
        ("5", PayoutStatus::Pending),
    ];

    for (status, expected) in cases {
        let response: D24PayoutGetResponse =
            serde_json::from_str(&format!(r#"{{"cashout_status":{status}}}"#))
                .expect("D24 status response should parse");
        assert_eq!(
            map_cashout_status(&response, 200).expect("status should map"),
            expected
        );
    }

    let reversed: D24PayoutGetResponse = serde_json::from_str(
        r#"{"cashout_status":3,"rejection_code":826,"rejection_reason":"Reversed"}"#,
    )
    .expect("reversed status response should parse");
    assert_eq!(
        map_cashout_status(&reversed, 200).expect("reversal should map"),
        PayoutStatus::Reversed
    );

    let string_status: D24PayoutGetResponse =
        serde_json::from_str(r#"{"cashout_status":"1"}"#).expect("status response should parse");
    assert_eq!(
        map_cashout_status(&string_status, 200).expect("string status should map"),
        PayoutStatus::Success
    );
}

#[test]
fn rejects_unknown_cashout_status() {
    let response: D24PayoutGetResponse =
        serde_json::from_str(r#"{"cashout_status":99}"#).expect("status response should parse");

    let error = map_cashout_status(&response, 200).expect_err("unknown status must fail");
    assert!(error
        .current_context()
        .additional_context()
        .is_some_and(|message| message.contains("unsupported cashout_status")));

    let missing_status: D24PayoutGetResponse =
        serde_json::from_str("{}").expect("empty status response should parse");
    let error = map_cashout_status(&missing_status, 200).expect_err("missing status must fail");
    assert!(error
        .current_context()
        .additional_context()
        .is_some_and(|message| message.contains("did not contain")));
}

#[test]
fn status_request_serializes_numeric_cashout_id_without_secrets() {
    let request = D24PayoutStatusRequest {
        login: Secret::new("cashout-login".to_owned()),
        pass: Secret::new("cashout-pass".to_owned()),
        cashout_id: Some(12345),
        external_id: Some("merchant-payout-123".to_owned()),
    };

    let debug = format!("{request:?}");
    assert!(!debug.contains("cashout-login"));
    assert!(!debug.contains("cashout-pass"));
    let body = serde_json::to_value(request).expect("status request should serialize");
    assert_eq!(
        body.get("cashout_id").and_then(serde_json::Value::as_u64),
        Some(12345)
    );
    assert_eq!(
        body.get("external_id").and_then(serde_json::Value::as_str),
        Some("merchant-payout-123")
    );
}

#[test]
fn cancellation_request_includes_both_required_identifiers() {
    let request = D24PayoutVoidRequest {
        login: Secret::new("cashout-login".to_owned()),
        pass: Secret::new("cashout-pass".to_owned()),
        cashout_id: 8405147,
        external_id: "merchant-payout-123".to_owned(),
    };

    let debug = format!("{request:?}");
    assert!(!debug.contains("cashout-login"));
    assert!(!debug.contains("cashout-pass"));
    let body = serde_json::to_value(request).expect("void request should serialize");
    assert_eq!(
        body.get("cashout_id").and_then(serde_json::Value::as_u64),
        Some(8405147)
    );
    assert_eq!(
        body.get("external_id").and_then(serde_json::Value::as_str),
        Some("merchant-payout-123")
    );
}

#[test]
fn cancellation_accepts_success_and_rejects_non_cancelled_response_status() {
    let cancelled: D24PayoutVoidResponse = serde_json::from_value(serde_json::json!({
        "cashout_status": 2,
        "cashout_status_description": "Canceled"
    }))
    .expect("documented cancellation response should parse");
    assert!(validate_cancel_status(&cancelled, 200).is_ok());

    let still_pending: D24PayoutVoidResponse = serde_json::from_value(serde_json::json!({
        "cashout_status": 0,
        "cashout_status_description": "Pending"
    }))
    .expect("status response should parse");
    let error = validate_cancel_status(&still_pending, 200)
        .expect_err("successful cancellation must not return pending");
    assert!(error
        .current_context()
        .additional_context()
        .is_some_and(|message| message.contains("instead of CANCELLED")));

    let omitted_status: D24PayoutVoidResponse =
        serde_json::from_value(serde_json::json!({})).expect("optional status should parse");
    assert!(validate_cancel_status(&omitted_status, 200).is_ok());
}

#[test]
fn validator_signature_message_uses_date_login_then_exact_payload() {
    assert_eq!(
        validator_signature_message("2026-12-03T10:20:30Z", "merchant", "{\"a\":1}"),
        "2026-12-03T10:20:30Zmerchant{\"a\":1}"
    );
}

#[test]
fn eligibility_request_uses_d24_bank_account_wire_names() {
    let request = D24EligibilityRequest::BankAccount(D24BankAccountEligibilityRequest {
        country: CountryAlpha2::BR,
        document: Secret::new("cpf".to_owned()),
        document_type: "CPF".to_owned(),
        first_name: None,
        last_name: Some(Secret::new("Silva".to_owned())),
        bank_account: D24EligibilityBankAccount {
            bank_code: Some(123),
            account: Secret::new("account".to_owned()),
            branch: None,
            account_type: Some("C".to_owned()),
        },
        amount: None,
        currency: None,
    });
    let value = serde_json::json!(request);
    assert_eq!(value.get("country"), Some(&serde_json::json!("BR")));
    assert_eq!(value.get("document_type"), Some(&serde_json::json!("CPF")));
    assert_eq!(
        value
            .get("bank_account")
            .and_then(|account| account.get("bank_code")),
        Some(&serde_json::json!(123))
    );
    assert_eq!(
        value
            .get("bank_account")
            .and_then(|account| account.get("account_type")),
        Some(&serde_json::json!("C"))
    );

    let pix =
        D24EligibilityRequest::PixKey(vec![super::transformers::D24PixKeyEligibilityRequest {
            pix: Secret::new("key@example.com".to_owned()),
        }]);
    assert_eq!(
        serde_json::json!(pix),
        serde_json::json!([{ "pix": "key@example.com" }])
    );
}

#[test]
fn validator_empty_204_body_deserializes_as_empty_response() {
    assert!(serde_json::from_str::<D24EligibilityResponse>("{}").is_ok());
}

#[test]
fn pix_and_mexican_bank_codes_are_country_specific() {
    assert_eq!(
        pix_key_type(CountryAlpha2::BR, Some("10000")),
        Some(D24KeyType::Phone)
    );
    assert_eq!(
        pix_key_type(CountryAlpha2::BR, Some("10001")),
        Some(D24KeyType::Email)
    );
    assert_eq!(
        pix_key_type(CountryAlpha2::BR, Some("10002")),
        Some(D24KeyType::Document)
    );
    assert_eq!(
        pix_key_type(CountryAlpha2::BR, Some("10003")),
        Some(D24KeyType::Random)
    );
    assert_eq!(pix_key_type(CountryAlpha2::CO, Some("10003")), None);
    assert_eq!(pix_key_type(CountryAlpha2::MX, Some("10000")), None);
    assert_eq!(pix_key_type(CountryAlpha2::BR, Some("10008")), None);
}

#[test]
fn cashout_formats_pix_keys_and_kiosko_accounts() {
    let phone = Secret::new("+5511999999999".to_owned());
    let email = Secret::new("beneficiary@example.com".to_owned());
    for code in ["10000", "10001", "10002", "10003"] {
        let bank = LocalBankTransferPayout {
            bank_code: Some(code.to_owned()),
            bank_account_number: (code == "10003").then(|| Secret::new("random-key".to_owned())),
            bank_branch: Some(Secret::new("1234".to_owned())),
            document_id: Some(Secret::new("document".to_owned())),
            ..Default::default()
        };
        let (account, branch) =
            build_cashout_account_fields(CountryAlpha2::BR, &bank, Some(&phone), Some(&email))
                .expect("documented Pix account should map");
        assert_eq!(
            account.peek(),
            if code == "10003" { "random-key" } else { "" }
        );
        assert_eq!(branch.as_ref().map(|value| value.peek().as_str()), Some(""));
    }
    let bank = LocalBankTransferPayout {
        bank_code: Some("10008".to_owned()),
        ..Default::default()
    };
    let (account, _) = build_cashout_account_fields(CountryAlpha2::MX, &bank, None, None)
        .expect("Kiosko should use an empty account");
    assert_eq!(account.peek(), "");
    let bank = LocalBankTransferPayout {
        bank_code: Some("10000".to_owned()),
        ..Default::default()
    };
    assert!(build_cashout_account_fields(CountryAlpha2::BR, &bank, None, None).is_err());
    assert!(build_cashout_account_fields(CountryAlpha2::MX, &bank, Some(&phone), None).is_err());
    let bank = LocalBankTransferPayout {
        bank_code: Some("10000".to_owned()),
        bank_account_number: Some(Secret::new("unexpected-key".to_owned())),
        ..Default::default()
    };
    assert!(build_cashout_account_fields(CountryAlpha2::BR, &bank, Some(&phone), None).is_err());
    for code in ["10001", "10002", "10003"] {
        let bank = LocalBankTransferPayout {
            bank_code: Some(code.to_owned()),
            ..Default::default()
        };
        assert!(build_cashout_account_fields(CountryAlpha2::BR, &bank, None, None).is_err());
    }
}

#[test]
fn account_types_follow_country_specific_meaning() {
    assert_eq!(
        account_type_code(CountryAlpha2::CL, Some(BankType::Salary))
            .expect("Chile salary is supported")
            .as_deref(),
        Some("V")
    );
    assert!(account_type_code(CountryAlpha2::BR, Some(BankType::Salary)).is_err());
    assert!(account_type_code(CountryAlpha2::BR, Some(BankType::Payment)).is_err());
    assert_eq!(
        account_type_code(CountryAlpha2::BR, Some(BankType::Savings))
            .expect("savings is supported")
            .as_deref(),
        Some("S")
    );
}

#[test]
fn cancellation_rejects_malformed_status() {
    let response: D24PayoutVoidResponse =
        serde_json::from_value(serde_json::json!({"cashout_status": "cancelled"}))
            .expect("response should parse");
    assert!(validate_cancel_status(&response, 200).is_err());
}

#[test]
fn pix_validator_response_preserves_validity_and_invalid_keys() {
    let response = serde_json::from_str::<D24EligibilityResponse>(
        r#"[{"pix":"key@example.com","valid":false}]"#,
    )
    .expect("Pix response should parse");
    assert!(matches!(
        response,
        D24EligibilityResponse::PixKey(results)
            if results.first().is_some_and(|result| result.valid == Some(false))
    ));
}
