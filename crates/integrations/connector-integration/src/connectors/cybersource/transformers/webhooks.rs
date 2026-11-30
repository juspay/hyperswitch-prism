use error_stack::ResultExt;
use hyperswitch_masking::Secret;
use serde::Deserialize;

use super::*;

// Cybersource webhook notifications (product `payments`).
// Envelope: https://developer.cybersource.com/docs/cybs/en-us/webhooks/implementation/all/rest/webhooks/wh-fg-notification-format.html
// Event list: https://developer.cybersource.com/docs/cybs/en-us/webhooks/implementation/all/rest/webhooks/wh-fg-intro/wh-fg-product-event-types.html
// Signature scheme: https://developer.cybersource.com/docs/cybs/en-us/webhooks/implementation/all/rest/webhooks/wh-fg-key-dig-sig-intro.html

/// Name of the header that carries the notification signature.
pub const CYBERSOURCE_WEBHOOK_SIGNATURE_HEADER: &str = "v-c-signature";

/// `eventType` of a notification. Only the `payments` product events that describe a payment
/// or a refund are mapped; every other value (credits, token management, Decision Manager, ...)
/// deserializes to `Unknown` and is refused.
/// https://developer.cybersource.com/docs/cybs/en-us/webhooks/implementation/all/rest/webhooks/wh-fg-intro/wh-fg-product-event-types.html
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum CybersourceWebhookEventType {
    #[serde(rename = "payments.authorization.status.accepted")]
    AuthorizationAccepted,
    #[serde(rename = "payments.authorization.status.rejected")]
    AuthorizationRejected,
    #[serde(rename = "payments.authorization.status.reviewed")]
    AuthorizationReviewed,
    #[serde(rename = "payments.authorization.status.partiallyApproved")]
    AuthorizationPartiallyApproved,
    #[serde(rename = "payments.capture.status.accepted")]
    CaptureAccepted,
    #[serde(rename = "payments.capture.status.updated")]
    CaptureUpdated,
    #[serde(rename = "payments.void.status.accepted")]
    VoidAccepted,
    #[serde(rename = "payments.void.status.rejected")]
    VoidRejected,
    #[serde(rename = "payments.reversal.status.accepted")]
    ReversalAccepted,
    #[serde(rename = "payments.reversal.status.rejected")]
    ReversalRejected,
    #[serde(rename = "payments.refund.status.accepted")]
    RefundAccepted,
    #[serde(rename = "payments.refund.status.updated")]
    RefundUpdated,
    #[serde(other)]
    Unknown,
}

impl CybersourceWebhookEventType {
    /// Whether the event describes an authorization, capture, void, or reversal. Refunds and
    /// unknown product events are not payment events. Needs no payment context, so the stateless
    /// `ParseEvent` path classifies an event with it.
    /// https://developer.cybersource.com/docs/cybs/en-us/webhooks/implementation/all/rest/webhooks/wh-fg-intro/wh-fg-product-event-types.html
    pub fn is_payment_event(self) -> bool {
        match self {
            Self::AuthorizationAccepted
            | Self::AuthorizationRejected
            | Self::AuthorizationReviewed
            | Self::AuthorizationPartiallyApproved
            | Self::CaptureAccepted
            | Self::CaptureUpdated
            | Self::VoidAccepted
            | Self::VoidRejected
            | Self::ReversalAccepted
            | Self::ReversalRejected => true,
            Self::RefundAccepted | Self::RefundUpdated | Self::Unknown => false,
        }
    }

