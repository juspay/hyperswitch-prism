use cards::CardNumber;
use common_utils::Email;
use error_stack::Report;
use hyperswitch_masking::Secret;

use crate::errors::IntegrationError;
use crate::payment_method_data::{DefaultPCIHolder, PaymentMethodDataTypes};

/// The payout method information required for carrying out a payout
#[derive(Debug, Clone)]
pub enum PayoutMethodData<T: PaymentMethodDataTypes = DefaultPCIHolder> {
    Card(CardPayout<T>),
    Bank(Bank),
    Wallet(Wallet),
    BankRedirect(BankRedirect),
    Passthrough(Passthrough),
    GiftCard(GiftCardPayout),
}

impl<T: PaymentMethodDataTypes + Default> Default for PayoutMethodData<T> {
    fn default() -> Self {
        Self::Card(CardPayout::default())
    }
}

impl<T: PaymentMethodDataTypes> PayoutMethodData<T> {
    pub fn get_card(&self) -> Result<&CardPayout<T>, Report<IntegrationError>> {
        match self {
            Self::Card(card) => Ok(card),
            _ => Err(IntegrationError::MismatchedPaymentData {
                context: crate::errors::IntegrationErrorContext {
                    additional_context: Some(format!(
                        "Expected card payout method data, but received {}",
                        self.variant_name()
                    )),
                    suggested_action: Some(
                        "Provide card payout method data for this flow".to_string(),
                    ),
                    doc_url: None,
                },
            }
            .into()),
        }
    }

    /// Name of the active `PayoutMethodData` variant, used for error context.
    fn variant_name(&self) -> &'static str {
        match self {
            Self::Card(_) => "Card",
            Self::Bank(_) => "Bank",
            Self::Wallet(_) => "Wallet",
            Self::BankRedirect(_) => "BankRedirect",
            Self::Passthrough(_) => "Passthrough",
            Self::GiftCard(_) => "GiftCard",
        }
    }
}

/// The brand of gift card being paid out, mirroring the payment-side
/// `GiftCardData` enumeration so each issuer can carry its own payout fields.
#[derive(Eq, PartialEq, Clone, Debug)]
pub enum GiftCardPayout {
    PaySafeCard(PaysafeCardPayout),
}

#[derive(Default, Eq, PartialEq, Clone, Debug)]
pub struct PaysafeCardPayout {
    /// Paysafecard account ID, used to identify the consumer's account for payout.
    pub paysafecard_account_id: Option<Secret<String>>,
}

#[derive(Default, Eq, PartialEq, Clone, Debug)]
pub struct CardPayout<T: PaymentMethodDataTypes = DefaultPCIHolder> {
    /// The card number
    pub card_number: T::Inner,

    /// The card's expiry month
    pub expiry_month: Secret<String>,

    /// The card's expiry year
    pub expiry_year: Secret<String>,

    /// The card holder's name
    pub card_holder_name: Option<Secret<String>>,

    /// The card's network
    pub card_network: Option<common_enums::CardNetwork>,
}

#[derive(Eq, PartialEq, Clone, Debug)]
pub enum Bank {
    Ach(AchBankTransfer),
    Bacs(BacsBankTransfer),
    Sepa(SepaBankTransfer),
    Pix(PixBankTransfer),
    PixKey(PixKeyBankTransfer),
    PixEmv(PixEmvBankTransfer),
    Ted(TedBankTransfer),
    OpenBanking(OpenBanking),
    Trustly(TrustlyBankTransfer),
    Payshap(PayshapBankTransfer),
    PayshapProxy(PayshapProxyBankTransfer),
    LocalBankTransfer(LocalBankTransferPayout),
}

#[derive(Default, Eq, PartialEq, Clone, Debug)]
pub struct AchBankTransfer {
    /// Bank name
    pub bank_name: Option<common_enums::BankNames>,

    /// Bank country code
    pub bank_country_code: Option<common_enums::CountryAlpha2>,

    /// Bank city
    pub bank_city: Option<String>,

    /// Bank account number is an unique identifier assigned by a bank to a customer.
    pub bank_account_number: Secret<String>,

    /// [9 digits] Routing number - used in USA for identifying a specific bank.
    pub bank_routing_number: Secret<String>,
}

#[derive(Default, Eq, PartialEq, Clone, Debug)]
pub struct BacsBankTransfer {
    /// Bank name
    pub bank_name: Option<common_enums::BankNames>,

    /// Bank country code
    pub bank_country_code: Option<common_enums::CountryAlpha2>,

    /// Bank city
    pub bank_city: Option<String>,

