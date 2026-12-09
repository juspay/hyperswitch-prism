use std::{fmt::Debug, ops::RangeInclusive};

use common_enums::{AttemptStatus, CaptureMethod, Currency, MitCategory, PaymentChannel};
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    date_time::{self, DateFormat},
    types::Money,
};
use domain_types::{
    connector_flow::Authorize,
    connector_types::{PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData, ResponseId},
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::{
        ApplePayPaymentData, GpayTokenizationData, PaymentMethodData, PaymentMethodDataTypes,
        WalletData,
    },
    router_data::{
        AdditionalPaymentMethodConnectorResponse, ConnectorResponseData, ConnectorSpecificConfig,
        ErrorResponse, FlowStatus, RapidconnectPaymentChannel,
    },
    router_data_v2::RouterDataV2,
    router_request_types::AuthoriseIntegrityObject,
    utils::CardIssuer,
};
use error_stack::{Report, ResultExt};
use hyperswitch_masking::{PeekInterface, Secret};
use quick_xml::se::{Serializer as XmlSerializer, TextFormat};
use rand::Rng;
use serde::{Deserialize, Serialize};
use strum::IntoEnumIterator;

use super::{
    requests::{
        self, AmexAuthIndicator, AmexGroup, BrandGroup, CardCaptureCapability, CardGroup,
        CardOnFileSchedule, CardType, CitMitFramework, CommonGroup, CreditRequest,
        CustomerInfoGroup, CvvIndicator, DatawireClientId, DatawirePayload, DatawireRequest,
        DatawireTransaction, DigitalWalletIndicator, DigitalWalletProgram, DiscoverAuthIndicator,
        DiscoverAuthenticationType, DiscoverGroup, EcommerceGroup, EcommerceIndicator,
        GmfCreditRequest, MastercardAuthIndicator, MastercardFinalAuth, MastercardGroup,
        MerchantOverrideGroup, PaymentType, PosConditionCode, PosEntryMode, SecureTransactionGroup,
        StoredCredential, TerminalCategory, TerminalEntryCapability, TerminalLocation, TokenGroup,
        TransactionInitiation, TransactionType, UcafCollection, VisaAci, VisaAuthIndicator,
        VisaGroup, WireValue,
    },
    responses::{
        CreditResponse, CvvResult, DatawireResponse, DatawireReturnCode, DatawireStatusCode,
        GmfMessage, ResponseCode, ResponseGroup, VisaFundingSource,
    },
    RapidconnectAmountConvertor, RapidconnectRouterData,
};
use crate::{types::ResponseRouterData, utils};

const CONNECTOR_NAME: &str = "rapidconnect";

pub type RapidconnectAuthorizeResponse = DatawireResponse;

/// Logged for a non-2xx answer; the body itself is not read.
#[derive(Debug, Serialize)]
pub struct RapidconnectHttpError {
    pub http_status: u16,
}

// =============================================================================
// CONNECTOR CONFIG
// =============================================================================

/// Rapid Connect identifiers; Datawire carries them in the request body, not a header.
#[derive(Debug, Clone)]
pub struct RapidconnectAuthType {
    pub group_id: Secret<String>,
    pub terminal_id: Secret<String>,
    pub tpp_id: Secret<String>,
    pub payment_channel: RapidconnectPaymentChannel,
    pub merchant_record: MerchantRecordOverrides,
}

/// Optional per-transaction overrides of Fiserv's merchant record (D10).
#[derive(Debug, Clone)]
pub struct MerchantRecordOverrides {
    pub customer_service_phone_number: Option<Secret<String>>,
    pub category_code: Option<String>,
    pub name: Option<String>,
    pub street_address: Option<Secret<String>>,
    pub city: Option<String>,
    pub state: Option<String>,
    pub postal_code: Option<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for RapidconnectAuthType {
    type Error = Report<IntegrationError>;

    fn try_from(config: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match config {
            ConnectorSpecificConfig::Rapidconnect {
                group_id,
                terminal_id,
                tpp_id,
                payment_channel,
                customer_service_phone_number,
                merchant_category_code,
                merchant_name,
                merchant_street_address,
                merchant_city,
                merchant_state,
                merchant_postal_code,
                ..
            } => Ok(Self {
                group_id: group_id.clone(),
                terminal_id: terminal_id.clone(),
                tpp_id: tpp_id.clone(),
                payment_channel: payment_channel.clone(),
                merchant_record: MerchantRecordOverrides {
                    customer_service_phone_number: customer_service_phone_number.clone(),
                    category_code: merchant_category_code.clone(),
                    name: merchant_name.clone(),
                    street_address: merchant_street_address.clone(),
                    city: merchant_city.clone(),
                    state: merchant_state.clone(),
                    postal_code: merchant_postal_code.clone(),
                },
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: IntegrationErrorContext::default(),
                }
            )),
        }
    }
}

/// The ecommerce terminal a payment runs on.
struct EcommerceTerminal<'a> {
    merchant_id: &'a Secret<String>,
    datawire_id: &'a Secret<String>,
    website_url: &'a str,
}

/// Payment channel asked for by the terminal config and by the payment itself.
struct ChannelRequest<'a> {
    auth: &'a RapidconnectAuthType,
    payment_channel: Option<&'a PaymentChannel>,
}

// D14: MOTO is not implemented, whether set on the terminal or on the payment.
impl<'a> TryFrom<ChannelRequest<'a>> for EcommerceTerminal<'a> {
    type Error = Report<IntegrationError>;

    fn try_from(request: ChannelRequest<'a>) -> Result<Self, Self::Error> {
        let moto_requested = utils::is_moto_payment_channel(request.payment_channel);
        match (&request.auth.payment_channel, moto_requested) {
            (
                RapidconnectPaymentChannel::Ecommerce {
                    merchant_id,
                    datawire_id,
                    merchant_website_url,
                },
                false,
            ) => Ok(Self {
                merchant_id,
                datawire_id,
                website_url: merchant_website_url,
            }),
            (RapidconnectPaymentChannel::Ecommerce { .. }, true)
            | (RapidconnectPaymentChannel::Moto, _) => {
                Err(error_stack::report!(IntegrationError::NotImplemented(
                    "Mail order / telephone order payments".to_string(),
                    IntegrationErrorContext {
                        additional_context: Some(
                            "rapidconnect supports only the ecommerce channel".to_string(),
                        ),
                        ..Default::default()
                    },
                )))
            }
        }
    }
}

// =============================================================================
// FIELD FORMATS: values are sent as-is or rejected, never truncated
// =============================================================================

pub(super) struct FieldFormat {
    field_name: &'static str,
    length: RangeInclusive<usize>,
    allowed: fn(&char) -> bool,
    rule: &'static str,
}

impl FieldFormat {
    pub(super) fn check(&self, value: &str) -> Result<(), Report<IntegrationError>> {
        let valid = self.length.contains(&value.chars().count())
            && value.chars().all(|c| (self.allowed)(&c));
        valid.then_some(()).ok_or_else(|| {
            error_stack::report!(IntegrationError::InvalidDataFormat {
                field_name: self.field_name,
                context: IntegrationErrorContext {
                    additional_context: Some(format!("{} must be {}", self.field_name, self.rule)),
                    ..Default::default()
                },
            })
        })
    }

    fn checked(&self, value: String) -> Result<String, Report<IntegrationError>> {
        self.check(&value).map(|()| value)
    }

    fn checked_secret(
        &self,
        value: Secret<String>,
    ) -> Result<Secret<String>, Report<IntegrationError>> {
        self.check(value.peek()).map(|()| value)
    }
}

