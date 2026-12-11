use super::*;

// =============================================================================
// REFUND REQUEST
// =============================================================================
#[derive(Debug, Serialize)]
pub struct PayconexRefundRequest {
    pub account_id: Secret<String>,
    pub api_accesskey: Secret<String>,
    pub tender_type: TenderType,
    pub transaction_type: TransactionType,
    pub token_id: String,
    pub transaction_amount: StringMajorUnit,
    pub response_format: ResponseFormat,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PayconexRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for PayconexRefundRequest
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: PayconexRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = PayconexAuthType::try_from(&router_data.connector_config)?;
        let transaction_amount = item
            .connector
            .amount_converter
            .convert(&router_data.request.refund_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;
        Ok(Self {
            account_id: auth.account_id,
            api_accesskey: auth.api_accesskey,
            tender_type: TenderType::Card,
            transaction_type: TransactionType::Refund,
            token_id: router_data.request.connector_transaction_id.clone(),
            transaction_amount,
            response_format: ResponseFormat::Json,
        })
    }
}

// ---- Refund / RSync response ----
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PayconexRefundResponse {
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

impl TryFrom<ResponseRouterData<PayconexRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PayconexRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let refund_status = map_refund_status(true, item.response.transaction_approved);
        let response = match refund_status {
            common_enums::RefundStatus::Failure => Err(ErrorResponse {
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
            _ => Ok(RefundsResponseData {
                connector_refund_id: item.response.transaction_id.clone().ok_or_else(|| {
                    report!(ConnectorError::response_handling_failed_with_context(
                        item.http_code,
                        Some("missing transaction_id in PayConex refund response".to_string()),
                    ))
                })?,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
        };
        Ok(Self {
            resource_common_data: RefundFlowData {
                status: refund_status,
                ..item.router_data.resource_common_data
            },
            response,
            ..item.router_data
        })
    }
}