    /// Bank account number is an unique identifier assigned by a bank to a customer.
    pub bank_account_number: Secret<String>,

    /// [6 digits] Sort Code - used in UK and Ireland for identifying a bank and it's branches.
    pub bank_sort_code: Secret<String>,
}

#[derive(Default, Eq, PartialEq, Clone, Debug)]
// The SEPA (Single Euro Payments Area) is a pan-European network that allows you to send and receive payments in euros between two cross-border bank accounts in the eurozone.
pub struct SepaBankTransfer {
    /// Bank name
    pub bank_name: Option<common_enums::BankNames>,

    /// Bank country code
    pub bank_country_code: Option<common_enums::CountryAlpha2>,

    /// Bank city
    pub bank_city: Option<String>,

    /// International Bank Account Number (iban) - used in many countries for identifying a bank along with it's customer.
    pub iban: Secret<String>,

    /// [8 / 11 digits] Bank Identifier Code (bic) / Swift Code - used in many countries for identifying a bank and it's branches
    pub bic: Option<Secret<String>>,

    /// Name of the account holder. For a debtor (source) account this is the ordering party.
    pub account_holder_name: Option<Secret<String>>,
}

#[derive(Default, Eq, PartialEq, Clone, Debug)]
pub struct PixBankTransfer {
    /// Bank name
    pub bank_name: Option<common_enums::BankNames>,

    /// Bank branch
    pub bank_branch: Option<String>,

    /// Bank account number is an unique identifier assigned by a bank to a customer.
    pub bank_account_number: Secret<String>,

    /// Individual taxpayer identification number
    pub tax_id: Option<Secret<String>>,

    /// An 8-digit routing code that uniquely identifies the specific bank, fintech, or payment institution
    pub ispb: Option<Secret<String>>,

    /// The bank code (COMPE code) used to identify the bank
    pub bank_code: Option<String>,

    /// The bank account type
    pub bank_account_type: Option<common_enums::BankType>,

    /// The account holder name
    pub account_holder_name: Option<Secret<String>>,
}

#[derive(Default, Eq, PartialEq, Clone, Debug)]
pub struct PixKeyBankTransfer {
    /// Unique key for pix customer
    pub pix_key: Secret<String>,
}

#[derive(Default, Eq, PartialEq, Clone, Debug)]
pub struct PixEmvBankTransfer {
    /// EMV data for pix
    pub emv: Secret<String>,
}

#[derive(Default, Eq, PartialEq, Clone, Debug)]
pub struct TedBankTransfer {
    /// Bank name
    pub bank_name: Option<common_enums::BankNames>,

    /// The bank code (COMPE code) used to identify the bank
    pub bank_code: Option<String>,

    /// An 8-digit routing code that uniquely identifies the specific bank, fintech, or payment institution
    pub ispb: Option<Secret<String>>,

    /// The branch code
    pub bank_branch: Option<String>,

    /// Bank account number is an unique identifier assigned by a bank to a customer.
    pub bank_account_number: Secret<String>,

    /// The bank account type
    pub bank_account_type: Option<common_enums::BankType>,

    /// Individual taxpayer identification number
    pub tax_id: Option<Secret<String>>,

    /// The account holder name
    pub account_holder_name: Option<Secret<String>>,
}

#[derive(Default, Eq, PartialEq, Clone, Debug)]
// Trustly bank transfer destination. The account can be identified either by an
// IBAN or by a bank_account_number + bank_number pair.
pub struct TrustlyBankTransfer {
    /// International Bank Account Number (IBAN). When present, it is used as the
    /// account number and no separate bank number is required.
    pub iban: Option<Secret<String>>,

    /// Bank account number, used when an IBAN is not available.
    pub bank_account_number: Option<Secret<String>>,

    /// Bank/clearing number identifying the destination bank.
    pub bank_number: Option<Secret<String>>,

    /// Bank country code. Maps to Trustly's `ClearingHouse` (the English country
    /// name in upper case).
    pub bank_country_code: common_enums::CountryAlpha2,
}

#[derive(Default, Eq, PartialEq, Clone, Debug)]
pub struct PayshapBankTransfer {
    /// Bank account number is a unique identifier assigned by a bank to a customer.
    pub bank_account_number: Secret<String>,

    /// Bank account holder name.
    pub account_holder_name: Option<Secret<String>>,

    /// Bank name.
    pub bank_name: Option<common_enums::BankNames>,
}

#[derive(Eq, PartialEq, Clone, Debug)]
pub struct PayshapProxyBankTransfer {
    /// Cellphone number.
    pub cellphone: Option<Secret<String>>,

