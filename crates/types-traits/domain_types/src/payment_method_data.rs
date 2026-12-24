use std::fmt::Debug;

use base64::Engine;
use common_enums::{
    CardNetwork, CardSegmentType, CardType as CommonCardType, CountryAlpha2, FundingSource,
    RegulatedName, SamsungPayCardBrand,
};
use common_utils::{
    ext_traits::OptionExt, new_types::MaskedBankAccount, pii::UpiVpaMaskingStrategy, Email,
    ValidationError,
};
use error_stack::{self, ResultExt};
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use time::{Date, PrimitiveDateTime};
use utoipa::ToSchema;

pub use crate::router_data::PazeDecryptedData;
use crate::{
    errors::{IntegrationError, IntegrationErrorContext},
    utils::{
        expand_expiry_year_to_four_digits, get_card_issuer, missing_field_err, CardIssuer, Error,
    },
};

#[derive(Eq, PartialEq, Clone, Debug, Serialize, Deserialize, Default)]
pub struct CardWithNoCvc {
    pub card_number: cards::CardNumber,
    pub card_exp_month: Secret<String>,
    pub card_exp_year: Secret<String>,
    pub card_issuer: Option<String>,
    pub card_network: Option<CardNetwork>,
    pub card_type: Option<String>,
    pub card_issuing_country: Option<String>,
    pub bank_code: Option<String>,
    pub nick_name: Option<Secret<String>>,
    pub card_holder_name: Option<Secret<String>>,
    pub co_badged_card_data: Option<CoBadgedCardData>,
}

impl CardWithNoCvc {
    pub fn get_card_issuer(&self) -> Result<CardIssuer, error_stack::Report<IntegrationError>> {
        get_card_issuer(self.card_number.peek())
    }

    pub fn get_card_expiry_year_2_digit(&self) -> Result<Secret<String>, IntegrationError> {
        let binding = self.card_exp_year.clone();
        let year = binding.peek();
        match year {
            y if y.contains("{{") => Ok(Secret::new(y.to_string())),
            y => Ok(Secret::new(
                y.get(y.len() - 2..)
                    .ok_or(IntegrationError::InvalidDataFormat {
                        field_name: "payment_method_data.card.card_exp_year",
                        context: IntegrationErrorContext {
                            additional_context: Some("Expected format: YY or YYYY".to_owned()),
                            ..Default::default()
                        },
                    })?
                    .to_string(),
            )),
        }
    }

    pub fn get_card_expiry_month_2_digit(&self) -> Result<Secret<String>, IntegrationError> {
        let month_str = self.card_exp_month.peek();
        match month_str {
            m if m.contains("{{") => Ok(Secret::new(m.to_string())),
            m => {
                let exp_month =
                    m.parse::<u8>()
                        .map_err(|_| IntegrationError::InvalidDataFormat {
                            field_name: "payment_method_data.card.card_exp_month",
                            context: IntegrationErrorContext {
                                additional_context: Some("Expected format: MM".to_owned()),
                                ..Default::default()
                            },
                        })?;
                let month =
                    cards::validate::CardExpirationMonth::try_from(exp_month).map_err(|_| {
                        IntegrationError::InvalidDataFormat {
                            field_name: "payment_method_data.card.card_exp_month",
                            context: IntegrationErrorContext {
                                additional_context: Some("Expected format: MM".to_owned()),
                                ..Default::default()
                            },
                        }
                    })?;
                Ok(Secret::new(month.two_digits()))
            }
        }
    }

    pub fn get_expiry_year_4_digit(&self) -> Secret<String> {
        expand_expiry_year_to_four_digits(&self.card_exp_year)
    }

    pub fn get_expiry_date_as_yymm(&self) -> Result<Secret<String>, IntegrationError> {
        let year = self.get_card_expiry_year_2_digit()?;
        let month = self.get_card_expiry_month_2_digit()?;
        Ok(Secret::new(format!("{}{}", year.peek(), month.peek())))
    }

    pub fn get_expiry_date_as_mmyy(&self) -> Result<Secret<String>, IntegrationError> {
        let year = self.get_card_expiry_year_2_digit()?;
        let month = self.get_card_expiry_month_2_digit()?;
        Ok(Secret::new(format!("{}{}", month.peek(), year.peek())))
    }

    pub fn get_expiry_date_as_yyyymm(
        &self,
        delimiter: &str,
    ) -> Result<Secret<String>, IntegrationError> {
        let year = self.get_expiry_year_4_digit();
        let month = self.get_card_expiry_month_2_digit()?;
        Ok(Secret::new(format!(
            "{}{}{}",
            year.peek(),
            delimiter,
            month.peek()
        )))
    }

    pub fn get_cardholder_name(&self) -> Result<Secret<String>, Error> {
        self.card_holder_name
            .clone()
            .ok_or_else(missing_field_err("card.card_holder_name"))
    }
}

#[derive(Eq, PartialEq, Clone, Debug, Serialize, Deserialize, Default)]
pub struct Card<T: PaymentMethodDataTypes> {
    pub card_number: RawCardNumber<T>,
    pub card_exp_month: Secret<String>,
    pub card_exp_year: Secret<String>,
    pub card_cvc: Secret<String>,
    pub card_issuer: Option<String>,
    pub card_network: Option<CardNetwork>,
    pub card_type: Option<String>,
    pub card_issuing_country: Option<String>,
    pub bank_code: Option<String>,
    pub nick_name: Option<Secret<String>>,
    pub card_holder_name: Option<Secret<String>>,
    pub co_badged_card_data: Option<CoBadgedCardData>,
}

pub trait PaymentMethodDataTypes: Clone {
    type Inner: Default + Debug + Send + Eq + PartialEq + Serialize + DeserializeOwned + Clone;

    /// Whether the card number is a vault alias rather than a validated PAN.
    /// Describes the data representation, not the vault's transport capabilities.
    const IS_VAULT_TOKEN: bool;

    fn peek_inner(inner: &Self::Inner) -> &str;
    fn is_cobadged_inner(inner: &Self::Inner) -> Result<bool, IntegrationError>;

    /// Builds the holder's inner representation from a validated card number, so conversions
    /// that are generic over the holder can populate a [`RawCardNumber`].
    fn inner_from_card_number(card_number: cards::CardNumber) -> Self::Inner;

    /// The raw PAN behind this value, for connectors that can only send real card numbers.
    ///
    /// Errors for a vault-aliased holder: those connectors have no injector wiring, so an alias
    /// would reach them unsubstituted. Connectors that do support vault aliases should hold a
    /// [`RawCardNumber`] instead of calling this. `connector` names the connector in the
    /// rejection.
    fn try_card_number(
        inner: &Self::Inner,
        connector: &'static str,
    ) -> Result<cards::CardNumber, IntegrationError>;
}

/// PCI holder implementation for handling raw PCI data
#[derive(Default, Debug, Eq, PartialEq, Serialize, Deserialize, Clone)]
pub struct DefaultPCIHolder;

/// Vault token holder implementation for handling vault token data
#[derive(Default, Debug, Eq, PartialEq, Serialize, Deserialize, Clone)]
pub struct VaultTokenHolder;
/// Generic CardNumber struct that uses PaymentMethodDataTypes trait
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct RawCardNumber<T: PaymentMethodDataTypes>(pub T::Inner);

impl<T: PaymentMethodDataTypes> RawCardNumber<T> {
    pub fn peek(&self) -> &str {
        T::peek_inner(&self.0)
    }

    pub fn is_cobadged_card(&self) -> Result<bool, IntegrationError> {
        T::is_cobadged_inner(&self.0)
    }

    /// See [`PaymentMethodDataTypes::try_card_number`].
    pub fn try_card_number(
        &self,
        connector: &'static str,
    ) -> Result<cards::CardNumber, IntegrationError> {
        T::try_card_number(&self.0, connector)
    }
}

impl PaymentMethodDataTypes for DefaultPCIHolder {
    type Inner = cards::CardNumber;

    const IS_VAULT_TOKEN: bool = false;

    fn peek_inner(inner: &Self::Inner) -> &str {
        inner.peek()
    }

    fn inner_from_card_number(card_number: cards::CardNumber) -> Self::Inner {
        card_number
    }

    fn try_card_number(
        inner: &Self::Inner,
        _connector: &'static str,
    ) -> Result<cards::CardNumber, IntegrationError> {
        Ok(inner.clone())
    }

    fn is_cobadged_inner(inner: &Self::Inner) -> Result<bool, IntegrationError> {
        inner
            .is_cobadged_card()
            .map_err(|_| IntegrationError::InvalidDataFormat {
                field_name: "is_cobadged_card",
                context: IntegrationErrorContext {
                    additional_context: Some("Failed to determine cobadged card status".to_owned()),
                    ..Default::default()
                },
            })
    }
}

impl PaymentMethodDataTypes for VaultTokenHolder {
    type Inner = Secret<String>; //Token

    const IS_VAULT_TOKEN: bool = true;

    fn peek_inner(inner: &Self::Inner) -> &str {
        inner.peek()
    }

    /// A vault token is an opaque string, so a card number narrows to its string form. Reached
    /// only by holder-generic conversions; the vault-aliased paths build their inner value from
    /// the alias (or the injector placeholder) directly.
    fn inner_from_card_number(card_number: cards::CardNumber) -> Self::Inner {
        Secret::new(card_number.peek().to_string())
    }

    fn try_card_number(
        _inner: &Self::Inner,
        connector: &'static str,
    ) -> Result<cards::CardNumber, IntegrationError> {
        Err(IntegrationError::NotSupported {
            message: "A vault-aliased card number".to_string(),
            connector,
            context: IntegrationErrorContext {
                suggested_action: Some(
                    "Use a connector with external vault proxy support for vault-aliased cards"
                        .to_string(),
                ),
                ..Default::default()
            },
        })
    }

    fn is_cobadged_inner(_inner: &Self::Inner) -> Result<bool, IntegrationError> {
        // Vault tokens don't have cobadged concept - always return false
        Ok(false)
    }
}

// Generic implementation for all Card<T> types
impl<T: PaymentMethodDataTypes> Card<T> {
    pub fn get_card_expiry_year_2_digit(&self) -> Result<Secret<String>, IntegrationError> {
        let binding = self.card_exp_year.clone();
        let year = binding.peek();
        // If the value is a vault template token (e.g. {{$card_exp_year}}), pass it through as-is
        // so that the injector template substitution works correctly.
        match year {
            y if y.contains("{{") => Ok(Secret::new(y.to_string())),
            y => Ok(Secret::new(
                y.get(y.len() - 2..)
                    .ok_or(IntegrationError::InvalidDataFormat {
                        field_name: "payment_method_data.card.card_exp_year",
                        context: IntegrationErrorContext {
                            additional_context: Some("Expected format: YY or YYYY".to_owned()),
                            ..Default::default()
                        },
                    })?
                    .to_string(),
            )),
        }
    }

