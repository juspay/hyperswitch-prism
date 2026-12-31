use super::*;

// ===== REFUND SYNC STRUCTURES =====

// Empty request structure for GET-based refund status lookup
// Using empty struct {} instead of unit struct to serialize to {} instead of null
#[derive(Debug, Serialize)]
pub struct CeleroRefundSyncRequest {}

// Refund sync uses the same response structure as refund execute
// Both just check top-level API status, not transaction details
pub type CeleroRefundSyncResponse = CeleroRefundResponse;

// ===== REFUND SYNC TRANSFORMATIONS =====

// Bridge implementation for macro compatibility
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::super::CeleroRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for CeleroRefundSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        _item: super::super::CeleroRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self {})
    }
}

// Response transformation for RSync - matches hyperswitch implementation
impl TryFrom<ResponseRouterData<CeleroRefundSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<CeleroRefundSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        let router_data = &item.router_data;

        match response.status {
            CeleroResponseStatus::Success => {
                let connector_refund_id = if router_data.request.connector_refund_id.is_empty() {
                    router_data.request.connector_transaction_id.clone()
                } else {
                    router_data.request.connector_refund_id.clone()
                };

                Ok(Self {
                    response: Ok(RefundsResponseData {
                        connector_refund_id,
                        refund_status: RefundStatus::Success,
                        status_code: item.http_code,
                        acquirer_reference_number: None,
                    }),
                    ..router_data.clone()
                })
            }
            CeleroResponseStatus::Error => Ok(Self {
                response: Err(ErrorResponse {
                    code: "REFUND_SYNC_FAILED".to_string(),
                    message: response.msg.clone(),
                    reason: Some(response.msg.clone()),
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: Some(
                        router_data.request.connector_transaction_id.clone(),
                    ),
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..router_data.clone()
            }),
        }
    }
}

domain_types::impl_refund_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Celero<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Celero),
    flow: RSync,
    source: CeleroResponseStatus,
    mapping: |_status| {
        CeleroResponseStatus::Success => success(Success),
        CeleroResponseStatus::Error => failure(Failure),
    },
    runtime: {
        request: RefundSyncData,
        response: CeleroRefundSyncResponse,
        source: |_resource_common_data, _request, response, _http_status_code| { Ok(response.status.clone()) },
    },
}
