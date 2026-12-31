use super::*;

// ===== PSYNC STRUCTURES =====

// Empty request structure for GET-based transaction lookup
// Using empty struct {} instead of unit struct to serialize to {} instead of null
#[derive(Debug, Serialize)]
pub struct CeleroSyncRequest {}

// Response structure based on Celero API spec for GET /api/transaction/{id}
#[derive(Debug, Deserialize, Serialize)]
pub struct CeleroSyncResponse {
    pub status: CeleroResponseStatus,
    pub msg: String,
    pub data: Vec<CeleroTransactionData>,
    pub total_count: Option<i32>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CeleroTransactionData {
    pub id: String,
    #[serde(rename = "type")]
    pub transaction_type: TransactionType,
    pub amount: MinorUnit,
    pub tax_amount: Option<MinorUnit>,
    pub tax_exempt: Option<bool>,
    pub shipping_amount: Option<MinorUnit>,
    pub currency: common_enums::Currency,
    pub description: Option<String>,
    pub order_id: Option<String>,
    pub po_number: Option<String>,
    pub ip_address: Option<String>,
    pub email_receipt: Option<bool>,
    pub payment_method: Option<String>,
    pub response: Option<CeleroTransactionResponseDetails>,
    pub status: CeleroTransactionStatus,
    pub billing_address: Option<CeleroBillingAddressResponse>,
    pub shipping_address: Option<CeleroBillingAddressResponse>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CeleroTransactionResponseDetails {
    pub card: Option<CeleroCardResponse>,
}

// ===== PSYNC TRANSFORMATIONS =====

// Bridge implementation for macro compatibility
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::super::CeleroRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for CeleroSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        _item: super::super::CeleroRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self {})
    }
}

// Response transformation for PSync
impl TryFrom<ResponseRouterData<CeleroSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<CeleroSyncResponse, Self>) -> Result<Self, Self::Error> {
        let response = &item.response;
        let router_data = &item.router_data;

        // Check if response status indicates success
        if response.status != CeleroResponseStatus::Success {
            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::Failure,
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    code: "SYNC_ERROR".to_string(),
                    message: response.msg.clone(),
                    reason: Some(format!(
                        "Sync request failed with status: {:?}",
                        response.status
                    )),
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
            });
        }

        // Extract first transaction data (API returns array but we expect single transaction)
        let transaction_data = response.data.first().ok_or(
            crate::utils::response_deserialization_fail(item.http_code, "celero: response body did not match the expected format; confirm API version and connector documentation."),
        )?;

        // Extract card response for detailed checking
        let card_response = transaction_data
            .response
            .as_ref()
            .and_then(|r| r.card.as_ref());

        // Map transaction status to attempt status using the enum
        let status = AttemptStatus::from(transaction_data.status);

        // CRITICAL: Check if transaction failed and return error response with processor details
        // This ensures we capture declined/failed transactions properly in sync
        match transaction_data.status {
            CeleroTransactionStatus::Declined | CeleroTransactionStatus::Error => {
                // Transaction failed - return error response with processor details
                return Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status: AttemptStatus::Failure,
                        ..router_data.resource_common_data.clone()
                    },
                    response: Err(ErrorResponse {
                        code: card_response
                            .and_then(|c| c.processor_response_code.clone())
                            .unwrap_or_else(|| "TRANSACTION_DECLINED".to_string()),
                        message: "Transaction declined".to_string(),
                        reason: None,
                        status_code: item.http_code,
                        connector_transaction_id: Some(transaction_data.id.clone()),
                        network_decline_code: card_response
                            .and_then(|c| c.processor_response_code.clone()),
                        network_advice_code: None,
                        network_error_message: None,
                        ..Default::default()
                    }),
                    ..router_data.clone()
                });
            }
            _ => {}
        }

        // Build success response
        let payments_response_data = PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(transaction_data.id.clone()),
            redirection_data: None,
            mandate_reference: None,
            connector_metadata: None,
            network_txn_id: card_response.and_then(|c| c.auth_code.clone()),
            network_txn_link_id: None,
            connector_response_reference_id: transaction_data.order_id.clone(),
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

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Celero<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Celero),
    flow: PSync,
    source: CeleroTransactionStatus,
    mapping: |_status| {
        CeleroTransactionStatus::Settled => success(Charged),
        CeleroTransactionStatus::Declined => failure(Failure),
        CeleroTransactionStatus::Approved => non_terminal(Authorized),
        CeleroTransactionStatus::Error => failure(Failure),
        CeleroTransactionStatus::Pending => non_terminal(Pending),
        CeleroTransactionStatus::PendingSettlement => non_terminal(Pending),
        CeleroTransactionStatus::Voided => success(Voided),
        CeleroTransactionStatus::Reversed => success(Voided),
    },
    runtime: {
        request: PaymentsSyncData,
        response: CeleroSyncResponse,
        source: |_resource_common_data, _request, response, _http_status_code| { Ok(match response.status {
            CeleroResponseStatus::Success => response
                .data
                .first()
                .map_or(CeleroTransactionStatus::Error, |transaction| {
                    transaction.status
                }),
            CeleroResponseStatus::Error => CeleroTransactionStatus::Error,
        }) },
    },
}
