use super::*;

pub type MultisafepayRefundSyncResponse = MultisafepayRefundResponse;

// Refund Sync Response - Uses MultisafepayRefundResponse
impl TryFrom<ResponseRouterData<MultisafepayRefundResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<MultisafepayRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let refund_status = if item.response.success {
            MultisafepayRefundStatus::Succeeded
        } else {
            MultisafepayRefundStatus::Failed
        };

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: item.response.data.refund_id.to_string(),
                refund_status: refund_status.into(),
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
}