    pub fn get_card_expiry_month_2_digit(&self) -> Result<Secret<String>, IntegrationError> {
        let month_str = self.card_exp_month.peek();
        // If the value is a vault template token (e.g. {{$card_exp_month}}), pass it through as-is
        // so that the injector template substitution works correctly.
        match month_str {
            m if m.contains("{{") => Ok(Secret::new(m.to_string())),
            m => {
                let exp_month =
                    m.parse::<u8>()
                        .map_err(|_| IntegrationError::InvalidDataFormat {
                            field_name: "payment_method_data.card.card_exp_month",
                            context: IntegrationErrorContext {
                                additional_context: Some("Expected format: MM".to_owned()),
                                ..Default::default()
                            },
                        })?;
                let month =
                    cards::validate::CardExpirationMonth::try_from(exp_month).map_err(|_| {
                        IntegrationError::InvalidDataFormat {
                            field_name: "payment_method_data.card.card_exp_month",
                            context: IntegrationErrorContext {
                                additional_context: Some("Expected format: MM".to_owned()),
                                ..Default::default()
                            },
                        }
                    })?;
                Ok(Secret::new(month.two_digits()))
            }
        }
    }

    pub fn get_card_expiry_month_year_2_digit_with_delimiter(
        &self,
        delimiter: String,
    ) -> Result<Secret<String>, IntegrationError> {
        let year = self.get_card_expiry_year_2_digit()?;
        Ok(Secret::new(format!(
            "{}{}{}",
            self.card_exp_month.peek(),
            delimiter,
            year.peek()
        )))
    }

    pub fn get_expiry_year_4_digit(&self) -> Secret<String> {
        expand_expiry_year_to_four_digits(&self.card_exp_year)
    }

    pub fn get_expiry_month_as_i8(&self) -> Result<Secret<i8>, Error> {
        self.card_exp_month
            .peek()
            .clone()
            .parse::<i8>()
            .change_context(IntegrationError::InvalidDataFormat {
                field_name: "payment_method_data.card.card_exp_month",
                context: IntegrationErrorContext {
                    additional_context: Some("Expected format: MM".to_owned()),
                    ..Default::default()
                },
            })
            .map(Secret::new)
    }

    pub fn get_expiry_year_as_i32(&self) -> Result<Secret<i32>, Error> {
        self.card_exp_year
            .peek()
            .clone()
            .parse::<i32>()
            .change_context(IntegrationError::InvalidDataFormat {
                field_name: "payment_method_data.card.card_exp_year",
                context: IntegrationErrorContext {
                    additional_context: Some("Expected format: YY or YYYY".to_owned()),
                    ..Default::default()
                },
            })
            .map(Secret::new)
    }

    pub fn get_expiry_date_as_yyyymm(&self, delimiter: &str) -> Secret<String> {
        let year = self.get_expiry_year_4_digit();
        Secret::new(format!(
            "{}{}{}",
            year.peek(),
            delimiter,
            self.card_exp_month.peek()
        ))
    }

    pub fn get_expiry_date_as_mmyy(&self) -> Result<Secret<String>, IntegrationError> {
        let year = self.get_card_expiry_year_2_digit()?;
        let month = self.get_card_expiry_month_2_digit()?;
        Ok(Secret::new(format!("{}{}", month.peek(), year.peek())))
    }

    pub fn get_expiry_date_as_yymm(&self) -> Result<Secret<String>, IntegrationError> {
        let year = self.get_card_expiry_year_2_digit()?;
        let month = self.get_card_expiry_month_2_digit()?;
        Ok(Secret::new(format!("{}{}", year.peek(), month.peek())))
    }

    pub fn get_card_expiry_year_month_2_digit_with_delimiter(
        &self,
        delimiter: String,
    ) -> Result<Secret<String>, IntegrationError> {
        let year = self.get_card_expiry_year_2_digit()?;
        Ok(Secret::new(format!(
            "{}{}{}",
            year.peek(),
            delimiter,
            self.card_exp_month.peek()
        )))
    }

    pub fn get_cardholder_name(&self) -> Result<Secret<String>, Error> {
        self.card_holder_name
            .clone()
            .ok_or_else(missing_field_err("card.card_holder_name"))
    }

    pub fn get_optional_cardholder_name(&self) -> Option<Secret<String>> {
        self.card_holder_name.clone()
    }

    /// Expiry month as an integer, validated to the 1..=12 range.
    ///
    /// Unlike [`Self::get_expiry_month_as_i8`] this rejects an out-of-range month
    /// rather than only a non-numeric one, for connectors whose API types the field
    /// as a bounded integer.
    pub fn get_expiry_month_as_u8(&self) -> Result<u8, Error> {
        self.card_exp_month
            .peek()
            .trim()
            .parse::<u8>()
            .ok()
            .filter(|month| (1..=12).contains(month))
            .ok_or_else(|| {
                error_stack::report!(IntegrationError::InvalidDataFormat {
                    field_name: "payment_method_data.card.card_exp_month",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Expected an integer between 1 and 12".to_owned(),
                        ),
                        ..Default::default()
                    },
                })
            })
    }

    /// Expiry year expanded to four digits and parsed, validated to 2000..=2099.
    ///
    /// Combines [`Self::get_expiry_year_4_digit`] with the parse and range check that
    /// connectors typing the field as a four-digit integer would otherwise repeat.
    pub fn get_expiry_year_4_digit_as_u16(&self) -> Result<u16, Error> {
        self.get_expiry_year_4_digit()
            .peek()
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|year| (2000..=2099).contains(year))
            .ok_or_else(|| {
                error_stack::report!(IntegrationError::InvalidDataFormat {
                    field_name: "payment_method_data.card.card_exp_year",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Expected a four-digit year between 2000 and 2099".to_owned(),
                        ),
                        ..Default::default()
                    },
                })
            })
    }

    /// The card security code, rejecting an absent or blank value.
    ///
    /// `card_cvc` is not optional in the type, so a caller that omits it arrives here
    /// as an empty string. Connectors whose API declares the field required should use
    /// this rather than forwarding a blank CVC and taking a processor-side decline.
    pub fn get_card_cvc_required(&self) -> Result<Secret<String>, Error> {
        if self.card_cvc.peek().trim().is_empty() {
            Err(error_stack::report!(
                IntegrationError::MissingRequiredField {
                    field_name: "payment_method_data.card.card_cvc",
                    context: IntegrationErrorContext::default(),
                }
            ))
        } else {
            Ok(self.card_cvc.clone())
        }
    }
}

impl Card<DefaultPCIHolder> {
    pub fn get_card_issuer(&self) -> Result<CardIssuer, error_stack::Report<IntegrationError>> {
        get_card_issuer(self.card_number.peek())
    }
    pub fn get_expiry_date_as_mmyyyy(&self, delimiter: &str) -> Secret<String> {
        let year = self.get_expiry_year_4_digit();
        Secret::new(format!(
            "{}{}{}",
            self.card_exp_month.peek(),
            delimiter,
            year.peek()
        ))
    }
}

#[derive(Eq, PartialEq, Clone, Debug, Serialize, Deserialize)]
pub enum PaymentMethodData<T: PaymentMethodDataTypes> {
    Card(Card<T>),
    CardWithNoCvc(CardWithNoCvc),
    CardDetailsForNetworkTransactionId(CardDetailsForNetworkTransactionId<T>),
    DecryptedWalletTokenDetailsForNetworkTransactionId(
        DecryptedWalletTokenDetailsForNetworkTransactionId,
    ),
    WalletProxy(WalletProxyData),
    CardRedirect(CardRedirectData),
    Wallet(WalletData),
    PayLater(PayLaterData),
    BankRedirect(BankRedirectData),
    BankDebit(BankDebitData),
    BankTransfer(Box<BankTransferData>),
    Crypto(CryptoData),
    MandatePayment,
    Reward,
    RealTimePayment(Box<RealTimePaymentData>),
    Upi(UpiData),
    Voucher(VoucherData),
    GiftCard(Box<GiftCardData>),
    PaymentMethodToken(PaymentMethodToken),
    OpenBanking(OpenBankingData),
    NetworkToken(NetworkTokenData),
    MobilePayment(MobilePaymentData),
}

impl<T: PaymentMethodDataTypes> PaymentMethodData<T> {
    /// Extracts the UpiSource from UPI payment method data
    /// Returns None if the payment method is not UPI or if upi_source is not set
    pub fn get_upi_source(&self) -> Option<&UpiSource> {
        match self {
            Self::Upi(upi_data) => match upi_data {
                UpiData::UpiIntent(intent_data) => intent_data.upi_source.as_ref(),
                UpiData::UpiQr(qr_data) => qr_data.upi_source.as_ref(),
                UpiData::UpiCollect(collect_data) => collect_data.upi_source.as_ref(),
            },
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenBankingData {
    OpenBankingPIS {},
}

#[derive(Eq, PartialEq, Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MobilePaymentData {
    DirectCarrierBilling {
        /// The phone number of the user
        msisdn: Secret<String>,
        /// Unique user identifier
        client_uid: Option<String>,
    },
}

#[derive(Eq, PartialEq, Clone, Debug, Serialize, Deserialize, Default)]
pub struct NetworkTokenData {
    pub token_number: cards::NetworkToken,
    pub token_exp_month: Secret<String>,
    pub token_exp_year: Secret<String>,
    pub token_cryptogram: Option<Secret<String>>,
    pub card_issuer: Option<String>,
    pub card_network: Option<common_enums::CardNetwork>,
    pub card_type: Option<String>,
    pub card_issuing_country: Option<String>,
    pub bank_code: Option<String>,
    pub nick_name: Option<Secret<String>>,
    pub eci: Option<String>,
    pub card_holder_name: Option<Secret<String>>,
}

impl NetworkTokenData {
    pub fn get_card_issuer(&self) -> Result<CardIssuer, error_stack::Report<IntegrationError>> {
        get_card_issuer(self.token_number.peek())
    }

    pub fn get_expiry_year_4_digit(&self) -> Secret<String> {
        expand_expiry_year_to_four_digits(&self.token_exp_year)
    }
    pub fn get_token_expiry_year_2_digit(&self) -> Result<Secret<String>, IntegrationError> {
        let binding = self.token_exp_year.clone();
        let year = binding.peek();
        Ok(Secret::new(
            year.get(year.len() - 2..)
                .ok_or(IntegrationError::InvalidDataFormat {
                    field_name: "payment_method_data.card.token_exp_year",
                    context: IntegrationErrorContext {
                        additional_context: Some("Expected format: YY or YYYY".to_owned()),
                        ..Default::default()
                    },
                })?
                .to_string(),
        ))
    }

    pub fn get_network_token(&self) -> cards::NetworkToken {
        self.token_number.clone()
    }

    pub fn get_network_token_expiry_month(&self) -> Secret<String> {
        self.token_exp_month.clone()
    }

    pub fn get_token_expiry_month_2_digit(&self) -> Result<Secret<String>, IntegrationError> {
        let invalid_month = || IntegrationError::InvalidDataFormat {
            field_name: "payment_method_data.network_token.token_exp_month",
            context: IntegrationErrorContext {
                additional_context: Some("Expected format: MM".to_owned()),
                ..Default::default()
            },
        };
        let exp_month = self
            .token_exp_month
            .peek()
            .parse::<u8>()
            .map_err(|_| invalid_month())?;
        let month = cards::validate::CardExpirationMonth::try_from(exp_month)
            .map_err(|_| invalid_month())?;
        Ok(Secret::new(month.two_digits()))
    }

    pub fn get_network_token_expiry_year(&self) -> Secret<String> {
        self.token_exp_year.clone()
    }

    pub fn get_cryptogram(&self) -> Option<Secret<String>> {
        self.token_cryptogram.clone()
    }
}

#[derive(serde::Deserialize, serde::Serialize, Debug, Clone, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum GiftCardData {
    Givex(GiftCardDetails),
    PaySafeCard {},
}

#[derive(serde::Deserialize, serde::Serialize, Debug, Clone, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub struct GiftCardDetails {
    /// The gift card number
    pub number: Secret<String>,
    /// The card verification code.
    pub cvc: Secret<String>,
}

