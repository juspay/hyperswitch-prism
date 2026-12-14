//! PingPong Checkout v4 asynchronous notifications (webhooks).
//!
//! `POST` JSON to the `notificationUrl` supplied per request. Same signed
//! envelope as API responses (`accId`, `clientId`, `code`, `bizContent`,
//! `sign`, `signType`, `description`) — `sign` is verified before processing.
//!
//! Ack contract (current vendor docs): success = HTTP `2xx` with body `OK`
//! (`text/plain; charset=UTF-8`); failure = non-2xx **or** 2xx with body
//! `FAIL`. Retry schedule: `5s, 5s, 3m, 10m, 20m, 30m, 30m, 30m, 60m, 3h, 3h, 3h`.
//!
//! Notification types (vendor docs, checked 2026-12):
//!
//! | Type | `bizContent.notifyType` | Statuses |
//! |---|---|---|
//! | Payment | `RECHARGE` | `SUCCESS`, `FAILED`, `CANCEL` (risk-review rejection), `AUTH_SUCCESS` (pre-auth success) |
//! | Refund | `REFUND` | `SUCCESS`, `FAILED` |
//! | Capture | `CAPTURE` | `SUCCESS`, `FAILED` (terminal only) |
//! | Void | `VOID` | `SUCCESS`, `FAILED` |
//!
//! Close-order notifications and all other `notifyType`s are not modelled —
//! `get_event_type` returns `IncomingWebhookEventUnspecified` and
//! `get_webhook_event_reference` returns `Ok(None)`.
//!
//! Wire contract: `grace/rulesbook/codegen/references/pingpong/technical_specification.md`
//! (Webhooks section).

use common_enums::{AttemptStatus, RefundStatus};
use common_utils::ext_traits::ByteSliceExt;
use domain_types::{
    connector_types::{
        ConnectorWebhookSecrets, EventType, PaymentWebhookReference, RefundWebhookReference,
        RequestDetails, WebhookResourceReference,
    },
    errors::WebhookError,
};
use error_stack::ResultExt;
use serde::Deserialize;

use super::common::{
    build_canonical_string, CanonicalParam, PingpongOperationStatus, PingpongPaymentStatus,
    PingpongResponseEnvelope,
};

/// `bizContent.notifyType` discriminants (verified against vendor docs).
pub(crate) mod notify_type {
    /// Payment notification.
    pub(crate) const RECHARGE: &str = "RECHARGE";
    /// Refund notification.
    pub(crate) const REFUND: &str = "REFUND";
    /// Pre-authorization capture notification.
    pub(crate) const CAPTURE: &str = "CAPTURE";
    /// Pre-authorization void notification.
    pub(crate) const VOID: &str = "VOID";
}

/// Payment notification (`notifyType = "RECHARGE"`).
///
/// Statuses: `SUCCESS`, `FAILED`, `CANCEL` (risk-review rejection — never a
/// success), `AUTH_SUCCESS` (pre-auth success). Refund/capture/void
/// notification fields are kept out of this struct: the notification types are
/// distinguished by `notify_type` before decoding.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub(crate) struct PingpongPaymentNotification {
    #[serde(rename = "notifyType")]
    pub notify_type: String,
    pub status: PingpongPaymentStatus,
    #[serde(rename = "transactionId")]
    pub transaction_id: Option<String>,
    #[serde(rename = "merchantTransactionId")]
    pub merchant_transaction_id: Option<String>,
    #[serde(default)]
    pub amount: Option<String>,
    #[serde(default)]
    pub currency: Option<String>,
}

/// Refund notification (`notifyType = "REFUND"`).
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub(crate) struct PingpongRefundNotification {
    #[serde(rename = "notifyType")]
    pub notify_type: String,
    pub status: PingpongOperationStatus,
    #[serde(rename = "refundId")]
    pub refund_id: Option<String>,
    #[serde(rename = "merchantRefundId")]
    pub merchant_refund_id: Option<String>,
    #[serde(rename = "transactionId")]
    pub transaction_id: Option<String>,
    #[serde(rename = "merchantTransactionId")]
    pub merchant_transaction_id: Option<String>,
}

