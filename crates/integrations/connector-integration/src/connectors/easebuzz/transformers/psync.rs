use super::*;

// ============================================================================
// PSync Types
// ============================================================================

/// Easebuzz Transaction Sync Request
/// POST to `https://dashboard.easebuzz.in/transaction/v1/retrieve`
#[derive(Debug, Serialize)]
pub struct EasebuzzSyncRequest {
    /// Transaction ID (merchant's txnid, NOT easepayid)
    pub txnid: String,
    /// Transaction amount in major units (rupees as float string, e.g. "100.00")
    pub amount: String,
    /// Customer email (defaults to "mail@gmail.com" if empty)
    pub email: Secret<String, EmailStrategy>,
    /// Customer phone (defaults to "9999999999" if empty)
    pub phone: String,
    /// Merchant API key
    pub key: Secret<String>,
    /// HMAC-SHA512 hash: sha512(key|txnid|amount|email|phone|salt)
    pub hash: String,
}

/// Easebuzz Seamless Txn Response (embedded in TxnSyncSuccessMessage)
#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct EasebuzzSeamlessTxnResponse {
    pub status: String,
    pub txnid: Option<String>,
    pub easepayid: Option<String>,
    pub error: Option<String>,
    #[serde(rename = "error_Message")]
    pub error_message: Option<String>,
}

/// EaseBuzzTxnSyncResponse — top-level sync response
#[derive(Debug, Deserialize, Serialize)]
pub struct EasebuzzSyncResponse {
    /// API call success flag
    pub status: bool,
    /// Response payload: success message or error text
    pub msg: EasebuzzTxnSyncMsg,
}

/// TxnSyncMessageType — union of success/error variants
#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum EasebuzzTxnSyncMsg {
    /// Success variant: full transaction details
    Success(EasebuzzSeamlessTxnResponse),
    /// Error variant: plain text or structured error
    Error(serde_json::Value),
}

/// Compute SHA-512 hash for Easebuzz TxnSync
/// Formula: sha512(key|txnid|amount|email|phone|salt)
fn compute_easebuzz_sync_hash(
    key: &str,
    txnid: &str,
    amount: &str,
    email: &str,
    phone: &str,
    salt: &Secret<String>,
) -> String {
    use sha2::{Digest, Sha512};
    let salt_str = salt.peek();
    let input = format!("{key}|{txnid}|{amount}|{email}|{phone}|{salt_str}");
    let mut hasher = Sha512::new();
    hasher.update(input.as_bytes());
    format!("{:x}", hasher.finalize())
}

// ============================================================================
// PSync Request Transformation
// ============================================================================

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EasebuzzRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for EasebuzzSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: EasebuzzRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = EasebuzzAuthType::try_from(&router_data.connector_config).change_context(
            IntegrationError::FailedToObtainAuthType {
                context: errors::IntegrationErrorContext {
                    suggested_action: Some(
                        "Provide ConnectorSpecificConfig::Easebuzz with api_key and api_salt"
                            .to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "Easebuzz requires api_key and api_salt in ConnectorSpecificConfig"
                            .to_string(),
                    ),
                },
            },
        )?;

        // Use merchant txnid (connector_request_reference_id), not easepayid
        let txnid = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        let amount = item
            .connector
            .amount_converter
            .convert(&router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: errors::IntegrationErrorContext {
                    suggested_action: Some(
                        "Verify the sync amount and currency are valid for major-unit conversion"
                            .to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "Failed to convert sync amount for Easebuzz".to_string(),
                    ),
                },
            })?;
        let amount_str = string_major_unit_to_string(&amount);

        // Email/phone from billing address, with defaults matching initiateLink
        let email = router_data
            .resource_common_data
            .get_optional_billing_email()
            .map(|e| e.peek().to_string())
            .filter(|e| !e.is_empty())
            .unwrap_or_else(|| "customer@example.com".to_string());

        let phone = router_data
            .resource_common_data
            .get_optional_billing_phone_number()
            .map(|p| p.peek().to_string())
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| "9999999999".to_string());

        let key_str = auth.api_key.peek().to_string();

        let hash = compute_easebuzz_sync_hash(
            &key_str,
            &txnid,
            &amount_str,
            &email,
            &phone,
            &auth.api_salt,
        );

        Ok(Self {
            txnid,
            amount: amount_str,
            email: Secret::new(email),
            phone,
            key: auth.api_key,
            hash,
        })
    }
}

// ============================================================================
// PSync Response Transformation
// ============================================================================

impl TryFrom<ResponseRouterData<EasebuzzSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(item: ResponseRouterData<EasebuzzSyncResponse, Self>) -> Result<Self, Self::Error> {
        let response = &item.response;
        let router_data = item.router_data;

        match &response.msg {
            EasebuzzTxnSyncMsg::Success(txn_resp) => {
                let attempt_status = match txn_resp.status.to_lowercase().as_str() {
                    "success" => AttemptStatus::Charged,
                    "initiated" | "pending" | "in_process" => AttemptStatus::Pending,
                    _ => AttemptStatus::Failure,
                };

                let transaction_id = txn_resp
                    .easepayid
                    .clone()
                    .or_else(|| txn_resp.txnid.clone())
                    .unwrap_or_else(|| {
                        router_data
                            .resource_common_data
                            .connector_request_reference_id
                            .clone()
                    });

                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status: attempt_status,
                        ..router_data.resource_common_data
                    },
                    response: Ok(PaymentsResponseData::TransactionResponse {
                        resource_id: ResponseId::ConnectorTransactionId(transaction_id),
                        redirection_data: None,
                        mandate_reference: None,
                        connector_metadata: None,
                        network_txn_id: None,
                        network_txn_link_id: None,
                        connector_response_reference_id: txn_resp.txnid.clone(),
                        incremental_authorization_allowed: None,
                        status_code: item.http_code,
                        splits: None,
                        payment_account_reference: None,
                    }),
                    ..router_data
                })
            }
            EasebuzzTxnSyncMsg::Error(err_val) => {
                let err_msg = err_val.to_string();
                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status: AttemptStatus::Pending,
                        ..router_data.resource_common_data
                    },
                    response: Err(ErrorResponse {
                        status_code: item.http_code,
                        code: "SYNC_ERROR".to_string(),
                        message: err_msg.clone(),
                        reason: Some(err_msg),
                        attempt_status: Some(FlowStatus::Payment(AttemptStatus::Pending)),
                        connector_transaction_id: None,
                        network_decline_code: None,
                        network_advice_code: None,
                        network_error_message: None,
                        typed_connector_response: None,
                        raw_connector_response: None,
                        raw_connector_request: None,
                        typed_connector_request: None,
                    }),
                    ..router_data
                })
            }
        }
    }
}
