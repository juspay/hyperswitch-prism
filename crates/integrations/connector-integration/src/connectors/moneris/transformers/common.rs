use super::*;

pub struct MonerisAuthType {
    pub(in crate::connectors::moneris) client_id: Secret<String>,
    pub(in crate::connectors::moneris) client_secret: Secret<String>,
    pub(in crate::connectors::moneris) merchant_id: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for MonerisAuthType {
    type Error = Report<IntegrationError>;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Moneris {
                client_secret,
                merchant_id,
                client_id,
                ..
            } => Ok(Self {
                client_id: client_id.to_owned(),
                client_secret: client_secret.to_owned(),
                merchant_id: merchant_id.to_owned(),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: IntegrationErrorContext {
                        suggested_action: Some(
                            "Configure this merchant account's Moneris connector with a \
                             client_id, client_secret and merchant_id (ConnectorSpecificConfig::Moneris)."
                                .to_string(),
                        ),
                        doc_url: None,
                        additional_context: Some(
                            "The connector_config passed to MonerisAuthType::try_from was not \
                             the ConnectorSpecificConfig::Moneris variant — either a different \
                             connector's config was routed to Moneris, or Moneris's client_id/ \
                             client_secret/merchant_id were never configured for this merchant account."
                                .to_string(),
                        ),
                    }
                }
            )),
        }
    }
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EcommerceIndicator {
    MailTelephoneOrderSingle,
    MailTelephoneOrderRecurring,
    MailTelephoneOrderInstalment,
    MailTelephoneOrderUnknown,
    AuthenticatedEcommerce,
    NonAuthenticatedEcommerce,
    SslMerchant,
}

pub(super) fn derive_ecommerce_indicator(
    channel: Option<&PaymentChannel>,
    mit_category: Option<&MitCategory>,
    is_three_ds: bool,
    is_authenticated: bool,
    is_recurring: bool,
) -> EcommerceIndicator {
    if !matches!(
        channel,
        Some(PaymentChannel::MailOrder | PaymentChannel::TelephoneOrder)
    ) {
        return match (is_three_ds, is_authenticated) {
            (true, true) => EcommerceIndicator::AuthenticatedEcommerce,
            (true, false) => EcommerceIndicator::NonAuthenticatedEcommerce,
            (false, _) => EcommerceIndicator::SslMerchant,
        };
    }

    match mit_category {
        Some(MitCategory::Installment) => EcommerceIndicator::MailTelephoneOrderInstalment,
        Some(MitCategory::Recurring | MitCategory::Subscription) => {
            EcommerceIndicator::MailTelephoneOrderRecurring
        }
        None if is_recurring => EcommerceIndicator::MailTelephoneOrderRecurring,
        None => EcommerceIndicator::MailTelephoneOrderSingle,
        Some(MitCategory::Unscheduled | MitCategory::Resubmission) => {
            EcommerceIndicator::MailTelephoneOrderUnknown
        }
    }
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PaymentIndicator {
    UnscheduledCredentialOnFile,
    Recurring,
    MerchantInitiated,
    VariableRecurring,
    CustomerInitiated,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PaymentInformation {
    First,
    Subsequent,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CredentialOnFileInformation {
    pub(super) payment_indicator: PaymentIndicator,
    pub(super) payment_information: PaymentInformation,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) issuer_id: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
#[serde(untagged)]
pub enum PaymentMethod<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    Card(PaymentMethodCard<T>),
    PaymentMethodId(PaymentMethodId),
    ApplePayDecrypted(PaymentMethodApplePayDecrypted),
    GooglePayDecrypted(PaymentMethodGooglePayDecrypted),
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PaymentMethodCard<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    pub(super) payment_method_source: PaymentMethodSource,
    pub(super) card: MonerisCard<T>,
    pub(super) store_payment_method: StorePaymentMethod,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PaymentMethodId {
    pub(super) payment_method_source: PaymentMethodSource,
    pub(super) payment_method_id: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) credential_on_file_information: Option<CredentialOnFileInformation>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PaymentMethodSource {
    Card,
    PaymentMethodId,
    ApplePayEncrypted,
    ApplePayDecrypted,
    GooglePayEncrypted,
    GooglePayDecrypted,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WalletIndicator {
    InApplication,
    InBrowser,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MonerisCardBrand {
    Mastercard,
    Visa,
    AmericanExpress,
    Interac,
    Discover,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ApplePayDataType {
    ThreeDSecure,
    Emv,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum GooglePayWalletSource {
    Card,
    TokenizedCard,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PaymentMethodApplePayDecrypted {
    pub(super) payment_method_source: PaymentMethodSource,
    pub(super) application_primary_account_number: Secret<String>,
    pub(super) expiry_month: Secret<i64>,
    pub(super) expiry_year: Secret<i64>,
    pub(super) data_type: ApplePayDataType,
    pub(super) cryptogram: Secret<String>,
    pub(super) card_brand: MonerisCardBrand,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) wallet_ecommerce_indicator: Option<String>,
    pub(super) wallet_indicator: WalletIndicator,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) device_manufacturer_identifier: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) store_payment_method: Option<StorePaymentMethod>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) credential_on_file_information: Option<CredentialOnFileInformation>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GooglePayDecryptedCardDetails {
    pub(super) personal_account_number: Secret<String>,
    pub(super) expiry_month: Secret<i64>,
    pub(super) expiry_year: Secret<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) authentication_method: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) cryptogram: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) wallet_ecommerce_indicator: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PaymentMethodGooglePayDecrypted {
    pub(super) payment_method_source: PaymentMethodSource,
    pub(super) wallet_source: GooglePayWalletSource,
    pub(super) card_brand: MonerisCardBrand,
    pub(super) wallet_indicator: WalletIndicator,
    pub(super) card_details: GooglePayDecryptedCardDetails,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) store_payment_method: Option<StorePaymentMethod>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) credential_on_file_information: Option<CredentialOnFileInformation>,
}

#[derive(Default, Debug, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MonerisCard<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    pub(super) card_number: RawCardNumber<T>,
    pub(super) expiry_month: Secret<i64>,
    pub(super) expiry_year: Secret<i64>,
    pub(super) card_security_code: Secret<String>,
}

