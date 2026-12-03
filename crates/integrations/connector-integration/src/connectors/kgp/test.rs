#![allow(clippy::expect_used)]
#![allow(clippy::panic)]

use std::collections::HashMap;

use base64::Engine;
use common_enums::{AttemptStatus, RefundStatus};
use common_utils::crypto::{HmacSha256, SignMessage};
use domain_types::{
    connector_types::{
        ConnectorWebhookSecrets, HttpMethod, RequestDetails, ResponseId, WebhookResourceReference,
    },
    payment_method_data::DefaultPCIHolder,
};
use interfaces::webhooks::IncomingWebhook;

use super::{
    transformers::{
        kgp_card_requires_customer, kgp_webhook_reference, map_charge_status, parse_kgp_signatures,
        KgpChargeStatus, KgpWebhookData, KgpWebhookEvent,
    },
    Kgp, BASE64_ENGINE,
};

#[test]
fn charge_status_distinguishes_authorized_from_captured() {
    assert_eq!(
        map_charge_status(KgpChargeStatus::Successful, true, false, false),
        AttemptStatus::Authorized
    );
    assert_eq!(
        map_charge_status(KgpChargeStatus::Successful, true, true, false),
        AttemptStatus::Charged
    );
    assert_eq!(
        map_charge_status(KgpChargeStatus::Pending, false, false, true),
        AttemptStatus::AuthenticationPending
    );
}

#[test]
fn signature_parser_accepts_secret_rotation_values() {
    let first = "00".repeat(32);
    let second = "ff".repeat(32);
    let parsed = parse_kgp_signatures(&format!("{first}, {second}"))
        .expect("valid comma-separated signatures");

    assert_eq!(parsed, vec![vec![0; 32], vec![0xff; 32]]);
    assert!(parse_kgp_signatures("not-hex").is_none());
}

#[test]
fn webhook_verification_decodes_secret_and_checks_each_signature() {
    let body = br#"{"key":"charge.create"}"#.to_vec();
    let timestamp = common_utils::date_time::now_unix_timestamp().to_string();
    let secret = b"test-webhook-secret";
    let message = format!("{}.{}", timestamp, String::from_utf8_lossy(&body));
    let signature = HmacSha256
        .sign_message(secret, message.as_bytes())
        .expect("HMAC signing succeeds");
    let mut headers = HashMap::new();
    headers.insert(
        "Omise-Signature".to_string(),
        format!("{},{}", "00".repeat(32), hex::encode(signature)),
    );
    headers.insert("Omise-Signature-Timestamp".to_string(), timestamp);

    let request = RequestDetails {
        method: HttpMethod::Post,
        uri: None,
        headers,
        body,
        query_params: None,
    };
    let secrets = ConnectorWebhookSecrets {
        secret: BASE64_ENGINE.encode(secret).into_bytes(),
        additional_secret: None,
    };

    assert!(Kgp::<DefaultPCIHolder>::new()
        .verify_webhook_source(request, Some(secrets), None)
        .expect("valid webhook verifies"));
}

#[test]
fn webhook_reference_uses_refund_and_charge_ids() {
    let event = KgpWebhookEvent {
        object: Some("event".to_string()),
        key: Some("refund.close".to_string()),
        id: Some("evnt_test".to_string()),
        created: None,
        data: Some(KgpWebhookData {
            id: Some("rfnd_test".to_string()),
            object: Some("refund".to_string()),
            status: Some(super::transformers::KgpWebhookStatus::Known(
                super::transformers::KgpWebhookKnownStatus::Closed,
            )),
            amount: None,
            currency: None,
            authorized: None,
            paid: None,
            failure_code: None,
            failure_message: None,
            charge: Some("chrg_test".to_string()),
            metadata: None,
        }),
    };

    match kgp_webhook_reference(&event) {
        Some(WebhookResourceReference::Refund(reference)) => {
            assert_eq!(reference.connector_refund_id.as_deref(), Some("rfnd_test"));
            assert_eq!(
                reference.connector_transaction_id.as_deref(),
                Some("chrg_test")
            );
        }
        reference => panic!("expected refund reference, got {reference:?}"),
    }
}

#[test]
fn payment_webhook_returns_charge_details() {
    let body = br#"{
        "key":"charge.create",
        "data":{
            "id":"chrg_test_123",
            "status":"successful",
            "amount":100,
            "currency":"USD",
            "authorized":true,
            "paid":true,
            "metadata":{"txn_id":"merchant_txn_123"}
        }
    }"#
    .to_vec();
    let request = RequestDetails {
        method: HttpMethod::Post,
        uri: None,
        headers: HashMap::new(),
        body,
        query_params: None,
    };

    let response = Kgp::<DefaultPCIHolder>::new()
        .process_payment_webhook(request, None, None, None)
        .expect("payment webhook is processed");

    assert_eq!(response.status, AttemptStatus::Charged);
    match response.resource_id {
        Some(ResponseId::ConnectorTransactionId(id)) => assert_eq!(id, "chrg_test_123"),
        resource_id => panic!("expected connector transaction ID, got {resource_id:?}"),
    }
    assert_eq!(
        response.connector_request_reference_id.as_deref(),
        Some("merchant_txn_123")
    );
    assert!(response.amount.is_some());
    assert!(response.captured_money.is_some());
}

#[test]
fn refund_webhook_returns_refund_details() {
    let body = br#"{
        "key":"refund.close",
        "data":{
            "id":"rfnd_test_123",
            "status":"closed",
            "charge":"chrg_test_123",
            "metadata":{"refund_id":"merchant_refund_123"}
        }
    }"#
    .to_vec();
    let request = RequestDetails {
        method: HttpMethod::Post,
        uri: None,
        headers: HashMap::new(),
        body,
        query_params: None,
    };

    let response = Kgp::<DefaultPCIHolder>::new()
        .process_refund_webhook(request, None, None)
        .expect("refund webhook is processed");

    assert_eq!(response.status, RefundStatus::Success);
    assert_eq!(
        response.connector_refund_id.as_deref(),
        Some("rfnd_test_123")
    );
    assert_eq!(
        response.connector_response_reference_id.as_deref(),
        Some("chrg_test_123")
    );
    assert_eq!(
        response.merchant_transaction_id.as_deref(),
        Some("merchant_refund_123")
    );
}

#[test]
fn unknown_webhook_status_remains_pending() {
    let body = br#"{
        "key":"charge.create",
        "data":{"id":"chrg_test_123","status":"new_omise_status"}
    }"#
    .to_vec();
    let request = RequestDetails {
        method: HttpMethod::Post,
        uri: None,
        headers: HashMap::new(),
        body,
        query_params: None,
    };

    let response = Kgp::<DefaultPCIHolder>::new()
        .process_payment_webhook(request, None, None, None)
        .expect("unknown status is accepted");

    assert_eq!(response.status, AttemptStatus::Pending);
}

#[test]
fn only_saved_card_ids_require_customer() {
    assert!(kgp_card_requires_customer("card_test_123"));
    assert!(!kgp_card_requires_customer("tokn_test_123"));
}