#[derive(Eq, PartialEq, Debug, serde::Deserialize, serde::Serialize, Clone)]
#[serde(rename_all = "snake_case")]
pub struct PaymentMethodToken {
    pub token: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token_payment_method_type: Option<TokenPaymentMethod>,
}

#[derive(Eq, PartialEq, Debug, Clone, Copy, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenPaymentMethod {
    ApplePay,
    GooglePay,
    Klarna,
}

impl TokenPaymentMethod {
    pub fn payment_method_type(self) -> Option<common_enums::PaymentMethodType> {
        match self {
            Self::Klarna => Some(common_enums::PaymentMethodType::Klarna),
            // Kept `None`: to ensure backward compatibility. As it was sent none and   reporting ApplePay / GooglePay here changes how connectors that branch on it
            Self::ApplePay | Self::GooglePay => None,
        }
    }

    /// The payment method category a token of this kind belongs to.
    pub fn payment_method(self) -> common_enums::PaymentMethod {
        match self {
            Self::Klarna => common_enums::PaymentMethod::PayLater,
            Self::ApplePay | Self::GooglePay => common_enums::PaymentMethod::Wallet,
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BoletoVoucherData {
    /// The shopper's social security number
    pub social_security_number: Option<Secret<String>>,
    /// Merchant-controlled boleto due date. When absent, connectors fall back to a default window.
    pub expiration_date: Option<PrimitiveDateTime>,
}

#[derive(Debug, Clone, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AlfamartVoucherData {}

#[derive(Debug, Clone, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct IndomaretVoucherData {}

#[derive(Debug, Clone, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct JCSVoucherData {}

/// Data required for the next step in a voucher-based payment flow.
///
/// Voucher payments (like Boleto in Brazil) require the customer to complete payment offline
/// by visiting a physical location or using banking apps. This structure contains all the
/// information needed to display payment instructions to the customer, including:
/// - Reference number to identify the payment
/// - Barcode/digitable line for scanning or manual entry
/// - URLs to download or view payment instructions
/// - QR code URL for mobile wallet payments (Pix)
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct VoucherNextStepData {
    /// Voucher entry date
    pub entry_date: Option<String>,
    /// Voucher expiry date and time
    pub expires_at: Option<i64>,
    /// Voucher expiry date and time
    pub expiry_date: Option<PrimitiveDateTime>,
    /// Reference number required for the transaction
    pub reference: String,
    /// Url to download the payment instruction
    pub download_url: Option<String>,
    /// Url to payment instruction page
    pub instructions_url: Option<String>,
    /// Human-readable numeric version of the barcode.
    pub digitable_line: Option<Secret<String>>,
    /// Machine-readable numeric code used to generate the barcode representation.
    pub barcode: Option<Secret<String>>,
    /// The url for Pix Qr code given by the connector associated with the voucher
    pub qr_code_url: Option<String>,
}

#[derive(Debug, Clone, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoucherData {
    Boleto(Box<BoletoVoucherData>),
    Efecty,
    PagoEfectivo,
    RedCompra,
    RedPagos,
    Alfamart(Box<AlfamartVoucherData>),
    Indomaret(Box<IndomaretVoucherData>),
    Oxxo,
    SevenEleven(Box<JCSVoucherData>),
    Lawson(Box<JCSVoucherData>),
    MiniStop(Box<JCSVoucherData>),
    FamilyMart(Box<JCSVoucherData>),
    Seicomart(Box<JCSVoucherData>),
    PayEasy(Box<JCSVoucherData>),
}

#[derive(Debug, Clone, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UpiData {
    /// UPI Collect - Customer approves a collect request sent to their UPI app
    UpiCollect(UpiCollectData),
    /// UPI Intent - Customer is redirected to their UPI app with a pre-filled payment request
    UpiIntent(UpiIntentData),
    /// UPI QR - Unique QR generated per txn
    UpiQr(UpiQrData),
}

#[derive(Debug, Clone, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum UpiSource {
    UpiCc,      // UPI Credit Card (RuPay credit on UPI)
    UpiCl,      // UPI Credit Line
    UpiAccount, // UPI Bank Account (Savings)
    UpiCcCl,    // UPI Credit Card + Credit Line
    UpiPpi,     // UPI Prepaid Payment Instrument
    UpiVoucher, // UPI Voucher
}

impl UpiSource {
    /// Converts UpiSource to payment mode string for PhonePe connector
    /// Maps: UPI_CC/UPI_CL/UPI_CC_CL/UPI_PPI/UPI_VOUCHER -> "ALL", UPI_ACCOUNT -> "ACCOUNT"
    pub fn to_payment_mode(&self) -> String {
        match self {
            Self::UpiCc | Self::UpiCl | Self::UpiCcCl | Self::UpiPpi | Self::UpiVoucher => {
                "ALL".to_string()
            }
            Self::UpiAccount => "ACCOUNT".to_string(),
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub struct UpiCollectData {
    pub vpa_id: Option<Secret<String, UpiVpaMaskingStrategy>>,
    pub upi_source: Option<UpiSource>,
}

#[derive(Debug, Clone, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct UpiIntentData {
    pub upi_source: Option<UpiSource>,
    pub app_name: Option<String>,
}

#[derive(Debug, Clone, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct UpiQrData {
    pub upi_source: Option<UpiSource>,
}

#[derive(Debug, Clone, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub enum RealTimePaymentData {
    DuitNow {},
    Fps {},
    PromptPay {},
    VietQr {},
}

#[derive(Debug, Clone, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub struct CryptoData {
    pub pay_currency: Option<String>,
    pub network: Option<String>,
}

impl CryptoData {
    pub fn get_pay_currency(&self) -> Result<String, Error> {
        self.pay_currency
            .clone()
            .ok_or_else(missing_field_err("crypto_data.pay_currency"))
    }
}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BankTransferData {
    AchBankTransfer {},
    SepaBankTransfer {},
    BacsBankTransfer {},
    MultibancoBankTransfer {},
    PermataBankTransfer {},
    BcaBankTransfer {},
    BniVaBankTransfer {},
    BriVaBankTransfer {},
    CimbVaBankTransfer {},
    DanamonVaBankTransfer {},
    MandiriVaBankTransfer {},
    Pix {
        /// Unique key for pix transfer
        pix_key: Option<Secret<String>>,
        /// CPF is a Brazilian tax identification number
        cpf: Option<Secret<String>>,
        /// CNPJ is a Brazilian company tax identification number
        cnpj: Option<Secret<String>>,
        /// Source bank account UUID
        source_bank_account_id: Option<MaskedBankAccount>,
        /// Destination bank account UUID.
        destination_bank_account_id: Option<MaskedBankAccount>,
        /// Session expiry date for Pix QR code (max 5 days from now for Adyen)
        expiry_date: Option<time::PrimitiveDateTime>,
    },
    Pse {},
    LocalBankTransfer {
        bank_code: Option<String>,
    },
    InstantBankTransfer {},
    InstantBankTransferFinland {},
    InstantBankTransferPoland {},
    IndonesianBankTransfer {
        bank_name: Option<common_enums::BankNames>,
    },
}

#[derive(serde::Deserialize, serde::Serialize, Debug, Clone, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum BankDebitData {
    AchBankDebit {
        account_number: Secret<String>,
        routing_number: Secret<String>,
        card_holder_name: Option<Secret<String>>,
        bank_account_holder_name: Option<Secret<String>>,
        bank_name: Option<common_enums::BankNames>,
        bank_type: Option<common_enums::BankType>,
        bank_holder_type: Option<common_enums::BankHolderType>,
    },
    EftBankDebit {
        account_number: Secret<String>,
        branch_code: Option<Secret<String>>,
        bank_account_holder_name: Option<Secret<String>>,
        bank_name: Option<common_enums::BankNames>,
        bank_type: Option<common_enums::BankType>,
    },
    SepaBankDebit {
        iban: Secret<String>,
        bank_account_holder_name: Option<Secret<String>>,
    },
    SepaGuaranteedBankDebit {
        iban: Secret<String>,
        bank_account_holder_name: Option<Secret<String>>,
    },
    BecsBankDebit {
        account_number: Secret<String>,
        bsb_number: Secret<String>,
        bank_account_holder_name: Option<Secret<String>>,
    },
    BacsBankDebit {
        account_number: Secret<String>,
        sort_code: Secret<String>,
        bank_account_holder_name: Option<Secret<String>>,
    },
}

