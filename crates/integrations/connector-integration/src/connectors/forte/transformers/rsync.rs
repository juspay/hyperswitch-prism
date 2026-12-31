use super::*;
use domain_types::connector_flow::RSync;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RefundSyncResponse {
    status: RefundStatus,
    transaction_id: String,
}

impl<F> TryFrom<ResponseRouterData<RefundSyncResponse, Self>>
    for RouterDataV2<F, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<RefundSyncResponse, Self>) -> Result<Self, Self::Error> {
        Ok(Self {
            resource_common_data: RefundFlowData {
                status: enums::RefundStatus::from(item.response.status.clone()),
                ..item.router_data.resource_common_data
            },
            response: Ok(RefundsResponseData {
                connector_refund_id: item.response.transaction_id,
                refund_status: enums::RefundStatus::from(item.response.status),
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
}

domain_types::impl_refund_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: crate::connectors::forte::Forte<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Forte),
    flow: RSync,
    source: RefundStatus,
    mapping: |_status| {
        RefundStatus::Complete => success(Success),
        RefundStatus::Failed => failure(Failure),
        RefundStatus::Ready => non_terminal(Pending),
    },
    runtime: {
        request: RefundSyncData,
        response: RefundSyncResponse,
        source: |_resource_common_data, _request, response, _http_status_code| {
            Ok(response.status.clone())
        },
    },
}
