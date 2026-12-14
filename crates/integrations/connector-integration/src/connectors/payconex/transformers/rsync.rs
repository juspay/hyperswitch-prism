use super::*;

// =============================================================================
// RSYNC REQUEST (TSAPI)
// =============================================================================
#[derive(Debug, Serialize)]
pub struct PayconexRefundSyncRequest {
    pub account_id: Secret<String>,
    pub api_accesskey: Secret<String>,
    pub action: TsapiAction,
    pub transaction_id: String,
    pub response_format: ResponseFormat,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PayconexRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for PayconexRefundSyncRequest
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: PayconexRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = PayconexAuthType::try_from(&router_data.connector_config)?;
        Ok(Self {
            account_id: auth.account_id,
            api_accesskey: auth.api_accesskey,
            action: TsapiAction::GetTransactionStatus,
            transaction_id: router_data.request.connector_refund_id.clone(),
            response_format: ResponseFormat::Json,
        })
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PayconexRefundSyncResponse {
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

impl TryFrom<ResponseRouterData<PayconexRefundSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PayconexRefundSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let refund_status =
            map_refund_status(item.response.found, item.response.transaction_approved);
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
                connector_refund_id: item
                    .response
                    .transaction_id
                    .clone()
                    .unwrap_or_else(|| item.router_data.request.connector_refund_id.clone()),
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
