use super::*;

// Type alias for WellsfargoRouterData to avoid using super::
pub type WellsFargoRouterData<RD, T> = super::super::WellsfargoRouterData<RD, T>;

// REQUEST STRUCTURES

/// Commerce indicator for Wells Fargo
#[derive(Debug, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CommerceIndicator {
    CardPresent,
    Internet,
    Phone,
    International,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessingInformation {
    pub(super) action_list: Option<Vec<WellsfargoActionsList>>,
    pub(super) action_token_types: Option<Vec<WellsfargoActionsTokenType>>,
    pub(super) authorization_options: Option<WellsfargoAuthorizationOptions>,
    pub(super) commerce_indicator: CommerceIndicator,
    pub(super) capture: Option<bool>,
    pub(super) capture_options: Option<WellsfargoCaptureOptions>,
    pub(super) payment_solution: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum PaymentInformation<T: PaymentMethodDataTypes> {
    Cards(Box<CardPaymentInformation<T>>),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardPaymentInformation<T: PaymentMethodDataTypes> {
    pub(super) card: Card<T>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Card<T: PaymentMethodDataTypes> {
    pub(super) number: RawCardNumber<T>,
    pub(super) expiration_month: Secret<String>,
    pub(super) expiration_year: Secret<String>,
    pub(super) security_code: Option<Secret<String>>,
    #[serde(rename = "type")]
    pub(super) card_type: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderInformationWithBill {
    pub(super) amount_details: Amount,
    pub(super) bill_to: Option<BillTo>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Amount {
    pub(super) total_amount: common_utils::types::StringMajorUnit,
    pub(super) currency: common_enums::Currency,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BillTo {
    pub(super) first_name: Option<Secret<String>>,
    pub(super) last_name: Option<Secret<String>>,
    pub(super) address1: Option<Secret<String>>,
    pub(super) locality: Option<Secret<String>>,
    pub(super) administrative_area: Option<Secret<String>>,
    pub(super) postal_code: Option<Secret<String>>,
    pub(super) country: Option<common_enums::CountryAlpha2>,
    pub(super) email: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) phone_number: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientReferenceInformation {
    pub(super) code: Option<String>,
}

// MANDATE SUPPORT STRUCTURES

#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WellsfargoActionsList {
    TokenCreate,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WellsfargoActionsTokenType {
    PaymentInstrument,
    Customer,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WellsfargoAuthorizationOptions {
    pub(super) initiator: Option<WellsfargoPaymentInitiator>,
    pub(super) merchant_initiated_transaction: Option<MerchantInitiatedTransaction>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MerchantInitiatedTransaction {
    reason: Option<String>,
    previous_transaction_id: Option<Secret<String>>,
    original_authorized_amount: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WellsfargoPaymentInitiator {
    #[serde(rename = "type")]
    pub(super) initiator_type: Option<WellsfargoPaymentInitiatorTypes>,
    pub(super) credential_stored_on_file: Option<bool>,
    pub(super) stored_credential_used: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WellsfargoPaymentInitiatorTypes {
    Customer,
    Merchant,
}

/// Wells Fargo capture options
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WellsfargoCaptureOptions {
    pub(super) capture_sequence_number: u32,
    pub(super) total_capture_count: u32,
}

// RESPONSE STRUCTURES

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WellsfargoPaymentsResponse {
    pub id: String,
    pub status: Option<WellsfargoPaymentStatus>,
    pub status_information: Option<StatusInformation>, // For PSync/GET responses
    pub client_reference_information: Option<ClientReferenceInformation>,
    pub processor_information: Option<ClientProcessorInformation>,
    pub error_information: Option<WellsfargoErrorInformation>,
    pub token_information: Option<WellsfargoTokenInformation>, // For SetupMandate responses
    #[serde(rename = "_links")]
    pub links: Option<WellsfargoLinks>, // HATEOAS links to determine payment state
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WellsfargoLinks {
    pub capture: Option<WellsfargoLink>,
    #[serde(rename = "self")]
    pub self_link: Option<WellsfargoLink>,
    pub auth_reversal: Option<WellsfargoLink>,
    pub void: Option<WellsfargoLink>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct WellsfargoLink {
    pub href: String,
    pub method: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusInformation {
    pub reason: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WellsfargoPaymentStatus {
    Authorized,
    AuthorizedPendingReview,
    Declined,
    InvalidRequest,
    PendingAuthentication,
    PendingReview,
    Reversed,
    PartialAuthorized,
    Transmitted,
    Pending,
    AuthorizedRiskDeclined,
    Voided,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientProcessorInformation {
    pub network_transaction_id: Option<String>,
    pub avs: Option<Avs>,
    pub card_verification: Option<CardVerification>,
    pub response_code: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Avs {
    pub code: Option<String>,
    pub code_raw: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardVerification {
    pub result_code: Option<String>,
    pub result_code_raw: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WellsfargoErrorInformation {
    pub reason: Option<String>,
    pub message: Option<String>,
    pub details: Option<Vec<ErrorInfo>>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ErrorInfo {
    pub field: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WellsfargoTokenInformation {
    pub payment_instrument: Option<WellsfargoPaymentInstrument>,
    pub customer: Option<WellsfargoCustomer>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WellsfargoPaymentInstrument {
    pub id: Secret<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WellsfargoCustomer {
    pub id: Option<Secret<String>>,
}

impl From<&ClientProcessorInformation> for AdditionalPaymentMethodConnectorResponse {
    fn from(processor_information: &ClientProcessorInformation) -> Self {
        let payment_checks = Some(serde_json::json!({
                    "avs_response": processor_information.avs,
                    "card_verification": processor_information.card_verification
        }));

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
