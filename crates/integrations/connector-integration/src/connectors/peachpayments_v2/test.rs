//! PeachpaymentsV2 unit tests use synthetic identifiers and credentials only.
//! The fixed HMAC-SHA512 expectations were independently generated with Python
//! `hashlib`; no credential files or network calls are used.
#![allow(clippy::expect_used, clippy::panic)]

use std::collections::HashMap;

use common_enums::{AttemptStatus, RefundStatus};
use domain_types::{
    connector_types::{
        EventType, HttpMethod, RequestDetails, ResponseId, WebhookResourceReference,
    },
    errors::{IntegrationError, WebhookError},
    payment_method_data::DefaultPCIHolder,
    router_data::ConnectorSpecificConfig,
};
use hyperswitch_masking::Secret;
use interfaces::{
    connector_types::VerifyRedirectResponse,
    verification::ConnectorSourceVerificationSecrets,
    webhooks::IncomingWebhook,
};
use serde_json::{json, Value};

use super::{
    transformers::{
        map_webhook_event_type, non_card_profile_id, PeachpaymentsV2AuthType,
        PeachpaymentsV2IntentStatus, PeachpaymentsV2RefundStatus,
        PeachpaymentsV2WebhookEventType,
    },
    BrowserReturnMode, PeachpaymentsV2,
};

const HASH_KEY: &str = "test-peach-hash-key";
const FORM_CONTENT_TYPE: &str = "application/x-www-form-urlencoded";
const GET_FIELDS: &str = "status=succeeded&payment_id=pay_test_001&payment_intent_client_secret=secret_test_001&manual_retry_allowed=false&amount=60.00";
const POST_FIELDS: &str = "status=succeeded&payment_id=pay_test_001&payment_intent_client_secret=secret_test_001&manual_retry_allowed=false";
const GET_SIGNATURE: &str = "5acb39e0a17c72cc043f8a45ff5bdf5d756cbb33d21e7f083a8d082fa2544a2a7010be27c095246414ef09d1f62d5e38b1ad7145742a71e3b05de8b12acaa9b7";
const POST_SIGNATURE: &str = "b92262f1c3e6e080a8281b35f83e7039b0d2986fd015ab0716a8577458b7578bc8dfcbf4cf3df4e51dba5b730567297c78fc0da17e46a9e58495258621a5e4d8";
const WEBHOOK_SIGNATURE: &str = "70c46df0cae7bf3f70fc55c4687729fba028797aa4587728b40ac0745dd17bae01e3da5b2e35e67e77a68bcc6cd93fa65869182767ef362fbd8030d396cd9caa";

fn auth_for_test(primary: &str, fallback: Option<&str>) -> PeachpaymentsV2AuthType {
    PeachpaymentsV2AuthType {
        threeds_profile_id: Secret::new(primary.to_string()),
        no_threeds_profile_id: fallback.map(|value| Secret::new(value.to_string())),
        publishable_key: Secret::new("unused".to_string()),
        merchant_id: Secret::new("unused".to_string()),
        payment_response_hash_key: Secret::new("unused".to_string()),
        api_key: Secret::new("unused".to_string()),
    }
}

fn connector_config() -> ConnectorSpecificConfig {
    ConnectorSpecificConfig::PeachpaymentsV2 {
        threeds_profile_id: Secret::new("unused-profile".to_string()),
        no_threeds_profile_id: None,
        publishable_key: Secret::new("unused-publishable-key".to_string()),
        merchant_id: Secret::new("test-merchant".to_string()),
        payment_response_hash_key: Secret::new(HASH_KEY.to_string()),
        api_key: Secret::new("unused-api-key".to_string()),
        base_url: None,
    }
}

fn with_signature(fields: &str, signature: &str) -> String {
    format!("{fields}&signature_algorithm=HMAC-SHA512&signature={signature}")
}

fn without_field(fields: &str, field: &str) -> String {
    fields
        .split('&')
        .filter(|pair| pair.split('=').next() != Some(field))
        .collect::<Vec<_>>()
        .join("&")
}

fn get_request(query: Option<String>) -> RequestDetails {
    RequestDetails {
        method: HttpMethod::Get,
        uri: None,
        headers: HashMap::new(),
        body: Vec::new(),
        query_params: query,
    }
}

