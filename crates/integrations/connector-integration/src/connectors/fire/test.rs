//! Unit tests for the FIRE connector: PSync attempt selection and integrity
//! checks, RSync refund matching, webhook event classification, and both
//! webhook JWT verification paths (in-process HS256 and JWKS-based RS256).
//!
//! All credentials, secrets and RSA keys here are synthetic; the RSA keys are
//! generated per test run.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::{collections::HashMap, marker::PhantomData, sync::LazyLock};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use common_enums::{AttemptStatus, Currency, RefundStatus};
use common_utils::{pii::SecretSerdeValue, types::MinorUnit, types::Money};
use domain_types::{
    connector_flow::{PSync, RSync, VerifyWebhookSource},
    connector_types::{
        ConnectorWebhookSecrets, EventType, HttpMethod, PaymentFlowData, PaymentsResponseData,
        PaymentsSyncData, RawConnectorStatus, RefundFlowData, RefundSyncData, RefundsResponseData,
        RequestDetails, ResponseId, SettlementStatus, VerifyWebhookSourceFlowData,
        WebhookResourceReference,
    },
    errors::{ConnectorError, IntegrationError, WebhookError},
    payment_method_data::DefaultPCIHolder,
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_request_types::VerifyWebhookSourceRequestData,
    router_response_types::{VerifyWebhookSourceResponseData, VerifyWebhookStatus},
};
use hyperswitch_masking::Secret;
use interfaces::{connector_types::ValidationTrait, webhooks::IncomingWebhook};
use jsonwebtoken::{encode, Algorithm, EncodingKey, Header};
use serde_json::{json, Value};

use super::{
    transformers::{
        fire_webhook_uses_hs256, get_fire_webhook_event_type, verify_fire_hs256_webhook, FireJwks,
        FirePaymentAttemptsResponse, FireRefundSyncResponse, FireWebhookClaims,
    },
    Fire,
};
use crate::types::ResponseRouterData;

const ORDER_ID: &str = "order-1";
const PAYMENT_REQUEST_CODE: &str = "AbCd1234";
const PAYMENT_UUID: &str = "3f2d0a20-e84b-41c1-9d3d-a1b2c3d4e5f6";
const WEBHOOK_SECRET: &[u8] = b"preprod-webhook-secret";

// =============================================================================
// FIXTURES
// =============================================================================

fn connector() -> &'static Fire<DefaultPCIHolder> {
    Fire::<DefaultPCIHolder>::new()
}

fn config() -> ConnectorSpecificConfig {
    ConnectorSpecificConfig::Fire {
        client_id: Secret::new("client-id".to_owned()),
        client_key: Secret::new("client-key".to_owned()),
        refresh_token: Secret::new("refresh-token".to_owned()),
        ican_to: Secret::new("12345".to_owned()),
        base_url: None,
    }
}

/// `Money::from_minor_unit` is disallowed in connector code; deserialize instead.
fn money(amount: i64, currency: Currency) -> Money {
    serde_json::from_value(json!({ "amount": amount, "currency": currency })).expect("money")
}

fn feature_data() -> Option<SecretSerdeValue> {
    Some(SecretSerdeValue::new(
        json!({ "payment_request_code": PAYMENT_REQUEST_CODE }),
    ))
}

fn raw_code(status: &Option<RawConnectorStatus>) -> Option<&str> {
    status.as_ref().and_then(|status| status.code.as_deref())
}

fn payment_flow() -> PaymentFlowData {
    PaymentFlowData {
        merchant_id: Default::default(),
        customer_id: Default::default(),
        connector_customer: Default::default(),
        payment_id: Default::default(),
        attempt_id: Default::default(),
        status: AttemptStatus::Pending,
        payment_method: Default::default(),
        payment_method_type: Default::default(),
        description: Default::default(),
        return_url: Default::default(),
        address: Default::default(),
        auth_type: Default::default(),
        connector_feature_data: Default::default(),
        captured_money: Default::default(),
        capturable_money: Default::default(),
        money: Default::default(),
        access_token: Default::default(),
        session_token: Default::default(),
        reference_id: Default::default(),
        connector_order_id: Default::default(),
        preprocessing_id: Default::default(),
        connector_api_version: Default::default(),
        connector_request_reference_id: ORDER_ID.to_owned(),
        test_mode: Default::default(),
        connector_http_status_code: Default::default(),
        connector_response_headers: Default::default(),
        external_latency: Default::default(),
        connectors: Default::default(),
        raw_connector_response: Default::default(),
        typed_connector_response: Default::default(),
        raw_connector_request: Default::default(),
        typed_connector_request: Default::default(),
        vault_headers: Default::default(),
        connector_response: Default::default(),
        recurring_mandate_payment_data: Default::default(),
        order_details: Default::default(),
        authorized_money: Default::default(),
        l2_l3_data: Default::default(),
        merchant_request_id: Default::default(),
        sender_payment_instrument_id: Default::default(),
        connector_returned_payment_method_details: Default::default(),
        settlement_status: Default::default(),
        raw_connector_status: Default::default(),
    }
}

fn refund_flow(refund_id: Option<&str>) -> RefundFlowData {
    RefundFlowData {
        merchant_id: Default::default(),
        status: RefundStatus::Pending,
        refund_id: refund_id.map(str::to_owned),
        connectors: Default::default(),
        connector_request_reference_id: Default::default(),
        raw_connector_response: None,
        typed_connector_response: None,
        connector_response_headers: None,
        raw_connector_request: None,
        typed_connector_request: None,
        access_token: None,
        connector_feature_data: None,
        test_mode: None,
        payment_method: None,
        merchant_request_id: None,
        raw_connector_status: None,
    }
}

// =============================================================================
// PSYNC: ATTEMPT SELECTION, STATUS MAPPING, INTEGRITY
// =============================================================================

type PSyncRouterData = RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>;

