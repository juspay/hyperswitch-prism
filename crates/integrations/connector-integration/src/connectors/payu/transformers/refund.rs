use super::*;

// ============================================================
// Refund Flow
// Spec section 3.5: PayuRefundRequest
// command = "cancel_refund_transaction"
// var1 = mihpayid (connector_transaction_id)
// var2 = refund amount
// var3 = txnid (merchant transaction id / refund_id)
// Hash: SHA512(key|command|var1|salt)
// ============================================================

#[derive(Debug, Serialize)]
pub struct PayuRefundRequest {
    pub key: String,
    pub command: String,
    pub var1: String,
    pub var2: String,
    pub var3: String,
    pub hash: String,
}

// PayU Refund Response - Techspec 4.6: SuccessRefundFetch | SplitRefundFetch | FailureRefundResponse
#[allow(non_snake_case)]
#[derive(Debug, Deserialize, Serialize)]
pub struct PayuRefundResponse {
    #[serde(default, deserialize_with = "deserialize_payu_status")]
    pub status: Option<PayuStatusValue>, // e.g. "success" (string) or 0 (integer for error)
    pub message: Option<String>, // Status message
    pub msg: Option<String>,     // Alternative message field used in error responses
    pub mihpayid: Option<String>,
    pub refundId: Option<String>,
    pub error_code: Option<String>,
    pub error_description: Option<String>,
}

fn generate_payu_refund_hash(
    request: &PayuRefundRequest,
    merchant_salt: &Secret<String>,
) -> Result<String, IntegrationError> {
    use sha2::{Digest, Sha512};
    let hash_string = format!(
        "{}|{}|{}|{}",
        request.key,
        request.command,
        request.var1,
        merchant_salt.peek()
    );
    let mut hasher = Sha512::new();
    hasher.update(hash_string.as_bytes());
    let result = hasher.finalize();
    Ok(hex::encode(result))
}

// RouterDataV2 -> PayuRefundRequest
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::super::PayuRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for PayuRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::super::PayuRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = PayuAuthType::try_from(&router_data.connector_config)?;
        let connector_transaction_id = router_data.request.connector_transaction_id.clone();
        let amount = item
            .connector
            .amount_converter
            .convert(&router_data.request.refund_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "PayU refund expects amount in string major units (e.g. \"10.00\")."
                            .to_owned(),
                    ),
                    ..Default::default()
                },
            })?;
        let txnid = router_data.request.refund_id.clone();
        let command = "cancel_refund_transaction".to_string();
        let mut request = Self {
            key: auth.api_key.peek().to_string(),
            command,
            var1: connector_transaction_id,
            var2: amount.get_amount_as_string(),
            var3: txnid,
            hash: String::new(),
        };
        request.hash = generate_payu_refund_hash(&request, &auth.api_secret)?;
        Ok(request)
    }
}

/// Techspec section 7.11: Refund Status Mapping
fn map_payu_refund_status(status: &PayuStatusValue) -> RefundStatus {
    match status {
        PayuStatusValue::IntStatus(0) => RefundStatus::Failure,
        PayuStatusValue::IntStatus(_) => RefundStatus::Pending,
        PayuStatusValue::StringStatus(s) => match s.to_lowercase().as_str() {
            "success" => RefundStatus::Success,
            "failure" | "failed" => RefundStatus::Failure,
            "od_hit" => RefundStatus::Pending,
            _ => RefundStatus::Pending,
        },
    }
}

// PayuRefundResponse -> RouterDataV2
impl TryFrom<ResponseRouterData<PayuRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<PayuRefundResponse, Self>) -> Result<Self, Self::Error> {
        let response = &item.response;

        // FailureRefundResponse: has error_code or integer status 0
        let has_refund_error = matches!(&response.status, Some(PayuStatusValue::IntStatus(0)))
            || response.error_code.is_some();

        if has_refund_error {
            let error_code = response
                .error_code
                .clone()
                .unwrap_or_else(|| "PAYU_REFUND_ERROR".to_string());
            let error_message = response
                .error_description
                .clone()
                .or_else(|| response.msg.clone())
                .or_else(|| response.message.clone())
                .unwrap_or_else(|| "PayU refund error".to_string());
            let error_response = ErrorResponse {
                status_code: item.http_code,
                code: error_code,
                message: error_message,
                reason: None,
                attempt_status: None,
                connector_transaction_id: response.mihpayid.clone(),
                network_error_message: None,
                network_advice_code: None,
                network_decline_code: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            };
            return Ok(Self {
                response: Err(error_response),
                resource_common_data: RefundFlowData {
                    status: RefundStatus::Failure,
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            });
        }

        let refund_status = response
            .status
            .as_ref()
            .map(map_payu_refund_status)
            .unwrap_or(RefundStatus::Pending);

        let connector_refund_id = response
            .refundId
            .clone()
            .or_else(|| response.mihpayid.clone())
            .unwrap_or_else(|| item.router_data.request.refund_id.clone());

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            resource_common_data: RefundFlowData {
                status: refund_status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
