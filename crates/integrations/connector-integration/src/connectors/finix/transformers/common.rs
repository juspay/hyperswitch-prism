use super::*;

#[derive(Debug, Clone)]
pub struct FinixAuthType {
    pub finix_user_name: Secret<String>,
    pub finix_password: Secret<String>,
    pub merchant_id: Secret<String>,
    pub merchant_identity_id: Secret<String>,
}

impl TryFrom<&ConnectorAuthType> for FinixAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorAuthType) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorAuthType::MultiAuthKey {
                api_key,
                api_secret,
                key1,
                key2,
            } => Ok(Self {
                finix_user_name: api_key.to_owned(),
                finix_password: api_secret.to_owned(),
                merchant_id: key1.to_owned(),
                merchant_identity_id: key2.to_owned(),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: Default::default()
                }
            )),
        }
    }
}

impl TryFrom<&ConnectorSpecificConfig> for FinixAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Finix {
                finix_user_name,
                finix_password,
                merchant_identity_id,
                merchant_id,
                ..
            } => Ok(Self {
                finix_user_name: finix_user_name.clone(),
                finix_password: finix_password.clone(),
                merchant_id: merchant_id.clone(),
                merchant_identity_id: merchant_identity_id.clone(),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: Default::default()
                }
            )),
        }
    }
}

impl FinixAuthType {
    pub fn generate_basic_auth(&self) -> String {
        let credentials = format!(
            "{}:{}",
            self.finix_user_name.peek(),
            self.finix_password.peek()
        );
        base64::Engine::encode(&base64::engine::general_purpose::STANDARD, credentials)
    }
}

#[derive(Debug, Clone)]
pub enum FinixId {
    Auth(String),
    Transfer(String),
}

impl From<String> for FinixId {
    fn from(id: String) -> Self {
        if id.starts_with("AU") {
            Self::Auth(id)
        } else if id.starts_with("TR") {
            Self::Transfer(id)
        } else {
            // Default to Auth if prefix doesn't match
            tracing::warn!("Unrecognized Finix ID prefix: {}", id);
            Self::Auth(id)
        }
    }
}

impl std::fmt::Display for FinixId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Auth(id) => write!(f, "{}", id),
            Self::Transfer(id) => write!(f, "{}", id),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct FinixAddress {
    pub line1: Option<Secret<String>>,
    pub line2: Option<Secret<String>>,
    pub city: Option<String>,
    pub region: Option<Secret<String>>,
    pub postal_code: Option<Secret<String>>,
    pub country: Option<CountryAlpha3>,
}

pub type FinixTags = HashMap<String, String>;

#[derive(Debug, Serialize)]
pub struct FinixCreatePaymentInstrumentRequest {
    #[serde(rename = "type")]
    pub instrument_type: FinixPaymentInstrumentType,
    pub name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub security_code: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expiration_month: Option<Secret<i8>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expiration_year: Option<Secret<i32>>,
    pub identity: String,
    pub tags: Option<FinixTags>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<FinixAddress>,
    // HS emits these as explicit `null` (no skip_serializing_if) for card payment instruments;
    // mirror that so the shadow request bodies match. Finix derives card_brand/card_type from the
    // PAN, so they stay None for cards; merchant_identity/third_party_token carry values only for
    // wallet (Google/Apple Pay) tokenization.
    pub card_brand: Option<String>,
    pub card_type: Option<String>,
    pub additional_data: Option<HashMap<String, String>>,
    pub merchant_identity: Option<Secret<String>>,
    pub third_party_token: Option<Secret<String>>,
    // Bank account specific fields for ACH
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_number: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bank_code: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_type: Option<FinixAccountType>,
}

// Finix bank-account `account_type` enum.
// See https://finix.com/docs/api/tag/Payment-Instruments/operation/createPaymentInstrument
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FinixAccountType {
    Checking,
    Savings,
    BusinessChecking,
    BusinessSavings,
}