fn any_character(_: &char) -> bool {
    true
}

fn alphanumeric_or_space(c: &char) -> bool {
    c.is_ascii_alphanumeric() || *c == ' '
}

const REFERENCE_ID: FieldFormat = FieldFormat {
    field_name: "connector_request_reference_id",
    length: 1..=12,
    allowed: char::is_ascii_digit,
    rule: "1-12 digits (sent as RefNum and OrderNum)",
};
const AMOUNT: FieldFormat = FieldFormat {
    field_name: "amount",
    length: 1..=12,
    allowed: char::is_ascii_digit,
    rule: "a non-negative amount of at most 12 digits in minor units",
};
const TERMINAL_ID: FieldFormat = FieldFormat {
    field_name: "terminal_id",
    length: 1..=8,
    allowed: char::is_ascii_alphanumeric,
    rule: "1-8 letters or digits",
};
const CARD_CVC: FieldFormat = FieldFormat {
    field_name: "payment_method_data.card.card_cvc",
    length: 3..=4,
    allowed: char::is_ascii_alphanumeric,
    rule: "3-4 letters or digits",
};
pub(super) const BILLING_LINE1: FieldFormat = FieldFormat {
    field_name: "payment_method_data.billing.address.line1",
    length: 1..=30,
    allowed: any_character,
    rule: "1-30 characters",
};
pub(super) const BILLING_ZIP: FieldFormat = FieldFormat {
    field_name: "payment_method_data.billing.address.zip",
    length: 1..=9,
    allowed: alphanumeric_or_space,
    rule: "1-9 letters, digits or spaces",
};
const WEBSITE_URL: FieldFormat = FieldFormat {
    field_name: "merchant_website_url",
    length: 1..=32,
    allowed: any_character,
    rule: "1-32 characters",
};
pub(super) const WEBSITE_URL_VISA_DISCOVER: FieldFormat = FieldFormat {
    field_name: "merchant_website_url",
    length: 1..=13,
    allowed: any_character,
    rule: "1-13 characters for Visa and Discover cards",
};
const CUSTOMER_SERVICE_PHONE: FieldFormat = FieldFormat {
    field_name: "customer_service_phone_number",
    length: 1..=10,
    allowed: char::is_ascii_digit,
    rule: "1-10 digits",
};
const MERCHANT_CATEGORY_CODE: FieldFormat = FieldFormat {
    field_name: "merchant_category_code",
    length: 4..=4,
    allowed: char::is_ascii_digit,
    rule: "exactly 4 digits",
};
const MERCHANT_NAME: FieldFormat = FieldFormat {
    field_name: "merchant_name",
    length: 1..=38,
    allowed: any_character,
    rule: "1-38 characters",
};
const MERCHANT_STREET_ADDRESS: FieldFormat = FieldFormat {
    field_name: "merchant_street_address",
    length: 1..=30,
    allowed: any_character,
    rule: "1-30 characters",
};
const MERCHANT_CITY: FieldFormat = FieldFormat {
    field_name: "merchant_city",
    length: 1..=20,
    allowed: any_character,
    rule: "1-20 characters",
};
const MERCHANT_STATE: FieldFormat = FieldFormat {
    field_name: "merchant_state",
    length: 2..=2,
    allowed: char::is_ascii_alphanumeric,
    rule: "exactly 2 letters or digits",
};
const MERCHANT_POSTAL_CODE: FieldFormat = FieldFormat {
    field_name: "merchant_postal_code",
    length: 1..=9,
    allowed: alphanumeric_or_space,
    rule: "1-9 letters, digits or spaces",
};

// =============================================================================
// TRANSACTION IDENTIFIERS (D11, D19, D20, ClientRef)
// =============================================================================

/// D19: RefNum and OrderNum are the payment's reference id, unchanged.
pub(super) struct ReferenceNumber(pub(super) String);

impl TryFrom<&str> for ReferenceNumber {
    type Error = Report<IntegrationError>;

    fn try_from(reference_id: &str) -> Result<Self, Self::Error> {
        REFERENCE_ID.checked(reference_id.to_owned()).map(Self)
    }
}

/// D20: a random 6-digit STAN on every flow.
pub(super) struct Stan(pub(super) String);

impl Stan {
    const RANGE: RangeInclusive<u32> = 1..=999_999;

    pub(super) fn random() -> Self {
        Self(format!("{:06}", rand::thread_rng().gen_range(Self::RANGE)))
    }
}

/// D11: one UTC timestamp for both fields; follow-ups replay the echoed values.
struct TransactionTimestamps {
    local: String,
    transmission: String,
}

impl TransactionTimestamps {
    fn now() -> Result<Self, Report<IntegrationError>> {
        let timestamp = date_time::format_date(date_time::now(), DateFormat::YYYYMMDDHHmmss)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Failed to format the current UTC time as YYYYMMDDhhmmss".to_string(),
                    ),
                    ..Default::default()
                },
            })?;
        Ok(Self {
            local: timestamp.clone(),
            transmission: timestamp,
        })
    }
}

// =============================================================================
// PAYMENT SOURCE: card, decrypted Apple Pay, decrypted Google Pay (D4, D5, D7, D8)
// =============================================================================

#[derive(Debug, Clone, Copy)]
enum WalletNetwork {
    Visa,
    Mastercard,
    Amex,
    Discover,
    Jcb,
}

impl TryFrom<&str> for WalletNetwork {
    type Error = Report<IntegrationError>;

    fn try_from(network: &str) -> Result<Self, Self::Error> {
        match network.to_lowercase().as_str() {
            "visa" => Ok(Self::Visa),
            "mastercard" => Ok(Self::Mastercard),
            "amex" => Ok(Self::Amex),
            "discover" => Ok(Self::Discover),
            "jcb" => Ok(Self::Jcb),
            _ => Err(not_supported(format!("Wallet card network {network}"))),
        }
    }
}

impl From<WalletNetwork> for CardType {
    fn from(network: WalletNetwork) -> Self {
        match network {
            WalletNetwork::Visa => Self::Visa,
            WalletNetwork::Mastercard => Self::MasterCard,
            WalletNetwork::Amex => Self::Amex,
            WalletNetwork::Discover => Self::Discover,
            WalletNetwork::Jcb => Self::Jcb,
        }
    }
}

impl TryFrom<CardIssuer> for CardType {
    type Error = Report<IntegrationError>;

    fn try_from(issuer: CardIssuer) -> Result<Self, Self::Error> {
        match issuer {
            CardIssuer::Visa => Ok(Self::Visa),
            CardIssuer::Master => Ok(Self::MasterCard),
            CardIssuer::AmericanExpress => Ok(Self::Amex),
            CardIssuer::Discover => Ok(Self::Discover),
            CardIssuer::DinersClub => Ok(Self::Diners),
            CardIssuer::JCB => Ok(Self::Jcb),
            CardIssuer::Maestro
            | CardIssuer::CarteBlanche
            | CardIssuer::CartesBancaires
            | CardIssuer::UnionPay => Err(not_supported(format!("Card brand {issuer:?}"))),
        }
    }
}

struct CardPayment {
    card_type: CardType,
    account_number: Secret<String>,
    expiry_date: Secret<String>,
    cvv: Option<Secret<String>>,
}

struct WalletPayment {
    program: DigitalWalletProgram,
    network: WalletNetwork,
    account_number: Secret<String>,
    expiry_date: Secret<String>,
    cryptogram: Secret<String>,
    eci: Option<String>,
}

enum PaymentSource {
    Card(CardPayment),
    Wallet(WalletPayment),
}

