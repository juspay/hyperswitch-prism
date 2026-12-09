use super::*;

// ============================================================================
// RSync Types
// ============================================================================

/// Compute SHA-512 hash for Easebuzz Refund Sync
/// Formula: sha512(key|easebuzzId|salt)
fn compute_easebuzz_refund_sync_hash(
    key: &str,
    easebuzz_id: &str,
    salt: &Secret<String>,
) -> String {
    use sha2::{Digest, Sha512};
    let salt_str = salt.peek();
    let input = format!("{key}|{easebuzz_id}|{salt_str}");
    let mut hasher = Sha512::new();
    hasher.update(input.as_bytes());
    format!("{:x}", hasher.finalize())
}

/// Easebuzz Refund Sync Request
/// POST to `https://dashboard.easebuzz.in/refund/v1/retrieve`
#[derive(Debug, Serialize)]
pub struct EasebuzzRefundSyncRequest {
    /// Merchant API key
    pub key: Secret<String>,
    /// Easebuzz transaction ID (easepayid from original payment)
    pub easebuzz_id: String,
    /// HMAC-SHA512 hash: sha512(key|easebuzzId|salt)
    pub hash: String,
    /// Merchant refund reference ID
    pub merchant_refund_id: String,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EasebuzzRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for EasebuzzRefundSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: EasebuzzRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;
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

        // easebuzz_id is the connector transaction ID from the original payment
        let easebuzz_id = router_data.request.connector_transaction_id.clone();

        // merchant_refund_id is the connector refund ID returned during Refund flow
        let merchant_refund_id = router_data.request.connector_refund_id.clone();

        let key_str = auth.api_key.peek().to_string();

        let hash = compute_easebuzz_refund_sync_hash(&key_str, &easebuzz_id, &auth.api_salt);

        Ok(Self {
            key: auth.api_key,
            easebuzz_id,
            hash,
            merchant_refund_id,
        })
    }
}

/// Easebuzz Refund Sync Success Response inner data
#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct EasebuzzRefundSyncSuccessData {
    /// API call success flag
    pub status: bool,
    /// Transaction ID
    pub txnid: Option<String>,
    /// Easebuzz transaction ID
    pub easebuzz_id: Option<String>,
    /// Array of refund details
    pub refunds: Option<Vec<EasebuzzRefundSyncItem>>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct EasebuzzRefundSyncItem {
    pub refund_id: Option<String>,
    pub refund_status: Option<String>,
    pub merchant_refund_id: Option<String>,
    pub refund_amount: Option<String>,
}

/// Top-level Easebuzz Refund Sync Response
/// The response is a union of Success / Failure / ValidationError variants
#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum EasebuzzRefundSyncResponse {
    /// Success variant: contains refund status data
    Success(EasebuzzRefundSyncSuccessData),
    /// Failure / validation-error variant
    Error(serde_json::Value),
}

impl TryFrom<ResponseRouterData<EasebuzzRefundSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<EasebuzzRefundSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;

        match &item.response {
            EasebuzzRefundSyncResponse::Success(success_data) => {
                // Find the matching refund in the refunds array
                let target_refund_id = &router_data.request.connector_refund_id;
                let refund_item = success_data
                    .refunds
                    .as_ref()
                    .and_then(|refunds| {
                        refunds.iter().find(|r| {
                            r.refund_id.as_deref() == Some(target_refund_id.as_str())
                                || r.merchant_refund_id.as_deref()
                                    == Some(target_refund_id.as_str())
                        })
                    })
                    .or_else(|| success_data.refunds.as_ref().and_then(|r| r.first()));

                let refund_status = match refund_item
                    .and_then(|r| r.refund_status.as_deref())
                    .unwrap_or("")
                    .to_lowercase()
                    .as_str()
                {
                    "refunded" | "settled" => RefundStatus::Success,
                    "cancelled" | "reverse chargeback" | "failed" => RefundStatus::Failure,
                    _ => RefundStatus::Pending,
                };

                let connector_refund_id = refund_item
                    .and_then(|r| r.refund_id.clone())
                    .unwrap_or_else(|| router_data.request.connector_refund_id.clone());

                Ok(Self {
                    resource_common_data: RefundFlowData {
                        status: refund_status,
                        ..router_data.resource_common_data
                    },
                    response: Ok(RefundsResponseData {
                        connector_refund_id,
                        refund_status,
                        status_code: item.http_code,
                        acquirer_reference_number: None,
                    }),
                    ..router_data
                })
            }
            EasebuzzRefundSyncResponse::Error(err_val) => {
                let err_msg = err_val.to_string();
                Ok(Self {
                    resource_common_data: RefundFlowData {
                        status: RefundStatus::Pending,
                        ..router_data.resource_common_data
                    },
                    response: Err(ErrorResponse {
                        status_code: item.http_code,
                        code: "REFUND_SYNC_ERROR".to_string(),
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
