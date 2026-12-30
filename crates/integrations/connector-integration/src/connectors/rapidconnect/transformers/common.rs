use super::*;

// =============================================================================
// CONNECTOR CONFIG
// =============================================================================

pub(super) const CONNECTOR_NAME: &str = "rapidconnect";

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
pub(super) struct EcommerceTerminal<'a> {
    pub(super) merchant_id: &'a Secret<String>,
    pub(super) datawire_id: &'a Secret<String>,
    pub(super) website_url: &'a str,
}

/// Payment channel asked for by the terminal config and by the payment itself.
pub(super) struct ChannelRequest<'a> {
    pub(super) auth: &'a RapidconnectAuthType,
    pub(super) payment_channel: Option<&'a PaymentChannel>,
}

/// MOTO is not implemented: a payment sent on a mail or telephone order channel is refused.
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
            (RapidconnectPaymentChannel::Ecommerce { .. }, true) => {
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

pub(in crate::connectors::rapidconnect) struct FieldFormat {
    pub(super) field_name: &'static str,
    pub(super) length: RangeInclusive<usize>,
    pub(super) allowed: AllowedCharacters,
    pub(super) rule: &'static str,
}

impl FieldFormat {
    pub(in crate::connectors::rapidconnect) fn check(
        &self,
        value: &str,
    ) -> Result<(), Report<IntegrationError>> {
        let valid = self.length.contains(&value.chars().count())
            && value.chars().all(|c| self.allowed.allows(c));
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

    pub(super) fn checked(&self, value: String) -> Result<String, Report<IntegrationError>> {
        self.check(&value).map(|()| value)
    }

    pub(super) fn checked_secret(
        &self,
        value: Secret<String>,
    ) -> Result<Secret<String>, Report<IntegrationError>> {
        self.check(value.peek()).map(|()| value)
    }
}

/// Characters a field may hold, as its UMF definition states.
pub(super) enum AllowedCharacters {
    Any,
    Digits,
    Alphanumeric,
    /// UMF 4.1.6 / 20.1.2: postal codes allow only letters, digits and spaces.
    AlphanumericOrSpace,
}

impl AllowedCharacters {
    fn allows(&self, c: char) -> bool {
        match self {
            Self::Any => true,
            Self::Digits => c.is_ascii_digit(),
            Self::Alphanumeric => c.is_ascii_alphanumeric(),
            Self::AlphanumericOrSpace => c.is_ascii_alphanumeric() || c == ' ',
        }
    }
}

pub(super) const REFERENCE_ID: FieldFormat = FieldFormat {
    field_name: "connector_request_reference_id",
    length: 1..=12,
    allowed: AllowedCharacters::Digits,
    rule: "1-12 digits (sent as RefNum and OrderNum)",
};
pub(super) const TERMINAL_ID: FieldFormat = FieldFormat {
    field_name: "terminal_id",
    length: 1..=8,
    allowed: AllowedCharacters::Alphanumeric,
    rule: "1-8 letters or digits",
};
pub(in crate::connectors::rapidconnect) const BILLING_LINE1: FieldFormat = FieldFormat {
    field_name: "payment_method_data.billing.address.line1",
    length: 1..=30,
    allowed: AllowedCharacters::Any,
    rule: "1-30 characters",
};
pub(in crate::connectors::rapidconnect) const BILLING_ZIP: FieldFormat = FieldFormat {
    field_name: "payment_method_data.billing.address.zip",
    length: 1..=9,
    allowed: AllowedCharacters::AlphanumericOrSpace,
    rule: "1-9 letters, digits or spaces",
};
pub(super) const WEBSITE_URL: FieldFormat = FieldFormat {
    field_name: "merchant_website_url",
    length: 1..=32,
    allowed: AllowedCharacters::Any,
    rule: "1-32 characters",
};
pub(in crate::connectors::rapidconnect) const WEBSITE_URL_VISA_DISCOVER: FieldFormat =
    FieldFormat {
        field_name: "merchant_website_url",
        length: 1..=13,
        allowed: AllowedCharacters::Any,
        rule: "1-13 characters for Visa and Discover cards",
    };
pub(super) const CUSTOMER_SERVICE_PHONE: FieldFormat = FieldFormat {
    field_name: "customer_service_phone_number",
    length: 1..=10,
    allowed: AllowedCharacters::Digits,
    rule: "1-10 digits",
};
pub(super) const MERCHANT_CATEGORY_CODE: FieldFormat = FieldFormat {
    field_name: "merchant_category_code",
    length: 4..=4,
    allowed: AllowedCharacters::Digits,
    rule: "exactly 4 digits",
};
pub(super) const MERCHANT_NAME: FieldFormat = FieldFormat {
    field_name: "merchant_name",
    length: 1..=38,
    allowed: AllowedCharacters::Any,
    rule: "1-38 characters",
};
pub(super) const MERCHANT_STREET_ADDRESS: FieldFormat = FieldFormat {
    field_name: "merchant_street_address",
    length: 1..=30,
    allowed: AllowedCharacters::Any,
    rule: "1-30 characters",
};
pub(super) const MERCHANT_CITY: FieldFormat = FieldFormat {
    field_name: "merchant_city",
    length: 1..=20,
    allowed: AllowedCharacters::Any,
    rule: "1-20 characters",
};
pub(super) const MERCHANT_STATE: FieldFormat = FieldFormat {
    field_name: "merchant_state",
    length: 2..=2,
    allowed: AllowedCharacters::Alphanumeric,
    rule: "exactly 2 letters or digits",
};
pub(super) const MERCHANT_POSTAL_CODE: FieldFormat = FieldFormat {
    field_name: "merchant_postal_code",
    length: 1..=9,
    allowed: AllowedCharacters::AlphanumericOrSpace,
    rule: "1-9 letters, digits or spaces",
};

// =============================================================================
// TRANSACTION IDENTIFIERS: RefNum, STAN, timestamps, ClientRef
// =============================================================================

/// RefNum and OrderNum are the payment's reference id, unchanged.
pub(in crate::connectors::rapidconnect) struct ReferenceNumber(
    pub(in crate::connectors::rapidconnect) String,
);

impl FromStr for ReferenceNumber {
    type Err = Report<IntegrationError>;

    fn from_str(reference_id: &str) -> Result<Self, Self::Err> {
        REFERENCE_ID.checked(reference_id.to_owned()).map(Self)
    }
}

/// A random 6-digit STAN on every flow.
pub(in crate::connectors::rapidconnect) struct Stan(pub(in crate::connectors::rapidconnect) String);

impl Stan {
    /// STAN is 000001-999999.
    pub(super) const MAX: u32 = 999_999;

    pub(in crate::connectors::rapidconnect) fn random() -> Self {
        let mut bytes = [0u8; 4];
        let random = domain_types::utils::generate_random_bytes(bytes.len());
        bytes.copy_from_slice(&random);
        Self(format!("{:06}", u32::from_be_bytes(bytes) % Self::MAX + 1))
    }
}

/// UMF 1.1.5: amounts are "Nn", at least one major digit plus the minor digits (USD 0.00 is "000").
pub(in crate::connectors::rapidconnect) fn wire_amount(
    money: &Money,
) -> Result<String, Report<IntegrationError>> {
    let minor_digits = money
        .currency()
        .number_of_digits_after_decimal_point()
        .change_context(IntegrationError::InvalidDataFormat {
            field_name: "currency",
            context: error_context("the currency has no known number of minor digits"),
        })?;
    let minor_units = RapidconnectAmountConvertor::convert(money)?.to_string();
    let width = usize::from(minor_digits) + 1;
    Ok(format!("{minor_units:0>width$}"))
}

/// One UTC timestamp for both fields; follow-ups read it back from the echoed LocalDateTime.
pub(super) struct TransactionTimestamps {
    pub(super) local: String,
    pub(super) transmission: String,
}

impl TransactionTimestamps {
    pub(super) fn now() -> Result<Self, Report<IntegrationError>> {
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
pub(in crate::connectors::rapidconnect) enum WalletNetwork {
    Visa,
    Mastercard,
    Amex,
    Discover,
    Jcb,
}

/// The wallet's network name, through the shared CardNetwork parser.
pub(in crate::connectors::rapidconnect) fn wallet_network(
    network: &str,
) -> Result<WalletNetwork, Report<IntegrationError>> {
    CardNetwork::from_wallet_network(network)
        .ok_or_else(|| not_supported(format!("Wallet card network {network}")))
        .and_then(WalletNetwork::try_from)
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
    pub(in crate::connectors::rapidconnect) fn pos_entry_mode(
        self,
        channel: WalletChannel,
    ) -> PosEntryMode {
        match (self, channel) {
            (Self::Discover, WalletChannel::InApp) => PosEntryMode::DiscoverInApp,
            (Self::Amex, _) => PosEntryMode::AmexDigitalWallet,
            (Self::Visa | Self::Mastercard | Self::Jcb | Self::Discover, _) => {
                PosEntryMode::ManualKeyEntry
            }
        }
    }

    /// UMF 3.1.16: Visa/Mastercard wallets are customer-present ecommerce, Discover in-app is 09, the rest 00.
    pub(in crate::connectors::rapidconnect) fn terminal_category(
        self,
        channel: WalletChannel,
    ) -> TerminalCategory {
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

/// A card's number and YYYYMM expiry, with the CVV only when the payment has one.
pub(in crate::connectors::rapidconnect) struct CardPayment {
    pub(in crate::connectors::rapidconnect) card_type: CardType,
    pub(in crate::connectors::rapidconnect) account_number: Secret<String>,
    pub(in crate::connectors::rapidconnect) expiry_date: Secret<String>,
    pub(super) cvv: Option<Secret<String>>,
}

/// The cryptogram is read only by Authorize; the vault drops it after first use.
pub(in crate::connectors::rapidconnect) struct WalletPayment {
    pub(super) program: DigitalWalletProgram,
    pub(super) network: WalletNetwork,
    pub(super) account_number: Secret<String>,
    pub(super) expiry_date: Secret<String>,
    pub(super) cryptogram: Option<Secret<String>>,
    pub(super) eci: Option<String>,
    pub(super) channel: WalletChannel,
}

pub(in crate::connectors::rapidconnect) enum PaymentSource {
    Card(CardPayment),
    Wallet(WalletPayment),
}

/// A card without a CVV, whether collected that way or loaded from the vault, sends no CCVInd or CCVData;
/// Fiserv approves card-on-file payments without them on every brand.
impl TryFrom<&CardWithNoCvc> for CardPayment {
    type Error = Report<IntegrationError>;

    fn try_from(card: &CardWithNoCvc) -> Result<Self, Self::Error> {
        Ok(Self {
            card_type: card.get_card_issuer().and_then(CardType::try_from)?,
            account_number: Secret::new(card.card_number.peek().to_string()),
            expiry_date: card.get_expiry_date_as_yyyymm("").map_err(Report::from)?,
            cvv: None,
        })
    }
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
                // CVV only when the payment has one.
                cvv: Some(card.card_cvc.clone()).filter(|cvc| !cvc.peek().is_empty()),
            })),
            PaymentMethodData::CardWithNoCvc(card) => CardPayment::try_from(card).map(Self::Card),
            PaymentMethodData::Wallet(WalletData::ApplePay(apple_pay)) => {
                match &apple_pay.payment_data {
                    ApplePayPaymentData::Decrypted(decrypted) => Ok(Self::Wallet(WalletPayment {
                        program: DigitalWalletProgram::ApplePay,
                        network: wallet_network(&apple_pay.payment_method.network)?,
                        account_number: Secret::new(
                            decrypted.application_primary_account_number.get_card_no(),
                        ),
                        expiry_date: decrypted.get_expiry_date_as_yyyymm(""),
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
                        network: wallet_network(&google_pay.info.card_network)?,
                        account_number: Secret::new(
                            decrypted.application_primary_account_number.get_card_no(),
                        ),
                        expiry_date: decrypted
                            .get_expiry_date_as_yyyymm("")
                            .change_context(IntegrationError::InvalidDataFormat {
                            field_name: "payment_method_data.wallet.google_pay.card_exp",
                            context: error_context(
                                "the decrypted Google Pay expiry month or year is not a valid date",
                            ),
                        })?,
                        cryptogram: decrypted
                            .cryptogram
                            .clone()
                            .filter(|cryptogram| !cryptogram.peek().is_empty()),
                        eci: decrypted.eci_indicator.clone(),
                        channel: WalletChannel::default(),
                    })),
                    GpayTokenizationData::Encrypted(_) => {
                        Err(not_supported("Encrypted Google Pay tokens".to_string()))
                    }
                }
            }
            PaymentMethodData::Wallet(
                WalletData::AliPayQr(_)
                | WalletData::AliPayRedirect(_)
                | WalletData::AliPayHkRedirect(_)
                | WalletData::AliPayHkQr(_)
                | WalletData::BluecodeRedirect { .. }
                | WalletData::AmazonPayRedirect(_)
                | WalletData::MomoRedirect(_)
                | WalletData::KakaoPayRedirect(_)
                | WalletData::GoPayRedirect(_)
                | WalletData::GcashRedirect(_)
                | WalletData::ApplePayRedirect(_)
                | WalletData::ApplePayThirdPartySdk(_)
                | WalletData::DanaRedirect { .. }
                | WalletData::LinePayRedirect { .. }
                | WalletData::GrabpayRedirect { .. }
                | WalletData::GooglePayRedirect(_)
                | WalletData::GooglePayThirdPartySdk(_)
                | WalletData::MbWayRedirect(_)
                | WalletData::MobilePayRedirect(_)
                | WalletData::PaypalRedirect(_)
                | WalletData::PaypalSdk(_)
                | WalletData::Paze(_)
                | WalletData::SamsungPay(_)
                | WalletData::TwintRedirect { .. }
                | WalletData::VippsRedirect { .. }
                | WalletData::TouchNGoRedirect(_)
                | WalletData::WeChatPayRedirect(_)
                | WalletData::WeChatPayQr(_)
                | WalletData::CashappQr(_)
                | WalletData::SwishQr(_)
                | WalletData::Mifinity(_)
                | WalletData::RevolutPay(_)
                | WalletData::MbWay(_)
                | WalletData::Satispay(_)
                | WalletData::SatispayIntent(_)
                | WalletData::SatispayQr(_)
                | WalletData::Wero(_)
                | WalletData::LazyPayRedirect(_)
                | WalletData::PhonePeRedirect(_)
                | WalletData::BillDeskRedirect(_)
                | WalletData::CashfreeRedirect(_)
                | WalletData::PayURedirect(_)
                | WalletData::EaseBuzzRedirect(_)
                | WalletData::PaymayaRedirect(_)
                | WalletData::PayhereRedirect { .. }
                | WalletData::BoostRedirect { .. }
                | WalletData::AliPayPlusRedirect { .. }
                | WalletData::QwikcilverWalletDirect(_)
                | WalletData::Skrill(_)
                | WalletData::Neteller(_)
                | WalletData::PaypayRedirect(_)
                | WalletData::NaverpayRedirect(_)
                | WalletData::TruemoneyWalletRedirect(_)
                | WalletData::RabbitLinePayRedirect(_)
                | WalletData::TruemoneyWalletQr(_)
                | WalletData::RabbitLinePayQr(_)
                | WalletData::Masterpass {},
            )
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
            | PaymentMethodData::WalletProxy(_)
            | PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::PayLater(_)
            | PaymentMethodData::BankRedirect(_)
            | PaymentMethodData::BankDebit(_)
            | PaymentMethodData::BankTransfer(_)
            | PaymentMethodData::Crypto(_)
            | PaymentMethodData::MandatePayment
            | PaymentMethodData::Reward
            | PaymentMethodData::RealTimePayment(_)
            | PaymentMethodData::Upi(_)
            | PaymentMethodData::Voucher(_)
            | PaymentMethodData::GiftCard(_)
            | PaymentMethodData::PaymentMethodToken(_)
            | PaymentMethodData::OpenBanking(_)
            | PaymentMethodData::NetworkToken(_)
            | PaymentMethodData::MobilePayment(_) => {
                Err(not_supported("This payment method".to_string()))
            }
        }
    }
}

/// ECI the wallet returns when the cardholder was fully authenticated.
pub(super) const ECI_FULLY_AUTHENTICATED: &str = "05";

impl WalletPayment {
    /// Without a cryptogram a saved wallet goes as a card (staging: Visa DigWltProgType without one is RE3969).
    fn into_subsequent_source(self) -> Result<PaymentSource, Report<IntegrationError>> {
        match (self.network, &self.cryptogram) {
            // UMF 1.1.4: TknBlkA is "only applicable" with POS 08; UMF 3.1.14: an Amex CrdOnFile Subsequent must be POS 10.
            // So the cryptogram and Subsequent can't go together (staging RE0791).
            (WalletNetwork::Amex, Some(_)) => Err(not_supported(
                "Amex saved wallet payments with a cryptogram".to_string(),
            )),
            (_, None) => Ok(PaymentSource::Card(self.into_card())),
            (
                WalletNetwork::Visa
                | WalletNetwork::Mastercard
                | WalletNetwork::Discover
                | WalletNetwork::Jcb,
                Some(_),
            ) => Ok(PaymentSource::Wallet(self)),
        }
    }

    fn into_card(self) -> CardPayment {
        CardPayment {
            card_type: self.network.into(),
            account_number: self.account_number,
            expiry_date: self.expiry_date,
            cvv: None,
        }
    }

    pub(super) fn authenticated_or_encrypted(&self) -> EcommerceIndicator {
        match self.eci.as_deref() {
            Some(ECI_FULLY_AUTHENTICATED) => EcommerceIndicator::Secure,
            _ => EcommerceIndicator::ChannelEncrypted,
        }
    }

    /// Authorize needs the wallet cryptogram on every network.
    pub(super) fn required_cryptogram(&self) -> Result<Secret<String>, Report<IntegrationError>> {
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

impl PaymentSource {
    /// A saved wallet's subsequent CIT keeps the wallet only when it can send the cryptogram.
    pub(super) fn for_stored_credential(
        self,
        usage: Option<StoredCredentialUse>,
    ) -> Result<Self, Report<IntegrationError>> {
        match (self, usage) {
            (Self::Wallet(wallet), Some(StoredCredentialUse::CustomerInitiatedSubsequent)) => {
                wallet.into_subsequent_source()
            }
            (source, _) => Ok(source),
        }
    }

    /// Follow-ups carry no cryptogram: a subsequent CIT sent as a card saved no wallet channel.
    pub(super) fn for_follow_up(
        self,
        usage: Option<StoredCredentialUse>,
        saved_channel: Option<WalletChannel>,
    ) -> Self {
        match (self, usage, saved_channel) {
            (
                Self::Wallet(wallet),
                Some(StoredCredentialUse::CustomerInitiatedSubsequent),
                None,
            ) => Self::Card(wallet.into_card()),
            (source, _, channel) => source.with_channel(channel.unwrap_or_default()),
        }
    }

    /// Sets where a wallet payment was made; a card is unchanged.
    pub(super) fn with_channel(self, channel: WalletChannel) -> Self {
        match self {
            Self::Wallet(wallet) => Self::Wallet(WalletPayment { channel, ..wallet }),
            card @ Self::Card(_) => card,
        }
    }

    pub(super) fn wallet_channel(&self) -> Option<WalletChannel> {
        match self {
            Self::Wallet(wallet) => Some(wallet.channel),
            Self::Card(_) => None,
        }
    }

    pub(super) fn card_type(&self) -> CardType {
        match self {
            Self::Card(card) => card.card_type,
            Self::Wallet(wallet) => wallet.network.into(),
        }
    }

    pub(super) fn pos_entry_mode(&self) -> PosEntryMode {
        match self {
            Self::Card(_) => PosEntryMode::ManualKeyEntry,
            Self::Wallet(wallet) => wallet.network.pos_entry_mode(wallet.channel),
        }
    }

    pub(super) fn terminal_category(&self) -> TerminalCategory {
        match self {
            Self::Card(_) => TerminalCategory::Unspecified,
            Self::Wallet(wallet) => wallet.network.terminal_category(wallet.channel),
        }
    }

    pub(super) fn ecommerce_indicator(&self) -> EcommerceIndicator {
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

    pub(super) fn digital_wallet_indicator(&self) -> Option<DigitalWalletIndicator> {
        match self {
            Self::Wallet(WalletPayment {
                network: WalletNetwork::Visa,
                ..
            }) => Some(DigitalWalletIndicator::PassThrough),
            Self::Card(_) | Self::Wallet(_) => None,
        }
    }

    pub(super) fn digital_wallet_program(&self) -> Option<DigitalWalletProgram> {
        match self {
            Self::Card(_) => None,
            Self::Wallet(wallet) => Some(wallet.program),
        }
    }

    pub(super) fn card_group(&self) -> CardGroup {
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
            // Decrypted wallet tokens carry no CVV.
            Self::Wallet(wallet) => CardGroup {
                account_number: wallet.account_number.clone(),
                expiry_date: wallet.expiry_date.clone(),
                card_type: wallet.network.into(),
                avs_result: None,
                cvv_indicator: None,
                cvv: None,
                cvv_result: None,
            },
        }
    }

    /// Amex wallets send their cryptogram as Token Block A.
    pub(super) fn token_group(&self) -> Result<Option<TokenGroup>, Report<IntegrationError>> {
        match self {
            Self::Wallet(
                wallet @ WalletPayment {
                    network: WalletNetwork::Amex,
                    ..
                },
            ) => Ok(Some(TokenGroup {
                token_block_a: wallet.required_cryptogram()?,
            })),
            Self::Card(_) | Self::Wallet(_) => Ok(None),
        }
    }

    pub(super) fn secure_transaction_group(
        &self,
    ) -> Result<Option<SecureTransactionGroup>, Report<IntegrationError>> {
        match self {
            Self::Card(_) => Ok(None),
            Self::Wallet(wallet) => {
                let cryptogram = Some(wallet.required_cryptogram()?);
                match wallet.network {
                    WalletNetwork::Visa => Ok(Some(SecureTransactionGroup {
                        visa_cryptogram: cryptogram,
                        ..Default::default()
                    })),
                    WalletNetwork::Mastercard => Ok(Some(SecureTransactionGroup {
                        ucaf_collection: Some(WireValue::Sent(UcafCollection::FullyAuthenticated)),
                        mastercard_cryptogram: cryptogram,
                        ..Default::default()
                    })),
                    WalletNetwork::Discover | WalletNetwork::Jcb => {
                        Ok(Some(SecureTransactionGroup {
                            discover_authentication_type: Some(
                                DiscoverAuthenticationType::InAppCryptogram,
                            ),
                            discover_cryptogram: cryptogram,
                            ..Default::default()
                        }))
                    }
                    WalletNetwork::Amex => Ok(None),
                }
            }
        }
    }

    pub(super) fn account_number(&self) -> Secret<String> {
        match self {
            Self::Card(card) => card.account_number.clone(),
            Self::Wallet(wallet) => wallet.account_number.clone(),
        }
    }

    pub(super) fn expiry_date(&self) -> Secret<String> {
        match self {
            Self::Card(card) => card.expiry_date.clone(),
            Self::Wallet(wallet) => wallet.expiry_date.clone(),
        }
    }
}

// =============================================================================
// FOLLOW-UP PAYMENT METHOD
// =============================================================================

/// Card details saved from the original payment, for a card or a wallet.
pub(super) fn saved_card_info(saved: &AdditionalPaymentData) -> Option<&AdditionalCardInfo> {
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

/// The payment method a follow-up sends; staging declines a Completion or Void without the card number (902 RE0441).
pub(in crate::connectors::rapidconnect) struct FollowUpPaymentMethod<'a>(
    pub(in crate::connectors::rapidconnect) Option<&'a PaymentMethodData<DefaultPCIHolder>>,
);

impl TryFrom<FollowUpPaymentMethod<'_>> for PaymentSource {
    type Error = Report<IntegrationError>;

    fn try_from(follow_up: FollowUpPaymentMethod<'_>) -> Result<Self, Self::Error> {
        let payment_method = follow_up.0.ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "payment_method",
                context: error_context(
                    "rapidconnect needs the card number to capture, void or refund a payment"
                ),
            })
        })?;
        match payment_method {
            // After an NTID MIT the follow-up can carry the MIT's card or wallet token.
            PaymentMethodData::CardDetailsForNetworkTransactionId(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_) => {
                Self::try_from(RepeatPaymentMethod(payment_method))
            }
            PaymentMethodData::CardWithNoCvc(card) => CardPayment::try_from(card).map(Self::Card),
            PaymentMethodData::Card(_)
            | PaymentMethodData::WalletProxy(_)
            | PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::Wallet(_)
            | PaymentMethodData::PayLater(_)
            | PaymentMethodData::BankRedirect(_)
            | PaymentMethodData::BankDebit(_)
            | PaymentMethodData::BankTransfer(_)
            | PaymentMethodData::Crypto(_)
            | PaymentMethodData::MandatePayment
            | PaymentMethodData::Reward
            | PaymentMethodData::RealTimePayment(_)
            | PaymentMethodData::Upi(_)
            | PaymentMethodData::Voucher(_)
            | PaymentMethodData::GiftCard(_)
            | PaymentMethodData::PaymentMethodToken(_)
            | PaymentMethodData::OpenBanking(_)
            | PaymentMethodData::NetworkToken(_)
            | PaymentMethodData::MobilePayment(_) => Self::try_from(payment_method),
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
pub(super) fn repeat_payment_card_type(
    network: Option<CardNetwork>,
    issuer: impl FnOnce() -> Result<CardIssuer, Report<IntegrationError>>,
) -> Result<CardType, Report<IntegrationError>> {
    match network {
        Some(network) => CardType::try_from(network),
        None => issuer().and_then(CardType::try_from),
    }
}

/// The stored card or decrypted wallet token a RepeatPayment charges; neither has a CVV or cryptogram.
pub(super) struct RepeatPaymentMethod<'a, T: PaymentMethodDataTypes>(
    pub(super) &'a PaymentMethodData<T>,
);