/// Capture notification (`notifyType = "CAPTURE"`).
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub(crate) struct PingpongCaptureNotification {
    #[serde(rename = "notifyType")]
    pub notify_type: String,
    pub status: PingpongOperationStatus,
    #[serde(rename = "merchantCaptureId")]
    pub merchant_capture_id: Option<String>,
    #[serde(rename = "transactionId")]
    pub transaction_id: Option<String>,
    #[serde(rename = "merchantTransactionId")]
    pub merchant_transaction_id: Option<String>,
}

/// Void notification (`notifyType = "VOID"`).
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub(crate) struct PingpongVoidNotification {
    #[serde(rename = "notifyType")]
    pub notify_type: String,
    pub status: PingpongOperationStatus,
    #[serde(rename = "merchantVoidId")]
    pub merchant_void_id: Option<String>,
    #[serde(rename = "transactionId")]
    pub transaction_id: Option<String>,
    #[serde(rename = "merchantTransactionId")]
    pub merchant_transaction_id: Option<String>,
}

/// The four notification shapes UCS models, discriminated by `notifyType`.
///
/// `Serialize` (untagged) so the decoded notification can be surfaced as the
/// masked `typed_connector_response` via `get_webhook_resource_object`.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(untagged)]
pub(crate) enum PingpongNotificationKind {
    Payment(PingpongPaymentNotification),
    Refund(PingpongRefundNotification),
    Capture(PingpongCaptureNotification),
    Void(PingpongVoidNotification),
}

/// A fully classified PingPong webhook: verified outer envelope shape plus the
/// decoded, discriminated `bizContent`.
pub(crate) struct ClassifiedNotification {
    pub kind: PingpongNotificationKind,
}

impl PingpongPaymentNotification {
    /// `CANCEL` is a risk-review rejection — never a success.
    pub(crate) fn attempt_status(&self) -> AttemptStatus {
        use PingpongPaymentStatus as S;
        match self.status {
            S::Success => AttemptStatus::Charged,
            S::AuthSuccess => AttemptStatus::Authorized,
            S::Failed | S::Cancel => AttemptStatus::Failure,
            // A vendor-added status must not settle the payment either way;
            // PSync is the source of truth.
            S::Init | S::Processing | S::Closed | S::Unknown => AttemptStatus::Pending,
        }
    }
}

impl PingpongRefundNotification {
    pub(crate) fn refund_status(&self) -> RefundStatus {
        use PingpongOperationStatus as S;
        match self.status {
            S::Success => RefundStatus::Success,
            S::Failed => RefundStatus::Failure,
            // PROCESSING stays pollable; UNKNOWN must not fail a live refund.
            S::Processing | S::Unknown => RefundStatus::Pending,
        }
    }
}

impl PingpongCaptureNotification {
    /// Capture notifications carry terminal `SUCCESS`/`FAILED` only (vendor
    /// docs). `PROCESSING`/`Unknown` are mapped defensively to
    /// `CaptureInitiated` rather than settling the payment.
    pub(crate) fn attempt_status(&self) -> AttemptStatus {
        use PingpongOperationStatus as S;
        match self.status {
            S::Success => AttemptStatus::Charged,
            // A failed capture is a leg failure: the authorization stays live
            // and is still captureable/voidable.
            S::Failed => AttemptStatus::CaptureFailed,
            S::Processing | S::Unknown => AttemptStatus::CaptureInitiated,
        }
    }
}

impl PingpongVoidNotification {
    /// `SUCCESS` = voided; `FAILED` = the void leg failed — the authorization
    /// stays live (`VoidFailed`, not `Failure`).
    pub(crate) fn attempt_status(&self) -> AttemptStatus {
        use PingpongOperationStatus as S;
        match self.status {
            S::Success => AttemptStatus::Voided,
            S::Failed => AttemptStatus::VoidFailed,
            S::Processing | S::Unknown => AttemptStatus::VoidInitiated,
        }
    }
}

