use super::*;

// ============================================================
// RSync (Refund Sync) Flow
// Spec section 3.4: PayuVerifyPaymentRequest
// command = "verify_payment", var1 = connector_transaction_id (original txnId)
// Hash: SHA512(key|command|var1|salt)
// The response (PayuSyncResponse) includes transaction_details with refund status
// ============================================================

#[derive(Debug, Serialize)]
pub struct PayuRefundSyncRequest {
    pub key: String,     // Merchant key
    pub command: String, // "verify_payment"
    pub var1: String,    // Transaction ID (connector_transaction_id)
    pub hash: String,    // SHA-512 signature: SHA512(key|command|var1|salt)
}

// PayU Refund Sync Response — same structure as verify_payment response
// The transaction_details map includes refund status info
#[allow(non_snake_case)]
#[derive(Debug, Deserialize, Serialize)]
pub struct PayuRefundSyncResponse {
    #[serde(default, deserialize_with = "deserialize_payu_status")]
    pub status: Option<PayuStatusValue>, // 0 (integer) = error, 1 (integer) = success
    pub msg: Option<String>, // Status message (used in error responses)
    pub transaction_details: Option<std::collections::HashMap<String, PayuTransactionDetail>>,
    pub result: Option<serde_json::Value>,
    pub error_code: Option<String>,
    pub error_description: Option<String>,
    pub message: Option<String>,
}

fn generate_payu_refund_sync_hash(
    request: &PayuRefundSyncRequest,
    merchant_salt: &Secret<String>,
) -> Result<String, IntegrationError> {
    use sha2::{Digest, Sha512};

    // PayU verify hash format: key|command|var1|salt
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

// RouterDataV2 -> PayuRefundSyncRequest
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::super::PayuRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for PayuRefundSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::super::PayuRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        // Extract auth
        let auth = PayuAuthType::try_from(&router_data.connector_config)?;

        // Use connector_transaction_id (original payment txn ID) for verify_payment
        let transaction_id = router_data.request.connector_transaction_id.clone();

        let command = "verify_payment".to_string();

        let mut request = Self {
            key: auth.api_key.peek().to_string(),
            command,
            var1: transaction_id,
            hash: String::new(), // Computed below
        };

        // Generate hash: SHA512(key|command|var1|salt)
        request.hash = generate_payu_refund_sync_hash(&request, &auth.api_secret)?;

        Ok(request)
    }
}

// PayuRefundSyncResponse -> RouterDataV2
// Maps PayU transaction verify response to refund sync status
impl TryFrom<ResponseRouterData<PayuRefundSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PayuRefundSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let error_message = response
            .msg
            .clone()
            .or_else(|| response.message.clone())
            .unwrap_or_else(|| "PayU RSync error".to_string());

        // Check PayU status field - IntStatus(0) means error, IntStatus(1) means success
        let is_rsync_success = matches!(
            &response.status,
            Some(PayuStatusValue::IntStatus(n)) if *n != 0
        );
        match (is_rsync_success, response.transaction_details) {
            (true, Some(transaction_details)) => {
                // PayU returned success status with transaction details
                // Find the refund entry in transaction details
                let txn_detail = transaction_details.values().next();

                match txn_detail {
                    Some(txn_detail) => {
                        // Map the refund status from transaction detail status
                        // Techspec 7.11: "success" -> SUCCESS, "failure"/"failed" -> FAILURE,
                        // "od_hit" -> PENDING, other -> PENDING
                        let refund_status = match txn_detail.status.to_lowercase().as_str() {
                            "success" => RefundStatus::Success,
                            "failure" | "failed" => RefundStatus::Failure,
                            _ => RefundStatus::Pending,
                        };

                        let connector_refund_id =
                            txn_detail.mihpayid.clone().unwrap_or_else(|| {
                                item.router_data.request.connector_refund_id.clone()
                            });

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
                    None => {
                        // Transaction details not found — treat as pending
                        let connector_refund_id =
                            item.router_data.request.connector_refund_id.clone();
                        Ok(Self {
                            response: Ok(RefundsResponseData {
                                connector_refund_id,
                                refund_status: RefundStatus::Pending,
                                status_code: item.http_code,
                                acquirer_reference_number: None,
                            }),
                            resource_common_data: RefundFlowData {
                                status: RefundStatus::Pending,
                                ..item.router_data.resource_common_data
                            },
                            ..item.router_data
                        })
                    }
                }
            }
            _ => {
                // PayU returned error status - return error response
                let error_response = ErrorResponse {
                    status_code: item.http_code,
                    code: response
                        .error_code
                        .unwrap_or_else(|| "PAYU_RSYNC_ERROR".to_string()),
                    message: error_message,
                    reason: None,
                    attempt_status: None,
                    connector_transaction_id: None,
                    network_error_message: None,
                    network_advice_code: None,
                    network_decline_code: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                };

                Ok(Self {
                    response: Err(error_response),
                    resource_common_data: RefundFlowData {
                        status: RefundStatus::Failure,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                })
            }
        }
    }
}
