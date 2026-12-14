use super::*;
use base64::Engine;
use common_utils::ext_traits::OptionExt;
use hyperswitch_masking::PeekInterface;

pub const FLUID_DATA_DESCRIPTOR: &str = "RklEPUNPTU1PTi5BUFBMRS5JTkFQUC5QQVlNRU5U";
pub const FLUID_DATA_DESCRIPTOR_FOR_SAMSUNG_PAY: &str = "FID=COMMON.SAMSUNG.INAPP.PAYMENT";
pub const BANK_OF_AMERICA_WEBHOOK_SIGNATURE_HEADER: &str = "v-c-signature";
pub(crate) const MASTERCARD_UCAF_COLLECTION_INDICATOR: &str = "2";
pub(crate) const VERES_ENROLLED_AUTHENTICATED: &str = "Y";
const BOA_MASTERCARD_CARD_TYPE: &str = "002";
const MAX_STATE_LENGTH: usize = 20;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankofamericaPaymentsRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    pub(crate) processing_information: ProcessingInformation,
    pub(crate) payment_information: PaymentInformation<T>,
    pub(crate) order_information: OrderInformationWithBill,
    pub(crate) client_reference_information: ClientReferenceInformation,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) consumer_authentication_information: Option<BankOfAmericaConsumerAuthInformation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) merchant_defined_information: Option<Vec<MerchantDefinedInformation>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) merchant_information: Option<MerchantInformation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) token_information: Option<BankOfAmericaTokenInformationRequest>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MerchantInformation {
    pub(crate) merchant_descriptor: MerchantDescriptor,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MerchantDescriptor {
    pub(crate) name: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankOfAmericaTokenInformationRequest {
    pub(crate) transient_token_jwt: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessingInformation {
    pub(crate) action_list: Option<Vec<BankOfAmericaActionsList>>,
    pub(crate) action_token_types: Option<Vec<BankOfAmericaActionsTokenType>>,
    pub(crate) authorization_options: Option<BankOfAmericaAuthorizationOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) commerce_indicator: Option<String>,
    pub(crate) capture: Option<bool>,
    pub(crate) capture_options: Option<CaptureOptions>,
    pub(crate) payment_solution: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) bank_transfer_options: Option<BankTransferOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) purchase_level: Option<BankOfAmericaPurchaseLevel>,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub enum BankOfAmericaPurchaseLevel {
    #[serde(rename = "3")]
    Three,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankTransferOptions {
    pub(crate) sec_code: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BankOfAmericaActionsList {
    TokenCreate,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BankOfAmericaActionsTokenType {
    PaymentInstrument,
    Customer,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankOfAmericaAuthorizationOptions {
    pub(crate) initiator: Option<BankOfAmericaPaymentInitiator>,
    pub(crate) merchant_initiated_transaction: Option<MerchantInitiatedTransaction>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) ignore_avs_result: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) ignore_cv_result: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureOptions {
    pub(crate) capture_sequence_number: u32,
    pub(crate) total_capture_count: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) is_final: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankOfAmericaPaymentInitiator {
    #[serde(rename = "type")]
    pub(crate) initiator_type: Option<BankOfAmericaPaymentInitiatorTypes>,
    pub(crate) credential_stored_on_file: Option<bool>,
    pub(crate) stored_credential_used: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BankOfAmericaPaymentInitiatorTypes {
    Customer,
    Merchant,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MerchantInitiatedTransaction {
    pub(crate) reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) previous_transaction_id: Option<Secret<String>>,
    pub(crate) original_authorized_amount: Option<String>,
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
    SamsungPay(Box<SamsungPayPaymentInformation>),
    NetworkToken(Box<NetworkTokenPaymentInformation>),
    CardToken(Box<CardTokenPaymentInformation>),
    ECheck(Box<ECheckPaymentInformation>),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ECheckPaymentInformation {
    pub(crate) bank: ECheckBank,
    pub(crate) payment_type: ECheckPaymentType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ECheckBank {
    pub(crate) account: ECheckBankAccount,
    pub(crate) routing_number: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ECheckBankAccount {
    pub(crate) number: Secret<String>,
    #[serde(rename = "type")]
    pub(crate) account_type: ECheckAccountType,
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
    pub(crate) name: Secret<String>,
}

/// Empty payment information used when a transient token JWT is provided
/// via token_information. The token contains all card details.
#[derive(Debug, Serialize)]
pub struct CardTokenPaymentInformation {}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardPaymentInformation<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    pub(crate) card: Card<T>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Card<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize> {
    pub(crate) number: RawCardNumber<T>,
    pub(crate) expiration_month: Secret<String>,
    pub(crate) expiration_year: Secret<String>,
    pub(crate) security_code: Option<Secret<String>>,
    #[serde(rename = "type")]
    pub(crate) card_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) type_selection_indicator: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FluidData {
    pub(crate) value: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) descriptor: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenizedCard {
    pub(crate) number: cards::CardNumber,
    pub(crate) expiration_month: Secret<String>,
    pub(crate) expiration_year: Secret<String>,
    pub(crate) cryptogram: Option<Secret<String>>,
    pub(crate) transaction_type: TransactionType,
}

#[derive(Debug, Serialize)]
pub enum TransactionType {
    #[serde(rename = "1")]
    InApp,
    #[serde(rename = "1")]
    ApplePay,
    #[serde(rename = "1")]
    SamsungPay,
    #[serde(rename = "3")]
    StoredCredentials,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplePayTokenizedCard {
    pub(crate) transaction_type: TransactionType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplePayTokenPaymentInformation {
    pub(crate) fluid_data: FluidData,
    pub(crate) tokenized_card: ApplePayTokenizedCard,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplePayPaymentInformation {
    pub(crate) tokenized_card: TokenizedCard,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GooglePayTokenPaymentInformation {
    pub(crate) fluid_data: FluidData,
    pub(crate) tokenized_card: GooglePayTokenizedCard,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GooglePayTokenizedCard {
    pub(crate) transaction_type: TransactionType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GooglePayPaymentInformation {
    pub(crate) tokenized_card: TokenizedCard,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SamsungPayTokenizedCard {
    pub(crate) transaction_type: TransactionType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SamsungPayPaymentInformation {
    pub(crate) fluid_data: FluidData,
    pub(crate) tokenized_card: SamsungPayTokenizedCard,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SamsungPayFluidDataValue {
    pub(crate) public_key_hash: Secret<String>,
    pub(crate) version: String,
    pub(crate) data: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MandatePaymentTokenizedCard {
    pub(crate) transaction_type: TransactionType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MandateCard {
    pub(crate) type_selection_indicator: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MandatePaymentInformation {
    pub(crate) payment_instrument: BankOfAmericaPaymentInstrument,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) tokenized_card: Option<MandatePaymentTokenizedCard>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) card: Option<MandateCard>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardWithNtiPaymentInformation {
    pub(crate) card: CardWithNti,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardWithNti {
    pub(crate) number: cards::CardNumber,
    pub(crate) expiration_month: Secret<String>,
    pub(crate) expiration_year: Secret<String>,
    pub(crate) security_code: Option<Secret<String>>,
    #[serde(rename = "type")]
    pub(crate) card_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) type_selection_indicator: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct BankOfAmericaPaymentInstrument {
    pub(crate) id: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderInformationWithBill {
    pub(crate) amount_details: Amount,
    pub(crate) bill_to: Option<BillTo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) ship_to: Option<ShipTo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) line_items: Option<Vec<LineItem>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) invoice_details: Option<InvoiceDetails>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShipTo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) first_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) last_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) address1: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) address2: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) locality: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) administrative_area: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) postal_code: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) country: Option<common_enums::CountryAlpha2>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) phone_number: Option<Secret<String>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineItem {
    pub(crate) product_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) product_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) product_sku: Option<String>,
    pub(crate) quantity: u16,
    pub(crate) unit_price: StringMajorUnit,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) tax_amount: Option<StringMajorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) unit_of_measure: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) commodity_code: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InvoiceDetails {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) purchase_order_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) taxable: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Amount {
    pub(crate) total_amount: StringMajorUnit,
    pub(crate) currency: common_enums::Currency,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) tax_amount: Option<StringMajorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) discount_amount: Option<StringMajorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) duty_amount: Option<StringMajorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) freight_amount: Option<StringMajorUnit>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BillTo {
    pub(crate) first_name: Option<Secret<String>>,
    pub(crate) last_name: Option<Secret<String>>,
    pub(crate) address1: Option<Secret<String>>,
    pub(crate) locality: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) administrative_area: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) postal_code: Option<Secret<String>>,
    pub(crate) country: Option<common_enums::CountryAlpha2>,
    pub(crate) email: pii::Email,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientReferenceInformation {
    pub(crate) code: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankOfAmericaConsumerAuthInformation {
    pub(crate) ucaf_collection_indicator: Option<Secret<String>>,
    pub(crate) cavv: Option<Secret<String>>,
    pub(crate) ucaf_authentication_data: Option<Secret<String>>,
    pub(crate) xid: Option<Secret<String>>,
    pub(crate) directory_server_transaction_id: Option<Secret<String>>,
    pub(crate) specification_version: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) pa_specification_version: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) pares_status: Option<BankOfAmericaParesStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) veres_enrolled: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) eci_raw: Option<String>,
}

/// `consumerAuthenticationInformation.paresStatus`: the outcome of a 3-D Secure
/// authentication run through Bank of America payer authentication.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum BankOfAmericaParesStatus {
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

impl From<BankOfAmericaParesStatus> for common_enums::TransactionStatus {
    fn from(status: BankOfAmericaParesStatus) -> Self {
        match status {
            BankOfAmericaParesStatus::AuthenticationSuccessful => Self::Success,
            BankOfAmericaParesStatus::AuthenticationAttempted => Self::NotVerified,
            BankOfAmericaParesStatus::AuthenticationFailed => Self::Failure,
            BankOfAmericaParesStatus::AuthenticationNotCompleted => Self::VerificationNotPerformed,
            BankOfAmericaParesStatus::CardChallenged => Self::ChallengeRequired,
            BankOfAmericaParesStatus::AuthenticationRejected => Self::Rejected,
        }
    }
}