impl<T: PaymentMethodDataTypes> TryFrom<&PaymentMethodData<T>> for PaymentSource {
    type Error = Report<IntegrationError>;

    fn try_from(payment_method: &PaymentMethodData<T>) -> Result<Self, Self::Error> {
        match payment_method {
            PaymentMethodData::Card(card) => Ok(Self::Card(CardPayment {
                card_type: domain_types::utils::get_card_issuer(card.card_number.peek())
                    .and_then(CardType::try_from)?,
                account_number: Secret::new(card.card_number.peek().to_string()),
                expiry_date: card.get_expiry_date_as_yyyymm(""),
                // D8: CVV only when the payment has one.
                cvv: Some(card.card_cvc.clone())
                    .filter(|cvc| !cvc.peek().is_empty())
                    .map(|cvc| CARD_CVC.checked_secret(cvc))
                    .transpose()?,
            })),
            PaymentMethodData::Wallet(WalletData::ApplePay(apple_pay)) => {
                match &apple_pay.payment_data {
                    ApplePayPaymentData::Decrypted(decrypted) => Ok(Self::Wallet(WalletPayment {
                        program: DigitalWalletProgram::ApplePay,
                        network: WalletNetwork::try_from(
                            apple_pay.payment_method.network.as_str(),
                        )?,
                        account_number: Secret::new(
                            decrypted.application_primary_account_number.get_card_no(),
                        ),
                        expiry_date: decrypted.get_expiry_date_as_yyyymm(""),
                        cryptogram: decrypted.payment_data.online_payment_cryptogram.clone(),
                        eci: decrypted.payment_data.eci_indicator.clone(),
                    })),
                    ApplePayPaymentData::Encrypted(_) => {
                        Err(not_supported("Encrypted Apple Pay tokens".to_string()))
                    }
                }
            }
            PaymentMethodData::Wallet(WalletData::GooglePay(google_pay)) => {
                match &google_pay.tokenization_data {
                    GpayTokenizationData::Decrypted(decrypted) => Ok(Self::Wallet(WalletPayment {
                        program: DigitalWalletProgram::GooglePay,
                        network: WalletNetwork::try_from(google_pay.info.card_network.as_str())?,
                        account_number: Secret::new(
                            decrypted.application_primary_account_number.get_card_no(),
                        ),
                        expiry_date: decrypted.get_expiry_date_as_yyyymm("").change_context(
                            IntegrationError::InvalidDataFormat {
                                field_name: "payment_method_data.wallet.google_pay.card_exp",
                                context: IntegrationErrorContext::default(),
                            },
                        )?,
                        cryptogram: decrypted.cryptogram.clone().ok_or_else(|| {
                            error_stack::report!(IntegrationError::MissingRequiredField {
                                field_name: "payment_method_data.wallet.google_pay.cryptogram",
                                context: IntegrationErrorContext {
                                    additional_context: Some(
                                        "rapidconnect needs a CRYPTOGRAM_3DS Google Pay token"
                                            .to_string(),
                                    ),
                                    ..Default::default()
                                },
                            })
                        })?,
                        eci: decrypted.eci_indicator.clone(),
                    })),
                    GpayTokenizationData::Encrypted(_) => {
                        Err(not_supported("Encrypted Google Pay tokens".to_string()))
                    }
                }
            }
            _ => Err(not_supported("This payment method".to_string())),
        }
    }
}

/// ECI the wallet returns when the cardholder was fully authenticated.
const ECI_FULLY_AUTHENTICATED: &str = "05";

impl WalletPayment {
    fn authenticated_or_encrypted(&self) -> EcommerceIndicator {
        match self.eci.as_deref() {
            Some(ECI_FULLY_AUTHENTICATED) => EcommerceIndicator::Secure,
            _ => EcommerceIndicator::ChannelEncrypted,
        }
    }
}

impl PaymentSource {
    fn card_type(&self) -> CardType {
        match self {
            Self::Card(card) => card.card_type,
            Self::Wallet(wallet) => wallet.network.into(),
        }
    }

    fn pos_entry_mode(&self) -> PosEntryMode {
        match self {
            Self::Card(_) => PosEntryMode::ManualKeyEntry,
            Self::Wallet(wallet) => match wallet.network {
                WalletNetwork::Visa | WalletNetwork::Mastercard => PosEntryMode::ManualKeyEntry,
                WalletNetwork::Amex => PosEntryMode::AmexDigitalWallet,
                WalletNetwork::Discover | WalletNetwork::Jcb => PosEntryMode::DiscoverInApp,
            },
        }
    }

    /// D5: Visa/Mastercard wallets are customer-present ecommerce; Discover/JCB wallets are in-app.
    fn terminal_category(&self) -> TerminalCategory {
        match self {
            Self::Card(_) => TerminalCategory::Unspecified,
            Self::Wallet(wallet) => match wallet.network {
                WalletNetwork::Visa | WalletNetwork::Mastercard => {
                    TerminalCategory::EcommerceCustomerPresent
                }
                WalletNetwork::Amex => TerminalCategory::Unspecified,
                WalletNetwork::Discover | WalletNetwork::Jcb => TerminalCategory::MobilePos,
            },
        }
    }

    fn ecommerce_indicator(&self) -> EcommerceIndicator {
        match self {
            Self::Card(_) => EcommerceIndicator::ChannelEncrypted,
            Self::Wallet(wallet) => match wallet.network {
                WalletNetwork::Visa | WalletNetwork::Discover | WalletNetwork::Jcb => {
                    wallet.authenticated_or_encrypted()
                }
                WalletNetwork::Mastercard => EcommerceIndicator::MastercardDigitalEnablement,
                WalletNetwork::Amex => EcommerceIndicator::AmexDigitalWallet,
            },
        }
    }

    fn digital_wallet_indicator(&self) -> Option<DigitalWalletIndicator> {
        match self {
            Self::Wallet(WalletPayment {
                network: WalletNetwork::Visa,
                ..
            }) => Some(DigitalWalletIndicator::PassThrough),
            Self::Card(_) | Self::Wallet(_) => None,
        }
    }

    fn digital_wallet_program(&self) -> Option<DigitalWalletProgram> {
        match self {
            Self::Card(_) => None,
            Self::Wallet(wallet) => Some(wallet.program),
        }
    }

    fn card_group(&self) -> CardGroup {
        match self {
            Self::Card(card) => CardGroup {
                account_number: Some(card.account_number.clone()),
                expiry_date: Some(card.expiry_date.clone()),
                card_type: card.card_type,
                avs_result: None,
                cvv_indicator: card.cvv.as_ref().map(|_| CvvIndicator::Provided),
                cvv: card.cvv.clone(),
                cvv_result: None,
            },
            // Decrypted wallet tokens carry no CVV.
            Self::Wallet(wallet) => CardGroup {
                account_number: Some(wallet.account_number.clone()),
                expiry_date: Some(wallet.expiry_date.clone()),
                card_type: wallet.network.into(),
                avs_result: None,
                cvv_indicator: None,
                cvv: None,
                cvv_result: None,
            },
        }
    }

    /// Amex wallets send their cryptogram as Token Block A.
    fn token_group(&self) -> Option<TokenGroup> {
        match self {
            Self::Wallet(WalletPayment {
                network: WalletNetwork::Amex,
                cryptogram,
                ..
            }) => Some(TokenGroup {
                token_block_a: cryptogram.clone(),
            }),
            Self::Card(_) | Self::Wallet(_) => None,
        }
    }

