use std::{fmt::Debug, ops::RangeInclusive};

use common_enums::{
    AttemptStatus, AuthorizationStatus, CaptureMethod, CardNetwork, ClientPlatform, Currency,
    MitCategory, PaymentChannel, PostCaptureVoidStatus, RefundStatus,
};
use common_utils::pii::SecretSerdeValue;
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    date_time::{self, DateFormat},
    types::{Money, SemanticVersion},
};
use domain_types::{
    connector_flow::{
        Authorize, Capture, IncrementalAuthorization, Refund, RepeatPayment, SetupMandate, Void,
        VoidPC,
    },
    connector_types::{
        is_customer_initiated_mandate, MandateReferenceId, PaymentFlowData, PaymentVoidData,
        PaymentsAuthorizeData, PaymentsCancelPostCaptureData, PaymentsCaptureData,
        PaymentsIncrementalAuthorizationData, PaymentsResponseData, RefundFlowData, RefundsData,
        RefundsResponseData, RepeatPaymentData, ResponseId, SetupMandateRequestData,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::{
        AdditionalCardInfo, AdditionalPaymentData, ApplePayPaymentData,
        DecryptedWalletTokenDetailsForNetworkTransactionId, DefaultPCIHolder, GpayTokenizationData,
        NetworkTokenData, PaymentMethodData, PaymentMethodDataTypes, TokenSource,
        WalletAdditionalData, WalletData,
    },
    router_data::{
        AdditionalPaymentMethodConnectorResponse, ConnectorResponseData, ConnectorSpecificConfig,
        ErrorResponse, FlowStatus, RapidconnectPaymentChannel,
    },
    router_data_v2::RouterDataV2,
    router_request_types::{
        AuthenticationData, AuthoriseIntegrityObject, CaptureIntegrityObject,
        RefundIntegrityObject, RepeatPaymentIntegrityObject, SetupMandateIntegrityObject,
    },
    utils::CardIssuer,
};
use error_stack::{Report, ResultExt};
use hyperswitch_masking::{PeekInterface, Secret};
use quick_xml::se::{Serializer as XmlSerializer, TextFormat};
use serde::{Deserialize, Serialize};
use strum::IntoEnumIterator;

use super::{
    requests::{
        self, AdditionalAmountGroup, AdditionalAmountType, AmexAuthIndicator, AmexGroup,
        BillPaymentGroup, BillPaymentIndicator, BrandGroup, CardCaptureCapability, CardGroup,
        CardOnFileSchedule, CardType, CitMitFramework, CommonGroup, CreditRequest,
        CustomerInfoGroup, CvvIndicator, DatawireClientId, DatawirePayload, DatawireRequest,
        DatawireTransaction, DigitalWalletIndicator, DigitalWalletProgram, DiscoverAuthIndicator,
        DiscoverAuthenticationType, DiscoverGroup, EcommerceGroup, EcommerceIndicator,
        GmfCreditRequest, GmfReversalRequest, IncrementalAci, MarketSpecificData,
        MastercardAuthIndicator, MastercardFinalAuth, MastercardGroup, MerchantOverrideGroup,
        OriginalAuthorizationGroup, PaymentType, PosConditionCode, PosEntryMode, ProgramProtocol,
        RefundType, ReversalIndicator, ReversalRequest, SecureTransactionGroup, StoredCredential,
        TerminalCategory, TerminalEntryCapability, TerminalLocation, TokenGroup,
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
pub type RapidconnectCaptureResponse = DatawireResponse;
pub type RapidconnectIncrementalAuthorizationResponse = DatawireResponse;
pub type RapidconnectRefundResponse = DatawireResponse;
pub type RapidconnectRepeatPaymentResponse = DatawireResponse;
pub type RapidconnectSetupMandateResponse = DatawireResponse;
pub type RapidconnectVoidResponse = DatawireResponse;
pub type RapidconnectVoidPostCaptureResponse = DatawireResponse;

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

/// Optional per-transaction overrides of Fiserv's merchant record.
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
                    context: error_context("connector_config is not a Rapid Connect configuration"),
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

// MOTO is not implemented, whether set on the terminal or on the payment.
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
const CARDHOLDER_NAME_PART: FieldFormat = FieldFormat {
    field_name: "cardholder name",
    length: 1..=35,
    allowed: any_character,
    rule: "at most 35 characters for each of the first, middle and last names",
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
// TRANSACTION IDENTIFIERS: RefNum, STAN, timestamps, ClientRef
// =============================================================================

/// RefNum and OrderNum are the payment's reference id, unchanged.
pub(super) struct ReferenceNumber(pub(super) String);

impl TryFrom<&str> for ReferenceNumber {
    type Error = Report<IntegrationError>;

    fn try_from(reference_id: &str) -> Result<Self, Self::Error> {
        REFERENCE_ID.checked(reference_id.to_owned()).map(Self)
    }
}

/// A random 6-digit STAN on every flow.
pub(super) struct Stan(pub(super) String);

impl Stan {
    /// STAN is 000001-999999.
    const MAX: u32 = 999_999;

    pub(super) fn random() -> Self {
        let mut bytes = [0u8; 4];
        let random = domain_types::utils::generate_random_bytes(bytes.len());
        bytes.copy_from_slice(&random);
        Self(format!("{:06}", u32::from_be_bytes(bytes) % Self::MAX + 1))
    }
}

/// UMF 1.1.5: amounts are "Nn", at least one major digit plus the minor digits (USD 0.00 is "000").
pub(super) fn wire_amount(money: &Money) -> Result<String, Report<IntegrationError>> {
    let minor_digits = money
        .currency()
        .number_of_digits_after_decimal_point()
        .change_context(IntegrationError::InvalidDataFormat {
            field_name: "currency",
            context: error_context("the currency has no known number of minor digits"),
        })?;
    let minor_units = RapidconnectAmountConvertor::convert(money)?.to_string();
    let width = usize::from(minor_digits) + 1;
    AMOUNT.checked(format!("{minor_units:0>width$}"))
}

/// One UTC timestamp for both fields; follow-ups replay the echoed values.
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
// PAYMENT SOURCE: card, decrypted Apple Pay, decrypted Google Pay
// =============================================================================

#[derive(Debug, Clone, Copy)]
pub(super) enum WalletNetwork {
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

/// Where the customer paid with the wallet: in a mobile app or on a website.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WalletChannel {
    InApp,
    /// Also used when the client sent no platform.
    #[default]
    Web,
}

impl From<Option<ClientPlatform>> for WalletChannel {
    fn from(platform: Option<ClientPlatform>) -> Self {
        match platform {
            Some(ClientPlatform::Ios | ClientPlatform::Android) => Self::InApp,
            Some(ClientPlatform::Web) | None => Self::Web,
        }
    }
}

impl WalletNetwork {
    /// UMF 3.1.36: a Discover in-app wallet sends 820, Amex wallets 080, the rest keyed entry.
    pub(super) fn pos_entry_mode(self, channel: WalletChannel) -> PosEntryMode {
        match (self, channel) {
            (Self::Discover, WalletChannel::InApp) => PosEntryMode::DiscoverInApp,
            (Self::Amex, _) => PosEntryMode::AmexDigitalWallet,
            (Self::Visa | Self::Mastercard | Self::Jcb | Self::Discover, _) => {
                PosEntryMode::ManualKeyEntry
            }
        }
    }

    /// UMF 3.1.16: Visa/Mastercard wallets are customer-present ecommerce, Discover in-app is 09, the rest 00.
    pub(super) fn terminal_category(self, channel: WalletChannel) -> TerminalCategory {
        match (self, channel) {
            (Self::Visa | Self::Mastercard, _) => TerminalCategory::EcommerceCustomerPresent,
            (Self::Discover, WalletChannel::InApp) => TerminalCategory::MobilePos,
            (Self::Amex | Self::Jcb | Self::Discover, _) => TerminalCategory::Unspecified,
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

/// Card number and expiry are absent when a follow-up only has additional_payment_data.
struct CardPayment {
    card_type: CardType,
    account_number: Option<Secret<String>>,
    expiry_date: Option<Secret<String>>,
    cvv: Option<Secret<String>>,
}

/// The cryptogram is read only by Authorize; the vault drops it after first use.
struct WalletPayment {
    program: DigitalWalletProgram,
    network: WalletNetwork,
    account_number: Option<Secret<String>>,
    expiry_date: Option<Secret<String>>,
    cryptogram: Option<Secret<String>>,
    eci: Option<String>,
    channel: WalletChannel,
}

/// A network token the merchant holds (Visa VTS, Mastercard MDES, ...); it carries no wallet fields.
struct NetworkTokenPayment {
    network: WalletNetwork,
    account_number: Option<Secret<String>>,
    expiry_date: Option<Secret<String>>,
    cryptogram: Option<Secret<String>>,
    eci: Option<String>,
}

enum PaymentSource {
    Card(CardPayment),
    Wallet(WalletPayment),
    NetworkToken(NetworkTokenPayment),
}

impl<T: PaymentMethodDataTypes> TryFrom<&PaymentMethodData<T>> for PaymentSource {
    type Error = Report<IntegrationError>;

    fn try_from(payment_method: &PaymentMethodData<T>) -> Result<Self, Self::Error> {
        match payment_method {
            PaymentMethodData::Card(card) => Ok(Self::Card(CardPayment {
                card_type: domain_types::utils::get_card_issuer(card.card_number.peek())
                    .and_then(CardType::try_from)?,
                account_number: Some(Secret::new(card.card_number.peek().to_string())),
                expiry_date: Some(card.get_expiry_date_as_yyyymm("")),
                // CVV only when the payment has one.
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
                        account_number: Some(Secret::new(
                            decrypted.application_primary_account_number.get_card_no(),
                        )),
                        expiry_date: Some(decrypted.get_expiry_date_as_yyyymm("")),
                        cryptogram: Some(decrypted.payment_data.online_payment_cryptogram.clone())
                            .filter(|cryptogram| !cryptogram.peek().is_empty()),
                        eci: decrypted.payment_data.eci_indicator.clone(),
                        channel: WalletChannel::default(),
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
                        account_number: Some(Secret::new(
                            decrypted.application_primary_account_number.get_card_no(),
                        )),
                        expiry_date: Some(decrypted.get_expiry_date_as_yyyymm("").change_context(
                            IntegrationError::InvalidDataFormat {
                                field_name: "payment_method_data.wallet.google_pay.card_exp",
                                context: error_context("the decrypted Google Pay expiry month or year is not a valid date"),
                            },
                        )?),
                        cryptogram: decrypted.cryptogram.clone(),
                        eci: decrypted.eci_indicator.clone(),
                        channel: WalletChannel::default(),
                    })),
                    GpayTokenizationData::Encrypted(_) => {
                        Err(not_supported("Encrypted Google Pay tokens".to_string()))
                    }
                }
            }
            PaymentMethodData::NetworkToken(token) => {
                Ok(Self::NetworkToken(NetworkTokenPayment::try_from(token)?))
            }
            _ => Err(not_supported("This payment method".to_string())),
        }
    }
}

impl TryFrom<&NetworkTokenData> for NetworkTokenPayment {
    type Error = Report<IntegrationError>;

    fn try_from(token: &NetworkTokenData) -> Result<Self, Self::Error> {
        // The network Hyperswitch sent, else the token BIN's (token BINs belong to the network).
        let network = match token.card_network.clone() {
            Some(network) => WalletNetwork::try_from(network)?,
            None => token
                .get_card_issuer()
                .and_then(CardType::try_from)
                .and_then(WalletNetwork::try_from)?,
        };
        Ok(Self {
            network,
            account_number: Some(Secret::new(token.token_number.peek().to_string())),
            expiry_date: Some(Secret::new(format!(
                "{}{:0>2}",
                token.get_expiry_year_4_digit().peek(),
                token.token_exp_month.peek()
            ))),
            cryptogram: token
                .token_cryptogram
                .clone()
                .filter(|cryptogram| !cryptogram.peek().is_empty()),
            eci: token.eci.clone(),
        })
    }
}

impl NetworkTokenPayment {
    /// Authorize needs the token cryptogram (UMF 29.1: e-commerce tokens carry the Secure Transaction Group).
    fn required_cryptogram(&self) -> Result<Secret<String>, Report<IntegrationError>> {
        self.cryptogram.clone().ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "payment_method_data.network_token.token_cryptogram",
                context: error_context(
                    "rapidconnect needs the token cryptogram to authorize a network token"
                ),
            })
        })
    }
}

/// ECI the wallet returns when the cardholder was fully authenticated.
const ECI_FULLY_AUTHENTICATED: &str = "05";

impl WalletNetwork {
    /// EcommTxnInd of a payment token (wallet DPAN or network token) from its ECI.
    fn token_ecommerce_indicator(self, eci: Option<&str>) -> EcommerceIndicator {
        match self {
            Self::Visa | Self::Discover | Self::Jcb => match eci {
                Some(ECI_FULLY_AUTHENTICATED) => EcommerceIndicator::Secure,
                _ => EcommerceIndicator::ChannelEncrypted,
            },
            Self::Mastercard => EcommerceIndicator::MastercardDigitalEnablement,
            Self::Amex => EcommerceIndicator::AmexDigitalWallet,
        }
    }

    /// UMF 19.2.12 table: where each network carries a payment token cryptogram; Amex uses Token Block A.
    fn token_secure_transaction_group(
        self,
        cryptogram: Secret<String>,
    ) -> Option<SecureTransactionGroup> {
        match self {
            Self::Visa => Some(SecureTransactionGroup {
                visa_cryptogram: Some(cryptogram),
                ..Default::default()
            }),
            Self::Mastercard => Some(SecureTransactionGroup {
                ucaf_collection: Some(WireValue::Sent(UcafCollection::FullyAuthenticated)),
                token_cryptogram: Some(cryptogram),
                ..Default::default()
            }),
            Self::Discover | Self::Jcb => Some(SecureTransactionGroup {
                discover_authentication_type: Some(DiscoverAuthenticationType::InAppCryptogram),
                discover_cryptogram: Some(cryptogram),
                ..Default::default()
            }),
            Self::Amex => None,
        }
    }
}

impl PaymentSource {
    /// Sets where a wallet payment was made; a card or network token is unchanged.
    fn with_channel(self, channel: WalletChannel) -> Self {
        match self {
            Self::Wallet(wallet) => Self::Wallet(WalletPayment { channel, ..wallet }),
            other @ (Self::Card(_) | Self::NetworkToken(_)) => other,
        }
    }

    fn wallet_channel(&self) -> Option<WalletChannel> {
        match self {
            Self::Wallet(wallet) => Some(wallet.channel),
            Self::Card(_) | Self::NetworkToken(_) => None,
        }
    }

    fn card_type(&self) -> CardType {
        match self {
            Self::Card(card) => card.card_type,
            Self::Wallet(wallet) => wallet.network.into(),
            Self::NetworkToken(token) => token.network.into(),
        }
    }

    fn pos_entry_mode(&self) -> PosEntryMode {
        match self {
            Self::Card(_) => PosEntryMode::ManualKeyEntry,
            Self::Wallet(wallet) => wallet.network.pos_entry_mode(wallet.channel),
            // UMF 3.1.14: Amex tokens with the Tokenization Group send 08; others are keyed.
            Self::NetworkToken(token) => token.network.pos_entry_mode(WalletChannel::Web),
        }
    }

    fn terminal_category(&self) -> TerminalCategory {
        match self {
            Self::Card(_) | Self::NetworkToken(_) => TerminalCategory::Unspecified,
            Self::Wallet(wallet) => wallet.network.terminal_category(wallet.channel),
        }
    }

    fn ecommerce_indicator(&self) -> EcommerceIndicator {
        match self {
            Self::Card(_) => EcommerceIndicator::ChannelEncrypted,
            Self::Wallet(wallet) => wallet
                .network
                .token_ecommerce_indicator(wallet.eci.as_deref()),
            Self::NetworkToken(token) => token
                .network
                .token_ecommerce_indicator(token.eci.as_deref()),
        }
    }

    /// UMF 3.1.34: Passthru marks a digital wallet's token, never a merchant network token.
    fn digital_wallet_indicator(&self) -> Option<DigitalWalletIndicator> {
        match self {
            Self::Wallet(WalletPayment {
                network: WalletNetwork::Visa,
                ..
            }) => Some(DigitalWalletIndicator::PassThrough),
            Self::Card(_) | Self::Wallet(_) | Self::NetworkToken(_) => None,
        }
    }

    fn digital_wallet_program(&self) -> Option<DigitalWalletProgram> {
        match self {
            Self::Wallet(wallet) => Some(wallet.program),
            Self::Card(_) | Self::NetworkToken(_) => None,
        }
    }

    fn card_group(&self) -> CardGroup {
        // Wallet and network tokens carry no CVV.
        let token_card_group = |account_number: &Option<Secret<String>>,
                                expiry_date: &Option<Secret<String>>,
                                network: WalletNetwork| CardGroup {
            account_number: account_number.clone(),
            expiry_date: expiry_date.clone(),
            card_type: network.into(),
            avs_result: None,
            cvv_indicator: None,
            cvv: None,
            cvv_result: None,
        };
        match self {
            Self::Card(card) => CardGroup {
                account_number: card.account_number.clone(),
                expiry_date: card.expiry_date.clone(),
                card_type: card.card_type,
                avs_result: None,
                cvv_indicator: card.cvv.as_ref().map(|_| CvvIndicator::Provided),
                cvv: card.cvv.clone(),
                cvv_result: None,
            },
            Self::Wallet(wallet) => {
                token_card_group(&wallet.account_number, &wallet.expiry_date, wallet.network)
            }
            Self::NetworkToken(token) => {
                token_card_group(&token.account_number, &token.expiry_date, token.network)
            }
        }
    }

    /// Amex wallets and network tokens send their cryptogram as Token Block A.
    fn token_group(&self) -> Result<Option<TokenGroup>, Report<IntegrationError>> {
        match self {
            Self::Wallet(
                wallet @ WalletPayment {
                    network: WalletNetwork::Amex,
                    ..
                },
            ) => Ok(Some(TokenGroup {
                token_block_a: wallet.required_cryptogram()?,
            })),
            Self::NetworkToken(
                token @ NetworkTokenPayment {
                    network: WalletNetwork::Amex,
                    ..
                },
            ) => Ok(Some(TokenGroup {
                token_block_a: token.required_cryptogram()?,
            })),
            Self::Card(_) | Self::Wallet(_) | Self::NetworkToken(_) => Ok(None),
        }
    }

    fn secure_transaction_group(
        &self,
    ) -> Result<Option<SecureTransactionGroup>, Report<IntegrationError>> {
        match self {
            Self::Card(_) => Ok(None),
            Self::Wallet(wallet) => Ok(wallet
                .network
                .token_secure_transaction_group(wallet.required_cryptogram()?)),
            Self::NetworkToken(token) => Ok(token
                .network
                .token_secure_transaction_group(token.required_cryptogram()?)),
        }
    }

    fn expiry_date(&self) -> Option<&Secret<String>> {
        match self {
            Self::Card(card) => card.expiry_date.as_ref(),
            Self::Wallet(wallet) => wallet.expiry_date.as_ref(),
            Self::NetworkToken(token) => token.expiry_date.as_ref(),
        }
    }
}

impl WalletPayment {
    /// Authorize needs the wallet cryptogram on every network.
    fn required_cryptogram(&self) -> Result<Secret<String>, Report<IntegrationError>> {
        let field_name = match self.program {
            DigitalWalletProgram::ApplePay => {
                "payment_method_data.wallet.apple_pay.payment_data.online_payment_cryptogram"
            }
            DigitalWalletProgram::GooglePay => "payment_method_data.wallet.google_pay.cryptogram",
        };
        self.cryptogram.clone().ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name,
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "rapidconnect needs a cryptogram wallet token".to_string(),
                    ),
                    ..Default::default()
                },
            })
        })
    }
}

