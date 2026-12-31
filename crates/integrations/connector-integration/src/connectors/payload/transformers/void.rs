use super::*;

// Void request
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PayloadRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for PayloadVoidRequest
{
    type Error = Error;

    fn try_from(
        _item: PayloadRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            status: responses::PayloadPaymentStatus::Voided,
        })
    }
}

// Void response
domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Payload<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Payload),
    flow: Void,
    source: responses::PayloadPaymentStatus,
    mapping: |_status| {
        responses::PayloadPaymentStatus::Voided => success(Voided),
        responses::PayloadPaymentStatus::Processing => non_terminal(Pending),
        responses::PayloadPaymentStatus::Processed => failure(VoidFailed),
        responses::PayloadPaymentStatus::Authorized => non_terminal(Pending),
        responses::PayloadPaymentStatus::Declined | responses::PayloadPaymentStatus::Rejected => failure(Failure),
    },
    runtime: {
        request: PaymentVoidData,
        response: PayloadPaymentsResponse,
        source: |_common, _request, response, _http_status_code| {
            let PayloadPaymentsResponse::PayloadCardsResponse(data) = response;
            Ok(data.status)
        },
    },
}

impl TryFrom<ResponseRouterData<PayloadPaymentsResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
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
