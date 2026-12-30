use super::*;

// ===== CONSTANTS =====
pub(super) const TRUSTPAYMENTS_API_VERSION: &str = "1.00";
pub(super) const TRUSTPAYMENTS_ACCOUNT_TYPE_ECOM: &str = "ECOM";
pub(super) const TRUSTPAYMENTS_CREDENTIALS_ON_FILE: &str = "1";

// ===== ENUMS =====
#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TrustpaymentsRequestType {
    Auth,
    Transactionquery,
    Transactionupdate,
    Refund,
}

impl TrustpaymentsRequestType {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Auth => "AUTH",
            Self::Transactionquery => "TRANSACTIONQUERY",
            Self::Transactionupdate => "TRANSACTIONUPDATE",
            Self::Refund => "REFUND",
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TrustpaymentsSettleStatus {
    /// Automatic capture - will be settled automatically
    #[serde(rename = "0")]
    AutomaticCapture,
    /// Settled and being processed
    #[serde(rename = "1")]
    SettledPending,
    /// Fully settled and completed
    #[serde(rename = "100")]
    SettledComplete,
    /// Manual capture - suspended, requires manual capture
    #[serde(rename = "2")]
    ManualCapture,
    /// Cancelled/Reversed
    #[serde(rename = "3")]
    Cancelled,
}

// ===== AUTHENTICATION =====
// Trust Payments requires 3 credentials:
// 1. username - for Basic Auth and as "alias" in request
// 2. password - for Basic Auth
// 3. site_reference - for "sitereference" in request body
#[derive(Debug, Clone)]
pub struct TrustpaymentsAuthType {
    pub username: Secret<String>,       // api_key → username/alias
    pub password: Secret<String>,       // key1 → password
    pub site_reference: Secret<String>, // api_secret → sitereference
}

impl TrustpaymentsAuthType {
    pub fn generate_basic_auth(&self) -> Secret<String> {
        let credentials = format!("{}:{}", self.username.peek(), self.password.peek());
        let encoded = base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            credentials.as_bytes(),
        );
        Secret::new(format!("Basic {encoded}"))
    }
}

impl TryFrom<&ConnectorSpecificConfig> for TrustpaymentsAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Trustpayments {
                username,
                password,
                site_reference,
                ..
            } => Ok(Self {
                username: username.to_owned(),
                password: password.to_owned(),
                site_reference: site_reference.to_owned(),
            }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            })?,
        }
    }
}

// ===== AUTHORIZE REQUEST =====
#[derive(Debug, Serialize)]
pub struct TrustpaymentsAuthorizeRequest {
    pub alias: String,
    pub version: String,
    pub request: Vec<TrustpaymentsAuthRequest>,
}

#[derive(Debug, Serialize)]
pub struct TrustpaymentsAuthRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accounttypedescription: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authmethod: Option<String>,
    pub baseamount: StringMinorUnit,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub billingfirstname: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub billinglastname: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credentialsonfile: Option<String>,
    pub currencyiso3a: Currency,
    pub orderreference: String,
    pub requesttypedescriptions: Vec<TrustpaymentsRequestType>,
    pub sitereference: Secret<String>,
    pub settlestatus: TrustpaymentsSettleStatus,
    #[serde(flatten)]
    pub payment_method: TrustpaymentsPaymentMethod,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum TrustpaymentsPaymentMethod {
    Card(TrustpaymentsCardData),
    GooglePay(Box<TrustpaymentsGooglePayData>),
    ApplePay(Box<TrustpaymentsApplePayData>),
}

#[derive(Debug, Serialize)]
pub struct TrustpaymentsCardData {
    pub pan: Secret<String>,
    pub expirydate: Secret<String>,
    pub securitycode: Secret<String>,
}

#[derive(Debug, Serialize)]
pub struct TrustpaymentsGooglePayData {
    pub pan: Secret<String>,
    pub expirydate: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tavv: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eci: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokenisedpayment: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokentype: Option<String>,
    pub walletsource: String,
}

#[derive(Debug, Serialize)]
pub struct TrustpaymentsApplePayData {
    pub pan: Secret<String>,
    pub expirydate: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tavv: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eci: Option<String>,
    pub walletdisplayname: String,
    pub walletsource: String,
}

// ===== AUTHORIZE RESPONSE =====
#[derive(Debug, Deserialize, Serialize)]
pub struct TrustpaymentsAuthorizeResponse {
    pub requestreference: String,
    pub version: String,
    // Trust Payments API inconsistently uses "response" and "responses"
    #[serde(alias = "response")]
    pub responses: Vec<TrustpaymentsAuthResponse>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct TrustpaymentsAuthResponse {
    pub errorcode: String,
    pub errormessage: String,
    pub transactionreference: Option<String>,
    pub authcode: Option<String>,
    pub baseamount: Option<StringMinorUnit>,
    pub currencyiso3a: Option<Currency>,
    pub settlestatus: Option<TrustpaymentsSettleStatus>,
    pub requesttypedescription: String,
    pub paymenttypedescription: Option<String>,
    pub maskedpan: Option<Secret<String>>,
    pub tokenisedpayment: Option<String>,
    pub tokentype: Option<String>,
}

// ===== PSYNC REQUEST =====
#[derive(Debug, Serialize)]
pub struct TrustpaymentsPSyncRequest {
    pub alias: String,
    pub version: String,
    pub request: Vec<TrustpaymentsPSyncRequestItem>,
}

#[derive(Debug, Serialize)]
pub struct TrustpaymentsPSyncRequestItem {
    pub requesttypedescriptions: Vec<TrustpaymentsRequestType>,
    pub filter: TrustpaymentsFilter,
}

#[derive(Debug, Serialize)]
pub struct TrustpaymentsFilter {
    pub sitereference: Vec<TrustpaymentsFilterValue>,
    pub transactionreference: Vec<TrustpaymentsFilterValue>,
}

#[derive(Debug, Serialize)]
pub struct TrustpaymentsFilterValue {
    pub value: String,
}

// ===== PSYNC RESPONSE =====
#[derive(Debug, Deserialize, Serialize)]
pub struct TrustpaymentsPSyncResponse {
    pub requestreference: String,
    pub version: String,
    // Trust Payments API inconsistently uses "response" and "responses"
    #[serde(alias = "responses")]
    pub response: Vec<TrustpaymentsPSyncResponseItem>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct TrustpaymentsPSyncResponseItem {
    pub errorcode: String,
    pub errormessage: String,
    pub found: Option<String>,
    pub records: Option<Vec<TrustpaymentsTransactionRecord>>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct TrustpaymentsTransactionRecord {
    pub errorcode: String,
    pub errormessage: String,
    pub transactionreference: String,
    pub authcode: Option<String>,
    pub baseamount: Option<StringMinorUnit>,
    pub currencyiso3a: Option<Currency>,
    pub settlestatus: Option<TrustpaymentsSettleStatus>,
    pub requesttypedescription: String,
    pub paymenttypedescription: Option<String>,
    pub maskedpan: Option<Secret<String>>,
}

// ===== CAPTURE RESPONSE =====
#[derive(Debug, Deserialize, Serialize)]
pub struct TrustpaymentsCaptureResponse {
    pub requestreference: String,
    pub version: String,
    // Trust Payments API inconsistently uses "response" and "responses"
    #[serde(alias = "responses")]
    pub response: Vec<TrustpaymentsCaptureResponseItem>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct TrustpaymentsCaptureResponseItem {
    pub errorcode: String,
    pub errormessage: String,
    pub requesttypedescription: String,
    pub transactionstartedtimestamp: Option<String>,
    pub operatorname: Option<String>,
}