/// A payment attempt matching the original payment (GBP 10.00, ORDER_ID).
fn attempt(status: &str, payment_uuid: &str, last_updated: Option<&str>) -> Value {
    json!({
        "transactionType": "PAYMENT",
        "status": status,
        "paymentRequestCode": PAYMENT_REQUEST_CODE,
        "paymentUuid": payment_uuid,
        "currency": { "code": "GBP" },
        "amountBeforeCharges": 1000,
        "orderDetails": { "orderId": ORDER_ID },
        "dateCreated": null,
        "lastUpdated": last_updated,
    })
}

fn with(mut value: Value, key: &str, field: Value) -> Value {
    value[key] = field;
    value
}

/// Deserializes a test fixture, panicking on a malformed one. Kept out of the
/// `Result`-returning helpers so their `Err` only ever carries connector errors.
fn fixture<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("valid test fixture")
}

fn run_psync(entries: Value) -> Result<PSyncRouterData, error_stack::Report<ConnectorError>> {
    let response: FirePaymentAttemptsResponse =
        fixture(json!({ "pisPaymentRequestPayments": entries }));
    let router_data = PSyncRouterData {
        flow: PhantomData,
        resource_common_data: payment_flow(),
        connector_config: config(),
        request: PaymentsSyncData {
            money: money(1000, Currency::GBP),
            connector_feature_data: feature_data(),
            ..Default::default()
        },
        response: Err(ErrorResponse::default()),
    };
    PSyncRouterData::try_from(ResponseRouterData {
        response,
        router_data,
        http_code: 200,
    })
}

fn selected_uuid(router_data: &PSyncRouterData) -> String {
    match &router_data.response {
        Ok(PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(id),
            ..
        }) => id.clone(),
        Err(error) => error
            .connector_transaction_id
            .clone()
            .expect("failed attempt carries its paymentUuid"),
        other => panic!("unexpected PSync response: {other:?}"),
    }
}

fn integrity_field(error: &error_stack::Report<ConnectorError>) -> (&str, Option<&str>) {
    match error.current_context() {
        ConnectorError::IntegrityCheckFailed {
            field_names,
            connector_transaction_id,
            ..
        } => (field_names.as_str(), connector_transaction_id.as_deref()),
        other => panic!("expected IntegrityCheckFailed, got {other:?}"),
    }
}

#[test]
fn psync_with_no_attempts_stays_pending_as_not_attempted() {
    let router_data = run_psync(json!([])).expect("empty list is not an error");

    assert_eq!(
        router_data.resource_common_data.status,
        AttemptStatus::Pending
    );
    assert_eq!(
        raw_code(&router_data.resource_common_data.raw_connector_status),
        Some("PAYMENT_NOT_ATTEMPTED")
    );
    assert_eq!(
        router_data.resource_common_data.settlement_status,
        Some(SettlementStatus::Unspecified)
    );
    match &router_data.response {
        Ok(PaymentsResponseData::TransactionResponse {
            connector_metadata, ..
        }) => assert_eq!(
            connector_metadata,
            &Some(json!({ "payment_request_code": PAYMENT_REQUEST_CODE }))
        ),
        other => panic!("unexpected PSync response: {other:?}"),
    }
}

#[test]
fn psync_ignores_refund_entries_when_selecting_the_attempt() {
    // Refund entries share the list; on their own they mean "no attempt yet".
    let refund = with(
        attempt("RECEIVED", "refund-uuid", Some("2026-01-01T12:00:00Z")),
        "transactionType",
        json!("REFUND"),
    );
    let only_refunds = run_psync(json!([refund.clone()])).expect("psync");
    assert_eq!(
        only_refunds.resource_common_data.status,
        AttemptStatus::Pending
    );
    assert_eq!(
        raw_code(&only_refunds.resource_common_data.raw_connector_status),
        Some("PAYMENT_NOT_ATTEMPTED")
    );

    // A newer refund entry never shadows the payment attempt.
    let refund_request = with(refund, "transactionType", json!("refund_request"));
    let mixed = run_psync(json!([
        refund_request,
        attempt("SETTLED", PAYMENT_UUID, Some("2026-01-01T10:00:00Z")),
    ]))
    .expect("psync");
    assert_eq!(mixed.resource_common_data.status, AttemptStatus::Charged);
    assert_eq!(selected_uuid(&mixed), PAYMENT_UUID);
}

#[test]
fn psync_maps_each_fire_status() {
    let cases = [
        (
            "AUTHORISED",
            AttemptStatus::Pending,
            SettlementStatus::NotSettled,
        ),
        (
            "FUNDS_CONFIRMED",
            AttemptStatus::Charged,
            SettlementStatus::NotSettled,
        ),
        ("SETTLED", AttemptStatus::Charged, SettlementStatus::Settled),
        (
            "AWAITING_AUTHORISATION",
            AttemptStatus::Pending,
            SettlementStatus::Unspecified,
        ),
        (
            "AWAITING_MULTI_AUTHORISATION",
            AttemptStatus::Pending,
            SettlementStatus::Unspecified,
        ),
        (
            "PENDING",
            AttemptStatus::Pending,
            SettlementStatus::Unspecified,
        ),
        // Unrecognised statuses are never terminal.
        (
            "SOME_NEW_STATUS",
            AttemptStatus::Pending,
            SettlementStatus::Unspecified,
        ),
    ];
    for (fire_status, expected_status, expected_settlement) in cases {
        let router_data = run_psync(json!([attempt(fire_status, PAYMENT_UUID, None)]))
            .unwrap_or_else(|error| panic!("{fire_status}: {error:?}"));
        assert_eq!(
            router_data.resource_common_data.status, expected_status,
            "{fire_status}"
        );
        assert_eq!(
            router_data.resource_common_data.settlement_status,
            Some(expected_settlement),
            "{fire_status}"
        );
        // The vendor status is surfaced verbatim, including unknown ones.
        assert_eq!(
            raw_code(&router_data.resource_common_data.raw_connector_status),
            Some(fire_status)
        );
    }
}

