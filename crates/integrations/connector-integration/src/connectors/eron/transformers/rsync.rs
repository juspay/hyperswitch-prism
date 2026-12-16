use super::*;

// =============================================================================
// RSYNC — GET /v3/refunds/{refund_id}
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, strum::Display)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
pub enum EronRefundSyncStatus {
    Pending,
    IncorrectDetails,
    Delivered,
    Completed,
    Rejected,
    Cancelled,
    /// The refund-status response is documented as extensible. A refund already
    /// exists at this point, so an unannounced status must not break the poll.
    #[serde(other)]
    Unknown,
}

impl From<EronRefundSyncStatus> for common_enums::RefundStatus {
    fn from(status: EronRefundSyncStatus) -> Self {
        match status {
            EronRefundSyncStatus::Pending => Self::Pending,
            // NOT Pending: "more information is needed" does not resolve on its
            // own, it waits on a human, and `ManualReview` is the status that
            // says so. Hyperswitch's refund process tracker treats Pending and
            // ManualReview identically, so nothing is lost by being precise.
            //
            // It is also a canary. This integration sends no `bank_account`
            // because refunds are only supported for WebPay, a credit-card
            // method; if that assumption is wrong, this is the status that says
            // so.
            EronRefundSyncStatus::IncorrectDetails => Self::ManualReview,
            // TRAP: reads terminal, is not. DELIVERED means the refund has been
            // handed to the bank and can no longer be cancelled — that is a
            // statement about *our* control over it, not about the outcome. The
            // bank can still bounce it to REJECTED. Mapping it to Success would
            // tell the merchant the money is back before it is.
            EronRefundSyncStatus::Delivered => Self::Pending,
            EronRefundSyncStatus::Completed => Self::Success,
            EronRefundSyncStatus::Rejected => Self::Failure,
            // `RefundStatus` has no Cancelled variant. NOT `TransactionFailure`,
            // which asserts the underlying payment failed: the payment was fine,
            // the refund was withdrawn.
            EronRefundSyncStatus::Cancelled => Self::Failure,
            // Never invent a terminal state. NOT `RefundStatus::Unknown` — that
            // maps to the proto's Unspecified, on which Hyperswitch falls back
            // to the previously stored status, which is silently misleading.
            EronRefundSyncStatus::Unknown => Self::Pending,
        }
    }
}

/// `200` from `GET /v3/refunds/{refund_id}`.
///
/// `status` is the only field this flow needs and the only one treated as
/// required; the documentation states the response is extensible, so unknown
/// members are ignored. Note there is **no `refund_id` in the body** — the id
/// the poll was issued against is echoed back from the request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EronRefundSyncResponse {
    pub status: EronRefundSyncStatus,
    pub deposit_id: Option<i64>,
    pub merchant_invoice_id: Option<String>,
    pub amount: Option<FloatMajorUnit>,
}

impl TryFrom<ResponseRouterData<EronRefundSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<EronRefundSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let raw_status = response.status.to_string();
        let refund_status = common_enums::RefundStatus::from(response.status);

        // The response body carries no refund id, so the one the request was
        // built from is the id. Cloned before the `..item.router_data` struct
        // update below moves the router data.
        let connector_refund_id = item.router_data.request.connector_refund_id.clone();

        Ok(Self {
            resource_common_data: RefundFlowData {
                status: refund_status,
                raw_connector_status: Some(RawConnectorStatus {
                    code: Some(raw_status.clone()),
                    message: Some(raw_status),
                    reason: None,
                }),
                ..item.router_data.resource_common_data
            },
            response: Ok(RefundsResponseData {
                connector_refund_id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
}
