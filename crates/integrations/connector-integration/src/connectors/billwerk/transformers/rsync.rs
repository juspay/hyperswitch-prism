use super::*;

pub type BillwerkRSyncResponse = RefundResponse;

impl TryFrom<ResponseRouterData<RefundResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<RefundResponse, Self>) -> Result<Self, Self::Error> {
        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: item.response.id.to_string(),
                refund_status: common_enums::RefundStatus::from(item.response.state),
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
}

domain_types::impl_refund_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: crate::connectors::billwerk::Billwerk<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Billwerk),
    flow: RSync,
    source: RefundState,
    mapping: |_status| {
        RefundState::Refunded => success(Success),
        RefundState::Failed => failure(Failure),
        RefundState::Processing => non_terminal(Pending),
    },
    runtime: {
        request: RefundSyncData,
        response: BillwerkRSyncResponse,
        source: |_common_data, _request, response, _http_status_code| { Ok(response.state.clone()) },
    },
}
