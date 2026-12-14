use super::*;

// ===== PSYNC REQUEST STRUCTURES =====
#[derive(Debug, Serialize)]
pub struct PaymeSyncRequest {
    pub seller_payme_id: Secret<String>,
    pub sale_payme_id: String,
}

// ===== PSYNC RESPONSE STRUCTURES =====
#[derive(Debug, Deserialize, Serialize)]
pub struct PaymeSyncResponse {
    pub items_count: i32,
    pub items: Vec<PaymeSyncItem>,
    pub status_code: i32,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PaymeSyncItem {
    pub seller_payme_id: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seller_id: Option<String>,
    pub sale_payme_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sale_payme_code: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transaction_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sale_created: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sale_status: Option<SaleStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sale_currency: Option<Currency>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sale_price: Option<MinorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sale_price_after_fees: Option<MinorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sale_description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sale_installments: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sale_paid_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sale_auth_number: Option<String>,
}

// ===== PSYNC REQUEST TRANSFORMATION =====
impl TryFrom<&RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>>
    for PaymeSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
    ) -> Result<Self, Self::Error> {
        // Get authentication
        let auth = PaymeAuthType::try_from(&item.connector_config)?;

        // Extract connector transaction ID (payme_sale_id)
        let sale_payme_id = item.request.get_connector_transaction_id().change_context(
            IntegrationError::MissingConnectorTransactionID {
                context: Default::default(),
            },
        )?;

        Ok(Self {
            seller_payme_id: auth.seller_payme_id,
            sale_payme_id,
        })
    }
}

// Implementation for the macro-generated PaymeRouterData wrapper type
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaymeRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for PaymeSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: PaymeRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        (&item.router_data).try_into()
    }
}

// ===== PSYNC RESPONSE TRANSFORMATION =====
impl TryFrom<ResponseRouterData<PaymeSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<PaymeSyncResponse, Self>) -> Result<Self, Self::Error> {
        let response = &item.response;
        let router_data = &item.router_data;

        // Check for error responses based on status_code
        if response.status_code != 0 {
            let error_code = response.status_code.to_string();
            let error_message = "Failed to retrieve sale information".to_string();

            Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::Failure,
                    ..router_data.resource_common_data.clone()
                },
                response: Err(domain_types::router_data::ErrorResponse {
                    code: error_code,
                    message: error_message.clone(),
                    reason: Some(error_message),
                    status_code: item.http_code,
                    attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                    connector_transaction_id: None,
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..router_data.clone()
            })
        } else {
            // Get the first sale item from the items array
            let sale_item = response.items.first().ok_or(
                crate::utils::response_deserialization_fail(
                    item.http_code,
                "payme: response body did not match the expected format; confirm API version and connector documentation."),
            )?;

            // Map PayMe sale status to AttemptStatus using SaleStatus enum
            let status = sale_item
                .sale_status
                .clone()
                .map(AttemptStatus::from)
                .unwrap_or(AttemptStatus::Pending);

            // Build success response
            let payments_response_data = PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(sale_item.sale_payme_id.clone()),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: sale_item.transaction_id.clone(),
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
}
