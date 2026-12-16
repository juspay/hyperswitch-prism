use super::*;

// =============================================================================
// VOID (REVERSAL) REQUEST
// =============================================================================
#[derive(Debug, Serialize)]
pub struct PayconexVoidRequest {
    pub account_id: Secret<String>,
    pub api_accesskey: Secret<String>,
    pub transaction_type: TransactionType,
    pub token_id: String,
    pub response_format: ResponseFormat,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PayconexRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for PayconexVoidRequest
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: PayconexRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = PayconexAuthType::try_from(&router_data.connector_config)?;
        Ok(Self {
            account_id: auth.account_id,
            api_accesskey: auth.api_accesskey,
            transaction_type: TransactionType::Reverse,
            token_id: router_data.request.connector_transaction_id.clone(),
            response_format: ResponseFormat::Json,
        })
    }
}

// ---- Void (REVERSAL) response ----
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PayconexVoidResponse {
    pub transaction_id: Option<String>,
    #[serde(default, deserialize_with = "de_flexible_bool")]
    pub transaction_approved: bool,
    pub authorization_message: Option<String>,
    pub error_code: Option<serde_json::Value>,
    pub error_message: Option<String>,
}

impl PayconexVoidResponse {
    fn is_approved(&self) -> bool {
        self.transaction_approved
    }
    fn get_transaction_id(&self, http_code: u16) -> CustomResult<String, ConnectorError> {
        self.transaction_id.clone().ok_or_else(|| {
            report!(ConnectorError::response_handling_failed_with_context(
                http_code,
                Some("missing transaction_id in PayConex void response".to_string()),
            ))
        })
    }
}

impl TryFrom<ResponseRouterData<PayconexVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<PayconexVoidResponse, Self>) -> Result<Self, Self::Error> {
        if item.response.is_approved() {
            let transaction_id = item.response.get_transaction_id(item.http_code)?;
            Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: common_enums::AttemptStatus::Voided,
                    ..item.router_data.resource_common_data
                },
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(transaction_id),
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
                }),
                ..item.router_data
            })
        } else {
            Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: common_enums::AttemptStatus::VoidFailed,
                    ..item.router_data.resource_common_data
                },
                response: Err(ErrorResponse {
                    code: error_code_string(&item.response.error_code),
                    message: error_message_string(
                        &item.response.error_message,
                        &item.response.authorization_message,
                    ),
                    reason: item.response.authorization_message.clone(),
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: None,
                    network_advice_code: None,
                    network_decline_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..item.router_data
            })
        }
    }
}