    fn secure_transaction_group(&self) -> Option<SecureTransactionGroup> {
        match self {
            Self::Card(_) => None,
            Self::Wallet(wallet) => {
                let cryptogram = Some(wallet.cryptogram.clone());
                match wallet.network {
                    WalletNetwork::Visa => Some(SecureTransactionGroup {
                        visa_cryptogram: cryptogram,
                        ..Default::default()
                    }),
                    WalletNetwork::Mastercard => Some(SecureTransactionGroup {
                        ucaf_collection: Some(WireValue::Sent(UcafCollection::FullyAuthenticated)),
                        mastercard_cryptogram: cryptogram,
                        ..Default::default()
                    }),
                    WalletNetwork::Discover | WalletNetwork::Jcb => Some(SecureTransactionGroup {
                        discover_authentication_type: Some(
                            DiscoverAuthenticationType::InAppCryptogram,
                        ),
                        discover_cryptogram: cryptogram,
                        ..Default::default()
                    }),
                    WalletNetwork::Amex => None,
                }
            }
        }
    }
}

// =============================================================================
// AUTHORIZATION KIND AND CARD-BRAND GROUP (D3, D6, D6b, D6c, D16, D38, D40)
// =============================================================================

/// The message an Authorize sends.
#[derive(Debug, Clone, Copy)]
enum AuthorizationKind {
    /// Captured later by a Completion.
    Authorization,
    /// Authorized and captured in one message.
    Sale,
}

// D3: manual capture sends an Authorization (captured later); automatic capture sends a Sale.
impl TryFrom<Option<CaptureMethod>> for AuthorizationKind {
    type Error = Report<IntegrationError>;

    fn try_from(capture_method: Option<CaptureMethod>) -> Result<Self, Self::Error> {
        match capture_method {
            None | Some(CaptureMethod::Automatic | CaptureMethod::SequentialAutomatic) => {
                Ok(Self::Sale)
            }
            Some(CaptureMethod::Manual) => Ok(Self::Authorization),
            Some(method @ (CaptureMethod::ManualMultiple | CaptureMethod::Scheduled)) => {
                Err(not_supported(format!("Capture method {method}")))
            }
        }
    }
}

impl From<AuthorizationKind> for TransactionType {
    fn from(kind: AuthorizationKind) -> Self {
        match kind {
            AuthorizationKind::Authorization => Self::Authorization,
            AuthorizationKind::Sale => Self::Sale,
        }
    }
}

/// UMF 15.1.10: follow-ups keep the flag of the Authorization they settle.
impl From<AuthorizationKind> for MastercardFinalAuth {
    fn from(kind: AuthorizationKind) -> Self {
        match kind {
            AuthorizationKind::Authorization => Self::PreAuthorization,
            AuthorizationKind::Sale => Self::Final,
        }
    }
}

/// D38: Recurring and Installment plans are scheduled; any other or unknown category is not.
impl From<Option<MitCategory>> for CardOnFileSchedule {
    fn from(category: Option<MitCategory>) -> Self {
        match category {
            Some(MitCategory::Recurring | MitCategory::Installment) => Self::Scheduled,
            Some(
                MitCategory::Unscheduled | MitCategory::Resubmission | MitCategory::Subscription,
            )
            | None => Self::Unscheduled,
        }
    }
}

/// What a follow-up repeats from its Authorization (UMF "must be present in subsequent transactions").
struct OriginalAuthorizationValues<'a> {
    returned: &'a ReturnedValues,
    network_transaction_id: Option<String>,
}

/// Inputs that decide the card-brand group, on the Authorize and on its follow-ups.
struct BrandGroupInput<'a> {
    card_type: CardType,
    /// The Authorize's message; follow-ups pass the one they settle.
    authorization_kind: AuthorizationKind,
    estimated_authorization: bool,
    /// D16: set when the payment stores the card with the customer present.
    card_on_file: Option<CardOnFileSchedule>,
    /// Follow-ups only.
    original: Option<OriginalAuthorizationValues<'a>>,
}

impl BrandGroupInput<'_> {
    fn stored_credential(&self) -> Option<StoredCredential> {
        self.card_on_file.map(|_| StoredCredential::Initial)
    }

    fn returned(&self) -> Option<&ReturnedValues> {
        self.original.as_ref().map(|original| original.returned)
    }

    fn network_transaction_id(&self) -> Option<String> {
        self.original
            .as_ref()
            .and_then(|original| original.network_transaction_id.clone())
    }

    /// UMF 13.1.1: the Authorize asks for CPS; follow-ups repeat the ACI Visa returned.
    fn visa_aci(&self) -> Option<WireValue<VisaAci>> {
        match &self.original {
            None => Some(WireValue::Sent(VisaAci::RequestsCps)),
            Some(original) => original.returned.visa_aci.clone().map(WireValue::Returned),
        }
    }

    // D40: Visa and Amex keep EstAuth with the stored-credential fields (UMF 13.1.13, 17.1.6).
    fn visa_auth_indicator(&self) -> Option<VisaAuthIndicator> {
        match (self.estimated_authorization, self.card_on_file) {
            (true, _) => Some(VisaAuthIndicator::EstimatedAuthorization),
            (false, Some(_)) => Some(VisaAuthIndicator::CardOnFile),
            (false, None) => None,
        }
    }

    fn amex_auth_indicator(&self) -> Option<AmexAuthIndicator> {
        match (self.estimated_authorization, self.card_on_file) {
            (true, _) => Some(AmexAuthIndicator::EstimatedAuthorization),
            (false, Some(_)) => Some(AmexAuthIndicator::CardOnFile),
            (false, None) => None,
        }
    }

    // D40: Discover allows stored-credential fields only with CrdOnFile (UMF 16.1.13), so it wins.
    fn discover_auth_indicator(&self) -> Option<DiscoverAuthIndicator> {
        match (self.card_on_file, self.estimated_authorization) {
            (Some(_), _) => Some(DiscoverAuthIndicator::CardOnFile),
            (None, true) => Some(DiscoverAuthIndicator::PreAuthorization),
            (None, false) => None,
        }
    }

    fn visa(&self) -> VisaGroup {
        VisaGroup {
            aci: self.visa_aci(),
            card_level_result: self
                .returned()
                .and_then(|returned| returned.visa_card_level_result.clone()),
            transaction_id: self.network_transaction_id(),
            auth_indicator: self.visa_auth_indicator(),
            stored_credential: self.stored_credential(),
            card_on_file_schedule: self.card_on_file,
        }
    }

    fn mastercard(&self) -> MastercardGroup {
        MastercardGroup {
            banknet_data: self.network_transaction_id(),
            pos_data: self
                .returned()
                .and_then(|returned| returned.mastercard_pos_data.clone()),
            final_auth_indicator: Some(self.authorization_kind.into()),
            auth_indicator: self.card_on_file.map(|_| MastercardAuthIndicator::CardOnFile),
            stored_credential: self.stored_credential(),
            card_on_file_schedule: self.card_on_file,
            cit_mit_framework: self
                .card_on_file
                .map(|_| CitMitFramework::CredentialOnFileSetup),
        }
    }

    fn amex(&self) -> AmexGroup {
        AmexGroup {
            pos_data: self
                .returned()
                .and_then(|returned| returned.amex_pos_data.clone()),
            transaction_id: self.network_transaction_id(),
            auth_indicator: self.amex_auth_indicator(),
            stored_credential: self.stored_credential(),
        }
    }

    fn discover(&self) -> DiscoverGroup {
        let returned = self.returned().and_then(|returned| returned.discover.as_ref());
        let value = |field: fn(&DiscoverReturnedValues) -> &Option<String>| {
            returned.and_then(|discover| field(discover).clone())
        };
        DiscoverGroup {
            processing_code: value(|discover| &discover.processing_code),
            pos_entry_mode: value(|discover| &discover.pos_entry_mode),
            response_code: value(|discover| &discover.response_code),
            pos_data: value(|discover| &discover.pos_data),
            transaction_qualifier: value(|discover| &discover.transaction_qualifier),
            network_reference_id: self.network_transaction_id(),
            auth_indicator: self.discover_auth_indicator(),
            stored_credential: self.stored_credential(),
            card_on_file_schedule: self.card_on_file,
        }
    }
}