fn post_request(body: &str) -> RequestDetails {
    RequestDetails {
        method: HttpMethod::Post,
        uri: None,
        headers: HashMap::from([(
            "Content-Type".to_string(),
            FORM_CONTENT_TYPE.to_string(),
        )]),
        body: body.as_bytes().to_vec(),
        query_params: None,
    }
}

fn parse_get_error(encoded: &str) -> error_stack::Report<IntegrationError> {
    super::parse_browser_return(
        &get_request(Some(encoded.to_string())),
        BrowserReturnMode::GetQuery,
    )
    .err()
    .expect("invalid GET fixture must fail to parse")
}

fn parse_post_error(request: &RequestDetails) -> error_stack::Report<IntegrationError> {
    super::parse_browser_return(request, BrowserReturnMode::FormPost)
        .err()
        .expect("invalid form POST fixture must fail to parse")
}

fn assert_invalid_data(
    error: &error_stack::Report<IntegrationError>,
    expected_field: &str,
    expected_detail: Option<&str>,
) {
    match error.current_context() {
        IntegrationError::InvalidDataFormat {
            field_name,
            context,
        } => {
            assert_eq!(*field_name, expected_field);
            if let Some(expected_detail) = expected_detail {
                assert_eq!(
                    context.additional_context.as_deref(),
                    Some(expected_detail)
                );
            }
        }
        other => panic!("expected InvalidDataFormat for {expected_field}, got {other:?}"),
    }
}

fn webhook_envelope(event_type: &str, content_type: &str, object: Value) -> Value {
    json!({
        "merchant_id": "merchant_test_001",
        "event_id": "event_test_001",
        "event_type": event_type,
        "content": {
            "type": content_type,
            "object": object,
        }
    })
}

fn payment_webhook(event_type: &str, status: &str) -> Value {
    webhook_envelope(
        event_type,
        "payment_details",
        json!({
            "payment_id": "pay_test_001",
            "merchant_order_reference_id": "merchant_order_001",
            "merchant_id": "merchant_test_001",
            "status": status,
            "amount": 6000,
            "net_amount": 6000,
            "amount_capturable": 0,
            "amount_received": null,
            "processor_merchant_id": "processor_test_001",
            "currency": "ZAR",
            "payment_method": "card",
            "attempt_count": 1
        }),
    )
}

fn refund_webhook(event_type: &str, status: &str) -> Value {
    webhook_envelope(
        event_type,
        "refund_details",
        json!({
            "refund_id": "refund_test_001",
            "payment_id": "pay_test_001",
            "amount": 6000,
            "currency": "ZAR",
            "status": status,
            "connector": "test_connector"
        }),
    )
}

fn webhook_request(body: Value) -> RequestDetails {
    RequestDetails {
        method: HttpMethod::Post,
        uri: None,
        headers: HashMap::new(),
        body: serde_json::to_vec(&body).expect("webhook fixture must serialize"),
        query_params: None,
    }
}

#[test]
fn non_card_profile_prefers_the_three_ds_profile() {
    let auth = auth_for_test("primary-profile", Some("fallback-profile"));
    assert_eq!(
        non_card_profile_id(&auth).expect("the primary profile must be usable"),
        "primary-profile"
    );
}

#[test]
fn non_card_profile_falls_back_only_when_the_primary_is_blank() {
    let auth = auth_for_test("  ", Some("fallback-profile"));
    assert_eq!(
        non_card_profile_id(&auth).expect("the fallback profile must be usable"),
        "fallback-profile"
    );
}

#[test]
fn non_card_profile_requires_one_nonblank_profile() {
    assert!(non_card_profile_id(&auth_for_test("", None)).is_err());
    assert!(non_card_profile_id(&auth_for_test(" ", Some(" "))).is_err());
}

#[test]
fn browser_return_form_decoder_decodes_once_and_preserves_pairs() {
    assert_eq!(
        super::decode_form_component(b"a+b%2Bc").expect("valid escapes must decode"),
        "a b+c"
    );
    assert_eq!(
        super::decode_form_component(b"encoded%2520").expect("decoding occurs once"),
        "encoded%20"
    );

    let pairs = super::parse_form_pairs(
        b"payment_id=pay%2F1&status=succeeded=retry&note=x+y&note=encoded%2520",
    )
    .expect("valid form fields must parse");
    assert_eq!(
        pairs,
        vec![
            ("payment_id".to_string(), "pay/1".to_string()),
            ("status".to_string(), "succeeded=retry".to_string()),
            ("note".to_string(), "x y".to_string()),
            ("note".to_string(), "encoded%20".to_string()),
        ]
    );
}