/// Decode and classify a raw webhook body.
///
/// Errors are `WebhookBodyDecodingFailed` so the caller's HandleEvent phase
/// fails loudly rather than silently dropping a notification.
pub(crate) fn classify_notification(
    body: &[u8],
) -> Result<ClassifiedNotification, error_stack::Report<WebhookError>> {
    let envelope: PingpongResponseEnvelope = body
        .parse_struct("PingpongResponseEnvelope")
        .change_context(WebhookError::WebhookBodyDecodingFailed)?;

    let biz = envelope
        .biz_content
        .as_ref()
        .ok_or_else(|| error_stack::report!(WebhookError::WebhookBodyDecodingFailed))
        .attach_printable("PingPong notification is missing bizContent")?;

    let notify_type = biz
        .0
        .get("notifyType")
        .and_then(|v| v.as_str())
        .ok_or_else(|| error_stack::report!(WebhookError::WebhookBodyDecodingFailed))
        .attach_printable("PingPong notification bizContent is missing notifyType")?
        .to_string();

    let kind = match notify_type.as_str() {
        notify_type::RECHARGE => PingpongNotificationKind::Payment(
            parse_biz(biz).attach_printable("PingPong RECHARGE notification")?,
        ),
        notify_type::REFUND => PingpongNotificationKind::Refund(
            parse_biz(biz).attach_printable("PingPong REFUND notification")?,
        ),
        notify_type::CAPTURE => PingpongNotificationKind::Capture(
            parse_biz(biz).attach_printable("PingPong CAPTURE notification")?,
        ),
        notify_type::VOID => PingpongNotificationKind::Void(
            parse_biz(biz).attach_printable("PingPong VOID notification")?,
        ),
        other => {
            // Close-order, subscription, invoice, dispute, token-binding
            // notifications and anything else the vendor adds: no UCS model.
            return Err(error_stack::report!(WebhookError::WebhookEventTypeNotFound)
                .attach_printable(format!(
                    "PingPong notification type {other:?} is not handled by this connector"
                )));
        }
    };

    Ok(ClassifiedNotification { kind })
}

fn parse_biz<T: for<'de> Deserialize<'de>>(
    biz: &super::common::FlexibleBizContent,
) -> Result<T, error_stack::Report<WebhookError>> {
    serde_json::from_value(biz.0.clone())
        .change_context(WebhookError::WebhookBodyDecodingFailed)
}

/// Payment webhook reference: `transactionId` is PingPong's own id,
/// `merchantTransactionId` is the caller's order reference echoed back.
pub(crate) fn payment_webhook_reference(
    notification: &PingpongPaymentNotification,
) -> WebhookResourceReference {
    WebhookResourceReference::Payment(PaymentWebhookReference {
        connector_transaction_id: notification.transaction_id.clone(),
        merchant_transaction_id: notification.merchant_transaction_id.clone(),
        connector_preprocessing_id: None,
    })
}

/// Refund webhook reference: `refundId` is PingPong's refund id,
/// `merchantRefundId` the caller's refund reference; `transactionId` /
/// `merchantTransactionId` identify the **parent** payment.
pub(crate) fn refund_webhook_reference(
    notification: &PingpongRefundNotification,
) -> WebhookResourceReference {
    WebhookResourceReference::Refund(RefundWebhookReference {
        connector_refund_id: notification.refund_id.clone(),
        merchant_refund_id: notification.merchant_refund_id.clone(),
        connector_transaction_id: notification.transaction_id.clone(),
        merchant_transaction_id: notification.merchant_transaction_id.clone(),
    })
}

