use super::*;

// =============================================================================
// PSYNC REQUEST (TSAPI)
// =============================================================================
#[derive(Debug, Serialize)]
pub struct PayconexSyncRequest {
    pub account_id: Secret<String>,
    pub api_accesskey: Secret<String>,
    pub action: TsapiAction,
    pub transaction_id: String,
    pub response_format: ResponseFormat,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PayconexRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for PayconexSyncRequest
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: PayconexRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = PayconexAuthType::try_from(&router_data.connector_config)?;
        let transaction_id = router_data
            .request
            .connector_transaction_id
            .get_connector_transaction_id()
            .change_context(IntegrationError::MissingConnectorTransactionID {
                context: Default::default(),
            })?;
        Ok(Self {
            account_id: auth.account_id,
            api_accesskey: auth.api_accesskey,
            action: TsapiAction::GetTransactionStatus,
            transaction_id,
            response_format: ResponseFormat::Json,
        })
    }
}

// ---- PSync response (TSAPI) ----
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PayconexSyncResponse {
    pub transaction_id: Option<String>,
    #[serde(default, deserialize_with = "de_flexible_bool")]
    pub transaction_approved: bool,
    /// PayConex TSAPI `found` flag: `true` when `GET_TRANSACTION_STATUS` located a
    /// transaction record for the queried id. `false` means no record exists yet, so
    /// the status is treated as Pending (see `map_payment_status` / `map_refund_status`).
    #[serde(default, deserialize_with = "de_flexible_bool")]
    pub found: bool,
    pub authorization_message: Option<String>,
    pub error_code: Option<serde_json::Value>,
    pub error_message: Option<String>,
}

impl TryFrom<ResponseRouterData<PayconexSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<PayconexSyncResponse, Self>) -> Result<Self, Self::Error> {
        // PayConex GET_TRANSACTION_STATUS does not expose whether a manual authorization
        // has been captured, so mirror the Authorize intent: approved auto-capture ->
        // Charged, approved manual-capture -> Authorized, no record yet -> Pending.
        let status = map_payment_status(
            item.response.found,
            item.response.transaction_approved,
            item.router_data.request.is_auto_capture(),
        );

        let response = match status {
            common_enums::AttemptStatus::Failure => Err(ErrorResponse {
                code: error_code_string(&item.response.error_code),
                message: error_message_string(
                    &item.response.error_message,
                    &item.response.authorization_message,
                ),
                reason: item.response.authorization_message.clone(),
                status_code: item.http_code,
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: item.response.transaction_id.clone(),
                network_advice_code: None,
                network_decline_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            }),
            _ => Ok(PaymentsResponseData::TransactionResponse {
                resource_id: item
                    .response
                    .transaction_id
                    .clone()
                    .map(ResponseId::ConnectorTransactionId)
                    .unwrap_or(ResponseId::NoResponseId),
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
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            response,
            ..item.router_data
        })
    }
}