#[test]
fn browser_return_form_decoder_rejects_bad_escapes_and_malformed_fields() {
    for (component, expected_detail) in [
        (
            b"%".as_slice(),
            "Peach browser return contains an invalid percent escape",
        ),
        (
            b"%0".as_slice(),
            "Peach browser return contains an invalid percent escape",
        ),
        (
            b"%GG".as_slice(),
            "Peach browser return contains an invalid percent escape",
        ),
        (
            b"%FF".as_slice(),
            "Peach browser return fields must decode to valid UTF-8",
        ),
    ] {
        let error = super::decode_form_component(component)
            .err()
            .expect("invalid component must return an error");
        assert_invalid_data(
            &error,
            "request_details.query_params/body",
            Some(expected_detail),
        );
    }

    for encoded in [b"".as_slice(), b"a=1&&b=2", b"status"] {
        let error = super::parse_form_pairs(encoded)
            .err()
            .expect("malformed form input must return an error");
        assert_invalid_data(&error, "request_details.query_params/body", None);
    }
}

#[test]
fn browser_return_canonical_message_sorts_decoded_pairs_deterministically() {
    let encoded = concat!(
        "status=requires_customer_action&metadata=z&payment%5Fid=pay%2Ftest+001",
        "&signature_algorithm=HMAC-SHA512&payment_intent_client_secret=secret%2520value",
        "&amount=60.00&manual_retry_allowed=true&metadata=a&signature=ignored"
    );
    let parsed = super::parse_browser_return(
        &get_request(Some(encoded.to_string())),
        BrowserReturnMode::GetQuery,
    )
    .expect("canonicalisation fixture must parse");

    assert_eq!(
        parsed.canonical_message,
        "amount=60.00&manual_retry_allowed=true&metadata=a&metadata=z&payment_id=pay/test 001&payment_intent_client_secret=secret%20value&status=requires_customer_action"
    );
    assert_eq!(parsed.details.payment_id, "pay/test 001");
    assert_eq!(parsed.details.status, "requires_customer_action");
    assert_eq!(
        parsed.details.payment_intent_client_secret.as_deref(),
        Some("secret%20value")
    );
    assert_eq!(parsed.details.amount.as_deref(), Some("60.00"));
    assert_eq!(
        parsed.details.manual_retry_allowed.as_deref(),
        Some("true")
    );
}

#[test]
fn signed_get_browser_return_verifies_and_detects_tampering() {
    let query = with_signature(GET_FIELDS, GET_SIGNATURE);
    let mut request = get_request(None);
    request.uri = Some(format!("https://example.test/return?{query}"));
    let connector_config = connector_config();
    let verified = super::verify_browser_return(
        &request,
        BrowserReturnMode::GetQuery,
        &connector_config,
    )
    .expect("valid signed GET return must verify");

    assert_eq!(verified.mode, BrowserReturnMode::GetQuery);
    assert_eq!(verified.payment_id, "pay_test_001");
    assert_eq!(verified.status, "succeeded");
    assert_eq!(
        verified.payment_intent_client_secret.as_deref(),
        Some("secret_test_001")
    );
    assert_eq!(verified.amount.as_deref(), Some("60.00"));
    assert_eq!(verified.manual_retry_allowed.as_deref(), Some("false"));

    let connector = PeachpaymentsV2::<DefaultPCIHolder>::new();
    let secrets = || {
        Some(ConnectorSourceVerificationSecrets::AuthHeaders(
            connector_config(),
        ))
    };
    assert!(
        connector
            .verify_redirect_response_source(&request, secrets())
            .expect("valid GET signature must produce a verification result")
    );

    let tampered = get_request(Some(query.replacen("amount=60.00", "amount=60.01", 1)));
    let error = super::verify_browser_return(
        &tampered,
        BrowserReturnMode::GetQuery,
        &connector_config,
    )
    .err()
    .expect("tampered GET return must fail verification");
    assert!(matches!(
        error.current_context(),
        IntegrationError::SourceVerificationFailed { .. }
    ));
    assert!(
        !connector
            .verify_redirect_response_source(&tampered, secrets())
            .expect("GET signature mismatch must be reported as false")
    );
}

