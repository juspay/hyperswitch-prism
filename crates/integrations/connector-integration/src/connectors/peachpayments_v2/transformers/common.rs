use super::*;

/// Credentials accepted by the Peach Payments Orchestration API connector.
///
/// Only `api_key` is used for HTTP authentication. The remaining credentials
/// stay available to the flow transformers for their documented body or local
/// verification uses.
#[derive(Debug, Clone)]
pub struct PeachpaymentsV2AuthType {
    pub threeds_profile_id: Secret<String>,
    pub no_threeds_profile_id: Option<Secret<String>>,
    pub publishable_key: Secret<String>,
    pub merchant_id: Secret<String>,
    pub payment_response_hash_key: Secret<String>,
    pub api_key: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for PeachpaymentsV2AuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::PeachpaymentsV2 {
                threeds_profile_id,
                no_threeds_profile_id,
                publishable_key,
                merchant_id,
                payment_response_hash_key,
                api_key,
                ..
            } => Ok(Self {
                threeds_profile_id: threeds_profile_id.clone(),
                no_threeds_profile_id: no_threeds_profile_id.clone(),
                publishable_key: publishable_key.clone(),
                merchant_id: merchant_id.clone(),
                payment_response_hash_key: payment_response_hash_key.clone(),
                api_key: api_key.clone(),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Expected ConnectorSpecificConfig::PeachpaymentsV2 with the required \
                             merchant, profile, and authentication fields; received another \
                             connector variant"
                                .to_string(),
                        ),
                        ..Default::default()
                    }
                }
            )),
        }
    }
}

/// Peach Payments `GenericErrorResponseOpenApi` error envelope.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeachpaymentsV2ErrorResponse {
    pub error: PeachpaymentsV2ErrorDetails,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeachpaymentsV2ErrorDetails {
    #[serde(rename = "type")]
    pub error_type: String,
    pub message: String,
    pub code: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeachpaymentsV2RefundStatus {
    Succeeded,
    Failed,
    Pending,
    Review,
    #[serde(other)]
    Unknown,
}

impl From<PeachpaymentsV2RefundStatus> for RefundStatus {
    fn from(status: PeachpaymentsV2RefundStatus) -> Self {
        match status {
            PeachpaymentsV2RefundStatus::Succeeded => Self::Success,
            PeachpaymentsV2RefundStatus::Failed => Self::Failure,
            PeachpaymentsV2RefundStatus::Pending => Self::Pending,
            PeachpaymentsV2RefundStatus::Review => Self::ManualReview,
            PeachpaymentsV2RefundStatus::Unknown => Self::Unknown,
        }
    }
}

/// Complete documented Peach `RefundResponse` DTO. Required fields are plain
/// values; nullable OpenAPI fields remain optional. Additional response keys
/// stay forward-compatible through Serde's default ignore-unknown behavior.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeachpaymentsV2RefundResponse {
    pub refund_id: String,
    pub payment_id: String,
    pub amount: MinorUnit,
    pub currency: Currency,
    pub status: PeachpaymentsV2RefundStatus,
    pub connector: String,
    pub reason: Option<String>,
    pub metadata: Option<serde_json::Value>,
    pub error_message: Option<String>,
    pub error_code: Option<String>,
    pub unified_code: Option<String>,
    pub unified_message: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub profile_id: Option<String>,
    pub merchant_connector_id: Option<String>,
    pub split_refunds: Option<serde_json::Value>,
    pub issuer_error_code: Option<String>,
    pub issuer_error_message: Option<String>,
    pub raw_connector_response: Option<String>,
}

/// Reconciliation snapshot sourced exclusively from the current refund response.
/// Besides feeding the framework's flow-specific integrity objects, this retains
/// every documented field in refund connector metadata for Refund and RSync.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RefundResponseIntegrityObject {
    pub refund_id: String,
    pub payment_id: String,
    pub amount: MinorUnit,
    pub currency: Currency,
    pub status: PeachpaymentsV2RefundStatus,
    pub connector: String,
    pub reason: Option<String>,
    pub metadata: Option<serde_json::Value>,
    pub error_message: Option<String>,
    pub error_code: Option<String>,
    pub unified_code: Option<String>,
    pub unified_message: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub profile_id: Option<String>,
    pub merchant_connector_id: Option<String>,
    pub split_refunds: Option<serde_json::Value>,
    pub issuer_error_code: Option<String>,
    pub issuer_error_message: Option<String>,
    pub raw_connector_response: Option<String>,
}