/// Event type for the HandleEvent fan-out. Payment-class notifications
/// (RECHARGE, CAPTURE, VOID) all map to payment events because UCS models
/// capture and void as payment-flow operations; REFUND maps to a refund event.
pub(crate) fn event_type(kind: &PingpongNotificationKind) -> EventType {
    match kind {
        PingpongNotificationKind::Payment(n) => match n.status {
            PingpongPaymentStatus::Success => EventType::PaymentIntentSuccess,
            PingpongPaymentStatus::AuthSuccess => {
                EventType::PaymentIntentAuthorizationSuccess
            }
            PingpongPaymentStatus::Failed => EventType::PaymentIntentFailure,
            // CANCEL is a risk-review rejection — terminal failure.
            PingpongPaymentStatus::Cancel => EventType::PaymentIntentCancelled,
            PingpongPaymentStatus::Init
            | PingpongPaymentStatus::Processing
            | PingpongPaymentStatus::Closed
            | PingpongPaymentStatus::Unknown => EventType::PaymentIntentProcessing,
        },
        PingpongNotificationKind::Capture(n) => match n.status {
            PingpongOperationStatus::Success => EventType::PaymentIntentCaptureSuccess,
            PingpongOperationStatus::Failed => EventType::PaymentIntentCaptureFailure,
            PingpongOperationStatus::Processing | PingpongOperationStatus::Unknown => {
                EventType::PaymentIntentProcessing
            }
        },
        PingpongNotificationKind::Void(n) => match n.status {
            PingpongOperationStatus::Success => EventType::PaymentIntentCancelled,
            PingpongOperationStatus::Failed => EventType::PaymentIntentCancelFailure,
            PingpongOperationStatus::Processing | PingpongOperationStatus::Unknown => {
                EventType::PaymentIntentProcessing
            }
        },
        PingpongNotificationKind::Refund(n) => match n.status {
            PingpongOperationStatus::Success => EventType::RefundSuccess,
            PingpongOperationStatus::Failed => EventType::RefundFailure,
            PingpongOperationStatus::Processing | PingpongOperationStatus::Unknown => {
                EventType::RefundProcessing
            }
        },
    }
}

/// A minimal, structurally valid RECHARGE notification used as the connector's
/// webhook field-probe sample (see `sample_webhook_body`).
pub(crate) const SAMPLE_RECHARGE_NOTIFICATION: &[u8] = br#"{
    "accId": "A1",
    "clientId": "C1",
    "code": "000000",
    "description": "Transaction succeeded",
    "sign": "ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789",
    "signType": "SHA256",
    "bizContent": {
        "notifyType": "RECHARGE",
        "status": "SUCCESS",
        "transactionId": "2024050750046460",
        "merchantTransactionId": "PMT-2S7RR3K4LQ1715047351210",
        "amount": "10.00",
        "currency": "USD"
    }
}"#;

/// Verify a notification's `sign` against the webhook secret (the signing salt).
///
/// Same algorithm as every API response: skip `sign`, skip null/blank values,
/// ASCII-sort keys, join `k=v` with `&`, prefix the salt, SHA-256, uppercase
/// hex. The docs say both sides uppercase; the comparison here is
/// case-insensitive and constant-time over the hex digests, so a
/// lowercase-hex sender still verifies.
pub(crate) fn verify_webhook_source(
    request: &RequestDetails,
    connector_webhook_secret: Option<ConnectorWebhookSecrets>,
) -> Result<bool, error_stack::Report<WebhookError>> {
    let secrets = connector_webhook_secret
        .ok_or_else(|| error_stack::report!(WebhookError::WebhookVerificationSecretNotFound))?;

    let envelope: PingpongResponseEnvelope = request
        .body
        .parse_struct("PingpongResponseEnvelope")
        .change_context(WebhookError::WebhookBodyDecodingFailed)?;

    let received_sign = envelope
        .sign
        .clone()
        .ok_or_else(|| error_stack::report!(WebhookError::WebhookSignatureNotFound))?;

    let canonical = build_canonical_string(vec![
        CanonicalParam {
            key: "accId",
            value: envelope.acc_id.clone(),
        },
        CanonicalParam {
            key: "bizContent",
            // The canonical string signs the bizContent exactly as the signer
            // serialized it. The notification signer signs the JSON-stringified
            // bizContent (compact form), so re-serialize the decoded value the
            // same way. Null (absent) is skipped by `build_canonical_string`.
            value: envelope
                .biz_content
                .as_ref()
                .map(|b| serde_json::to_string(&b.0))
                .transpose()
                .change_context(WebhookError::WebhookSourceVerificationFailed)?,
        },
        CanonicalParam {
            key: "clientId",
            value: envelope.client_id.clone(),
        },
        CanonicalParam {
            key: "code",
            value: envelope.code.clone(),
        },
        CanonicalParam {
            key: "description",
            value: envelope.description.clone(),
        },
        CanonicalParam {
            key: "signType",
            value: envelope.sign_type.clone(),
        },
    ]);

    let salt = String::from_utf8(secrets.secret.clone())
        .map_err(|_| {
            error_stack::report!(WebhookError::WebhookVerificationSecretInvalid)
                .attach_printable("PingPong webhook secret must be UTF-8 (the signing salt)")
        })?;

    let expected = super::common::sign_canonical(&salt, &canonical);

    Ok(constant_time_hex_eq(&expected, &received_sign))
}