/// The brand group, left out when it would be empty.
impl From<&BrandGroupInput<'_>> for Option<BrandGroup> {
    fn from(input: &BrandGroupInput<'_>) -> Self {
        let group = match input.card_type {
            CardType::Visa => BrandGroup::Visa(input.visa()),
            CardType::MasterCard => BrandGroup::Mastercard(input.mastercard()),
            CardType::Amex => BrandGroup::Amex(input.amex()),
            CardType::Discover | CardType::Diners | CardType::Jcb => {
                BrandGroup::Discover(input.discover())
            }
        };
        (!group.is_empty()).then_some(group)
    }
}

/// D16: TranInit goes with the stored-credential fields (UMF 3.1.37).
fn transaction_initiation(
    card_on_file: Option<CardOnFileSchedule>,
) -> Option<TransactionInitiation> {
    card_on_file.map(|_| TransactionInitiation::Customer)
}

// =============================================================================
// OPTIONAL GROUPS (D9, D10)
// =============================================================================

impl MerchantRecordOverrides {
    fn category_code(&self) -> Result<Option<String>, Report<IntegrationError>> {
        self.category_code
            .clone()
            .map(|code| MERCHANT_CATEGORY_CODE.checked(code))
            .transpose()
    }

    fn customer_service_phone_number(
        &self,
    ) -> Result<Option<Secret<String>>, Report<IntegrationError>> {
        self.customer_service_phone_number
            .clone()
            .map(|phone| CUSTOMER_SERVICE_PHONE.checked_secret(phone))
            .transpose()
    }

    /// Soft descriptor group; omitted when no override is set.
    fn group(&self) -> Result<Option<MerchantOverrideGroup>, Report<IntegrationError>> {
        let check = |value: &Option<String>, format: &FieldFormat| {
            value.clone().map(|value| format.checked(value)).transpose()
        };
        let group = MerchantOverrideGroup {
            name: check(&self.name, &MERCHANT_NAME)?,
            street_address: self
                .street_address
                .clone()
                .map(|address| MERCHANT_STREET_ADDRESS.checked_secret(address))
                .transpose()?,
            city: check(&self.city, &MERCHANT_CITY)?,
            state: check(&self.state, &MERCHANT_STATE)?,
            postal_code: check(&self.postal_code, &MERCHANT_POSTAL_CODE)?,
        };
        let is_empty = group.name.is_none()
            && group.street_address.is_none()
            && group.city.is_none()
            && group.state.is_none()
            && group.postal_code.is_none();
        Ok((!is_empty).then_some(group))
    }
}

/// D9: AVS checks the card issuer's address, so use the payment method's billing address, not customer data.
fn customer_info_group(
    flow_data: &PaymentFlowData,
) -> Result<Option<CustomerInfoGroup>, Report<IntegrationError>> {
    let billing_address = flow_data
        .get_optional_billing_line1()
        .map(|line1| BILLING_LINE1.checked_secret(line1))
        .transpose()?;
    let billing_postal_code = flow_data
        .get_optional_billing_zip()
        .map(|zip| BILLING_ZIP.checked_secret(zip))
        .transpose()?;
    let is_empty = billing_address.is_none() && billing_postal_code.is_none();
    Ok((!is_empty).then_some(CustomerInfoGroup {
        billing_address,
        billing_postal_code,
    }))
}

fn website_url(url: &str, card_type: CardType) -> Result<String, Report<IntegrationError>> {
    let format = match card_type {
        CardType::Visa | CardType::Discover => &WEBSITE_URL_VISA_DISCOVER,
        CardType::MasterCard | CardType::Amex | CardType::Diners | CardType::Jcb => &WEBSITE_URL,
    };
    format.checked(url.to_owned())
}

// =============================================================================
// AUTHORIZE REQUEST
// =============================================================================

/// The typed GMF (masked when logged) and the rendered Datawire XML that is sent.
#[derive(Debug, Serialize)]
pub struct RapidconnectAuthorizeRequest {
    gmf: GmfCreditRequest,
    #[serde(skip)]
    xml: Secret<String>,
}

impl RapidconnectAuthorizeRequest {
    pub fn xml(&self) -> String {
        self.xml.peek().clone()
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        RapidconnectRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for RapidconnectAuthorizeRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: RapidconnectRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        let auth = RapidconnectAuthType::try_from(&router_data.connector_config)?;
        let terminal = EcommerceTerminal::try_from(ChannelRequest {
            auth: &auth,
            payment_channel: request.payment_channel.as_ref(),
        })?;
        let reference = ReferenceNumber::try_from(
            router_data
                .resource_common_data
                .connector_request_reference_id
                .as_str(),
        )?;
        let stan = Stan::random().0;
        let timestamps = TransactionTimestamps::now()?;
        let source = PaymentSource::try_from(&request.payment_method_data)?;
        let authorization_kind = AuthorizationKind::try_from(request.capture_method)?;
        let card_on_file = request
            .is_customer_initiated_mandate_payment()
            .then(|| CardOnFileSchedule::from(request.mit_category.clone()));
        let amount =
            AMOUNT.checked(RapidconnectAmountConvertor::convert(&request.money)?.to_string())?;

        let gmf = GmfCreditRequest {
            xmlns: requests::GMF_NAMESPACE,
            credit_request: CreditRequest {
                common: CommonGroup {
                    payment_type: PaymentType::Credit,
                    transaction_type: authorization_kind.into(),
                    local_date_time: timestamps.local,
                    transmission_date_time: timestamps.transmission,
                    stan: stan.clone(),
                    reference_number: reference.0.clone(),
                    order_number: reference.0.clone(),
                    tpp_id: auth.tpp_id.clone(),
                    terminal_id: auth.terminal_id.clone(),
                    merchant_id: terminal.merchant_id.clone(),
                    merchant_category_code: auth.merchant_record.category_code()?,
                    pos_entry_mode: source.pos_entry_mode(),
                    pos_condition_code: PosConditionCode::Ecommerce,
                    terminal_category: source.terminal_category(),
                    terminal_entry_capability: TerminalEntryCapability::TerminalNotUsed,
                    amount,
                    currency: request.money.currency(),
                    terminal_location: TerminalLocation::OffPremises,
                    card_capture_capability: CardCaptureCapability::NoCaptureCapability,
                    group_id: auth.group_id.clone(),
                    digital_wallet_indicator: source.digital_wallet_indicator(),
                    digital_wallet_program: source.digital_wallet_program(),
                    transaction_initiation: transaction_initiation(card_on_file),
                    transaction_link_id: None,
                },
                merchant_override: auth.merchant_record.group()?,
                card: source.card_group(),
                token: source.token_group(),
                ecommerce: EcommerceGroup {
                    transaction_indicator: WireValue::Sent(source.ecommerce_indicator()),
                    customer_service_phone_number: auth
                        .merchant_record
                        .customer_service_phone_number()?,
                    website_url: website_url(terminal.website_url, source.card_type())?,
                },
                secure_transaction: source.secure_transaction_group(),
                brand: Option::<BrandGroup>::from(&BrandGroupInput {
                    card_type: source.card_type(),
                    authorization_kind,
                    estimated_authorization: is_estimated_authorization(
                        authorization_kind,
                        request.request_incremental_authorization,
                    ),
                    card_on_file,
                    original: None,
                }),
                customer_info: customer_info_group(&router_data.resource_common_data)?,
                original_authorization: None,
            },
        };

        let envelope = DatawireRequest {
            version: requests::DATAWIRE_VERSION,
            client_timeout: requests::DATAWIRE_CLIENT_TIMEOUT_SECS,
            xmlns: requests::DATAWIRE_NAMESPACE,
            client_id: DatawireClientId {
                datawire_id: terminal.datawire_id.clone(),
                app: requests::DATAWIRE_APP,
                auth: datawire_auth(&auth, terminal.merchant_id)?,
                // ClientRef = 0 + STAN + V + TPPID (Datawire Parameter Guidelines).
                client_ref: format!("0{stan}V{}", auth.tpp_id.peek()),
            },
            transaction: DatawireTransaction {
                service_id: requests::DATAWIRE_SERVICE_ID,
                payload: DatawirePayload {
                    encoding: requests::DATAWIRE_PAYLOAD_ENCODING,
                    gmf: Secret::new(render_xml(&gmf, TextFormat::Text)?),
                },
            },
        };

        Ok(Self {
            xml: Secret::new(render_xml(&envelope, TextFormat::CData)?),
            gmf,
        })
    }
}

