use super::*;

#[derive(Debug, Deserialize, Serialize)]
pub struct HyperpgRefundSyncResponse {
    pub order_id: String,
    pub txn_id: Option<String>,
    pub refunded: bool,
    pub amount_refunded: FloatMajorUnit,
    pub refunds: Option<Vec<HyperpgRefundItem>>,
}

impl TryFrom<ResponseRouterData<HyperpgRefundSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<HyperpgRefundSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;

        let refund_previous_status = item.router_data.resource_common_data.status;

        let refund_status = response
            .refunds
            .as_ref()
            .and_then(|refunds| refunds.first())
            .map(|refund| RefundStatus::from(&refund.status))
            .unwrap_or(refund_previous_status);

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: response.order_id.clone(),
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            resource_common_data: RefundFlowData {
                status: refund_status,
                ..item.router_data.resource_common_data.clone()
            },
            ..item.router_data
        })
    }
}
