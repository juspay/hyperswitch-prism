use domain_types::{connector_flow::PSync, connector_types::PaymentsSyncData};

use super::*;

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Payload<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Payload),
    flow: PSync,
    source: responses::PayloadPaymentStatus,
    mapping: |_status| {
        responses::PayloadPaymentStatus::Authorized => non_terminal(Authorized),
        responses::PayloadPaymentStatus::Declined => failure(Failure),
        responses::PayloadPaymentStatus::Processed => success(Charged),
        responses::PayloadPaymentStatus::Processing => non_terminal(Pending),
        responses::PayloadPaymentStatus::Rejected => failure(Failure),
        responses::PayloadPaymentStatus::Voided => success(Voided),
    },
    runtime: {
        request: PaymentsSyncData,
        response: PayloadPaymentsResponse,
        source: |_resource_common_data, _request, response, _http_status_code| {
            let PayloadPaymentsResponse::PayloadCardsResponse(data) = response;
            Ok(data.status)
        },
    },
}

// PSync response
impl TryFrom<ResponseRouterData<PayloadPaymentsResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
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