#[test]
fn signed_form_post_browser_return_verifies_without_amount_and_detects_tampering() {
    let body = with_signature(POST_FIELDS, POST_SIGNATURE);
    let request = post_request(&body);
    let verified = super::verify_browser_return(
        &request,
        BrowserReturnMode::FormPost,
        &connector_config(),
    )
    .expect("valid signed form POST return must verify");

    assert_eq!(verified.mode, BrowserReturnMode::FormPost);
    assert_eq!(verified.payment_id, "pay_test_001");
    assert_eq!(verified.status, "succeeded");
    assert_eq!(
        verified.payment_intent_client_secret.as_deref(),
        Some("secret_test_001")
    );
    assert!(verified.amount.is_none());
    assert_eq!(verified.manual_retry_allowed.as_deref(), Some("false"));

    let connector = PeachpaymentsV2::<DefaultPCIHolder>::new();
    let secrets = || {
        Some(ConnectorSourceVerificationSecrets::AuthHeaders(
            connector_config(),
        ))
    };
    assert!(
        connector
            .verify_redirect_response_source(&request, secrets())
            .expect("valid POST signature must produce a verification result")
    );

    let tampered = post_request(&body.replace("status=succeeded", "status=failed"));
    let error = super::verify_browser_return(
        &tampered,
        BrowserReturnMode::FormPost,
        &connector_config(),
    )
    .err()
    .expect("tampered form POST return must fail verification");
    assert!(matches!(
        error.current_context(),
        IntegrationError::SourceVerificationFailed { .. }
    ));
    assert!(
        !connector
            .verify_redirect_response_source(&tampered, secrets())
            .expect("POST signature mismatch must be reported as false")
    );
}

#[test]
fn browser_return_duplicate_known_fields_are_rejected() {
    let complete = with_signature(GET_FIELDS, "ignored");
    for field in [
        "signature",
        "signature_algorithm",
        "amount",
        "payment_id",
        "status",
        "payment_intent_client_secret",
        "manual_retry_allowed",
    ] {
        let error = parse_get_error(&format!("{complete}&{field}=duplicate"));
        assert_invalid_data(&error, field, None);
    }

    let post = format!("{}&amount=60.00&amount=60.01", with_signature(POST_FIELDS, "ignored"));
    let error = parse_post_error(&post_request(&post));
    assert_invalid_data(&error, "amount", None);
}

#[test]
fn browser_return_missing_fields_are_controlled_parse_errors() {
    let get_complete = with_signature(GET_FIELDS, "ignored");
    for field in [
        "signature",
        "signature_algorithm",
        "amount",
        "payment_id",
        "status",
    ] {
        let error = parse_get_error(&without_field(&get_complete, field));
        assert_invalid_data(&error, field, None);
    }

    let post_complete = with_signature(POST_FIELDS, "ignored");
    for field in ["signature", "signature_algorithm", "payment_id", "status"] {
        let error = parse_post_error(&post_request(&without_field(&post_complete, field)));
        assert_invalid_data(&error, field, None);
    }

    let post_without_optionals = with_signature("payment_id=pay_test_001&status=succeeded", "ignored");
    let parsed = super::parse_browser_return(
        &post_request(&post_without_optionals),
        BrowserReturnMode::FormPost,
    )
    .expect("POST does not require amount or other optional fields");
    assert!(parsed.details.amount.is_none());
    assert!(parsed.details.payment_intent_client_secret.is_none());
    assert!(parsed.details.manual_retry_allowed.is_none());
}

#[test]
fn form_post_browser_return_requires_one_form_content_type() {
    let body = with_signature(POST_FIELDS, "ignored");

    let mut missing = post_request(&body);
    missing.headers.clear();
    assert_invalid_data(
        &parse_post_error(&missing),
        "request_details.headers.content-type",
        None,
    );

    let mut wrong = post_request(&body);
    wrong
        .headers
        .insert("Content-Type".to_string(), "application/json".to_string());
    assert_invalid_data(
        &parse_post_error(&wrong),
        "request_details.headers.content-type",
        None,
    );

    let mut duplicate = post_request(&body);
    duplicate.headers.insert(
        "content-type".to_string(),
        FORM_CONTENT_TYPE.to_string(),
    );
    assert_invalid_data(
        &parse_post_error(&duplicate),
        "request_details.headers.content-type",
        None,
    );

    let mut accepted = post_request(&body);
    accepted.headers.clear();
    accepted.headers.insert(
        "cOnTeNt-TyPe".to_string(),
        " Application/X-Www-Form-Urlencoded ; charset=UTF-8".to_string(),
    );
    super::parse_browser_return(&accepted, BrowserReturnMode::FormPost)
        .expect("one case-insensitive form content type with parameters must be accepted");
}

