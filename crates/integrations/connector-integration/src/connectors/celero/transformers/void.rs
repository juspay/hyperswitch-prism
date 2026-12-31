use super::*;

// ===== VOID STRUCTURES =====

// Empty request structure for POST-based void operation (no body required)
// Using empty struct {} instead of unit struct to serialize to {} instead of null
#[derive(Debug, Serialize)]
pub struct CeleroVoidRequest {}

// Void response structure based on Celero API spec for POST /api/transaction/{id}/void
#[derive(Debug, Deserialize, Serialize)]
pub struct CeleroVoidResponse {
    pub status: CeleroResponseStatus,
    pub msg: String,
    pub data: Option<serde_json::Value>, // Celero void returns null data on success
}

// ===== VOID TRANSFORMATIONS =====

// Owned implementation for macro compatibility
impl TryFrom<RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>>
    for CeleroVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
    ) -> Result<Self, Self::Error> {
        Self::try_from(&item)
    }
}

// Reference implementation for void operation
impl TryFrom<&RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>>
    for CeleroVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        _item: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
    ) -> Result<Self, Self::Error> {
        // Empty request for void operation - transaction ID is passed in URL
        Ok(Self {})
    }
}

// Response transformation for Void
impl TryFrom<ResponseRouterData<CeleroVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<CeleroVoidResponse, Self>) -> Result<Self, Self::Error> {
        let response = &item.response;
        let router_data = &item.router_data;

        // Check if response status indicates success
        let status = match response.status {
            CeleroResponseStatus::Success => AttemptStatus::Voided,
            CeleroResponseStatus::Error => AttemptStatus::VoidFailed,
        };

        // Extract connector transaction ID from the request (should be available)
        let connector_transaction_id = router_data.request.connector_transaction_id.clone();

        if response.status != CeleroResponseStatus::Success {
            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::VoidFailed,
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    code: "VOID_ERROR".to_string(),
                    message: response.msg.clone(),
                    reason: Some(format!(
                        "Void request failed with status: {:?}",
                        response.status
                    )),
                    status_code: item.http_code,
                    attempt_status: Some(FlowStatus::Payment(AttemptStatus::VoidFailed)),
                    connector_transaction_id: Some(connector_transaction_id.clone()),
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..router_data.clone()
            });
        }

        // Build success response
        let payments_response_data = PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(connector_transaction_id),
            redirection_data: None,
            mandate_reference: None,
            connector_metadata: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: None,
            incremental_authorization_allowed: None,
            status_code: item.http_code,
            splits: None,
            payment_account_reference: None,
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data.clone()
            },
            response: Ok(payments_response_data),
            ..router_data.clone()
        })
    }
}

// Void bridge
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::super::CeleroRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for CeleroVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::super::CeleroRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::try_from(&item.router_data)
    }
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Celero<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Celero),
    flow: Void,
    source: CeleroResponseStatus,
    mapping: |_status| {
        CeleroResponseStatus::Success => success(Voided),
        CeleroResponseStatus::Error => failure(VoidFailed),
    },
    runtime: {
        request: PaymentVoidData,
        response: CeleroVoidResponse,
        source: |_resource_common_data, _request, response, _http_status_code| { Ok(response.status.clone()) },
    },
}