impl<T: PaymentMethodDataTypes> TryFrom<RepeatPaymentMethod<'_, T>> for PaymentSource {
    type Error = Report<IntegrationError>;

    fn try_from(payment_method: RepeatPaymentMethod<'_, T>) -> Result<Self, Self::Error> {
        match payment_method.0 {
            PaymentMethodData::CardDetailsForNetworkTransactionId(card) => {
                Ok(Self::Card(CardPayment {
                    card_type: repeat_payment_card_type(card.card_network.clone(), || {
                        card.get_card_issuer()
                    })?,
                    account_number: Secret::new(card.card_number.peek().to_string()),
                    expiry_date: card.get_expiry_date_as_yyyymm(""),
                    cvv: None,
                }))
            }
            PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(token) => {
                let card_type = repeat_payment_card_type(token.card_network.clone(), || {
                    token.get_card_issuer()
                })?;
                let account_number = Secret::new(token.decrypted_token.peek().to_string());
                let expiry_date = token.get_expiry_date_as_yyyymm("");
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
            PaymentMethodData::Card(_)
            | PaymentMethodData::CardWithNoCvc(_)
            | PaymentMethodData::WalletProxy(_)
            | PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::Wallet(_)
            | PaymentMethodData::PayLater(_)
            | PaymentMethodData::BankRedirect(_)
            | PaymentMethodData::BankDebit(_)
            | PaymentMethodData::BankTransfer(_)
            | PaymentMethodData::Crypto(_)
            | PaymentMethodData::MandatePayment
            | PaymentMethodData::Reward
            | PaymentMethodData::RealTimePayment(_)
            | PaymentMethodData::Upi(_)
            | PaymentMethodData::Voucher(_)
            | PaymentMethodData::GiftCard(_)
            | PaymentMethodData::PaymentMethodToken(_)
            | PaymentMethodData::OpenBanking(_)
            | PaymentMethodData::NetworkToken(_)
            | PaymentMethodData::MobilePayment(_) => Err(not_supported(
                "RepeatPayment with this payment method".to_string(),
            )),
        }
    }
}

