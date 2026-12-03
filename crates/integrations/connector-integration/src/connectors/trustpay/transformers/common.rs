use super::*;

pub(super) type Error = error_stack::Report<IntegrationError>;

#[allow(dead_code)]
pub struct TrustpayAuthType {
    pub(in crate::connectors::trustpay) api_key: Secret<String>,
    pub(in crate::connectors::trustpay) project_id: Secret<String>,
    pub(in crate::connectors::trustpay) secret_key: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for TrustpayAuthType {
    type Error = Error;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        if let ConnectorSpecificConfig::Trustpay {
            api_key,
            project_id,
            secret_key,
            ..
        } = auth_type
        {
            Ok(Self {
                api_key: api_key.to_owned(),
                project_id: project_id.to_owned(),
                secret_key: secret_key.to_owned(),
            })
        } else {
            Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            }
            .into())
        }
    }
}
pub(super) const CHALLENGE_WINDOW: &str = "1";
pub(super) const PAYMENT_TYPE: &str = "Plain";

#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub struct MerchantIdentification {
    pub project_id: Secret<String>,
}

#[derive(Default, Debug, Serialize, Deserialize, Eq, PartialEq, Clone)]
#[serde(rename_all = "PascalCase")]
pub struct References {
    pub merchant_reference: String,
}

#[derive(Default, Debug, Serialize, Deserialize, Eq, PartialEq, Clone)]
#[serde(rename_all = "PascalCase")]
pub struct Amount {
    pub amount: StringMajorUnit,
    pub currency: String,
}

#[derive(Default, Debug, Serialize, Deserialize, Eq, PartialEq, Clone)]
#[serde(rename_all = "PascalCase")]
pub struct Reason {
    pub code: Option<String>,
    pub reject_reason: Option<String>,
}

#[derive(Default, Debug, Serialize, Deserialize, Eq, PartialEq, Clone)]
#[serde(rename_all = "PascalCase")]
pub struct StatusReasonInformation {
    pub reason: Reason,
}

#[derive(Default, Debug, Serialize, Deserialize, Eq, PartialEq, Clone)]
#[serde(rename_all = "PascalCase")]
pub struct DebtorInformation {
    pub name: Secret<String>,
    pub email: Email,
}

#[derive(Default, Debug, Serialize, Deserialize, Eq, PartialEq, Clone)]
#[serde(rename_all = "PascalCase")]
pub struct BankPaymentInformation {
    pub amount: Amount,
    pub references: References,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub debtor: Option<DebtorInformation>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Clone)]