impl From<common_enums::TransactionStatus> for BankOfAmericaParesStatus {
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

/// `consumerAuthenticationInformation.veresEnrolled` of the enrollment check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum BankOfAmericaVeresEnrolled {
    /// Card enrolled; the outcome is in `paresStatus`.
    #[serde(rename = "Y")]
    Enrolled,
    /// Card not enrolled or cardholder not participating.
    #[serde(rename = "N")]
    NotEnrolled,
    /// Unable to authenticate (not available on lookup, enrollment error, time out).
    #[serde(rename = "U")]
    Unavailable,
    /// Authentication bypassed.
    #[serde(rename = "B")]
    Bypassed,
    /// Any value this connector does not list.
    #[serde(other)]
    Unknown,
}

impl BankOfAmericaVeresEnrolled {
    pub(crate) fn as_code(self) -> &'static str {
        match self {
            Self::Enrolled => "Y",
            Self::NotEnrolled => "N",
            Self::Unavailable => "U",
            Self::Bypassed => "B",
            Self::Unknown => "",
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MerchantDefinedInformation {
    key: usize,
    value: String,
}

#[derive(Debug, Serialize)]
pub enum PaymentSolution {
    ApplePay,
    GooglePay,
    SamsungPay,
}

pub fn convert_metadata_to_merchant_defined_info(
    metadata: Value,
    merchant_order_id: Option<String>,
) -> Vec<MerchantDefinedInformation> {
    let mut iter = 1usize;
    let mut result: Vec<MerchantDefinedInformation> = metadata
        .as_object()
        .map(|map| {
            let mut keys: Vec<_> = map.keys().cloned().collect();
            keys.sort();
            keys.into_iter()
                .map(|key| {
                    let value = map.get(&key);
                    let v = value
                        .and_then(|v| v.as_str().map(|s| s.to_string()))
                        .unwrap_or_else(|| value.map(|v| v.to_string()).unwrap_or_default());
                    let mdi = MerchantDefinedInformation {
                        key: iter,
                        value: format!("{key}={v}"),
                    };
                    iter += 1;
                    mdi
                })
                .collect::<Vec<MerchantDefinedInformation>>()
        })
        .unwrap_or_default();

    if let Some(merchant_ref_id) = merchant_order_id {
        result.push(MerchantDefinedInformation {
            key: iter,
            value: format!("merchant_order_reference_id={merchant_ref_id}"),
        });
    }
    result
}

pub fn build_bill_to(
    address_details: Option<&domain_types::payment_address::Address>,
    email: pii::Email,
) -> Result<BillTo, error_stack::Report<IntegrationError>> {
    let default_address = BillTo {
        first_name: None,
        last_name: None,
        address1: None,
        locality: None,
        administrative_area: None,
        postal_code: None,
        country: None,
        email: email.clone(),
    };

    Ok(address_details
        .and_then(|addr| {
            addr.address.as_ref().map(|addr| {
                let administrative_area = addr.to_state_code_as_optional().unwrap_or_else(|err| {
                    tracing::warn!(
                        ?err,
                        "Failed to convert state to code, using raw state value"
                    );
                    addr.state
                        .as_ref()
                        .and_then(|state| state.code_or_name())
                        .map(|state| {
                            Secret::new(format!(
                                "{:.width$}",
                                state.clone().expose(),
                                width = MAX_STATE_LENGTH
                            ))
                        })
                });

                BillTo {
                    first_name: addr.first_name.clone(),
                    last_name: addr.last_name.clone(),
                    address1: addr.line1.clone(),
                    locality: addr.city.clone().map(|city| Secret::new(city.expose())),
                    administrative_area,
                    postal_code: addr.zip.clone(),
                    country: addr.country,
                    email,
                }
            })
        })
        .unwrap_or(default_address))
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

/// Level II / III order data of an Authorize request, already in wire units.
pub struct L2L3OrderData {
    pub(crate) line_items: Option<Vec<LineItem>>,
    pub(crate) invoice_details: Option<InvoiceDetails>,
    pub(crate) tax_amount: Option<StringMajorUnit>,
    pub(crate) discount_amount: Option<StringMajorUnit>,
    pub(crate) duty_amount: Option<StringMajorUnit>,
    pub(crate) freight_amount: Option<StringMajorUnit>,
}

/// True when the request carries at least one Level II / III line item.
pub fn has_l2_l3_line_items(l2_l3_data: Option<&domain_types::connector_types::L2L3Data>) -> bool {
    l2_l3_data
        .and_then(|data| data.order_info.as_ref())
        .and_then(|order_info| order_info.order_details.as_ref())
        .is_some_and(|order_details| !order_details.is_empty())
}

/// Maps `l2_l3_data` onto `orderInformation.lineItems[]`, `invoiceDetails` and the
/// tax / discount / duty / freight members of `amountDetails`. Every member stays
/// `None` when the request carries no Level II / III data, and every amount goes
/// through the connector's amount converter. Sent on sale and authorization-only
/// requests alike: the capture request has no carrier for this data.
pub fn build_l2_l3_order_data<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    item: &BankofamericaRouterData<
        RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        T,
    >,
) -> Result<L2L3OrderData, error_stack::Report<IntegrationError>> {
    let convert = |money: &common_utils::types::Money, field: &str| {
        item.connector
            .amount_converter
            .convert(money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(format!(
                        "Failed to convert l2_l3_data {field} to the major-unit amount Bank of America expects."
                    )),
                    ..Default::default()
                },
            })
    };
    let l2_l3_data = item.router_data.resource_common_data.l2_l3_data.as_deref();

    let line_items = l2_l3_data
        .and_then(domain_types::connector_types::L2L3Data::get_order_details)
        .filter(|order_details| !order_details.is_empty())
        .map(|order_details| {
            order_details
                .into_iter()
                .map(|detail| {
                    let unit_money = detail.get_unit_money(&item.router_data.request.money);
                    let tax_money = detail.get_total_tax_money(&item.router_data.request.money);
                    Ok(LineItem {
                        product_name: detail.product_name,
                        // Bank of America's productCode is a product category (it
                        // defaults to `default`), so it is fed from `category`.
                        product_code: detail.category,
                        product_sku: detail.sku,
                        quantity: detail.quantity,
                        unit_price: convert(&unit_money, "order_details.amount")?,
                        tax_amount: tax_money
                            .as_ref()
                            .map(|tax| convert(tax, "order_details.total_tax_amount"))
                            .transpose()?,
                        unit_of_measure: detail.unit_of_measure,
                        commodity_code: detail.commodity_code,
                    })
                })
                .collect::<Result<Vec<_>, error_stack::Report<IntegrationError>>>()
        })
        .transpose()?;

    let order_tax_amount = l2_l3_data
        .and_then(|data| data.tax_info.as_ref())
        .and_then(|tax| tax.get_order_tax_money(&item.router_data.request.money));
    let purchase_order_number = l2_l3_data
        .and_then(domain_types::connector_types::L2L3Data::get_merchant_order_reference_id);
    // `taxable` is required when tax is charged on the order.
    let taxable = order_tax_amount
        .as_ref()
        .map(|tax| tax.amount().get_amount_as_i64() > 0);
    let invoice_details =
        (purchase_order_number.is_some() || taxable.is_some()).then_some(InvoiceDetails {
            purchase_order_number,
            taxable,
        });

    Ok(L2L3OrderData {
        line_items,
        invoice_details,
        tax_amount: order_tax_amount
            .as_ref()
            .map(|tax| convert(tax, "tax_info.order_tax_amount"))
            .transpose()?,
        discount_amount: l2_l3_data
            .and_then(|data| data.order_info.as_ref())
            .and_then(|order| order.get_discount_money(&item.router_data.request.money))
            .as_ref()
            .map(|discount| convert(discount, "order_info.discount_amount"))
            .transpose()?,
        duty_amount: l2_l3_data
            .and_then(|data| data.order_info.as_ref())
            .and_then(|order| order.get_duty_money(&item.router_data.request.money))
            .as_ref()
            .map(|duty| convert(duty, "order_info.duty_amount"))
            .transpose()?,
        freight_amount: l2_l3_data
            .and_then(|data| data.order_info.as_ref())
            .and_then(|order| order.get_shipping_money(&item.router_data.request.money))
            .as_ref()
            .map(|freight| convert(freight, "order_info.shipping_cost"))
            .transpose()?,
    })
}

/// Builds `orderInformation.shipTo` from the shipping address, with the same
/// new-line handling as `billTo`. `None` when the request carries no shipping
/// address detail at all.
pub fn build_ship_to(shipping: Option<&domain_types::payment_address::Address>) -> Option<ShipTo> {
    let shipping = shipping?;
    let address = shipping.address.as_ref();
    // A known state resolves to its code. Anything else is passed through only
    // while it fits the administrativeArea limit: shipping is optional
    // data and must not fail the payment the way the mandatory billing state does.
    let administrative_area = address.and_then(|addr| match addr.to_state_code_as_optional() {
        Ok(state) => state,
        Err(_) => addr
            .get_optional_state()
            .remove_new_line()
            .filter(|state| state.peek().len() <= MAX_STATE_LENGTH),
    });
    let ship_to = ShipTo {
        first_name: address.and_then(|addr| addr.first_name.remove_new_line()),
        last_name: address.and_then(|addr| addr.last_name.remove_new_line()),
        address1: address.and_then(|addr| addr.line1.remove_new_line()),
        address2: address.and_then(|addr| addr.line2.remove_new_line()),
        locality: address.and_then(|addr| addr.city.remove_new_line()),
        administrative_area,
        postal_code: address.and_then(|addr| addr.zip.remove_new_line()),
        country: address.and_then(|addr| addr.country),
        // Bank of America exposes one `phoneNumber` field, so include the country calling
        // code when the caller supplies it. The helper falls back to the local number when
        // it is absent.
        phone_number: shipping
            .phone
            .as_ref()
            .and_then(|phone| phone.get_e123_phone_number())
            .remove_new_line(),
    };
    let has_value = ship_to.country.is_some()
        || [
            &ship_to.first_name,
            &ship_to.last_name,
            &ship_to.address1,
            &ship_to.address2,
            &ship_to.locality,
            &ship_to.administrative_area,
            &ship_to.postal_code,
            &ship_to.phone_number,
        ]
        .iter()
        .any(|field| field.is_some());
    has_value.then_some(ship_to)
}