// =============================================================================
// AUTHORIZATION KIND AND CARD-BRAND GROUP
// =============================================================================

/// The message an Authorize or a SetupMandate sends.
#[derive(Debug, Clone, Copy)]
pub(in crate::connectors::rapidconnect) enum AuthorizationKind {
    /// Captured later by a Completion.
    Authorization,
    /// Authorized and captured in one message.
    Sale,
    /// SetupMandate's $0 card check.
    Verification,
}

/// The capture methods Rapid Connect supports: captured with the payment, or later by one Completion.
#[derive(Debug, Clone, Copy)]
pub(super) enum CaptureTiming {
    Automatic,
    Manual,
}

impl TryFrom<Option<CaptureMethod>> for CaptureTiming {
    type Error = Report<IntegrationError>;

    fn try_from(capture_method: Option<CaptureMethod>) -> Result<Self, Self::Error> {
        match capture_method {
            None | Some(CaptureMethod::Automatic | CaptureMethod::SequentialAutomatic) => {
                Ok(Self::Automatic)
            }
            Some(CaptureMethod::Manual) => Ok(Self::Manual),
            Some(method @ (CaptureMethod::ManualMultiple | CaptureMethod::Scheduled)) => {
                Err(not_supported(format!("Capture method {method}")))
            }
        }
    }
}