#[serde(rename_all = "PascalCase")]
pub struct BankPaymentInformationResponse {
    pub status: TrustpayBankRedirectPaymentStatus,
    pub status_reason_information: Option<StatusReasonInformation>,
    pub references: ReferencesResponse,
    pub amount: WebhookAmount,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrustpayPaymentStatusCode {
    // CVV and card validation errors
    EmptyCvvNotAllowed,

    // Authentication and session errors
    SessionRejected,
    UserAuthenticationFailed,
    RiskManagementTimeout,
    PaResValidationFailed,
    ThreeDSecureSystemError,
    DirectoryServerError,
    ThreeDSystemError,
    AuthenticationInvalidFormat,
    AuthenticationSuspectedFraud,

    // Input and parameter errors
    InvalidInputData,
    AmountOutsideBoundaries,
    InvalidOrMissingParameter,

    // Transaction decline reasons
    AdditionalAuthRequired,
    CardNotEnrolledIn3DS,
    AuthenticationError,
    TransactionDeclinedAuth,
    InvalidTransaction1,
    InvalidTransaction2,
    NoDescription,

    // Refund errors
    CannotRefund,
    TooManyTransactions,
    TestAccountsNotAllowed,

    // General decline reasons
    DeclinedUnknownReason,
    DeclinedInvalidCard,
    DeclinedByAuthSystem,
    DeclinedInvalidCvv,
    DeclinedExceedsCredit,
    DeclinedWrongExpiry,
    DeclinedSuspectingManipulation,
    DeclinedCardBlocked,
    DeclinedLimitExceeded,
    DeclinedFrequencyExceeded,
    DeclinedCardLost,
    DeclinedRestrictedCard,
    DeclinedNotPermitted,
    DeclinedPickUpCard,
    DeclinedAccountBlocked,
    DeclinedInvalidConfig,
    AccountClosed,
    InsufficientFunds,
    RejectedByThrottling,
    CountryBlacklisted,
    BinBlacklisted,
    SessionBeingProcessed,

    // Communication errors
    CommunicationError,
    TimeoutUncertainResult,

    // Success or other status
    Unknown,
}

impl TrustpayPaymentStatusCode {
    pub fn error_message(&self) -> &'static str {
        match self {
            Self::EmptyCvvNotAllowed => "Empty CVV for VISA, MASTER not allowed",
            Self::SessionRejected => "Referenced session is rejected (no action possible)",
            Self::UserAuthenticationFailed => "User authentication failed",
            Self::RiskManagementTimeout => "Risk management transaction timeout",
            Self::PaResValidationFailed => "PARes validation failed - problem with signature",
            Self::ThreeDSecureSystemError => "Transaction rejected because of technical error in 3DSecure system",
            Self::DirectoryServerError => "Communication error to VISA/Mastercard Directory Server",
            Self::ThreeDSystemError => "Technical error in 3D system",
            Self::AuthenticationInvalidFormat => "Authentication failed due to invalid message format",
            Self::AuthenticationSuspectedFraud => "Authentication failed due to suspected fraud",
            Self::InvalidInputData => "Invalid input data",
            Self::AmountOutsideBoundaries => "Amount is outside allowed ticket size boundaries",
            Self::InvalidOrMissingParameter => "Invalid or missing parameter",
            Self::AdditionalAuthRequired => "Transaction declined (additional customer authentication required)",
            Self::CardNotEnrolledIn3DS => "Card not enrolled in 3DS",
            Self::AuthenticationError => "Authentication error",
            Self::TransactionDeclinedAuth => "Transaction declined (auth. declined)",
            Self::InvalidTransaction1 => "Invalid transaction",
            Self::InvalidTransaction2 => "Invalid transaction",
            Self::NoDescription => "No description available.",
            Self::CannotRefund => "Cannot refund (refund volume exceeded or tx reversed or invalid workflow)",
            Self::TooManyTransactions => "Referenced session contains too many transactions",
            Self::TestAccountsNotAllowed => "Test accounts not allowed in production",
            Self::DeclinedUnknownReason => "Transaction declined for unknown reason",
            Self::DeclinedInvalidCard => "Transaction declined (invalid card)",
            Self::DeclinedByAuthSystem => "Transaction declined by authorization system",
            Self::DeclinedInvalidCvv => "Transaction declined (invalid CVV)",
            Self::DeclinedExceedsCredit => "Transaction declined (amount exceeds credit)",
            Self::DeclinedWrongExpiry => "Transaction declined (wrong expiry date)",
            Self::DeclinedSuspectingManipulation => "transaction declined (suspecting manipulation)",
            Self::DeclinedCardBlocked => "transaction declined (card blocked)",
            Self::DeclinedLimitExceeded => "Transaction declined (limit exceeded)",
            Self::DeclinedFrequencyExceeded => "Transaction declined (maximum transaction frequency exceeded)",
            Self::DeclinedCardLost => "Transaction declined (card lost)",
            Self::DeclinedRestrictedCard => "Transaction declined (restricted card)",
            Self::DeclinedNotPermitted => "Transaction declined (transaction not permitted)",
            Self::DeclinedPickUpCard => "transaction declined (pick up card)",
            Self::DeclinedAccountBlocked => "Transaction declined (account blocked)",
            Self::DeclinedInvalidConfig => "Transaction declined (invalid configuration data)",
            Self::AccountClosed => "Account Closed",
            Self::InsufficientFunds => "Insufficient Funds",
            Self::RejectedByThrottling => "Rejected by throttling",
            Self::CountryBlacklisted => "Country blacklisted",
            Self::BinBlacklisted => "Bin blacklisted",
            Self::SessionBeingProcessed => "Transaction for the same session is currently being processed, please try again later",
            Self::CommunicationError => "Unexpected communication error with connector/acquirer",
            Self::TimeoutUncertainResult => "Timeout, uncertain result",
            Self::Unknown => ""
}
    }

    pub fn is_failure(&self) -> bool {
        !matches!(self, Self::Unknown)
    }
}