// =============================================================================
// EXTERNAL 3DS: the authentication result Hyperswitch passes on Authorize and SetupMandate
// =============================================================================

/// ECIs of Visa, Amex, Discover, Diners and JCB.
const ECI_AUTHENTICATED: &str = "05";
const ECI_ATTEMPTED: &str = "06";
/// Mastercard numbers its ECIs differently.
const MASTERCARD_ECI_AUTHENTICATED: &str = "02";
const MASTERCARD_ECI_ATTEMPTED: &str = "01";

/// How far 3DS authenticated the cardholder, read from the ECI.
#[derive(Debug, Clone, Copy)]
enum AuthenticationLevel {
    Authenticated,
    Attempted,
}

impl AuthenticationLevel {
    /// Any other ECI means 3DS did not authenticate, so the payment goes as plain e-commerce.
    fn from_eci(card_type: CardType, eci: &str) -> Option<Self> {
        let eci = format!("{eci:0>2}");
        match (card_type, eci.as_str()) {
            (CardType::MasterCard, MASTERCARD_ECI_AUTHENTICATED) => Some(Self::Authenticated),
            (CardType::MasterCard, MASTERCARD_ECI_ATTEMPTED) => Some(Self::Attempted),
            (CardType::MasterCard, _) => None,
            (_, ECI_AUTHENTICATED) => Some(Self::Authenticated),
            (_, ECI_ATTEMPTED) => Some(Self::Attempted),
            (_, _) => None,
        }
    }

    /// UMF 19.1.1: 01 fully authenticated, 02 attempted.
    fn ecommerce_indicator(self) -> EcommerceIndicator {
        match self {
            Self::Authenticated => EcommerceIndicator::Secure,
            Self::Attempted => EcommerceIndicator::Attempted,
        }
    }

    /// UMF 19.2.7: 2 with a fully authenticated AAV, 1 with an attempted one.
    fn ucaf_collection(self) -> UcafCollection {
        match self {
            Self::Authenticated => UcafCollection::FullyAuthenticated,
            Self::Attempted => UcafCollection::Attempted,
        }
    }
}

const VISA_AMEX_CAVV: FieldFormat = FieldFormat {
    field_name: "authentication_data.cavv",
    length: 28..=28,
    allowed: is_base64_character,
    rule: "28 base64 characters",
};
const MASTERCARD_AAV: FieldFormat = FieldFormat {
    field_name: "authentication_data.cavv",
    length: 28..=32,
    allowed: any_character,
    rule: "28-32 characters for a Mastercard AAV",
};
const DISCOVER_CAVV_SHORT: FieldFormat = FieldFormat {
    field_name: "authentication_data.cavv",
    length: 28..=28,
    allowed: is_base64_character,
    rule: "28 or 56 base64 characters for Discover",
};
const DISCOVER_CAVV_LONG: FieldFormat = FieldFormat {
    length: 56..=56,
    ..DISCOVER_CAVV_SHORT
};
const DIRECTORY_SERVER_TRANSACTION_ID: FieldFormat = FieldFormat {
    field_name: "authentication_data.ds_trans_id",
    length: 1..=36,
    allowed: any_character,
    rule: "1-36 characters",
};

fn is_base64_character(c: &char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=')
}

impl CardType {
    /// UMF 19.2.2, 19.2.5, 19.2.8, 19.2.10: each network's 3DS cryptogram format.
    fn checked_cavv(
        self,
        cavv: Secret<String>,
    ) -> Result<Secret<String>, Report<IntegrationError>> {
        match self {
            Self::Visa | Self::Amex => VISA_AMEX_CAVV.checked_secret(cavv),
            Self::MasterCard => MASTERCARD_AAV.checked_secret(cavv),
            Self::Discover | Self::Diners | Self::Jcb => DISCOVER_CAVV_SHORT
                .checked_secret(cavv.clone())
                .or_else(|_| DISCOVER_CAVV_LONG.checked_secret(cavv)),
        }
    }
}

/// UMF 19.2.14: the EMV 3DS version Mastercard needs as ProgramProtocol.
fn program_protocol(version: &SemanticVersion) -> Option<ProgramProtocol> {
    match (version.get_major(), version.get_minor()) {
        (1, _) | (2, 0) | (2, 1) => Some(ProgramProtocol::Version2_1),
        (2, 2) => Some(ProgramProtocol::Version2_2),
        (2, 3) => Some(ProgramProtocol::Version2_3),
        (2, 4) => Some(ProgramProtocol::Version2_4),
        (2, 5) => Some(ProgramProtocol::Version2_5),
        (2, 6) => Some(ProgramProtocol::Version2_6),
        (2, 7) => Some(ProgramProtocol::Version2_7),
        (2, 8) => Some(ProgramProtocol::Version2_8),
        (2, 9) => Some(ProgramProtocol::Version2_9),
        _ => None,
    }
}

/// An external 3DS result as Rapid Connect fields (UMF 19.1.1, 19.2.x).
#[derive(Debug, Clone)]
struct ExternalAuthentication {
    card_type: CardType,
    level: AuthenticationLevel,
    cavv: Secret<String>,
    /// Mastercard only.
    program_protocol: Option<ProgramProtocol>,
    /// Mastercard only, and only with ProgramProtocol (UMF 19.2.15).
    directory_server_transaction_id: Option<String>,
}

/// The 3DS result and the card brand it was done for.
struct ThreeDsResult<'a> {
    card_type: CardType,
    data: &'a AuthenticationData,
}

impl TryFrom<ThreeDsResult<'_>> for Option<ExternalAuthentication> {
    type Error = Report<IntegrationError>;

    fn try_from(input: ThreeDsResult<'_>) -> Result<Self, Self::Error> {
        let eci = input.data.eci.as_deref().ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "authentication_data.eci",
                context: error_context("rapidconnect needs the ECI to send a 3DS result"),
            })
        })?;
        match AuthenticationLevel::from_eci(input.card_type, eci) {
            None => Ok(None),
            Some(level) => {
                let cavv = input.data.cavv.clone().ok_or_else(|| {
                    error_stack::report!(IntegrationError::MissingRequiredField {
                        field_name: "authentication_data.cavv",
                        context: error_context(
                            "UMF 19.2: an authenticated or attempted 3DS payment must send its cryptogram",
                        ),
                    })
                })?;
                let program_protocol = match input.card_type {
                    CardType::MasterCard => input
                        .data
                        .message_version
                        .as_ref()
                        .and_then(program_protocol),
                    CardType::Visa
                    | CardType::Amex
                    | CardType::Discover
                    | CardType::Diners
                    | CardType::Jcb => None,
                };
                let directory_server_transaction_id = program_protocol
                    .and(input.data.ds_trans_id.clone())
                    .map(|id| DIRECTORY_SERVER_TRANSACTION_ID.checked(id))
                    .transpose()?;
                Ok(Some(ExternalAuthentication {
                    card_type: input.card_type,
                    level,
                    cavv: input.card_type.checked_cavv(cavv)?,
                    program_protocol,
                    directory_server_transaction_id,
                }))
            }
        }
    }
}

impl ExternalAuthentication {
    fn ecommerce_indicator(&self) -> EcommerceIndicator {
        self.level.ecommerce_indicator()
    }

    /// The UCAFCollectInd a Mastercard 3DS payment sends.
    fn ucaf_collection(&self) -> Option<UcafCollection> {
        match self.card_type {
            CardType::MasterCard => Some(self.level.ucaf_collection()),
            CardType::Visa
            | CardType::Amex
            | CardType::Discover
            | CardType::Diners
            | CardType::Jcb => None,
        }
    }

    /// UMF 19.2.12 table: the 3DS cryptogram, plus the network token's cryptogram when there is one.
    fn secure_transaction_group(
        &self,
        token_cryptogram: Option<Secret<String>>,
    ) -> SecureTransactionGroup {
        let cavv = Some(self.cavv.clone());
        match self.card_type {
            CardType::Visa => SecureTransactionGroup {
                visa_cryptogram: cavv,
                token_cryptogram,
                ..Default::default()
            },
            CardType::MasterCard => SecureTransactionGroup {
                ucaf_collection: self.ucaf_collection().map(WireValue::Sent),
                mastercard_cryptogram: cavv,
                token_cryptogram,
                program_protocol: self.program_protocol,
                directory_server_transaction_id: self.directory_server_transaction_id.clone(),
                ..Default::default()
            },
            // An Amex token cryptogram goes in Token Block A, not TknAVD.
            CardType::Amex => SecureTransactionGroup {
                amex_cryptogram: cavv,
                ..Default::default()
            },
            CardType::Discover | CardType::Diners | CardType::Jcb => SecureTransactionGroup {
                discover_authentication_type: Some(match token_cryptogram {
                    Some(_) => DiscoverAuthenticationType::MultiForm,
                    None => DiscoverAuthenticationType::ProtectBuy,
                }),
                discover_cryptogram: cavv,
                token_cryptogram,
                ..Default::default()
            },
        }
    }

    /// UMF 19.2.8, 19.2.14, 19.2.15: a Mastercard Completion repeats the 3DS values its Authorization sent.
    fn completion_secure_transaction_group(&self) -> Option<SecureTransactionGroup> {
        match self.card_type {
            CardType::MasterCard => Some(SecureTransactionGroup {
                ucaf_collection: self.ucaf_collection().map(WireValue::Sent),
                mastercard_cryptogram: Some(self.cavv.clone()),
                program_protocol: self.program_protocol,
                directory_server_transaction_id: self.directory_server_transaction_id.clone(),
                ..Default::default()
            }),
            // Like D34 for wallets: Discover repeats the authentication type, without the cryptogram.
            CardType::Discover | CardType::Diners | CardType::Jcb => Some(SecureTransactionGroup {
                discover_authentication_type: Some(DiscoverAuthenticationType::ProtectBuy),
                ..Default::default()
            }),
            CardType::Visa | CardType::Amex => None,
        }
    }
}

impl PaymentSource {
    /// The external 3DS result for a card or network token; wallets carry their own cryptogram and ignore it.
    fn external_authentication(
        &self,
        data: Option<&AuthenticationData>,
    ) -> Result<Option<ExternalAuthentication>, Report<IntegrationError>> {
        match (self, data) {
            (Self::Card(_) | Self::NetworkToken(_), Some(data)) => {
                Option::<ExternalAuthentication>::try_from(ThreeDsResult {
                    card_type: self.card_type(),
                    data,
                })
            }
            (Self::Wallet(_), _) | (_, None) => Ok(None),
        }
    }

    /// The network token cryptogram sent next to a 3DS cryptogram; Amex sends it in Token Block A.
    fn three_ds_token_cryptogram(
        &self,
    ) -> Result<Option<Secret<String>>, Report<IntegrationError>> {
        match self {
            Self::NetworkToken(
                token @ NetworkTokenPayment {
                    network:
                        WalletNetwork::Visa
                        | WalletNetwork::Mastercard
                        | WalletNetwork::Discover
                        | WalletNetwork::Jcb,
                    ..
                },
            ) => token.required_cryptogram().map(Some),
            Self::Card(_) | Self::Wallet(_) | Self::NetworkToken(_) => Ok(None),
        }
    }
}

/// What an Authorize or SetupMandate sends that depends on the payment source and any 3DS result.
struct CardholderAuthentication<'a> {
    source: &'a PaymentSource,
    authentication: Option<&'a ExternalAuthentication>,
}

impl CardholderAuthentication<'_> {
    fn ecommerce_indicator(&self) -> EcommerceIndicator {
        match self.authentication {
            Some(authentication) => authentication.ecommerce_indicator(),
            None => self.source.ecommerce_indicator(),
        }
    }

    fn secure_transaction_group(
        &self,
    ) -> Result<Option<SecureTransactionGroup>, Report<IntegrationError>> {
        match self.authentication {
            Some(authentication) => Ok(Some(
                authentication.secure_transaction_group(self.source.three_ds_token_cryptogram()?),
            )),
            None => self.source.secure_transaction_group(),
        }
    }

    /// The UCAFCollectInd kept for follow-ups: only a Mastercard 3DS payment's.
    fn sent_ucaf_collection(&self) -> Option<UcafCollection> {
        self.authentication
            .and_then(ExternalAuthentication::ucaf_collection)
    }
}

// =============================================================================
// FOLLOW-UP PAYMENT METHOD: payment_method, else additional_payment_data
// =============================================================================

impl TryFrom<CardNetwork> for CardType {
    type Error = Report<IntegrationError>;

    fn try_from(network: CardNetwork) -> Result<Self, Self::Error> {
        match network {
            CardNetwork::Visa => Ok(Self::Visa),
            CardNetwork::Mastercard => Ok(Self::MasterCard),
            CardNetwork::AmericanExpress => Ok(Self::Amex),
            CardNetwork::Discover => Ok(Self::Discover),
            CardNetwork::DinersClub => Ok(Self::Diners),
            CardNetwork::JCB => Ok(Self::Jcb),
            other => Err(not_supported(format!("Card network {other}"))),
        }
    }
}

impl TryFrom<CardNetwork> for WalletNetwork {
    type Error = Report<IntegrationError>;

    fn try_from(network: CardNetwork) -> Result<Self, Self::Error> {
        match network {
            CardNetwork::Visa => Ok(Self::Visa),
            CardNetwork::Mastercard => Ok(Self::Mastercard),
            CardNetwork::AmericanExpress => Ok(Self::Amex),
            CardNetwork::Discover => Ok(Self::Discover),
            CardNetwork::JCB => Ok(Self::Jcb),
            other => Err(not_supported(format!("Wallet card network {other}"))),
        }
    }
}

const ADDITIONAL_CARD_NETWORK: &str = "additional_payment_data.card_network";

/// The card network saved from the original payment.
pub(super) fn saved_card_network(
    card_info: Option<&AdditionalCardInfo>,
) -> Result<CardNetwork, Report<IntegrationError>> {
    let network = card_info
        .and_then(|info| info.card_network.as_deref())
        .ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: ADDITIONAL_CARD_NETWORK,
                context: error_context(
                    "the original payment's card network is needed to build the follow-up"
                ),
            })
        })?;
    network
        .parse::<CardNetwork>()
        .change_context(IntegrationError::InvalidDataFormat {
            field_name: ADDITIONAL_CARD_NETWORK,
            context: error_context(
                "the original payment's card network is not a known card network",
            ),
        })
}

/// Saved expiry as YYYYMM; a two-digit year is in the 2000s.
pub(super) fn saved_expiry_date(
    card_info: Option<&AdditionalCardInfo>,
) -> Result<Option<Secret<String>>, Report<IntegrationError>> {
    let invalid = |field_name: &'static str| {
        error_stack::report!(IntegrationError::InvalidDataFormat {
            field_name,
            context: error_context(
                "the saved expiry needs a month of 1-12 and a 2- or 4-digit year"
            ),
        })
    };
    let Some((month, year)) = card_info.and_then(|info| {
        info.card_exp_month
            .as_ref()
            .zip(info.card_exp_year.as_ref())
    }) else {
        return Ok(None);
    };
    let month = month
        .peek()
        .parse::<u8>()
        .ok()
        .filter(|month| (1..=12).contains(month))
        .ok_or_else(|| invalid("additional_payment_data.card_exp_month"))?;
    let year = year.peek();
    let year = match (year.len(), year.chars().all(|c| c.is_ascii_digit())) {
        (2, true) => format!("20{year}"),
        (4, true) => year.clone(),
        _ => return Err(invalid("additional_payment_data.card_exp_year")),
    };
    Ok(Some(Secret::new(format!("{year}{month:02}"))))
}

/// Card details saved from the original payment, for a card or a wallet.
fn saved_card_info(saved: &AdditionalPaymentData) -> Option<&AdditionalCardInfo> {
    match saved {
        AdditionalPaymentData::Card(info) => Some(info),
        AdditionalPaymentData::Wallet(WalletAdditionalData::ApplePay(apple_pay)) => {
            apple_pay.card_info.as_ref()
        }
        AdditionalPaymentData::Wallet(WalletAdditionalData::GooglePay(google_pay)) => {
            google_pay.card_info.as_ref()
        }
    }
}

impl TryFrom<&AdditionalPaymentData> for PaymentSource {
    type Error = Report<IntegrationError>;

    fn try_from(saved: &AdditionalPaymentData) -> Result<Self, Self::Error> {
        let card_info = saved_card_info(saved);
        let network = saved_card_network(card_info)?;
        let expiry_date = saved_expiry_date(card_info)?;
        let wallet = |program: DigitalWalletProgram| -> Result<Self, Self::Error> {
            Ok(Self::Wallet(WalletPayment {
                program,
                network: WalletNetwork::try_from(network.clone())?,
                account_number: None,
                expiry_date: expiry_date.clone(),
                cryptogram: None,
                eci: None,
                channel: WalletChannel::default(),
            }))
        };
        match saved {
            AdditionalPaymentData::Card(_) => Ok(Self::Card(CardPayment {
                card_type: CardType::try_from(network.clone())?,
                account_number: None,
                expiry_date: expiry_date.clone(),
                cvv: None,
            })),
            AdditionalPaymentData::Wallet(WalletAdditionalData::ApplePay(_)) => {
                wallet(DigitalWalletProgram::ApplePay)
            }
            AdditionalPaymentData::Wallet(WalletAdditionalData::GooglePay(_)) => {
                wallet(DigitalWalletProgram::GooglePay)
            }
        }
    }
}

/// What a follow-up knows about the payment method.
struct FollowUpPaymentMethod<'a> {
    payment_method: Option<&'a PaymentMethodData<DefaultPCIHolder>>,
    saved: Option<&'a AdditionalPaymentData>,
}

impl TryFrom<FollowUpPaymentMethod<'_>> for PaymentSource {
    type Error = Report<IntegrationError>;

    fn try_from(follow_up: FollowUpPaymentMethod<'_>) -> Result<Self, Self::Error> {
        match (follow_up.payment_method, follow_up.saved) {
            (Some(payment_method), _) => Self::try_from(payment_method),
            (None, Some(saved)) => Self::try_from(saved),
            (None, None) => Err(error_stack::report!(
                IntegrationError::MissingRequiredField {
                    field_name: "payment_method or additional_payment_data",
                    context: error_context(
                        "the follow-up needs the card or the original payment's saved card details"
                    ),
                }
            )),
        }
    }
}