/// Manual capture sends an Authorization (captured later); automatic capture sends a Sale.
impl TryFrom<Option<CaptureMethod>> for AuthorizationKind {
    type Error = Report<IntegrationError>;

    fn try_from(capture_method: Option<CaptureMethod>) -> Result<Self, Self::Error> {
        Ok(match CaptureTiming::try_from(capture_method)? {
            CaptureTiming::Automatic => Self::Sale,
            CaptureTiming::Manual => Self::Authorization,
        })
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
    pub(super) fn mastercard_final_auth(self) -> Option<MastercardFinalAuth> {
        match self {
            Self::Authorization => Some(MastercardFinalAuth::PreAuthorization),
            Self::Sale => Some(MastercardFinalAuth::Final),
            Self::Verification => None,
        }
    }
}

/// The merchant-initiated plan behind mit_category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::connectors::rapidconnect) enum MerchantInitiatedPlan {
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
    pub(super) fn schedule(self) -> CardOnFileSchedule {
        match self {
            Self::Unscheduled => CardOnFileSchedule::Unscheduled,
            Self::Recurring | Self::Subscription | Self::Installment => {
                CardOnFileSchedule::Scheduled
            }
        }
    }

    pub(super) fn mastercard_framework(self) -> CitMitFramework {
        match self {
            Self::Unscheduled => CitMitFramework::UnscheduledCredentialOnFile,
            Self::Recurring => CitMitFramework::StandingOrder,
            Self::Subscription => CitMitFramework::Subscription,
            Self::Installment => CitMitFramework::Installment,
        }
    }

    /// UMF 11.1.1: mandatory on every MIT; Single, the only Unscheduled value, is Visa only.
    pub(in crate::connectors::rapidconnect) fn bill_payment(
        self,
        card_type: CardType,
    ) -> Option<BillPaymentIndicator> {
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

    /// The plan a setup intends; Resubmission is no plan, so that setup is Unscheduled.
    pub(super) fn intended(category: Option<MitCategory>) -> Self {
        Self::try_from(category).unwrap_or(Self::Unscheduled)
    }

    /// UMF 11.1.1: Discover (with Diners and JCB) and Amex flag a recurring first payment; Visa must not;
    /// Mastercard sends none, as its normal credit cert first payment 100568130010 does.
    fn initial_bill_payment(self, card_type: CardType) -> Option<BillPaymentIndicator> {
        match (self, card_type) {
            (
                Self::Recurring | Self::Subscription,
                CardType::Amex | CardType::Discover | CardType::Diners | CardType::Jcb,
            ) => Some(BillPaymentIndicator::Recurring),
            (Self::Recurring | Self::Subscription, CardType::Visa | CardType::MasterCard)
            | (Self::Unscheduled | Self::Installment, _) => None,
        }
    }
}

/// How a payment uses a stored credential.
#[derive(Debug, Clone, Copy)]
pub(super) enum StoredCredentialUse {
    /// The customer is present and the card is stored for later, for the plan the merchant intends.
    CustomerInitiatedSetup(MerchantInitiatedPlan),
    /// The customer is present and pays with a card stored earlier, also when storing it again for later.
    CustomerInitiatedSubsequent,
    /// The merchant charges the stored card without the customer.
    MerchantInitiated(MerchantInitiatedPlan),
}

impl StoredCredentialUse {
    /// A stored credential is a subsequent use even when stored again (as RAFT); a setup keeps its intended plan.
    pub(super) fn customer_initiated(
        is_stored_credential: Option<bool>,
        setup: bool,
        mit_category: Option<MitCategory>,
    ) -> Option<Self> {
        match (is_stored_credential, setup) {
            (Some(true), _) => Some(Self::CustomerInitiatedSubsequent),
            (Some(false) | None, true) => Some(Self::CustomerInitiatedSetup(
                MerchantInitiatedPlan::intended(mit_category),
            )),
            (Some(false) | None, false) => None,
        }
    }

    pub(super) fn stored_credential(self) -> StoredCredential {
        match self {
            Self::CustomerInitiatedSetup(_) => StoredCredential::Initial,
            Self::CustomerInitiatedSubsequent | Self::MerchantInitiated(_) => {
                StoredCredential::Subsequent
            }
        }
    }