#[derive(Debug, Clone, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub enum BankRedirectData {
    BancontactCard {
        card_number: Option<cards::CardNumber>,
        card_exp_month: Option<Secret<String>>,
        card_exp_year: Option<Secret<String>>,
        card_holder_name: Option<Secret<String>>,
    },
    BancontactIntent {},
    BancontactQr {},
    Bizum {},
    Blik {
        /// One-time payment code (sensitive)
        blik_code: Option<Secret<String>>,
    },
    Eps {
        bank_name: Option<common_enums::BankNames>,
        country: Option<CountryAlpha2>,
    },
    Giropay {
        bank_account_bic: Option<Secret<String>>,
        bank_account_iban: Option<Secret<String>>,
        country: Option<CountryAlpha2>,
    },
    Ideal {
        bank_name: Option<common_enums::BankNames>,
    },
    Interac {
        country: Option<CountryAlpha2>,
        email: Option<Email>,
    },
    OnlineBankingCzechRepublic {
        issuer: common_enums::BankNames,
    },
    OnlineBankingFinland {
        email: Option<Email>,
    },
    OnlineBankingPoland {
        issuer: common_enums::BankNames,
    },
    OnlineBankingSlovakia {
        issuer: common_enums::BankNames,
    },
    OpenBankingUk {
        issuer: Option<common_enums::BankNames>,
        country: Option<CountryAlpha2>,
    },
    Przelewy24 {
        bank_name: Option<common_enums::BankNames>,
    },
    Sofort {
        country: Option<CountryAlpha2>,
        preferred_language: Option<String>,
    },
    Trustly {
        country: Option<CountryAlpha2>,
        account_holder_name: Option<Secret<String>>,
        bank_name: Option<common_enums::BankNames>,
        additional_details: Option<Secret<serde_json::Value>>,
        bank_last_digits: Option<Secret<String>>,
        connector_instrument_id: Option<Secret<String>>,
    },
    OnlineBankingFpx {
        issuer: common_enums::BankNames,
    },
    OnlineBankingThailand {
        issuer: common_enums::BankNames,
    },
    LocalBankRedirect {},
    Eft {
        provider: String,
    },
    OpenBanking {
        bank_name: Option<common_enums::BankNames>,
        account_number: Option<Secret<String>>,
        sort_code: Option<Secret<String>>,
        iban: Option<Secret<String>>,
        account_holder_name: Option<Secret<String>>,
        additional_details: Option<Secret<serde_json::Value>>,
    },
    Netbanking {
        issuer: common_enums::BankNames,
    },
}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize)]
pub enum PayLaterData {
    KlarnaRedirect {},
    KlarnaSdk { token: Secret<String> },
    AffirmRedirect {},
    AfterpayClearpayRedirect {},
    PayBrightRedirect {},
    WalleyRedirect {},
    AlmaRedirect {},
    TamaraRedirect {},
    AtomeRedirect {},
}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize)]
pub enum WalletData {
    AliPayQr(Box<AliPayQr>),
    AliPayRedirect(AliPayRedirection),
    AliPayHkRedirect(AliPayHkRedirection),
    AliPayHkQr(Box<AliPayHkQr>),
    BluecodeRedirect {},
    AmazonPayRedirect(Box<AmazonPayRedirectData>),
    MomoRedirect(MomoRedirection),
    KakaoPayRedirect(KakaoPayRedirection),
    GoPayRedirect(GoPayRedirection),
    GcashRedirect(GcashRedirection),
    ApplePay(Box<ApplePayWalletData>),
    ApplePayRedirect(Box<ApplePayRedirectData>),
    ApplePayThirdPartySdk(Box<ApplePayThirdPartySdkData>),
    DanaRedirect {},
    LinePayRedirect {},
    GrabpayRedirect {},
    GooglePay(Box<GooglePayWalletData>),
    GooglePayRedirect(Box<GooglePayRedirectData>),
    GooglePayThirdPartySdk(Box<GooglePayThirdPartySdkData>),
    MbWayRedirect(Box<MbWayRedirection>),
    MobilePayRedirect(Box<MobilePayRedirection>),
    PaypalRedirect(PaypalRedirection),
    PaypalSdk(PayPalWalletData),
    Paze(Box<PazeWalletData>),
    SamsungPay(Box<SamsungPayWalletData>),
    TwintRedirect {},
    VippsRedirect {},
    TouchNGoRedirect(Box<TouchNGoRedirection>),
    WeChatPayRedirect(Box<WeChatPayRedirection>),
    WeChatPayQr(Box<WeChatPayQr>),
    CashappQr(Box<CashappQr>),
    SwishQr(SwishQrData),
    Mifinity(MifinityData),
    RevolutPay(RevolutPayData),
    MbWay(MbWayData),
    Satispay(SatispayData),
    SatispayIntent(SatispayIntentData),
    SatispayQr(SatispayQrData),
    Wero(WeroData),
    LazyPayRedirect(LazyPayRedirection),
    PhonePeRedirect(PhonePeRedirection),
    BillDeskRedirect(BillDeskRedirection),
    CashfreeRedirect(CashfreeRedirection),
    PayURedirect(PayURedirection),
    EaseBuzzRedirect(EaseBuzzRedirection),
    PaymayaRedirect(PaymayaRedirection),
    PayhereRedirect {},
    BoostRedirect {},
    AliPayPlusRedirect {},
    /// Qwikcilver / Pine Labs stored-value wallet — caller supplies the wallet number directly.
    QwikcilverWalletDirect(Box<QwikcilverWalletDirectData>),
    /// Skrill redirect wallet — consumer email is sourced from billing details.
    Skrill(SkrillData),
    /// Neteller redirect wallet — consumer email is sourced from billing details.
    Neteller(NetellerData),
    /// PayPay redirect wallet — Japanese QR/redirect wallet.
    PaypayRedirect(PaypayData),
    /// Naver Pay redirect wallet — Korean wallet.
    NaverpayRedirect(NaverpayData),
    /// TrueMoney Wallet redirect wallet — Thai wallet.
    TruemoneyWalletRedirect(TruemoneyWalletData),
    /// Rabbit LINE Pay redirect wallet — Thai wallet.
    RabbitLinePayRedirect(RabbitLinePayData),
    /// TrueMoney Wallet merchant-displayed QR wallet — Thai wallet.
    TruemoneyWalletQr(TruemoneyWalletQrData),
    /// Rabbit LINE Pay merchant-displayed QR wallet — Thai wallet.
    RabbitLinePayQr(RabbitLinePayQrData),
}

impl WalletData {
    /// Reports authentication evidence present in supported decrypted wallet payloads.
    /// Connectors decide whether that evidence permits skipping additional authentication.
    pub fn is_authenticated(&self) -> bool {
        match self {
            Self::GooglePay(data) => {
                matches!(&data.tokenization_data, GpayTokenizationData::Decrypted(token) if token.cryptogram.as_ref().is_some_and(|value| !value.peek().is_empty()))
                    && data
                        .info
                        .assurance_details
                        .as_ref()
                        .is_some_and(|details| details.card_holder_authenticated)
            }
            Self::ApplePay(data) => {
                matches!(&data.payment_data, ApplePayPaymentData::Decrypted(token) if !token.payment_data.online_payment_cryptogram.peek().is_empty())
            }
            _ => false,
        }
    }

    pub fn get_wallet_token(&self) -> Result<Secret<String>, Error> {
        match self {
            Self::GooglePay(data) => Ok(data.get_googlepay_encrypted_payment_data()?),
            Self::ApplePay(data) => Ok(data.get_applepay_decoded_payment_data()?),
            Self::PaypalSdk(data) => Ok(data.token.clone()),
            _ => Err(IntegrationError::InvalidWallet {
                context: Default::default(),
            }
            .into()),
        }
    }
    pub fn get_wallet_token_as_json<T>(&self, wallet_name: String) -> Result<T, Error>
    where
        T: DeserializeOwned,
    {
        serde_json::from_str::<T>(self.get_wallet_token()?.peek()).change_context(
            IntegrationError::InvalidWalletToken {
                wallet_name,
                context: Default::default(),
            },
        )
    }

