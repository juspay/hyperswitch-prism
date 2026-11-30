use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    ext_traits::BytesExt,
    pii,
    types::{SemanticVersion, StringMajorUnit},
};

use crate::utils;
use cards;
use domain_types::{
    errors::{ConnectorError, IntegrationError},
    payment_method_data::{PaymentMethodDataTypes, RawCardNumber},
    router_data::{
        AdditionalPaymentMethodConnectorResponse, ConnectorSpecificConfig, ErrorResponse,
        FlowStatus,
    },
    router_response_types::Response,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, Secret};
use serde::{Deserialize, Serialize};

pub const BASE64_ENGINE: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;
pub(super) const CYBERSOURCE_STATE_MAX_LENGTH: usize = 20;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct CybersourceConnectorMetadataObject {
    pub disable_avs: Option<bool>,
    pub disable_cvn: Option<bool>,
}

impl TryFrom<&Option<pii::SecretSerdeValue>> for CybersourceConnectorMetadataObject {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(meta_data: &Option<pii::SecretSerdeValue>) -> Result<Self, Self::Error> {
        // Cybersource metadata is optional (all fields are optional), so treat an absent
        // metadata object as the default rather than a missing required field.
        match meta_data {
            Some(_) => utils::to_connector_meta_from_secret::<Self>(meta_data.clone())
                .change_context(IntegrationError::InvalidConnectorConfig {
                    config: "metadata",
                    context: Default::default(),
                }),
            None => Ok(Self::default()),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessingInformation {
    pub(super) action_list: Option<Vec<CybersourceActionsList>>,
    pub(super) action_token_types: Option<Vec<CybersourceActionsTokenType>>,
    pub(super) authorization_options: Option<CybersourceAuthorizationOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) commerce_indicator: Option<String>,
    pub(super) capture: Option<bool>,
    pub(super) capture_options: Option<CaptureOptions>,
    pub(super) payment_solution: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) bank_transfer_options: Option<BankTransferOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) purchase_level: Option<CybersourcePurchaseLevel>,
}

/// `processingInformation.purchaseLevel`.
#[derive(Debug, Clone, Copy, Serialize)]
pub enum CybersourcePurchaseLevel {
    #[serde(rename = "3")]
    Three,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankTransferOptions {
    pub(super) sec_code: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub enum CybersourceParesStatus {
    #[serde(rename = "C")]
    CardChallenged,
    #[serde(rename = "R")]
    AuthenticationRejected,
    #[serde(rename = "Y")]
    AuthenticationSuccessful,
    #[serde(rename = "A")]
    AuthenticationAttempted,
    #[serde(rename = "N")]
    AuthenticationFailed,
    #[serde(rename = "U")]
    AuthenticationNotCompleted,
}

/// `consumerAuthenticationInformation.veresEnrolled` of the enrollment check.
/// https://raw.githubusercontent.com/CyberSource/cybersource-rest-client-java/master/docs/RiskV1DecisionsPost201ResponseConsumerAuthenticationInformation.md
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, strum::Display)]
pub enum CybersourceVeresEnrolled {
    /// Card enrolled; the outcome is in `paresStatus`.
    #[serde(rename = "Y")]
    #[strum(serialize = "Y")]
    Enrolled,
    /// Card not enrolled or cardholder not participating.
    #[serde(rename = "N")]
    #[strum(serialize = "N")]
    NotEnrolled,
    /// Unable to authenticate (not available on lookup, enrollment error, time out).
    #[serde(rename = "U")]
    #[strum(serialize = "U")]
    Unavailable,
    /// Authentication bypassed.
    #[serde(rename = "B")]
    #[strum(serialize = "B")]
    Bypassed,
    /// Any value this connector does not list.
    #[serde(other)]
    Unknown,
}