#[test]
fn psync_success_reports_uuid_order_id_and_integrity_object() {
    let router_data = run_psync(json!([attempt("AUTHORISED", PAYMENT_UUID, None)])).expect("psync");

    match &router_data.response {
        Ok(PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(id),
            connector_response_reference_id,
            connector_metadata,
            ..
        }) => {
            assert_eq!(id, PAYMENT_UUID);
            assert_eq!(connector_response_reference_id.as_deref(), Some(ORDER_ID));
            assert_eq!(
                connector_metadata,
                &Some(json!({ "payment_request_code": PAYMENT_REQUEST_CODE }))
            );
        }
        other => panic!("unexpected PSync response: {other:?}"),
    }
    let integrity = router_data
        .request
        .integrity_object
        .as_ref()
        .expect("integrity object");
    assert_eq!(integrity.amount, MinorUnit::new(1000));
    assert_eq!(integrity.currency, Currency::GBP);
}

#[test]
fn psync_not_authorised_is_an_authorization_failure() {
    let router_data =
        run_psync(json!([attempt("NOT_AUTHORISED", PAYMENT_UUID, None)])).expect("psync");

    assert_eq!(
        router_data.resource_common_data.status,
        AttemptStatus::AuthorizationFailed
    );
    let error = router_data.response.as_ref().expect_err("failure response");
    assert_eq!(error.code, "NOT_AUTHORISED");
    assert_eq!(
        error.connector_transaction_id.as_deref(),
        Some(PAYMENT_UUID)
    );
    assert!(matches!(
        error.attempt_status,
        Some(FlowStatus::Payment(AttemptStatus::AuthorizationFailed))
    ));
    assert!(router_data.request.integrity_object.is_none());
}

#[test]
fn psync_prefers_a_successful_attempt_over_a_newer_failed_one() {
    let router_data = run_psync(json!([
        attempt("AUTHORISED", "uuid-success", Some("2026-01-01T10:00:00Z")),
        attempt(
            "NOT_AUTHORISED",
            "uuid-failed",
            Some("2026-01-01T11:00:00Z")
        ),
    ]))
    .expect("psync");

    // AUTHORISED is pending until FIRE confirms the funds.
    assert_eq!(
        router_data.resource_common_data.status,
        AttemptStatus::Pending
    );
    assert_eq!(selected_uuid(&router_data), "uuid-success");
}

#[test]
fn psync_picks_the_latest_attempt_regardless_of_list_order() {
    let older = attempt("NOT_AUTHORISED", "uuid-older", Some("2026-01-01T10:00:00Z"));
    let newer = attempt(
        "AWAITING_AUTHORISATION",
        "uuid-newer",
        Some("2026-01-01T11:00:00Z"),
    );
    for entries in [
        json!([older.clone(), newer.clone()]),
        json!([newer.clone(), older.clone()]),
    ] {
        let router_data = run_psync(entries).expect("psync");
        assert_eq!(
            router_data.resource_common_data.status,
            AttemptStatus::Pending
        );
        assert_eq!(selected_uuid(&router_data), "uuid-newer");
    }
}

#[test]
fn psync_picks_the_latest_of_several_successful_attempts() {
    let router_data = run_psync(json!([
        attempt("SETTLED", "uuid-newer", Some("2026-01-02T09:00:00Z")),
        attempt("AUTHORISED", "uuid-older", Some("2026-01-01T09:00:00Z")),
        attempt(
            "NOT_AUTHORISED",
            "uuid-failed",
            Some("2026-01-03T09:00:00Z")
        ),
    ]))
    .expect("psync");

    assert_eq!(selected_uuid(&router_data), "uuid-newer");
    assert_eq!(
        router_data.resource_common_data.settlement_status,
        Some(SettlementStatus::Settled)
    );
}

#[test]
fn psync_ranks_by_date_created_when_last_updated_is_missing() {
    let older = with(
        attempt("NOT_AUTHORISED", "uuid-older", None),
        "dateCreated",
        json!("2026-01-01T10:00:00Z"),
    );
    let newer = with(
        attempt("PENDING", "uuid-newer", None),
        "dateCreated",
        json!("2026-01-01T11:00:00Z"),
    );
    let router_data = run_psync(json!([newer, older])).expect("psync");

    assert_eq!(selected_uuid(&router_data), "uuid-newer");
}

#[test]
fn psync_falls_back_to_first_entry_when_any_timestamp_is_unusable() {
    for unusable in [Value::Null, json!("not-a-timestamp")] {
        let first = with(
            attempt("NOT_AUTHORISED", "uuid-first", None),
            "lastUpdated",
            unusable,
        );
        let second = attempt(
            "AWAITING_AUTHORISATION",
            "uuid-second",
            Some("2026-01-01T11:00:00Z"),
        );
        let router_data = run_psync(json!([first, second])).expect("psync");

        assert_eq!(selected_uuid(&router_data), "uuid-first");
        assert_eq!(
            router_data.resource_common_data.status,
            AttemptStatus::AuthorizationFailed
        );
    }
}

#[test]
fn psync_rejects_an_order_id_mismatch() {
    let entry = with(
        attempt("AUTHORISED", PAYMENT_UUID, None),
        "orderDetails",
        json!({ "orderId": "someone-elses-order" }),
    );
    let error = run_psync(json!([entry])).expect_err("integrity failure");

    assert_eq!(integrity_field(&error), ("orderId", Some(PAYMENT_UUID)));
}

#[test]
fn psync_rejects_a_currency_mismatch() {
    let entry = with(
        attempt("AUTHORISED", PAYMENT_UUID, None),
        "currency",
        json!({ "code": "EUR" }),
    );
    let error = run_psync(json!([entry])).expect_err("integrity failure");

    assert_eq!(integrity_field(&error), ("currency", Some(PAYMENT_UUID)));
}

#[test]
fn psync_rejects_an_amount_mismatch() {
    let entry = with(
        attempt("AUTHORISED", PAYMENT_UUID, None),
        "amountBeforeCharges",
        json!(999),
    );
    let error = run_psync(json!([entry])).expect_err("integrity failure");

    assert_eq!(
        integrity_field(&error),
        ("amountBeforeCharges", Some(PAYMENT_UUID))
    );
}

