use super::*;

impl TryFrom<ResponseRouterData<responses::PeachpaymentsRefundSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<responses::PeachpaymentsRefundSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let refund_status = item.response.transaction_result.into();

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