    pub fn get_encoded_wallet_token(&self) -> Result<String, Error> {
        match self {
            Self::GooglePay(_) => {
                let json_token: serde_json::Value =
                    self.get_wallet_token_as_json("Google Pay".to_owned())?;
                let token_as_vec = serde_json::to_vec(&json_token).change_context(
                    IntegrationError::InvalidWalletToken {
                        wallet_name: "Google Pay".to_string(),
                        context: Default::default(),
                    },
                )?;
                let encoded_token = base64::engine::general_purpose::STANDARD.encode(token_as_vec);
                Ok(encoded_token)
            }
            _ => Err(IntegrationError::NotImplemented(
                "SELECTED PAYMENT METHOD".to_owned(),
                Default::default(),
            )
            .into()),
        }
    }
}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct SkrillData {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct NetellerData {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct PaypayData {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct NaverpayData {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct TruemoneyWalletData {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct RabbitLinePayData {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct TruemoneyWalletQrData {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct RabbitLinePayQrData {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct RevolutPayData {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct MbWayData {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct SatispayData {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct SatispayIntentData {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct SatispayQrData {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct WeroData {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct LazyPayRedirection {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct PhonePeRedirection {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct BillDeskRedirection {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct CashfreeRedirection {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct PayURedirection {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct EaseBuzzRedirection {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct PaymayaRedirection {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct MifinityData {
    #[schema(value_type = Date)]
    pub date_of_birth: Secret<Date>,
    pub language_preference: Option<String>,
}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct SwishQrData {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct CashappQr {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct WeChatPayQr {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct WeChatPayRedirection {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct TouchNGoRedirection {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub struct SamsungPayWalletCredentials {
    pub method: Option<String>,
    pub recurring_payment: Option<bool>,
    pub card_brand: SamsungPayCardBrand,
    pub dpan_last_four_digits: Option<String>,
    #[serde(rename = "card_last4digits")]
    pub card_last_four_digits: String,
    #[serde(rename = "3_d_s")]
    pub token_data: SamsungPayTokenData,
}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub struct SamsungPayTokenData {
    #[serde(rename = "type")]
    pub three_ds_type: Option<String>,
    pub version: String,
    pub data: Secret<String>,
}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub struct SamsungPayWalletData {
    pub payment_credential: SamsungPayWalletCredentials,
}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[serde(untagged)]
pub enum PazeWalletData {
    CompleteResponse(Secret<String>),
    Decrypted(Box<PazeDecryptedData>),
}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct PayPalWalletData {
    /// PayPal SDK token generated for the wallet
    pub token: Secret<String>,
}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct PaypalRedirection {
    /// paypal's email address
    #[schema(max_length = 255, value_type = Option<String>, example = "johntest@test.com")]
    pub email: Option<Email>,
}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct GooglePayThirdPartySdkData {
    pub token: Option<Secret<String>>,
}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub struct GooglePayWalletData {
    /// The type of payment method
    #[serde(rename = "type")]
    pub pm_type: String,
    /// User-facing message to describe the payment method that funds this transaction.
    pub description: String,
    /// The information of the payment method
    pub info: GooglePayPaymentMethodInfo,
    /// The tokenization data of Google pay
    pub tokenization_data: GpayTokenizationData,
}

impl GooglePayWalletData {
    fn get_googlepay_encrypted_payment_data(&self) -> Result<Secret<String>, Error> {
        let encrypted_data = self
            .tokenization_data
            .get_encrypted_google_pay_payment_data_mandatory()
            .change_context(IntegrationError::InvalidWalletToken {
                wallet_name: "Google Pay".to_string(),
                context: Default::default(),
            })?;

        Ok(Secret::new(encrypted_data.token.clone()))
    }

    pub fn validate_decrypted_card_exp_month(
        value: Option<Secret<String>>,
    ) -> Result<Secret<String>, error_stack::Report<IntegrationError>> {
        value.ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "card_exp_month",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Google Pay tokenization data card exp month is required".to_owned()
                    ),
                    ..Default::default()
                },
            })
        })
    }

    pub fn validate_decrypted_card_exp_year(
        value: Option<Secret<String>>,
    ) -> Result<Secret<String>, error_stack::Report<IntegrationError>> {
        value.ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "card_exp_year",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Google Pay tokenization data card exp year is required".to_owned()
                    ),
                    ..Default::default()
                },
            })
        })
    }

    pub fn validate_decrypted_primary_account_number(
        value: Option<cards::CardNumber>,
    ) -> Result<cards::CardNumber, error_stack::Report<IntegrationError>> {
        value.ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "primary_account_number",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Google Pay tokenization data card number is required".to_owned()
                    ),
                    ..Default::default()
                },
            })
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[serde(untagged)]
/// This enum is used to represent the Gpay payment data, which can either be encrypted or decrypted.
pub enum GpayTokenizationData {
    /// This variant contains the decrypted Gpay payment data as a structured object.
    Decrypted(GooglePayDecryptedData),
    /// This variant contains the encrypted Gpay payment data as a string.
    Encrypted(GpayEncryptedTokenizationData),
}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
/// This struct represents the encrypted Gpay payment data
pub struct GpayEncryptedTokenizationData {
    /// The type of the token
    #[serde(rename = "type")]
    pub token_type: String,
    /// Token generated for the wallet
    pub token: String,
}

#[derive(Debug, Clone, Eq, PartialEq, serde::Deserialize, serde::Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GooglePayDecryptedData {
    pub card_exp_month: Secret<String>,
    pub card_exp_year: Secret<String>,
    pub application_primary_account_number: cards::CardNumber,
    pub cryptogram: Option<Secret<String>>,
    pub eci_indicator: Option<String>,
}

impl GooglePayDecryptedData {
    pub fn get_four_digit_expiry_year(
        &self,
    ) -> error_stack::Result<Secret<String>, ValidationError> {
        let year = expand_expiry_year_to_four_digits(&self.card_exp_year);
        let year_len = year.peek().len();

        if year_len != 4 {
            return Err(ValidationError::InvalidValue {
                message: format!(
                    "Invalid expiry year length: {}. Must be 2 or 4 digits",
                    year_len
                ),
            }
            .into());
        }
        Ok(year)
    }

    pub fn get_two_digit_expiry_year(
        &self,
    ) -> error_stack::Result<Secret<String>, ValidationError> {
        let binding = self.card_exp_year.clone();
        let year = binding.peek();
        Ok(Secret::new(
            year.get(year.len() - 2..)
                .ok_or(ValidationError::InvalidValue {
                    message: "Invalid two-digit year".to_string(),
                })?
                .to_string(),
        ))
    }

    pub fn get_expiry_date_as_mmyy(&self) -> error_stack::Result<Secret<String>, ValidationError> {
        let year = self.get_two_digit_expiry_year()?.expose();
        let month = self.get_expiry_month()?.clone().expose();
        Ok(Secret::new(format!("{month}{year}")))
    }

    pub fn get_expiry_date_as_yyyymm(
        &self,
        delimiter: &str,
    ) -> error_stack::Result<Secret<String>, ValidationError> {
        let year = self.get_four_digit_expiry_year()?.expose();
        let month = self.get_expiry_month()?.clone().expose();
        Ok(Secret::new(format!("{year}{delimiter}{month}")))
    }

    pub fn get_expiry_month(&self) -> error_stack::Result<Secret<String>, ValidationError> {
        let month_str = self.card_exp_month.peek();
        let month = month_str
            .parse::<u8>()
            .map_err(|_| ValidationError::InvalidValue {
                message: format!("Failed to parse expiry month: {month_str}"),
            })?;

        if !(1..=12).contains(&month) {
            return Err(ValidationError::InvalidValue {
                message: format!("Invalid expiry month: {month}. Must be between 1 and 12"),
            }
            .into());
        }

        Ok(self.card_exp_month.clone())
    }
}

impl GpayTokenizationData {
    /// Get the encrypted Google Pay payment data, returning an error if it does not exist
    pub fn get_encrypted_google_pay_payment_data_mandatory(
        &self,
    ) -> error_stack::Result<&GpayEncryptedTokenizationData, ValidationError> {
        match self {
            Self::Encrypted(encrypted_data) => Ok(encrypted_data),
            Self::Decrypted(_) => Err(ValidationError::InvalidValue {
                message: "Encrypted Google Pay payment data is mandatory".to_string(),
            }
            .into()),
        }
    }
    /// Get the token from Google Pay tokenization data
    /// Returns the token string if encrypted data exists, otherwise returns an error
    pub fn get_encrypted_google_pay_token(&self) -> error_stack::Result<String, ValidationError> {
        Ok(self
            .get_encrypted_google_pay_payment_data_mandatory()?
            .token
            .clone())
    }

    /// Get the token type from Google Pay tokenization data
    /// Returns the token_type string if encrypted data exists, otherwise returns an error
    pub fn get_encrypted_token_type(&self) -> error_stack::Result<String, ValidationError> {
        Ok(self
            .get_encrypted_google_pay_payment_data_mandatory()?
            .token_type
            .clone())
    }
}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct GooglePayPaymentMethodInfo {
    /// The name of the card network
    pub card_network: String,
    /// The details of the card
    pub card_details: String,
    //assurance_details of the card
    pub assurance_details: Option<GooglePayAssuranceDetails>,
}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub struct GooglePayAssuranceDetails {
    ///indicates that Cardholder possession validation has been performed
    pub card_holder_authenticated: bool,
    /// indicates that identification and verifications (ID&V) was performed
    pub account_verified: bool,
}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct GooglePayRedirectData {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct ApplePayThirdPartySdkData {
    pub token: Option<Secret<String>>,
}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct ApplePayRedirectData {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct ApplepayPaymentMethod {
    /// The name to be displayed on Apple Pay button
    pub display_name: String,
    /// The network of the Apple pay payment method
    pub network: String,
    /// The type of the payment method
    #[serde(rename = "type")]
    pub pm_type: String,
}

/// Charge-result data returned by the connector after an Apple Pay payment.
/// Carried in [`WalletAdditionalData::ApplePay`] for subsequent MIT charges.
#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct ApplePayAdditionalData {
    /// The name to be displayed on Apple Pay button (from PKPaymentMethod.displayName)
    pub display_name: String,
    /// Common card metadata (expiry, BIN, type, issuer, network, auth_code, etc.)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_info: Option<AdditionalCardInfo>,
    /// Bin of the DPAN (device PAN) from Apple Pay wallet payment data.
    /// Distinct from card_bin in card_info, which is the underlying physical card BIN.
    pub device_pan_bin: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
/// This struct represents the decrypted Apple Pay payment data
pub struct ApplePayDecryptedData {
    /// The primary account number
    pub application_primary_account_number: cards::CardNumber,
    /// The application expiration date (PAN expiry month)
    pub application_expiration_month: Secret<String>,
    /// The application expiration date (PAN expiry year)
    pub application_expiration_year: Secret<String>,
    /// The payment data, which contains the cryptogram and ECI indicator
    pub payment_data: ApplePayCryptogramData,
    /// Identifier of the device that generated the token.
    pub device_manufacturer_identifier: Option<Secret<String>>,
    /// Apple Pay merchant token identifier — present for merchant-provisioned
    /// tokens (MPAN) only; stable per card x device x merchant
    pub merchant_token_identifier: Option<Secret<String>>,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
/// This struct represents the cryptogram data for Apple Pay transactions
pub struct ApplePayCryptogramData {
    /// The online payment cryptogram
    pub online_payment_cryptogram: Secret<String>,
    /// The ECI (Electronic Commerce Indicator) value
    pub eci_indicator: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[serde(untagged)]
/// This enum is used to represent the Apple Pay payment data, which can either be encrypted or decrypted.
pub enum ApplePayPaymentData {
    /// This variant contains the decrypted Apple Pay payment data as a structured object.
    Decrypted(ApplePayDecryptedData),
    /// This variant contains the encrypted Apple Pay payment data as a string.
    Encrypted(String),
}

impl ApplePayPaymentData {
    /// Get the encrypted Apple Pay payment data if it exists
    pub fn get_encrypted_apple_pay_payment_data_optional(&self) -> Option<&String> {
        match self {
            Self::Encrypted(encrypted_data) => Some(encrypted_data),
            Self::Decrypted(_) => None,
        }
    }

    /// Get the decrypted Apple Pay payment data if it exists
    pub fn get_decrypted_apple_pay_payment_data_optional(&self) -> Option<&ApplePayDecryptedData> {
        match self {
            Self::Encrypted(_) => None,
            Self::Decrypted(decrypted_data) => Some(decrypted_data),
        }
    }

    /// Get the encrypted Apple Pay payment data, returning an error if it does not exist
    pub fn get_encrypted_apple_pay_payment_data_mandatory(
        &self,
    ) -> error_stack::Result<&String, ValidationError> {
        self.get_encrypted_apple_pay_payment_data_optional()
            .get_required_value("Encrypted Apple Pay payment data")
            .attach_printable("Encrypted Apple Pay payment data is mandatory")
    }

    /// Get the decrypted Apple Pay payment data, returning an error if it does not exist
    pub fn get_decrypted_apple_pay_payment_data_mandatory(
        &self,
    ) -> error_stack::Result<&ApplePayDecryptedData, ValidationError> {
        self.get_decrypted_apple_pay_payment_data_optional()
            .get_required_value("Decrypted Apple Pay payment data")
            .attach_printable("Decrypted Apple Pay payment data is mandatory")
    }
}

impl ApplePayDecryptedData {
    /// Get the four-digit expiration year from the Apple Pay pre-decrypt data
    pub fn get_two_digit_expiry_year(
        &self,
    ) -> error_stack::Result<Secret<String>, ValidationError> {
        let binding = self.application_expiration_year.clone();
        let year = binding.peek();
        Ok(Secret::new(
            year.get(year.len() - 2..)
                .ok_or(ValidationError::InvalidValue {
                    message: "Invalid two-digit year".to_string(),
                })?
                .to_string(),
        ))
    }

    /// Get the four-digit expiration year from the Apple Pay pre-decrypt data
    pub fn get_four_digit_expiry_year(&self) -> Secret<String> {
        expand_expiry_year_to_four_digits(&self.application_expiration_year)
    }

    /// Get the expiration month from the Apple Pay pre-decrypt data
    pub fn get_expiry_month(&self) -> Secret<String> {
        self.application_expiration_month.clone()
    }

    /// Get the expiry date in MMYY format from the Apple Pay pre-decrypt data
    pub fn get_expiry_date_as_mmyy(&self) -> error_stack::Result<Secret<String>, ValidationError> {
        let year = self.get_two_digit_expiry_year()?.expose();
        let month = self.application_expiration_month.clone().expose();
        Ok(Secret::new(format!("{month}{year}")))
    }

    /// Get the expiry date in YYYY{separator}MM format from the Apple Pay pre-decrypt data
    pub fn get_expiry_date_as_yyyymm(&self, separator: &str) -> Secret<String> {
        let year = self.get_four_digit_expiry_year();
        let month = self.application_expiration_month.clone().expose();
        Secret::new(format!("{}{}{:0>2}", year.peek(), separator, month))
    }

    /// Get the expiry date in MM{separator}YYYY format from the Apple Pay pre-decrypt data
    pub fn get_expiry_date_as_mmyyyy(&self, separator: &str) -> Secret<String> {
        let year = self.get_four_digit_expiry_year();
        let month = self.application_expiration_month.clone().expose();
        Secret::new(format!("{month}{separator}{}", year.peek()))
    }

    /// Get the device manufacturer identifier, erroring out when it is absent.
    pub fn get_device_manufacturer_identifier(
        &self,
    ) -> error_stack::Result<Secret<String>, ValidationError> {
        self.device_manufacturer_identifier.clone().ok_or_else(|| {
            error_stack::report!(ValidationError::MissingRequiredField {
                field_name: "device_manufacturer_identifier".to_string(),
            })
        })
    }
}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct ApplePayWalletData {
    /// The payment data of Apple pay
    pub payment_data: ApplePayPaymentData,
    /// The payment method of Apple pay
    pub payment_method: ApplepayPaymentMethod,
    /// The unique identifier for the transaction
    pub transaction_identifier: String,
}

impl ApplePayWalletData {
    pub fn validate_decrypted_primary_account_number(
        value: Option<cards::CardNumber>,
    ) -> Result<cards::CardNumber, error_stack::Report<IntegrationError>> {
        value.ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "application_primary_account_number",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Apple Pay payment data application primary account number is required"
                            .to_owned()
                    ),
                    ..Default::default()
                },
            })
        })
    }

    pub fn validate_decrypted_expiration_month(
        value: Option<Secret<String>>,
    ) -> Result<Secret<String>, error_stack::Report<IntegrationError>> {
        value.ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "application_expiration_month",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Apple Pay payment data application expiration month is required"
                            .to_owned()
                    ),
                    ..Default::default()
                },
            })
        })
    }

    pub fn validate_decrypted_expiration_year(
        value: Option<Secret<String>>,
    ) -> Result<Secret<String>, error_stack::Report<IntegrationError>> {
        value.ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "application_expiration_year",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Apple Pay payment data application expiration year is required".to_owned()
                    ),
                    ..Default::default()
                },
            })
        })
    }

    pub fn validate_decrypted_payment_data(
        value: Option<grpc_api_types::payments::ApplePayCryptogramData>,
    ) -> Result<ApplePayCryptogramData, error_stack::Report<IntegrationError>> {
        let decrypted_payment_data = value.ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "decrypted_payment_data",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Apple Pay decrypted payment data is required".to_owned()
                    ),
                    ..Default::default()
                },
            })
        })?;

        Ok(ApplePayCryptogramData {
            online_payment_cryptogram: decrypted_payment_data
                .online_payment_cryptogram
                .ok_or_else(|| {
                    error_stack::report!(IntegrationError::MissingRequiredField {
                        field_name: "online_payment_cryptogram",
                        context: IntegrationErrorContext {
                            additional_context: Some(
                                "Apple Pay payment data online payment cryptogram is required"
                                    .to_owned()
                            ),
                            ..Default::default()
                        },
                    })
                })?,
            eci_indicator: decrypted_payment_data.eci_indicator,
        })
    }

    pub fn get_applepay_decoded_payment_data(&self) -> Result<Secret<String>, Error> {
        let apple_pay_encrypted_data = self
            .payment_data
            .get_encrypted_apple_pay_payment_data_mandatory()
            .change_context(IntegrationError::MissingRequiredField {
                field_name: "Apple pay encrypted data",
                context: Default::default(),
            })?;
        let token = Secret::new(
            String::from_utf8(
                base64::engine::general_purpose::STANDARD
                    .decode(apple_pay_encrypted_data)
                    .change_context(IntegrationError::InvalidWalletToken {
                        wallet_name: "Apple Pay".to_string(),
                        context: Default::default(),
                    })?,
            )
            .change_context(IntegrationError::InvalidWalletToken {
                wallet_name: "Apple Pay".to_string(),
                context: Default::default(),
            })?,
        );
        Ok(token)
    }
}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct GoPayRedirection {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct GcashRedirection {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct MobilePayRedirection {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct MbWayRedirection {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct KakaoPayRedirection {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct MomoRedirection {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct AliPayHkRedirection {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct AliPayHkQr {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct AliPayRedirection {}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct AliPayQr {}

#[derive(Eq, PartialEq, Clone, Debug, Serialize, Deserialize)]
pub enum CardRedirectData {
    Knet {},
    Benefit {},
    MomoAtm {},
    CardRedirect {},
    Webpay {},
}

#[derive(Eq, PartialEq, Clone, Debug, Serialize, Deserialize, Default)]
pub struct DecryptedWalletTokenDetailsForNetworkTransactionId {
    pub decrypted_token: cards::NetworkToken,
    pub token_exp_month: Secret<String>,
    pub token_exp_year: Secret<String>,
    pub card_holder_name: Option<Secret<String>>,
    pub eci: Option<String>,
    pub token_source: Option<TokenSource>,
    pub card_network: Option<CardNetwork>,
    pub device_manufacturer_identifier: Option<Secret<String>>,
}

#[derive(Eq, PartialEq, Clone, Debug, Serialize, Deserialize)]
pub enum TokenSource {
    GooglePay,
    ApplePay,
}

/// Apple Pay / Google Pay held in an external vault. The token fields are vault placeholders (the
/// field names `/v2/proxy` fills; a proxy vault swaps them for its aliases). The Hyperswitch vault
/// holds the expiry as MM and YYYY.
#[derive(Eq, PartialEq, Clone, Debug, Serialize, Deserialize)]
pub enum WalletProxyData {
    ApplePay(WalletProxyApplePay),
    GooglePay(WalletProxyGooglePay),
}

impl WalletProxyData {
    pub const DPAN_PLACEHOLDER: &'static str = "{{$application_primary_account_number}}";
    pub const EXPIRY_MONTH_PLACEHOLDER: &'static str = "{{$expiry_month}}";
    pub const EXPIRY_YEAR_PLACEHOLDER: &'static str = "{{$expiry_year}}";
    pub const CRYPTOGRAM_PLACEHOLDER: &'static str = "{{$cryptogram}}";
    pub const ECI_PLACEHOLDER: &'static str = "{{$eci}}";
    pub const DEVICE_MANUFACTURER_IDENTIFIER_PLACEHOLDER: &'static str =
        "{{$device_manufacturer_identifier}}";
    /// Filled as Google Pay's value, `PAN_ONLY` or `CRYPTOGRAM_3DS`.
    pub const AUTH_METHOD_PLACEHOLDER: &'static str = "{{$auth_method}}";

    fn placeholder(placeholder: &str) -> Secret<String> {
        Secret::new(placeholder.to_string())
    }

    pub fn get_application_primary_account_number(&self) -> &Secret<String> {
        match self {
            Self::ApplePay(apple_pay) => &apple_pay.application_primary_account_number,
            Self::GooglePay(google_pay) => &google_pay.application_primary_account_number,
        }
    }

    pub fn get_expiry_month(&self) -> &Secret<String> {
        match self {
            Self::ApplePay(apple_pay) => &apple_pay.application_expiration_month,
            Self::GooglePay(google_pay) => &google_pay.card_exp_month,
        }
    }

    pub fn get_expiry_year(&self) -> &Secret<String> {
        match self {
            Self::ApplePay(apple_pay) => &apple_pay.application_expiration_year,
            Self::GooglePay(google_pay) => &google_pay.card_exp_year,
        }
    }

    pub fn get_cryptogram(&self) -> &Secret<String> {
        match self {
            Self::ApplePay(apple_pay) => &apple_pay.online_payment_cryptogram,
            Self::GooglePay(google_pay) => &google_pay.cryptogram,
        }
    }

    /// `None` when the wallet carries no ECI token; the request then carries no ECI.
    pub fn get_eci_indicator(&self) -> Option<&Secret<String>> {
        match self {
            Self::ApplePay(apple_pay) => apple_pay.eci_indicator.as_ref(),
            Self::GooglePay(google_pay) => google_pay.eci_indicator.as_ref(),
        }
    }

    /// The ECI placeholder with a vault proxy modifier, e.g. `{{$eci | map(05:SECURE_ECOM)}}`, for
    /// a connector that takes its own code for the ECI only the vault holds. `None` when the
    /// wallet carries no ECI token.
    pub fn get_eci_indicator_with_modifier(&self, modifier: &str) -> Option<Secret<String>> {
        self.get_eci_indicator().and_then(|eci| {
            eci.peek()
                .strip_suffix("}}")
                .map(|placeholder| Secret::new(format!("{placeholder} | {modifier}}}}}")))
        })
    }
}

/// Apple Pay held in an external vault; mirrors the decrypted Apple Pay payment data.
#[derive(Eq, PartialEq, Clone, Debug, Serialize, Deserialize)]
pub struct WalletProxyApplePay {
    pub application_primary_account_number: Secret<String>,
    pub application_expiration_month: Secret<String>,
    pub application_expiration_year: Secret<String>,
    pub online_payment_cryptogram: Secret<String>,
    /// `None` when the wallet carries no ECI token
    pub eci_indicator: Option<Secret<String>>,
    /// `None` when no device manufacturer identifier token was sent
    pub device_manufacturer_identifier: Option<Secret<String>>,
    /// A plain value, not a vault placeholder
    pub transaction_identifier: Option<String>,
    pub card_network: Option<CardNetwork>,
    pub last4: Option<String>,
}

impl WalletProxyApplePay {
    pub fn new(
        has_eci_indicator: bool,
        has_device_manufacturer_identifier: bool,
        transaction_identifier: Option<String>,
        card_network: Option<CardNetwork>,
        last4: Option<String>,
    ) -> Self {
        Self {
            application_primary_account_number: WalletProxyData::placeholder(
                WalletProxyData::DPAN_PLACEHOLDER,
            ),
            application_expiration_month: WalletProxyData::placeholder(
                WalletProxyData::EXPIRY_MONTH_PLACEHOLDER,
            ),
            application_expiration_year: WalletProxyData::placeholder(
                WalletProxyData::EXPIRY_YEAR_PLACEHOLDER,
            ),
            online_payment_cryptogram: WalletProxyData::placeholder(
                WalletProxyData::CRYPTOGRAM_PLACEHOLDER,
            ),
            eci_indicator: has_eci_indicator
                .then(|| WalletProxyData::placeholder(WalletProxyData::ECI_PLACEHOLDER)),
            device_manufacturer_identifier: has_device_manufacturer_identifier.then(|| {
                WalletProxyData::placeholder(
                    WalletProxyData::DEVICE_MANUFACTURER_IDENTIFIER_PLACEHOLDER,
                )
            }),
            transaction_identifier,
            card_network,
            last4,
        }
    }
}

/// Google Pay held in an external vault; mirrors the decrypted Google Pay payment data.
#[derive(Eq, PartialEq, Clone, Debug, Serialize, Deserialize)]
pub struct WalletProxyGooglePay {
    pub application_primary_account_number: Secret<String>,
    pub card_exp_month: Secret<String>,
    pub card_exp_year: Secret<String>,
    pub cryptogram: Secret<String>,
    /// `None` when the wallet carries no ECI token
    pub eci_indicator: Option<Secret<String>>,
    /// `None` when no auth method token was sent
    pub auth_method: Option<Secret<String>>,
    pub card_network: Option<CardNetwork>,
    pub last4: Option<String>,
}

impl WalletProxyGooglePay {
    pub fn new(
        has_eci_indicator: bool,
        has_auth_method: bool,
        card_network: Option<CardNetwork>,
        last4: Option<String>,
    ) -> Self {
        Self {
            application_primary_account_number: WalletProxyData::placeholder(
                WalletProxyData::DPAN_PLACEHOLDER,
            ),
            card_exp_month: WalletProxyData::placeholder(WalletProxyData::EXPIRY_MONTH_PLACEHOLDER),
            card_exp_year: WalletProxyData::placeholder(WalletProxyData::EXPIRY_YEAR_PLACEHOLDER),
            cryptogram: WalletProxyData::placeholder(WalletProxyData::CRYPTOGRAM_PLACEHOLDER),
            eci_indicator: has_eci_indicator
                .then(|| WalletProxyData::placeholder(WalletProxyData::ECI_PLACEHOLDER)),
            auth_method: has_auth_method
                .then(|| WalletProxyData::placeholder(WalletProxyData::AUTH_METHOD_PLACEHOLDER)),
            card_network,
            last4,
        }
    }
}

impl DecryptedWalletTokenDetailsForNetworkTransactionId {
    pub fn get_card_expiry_year_2_digit(&self) -> Result<Secret<String>, IntegrationError> {
        let binding = self.token_exp_year.clone();
        let year = binding.peek();
        Ok(Secret::new(
            year.get(year.len() - 2..)
                .ok_or(IntegrationError::InvalidDataFormat {
                    field_name: "payment_method_data.decrypted_wallet_token.token_exp_year",
                    context: IntegrationErrorContext {
                        additional_context: Some("Expected format: YY or YYYY".to_owned()),
                        ..Default::default()
                    },
                })?
                .to_string(),
        ))
    }
    pub fn get_card_issuer(&self) -> Result<CardIssuer, Error> {
        get_card_issuer(self.decrypted_token.peek())
    }
    pub fn get_card_expiry_month_year_2_digit_with_delimiter(
        &self,
        delimiter: String,
    ) -> Result<Secret<String>, IntegrationError> {
        let year = self.get_card_expiry_year_2_digit()?;
        let month = self.token_exp_month.peek();
        let year_peek = year.peek();
        Ok(Secret::new(format!("{month}{delimiter}{year_peek}")))
    }
    pub fn get_expiry_date_as_yyyymm(&self, delimiter: &str) -> Secret<String> {
        let year = self.get_expiry_year_4_digit();
        let year_peek = year.peek();
        let month = self.token_exp_month.peek();
        Secret::new(format!("{year_peek}{delimiter}{month}"))
    }
    pub fn get_expiry_date_as_mmyyyy(&self, delimiter: &str) -> Secret<String> {
        let year = self.get_expiry_year_4_digit();
        let month = self.token_exp_month.peek();
        let year_peek = year.peek();
        Secret::new(format!("{month}{delimiter}{year_peek}"))
    }
    pub fn get_expiry_year_4_digit(&self) -> Secret<String> {
        expand_expiry_year_to_four_digits(&self.token_exp_year)
    }
    pub fn get_expiry_date_as_yymm(&self) -> Result<Secret<String>, IntegrationError> {
        let year = self.get_card_expiry_year_2_digit()?.expose();
        let month = self.token_exp_month.clone().expose();
        Ok(Secret::new(format!("{year}{month}")))
    }
    pub fn get_expiry_month_as_i8(&self) -> Result<Secret<i8>, Error> {
        self.token_exp_month
            .peek()
            .clone()
            .parse::<i8>()
            .change_context(IntegrationError::InvalidDataFormat {
                field_name: "payment_method_data.decrypted_wallet_token.token_exp_month",
                context: IntegrationErrorContext {
                    additional_context: Some("Expected format: MM".to_owned()),
                    ..Default::default()
                },
            })
            .map(Secret::new)
    }
    pub fn get_expiry_year_as_i32(&self) -> Result<Secret<i32>, Error> {
        self.token_exp_year
            .peek()
            .clone()
            .parse::<i32>()
            .change_context(IntegrationError::InvalidDataFormat {
                field_name: "payment_method_data.decrypted_wallet_token.token_exp_year",
                context: IntegrationErrorContext {
                    additional_context: Some("Expected format: YY or YYYY".to_owned()),
                    ..Default::default()
                },
            })
            .map(Secret::new)
    }
}

#[derive(Eq, PartialEq, Clone, Debug, Serialize, Deserialize, Default)]
pub struct CardDetailsForNetworkTransactionId<T: PaymentMethodDataTypes> {
    /// Either a PAN (`DefaultPCIHolder`) or an external vault's alias for the card
    /// (`VaultTokenHolder`); in the latter case this carries the injector's substitution
    /// placeholder and the real alias travels in the token data.
    pub card_number: RawCardNumber<T>,
    pub card_exp_month: Secret<String>,
    pub card_exp_year: Secret<String>,
    pub card_issuer: Option<String>,
    pub card_network: Option<CardNetwork>,
    pub card_type: Option<String>,
    pub card_issuing_country: Option<String>,
    pub bank_code: Option<String>,
    pub nick_name: Option<Secret<String>>,
    pub card_holder_name: Option<Secret<String>>,
}

impl<T: PaymentMethodDataTypes> CardDetailsForNetworkTransactionId<T> {
    pub fn get_card_expiry_year_2_digit(&self) -> Result<Secret<String>, IntegrationError> {
        let year = self.card_exp_year.peek();
        // If the value is a vault template token (e.g. {{$card_exp_year}}), pass it through as-is
        // so that the injector template substitution works correctly.
        match year {
            y if y.contains("{{") => Ok(Secret::new(y.to_string())),
            y => Ok(Secret::new(
                y.get(y.len() - 2..)
                    .ok_or(IntegrationError::InvalidDataFormat {
                        field_name: "payment_method_data.card.card_exp_year",
                        context: IntegrationErrorContext {
                            additional_context: Some("Expected format: YY or YYYY".to_owned()),
                            ..Default::default()
                        },
                    })?
                    .to_string(),
            )),
        }
    }
    pub fn get_card_issuer(&self) -> Result<CardIssuer, error_stack::Report<IntegrationError>> {
        get_card_issuer(self.card_number.peek())
    }
    pub fn get_card_expiry_month_year_2_digit_with_delimiter(
        &self,
        delimiter: String,
    ) -> Result<Secret<String>, IntegrationError> {
        let year = self.get_card_expiry_year_2_digit()?;
        Ok(Secret::new(format!(
            "{}{}{}",
            self.card_exp_month.peek(),
            delimiter,
            year.peek()
        )))
    }
    pub fn get_expiry_date_as_yyyymm(&self, delimiter: &str) -> Secret<String> {
        let year = self.get_expiry_year_4_digit();
        Secret::new(format!(
            "{}{}{}",
            year.peek(),
            delimiter,
            self.card_exp_month.peek()
        ))
    }
    pub fn get_expiry_date_as_mmyyyy(&self, delimiter: &str) -> Secret<String> {
        let year = self.get_expiry_year_4_digit();
        Secret::new(format!(
            "{}{}{}",
            self.card_exp_month.peek(),
            delimiter,
            year.peek()
        ))
    }
    pub fn get_expiry_year_4_digit(&self) -> Secret<String> {
        expand_expiry_year_to_four_digits(&self.card_exp_year)
    }
    pub fn get_expiry_date_as_yymm(&self) -> Result<Secret<String>, IntegrationError> {
        let year = self.get_card_expiry_year_2_digit()?.expose();
        let month = self.card_exp_month.clone().expose();
        Ok(Secret::new(format!("{year}{month}")))
    }
    pub fn get_expiry_date_as_mmyy(&self) -> Result<Secret<String>, IntegrationError> {
        let year = self.get_card_expiry_year_2_digit()?.expose();
        let month = self.card_exp_month.clone().expose();
        Ok(Secret::new(format!("{month}{year}")))
    }
    pub fn get_expiry_month_as_i8(&self) -> Result<Secret<i8>, Error> {
        self.card_exp_month
            .peek()
            .clone()
            .parse::<i8>()
            .change_context(IntegrationError::InvalidDataFormat {
                field_name: "payment_method_data.card.card_exp_month",
                context: IntegrationErrorContext {
                    additional_context: Some("Expected format: MM".to_owned()),
                    ..Default::default()
                },
            })
            .map(Secret::new)
    }
    pub fn get_expiry_year_as_i32(&self) -> Result<Secret<i32>, Error> {
        self.card_exp_year
            .peek()
            .clone()
            .parse::<i32>()
            .change_context(IntegrationError::InvalidDataFormat {
                field_name: "payment_method_data.card.card_exp_year",
                context: IntegrationErrorContext {
                    additional_context: Some("Expected format: YY or YYYY".to_owned()),
                    ..Default::default()
                },
            })
            .map(Secret::new)
    }
}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub struct SamsungPayWebWalletData {
    /// Specifies authentication method used
    pub method: Option<String>,
    /// Value if credential is enabled for recurring payment
    pub recurring_payment: Option<bool>,
    /// Brand of the payment card
    pub card_brand: SamsungPayCardBrand,
    /// Last 4 digits of the card number
    #[serde(rename = "card_last4digits")]
    pub card_last_four_digits: String,
    /// Samsung Pay token data
    #[serde(rename = "3_d_s")]
    pub token_data: SamsungPayTokenData,
}

#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct AmazonPayRedirectData {}

/// Qwikcilver / Pine Labs stored-value wallet payload.
#[derive(Eq, PartialEq, Clone, Debug, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct QwikcilverWalletDirectData {
    pub wallet_number: Secret<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct CoBadgedCardData {
    pub co_badged_card_networks: Vec<CardNetwork>,
    pub issuer_country_code: CountryAlpha2,
    pub is_regulated: bool,
    pub regulated_name: Option<RegulatedName>,
}

#[derive(
    Debug,
    serde::Deserialize,
    serde::Serialize,
    Clone,
    ToSchema,
    strum::EnumString,
    strum::Display,
    Eq,
    PartialEq,
)]
#[serde(rename_all = "snake_case")]
pub enum CardType {
    Credit,
    Debit,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BankTransferNextStepsData {
    /// The instructions for performing a bank transfer
    #[serde(flatten)]
    pub bank_transfer_instructions: BankTransferInstructions,
    /// The details received by the receiver
    pub receiver: Option<ReceiverDetails>,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BankTransferInstructions {
    /// The credit transfer for ACH transactions
    AchCreditTransfer(Box<AchTransfer>),
    /// The instructions for Multibanco bank transactions
    Multibanco(Box<MultibancoTransferInstructions>),
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AchTransfer {
    pub account_number: Secret<String>,
    pub bank_name: String,
    pub routing_number: Secret<String>,
    pub swift_code: Secret<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MultibancoTransferInstructions {
    pub reference: Secret<String>,
    pub entity: String,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ReceiverDetails {
    /// The amount received by receiver
    amount_received: i64,
    /// The amount charged by ACH
    amount_charged: Option<i64>,
    /// The amount remaining to be sent via ACH
    amount_remaining: Option<i64>,
}

/// Customer identification document type (mirrors hyperswitch common_types::customers::DocumentKind)
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DocumentKind {
    /// Cadastro de Pessoas Físicas - the Brazilian individual taxpayer identifier.
    #[serde(alias = "CPF", alias = "Cpf")]
    Cpf,
    /// Cadastro Nacional da Pessoa Jurídica - the Brazilian business identifier.
    #[serde(alias = "CNPJ", alias = "Cnpj")]
    Cnpj,
    /// Philippine PhilSys Number (PSN) — a 12-digit national ID required by dLocal for GCash.
    #[serde(alias = "PSN", alias = "Psn")]
    Psn,
    /// Generic / other non-Brazilian national document. Carried through as-is; the
    /// connector validates it per country. Kept last as the catch-all.
    #[serde(alias = "OTHER", alias = "Other")]
    Other,
}

impl DocumentKind {
    /// Validate a document number against its kind. CPF/CNPJ use the Brazilian
    /// checksum; PSN must be exactly 12 numeric digits; `Other` is passed through.
    pub fn validate(&self, doc_number: &str) -> error_stack::Result<(), ValidationError> {
        match self {
            Self::Cpf => self.validate_cpf(doc_number),
            Self::Cnpj => self.validate_cnpj(doc_number),
            Self::Psn => self.validate_psn(doc_number),
            // Other non-Brazilian documents are passed through; the connector validates
            // them per country.
            Self::Other => Ok(()),
        }
    }

    /// The Philippine PhilSys Number (PSN) is a randomly-generated 12-digit national ID
    /// with no checksum; validate that it is exactly 12 numeric digits.
    fn validate_psn(self, doc_number: &str) -> error_stack::Result<(), ValidationError> {
        if doc_number.len() == 12 && doc_number.bytes().all(|b| b.is_ascii_digit()) {
            Ok(())
        } else {
            Err(ValidationError::InvalidValue {
                message: "Invalid PSN: expected exactly 12 digits".to_string(),
            }
            .into())
        }
    }

    fn validate_cpf(self, doc_number: &str) -> error_stack::Result<(), ValidationError> {
        if cpf_cnpj::cpf::validate(doc_number) {
            Ok(())
        } else {
            Err(ValidationError::InvalidValue {
                message: "Invalid CPF".to_string(),
            }
            .into())
        }
    }

    fn validate_cnpj(self, doc_number: &str) -> error_stack::Result<(), ValidationError> {
        if cpf_cnpj::cnpj::validate(doc_number) {
            Ok(())
        } else {
            Err(ValidationError::InvalidValue {
                message: "Invalid CNPJ".to_string(),
            }
            .into())
        }
    }
}

/// Customer's country-specific identification document
/// (mirrors hyperswitch api_models::customers::CustomerDocumentDetails).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CustomerDocumentDetails {
    /// The customer's document type
    pub document_type: DocumentKind,
    /// The customer's document number
    pub document_number: Secret<String>,
}

/// Customer Information Details
#[derive(Debug, Clone, Eq, PartialEq, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct CustomerInfoDetails {
    /// Customer Name
    #[schema(value_type = Option<String>)]
    pub customer_name: Option<Secret<String>>,
    /// Customer Email
    #[schema(value_type = Option<String>)]
    pub customer_email: Option<Email>,
    /// Customer Phone Number
    #[schema(value_type = Option<String>)]
    pub customer_phone_number: Option<Secret<String>>,
    /// Customer Bank Id
    #[schema(value_type = Option<String>)]
    pub customer_bank_id: Option<Secret<String>>,
    /// Customer Bank Name
    #[schema(value_type = Option<String>)]
    pub customer_bank_name: Option<Secret<String>>,
}

/// Generic payment method details returned in responses (e.g., after recharge, query operations)
/// Supports multiple payment method types with their specific metadata
#[derive(Debug, Clone, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PaymentMethodDetails {
    /// Wallet-specific details (stored value, container, or hybrid wallets)
    Wallet(WalletDetails),
    /// Bank account details returned by authenticator connectors (e.g. Plaid /auth/get)
    BankAccount(BankAccountDetails),
}

/// ACH routing details (USA)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BankAccountAchDetails {
    pub account_number: Secret<String>,
    pub routing_number: Secret<String>,
}

/// BACS routing details (UK)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BankAccountBacsDetails {
    pub account_number: Secret<String>,
    pub sort_code: Secret<String>,
}

/// SEPA routing details (EU)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BankAccountSepaDetails {
    pub iban: Secret<String>,
    pub bic: Option<Secret<String>>,
}

/// Routing details for a bank account — mirrors proto `oneof account_details`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum BankAccountRoutingDetails {
    Ach(BankAccountAchDetails),
    Bacs(BankAccountBacsDetails),
    Sepa(BankAccountSepaDetails),
}

/// A single bank account with identity and routing details
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BankAccount {
    pub account_name: Secret<String>,
    pub account_id: Secret<String>,
    pub bank_type: Option<common_enums::BankType>,
    pub bank_holder_type: Option<common_enums::BankHolderType>,
    #[serde(rename = "balance")]
    pub balance_money: Option<common_utils::types::Money>,
    #[serde(rename = "available_balance")]
    pub available_balance_money: Option<common_utils::types::Money>,
    pub account_details: Option<BankAccountRoutingDetails>,
    pub bank_name: Option<String>,
    #[serde(default)]
    pub account_holder_names: Vec<Secret<String>>,
}

/// A collection of bank accounts returned by a bank-linking flow (matches proto `BankAccountDetails`)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BankAccountDetails {
    pub accounts: Vec<BankAccount>,
}

/// Represents an item (payment method) stored within a wallet (for container/hybrid wallets)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WalletItem {
    /// Unique identifier for this wallet item from the connector
    pub wallet_item_id: String,
    /// Product identifier under which this item exists
    pub product_id: String,
    /// Current status of this wallet item
    pub status: common_enums::WalletItemStatus,
    #[serde(rename = "available_balance")]
    /// Available balance for this item (if applicable)
    pub available_balance_money: Option<common_utils::types::Money>,
    /// Expiry date of this item (ISO 8601 format)
    pub expiry_date: Option<String>,
}

/// Represents wallet-specific details after a recharge or query operation
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WalletDetails {
    /// Unique wallet account identifier from connector (e.g., QwikWallet number)
    pub wallet_account_id: String,
    /// Wallet PIN for authentication (if applicable)
    pub wallet_pin: Option<Secret<String>>,
    /// Current operational status of the wallet
    pub wallet_status: Option<common_enums::WalletStatus>,
    /// Name registered on the wallet account
    pub wallet_holder_name: Option<String>,
    /// Current wallet balance in minor currency units (for stored value wallets)
    pub balance: Option<common_utils::types::MinorUnit>,
    /// Product or program identifier under which the wallet exists
    pub product_id: Option<String>,
    /// Payment method items stored in this wallet (for container/hybrid wallets)
    pub items: Vec<WalletItem>,
}

/// Google Pay additional data for recurring payments
#[derive(Debug, Clone, Eq, PartialEq, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct GooglePayAdditionalData {
    /// Payment method data type (PAN_ONLY or CRYPTOGRAM_3DS for Google Pay)
    pub payment_method_data_type: Option<String>,
    /// Email address associated with the wallet account (e.g. Google Pay account email)
    pub email: Option<Email>,
    /// Common card metadata (expiry, BIN, last4, type, network, issuer, auth_code, etc.)
    pub card_info: Option<AdditionalCardInfo>,
    /// Bin of the DPAN (device PAN) from Google Pay wallet payment data.
    /// Distinct from card_bin in card_info, which is the underlying physical card BIN.
    pub device_pan_bin: Option<String>,
}

/// Additional card information shared across card, Apple Pay, and Google Pay / Samsung Pay.
#[derive(Debug, Clone, Eq, PartialEq, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct AdditionalCardInfo {
    /// The name of issuer of the card
    pub card_issuer: Option<String>,
    /// Last 4 digits of the card number
    pub last4: Option<String>,
    /// The ISIN of the card
    pub card_isin: Option<String>,
    /// Extended bin of card, contains the first 8 digits of card number
    pub card_extended_bin: Option<String>,
    /// Card expiry month (sensitive)
    pub card_exp_month: Option<Secret<String>>,
    /// Card expiry year (sensitive)
    pub card_exp_year: Option<Secret<String>>,
    /// Card holder name (sensitive)
    pub card_holder_name: Option<Secret<String>>,
    /// Bin of the underlying card resolved by the connector from the DPAN
    pub card_bin: Option<String>,
    /// Card type (e.g. Credit, Debit)
    pub card_type: Option<CommonCardType>,
    /// Unique authorisation code generated for the payment
    pub auth_code: Option<String>,
    /// Card product or subtype
    pub card_subtype: Option<String>,
    /// Card segment (e.g. consumer, commercial)
    pub card_segment_type: Option<CardSegmentType>,
    /// Card funding source (e.g. credit, debit)
    pub funding_source: Option<FundingSource>,
    /// Card issuer country
    pub issuer_country: Option<CountryAlpha2>,
    /// Card network (e.g. Visa, Mastercard)
    pub card_network: Option<String>,
    /// AVS and CVV results the connector returned for the authorization
    pub payment_checks: Option<CardPaymentChecks>,
}