#[test]
fn psync_integrity_applies_to_failed_attempts_too() {
    // A mismatched attempt must not be able to mark the payment failed.
    let entry = with(
        attempt("NOT_AUTHORISED", PAYMENT_UUID, None),
        "amountBeforeCharges",
        json!(1),
    );
    let error = run_psync(json!([entry])).expect_err("integrity failure");

    assert_eq!(integrity_field(&error).0, "amountBeforeCharges");
}

#[test]
fn psync_rejects_an_unrecognised_currency_code() {
    let entry = with(
        attempt("AUTHORISED", PAYMENT_UUID, None),
        "currency",
        json!({ "code": "NOT_A_CURRENCY" }),
    );
    let error = run_psync(json!([entry])).expect_err("unparsable currency");

    assert!(!matches!(
        error.current_context(),
        ConnectorError::IntegrityCheckFailed { .. }
    ));
}

// =============================================================================
// RSYNC: REFUND MATCHING
// =============================================================================

type RSyncRouterData = RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>;

fn refund_entry(
    transaction_type: &str,
    status: &str,
    refund_request_uuid: Option<&str>,
    payment_uuid: Option<&str>,
    my_ref: Option<&str>,
) -> Value {
    json!({
        "transactionType": transaction_type,
        "status": status,
        "refundRequestUuid": refund_request_uuid,
        "paymentUuid": payment_uuid,
        "myRef": my_ref,
    })
}

fn run_rsync(
    entries: Value,
    connector_refund_id: &str,
    refund_id: Option<&str>,
) -> RSyncRouterData {
    let response: FireRefundSyncResponse =
        serde_json::from_value(json!({ "pisPaymentRequestPayments": entries }))
            .expect("refund sync response");
    let router_data = RSyncRouterData {
        flow: PhantomData,
        resource_common_data: refund_flow(refund_id),
        connector_config: config(),
        request: RefundSyncData {
            connector_refund_id: connector_refund_id.to_owned(),
            connector_feature_data: feature_data(),
            ..Default::default()
        },
        response: Err(ErrorResponse::default()),
    };
    RSyncRouterData::try_from(ResponseRouterData {
        response,
        router_data,
        http_code: 200,
    })
    .expect("RSync response transform never errors")
}

fn refund_ok(router_data: &RSyncRouterData) -> (&str, RefundStatus) {
    let response = router_data
        .response
        .as_ref()
        .unwrap_or_else(|error| panic!("unexpected RSync error: {error:?}"));
    (
        response.connector_refund_id.as_str(),
        response.refund_status,
    )
}

#[test]
fn rsync_matches_refund_request_uuid_case_insensitively() {
    let router_data = run_rsync(
        json!([refund_entry(
            "REFUND",
            "RECEIVED",
            Some("REF-UUID-1"),
            Some(PAYMENT_UUID),
            None,
        )]),
        "ref-uuid-1",
        None,
    );

    // FIRE's own spelling of the uuid is reported back.
    assert_eq!(
        refund_ok(&router_data),
        ("REF-UUID-1", RefundStatus::Success)
    );
    assert_eq!(
        raw_code(&router_data.resource_common_data.raw_connector_status),
        Some("RECEIVED")
    );
}

#[test]
fn rsync_falls_back_to_payment_uuid_when_refund_request_uuid_is_absent() {
    let router_data = run_rsync(
        json!([refund_entry(
            "REFUND",
            "RECEIVED",
            None,
            Some("refund-payment-uuid"),
            None
        )]),
        "refund-payment-uuid",
        None,
    );

    assert_eq!(
        refund_ok(&router_data),
        ("refund-payment-uuid", RefundStatus::Success)
    );
}

#[test]
fn rsync_matches_my_ref_against_the_flow_refund_id() {
    // connector_refund_id is not a FIRE uuid (e.g. the Refund call timed out).
    let router_data = run_rsync(
        json!([refund_entry(
            "REFUND",
            "RECEIVED",
            Some("fire-refund-uuid"),
            None,
            Some("merchant-refund-1"),
        )]),
        "not-a-fire-uuid",
        Some("merchant-refund-1"),
    );

    // Once found, the FIRE uuid replaces the id the caller synced with.
    assert_eq!(
        refund_ok(&router_data),
        ("fire-refund-uuid", RefundStatus::Success)
    );
}

#[test]
fn rsync_matches_my_ref_against_connector_refund_id_without_a_flow_refund_id() {
    let router_data = run_rsync(
        json!([refund_entry(
            "REFUND",
            "RECEIVED",
            Some("fire-refund-uuid"),
            None,
            Some("merchant-refund-1"),
        )]),
        "merchant-refund-1",
        None,
    );

    assert_eq!(
        refund_ok(&router_data),
        ("fire-refund-uuid", RefundStatus::Success)
    );
}

#[test]
fn rsync_prefers_a_uuid_match_over_a_my_ref_match() {
    let router_data = run_rsync(
        json!([
            refund_entry(
                "REFUND",
                "REJECTED",
                Some("uuid-other"),
                None,
                Some("merchant-refund-1")
            ),
            refund_entry("REFUND", "RECEIVED", Some("uuid-target"), None, None),
        ]),
        "uuid-target",
        Some("merchant-refund-1"),
    );

    assert_eq!(
        refund_ok(&router_data),
        ("uuid-target", RefundStatus::Success)
    );
}

#[test]
fn rsync_never_matches_payment_entries() {
    let router_data = run_rsync(
        json!([
            refund_entry(
                "PAYMENT",
                "SETTLED",
                None,
                Some("shared-uuid"),
                Some("mref")
            ),
            refund_entry("", "RECEIVED", Some("shared-uuid"), None, None),
            json!({ "status": "RECEIVED", "refundRequestUuid": "shared-uuid" }),
        ]),
        "shared-uuid",
        Some("mref"),
    );

    assert_eq!(
        refund_ok(&router_data),
        ("shared-uuid", RefundStatus::Pending)
    );
    assert!(router_data
        .resource_common_data
        .raw_connector_status
        .is_none());
}

