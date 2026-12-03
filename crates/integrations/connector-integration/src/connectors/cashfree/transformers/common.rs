use super::*;

/// Cashfree V3 refund create/sync response — `CashfreeV2ValidRefundResponse`
#[derive(Debug, Serialize, Deserialize)]
pub struct CashfreeRefundResponse {
    pub cf_refund_id: String,
    pub refund_id: String,
    pub refund_status: String,
    pub refund_amount: Option<f64>,
    pub failure_reason: Option<String>,
    pub order_id: Option<String>,
    pub refund_note: Option<String>,
}