impl From<&str> for TrustpayPaymentStatusCode {
    fn from(status_code: &str) -> Self {
        match status_code {
            "100.100.600" => Self::EmptyCvvNotAllowed,
            "100.350.100" => Self::SessionRejected,
            "100.380.401" => Self::UserAuthenticationFailed,
            "100.380.501" => Self::RiskManagementTimeout,
            "100.390.103" => Self::PaResValidationFailed,
            "100.390.105" => Self::ThreeDSecureSystemError,
            "100.390.111" => Self::DirectoryServerError,
            "100.390.112" => Self::ThreeDSystemError,
            "100.390.115" => Self::AuthenticationInvalidFormat,
            "100.390.118" => Self::AuthenticationSuspectedFraud,
            "100.400.304" => Self::InvalidInputData,
            "100.550.312" => Self::AmountOutsideBoundaries,
            "200.300.404" => Self::InvalidOrMissingParameter,
            "300.100.100" => Self::AdditionalAuthRequired,
            "400.001.301" => Self::CardNotEnrolledIn3DS,
            "400.001.600" => Self::AuthenticationError,
            "400.001.601" => Self::TransactionDeclinedAuth,
            "400.001.602" => Self::InvalidTransaction1,
            "400.001.603" => Self::InvalidTransaction2,
            "400.003.600" => Self::NoDescription,
            "700.400.200" => Self::CannotRefund,
            "700.500.001" => Self::TooManyTransactions,
            "700.500.003" => Self::TestAccountsNotAllowed,
            "800.100.100" => Self::DeclinedUnknownReason,
            "800.100.151" => Self::DeclinedInvalidCard,
            "800.100.152" => Self::DeclinedByAuthSystem,
            "800.100.153" => Self::DeclinedInvalidCvv,
            "800.100.155" => Self::DeclinedExceedsCredit,
            "800.100.157" => Self::DeclinedWrongExpiry,
            "800.100.158" => Self::DeclinedSuspectingManipulation,
            "800.100.160" => Self::DeclinedCardBlocked,
            "800.100.162" => Self::DeclinedLimitExceeded,
            "800.100.163" => Self::DeclinedFrequencyExceeded,
            "800.100.165" => Self::DeclinedCardLost,
            "800.100.168" => Self::DeclinedRestrictedCard,
            "800.100.170" => Self::DeclinedNotPermitted,
            "800.100.171" => Self::DeclinedPickUpCard,
            "800.100.172" => Self::DeclinedAccountBlocked,
            "800.100.190" => Self::DeclinedInvalidConfig,
            "800.100.202" => Self::AccountClosed,
            "800.100.203" => Self::InsufficientFunds,
            "800.120.100" => Self::RejectedByThrottling,
            "800.300.102" => Self::CountryBlacklisted,
            "800.300.401" => Self::BinBlacklisted,
            "800.700.100" => Self::SessionBeingProcessed,
            "900.100.100" => Self::CommunicationError,
            "900.100.300" => Self::TimeoutUncertainResult,
            _ => Self::Unknown,
        }
    }
}

pub(super) fn is_payment_failed(payment_status: &str) -> (bool, &'static str) {
    let status_code = TrustpayPaymentStatusCode::from(payment_status);
    (status_code.is_failure(), status_code.error_message())
}

/// Returns whether the connector status string indicates a successful charge.
/// (Always succeeds; status classification is pure logic.)
pub(super) fn is_payment_successful(payment_status: &str) -> bool {
    match payment_status {
        "000.400.100" => true,
        _ => {
            let allowed_prefixes = [
                "000.000.",
                "000.100.1",
                "000.3",
                "000.6",
                "000.400.01",
                "000.400.02",
                "000.400.04",
                "000.400.05",
                "000.400.06",
                "000.400.07",
                "000.400.08",
                "000.400.09",
            ];
            allowed_prefixes
                .iter()
                .any(|&prefix| payment_status.starts_with(prefix))
        }
    }
}

fn get_pending_status_based_on_redirect_url(redirect_url: Option<Url>) -> enums::AttemptStatus {
    match redirect_url {
        Some(_url) => enums::AttemptStatus::AuthenticationPending,
        None => enums::AttemptStatus::Pending,
    }
}

pub(super) fn get_transaction_status(
    payment_status: Option<String>,
    redirect_url: Option<Url>,
) -> CustomResult<(enums::AttemptStatus, Option<String>), ConnectorError> {
    // We don't get payment_status only in case, when the user doesn't complete the authentication step.
    // If we receive status, then return the proper status based on the connector response
    if let Some(payment_status) = payment_status {
        let (is_failed, failure_message) = is_payment_failed(&payment_status);
        if is_failed {
            Ok((
                enums::AttemptStatus::Failure,
                Some(failure_message.to_string()),
            ))
        } else if is_payment_successful(&payment_status) {
            Ok((enums::AttemptStatus::Charged, None))
        } else {
            let pending_status = get_pending_status_based_on_redirect_url(redirect_url);
            Ok((pending_status, None))
        }
    } else {
        Ok((enums::AttemptStatus::AuthenticationPending, None))
    }
}

