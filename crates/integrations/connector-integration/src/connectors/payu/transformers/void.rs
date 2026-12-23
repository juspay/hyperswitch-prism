use super::*;

// ============================================================
// Void Flow
// Spec section 3.7: PayuVoidRequest
// command = "cancel_refund_transaction", var1 = payuId (mihpayid)
// Hash: SHA512(key|command|var1|salt)
// ============================================================

#[derive(Debug, Serialize)]
pub struct PayuVoidRequest {
    pub key: String,     // Merchant key
    pub command: String, // "cancel_refund_transaction"
    pub var1: String,    // PayU payment ID (mihpayid / connector_transaction_id)
    pub hash: String,    // SHA-512 signature: SHA512(key|command|var1|salt)
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PayuVoidResponse {
    #[serde(default, deserialize_with = "deserialize_payu_status")]
    pub status: Option<PayuStatusValue>, // e.g. "success" (string) or 0 (integer for error)
    pub message: Option<String>,           // Status message
    pub msg: Option<String>,               // Alternative message field used in error responses
    pub mihpayid: Option<String>,          // PayU payment ID
    pub error_code: Option<String>,        // Error code if failed
    pub error_description: Option<String>, // Error description if failed
}

fn generate_payu_void_hash(
    request: &PayuVoidRequest,
    merchant_salt: &Secret<String>,
) -> Result<String, IntegrationError> {
    use sha2::{Digest, Sha512};

    // PayU void hash format: key|command|var1|salt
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

// RouterDataV2 → PayuVoidRequest
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::super::PayuRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for PayuVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::super::PayuRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        // Extract auth
        let auth = PayuAuthType::try_from(&router_data.connector_config)?;

        // Purpose: API requires original PayU payment ID (mihpayid) for void
        let connector_transaction_id = router_data.request.connector_transaction_id.clone();

        let command = "cancel_refund_transaction".to_string();

        let mut request = Self {
            key: auth.api_key.peek().to_string(),
            command: command.clone(),
            var1: connector_transaction_id,
            hash: String::new(), // Computed below
        };

        // Generate hash: SHA512(key|command|var1|salt)
        request.hash = generate_payu_void_hash(&request, &auth.api_secret)?;

        Ok(request)
    }
}

// PayuVoidResponse → RouterDataV2
impl TryFrom<ResponseRouterData<PayuVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<PayuVoidResponse, Self>) -> Result<Self, Self::Error> {
        let response = &item.response;

        // Map connector status to internal status
        // Per spec Flow.hs:1478: success → VOIDED, error → VOID_PROCESSING_FAILED
        let attempt_status = match &response.status {
            Some(PayuStatusValue::StringStatus(s)) if s.as_str() == "success" => {
                AttemptStatus::Voided
            }
            Some(PayuStatusValue::StringStatus(s))
                if matches!(s.as_str(), "failure" | "failed" | "error") =>
            {
                AttemptStatus::VoidFailed
            }
            Some(PayuStatusValue::IntStatus(0)) => AttemptStatus::VoidFailed, // 0 = error
            Some(PayuStatusValue::IntStatus(_)) => AttemptStatus::VoidFailed, // any other int = non-success
            _ => {
                if item.http_code >= 200 && item.http_code < 300 {
                    AttemptStatus::Voided
                } else {
                    AttemptStatus::VoidFailed
                }
            }
        };

        // Check for error response: integer status 0 or error_code present
        let has_void_error = matches!(&response.status, Some(PayuStatusValue::IntStatus(0)))
            || response.error_code.is_some();

        if has_void_error {
            let error_code = response
                .error_code
                .clone()
                .unwrap_or_else(|| "PAYU_VOID_ERROR".to_string());
            let error_message = response
                .error_description
                .clone()
                .or_else(|| response.msg.clone())
                .or_else(|| response.message.clone())
                .unwrap_or_else(|| "PayU void error".to_string());
            let error_response = ErrorResponse {
                status_code: item.http_code,
                code: error_code,
                message: error_message,
                reason: None,
                attempt_status: Some(FlowStatus::Payment(AttemptStatus::VoidFailed)),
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
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::VoidFailed,
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            });
        }

        let connector_transaction_id = response
            .mihpayid
            .clone()
            .unwrap_or_else(|| item.router_data.request.connector_transaction_id.clone());

        let payment_response_data = PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(connector_transaction_id.clone()),
            redirection_data: None,
            mandate_reference: None,
            connector_metadata: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: Some(connector_transaction_id),
            incremental_authorization_allowed: None,
            status_code: item.http_code,
            splits: None,
            payment_account_reference: None,
        };

        Ok(Self {
            response: Ok(payment_response_data),
            resource_common_data: PaymentFlowData {
                status: attempt_status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