impl From<&common_enums::BankHolderType> for FinixAccountType {
    fn from(holder_type: &common_enums::BankHolderType) -> Self {
        match holder_type {
            common_enums::BankHolderType::Personal => Self::Checking,
            common_enums::BankHolderType::Business => Self::BusinessChecking,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub enum FinixPaymentInstrumentType {
    #[serde(rename = "PAYMENT_CARD")]
    PaymentCard,
    #[serde(rename = "GOOGLE_PAY")]
    GooglePay,
    #[serde(rename = "APPLE_PAY")]
    ApplePay,
    #[serde(rename = "BANK_ACCOUNT")]
    BankAccount,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FinixInstrumentResponse {
    // `id` is treated as the success indicator: a 2xx with no `id` (or `enabled: false`)
    // is surfaced as a payment failure rather than silently mapped to a success.
    pub id: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub application: Option<String>,
    pub identity: Option<String>,
    #[serde(rename = "type")]
    pub instrument_type: Option<FinixPaymentInstrumentType>,
    pub tags: Option<FinixTags>,
    pub card_type: Option<String>,
    pub card_brand: Option<String>,
    pub fingerprint: Option<String>,
    pub name: Option<Secret<String>>,
    pub currency: Option<Currency>,
    #[serde(default)]
    pub enabled: bool,
    pub disabled_code: Option<String>,
    pub disabled_message: Option<String>,
}

// AUTHORIZE FLOW - REQUEST/RESPONSE

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FinixPaymentThreeDSecure {
    pub cardholder_authentication: Secret<String>,
    pub electronic_commerce_indicator: String,
    pub transaction_id: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct FinixPaymentsRequest {
    pub amount: MinorUnit,
    pub currency: Currency,
    pub source: String,
    pub merchant: String,
    pub tags: Option<serde_json::Value>,
    pub fraud_session_id: Option<String>,
    #[serde(rename = "3d_secure_authentication")]
    pub three_d_secure_authentication: Option<FinixPaymentThreeDSecure>,
    pub idempotency_id: Option<String>,
    pub statement_descriptor: Option<String>,
}

pub type FinixAuthorizeRequest = FinixPaymentsRequest;

#[derive(Debug, Serialize, Deserialize)]
pub struct FinixAuthorizeResponse {
    pub id: String,
    pub amount: MinorUnit,
    pub currency: Currency,
    pub state: FinixPaymentStatus,
    #[serde(rename = "_links")]
    pub links: Option<FinixLinks>,
    pub failure_code: Option<String>,
    pub failure_message: Option<String>,
    pub transfer: Option<String>,
    pub address_verification: Option<String>,
    pub source: Option<Secret<String>>,
    pub network_details: Option<FinixNetworkDetails>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct FinixNetworkDetails {
    pub brand: Option<String>,
    pub authorization_code: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FinixLinks {
    #[serde(rename = "self")]
    pub self_: Option<FinixLink>,
    pub application: Option<FinixLink>,
    pub merchant_identity: Option<FinixLink>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FinixLink {
    pub href: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FinixPaymentStatus {
    Succeeded,
    Failed,
    Pending,
    Canceled,
    Unknown,
}

impl From<&FinixPaymentStatus> for AttemptStatus {
    fn from(status: &FinixPaymentStatus) -> Self {
        match status {
            FinixPaymentStatus::Succeeded => Self::Charged,
            FinixPaymentStatus::Failed => Self::Failure,
            FinixPaymentStatus::Pending => Self::Pending,
            FinixPaymentStatus::Canceled => Self::Voided,
            FinixPaymentStatus::Unknown => Self::Pending,
        }
    }
}

// Common response struct for payment operations (PSync, Capture, Void, etc.)
#[derive(Debug, Serialize, Deserialize)]
pub struct FinixPaymentsResponse {
    pub id: String,
    pub amount: MinorUnit,
    pub currency: Currency,
    #[serde(alias = "status")]
    pub state: FinixPaymentStatus,
    #[serde(rename = "_links")]
    pub links: Option<FinixLinks>,
    pub failure_code: Option<String>,
    pub failure_message: Option<String>,
    pub messages: Option<Vec<String>>,
    pub transfer: Option<String>,
    pub is_void: Option<bool>,
    // Stored Payment Instrument backing this transaction (PI...). Hyperswitch maps this
    // into `mandate_reference.connector_mandate_id` so the sync response stays in parity.
    pub source: Option<Secret<String>>,
    // AVS / network details echoed by Finix; surfaced into `connector_response` to mirror HS.
    pub address_verification: Option<String>,
    pub network_details: Option<FinixNetworkDetails>,
}