// =============================================================================
// AUTHORIZATION KIND AND CARD-BRAND GROUP
// =============================================================================

/// The message an Authorize or a SetupMandate sends.
#[derive(Debug, Clone, Copy)]
enum AuthorizationKind {
    /// Captured later by a Completion.
    Authorization,
    /// Authorized and captured in one message.
    Sale,
    /// SetupMandate's $0 card check.
    Verification,
}

// Manual capture sends an Authorization (captured later); automatic capture sends a Sale.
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
            AuthorizationKind::Verification => Self::Verification,
        }
    }
}

impl AuthorizationKind {
    /// UMF 15.1.10: follow-ups keep the flag of the Authorization they settle; the matrix has none on a Verification.
    fn mastercard_final_auth(self) -> Option<MastercardFinalAuth> {
        match self {
            Self::Authorization => Some(MastercardFinalAuth::PreAuthorization),
            Self::Sale => Some(MastercardFinalAuth::Final),
            Self::Verification => None,
        }
    }
}

/// Recurring, Subscription and Installment plans are scheduled; any other or unknown category is not.
impl From<Option<MitCategory>> for CardOnFileSchedule {
    fn from(category: Option<MitCategory>) -> Self {
        match category {
            Some(MitCategory::Recurring | MitCategory::Subscription | MitCategory::Installment) => {
                Self::Scheduled
            }
            Some(MitCategory::Unscheduled | MitCategory::Resubmission) | None => Self::Unscheduled,
        }
    }
}

/// The merchant-initiated plan behind mit_category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MerchantInitiatedPlan {
    Unscheduled,
    Recurring,
    Subscription,
    Installment,
}

impl TryFrom<Option<MitCategory>> for MerchantInitiatedPlan {
    type Error = Report<IntegrationError>;

    fn try_from(category: Option<MitCategory>) -> Result<Self, Self::Error> {
        match category {
            None | Some(MitCategory::Unscheduled) => Ok(Self::Unscheduled),
            Some(MitCategory::Recurring) => Ok(Self::Recurring),
            Some(MitCategory::Subscription) => Ok(Self::Subscription),
            Some(MitCategory::Installment) => Ok(Self::Installment),
            Some(MitCategory::Resubmission) => {
                Err(not_supported("MIT category Resubmission".to_string()))
            }
        }
    }
}

impl MerchantInitiatedPlan {
    fn schedule(self) -> CardOnFileSchedule {
        match self {
            Self::Unscheduled => CardOnFileSchedule::Unscheduled,
            Self::Recurring | Self::Subscription | Self::Installment => {
                CardOnFileSchedule::Scheduled
            }
        }
    }

    fn mastercard_framework(self) -> CitMitFramework {
        match self {
            Self::Unscheduled => CitMitFramework::UnscheduledCredentialOnFile,
            Self::Recurring => CitMitFramework::StandingOrder,
            Self::Subscription => CitMitFramework::Subscription,
            Self::Installment => CitMitFramework::Installment,
        }
    }

    /// UMF 11.1.1: mandatory on every MIT; Single, the only Unscheduled value, is Visa only.
    pub(super) fn bill_payment(self, card_type: CardType) -> Option<BillPaymentIndicator> {
        match (self, card_type) {
            (Self::Unscheduled, CardType::Visa) => Some(BillPaymentIndicator::Single),
            (
                Self::Unscheduled,
                CardType::MasterCard
                | CardType::Amex
                | CardType::Discover
                | CardType::Diners
                | CardType::Jcb,
            ) => None,
            (Self::Recurring | Self::Subscription, _) => Some(BillPaymentIndicator::Recurring),
            (Self::Installment, _) => Some(BillPaymentIndicator::Installment),
        }
    }
}

/// How a payment uses a stored credential.
#[derive(Debug, Clone, Copy)]
enum StoredCredentialUse {
    /// The customer is present and the card is stored for later.
    CustomerInitiatedSetup(CardOnFileSchedule),
    /// The merchant charges the stored card without the customer.
    MerchantInitiated(MerchantInitiatedPlan),
}

impl StoredCredentialUse {
    fn stored_credential(self) -> StoredCredential {
        match self {
            Self::CustomerInitiatedSetup(_) => StoredCredential::Initial,
            Self::MerchantInitiated(_) => StoredCredential::Subsequent,
        }
    }

    fn schedule(self) -> CardOnFileSchedule {
        match self {
            Self::CustomerInitiatedSetup(schedule) => schedule,
            Self::MerchantInitiated(plan) => plan.schedule(),
        }
    }

    /// UMF 3.1.37: TranInit goes with the stored-credential fields.
    fn transaction_initiation(self) -> TransactionInitiation {
        match self {
            Self::CustomerInitiatedSetup(_) => TransactionInitiation::Customer,
            Self::MerchantInitiated(_) => TransactionInitiation::Merchant,
        }
    }

    fn mastercard_framework(self) -> CitMitFramework {
        match self {
            Self::CustomerInitiatedSetup(_) => CitMitFramework::CredentialOnFileSetup,
            Self::MerchantInitiated(plan) => plan.mastercard_framework(),
        }
    }

    fn bill_payment(self, card_type: CardType) -> Option<BillPaymentIndicator> {
        match self {
            Self::CustomerInitiatedSetup(_) => None,
            Self::MerchantInitiated(plan) => plan.bill_payment(card_type),
        }
    }

    fn merchant_initiated_plan(self) -> Option<MerchantInitiatedPlan> {
        match self {
            Self::CustomerInitiatedSetup(_) => None,
            Self::MerchantInitiated(plan) => Some(plan),
        }
    }
}

/// The original payment a follow-up settles or reverses, as the request carries it.
struct OriginalPayment<'a> {
    network_transaction_id: Option<&'a String>,
    network_transaction_link_id: Option<&'a String>,
    additional_payment_data: Option<&'a AdditionalPaymentData>,
    off_session: bool,
    customer_initiated_mandate: bool,
    mit_category: Option<MitCategory>,
}

macro_rules! original_payment_from {
    ($($request:ty),+) => {$(
        impl<'a> From<&'a $request> for OriginalPayment<'a> {
            fn from(request: &'a $request) -> Self {
                Self {
                    network_transaction_id: request.original_payment_network_transaction_id.as_ref(),
                    network_transaction_link_id: request.original_payment_network_transaction_link_id.as_ref(),
                    additional_payment_data: request.original_payment_additional_payment_data.as_ref(),
                    off_session: request.original_payment_off_session.unwrap_or(false),
                    // Follow-up requests carry no setup_mandate_details.
                    customer_initiated_mandate: is_customer_initiated_mandate(
                        request.original_payment_customer_acceptance.as_ref(),
                        None,
                        request.original_payment_setup_future_usage,
                    ),
                    mit_category: request.original_payment_mit_category.clone(),
                }
            }
        }
    )+};
}

original_payment_from!(
    PaymentsCaptureData,
    PaymentVoidData,
    PaymentsCancelPostCaptureData
);

impl OriginalPayment<'_> {
    /// How the original payment used a stored credential.
    fn stored_credential_use(
        &self,
    ) -> Result<Option<StoredCredentialUse>, Report<IntegrationError>> {
        match (self.off_session, self.customer_initiated_mandate) {
            (true, _) => MerchantInitiatedPlan::try_from(self.mit_category.clone())
                .map(|plan| Some(StoredCredentialUse::MerchantInitiated(plan))),
            (false, true) => Ok(Some(StoredCredentialUse::CustomerInitiatedSetup(
                CardOnFileSchedule::from(self.mit_category.clone()),
            ))),
            (false, false) => Ok(None),
        }
    }
}

/// The common-group fields a payment's source and stored-credential use decide.
struct PaymentProfile<'a> {
    source: &'a PaymentSource,
    stored_credential: Option<StoredCredentialUse>,
}

impl PaymentProfile<'_> {
    fn merchant_initiated_plan(&self) -> Option<MerchantInitiatedPlan> {
        self.stored_credential
            .and_then(StoredCredentialUse::merchant_initiated_plan)
    }

    fn pos_entry_mode(&self) -> PosEntryMode {
        match self.merchant_initiated_plan() {
            Some(_) => PosEntryMode::CredentialOnFile,
            None => self.source.pos_entry_mode(),
        }
    }

    /// Every MIT sends 04, the customer is not present.
    fn pos_condition_code(&self) -> PosConditionCode {
        match self.merchant_initiated_plan() {
            Some(_) => PosConditionCode::CardholderNotPresent,
            None => PosConditionCode::Ecommerce,
        }
    }

    fn terminal_category(&self) -> TerminalCategory {
        match self.merchant_initiated_plan() {
            Some(_) => TerminalCategory::Unspecified,
            None => self.source.terminal_category(),
        }
    }

    /// Passthru marks a wallet cryptogram, which an MIT never has.
    fn digital_wallet_indicator(&self) -> Option<DigitalWalletIndicator> {
        match self.merchant_initiated_plan() {
            Some(_) => None,
            None => self.source.digital_wallet_indicator(),
        }
    }

    fn transaction_initiation(&self) -> Option<TransactionInitiation> {
        self.stored_credential
            .map(StoredCredentialUse::transaction_initiation)
    }

    /// UMF 11.1.1: follow-ups repeat the value the payment sent.
    fn bill_payment_group(&self) -> Option<BillPaymentGroup> {
        self.stored_credential
            .and_then(|usage| usage.bill_payment(self.source.card_type()))
            .map(|indicator| BillPaymentGroup { indicator })
    }
}

/// The follow-up message being built; the UMF matrix differs between them.
#[derive(Debug, Clone, Copy)]
enum FollowUpMessage {
    Completion,
    Void,
    /// An Authorization raising the amount of an earlier one.
    IncrementalAuthorization,
}

/// Zero-filled MCAddData (UMF 15.1.9).
const MASTERCARD_ADDITIONAL_DATA_ZERO: &str = "0000000000000";

/// Whether an Authorization's amount may change, and whether it did (D68).
#[derive(Debug, Clone, Copy, Default)]
struct AmountAdjustment {
    /// EstAuth/PreAuth was sent: the Authorization may get incremental authorizations.
    estimated: bool,
    /// This message is an incremental authorization or follows one, so it sends ACI I.
    incremental: bool,
}

impl AmountAdjustment {
    /// UMF 3.1.37: TranInit is mandatory with ACI I; the merchant raises the amount.
    fn transaction_initiation(
        self,
        stored_credential: Option<TransactionInitiation>,
    ) -> Option<TransactionInitiation> {
        match (stored_credential, self.incremental) {
            (Some(initiation), _) => Some(initiation),
            (None, true) => Some(TransactionInitiation::Merchant),
            (None, false) => None,
        }
    }

    fn incremental_aci(self) -> Option<IncrementalAci> {
        self.incremental.then_some(IncrementalAci::Incremental)
    }
}

/// What a follow-up repeats from its Authorization (UMF "must be present in subsequent transactions").
struct OriginalAuthorizationValues<'a> {
    returned: &'a ReturnedValues,
    message: FollowUpMessage,
}

/// Inputs that decide the card-brand group, on the Authorize and on its follow-ups.
struct BrandGroupInput<'a> {
    card_type: CardType,
    /// The Authorize's message; follow-ups pass the one they settle.
    authorization_kind: AuthorizationKind,
    stored_credential: Option<StoredCredentialUse>,
    /// The NTID an MIT or a follow-up refers to.
    network_transaction_id: Option<String>,
    /// Follow-ups only.
    original: Option<OriginalAuthorizationValues<'a>>,
    amount_adjustment: AmountAdjustment,
}

impl BrandGroupInput<'_> {
    fn stored_credential(&self) -> Option<StoredCredential> {
        self.stored_credential
            .map(StoredCredentialUse::stored_credential)
    }

    fn card_on_file_schedule(&self) -> Option<CardOnFileSchedule> {
        self.stored_credential.map(StoredCredentialUse::schedule)
    }

    /// BillPayment market data goes with every bill payment indicator (Visa and Mastercard).
    fn market_data(&self) -> Option<MarketSpecificData> {
        self.stored_credential
            .and_then(|usage| usage.bill_payment(self.card_type))
            .map(|_| MarketSpecificData::BillPayment)
    }

    fn returned(&self) -> Option<&ReturnedValues> {
        self.original.as_ref().map(|original| original.returned)
    }

    fn message(&self) -> Option<FollowUpMessage> {
        self.original.as_ref().map(|original| original.message)
    }

    /// Staging: an incremental authorization takes no returned POS data (RE008).
    fn returned_pos_data(&self) -> Option<&ReturnedValues> {
        match self.message() {
            Some(FollowUpMessage::IncrementalAuthorization) => None,
            None | Some(FollowUpMessage::Completion | FollowUpMessage::Void) => self.returned(),
        }
    }

    fn network_transaction_id(&self) -> Option<String> {
        self.network_transaction_id.clone()
    }

    /// UMF 13.1.1: the Authorize asks for CPS; follow-ups repeat the ACI Visa returned; incremental ones send I.
    fn visa_aci(&self) -> Option<WireValue<VisaAci>> {
        match (&self.original, self.authorization_kind) {
            _ if self.amount_adjustment.incremental => Some(WireValue::Sent(VisaAci::Incremental)),
            // Staging: ACI on a Verification is RE008 Field Not Allowed.
            (None, AuthorizationKind::Verification) => None,
            (None, AuthorizationKind::Authorization | AuthorizationKind::Sale) => {
                Some(WireValue::Sent(VisaAci::RequestsCps))
            }
            (Some(original), _) => original.returned.visa_aci.clone().map(WireValue::Returned),
        }
    }

    /// D6b/D40: EstAuth when incremental authorizations may follow (also with a CIT), repeated on follow-ups.
    fn visa_auth_indicator(&self) -> Option<VisaAuthIndicator> {
        match (self.amount_adjustment.estimated, self.stored_credential) {
            (true, _) => Some(VisaAuthIndicator::EstimatedAuthorization),
            (false, Some(_)) => Some(VisaAuthIndicator::CardOnFile),
            (false, None) => None,
        }
    }

    fn amex_auth_indicator(&self) -> Option<AmexAuthIndicator> {
        match (self.amount_adjustment.estimated, self.stored_credential) {
            (true, _) => Some(AmexAuthIndicator::EstimatedAuthorization),
            (false, Some(_)) => Some(AmexAuthIndicator::CardOnFile),
            (false, None) => None,
        }
    }

    /// D6c/D40: PreAuth, except with a stored credential (CrdOnFile) and on a Completion (staging RE3988).
    fn discover_auth_indicator(&self) -> Option<DiscoverAuthIndicator> {
        match (
            self.stored_credential,
            self.amount_adjustment.estimated,
            self.message(),
        ) {
            (Some(_), _, _) => Some(DiscoverAuthIndicator::CardOnFile),
            (None, true, Some(FollowUpMessage::Completion)) | (None, false, _) => None,
            (None, true, _) => Some(DiscoverAuthIndicator::PreAuthorization),
        }
    }

    /// UMF 15.1.9: zero-filled with MCACI I, except on a Void (which needs the returned value).
    fn mastercard_additional_data(&self) -> Option<String> {
        match (self.amount_adjustment.incremental, self.message()) {
            (true, Some(FollowUpMessage::Void)) | (false, _) => None,
            (true, _) => Some(MASTERCARD_ADDITIONAL_DATA_ZERO.to_string()),
        }
    }

    fn visa(&self) -> VisaGroup {
        VisaGroup {
            aci: self.visa_aci(),
            market_data: self.market_data(),
            card_level_result: self
                .original
                .as_ref()
                // UMF matrix: CardLevelResult goes on a Completion, not on a Void.
                .filter(|original| matches!(original.message, FollowUpMessage::Completion))
                .and_then(|original| original.returned.visa_card_level_result.clone()),
            transaction_id: self.network_transaction_id(),
            auth_indicator: self.visa_auth_indicator(),
            stored_credential: self.stored_credential(),
            card_on_file_schedule: self.card_on_file_schedule(),
        }
    }

    /// UMF matrix: FinAuthInd is not sent on a Completion.
    fn mastercard_final_auth(&self) -> Option<MastercardFinalAuth> {
        match self.original.as_ref().map(|original| original.message) {
            Some(FollowUpMessage::Completion) => None,
            None | Some(FollowUpMessage::Void | FollowUpMessage::IncrementalAuthorization) => {
                self.authorization_kind.mastercard_final_auth()
            }
        }
    }

    fn mastercard(&self) -> MastercardGroup {
        MastercardGroup {
            banknet_data: self.network_transaction_id(),
            market_data: self.market_data(),
            pos_data: self
                .returned_pos_data()
                .and_then(|returned| returned.mastercard_pos_data.clone()),
            aci: self.amount_adjustment.incremental_aci(),
            additional_data: self.mastercard_additional_data(),
            final_auth_indicator: self.mastercard_final_auth(),
            auth_indicator: self
                .stored_credential
                .map(|_| MastercardAuthIndicator::CardOnFile),
            stored_credential: self.stored_credential(),
            card_on_file_schedule: self.card_on_file_schedule(),
            cit_mit_framework: self
                .stored_credential
                .map(StoredCredentialUse::mastercard_framework),
        }
    }

    fn amex(&self) -> AmexGroup {
        AmexGroup {
            pos_data: self
                .returned_pos_data()
                .and_then(|returned| returned.amex_pos_data.clone()),
            transaction_id: self.network_transaction_id(),
            auth_indicator: self.amex_auth_indicator(),
            stored_credential: self.stored_credential(),
            aci: self.amount_adjustment.incremental_aci(),
        }
    }

    fn discover(&self) -> DiscoverGroup {
        let returned = self
            .returned_pos_data()
            .and_then(|returned| returned.discover.as_ref());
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
            aci: self.amount_adjustment.incremental_aci(),
            stored_credential: self.stored_credential(),
            card_on_file_schedule: self.card_on_file_schedule(),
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

// =============================================================================
// OPTIONAL GROUPS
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

/// AVS checks the card issuer's address, so use the payment method's billing address, not customer data.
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
    // AVS needs both, so the group goes only when both are present.
    Ok(billing_address
        .zip(billing_postal_code)
        .map(|(billing_address, billing_postal_code)| CustomerInfoGroup {
            billing_address,
            billing_postal_code,
            // Names should be submitted "only in SetupMandate transactions where AVS is present"
            first_name: None,
            last_name: None,
            middle_name: None,
        }))
}

/// Cardholder name split on spaces: first word, last word, and the words between as the middle name.
pub(super) struct CardholderName {
    pub(super) first: Secret<String>,
    pub(super) middle: Option<Secret<String>>,
    pub(super) last: Secret<String>,
}

impl CardholderName {
    /// Two words: first and last; more: the words between are the middle name; one word: None (UMF 20.1.3).
    pub(super) fn split(full_name: &str) -> Result<Option<Self>, Report<IntegrationError>> {
        let words: Vec<&str> = full_name.split_whitespace().collect();
        let part =
            |words: &[&str]| CARDHOLDER_NAME_PART.checked_secret(Secret::new(words.join(" ")));
        match words.as_slice() {
            [first, middle @ .., last] => Ok(Some(Self {
                first: part(&[first])?,
                middle: (!middle.is_empty()).then(|| part(middle)).transpose()?,
                last: part(&[last])?,
            })),
            _ => Ok(None),
        }
    }
}

