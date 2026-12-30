use super::*;

pub type FiservemeaRefundSyncResponse = FiservemeaPaymentsResponse;

impl TryFrom<ResponseRouterData<FiservemeaPaymentsResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<FiservemeaPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // Map transaction status using status/result fields
        let refund_status = map_refund_status(
            item.response.transaction_status.clone(),
            item.response.transaction_result.clone(),
        );

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: item.response.ipg_transaction_id.clone(),
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
}
