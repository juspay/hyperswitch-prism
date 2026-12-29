use super::*;

// ===== REFUND SYNC (RSync) FLOW STRUCTURES =====

// Empty request structure for GET-based refund sync
#[derive(Debug, Serialize)]
pub struct NexixpayRefundSyncRequest;

impl TryFrom<&RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>>
    for NexixpayRefundSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        _item: &RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
    ) -> Result<Self, Self::Error> {
        // Empty request for GET-based sync - connector_refund_id extracted from URL
        Ok(Self)
    }
}

// Refund-specific operation result status enum
// CRITICAL: Separate from payment status - matches Hyperswitch implementation
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NexixpayRefundResultStatus {
    Pending,
    Voided,
    Refunded,
    Failed,
    Executed,
    /// An operationResult this connector does not know; never terminal.
    #[serde(other)]
    Unknown,
}

// RSync response structure - single operation object
// CRITICAL: GET /operations/{connector_refund_id} returns a single operation, not an order with operations array
// Only operationId and operationResult are read; orderId and operationType are optional so a
// response omitting them still resolves the refund (Hyperswitch NexixpayRSyncResponse parity).
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NexixpayRSyncResponse {
    pub order_id: Option<String>,
    pub operation_id: String,
    pub operation_result: NexixpayRefundResultStatus,
    pub operation_type: Option<NexixpayOperationType>,
}

/// Maps Nexi refund `operationResult` onto the refund status (Hyperswitch
/// `get_refund_status`). An unknown value retains the previous status.
pub fn get_refund_status(
    status: NexixpayRefundResultStatus,
    prev_status: RefundStatus,
) -> RefundStatus {
    match status {
        // spec: ## Status Mappings (PENDING -> refund Pending)
        NexixpayRefundResultStatus::Pending => RefundStatus::Pending,
        // spec: ## Status Mappings (VOIDED -> refund Success)
        NexixpayRefundResultStatus::Voided => RefundStatus::Success,
        // spec: ## Status Mappings (REFUNDED -> refund Success)
        NexixpayRefundResultStatus::Refunded => RefundStatus::Success,
        // spec: ## Status Mappings (FAILED -> refund Failure)
        NexixpayRefundResultStatus::Failed => RefundStatus::Failure,
        // spec: ## Status Mappings (EXECUTED -> refund Success)
        NexixpayRefundResultStatus::Executed => RefundStatus::Success,
        // spec: ## Status Mappings ((unknown) retain previous status)
        NexixpayRefundResultStatus::Unknown => prev_status,
    }
}

// Response transformer implementation for RSync
impl TryFrom<ResponseRouterData<NexixpayRSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<NexixpayRSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // CRITICAL: Map operation result to refund status using From trait
        // This addresses reviewer feedback:
        // - Checks operation_result status (Voided, Refunded, Executed, Pending, Failed)
        // - Does NOT assume success without checking detailed response
        let refund_status = get_refund_status(
            item.response.operation_result,
            item.router_data.request.refund_status,
        );

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: item.response.operation_id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
}