#[test]
fn incoming_webhook_hmac_uses_exact_raw_body_and_rejects_tampering() {
    let connector = PeachpaymentsV2::<DefaultPCIHolder>::new();
    let mut request = RequestDetails {
        method: HttpMethod::Post,
        uri: None,
        headers: HashMap::from([(
            "X-WeBhOoK-SiGnAtUrE-512".to_string(),
            WEBHOOK_SIGNATURE.to_string(),
        )]),
        body: b"{\"probe\":\"exact bytes\"}\n".to_vec(),
        query_params: None,
    };
    assert!(
        connector
            .verify_webhook_source(request.clone(), None, Some(connector_config()))
            .expect("valid raw-body HMAC must produce a verification result")
    );

    request.body.pop();
    assert!(
        !connector
            .verify_webhook_source(request.clone(), None, Some(connector_config()))
            .expect("tampered raw-body HMAC must be reported as false")
    );

    request.headers.insert(
        "X-WeBhOoK-SiGnAtUrE-512".to_string(),
        "not-hex".to_string(),
    );
    let error = connector
        .verify_webhook_source(request.clone(), None, Some(connector_config()))
        .expect_err("invalid hex must be rejected");
    assert!(matches!(
        error.current_context(),
        WebhookError::WebhookSignatureNotFound
    ));

    request.headers.clear();
    let error = connector
        .verify_webhook_source(request, None, Some(connector_config()))
        .expect_err("missing signature header must be rejected");
    assert!(matches!(
        error.current_context(),
        WebhookError::WebhookSignatureNotFound
    ));
}

#[test]
fn webhook_event_wire_values_route_to_current_event_types() {
    use PeachpaymentsV2WebhookEventType as WebhookEvent;

    for (wire, event, expected) in [
        (
            "payment_succeeded",
            WebhookEvent::PaymentSucceeded,
            EventType::PaymentIntentSuccess,
        ),
        (
            "payment_failed",
            WebhookEvent::PaymentFailed,
            EventType::PaymentIntentFailure,
        ),
        (
            "payment_processing",
            WebhookEvent::PaymentProcessing,
            EventType::PaymentIntentProcessing,
        ),
        (
            "payment_cancelled",
            WebhookEvent::PaymentCancelled,
            EventType::PaymentIntentCancelled,
        ),
        (
            "payment_cancelled_post_capture",
            WebhookEvent::PaymentCancelledPostCapture,
            EventType::PaymentIntentCancelled,
        ),
        (
            "payment_authorized",
            WebhookEvent::PaymentAuthorized,
            EventType::PaymentIntentAuthorizationSuccess,
        ),
        (
            "payment_partially_authorized",
            WebhookEvent::PaymentPartiallyAuthorized,
            EventType::PaymentIntentPartiallyFunded,
        ),
        (
            "payment_captured",
            WebhookEvent::PaymentCaptured,
            EventType::PaymentIntentCaptureSuccess,
        ),
        (
            "payment_expired",
            WebhookEvent::PaymentExpired,
            EventType::PaymentIntentExpired,
        ),
        (
            "action_required",
            WebhookEvent::ActionRequired,
            EventType::PaymentActionRequired,
        ),
        (
            "refund_succeeded",
            WebhookEvent::RefundSucceeded,
            EventType::RefundSuccess,
        ),
        (
            "refund_failed",
            WebhookEvent::RefundFailed,
            EventType::RefundFailure,
        ),
        (
            "refund_review",
            WebhookEvent::RefundReview,
            EventType::RefundReview,
        ),
    ] {
        let decoded: WebhookEvent =
            serde_json::from_value(json!(wire)).expect("known event must deserialize");
        assert_eq!(decoded, event);
        assert_eq!(super::transformers::map_webhook_event_type(&decoded), expected);
        assert_eq!(
            serde_json::to_value(event).expect("known event must serialize"),
            json!(wire)
        );
    }

    let unknown: WebhookEvent =
        serde_json::from_value(json!("future_event")).expect("unknown event must deserialize");
    assert_eq!(unknown, WebhookEvent::Unknown);
    assert_eq!(
        map_webhook_event_type(&unknown),
        EventType::IncomingWebhookEventUnspecified
    );
}

