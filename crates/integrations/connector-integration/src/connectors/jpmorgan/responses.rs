use hyperswitch_masking::Secret;
use serde::{Deserialize, Serialize};

use crate::connectors::jpmorgan::requests;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct JpmorganAuthUpdateResponse {
    pub access_token: Secret<String>,
    pub scope: Option<String>,
    pub token_type: String,
    pub expires_in: i64,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganErrorResponse {
    pub response_status: JpmorganTransactionStatus,
    pub response_code: String,
    pub response_message: Option<String>,
    pub validation_errors: Option<Vec<JpmorganValidationError>>,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganValidationError {
    pub code: Option<String>,
    pub message: Option<String>,
    pub entity: Option<String>,
}

fn detailed_error_message(
    response_message: Option<String>,
    validation_errors: Option<&[JpmorganValidationError]>,
) -> Option<String> {
    let validation_messages = validation_errors
        .unwrap_or_default()
        .iter()
        .filter_map(|error| error.message.as_deref())
        .filter(|message| !message.is_empty())
        .collect::<Vec<_>>();

    match (response_message, validation_messages.is_empty()) {
        (Some(message), true) => Some(message),
        (Some(message), false) => Some(format!("{message}: {}", validation_messages.join("; "))),
        (None, false) => Some(validation_messages.join("; ")),
        (None, true) => None,
    }
}

impl JpmorganErrorResponse {
    pub fn detailed_error_message(&self) -> Option<String> {
        detailed_error_message(
            self.response_message.clone(),
            self.validation_errors.as_deref(),
        )
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct JpmorganOAuthErrorResponse {
    pub error: String,
    pub error_description: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum JpmorganApiErrorResponse {
    Payment(JpmorganErrorResponse),
    OAuth(JpmorganOAuthErrorResponse),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "UPPERCASE")]
pub enum JpmorganTransactionStatus {
    Success,
    Denied,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "UPPERCASE")]
pub enum JpmorganResponseStatus {
    Success,
    Denied,
    Error,
}

#[derive(Debug, Default, Serialize, Deserialize, Clone)]
#[serde(rename_all = "UPPERCASE")]
pub enum JpmorganTransactionState {
    Closed,
    Authorized,
    Voided,
    #[default]
    Pending,
    Declined,
    Error,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganPaymentsResponse {
    pub transaction_id: String,
    pub request_id: String,
    pub transaction_state: JpmorganTransactionState,
    pub response_status: JpmorganTransactionStatus,
    pub response_code: String,
    pub response_message: Option<String>,
    pub validation_errors: Option<Vec<JpmorganValidationError>>,
    pub host_message: Option<String>,
    pub amount: Option<common_utils::types::MinorUnit>,
    pub partial_authorization: Option<bool>,
    pub payment_method_type: Option<PaymentMethodType>,
    pub capture_method: Option<requests::CapMethod>,
    pub network_response: Option<NetworkResponse>,
}

impl JpmorganPaymentsResponse {
    pub fn detailed_error_message(&self) -> Option<String> {
        detailed_error_message(
            self.response_message.clone(),
            self.validation_errors.as_deref(),
        )
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PaymentMethodType {
    pub card: Option<Card>,
    pub ach: Option<AchResponse>,
}

impl PaymentMethodType {
    pub(super) fn network_response(&self) -> Option<&NetworkResponse> {
        self.card.as_ref()?.network_response.as_ref()
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AchResponse {
    pub account_number: Option<Secret<String>>,
    pub account_type: Option<String>,
    pub financial_institution_routing_number: Option<Secret<String>>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub expiry: Option<ExpiryResponse>,
    pub card_type: Option<Secret<String>>,
    pub card_type_name: Option<Secret<String>>,
    pub masked_account_number: Option<Secret<String>>,
    pub card_type_indicators: Option<CardTypeIndicators>,
    pub network_response: Option<NetworkResponse>,
    pub payment_tokens: Option<Vec<PaymentToken>>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PaymentToken {
    pub token_provider: Option<String>,
    pub token_number: Option<Secret<String>>,
    pub response_status: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct NetworkResponse {
    pub address_verification_result: Option<String>,
    pub address_verification_result_code: Option<String>,
    pub card_verification_result: Option<String>,
    pub card_verification_result_code: Option<String>,
    pub network_transaction_id: Option<String>,
    pub transaction_link_id: Option<String>,
    pub network_response_code: Option<String>,
    pub additional_data: Option<AdditionalNetworkResponseData>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AdditionalNetworkResponseData {
    pub merchant_advice_code: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ExpiryResponse {
    pub month: Option<Secret<i32>>,
    pub year: Option<Secret<i32>>,
}

#[derive(Debug, Eq, PartialEq, Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CardTypeIndicators {
    pub issuance_country_code: Option<Secret<String>>,
    pub is_durbin_regulated: Option<bool>,
    pub card_product_types: Option<Secret<Vec<String>>>,
}

#[derive(Debug, Serialize, Default, Deserialize, Clone)]
pub enum RefundStatus {
    Succeeded,
    Failed,
    #[default]
    Processing,
}

impl From<RefundStatus> for common_enums::RefundStatus {
    fn from(item: RefundStatus) -> Self {
        match item {
            RefundStatus::Succeeded => Self::Success,
            RefundStatus::Failed => Self::Failure,
            RefundStatus::Processing => Self::Pending,
        }
    }
}

impl From<(JpmorganResponseStatus, JpmorganTransactionState)> for RefundStatus {
    fn from(
        (response_status, transaction_state): (JpmorganResponseStatus, JpmorganTransactionState),
    ) -> Self {
        match response_status {
            JpmorganResponseStatus::Success => match transaction_state {
                JpmorganTransactionState::Voided | JpmorganTransactionState::Closed => {
                    Self::Succeeded
                }
                JpmorganTransactionState::Declined | JpmorganTransactionState::Error => {
                    Self::Failed
                }
                JpmorganTransactionState::Pending | JpmorganTransactionState::Authorized => {
                    Self::Processing
                }
            },
            JpmorganResponseStatus::Denied | JpmorganResponseStatus::Error => Self::Failed,
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganRefundResponse {
    pub transaction_id: String,
    pub request_id: String,
    pub transaction_state: JpmorganTransactionState,
    pub response_status: JpmorganResponseStatus,
    pub response_code: String,
    pub response_message: Option<String>,
}

/// Client Authentication Token response — wraps the OAuth2 token response.
/// The access_token serves as the client authentication token for SDK initialization.
#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct JpmorganClientAuthResponse {
    pub access_token: Secret<String>,
    pub scope: Option<String>,
    pub token_type: String,
    pub expires_in: i64,
}

pub type JpmorganCaptureResponse = JpmorganPaymentsResponse;
pub type JpmorganVoidResponse = JpmorganPaymentsResponse;
/// VoidPC (post-capture void/reversal) response — JPMorgan returns the same payment
/// response shape for both pre-capture void and post-capture void operations.
pub type JpmorganVoidPcResponse = JpmorganPaymentsResponse;
pub type JpmorganRSyncResponse = JpmorganRefundResponse;
#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganVerificationResponse {
    pub transaction_id: String,
    pub request_id: String,
    pub currency: common_enums::Currency,
    pub response_status: JpmorganVerificationStatus,
    pub response_code: String,
    pub response_message: String,
    pub host_message: String,
    pub payment_method_type: PaymentMethodType,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(rename_all = "UPPERCASE")]
pub enum JpmorganVerificationStatus {
    Success,
    Denied,
    Error,
    #[serde(other)]
    Unknown,
}

pub type JpmorganSetupMandateResponse = JpmorganVerificationResponse;

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(untagged)]
pub enum JpmorganPSyncResponse {
    Payment(Box<JpmorganPaymentsResponse>),
    Verification(Box<JpmorganVerificationResponse>),
}
pub type JpmorganRepeatPaymentResponse = JpmorganPaymentsResponse;