    /// A CIT is paid at checkout, not on the plan's schedule, so it is Unscheduled (UMF 11.1.1, cert first payments).
    pub(super) fn schedule(self) -> CardOnFileSchedule {
        match self {
            Self::CustomerInitiatedSetup(_) | Self::CustomerInitiatedSubsequent => {
                CardOnFileSchedule::Unscheduled
            }
            Self::MerchantInitiated(plan) => plan.schedule(),
        }
    }

    /// UMF 3.1.37: TranInit goes with the stored-credential fields.
    pub(super) fn transaction_initiation(self) -> TransactionInitiation {
        match self {
            Self::CustomerInitiatedSetup(_) | Self::CustomerInitiatedSubsequent => {
                TransactionInitiation::Customer
            }
            Self::MerchantInitiated(_) => TransactionInitiation::Merchant,
        }
    }

    pub(super) fn mastercard_framework(self) -> CitMitFramework {
        match self {
            // UMF 15.1.17: C101 is every customer-initiated card-on-file transaction.
            Self::CustomerInitiatedSetup(_) | Self::CustomerInitiatedSubsequent => {
                CitMitFramework::CustomerInitiatedCredentialOnFile
            }
            Self::MerchantInitiated(plan) => plan.mastercard_framework(),
        }
    }

    pub(super) fn bill_payment(self, card_type: CardType) -> Option<BillPaymentIndicator> {
        match self {
            Self::CustomerInitiatedSetup(plan) => plan.initial_bill_payment(card_type),
            Self::CustomerInitiatedSubsequent => None,
            Self::MerchantInitiated(plan) => plan.bill_payment(card_type),
        }
    }

    pub(super) fn merchant_initiated_plan(self) -> Option<MerchantInitiatedPlan> {
        match self {
            Self::CustomerInitiatedSetup(_) | Self::CustomerInitiatedSubsequent => None,
            Self::MerchantInitiated(plan) => Some(plan),
        }
    }
}

/// The original payment a follow-up settles or reverses, as the request carries it.
pub(super) struct OriginalPayment<'a> {
    pub(super) network_transaction_id: Option<&'a String>,
    pub(super) network_transaction_link_id: Option<&'a String>,
    pub(super) additional_payment_data: Option<&'a AdditionalPaymentData>,
    pub(super) off_session: bool,
    pub(super) customer_initiated_mandate: bool,
    pub(super) mit_category: Option<MitCategory>,
    pub(super) is_stored_credential: Option<bool>,
}

macro_rules! original_payment_from {
    ($($request:ty),+ $(,)?) => {$(
        impl<'a> From<&'a $request> for OriginalPayment<'a> {
            fn from(request: &'a $request) -> Self {
                let details = request.original_authorization_data.as_ref();
                Self {
                    network_transaction_id: details
                        .and_then(|details| details.network_transaction_id.as_ref()),
                    network_transaction_link_id: details
                        .and_then(|details| details.network_transaction_link_id.as_ref()),
                    additional_payment_data: details
                        .and_then(|details| details.additional_payment_data.as_ref()),
                    off_session: details
                        .and_then(|details| details.off_session)
                        .unwrap_or(false),
                    // Follow-up requests carry no setup_mandate_details.
                    customer_initiated_mandate: details.is_some_and(|details| {
                        is_customer_initiated_mandate(
                            details.customer_acceptance.as_ref(),
                            None,
                            details.setup_future_usage,
                        )
                    }),
                    mit_category: details.and_then(|details| details.mit_category.clone()),
                    is_stored_credential: details.and_then(|details| details.is_stored_credential),
                }
            }
        }
    )+};
}

original_payment_from!(
    PaymentsCaptureData,
    PaymentVoidData,
    PaymentsCancelPostCaptureData,
    RefundsData,
);

impl OriginalPayment<'_> {
    /// How the original payment used a stored credential, decided as its Authorize decided it.
    pub(super) fn stored_credential_use(
        &self,
    ) -> Result<Option<StoredCredentialUse>, Report<IntegrationError>> {
        match self.off_session {
            true => MerchantInitiatedPlan::try_from(self.mit_category.clone())
                .map(|plan| Some(StoredCredentialUse::MerchantInitiated(plan))),
            false => Ok(StoredCredentialUse::customer_initiated(
                self.is_stored_credential,
                self.customer_initiated_mandate,
                self.mit_category.clone(),
            )),
        }
    }
}

/// The common-group fields a payment's source and stored-credential use decide.
pub(super) struct PaymentProfile<'a> {
    pub(super) source: &'a PaymentSource,
    pub(super) stored_credential: Option<StoredCredentialUse>,
}

impl PaymentProfile<'_> {
    pub(super) fn merchant_initiated_plan(&self) -> Option<MerchantInitiatedPlan> {
        self.stored_credential
            .and_then(StoredCredentialUse::merchant_initiated_plan)
    }

    /// UMF 13.1.13 / 15.1.17: a stored card's subsequent use is POS 10; a setup sends the card as entered.
    pub(super) fn pos_entry_mode(&self) -> PosEntryMode {
        match self
            .stored_credential
            .map(StoredCredentialUse::stored_credential)
        {
            Some(StoredCredential::Subsequent) => PosEntryMode::CredentialOnFile,
            Some(StoredCredential::Initial) | None => self.source.pos_entry_mode(),
        }
    }

    /// Every MIT sends 04, the customer is not present.
    pub(super) fn pos_condition_code(&self) -> PosConditionCode {
        match self.merchant_initiated_plan() {
            Some(_) => PosConditionCode::CardholderNotPresent,
            None => PosConditionCode::Ecommerce,
        }
    }

    pub(super) fn terminal_category(&self) -> TerminalCategory {
        match self.merchant_initiated_plan() {
            Some(_) => TerminalCategory::Unspecified,
            None => self.source.terminal_category(),
        }
    }

    /// Passthru marks a wallet cryptogram, which an MIT never has.
    pub(super) fn digital_wallet_indicator(&self) -> Option<DigitalWalletIndicator> {
        match self.merchant_initiated_plan() {
            Some(_) => None,
            None => self.source.digital_wallet_indicator(),
        }
    }

    pub(super) fn transaction_initiation(&self) -> Option<TransactionInitiation> {
        self.stored_credential
            .map(StoredCredentialUse::transaction_initiation)
    }

    /// UMF 11.1.1: follow-ups repeat the value the payment sent.
    pub(super) fn bill_payment_group(&self) -> Option<BillPaymentGroup> {
        self.stored_credential
            .and_then(|usage| usage.bill_payment(self.source.card_type()))
            .map(|indicator| BillPaymentGroup { indicator })
    }
}

/// The follow-up message being built; the UMF matrix differs between them.
#[derive(Debug, Clone, Copy)]
pub(super) enum FollowUpMessage {
    Completion,
    Void,
}

/// What a follow-up repeats from its Authorization (UMF "must be present in subsequent transactions").
pub(super) struct OriginalAuthorizationValues<'a> {
    pub(super) returned: &'a ReturnedValues,
    pub(super) message: FollowUpMessage,
}

/// Inputs that decide the card-brand group, on the Authorize and on its follow-ups.
pub(super) struct BrandGroupInput<'a> {
    pub(super) card_type: CardType,
    /// The Authorize's message; follow-ups pass the one they settle.
    pub(super) authorization_kind: AuthorizationKind,
    pub(super) stored_credential: Option<StoredCredentialUse>,
    /// The NTID an MIT or a follow-up refers to.
    pub(super) network_transaction_id: Option<String>,
    /// Follow-ups only.
    pub(super) original: Option<OriginalAuthorizationValues<'a>>,
}