/// Name matching: card holder name, else the billing first and last name.
fn cardholder_name<T: PaymentMethodDataTypes>(
    payment_method: &PaymentMethodData<T>,
    flow_data: &PaymentFlowData,
) -> Result<Option<CardholderName>, Report<IntegrationError>> {
    let card_holder_name = match payment_method {
        PaymentMethodData::Card(card) => card.get_optional_cardholder_name(),
        _ => None,
    };
    card_holder_name
        .or_else(|| flow_data.get_optional_billing_full_name())
        .map_or(Ok(None), |name| CardholderName::split(name.peek()))
}

/// UMF 20.1.3-20.1.8: Visa and Mastercard match names only on a Verification that carries AVS.
pub(super) fn with_name_verification(
    customer_info: Option<CustomerInfoGroup>,
    card_type: CardType,
    name: Option<CardholderName>,
) -> Option<CustomerInfoGroup> {
    match (customer_info, card_type, name) {
        (Some(info), CardType::Visa | CardType::MasterCard, Some(name)) => {
            Some(CustomerInfoGroup {
                first_name: Some(name.first),
                middle_name: name.middle,
                last_name: Some(name.last),
                ..info
            })
        }
        (customer_info, _, _) => customer_info,
    }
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

/// D6b/D6c: an Authorization (not a Sale) asking for incremental authorizations sends EstAuth/PreAuth.
fn estimated_authorization<T: PaymentMethodDataTypes>(
    request: &PaymentsAuthorizeData<T>,
    authorization_kind: AuthorizationKind,
) -> bool {
    match authorization_kind {
        AuthorizationKind::Authorization => request.request_incremental_authorization == Some(true),
        AuthorizationKind::Sale | AuthorizationKind::Verification => false,
    }
}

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
        reject_card_three_ds(
            &request.payment_method_data,
            // Rapid Connect runs no 3DS itself; an external 3DS result is sent (D65).
            router_data.resource_common_data.is_three_ds() && request.authentication_data.is_none(),
        )?;
        let source = PaymentSource::try_from(&request.payment_method_data)?
            .with_channel(WalletChannel::from(request.client_platform));
        let authentication =
            source.external_authentication(request.authentication_data.as_ref())?;
        let cardholder_authentication = CardholderAuthentication {
            source: &source,
            authentication: authentication.as_ref(),
        };
        let authorization_kind = AuthorizationKind::try_from(request.capture_method)?;
        let stored_credential = request.is_customer_initiated_mandate_payment().then(|| {
            StoredCredentialUse::CustomerInitiatedSetup(CardOnFileSchedule::from(
                request.mit_category.clone(),
            ))
        });
        let profile = PaymentProfile {
            source: &source,
            stored_credential,
        };
        let amount = wire_amount(&request.money)?;

        let gmf = GmfCreditRequest {
            xmlns: requests::GMF_NAMESPACE,
            credit_request: CreditRequest {
                common: CommonGroup {
                    payment_type: PaymentType::Credit,
                    reversal_indicator: None, //  belongs on a reversal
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
                    // E-commerce has no terminal, so UMF allows only these values for TermEntryCapablt, TermLocInd and CardCaptCap.
                    terminal_entry_capability: TerminalEntryCapability::TerminalNotUsed,
                    amount,
                    currency: request.money.currency(),
                    terminal_location: TerminalLocation::OffPremises,
                    card_capture_capability: CardCaptureCapability::NoCaptureCapability,
                    group_id: auth.group_id.clone(),
                    digital_wallet_indicator: source.digital_wallet_indicator(),
                    digital_wallet_program: source.digital_wallet_program(),
                    transaction_initiation: profile.transaction_initiation(),
                    refund_type: None,
                    transaction_link_id: None,
                },
                bill_payment: profile.bill_payment_group(),
                merchant_override: auth.merchant_record.group()?,
                card: source.card_group(),
                additional_amounts: Vec::new(),
                token: source.token_group()?,
                ecommerce: EcommerceGroup {
                    transaction_indicator: Some(WireValue::Sent(
                        cardholder_authentication.ecommerce_indicator(),
                    )),
                    customer_service_phone_number: auth
                        .merchant_record
                        .customer_service_phone_number()?,
                    website_url: Some(website_url(terminal.website_url, source.card_type())?),
                },
                secure_transaction: cardholder_authentication.secure_transaction_group()?,
                brand: Option::<BrandGroup>::from(&BrandGroupInput {
                    card_type: source.card_type(),
                    authorization_kind,
                    stored_credential,
                    network_transaction_id: None,
                    original: None,
                    amount_adjustment: AmountAdjustment {
                        estimated: estimated_authorization(request, authorization_kind),
                        incremental: false,
                    },
                }),
                customer_info: customer_info_group(&router_data.resource_common_data)?,
                original_authorization: None,
            },
        };

        Ok(Self {
            xml: datawire_envelope(&auth, &terminal, &stan, &gmf)?,
            gmf,
        })
    }
}

/// The Datawire request carrying a GMF message, rendered with the GMF in CDATA.
fn datawire_envelope<G: Serialize>(
    auth: &RapidconnectAuthType,
    terminal: &EcommerceTerminal<'_>,
    stan: &str,
    gmf: &G,
) -> Result<Secret<String>, Report<IntegrationError>> {
    let envelope = DatawireRequest {
        version: requests::DATAWIRE_VERSION,
        client_timeout: requests::DATAWIRE_CLIENT_TIMEOUT_SECS,
        xmlns: requests::DATAWIRE_NAMESPACE,
        client_id: DatawireClientId {
            datawire_id: terminal.datawire_id.clone(),
            app: requests::DATAWIRE_APP,
            auth: datawire_auth(auth, terminal.merchant_id)?,
            // ClientRef = 0 + STAN + V + TPPID (Datawire Parameter Guidelines).
            client_ref: Secret::new(format!("0{stan}V{}", auth.tpp_id.peek())),
        },
        transaction: DatawireTransaction {
            service_id: requests::DATAWIRE_SERVICE_ID,
            payload: DatawirePayload {
                encoding: requests::DATAWIRE_PAYLOAD_ENCODING,
                gmf: Secret::new(render_xml(gmf, TextFormat::Text)?),
            },
        },
    };
    Ok(Secret::new(render_xml(&envelope, TextFormat::CData)?))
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

/// Error context that says which value failed and why.
fn error_context(reason: &str) -> IntegrationErrorContext {
    IntegrationErrorContext {
        additional_context: Some(reason.to_string()),
        ..Default::default()
    }
}

fn not_supported(message: String) -> Report<IntegrationError> {
    error_stack::report!(IntegrationError::NotSupported {
        message,
        connector: CONNECTOR_NAME,
        context: error_context("Rapid Connect does not support this request"),
    })
}

/// Rapid Connect cannot run 3DS, so a card or network token asking for it without an external result is refused.
pub(super) fn reject_card_three_ds<T: PaymentMethodDataTypes>(
    payment_method: &PaymentMethodData<T>,
    three_ds_requested: bool,
) -> Result<(), Report<IntegrationError>> {
    match (payment_method, three_ds_requested) {
        (PaymentMethodData::Card(_) | PaymentMethodData::NetworkToken(_), true) => Err(
            not_supported("3DS without an external authentication result".to_string()),
        ),
        _ => Ok(()),
    }
}

// =============================================================================
// AUTHORIZE RESPONSE
// =============================================================================

/// Values Capture and Void must replay from this Authorization.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RapidconnectAuthMetadata {
    pub stan: String,
    pub local_date_time: String,
    pub transmission_date_time: String,
    pub response_code: ResponseCode,
    /// The EcommTxnInd sent; follow-ups repeat it when Fiserv returned none (the vault keeps no wallet ECI).
    pub ecomm_txn_ind: Option<EcommerceIndicator>,
    /// The UCAFCollectInd a Mastercard wallet MIT sent; follow-ups repeat it when none was returned.
    #[serde(default)]
    pub ucaf_collection: Option<UcafCollection>,
    /// Where a wallet payment was made; UMF 3.1.14 has follow-ups repeat the entry mode it decided.
    #[serde(default)]
    pub wallet_channel: Option<WalletChannel>,
    pub returned: ReturnedValues,
    /// The Completion of a manual capture, written by Capture.
    #[serde(default)]
    pub completion: Option<OriginalMessage>,
    /// D6c: EstAuth/PreAuth was sent, so incremental authorizations may follow.
    #[serde(default)]
    pub estimated_authorization: bool,
    /// The amount this Authorization approved: FirstAuthAmt once incremental authorizations raised the total.
    #[serde(default)]
    pub authorized_money: Option<Money>,
}

/// The message a follow-up refers to in OrigAuthGrp.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OriginalMessage {
    pub stan: String,
    pub local_date_time: String,
    pub transmission_date_time: String,
    pub response_code: ResponseCode,
}

impl RapidconnectAuthMetadata {
    fn authorization(&self) -> OriginalMessage {
        OriginalMessage {
            stan: self.stan.clone(),
            local_date_time: self.local_date_time.clone(),
            transmission_date_time: self.transmission_date_time.clone(),
            response_code: self.response_code.clone(),
        }
    }

    /// D68: an estimated Authorization whose total grew past what it approved had an incremental authorization.
    fn amount_adjustment(&self, total: Option<&Money>) -> AmountAdjustment {
        let incremented = match (total, self.authorized_money.as_ref()) {
            (Some(total), Some(authorized)) => total.amount() > authorized.amount(),
            (None, _) | (_, None) => false,
        };
        AmountAdjustment {
            estimated: self.estimated_authorization,
            incremental: self.estimated_authorization && incremented,
        }
    }

    /// UMF 3.3.3: FirstAuthAmt is the first Authorization's amount once incremental authorizations ran.
    fn first_authorization_money<'a>(
        &'a self,
        adjustment: AmountAdjustment,
        total: &'a Money,
    ) -> &'a Money {
        match (adjustment.incremental, self.authorized_money.as_ref()) {
            (true, Some(authorized)) => authorized,
            (true, None) | (false, _) => total,
        }
    }

    /// UMF 19.1.1: the returned EcommTxnInd must be repeated; otherwise the one sent.
    fn follow_up_ecommerce_indicator(&self) -> Option<WireValue<EcommerceIndicator>> {
        self.returned
            .ecommerce_indicator
            .clone()
            .map(WireValue::Returned)
            .or(self.ecomm_txn_ind.map(WireValue::Sent))
    }

    /// UMF 19.2.7: a returned UCAFCollectInd must be repeated; else the one an MIT sent.
    fn follow_up_secure_transaction_group(&self) -> Option<SecureTransactionGroup> {
        self.returned
            .ucaf_collection
            .clone()
            .map(WireValue::Returned)
            .or(self.ucaf_collection.map(WireValue::Sent))
            .map(|ucaf| SecureTransactionGroup {
                ucaf_collection: Some(ucaf),
                ..Default::default()
            })
    }
}

impl TryFrom<Option<&SecretSerdeValue>> for RapidconnectAuthMetadata {
    type Error = Report<IntegrationError>;

    fn try_from(feature_data: Option<&SecretSerdeValue>) -> Result<Self, Self::Error> {
        let feature_data = feature_data.ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "connector_feature_data",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "rapidconnect needs the Authorize's connector_feature_data".to_string(),
                    ),
                    ..Default::default()
                },
            })
        })?;
        serde_json::from_value(feature_data.peek().clone()).change_context(
            IntegrationError::InvalidDataFormat {
                field_name: "connector_feature_data",
                context: error_context(
                    "connector_feature_data is not the value the Rapid Connect Authorize returned",
                ),
            },
        )
    }
}

/// Values Fiserv returned that follow-ups must repeat unchanged.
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

/// AVS and CVV results, stored as payment checks and read back by Capture.
#[derive(Debug, Serialize, Deserialize)]
struct PaymentChecks {
    avs_result_code: Option<String>,
    cvv_result_code: Option<CvvResult>,
}

/// Whether a message that did not succeed left the payment unchanged, or its outcome is unknown.
#[derive(Debug, Clone, Copy)]
enum FailureKind {
    Failed,
    /// UMF 25.2 / Datawire timeouts: Fiserv may have processed it.
    Unknown,
}

impl FailureKind {
    fn status(self, failed: AttemptStatus) -> AttemptStatus {
        match self {
            Self::Failed => failed,
            Self::Unknown => AttemptStatus::Pending,
        }
    }

    fn refund_status(self) -> RefundStatus {
        match self {
            Self::Failed => RefundStatus::Failure,
            Self::Unknown => RefundStatus::Pending,
        }
    }
}

/// A failed or unknown outcome, reported to Prism as an error response.
struct FailedOutcome {
    kind: FailureKind,
    code: String,
    message: String,
    reason: Option<String>,
    network_advice_code: Option<String>,
}

impl FailedOutcome {
    fn into_error_response(
        self,
        http_code: u16,
        reference_id: &str,
        status: AttemptStatus,
    ) -> ErrorResponse {
        self.into_flow_error_response(http_code, reference_id, FlowStatus::Payment(status))
    }

    fn into_flow_error_response(
        self,
        http_code: u16,
        reference_id: &str,
        status: FlowStatus,
    ) -> ErrorResponse {
        ErrorResponse {
            status_code: http_code,
            code: self.code,
            message: self.message,
            reason: self.reason,
            attempt_status: Some(status),
            connector_transaction_id: Some(reference_id.to_owned()),
            network_advice_code: self.network_advice_code,
            ..Default::default()
        }
    }
}

/// Layers 1-2: did Datawire deliver the request and return a GMF answer?
fn gmf_message(
    response: &DatawireResponse,
    http_code: u16,
) -> Result<Result<&GmfMessage, FailedOutcome>, Report<ConnectorError>> {
    match &response.status.code {
        DatawireStatusCode::Delivered => delivered_gmf_message(response, http_code),
        // Datawire did not deliver the request; its status is reported verbatim.
        DatawireStatusCode::Unrecognized(code) => Ok(Err(FailedOutcome {
            kind: FailureKind::Failed,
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
    let not_answered = |kind: FailureKind| FailedOutcome {
        kind,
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
        ) => Ok(Err(not_answered(FailureKind::Failed))),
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
        ) => Ok(Err(not_answered(FailureKind::Unknown))),
    }
}

/// Decline details: ErrorData explains rejects and 902s best, else AddtlRespData.
fn declined(
    kind: FailureKind,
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
        kind,
        code,
        message,
        reason,
        network_advice_code,
    }
}

/// Layer 3: the attempt status for a Rapid Connect response code.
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
        // Never requested; the integrity check catches the lower amount.
        (ResponseCode::PartiallyApproved, AuthorizationKind::Sale) => {
            Some(AttemptStatus::PartialCharged)
        }
        (ResponseCode::PartiallyApproved, AuthorizationKind::Authorization) => {
            Some(AttemptStatus::PartiallyAuthorized)
        }
        // An approved $0 Verification reports Charged.
        (ResponseCode::Approved | ResponseCode::ApprovedVip, AuthorizationKind::Verification) => {
            Some(AttemptStatus::Charged)
        }
        // A $0 Verification has nothing to partially approve.
        (ResponseCode::PartiallyApproved, AuthorizationKind::Verification) => None,
        (ResponseCode::IssuerTimedOut | ResponseCode::Unrecognized(_), _) => None,
    }
}

fn failure_kind(response_code: &ResponseCode) -> FailureKind {
    match response_code {
        // UMF 25.2: a timeout reversal is required, so the outcome is unknown.
        ResponseCode::IssuerTimedOut => FailureKind::Unknown,
        ResponseCode::Approved
        | ResponseCode::PartiallyApproved
        | ResponseCode::ApprovedVip
        | ResponseCode::Unrecognized(_) => FailureKind::Failed,
    }
}

/// Rapid Connect sends ISO 4217 numeric codes; Prism has no reverse lookup.
pub(super) fn currency_from_numeric(code: &str) -> Option<Currency> {
    Currency::iter().find(|currency| currency.iso_4217() == code)
}

/// The amount and currency Fiserv approved, for the integrity check.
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
            discover: self
                .discover
                .as_ref()
                .map(|discover| DiscoverReturnedValues {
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
            cvv_result_code: card.cvv_result.clone(),
        });
        checks
            .filter(|checks| checks.avs_result_code.is_some() || checks.cvv_result_code.is_some())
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

    /// Per-payment-method data Prism stores (auth code, checks, Visa card details).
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
            PaymentMethodData::Wallet(WalletData::ApplePay(_))
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(
                DecryptedWalletTokenDetailsForNetworkTransactionId {
                    token_source: Some(TokenSource::ApplePay),
                    ..
                },
            ) => AdditionalPaymentMethodConnectorResponse::ApplePay {
                auth_code,
                payment_checks,
                device_pan_bin: None,
                card_bin: None,
                card_subtype,
                card_segment_type: None,
                funding_source,
                issuer_name: None,
                issuer_country: None,
            },
            PaymentMethodData::Wallet(WalletData::GooglePay(_))
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(
                DecryptedWalletTokenDetailsForNetworkTransactionId {
                    token_source: Some(TokenSource::GooglePay),
                    ..
                },
            ) => AdditionalPaymentMethodConnectorResponse::GooglePay {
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
            },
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
    ecomm_txn_ind: EcommerceIndicator,
    ucaf_collection: Option<UcafCollection>,
    wallet_channel: Option<WalletChannel>,
    /// EstAuth/PreAuth was sent, so Hyperswitch may send incremental authorizations.
    estimated_authorization: bool,
    router_data:
        RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
    http_code: u16,
}

/// What an approved Authorize or RepeatPayment sent that its follow-ups repeat.
struct SentAuthorizationValues {
    ecomm_txn_ind: Option<EcommerceIndicator>,
    ucaf_collection: Option<UcafCollection>,
    wallet_channel: Option<WalletChannel>,
    estimated_authorization: bool,
    authorized_money: Option<Money>,
}

impl CreditResponse {
    fn authorization_metadata(
        &self,
        response_code: &ResponseCode,
        sent: SentAuthorizationValues,
        http_code: u16,
    ) -> Result<RapidconnectAuthMetadata, Report<ConnectorError>> {
        let missing = |field: &str| {
            error_stack::report!(utils::response_deserialization_fail(
                http_code,
                format!("rapidconnect: approved CreditResponse without {field}"),
            ))
        };
        let common = self.common.as_ref().ok_or_else(|| missing("CommonGrp"))?;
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
            response_code: response_code.clone(),
            ecomm_txn_ind: sent.ecomm_txn_ind,
            ucaf_collection: sent.ucaf_collection,
            wallet_channel: sent.wallet_channel,
            returned: self.returned_values(),
            completion: None,
            estimated_authorization: sent.estimated_authorization,
            authorized_money: sent.authorized_money,
        })
    }
}

