use super::*;

/// The v1 signature preimage fields. `orderStatus` and `eventType` stay the raw wire strings:
/// Noon signs the values exactly as sent (case-sensitive), so they must not be re-rendered
/// from a parsed enum.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonWebhookBody {
    pub order_id: u64,
    pub order_status: String,
    pub event_type: String,
    pub event_id: String,
    pub time_stamp: String,
}

#[derive(Debug, Deserialize)]
pub struct NoonWebhookSignature {
    pub signature: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonWebhookEvent {
    pub order_status: NoonPaymentStatus,
    pub event_type: NoonWebhookEventTypes,
}