#[test]
fn rsync_accepts_both_refund_transaction_type_spellings() {
    for transaction_type in ["REFUND", "REFUND_REQUEST", "refund", "Refund_Request"] {
        let router_data = run_rsync(
            json!([refund_entry(
                transaction_type,
                "RECEIVED",
                Some("ref-uuid"),
                None,
                None
            )]),
            "ref-uuid",
            None,
        );
        assert_eq!(
            refund_ok(&router_data),
            ("ref-uuid", RefundStatus::Success),
            "{transaction_type}"
        );
    }
}

#[test]
fn rsync_stays_pending_when_the_refund_is_not_listed() {
    let router_data = run_rsync(
        json!([refund_entry(
            "REFUND",
            "RECEIVED",
            Some("another-refund"),
            None,
            Some("another-ref"),
        )]),
        "ref-uuid",
        Some("merchant-refund-1"),
    );

    assert_eq!(refund_ok(&router_data), ("ref-uuid", RefundStatus::Pending));
    assert!(router_data
        .resource_common_data
        .raw_connector_status
        .is_none());
}

#[test]
fn rsync_rejected_refund_is_a_failure() {
    let router_data = run_rsync(
        json!([refund_entry(
            "REFUND",
            "REJECTED",
            Some("ref-uuid"),
            None,
            None
        )]),
        "ref-uuid",
        None,
    );

    let error = router_data.response.as_ref().expect_err("rejected refund");
    assert_eq!(error.code, "REFUND_REJECTED");
    assert!(matches!(
        error.attempt_status,
        Some(FlowStatus::Refund(RefundStatus::Failure))
    ));
    assert_eq!(
        raw_code(&router_data.resource_common_data.raw_connector_status),
        Some("REJECTED")
    );
}

#[test]
fn rsync_unknown_refund_status_stays_pending_and_is_surfaced_verbatim() {
    let router_data = run_rsync(
        json!([refund_entry(
            "REFUND",
            "SOME_NEW_STATUS",
            Some("ref-uuid"),
            None,
            None
        )]),
        "ref-uuid",
        None,
    );

    assert_eq!(refund_ok(&router_data), ("ref-uuid", RefundStatus::Pending));
    assert_eq!(
        raw_code(&router_data.resource_common_data.raw_connector_status),
        Some("SOME_NEW_STATUS")
    );
}

// =============================================================================
// WEBHOOKS: EVENT CLASSIFICATION AND REFERENCES
// =============================================================================

fn claims(value: Value) -> FireWebhookClaims {
    serde_json::from_value(value).expect("webhook claims")
}

fn hs256_jwt(claims: &Value, secret: &[u8]) -> String {
    encode(
        &Header::new(Algorithm::HS256),
        claims,
        &EncodingKey::from_secret(secret),
    )
    .expect("HS256 JWT")
}

fn webhook_request(body: impl Into<Vec<u8>>) -> RequestDetails {
    RequestDetails {
        method: HttpMethod::Post,
        uri: None,
        headers: HashMap::new(),
        body: body.into(),
        query_params: None,
    }
}

fn webhook_secrets(secret: &[u8]) -> Option<ConnectorWebhookSecrets> {
    Some(ConnectorWebhookSecrets {
        secret: secret.to_vec(),
        additional_secret: None,
    })
}

fn payment_webhook_claims(status: &str) -> Value {
    json!({
        "type": "OTHER",
        "status": status,
        "transactionType": "PAYMENT",
        "paymentUuid": PAYMENT_UUID,
        "orderDetails": { "orderId": ORDER_ID },
        "currency": { "code": "GBP", "description": "Sterling" },
        "amountBeforeCharges": 1000,
    })
}

fn refund_webhook_claims(status: &str) -> Value {
    json!({
        "type": "OTHER",
        "status": status,
        "transactionType": "REFUND",
        "paymentUuid": PAYMENT_UUID,
        "refundRequestUuid": "ref-uuid",
        "orderDetails": { "orderId": ORDER_ID },
    })
}

#[test]
fn payment_webhook_statuses_classify_to_payment_events() {
    let cases = [
        ("AUTHORISED", EventType::PaymentIntentProcessing),
        ("FUNDS_CONFIRMED", EventType::PaymentIntentSuccess),
        ("SETTLED", EventType::PaymentIntentSuccess),
        ("NOT_AUTHORISED", EventType::PaymentIntentFailure),
        ("AWAITING_AUTHORISATION", EventType::PaymentIntentProcessing),
        (
            "AWAITING_MULTI_AUTHORISATION",
            EventType::PaymentIntentProcessing,
        ),
        ("PENDING", EventType::PaymentIntentProcessing),
        ("SOME_NEW_STATUS", EventType::PaymentIntentProcessing),
    ];
    for (status, expected) in cases {
        // With an explicit PAYMENT type and with no transactionType at all.
        for transaction_type in [json!("PAYMENT"), Value::Null] {
            let event = get_fire_webhook_event_type(&claims(json!({
                "status": status,
                "transactionType": transaction_type,
            })))
            .expect("event type");
            assert_eq!(event, expected, "{status} / {transaction_type}");
        }
    }
}

#[test]
fn refund_webhook_statuses_classify_to_refund_events() {
    let cases = [
        ("RECEIVED", EventType::RefundSuccess),
        ("REJECTED", EventType::RefundFailure),
        // Payment-status spellings on a refund are still refund events.
        ("AUTHORISED", EventType::RefundProcessing),
        ("SOME_NEW_STATUS", EventType::RefundProcessing),
    ];
    for transaction_type in ["REFUND", "REFUND_REQUEST", "refund"] {
        for (status, expected) in cases.clone() {
            let event = get_fire_webhook_event_type(&claims(json!({
                "status": status,
                "transactionType": transaction_type,
            })))
            .expect("event type");
            assert_eq!(event, expected, "{transaction_type} / {status}");
        }
    }
}