impl<T: PaymentMethodDataTypes> ApprovedAuthorize<'_, T> {
    fn metadata(
        &self,
        approved: &Money,
    ) -> Result<RapidconnectAuthMetadata, Report<ConnectorError>> {
        self.credit.authorization_metadata(
            self.response_code,
            SentAuthorizationValues {
                ecomm_txn_ind: Some(self.ecomm_txn_ind),
                ucaf_collection: self.ucaf_collection,
                wallet_channel: self.wallet_channel,
                estimated_authorization: self.estimated_authorization,
                authorized_money: self.estimated_authorization.then(|| approved.clone()),
            },
            self.http_code,
        )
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
        let metadata = serde_json::to_value(self.metadata(&approved)?)
            .change_context(serialization_failed.clone())?;
        let mut router_data = self.router_data;
        let connector_response = self
            .credit
            .connector_response(&router_data.request.payment_method_data)
            .change_context(serialization_failed)?;
        let (captured_money, capturable_money) = match self.authorization_kind {
            AuthorizationKind::Sale => (Some(approved.clone()), None),
            AuthorizationKind::Authorization => (None, Some(approved.clone())),
            AuthorizationKind::Verification => (None, None),
        };
        let common = &mut router_data.resource_common_data;
        common.status = self.status;
        common.captured_money = captured_money;
        common.capturable_money = capturable_money;
        common.connector_response = Some(connector_response);
        router_data.request.integrity_object = Some(AuthoriseIntegrityObject {
            amount: approved.amount(),
            currency: approved.currency(),
        });
        router_data.response = Ok(PaymentsResponseData::TransactionResponse {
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
            incremental_authorization_allowed: self.estimated_authorization.then_some(true),
            splits: None,
            status_code: self.http_code,
            payment_account_reference: None,
        });
        Ok(router_data)
    }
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

        // A declined or unanswered Authorize: Failure, or Pending when the outcome is unknown.
        let failed_router_data = |mut router_data: Self, failed: FailedOutcome| {
            let status = failed.kind.status(AttemptStatus::Failure);
            router_data.resource_common_data.status = status;
            router_data.response =
                Err(failed.into_error_response(http_code, &reference_id, status));
            router_data
        };

        match gmf_message(&item.response, http_code)? {
            Err(not_answered) => Ok(failed_router_data(item.router_data, not_answered)),
            Ok(GmfMessage::Reversal(_)) => {
                Err(error_stack::report!(utils::response_deserialization_fail(
                    http_code,
                    "rapidconnect: ReversalResponse to an Authorize",
                )))
            }
            Ok(GmfMessage::Reject(reject)) => Ok(failed_router_data(
                item.router_data,
                declined(
                    FailureKind::Failed,
                    reject.response.as_ref(),
                    None,
                    "RejectResponse without RespGrp",
                ),
            )),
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
                        let source =
                            PaymentSource::try_from(&router_data.request.payment_method_data)
                                .map_err(request_failed)?
                                .with_channel(WalletChannel::from(
                                    router_data.request.client_platform,
                                ));
                        let authentication = source
                            .external_authentication(
                                router_data.request.authentication_data.as_ref(),
                            )
                            .map_err(request_failed)?;
                        let cardholder_authentication = CardholderAuthentication {
                            source: &source,
                            authentication: authentication.as_ref(),
                        };
                        ApprovedAuthorize {
                            credit,
                            response_code,
                            status,
                            authorization_kind,
                            ecomm_txn_ind: cardholder_authentication.ecommerce_indicator(),
                            ucaf_collection: cardholder_authentication.sent_ucaf_collection(),
                            estimated_authorization: estimated_authorization(
                                &router_data.request,
                                authorization_kind,
                            ),
                            wallet_channel: source.wallet_channel(),
                            router_data: item.router_data,
                            http_code,
                        }
                        .into_router_data()
                    }
                    None => Ok(failed_router_data(
                        item.router_data,
                        declined(
                            failure_kind(response_code),
                            credit.response.as_ref(),
                            credit.merchant_advice_code(),
                            "CreditResponse without RespGrp",
                        ),
                    )),
                }
            }
        }
    }
}

// =============================================================================
// VOID AND VOID POST CAPTURE REQUEST
// =============================================================================

/// The message a Void reverses (UMF 3.1.3: TxnType is the original's).
#[derive(Debug, Clone, Copy)]
enum VoidedMessage {
    Authorization,
    Sale,
    Completion,
}

impl From<VoidedMessage> for TransactionType {
    fn from(voided: VoidedMessage) -> Self {
        match voided {
            VoidedMessage::Authorization => Self::Authorization,
            VoidedMessage::Sale => Self::Sale,
            VoidedMessage::Completion => Self::Completion,
        }
    }
}

/// The Authorize message behind the one voided; a Completion settles an Authorization.
impl From<VoidedMessage> for AuthorizationKind {
    fn from(voided: VoidedMessage) -> Self {
        match voided {
            VoidedMessage::Authorization | VoidedMessage::Completion => Self::Authorization,
            VoidedMessage::Sale => Self::Sale,
        }
    }
}

/// VoidPostCapture reverses the Sale of an automatic capture or the Completion of a manual one.
impl TryFrom<Option<CaptureMethod>> for VoidedMessage {
    type Error = Report<IntegrationError>;

    fn try_from(capture_method: Option<CaptureMethod>) -> Result<Self, Self::Error> {
        match capture_method {
            None | Some(CaptureMethod::Automatic | CaptureMethod::SequentialAutomatic) => {
                Ok(Self::Sale)
            }
            Some(CaptureMethod::Manual) => Ok(Self::Completion),
            Some(method @ (CaptureMethod::ManualMultiple | CaptureMethod::Scheduled)) => {
                Err(not_supported(format!("Capture method {method}")))
            }
        }
    }
}

/// Inputs shared by Void and VoidPostCapture.
struct VoidInput<'a> {
    connector_config: &'a ConnectorSpecificConfig,
    /// The original payment's reference id, repeated as RefNum and OrderNum.
    reference_id: &'a str,
    money: Option<&'a Money>,
    payment_method: Option<&'a PaymentMethodData<DefaultPCIHolder>>,
    original_payment: OriginalPayment<'a>,
    feature_data: Option<&'a SecretSerdeValue>,
    voided: VoidedMessage,
}

/// The typed GMF (masked when logged) and the rendered Datawire XML that is sent.
#[derive(Debug, Serialize)]
pub struct RapidconnectReversalRequest {
    gmf: GmfReversalRequest,
    #[serde(skip)]
    xml: Secret<String>,
}

impl RapidconnectReversalRequest {
    pub fn xml(&self) -> String {
        self.xml.peek().clone()
    }
}

/// Void of an Authorization.
#[derive(Debug, Serialize)]
#[serde(transparent)]
pub struct RapidconnectVoidRequest(pub RapidconnectReversalRequest);

/// Void of a Sale or a Completion.
#[derive(Debug, Serialize)]
#[serde(transparent)]
pub struct RapidconnectVoidPostCaptureRequest(pub RapidconnectReversalRequest);

impl TryFrom<VoidInput<'_>> for RapidconnectReversalRequest {
    type Error = Report<IntegrationError>;

    fn try_from(input: VoidInput<'_>) -> Result<Self, Self::Error> {
        let auth = RapidconnectAuthType::try_from(input.connector_config)?;
        let terminal = EcommerceTerminal::try_from(ChannelRequest {
            auth: &auth,
            payment_channel: None,
        })?;
        let reference = ReferenceNumber::try_from(input.reference_id)?;
        let metadata = RapidconnectAuthMetadata::try_from(input.feature_data)?;
        let original_message = match input.voided {
            VoidedMessage::Authorization | VoidedMessage::Sale => metadata.authorization(),
            VoidedMessage::Completion => metadata.completion.clone().ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingRequiredField {
                    field_name: "connector_feature_data.completion",
                    context: error_context("voiding a captured payment needs the Completion's details from its connector_feature_data"),
                })
            })?,
        };
        let saved = input.original_payment.additional_payment_data;
        let source = PaymentSource::try_from(FollowUpPaymentMethod {
            payment_method: input.payment_method,
            saved,
        })?
        .with_channel(metadata.wallet_channel.unwrap_or_default());
        let account_number = source.required_account_number()?;
        // UMF 3.2.2, the expiry must be on a Void when the original had one (ours always does).
        let expiry_date = source.expiry_date().cloned().ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "payment_method card expiry or additional_payment_data.card_exp_month/card_exp_year",
                context: error_context("UMF 3.2.2: a Void must carry the expiry the original payment sent"),
            })
        })?;
        // TxnAmt and TotalAuthAmt are both the request amount: the total authorized, increments included.
        let money = input.money.ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "amount",
                context: error_context(
                    "a Void sends the authorized amount as TxnAmt and TotalAuthAmt"
                ),
            })
        })?;
        let amount = wire_amount(money)?;
        let amount_adjustment = metadata.amount_adjustment(Some(money));
        let profile = PaymentProfile {
            source: &source,
            stored_credential: input.original_payment.stored_credential_use()?,
        };
        // Staging RE3864: a Discover recurring or installment Void needs FirstAuthAmt, the voided amount.
        let first_authorization_amount = match profile.bill_payment_group() {
            Some(_) => discover_first_authorization_amount(source.card_type(), Some(money))?,
            None => Vec::new(),
        };
        let stan = Stan::random().0;
        let timestamps = TransactionTimestamps::now()?;

        let gmf = GmfReversalRequest {
            xmlns: requests::GMF_NAMESPACE,
            reversal_request: ReversalRequest {
                common: CommonGroup {
                    payment_type: PaymentType::Credit,
                    reversal_indicator: Some(ReversalIndicator::Void),
                    transaction_type: input.voided.into(),
                    local_date_time: timestamps.local,
                    transmission_date_time: timestamps.transmission,
                    stan: stan.clone(),
                    reference_number: reference.0.clone(),
                    order_number: reference.0,
                    tpp_id: auth.tpp_id.clone(),
                    terminal_id: auth.terminal_id.clone(),
                    merchant_id: terminal.merchant_id.clone(),
                    merchant_category_code: auth.merchant_record.category_code()?,
                    pos_entry_mode: profile.pos_entry_mode(),
                    pos_condition_code: profile.pos_condition_code(),
                    terminal_category: profile.terminal_category(),
                    // E-commerce has no terminal, so UMF allows only these values for TermEntryCapablt, TermLocInd and CardCaptCap.
                    terminal_entry_capability: TerminalEntryCapability::TerminalNotUsed,
                    amount: amount.clone(),
                    currency: money.currency(),
                    terminal_location: TerminalLocation::OffPremises,
                    card_capture_capability: CardCaptureCapability::NoCaptureCapability,
                    group_id: auth.group_id.clone(),
                    digital_wallet_indicator: profile.digital_wallet_indicator(),
                    digital_wallet_program: source.digital_wallet_program(),
                    transaction_initiation: amount_adjustment
                        .transaction_initiation(profile.transaction_initiation()),
                    refund_type: None,
                    // UMF 3.1.69: repeat the TxnLinkID the Authorize returned.
                    transaction_link_id: input
                        .original_payment
                        .network_transaction_link_id
                        .cloned(),
                },
                bill_payment: profile.bill_payment_group(),
                // UMF 4.1.1: merchant name and address repeat what the Authorize sent.
                merchant_override: auth.merchant_record.group()?,
                // UMF matrix: no CVV or AVS/CCV results on a Void.
                card: CardGroup {
                    account_number: Some(account_number),
                    expiry_date: Some(expiry_date),
                    card_type: source.card_type(),
                    avs_result: None,
                    cvv_indicator: None,
                    cvv: None,
                    cvv_result: None,
                },
                additional_amounts: first_authorization_amount
                    .into_iter()
                    .chain([AdditionalAmountGroup {
                        amount,
                        currency: money.currency(),
                        amount_type: AdditionalAmountType::TotalAuthAmt,
                    }])
                    .collect(),
                // UMF 19.1.1: EcommTxnInd needs a phone number, URL or email beside it.
                ecommerce: EcommerceGroup {
                    transaction_indicator: metadata.follow_up_ecommerce_indicator(),
                    customer_service_phone_number: auth
                        .merchant_record
                        .customer_service_phone_number()?,
                    website_url: Some(website_url(terminal.website_url, source.card_type())?),
                },
                // Staging: no wallet cryptogram or DiscAuthType on a Void (RE008 Field Not Allowed).
                secure_transaction: metadata.follow_up_secure_transaction_group(),
                brand: Option::<BrandGroup>::from(&BrandGroupInput {
                    card_type: source.card_type(),
                    authorization_kind: input.voided.into(),
                    stored_credential: profile.stored_credential,
                    network_transaction_id: input.original_payment.network_transaction_id.cloned(),
                    original: Some(OriginalAuthorizationValues {
                        returned: &metadata.returned,
                        message: FollowUpMessage::Void,
                    }),
                    amount_adjustment,
                }),
                original_authorization: OriginalAuthorizationGroup {
                    // UMF 7.1.1 "should"; sent when Hyperswitch saved the auth code.
                    auth_id: saved
                        .and_then(saved_card_info)
                        .and_then(|info| info.auth_code.clone()),
                    local_date_time: Some(original_message.local_date_time),
                    transmission_date_time: Some(original_message.transmission_date_time),
                    stan: original_message.stan,
                    // Mandatory on a Void (matrix M; staging RE005 without it).
                    response_code: Some(String::from(original_message.response_code)),
                },
            },
        };

        Ok(Self {
            xml: datawire_envelope(&auth, &terminal, &stan, &gmf)?,
            gmf,
        })
    }
}

impl PaymentSource {
    fn account_number(&self) -> Option<Secret<String>> {
        match self {
            Self::Card(card) => card.account_number.clone(),
            Self::Wallet(wallet) => wallet.account_number.clone(),
            Self::NetworkToken(token) => token.account_number.clone(),
        }
    }

    /// Staging declines a Completion or Void without the card number (902 RE0441), so require it.
    fn required_account_number(&self) -> Result<Secret<String>, Report<IntegrationError>> {
        self.account_number().ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "payment_method",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "rapidconnect needs the card number to capture, void or refund a payment"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        RapidconnectRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for RapidconnectVoidRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: RapidconnectRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        RapidconnectReversalRequest::try_from(VoidInput {
            connector_config: &router_data.connector_config,
            reference_id: &request.connector_transaction_id,
            money: request.money.as_ref(),
            payment_method: request.payment_method_data.as_ref(),
            original_payment: OriginalPayment::from(request),
            feature_data: router_data
                .resource_common_data
                .connector_feature_data
                .as_ref(),
            voided: VoidedMessage::Authorization,
        })
        .map(Self)
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        RapidconnectRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for RapidconnectVoidPostCaptureRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: RapidconnectRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        RapidconnectReversalRequest::try_from(VoidInput {
            connector_config: &router_data.connector_config,
            reference_id: &request.connector_transaction_id,
            money: request.money.as_ref(),
            payment_method: request.payment_method_data.as_ref(),
            original_payment: OriginalPayment::from(request),
            feature_data: router_data
                .resource_common_data
                .connector_feature_data
                .as_ref(),
            voided: VoidedMessage::try_from(request.capture_method)?,
        })
        .map(Self)
    }
}

// =============================================================================
// VOID AND VOID POST CAPTURE RESPONSE
// =============================================================================

/// Whether Fiserv approved the reversal; any other answer is a failed or unknown outcome.
fn reversal_outcome(
    response: &DatawireResponse,
    http_code: u16,
) -> Result<Result<(), FailedOutcome>, Report<ConnectorError>> {
    match gmf_message(response, http_code)? {
        Err(not_answered) => Ok(Err(not_answered)),
        Ok(GmfMessage::Reject(reject)) => Ok(Err(declined(
            FailureKind::Failed,
            reject.response.as_ref(),
            None,
            "RejectResponse without RespGrp",
        ))),
        Ok(GmfMessage::Credit(_)) => {
            Err(error_stack::report!(utils::response_deserialization_fail(
                http_code,
                "rapidconnect: CreditResponse to a ReversalRequest",
            )))
        }
        Ok(GmfMessage::Reversal(reversal)) => {
            let response_code = reversal
                .response
                .as_ref()
                .and_then(|group| group.response_code.as_ref())
                .ok_or_else(|| {
                    error_stack::report!(utils::response_deserialization_fail(
                        http_code,
                        "rapidconnect: ReversalResponse without RespGrp/RespCode",
                    ))
                })?;
            match response_code {
                ResponseCode::Approved | ResponseCode::ApprovedVip => Ok(Ok(())),
                // 002 is never asked for on a Void.
                ResponseCode::PartiallyApproved
                | ResponseCode::IssuerTimedOut
                | ResponseCode::Unrecognized(_) => Ok(Err(declined(
                    failure_kind(response_code),
                    reversal.response.as_ref(),
                    reversal.merchant_advice_code(),
                    "ReversalResponse without RespGrp",
                ))),
            }
        }
    }
}

impl TryFrom<ResponseRouterData<RapidconnectVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<RapidconnectVoidResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let http_code = item.http_code;
        let reference_id = item.router_data.request.connector_transaction_id.clone();
        let (status, response) = match reversal_outcome(&item.response, http_code)? {
            Ok(()) => (
                AttemptStatus::Voided,
                Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(reference_id),
                    redirection_data: None,
                    connector_metadata: None,
                    mandate_reference: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: None,
                    incremental_authorization_allowed: None,
                    splits: None,
                    status_code: http_code,
                    payment_account_reference: None,
                }),
            ),
            Err(failed) => {
                let status = failed.kind.status(AttemptStatus::VoidFailed);
                (
                    status,
                    Err(failed.into_error_response(http_code, &reference_id, status)),
                )
            }
        };
        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            response,
            ..item.router_data
        })
    }
}

impl TryFrom<ResponseRouterData<RapidconnectVoidPostCaptureResponse, Self>>
    for RouterDataV2<VoidPC, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<RapidconnectVoidPostCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let http_code = item.http_code;
        let reference_id = item.router_data.request.connector_transaction_id.clone();
        let void_status =
            |post_capture_void_status| PaymentsResponseData::PostCaptureVoidResponse {
                post_capture_void_status,
                connector_reference_id: None,
                status_code: http_code,
            };
        // An unknown outcome is a Pending response; an error at HTTP 2xx would read as Failed.
        let response = match reversal_outcome(&item.response, http_code)? {
            Ok(()) => Ok(void_status(PostCaptureVoidStatus::Succeeded)),
            Err(FailedOutcome {
                kind: FailureKind::Unknown,
                ..
            }) => Ok(void_status(PostCaptureVoidStatus::Pending)),
            Err(failed) => {
                Err(failed.into_error_response(http_code, &reference_id, AttemptStatus::VoidFailed))
            }
        };
        Ok(Self {
            response,
            ..item.router_data
        })
    }
}

// =============================================================================
// CAPTURE REQUEST: Completion
// =============================================================================

/// The typed GMF (masked when logged) and the rendered Datawire XML that is sent.
#[derive(Debug, Serialize)]
pub struct RapidconnectCaptureRequest {
    gmf: GmfCreditRequest,
    #[serde(skip)]
    xml: Secret<String>,
}