    /// Shap ID.
    pub shap_id: Option<Secret<String>>,
}

#[derive(Default, Eq, PartialEq, Clone, Debug)]
pub struct LocalBankTransferPayout {
    /// The country where the beneficiary's bank account is held.
    pub bank_country_code: Option<common_enums::CountryAlpha2>,
    /// The destination bank's country-specific routing code.
    pub bank_code: Option<String>,
    /// The beneficiary's bank account number or destination-specific account key.
    pub bank_account_number: Option<Secret<String>>,
    /// The beneficiary's bank branch identifier, when required by the destination.
    pub bank_branch: Option<Secret<String>>,
    /// The beneficiary's bank account type, when required by the destination.
    pub bank_account_type: Option<common_enums::BankType>,
    /// The beneficiary account holder's first or full name.
    pub account_holder_name: Option<Secret<String>>,
    /// The beneficiary account holder's surname, when required by the destination.
    pub beneficiary_lastname: Option<Secret<String>>,
    /// The beneficiary's identity document number, when required by the destination.
    pub document_id: Option<Secret<String>>,
    /// The identity document type required by the destination country.
    pub document_type: Option<String>,
}

#[derive(Eq, PartialEq, Clone, Debug)]
pub enum Wallet {
    ApplePayDecrypt(ApplePayDecrypt),
    GooglePayDecrypt(GooglePayDecrypt),
    Paypal(Paypal),
    Venmo(Venmo),
    Mifinity(Mifinity),
}

#[derive(Eq, PartialEq, Clone, Debug)]
pub enum BankRedirect {
    Interac(Interac),
    OpenBankingUk(OpenBankingUk),
}

#[derive(Default, Eq, PartialEq, Clone, Debug)]
pub struct Interac {
    /// Customer email linked with interac account
    pub email: Email,
}

#[derive(Default, Eq, PartialEq, Clone, Debug)]
pub struct OpenBanking {
    /// Account holder name
    pub account_holder_name: Secret<String>,
    /// International Bank Account Number (iban) - used in many countries for identifying a bank along with it's customer.
    pub iban: Secret<String>,
}

#[derive(Default, Eq, PartialEq, Clone, Debug)]
pub struct OpenBankingUk {
    /// Account holder name
    pub account_holder_name: Secret<String>,
    /// International Bank Account Number (iban) - used in many countries for identifying a bank along with it's customer.
    pub iban: Secret<String>,
}

#[derive(Eq, PartialEq, Clone, Debug)]
pub struct Passthrough {
    /// PSP token generated for the payout method
    pub psp_token: Secret<String>,

    /// PSP customer ID
    pub psp_customer_id: Option<Secret<String>>,

    /// Payout method type of the token
    pub token_type: common_enums::PaymentMethodType,
}

#[derive(Default, Eq, PartialEq, Clone, Debug)]
pub struct Paypal {
    /// Email linked with paypal account
    pub email: Option<Email>,

    /// mobile number linked to paypal account
    pub telephone_number: Option<Secret<String>>,

    /// id of the paypal account
    pub paypal_id: Option<Secret<String>>,
}

#[derive(Default, Eq, PartialEq, Clone, Debug)]
pub struct Venmo {
    /// mobile number linked to venmo account
    pub telephone_number: Option<Secret<String>>,
}

#[derive(Default, Eq, PartialEq, Clone, Debug)]
pub struct Mifinity {
    /// The recipient's MiFinity wallet identifier: an email address or a
    /// MiFinity account number that will receive the funds.
    pub destination_account: Secret<String>,
}

#[derive(Default, Eq, PartialEq, Clone, Debug)]
pub struct ApplePayDecrypt {
    /// The dpan number associated with card number
    pub dpan: CardNumber,

    /// The card's expiry month
    pub expiry_month: Secret<String>,

    /// The card's expiry year
    pub expiry_year: Secret<String>,

    /// The card holder's name
    pub card_holder_name: Option<Secret<String>>,

    /// The card's network
    pub card_network: Option<common_enums::CardNetwork>,
}

#[derive(Default, Eq, PartialEq, Clone, Debug)]
pub struct GooglePayDecrypt {
    /// The application primary account number associated with the card
    pub application_primary_account_number: CardNumber,

    /// The card's expiry month
    pub expiry_month: Secret<String>,

    /// The card's expiry year
    pub expiry_year: Secret<String>,

    /// The card holder's name
    pub card_holder_name: Option<Secret<String>>,

    /// The card's network
    pub card_network: Option<common_enums::CardNetwork>,
}
