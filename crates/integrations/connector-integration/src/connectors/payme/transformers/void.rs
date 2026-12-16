use super::*;

// ===== VOID REQUEST STRUCTURES =====
// Void endpoint: /void-sale (POST) - cancels authorized payment before capture
#[derive(Debug, Serialize)]
pub struct PaymeVoidRequest {
    pub seller_payme_id: Secret<String>,
    pub payme_sale_id: String,
    pub sale_currency: Currency,
    pub language: String,
}

// ===== VOID RESPONSE STRUCTURES =====
// Void response uses similar structure to payment response
pub type PaymeVoidResponse = PaymePaymentResponse;

// ===== VOID REQUEST TRANSFORMATION =====
impl TryFrom<&RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>>
    for PaymeVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
    ) -> Result<Self, Self::Error> {
        // Get authentication
        let auth = PaymeAuthType::try_from(&item.connector_config)?;

        // Extract connector transaction ID (payme_sale_id) to void
        let payme_sale_id = item.request.connector_transaction_id.clone();

        // Get currency
        let sale_currency =
            item.request
                .currency
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: "currency",
                    context: Default::default(),
                })?;

        Ok(Self {
            seller_payme_id: auth.seller_payme_id,
            payme_sale_id,
            sale_currency,
            language: LANGUAGE.to_string(),
        })
    }
}

// Implementation for the macro-generated PaymeRouterData wrapper type
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaymeRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for PaymeVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: PaymeRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        (&item.router_data).try_into()
    }
}

// ===== VOID RESPONSE TRANSFORMATION =====
impl TryFrom<ResponseRouterData<PaymeVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<PaymeVoidResponse, Self>) -> Result<Self, Self::Error> {
        let response = &item.response;

        // Check for error responses based on status_code or error fields
        if response.status_code != 0 || response.payme_status != "success" {
            let error_code = response
                .status_error_code
                .map(|c| c.to_string())
                .unwrap_or_else(|| response.status_code.to_string());
            let error_message = response
                .status_error_details
                .clone()
                .unwrap_or_else(|| "Void failed".to_string());

            Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::VoidFailed,
                    ..item.router_data.resource_common_data.clone()
                },
                response: Err(domain_types::router_data::ErrorResponse {
                    code: error_code,
                    message: error_message.clone(),
                    reason: Some(error_message),
                    status_code: item.http_code,
                    attempt_status: Some(FlowStatus::Payment(AttemptStatus::VoidFailed)),
                    connector_transaction_id: Some(response.payme_sale_id.clone()),
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..item.router_data.clone()
            })
        } else {
            // Map PayMe sale status to AttemptStatus for void
            // Successful void should return "voided" status
            let status = match response.payme_sale_status.as_deref() {
                Some("voided") => AttemptStatus::Voided,
                Some("pending") => AttemptStatus::Pending,
                Some("failed") => AttemptStatus::VoidFailed,
                _ => AttemptStatus::Voided, // Default to Voided for success response
            };

            // Build success response
            let payments_response_data = PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(response.payme_sale_id.clone()),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: response.payme_transaction_id.clone(),
                network_txn_link_id: None,
                connector_response_reference_id: response.transaction_id.clone(),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            };

            Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    ..item.router_data.resource_common_data.clone()
                },
                response: Ok(payments_response_data),
                ..item.router_data.clone()
            })
        }
    }
}