#[test]
fn webhook_without_status_has_no_event_type() {
    // `type` is only a category label and never drives classification.
    let error = get_fire_webhook_event_type(&claims(json!({
        "type": "PAYMENT_SETTLED",
        "transactionType": "PAYMENT",
    })))
    .expect_err("missing status");

    assert!(matches!(
        error.current_context(),
        WebhookError::WebhookEventTypeNotFound
    ));
}

#[test]
fn webhook_body_that_is_not_a_jwt_fails_decoding() {
    for body in [&b"not-a-jwt"[..], b"a.!!!.c", &[0xff, 0xfe, 0xfd]] {
        let error = connector()
            .get_event_type(webhook_request(body))
            .expect_err("undecodable body");
        assert!(matches!(
            error.current_context(),
            WebhookError::WebhookBodyDecodingFailed
        ));
    }
}

#[test]
fn sample_webhook_body_parses_as_an_authorised_payment() {
    let event = connector()
        .get_event_type(webhook_request(connector().sample_webhook_body()))
        .expect("sample body");

    // AUTHORISED is not final until FIRE confirms the funds.
    assert_eq!(event, EventType::PaymentIntentProcessing);
}

#[test]
fn payment_webhook_reference_carries_payment_uuid_and_order_id() {
    let body = hs256_jwt(&payment_webhook_claims("SETTLED"), WEBHOOK_SECRET);
    let reference = connector()
        .get_webhook_event_reference(webhook_request(body))
        .expect("reference");

    match reference {
        Some(WebhookResourceReference::Payment(reference)) => {
            assert_eq!(
                reference.connector_transaction_id.as_deref(),
                Some(PAYMENT_UUID)
            );
            assert_eq!(reference.merchant_transaction_id.as_deref(), Some(ORDER_ID));
        }
        other => panic!("expected a payment reference, got {other:?}"),
    }
}

#[test]
fn refund_webhook_reference_carries_refund_and_payment_ids() {
    let body = hs256_jwt(&refund_webhook_claims("RECEIVED"), WEBHOOK_SECRET);
    let reference = connector()
        .get_webhook_event_reference(webhook_request(body))
        .expect("reference");

    match reference {
        Some(WebhookResourceReference::Refund(reference)) => {
            assert_eq!(reference.connector_refund_id.as_deref(), Some("ref-uuid"));
            assert_eq!(
                reference.connector_transaction_id.as_deref(),
                Some(PAYMENT_UUID)
            );
            assert_eq!(reference.merchant_transaction_id.as_deref(), Some(ORDER_ID));
        }
        other => panic!("expected a refund reference, got {other:?}"),
    }
}

#[test]
fn process_payment_webhook_maps_status_amount_and_ids() {
    let body = hs256_jwt(&payment_webhook_claims("SETTLED"), WEBHOOK_SECRET);
    let details = connector()
        .process_payment_webhook(webhook_request(body), None, None, None)
        .expect("payment webhook");

    assert_eq!(details.status, AttemptStatus::Charged);
    assert_eq!(details.amount, Some(money(1000, Currency::GBP)));
    assert!(matches!(
        details.resource_id,
        Some(ResponseId::ConnectorTransactionId(ref id)) if id == PAYMENT_UUID
    ));
    assert_eq!(
        details.connector_request_reference_id.as_deref(),
        Some(ORDER_ID)
    );
    assert_eq!(raw_code(&details.raw_connector_status), Some("SETTLED"));
}

#[test]
fn process_payment_webhook_maps_not_authorised_to_authorization_failed() {
    let body = hs256_jwt(&payment_webhook_claims("NOT_AUTHORISED"), WEBHOOK_SECRET);
    let details = connector()
        .process_payment_webhook(webhook_request(body), None, None, None)
        .expect("payment webhook");

    assert_eq!(details.status, AttemptStatus::AuthorizationFailed);
}

#[test]
fn process_payment_webhook_without_payment_uuid_is_rejected() {
    let mut payload = payment_webhook_claims("SETTLED");
    payload["paymentUuid"] = Value::Null;
    let body = hs256_jwt(&payload, WEBHOOK_SECRET);
    let error = connector()
        .process_payment_webhook(webhook_request(body), None, None, None)
        .expect_err("missing paymentUuid");

    assert!(matches!(
        error.current_context(),
        WebhookError::WebhookReferenceIdNotFound
    ));
}

#[test]
fn process_payment_webhook_rejects_a_refund_event() {
    let body = hs256_jwt(&refund_webhook_claims("RECEIVED"), WEBHOOK_SECRET);
    let error = connector()
        .process_payment_webhook(webhook_request(body), None, None, None)
        .expect_err("refund event on the payment path");

    assert!(matches!(
        error.current_context(),
        WebhookError::WebhookEventTypeNotFound
    ));
}

#[test]
fn process_refund_webhook_maps_each_refund_status() {
    for (status, expected) in [
        ("RECEIVED", RefundStatus::Success),
        ("REJECTED", RefundStatus::Failure),
        ("SOME_NEW_STATUS", RefundStatus::Pending),
    ] {
        let body = hs256_jwt(&refund_webhook_claims(status), WEBHOOK_SECRET);
        let details = connector()
            .process_refund_webhook(webhook_request(body), None, None)
            .expect("refund webhook");
        assert_eq!(details.status, expected, "{status}");
        assert_eq!(details.connector_refund_id.as_deref(), Some("ref-uuid"));
        assert_eq!(raw_code(&details.raw_connector_status), Some(status));
    }
}

#[test]
fn process_refund_webhook_rejects_a_payment_event() {
    let body = hs256_jwt(&payment_webhook_claims("SETTLED"), WEBHOOK_SECRET);
    let error = connector()
        .process_refund_webhook(webhook_request(body), None, None)
        .expect_err("payment event on the refund path");

    assert!(matches!(
        error.current_context(),
        WebhookError::WebhookEventTypeNotFound
    ));
}

