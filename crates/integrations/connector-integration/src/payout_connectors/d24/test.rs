#![allow(clippy::expect_used)]

use common_enums::{CountryAlpha2, Currency, PayoutStatus};
use common_utils::types::FloatMajorUnit;
use domain_types::router_data::ConnectorSpecificConfig;
use hyperswitch_masking::Secret;

use super::transformers::{
    json_value_to_string, map_cashout_status, D24PayoutAuthType, D24PayoutErrorBody,
    D24PayoutErrorResponse, D24PayoutGetResponse, D24PayoutRequest, D24PayoutResponse,
    D24PayoutStatusRequest,
};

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
fn cashout_credentials_are_required_separately() {
    let config = ConnectorSpecificConfig::D24 {
        api_key: Secret::new("deposit-key".to_owned()),
        key1: Secret::new("read-only-key".to_owned()),
        api_secret: Secret::new("deposit-signature".to_owned()),
        cashout_login: None,
        cashout_pass: None,
        cashout_signature: None,
        base_url: None,
    };

    assert!(D24PayoutAuthType::try_from(&config).is_err());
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
    assert_eq!(
        serde_json::to_value(request)
            .expect("cashout request should serialize")
            .get("bank_code")
            .and_then(serde_json::Value::as_str),
        Some("072")
    );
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