#[derive(Debug, Serialize, Eq, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum StorePaymentMethod {
    DoNotStore,
    CardholderInitiated,
    MerchantInitiated,
}

impl TryFrom<&str> for MonerisCardBrand {
    type Error = Report<IntegrationError>;

    fn try_from(network: &str) -> Result<Self, Self::Error> {
        // Uppercase normalises Apple Pay ("masterCard", "amex") and Google Pay ("MASTERCARD")
        // to match the SCREAMING_SNAKE_CASE serde aliases on common_enums::CardNetwork.
        let card_network: common_enums::CardNetwork =
            serde_json::from_value(serde_json::Value::String(network.to_uppercase()))
                .change_context(IntegrationError::NotSupported {
                    message: format!(
                        "Card network '{}' is not supported by Moneris wallet",
                        network
                    ),
                    connector: "Moneris",
                    context: IntegrationErrorContext {
                        suggested_action: Some(
                            "Use a Mastercard, Visa, American Express, Interac, or Discover card \
                             with Apple Pay or Google Pay."
                                .to_string(),
                        ),
                        doc_url: None,
                        additional_context: Some(format!(
                            "Moneris wallet received unrecognised card network string: '{}'",
                            network
                        )),
                    },
                })?;
        Self::try_from(card_network)
    }
}

impl TryFrom<common_enums::CardNetwork> for MonerisCardBrand {
    type Error = Report<IntegrationError>;