impl From<CybersourceParesStatus> for common_enums::TransactionStatus {
    fn from(status: CybersourceParesStatus) -> Self {
        match status {
            CybersourceParesStatus::AuthenticationSuccessful => Self::Success,
            CybersourceParesStatus::AuthenticationAttempted => Self::NotVerified,
            CybersourceParesStatus::AuthenticationFailed => Self::Failure,
            CybersourceParesStatus::AuthenticationNotCompleted => Self::VerificationNotPerformed,
            CybersourceParesStatus::CardChallenged => Self::ChallengeRequired,
            CybersourceParesStatus::AuthenticationRejected => Self::Rejected,
        }
    }
}

impl From<common_enums::TransactionStatus> for CybersourceParesStatus {
    fn from(status: common_enums::TransactionStatus) -> Self {
        match status {
            common_enums::TransactionStatus::Success => Self::AuthenticationSuccessful,
            common_enums::TransactionStatus::Failure => Self::AuthenticationFailed,
            common_enums::TransactionStatus::VerificationNotPerformed => {
                Self::AuthenticationNotCompleted
            }
            common_enums::TransactionStatus::NotVerified => Self::AuthenticationAttempted,
            common_enums::TransactionStatus::Rejected => Self::AuthenticationRejected,
            common_enums::TransactionStatus::ChallengeRequired => Self::CardChallenged,
            common_enums::TransactionStatus::ChallengeRequiredDecoupledAuthentication => {
                Self::CardChallenged
            }
            common_enums::TransactionStatus::SecurePaymentConfirmationRequired => {
                Self::CardChallenged
            }
            common_enums::TransactionStatus::InformationOnly => Self::AuthenticationNotCompleted,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceConsumerAuthInformation {
    pub(super) ucaf_collection_indicator: Option<String>,
    pub(super) cavv: Option<Secret<String>>,
    pub(super) ucaf_authentication_data: Option<Secret<String>>,
    pub(super) xid: Option<String>,
    pub(super) directory_server_transaction_id: Option<Secret<String>>,
    pub(super) specification_version: Option<SemanticVersion>,
    /// This field specifies the 3ds version
    pub(super) pa_specification_version: Option<SemanticVersion>,
    /// Verification response enrollment status.
    ///
    /// This field is supported only on Asia, Middle East, and Africa Gateway.
    ///
    /// For external authentication, this field will always be "Y"
    pub(super) veres_enrolled: Option<String>,
    /// Raw electronic commerce indicator (ECI)
    pub(super) eci_raw: Option<String>,
    /// This field is supported only on Asia, Middle East, and Africa Gateway
    /// Also needed for Credit Mutuel-CIC in France and Mastercard Identity Check transactions
    /// This field is only applicable for Mastercard and Visa Transactions
    pub(super) pares_status: Option<CybersourceParesStatus>,
    //This field is used to send the authentication date in yyyyMMDDHHMMSS format
    pub(super) authentication_date: Option<String>,
    /// This field indicates the 3D Secure transaction flow. It is only supported for secure transactions in France.
    /// The possible values are - CH (Challenge), FD (Frictionless with delegation), FR (Frictionless)
    pub(super) effective_authentication_type: Option<EffectiveAuthenticationType>,
    /// This field indicates the authentication type or challenge presented to the cardholder at checkout.
    pub(super) challenge_code: Option<String>,
    /// This field indicates the reason for payer authentication response status. It is only supported for secure transactions in France.
    pub(super) signed_pares_status_reason: Option<String>,
    /// This field indicates the reason why strong authentication was cancelled. It is only supported for secure transactions in France.
    pub(super) challenge_cancel_code: Option<String>,
    /// This field indicates the score calculated by the 3D Securing platform. It is only supported for secure transactions in France.
    pub(super) network_score: Option<u32>,
    /// This is the transaction ID generated by the access control server. This field is supported only for secure transactions in France.
    pub(super) acs_transaction_id: Option<String>,
    /// This is the algorithm for generating a cardholder authentication verification value (CAVV) or universal cardholder authentication field (UCAF) data.
    pub(super) cavv_algorithm: Option<String>,
}

#[derive(Debug, Serialize)]
pub enum EffectiveAuthenticationType {
    CH,
    FR,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CybersourceActionsList {
    TokenCreate,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CybersourceActionsTokenType {
    Customer,
    PaymentInstrument,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceAuthorizationOptions {
    pub(super) initiator: Option<CybersourcePaymentInitiator>,
    pub(super) merchant_initiated_transaction: Option<MerchantInitiatedTransaction>,
    pub(super) ignore_avs_result: Option<bool>,
    pub(super) ignore_cv_result: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MerchantInitiatedTransaction {
    pub(super) reason: Option<String>,
    pub(super) previous_transaction_id: Option<Secret<String>>,
    //Required for recurring mandates payment
    pub(super) original_authorized_amount: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourcePaymentInitiator {
    #[serde(rename = "type")]
    pub(super) initiator_type: Option<CybersourcePaymentInitiatorTypes>,
    pub(super) credential_stored_on_file: Option<bool>,
    pub(super) stored_credential_used: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CybersourcePaymentInitiatorTypes {
    Customer,
    Merchant,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureOptions {
    pub(super) capture_sequence_number: u32,
    pub(super) total_capture_count: u32,
    pub(super) is_final: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkTokenizedCard {
    pub(super) number: cards::NetworkToken,
    pub(super) expiration_month: Secret<String>,
    pub(super) expiration_year: Secret<String>,
    pub(super) cryptogram: Option<Secret<String>>,
    pub(super) transaction_type: TransactionType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkTokenPaymentInformation {
    pub(super) tokenized_card: NetworkTokenizedCard,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardPaymentInformation<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    pub(super) card: Card<T>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenizedCard {
    pub(super) number: cards::CardNumber,
    pub(super) expiration_month: Secret<String>,
    pub(super) expiration_year: Secret<String>,
    pub(super) cryptogram: Option<Secret<String>>,
    pub(super) transaction_type: TransactionType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplePayTokenizedCard {
    pub(super) transaction_type: TransactionType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplePayTokenPaymentInformation {
    pub(super) fluid_data: FluidData,
    pub(super) tokenized_card: ApplePayTokenizedCard,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplePayPaymentInformation {
    pub(super) tokenized_card: TokenizedCard,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MandatePaymentTokenizedCard {
    pub(super) transaction_type: TransactionType,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MandateCard {
    pub(super) type_selection_indicator: Option<String>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MandatePaymentInformation {
    pub(super) payment_instrument: CybersoucrePaymentInstrument,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) tokenized_card: Option<MandatePaymentTokenizedCard>,
    pub(super) card: Option<MandateCard>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FluidData {
    pub(super) value: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) descriptor: Option<String>,
}

pub const FLUID_DATA_DESCRIPTOR: &str = "RklEPUNPTU1PTi5BUFBMRS5JTkFQUC5QQVlNRU5U";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GooglePayTokenPaymentInformation {
    pub(super) fluid_data: FluidData,
    pub(super) tokenized_card: GooglePayTokenizedCard,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GooglePayTokenizedCard {
    pub(super) transaction_type: TransactionType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GooglePayPaymentInformation {
    pub(super) tokenized_card: TokenizedCard,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SamsungPayTokenizedCard {
    pub(super) transaction_type: TransactionType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SamsungPayPaymentInformation {
    pub(super) fluid_data: FluidData,
    pub(super) tokenized_card: SamsungPayTokenizedCard,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SamsungPayFluidDataValue {
    pub(super) public_key_hash: Secret<String>,
    pub(super) version: String,
    pub(super) data: Secret<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct MessageExtensionAttribute {
    pub id: String,
    pub name: String,
    pub criticality_indicator: bool,
    pub data: serde_json::Value,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum PaymentInformation<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    Cards(Box<CardPaymentInformation<T>>),
    GooglePayToken(Box<GooglePayTokenPaymentInformation>),
    GooglePay(Box<GooglePayPaymentInformation>),
    ApplePay(Box<ApplePayPaymentInformation>),
    ApplePayToken(Box<ApplePayTokenPaymentInformation>),
    MandatePayment(Box<MandatePaymentInformation>),
    SamsungPay(Box<SamsungPayPaymentInformation>),
    NetworkToken(Box<NetworkTokenPaymentInformation>),
    /// Used when payment info comes from tokenInformation.transientTokenJwt
    CardToken(Box<CardTokenPaymentInformation>),
    ECheck(Box<ECheckPaymentInformation>),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ECheckPaymentInformation {
    pub(super) bank: ECheckBank,
    pub(super) payment_type: ECheckPaymentType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ECheckBank {
    pub(super) account: ECheckBankAccount,
    pub(super) routing_number: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ECheckBankAccount {
    pub(super) number: Secret<String>,
    #[serde(rename = "type")]
    pub(super) account_type: ECheckAccountType,
}

#[derive(Debug, Serialize)]
pub enum ECheckAccountType {
    #[serde(rename = "C")]
    Checking,
    #[serde(rename = "S")]
    Savings,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ECheckPaymentType {
    pub(super) name: Secret<String>,
}

/// Empty payment information used when a transient token JWT is provided
/// via token_information. The token contains all card details.
#[derive(Debug, Serialize)]
pub struct CardTokenPaymentInformation {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CybersoucrePaymentInstrument {
    pub(super) id: Secret<String>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Card<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize> {
    pub(super) number: RawCardNumber<T>,
    pub(super) expiration_month: Secret<String>,
    pub(super) expiration_year: Secret<String>,
    pub(super) security_code: Option<Secret<String>>,
    #[serde(rename = "type")]
    pub(super) card_type: Option<String>,
    pub(super) type_selection_indicator: Option<String>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderInformationWithBill {
    pub(super) amount_details: Amount,
    pub(super) bill_to: Option<BillTo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) ship_to: Option<ShipTo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) line_items: Option<Vec<LineItem>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) invoice_details: Option<InvoiceDetails>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShipTo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) first_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) last_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) address1: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) address2: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) locality: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) administrative_area: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) postal_code: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) country: Option<common_enums::CountryAlpha2>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) phone_number: Option<Secret<String>>,
}

/// One `orderInformation.lineItems[]` entry (Level II / III data).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineItem {
    pub(super) product_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) product_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) product_sku: Option<String>,
    pub(super) quantity: u16,
    pub(super) unit_price: StringMajorUnit,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) tax_amount: Option<StringMajorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) unit_of_measure: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) commodity_code: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InvoiceDetails {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) purchase_order_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) taxable: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderInformation {
    pub(super) amount_details: Amount,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Amount {
    pub(super) total_amount: StringMajorUnit,
    pub(super) currency: common_enums::Currency,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) tax_amount: Option<StringMajorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) discount_amount: Option<StringMajorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) duty_amount: Option<StringMajorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) freight_amount: Option<StringMajorUnit>,
}

#[derive(Debug, Clone, Copy, strum::Display)]
#[strum(serialize_all = "lowercase")]
pub enum CybersourceCommerceIndicator {
    Internet,
}

#[derive(Debug, Serialize)]
pub enum PaymentSolution {
    ApplePay,
    GooglePay,
    SamsungPay,
}

#[derive(Debug, Serialize)]
pub enum TransactionType {
    #[serde(rename = "1")]
    InApp,
    #[serde(rename = "2")]
    ContactlessNFC,
    #[serde(rename = "3")]
    StoredCredentials,
}

impl From<PaymentSolution> for String {
    fn from(solution: PaymentSolution) -> Self {
        let payment_solution = match solution {
            PaymentSolution::ApplePay => "001",
            PaymentSolution::GooglePay => "012",
            PaymentSolution::SamsungPay => "008",
        };
        payment_solution.to_string()
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BillTo {
    pub(super) first_name: Option<Secret<String>>,
    pub(super) last_name: Option<Secret<String>>,
    pub(super) address1: Option<Secret<String>>,
    pub(super) locality: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) administrative_area: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) postal_code: Option<Secret<String>>,
    pub(super) country: Option<common_enums::CountryAlpha2>,
    pub(super) email: pii::Email,
}

impl From<&common_enums::DecoupledAuthenticationType> for EffectiveAuthenticationType {
    fn from(auth_type: &common_enums::DecoupledAuthenticationType) -> Self {
        match auth_type {
            common_enums::DecoupledAuthenticationType::Challenge => Self::CH,
            common_enums::DecoupledAuthenticationType::Frictionless => Self::FR,
        }
    }
}

pub struct CybersourceAuthType {
    pub(in crate::connectors::cybersource) api_key: Secret<String>,
    pub(in crate::connectors::cybersource) merchant_account: Secret<String>,
    pub(in crate::connectors::cybersource) api_secret: Secret<String>,
    pub(in crate::connectors::cybersource) disable_avs: Option<bool>,
    pub(in crate::connectors::cybersource) disable_cvn: Option<bool>,
}

impl TryFrom<&ConnectorSpecificConfig> for CybersourceAuthType {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        if let ConnectorSpecificConfig::Cybersource {
            api_key,
            merchant_account,
            api_secret,
            disable_avs,
            disable_cvn,
            ..
        } = auth_type
        {
            Ok(Self {
                api_key: api_key.to_owned(),
                merchant_account: merchant_account.to_owned(),
                api_secret: api_secret.to_owned(),
                disable_avs: *disable_avs,
                disable_cvn: *disable_cvn,
            })
        } else {
            Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            })?
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CybersourcePaymentStatus {
    Authorized,
    Succeeded,
    Failed,
    Voided,
    Reversed,
    Pending,
    Declined,
    Rejected,
    Challenge,
    AuthorizedPendingReview,
    AuthorizedRiskDeclined,
    Transmitted,
    InvalidRequest,
    ServerError,
    PendingAuthentication,
    PendingReview,
    Accepted,
    Cancelled,
    StatusNotReceived,
    PartialAuthorized,
    /// Any status this connector does not list. It parses instead of failing the
    /// whole payment / sync response, and is never mapped to a terminal status.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourcePaymentsResponse {
    pub(super) id: String,
    pub(super) status: Option<CybersourcePaymentStatus>,
    pub(super) client_reference_information: Option<ClientReferenceInformation>,
    pub(super) processor_information: Option<ClientProcessorInformation>,
    pub(super) risk_information: Option<ClientRiskInformation>,
    pub(super) token_information: Option<CybersourceTokenInformation>,
    pub(super) error_information: Option<CybersourceErrorInformation>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceErrorInformationResponse {
    pub(super) id: String,
    pub(super) error_information: CybersourceErrorInformation,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientReferenceInformation {
    pub(super) code: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientProcessorInformation {
    pub(super) network_transaction_id: Option<String>,
    avs: Option<Avs>,
    card_verification: Option<CardVerification>,
    pub(super) merchant_advice: Option<MerchantAdvice>,
    pub(super) response_code: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MerchantAdvice {
    code: Option<String>,
    pub(super) code_raw: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardVerification {
    result_code: Option<String>,
    result_code_raw: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Avs {
    code: Option<String>,
    code_raw: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientRiskInformation {
    pub(super) rules: Option<Vec<ClientRiskInformationRules>>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ClientRiskInformationRules {
    pub(super) name: Option<Secret<String>>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceTokenInformation {
    pub(super) payment_instrument: Option<CybersoucrePaymentInstrument>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CybersourceErrorInformation {
    pub(super) reason: Option<String>,
    pub(super) message: Option<String>,
    pub(super) details: Option<Vec<Details>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum CybersourceAuthenticateResponse {
    ClientAuthCheckInfo(Box<ClientAuthCheckInfoResponse>),
    ErrorInformation(Box<CybersourceErrorInformationResponse>),
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CybersourceAuthEnrollmentStatus {
    PendingAuthentication,
    AuthenticationSuccessful,
    AuthenticationFailed,
    /// Any payer-authentication status this connector does not list.
    #[serde(other)]
    Unknown,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceConsumerAuthValidateResponse {
    /// This field is supported only on Asia, Middle East, and Africa Gateway
    /// Also needed for Credit Mutuel-CIC in France and Mastercard Identity Check transactions
    /// This field is only applicable for Mastercard and Visa Transactions
    pub(super) pares_status: Option<CybersourceParesStatus>,
    /// Answer of the enrollment check. It is meaningful only when this shared response shape was
    /// populated by the Authenticate (enrollment) leg and is absent on PostAuthenticate.
    pub(super) veres_enrolled: Option<CybersourceVeresEnrolled>,
    pub(super) ucaf_collection_indicator: Option<String>,
    pub(super) cavv: Option<Secret<String>>,
    pub(super) ucaf_authentication_data: Option<Secret<String>>,
    pub(super) xid: Option<String>,
    pub(super) specification_version: Option<SemanticVersion>,
    pub(super) directory_server_transaction_id: Option<Secret<String>>,
    pub(super) acs_transaction_id: Option<String>,
    pub(super) three_d_s_server_transaction_id: Option<String>,
    pub(super) indicator: Option<String>,
    pub(super) ecommerce_indicator: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceConsumerAuthInformationEnrollmentResponse {
    pub(super) access_token: Option<Secret<String>>,
    pub(super) step_up_url: Option<String>,
    authentication_transaction_id: Option<String>,
    //Added to segregate the three_ds_data in a separate struct
    #[serde(flatten)]
    pub(super) validate_response: CybersourceConsumerAuthValidateResponse,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientAuthCheckInfoResponse {
    pub(super) id: String,
    pub(super) client_reference_information: ClientReferenceInformation,
    pub(super) consumer_authentication_information:
        CybersourceConsumerAuthInformationEnrollmentResponse,
    pub(super) status: CybersourceAuthEnrollmentStatus,
    pub(super) error_information: Option<CybersourceErrorInformation>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum CybersourcePreProcessingResponse {
    ClientAuthCheckInfo(Box<ClientAuthCheckInfoResponse>),
    ErrorInformation(Box<CybersourceErrorInformationResponse>),
}

impl From<CybersourceAuthEnrollmentStatus> for common_enums::AttemptStatus {
    fn from(item: CybersourceAuthEnrollmentStatus) -> Self {
        match item {
            CybersourceAuthEnrollmentStatus::PendingAuthentication => Self::AuthenticationPending,
            CybersourceAuthEnrollmentStatus::AuthenticationSuccessful => {
                Self::AuthenticationSuccessful
            }
            CybersourceAuthEnrollmentStatus::AuthenticationFailed => Self::AuthenticationFailed,
            // An unlisted status is not an outcome: the leg stays pending and no
            // authorization follows (Hyperswitch keeps the non-terminal status too).
            CybersourceAuthEnrollmentStatus::Unknown => Self::AuthenticationPending,
        }
    }
}

impl From<&ClientProcessorInformation> for AdditionalPaymentMethodConnectorResponse {
    fn from(processor_information: &ClientProcessorInformation) -> Self {
        let payment_checks = Some(
            serde_json::json!({"avs_response": processor_information.avs, "card_verification": processor_information.card_verification}),
        );

        Self::Card {
            authentication_data: None,
            payment_checks,
            card_network: None,
            domestic_network: None,
            auth_code: None,
            processor_card_network: None,
            card_subtype: None,
            card_segment_type: None,
            funding_source: None,
            card_type: None,
            issuer_name: None,
            issuer_country: None,
        }
    }
}

impl From<CybersourceRefundStatus> for common_enums::RefundStatus {
    fn from(item: CybersourceRefundStatus) -> Self {
        match item {
            CybersourceRefundStatus::Succeeded | CybersourceRefundStatus::Transmitted => {
                Self::Success
            }
            CybersourceRefundStatus::Cancelled
            | CybersourceRefundStatus::Failed
            | CybersourceRefundStatus::Voided
            | CybersourceRefundStatus::Declined
            | CybersourceRefundStatus::InvalidRequest => Self::Failure,
            // An unlisted status is not evidence that the refund failed.
            CybersourceRefundStatus::Pending | CybersourceRefundStatus::Unknown => Self::Pending,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CybersourceRefundStatus {
    Succeeded,
    Transmitted,
    Failed,
    Pending,
    Voided,
    Cancelled,
    Declined,
    InvalidRequest,
    /// Any status this connector does not list; parses instead of failing the response.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceStandardErrorResponse {
    pub error_information: Option<ErrorInformation>,
    pub status: Option<String>,
    pub message: Option<String>,
    pub reason: Option<String>,
    pub details: Option<Vec<Details>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceNotAvailableErrorResponse {
    pub errors: Vec<CybersourceNotAvailableErrorObject>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceNotAvailableErrorObject {
    #[serde(rename = "type")]
    pub error_type: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceServerErrorResponse {
    pub status: Option<String>,
    pub message: Option<String>,
    pub reason: Option<Reason>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Reason {
    SystemError,
    ServerTimeout,
    ServiceTimeout,
    #[serde(other)]
    Unknown,
}

/// std `TryFrom<&Response>` can't be implemented for the foreign `ErrorResponse`
/// (orphan rule), so this crate-local trait carries the whole HTTP `Response`,
/// giving the conversion both the parsed body and the status code.
pub trait ForeignTryFrom<T>: Sized {
    type Error;
    fn foreign_try_from(value: T) -> Result<Self, Self::Error>;
}

impl ForeignTryFrom<&Response> for ErrorResponse {
    type Error = error_stack::Report<ConnectorError>;

    fn foreign_try_from(res: &Response) -> Result<Self, Self::Error> {
        // Cybersource returns a structured body on 5xx (e.g. HTTP 502
        // `{"status":"SERVER_ERROR","reason":"SYSTEM_ERROR","message":"..."}`).
        // Map `status` -> code/reason and `message` -> message, mirroring the Direct
        // gateway so the shadow UCS `response.Err.*` match instead of the generic
        // `bad_gateway` / HTTP-status discriminator.
        let response: CybersourceServerErrorResponse = res
            .response
            .parse_struct("CybersourceServerErrorResponse")
            .change_context(utils::response_deserialization_fail(
                res.status_code,
                "cybersource: 5xx response body did not match the expected server-error format.",
            ))?;
        // A 5xx is a processing fault: the authorization may or may not exist at Cybersource,
        // so the outcome is left unknown (like the timeouts) rather than terminally failed,
        // which would invite a retry and a possible double charge.
        let attempt_status: Option<FlowStatus> = match response.reason {
            Some(Reason::SystemError)
            | Some(Reason::ServerTimeout)
            | Some(Reason::ServiceTimeout)
            | Some(Reason::Unknown)
            | None => None,
        };
        Ok(Self {
            status_code: res.status_code,
            reason: response.status.clone(),
            code: response.status.unwrap_or_else(|| NO_ERROR_CODE.to_string()),
            message: response
                .message
                .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
            attempt_status,
            connector_transaction_id: None,
            network_advice_code: None,
            network_decline_code: None,
            network_error_message: None,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CybersourceAuthenticationErrorResponse {
    pub response: AuthenticationErrorInformation,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum CybersourceErrorResponse {
    AuthenticationError(Box<CybersourceAuthenticationErrorResponse>),
    //If the request resource is not available/exists in cybersource
    NotAvailableError(Box<CybersourceNotAvailableErrorResponse>),
    StandardError(Box<CybersourceStandardErrorResponse>),
}

#[derive(Debug, Deserialize, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Details {
    pub field: String,
    pub reason: String,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct ErrorInformation {
    pub message: String,
    pub reason: String,
    pub details: Option<Vec<Details>>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct AuthenticationErrorInformation {
    pub rmsg: String,
}

pub trait RemoveNewLine {
    fn remove_new_line(&self) -> Self;
}

impl RemoveNewLine for Option<Secret<String>> {
    fn remove_new_line(&self) -> Self {
        self.clone().map(|masked_value| {
            let new_string = masked_value.expose().replace("\n", " ");
            Secret::new(new_string)
        })
    }
}

impl RemoveNewLine for Option<String> {
    fn remove_new_line(&self) -> Self {
        self.clone().map(|value| value.replace("\n", " "))
    }
}