#[test]
fn webhook_references_route_payment_and_refund_ids_and_reject_mismatches() {
    let connector = PeachpaymentsV2::<DefaultPCIHolder>::new();
    let payment = webhook_request(payment_webhook("payment_succeeded", "succeeded"));
    match connector
        .get_webhook_event_reference(payment)
        .expect("payment reference must parse")
        .expect("payment reference must exist")
    {
        WebhookResourceReference::Payment(reference) => {
            assert_eq!(
                reference.connector_transaction_id.as_deref(),
                Some("pay_test_001")
            );
            assert_eq!(
                reference.merchant_transaction_id.as_deref(),
                Some("merchant_order_001")
            );
            assert!(reference.connector_preprocessing_id.is_none());
        }
        other => panic!("expected payment reference, got {other:?}"),
    }

    let refund = webhook_request(refund_webhook("refund_succeeded", "succeeded"));
    match connector
        .get_webhook_event_reference(refund)
        .expect("refund reference must parse")
        .expect("refund reference must exist")
    {
        WebhookResourceReference::Refund(reference) => {
            assert_eq!(
                reference.connector_refund_id.as_deref(),
                Some("refund_test_001")
            );
            assert_eq!(
                reference.connector_transaction_id.as_deref(),
                Some("pay_test_001")
            );
            assert!(reference.merchant_refund_id.is_none());
            assert!(reference.merchant_transaction_id.is_none());
        }
        other => panic!("expected refund reference, got {other:?}"),
    }

    let unknown = webhook_request(webhook_envelope(
        "payment_succeeded",
        "future_details",
        json!({"ignored": true}),
    ));
    assert_eq!(
        connector
            .get_event_type(unknown.clone())
            .expect("unknown content must classify"),
        EventType::IncomingWebhookEventUnspecified
    );
    assert!(
        connector
            .get_webhook_event_reference(unknown)
            .expect("unknown content reference must not error")
            .is_none()
    );

    let mismatch = webhook_request(webhook_envelope(
        "payment_succeeded",
        "refund_details",
        json!({"refund_id": "refund_test_001", "payment_id": "pay_test_001"}),
    ));
    let error = connector
        .get_webhook_event_reference(mismatch.clone())
        .err()
        .expect("mismatched reference must be rejected");
    assert!(matches!(
        error.current_context(),
        WebhookError::WebhookReferenceIdNotFound
    ));
    let error = connector
        .process_payment_webhook(mismatch, None, None, None)
        .err()
        .expect("mismatched payment object must be rejected");
    assert!(matches!(
        error.current_context(),
        WebhookError::WebhookResourceObjectNotFound
    ));
}

#[test]
fn payment_webhook_success_and_failure_come_from_nested_status() {
    let connector = PeachpaymentsV2::<DefaultPCIHolder>::new();
    for (event, status, expected) in [
        ("payment_succeeded", "succeeded", AttemptStatus::Charged),
        ("payment_failed", "failed", AttemptStatus::Failure),
        ("payment_succeeded", "failed", AttemptStatus::Failure),
    ] {
        let request = webhook_request(payment_webhook(event, status));
        let raw_body = String::from_utf8(request.body.clone()).expect("fixture is UTF-8");
        let response = connector
            .process_payment_webhook(request, None, None, None)
            .expect("complete payment webhook must process");

        assert_eq!(response.status, expected);
        assert!(matches!(
            response.resource_id.as_ref(),
            Some(ResponseId::ConnectorTransactionId(id)) if id.as_str() == "pay_test_001"
        ));
        assert_eq!(
            response.connector_request_reference_id.as_deref(),
            Some("merchant_order_001")
        );
        assert_eq!(
            response
                .raw_connector_status
                .as_ref()
                .and_then(|raw| raw.code.as_deref()),
            Some(status)
        );
        assert_eq!(response.raw_connector_response.as_deref(), Some(raw_body.as_str()));
        assert_eq!(response.status_code, 200);
    }
}