    /// Payment status carried by the event; `None` for refund events and unsupported events.
    /// An accepted authorization is `Authorized`, `Charged` for a sale; an accepted capture is
    /// `PENDING` at Cybersource whatever the capture method, and becomes `Charged` only with
    /// `payments.capture.status.updated` (`PENDING` to `BATCHED`). A partial approval stays
    /// `Pending`, as `PARTIAL_AUTHORIZED` does on the payment responses.
    /// https://developer.cybersource.com/docs/cybs/en-us/webhooks/implementation/all/rest/webhooks/wh-fg-intro/wh-fg-product-event-types.html
    ///
    /// `payments.authorization.status.accepted` does not say whether the payment was a sale
    /// (capture bundled with the authorization) or an authorization only, so it is read together
    /// with the payment's capture method, exactly as `map_cybersource_attempt_status` reads
    /// `AUTHORIZED` on Authorize / PSync: a payment context without a capture method is a sale,
    /// because that is what the Authorize request sent for it (`capture: true` when the capture
    /// method is absent). With no payment context at all the event is refused. Every other
    /// event has one status and needs no context.
    pub fn payment_status(
        self,
        event_context: Option<&domain_types::connector_types::EventContext>,
    ) -> Result<
        Option<common_enums::AttemptStatus>,
        error_stack::Report<domain_types::errors::WebhookError>,
    > {
        // `true` = the payment is a sale (capture bundled with the authorization).
        let is_sale = || match event_context.map(|context| context.capture_method) {
            Some(Some(common_enums::CaptureMethod::Automatic) | None) => Ok(true),
            Some(Some(
                common_enums::CaptureMethod::Manual
                | common_enums::CaptureMethod::ManualMultiple
                | common_enums::CaptureMethod::Scheduled
                | common_enums::CaptureMethod::SequentialAutomatic,
            )) => Ok(false),
            None => Err(error_stack::report!(
                domain_types::errors::WebhookError::WebhookMissingRequiredContext {
                    field: "capture_method",
                    origin: "payment authorize",
                }
            )),
        };
        Ok(match self {
            Self::AuthorizationAccepted => Some(if is_sale()? {
                common_enums::AttemptStatus::Charged
            } else {
                common_enums::AttemptStatus::Authorized
            }),
            Self::AuthorizationRejected => Some(common_enums::AttemptStatus::Failure),
            Self::AuthorizationReviewed
            | Self::AuthorizationPartiallyApproved
            | Self::CaptureAccepted => Some(common_enums::AttemptStatus::Pending),
            Self::CaptureUpdated => Some(common_enums::AttemptStatus::Charged),
            Self::VoidAccepted | Self::ReversalAccepted => {
                Some(common_enums::AttemptStatus::Voided)
            }
            Self::VoidRejected | Self::ReversalRejected => {
                Some(common_enums::AttemptStatus::VoidFailed)
            }
            Self::RefundAccepted | Self::RefundUpdated | Self::Unknown => None,
        })
    }

    /// Refund status carried by the event; `None` for payment events and unsupported events.
    /// `payments.refund.status.accepted` is `PENDING`, `payments.refund.status.updated` is the
    /// move to `BATCHED`.
    /// https://developer.cybersource.com/docs/cybs/en-us/webhooks/implementation/all/rest/webhooks/wh-fg-intro/wh-fg-product-event-types.html
    pub fn refund_status(self) -> Option<common_enums::RefundStatus> {
        match self {
            Self::RefundAccepted => Some(common_enums::RefundStatus::Pending),
            Self::RefundUpdated => Some(common_enums::RefundStatus::Success),
            Self::AuthorizationAccepted
            | Self::AuthorizationRejected
            | Self::AuthorizationReviewed
            | Self::AuthorizationPartiallyApproved
            | Self::CaptureAccepted
            | Self::CaptureUpdated
            | Self::VoidAccepted
            | Self::VoidRejected
            | Self::ReversalAccepted
            | Self::ReversalRejected
            | Self::Unknown => None,
        }
    }
}

impl TryFrom<CybersourceWebhookEventType> for domain_types::connector_types::EventType {
    type Error = error_stack::Report<domain_types::errors::WebhookError>;

    /// https://developer.cybersource.com/docs/cybs/en-us/webhooks/implementation/all/rest/webhooks/wh-fg-intro/wh-fg-product-event-types.html
    fn try_from(event_type: CybersourceWebhookEventType) -> Result<Self, Self::Error> {
        match event_type {
            CybersourceWebhookEventType::AuthorizationAccepted => {
                Ok(Self::PaymentIntentAuthorizationSuccess)
            }
            CybersourceWebhookEventType::AuthorizationRejected => Ok(Self::PaymentIntentFailure),
            CybersourceWebhookEventType::AuthorizationReviewed
            | CybersourceWebhookEventType::AuthorizationPartiallyApproved
            | CybersourceWebhookEventType::CaptureAccepted => Ok(Self::PaymentIntentProcessing),
            CybersourceWebhookEventType::CaptureUpdated => Ok(Self::PaymentIntentCaptureSuccess),
            CybersourceWebhookEventType::VoidAccepted
            | CybersourceWebhookEventType::ReversalAccepted => Ok(Self::PaymentIntentCancelled),
            CybersourceWebhookEventType::VoidRejected
            | CybersourceWebhookEventType::ReversalRejected => Ok(Self::PaymentIntentCancelFailure),
            CybersourceWebhookEventType::RefundAccepted => Ok(Self::RefundProcessing),
            CybersourceWebhookEventType::RefundUpdated => Ok(Self::RefundSuccess),
            // No status is derived from an event this connector does not map.
            CybersourceWebhookEventType::Unknown => Err(error_stack::report!(
                domain_types::errors::WebhookError::WebhookEventTypeNotFound
            ))
            .attach_printable("Cybersource webhook: unsupported eventType"),
        }
    }
}