impl AdditionalCardInfo {
    /// Saved expiry as YYYYMM (month 1-12, year expanded to four digits); None when either is missing.
    pub fn get_expiry_date_as_yyyymm(&self) -> Result<Option<Secret<String>>, Error> {
        let invalid = |field_name: &'static str, rule: &str| {
            error_stack::report!(IntegrationError::InvalidDataFormat {
                field_name,
                context: IntegrationErrorContext {
                    additional_context: Some(rule.to_owned()),
                    ..Default::default()
                },
            })
        };
        let Some((month, year)) = self
            .card_exp_month
            .as_ref()
            .zip(self.card_exp_year.as_ref())
        else {
            return Ok(None);
        };
        let month = month
            .peek()
            .trim()
            .parse::<u8>()
            .ok()
            .filter(|month| (1..=12).contains(month))
            .ok_or_else(|| {
                invalid(
                    "additional_payment_data.card_exp_month",
                    "Expected an integer between 1 and 12",
                )
            })?;
        let year = expand_expiry_year_to_four_digits(year);
        let year = year
            .peek()
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|_| year.peek().trim().len() == 4)
            .ok_or_else(|| {
                invalid(
                    "additional_payment_data.card_exp_year",
                    "Expected a two- or four-digit year",
                )
            })?;
        Ok(Some(Secret::new(format!("{year}{month:02}"))))
    }
}

/// AVS and CVV results of a card authorization, as result codes.
#[derive(Debug, Clone, Eq, PartialEq, serde::Deserialize, serde::Serialize, ToSchema)]
pub struct CardPaymentChecks {
    /// Address verification (AVS) result code, as the connector returned it
    pub avs_result_code: Option<String>,
    /// Card verification (CVV/CVC) result code, as the connector returned it
    pub cvv_result_code: Option<String>,
}

/// Discriminated wallet variant carried by [`AdditionalPaymentData::Wallet`].
/// Exactly one wallet provider is present, matching the `oneof wallet_data` in the proto.
#[derive(Debug, Clone, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(tag = "type")]
pub enum WalletAdditionalData {
    ApplePay(Box<ApplePayAdditionalData>),
    GooglePay(Box<GooglePayAdditionalData>),
}

/// Additional payment data for recurring payments, carrying the original payment method details
#[derive(Debug, Clone, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(tag = "type")]
pub enum AdditionalPaymentData {
    /// Card-specific additional payment data
    Card(Box<AdditionalCardInfo>),
    /// Wallet-specific additional payment data (Apple Pay or Google Pay — exactly one)
    Wallet(WalletAdditionalData),
}
