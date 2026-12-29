use super::*;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PaysafeWebhookBody {
    pub payload: PaysafeWebhookPayload,
    pub event_type: PaysafeWebhookEventType,
    pub attempt_number: Option<u8>,
    pub resource_id: Option<String>,
    pub event_date: Option<String>,
    pub links: Option<Vec<PaysafeWebhookLink>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PaysafeWebhookEventType {
    PaymentHandleInitiated,
    PaymentHandleProcessing,
    PaymentHandlePayable,
    PaymentHandleCompleted,
    PaymentHandleExpired,
    PaymentHandleErrored,
    PaymentHandleFailed,
    SaCreditReceived,
    SaCreditPending,
    SaCreditProcessing,
    SaCreditHeld,
    SaCreditCancelled,
    SaCreditCompleted,
    SaCreditFailed,
    SaCreditErrored,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PaysafeWebhookPayload {
    pub account_id: Secret<String>,
    pub id: Option<String>,
    pub merchant_ref_num: Option<String>,
    pub payment_handle_token: Option<String>,
    pub amount: MinorUnit,
    pub currency_code: enums::Currency,
    pub status_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PaysafeWebhookLink {
    pub rel: Option<String>,
    pub href: Option<String>,
}

pub fn get_paysafe_webhook_event(event_type: &PaysafeWebhookEventType) -> EventType {
    match event_type {
        PaysafeWebhookEventType::PaymentHandleInitiated
        | PaysafeWebhookEventType::PaymentHandleProcessing
        | PaysafeWebhookEventType::PaymentHandlePayable => EventType::PayoutCreated,

        PaysafeWebhookEventType::PaymentHandleExpired
        | PaysafeWebhookEventType::PaymentHandleErrored
        | PaysafeWebhookEventType::PaymentHandleFailed => EventType::PayoutFailure,

        PaysafeWebhookEventType::SaCreditReceived
        | PaysafeWebhookEventType::SaCreditPending
        | PaysafeWebhookEventType::SaCreditProcessing
        | PaysafeWebhookEventType::SaCreditHeld => EventType::PayoutProcessing,

        PaysafeWebhookEventType::SaCreditCancelled => EventType::PayoutCancelled,

        PaysafeWebhookEventType::PaymentHandleCompleted
        | PaysafeWebhookEventType::SaCreditCompleted => EventType::PayoutSuccess,

        PaysafeWebhookEventType::SaCreditFailed | PaysafeWebhookEventType::SaCreditErrored => {
            EventType::PayoutFailure
        }

        PaysafeWebhookEventType::Unknown => EventType::IncomingWebhookEventUnspecified,
    }
}

pub fn get_paysafe_payout_webhook_status(
    event_type: &PaysafeWebhookEventType,
) -> enums::PayoutStatus {
    match event_type {
        PaysafeWebhookEventType::PaymentHandleInitiated
        | PaysafeWebhookEventType::PaymentHandleProcessing => enums::PayoutStatus::Initiated,

        PaysafeWebhookEventType::PaymentHandlePayable => enums::PayoutStatus::RequiresFulfillment,

        PaysafeWebhookEventType::PaymentHandleExpired
        | PaysafeWebhookEventType::PaymentHandleErrored
        | PaysafeWebhookEventType::PaymentHandleFailed
        | PaysafeWebhookEventType::SaCreditFailed
        | PaysafeWebhookEventType::SaCreditErrored => enums::PayoutStatus::Failure,

        PaysafeWebhookEventType::SaCreditReceived
        | PaysafeWebhookEventType::SaCreditPending
        | PaysafeWebhookEventType::SaCreditProcessing
        | PaysafeWebhookEventType::SaCreditHeld => enums::PayoutStatus::Pending,

        PaysafeWebhookEventType::SaCreditCancelled => enums::PayoutStatus::Cancelled,

        PaysafeWebhookEventType::PaymentHandleCompleted
        | PaysafeWebhookEventType::SaCreditCompleted => enums::PayoutStatus::Success,

        PaysafeWebhookEventType::Unknown => enums::PayoutStatus::Pending,
    }
}