#[derive(Debug, Serialize, Deserialize, Eq, PartialEq, Clone)]
pub enum TrustpayBankRedirectPaymentStatus {
    Paid,
    Authorized,
    Rejected,
    Authorizing,
    Pending,
}

impl From<TrustpayBankRedirectPaymentStatus> for enums::AttemptStatus {
    fn from(item: TrustpayBankRedirectPaymentStatus) -> Self {
        match item {
            TrustpayBankRedirectPaymentStatus::Paid => Self::Charged,
            TrustpayBankRedirectPaymentStatus::Rejected => Self::AuthorizationFailed,
            TrustpayBankRedirectPaymentStatus::Authorized => Self::Authorized,
            TrustpayBankRedirectPaymentStatus::Authorizing => Self::Authorizing,
            TrustpayBankRedirectPaymentStatus::Pending => Self::Authorizing,
        }
    }
}

impl From<TrustpayBankRedirectPaymentStatus> for enums::RefundStatus {
    fn from(item: TrustpayBankRedirectPaymentStatus) -> Self {
        match item {
            TrustpayBankRedirectPaymentStatus::Paid => Self::Success,
            TrustpayBankRedirectPaymentStatus::Rejected => Self::Failure,
            _ => Self::Pending,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PaymentsResponseCards {
    pub status: i64,
    pub description: Option<String>,
    pub instance_id: String,
    pub payment_status: Option<String>,
    pub payment_description: Option<String>,
    pub redirect_url: Option<Url>,
    pub redirect_params: Option<HashMap<String, String>>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Clone)]
pub struct ErrorResponseBankRedirect {
    #[serde(rename = "ResultInfo")]
    pub payment_result_info: ResultInfo,
}

#[derive(Debug, Serialize, Deserialize, Eq, PartialEq, Clone)]
#[serde(rename_all = "PascalCase")]
pub struct ReferencesResponse {
    pub payment_request_id: String,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Clone)]
#[serde(rename_all = "PascalCase")]
pub struct SyncResponseBankRedirect {
    pub payment_information: BankPaymentInformationResponse,
}

#[derive(Default, Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub struct ResultInfo {
    pub result_code: i64,
    pub additional_info: Option<String>,
    pub correlation_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "UPPERCASE")]
pub enum CreditDebitIndicator {
    Crdt,
    Dbit,
}

#[derive(strum::Display, Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum WebhookStatus {
    Paid,
    Rejected,
    Refunded,
    Chargebacked,
    #[serde(other)]
    Unknown,
}

impl TryFrom<WebhookStatus> for enums::AttemptStatus {
    type Error = ConnectorError;
    fn try_from(item: WebhookStatus) -> Result<Self, Self::Error> {
        match item {
            WebhookStatus::Paid => Ok(Self::Charged),
            WebhookStatus::Rejected => Ok(Self::AuthorizationFailed),
            _ => Err(ConnectorError::unexpected_response_error_http_status_unknown()),
        }
    }
}

impl TryFrom<WebhookStatus> for enums::RefundStatus {
    type Error = ConnectorError;
    fn try_from(item: WebhookStatus) -> Result<Self, Self::Error> {
        match item {
            WebhookStatus::Paid => Ok(Self::Success),
            WebhookStatus::Refunded => Ok(Self::Success),
            WebhookStatus::Rejected => Ok(Self::Failure),
            _ => Err(ConnectorError::unexpected_response_error_http_status_unknown()),
        }
    }
}

#[derive(Default, Debug, Serialize, Deserialize, Eq, PartialEq, Clone)]
#[serde(rename_all = "PascalCase")]
pub struct WebhookReferences {
    pub merchant_reference: Option<String>,
    pub payment_id: Option<String>,
    pub payment_request_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub struct WebhookAmount {
    pub amount: FloatMajorUnit,
    pub currency: enums::Currency,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub struct WebhookPaymentInformation {
    pub credit_debit_indicator: CreditDebitIndicator,
    pub references: WebhookReferences,
    pub status: WebhookStatus,
    pub amount: WebhookAmount,
    pub status_reason_information: Option<StatusReasonInformation>,
}

pub(super) fn get_full_name(
    billing_first_name: Secret<String>,
    billing_last_name: Option<Secret<String>>,
) -> Secret<String> {
    match billing_last_name {
        Some(last_name) => format!("{} {}", billing_first_name.peek(), last_name.peek()).into(),
        None => billing_first_name,
    }
}