// =============================================================================
// WEBHOOK VERIFICATION: ROUTING BETWEEN HS256 AND RS256
// =============================================================================

#[test]
fn only_hs256_bodies_skip_the_external_jwks_flow() {
    let hs256 = hs256_jwt(&payment_webhook_claims("SETTLED"), WEBHOOK_SECRET);
    let rs256 = rs256_jwt(
        &payment_webhook_claims("SETTLED"),
        &SIGNING_KEY,
        Some("kid-1"),
    );

    assert!(fire_webhook_uses_hs256(hs256.as_bytes()));
    assert!(fire_webhook_uses_hs256(connector().sample_webhook_body()));
    assert!(!fire_webhook_uses_hs256(rs256.as_bytes()));
    assert!(!fire_webhook_uses_hs256(b"not-a-jwt"));
    assert!(!fire_webhook_uses_hs256(&[0xff, 0xfe]));

    // The connector routes everything that is not HS256 to the external flow,
    // so an unparsable body still fails closed there.
    assert!(!connector().requires_external_webhook_verification_for_body(hs256.as_bytes()));
    assert!(connector().requires_external_webhook_verification_for_body(rs256.as_bytes()));
    assert!(connector().requires_external_webhook_verification_for_body(b"not-a-jwt"));
}

// =============================================================================
// WEBHOOK VERIFICATION: IN-PROCESS HS256 (PREPROD)
// =============================================================================

#[test]
fn hs256_webhook_verifies_with_the_configured_secret() {
    let body = hs256_jwt(&payment_webhook_claims("SETTLED"), WEBHOOK_SECRET);

    assert!(
        verify_fire_hs256_webhook(body.as_bytes(), webhook_secrets(WEBHOOK_SECRET))
            .expect("verification ran")
    );
    assert!(connector()
        .verify_webhook_source(webhook_request(body), webhook_secrets(WEBHOOK_SECRET), None)
        .expect("verification ran"));
}

#[test]
fn hs256_webhook_with_the_wrong_secret_is_not_verified() {
    let body = hs256_jwt(&payment_webhook_claims("SETTLED"), WEBHOOK_SECRET);

    assert!(
        !verify_fire_hs256_webhook(body.as_bytes(), webhook_secrets(b"wrong-secret"))
            .expect("verification ran")
    );
}

#[test]
fn hs256_webhook_with_a_tampered_payload_is_not_verified() {
    let body = hs256_jwt(&payment_webhook_claims("NOT_AUTHORISED"), WEBHOOK_SECRET);
    let forged_payload =
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payment_webhook_claims("SETTLED")).unwrap());
    let parts: Vec<&str> = body.split('.').collect();
    let tampered = format!("{}.{}.{}", parts[0], forged_payload, parts[2]);

    assert!(
        !verify_fire_hs256_webhook(tampered.as_bytes(), webhook_secrets(WEBHOOK_SECRET))
            .expect("verification ran")
    );
}

#[test]
fn hs256_webhook_without_a_secret_fails_closed() {
    let body = hs256_jwt(&payment_webhook_claims("SETTLED"), WEBHOOK_SECRET);

    for secrets in [None, webhook_secrets(b"")] {
        let error =
            verify_fire_hs256_webhook(body.as_bytes(), secrets).expect_err("no usable secret");
        assert!(matches!(
            error.current_context(),
            WebhookError::WebhookSourceVerificationFailed
        ));
    }
    assert!(connector()
        .verify_webhook_source(webhook_request(body), None, Some(config()))
        .is_err());
}

#[test]
fn hs256_path_rejects_rs256_and_unsigned_tokens() {
    let rs256 = rs256_jwt(
        &payment_webhook_claims("SETTLED"),
        &SIGNING_KEY,
        Some("kid-1"),
    );
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"none","typ":"JWT"}"#);
    let payload =
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payment_webhook_claims("SETTLED")).unwrap());
    let unsigned = format!("{header}.{payload}.");

    for token in [rs256, unsigned] {
        assert!(
            !verify_fire_hs256_webhook(token.as_bytes(), webhook_secrets(WEBHOOK_SECRET))
                .expect("verification ran"),
            "{token}"
        );
    }
}

#[test]
fn hs256_path_rejects_a_non_utf8_body() {
    let error = verify_fire_hs256_webhook(&[0xff, 0xfe], webhook_secrets(WEBHOOK_SECRET))
        .expect_err("non-UTF-8 body");

    assert!(matches!(
        error.current_context(),
        WebhookError::WebhookBodyDecodingFailed
    ));
}

// =============================================================================
// WEBHOOK VERIFICATION: RS256 AGAINST THE VENDOR JWKS (PRODUCTION)
// =============================================================================

struct TestRsaKey {
    private_pem: Vec<u8>,
    modulus: String,
    exponent: String,
}

fn generate_rsa_key() -> TestRsaKey {
    let rsa = openssl::rsa::Rsa::generate(2048).expect("RSA key");
    TestRsaKey {
        private_pem: rsa.private_key_to_pem().expect("PEM"),
        modulus: URL_SAFE_NO_PAD.encode(rsa.n().to_vec()),
        exponent: URL_SAFE_NO_PAD.encode(rsa.e().to_vec()),
    }
}

/// The key FIRE signs with in these tests, and an unrelated one.
static SIGNING_KEY: LazyLock<TestRsaKey> = LazyLock::new(generate_rsa_key);
static OTHER_KEY: LazyLock<TestRsaKey> = LazyLock::new(generate_rsa_key);

fn rs256_jwt(claims: &Value, key: &TestRsaKey, kid: Option<&str>) -> String {
    let mut header = Header::new(Algorithm::RS256);
    header.kid = kid.map(str::to_owned);
    encode(
        &header,
        claims,
        &EncodingKey::from_rsa_pem(&key.private_pem).expect("RSA encoding key"),
    )
    .expect("RS256 JWT")
}

