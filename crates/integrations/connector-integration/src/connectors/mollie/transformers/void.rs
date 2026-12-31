use super::*;

// ===== VOID FLOW TRANSFORMER =====

// Void Response Transformer - Reuses MolliePaymentsResponse
// No request structure needed - DELETE endpoint with path parameter only
impl TryFrom<ResponseRouterData<MolliePaymentsResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<MolliePaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // Map status from Mollie response - NEVER HARDCODE
        // Status "canceled" maps to AttemptStatus::Voided
        let status = item.response.status.to_attempt_status();

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(item.response.id.clone()),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(item.response.id),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
pub type MollieVoidResponse = MolliePaymentsResponse;

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Mollie<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Mollie),
    flow: Void,
    source: MolliePaymentStatus,
    mapping: |_status| {
        MolliePaymentStatus::Open
        | MolliePaymentStatus::Pending
        | MolliePaymentStatus::Authorized => non_terminal(Pending),
        MolliePaymentStatus::Paid => failure(VoidFailed),
        MolliePaymentStatus::Canceled => success(Voided),
        MolliePaymentStatus::Expired | MolliePaymentStatus::Failed => failure(VoidFailed),
    },
    runtime: {
        request: PaymentVoidData,
        response: MollieVoidResponse,
        source: |_common_data, _request, response, _http_status_code| Ok(response.status.clone()),
    },
}