impl From<&PeachpaymentsV2RefundResponse> for RefundResponseIntegrityObject {
    fn from(response: &PeachpaymentsV2RefundResponse) -> Self {
        Self {
            refund_id: response.refund_id.clone(),
            payment_id: response.payment_id.clone(),
            amount: response.amount,
            currency: response.currency,
            status: response.status,
            connector: response.connector.clone(),
            reason: response.reason.clone(),
            metadata: response.metadata.clone(),
            error_message: response.error_message.clone(),
            error_code: response.error_code.clone(),
            unified_code: response.unified_code.clone(),
            unified_message: response.unified_message.clone(),
            created_at: response.created_at.clone(),
            updated_at: response.updated_at.clone(),
            profile_id: response.profile_id.clone(),
            merchant_connector_id: response.merchant_connector_id.clone(),
            split_refunds: response.split_refunds.clone(),
            issuer_error_code: response.issuer_error_code.clone(),
            issuer_error_message: response.issuer_error_message.clone(),
            raw_connector_response: response.raw_connector_response.clone(),
        }
    }
}

pub(super) fn required_refund_response_id(
    field_name: &'static str,
    value: &str,
    http_code: u16,
) -> Result<String, error_stack::Report<ConnectorError>> {
    if value.trim().is_empty() {
        Err(crate::utils::unexpected_response_fail(
            http_code,
            format!("peachpayments_v2: refund response has a blank required {field_name}"),
        )
        .into())
    } else {
        Ok(value.to_string())
    }
}

pub(super) fn refund_error_details(
    response: &PeachpaymentsV2RefundResponse,
) -> (Option<String>, Option<String>) {
    let code = response
        .error_code
        .clone()
        .or_else(|| response.unified_code.clone())
        .or_else(|| response.issuer_error_code.clone());
    let message = response
        .error_message
        .clone()
        .or_else(|| response.unified_message.clone())
        .or_else(|| response.issuer_error_message.clone());
    (code, message)
}

// =============================================================================
// SHARED PAYMENT/PSYNC RESPONSE
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeachpaymentsV2IntentStatus {
    Succeeded,
    Failed,
    Cancelled,
    CancelledPostCapture,
    Processing,
    RequiresCustomerAction,
    RequiresMerchantAction,
    RequiresPaymentMethod,
    RequiresConfirmation,
    RequiresCapture,
    PartiallyCaptured,
    PartiallyCapturedAndCapturable,
    PartiallyAuthorizedAndRequiresCapture,
    PartiallyCapturedAndProcessing,
    Conflicted,
    Expired,
    #[serde(other)]
    Unknown,
}

