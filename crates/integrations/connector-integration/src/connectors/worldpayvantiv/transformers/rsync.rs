use super::*;

// Step 109-113: TryFrom for RSync response
impl TryFrom<ResponseRouterData<VantivSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<VantivSyncResponse, Self>) -> Result<Self, Self::Error> {
        let status = match item.response.payment_status {
            PaymentStatus::ProcessedSuccessfully => common_enums::RefundStatus::Success,
            PaymentStatus::TransactionDeclined => common_enums::RefundStatus::Failure,
            PaymentStatus::NotYetProcessed
            | PaymentStatus::StatusUnavailable
            | PaymentStatus::PaymentStatusNotFound => common_enums::RefundStatus::Pending,
        };

        let refunds_response = RefundsResponseData {
            connector_refund_id: item
                .response
                .payment_id
                .map(|id| id.to_string())
                .unwrap_or_else(|| "unknown".to_string()),
            refund_status: status,
            status_code: item.http_code,
            acquirer_reference_number: None,
        };

        Ok(Self {
            resource_common_data: RefundFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            response: Ok(refunds_response),
            ..item.router_data
        })
    }
}