/// Notification envelope. Only a plaintext JSON body is readable: a message-level encrypted
/// (JWE) notification does not deserialize into this shape and is refused.
/// LIMITATION: Cybersource documents payments.* notifications as message-level encrypted;
/// until decryption is implemented (plan UD-01 / C-01) such a notification is refused, never parsed.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceWebhookBody {
    pub event_type: CybersourceWebhookEventType,
    pub payload: Option<CybersourceWebhookPayload>,
    pub webhook_id: Option<String>,
    pub organization_id: Option<Secret<String>>,
    pub transaction_trace_id: Option<String>,
    pub event_date: Option<String>,
    pub retry_number: Option<i32>,
    pub request_type: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceWebhookPayload {
    pub data: Option<CybersourceWebhookPayloadData>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceWebhookPayloadData {
    pub id: Option<String>,
    pub client_reference_information: Option<ClientReferenceInformation>,
}

impl CybersourceWebhookBody {
    /// The object the notification is about: `payload.data.id`, the only payload shape the
    /// documentation publishes (the `payments.*` payload schema itself is undocumented).
    /// The plaintext fixtures assume every mapped authorization, capture, void, reversal, and
    /// refund event carries this field; live encrypted notifications have not verified that
    /// assumption. An absent or empty id is an error, never a default.
    pub fn object_reference_id(
        &self,
    ) -> Result<String, error_stack::Report<domain_types::errors::WebhookError>> {
        self.payload
            .as_ref()
            .and_then(|payload| payload.data.as_ref())
            .and_then(|data| data.id.as_ref())
            .map(|id| id.trim().to_owned())
            .filter(|id| !id.is_empty())
            .ok_or_else(|| {
                error_stack::report!(domain_types::errors::WebhookError::WebhookReferenceIdNotFound)
            })
            .attach_printable("Cybersource webhook: payload.data.id is absent or empty")
    }

    /// Caller-assigned payment-attempt or refund id, when Cybersource echoes the request's
    /// `clientReferenceInformation.code` in the event data. A blank value is treated as absent.
    pub fn merchant_reference_id(&self) -> Option<String> {
        self.payload
            .as_ref()
            .and_then(|payload| payload.data.as_ref())
            .and_then(|data| data.client_reference_information.as_ref())
            .and_then(|reference| reference.code.as_deref())
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
    }
}

/// Parsed `v-c-signature` header: `t=<timestamp>;keyId=<key id>;sig=<Base64 HMAC-SHA256>`.
#[derive(Debug)]
pub struct CybersourceWebhookSignature {
    pub timestamp: String,
    /// Parsed for completeness. UCS accepts one configured webhook key and has no key registry,
    /// so verification uses that key rather than selecting a secret by this untrusted header.
    pub key_id: Option<String>,
    pub signature: String,
}

/// Splits the `v-c-signature` header on `;` into its `t`, `keyId` and `sig` parameters.
/// Each parameter is split on its first `=` only, because the Base64 `sig` may end in `=`.
/// https://developer.cybersource.com/docs/cybs/en-us/webhooks/implementation/all/rest/webhooks/wh-fg-key-dig-sig-intro.html
pub fn parse_cybersource_webhook_signature(
    header: &str,
) -> Result<CybersourceWebhookSignature, error_stack::Report<domain_types::errors::WebhookError>> {
    let mut timestamp = None;
    let mut key_id = None;
    let mut signature = None;

    for parameter in header.split(';') {
        if let Some((name, value)) = parameter.trim().split_once('=') {
            let value = value.trim();
            if value.is_empty() {
                continue;
            }
            match name.trim() {
                "t" => timestamp = Some(value.to_string()),
                "keyId" => key_id = Some(value.to_string()),
                "sig" => signature = Some(value.to_string()),
                // Parameters this connector does not use are ignored.
                _ => {}
            }
        }
    }

    match (timestamp, signature) {
        (Some(timestamp), Some(signature)) => Ok(CybersourceWebhookSignature {
            timestamp,
            key_id,
            signature,
        }),
        (None, _) | (_, None) => Err(error_stack::report!(
            domain_types::errors::WebhookError::WebhookSignatureNotFound
        ))
        .attach_printable("Cybersource webhook: v-c-signature header has no `t` or no `sig`"),
    }
}
