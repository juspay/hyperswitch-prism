use super::*;

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZiftAuthType {
    user_name: Secret<String>,
    password: Secret<String>,
    account_id: Secret<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RequestType {
    Sale,
    #[serde(rename = "sale-auth")]
    Auth,
    Capture,
    Refund,
    Find,
    Void,
    #[serde(rename = "account-verification")]
    AccountVerification,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub enum AccountType {
    #[serde(rename = "R")]
    PaymentCard,
    #[serde(rename = "S")]
    Savings,
    #[serde(rename = "C")]
    Checking,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransactionIndustryType {
    #[serde(rename = "DM")]
    CardNotPresent,
    #[serde(rename = "RE")]
    CardPresent,
    #[serde(rename = "RS")]
    Restaurant,
    #[serde(rename = "LD")]
    Lodging,
    #[serde(rename = "PT")]
    Petroleum,
    #[serde(rename = "EC")]
    Ecommerce,
}
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub enum HolderType {
    #[serde(rename = "P")]
    Personal,
    #[serde(rename = "O")]
    Organizational,
}

/// API documentation: https://www.postman.com/ziftdev/zift-api/request/ad9u7uo/transaction-charge-sale
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZiftCardPaymentRequest<T: PaymentMethodDataTypes + Serialize + Debug> {
    pub(super) request_type: RequestType,
    #[serde(flatten)]
    pub(super) auth: ZiftAuthType,
    pub(super) account_type: AccountType,
    pub(super) account_number: RawCardNumber<T>,
    pub(super) account_accessory: Secret<String>,
    pub(super) transaction_code: String,
    pub(super) csc: Secret<String>,
    pub(super) transaction_industry_type: TransactionIndustryType,
    pub(super) transaction_category_code: TransactionCategoryCode,
    pub(super) holder_name: Secret<String>,
    pub(super) holder_type: HolderType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) email: Option<Email>,
    pub(super) amount: StringMinorUnit,
    // Billing postal address fields are intentionally omitted following Zift team guidance
    // because they caused production failures.
}
// Mandate payment (MIT - Merchant Initiated)
/// API documentation: https://www.postman.com/ziftdev/zift-api/request/ad9u7uo/transaction-charge-sale
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZiftMandatePaymentRequest {
    pub(super) request_type: RequestType,
    #[serde(flatten)]
    pub(super) auth: ZiftAuthType,
    pub(super) account_type: AccountType,
    pub(super) token: Secret<String>,
    pub(super) account_accessory: Secret<String>,
    // NO csc for MIT payments
    pub(super) transaction_industry_type: TransactionIndustryType,
    pub(super) transaction_category_code: TransactionCategoryCode,
    pub(super) holder_name: Secret<String>,
    pub(super) holder_type: HolderType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) email: Option<Email>,
    pub(super) amount: StringMinorUnit,
    pub(super) transaction_mode_type: TransactionModeType,
    pub(super) transaction_code: String,

    // Required for MIT
    pub(super) transaction_category_type: TransactionCategoryType,
    pub(super) sequence_number: i32,
    // Billing postal address fields are intentionally omitted following Zift team guidance
    // because they caused production failures.
}

// External 3DS payment request
/// API documentation: https://www.postman.com/ziftdev/zift-api/request/ad9u7uo/transaction-charge-sale
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZiftExternalThreeDsPaymentRequest<T: PaymentMethodDataTypes + Serialize + Debug> {
    pub(super) request_type: RequestType,
    #[serde(flatten)]
    pub(super) auth: ZiftAuthType,
    pub(super) account_type: AccountType,
    pub(super) account_number: RawCardNumber<T>,
    pub(super) account_accessory: Secret<String>,
    pub(super) transaction_industry_type: TransactionIndustryType,
    pub(super) transaction_category_code: TransactionCategoryCode,
    pub(super) holder_name: Secret<String>,
    pub(super) holder_type: HolderType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) email: Option<Email>,
    pub(super) transaction_code: String,
    pub(super) amount: StringMinorUnit,
    // 3DS authentication fields
    pub(super) authentication_status: AuthenticationStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) authentication_code: Option<Secret<String>>,
    pub(super) authentication_verification_value: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) authentication_version: Option<Secret<String>>,
}

#[derive(Debug, Serialize)]
pub enum AuthenticationStatus {
    #[serde(rename = "Y")]
    Success,
    #[serde(rename = "A")]
    Attempted,
    #[serde(rename = "U")]
    Unavailable,
}

#[derive(Debug, Serialize)]
pub enum TransactionModeType {
    #[serde(rename = "P")]
    CardPresent,
    #[serde(rename = "N")]
    CardNotPresent,
}
#[derive(Debug, Serialize)]
pub enum TransactionCategoryType {
    #[serde(rename = "R")]
    Recurring,
    #[serde(rename = "I")]
    Installment,
    #[serde(rename = "B")]
    BillPayment,
}
#[derive(Debug, Serialize)]
pub enum TransactionCategoryCode {
    #[serde(rename = "EC")]
    Ecommerce,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ZiftAuthPaymentsResponse {
    pub response_code: String,
    pub response_message: String,
    pub transaction_id: Option<String>,
    pub transaction_code: Option<String>,
    pub token: Option<String>,
}

impl ZiftAuthPaymentsResponse {
    pub fn get_transaction_id(&self, http_code: u16) -> CustomResult<String, ConnectorError> {
        self.transaction_id.clone().ok_or_else(|| {
            Report::new(ConnectorError::response_handling_failed_with_context(
                http_code,
                Some("missing transaction_id in connector response".to_string()),
            ))
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransactionStatus {
    #[serde(rename = "N")]
    Pending,
    #[serde(rename = "P")]
    Processed,
    #[serde(rename = "C")]
    Cancelled,
    #[serde(rename = "R")]
    InRebill,
}

impl TryFrom<&ConnectorSpecificConfig> for ZiftAuthType {
    type Error = Report<IntegrationError>;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        if let ConnectorSpecificConfig::Zift {
            user_name,
            password,
            account_id,
            ..
        } = auth_type
        {
            Ok(Self {
                user_name: user_name.to_owned(),
                password: password.to_owned(),
                account_id: account_id.to_owned(),
            })
        } else {
            Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            })?
        }
    }
}

impl TryFrom<&domain_types::router_request_types::AuthenticationData> for AuthenticationStatus {
    type Error = Report<IntegrationError>;

    fn try_from(
        auth_data: &domain_types::router_request_types::AuthenticationData,
    ) -> Result<Self, Self::Error> {
        // Map authentication status based on trans_status field
        let authentication_status = match auth_data.trans_status {
            Some(common_enums::TransactionStatus::Success) => Self::Success,
            Some(common_enums::TransactionStatus::NotVerified) => Self::Attempted,
            Some(common_enums::TransactionStatus::VerificationNotPerformed)
            | Some(common_enums::TransactionStatus::Rejected)
            | Some(common_enums::TransactionStatus::InformationOnly)
            | Some(common_enums::TransactionStatus::Failure)
            | Some(common_enums::TransactionStatus::ChallengeRequired)
            | Some(common_enums::TransactionStatus::ChallengeRequiredDecoupledAuthentication)
            | Some(common_enums::TransactionStatus::SecurePaymentConfirmationRequired)
            | None => Self::Unavailable,
        };
        Ok(authentication_status)
    }
}