/// Builds `merchantInformation.merchantDescriptor` (dynamic descriptor) from the
/// request's billing descriptor: its `name`, else its `statement_descriptor`.
pub fn build_merchant_information(
    billing_descriptor: Option<&domain_types::connector_types::BillingDescriptor>,
) -> Option<MerchantInformation> {
    billing_descriptor
        .and_then(|descriptor| {
            descriptor
                .name
                .clone()
                .or_else(|| descriptor.statement_descriptor.clone().map(Secret::new))
        })
        .map(|name| MerchantInformation {
            merchant_descriptor: MerchantDescriptor { name },
        })
}

pub fn get_error_reason(
    error_info: Option<String>,
    detailed_error_info: Option<String>,
    avs_error_info: Option<String>,
) -> Option<String> {
    match (error_info, detailed_error_info, avs_error_info) {
        (Some(message), Some(details), Some(avs_message)) => Some(format!(
            "{message}, detailed_error_information: {details}, avs_message: {avs_message}",
        )),
        (Some(message), Some(details), None) => {
            Some(format!("{message}, detailed_error_information: {details}"))
        }
        (Some(message), None, Some(avs_message)) => {
            Some(format!("{message}, avs_message: {avs_message}"))
        }
        (None, Some(details), Some(avs_message)) => {
            Some(format!("{details}, avs_message: {avs_message}"))
        }
        (Some(message), None, None) => Some(message),
        (None, Some(details), None) => Some(details),
        (None, None, Some(avs_message)) => Some(avs_message),
        (None, None, None) => None,
    }
}

pub fn get_boa_mandate_action_details(
    disable_avs: Option<bool>,
    disable_cvn: Option<bool>,
) -> (
    Option<Vec<BankOfAmericaActionsList>>,
    Option<Vec<BankOfAmericaActionsTokenType>>,
    Option<BankOfAmericaAuthorizationOptions>,
) {
    (
        Some(vec![BankOfAmericaActionsList::TokenCreate]),
        Some(vec![
            BankOfAmericaActionsTokenType::PaymentInstrument,
            BankOfAmericaActionsTokenType::Customer,
        ]),
        Some(BankOfAmericaAuthorizationOptions {
            initiator: Some(BankOfAmericaPaymentInitiator {
                initiator_type: Some(BankOfAmericaPaymentInitiatorTypes::Customer),
                credential_stored_on_file: Some(true),
                stored_credential_used: None,
            }),
            merchant_initiated_transaction: None,
            ignore_avs_result: disable_avs,
            ignore_cv_result: disable_cvn,
        }),
    )
}

pub fn normalize_bankofamerica_card_network(card_network: Option<&str>) -> Option<&'static str> {
    card_network.and_then(|network| match network.to_lowercase().as_str() {
        "001" | "visa" => Some("visa"),
        "002" | "mastercard" => Some("mastercard"),
        "024" | "042" | "maestro" => Some("maestro"),
        "003" | "amex" | "americanexpress" => Some("amex"),
        "004" | "discover" => Some("discover"),
        "005" | "diners" | "dinersclub" => Some("diners"),
        "007" | "jcb" => Some("jcb"),
        "036" | "cartesbancaires" => Some("cartesbancaires"),
        "rupay" => Some("rupay"),
        "062" | "unionpay" | "upi" => Some("unionpay"),
        _ => None,
    })
}

/// Commerce indicator for a wallet payment: network-specific authenticated
/// values for PAN-only GooglePay under 3DS, the wallet's own cryptogram
/// carrier otherwise, and `internet` for plain card payments.
pub fn get_commerce_indicator_for_wallet_payment<T: PaymentMethodDataTypes>(
    payment_solution: Option<&PaymentSolution>,
    payment_method_data: &PaymentMethodData<T>,
    authentication_type: common_enums::AuthenticationType,
    card_network: Option<&str>,
) -> Option<String> {
    match payment_solution {
        Some(PaymentSolution::GooglePay) => {
            let is_pan_only = matches!(
                payment_method_data,
                PaymentMethodData::Wallet(WalletData::GooglePay(data))
                    if data
                        .info
                        .assurance_details
                        .as_ref()
                        .is_some_and(|details| !details.card_holder_authenticated)
            );

            if is_pan_only {
                Some(
                    if authentication_type == common_enums::AuthenticationType::ThreeDs {
                        match normalize_bankofamerica_card_network(card_network) {
                            Some("diners") => "pb",
                            Some("mastercard") | Some("maestro") => "spa",
                            Some("visa") => "vbv",
                            Some("amex") => "aesk",
                            Some("discover") => "dipb",
                            Some("jcb") => "js",
                            _ => "internet",
                        }
                    } else {
                        "internet"
                    }
                    .to_string(),
                )
            } else {
                // CRYPTOGRAM_3DS tokens already carry their cryptogram and ECI,
                // so the commerce indicator is omitted.
                None
            }
        }
        Some(PaymentSolution::ApplePay) | Some(PaymentSolution::SamsungPay) => Some(
            card_network
                .map(|network| match network.to_lowercase().as_str() {
                    "mastercard" => "spa",
                    _ => "internet",
                })
                .unwrap_or("internet")
                .to_string(),
        ),
        None => Some(String::from("internet")),
    }
}

pub fn get_commerce_indicator_for_authentication_result(
    card_network: Option<String>,
    eci: String,
    trans_status: Option<&common_enums::TransactionStatus>,
) -> String {
    let card_network = normalize_bankofamerica_card_network(card_network.as_deref());
    let mastercard_identity_check_failed =
        matches!(card_network, Some("mastercard") | Some("maestro"))
            && matches!(
                trans_status,
                Some(common_enums::TransactionStatus::Failure)
                    | Some(common_enums::TransactionStatus::Rejected)
            );
    if mastercard_identity_check_failed {
        return "spa_failure".to_string();
    }
    match eci.as_str() {
        "00" | "01" | "02" => match card_network {
            Some("mastercard") | Some("maestro") => "spa",
            _ => "internet",
        },
        "05" => match card_network {
            Some("amex") => "aesk",
            Some("discover") => "dipb",
            Some("diners") => "pb",
            Some("unionpay") => "up3ds",
            Some("visa") => "vbv",
            Some("jcb") => "js",
            Some("rupay") => "oci",
            _ => "internet",
        },
        "06" => match card_network {
            Some("amex") => "aesk_attempted",
            Some("discover") => "dipb_attempted",
            Some("diners") => "pb_attempted",
            Some("unionpay") => "up3ds_attempted",
            Some("visa") => "vbv_attempted",
            Some("jcb") => "js_attempted",
            Some("rupay") => "oci_attempted",
            Some("mastercard") | Some("maestro") => "spa",
            _ => "internet",
        },
        "07" => match card_network {
            Some("unionpay") => "up3ds_failure",
            Some("visa") => "vbv_failure",
            Some("jcb") => "js_failure",
            Some("rupay") => "oci_failure",
            Some("mastercard") | Some("maestro") => "spa",
            _ => "internet",
        },
        _ => "internet",
    }
    .to_string()
}

/// Builds `consumerAuthenticationInformation` for a card that was authenticated by
/// an external 3-D Secure service (Hyperswitch-provided `authentication_data`).
/// Fails closed when the external authentication did not succeed.
pub(crate) fn build_boa_consumer_auth_information(
    authn_data: &domain_types::router_request_types::AuthenticationData,
    card_network: Option<&common_enums::CardNetwork>,
    card_type: Option<&str>,
) -> Result<BankOfAmericaConsumerAuthInformation, error_stack::Report<IntegrationError>> {
    if matches!(
        authn_data.trans_status,
        Some(common_enums::TransactionStatus::Failure)
            | Some(common_enums::TransactionStatus::Rejected)
            | Some(common_enums::TransactionStatus::ChallengeRequired)
            | Some(common_enums::TransactionStatus::ChallengeRequiredDecoupledAuthentication)
            | Some(common_enums::TransactionStatus::SecurePaymentConfirmationRequired)
    ) {
        return Err(IntegrationError::InvalidDataFormat {
            field_name: "authentication_data.trans_status",
            context: utils::integration_ctx(
                "the external 3DS authentication failed, was rejected, or stopped at a challenge that was never validated",
                "Do not authorize after a failed authentication; complete the challenge before authorizing",
            ),
        }
        .into());
    }
    let (ucaf_authentication_data, cavv, ucaf_collection_indicator) = if card_network
        == Some(&common_enums::CardNetwork::Mastercard)
        || card_type == Some(BOA_MASTERCARD_CARD_TYPE)
    {
        (
            authn_data.cavv.clone(),
            None,
            Some(MASTERCARD_UCAF_COLLECTION_INDICATOR.to_string()),
        )
    } else {
        (None, authn_data.cavv.clone(), None)
    };
    Ok(BankOfAmericaConsumerAuthInformation {
        ucaf_collection_indicator: ucaf_collection_indicator.map(Secret::new),
        cavv,
        ucaf_authentication_data,
        xid: None,
        directory_server_transaction_id: authn_data.ds_trans_id.clone().map(Secret::new),
        specification_version: authn_data
            .message_version
            .clone()
            .map(|version| Secret::new(version.to_string())),
        pa_specification_version: authn_data
            .message_version
            .clone()
            .map(|version| Secret::new(version.to_string())),
        pares_status: authn_data
            .trans_status
            .clone()
            .map(BankOfAmericaParesStatus::from),
        veres_enrolled: Some(VERES_ENROLLED_AUTHENTICATED.to_string()),
        eci_raw: authn_data.eci.clone(),
    })
}

pub(crate) type BoaSetupMandateWalletPaymentInformation<T> = (
    PaymentInformation<T>,
    Option<PaymentSolution>,
    Option<String>,
);