    fn try_from(network: common_enums::CardNetwork) -> Result<Self, Self::Error> {
        match network {
            common_enums::CardNetwork::Mastercard => Ok(Self::Mastercard),
            common_enums::CardNetwork::Visa => Ok(Self::Visa),
            common_enums::CardNetwork::AmericanExpress => Ok(Self::AmericanExpress),
            common_enums::CardNetwork::Interac => Ok(Self::Interac),
            common_enums::CardNetwork::Discover => Ok(Self::Discover),
            other => Err(error_stack::report!(IntegrationError::NotSupported {
                message: format!(
                    "Card network '{:?}' is not supported by Moneris wallet",
                    other
                ),
                connector: "Moneris",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Use a Mastercard, Visa, American Express, Interac, or Discover card \
                         with Apple Pay or Google Pay."
                            .to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(format!(
                        "Moneris wallet does not support card network: {:?}",
                        other
                    )),
                },
            })),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MonerisPaymentStatus {
    Succeeded,
    #[default]
    Processing,
    Canceled,
    Declined,
    DeclinedRetry,
    Authorized,
    Incremented,
}

impl From<MonerisPaymentStatus> for common_enums::AttemptStatus {
    fn from(item: MonerisPaymentStatus) -> Self {
        match item {
            MonerisPaymentStatus::Succeeded => Self::Charged,
            MonerisPaymentStatus::Authorized | MonerisPaymentStatus::Incremented => {
                Self::Authorized
            }
            MonerisPaymentStatus::Canceled => Self::Voided,
            MonerisPaymentStatus::Declined | MonerisPaymentStatus::DeclinedRetry => Self::Failure,
            MonerisPaymentStatus::Processing => Self::Pending,
        }
    }
}

impl From<MonerisPaymentStatus> for common_enums::AuthorizationStatus {
    fn from(item: MonerisPaymentStatus) -> Self {
        match item {
            MonerisPaymentStatus::Incremented
            | MonerisPaymentStatus::Authorized
            | MonerisPaymentStatus::Succeeded => Self::Success,
            MonerisPaymentStatus::Processing => Self::Processing,
            MonerisPaymentStatus::Canceled
            | MonerisPaymentStatus::Declined
            | MonerisPaymentStatus::DeclinedRetry => Self::Failure,
        }
    }
}

#[derive(Default, Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MonerisPaymentMethodData {
    pub(super) payment_method_id: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonerisCancelRequest {
    pub(super) idempotency_key: String,
    pub(super) reason: Option<String>,
}

#[derive(Debug, Serialize, Default, Deserialize, Clone)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MonerisRefundStatus {
    Succeeded,
    #[default]
    Processing,
    Declined,
    DeclinedRetry,
}

impl From<MonerisRefundStatus> for RefundStatus {
    fn from(item: MonerisRefundStatus) -> Self {
        match item {
            MonerisRefundStatus::Succeeded => Self::Success,
            MonerisRefundStatus::Declined | MonerisRefundStatus::DeclinedRetry => Self::Failure,
            MonerisRefundStatus::Processing => Self::Pending,
        }
    }
}

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonerisRefundResponse {
    pub(super) refund_id: String,
    pub(super) refund_status: MonerisRefundStatus,
}

// ---- 3DS Transaction Status ----

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MonerisThreeDSecureTransactionStatus {
    Authenticated,
    #[serde(alias = "AUTHENTICATED_ATTEMPTED")]
    AuthenticationAttempted,
    ChallengeAuthenticationRequired,
    #[serde(alias = "DECOUPLED")]
    ChallengeDecoupledAuthenticationConfirmed,
    TechnicalIssue,
    NotAuthenticated,
    Rejected,
    #[serde(alias = "INFORMATION_ONLY")]
    ChallengePreferenceAcknowledged,
}

impl MonerisThreeDSecureTransactionStatus {
    fn to_transaction_status(&self) -> common_enums::TransactionStatus {
        match self {
            Self::Authenticated => common_enums::TransactionStatus::Success,
            Self::AuthenticationAttempted => common_enums::TransactionStatus::NotVerified,
            Self::ChallengeAuthenticationRequired => {
                common_enums::TransactionStatus::ChallengeRequired
            }
            Self::ChallengeDecoupledAuthenticationConfirmed => {
                common_enums::TransactionStatus::ChallengeRequiredDecoupledAuthentication
            }
            Self::TechnicalIssue => common_enums::TransactionStatus::VerificationNotPerformed,
            Self::NotAuthenticated => common_enums::TransactionStatus::Failure,
            Self::Rejected => common_enums::TransactionStatus::Rejected,
            Self::ChallengePreferenceAcknowledged => {
                common_enums::TransactionStatus::InformationOnly
            }
        }
    }

    pub(super) fn to_attempt_status(&self) -> common_enums::AttemptStatus {
        match self {
            Self::Authenticated | Self::AuthenticationAttempted => {
                common_enums::AttemptStatus::AuthenticationSuccessful
            }
            // EMVCo status I is informational, not a declined authentication. The transaction
            // status remains InformationOnly (no liability shift), while authorization proceeds.
            Self::ChallengePreferenceAcknowledged => {
                common_enums::AttemptStatus::AuthenticationSuccessful
            }
            Self::ChallengeAuthenticationRequired => {
                common_enums::AttemptStatus::AuthenticationPending
            }
            // These outcomes do not provide a browser challenge redirect that Prism can
            // complete and are not eligible to proceed to payment.
            Self::ChallengeDecoupledAuthenticationConfirmed
            | Self::TechnicalIssue
            | Self::NotAuthenticated
            | Self::Rejected => common_enums::AttemptStatus::AuthenticationFailed,
        }
    }
}

pub(super) struct MonerisAuthenticationDataFields<'a> {
    transaction_status: &'a MonerisThreeDSecureTransactionStatus,
    ecommerce_indicator: &'a str,
    authentication_value: Option<&'a Secret<String>>,
    server_transaction_id: Option<&'a String>,
    version: Option<&'a str>,
    directory_server_transaction_id: Option<&'a String>,
    access_control_server_transaction_id: Option<&'a String>,
    authentication_id: &'a str,
}