impl RapidconnectCaptureRequest {
    pub fn xml(&self) -> String {
        self.xml.peek().clone()
    }
}

/// UMF 3.2.4 / 3.2.7: the Authorization's AVS and CCV results, saved by Hyperswitch as payment checks.
fn saved_payment_checks(card_info: Option<&AdditionalCardInfo>) -> Option<PaymentChecks> {
    card_info
        .and_then(|info| info.payment_checks.clone())
        .map(|checks| PaymentChecks {
            avs_result_code: checks.avs_result_code,
            cvv_result_code: checks.cvv_result_code.map(CvvResult::from),
        })
}

impl PaymentSource {
    /// Discover-network tokens repeat DiscAuthType 1 without the cryptogram; other tokens send none.
    fn completion_discover_authentication(&self) -> Option<DiscoverAuthenticationType> {
        match self {
            Self::Wallet(WalletPayment {
                network: WalletNetwork::Discover | WalletNetwork::Jcb,
                ..
            })
            | Self::NetworkToken(NetworkTokenPayment {
                network: WalletNetwork::Discover | WalletNetwork::Jcb,
                ..
            }) => Some(DiscoverAuthenticationType::InAppCryptogram),
            Self::Card(_) | Self::Wallet(_) | Self::NetworkToken(_) => None,
        }
    }
}

impl RapidconnectAuthMetadata {
    /// UMF 19.2.7: DiscAuthType for Discover-network tokens, a returned UCAFCollectInd, and the 3DS values the Authorization sent.
    fn completion_secure_transaction_group(
        &self,
        source: &PaymentSource,
        authentication: Option<&ExternalAuthentication>,
    ) -> Option<SecureTransactionGroup> {
        let three_ds = authentication
            .and_then(ExternalAuthentication::completion_secure_transaction_group)
            .unwrap_or_default();
        let discover_authentication_type = match (
            three_ds.discover_authentication_type,
            source.completion_discover_authentication(),
        ) {
            // A Discover network token with 3DS sent both cryptograms.
            (Some(_), Some(_)) => Some(DiscoverAuthenticationType::MultiForm),
            (three_ds_type, token_type) => three_ds_type.or(token_type),
        };
        let group = SecureTransactionGroup {
            discover_authentication_type,
            ucaf_collection: self
                .follow_up_secure_transaction_group()
                .and_then(|group| group.ucaf_collection)
                .or(three_ds.ucaf_collection),
            mastercard_cryptogram: three_ds.mastercard_cryptogram,
            program_protocol: three_ds.program_protocol,
            directory_server_transaction_id: three_ds.directory_server_transaction_id,
            ..Default::default()
        };
        let is_empty = group.discover_authentication_type.is_none()
            && group.ucaf_collection.is_none()
            && group.mastercard_cryptogram.is_none();
        (!is_empty).then_some(group)
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        RapidconnectRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for RapidconnectCaptureRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: RapidconnectRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        // One Capture per payment; no multiple clearing.
        if request.multiple_capture_data.is_some() {
            return Err(not_supported("Multiple captures".to_string()));
        }
        let auth = RapidconnectAuthType::try_from(&router_data.connector_config)?;
        let terminal = EcommerceTerminal::try_from(ChannelRequest {
            auth: &auth,
            payment_channel: None,
        })?;
        let original_reference = request
            .connector_transaction_id
            .get_connector_transaction_id()
            .change_context(IntegrationError::MissingRequiredField {
                field_name: "connector_transaction_id",
                context: error_context(
                    "a Completion needs the reference number of the authorization it captures",
                ),
            })?;
        let reference = ReferenceNumber::try_from(original_reference.as_str())?;
        let metadata = RapidconnectAuthMetadata::try_from(
            router_data
                .resource_common_data
                .connector_feature_data
                .as_ref(),
        )?;
        let original_payment = OriginalPayment::from(request);
        let saved = original_payment.additional_payment_data;
        let card_info = saved.and_then(saved_card_info);
        let source = PaymentSource::try_from(FollowUpPaymentMethod {
            payment_method: request.payment_method_data.as_ref(),
            saved,
        })?
        .with_channel(metadata.wallet_channel.unwrap_or_default());
        // OrigAuthID is mandatory on a Completion (matrix M).
        let auth_id = card_info
            .and_then(|info| info.auth_code.clone())
            .ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingRequiredField {
                    field_name: "additional_payment_data.auth_code",
                    context: error_context("UMF: OrigAuthID (the authorization's approval code) is mandatory on a Completion"),
                })
            })?;
        let account_number = source.required_account_number()?;
        let payment_checks = saved_payment_checks(card_info);
        // UMF 3.3.3: TotalAuthAmt is the authorized total; FirstAuthAmt the first Authorization's amount.
        let authorized_money = request.payment_money.as_ref().ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "payment_amount",
                context: error_context(
                    "a Completion sends the authorized amount as FirstAuthAmt and TotalAuthAmt"
                ),
            })
        })?;
        let amount_adjustment = metadata.amount_adjustment(Some(authorized_money));
        let first_authorized_money =
            metadata.first_authorization_money(amount_adjustment, authorized_money);
        let amount = wire_amount(&request.capture_money)?;
        let amount_group = |money: &Money, amount_type| -> Result<_, Report<IntegrationError>> {
            Ok(AdditionalAmountGroup {
                amount: wire_amount(money)?,
                currency: money.currency(),
                amount_type,
            })
        };
        let profile = PaymentProfile {
            source: &source,
            stored_credential: original_payment.stored_credential_use()?,
        };
        let original_message = metadata.authorization();
        let stan = Stan::random().0;
        let timestamps = TransactionTimestamps::now()?;

        let gmf = GmfCreditRequest {
            xmlns: requests::GMF_NAMESPACE,
            credit_request: CreditRequest {
                common: CommonGroup {
                    payment_type: PaymentType::Credit,
                    reversal_indicator: None,
                    transaction_type: TransactionType::Completion,
                    local_date_time: timestamps.local,
                    transmission_date_time: timestamps.transmission,
                    stan: stan.clone(),
                    // UMF 3.1.7 / 3.1.8: the Authorization's RefNum and OrderNum.
                    reference_number: reference.0.clone(),
                    order_number: reference.0,
                    tpp_id: auth.tpp_id.clone(),
                    terminal_id: auth.terminal_id.clone(),
                    merchant_id: terminal.merchant_id.clone(),
                    // UMF 3.1.13: MerchCatCode repeats what the Authorize sent.
                    merchant_category_code: auth.merchant_record.category_code()?,
                    pos_entry_mode: profile.pos_entry_mode(),
                    pos_condition_code: profile.pos_condition_code(),
                    terminal_category: profile.terminal_category(),
                    // E-commerce has no terminal, so UMF allows only these values for TermEntryCapablt, TermLocInd and CardCaptCap.
                    terminal_entry_capability: TerminalEntryCapability::TerminalNotUsed,
                    amount,
                    currency: request.capture_money.currency(),
                    terminal_location: TerminalLocation::OffPremises,
                    card_capture_capability: CardCaptureCapability::NoCaptureCapability,
                    group_id: auth.group_id.clone(),
                    digital_wallet_indicator: profile.digital_wallet_indicator(),
                    digital_wallet_program: source.digital_wallet_program(),
                    transaction_initiation: amount_adjustment
                        .transaction_initiation(profile.transaction_initiation()),
                    refund_type: None,
                    // UMF 3.1.69: repeat the TxnLinkID the Authorize returned.
                    transaction_link_id: original_payment.network_transaction_link_id.cloned(),
                },
                bill_payment: profile.bill_payment_group(),
                // UMF 4.1.1: merchant name and address repeat what the Authorize sent.
                merchant_override: auth.merchant_record.group()?,
                // The expiry is "should" on a Completion, so it is sent when known.
                card: CardGroup {
                    account_number: Some(account_number),
                    expiry_date: source.expiry_date().cloned(),
                    card_type: source.card_type(),
                    avs_result: payment_checks
                        .as_ref()
                        .and_then(|checks| checks.avs_result_code.clone()),
                    cvv_indicator: None,
                    cvv: None,
                    cvv_result: payment_checks.and_then(|checks| checks.cvv_result_code),
                },
                additional_amounts: vec![
                    amount_group(first_authorized_money, AdditionalAmountType::FirstAuthAmt)?,
                    amount_group(authorized_money, AdditionalAmountType::TotalAuthAmt)?,
                ],
                // UMF 1.1.4: no Token Block A on a Completion.
                token: None,
                // UMF 19.1.3: EcommURL is required on an ecommerce Completion.
                ecommerce: EcommerceGroup {
                    transaction_indicator: metadata.follow_up_ecommerce_indicator(),
                    customer_service_phone_number: auth
                        .merchant_record
                        .customer_service_phone_number()?,
                    website_url: Some(website_url(terminal.website_url, source.card_type())?),
                },
                secure_transaction: metadata.completion_secure_transaction_group(
                    &source,
                    source
                        .external_authentication(
                            request.original_payment_authentication_data.as_ref(),
                        )?
                        .as_ref(),
                ),
                brand: Option::<BrandGroup>::from(&BrandGroupInput {
                    card_type: source.card_type(),
                    authorization_kind: AuthorizationKind::Authorization,
                    stored_credential: profile.stored_credential,
                    network_transaction_id: original_payment.network_transaction_id.cloned(),
                    original: Some(OriginalAuthorizationValues {
                        returned: &metadata.returned,
                        message: FollowUpMessage::Completion,
                    }),
                    amount_adjustment,
                }),
                customer_info: None,
                original_authorization: Some(OriginalAuthorizationGroup {
                    auth_id: Some(auth_id),
                    local_date_time: Some(original_message.local_date_time),
                    transmission_date_time: Some(original_message.transmission_date_time),
                    stan: original_message.stan,
                    // Sent on a Completion as the Authorize stored it.
                    response_code: Some(String::from(original_message.response_code)),
                }),
            },
        };

        Ok(Self {
            xml: datawire_envelope(&auth, &terminal, &stan, &gmf)?,
            gmf,
        })
    }
}

// =============================================================================
// CAPTURE RESPONSE
// =============================================================================

/// Completion status for an approved response code; any other code is a failed or unknown outcome.
fn approved_capture_status(response_code: &ResponseCode) -> Option<AttemptStatus> {
    match response_code {
        ResponseCode::Approved | ResponseCode::ApprovedVip => Some(AttemptStatus::Charged),
        // Never requested; the integrity check catches the lower amount.
        ResponseCode::PartiallyApproved => Some(AttemptStatus::PartialCharged),
        ResponseCode::IssuerTimedOut | ResponseCode::Unrecognized(_) => None,
    }
}

impl CreditResponse {
    /// The Completion a VoidPostCapture after a manual capture reverses.
    fn completion_message(
        &self,
        response_code: &ResponseCode,
        http_code: u16,
    ) -> Result<OriginalMessage, Report<ConnectorError>> {
        let missing = |field: &str| {
            error_stack::report!(utils::response_deserialization_fail(
                http_code,
                format!("rapidconnect: approved Completion without {field}"),
            ))
        };
        let common = self.common.as_ref().ok_or_else(|| missing("CommonGrp"))?;
        Ok(OriginalMessage {
            stan: common.stan.clone().ok_or_else(|| missing("STAN"))?,
            local_date_time: common
                .local_date_time
                .clone()
                .ok_or_else(|| missing("LocalDateTime"))?,
            transmission_date_time: common
                .transmission_date_time
                .clone()
                .ok_or_else(|| missing("TrnmsnDateTime"))?,
            response_code: response_code.clone(),
        })
    }
}

impl TryFrom<ResponseRouterData<RapidconnectCaptureResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<RapidconnectCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let http_code = item.http_code;
        let router_data = &item.router_data;
        let request_failed = |error: Report<IntegrationError>| {
            error.change_context(utils::response_handling_fail_for_connector(
                http_code,
                CONNECTOR_NAME,
            ))
        };
        let reference_id = router_data
            .request
            .connector_transaction_id
            .get_connector_transaction_id()
            .change_context(utils::response_handling_fail_for_connector(
                http_code,
                CONNECTOR_NAME,
            ))?;

        // A declined Completion is CaptureFailed; an unknown outcome is Pending.
        let failed_router_data = |mut router_data: Self, failed: FailedOutcome| {
            let status = failed.kind.status(AttemptStatus::CaptureFailed);
            router_data.resource_common_data.status = status;
            router_data.response =
                Err(failed.into_error_response(http_code, &reference_id, status));
            router_data
        };

        match gmf_message(&item.response, http_code)? {
            Err(not_answered) => Ok(failed_router_data(item.router_data, not_answered)),
            Ok(GmfMessage::Reversal(_)) => {
                Err(error_stack::report!(utils::response_deserialization_fail(
                    http_code,
                    "rapidconnect: ReversalResponse to a Completion",
                )))
            }
            Ok(GmfMessage::Reject(reject)) => Ok(failed_router_data(
                item.router_data,
                declined(
                    FailureKind::Failed,
                    reject.response.as_ref(),
                    None,
                    "RejectResponse without RespGrp",
                ),
            )),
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
                match approved_capture_status(response_code) {
                    Some(status) => {
                        // The Authorize data unchanged, plus the Completion.
                        let metadata = RapidconnectAuthMetadata {
                            completion: Some(credit.completion_message(response_code, http_code)?),
                            ..RapidconnectAuthMetadata::try_from(
                                router_data
                                    .resource_common_data
                                    .connector_feature_data
                                    .as_ref(),
                            )
                            .map_err(request_failed)?
                        };
                        let metadata = serde_json::to_value(metadata).change_context(
                            utils::response_handling_fail_for_connector(http_code, CONNECTOR_NAME),
                        )?;
                        let captured = approved_money(credit, http_code)?;
                        Ok(Self {
                            resource_common_data: PaymentFlowData {
                                status,
                                captured_money: Some(captured.clone()),
                                ..router_data.resource_common_data.clone()
                            },
                            request: PaymentsCaptureData {
                                integrity_object: Some(CaptureIntegrityObject {
                                    amount_to_capture: captured.amount(),
                                    currency: captured.currency(),
                                }),
                                ..router_data.request.clone()
                            },
                            response: Ok(PaymentsResponseData::TransactionResponse {
                                resource_id: ResponseId::ConnectorTransactionId(reference_id),
                                redirection_data: None,
                                connector_metadata: Some(metadata),
                                mandate_reference: None,
                                network_txn_id: None,
                                network_txn_link_id: None,
                                connector_response_reference_id: None,
                                incremental_authorization_allowed: None,
                                splits: None,
                                status_code: http_code,
                                payment_account_reference: None,
                            }),
                            ..item.router_data
                        })
                    }
                    None => Ok(failed_router_data(
                        item.router_data,
                        declined(
                            failure_kind(response_code),
                            credit.response.as_ref(),
                            credit.merchant_advice_code(),
                            "CreditResponse without RespGrp",
                        ),
                    )),
                }
            }
        }
    }
}

// =============================================================================
// SETUP MANDATE REQUEST: $0 Verification that creates the mandate
// =============================================================================

/// The typed GMF (masked when logged) and the rendered Datawire XML that is sent.
#[derive(Debug, Serialize)]
pub struct RapidconnectSetupMandateRequest {
    gmf: GmfCreditRequest,
    #[serde(skip)]
    xml: Secret<String>,
}

impl RapidconnectSetupMandateRequest {
    pub fn xml(&self) -> String {
        self.xml.peek().clone()
    }
}

/// UMF 3.1.18: a Verification is always $0, so any other amount is refused.
fn verification_money(
    money: Option<&Money>,
    currency: Currency,
) -> Result<Money, Report<IntegrationError>> {
    match money {
        Some(money) if money.amount() != Money::zero(money.currency()).amount() => {
            Err(error_stack::report!(IntegrationError::InvalidDataFormat {
                field_name: "amount",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "rapidconnect SetupMandate only supports a $0 Verification".to_string(),
                    ),
                    ..Default::default()
                },
            }))
        }
        Some(money) => Ok(Money::zero(money.currency())),
        None => Ok(Money::zero(currency)),
    }
}

/// Discover (staging 902 TC005) and Amex (UMF: address or postal code) Verifications need the billing address.
fn required_verification_address(
    card_type: CardType,
    customer_info: Option<CustomerInfoGroup>,
) -> Result<Option<CustomerInfoGroup>, Report<IntegrationError>> {
    match (card_type, customer_info) {
        (CardType::Discover | CardType::Amex, None) => {
            Err(error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "billing_address.line1 and billing_address.zip",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "rapidconnect needs the billing street and postal code to set up a Discover or Amex mandate"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            }))
        }
        (_, customer_info) => Ok(customer_info),
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        RapidconnectRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for RapidconnectSetupMandateRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: RapidconnectRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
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
        reject_card_three_ds(
            &request.payment_method_data,
            // Rapid Connect runs no 3DS itself; an external 3DS result is sent (D65).
            router_data.resource_common_data.is_three_ds() && request.authentication_data.is_none(),
        )?;
        let source = PaymentSource::try_from(&request.payment_method_data)?
            .with_channel(WalletChannel::from(request.client_platform));
        let authentication =
            source.external_authentication(request.authentication_data.as_ref())?;
        let cardholder_authentication = CardholderAuthentication {
            source: &source,
            authentication: authentication.as_ref(),
        };
        let money = verification_money(request.money.as_ref(), request.currency)?;
        let amount = wire_amount(&money)?;
        let customer_info = required_verification_address(
            source.card_type(),
            customer_info_group(&router_data.resource_common_data)?,
        )?;
        let customer_info = match request.enable_account_name_verification {
            Some(true) => with_name_verification(
                customer_info,
                source.card_type(),
                cardholder_name(
                    &request.payment_method_data,
                    &router_data.resource_common_data,
                )?,
            ),
            _ => customer_info,
        };
        // Every SetupMandate stores the card, so the initial CIT flags always go.
        let stored_credential = Some(StoredCredentialUse::CustomerInitiatedSetup(
            CardOnFileSchedule::from(request.mit_category.clone()),
        ));
        let profile = PaymentProfile {
            source: &source,
            stored_credential,
        };
        let stan = Stan::random().0;
        let timestamps = TransactionTimestamps::now()?;

        let gmf = GmfCreditRequest {
            xmlns: requests::GMF_NAMESPACE,
            credit_request: CreditRequest {
                common: CommonGroup {
                    payment_type: PaymentType::Credit,
                    reversal_indicator: None,
                    transaction_type: AuthorizationKind::Verification.into(),
                    local_date_time: timestamps.local,
                    transmission_date_time: timestamps.transmission,
                    stan: stan.clone(),
                    reference_number: reference.0.clone(),
                    order_number: reference.0,
                    tpp_id: auth.tpp_id.clone(),
                    terminal_id: auth.terminal_id.clone(),
                    merchant_id: terminal.merchant_id.clone(),
                    merchant_category_code: auth.merchant_record.category_code()?,
                    pos_entry_mode: source.pos_entry_mode(),
                    pos_condition_code: PosConditionCode::Ecommerce,
                    terminal_category: source.terminal_category(),
                    // E-commerce has no terminal, so UMF allows only these values for TermEntryCapablt, TermLocInd and CardCaptCap.
                    terminal_entry_capability: TerminalEntryCapability::TerminalNotUsed,
                    amount,
                    currency: money.currency(),
                    terminal_location: TerminalLocation::OffPremises,
                    card_capture_capability: CardCaptureCapability::NoCaptureCapability,
                    group_id: auth.group_id.clone(),
                    digital_wallet_indicator: source.digital_wallet_indicator(),
                    digital_wallet_program: source.digital_wallet_program(),
                    transaction_initiation: profile.transaction_initiation(),
                    refund_type: None,
                    transaction_link_id: None,
                },
                bill_payment: profile.bill_payment_group(),
                merchant_override: auth.merchant_record.group()?,
                card: source.card_group(),
                additional_amounts: Vec::new(),
                token: source.token_group()?,
                // EcommURL and CustSvcPhoneNumber are only allowed on a Verification, otherwise they return a RE008 Field Not Allowed error.
                ecommerce: EcommerceGroup {
                    transaction_indicator: Some(WireValue::Sent(
                        cardholder_authentication.ecommerce_indicator(),
                    )),
                    customer_service_phone_number: None,
                    website_url: None,
                },
                secure_transaction: cardholder_authentication.secure_transaction_group()?,
                brand: Option::<BrandGroup>::from(&BrandGroupInput {
                    card_type: source.card_type(),
                    authorization_kind: AuthorizationKind::Verification,
                    stored_credential,
                    network_transaction_id: None,
                    original: None,
                    amount_adjustment: AmountAdjustment::default(),
                }),
                customer_info,
                original_authorization: None,
            },
        };

        Ok(Self {
            xml: datawire_envelope(&auth, &terminal, &stan, &gmf)?,
            gmf,
        })
    }
}