pub(crate) fn build_boa_setup_mandate_wallet_payment_information<T>(
    wallet_data: &WalletData,
) -> Result<BoaSetupMandateWalletPaymentInformation<T>, error_stack::Report<IntegrationError>>
where
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
{
    match wallet_data {
        WalletData::ApplePay(apple_pay_data) => match apple_pay_data
            .payment_data
            .get_decrypted_apple_pay_payment_data_optional()
        {
            Some(decrypt_data) => Ok((
                PaymentInformation::ApplePay(Box::new(ApplePayPaymentInformation {
                    tokenized_card: TokenizedCard {
                        number: decrypt_data.application_primary_account_number.clone(),
                        cryptogram: Some(
                            decrypt_data.payment_data.online_payment_cryptogram.clone(),
                        ),
                        transaction_type: TransactionType::InApp,
                        expiration_year: decrypt_data.get_four_digit_expiry_year(),
                        expiration_month: decrypt_data.get_expiry_month(),
                    },
                })),
                Some(PaymentSolution::ApplePay),
                Some(apple_pay_data.payment_method.network.clone()),
            )),
            None => {
                let apple_pay_encrypted_data = apple_pay_data
                    .payment_data
                    .get_encrypted_apple_pay_payment_data_mandatory()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "Apple pay encrypted data",
                        context: Default::default(),
                    })?;
                Ok((
                    PaymentInformation::ApplePayToken(Box::new(ApplePayTokenPaymentInformation {
                        fluid_data: FluidData {
                            value: Secret::from(apple_pay_encrypted_data.clone()),
                            descriptor: Some(FLUID_DATA_DESCRIPTOR.to_string()),
                        },
                        tokenized_card: ApplePayTokenizedCard {
                            transaction_type: TransactionType::InApp,
                        },
                    })),
                    Some(PaymentSolution::ApplePay),
                    Some(apple_pay_data.payment_method.network.clone()),
                ))
            }
        },
        WalletData::GooglePay(google_pay_data) => {
            let encrypted_token = google_pay_data
                .tokenization_data
                .get_encrypted_google_pay_token()
                .change_context(IntegrationError::MissingRequiredField {
                    field_name: "gpay wallet_token",
                    context: Default::default(),
                })?;
            Ok((
                PaymentInformation::GooglePayToken(Box::new(GooglePayTokenPaymentInformation {
                    fluid_data: FluidData {
                        value: Secret::from(BASE64_ENGINE.encode(encrypted_token)),
                        descriptor: None,
                    },
                    tokenized_card: GooglePayTokenizedCard {
                        transaction_type: TransactionType::InApp,
                    },
                })),
                Some(PaymentSolution::GooglePay),
                None,
            ))
        }
        WalletData::SamsungPay(samsung_pay_data) => {
            let samsung_pay_fluid_data_value =
                get_samsung_pay_fluid_data_value(&samsung_pay_data.payment_credential.token_data)?;
            let samsung_pay_fluid_data_str = serde_json::to_string(&samsung_pay_fluid_data_value)
                .change_context(
                IntegrationError::RequestEncodingFailed {
                    context: Default::default(),
                },
            )?;
            Ok((
                PaymentInformation::SamsungPay(Box::new(SamsungPayPaymentInformation {
                    fluid_data: FluidData {
                        value: Secret::new(BASE64_ENGINE.encode(samsung_pay_fluid_data_str)),
                        descriptor: Some(
                            BASE64_ENGINE.encode(FLUID_DATA_DESCRIPTOR_FOR_SAMSUNG_PAY),
                        ),
                    },
                    tokenized_card: SamsungPayTokenizedCard {
                        transaction_type: TransactionType::InApp,
                    },
                })),
                Some(PaymentSolution::SamsungPay),
                Some(samsung_pay_data.payment_credential.card_brand.to_string()),
            ))
        }
        _ => Err(IntegrationError::NotImplemented(
            utils::get_unimplemented_payment_method_error_message("BankOfAmerica"),
            Default::default(),
        )
        .into()),
    }
}

pub fn get_samsung_pay_fluid_data_value(
    samsung_pay_token_data: &payment_method_data::SamsungPayTokenData,
) -> Result<SamsungPayFluidDataValue, error_stack::Report<IntegrationError>> {
    let samsung_pay_header = josekit::jwt::decode_header(samsung_pay_token_data.data.peek())
        .change_context(IntegrationError::RequestEncodingFailed {
            context: Default::default(),
        })
        .attach_printable("Failed to decode samsung pay header")?;

    let samsung_pay_kid_optional = samsung_pay_header.claim("kid").and_then(|kid| kid.as_str());

    let public_key_hash = samsung_pay_kid_optional
        .get_required_value("samsung pay public_key_hash")
        .change_context(IntegrationError::RequestEncodingFailed {
            context: Default::default(),
        })?;

    Ok(SamsungPayFluidDataValue {
        public_key_hash: Secret::new(public_key_hash.to_string()),
        version: samsung_pay_token_data.version.clone(),
        data: Secret::new(BASE64_ENGINE.encode(samsung_pay_token_data.data.peek())),
    })
}

pub fn get_error_response(
    error_data: &Option<BankOfAmericaErrorInformation>,
    processor_information: &Option<ClientProcessorInformation>,
    risk_information: &Option<ClientRiskInformation>,
    attempt_status: Option<common_enums::AttemptStatus>,
    status_code: u16,
    transaction_id: String,
) -> ErrorResponse {
    let avs_message = risk_information.clone().map(|client_risk_information| {
        client_risk_information.rules.map(|rules| {
            rules
                .iter()
                .map(|risk_info| {
                    risk_info.name.clone().map_or("".to_string(), |name| {
                        format!(" , {}", name.clone().expose())
                    })
                })
                .collect::<Vec<String>>()
                .join("")
        })
    });

    let detailed_error_info = error_data.to_owned().and_then(|error_info| {
        error_info.details.map(|error_details| {
            error_details
                .iter()
                .map(|details| format!("{} : {}", details.field, details.reason))
                .collect::<Vec<_>>()
                .join(", ")
        })
    });
    let network_decline_code = processor_information
        .as_ref()
        .and_then(|info| info.response_code.clone());
    let network_advice_code = processor_information.as_ref().and_then(|info| {
        info.merchant_advice
            .as_ref()
            .and_then(|merchant_advice| merchant_advice.code_raw.clone())
    });

    let reason = get_error_reason(
        error_data
            .clone()
            .and_then(|error_details| error_details.message),
        detailed_error_info,
        avs_message.flatten(),
    );

    let error_message = error_data
        .clone()
        .and_then(|error_details| error_details.reason);

    ErrorResponse {
        code: error_message.clone().unwrap_or(NO_ERROR_CODE.to_string()),
        message: error_message
            .clone()
            .unwrap_or(NO_ERROR_MESSAGE.to_string()),
        reason,
        status_code,
        attempt_status: attempt_status.map(FlowStatus::Payment),
        connector_transaction_id: Some(transaction_id.clone()),
        network_advice_code,
        network_decline_code,
        network_error_message: None,
        typed_connector_response: None,
        raw_connector_response: None,
        raw_connector_request: None,
        typed_connector_request: None,
    }
}

pub fn get_error_response_if_failure(
    (info_response, status, http_code): (
        &BankOfAmericaClientReferenceResponse,
        common_enums::AttemptStatus,
        u16,
    ),
) -> Option<ErrorResponse> {
    if is_payment_failure(status) {
        Some(get_error_response(
            &info_response.error_information,
            &info_response.processor_information,
            &info_response.risk_information,
            Some(status),
            http_code,
            info_response.id.clone(),
        ))
    } else {
        None
    }
}

