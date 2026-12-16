use super::*;

// ============================================================================
// Refund Types
// ============================================================================

/// Compute SHA-512 hash for Easebuzz Refund
/// Formula: sha512(key|merchantRefundId|easebuzzId|refundAmount|salt)
fn compute_easebuzz_refund_hash(
    key: &str,
    merchant_refund_id: &str,
    easebuzz_id: &str,
    refund_amount: &str,
    salt: &Secret<String>,
) -> String {
    use sha2::{Digest, Sha512};
    let salt_str = salt.peek();
    let input = format!("{key}|{merchant_refund_id}|{easebuzz_id}|{refund_amount}|{salt_str}");
    let mut hasher = Sha512::new();
    hasher.update(input.as_bytes());
    format!("{:x}", hasher.finalize())
}

/// Easebuzz Refund Request
/// POST to `https://dashboard.easebuzz.in/transaction/v2/refund`
#[derive(Debug, Serialize)]
pub struct EasebuzzRefundRequest {
    /// Merchant API key
    pub key: Secret<String>,
    /// Merchant's refund reference ID
    pub merchant_refund_id: String,
    /// Easebuzz transaction ID (easepayid from authorize/capture)
    pub easebuzz_id: String,
    /// Amount to refund in major units (rupees), e.g. "50.0"
    pub refund_amount: String,
    /// HMAC-SHA512 hash: sha512(key|merchantRefundId|easebuzzId|refundAmount|salt)
    pub hash: String,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EasebuzzRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for EasebuzzRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: EasebuzzRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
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

        let easebuzz_id = router_data.request.connector_transaction_id.clone();
        let merchant_refund_id = router_data.request.refund_id.clone();

        let refund_amount = item
            .connector
            .amount_converter
            .convert(&router_data.request.refund_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: errors::IntegrationErrorContext {
                    suggested_action: Some(
                        "Verify the refund amount and currency are valid for major-unit conversion"
                            .to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "Failed to convert refund amount for Easebuzz".to_string(),
                    ),
                },
            })?;
        let refund_amount_str = string_major_unit_to_string(&refund_amount);

        let key_str = auth.api_key.peek().to_string();

        let hash = compute_easebuzz_refund_hash(
            &key_str,
            &merchant_refund_id,
            &easebuzz_id,
            &refund_amount_str,
            &auth.api_salt,
        );

        Ok(Self {
            key: auth.api_key.clone(),
            merchant_refund_id,
            easebuzz_id,
            refund_amount: refund_amount_str,
            hash,
        })
    }
}

/// Easebuzz Refund Response
/// Response from POST /transaction/v2/refund
#[derive(Debug, Deserialize, Serialize)]
pub struct EasebuzzRefundResponse {
    /// Refund initiation success flag
    pub status: bool,
    /// Failure reason (if any)
    pub reason: Option<String>,
    /// Easebuzz transaction ID
    pub easebuzz_id: Option<String>,
    /// Easebuzz refund ID
    pub refund_id: Option<String>,
    /// Confirmed refund amount
    pub refund_amount: Option<serde_json::Value>,
}

impl TryFrom<ResponseRouterData<EasebuzzRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<EasebuzzRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        let router_data = item.router_data;

        if !response.status {
            let reason = response
                .reason
                .clone()
                .unwrap_or_else(|| "Refund initiation failed".to_string());

            return Ok(Self {
                resource_common_data: RefundFlowData {
                    status: RefundStatus::Failure,
                    ..router_data.resource_common_data
                },
                response: Err(ErrorResponse {
                    status_code: item.http_code,
                    code: "REFUND_FAILED".to_string(),
                    message: reason.clone(),
                    reason: Some(reason),
                    attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                    connector_transaction_id: response.easebuzz_id.clone(),
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..router_data
            });
        }

        // status = true means refund initiated successfully (pending)
        let connector_refund_id = response
            .refund_id
            .clone()
            .or_else(|| response.easebuzz_id.clone())
            .unwrap_or_else(|| {
                router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone()
            });

        Ok(Self {
            resource_common_data: RefundFlowData {
                status: RefundStatus::Pending,
                ..router_data.resource_common_data
            },
            response: Ok(RefundsResponseData {
                connector_refund_id,
                refund_status: RefundStatus::Pending,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..router_data
        })
    }
}
