#![allow(clippy::expect_used)]
#![allow(clippy::panic)]

use std::collections::HashMap;

use base64::Engine;
use common_enums::AttemptStatus;
use common_utils::crypto::{HmacSha256, SignMessage};
use domain_types::{
    connector_types::{
        ConnectorWebhookSecrets, HttpMethod, RequestDetails, WebhookResourceReference,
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
        format!("{},{}", "00".repeat(32), hex::encode(signature)).into(),
    );
    headers.insert("Omise-Signature-Timestamp".to_string(), timestamp.into());

    let request = RequestDetails {
        method: HttpMethod::Post,
        uri: None,
        headers,
        body: body.into(),
        query_params: None,
    };
    let secrets = ConnectorWebhookSecrets {
        secret: BASE64_ENGINE.encode(secret).into_bytes().into(),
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
            status: Some("closed".to_string()),
            amount: None,
            currency: None,
            authorized: None,
            paid: None,
            failure_code: None,
            failure_message: None,
            charge: Some("chrg_test".to_string()),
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
fn only_saved_card_ids_require_customer() {
    assert!(kgp_card_requires_customer("card_test_123"));
    assert!(!kgp_card_requires_customer("tokn_test_123"));
}