pub fn get_payment_response(
    (info_response, status, http_code): (
        &BankOfAmericaClientReferenceResponse,
        common_enums::AttemptStatus,
        u16,
    ),
) -> Result<PaymentsResponseData, Box<ErrorResponse>> {
    let error_response = get_error_response_if_failure((info_response, status, http_code));
    match error_response {
        Some(error) => Err(Box::new(error)),
        None => {
            let incremental_authorization_allowed =
                Some(status == common_enums::AttemptStatus::Authorized);
            let mandate_reference =
                info_response
                    .token_information
                    .clone()
                    .map(|token_info| MandateReference {
                        connector_mandate_id: token_info
                            .payment_instrument
                            .map(|payment_instrument| payment_instrument.id.expose()),
                        payment_method_id: None,
                        connector_mandate_request_reference_id: None,
                        mandate_metadata: None,
                    });

            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(info_response.id.clone()),
                redirection_data: None,
                mandate_reference: mandate_reference.map(Box::new),
                connector_metadata: None,
                network_txn_id: info_response.processor_information.as_ref().and_then(
                    |processor_information| {
                        processor_information
                            .network_transaction_id
                            .clone()
                            .map(|s| s.expose())
                    },
                ),
                network_txn_link_id: None,
                connector_response_reference_id: Some(
                    info_response
                        .client_reference_information
                        .code
                        .clone()
                        .unwrap_or(info_response.id.clone()),
                ),
                incremental_authorization_allowed,
                status_code: http_code,
                splits: None,
                payment_account_reference: None,
            })
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum BankofamericaPaymentsResponse {
    ClientReferenceInformation(Box<BankOfAmericaClientReferenceResponse>),
    ErrorInformation(Box<BankOfAmericaErrorInformationResponse>),
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BankofamericaRefundStatus {
    Succeeded,
    Transmitted,
    Failed,
    Pending,
    Voided,
    Cancelled,
    #[serde(rename = "201")]
    TwoZeroOne,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankOfAmericaClientReferenceResponse {
    pub(crate) id: String,
    pub(super) status: Option<BankofamericaPaymentStatus>,
    pub(crate) client_reference_information: ClientReferenceInformation,
    pub(super) processor_information: Option<ClientProcessorInformation>,
    processing_information: Option<ProcessingInformationResponse>,
    payment_information: Option<PaymentInformationResponse>,
    payment_insights_information: Option<PaymentInsightsInformation>,
    pub(super) risk_information: Option<ClientRiskInformation>,
    pub(super) token_information: Option<BankOfAmericaTokenInformation>,
    pub(super) error_information: Option<BankOfAmericaErrorInformation>,
    issuer_information: Option<IssuerInformation>,
    sender_information: Option<SenderInformation>,
    payment_account_information: Option<PaymentAccountInformation>,
    reconciliation_id: Option<String>,
    pub(crate) consumer_authentication_information: Option<ConsumerAuthenticationInformation>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BankofamericaPaymentStatus {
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientProcessorInformation {
    pub(super) avs: Option<Avs>,
    pub(super) card_verification: Option<CardVerification>,
    processor: Option<ProcessorResponse>,
    network_transaction_id: Option<Secret<String>>,
    pub(super) approval_code: Option<String>,
    merchant_advice: Option<MerchantAdvice>,
    response_code: Option<String>,
    ach_verification: Option<AchVerification>,
    pub(super) system_trace_audit_number: Option<String>,
    event_status: Option<String>,
    pub(super) retrieval_reference_number: Option<String>,
    pub(super) consumer_authentication_response: Option<ConsumerAuthenticationResponse>,
    response_details: Option<String>,
    transaction_id: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Avs {
    code: Option<String>,
    code_raw: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardVerification {
    result_code: Option<String>,
    result_code_raw: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessorResponse {
    name: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MerchantAdvice {
    code: Option<String>,
    code_raw: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AchVerification {
    result_code_raw: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsumerAuthenticationResponse {
    code: Option<String>,
    code_raw: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessingInformationResponse {
    payment_solution: Option<String>,
    commerce_indicator: Option<String>,
    commerce_indicator_label: Option<String>,
    authorization_options: Option<AuthorizationOptions>,
    ecommerce_indicator: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthorizationOptions {
    auth_type: Option<String>,
    initiator: Option<Initiator>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Initiator {
    merchant_initiated_transaction: Option<MerchantInitiatedTransactionResponse>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MerchantInitiatedTransactionResponse {
    agreement_id: Option<String>,
    previous_transaction_id: Option<String>,
    original_authorized_amount: Option<StringMajorUnit>,
    reason: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentInformationResponse {
    tokenized_card: Option<CardResponseObject>,
    customer: Option<CustomerResponseObject>,
    card: Option<CardResponseObject>,
    scheme: Option<String>,
    bin: Option<String>,
    account_type: Option<String>,
    issuer: Option<String>,
    bin_country: Option<common_enums::CountryAlpha2>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardResponseObject {
    suffix: Option<String>,
    prefix: Option<String>,
    expiration_month: Option<Secret<String>>,
    expiration_year: Option<Secret<String>>,
    #[serde(rename = "type")]
    card_type: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomerResponseObject {
    customer_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentInsightsInformation {
    response_insights: Option<ResponseInsights>,
    rule_results: Option<RuleResults>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResponseInsights {
    category_code: Option<String>,
    category: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleResults {
    id: Option<String>,
    decision: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientRiskInformation {
    rules: Option<Vec<ClientRiskInformationRules>>,
    profile: Option<Profile>,
    score: Option<Score>,
    info_codes: Option<InfoCodes>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ClientRiskInformationRules {
    name: Option<Secret<String>>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    early_decision: Option<String>,
    name: Option<String>,
    decision: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Score {
    factor_codes: Option<Vec<String>>,
    result: Option<RiskResult>,
    model_used: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum RiskResult {
    StringVariant(String),
    IntVariant(u64),
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InfoCodes {
    address: Option<Vec<String>>,
    identity_change: Option<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankOfAmericaTokenInformation {
    pub(crate) payment_instrument: Option<BankOfAmericaPaymentInstrument>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct BankOfAmericaErrorInformation {
    pub(crate) reason: Option<String>,
    pub(super) message: Option<String>,
    pub(super) details: Option<Vec<Details>>,
}

#[derive(Debug, Deserialize, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Details {
    pub field: String,
    pub reason: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IssuerInformation {
    country: Option<common_enums::CountryAlpha2>,
    discretionary_data: Option<String>,
    country_specific_discretionary_data: Option<String>,
    response_code: Option<String>,
    pin_request_indicator: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SenderInformation {
    payment_information: Option<PaymentInformationResponse>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentAccountInformation {
    card: Option<PaymentAccountCardInformation>,
    features: Option<PaymentAccountFeatureInformation>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentAccountCardInformation {
    #[serde(rename = "type")]
    card_type: Option<String>,
    hashed_number: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentAccountFeatureInformation {
    health_card: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsumerAuthenticationInformation {
    pub(super) eci_raw: Option<String>,
    pub(super) eci: Option<String>,
    pub(super) acs_transaction_id: Option<String>,
    pub(crate) cavv: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankOfAmericaErrorInformationResponse {
    pub(crate) id: String,
    pub(super) error_information: BankOfAmericaErrorInformation,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct ErrorInformation {
    pub message: String,
    pub reason: String,
    pub details: Option<Vec<Details>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderInformation {
    pub(crate) amount_details: Amount,
}

pub fn card_issuer_to_string(card_issuer: CardIssuer) -> String {
    let card_type = match card_issuer {
        CardIssuer::AmericanExpress => "003",
        CardIssuer::Master => "002",
        CardIssuer::Maestro => "042",
        CardIssuer::Visa => "001",
        CardIssuer::Discover => "004",
        CardIssuer::DinersClub => "005",
        CardIssuer::CarteBlanche => "006",
        CardIssuer::JCB => "007",
        CardIssuer::CartesBancaires => "036",
        CardIssuer::UnionPay => "062",
    };
    card_type.to_string()
}

pub fn get_boa_card_type(card_network: common_enums::CardNetwork) -> Option<&'static str> {
    match card_network {
        common_enums::CardNetwork::Visa => Some("001"),
        common_enums::CardNetwork::Mastercard => Some("002"),
        common_enums::CardNetwork::AmericanExpress => Some("003"),
        common_enums::CardNetwork::JCB => Some("007"),
        common_enums::CardNetwork::DinersClub => Some("005"),
        common_enums::CardNetwork::Discover => Some("004"),
        common_enums::CardNetwork::CartesBancaires => Some("006"),
        common_enums::CardNetwork::UnionPay => Some("062"),
        common_enums::CardNetwork::Maestro => Some("042"),
        common_enums::CardNetwork::Interac
        | common_enums::CardNetwork::RuPay
        | common_enums::CardNetwork::Star
        | common_enums::CardNetwork::Accel
        | common_enums::CardNetwork::Pulse
        | common_enums::CardNetwork::Nyce
        | common_enums::CardNetwork::Prop
        | common_enums::CardNetwork::PrivateLabel
        | common_enums::CardNetwork::Dinacard
        | common_enums::CardNetwork::MyDebit
        | common_enums::CardNetwork::AirPlus
        | common_enums::CardNetwork::Aurore
        | common_enums::CardNetwork::EftposAustralia
        | common_enums::CardNetwork::GeCapital
        | common_enums::CardNetwork::Uatp => None,
    }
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

pub fn map_boa_attempt_status(
    (status, auto_capture): (BankofamericaPaymentStatus, bool),
) -> common_enums::AttemptStatus {
    match status {
        BankofamericaPaymentStatus::Authorized => {
            if auto_capture {
                common_enums::AttemptStatus::Charged
            } else {
                common_enums::AttemptStatus::Authorized
            }
        }
        BankofamericaPaymentStatus::Succeeded | BankofamericaPaymentStatus::Transmitted => {
            common_enums::AttemptStatus::Charged
        }
        BankofamericaPaymentStatus::Voided
        | BankofamericaPaymentStatus::Reversed
        | BankofamericaPaymentStatus::Cancelled => common_enums::AttemptStatus::Voided,
        BankofamericaPaymentStatus::Failed
        | BankofamericaPaymentStatus::Declined
        | BankofamericaPaymentStatus::AuthorizedRiskDeclined
        | BankofamericaPaymentStatus::InvalidRequest
        | BankofamericaPaymentStatus::Rejected
        | BankofamericaPaymentStatus::ServerError => common_enums::AttemptStatus::Failure,
        BankofamericaPaymentStatus::PendingAuthentication => {
            common_enums::AttemptStatus::AuthenticationPending
        }
        BankofamericaPaymentStatus::PendingReview
        | BankofamericaPaymentStatus::StatusNotReceived
        | BankofamericaPaymentStatus::Challenge
        | BankofamericaPaymentStatus::Accepted
        | BankofamericaPaymentStatus::Pending
        | BankofamericaPaymentStatus::AuthorizedPendingReview
        | BankofamericaPaymentStatus::PartialAuthorized
        | BankofamericaPaymentStatus::Unknown => common_enums::AttemptStatus::Pending,
    }
}

pub fn map_boa_void_pc_status(
    status: BankofamericaPaymentStatus,
) -> common_enums::PostCaptureVoidStatus {
    match status {
        BankofamericaPaymentStatus::Voided
        | BankofamericaPaymentStatus::Reversed
        | BankofamericaPaymentStatus::Cancelled => common_enums::PostCaptureVoidStatus::Succeeded,
        BankofamericaPaymentStatus::Failed
        | BankofamericaPaymentStatus::Declined
        | BankofamericaPaymentStatus::AuthorizedRiskDeclined
        | BankofamericaPaymentStatus::Rejected
        | BankofamericaPaymentStatus::InvalidRequest
        | BankofamericaPaymentStatus::ServerError => common_enums::PostCaptureVoidStatus::Failed,
        BankofamericaPaymentStatus::Authorized
        | BankofamericaPaymentStatus::Succeeded
        | BankofamericaPaymentStatus::Transmitted
        | BankofamericaPaymentStatus::Pending
        | BankofamericaPaymentStatus::Challenge
        | BankofamericaPaymentStatus::AuthorizedPendingReview
        | BankofamericaPaymentStatus::PendingAuthentication
        | BankofamericaPaymentStatus::PendingReview
        | BankofamericaPaymentStatus::Accepted
        | BankofamericaPaymentStatus::StatusNotReceived
        | BankofamericaPaymentStatus::PartialAuthorized
        | BankofamericaPaymentStatus::Unknown => common_enums::PostCaptureVoidStatus::Pending,
    }
}

pub(super) fn map_error_response<F, T>(
    error_response: &BankOfAmericaErrorInformationResponse,
    item: ResponseRouterData<
        BankofamericaPaymentsResponse,
        RouterDataV2<F, PaymentFlowData, T, PaymentsResponseData>,
    >,
    _transaction_status: Option<common_enums::AttemptStatus>,
) -> RouterDataV2<F, PaymentFlowData, T, PaymentsResponseData>
where
    T: Clone,
{
    let detailed_error_info = error_response
        .error_information
        .details
        .as_ref()
        .map(|details| {
            details
                .iter()
                .map(|details| format!("{} : {}", details.field, details.reason))
                .collect::<Vec<_>>()
                .join(", ")
        });

    let reason = get_error_reason(
        error_response.error_information.message.clone(),
        detailed_error_info,
        None,
    );
    let response = Err(ErrorResponse {
        code: error_response
            .error_information
            .reason
            .clone()
            .unwrap_or(NO_ERROR_CODE.to_string()),
        message: error_response
            .error_information
            .reason
            .clone()
            .unwrap_or(NO_ERROR_MESSAGE.to_string()),
        reason,
        status_code: item.http_code,
        attempt_status: None,
        connector_transaction_id: Some(error_response.id.clone()),
        network_advice_code: None,
        network_decline_code: None,
        network_error_message: None,
        typed_connector_response: None,
        raw_connector_response: None,
        raw_connector_request: None,
        typed_connector_request: None,
    });

    RouterDataV2 {
        response,
        ..item.router_data
    }
}

pub fn convert_to_additional_payment_method_connector_response(
    processor_information: &ClientProcessorInformation,
    consumer_authentication_information: &ConsumerAuthenticationInformation,
) -> domain_types::router_data::AdditionalPaymentMethodConnectorResponse {
    let payment_checks = Some(serde_json::json!({
            "avs_response": processor_information.avs,
            "card_verification": processor_information.card_verification,
            "approval_code": processor_information.approval_code,
            "consumer_authentication_response": processor_information.consumer_authentication_response,
            "cavv": consumer_authentication_information.cavv,
            "eci": consumer_authentication_information.eci,
            "eci_raw": consumer_authentication_information.eci_raw
    }));

    let authentication_data = Some(serde_json::json!({
            "retrieval_reference_number": processor_information.retrieval_reference_number,
            "acs_transaction_id": consumer_authentication_information.acs_transaction_id,
            "system_trace_audit_number": processor_information.system_trace_audit_number
    }));

    domain_types::router_data::AdditionalPaymentMethodConnectorResponse::Card {
        authentication_data,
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

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<&payment_method_data::Card<T>> for PaymentInformation<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(ccard: &payment_method_data::Card<T>) -> Result<Self, Self::Error> {
        let card_type = match ccard.card_network.clone().and_then(get_boa_card_type) {
            Some(card_network) => Some(card_network.to_string()),
            None => domain_types::utils::get_card_issuer(ccard.card_number.peek())
                .ok()
                .map(card_issuer_to_string),
        };
        Ok(Self::Cards(Box::new(CardPaymentInformation {
            card: Card {
                number: ccard.card_number.clone(),
                expiration_month: ccard.card_exp_month.clone(),
                expiration_year: ccard.card_exp_year.clone(),
                security_code: Some(ccard.card_cvc.clone()),
                card_type,
                type_selection_indicator: Some("1".to_owned()),
            },
        })))
    }
}

// ---- Repeat payment ----
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankofamericaRepeatPaymentRequest {
    pub(crate) processing_information: ProcessingInformation,
    pub(crate) payment_information: RepeatPaymentInformation,
    pub(crate) order_information: OrderInformationWithBill,
    pub(crate) client_reference_information: ClientReferenceInformation,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) consumer_authentication_information: Option<BankOfAmericaConsumerAuthInformation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) merchant_defined_information: Option<Vec<MerchantDefinedInformation>>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum RepeatPaymentInformation {
    MandatePayment(Box<MandatePaymentInformation>),
    Cards(Box<CardWithNtiPaymentInformation>),
    NetworkToken(Box<NetworkTokenPaymentInformation>),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkTokenPaymentInformation {
    pub(crate) tokenized_card: NetworkTokenizedCard,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkTokenizedCard {
    pub(crate) number: cards::NetworkToken,
    pub(crate) expiration_month: Secret<String>,
    pub(crate) expiration_year: Secret<String>,
    pub(crate) cryptogram: Option<Secret<String>>,
    pub(crate) transaction_type: TransactionType,
}

impl RepeatPaymentInformation {
    fn as_mandate_payment(
        payment_instrument: BankOfAmericaPaymentInstrument,
        tokenized_card: Option<MandatePaymentTokenizedCard>,
        card: Option<MandateCard>,
    ) -> Self {
        Self::MandatePayment(Box::new(MandatePaymentInformation {
            payment_instrument,
            tokenized_card,
            card,
        }))
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        BankofamericaRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for BankofamericaRepeatPaymentRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: BankofamericaRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        if let Some(connector_mandate_id) = item.router_data.request.connector_mandate_id() {
            return Self::try_from((&item, connector_mandate_id));
        }
        match &item.router_data.request.payment_method_data {
            PaymentMethodData::MandatePayment => {
                let connector_mandate_id = item.router_data.request.connector_mandate_id().ok_or(
                    IntegrationError::MissingRequiredField {
                        field_name: "connector_mandate_id",
                        context: Default::default(),
                    },
                )?;
                Self::try_from((&item, connector_mandate_id))
            }
            PaymentMethodData::CardDetailsForNetworkTransactionId(card) => {
                Self::try_from((&item, card))
            }
            PaymentMethodData::NetworkToken(token_data) => Self::try_from((&item, token_data)),
            _ => Err(IntegrationError::NotImplemented(
                domain_types::utils::get_unimplemented_payment_method_error_message(
                    "BankOfAmerica",
                ),
                Default::default(),
            )
            .into()),
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &BankofamericaRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        String,
    )> for BankofamericaRepeatPaymentRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, connector_mandate_id): (
            &BankofamericaRouterData<
                RouterDataV2<
                    RepeatPayment,
                    PaymentFlowData,
                    RepeatPaymentData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            String,
        ),
    ) -> Result<Self, Self::Error> {
        let processing_information = ProcessingInformation::try_from((item, None, None))?;
        let payment_instrument = BankOfAmericaPaymentInstrument {
            id: connector_mandate_id.into(),
        };
        let mandate_card_information = match item.router_data.request.payment_method_type {
            Some(common_enums::PaymentMethodType::Card) => Some(MandateCard {
                type_selection_indicator: Some("1".to_owned()),
            }),
            _ => None,
        };
        let tokenized_card = match item.router_data.request.payment_method_type {
            Some(common_enums::PaymentMethodType::GooglePay)
            | Some(common_enums::PaymentMethodType::ApplePay)
            | Some(common_enums::PaymentMethodType::SamsungPay) => {
                Some(MandatePaymentTokenizedCard {
                    transaction_type: TransactionType::StoredCredentials,
                })
            }
            _ => None,
        };

        let bill_to = item
            .router_data
            .resource_common_data
            .get_optional_billing_email()
            .or(item.router_data.request.get_optional_email())
            .and_then(|email| {
                build_bill_to(
                    item.router_data.resource_common_data.get_optional_billing(),
                    email,
                )
                .ok()
            });
        let order_information = OrderInformationWithBill::try_from((item, bill_to))?;
        let payment_information = RepeatPaymentInformation::as_mandate_payment(
            payment_instrument,
            tokenized_card,
            mandate_card_information,
        );
        let client_reference_information = ClientReferenceInformation {
            code: Some(
                item.router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
        };
        let merchant_defined_information = item
            .router_data
            .request
            .metadata
            .clone()
            .expose_option()
            .map(|m| {
                convert_metadata_to_merchant_defined_info(
                    m,
                    item.router_data.request.merchant_order_id.clone(),
                )
            });

        Ok(Self {
            processing_information,
            payment_information,
            order_information,
            client_reference_information,
            consumer_authentication_information: None,
            merchant_defined_information,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &BankofamericaRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        &CardDetailsForNetworkTransactionId<T>,
    )> for BankofamericaRepeatPaymentRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, ccard): (
            &BankofamericaRouterData<
                RouterDataV2<
                    RepeatPayment,
                    PaymentFlowData,
                    RepeatPaymentData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            &CardDetailsForNetworkTransactionId<T>,
        ),
    ) -> Result<Self, Self::Error> {
        let email = item
            .router_data
            .resource_common_data
            .get_billing_email()
            .or(item.router_data.request.get_email())?;
        let bill_to = build_bill_to(
            item.router_data.resource_common_data.get_optional_billing(),
            email,
        )?;
        let order_information = OrderInformationWithBill::try_from((item, Some(bill_to)))?;

        let card_issuer = ccard.get_card_issuer();
        let card_type = match card_issuer {
            Ok(issuer) => Some(card_issuer_to_string(issuer)),
            Err(_) => None,
        };

        let payment_information =
            RepeatPaymentInformation::Cards(Box::new(CardWithNtiPaymentInformation {
                card: CardWithNti {
                    number: ccard.card_number.try_card_number("BankOfAmerica")?,
                    expiration_month: ccard.card_exp_month.clone(),
                    expiration_year: ccard.card_exp_year.clone(),
                    security_code: None,
                    card_type: card_type.clone(),
                    type_selection_indicator: Some("1".to_owned()),
                },
            }));

        let processing_information =
            ProcessingInformation::try_from((item, None, card_type.clone()))?;
        let client_reference_information = ClientReferenceInformation {
            code: Some(
                item.router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
        };
        let merchant_defined_information = item
            .router_data
            .request
            .metadata
            .clone()
            .expose_option()
            .map(|m| {
                convert_metadata_to_merchant_defined_info(
                    m,
                    item.router_data.request.merchant_order_id.clone(),
                )
            });

        let consumer_authentication_information = item
            .router_data
            .request
            .authentication_data
            .as_ref()
            .map(|authn_data| {
                build_boa_consumer_auth_information(
                    authn_data,
                    ccard.card_network.as_ref(),
                    card_type.as_deref(),
                )
            })
            .transpose()?;

        Ok(Self {
            processing_information,
            payment_information,
            order_information,
            client_reference_information,
            consumer_authentication_information,
            merchant_defined_information,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &BankofamericaRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        &NetworkTokenData,
    )> for BankofamericaRepeatPaymentRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, token_data): (
            &BankofamericaRouterData<
                RouterDataV2<
                    RepeatPayment,
                    PaymentFlowData,
                    RepeatPaymentData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            &NetworkTokenData,
        ),
    ) -> Result<Self, Self::Error> {
        let transaction_type = if item.router_data.request.off_session == Some(true) {
            TransactionType::StoredCredentials
        } else {
            TransactionType::InApp
        };

        let email = item.router_data.request.get_email()?;
        let bill_to = build_bill_to(
            item.router_data.resource_common_data.get_optional_billing(),
            email,
        )?;
        let order_information = OrderInformationWithBill::try_from((item, Some(bill_to)))?;

        let card_issuer = token_data.get_card_issuer();
        let card_type = match card_issuer {
            Ok(issuer) => Some(card_issuer_to_string(issuer)),
            Err(_) => None,
        };

        let payment_information =
            RepeatPaymentInformation::NetworkToken(Box::new(NetworkTokenPaymentInformation {
                tokenized_card: NetworkTokenizedCard {
                    number: token_data.get_network_token(),
                    expiration_month: token_data.get_network_token_expiry_month(),
                    expiration_year: token_data.get_network_token_expiry_year(),
                    cryptogram: token_data.get_cryptogram().clone(),
                    transaction_type,
                },
            }));

        let processing_information =
            ProcessingInformation::try_from((item, None, card_type.clone()))?;
        let client_reference_information = ClientReferenceInformation {
            code: Some(
                item.router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
        };
        let merchant_defined_information = item
            .router_data
            .request
            .metadata
            .clone()
            .expose_option()
            .map(|m| {
                convert_metadata_to_merchant_defined_info(
                    m,
                    item.router_data.request.merchant_order_id.clone(),
                )
            });

        let consumer_authentication_information = item
            .router_data
            .request
            .authentication_data
            .as_ref()
            .map(|authn_data| {
                build_boa_consumer_auth_information(
                    authn_data,
                    token_data.card_network.as_ref(),
                    card_type.as_deref(),
                )
            })
            .transpose()?;

        Ok(Self {
            processing_information,
            payment_information,
            order_information,
            client_reference_information,
            consumer_authentication_information,
            merchant_defined_information,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &BankofamericaRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        Option<BillTo>,
    )> for OrderInformationWithBill
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, bill_to): (
            &BankofamericaRouterData<
                RouterDataV2<
                    RepeatPayment,
                    PaymentFlowData,
                    RepeatPaymentData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            Option<BillTo>,
        ),
    ) -> Result<Self, Self::Error> {
        let amount = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;
        Ok(Self {
            amount_details: Amount {
                total_amount: amount,
                currency: item.router_data.request.currency,
                tax_amount: None,
                discount_amount: None,
                duty_amount: None,
                freight_amount: None,
            },
            bill_to,
            ship_to: None,
            line_items: None,
            invoice_details: None,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &BankofamericaRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        Option<PaymentSolution>,
        Option<String>,
    )> for ProcessingInformation
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, solution, network): (
            &BankofamericaRouterData<
                RouterDataV2<
                    RepeatPayment,
                    PaymentFlowData,
                    RepeatPaymentData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            Option<PaymentSolution>,
            Option<String>,
        ),
    ) -> Result<Self, Self::Error> {
        let mut commerce_indicator = solution
            .as_ref()
            .map(|pm_solution| match pm_solution {
                PaymentSolution::ApplePay | PaymentSolution::SamsungPay => network
                    .as_ref()
                    .map(|card_network| match card_network.to_lowercase().as_str() {
                        "mastercard" => "spa",
                        _ => "internet",
                    })
                    .unwrap_or("internet"),
                PaymentSolution::GooglePay => "internet",
            })
            .unwrap_or("internet")
            .to_string();

        let connector_merchant_config =
            BankOfAmericaAuthType::try_from(&item.router_data.connector_config)?;

        let (action_list, action_token_types, authorization_options) =
            match item.router_data.request.mandate_reference.clone() {
                MandateReferenceId::ConnectorMandateId(_) => {
                    let original_authorized_amount = item
                        .router_data
                        .request
                        .recurring_mandate_payment_data
                        .as_ref()
                        .and_then(|recurring_mandate_payment_data| {
                            recurring_mandate_payment_data
                                .original_payment_authorized_money
                                .clone()
                        })
                        .map(|original_amount| {
                            (original_amount.amount(), original_amount.currency())
                        });

                    let original_authorized_amount = match original_authorized_amount {
                        Some((original_amount, original_currency)) => {
                            Some(domain_types::utils::get_amount_as_string(
                                &common_enums::CurrencyUnit::Base,
                                original_amount,
                                original_currency,
                            )?)
                        }
                        None => None,
                    };
                    (
                        None,
                        None,
                        Some(BankOfAmericaAuthorizationOptions {
                            initiator: Some(BankOfAmericaPaymentInitiator {
                                initiator_type: Some(BankOfAmericaPaymentInitiatorTypes::Merchant),
                                credential_stored_on_file: None,
                                stored_credential_used: Some(true),
                            }),
                            merchant_initiated_transaction: Some(MerchantInitiatedTransaction {
                                reason: None,
                                previous_transaction_id: None,
                                original_authorized_amount,
                            }),
                            ignore_avs_result: connector_merchant_config.disable_avs,
                            ignore_cv_result: connector_merchant_config.disable_cvn,
                        }),
                    )
                }
                MandateReferenceId::NetworkMandateId(network_transaction_id) => {
                    let (original_amount, original_currency) = match network
                        .clone()
                        .map(|network| network.to_lowercase())
                        .as_deref()
                    {
                        Some("004") => {
                            let original_amount = Some(
                                item.router_data
                                    .resource_common_data
                                    .get_recurring_mandate_payment_data()?
                                    .get_original_payment_amount()?,
                            );
                            let original_currency = Some(
                                item.router_data
                                    .resource_common_data
                                    .get_recurring_mandate_payment_data()?
                                    .get_original_payment_currency()?,
                            );
                            (original_amount, original_currency)
                        }
                        _ => {
                            let original_amount = item
                                .router_data
                                .resource_common_data
                                .recurring_mandate_payment_data
                                .as_ref()
                                .and_then(|recurring_mandate_payment_data| {
                                    recurring_mandate_payment_data
                                        .original_payment_authorized_money
                                        .as_ref()
                                        .map(|money| money.amount())
                                });

                            let original_currency = item
                                .router_data
                                .resource_common_data
                                .recurring_mandate_payment_data
                                .as_ref()
                                .and_then(|recurring_mandate_payment_data| {
                                    recurring_mandate_payment_data
                                        .original_payment_authorized_money
                                        .as_ref()
                                        .map(|money| money.currency())
                                });

                            (original_amount, original_currency)
                        }
                    };
                    let original_authorized_amount = match original_amount.zip(original_currency) {
                        Some((original_amount, original_currency)) => {
                            Some(domain_types::utils::to_currency_base_unit(
                                original_amount,
                                original_currency,
                            )?)
                        }
                        None => None,
                    };
                    commerce_indicator = "recurring".to_string();
                    (
                        None,
                        None,
                        Some(BankOfAmericaAuthorizationOptions {
                            initiator: Some(BankOfAmericaPaymentInitiator {
                                initiator_type: Some(BankOfAmericaPaymentInitiatorTypes::Merchant),
                                credential_stored_on_file: None,
                                stored_credential_used: Some(true),
                            }),
                            merchant_initiated_transaction: Some(MerchantInitiatedTransaction {
                                reason: Some("7".to_string()),
                                previous_transaction_id: Some(Secret::new(
                                    network_transaction_id.network_transaction_id,
                                )),
                                original_authorized_amount,
                            }),
                            ignore_avs_result: connector_merchant_config.disable_avs,
                            ignore_cv_result: connector_merchant_config.disable_cvn,
                        }),
                    )
                }
                MandateReferenceId::NetworkTokenWithNTI(mandate_data) => {
                    let (original_amount, original_currency) = match network
                        .clone()
                        .map(|network| network.to_lowercase())
                        .as_deref()
                    {
                        Some("004") => {
                            let original_amount = Some(
                                item.router_data
                                    .resource_common_data
                                    .get_recurring_mandate_payment_data()?
                                    .get_original_payment_amount()?,
                            );
                            let original_currency = Some(
                                item.router_data
                                    .resource_common_data
                                    .get_recurring_mandate_payment_data()?
                                    .get_original_payment_currency()?,
                            );
                            (original_amount, original_currency)
                        }
                        _ => {
                            let original_amount = item
                                .router_data
                                .resource_common_data
                                .recurring_mandate_payment_data
                                .as_ref()
                                .and_then(|recurring_mandate_payment_data| {
                                    recurring_mandate_payment_data
                                        .original_payment_authorized_money
                                        .as_ref()
                                        .map(|money| money.amount())
                                });

                            let original_currency = item
                                .router_data
                                .resource_common_data
                                .recurring_mandate_payment_data
                                .as_ref()
                                .and_then(|recurring_mandate_payment_data| {
                                    recurring_mandate_payment_data
                                        .original_payment_authorized_money
                                        .as_ref()
                                        .map(|money| money.currency())
                                });

                            (original_amount, original_currency)
                        }
                    };
                    let original_authorized_amount = match original_amount.zip(original_currency) {
                        Some((original_amount, original_currency)) => {
                            Some(domain_types::utils::to_currency_base_unit(
                                original_amount,
                                original_currency,
                            )?)
                        }
                        None => None,
                    };
                    commerce_indicator = "recurring".to_string();
                    (
                        None,
                        None,
                        Some(BankOfAmericaAuthorizationOptions {
                            initiator: Some(BankOfAmericaPaymentInitiator {
                                initiator_type: Some(BankOfAmericaPaymentInitiatorTypes::Merchant),
                                credential_stored_on_file: None,
                                stored_credential_used: Some(true),
                            }),
                            merchant_initiated_transaction: Some(MerchantInitiatedTransaction {
                                reason: Some("7".to_string()),
                                previous_transaction_id: Some(Secret::new(
                                    mandate_data.network_transaction_id,
                                )),
                                original_authorized_amount,
                            }),
                            ignore_avs_result: connector_merchant_config.disable_avs,
                            ignore_cv_result: connector_merchant_config.disable_cvn,
                        }),
                    )
                }
            };

        let commerce_indicator_for_external_authentication = item
            .router_data
            .request
            .authentication_data
            .as_ref()
            .and_then(|authn_data| {
                authn_data.eci.clone().map(|eci| {
                    get_commerce_indicator_for_authentication_result(
                        network,
                        eci,
                        authn_data.trans_status.as_ref(),
                    )
                })
            });

        Ok(Self {
            capture: Some(matches!(
                item.router_data.request.capture_method,
                Some(common_enums::CaptureMethod::Automatic) | None
            )),
            payment_solution: solution.map(String::from),
            action_list,
            action_token_types,
            authorization_options,
            capture_options: None,
            commerce_indicator: Some(
                commerce_indicator_for_external_authentication.unwrap_or(commerce_indicator),
            ),
            bank_transfer_options: None,
            purchase_level: None,
        })
    }
}

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<BankofamericaPaymentsResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<BankofamericaPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;
        match response {
            BankofamericaPaymentsResponse::ClientReferenceInformation(info_response) => {
                let status = map_boa_attempt_status((
                    info_response
                        .status
                        .clone()
                        .unwrap_or(BankofamericaPaymentStatus::StatusNotReceived),
                    router_data.request.is_auto_capture(),
                ));
                let response =
                    get_payment_response((&info_response, status, http_code)).map_err(|err| *err);
                Ok(Self {
                    response,
                    resource_common_data: PaymentFlowData {
                        status,
                        ..router_data.resource_common_data
                    },
                    ..router_data
                })
            }
            BankofamericaPaymentsResponse::ErrorInformation(ref error_response) => {
                Ok(map_error_response(
                    &error_response.clone(),
                    ResponseRouterData {
                        response: BankofamericaPaymentsResponse::ErrorInformation(
                            error_response.clone(),
                        ),
                        router_data,
                        http_code,
                    },
                    Some(common_enums::AttemptStatus::Failure),
                ))
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum BankOfAmericaWebhookEventType {
    #[serde(rename = "payments.authorization.status.accepted")]
    AuthorizationAccepted,
    #[serde(rename = "payments.authorization.status.rejected")]
    AuthorizationRejected,
    #[serde(rename = "payments.authorization.status.reviewed")]
    AuthorizationReviewed,
    #[serde(rename = "payments.authorization.status.partiallyApproved")]
    AuthorizationPartiallyApproved,
    #[serde(rename = "payments.capture.status.accepted")]
    CaptureAccepted,
    #[serde(rename = "payments.capture.status.updated")]
    CaptureUpdated,
    #[serde(rename = "payments.void.status.accepted")]
    VoidAccepted,
    #[serde(rename = "payments.void.status.rejected")]
    VoidRejected,
    #[serde(rename = "payments.reversal.status.accepted")]
    ReversalAccepted,
    #[serde(rename = "payments.reversal.status.rejected")]
    ReversalRejected,
    #[serde(rename = "payments.refund.status.accepted")]
    RefundAccepted,
    #[serde(rename = "payments.refund.status.updated")]
    RefundUpdated,
    #[serde(other)]
    Unknown,
}

impl BankOfAmericaWebhookEventType {
    pub fn is_payment_event(self) -> bool {
        match self {
            Self::AuthorizationAccepted
            | Self::AuthorizationRejected
            | Self::AuthorizationReviewed
            | Self::AuthorizationPartiallyApproved
            | Self::CaptureAccepted
            | Self::CaptureUpdated
            | Self::VoidAccepted
            | Self::VoidRejected
            | Self::ReversalAccepted
            | Self::ReversalRejected => true,
            Self::RefundAccepted | Self::RefundUpdated | Self::Unknown => false,
        }
    }

    pub fn payment_status(
        self,
        event_context: Option<&domain_types::connector_types::EventContext>,
    ) -> Result<
        Option<common_enums::AttemptStatus>,
        error_stack::Report<domain_types::errors::WebhookError>,
    > {
        let is_sale = || match event_context.map(|context| context.capture_method) {
            Some(Some(common_enums::CaptureMethod::Automatic) | None) => Ok(true),
            Some(Some(
                common_enums::CaptureMethod::Manual
                | common_enums::CaptureMethod::ManualMultiple
                | common_enums::CaptureMethod::Scheduled
                | common_enums::CaptureMethod::SequentialAutomatic,
            )) => Ok(false),
            None => Err(error_stack::report!(
                domain_types::errors::WebhookError::WebhookMissingRequiredContext {
                    field: "capture_method",
                    origin: "payment authorize",
                }
            )),
        };
        Ok(match self {
            Self::AuthorizationAccepted => Some(if is_sale()? {
                common_enums::AttemptStatus::Charged
            } else {
                common_enums::AttemptStatus::Authorized
            }),
            Self::AuthorizationRejected => Some(common_enums::AttemptStatus::Failure),
            Self::AuthorizationReviewed
            | Self::AuthorizationPartiallyApproved
            | Self::CaptureAccepted => Some(common_enums::AttemptStatus::Pending),
            Self::CaptureUpdated => Some(common_enums::AttemptStatus::Charged),
            Self::VoidAccepted | Self::ReversalAccepted => {
                Some(common_enums::AttemptStatus::Voided)
            }
            Self::VoidRejected | Self::ReversalRejected => {
                Some(common_enums::AttemptStatus::VoidFailed)
            }
            Self::RefundAccepted | Self::RefundUpdated | Self::Unknown => None,
        })
    }

    pub fn refund_status(self) -> Option<common_enums::RefundStatus> {
        match self {
            Self::RefundAccepted => Some(common_enums::RefundStatus::Pending),
            Self::RefundUpdated => Some(common_enums::RefundStatus::Success),
            Self::AuthorizationAccepted
            | Self::AuthorizationRejected
            | Self::AuthorizationReviewed
            | Self::AuthorizationPartiallyApproved
            | Self::CaptureAccepted
            | Self::CaptureUpdated
            | Self::VoidAccepted
            | Self::VoidRejected
            | Self::ReversalAccepted
            | Self::ReversalRejected
            | Self::Unknown => None,
        }
    }
}

impl TryFrom<BankOfAmericaWebhookEventType> for domain_types::connector_types::EventType {
    type Error = error_stack::Report<domain_types::errors::WebhookError>;

    fn try_from(event_type: BankOfAmericaWebhookEventType) -> Result<Self, Self::Error> {
        match event_type {
            BankOfAmericaWebhookEventType::AuthorizationAccepted => {
                Ok(Self::PaymentIntentAuthorizationSuccess)
            }
            BankOfAmericaWebhookEventType::AuthorizationRejected => Ok(Self::PaymentIntentFailure),
            BankOfAmericaWebhookEventType::AuthorizationReviewed
            | BankOfAmericaWebhookEventType::AuthorizationPartiallyApproved
            | BankOfAmericaWebhookEventType::CaptureAccepted => Ok(Self::PaymentIntentProcessing),
            BankOfAmericaWebhookEventType::CaptureUpdated => Ok(Self::PaymentIntentCaptureSuccess),
            BankOfAmericaWebhookEventType::VoidAccepted
            | BankOfAmericaWebhookEventType::ReversalAccepted => Ok(Self::PaymentIntentCancelled),
            BankOfAmericaWebhookEventType::VoidRejected
            | BankOfAmericaWebhookEventType::ReversalRejected => {
                Ok(Self::PaymentIntentCancelFailure)
            }
            BankOfAmericaWebhookEventType::RefundAccepted => Ok(Self::RefundProcessing),
            BankOfAmericaWebhookEventType::RefundUpdated => Ok(Self::RefundSuccess),
            BankOfAmericaWebhookEventType::Unknown => Err(error_stack::report!(
                domain_types::errors::WebhookError::WebhookEventTypeNotFound
            ))
            .attach_printable("Bank of America webhook: unsupported eventType"),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BankOfAmericaWebhookBody {
    pub event_type: BankOfAmericaWebhookEventType,
    pub payload: Option<BankOfAmericaWebhookPayload>,
    pub webhook_id: Option<String>,
    pub organization_id: Option<Secret<String>>,
    pub transaction_trace_id: Option<String>,
    pub event_date: Option<String>,
    pub retry_number: Option<i32>,
    pub request_type: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BankOfAmericaWebhookPayload {
    pub data: Option<BankOfAmericaWebhookPayloadData>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BankOfAmericaWebhookPayloadData {
    pub id: Option<String>,
    pub client_reference_information: Option<ClientReferenceInformation>,
}

impl BankOfAmericaWebhookBody {
    pub fn object_reference_id(
        &self,
    ) -> Result<String, error_stack::Report<domain_types::errors::WebhookError>> {
        self.payload
            .as_ref()
            .and_then(|payload| payload.data.as_ref())
            .and_then(|data| data.id.as_ref())
            .map(|id| id.trim().to_owned())
            .filter(|id| !id.is_empty())
            .ok_or_else(|| {
                error_stack::report!(domain_types::errors::WebhookError::WebhookReferenceIdNotFound)
            })
            .attach_printable("Bank of America webhook: payload.data.id is absent or empty")
    }

    pub fn merchant_reference_id(&self) -> Option<String> {
        self.payload
            .as_ref()
            .and_then(|payload| payload.data.as_ref())
            .and_then(|data| data.client_reference_information.as_ref())
            .and_then(|reference| reference.code.as_deref())
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
    }
}

#[derive(Debug)]
pub struct BankOfAmericaWebhookSignature {
    pub timestamp: String,
    pub key_id: Option<String>,
    pub signature: String,
}

pub fn parse_bankofamerica_webhook_signature(
    header: &str,
) -> Result<BankOfAmericaWebhookSignature, error_stack::Report<domain_types::errors::WebhookError>>
{
    let mut timestamp = None;
    let mut key_id = None;
    let mut signature = None;

    for parameter in header.split(';') {
        if let Some((name, value)) = parameter.trim().split_once('=') {
            let value = value.trim();
            if value.is_empty() {
                continue;
            }
            match name.trim() {
                "t" => timestamp = Some(value.to_string()),
                "keyId" => key_id = Some(value.to_string()),
                "sig" => signature = Some(value.to_string()),
                _ => {}
            }
        }
    }

    match (timestamp, signature) {
        (Some(timestamp), Some(signature)) => Ok(BankOfAmericaWebhookSignature {
            timestamp,
            key_id,
            signature,
        }),
        (None, _) | (_, None) => Err(error_stack::report!(
            domain_types::errors::WebhookError::WebhookSignatureNotFound
        ))
        .attach_printable("Bank of America webhook: v-c-signature header has no `t` or no `sig`"),
    }
}