/// Case-insensitive, constant-time hex comparison. Length differences leak
/// only the length, never the digest.
fn constant_time_hex_eq(expected: &str, received: &str) -> bool {
    if expected.len() != received.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (e, r) in expected.bytes().zip(received.bytes()) {
        // to_ascii_uppercase on both sides makes the comparison
        // case-insensitive; XOR accumulates so no early exit exists.
        diff |= e.to_ascii_uppercase() ^ r.to_ascii_uppercase();
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recharge_notification_classifies_as_payment_success() {
        let classified = classify_notification(SAMPLE_RECHARGE_NOTIFICATION).unwrap();
        let PingpongNotificationKind::Payment(n) = &classified.kind else {
            panic!("expected payment notification");
        };
        assert_eq!(n.notify_type, "RECHARGE");
        assert_eq!(n.status, PingpongPaymentStatus::Success);
        assert_eq!(n.attempt_status(), AttemptStatus::Charged);
        assert_eq!(
            event_type(&classified.kind),
            EventType::PaymentIntentSuccess
        );
        let WebhookResourceReference::Payment(reference) = payment_webhook_reference(n) else {
            panic!("expected payment reference");
        };
        assert_eq!(
            reference.connector_transaction_id.as_deref(),
            Some("2024050750046460")
        );
        assert_eq!(
            reference.merchant_transaction_id.as_deref(),
            Some("PMT-2S7RR3K4LQ1715047351210")
        );
    }

    #[test]
    fn cancel_is_a_terminal_failure_not_a_pending() {
        let body = br#"{
            "code": "000000",
            "bizContent": {
                "notifyType": "RECHARGE",
                "status": "CANCEL",
                "transactionId": "TX1",
                "merchantTransactionId": "ORD1"
            }
        }"#;
        let classified = classify_notification(body).unwrap();
        let PingpongNotificationKind::Payment(n) = &classified.kind else {
            panic!("expected payment notification");
        };
        // CANCEL is a risk-review rejection — never a success, never stuck pending.
        assert_eq!(n.attempt_status(), AttemptStatus::Failure);
        assert_eq!(event_type(&classified.kind), EventType::PaymentIntentCancelled);
    }

    #[test]
    fn auth_success_maps_to_authorized() {
        let body = br#"{
            "code": "000000",
            "bizContent": {
                "notifyType": "RECHARGE",
                "status": "AUTH_SUCCESS",
                "transactionId": "TX1",
                "merchantTransactionId": "ORD1"
            }
        }"#;
        let classified = classify_notification(body).unwrap();
        let PingpongNotificationKind::Payment(n) = &classified.kind else {
            panic!("expected payment notification");
        };
        assert_eq!(n.attempt_status(), AttemptStatus::Authorized);
        assert_eq!(
            event_type(&classified.kind),
            EventType::PaymentIntentAuthorizationSuccess
        );
    }

    #[test]
    fn refund_notification_maps_statuses_and_references() {
        let body = br#"{
            "code": "000000",
            "bizContent": {
                "notifyType": "REFUND",
                "status": "SUCCESS",
                "refundId": "PPREF9",
                "merchantRefundId": "REF1",
                "transactionId": "TX1",
                "merchantTransactionId": "ORD1"
            }
        }"#;
        let classified = classify_notification(body).unwrap();
        let PingpongNotificationKind::Refund(n) = &classified.kind else {
            panic!("expected refund notification");
        };
        assert_eq!(n.refund_status(), RefundStatus::Success);
        assert_eq!(event_type(&classified.kind), EventType::RefundSuccess);
        let WebhookResourceReference::Refund(reference) = refund_webhook_reference(n) else {
            panic!("expected refund reference");
        };
        assert_eq!(reference.connector_refund_id.as_deref(), Some("PPREF9"));
        assert_eq!(reference.merchant_refund_id.as_deref(), Some("REF1"));
        // Parent payment identifiers, not the refund's own.
        assert_eq!(reference.connector_transaction_id.as_deref(), Some("TX1"));
        assert_eq!(reference.merchant_transaction_id.as_deref(), Some("ORD1"));
    }

    #[test]
    fn capture_failure_is_a_leg_failure() {
        let body = br#"{
            "code": "000000",
            "bizContent": {
                "notifyType": "CAPTURE",
                "status": "FAILED",
                "merchantCaptureId": "CAP1",
                "transactionId": "TX1",
                "merchantTransactionId": "ORD1"
            }
        }"#;
        let classified = classify_notification(body).unwrap();
        let PingpongNotificationKind::Capture(n) = &classified.kind else {
            panic!("expected capture notification");
        };
        // Authorization stays live after a failed capture leg.
        assert_eq!(n.attempt_status(), AttemptStatus::CaptureFailed);
        assert_eq!(
            event_type(&classified.kind),
            EventType::PaymentIntentCaptureFailure
        );
    }

    #[test]
    fn void_failure_keeps_the_authorization_live() {
        let body = br#"{
            "code": "000000",
            "bizContent": {
                "notifyType": "VOID",
                "status": "FAILED",
                "merchantVoidId": "VOID1",
                "transactionId": "TX1",
                "merchantTransactionId": "ORD1"
            }
        }"#;
        let classified = classify_notification(body).unwrap();
        let PingpongNotificationKind::Void(n) = &classified.kind else {
            panic!("expected void notification");
        };
        assert_eq!(n.attempt_status(), AttemptStatus::VoidFailed);
        assert_eq!(
            event_type(&classified.kind),
            EventType::PaymentIntentCancelFailure
        );
    }

    /// The vendor's reference implementation string-encodes `bizContent` in
    /// some notification families — both encodings must decode.
    #[test]
    fn string_encoded_biz_content_also_decodes() {
        let body = br#"{
            "code": "000000",
            "bizContent": "{\"notifyType\":\"REFUND\",\"status\":\"SUCCESS\",\"refundId\":\"PPREF9\",\"merchantRefundId\":\"REF1\"}"
        }"#;
        let classified = classify_notification(body).unwrap();
        let PingpongNotificationKind::Refund(n) = &classified.kind else {
            panic!("expected refund notification");
        };
        assert_eq!(n.refund_status(), RefundStatus::Success);
    }

    /// Unmodelled notification types (close-order, subscription, ...) must
    /// fail classification, not silently parse to the wrong shape.
    #[test]
    fn unmodelled_notify_type_is_rejected() {
        let body = br#"{
            "code": "000000",
            "bizContent": {"notifyType": "CLOSE", "status": "SUCCESS"}
        }"#;
        assert!(classify_notification(body).is_err());
    }

    /// A missing `notifyType` must not decode as a payment.
    #[test]
    fn missing_notify_type_is_rejected() {
        let body = br#"{
            "code": "000000",
            "bizContent": {"status": "SUCCESS"}
        }"#;
        assert!(classify_notification(body).is_err());
    }
}
