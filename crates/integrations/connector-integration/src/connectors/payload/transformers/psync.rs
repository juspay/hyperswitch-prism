use super::*;

// PSync response
impl TryFrom<ResponseRouterData<PayloadPaymentsResponse, Self>>
    for RouterDataV2<
        domain_types::connector_flow::PSync,
        PaymentFlowData,
        domain_types::connector_types::PaymentsSyncData,
        PaymentsResponseData,
    >
{
    type Error = ResponseError;

    fn try_from(
        item: ResponseRouterData<PayloadPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Ok(handle_payment_response(
            item.response,
            item.router_data,
            item.http_code,
            false,
        ))
    }
}