/// Datawire Auth: `{GroupID}{MID}|{TID left-padded with zeros to 8}`.
fn datawire_auth(
    auth: &RapidconnectAuthType,
    merchant_id: &Secret<String>,
) -> Result<Secret<String>, Report<IntegrationError>> {
    let terminal_id = TERMINAL_ID.checked(auth.terminal_id.peek().clone())?;
    Ok(Secret::new(format!(
        "{}{}|{terminal_id:0>8}",
        auth.group_id.peek(),
        merchant_id.peek()
    )))
}

/// Renders a document with an XML declaration; CData puts text (the GMF payload) in CDATA.
fn render_xml<D: Serialize>(
    document: &D,
    text_format: TextFormat,
) -> Result<String, Report<IntegrationError>> {
    let mut xml = String::from(requests::XML_DECLARATION);
    let mut serializer = XmlSerializer::new(&mut xml);
    serializer.text_format(text_format);
    document
        .serialize(serializer)
        .change_context(IntegrationError::RequestEncodingFailed {
            context: IntegrationErrorContext {
                additional_context: Some("Failed to render the Rapid Connect XML".to_string()),
                ..Default::default()
            },
        })?;
    Ok(xml)
}

fn not_supported(message: String) -> Report<IntegrationError> {
    error_stack::report!(IntegrationError::NotSupported {
        message,
        connector: CONNECTOR_NAME,
        context: IntegrationErrorContext::default(),
    })
}

// =============================================================================
// AUTHORIZE RESPONSE (D15)
// =============================================================================

/// Values Capture and Void must replay from this Authorization.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RapidconnectAuthMetadata {
    pub stan: String,
    pub local_date_time: String,
    pub transmission_date_time: String,
    pub response_code: ResponseCode,
    /// D6b/D6c: whether the brand's estimated-authorization indicator was sent.
    pub estimated_authorization: bool,
    pub returned: ReturnedValues,
}

/// D26, D33: values Fiserv returned that follow-ups must repeat unchanged.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReturnedValues {
    /// UMF 19.1.1.
    pub ecommerce_indicator: Option<String>,
    /// UMF 19.2.7.
    pub ucaf_collection: Option<String>,
    /// UMF 13.1.1: differs from the ACI sent.
    pub visa_aci: Option<String>,
    /// UMF 13.1.3, kept with its trailing spaces.
    pub visa_card_level_result: Option<String>,
    /// UMF 15.1.6.
    pub mastercard_pos_data: Option<String>,
    /// UMF 17.1.1.
    pub amex_pos_data: Option<String>,
    pub discover: Option<DiscoverReturnedValues>,
}

/// UMF 16.1.1-16.1.5.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoverReturnedValues {
    pub processing_code: Option<String>,
    pub pos_entry_mode: Option<String>,
    pub response_code: Option<String>,
    pub pos_data: Option<String>,
    pub transaction_qualifier: Option<String>,
}

/// AVS and CVV results, stored as payment checks.
#[derive(Debug, Serialize)]
struct PaymentChecks {
    avs_result_code: Option<String>,
    cvv_result: Option<CvvResult>,
}

/// A failed or unknown outcome, reported to Prism as an error response.
struct FailedOutcome {
    status: AttemptStatus,
    code: String,
    message: String,
    reason: Option<String>,
    network_advice_code: Option<String>,
}

impl FailedOutcome {
    fn into_error_response(self, http_code: u16, reference_id: &str) -> ErrorResponse {
        ErrorResponse {
            status_code: http_code,
            code: self.code,
            message: self.message,
            reason: self.reason,
            attempt_status: Some(FlowStatus::Payment(self.status)),
            connector_transaction_id: Some(reference_id.to_owned()),
            network_advice_code: self.network_advice_code,
            ..Default::default()
        }
    }
}

/// Layers 1-2 (D15a): did Datawire deliver the request and return a GMF answer?
fn gmf_message(
    response: &DatawireResponse,
    http_code: u16,
) -> Result<Result<&GmfMessage, FailedOutcome>, Report<ConnectorError>> {
    match &response.status.code {
        DatawireStatusCode::Delivered => delivered_gmf_message(response, http_code),
        // Datawire did not deliver the request; its status is reported verbatim.
        DatawireStatusCode::Unrecognized(code) => Ok(Err(FailedOutcome {
            status: AttemptStatus::Failure,
            code: code.clone(),
            message: response
                .status
                .message
                .clone()
                .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
            reason: None,
            network_advice_code: None,
        })),
    }
}

fn delivered_gmf_message(
    response: &DatawireResponse,
    http_code: u16,
) -> Result<Result<&GmfMessage, FailedOutcome>, Report<ConnectorError>> {
    let transaction = response.transaction.as_ref().ok_or_else(|| {
        error_stack::report!(utils::response_deserialization_fail(
            http_code,
            "rapidconnect: Datawire status OK without a TransactionResponse",
        ))
    })?;
    let return_code = &transaction.return_code;
    let not_answered = |status: AttemptStatus| FailedOutcome {
        status,
        code: String::from(return_code.clone()),
        message: return_code.description().to_string(),
        reason: None,
        network_advice_code: None,
    };
    match (return_code, &transaction.payload) {
        (DatawireReturnCode::Success, Some(payload)) => Ok(Ok(&payload.0.message)),
        (DatawireReturnCode::Success, None) => {
            Err(error_stack::report!(utils::response_deserialization_fail(
                http_code,
                "rapidconnect: Datawire return code 000 without a Payload",
            )))
        }
        (
            DatawireReturnCode::InvalidSession
            | DatawireReturnCode::HostBusy
            | DatawireReturnCode::HostConnectError,
            _,
        ) => Ok(Err(not_answered(AttemptStatus::Failure))),
        // Rapid Connect may have approved it; the outcome is unknown until a timeout reversal.
        (
            DatawireReturnCode::HostDrop
            | DatawireReturnCode::HostCommunicationError
            | DatawireReturnCode::NoResponse
            | DatawireReturnCode::HostSendError
            | DatawireReturnCode::NetworkTimeout
            | DatawireReturnCode::NetworkError
            | DatawireReturnCode::NetworkErrorLegacy
            | DatawireReturnCode::Unrecognized(_),
            _,
        ) => Ok(Err(not_answered(AttemptStatus::Pending))),
    }
}

