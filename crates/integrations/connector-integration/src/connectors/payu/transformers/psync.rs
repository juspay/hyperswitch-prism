use super::*;

// PayU Sync/Verify Payment Request structure
#[derive(Debug, Serialize)]
pub struct PayuSyncRequest {
    pub key: String,     // Merchant key
    pub command: String, // "verify_payment"
    pub var1: String,    // Transaction ID to verify
    pub hash: String,    // SHA-512 signature
}

// PayU Sync Response structure based on Haskell implementation
#[derive(Debug, Deserialize, Serialize)]
pub struct PayuSyncResponse {
    pub status: Option<i32>, // 0 = error, non-zero = success
    pub msg: Option<String>, // Status message
    // BTreeMap, not HashMap: sync responses can carry several transactions for one
    // txnid, and downstream code picks the FIRST — with a HashMap that pick is
    // per-process random, so the reported transaction id and status change from
    // run to run over identical response bytes.
    pub transaction_details: Option<std::collections::BTreeMap<String, PayuTransactionDetail>>, // Map of txnId -> details
    pub result: Option<serde_json::Value>, // Optional result field
    #[serde(alias = "field3")]
    pub field3: Option<String>, // Additional field
}

// PayU Sync Request conversion from RouterData
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::super::PayuRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for PayuSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::super::PayuRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        // Extract authentication
        let auth = PayuAuthType::try_from(&router_data.connector_config)?;

        // PayU verify_payment expects var1 = merchant txnid, not mihpayid.
        // The connector_request_reference_id carries the merchant's original txnid.
        let transaction_id = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        let command = constants::COMMAND;

        // Build sync request
        let mut request = Self {
            key: auth.api_key.peek().to_string(),
            command: command.to_string(),
            var1: transaction_id,
            hash: String::new(), // Will be calculated below
        };

        // Generate hash signature for verification request
        // PayU verify hash: SHA512(key|command|var1|salt)
        request.hash = generate_payu_verify_hash(&request, &auth.api_secret)?;

        Ok(request)
    }
}

// Hash generation for PayU verify payment request
// Based on Haskell: makePayuVerifyHash payuDetails txnId command
fn generate_payu_verify_hash(
    request: &PayuSyncRequest,
    merchant_salt: &Secret<String>,
) -> Result<String, IntegrationError> {
    use sha2::{Digest, Sha512};

    // PayU verify hash format: key|command|var1|salt
    let hash_fields = [
        request.key.clone(),
        request.command.clone(),
        request.var1.clone(),
        merchant_salt.peek().to_string(),
    ];

    // Join with pipe separator
    let hash_string = hash_fields.join("|");

    // Log hash string for debugging (remove in production)
    #[cfg(debug_assertions)]
    {
        if let Some(fields_without_last) = hash_fields.get(..hash_fields.len().saturating_sub(1)) {
            let masked_hash = format!("{}|***MASKED***", fields_without_last.join("|"));
            tracing::debug!("PayU verify hash string (salt masked): {}", masked_hash);
            tracing::debug!("PayU verify expected format: key|command|var1|salt");
        }
    }

    // Generate SHA-512 hash
    let mut hasher = Sha512::new();
    hasher.update(hash_string.as_bytes());
    let result = hasher.finalize();
    Ok(hex::encode(result))
}

// PayU Sync Response conversion to RouterData
impl TryFrom<ResponseRouterData<PayuSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<PayuSyncResponse, Self>) -> Result<Self, Self::Error> {
        let response = item.response;
        let error_message = response
            .msg
            .unwrap_or_else(|| "PayU PSync error".to_string());
        // Check PayU status field - 0 means error, 1 means success response structure
        match (response.status, response.transaction_details) {
            (Some(1), Some(transaction_details)) => {
                // PayU returned success status, check transaction_details
                // Try to find the transaction in the response by iterating through all transactions
                // Since PayU returns transaction details as a map with txnid as key
                let txn_detail = transaction_details.values().next();

                let connector_transaction_id = txn_detail.and_then(|detail| detail.txnid.clone());
                match (txn_detail, connector_transaction_id) {
                    (Some(txn_detail), Some(connector_transaction_id)) => {
                        // Found transaction details, map status
                        let attempt_status = map_payu_sync_status(&txn_detail.status, txn_detail);

                        let payment_response_data = PaymentsResponseData::TransactionResponse {
                            resource_id: ResponseId::ConnectorTransactionId(
                                connector_transaction_id.clone(),
                            ),
                            redirection_data: None,
                            mandate_reference: None,
                            connector_metadata: None,
                            network_txn_id: txn_detail.field1.clone(),
                            network_txn_link_id: None, // UPI transaction ID
                            connector_response_reference_id: txn_detail.mihpayid.clone(),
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
                    _ => {
                        // Transaction not found in PayU response
                        let error_response = ErrorResponse {
                            status_code: item.http_code,
                            code: "TRANSACTION_NOT_FOUND".to_string(),
                            message: error_message,
                            reason: None,
                            attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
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
                            resource_common_data: PaymentFlowData {
                                status: AttemptStatus::Failure,
                                ..item.router_data.resource_common_data
                            },
                            ..item.router_data
                        })
                    }
                }
            }
            _ => {
                // PayU returned error status
                let error_response = ErrorResponse {
                    status_code: item.http_code,
                    code: "PAYU_SYNC_ERROR".to_string(),
                    message: error_message,
                    reason: None,
                    attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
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
                    resource_common_data: PaymentFlowData {
                        status: AttemptStatus::Failure,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                })
            }
        }
    }
}

// Map PayU transaction status to internal AttemptStatus
// Based on Haskell implementation analysis
fn map_payu_sync_status(payu_status: &str, txn_detail: &PayuTransactionDetail) -> AttemptStatus {
    match payu_status.to_lowercase().as_str() {
        "success" => {
            // For success, check if it's captured or just authorized
            // Based on Haskell: "success" + "captured" -> CHARGED, "success" + "auth" -> AUTHORIZED
            if txn_detail.field3.as_deref() == Some("captured") {
                AttemptStatus::Charged
            } else if txn_detail.field3.as_deref() == Some("auth") {
                AttemptStatus::Authorized
            } else {
                // Default success case - treat as charged for UPI
                AttemptStatus::Charged
            }
        }
        "pending" => {
            // Pending status - typically for UPI Collect waiting for customer approval
            AttemptStatus::AuthenticationPending
        }
        "failure" | "failed" | "cancel" | "cancelled" => {
            // Transaction failed
            AttemptStatus::Failure
        }
        _ => {
            // Unknown status - treat as failure for safety
            AttemptStatus::Failure
        }
    }
}
