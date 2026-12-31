use super::*;

domain_types::impl_refund_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Payload<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Payload),
    flow: RSync,
    source: responses::RefundStatus,
    mapping: |_status| {
        responses::RefundStatus::Declined => failure(Failure),
        responses::RefundStatus::Processed => success(Success),
        responses::RefundStatus::Processing => non_terminal(Pending),
        responses::RefundStatus::Rejected => failure(Failure),
    },
    runtime: {
        request: RefundSyncData,
        response: PayloadRefundResponse,
        source: |_resource_common_data, _request, response, _http_status_code| {
            Ok(response.status)
        },
    },
}

// RSync response
impl TryFrom<ResponseRouterData<PayloadRefundResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = ResponseError;

    fn try_from(
        item: ResponseRouterData<PayloadRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: item.response.transaction_id.to_string(),
                refund_status: enums::RefundStatus::from(item.response.status),
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
}