/// D15a decline details: ErrorData explains rejects and 902s best, else AddtlRespData.
fn declined(
    status: AttemptStatus,
    response: Option<&ResponseGroup>,
    network_advice_code: Option<String>,
    missing_response_group: &str,
) -> FailedOutcome {
    let (code, message, reason) = match response {
        Some(group) => (
            group
                .response_code
                .clone()
                .map(String::from)
                .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
            group
                .error_data
                .clone()
                .or_else(|| group.additional_response_data.clone())
                .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
            group
                .category_code
                .as_ref()
                .map(|category| category.description().to_string()),
        ),
        None => (
            NO_ERROR_CODE.to_string(),
            missing_response_group.to_string(),
            None,
        ),
    };
    FailedOutcome {
        status,
        code,
        message,
        reason,
        network_advice_code,
    }
}

/// Layer 3 (D15a): the attempt status for a Rapid Connect response code.
fn approved_status(
    response_code: &ResponseCode,
    authorization_kind: AuthorizationKind,
) -> Option<AttemptStatus> {
    match (response_code, authorization_kind) {
        (ResponseCode::Approved | ResponseCode::ApprovedVip, AuthorizationKind::Sale) => {
            Some(AttemptStatus::Charged)
        }
        (ResponseCode::Approved | ResponseCode::ApprovedVip, AuthorizationKind::Authorization) => {
            Some(AttemptStatus::Authorized)
        }
        // Never requested (D15d); the integrity check catches the lower amount.
        (ResponseCode::PartiallyApproved, AuthorizationKind::Sale) => {
            Some(AttemptStatus::PartialCharged)
        }
        (ResponseCode::PartiallyApproved, AuthorizationKind::Authorization) => {
            Some(AttemptStatus::PartiallyAuthorized)
        }
        (ResponseCode::IssuerTimedOut | ResponseCode::Unrecognized(_), _) => None,
    }
}

fn failed_status(response_code: &ResponseCode) -> AttemptStatus {
    match response_code {
        // UMF 25.2: a timeout reversal is required, so the outcome is unknown.
        ResponseCode::IssuerTimedOut => AttemptStatus::Pending,
        ResponseCode::Approved
        | ResponseCode::PartiallyApproved
        | ResponseCode::ApprovedVip
        | ResponseCode::Unrecognized(_) => AttemptStatus::Failure,
    }
}

/// Rapid Connect sends ISO 4217 numeric codes; Prism has no reverse lookup.
pub(super) fn currency_from_numeric(code: &str) -> Option<Currency> {
    Currency::iter().find(|currency| currency.iso_4217() == code)
}

/// D15b-i: the amount and currency Fiserv approved, for the integrity check.
fn approved_money(
    credit: &CreditResponse,
    http_code: u16,
) -> Result<Money, Report<ConnectorError>> {
    let missing = |field: &str| {
        error_stack::report!(utils::response_deserialization_fail(
            http_code,
            format!("rapidconnect: approved CreditResponse without {field}"),
        ))
    };
    let common = credit.common.as_ref().ok_or_else(|| missing("CommonGrp"))?;
    let amount = common.amount.clone().ok_or_else(|| missing("TxnAmt"))?;
    let currency_code = common
        .currency
        .as_deref()
        .ok_or_else(|| missing("TxnCrncy"))?;
    let currency = currency_from_numeric(currency_code).ok_or_else(|| {
        error_stack::report!(utils::response_deserialization_fail(
            http_code,
            format!("rapidconnect: unknown TxnCrncy {currency_code}"),
        ))
    })?;
    RapidconnectAmountConvertor::convert_back(amount, currency).change_context(
        utils::response_deserialization_fail(
            http_code,
            "rapidconnect: TxnAmt is not a minor-unit amount",
        ),
    )
}

impl CreditResponse {
    /// Brand network transaction id, kept exactly as returned.
    fn network_transaction_id(&self) -> Option<String> {
        self.visa
            .as_ref()
            .and_then(|visa| visa.transaction_id.clone())
            .or_else(|| {
                self.mastercard
                    .as_ref()
                    .and_then(|mc| mc.banknet_data.clone())
            })
            .or_else(|| {
                self.amex
                    .as_ref()
                    .and_then(|amex| amex.transaction_id.clone())
            })
            .or_else(|| {
                self.discover
                    .as_ref()
                    .and_then(|discover| discover.network_reference_id.clone())
            })
    }

    fn network_transaction_link_id(&self) -> Option<String> {
        self.common
            .as_ref()
            .and_then(|common| common.transaction_link_id.clone())
    }

    fn returned_values(&self) -> ReturnedValues {
        ReturnedValues {
            ecommerce_indicator: self
                .ecommerce
                .as_ref()
                .and_then(|ecommerce| ecommerce.transaction_indicator.clone()),
            ucaf_collection: self
                .secure_transaction
                .as_ref()
                .and_then(|secure| secure.ucaf_collection.clone()),
            visa_aci: self.visa.as_ref().and_then(|visa| visa.aci.clone()),
            visa_card_level_result: self
                .visa
                .as_ref()
                .and_then(|visa| visa.card_level_result.clone()),
            mastercard_pos_data: self.mastercard.as_ref().and_then(|mc| mc.pos_data.clone()),
            amex_pos_data: self.amex.as_ref().and_then(|amex| amex.pos_data.clone()),
            discover: self.discover.as_ref().map(|discover| DiscoverReturnedValues {
                processing_code: discover.processing_code.clone(),
                pos_entry_mode: discover.pos_entry_mode.clone(),
                response_code: discover.response_code.clone(),
                pos_data: discover.pos_data.clone(),
                transaction_qualifier: discover.transaction_qualifier.clone(),
            }),
        }
    }

    fn merchant_advice_code(&self) -> Option<String> {
        self.bill_payment
            .as_ref()
            .and_then(|bill_payment| bill_payment.merchant_advice_code.clone())
    }

    fn payment_checks(&self) -> Result<Option<serde_json::Value>, serde_json::Error> {
        let checks = self.card.as_ref().map(|card| PaymentChecks {
            avs_result_code: card.avs_result.clone(),
            cvv_result: card.cvv_result.clone(),
        });
        checks
            .filter(|checks| checks.avs_result_code.is_some() || checks.cvv_result.is_some())
            .map(serde_json::to_value)
            .transpose()
    }

    /// Visa only: card type and funding source from AcctFundingSrc.
    fn visa_funding(
        &self,
    ) -> (
        Option<common_enums::CardType>,
        Option<common_enums::FundingSource>,
    ) {
        let funding = self
            .visa
            .as_ref()
            .and_then(|visa| visa.funding_source.as_ref());
        match funding {
            Some(VisaFundingSource::Credit) => (
                Some(common_enums::CardType::Credit),
                Some(common_enums::FundingSource::Credit),
            ),
            Some(VisaFundingSource::Debit) => (
                Some(common_enums::CardType::Debit),
                Some(common_enums::FundingSource::Debit),
            ),
            Some(VisaFundingSource::Prepaid) => (
                Some(common_enums::CardType::Prepaid),
                Some(common_enums::FundingSource::Prepaid),
            ),
            Some(VisaFundingSource::Charge) => (
                Some(common_enums::CardType::ChargeCard),
                Some(common_enums::FundingSource::ChargeCard),
            ),
            Some(VisaFundingSource::DeferredDebit) => (
                Some(common_enums::CardType::Debit),
                Some(common_enums::FundingSource::DeferredDebit),
            ),
            Some(VisaFundingSource::Unrecognized(_)) | None => (None, None),
        }
    }

