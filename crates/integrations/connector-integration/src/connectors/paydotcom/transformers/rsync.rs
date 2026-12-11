use super::*;

/// RSync reuses the Refund object returned by `POST /v1/refunds`.
pub type PaydotcomRefundSyncResponse = PaydotcomRefundResponse;

impl TryFrom<ResponseRouterData<PaydotcomRefundResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PaydotcomRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let refund_status = RefundStatus::from(item.response.status);
        let response = match refund_status {
            RefundStatus::Failure => Err(item.response.in_band_error(item.http_code)),
            _ => Ok(RefundsResponseData {
                connector_refund_id: item.response.id.clone(),
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
        };

        Ok(Self {
            response,
            ..item.router_data
        })
    }
}