#[test]
fn refund_webhook_success_and_failure_come_from_nested_status() {
    let connector = PeachpaymentsV2::<DefaultPCIHolder>::new();
    for (event, status, expected) in [
        ("refund_succeeded", "succeeded", RefundStatus::Success),
        ("refund_failed", "failed", RefundStatus::Failure),
        ("refund_review", "review", RefundStatus::ManualReview),
        ("refund_succeeded", "failed", RefundStatus::Failure),
    ] {
        let request = webhook_request(refund_webhook(event, status));
        let raw_body = String::from_utf8(request.body.clone()).expect("fixture is UTF-8");
        let response = connector
            .process_refund_webhook(request, None, None)
            .expect("complete refund webhook must process");

        assert_eq!(response.status, expected);
        assert_eq!(
            response.connector_refund_id.as_deref(),
            Some("refund_test_001")
        );
        assert_eq!(
            response
                .raw_connector_status
                .as_ref()
                .and_then(|raw| raw.code.as_deref()),
            Some(status)
        );
        assert_eq!(response.raw_connector_response.as_deref(), Some(raw_body.as_str()));
        assert_eq!(response.status_code, 200);
    }
}

#[test]
fn payment_intent_status_wire_values_map_exhaustively() {
    use PeachpaymentsV2IntentStatus as IntentStatus;

    for (wire, status, expected) in [
        ("succeeded", IntentStatus::Succeeded, AttemptStatus::Charged),
        ("failed", IntentStatus::Failed, AttemptStatus::Failure),
        ("cancelled", IntentStatus::Cancelled, AttemptStatus::Voided),
        (
            "cancelled_post_capture",
            IntentStatus::CancelledPostCapture,
            AttemptStatus::VoidedPostCapture,
        ),
        ("processing", IntentStatus::Processing, AttemptStatus::Pending),
        (
            "requires_customer_action",
            IntentStatus::RequiresCustomerAction,
            AttemptStatus::AuthenticationPending,
        ),
        (
            "requires_merchant_action",
            IntentStatus::RequiresMerchantAction,
            AttemptStatus::Pending,
        ),
        (
            "requires_payment_method",
            IntentStatus::RequiresPaymentMethod,
            AttemptStatus::PaymentMethodAwaited,
        ),
        (
            "requires_confirmation",
            IntentStatus::RequiresConfirmation,
            AttemptStatus::ConfirmationAwaited,
        ),
        (
            "requires_capture",
            IntentStatus::RequiresCapture,
            AttemptStatus::Authorized,
        ),
        (
            "partially_captured",
            IntentStatus::PartiallyCaptured,
            AttemptStatus::PartialCharged,
        ),
        (
            "partially_captured_and_capturable",
            IntentStatus::PartiallyCapturedAndCapturable,
            AttemptStatus::PartialChargedAndChargeable,
        ),
        (
            "partially_authorized_and_requires_capture",
            IntentStatus::PartiallyAuthorizedAndRequiresCapture,
            AttemptStatus::PartiallyAuthorized,
        ),
        (
            "partially_captured_and_processing",
            IntentStatus::PartiallyCapturedAndProcessing,
            AttemptStatus::CaptureInitiated,
        ),
        ("conflicted", IntentStatus::Conflicted, AttemptStatus::Unresolved),
        ("expired", IntentStatus::Expired, AttemptStatus::Expired),
    ] {
        let decoded: IntentStatus =
            serde_json::from_value(json!(wire)).expect("known intent status must deserialize");
        assert_eq!(decoded, status);
        assert_eq!(AttemptStatus::from(decoded), expected);
        assert_eq!(
            serde_json::to_value(status).expect("known intent status must serialize"),
            json!(wire)
        );
    }

    let unknown: IntentStatus = serde_json::from_value(json!("future_intent_status"))
        .expect("future intent status must deserialize");
    assert_eq!(unknown, IntentStatus::Unknown);
    assert_eq!(AttemptStatus::from(unknown), AttemptStatus::Pending);
}