fn jwk(key: &TestRsaKey, kid: Option<&str>) -> Value {
    json!({ "kty": "RSA", "kid": kid, "n": key.modulus, "e": key.exponent })
}

fn verify_rs256(
    body: &str,
    jwks: Value,
) -> Result<VerifyWebhookStatus, error_stack::Report<IntegrationError>> {
    type VerifyRouterData = RouterDataV2<
        VerifyWebhookSource,
        VerifyWebhookSourceFlowData,
        VerifyWebhookSourceRequestData,
        VerifyWebhookSourceResponseData,
    >;
    let router_data = VerifyRouterData {
        flow: PhantomData,
        resource_common_data: VerifyWebhookSourceFlowData {
            connectors: Default::default(),
            connector_request_reference_id: String::new(),
            raw_connector_response: None,
            typed_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
            connector_response_headers: None,
        },
        connector_config: config(),
        request: VerifyWebhookSourceRequestData {
            webhook_headers: HashMap::new(),
            webhook_body: body.as_bytes().to_vec(),
            merchant_secret: None,
            webhook_uri: None,
        },
        response: Err(ErrorResponse::default()),
    };
    let response: FireJwks = fixture(jwks);
    VerifyRouterData::try_from(ResponseRouterData {
        response,
        router_data,
        http_code: 200,
    })
    .map(|router_data| {
        router_data
            .response
            .expect("verification response")
            .verify_webhook_status
    })
}

#[test]
fn rs256_webhook_verifies_against_the_key_matching_its_kid() {
    let body = rs256_jwt(
        &payment_webhook_claims("SETTLED"),
        &SIGNING_KEY,
        Some("kid-1"),
    );
    let jwks =
        json!({ "keys": [jwk(&OTHER_KEY, Some("kid-0")), jwk(&SIGNING_KEY, Some("kid-1"))] });

    assert_eq!(
        verify_rs256(&body, jwks).expect("verification ran"),
        VerifyWebhookStatus::SourceVerified
    );
}

#[test]
fn rs256_webhook_without_kid_uses_the_first_rsa_key() {
    let body = rs256_jwt(&payment_webhook_claims("SETTLED"), &SIGNING_KEY, None);
    let ec_key = json!({ "kty": "EC", "kid": "ec", "crv": "P-256" });

    let first_rsa_is_signer =
        json!({ "keys": [ec_key.clone(), jwk(&SIGNING_KEY, None), jwk(&OTHER_KEY, None)] });
    assert_eq!(
        verify_rs256(&body, first_rsa_is_signer).expect("verification ran"),
        VerifyWebhookStatus::SourceVerified
    );

    // Only the first RSA key is tried: a later matching key does not help.
    let first_rsa_is_other =
        json!({ "keys": [ec_key, jwk(&OTHER_KEY, None), jwk(&SIGNING_KEY, None)] });
    assert_eq!(
        verify_rs256(&body, first_rsa_is_other).expect("verification ran"),
        VerifyWebhookStatus::SourceNotVerified
    );
}

#[test]
fn rs256_webhook_signed_by_another_key_is_not_verified() {
    let body = rs256_jwt(
        &payment_webhook_claims("SETTLED"),
        &OTHER_KEY,
        Some("kid-1"),
    );
    let jwks = json!({ "keys": [jwk(&SIGNING_KEY, Some("kid-1"))] });

    assert_eq!(
        verify_rs256(&body, jwks).expect("verification ran"),
        VerifyWebhookStatus::SourceNotVerified
    );
}

#[test]
fn rs256_webhook_with_a_tampered_payload_is_not_verified() {
    let body = rs256_jwt(
        &payment_webhook_claims("NOT_AUTHORISED"),
        &SIGNING_KEY,
        Some("kid-1"),
    );
    let forged_payload =
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payment_webhook_claims("SETTLED")).unwrap());
    let parts: Vec<&str> = body.split('.').collect();
    let tampered = format!("{}.{}.{}", parts[0], forged_payload, parts[2]);
    let jwks = json!({ "keys": [jwk(&SIGNING_KEY, Some("kid-1"))] });

    assert_eq!(
        verify_rs256(&tampered, jwks).expect("verification ran"),
        VerifyWebhookStatus::SourceNotVerified
    );
}

#[test]
fn rs256_webhook_with_an_unknown_kid_is_an_error() {
    let body = rs256_jwt(
        &payment_webhook_claims("SETTLED"),
        &SIGNING_KEY,
        Some("rotated"),
    );
    let jwks = json!({ "keys": [jwk(&SIGNING_KEY, Some("kid-1"))] });

    assert!(verify_rs256(&body, jwks).is_err());
}

#[test]
fn rs256_flow_rejects_hs256_tokens() {
    // An HS256 token must never be accepted by the JWKS flow (alg confusion).
    let body = hs256_jwt(&payment_webhook_claims("SETTLED"), WEBHOOK_SECRET);
    let jwks = json!({ "keys": [jwk(&SIGNING_KEY, None)] });

    assert!(verify_rs256(&body, jwks).is_err());
}

#[test]
fn rs256_flow_rejects_incomplete_keys_and_undecodable_bodies() {
    let body = rs256_jwt(
        &payment_webhook_claims("SETTLED"),
        &SIGNING_KEY,
        Some("kid-1"),
    );
    let without_modulus =
        json!({ "keys": [{ "kty": "RSA", "kid": "kid-1", "e": SIGNING_KEY.exponent }] });
    let without_exponent =
        json!({ "keys": [{ "kty": "RSA", "kid": "kid-1", "n": SIGNING_KEY.modulus }] });

    assert!(verify_rs256(&body, without_modulus).is_err());
    assert!(verify_rs256(&body, without_exponent).is_err());
    assert!(verify_rs256(&body, json!({ "keys": [] })).is_err());
    assert!(verify_rs256("not-a-jwt", json!({ "keys": [jwk(&SIGNING_KEY, None)] })).is_err());
}
