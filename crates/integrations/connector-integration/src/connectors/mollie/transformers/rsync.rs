use super::*;

// Response transformer for RSync flow - reuses MollieRefundResponse
impl TryFrom<ResponseRouterData<MollieRefundResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<MollieRefundResponse, Self>) -> Result<Self, Self::Error> {
        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: item.response.id.clone(),
                refund_status: item.response.status.to_refund_status(),
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
}
pub type MollieRSyncResponse = MollieRefundResponse;

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Mollie<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Mollie),
    flow: RSync,
    source: MollieRefundStatus,
    mapping: |_status| {
        MollieRefundStatus::Queued | MollieRefundStatus::Pending | MollieRefundStatus::Processing => non_terminal(Pending),
        MollieRefundStatus::Refunded => success(Success),
        MollieRefundStatus::Failed | MollieRefundStatus::Canceled => failure(Failure),
    },
    runtime: {
        request: RefundSyncData,
        response: MollieRefundResponse,
        source: |_common, _request, response, _http_status_code| Ok(response.status.clone()),
    },
}
