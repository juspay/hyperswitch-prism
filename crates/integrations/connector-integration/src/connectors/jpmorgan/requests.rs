use common_utils::types::MinorUnit;
use domain_types::payment_method_data::{PaymentMethodDataTypes, RawCardNumber};
use hyperswitch_masking::Secret;
use serde::{Deserialize, Serialize};

pub type JpmorganClientAuthRequest = JpmorganTokenRequest;

#[derive(Debug, Clone, Serialize)]
pub struct JpmorganTokenRequest {
    pub grant_type: String,
    pub client_id: Secret<String>,
    pub client_assertion_type: String,
    pub client_assertion: Secret<String>,
    pub resource: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganPaymentsRequest<T: PaymentMethodDataTypes> {
    pub capture_method: CapMethod,
    pub amount: MinorUnit,
    pub currency: common_enums::Currency,
    pub merchant: JpmorganMerchant,
    pub payment_method_type: JpmorganPaymentMethodType<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_holder: Option<JpmorganAccountHolder>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub statement_descriptor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merchant_order_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initiator_type: Option<JpmorganInitiatorType>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_on_file: Option<JpmorganAccountOnFile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_amount_final: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recurring: Option<JpmorganRecurring>,
    /// Level 2 commercial-card data
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retail_addenda: Option<JpmorganRetailAddenda>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ship_to: Option<JpmorganShipTo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partial_authorization_support: Option<JpmorganPartialAuthorizationSupport>,
}

/// Level 2 commercial-card data
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganRetailAddenda {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub purchase_order_number: Option<String>,
    /// `YYYY-MM-DD`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tax_amount: Option<MinorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_taxable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub taxable_indicator: Option<JpmorganTaxableIndicator>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub customer_vat_registration_number: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merchant_vat_registration_number: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pst_tax_registration_number: Option<Secret<String>>,
    /// Commodity code for the order as a whole.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary_item_commodity_code: Option<String>,
    /// Level 3 line-item data.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level3: Option<JpmorganLevel3>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum JpmorganPartialAuthorizationSupport {
    Supported,
    NotSupported,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum JpmorganTaxableIndicator {
    Taxable,
    ZeroRated,
    Exempt,
}

/// Level 3 commercial-card data (`retailAddenda.level3`).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganLevel3 {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_shipping_amount: Option<MinorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duty_amount: Option<MinorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ship_to_address_postal_code: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ship_to_address_country_code: Option<common_enums::CountryAlpha2>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ship_from_address_postal_code: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_transaction_discount_amount: Option<MinorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_added_tax_amount: Option<MinorUnit>,
    /// A percentage scaled by 100 and sent as a string: JPMorgan implies two
    /// decimal places and allows four digits, so `"250"` is 2.5%.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_added_tax_percent: Option<String>,
    /// Visa only — not applicable to Mastercard.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shipping_value_added_tax_amount: Option<MinorUnit>,
    /// A percentage scaled by 100 and sent as a string, matching
    /// JPMorgan's example where `"1000"` is 10.00%.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shipping_value_added_tax_percent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_added_tax_invoice_reference_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub party_tax_government_issued_identifier: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub line_items: Vec<JpmorganLineItem>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganLineItem {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_item_description_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merchant_product_identifier: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_comodity_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_item_unit_quantity: Option<String>,
    #[serde(
        rename = "lineItemUnitofMeasureCode",
        skip_serializing_if = "Option::is_none"
    )]
    pub line_item_unit_of_measure_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit_price_amount: Option<MinorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tax_inclusive_line_item_total_amount: Option<MinorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transaction_discount_amount: Option<MinorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_item_tax_indicator: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_item_discount_indicator: Option<bool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub line_item_taxes: Vec<JpmorganLineItemTax>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganLineItemTax {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_item_tax_amount: Option<MinorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tax_percent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tax_type_code: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganShipTo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shipping_address: Option<JpmorganAddress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<common_utils::Email>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone: Option<JpmorganPhone>,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganAddress {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line1: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line2: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub city: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub postal_code: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country_code: Option<common_enums::CountryAlpha3>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganPhone {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country_code: Option<u16>,
    pub phone_number: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganPaymentMethodType<T: PaymentMethodDataTypes> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<JpmorganCard<T>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ach: Option<JpmorganAch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub googlepay: Option<JpmorganGooglePay>,
    /// Token obtained from client-side SDK (CardToken flow)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<Secret<String>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganCard<T: PaymentMethodDataTypes> {
    pub account_number: RawCardNumber<T>,
    pub expiry: Expiry,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_number_type: Option<JpmorganAccountNumberType>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wallet_provider: Option<JpmorganWalletProvider>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authentication: Option<JpmorganAuthentication>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merchant_sales_channel_name: Option<JpmorganMerchantSalesChannelName>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cvv: Option<Secret<String>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum JpmorganMerchantSalesChannelName {
    MailOrder,
    TelephoneOrder,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum JpmorganAccountNumberType {
    Pan,
    DeviceToken,
    NetworkToken,
    SafetechToken,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum JpmorganWalletProvider {
    ApplePay,
    GooglePay,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganAuthentication {
    #[serde(rename = "SCAExemptionReason", skip_serializing_if = "Option::is_none")]
    pub sca_exemption_reason: Option<JpmorganScaExemptionReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token_authentication_value: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub electronic_commerce_indicator: Option<String>,
    #[serde(rename = "threeDS", skip_serializing_if = "Option::is_none")]
    pub three_ds: Option<JpmorganThreeDs>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum JpmorganScaExemptionReason {
    MerchantInitiatedTransaction,
    RecurringPayment,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganThreeDs {
    pub authentication_value: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authentication_transaction_id: Option<String>,
    #[serde(
        rename = "threeDSProgramProtocol",
        skip_serializing_if = "Option::is_none"
    )]
    pub three_ds_program_protocol: Option<String>,
    #[serde(flatten)]
    pub cartes_bancaires: Option<JpmorganCartesBancairesThreeDs>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganCartesBancairesThreeDs {
    pub version2: JpmorganThreeDsVersion2,
    pub authentication_value_calculation_method: &'static str,
    #[serde(rename = "threeDSChallengeType")]
    pub three_ds_challenge_type: JpmorganThreeDsChallengeType,
    pub issuer_assigned_authentication_exemption_encoded: String,
    pub three_domain_secure_authentication_method_code: JpmorganThreeDsAuthenticationMethod,
    pub issuer_assigned_authentication_fraud_score: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum JpmorganThreeDsAuthenticationMethod {
    Challenged,
    Frictionless,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum JpmorganThreeDsChallengeType {
    ChallengeRequested,
    NoChallenge,
}

#[derive(Debug, Serialize)]
pub struct JpmorganThreeDsVersion2 {
    #[serde(rename = "threeDSTransactionStatus")]
    pub status: common_enums::TransactionStatus,
    #[serde(
        rename = "threeDSTransactionStatusReasonCode",
        skip_serializing_if = "Option::is_none"
    )]
    pub reason: Option<String>,
}

/// ACH Bank Debit payment method structure for JPMorgan
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganAch {
    pub account_number: Secret<String>,
    pub financial_institution_routing_number: Secret<String>,
    pub account_type: JpmorganAchAccountType,
}

/// Billing and contact information for the account holder.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganAccountHolder {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub billing_address: Option<JpmorganAddress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<common_utils::Email>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone: Option<JpmorganPhone>,
}

/// ACH Account Type enum
#[derive(Debug, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum JpmorganAchAccountType {
    Checking,
    Savings,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Expiry {
    pub month: Secret<i32>,
    pub year: Secret<i32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganMerchant {
    pub merchant_software: JpmorganMerchantSoftware,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub soft_merchant: Option<JpmorganSoftMerchant>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganMerchantSoftware {
    pub company_name: Secret<String>,
    pub product_name: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganSoftMerchant {
    pub merchant_purchase_description: Secret<String>,
}

#[derive(Debug, Default, Copy, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "UPPERCASE")]
pub enum CapMethod {
    #[default]
    Now,
    Delayed,
    Manual,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganCaptureRequest {
    pub capture_method: CapMethod,
    pub amount: MinorUnit,
    pub currency: common_enums::Currency,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganVoidRequest {
    // As per the docs, this is not a required field
    // Since we always pass `true` in `isVoid` only during the void call, it makes more sense to have it required field
    pub is_void: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganRefundRequest {
    pub merchant: JpmorganMerchantRefund,
    pub amount: MinorUnit,
    pub currency: common_enums::Currency,
    pub payment_method_type: JpmorganRefundPaymentMethodType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganRefundPaymentMethodType {
    pub transaction_reference: JpmorganTransactionReference,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganTransactionReference {
    pub transaction_reference_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganMerchantRefund {
    pub merchant_software: JpmorganMerchantSoftware,
}

/// JPMorgan initiator type for stored credentials / MIT
#[derive(Debug, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum JpmorganInitiatorType {
    Cardholder,
    Merchant,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum JpmorganAuthorizationPurpose {
    Resubmission,
}

/// JPMorgan account on file status
#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum JpmorganAccountOnFile {
    NotStored,
    ToBeStored,
    Stored,
}

/// JPMorgan recurring sequence
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "UPPERCASE")]
pub enum JpmorganRecurringSequence {
    First,
    Subsequent,
}

/// JPMorgan recurring agreement details.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganRecurring {
    pub recurring_sequence: JpmorganRecurringSequence,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agreement_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_variable_amount: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum JpmorganMitAccountNumber<T: PaymentMethodDataTypes> {
    Card(RawCardNumber<T>),
    SafetechToken(Secret<String>),
}

/// Credential and original network references for a merchant-initiated payment.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganMitCard<T: PaymentMethodDataTypes> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authentication: Option<JpmorganAuthentication>,
    pub account_number: JpmorganMitAccountNumber<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_number_type: Option<JpmorganAccountNumberType>,
    pub expiry: Expiry,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wallet_provider: Option<JpmorganWalletProvider>,
    pub original_network_transaction_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_transaction_link_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merchant_sales_channel_name: Option<JpmorganMerchantSalesChannelName>,
}

/// SetupMandate's payment method type — always carries `card`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganSetupMandatePaymentMethodType<T: PaymentMethodDataTypes> {
    pub card: JpmorganCard<T>,
}

/// Direct credential used for a merchant-initiated payment.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganRepeatPaymentMethodType<T: PaymentMethodDataTypes> {
    pub card: JpmorganMitCard<T>,
}

/// Verification request for initial credential storage without a funds hold.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganSetupMandateRequest<T: PaymentMethodDataTypes> {
    pub currency: common_enums::Currency,
    pub merchant: JpmorganMerchant,
    pub payment_method_type: JpmorganSetupMandatePaymentMethodType<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_holder: Option<JpmorganAccountHolder>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recurring_sequence: Option<JpmorganRecurringSequence>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merchant_order_number: Option<String>,
    pub initiator_type: JpmorganInitiatorType,
    pub account_on_file: JpmorganAccountOnFile,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub statement_descriptor: Option<String>,
}

/// RepeatPayment request (subsequent MIT).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganRepeatPaymentRequest<T: PaymentMethodDataTypes> {
    pub capture_method: CapMethod,
    pub amount: MinorUnit,
    pub currency: common_enums::Currency,
    pub merchant: JpmorganMerchant,
    pub payment_method_type: JpmorganRepeatPaymentMethodType<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_holder: Option<JpmorganAccountHolder>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ship_to: Option<JpmorganShipTo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recurring: Option<JpmorganRecurring>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authorization_purpose: Option<JpmorganAuthorizationPurpose>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merchant_order_number: Option<String>,
    pub initiator_type: JpmorganInitiatorType,
    pub account_on_file: JpmorganAccountOnFile,
    pub is_amount_final: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub statement_descriptor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partial_authorization_support: Option<JpmorganPartialAuthorizationSupport>,
}

// ---- Google Pay (encrypted) request structs ----

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganGooglePay {
    /// Latitude/longitude string required by JPMorgan (e.g. "0,0" when unavailable)
    pub lat_long: String,
    pub encrypted_payment_bundle: JpmorganEncryptedPaymentBundle,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganEncryptedPaymentBundle {
    /// The full signedMessage JSON string from Google Pay (contains encryptedMessage, ephemeralPublicKey, tag)
    pub encrypted_payload: Secret<String>,
    pub encrypted_payment_header: JpmorganEncryptedPaymentHeader,
    /// Maps from intermediateSigningKey.signatures[0] (ECv2) or signature (ECv1) in the Google token
    pub signature: Secret<String>,
    /// e.g. "ECv1" or "ECv2"
    pub protocol_version: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganEncryptedPaymentHeader {
    /// The ephemeralPublicKey extracted from the Google Pay signedMessage
    pub ephemeral_public_key: Secret<String>,
}

/// Helper structs for deserializing the Google Pay token string
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GooglePayToken {
    pub protocol_version: String,
    pub signature: Secret<String>,
    #[serde(default)]
    pub intermediate_signing_key: Option<GooglePayIntermediateSigningKey>,
    pub signed_message: Secret<String>,
}

#[derive(Debug, Deserialize)]
pub struct GooglePayIntermediateSigningKey {
    pub signatures: Vec<Secret<String>>,
}

/// The parsed signedMessage JSON inside the Google Pay token
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GooglePaySignedMessage {
    pub ephemeral_public_key: Secret<String>,
}

#[derive(Serialize)]
pub struct JpmorganVerificationMetadata {
    pub resource: JpmorganResourceContext,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JpmorganResourceContext {
    #[serde(rename = "type")]
    pub resource_type: JpmorganResourceType,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JpmorganResourceType {
    Verification,
}

pub enum JpmorganSyncResource {
    Payment(String),
    Verification(String),
}
