use super::*;

#[derive(Debug, Deserialize, Serialize)]
pub struct BetterpaymentPSyncResponse {
    pub transaction_id: Option<String>,
    #[serde(default)]
    pub status: BetterpaymentPaymentStatus,
    pub order_id: Option<String>,
    pub error_code: Option<u64>,
    pub message: Option<String>,
    pub error_message: Option<String>,
}

impl TryFrom<ResponseRouterData<BetterpaymentPSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<BetterpaymentPSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response: connector_response,
            router_data,
            http_code,
        } = item;
        let status = if connector_response.error_code.is_some_and(|code| code != 0) {
            AttemptStatus::Failure
        } else {
            AttemptStatus::from(connector_response.status)
        };

        let response = if utils::is_payment_failure(status) {
            Err(ErrorResponse {
                code: connector_response
                    .error_code
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                message: connector_response
                    .message
                    .clone()
                    .or_else(|| connector_response.error_message.clone())
                    .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                reason: connector_response
                    .message
                    .or(connector_response.error_message),
                status_code: http_code,
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: connector_response.transaction_id,
                ..Default::default()
            })
        } else {
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(
                    connector_response
                        .transaction_id
                        .ok_or_else(utils::missing_field_err("transaction_id"))
                        .change_context(errors::ConnectorError::ResponseDeserializationFailed {
                            context: errors::ResponseTransformationErrorContext {
                                http_status_code: Some(http_code),
                                additional_context: Some(format!(
                                    "Betterpayment payment response is missing transaction_id. See {PAYMENT_DOC_URL}#payment-api-response"
                                )),
                            },
                        })?,
                ),
                redirection_data: None,
                connector_metadata: None,
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: connector_response.order_id,
                incremental_authorization_allowed: None,
                splits: None,
                status_code: http_code,
                payment_account_reference: None,
            })
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data
            },
            response,
            ..router_data
        })
    }
}