    fn visa_card_subtype(&self) -> Option<String> {
        self.visa
            .as_ref()
            .and_then(|visa| visa.card_level_result.as_deref())
            .map(|level| level.trim().to_string())
    }

    /// D15b: per-payment-method data Prism stores (auth code, checks, Visa card details).
    fn connector_response<T: PaymentMethodDataTypes>(
        &self,
        payment_method: &PaymentMethodData<T>,
    ) -> Result<ConnectorResponseData, serde_json::Error> {
        let response = self.response.as_ref();
        let auth_code = response.and_then(|group| group.auth_id.clone());
        let payment_checks = self.payment_checks()?;
        let (card_type, funding_source) = self.visa_funding();
        let card_subtype = self.visa_card_subtype();
        let data = match payment_method {
            PaymentMethodData::Wallet(WalletData::ApplePay(_)) => {
                AdditionalPaymentMethodConnectorResponse::ApplePay {
                    auth_code,
                    payment_checks,
                    device_pan_bin: None,
                    card_bin: None,
                    card_subtype,
                    card_segment_type: None,
                    funding_source,
                    issuer_name: None,
                    issuer_country: None,
                }
            }
            PaymentMethodData::Wallet(WalletData::GooglePay(_)) => {
                AdditionalPaymentMethodConnectorResponse::GooglePay {
                    auth_code,
                    payment_checks,
                    device_pan_bin: None,
                    card_bin: None,
                    card_subtype,
                    card_segment_type: None,
                    funding_source,
                    card_type,
                    issuer_name: None,
                    issuer_country: None,
                }
            }
            _ => AdditionalPaymentMethodConnectorResponse::Card {
                authentication_data: None,
                payment_checks,
                card_network: response.and_then(|group| group.network_name.clone()),
                domestic_network: None,
                auth_code,
                processor_card_network: None,
                card_subtype,
                card_segment_type: None,
                funding_source,
                card_type,
                issuer_name: None,
                issuer_country: None,
            },
        };
        Ok(ConnectorResponseData::with_additional_payment_method_data(
            data,
        ))
    }
}

/// Inputs to build an approved Authorize result.
struct ApprovedAuthorize<'a, T: PaymentMethodDataTypes> {
    credit: &'a CreditResponse,
    response_code: &'a ResponseCode,
    status: AttemptStatus,
    authorization_kind: AuthorizationKind,
    router_data: &'a RouterDataV2<
        Authorize,
        PaymentFlowData,
        PaymentsAuthorizeData<T>,
        PaymentsResponseData,
    >,
    http_code: u16,
}

impl<T: PaymentMethodDataTypes> ApprovedAuthorize<'_, T> {
    fn metadata(&self) -> Result<RapidconnectAuthMetadata, Report<ConnectorError>> {
        let missing = |field: &str| {
            error_stack::report!(utils::response_deserialization_fail(
                self.http_code,
                format!("rapidconnect: approved CreditResponse without {field}"),
            ))
        };
        let common = self
            .credit
            .common
            .as_ref()
            .ok_or_else(|| missing("CommonGrp"))?;
        Ok(RapidconnectAuthMetadata {
            stan: common.stan.clone().ok_or_else(|| missing("STAN"))?,
            local_date_time: common
                .local_date_time
                .clone()
                .ok_or_else(|| missing("LocalDateTime"))?,
            transmission_date_time: common
                .transmission_date_time
                .clone()
                .ok_or_else(|| missing("TrnmsnDateTime"))?,
            response_code: self.response_code.clone(),
            estimated_authorization: is_estimated_authorization(
                self.authorization_kind,
                self.router_data.request.request_incremental_authorization,
            ),
            returned: self.credit.returned_values(),
        })
    }

    fn into_router_data(
        self,
    ) -> Result<
        RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        Report<ConnectorError>,
    > {
        let approved = approved_money(self.credit, self.http_code)?;
        let serialization_failed =
            utils::response_handling_fail_for_connector(self.http_code, CONNECTOR_NAME);
        let metadata = serde_json::to_value(self.metadata()?)
            .change_context(serialization_failed.clone())?;
        let router_data = self.router_data;
        let connector_response = self
            .credit
            .connector_response(&router_data.request.payment_method_data)
            .change_context(serialization_failed)?;
        let (captured_money, capturable_money) = match self.authorization_kind {
            AuthorizationKind::Sale => (Some(approved.clone()), None),
            AuthorizationKind::Authorization => (None, Some(approved.clone())),
        };
        Ok(RouterDataV2 {
            resource_common_data: PaymentFlowData {
                status: self.status,
                captured_money,
                capturable_money,
                connector_response: Some(connector_response),
                ..router_data.resource_common_data.clone()
            },
            request: PaymentsAuthorizeData {
                integrity_object: Some(AuthoriseIntegrityObject {
                    amount: approved.amount(),
                    currency: approved.currency(),
                }),
                ..router_data.request.clone()
            },
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(
                    router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                ),
                redirection_data: None,
                connector_metadata: Some(metadata),
                mandate_reference: None,
                network_txn_id: self.credit.network_transaction_id(),
                network_txn_link_id: self.credit.network_transaction_link_id(),
                connector_response_reference_id: None,
                incremental_authorization_allowed: None,
                splits: None,
                status_code: self.http_code,
                payment_account_reference: None,
            }),
            ..router_data.clone()
        })
    }
}

/// D6b/D6c: estimated-authorization flags go only on an Authorization that may get incremental auths.
fn is_estimated_authorization(
    authorization_kind: AuthorizationKind,
    request_incremental_authorization: Option<bool>,
) -> bool {
    matches!(
        (authorization_kind, request_incremental_authorization),
        (AuthorizationKind::Authorization, Some(true))
    )
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<RapidconnectAuthorizeResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<RapidconnectAuthorizeResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let http_code = item.http_code;
        let router_data = &item.router_data;
        let reference_id = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();
        let request_failed = |error: Report<IntegrationError>| {
            error.change_context(utils::response_handling_fail_for_connector(
                http_code,
                CONNECTOR_NAME,
            ))
        };
        let authorization_kind = AuthorizationKind::try_from(router_data.request.capture_method)
            .map_err(request_failed)?;

        let failed = match gmf_message(&item.response, http_code)? {
            Err(not_answered) => not_answered,
            Ok(GmfMessage::Reject(reject)) => declined(
                AttemptStatus::Failure,
                reject.response.as_ref(),
                None,
                "RejectResponse without RespGrp",
            ),
            Ok(GmfMessage::Credit(credit)) => {
                let response_code = credit
                    .response
                    .as_ref()
                    .and_then(|group| group.response_code.as_ref())
                    .ok_or_else(|| {
                        error_stack::report!(utils::response_deserialization_fail(
                            http_code,
                            "rapidconnect: CreditResponse without RespGrp/RespCode",
                        ))
                    })?;
                match approved_status(response_code, authorization_kind) {
                    Some(status) => {
                        return ApprovedAuthorize {
                            credit,
                            response_code,
                            status,
                            authorization_kind,
                            router_data,
                            http_code,
                        }
                        .into_router_data();
                    }
                    None => declined(
                        failed_status(response_code),
                        credit.response.as_ref(),
                        credit.merchant_advice_code(),
                        "CreditResponse without RespGrp",
                    ),
                }
            }
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status: failed.status,
                ..router_data.resource_common_data.clone()
            },
            response: Err(failed.into_error_response(http_code, &reference_id)),
            ..item.router_data
        })
    }
}
