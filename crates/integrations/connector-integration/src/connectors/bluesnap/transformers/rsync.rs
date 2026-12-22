use super::*;

impl TryFrom<ResponseRouterData<BluesnapRefundSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<BluesnapRefundSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let refund_status = match item.response.processing_info.processing_status {
            BluesnapProcessingStatus::Success => common_enums::RefundStatus::Success,
            BluesnapProcessingStatus::Pending | BluesnapProcessingStatus::PendingMerchantReview => {
                common_enums::RefundStatus::Pending
            }
            BluesnapProcessingStatus::Fail => common_enums::RefundStatus::Failure,
        };

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: item.response.transaction_id.clone(),
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
}