pub(super) fn build_moneris_authentication_data(
    fields: MonerisAuthenticationDataFields<'_>,
) -> AuthenticationData {
    AuthenticationData {
        trans_status: Some(fields.transaction_status.to_transaction_status()),
        eci: Some(fields.ecommerce_indicator.to_string()),
        cavv: fields.authentication_value.cloned(),
        threeds_server_transaction_id: fields.server_transaction_id.cloned(),
        message_version: fields.version.and_then(|version| version.parse().ok()),
        ds_trans_id: fields.directory_server_transaction_id.cloned(),
        acs_transaction_id: fields.access_control_server_transaction_id.cloned(),
        transaction_id: Some(fields.authentication_id.to_string()),
        ucaf_collection_indicator: None,
        network_params: None,
        exemption_indicator: None,
        created_at: None,
        challenge_code: None,
        challenge_cancel: None,
        challenge_code_reason: None,
        message_extension: None,
        authentication_type: None,
        acs_signed_content: None,
        acs_reference_number: None,
        directory_server_id: None,
        scheme_id: None,
        authentication_stage: None,
    }
}

// ---- PreAuthenticate Response ----

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonerisPreAuthenticateResponse {
    pub three_d_secure_authentication_id: String,
    pub three_d_secure_transaction_status: MonerisThreeDSecureTransactionStatus,
    pub three_d_secure_transaction_status_reason: Option<String>,
    pub three_d_secure_authentication_value: Option<Secret<String>>,
    pub ecommerce_indicator: String,
    pub three_d_secure_server_transaction_id: Option<String>,
    pub three_d_secure_directory_server_transaction_id: Option<String>,
    pub three_d_secure_access_control_server_transaction_id: Option<String>,
    pub three_d_secure_version: Option<String>,
    pub three_d_secure_challenge_url: Option<String>,
    pub three_d_secure_challenge_data: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonerisAuthenticationPaymentMethod {
    pub payment_method_id: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize)]
pub(super) struct MonerisPaymentMethodMetadata {
    pub(super) payment_method_token: Secret<String>,
}

impl<'a> From<&'a MonerisPreAuthenticateResponse> for MonerisAuthenticationDataFields<'a> {
    fn from(response: &'a MonerisPreAuthenticateResponse) -> Self {
        Self {
            transaction_status: &response.three_d_secure_transaction_status,
            ecommerce_indicator: &response.ecommerce_indicator,
            authentication_value: response.three_d_secure_authentication_value.as_ref(),
            server_transaction_id: response.three_d_secure_server_transaction_id.as_ref(),
            version: response.three_d_secure_version.as_deref(),
            directory_server_transaction_id: response
                .three_d_secure_directory_server_transaction_id
                .as_ref(),
            access_control_server_transaction_id: response
                .three_d_secure_access_control_server_transaction_id
                .as_ref(),
            authentication_id: &response.three_d_secure_authentication_id,
        }
    }
}

// ---- PostAuthenticate Response ----

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonerisPostAuthenticateResponse {
    pub three_d_secure_authentication_id: String,
    pub three_d_secure_authentication_value: Option<Secret<String>>,
    pub ecommerce_indicator: String,
    pub three_d_secure_server_transaction_id: Option<String>,
    pub three_d_secure_directory_server_transaction_id: Option<String>,
    pub three_d_secure_access_control_server_transaction_id: Option<String>,
    pub three_d_secure_version: Option<String>,
    pub three_d_secure_transaction_status: MonerisThreeDSecureTransactionStatus,
    pub payment_method: Option<MonerisAuthenticationPaymentMethod>,
}

impl<'a> From<&'a MonerisPostAuthenticateResponse> for MonerisAuthenticationDataFields<'a> {
    fn from(response: &'a MonerisPostAuthenticateResponse) -> Self {
        Self {
            transaction_status: &response.three_d_secure_transaction_status,
            ecommerce_indicator: &response.ecommerce_indicator,
            authentication_value: response.three_d_secure_authentication_value.as_ref(),
            server_transaction_id: response.three_d_secure_server_transaction_id.as_ref(),
            version: response.three_d_secure_version.as_deref(),
            directory_server_transaction_id: response
                .three_d_secure_directory_server_transaction_id
                .as_ref(),
            access_control_server_transaction_id: response
                .three_d_secure_access_control_server_transaction_id
                .as_ref(),
            authentication_id: &response.three_d_secure_authentication_id,
        }
    }
}
