use super::*;

// Distinct identifiers per flow so the macro generates unique `*Templating`
// marker types; all resolve to the same concrete response struct, so the
// `TryFrom<ResponseRouterData<HyperswitchPaymentsResponse, _>>` impls apply.
pub type HyperswitchPSyncResponse = HyperswitchPaymentsResponse;

impl<F> TryFrom<ResponseRouterData<HyperswitchPaymentsResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<HyperswitchPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;
        let is_auto_capture = !matches!(
            router_data.request.capture_method,
            Some(common_enums::CaptureMethod::Manual)
        );
        let status = map_intent_status(&response.status, is_auto_capture);
        let payment_response = build_payments_response(response, http_code, status);
        Ok(Self {
            response: payment_response,
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}