// =============================================================================
// SETUP MANDATE RESPONSE
// =============================================================================

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<RapidconnectSetupMandateResponse, Self>>
    for RouterDataV2<
        SetupMandate,
        PaymentFlowData,
        SetupMandateRequestData<T>,
        PaymentsResponseData,
    >
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<RapidconnectSetupMandateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let http_code = item.http_code;
        let router_data = &item.router_data;
        let reference_id = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        // 911 is Pending, since a Verification cannot be reversed (UMF 25.2).
        let failed_router_data = |mut router_data: Self, failed: FailedOutcome| {
            let status = failed.kind.status(AttemptStatus::Failure);
            router_data.resource_common_data.status = status;
            router_data.response =
                Err(failed.into_error_response(http_code, &reference_id, status));
            router_data
        };

        match gmf_message(&item.response, http_code)? {
            Err(not_answered) => Ok(failed_router_data(item.router_data, not_answered)),
            Ok(GmfMessage::Reversal(_)) => {
                Err(error_stack::report!(utils::response_deserialization_fail(
                    http_code,
                    "rapidconnect: ReversalResponse to a Verification",
                )))
            }
            Ok(GmfMessage::Reject(reject)) => Ok(failed_router_data(
                item.router_data,
                declined(
                    FailureKind::Failed,
                    reject.response.as_ref(),
                    None,
                    "RejectResponse without RespGrp",
                ),
            )),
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
                match approved_status(response_code, AuthorizationKind::Verification) {
                    Some(status) => {
                        let verified = approved_money(credit, http_code)?;
                        let connector_response = credit
                            .connector_response(&router_data.request.payment_method_data)
                            .change_context(utils::response_handling_fail_for_connector(
                                http_code,
                                CONNECTOR_NAME,
                            ))?;
                        Ok(Self {
                            resource_common_data: PaymentFlowData {
                                status,
                                connector_response: Some(connector_response),
                                ..router_data.resource_common_data.clone()
                            },
                            request: SetupMandateRequestData {
                                integrity_object: Some(SetupMandateIntegrityObject {
                                    amount: Some(verified.amount()),
                                    currency: verified.currency(),
                                }),
                                ..router_data.request.clone()
                            },
                            // RepeatPayment runs on the brand NTID; Rapid Connect keeps no mandate id.
                            response: Ok(PaymentsResponseData::TransactionResponse {
                                resource_id: ResponseId::ConnectorTransactionId(reference_id),
                                redirection_data: None,
                                connector_metadata: None,
                                mandate_reference: None,
                                network_txn_id: credit.network_transaction_id(),
                                network_txn_link_id: credit.network_transaction_link_id(),
                                connector_response_reference_id: None,
                                incremental_authorization_allowed: None,
                                splits: None,
                                status_code: http_code,
                                payment_account_reference: None,
                            }),
                            ..item.router_data
                        })
                    }
                    None => Ok(failed_router_data(
                        item.router_data,
                        declined(
                            failure_kind(response_code),
                            credit.response.as_ref(),
                            credit.merchant_advice_code(),
                            "CreditResponse without RespGrp",
                        ),
                    )),
                }
            }
        }
    }
}

// =============================================================================
// REFUND REQUEST: standalone online credit
// =============================================================================

/// The typed GMF (masked when logged) and the rendered Datawire XML that is sent.
#[derive(Debug, Serialize)]
pub struct RapidconnectRefundRequest {
    gmf: GmfCreditRequest,
    #[serde(skip)]
    xml: Secret<String>,
}

impl RapidconnectRefundRequest {
    pub fn xml(&self) -> String {
        self.xml.peek().clone()
    }
}

impl PaymentSource {
    fn is_amex_token(&self) -> bool {
        matches!(
            self,
            Self::Wallet(WalletPayment {
                network: WalletNetwork::Amex,
                ..
            }) | Self::NetworkToken(NetworkTokenPayment {
                network: WalletNetwork::Amex,
                ..
            })
        )
    }

    /// An Amex token refund has no Token Block A, which POS 08 requires (staging RE0792), so it goes as keyed.
    fn refund_pos_entry_mode(&self) -> PosEntryMode {
        match self.is_amex_token() {
            true => PosEntryMode::ManualKeyEntry,
            false => self.pos_entry_mode(),
        }
    }

    /// UMF 19.1.1: EcommTxnInd 05 needs POS 08, so the keyed Amex token refund sends 03.
    fn refund_ecommerce_indicator(
        &self,
        metadata: &RapidconnectAuthMetadata,
    ) -> Option<WireValue<EcommerceIndicator>> {
        match self.is_amex_token() {
            true => Some(WireValue::Sent(EcommerceIndicator::ChannelEncrypted)),
            false => metadata.follow_up_ecommerce_indicator(),
        }
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        RapidconnectRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for RapidconnectRefundRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: RapidconnectRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        let auth = RapidconnectAuthType::try_from(&router_data.connector_config)?;
        let terminal = EcommerceTerminal::try_from(ChannelRequest {
            auth: &auth,
            payment_channel: None,
        })?;
        // RefNum and OrderNum are the refund's own reference id.
        let reference = ReferenceNumber::try_from(
            router_data
                .resource_common_data
                .connector_request_reference_id
                .as_str(),
        )?;
        let metadata = RapidconnectAuthMetadata::try_from(
            router_data
                .resource_common_data
                .connector_feature_data
                .as_ref(),
        )?;
        // A Rapid Connect Refund is a standalone credit, so it needs the card.
        let payment_method = request.payment_method_data.as_ref().ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "payment_method",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "rapidconnect needs the card number to capture, void or refund a payment"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })
        })?;
        // The Authorize's wallet channel decides POS entry mode and terminal category, as on Capture and Void.
        let source = PaymentSource::try_from(payment_method)?
            .with_channel(metadata.wallet_channel.unwrap_or_default());
        let account_number = source.required_account_number()?;
        // UMF 3.2.2: keyed transactions carry the expiry.
        let expiry_date = source.expiry_date().cloned().ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "payment_method card expiry",
                context: error_context("UMF 3.2.2: a keyed Refund must carry the card expiry"),
            })
        })?;
        let amount = wire_amount(&request.refund_money)?;
        let stan = Stan::random().0;
        let timestamps = TransactionTimestamps::now()?;

        let gmf = GmfCreditRequest {
            xmlns: requests::GMF_NAMESPACE,
            credit_request: CreditRequest {
                common: CommonGroup {
                    payment_type: PaymentType::Credit,
                    reversal_indicator: None,
                    transaction_type: TransactionType::Refund,
                    local_date_time: timestamps.local,
                    transmission_date_time: timestamps.transmission,
                    stan: stan.clone(),
                    reference_number: reference.0.clone(),
                    order_number: reference.0,
                    tpp_id: auth.tpp_id.clone(),
                    terminal_id: auth.terminal_id.clone(),
                    merchant_id: terminal.merchant_id.clone(),
                    merchant_category_code: auth.merchant_record.category_code()?,
                    pos_entry_mode: source.refund_pos_entry_mode(),
                    pos_condition_code: PosConditionCode::Ecommerce,
                    terminal_category: source.terminal_category(),
                    // E-commerce has no terminal, so UMF allows only these values for TermEntryCapablt, TermLocInd and CardCaptCap.
                    terminal_entry_capability: TerminalEntryCapability::TerminalNotUsed,
                    amount,
                    currency: request.refund_money.currency(),
                    terminal_location: TerminalLocation::OffPremises,
                    card_capture_capability: CardCaptureCapability::NoCaptureCapability,
                    group_id: auth.group_id.clone(),
                    // UMF 3.1.35 / 3.1.36: the wallet fields repeat on Refunds.
                    digital_wallet_indicator: source.digital_wallet_indicator(),
                    digital_wallet_program: source.digital_wallet_program(),
                    // Staging: TranInit on a Refund is RE3029.
                    transaction_initiation: None,
                    refund_type: Some(RefundType::Online),
                    transaction_link_id: None,
                },
                // UMF 4.1.x: merchant name and address must be present in refunds.
                bill_payment: None,
                merchant_override: auth.merchant_record.group()?,
                card: CardGroup {
                    account_number: Some(account_number),
                    expiry_date: Some(expiry_date),
                    card_type: source.card_type(),
                    avs_result: None,
                    cvv_indicator: None,
                    cvv: None,
                    cvv_result: None,
                },
                additional_amounts: Vec::new(),
                token: None,
                ecommerce: EcommerceGroup {
                    transaction_indicator: source.refund_ecommerce_indicator(&metadata),
                    customer_service_phone_number: auth
                        .merchant_record
                        .customer_service_phone_number()?,
                    website_url: Some(website_url(terminal.website_url, source.card_type())?),
                },
                secure_transaction: None,
                brand: None,
                customer_info: None,
                original_authorization: None,
            },
        };

        Ok(Self {
            xml: datawire_envelope(&auth, &terminal, &stan, &gmf)?,
            gmf,
        })
    }
}

// =============================================================================
// REFUND RESPONSE
// =============================================================================

/// Refund status for an approved response code; any other code is a failed or unknown outcome.
fn approved_refund_status(response_code: &ResponseCode) -> Option<RefundStatus> {
    match response_code {
        ResponseCode::Approved | ResponseCode::ApprovedVip => Some(RefundStatus::Success),
        // A refund is never partially approved; Prism has no partial refund status.
        ResponseCode::PartiallyApproved
        | ResponseCode::IssuerTimedOut
        | ResponseCode::Unrecognized(_) => None,
    }
}

impl TryFrom<ResponseRouterData<RapidconnectRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<RapidconnectRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let http_code = item.http_code;
        let router_data = &item.router_data;
        let reference_id = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        // 911 and Datawire timeouts leave the refund Pending (UMF 25.2).
        let failed_router_data = |mut router_data: Self, failed: FailedOutcome| {
            let refund_status = failed.kind.refund_status();
            router_data.resource_common_data.status = refund_status;
            router_data.response = Err(failed.into_flow_error_response(
                http_code,
                &reference_id,
                FlowStatus::Refund(refund_status),
            ));
            router_data
        };

        match gmf_message(&item.response, http_code)? {
            Err(not_answered) => Ok(failed_router_data(item.router_data, not_answered)),
            Ok(GmfMessage::Reversal(_)) => {
                Err(error_stack::report!(utils::response_deserialization_fail(
                    http_code,
                    "rapidconnect: ReversalResponse to a Refund",
                )))
            }
            Ok(GmfMessage::Reject(reject)) => Ok(failed_router_data(
                item.router_data,
                declined(
                    FailureKind::Failed,
                    reject.response.as_ref(),
                    None,
                    "RejectResponse without RespGrp",
                ),
            )),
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
                match approved_refund_status(response_code) {
                    Some(refund_status) => {
                        let refunded = approved_money(credit, http_code)?;
                        Ok(Self {
                            resource_common_data: RefundFlowData {
                                status: refund_status,
                                ..router_data.resource_common_data.clone()
                            },
                            request: RefundsData {
                                integrity_object: Some(RefundIntegrityObject {
                                    refund_amount: refunded.amount(),
                                    currency: refunded.currency(),
                                }),
                                ..router_data.request.clone()
                            },
                            response: Ok(RefundsResponseData {
                                connector_refund_id: reference_id,
                                refund_status,
                                status_code: http_code,
                                acquirer_reference_number: None,
                            }),
                            ..item.router_data
                        })
                    }
                    None => Ok(failed_router_data(
                        item.router_data,
                        declined(
                            failure_kind(response_code),
                            credit.response.as_ref(),
                            credit.merchant_advice_code(),
                            "CreditResponse without RespGrp",
                        ),
                    )),
                }
            }
        }
    }
}

// =============================================================================
// REPEAT PAYMENT REQUEST: merchant-initiated payment on the NTID
// =============================================================================

/// The typed GMF (masked when logged) and the rendered Datawire XML that is sent.
#[derive(Debug, Serialize)]
pub struct RapidconnectRepeatPaymentRequest {
    gmf: GmfCreditRequest,
    #[serde(skip)]
    xml: Secret<String>,
}

impl RapidconnectRepeatPaymentRequest {
    pub fn xml(&self) -> String {
        self.xml.peek().clone()
    }
}

impl TryFrom<CardType> for WalletNetwork {
    type Error = Report<IntegrationError>;

    fn try_from(card_type: CardType) -> Result<Self, Self::Error> {
        match card_type {
            CardType::Visa => Ok(Self::Visa),
            CardType::MasterCard => Ok(Self::Mastercard),
            CardType::Amex => Ok(Self::Amex),
            CardType::Discover => Ok(Self::Discover),
            CardType::Jcb => Ok(Self::Jcb),
            CardType::Diners => Err(not_supported("Wallet card network Diners".to_string())),
        }
    }
}

impl From<TokenSource> for DigitalWalletProgram {
    fn from(source: TokenSource) -> Self {
        match source {
            TokenSource::ApplePay => Self::ApplePay,
            TokenSource::GooglePay => Self::GooglePay,
        }
    }
}

/// The card brand from the network Hyperswitch sent, else from the card number.
fn repeat_payment_card_type(
    network: Option<CardNetwork>,
    issuer: impl FnOnce() -> Result<CardIssuer, Report<IntegrationError>>,
) -> Result<CardType, Report<IntegrationError>> {
    match network {
        Some(network) => CardType::try_from(network),
        None => issuer().and_then(CardType::try_from),
    }
}

/// The stored card, decrypted wallet token or network token a RepeatPayment charges; none has a CVV or cryptogram.
struct RepeatPaymentMethod<'a, T: PaymentMethodDataTypes>(&'a PaymentMethodData<T>);

impl<T: PaymentMethodDataTypes> TryFrom<RepeatPaymentMethod<'_, T>> for PaymentSource {
    type Error = Report<IntegrationError>;

    fn try_from(payment_method: RepeatPaymentMethod<'_, T>) -> Result<Self, Self::Error> {
        match payment_method.0 {
            PaymentMethodData::CardDetailsForNetworkTransactionId(card) => {
                Ok(Self::Card(CardPayment {
                    card_type: repeat_payment_card_type(card.card_network.clone(), || {
                        card.get_card_issuer()
                    })?,
                    account_number: Some(Secret::new(card.card_number.peek().to_string())),
                    expiry_date: Some(card.get_expiry_date_as_yyyymm("")),
                    cvv: None,
                }))
            }
            PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(token) => {
                let card_type = repeat_payment_card_type(token.card_network.clone(), || {
                    token.get_card_issuer()
                })?;
                let account_number = Some(Secret::new(token.decrypted_token.peek().to_string()));
                let expiry_date = Some(token.get_expiry_date_as_yyyymm(""));
                // Without the wallet it came from, the token is charged like a card.
                match token.token_source.clone() {
                    Some(source) => Ok(Self::Wallet(WalletPayment {
                        program: source.into(),
                        network: WalletNetwork::try_from(card_type)?,
                        account_number,
                        expiry_date,
                        cryptogram: None,
                        eci: token.eci.clone(),
                        channel: WalletChannel::default(),
                    })),
                    None => Ok(Self::Card(CardPayment {
                        card_type,
                        account_number,
                        expiry_date,
                        cvv: None,
                    })),
                }
            }
            // UMF 29.1: a card-on-file token payment after a CIT that carried the cryptogram.
            PaymentMethodData::NetworkToken(token) => Ok(Self::NetworkToken(NetworkTokenPayment {
                cryptogram: None,
                ..NetworkTokenPayment::try_from(token)?
            })),
            _ => Err(not_supported(
                "RepeatPayment with this payment method".to_string(),
            )),
        }
    }
}

impl PaymentSource {
    /// An MIT is channel encrypted, except Mastercard payment tokens (07).
    fn merchant_initiated_ecommerce_indicator(
        &self,
        plan: MerchantInitiatedPlan,
    ) -> Option<EcommerceIndicator> {
        let card_type = self.card_type();
        match (card_type, plan.bill_payment(card_type), self) {
            // UMF 19.1.1: not permitted with a Visa Recurring or Installment bill payment.
            (
                CardType::Visa,
                Some(BillPaymentIndicator::Recurring | BillPaymentIndicator::Installment),
                _,
            ) => None,
            (
                _,
                _,
                Self::Wallet(WalletPayment {
                    network: WalletNetwork::Mastercard,
                    ..
                })
                | Self::NetworkToken(NetworkTokenPayment {
                    network: WalletNetwork::Mastercard,
                    ..
                }),
            ) => Some(EcommerceIndicator::MastercardDigitalEnablement),
            _ => Some(EcommerceIndicator::ChannelEncrypted),
        }
    }

    /// UMF 19.2.7: a Mastercard payment token MIT sends UCAFCollectInd 8.
    fn merchant_initiated_ucaf_collection(&self) -> Option<UcafCollection> {
        match self {
            Self::Wallet(WalletPayment {
                network: WalletNetwork::Mastercard,
                ..
            })
            | Self::NetworkToken(NetworkTokenPayment {
                network: WalletNetwork::Mastercard,
                ..
            }) => Some(UcafCollection::MerchantInitiated),
            Self::Card(_) | Self::Wallet(_) | Self::NetworkToken(_) => None,
        }
    }
}