impl BrandGroupInput<'_> {
    pub(super) fn stored_credential(&self) -> Option<StoredCredential> {
        self.stored_credential
            .map(StoredCredentialUse::stored_credential)
    }

    pub(super) fn card_on_file_schedule(&self) -> Option<CardOnFileSchedule> {
        self.stored_credential.map(StoredCredentialUse::schedule)
    }

    /// UMF 13.1.2: Visa with every bill payment; 15.1.2: Mastercard with Recurring only; neither on a Verification.
    pub(super) fn market_data(&self) -> Option<MarketSpecificData> {
        let indicator = self
            .stored_credential
            .and_then(|usage| usage.bill_payment(self.card_type));
        match (self.authorization_kind, self.card_type, indicator) {
            (AuthorizationKind::Verification, _, _) => None,
            (
                AuthorizationKind::Authorization | AuthorizationKind::Sale,
                CardType::Visa,
                Some(_),
            )
            | (
                AuthorizationKind::Authorization | AuthorizationKind::Sale,
                CardType::MasterCard,
                Some(BillPaymentIndicator::Recurring),
            ) => Some(MarketSpecificData::BillPayment),
            (
                AuthorizationKind::Authorization | AuthorizationKind::Sale,
                CardType::MasterCard,
                Some(BillPaymentIndicator::Single | BillPaymentIndicator::Installment) | None,
            )
            | (AuthorizationKind::Authorization | AuthorizationKind::Sale, CardType::Visa, None)
            | (
                AuthorizationKind::Authorization | AuthorizationKind::Sale,
                CardType::Amex | CardType::Discover | CardType::Diners | CardType::Jcb,
                _,
            ) => None,
        }
    }

    pub(super) fn returned(&self) -> Option<&ReturnedValues> {
        self.original.as_ref().map(|original| original.returned)
    }

    pub(super) fn network_transaction_id(&self) -> Option<String> {
        self.network_transaction_id.clone()
    }

    /// UMF 13.1.1: the Authorize asks for CPS; follow-ups repeat the ACI Visa returned.
    pub(super) fn visa_aci(&self) -> Option<WireValue<VisaAci>> {
        match (&self.original, self.authorization_kind) {
            // Staging: ACI on a Verification is RE008 Field Not Allowed.
            (None, AuthorizationKind::Verification) => None,
            (None, AuthorizationKind::Authorization | AuthorizationKind::Sale) => {
                Some(WireValue::Sent(VisaAci::RequestsCps))
            }
            (Some(original), _) => original.returned.visa_aci.clone().map(WireValue::Returned),
        }
    }

    // Only card-on-file is sent; the estimated-auth indicators wait for incremental authorization.
    pub(super) fn visa_auth_indicator(&self) -> Option<VisaAuthIndicator> {
        self.stored_credential
            .map(|_| VisaAuthIndicator::CardOnFile)
    }

    pub(super) fn amex_auth_indicator(&self) -> Option<AmexAuthIndicator> {
        self.stored_credential
            .map(|_| AmexAuthIndicator::CardOnFile)
    }

    pub(super) fn discover_auth_indicator(&self) -> Option<DiscoverAuthIndicator> {
        self.stored_credential
            .map(|_| DiscoverAuthIndicator::CardOnFile)
    }

    pub(super) fn visa(&self) -> VisaGroup {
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
            funding_source: self
                .original
                .as_ref()
                .and_then(|original| original.returned.visa_funding_source.clone()),
            product_platform: self
                .original
                .as_ref()
                .and_then(|original| original.returned.visa_product_platform.clone()),
            cardholder_id_method: self
                .original
                .as_ref()
                .and_then(|original| original.returned.visa_cardholder_id_method.clone()),
        }
    }

    /// UMF matrix: FinAuthInd is not sent on a Completion.
    pub(super) fn mastercard_final_auth(&self) -> Option<MastercardFinalAuth> {
        match self.original.as_ref().map(|original| original.message) {
            Some(FollowUpMessage::Completion) => None,
            None | Some(FollowUpMessage::Void) => self.authorization_kind.mastercard_final_auth(),
        }
    }

    pub(super) fn mastercard(&self) -> MastercardGroup {
        MastercardGroup {
            banknet_data: self.network_transaction_id(),
            market_data: self.market_data(),
            pos_data: self
                .returned()
                .and_then(|returned| returned.mastercard_pos_data.clone()),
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

    pub(super) fn amex(&self) -> AmexGroup {
        AmexGroup {
            pos_data: self
                .returned()
                .and_then(|returned| returned.amex_pos_data.clone()),
            transaction_id: self.network_transaction_id(),
            auth_indicator: self.amex_auth_indicator(),
            stored_credential: self.stored_credential(),
        }
    }

    pub(super) fn discover(&self) -> DiscoverGroup {
        let returned = self
            .returned()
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
    pub(super) fn category_code(&self) -> Result<Option<String>, Report<IntegrationError>> {
        self.category_code
            .clone()
            .map(|code| MERCHANT_CATEGORY_CODE.checked(code))
            .transpose()
    }

    pub(super) fn customer_service_phone_number(
        &self,
    ) -> Result<Option<Secret<String>>, Report<IntegrationError>> {
        self.customer_service_phone_number
            .clone()
            .map(|phone| CUSTOMER_SERVICE_PHONE.checked_secret(phone))
            .transpose()
    }

    /// Soft descriptor group; omitted when no override is set.
    pub(super) fn group(&self) -> Result<Option<MerchantOverrideGroup>, Report<IntegrationError>> {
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
pub(super) fn customer_info_group(
    flow_data: &PaymentFlowData,
) -> Result<Option<CustomerInfoGroup>, Report<IntegrationError>> {
    // AVS needs both, so check formats only when both are present and the group is sent.
    match (
        flow_data.get_optional_billing_line1(),
        flow_data.get_optional_billing_zip(),
    ) {
        (Some(line1), Some(zip)) => Ok(Some(CustomerInfoGroup {
            billing_address: BILLING_LINE1.checked_secret(line1)?,
            billing_postal_code: BILLING_ZIP.checked_secret(zip)?,
            // Names should be submitted "only in SetupMandate transactions where AVS is present"
            first_name: None,
            last_name: None,
            middle_name: None,
        })),
        (Some(_), None) | (None, Some(_)) | (None, None) => Ok(None),
    }
}

pub(super) fn website_url(
    url: &str,
    card_type: CardType,
) -> Result<String, Report<IntegrationError>> {
    let format = match card_type {
        CardType::Visa | CardType::Discover => &WEBSITE_URL_VISA_DISCOVER,
        CardType::MasterCard | CardType::Amex | CardType::Diners | CardType::Jcb => &WEBSITE_URL,
    };
    format.checked(url.to_owned())
}

/// UMF Additional Amount Type: every Discover-network MIT must send the original approved amount as FirstAuthAmt.
pub(super) fn discover_first_authorization_amount(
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

// =============================================================================
// DATAWIRE ENVELOPE AND REQUEST ERRORS
// =============================================================================

/// The Datawire request carrying a GMF message, rendered with the GMF in CDATA.
pub(super) fn datawire_envelope<G: Serialize>(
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
pub(super) fn datawire_auth(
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
pub(super) fn render_xml<D: Serialize>(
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
pub(super) fn error_context(reason: &str) -> IntegrationErrorContext {
    IntegrationErrorContext {
        additional_context: Some(reason.to_string()),
        ..Default::default()
    }
}

pub(super) fn not_supported(message: String) -> Report<IntegrationError> {
    error_stack::report!(IntegrationError::NotSupported {
        message,
        connector: CONNECTOR_NAME,
        context: error_context("Rapid Connect does not support this request"),
    })
}

/// Card 3DS (CAVV/AAV) is not mapped, so a 3DS card payment is refused rather than sent as non-3DS.
pub(in crate::connectors::rapidconnect) fn reject_card_three_ds<T: PaymentMethodDataTypes>(
    payment_method: &PaymentMethodData<T>,
    three_ds_requested: bool,
) -> Result<(), Report<IntegrationError>> {
    match (payment_method, three_ds_requested) {
        (PaymentMethodData::Card(_) | PaymentMethodData::CardWithNoCvc(_), true) => {
            Err(not_supported("3DS card payments".to_string()))
        }
        (PaymentMethodData::Card(_) | PaymentMethodData::CardWithNoCvc(_), false)
        | (
            PaymentMethodData::Wallet(_)
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
            | PaymentMethodData::WalletProxy(_)
            | PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::PayLater(_)
            | PaymentMethodData::BankRedirect(_)
            | PaymentMethodData::BankDebit(_)
            | PaymentMethodData::BankTransfer(_)
            | PaymentMethodData::Crypto(_)
            | PaymentMethodData::MandatePayment
            | PaymentMethodData::Reward
            | PaymentMethodData::RealTimePayment(_)
            | PaymentMethodData::Upi(_)
            | PaymentMethodData::Voucher(_)
            | PaymentMethodData::GiftCard(_)
            | PaymentMethodData::PaymentMethodToken(_)
            | PaymentMethodData::OpenBanking(_)
            | PaymentMethodData::NetworkToken(_)
            | PaymentMethodData::MobilePayment(_),
            _,
        ) => Ok(()),
    }
}

// =============================================================================
// RESPONSE HANDLING SHARED BY EVERY FLOW
// =============================================================================

/// Values Capture and Void must replay from this Authorization.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RapidconnectAuthMetadata {
    pub stan: String,
    pub local_date_time: String,
    pub transmission_date_time: String,
    pub response_code: ResponseCode,
    /// UMF 5.1.6: the Authorization's AthNtwkID.
    #[serde(default)]
    pub network_id: Option<String>,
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
}

/// The message a follow-up refers to in OrigAuthGrp.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OriginalMessage {
    pub stan: String,
    pub local_date_time: String,
    pub transmission_date_time: String,
    pub response_code: ResponseCode,
    /// UMF 5.1.6: AthNtwkID, sent back as OrigAthNtwkID.
    #[serde(default)]
    pub network_id: Option<String>,
}

impl OriginalMessage {
    /// UMF 7.1: the OrigAuthGrp a Completion or Void sends for this message.
    pub(super) fn original_authorization_group(
        self,
        auth_id: Option<String>,
    ) -> OriginalAuthorizationGroup {
        OriginalAuthorizationGroup {
            auth_id,
            local_date_time: self.local_date_time,
            transmission_date_time: self.transmission_date_time,
            stan: self.stan,
            // Mandatory on a Void (matrix M; staging RE005 without it), sent on a Completion as stored.
            response_code: String::from(self.response_code),
            network_id: self.network_id,
        }
    }
}

impl RapidconnectAuthMetadata {
    pub(super) fn authorization(&self) -> OriginalMessage {
        OriginalMessage {
            stan: self.stan.clone(),
            local_date_time: self.local_date_time.clone(),
            transmission_date_time: self.transmission_date_time.clone(),
            response_code: self.response_code.clone(),
            network_id: self.network_id.clone(),
        }
    }

    /// UMF 19.1.1: the returned EcommTxnInd must be repeated; otherwise the one sent.
    pub(super) fn follow_up_ecommerce_indicator(&self) -> Option<WireValue<EcommerceIndicator>> {
        self.returned
            .ecommerce_indicator
            .clone()
            .map(WireValue::Returned)
            .or(self.ecomm_txn_ind.map(WireValue::Sent))
    }

    /// UMF 19.2.7: a returned UCAFCollectInd must be repeated; else the one an MIT sent.
    pub(super) fn follow_up_secure_transaction_group(&self) -> Option<SecureTransactionGroup> {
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
    /// UMF 13.1.17.
    pub visa_funding_source: Option<VisaFundingSource>,
    /// UMF 13.1.18.
    pub visa_product_platform: Option<VisaProductPlatform>,
    /// UMF 13.1.19.
    pub visa_cardholder_id_method: Option<VisaCardholderIdMethod>,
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

/// Whether a message that did not succeed left the payment unchanged, or its outcome is unknown.
#[derive(Debug, Clone, Copy)]
pub(in crate::connectors::rapidconnect) enum FailureKind {
    Failed,
    /// UMF 25.2 / Datawire timeouts: Fiserv may have processed it.
    Unknown,
}

impl FailureKind {
    pub(super) fn status(self, failed: AttemptStatus) -> AttemptStatus {
        match self {
            Self::Failed => failed,
            Self::Unknown => AttemptStatus::Pending,
        }
    }
}

/// A failed or unknown outcome, reported to Prism as an error response.
pub(super) struct FailedOutcome {
    pub(super) kind: FailureKind,
    pub(super) code: String,
    pub(super) message: String,
    pub(super) reason: Option<String>,
    pub(super) network_advice_code: Option<String>,
}

impl FailedOutcome {
    pub(super) fn into_error_response(
        self,
        http_code: u16,
        reference_id: &str,
        status: AttemptStatus,
    ) -> ErrorResponse {
        self.into_flow_error_response(http_code, reference_id, FlowStatus::Payment(status))
    }

    pub(super) fn into_flow_error_response(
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

/// The GMF answer a request expects back.
#[derive(Debug, Clone, Copy)]
pub(super) enum ExpectedMessage {
    /// CreditRequest answered by a CreditResponse.
    Credit,
    /// ReversalRequest answered by a ReversalResponse.
    Reversal,
}

impl ExpectedMessage {
    fn response_name(self) -> &'static str {
        match self {
            Self::Credit => "CreditResponse",
            Self::Reversal => "ReversalResponse",
        }
    }

    fn request_name(self) -> &'static str {
        match self {
            Self::Credit => "CreditRequest",
            Self::Reversal => "ReversalRequest",
        }
    }
}

/// An approved answer: the message, its response code and the flow's status.
pub(super) struct Approved<'a, S> {
    pub(super) message: &'a CreditResponse,
    pub(super) response_code: &'a ResponseCode,
    pub(super) status: S,
}

/// Shared answer handling; `status` is the flow's approved-status mapping, None meaning declined.
pub(super) fn approved_message<'a, S>(
    response: &'a DatawireResponse,
    http_code: u16,
    expected: ExpectedMessage,
    status: impl Fn(&ResponseCode) -> Option<S>,
) -> Result<Result<Approved<'a, S>, FailedOutcome>, Report<ConnectorError>> {
    let message = match (expected, gmf_message(response, http_code)?) {
        (_, Err(not_answered)) => return Ok(Err(not_answered)),
        (_, Ok(GmfMessage::Reject(reject))) => {
            return Ok(Err(declined(
                FailureKind::Failed,
                reject.response.as_ref(),
                None,
                "RejectResponse without RespGrp",
            )))
        }
        (ExpectedMessage::Credit, Ok(GmfMessage::Credit(message)))
        | (ExpectedMessage::Reversal, Ok(GmfMessage::Reversal(message))) => message,
        (ExpectedMessage::Credit, Ok(GmfMessage::Reversal(_)))
        | (ExpectedMessage::Reversal, Ok(GmfMessage::Credit(_))) => {
            return Err(error_stack::report!(utils::response_deserialization_fail(
                http_code,
                format!(
                    "rapidconnect: unexpected GMF message in answer to a {}",
                    expected.request_name()
                ),
            )))
        }
    };
    let response_code = message
        .response
        .as_ref()
        .and_then(|group| group.response_code.as_ref())
        .ok_or_else(|| {
            error_stack::report!(utils::response_deserialization_fail(
                http_code,
                format!(
                    "rapidconnect: {} without RespGrp/RespCode",
                    expected.response_name()
                ),
            ))
        })?;
    Ok(match status(response_code) {
        Some(status) => Ok(Approved {
            message,
            response_code,
            status,
        }),
        None => Err(declined(
            failure_kind(response_code),
            message.response.as_ref(),
            message.merchant_advice_code(),
            &format!("{} without RespGrp", expected.response_name()),
        )),
    })
}

/// Layers 1-2: did Datawire deliver the request and return a GMF answer?
pub(super) fn gmf_message(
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

pub(super) fn delivered_gmf_message(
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
pub(super) fn declined(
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
pub(in crate::connectors::rapidconnect) fn approved_status(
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
        // Special case for SetupMandate only: UMF 23.1 treats 785 on a $0 Verification as an approval.
        (ResponseCode::NoReasonToDecline, AuthorizationKind::Verification) => {
            Some(AttemptStatus::Charged)
        }
        // A $0 Verification has nothing to partially approve.
        (ResponseCode::PartiallyApproved, AuthorizationKind::Verification) => None,
        (
            ResponseCode::NoReasonToDecline,
            AuthorizationKind::Sale | AuthorizationKind::Authorization,
        ) => None,
        (
            ResponseCode::RequestInProgress
            | ResponseCode::IssuerTimedOut
            | ResponseCode::Unrecognized(_),
            _,
        ) => None,
    }
}

pub(in crate::connectors::rapidconnect) fn failure_kind(
    response_code: &ResponseCode,
) -> FailureKind {
    match response_code {
        // UMF 25.2: a timeout reversal is required, so the outcome is unknown.
        ResponseCode::IssuerTimedOut => FailureKind::Unknown,
        // UMF 23.1: the request is still being processed.
        ResponseCode::RequestInProgress => FailureKind::Unknown,
        ResponseCode::Approved
        | ResponseCode::PartiallyApproved
        | ResponseCode::ApprovedVip
        | ResponseCode::NoReasonToDecline
        | ResponseCode::Unrecognized(_) => FailureKind::Failed,
    }
}

/// Rapid Connect sends ISO 4217 numeric codes; Prism has no reverse lookup.
pub(in crate::connectors::rapidconnect) fn currency_from_numeric(code: &str) -> Option<Currency> {
    Currency::iter().find(|currency| currency.iso_4217() == code)
}

/// The amount and currency Fiserv approved, for the integrity check.
pub(super) fn approved_money(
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

/// What an approved Authorize or RepeatPayment sent that its follow-ups repeat.
pub(super) struct SentAuthorizationValues {
    pub(super) ecomm_txn_ind: Option<EcommerceIndicator>,
    pub(super) ucaf_collection: Option<UcafCollection>,
    pub(super) wallet_channel: Option<WalletChannel>,
}

impl CreditResponse {
    /// Brand network transaction id, kept exactly as returned.
    pub(super) fn network_transaction_id(&self) -> Option<String> {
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

    pub(super) fn network_transaction_link_id(&self) -> Option<String> {
        self.common
            .as_ref()
            .and_then(|common| common.transaction_link_id.clone())
    }

    pub(super) fn returned_values(&self) -> ReturnedValues {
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
            visa_funding_source: self
                .visa
                .as_ref()
                .and_then(|visa| visa.funding_source.clone()),
            visa_product_platform: self
                .visa
                .as_ref()
                .and_then(|visa| visa.product_platform.clone()),
            visa_cardholder_id_method: self
                .visa
                .as_ref()
                .and_then(|visa| visa.cardholder_id_method.clone()),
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

    pub(super) fn merchant_advice_code(&self) -> Option<String> {
        self.bill_payment
            .as_ref()
            .and_then(|bill_payment| bill_payment.merchant_advice_code.clone())
    }

    pub(super) fn payment_checks(&self) -> Result<Option<serde_json::Value>, serde_json::Error> {
        let checks = self.card.as_ref().map(|card| CardPaymentChecks {
            avs_result_code: card.avs_result.clone(),
            cvv_result_code: card.cvv_result.clone().map(String::from),
        });
        checks
            .filter(|checks| checks.avs_result_code.is_some() || checks.cvv_result_code.is_some())
            .map(serde_json::to_value)
            .transpose()
    }

    /// Visa only: card type and funding source from AcctFundingSrc.
    pub(super) fn visa_funding(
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

    pub(super) fn visa_card_subtype(&self) -> Option<String> {
        self.visa
            .as_ref()
            .and_then(|visa| visa.card_level_result.as_deref())
            .map(|level| level.trim().to_string())
    }

    /// Per-payment-method data Prism stores (auth code, checks, Visa card details).
    pub(super) fn connector_response<T: PaymentMethodDataTypes>(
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
            PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(
                DecryptedWalletTokenDetailsForNetworkTransactionId {
                    token_source: None, ..
                },
            )
            | PaymentMethodData::Wallet(
                WalletData::AliPayQr(_)
                | WalletData::AliPayRedirect(_)
                | WalletData::AliPayHkRedirect(_)
                | WalletData::AliPayHkQr(_)
                | WalletData::BluecodeRedirect { .. }
                | WalletData::AmazonPayRedirect(_)
                | WalletData::MomoRedirect(_)
                | WalletData::KakaoPayRedirect(_)
                | WalletData::GoPayRedirect(_)
                | WalletData::GcashRedirect(_)
                | WalletData::ApplePayRedirect(_)
                | WalletData::ApplePayThirdPartySdk(_)
                | WalletData::DanaRedirect { .. }
                | WalletData::LinePayRedirect { .. }
                | WalletData::GrabpayRedirect { .. }
                | WalletData::GooglePayRedirect(_)
                | WalletData::GooglePayThirdPartySdk(_)
                | WalletData::MbWayRedirect(_)
                | WalletData::MobilePayRedirect(_)
                | WalletData::PaypalRedirect(_)
                | WalletData::PaypalSdk(_)
                | WalletData::Paze(_)
                | WalletData::SamsungPay(_)
                | WalletData::TwintRedirect { .. }
                | WalletData::VippsRedirect { .. }
                | WalletData::TouchNGoRedirect(_)
                | WalletData::WeChatPayRedirect(_)
                | WalletData::WeChatPayQr(_)
                | WalletData::CashappQr(_)
                | WalletData::SwishQr(_)
                | WalletData::Mifinity(_)
                | WalletData::RevolutPay(_)
                | WalletData::MbWay(_)
                | WalletData::Satispay(_)
                | WalletData::SatispayIntent(_)
                | WalletData::SatispayQr(_)
                | WalletData::Wero(_)
                | WalletData::LazyPayRedirect(_)
                | WalletData::PhonePeRedirect(_)
                | WalletData::BillDeskRedirect(_)
                | WalletData::CashfreeRedirect(_)
                | WalletData::PayURedirect(_)
                | WalletData::EaseBuzzRedirect(_)
                | WalletData::PaymayaRedirect(_)
                | WalletData::PayhereRedirect { .. }
                | WalletData::BoostRedirect { .. }
                | WalletData::AliPayPlusRedirect { .. }
                | WalletData::QwikcilverWalletDirect(_)
                | WalletData::Skrill(_)
                | WalletData::Neteller(_)
                | WalletData::PaypayRedirect(_)
                | WalletData::NaverpayRedirect(_)
                | WalletData::TruemoneyWalletRedirect(_)
                | WalletData::RabbitLinePayRedirect(_)
                | WalletData::TruemoneyWalletQr(_)
                | WalletData::RabbitLinePayQr(_)
                | WalletData::Masterpass {},
            )
            | PaymentMethodData::Card(_)
            | PaymentMethodData::CardWithNoCvc(_)
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
            | PaymentMethodData::WalletProxy(_)
            | PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::PayLater(_)
            | PaymentMethodData::BankRedirect(_)
            | PaymentMethodData::BankDebit(_)
            | PaymentMethodData::BankTransfer(_)
            | PaymentMethodData::Crypto(_)
            | PaymentMethodData::MandatePayment
            | PaymentMethodData::Reward
            | PaymentMethodData::RealTimePayment(_)
            | PaymentMethodData::Upi(_)
            | PaymentMethodData::Voucher(_)
            | PaymentMethodData::GiftCard(_)
            | PaymentMethodData::PaymentMethodToken(_)
            | PaymentMethodData::OpenBanking(_)
            | PaymentMethodData::NetworkToken(_)
            | PaymentMethodData::MobilePayment(_) => {
                AdditionalPaymentMethodConnectorResponse::Card {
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
                }
            }
        };
        Ok(ConnectorResponseData::with_additional_payment_method_data(
            data,
        ))
    }

    /// What follow-ups send in OrigAuthGrp for this approved message.
    pub(super) fn original_message(
        &self,
        response_code: &ResponseCode,
        http_code: u16,
        message_name: &str,
    ) -> Result<OriginalMessage, Report<ConnectorError>> {
        let missing = |field: &str| {
            error_stack::report!(utils::response_deserialization_fail(
                http_code,
                format!("rapidconnect: approved {message_name} without {field}"),
            ))
        };
        let common = self.common.as_ref().ok_or_else(|| missing("CommonGrp"))?;
        let local_date_time = common
            .local_date_time
            .clone()
            .ok_or_else(|| missing("LocalDateTime"))?;
        Ok(OriginalMessage {
            stan: common.stan.clone().ok_or_else(|| missing("STAN"))?,
            // UMF 3.1.5: OrigTranDateTime is the time we sent, not Fiserv's; we sent it as LocalDateTime too.
            transmission_date_time: local_date_time.clone(),
            local_date_time,
            response_code: response_code.clone(),
            network_id: self
                .response
                .as_ref()
                .and_then(|response| response.network_id.clone()),
        })
    }

    pub(super) fn authorization_metadata(
        &self,
        response_code: &ResponseCode,
        sent: SentAuthorizationValues,
        http_code: u16,
    ) -> Result<RapidconnectAuthMetadata, Report<ConnectorError>> {
        let OriginalMessage {
            stan,
            local_date_time,
            transmission_date_time,
            response_code,
            network_id,
        } = self.original_message(response_code, http_code, "CreditResponse")?;
        Ok(RapidconnectAuthMetadata {
            stan,
            local_date_time,
            transmission_date_time,
            response_code,
            network_id,
            ecomm_txn_ind: sent.ecomm_txn_ind,
            ucaf_collection: sent.ucaf_collection,
            wallet_channel: sent.wallet_channel,
            returned: self.returned_values(),
            completion: None,
        })
    }
}