#[test]
fn refund_status_wire_values_map_exhaustively() {
    use PeachpaymentsV2RefundStatus as RefundWireStatus;

    for (wire, status, expected) in [
        ("succeeded", RefundWireStatus::Succeeded, RefundStatus::Success),
        ("failed", RefundWireStatus::Failed, RefundStatus::Failure),
        ("pending", RefundWireStatus::Pending, RefundStatus::Pending),
        ("review", RefundWireStatus::Review, RefundStatus::ManualReview),
    ] {
        let decoded: RefundWireStatus =
            serde_json::from_value(json!(wire)).expect("known refund status must deserialize");
        assert_eq!(decoded, status);
        assert_eq!(RefundStatus::from(decoded), expected);
        assert_eq!(
            serde_json::to_value(status).expect("known refund status must serialize"),
            json!(wire)
        );
    }

    let unknown: RefundWireStatus = serde_json::from_value(json!("future_refund_status"))
        .expect("future refund status must deserialize");
    assert_eq!(unknown, RefundWireStatus::Unknown);
    assert_eq!(RefundStatus::from(unknown), RefundStatus::Pending);
}

#[test]
fn signed_json_get_query_browser_return_verifies_and_detects_tampering() {
    let json_query = json!({
        "signature_algorithm": "HMAC-SHA512",
        "status": "succeeded",
        "payment_intent_client_secret": "secret_test_001",
        "signature": GET_SIGNATURE,
        "manual_retry_allowed": false,
        "amount": "60.00",
        "payment_id": "pay_test_001",
        "optional_null_field": null
    })
    .to_string();
    let request = get_request(Some(json_query));

    let connector = PeachpaymentsV2::<DefaultPCIHolder>::new();
    let secrets = Some(ConnectorSourceVerificationSecrets::AuthHeaders(
        connector_config(),
    ));
    assert!(
        connector
            .verify_redirect_response_source(&request, secrets.clone())
            .expect("valid signed JSON GET return must verify")
    );

    let redirect_details = connector
        .process_redirect_response(&request, None)
        .expect("valid JSON GET return must extract payment_id");
    assert_eq!(
        redirect_details.resource_id,
        Some(ResponseId::ConnectorTransactionId("pay_test_001".to_string()))
    );
    assert_eq!(redirect_details.status, Some(AttemptStatus::Charged));
    assert!(redirect_details.response_money.is_none());

    let minor_json_query = json!({
        "signature_algorithm": "HMAC-SHA512",
        "status": "succeeded",
        "payment_intent_client_secret": "secret_test_001",
        "signature": GET_SIGNATURE,
        "manual_retry_allowed": false,
        "amount": "5000",
        "payment_id": "pay_test_001"
    })
    .to_string();
    let minor_request = get_request(Some(minor_json_query));
    let feature_data = Secret::new(
        json!({
            "currency": "ZAR",
            "merchant_transaction_id": "azharamin-JUSP1798542432-1"
        })
        .to_string(),
    );
    let minor_details = connector
        .process_redirect_response(&minor_request, Some(&feature_data))
        .expect("valid JSON GET return with currency must populate response_money");
    assert_eq!(minor_details.status, Some(AttemptStatus::Charged));
    assert_eq!(
        minor_details.connector_response_reference_id.as_deref(),
        Some("azharamin-JUSP1798542432-1")
    );
    assert_eq!(
        minor_details
            .response_money
            .as_ref()
            .map(|money| (money.amount().get_amount_as_i64(), money.currency())),
        Some((5000, common_enums::Currency::ZAR))
    );

    let tampered_query = json!({
        "signature_algorithm": "HMAC-SHA512",
        "status": "succeeded",
        "payment_intent_client_secret": "secret_test_001",
        "signature": GET_SIGNATURE,
        "manual_retry_allowed": false,
        "amount": "60.01",
        "payment_id": "pay_test_001"
    })
    .to_string();
    let tampered = get_request(Some(tampered_query));
    assert!(
        !connector
            .verify_redirect_response_source(&tampered, secrets)
            .expect("tampered JSON GET return must report false")
    );
}

#[test]
fn json_get_query_browser_return_rejects_malformed_or_non_primitive_json() {
    for invalid_json in [
        r#"{"payment_id":"pay_test_001""#,
        r#"["payment_id"]"#,
        r#"{"payment_id":{"nested":"value"}}"#,
        r#"{}"#,
    ] {
        let error = parse_get_error(invalid_json);
        assert_invalid_data(&error, "request_details.query_params", None);
    }
}