/// UMF Additional Amount Type: every Discover-network MIT must send the original approved amount as FirstAuthAmt.
fn discover_first_authorization_amount(
    card_type: CardType,
    original_money: Option<&Money>,
) -> Result<Vec<AdditionalAmountGroup>, Report<IntegrationError>> {
    match card_type {
        CardType::Discover | CardType::Diners | CardType::Jcb => {
            let money = original_money.ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingRequiredField {
                    field_name: "recurring_mandate_payment_data.original_payment_authorized_amount",
                    context: error_context(
                        "UMF: a Discover merchant-initiated payment must send the original approved amount as FirstAuthAmt",
                    ),
                })
            })?;
            Ok(vec![AdditionalAmountGroup {
                amount: wire_amount(money)?,
                currency: money.currency(),
                amount_type: AdditionalAmountType::FirstAuthAmt,
            }])
        }
        CardType::Visa | CardType::MasterCard | CardType::Amex => Ok(Vec::new()),
    }
}

/// The brand NTID (and Mastercard TxnLinkID) an MIT refers to.
struct NetworkMandate<'a> {
    network_transaction_id: &'a String,
    transaction_link_id: Option<&'a String>,
}

/// Rapid Connect charges an MIT on the brand NTID, with a card or a network token; it keeps no mandate of its own.
fn network_mandate(
    reference: &MandateReferenceId,
) -> Result<NetworkMandate<'_>, Report<IntegrationError>> {
    match reference {
        MandateReferenceId::NetworkMandateId(network) => Ok(NetworkMandate {
            network_transaction_id: &network.network_transaction_id,
            transaction_link_id: network.transaction_link_id.as_ref(),
        }),
        MandateReferenceId::NetworkTokenWithNTI(token) => Ok(NetworkMandate {
            network_transaction_id: &token.network_transaction_id,
            transaction_link_id: token.transaction_link_id.as_ref(),
        }),
        MandateReferenceId::ConnectorMandateId(_) => Err(not_supported(
            "RepeatPayment without a network transaction id".to_string(),
        )),
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        RapidconnectRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for RapidconnectRepeatPaymentRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: RapidconnectRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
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
        let mandate = network_mandate(&request.mandate_reference)?;
        let source = PaymentSource::try_from(RepeatPaymentMethod(&request.payment_method_data))?;
        let card_type = source.card_type();
        // Manual capture sends an Authorization, automatic a Sale.
        let authorization_kind = AuthorizationKind::try_from(request.capture_method)?;
        let plan = MerchantInitiatedPlan::try_from(request.mit_category.clone())?;
        let stored_credential = Some(StoredCredentialUse::MerchantInitiated(plan));
        let profile = PaymentProfile {
            source: &source,
            stored_credential,
        };
        let amount = wire_amount(&request.money)?;
        let stan = Stan::random().0;
        let timestamps = TransactionTimestamps::now()?;

        let gmf = GmfCreditRequest {
            xmlns: requests::GMF_NAMESPACE,
            credit_request: CreditRequest {
                common: CommonGroup {
                    payment_type: PaymentType::Credit,
                    reversal_indicator: None,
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
                    pos_entry_mode: profile.pos_entry_mode(),
                    pos_condition_code: profile.pos_condition_code(),
                    terminal_category: profile.terminal_category(),
                    // E-commerce has no terminal, so UMF allows only these values for TermEntryCapablt, TermLocInd and CardCaptCap.
                    terminal_entry_capability: TerminalEntryCapability::TerminalNotUsed,
                    amount,
                    currency: request.money.currency(),
                    terminal_location: TerminalLocation::OffPremises,
                    card_capture_capability: CardCaptureCapability::NoCaptureCapability,
                    group_id: auth.group_id.clone(),
                    digital_wallet_indicator: profile.digital_wallet_indicator(),
                    // Every wallet MIT names its wallet.
                    digital_wallet_program: source.digital_wallet_program(),
                    transaction_initiation: profile.transaction_initiation(),
                    refund_type: None,
                    // UMF 3.1.69: the Mastercard TxnLinkID of the customer-initiated payment.
                    transaction_link_id: mandate.transaction_link_id.cloned(),
                },
                bill_payment: profile.bill_payment_group(),
                merchant_override: auth.merchant_record.group()?,
                card: source.card_group(),
                additional_amounts: discover_first_authorization_amount(
                    card_type,
                    request
                        .recurring_mandate_payment_data
                        .as_ref()
                        .and_then(|data| data.original_payment_authorized_money.as_ref()),
                )?,
                token: None,
                ecommerce: EcommerceGroup {
                    transaction_indicator: source
                        .merchant_initiated_ecommerce_indicator(plan)
                        .map(WireValue::Sent),
                    customer_service_phone_number: auth
                        .merchant_record
                        .customer_service_phone_number()?,
                    website_url: Some(website_url(terminal.website_url, card_type)?),
                },
                secure_transaction: source.merchant_initiated_ucaf_collection().map(|ucaf| {
                    SecureTransactionGroup {
                        ucaf_collection: Some(WireValue::Sent(ucaf)),
                        ..Default::default()
                    }
                }),
                brand: Option::<BrandGroup>::from(&BrandGroupInput {
                    card_type,
                    authorization_kind,
                    stored_credential,
                    network_transaction_id: Some(mandate.network_transaction_id.clone()),
                    original: None,
                    amount_adjustment: AmountAdjustment::default(),
                }),
                customer_info: customer_info_group(&router_data.resource_common_data)?,
                original_authorization: None,
            },
        };

        Ok(Self {
            xml: datawire_envelope(&auth, &terminal, &stan, &gmf)?,
            gmf,
        })
    }
}

// =============================================================================
// REPEAT PAYMENT RESPONSE: like Authorize, so Capture and Void can follow it
// =============================================================================

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<RapidconnectRepeatPaymentResponse, Self>>
    for RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<RapidconnectRepeatPaymentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let http_code = item.http_code;
        let router_data = &item.router_data;
        let request = &router_data.request;
        let reference_id = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();
        let handling_failed =
            utils::response_handling_fail_for_connector(http_code, CONNECTOR_NAME);
        let request_failed =
            |error: Report<IntegrationError>| error.change_context(handling_failed.clone());
        let authorization_kind =
            AuthorizationKind::try_from(request.capture_method).map_err(request_failed)?;

        let failed_router_data = |mut router_data: Self, failed: FailedOutcome| {
            let status = failed.kind.status(AttemptStatus::Failure);
            router_data.resource_common_data.status = status;
            router_data.response =
                Err(failed.into_error_response(http_code, &reference_id, status));
            router_data
        };

        match gmf_message(&item.response, http_code)? {
            Err(not_answered) => Ok(failed_router_data(item.router_data, not_answered)),
            Ok(GmfMessage::Reversal(_)) => {
                Err(error_stack::report!(utils::response_deserialization_fail(
                    http_code,
                    "rapidconnect: ReversalResponse to a RepeatPayment",
                )))
            }
            Ok(GmfMessage::Reject(reject)) => Ok(failed_router_data(
                item.router_data,
                declined(
                    FailureKind::Failed,
                    reject.response.as_ref(),
                    None,
                    "RejectResponse without RespGrp",
                ),
            )),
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
                        let source = PaymentSource::try_from(RepeatPaymentMethod(
                            &request.payment_method_data,
                        ))
                        .map_err(request_failed)?;
                        let plan = MerchantInitiatedPlan::try_from(request.mit_category.clone())
                            .map_err(request_failed)?;
                        let mandate =
                            network_mandate(&request.mandate_reference).map_err(request_failed)?;
                        let metadata = credit.authorization_metadata(
                            response_code,
                            SentAuthorizationValues {
                                ecomm_txn_ind: source.merchant_initiated_ecommerce_indicator(plan),
                                ucaf_collection: source.merchant_initiated_ucaf_collection(),
                                wallet_channel: None,
                                estimated_authorization: false,
                                authorized_money: None,
                            },
                            http_code,
                        )?;
                        let metadata = serde_json::to_value(metadata)
                            .change_context(handling_failed.clone())?;
                        let connector_response = credit
                            .connector_response(&request.payment_method_data)
                            .change_context(handling_failed)?;
                        let approved = approved_money(credit, http_code)?;
                        let (captured_money, capturable_money) = match authorization_kind {
                            AuthorizationKind::Sale => (Some(approved.clone()), None),
                            AuthorizationKind::Authorization => (None, Some(approved.clone())),
                            AuthorizationKind::Verification => (None, None),
                        };
                        Ok(Self {
                            resource_common_data: PaymentFlowData {
                                status,
                                captured_money,
                                capturable_money,
                                connector_response: Some(connector_response),
                                ..router_data.resource_common_data.clone()
                            },
                            request: RepeatPaymentData {
                                integrity_object: Some(RepeatPaymentIntegrityObject {
                                    amount: approved.amount(),
                                    currency: approved.currency(),
                                    mandate_reference: mandate.network_transaction_id.clone(),
                                }),
                                ..request.clone()
                            },
                            response: Ok(PaymentsResponseData::TransactionResponse {
                                resource_id: ResponseId::ConnectorTransactionId(reference_id),
                                redirection_data: None,
                                connector_metadata: Some(metadata),
                                mandate_reference: None,
                                network_txn_id: credit.network_transaction_id(),
                                network_txn_link_id: credit.network_transaction_link_id(),
                                connector_response_reference_id: None,
                                incremental_authorization_allowed: None,
                                splits: None,
                                status_code: http_code,
                                payment_account_reference: None,
                            }),
                            ..item.router_data
                        })
                    }
                    None => Ok(failed_router_data(
                        item.router_data,
                        declined(
                            failure_kind(response_code),
                            credit.response.as_ref(),
                            credit.merchant_advice_code(),
                            "CreditResponse without RespGrp",
                        ),
                    )),
                }
            }
        }
    }
}

// =============================================================================
// INCREMENTAL AUTHORIZATION: an Authorization raising the amount of an earlier one (D68)
// =============================================================================

/// The typed GMF (masked when logged) and the rendered Datawire XML that is sent.
#[derive(Debug, Serialize)]
pub struct RapidconnectIncrementalAuthorizationRequest {
    gmf: GmfCreditRequest,
    #[serde(skip)]
    xml: Secret<String>,
}

impl RapidconnectIncrementalAuthorizationRequest {
    pub fn xml(&self) -> String {
        self.xml.peek().clone()
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        RapidconnectRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for RapidconnectIncrementalAuthorizationRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: RapidconnectRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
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
            payment_channel: None,
        })?;
        let original_reference = request
            .connector_transaction_id
            .get_connector_transaction_id()
            .change_context(IntegrationError::MissingRequiredField {
                field_name: "connector_transaction_id",
                context: error_context(
                    "an incremental authorization needs the reference number of the authorization it raises",
                ),
            })?;
        let reference = ReferenceNumber::try_from(original_reference.as_str())?;
        let metadata = RapidconnectAuthMetadata::try_from(request.connector_feature_data.as_ref())?;
        // UMF 13.1.12, 16.1.10, 17.1.6: only an Authorization sent with EstAuth/PreAuth can be raised.
        let amount_adjustment = metadata
            .estimated_authorization
            .then_some(AmountAdjustment {
                estimated: true,
                incremental: true,
            })
            .ok_or_else(|| {
                not_supported(
                    "Incremental authorization of a payment authorized without request_incremental_authorization"
                        .to_string(),
                )
            })?;
        let source = PaymentSource::try_from(FollowUpPaymentMethod {
            payment_method: request.payment_method_data.as_ref(),
            saved: None,
        })?
        .with_channel(metadata.wallet_channel.unwrap_or_default());
        let account_number = source.required_account_number()?;
        let expiry_date = source.expiry_date().cloned().ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "payment_method card expiry",
                context: error_context(
                    "UMF 3.2.2: an incremental authorization carries the card expiry"
                ),
            })
        })?;
        // UMF 3.1.10: TxnAmt is the increase; TotalAuthAmt the new total (Appendix D 25.3.4).
        let increase =
            request.additional_money.as_ref().ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingRequiredField {
                    field_name: "additional_amount",
                    context: error_context(
                        "an incremental authorization sends the increase as TxnAmt",
                    ),
                })
            })?;
        let total = &request.money;
        let first_authorized_money = metadata.first_authorization_money(amount_adjustment, total);
        let amount_group = |money: &Money, amount_type| -> Result<_, Report<IntegrationError>> {
            Ok(AdditionalAmountGroup {
                amount: wire_amount(money)?,
                currency: money.currency(),
                amount_type,
            })
        };
        let profile = PaymentProfile {
            source: &source,
            stored_credential: None,
        };
        let stan = Stan::random().0;
        let timestamps = TransactionTimestamps::now()?;

        let gmf = GmfCreditRequest {
            xmlns: requests::GMF_NAMESPACE,
            credit_request: CreditRequest {
                common: CommonGroup {
                    payment_type: PaymentType::Credit,
                    reversal_indicator: None,
                    transaction_type: TransactionType::Authorization,
                    local_date_time: timestamps.local,
                    transmission_date_time: timestamps.transmission,
                    stan: stan.clone(),
                    // UMF 3.1.7 / 3.1.8: the Authorization's RefNum and OrderNum.
                    reference_number: reference.0.clone(),
                    order_number: reference.0,
                    tpp_id: auth.tpp_id.clone(),
                    terminal_id: auth.terminal_id.clone(),
                    merchant_id: terminal.merchant_id.clone(),
                    merchant_category_code: auth.merchant_record.category_code()?,
                    pos_entry_mode: profile.pos_entry_mode(),
                    pos_condition_code: profile.pos_condition_code(),
                    terminal_category: profile.terminal_category(),
                    // E-commerce has no terminal, so UMF allows only these values for TermEntryCapablt, TermLocInd and CardCaptCap.
                    terminal_entry_capability: TerminalEntryCapability::TerminalNotUsed,
                    amount: wire_amount(increase)?,
                    currency: increase.currency(),
                    terminal_location: TerminalLocation::OffPremises,
                    card_capture_capability: CardCaptureCapability::NoCaptureCapability,
                    group_id: auth.group_id.clone(),
                    digital_wallet_indicator: profile.digital_wallet_indicator(),
                    digital_wallet_program: source.digital_wallet_program(),
                    transaction_initiation: amount_adjustment
                        .transaction_initiation(profile.transaction_initiation()),
                    refund_type: None,
                    // UMF 3.1.69: incremental authorizations repeat the TxnLinkID the Authorization returned.
                    transaction_link_id: request.network_transaction_link_id.clone(),
                },
                bill_payment: None,
                merchant_override: auth.merchant_record.group()?,
                // A follow-up has no CVV.
                card: CardGroup {
                    account_number: Some(account_number),
                    expiry_date: Some(expiry_date),
                    card_type: source.card_type(),
                    avs_result: None,
                    cvv_indicator: None,
                    cvv: None,
                    cvv_result: None,
                },
                additional_amounts: vec![
                    amount_group(first_authorized_money, AdditionalAmountType::FirstAuthAmt)?,
                    amount_group(total, AdditionalAmountType::TotalAuthAmt)?,
                ],
                token: None,
                ecommerce: EcommerceGroup {
                    transaction_indicator: metadata.follow_up_ecommerce_indicator(),
                    customer_service_phone_number: auth
                        .merchant_record
                        .customer_service_phone_number()?,
                    website_url: Some(website_url(terminal.website_url, source.card_type())?),
                },
                secure_transaction: None,
                brand: Option::<BrandGroup>::from(&BrandGroupInput {
                    card_type: source.card_type(),
                    authorization_kind: AuthorizationKind::Authorization,
                    stored_credential: None,
                    network_transaction_id: request.network_transaction_id.clone(),
                    original: Some(OriginalAuthorizationValues {
                        returned: &metadata.returned,
                        message: FollowUpMessage::IncrementalAuthorization,
                    }),
                    amount_adjustment,
                }),
                customer_info: None,
                // Staging: only OrigSTAN is allowed here (the rest is RE008).
                original_authorization: Some(OriginalAuthorizationGroup {
                    auth_id: None,
                    local_date_time: None,
                    transmission_date_time: None,
                    stan: metadata.stan.clone(),
                    response_code: None,
                }),
            },
        };

        Ok(Self {
            xml: datawire_envelope(&auth, &terminal, &stan, &gmf)?,
            gmf,
        })
    }
}

impl TryFrom<ResponseRouterData<RapidconnectIncrementalAuthorizationResponse, Self>>
    for RouterDataV2<
        IncrementalAuthorization,
        PaymentFlowData,
        PaymentsIncrementalAuthorizationData,
        PaymentsResponseData,
    >
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<RapidconnectIncrementalAuthorizationResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let http_code = item.http_code;
        let reference_id = item
            .router_data
            .request
            .connector_transaction_id
            .get_connector_transaction_id()
            .change_context(utils::response_handling_fail_for_connector(
                http_code,
                CONNECTOR_NAME,
            ))?;

        // The Authorization stays as it was when the increase is declined; an unknown outcome is unresolved.
        let failed_router_data = |mut router_data: Self, failed: FailedOutcome| {
            router_data.response = match failed.kind {
                FailureKind::Failed => Err(failed.into_error_response(
                    http_code,
                    &reference_id,
                    AttemptStatus::Authorized,
                )),
                FailureKind::Unknown => {
                    Ok(PaymentsResponseData::IncrementalAuthorizationResponse {
                        status: AuthorizationStatus::Unresolved,
                        connector_authorization_id: None,
                        status_code: http_code,
                    })
                }
            };
            router_data
        };

        match gmf_message(&item.response, http_code)? {
            Err(not_answered) => Ok(failed_router_data(item.router_data, not_answered)),
            Ok(GmfMessage::Reversal(_)) => {
                Err(error_stack::report!(utils::response_deserialization_fail(
                    http_code,
                    "rapidconnect: ReversalResponse to an incremental authorization",
                )))
            }
            Ok(GmfMessage::Reject(reject)) => Ok(failed_router_data(
                item.router_data,
                declined(
                    FailureKind::Failed,
                    reject.response.as_ref(),
                    None,
                    "RejectResponse without RespGrp",
                ),
            )),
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
                match response_code {
                    ResponseCode::Approved | ResponseCode::ApprovedVip => {
                        let mut router_data = item.router_data;
                        router_data.resource_common_data.status = AttemptStatus::Authorized;
                        router_data.response =
                            Ok(PaymentsResponseData::IncrementalAuthorizationResponse {
                                status: AuthorizationStatus::Success,
                                connector_authorization_id: credit
                                    .response
                                    .as_ref()
                                    .and_then(|group| group.auth_id.clone()),
                                status_code: http_code,
                            });
                        Ok(router_data)
                    }
                    // No partial increase was requested, so a partial approval is a decline (D15d).
                    ResponseCode::PartiallyApproved
                    | ResponseCode::IssuerTimedOut
                    | ResponseCode::Unrecognized(_) => Ok(failed_router_data(
                        item.router_data,
                        declined(
                            failure_kind(response_code),
                            credit.response.as_ref(),
                            credit.merchant_advice_code(),
                            "CreditResponse without RespGrp",
                        ),
                    )),
                }
            }
        }
    }
}