impl From<PeachpaymentsV2IntentStatus> for AttemptStatus {
    fn from(status: PeachpaymentsV2IntentStatus) -> Self {
        match status {
            PeachpaymentsV2IntentStatus::Succeeded => Self::Charged,
            PeachpaymentsV2IntentStatus::Failed => Self::Failure,
            PeachpaymentsV2IntentStatus::Cancelled => Self::Voided,
            PeachpaymentsV2IntentStatus::CancelledPostCapture => Self::VoidedPostCapture,
            PeachpaymentsV2IntentStatus::Processing => Self::Pending,
            PeachpaymentsV2IntentStatus::RequiresCustomerAction => Self::AuthenticationPending,
            PeachpaymentsV2IntentStatus::RequiresMerchantAction => Self::Pending,
            PeachpaymentsV2IntentStatus::RequiresPaymentMethod => Self::PaymentMethodAwaited,
            PeachpaymentsV2IntentStatus::RequiresConfirmation => Self::ConfirmationAwaited,
            PeachpaymentsV2IntentStatus::RequiresCapture => Self::Authorized,
            PeachpaymentsV2IntentStatus::PartiallyCaptured => Self::PartialCharged,
            PeachpaymentsV2IntentStatus::PartiallyCapturedAndCapturable => {
                Self::PartialChargedAndChargeable
            }
            PeachpaymentsV2IntentStatus::PartiallyAuthorizedAndRequiresCapture => {
                Self::PartiallyAuthorized
            }
            PeachpaymentsV2IntentStatus::PartiallyCapturedAndProcessing => Self::CaptureInitiated,
            PeachpaymentsV2IntentStatus::Conflicted => Self::Unresolved,
            PeachpaymentsV2IntentStatus::Expired => Self::Expired,
            PeachpaymentsV2IntentStatus::Unknown => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeachpaymentsV2NextActionType {
    RedirectToUrl,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeachpaymentsV2NextAction {
    #[serde(rename = "type")]
    pub next_action_type: PeachpaymentsV2NextActionType,
    pub redirect_to_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeachpaymentsV2PaymentsResponse {
    pub payment_id: String,
    pub merchant_id: String,
    pub status: PeachpaymentsV2IntentStatus,
    pub amount: MinorUnit,
    pub net_amount: MinorUnit,
    pub amount_capturable: MinorUnit,
    pub amount_received: Option<MinorUnit>,
    pub processor_merchant_id: String,
    pub currency: Currency,
    pub payment_method: String,
    pub payment_method_type: Option<String>,
    pub attempt_count: i32,
    pub connector: Option<String>,
    pub merchant_connector_id: Option<String>,
    pub profile_id: Option<Secret<String>>,
    pub client_secret: Option<Secret<String>>,
    pub created: Option<String>,
    pub updated: Option<String>,
    pub next_action: Option<PeachpaymentsV2NextAction>,
    pub connector_transaction_id: Option<String>,
    pub reference_id: Option<String>,
    pub merchant_order_reference_id: Option<String>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub unified_code: Option<String>,
    pub unified_message: Option<String>,
    pub issuer_error_code: Option<String>,
    pub issuer_error_message: Option<String>,
    pub manual_retry_allowed: Option<bool>,
}

/// Reconciliation data retained from the source-of-truth payment response.
/// The framework's integrity check consumes `amount` and `currency`; the full
/// snapshot is additionally retained in connector metadata for later sync and
/// reconciliation work. Secret credential/client material is deliberately not
/// copied into this metadata object.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PaymentResponseIntegrityObject {
    pub payment_id: String,
    pub merchant_id: String,
    pub status: PeachpaymentsV2IntentStatus,
    pub amount: MinorUnit,
    pub net_amount: MinorUnit,
    pub amount_capturable: MinorUnit,
    pub amount_received: Option<MinorUnit>,
    pub processor_merchant_id: String,
    pub currency: Currency,
    pub payment_method: String,
    pub payment_method_type: Option<String>,
    pub attempt_count: i32,
    pub connector: Option<String>,
    pub merchant_connector_id: Option<String>,
    pub created: Option<String>,
    pub updated: Option<String>,
    pub connector_transaction_id: Option<String>,
    pub reference_id: Option<String>,
    pub merchant_order_reference_id: Option<String>,
}

impl From<&PeachpaymentsV2PaymentsResponse> for PaymentResponseIntegrityObject {
    fn from(response: &PeachpaymentsV2PaymentsResponse) -> Self {
        Self {
            payment_id: response.payment_id.clone(),
            merchant_id: response.merchant_id.clone(),
            status: response.status,
            amount: response.amount,
            net_amount: response.net_amount,
            amount_capturable: response.amount_capturable,
            amount_received: response.amount_received,
            processor_merchant_id: response.processor_merchant_id.clone(),
            currency: response.currency,
            payment_method: response.payment_method.clone(),
            payment_method_type: response.payment_method_type.clone(),
            attempt_count: response.attempt_count,
            connector: response.connector.clone(),
            merchant_connector_id: response.merchant_connector_id.clone(),
            created: response.created.clone(),
            updated: response.updated.clone(),
            connector_transaction_id: response.connector_transaction_id.clone(),
            reference_id: response.reference_id.clone(),
            merchant_order_reference_id: response.merchant_order_reference_id.clone(),
        }
    }
}

pub(super) fn redirection_data(
    response: &PeachpaymentsV2PaymentsResponse,
    http_code: u16,
) -> Result<Option<Box<RedirectForm>>, error_stack::Report<ConnectorError>> {
    match response.next_action.as_ref() {
        Some(action) => match action.next_action_type {
            PeachpaymentsV2NextActionType::RedirectToUrl => action
                .redirect_to_url
                .as_ref()
                .filter(|url| !url.trim().is_empty())
                .map(|url| Some(Box::new(RedirectForm::Uri { uri: url.clone() })))
                .ok_or_else(|| {
                    crate::utils::unexpected_response_fail(
                        http_code,
                        "peachpayments_v2: redirect_to_url next action is missing its URL",
                    )
                    .into()
                }),
            PeachpaymentsV2NextActionType::Unknown => Err(crate::utils::unexpected_response_fail(
                http_code,
                "peachpayments_v2: unsupported next_action.type; only redirect_to_url is supported",
            )
            .into()),
        },
        None if response.status == PeachpaymentsV2IntentStatus::RequiresCustomerAction => {
            Err(crate::utils::unexpected_response_fail(
                http_code,
                "peachpayments_v2: requires_customer_action response is missing next_action",
            )
            .into())
        }
        None => Ok(None),
    }
}

pub(super) fn required_payment_response_id(
    value: &str,
    http_code: u16,
) -> Result<String, error_stack::Report<ConnectorError>> {
    if value.trim().is_empty() {
        Err(crate::utils::unexpected_response_fail(
            http_code,
            "peachpayments_v2: payment response has a blank required payment_id",
        )
        .into())
    } else {
        Ok(value.to_string())
    }
}

pub(super) fn in_band_failure(
    response: &PeachpaymentsV2PaymentsResponse,
    http_code: u16,
    payment_id: String,
) -> ErrorResponse {
    let code = response
        .error_code
        .clone()
        .or_else(|| response.unified_code.clone())
        .or_else(|| response.issuer_error_code.clone())
        .unwrap_or_else(|| NO_ERROR_CODE.to_string());
    let message = response
        .error_message
        .clone()
        .or_else(|| response.unified_message.clone())
        .or_else(|| response.issuer_error_message.clone())
        .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string());

    ErrorResponse {
        status_code: http_code,
        code,
        message: message.clone(),
        reason: Some(message),
        attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
        connector_transaction_id: Some(payment_id),
        typed_connector_response: crate::connectors::macros::serialize_typed_connector_payload(
            response,
            "typed_connector_response",
        ),
        ..Default::default()
    }
}
