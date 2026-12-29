use super::*;

/// PSync reads back whichever of the two the id prefix pointed at.
pub type PaydotcomPSyncResponse = PaydotcomPaymentsResponse;

impl TryFrom<ResponseRouterData<PaydotcomPaymentsResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PaydotcomPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let status = item.response.attempt_status();
        let response = match status {
            AttemptStatus::Failure => Err(item.response.in_band_error(item.http_code, status)),
            _ => Ok(item.response.transaction_response(item.http_code)),
        };

        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
