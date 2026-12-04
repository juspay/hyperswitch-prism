use cards::{CardNumber, NetworkToken};
use common_enums::{self, AttemptStatus};
use common_utils::{
    ext_traits::ValueExt,
    request::Method,
    types::{MinorUnit, SemanticVersion},
    SecretSerdeValue,
};
use domain_types::{
    connector_types::{self, PaymentFlowData, PaymentsResponseData},
    payment_method_data::{
        ApplePayPaymentData, Card, DefaultPCIHolder, GpayTokenizationData, PaymentMethodDataTypes,
        RawCardNumber, WalletData,
    },
    router_data::{ConnectorResponseData, ConnectorSpecificConfig, ErrorResponse},
    router_data_v2::RouterDataV2,
    utils::{self as domain_utils},
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};
use time::PrimitiveDateTime;
use url::Url;

use crate::connectors::adyen::AdyenRouterData;
use crate::{
    types::ResponseRouterData,
    utils::{self, is_manual_capture, to_connector_meta_from_secret},
};
use domain_types::errors::ConnectorError;
use domain_types::errors::IntegrationError;

use super::*;

const CHECKOUT_V72_BILLING_POSTAL_CODE_FIELD: &str = "billingAddress.postalCode";
const CHECKOUT_V72_DELIVERY_POSTAL_CODE_FIELD: &str = "deliveryAddress.postalCode";
const CHECKOUT_V72_POSTAL_CODE_MAX_LENGTH: usize = 10;
pub(super) const CHECKOUT_V72_REFERENCE_FIELD: &str = "reference";
pub(super) const CHECKOUT_V72_REFERENCE_MAX_LENGTH: usize = 80;
const CHECKOUT_V72_SHOPPER_IP_FIELD: &str = "shopperIP";
const CHECKOUT_V72_SHOPPER_IP_MAX_LENGTH: usize = 256;
const CHECKOUT_V72_SHOPPER_FIRST_NAME_FIELD: &str = "shopperName.firstName";
const CHECKOUT_V72_SHOPPER_LAST_NAME_FIELD: &str = "shopperName.lastName";
const CHECKOUT_V72_SHOPPER_NAME_MAX_LENGTH: usize = 100;
const CHECKOUT_V72_TELEPHONE_NUMBER_FIELD: &str = "telephoneNumber";
const CHECKOUT_V72_TELEPHONE_NUMBER_MAX_LENGTH: usize = 64;
const CHECKOUT_V72_SOCIAL_SECURITY_NUMBER_FIELD: &str = "socialSecurityNumber";
const CHECKOUT_V72_SOCIAL_SECURITY_NUMBER_MAX_LENGTH: usize = 50;

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub enum Currency {
    #[default]
    USD,
    EUR,
}

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub struct Amount {
    pub currency: common_enums::Currency,
    pub value: MinorUnit,
}

pub(super) type Error = error_stack::Report<IntegrationError>;

#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenApplePayDecryptData {
    number: CardNumber,
    expiry_month: Secret<String>,
    expiry_year: Secret<String>,
    brand: String,
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenGooglePayDecryptData {
    number: CardNumber,
    expiry_month: Secret<String>,
    expiry_year: Secret<String>,
    brand: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CardBrand {
    Visa,
    MC,
    Amex,
    Jcb,
    Diners,
    Discover,
    Cartebancaire,
    Cup,
    Maestro,
    Rupay,
    Star,
    Accel,
    Pulse,
    Nyce,
    Bcmc,
}

pub(super) const GOOGLE_PAY_BRAND: &str = "googlepay";

impl TryFrom<&domain_utils::CardIssuer> for CardBrand {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(card_issuer: &domain_utils::CardIssuer) -> Result<Self, Self::Error> {
        match card_issuer {
            domain_utils::CardIssuer::AmericanExpress => Ok(Self::Amex),
            domain_utils::CardIssuer::Master => Ok(Self::MC),
            domain_utils::CardIssuer::Visa => Ok(Self::Visa),
            domain_utils::CardIssuer::Maestro => Ok(Self::Maestro),
            domain_utils::CardIssuer::Discover => Ok(Self::Discover),
            domain_utils::CardIssuer::DinersClub => Ok(Self::Diners),
            domain_utils::CardIssuer::JCB => Ok(Self::Jcb),
            domain_utils::CardIssuer::CarteBlanche => Ok(Self::Cartebancaire),
            domain_utils::CardIssuer::CartesBancaires => Ok(Self::Cartebancaire),
            domain_utils::CardIssuer::UnionPay => Ok(Self::Cup),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GiftCardBrand {
    Givex,
    Auriga,
    Babygiftcard,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenGiftCardData {
    pub(super) brand: GiftCardBrand,
    pub(super) number: Secret<String>,
    pub(super) cvc: Secret<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub enum AdyenConnectorError {
    ParsingFailed,
    NotImplemented,
    FailedToObtainAuthType,
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenCard<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    pub(super) number: RawCardNumber<T>,
    pub(super) expiry_month: Secret<String>,
    pub(super) expiry_year: Secret<String>,
    pub(super) cvc: Option<Secret<String>>,
    pub(super) holder_name: Option<Secret<String>>,
    pub(super) brand: Option<CardBrand>, //Mandatory for mandate using network_txns_id
    pub(super) network_payment_reference: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenNetworkTokenData {
    pub(super) number: NetworkToken,
    pub(super) expiry_month: Secret<String>,
    pub(super) expiry_year: Secret<String>,
    pub(super) holder_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) brand: Option<CardBrand>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) network_payment_reference: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type")]
#[serde(rename_all = "lowercase")]
pub enum AdyenPaymentMethod<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    #[serde(rename = "klarna")]
    Klarna,
    #[serde(rename = "affirm")]
    AdyenAffirm,
    #[serde(rename = "afterpaytouch")]
    AfterPay,
    #[serde(rename = "clearpay")]
    ClearPay,
    #[serde(rename = "paybright")]
    PayBright,
    #[serde(rename = "walley")]
    Walley,
    #[serde(rename = "alma")]
    AlmaPayLater,
    #[serde(rename = "atome")]
    Atome,
    #[serde(rename = "scheme")]
    AdyenCard(Box<AdyenCard<T>>),
    #[serde(rename = "networkToken")]
    NetworkToken(Box<AdyenNetworkTokenData>),
    #[serde(rename = "googlepay")]
    Gpay(Box<AdyenGPay>),
    #[serde(rename = "scheme")]
    GooglePayDecrypt(Box<AdyenGooglePayDecryptData>),
    ApplePay(Box<AdyenApplePay>),
    #[serde(rename = "scheme")]
    ApplePayDecrypt(Box<AdyenApplePayDecryptData>),
    #[serde(rename = "scheme")]
    BancontactCard(Box<AdyenCard<DefaultPCIHolder>>),
    Bizum,
    Blik(Box<BlikRedirectionData>),
    Eps(Box<BankRedirectionWithIssuer>),
    Ideal,
    #[serde(rename = "onlineBanking_CZ")]
    OnlineBankingCzechRepublic(Box<OnlineBankingCzechRepublicData>),
    #[serde(rename = "ebanking_FI")]
    OnlineBankingFinland,
    #[serde(rename = "onlineBanking_PL")]
    OnlineBankingPoland(Box<OnlineBankingPolandData>),
    #[serde(rename = "onlineBanking_SK")]
    OnlineBankingSlovakia(Box<OnlineBankingSlovakiaData>),
    #[serde(rename = "molpay_ebanking_fpx_MY")]
    OnlineBankingFpx(Box<OnlineBankingFpxData>),
    #[serde(rename = "molpay_ebanking_TH")]
    OnlineBankingThailand(Box<OnlineBankingThailandData>),
    #[serde(rename = "paybybank")]
    OpenBankingUK(Box<OpenBankingUKData>),
    #[serde(rename = "giftcard")]
    AdyenGiftCard(Box<AdyenGiftCardData>),
    #[serde(rename = "paysafecard")]
    PaySafeCard,
    #[serde(rename = "trustly")]
    Trustly,
    // Bank transfer payment methods (Indonesian banks via Doku)
    #[serde(rename = "doku_permata_lite_atm")]
    PermataBankTransfer(Box<DokuBankData>),
    #[serde(rename = "doku_bca_va")]
    BcaBankTransfer(Box<DokuBankData>),
    #[serde(rename = "doku_bni_va")]
    BniVa(Box<DokuBankData>),
    #[serde(rename = "doku_bri_va")]
    BriVa(Box<DokuBankData>),
    #[serde(rename = "doku_cimb_va")]
    CimbVa(Box<DokuBankData>),
    #[serde(rename = "doku_danamon_va")]
    DanamonVa(Box<DokuBankData>),
    #[serde(rename = "doku_mandiri_va")]
    MandiriVa(Box<DokuBankData>),
    // Brazilian instant payment
    Pix,
    #[serde(rename = "ach")]
    AchDirectDebit(Box<AchDirectDebitData>),
    #[serde(rename = "sepadirectdebit")]
    SepaDirectDebit(Box<SepaDirectDebitData>),
    #[serde(rename = "directdebit_GB")]
    BacsDirectDebit(Box<BacsDirectDebitData>),
    Knet,
    Benefit,
    #[serde(rename = "momo_atm")]
    MomoAtm,
    // Voucher payment methods
    #[serde(rename = "boletobancario")]
    BoletoBancario,
    #[serde(rename = "doku_alfamart")]
    Alfamart(Box<DokuBankData>),
    #[serde(rename = "doku_indomaret")]
    Indomaret(Box<DokuBankData>),
    #[serde(rename = "oxxo")]
    Oxxo,
    #[serde(rename = "econtext_seven_eleven")]
    SevenEleven(Box<JCSVoucherData>),
    #[serde(rename = "econtext_stores")]
    Lawson(Box<JCSVoucherData>),
    #[serde(rename = "econtext_stores")]
    MiniStop(Box<JCSVoucherData>),
    #[serde(rename = "econtext_stores")]
    FamilyMart(Box<JCSVoucherData>),
    #[serde(rename = "econtext_stores")]
    Seicomart(Box<JCSVoucherData>),
    #[serde(rename = "econtext_stores")]
    PayEasy(Box<JCSVoucherData>),
    // Wallet redirect payment methods
    #[serde(rename = "alipay")]
    AliPay,
    #[serde(rename = "alipay_hk")]
    AliPayHk,
    #[serde(rename = "dana")]
    Dana,
    #[serde(rename = "gcash")]
    Gcash(Box<GcashData>),
    #[serde(rename = "gopay_wallet")]
    GoPay(Box<GoPayData>),
    #[serde(rename = "kakaopay")]
    Kakaopay(Box<KakaoPayData>),
    #[serde(rename = "mbway")]
    Mbway(Box<MbwayData>),
    #[serde(rename = "mobilepay")]
    MobilePay,
    #[serde(rename = "momo_wallet")]
    Momo(Box<MomoData>),
    #[serde(rename = "touchngo")]
    TouchNGo(Box<TouchNGoData>),
    #[serde(rename = "wechatpayWeb")]
    WeChatPayWeb,
    #[serde(rename = "twint")]
    Twint,
    #[serde(rename = "vipps")]
    Vipps,
    #[serde(rename = "swish")]
    Swish,
    #[serde(rename = "paypal")]
    AdyenPaypal,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlikRedirectionData {
    pub(super) blik_code: Secret<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoPayData {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KakaoPayData {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GcashData {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MomoData {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TouchNGoData {}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MbwayData {
    telephone_number: Secret<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JCSVoucherData {
    pub(super) first_name: Secret<String>,
    pub(super) last_name: Option<Secret<String>>,
    pub(super) shopper_email: common_utils::pii::Email,
    pub(super) telephone_number: Secret<String>,
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankRedirectionWithIssuer {
    pub(super) issuer: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OnlineBankingCzechRepublicData {
    pub(super) issuer: OnlineBankingCzechRepublicBanks,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum OnlineBankingCzechRepublicBanks {
    KB,
    CS,
}

#[derive(Debug, Clone, Serialize)]
pub struct OnlineBankingPolandData {
    pub(super) issuer: OnlineBankingPolandBanks,
}

#[derive(Debug, Clone, Serialize)]
pub enum OnlineBankingPolandBanks {
    #[serde(rename = "154")]
    BlikPSP,
    #[serde(rename = "31")]
    PlaceZIPKO,
    #[serde(rename = "243")]
    MBank,
    #[serde(rename = "112")]
    PayWithING,
    #[serde(rename = "20")]
    SantanderPrzelew24,
    #[serde(rename = "65")]
    BankPEKAOSA,
    #[serde(rename = "85")]
    BankMillennium,
    #[serde(rename = "88")]
    PayWithAliorBank,
    #[serde(rename = "143")]
    BankiSpoldzielcze,
    #[serde(rename = "26")]
    PayWithInteligo,
    #[serde(rename = "33")]
    BNPParibasPoland,
    #[serde(rename = "144")]
    BankNowySA,
    #[serde(rename = "45")]
    CreditAgricole,
    #[serde(rename = "99")]
    PayWithBOS,
    #[serde(rename = "119")]
    PayWithCitiHandlowy,
    #[serde(rename = "131")]
    PayWithPlusBank,
    #[serde(rename = "64")]
    ToyotaBank,
    #[serde(rename = "153")]
    VeloBank,
    #[serde(rename = "141")]
    ETransferPocztowy24,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineBankingSlovakiaData {
    pub(super) issuer: OnlineBankingSlovakiaBanks,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum OnlineBankingSlovakiaBanks {
    Vub,
    Posto,
    Sporo,
    Tatra,
    Viamo,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineBankingFpxData {
    pub(super) issuer: OnlineBankingFpxIssuer,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OnlineBankingFpxIssuer {
    FpxAbb,
    FpxAgrobank,
    FpxAbmb,
    FpxAmb,
    FpxBimb,
    FpxBmmb,
    FpxBkrm,
    FpxBsn,
    FpxCimbclicks,
    FpxHlb,
    FpxHsbc,
    FpxKfh,
    FpxMb2u,
    FpxOcbc,
    FpxPbb,
    FpxRhb,
    FpxScb,
    FpxUob,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineBankingThailandData {
    pub(super) issuer: OnlineBankingThailandIssuer,
}

#[derive(Debug, Eq, PartialEq, Serialize, Clone)]
pub enum OnlineBankingThailandIssuer {
    #[serde(rename = "molpay_bangkokbank")]
    Bangkokbank,
    #[serde(rename = "molpay_krungsribank")]
    Krungsribank,
    #[serde(rename = "molpay_krungthaibank")]
    Krungthaibank,
    #[serde(rename = "molpay_siamcommercialbank")]
    Siamcommercialbank,
    #[serde(rename = "molpay_kbank")]
    Kbank,
}

#[derive(Debug, Clone, Serialize)]
pub struct OpenBankingUKData {
    pub(super) issuer: Option<OpenBankingUKIssuer>,
}

#[derive(Debug, Eq, PartialEq, Serialize, Clone)]
pub enum OpenBankingUKIssuer {
    #[serde(rename = "uk-test-open-banking-redirect")]
    RedirectSuccess,
    #[serde(rename = "uk-test-open-banking-redirect-failed")]
    RedirectFailure,
    #[serde(rename = "uk-test-open-banking-redirect-cancelled")]
    RedirectCancelled,
    #[serde(rename = "uk-aib-oauth2")]
    Aib,
    #[serde(rename = "uk-bankofscotland-oauth2")]
    BankOfScotland,
    #[serde(rename = "uk-barclays-oauth2")]
    Barclays,
    #[serde(rename = "uk-danskebank-oauth2")]
    DanskeBank,
    #[serde(rename = "uk-firstdirect-oauth2")]
    FirstDirect,
    #[serde(rename = "uk-firsttrust-oauth2")]
    FirstTrust,
    #[serde(rename = "uk-hsbc-oauth2")]
    HsbcBank,
    #[serde(rename = "uk-halifax-oauth2")]
    Halifax,
    #[serde(rename = "uk-lloyds-oauth2")]
    Lloyds,
    #[serde(rename = "uk-monzo-oauth2")]
    Monzo,
    #[serde(rename = "uk-natwest-oauth2")]
    NatWest,
    #[serde(rename = "uk-nationwide-oauth2")]
    NationwideBank,
    #[serde(rename = "uk-revolut-oauth2")]
    Revolut,
    #[serde(rename = "uk-rbs-oauth2")]
    RoyalBankOfScotland,
    #[serde(rename = "uk-santander-oauth2")]
    SantanderPrzelew24,
    #[serde(rename = "uk-starling-oauth2")]
    Starling,
    #[serde(rename = "uk-tsb-oauth2")]
    TsbBank,
    #[serde(rename = "uk-tesco-oauth2")]
    TescoBank,
    #[serde(rename = "uk-ulster-oauth2")]
    UlsterBank,
}

/// Data structure for Indonesian bank transfers (Doku integration)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DokuBankData {
    pub(super) first_name: Secret<String>,
    pub(super) last_name: Option<Secret<String>>,
    pub(super) shopper_email: common_utils::pii::Email,
}

impl TryFrom<&common_enums::BankNames> for OnlineBankingCzechRepublicBanks {
    type Error = Error;
    fn try_from(bank_name: &common_enums::BankNames) -> Result<Self, Self::Error> {
        match bank_name {
            common_enums::BankNames::KomercniBanka => Ok(Self::KB),
            common_enums::BankNames::CeskaSporitelna => Ok(Self::CS),
            _ => Err(IntegrationError::NotImplemented(
                ("payment method").into(),
                Default::default(),
            )
            .into()),
        }
    }
}

impl TryFrom<&common_enums::BankNames> for OnlineBankingPolandBanks {
    type Error = Error;
    fn try_from(bank_name: &common_enums::BankNames) -> Result<Self, Self::Error> {
        match bank_name {
            common_enums::BankNames::BlikPSP => Ok(Self::BlikPSP),
            common_enums::BankNames::PlaceZIPKO => Ok(Self::PlaceZIPKO),
            common_enums::BankNames::MBank => Ok(Self::MBank),
            common_enums::BankNames::PayWithING => Ok(Self::PayWithING),
            common_enums::BankNames::SantanderPrzelew24 => Ok(Self::SantanderPrzelew24),
            common_enums::BankNames::BankPEKAOSA => Ok(Self::BankPEKAOSA),
            common_enums::BankNames::BankMillennium => Ok(Self::BankMillennium),
            common_enums::BankNames::PayWithAliorBank => Ok(Self::PayWithAliorBank),
            common_enums::BankNames::BankiSpoldzielcze => Ok(Self::BankiSpoldzielcze),
            common_enums::BankNames::PayWithInteligo => Ok(Self::PayWithInteligo),
            common_enums::BankNames::BNPParibasPoland => Ok(Self::BNPParibasPoland),
            common_enums::BankNames::BankNowySA => Ok(Self::BankNowySA),
            common_enums::BankNames::CreditAgricole => Ok(Self::CreditAgricole),
            common_enums::BankNames::PayWithBOS => Ok(Self::PayWithBOS),
            common_enums::BankNames::PayWithCitiHandlowy => Ok(Self::PayWithCitiHandlowy),
            common_enums::BankNames::PayWithPlusBank => Ok(Self::PayWithPlusBank),
            common_enums::BankNames::ToyotaBank => Ok(Self::ToyotaBank),
            common_enums::BankNames::VeloBank => Ok(Self::VeloBank),
            common_enums::BankNames::ETransferPocztowy24 => Ok(Self::ETransferPocztowy24),
            _ => Err(IntegrationError::NotImplemented(
                ("payment method").into(),
                Default::default(),
            )
            .into()),
        }
    }
}

impl TryFrom<&common_enums::BankNames> for OnlineBankingSlovakiaBanks {
    type Error = Error;
    fn try_from(bank_name: &common_enums::BankNames) -> Result<Self, Self::Error> {
        match bank_name {
            common_enums::BankNames::EPlatbyVUB => Ok(Self::Vub),
            common_enums::BankNames::PostovaBanka => Ok(Self::Posto),
            common_enums::BankNames::SporoPay => Ok(Self::Sporo),
            common_enums::BankNames::TatraPay => Ok(Self::Tatra),
            common_enums::BankNames::Viamo => Ok(Self::Viamo),
            _ => Err(IntegrationError::NotImplemented(
                ("payment method").into(),
                Default::default(),
            )
            .into()),
        }
    }
}

impl TryFrom<&common_enums::BankNames> for OnlineBankingFpxIssuer {
    type Error = Error;
    fn try_from(bank_name: &common_enums::BankNames) -> Result<Self, Self::Error> {
        match bank_name {
            common_enums::BankNames::AffinBank => Ok(Self::FpxAbb),
            common_enums::BankNames::AgroBank => Ok(Self::FpxAgrobank),
            common_enums::BankNames::AllianceBank => Ok(Self::FpxAbmb),
            common_enums::BankNames::AmBank => Ok(Self::FpxAmb),
            common_enums::BankNames::BankIslam => Ok(Self::FpxBimb),
            common_enums::BankNames::BankMuamalat => Ok(Self::FpxBmmb),
            common_enums::BankNames::BankRakyat => Ok(Self::FpxBkrm),
            common_enums::BankNames::BankSimpananNasional => Ok(Self::FpxBsn),
            common_enums::BankNames::CimbBank => Ok(Self::FpxCimbclicks),
            common_enums::BankNames::HongLeongBank => Ok(Self::FpxHlb),
            common_enums::BankNames::HsbcBank => Ok(Self::FpxHsbc),
            common_enums::BankNames::KuwaitFinanceHouse => Ok(Self::FpxKfh),
            common_enums::BankNames::Maybank => Ok(Self::FpxMb2u),
            common_enums::BankNames::OcbcBank => Ok(Self::FpxOcbc),
            common_enums::BankNames::PublicBank => Ok(Self::FpxPbb),
            common_enums::BankNames::RhbBank => Ok(Self::FpxRhb),
            common_enums::BankNames::StandardCharteredBank => Ok(Self::FpxScb),
            common_enums::BankNames::UobBank => Ok(Self::FpxUob),
            _ => Err(IntegrationError::NotImplemented(
                ("payment method").into(),
                Default::default(),
            )
            .into()),
        }
    }
}

impl TryFrom<&common_enums::BankNames> for OnlineBankingThailandIssuer {
    type Error = Error;
    fn try_from(bank_name: &common_enums::BankNames) -> Result<Self, Self::Error> {
        match bank_name {
            common_enums::BankNames::BangkokBank => Ok(Self::Bangkokbank),
            common_enums::BankNames::KrungsriBank => Ok(Self::Krungsribank),
            common_enums::BankNames::KrungThaiBank => Ok(Self::Krungthaibank),
            common_enums::BankNames::TheSiamCommercialBank => Ok(Self::Siamcommercialbank),
            common_enums::BankNames::KasikornBank => Ok(Self::Kbank),
            _ => Err(IntegrationError::NotImplemented(
                ("payment method").into(),
                Default::default(),
            )
            .into()),
        }
    }
}

impl TryFrom<&common_enums::BankNames> for OpenBankingUKIssuer {
    type Error = Error;
    fn try_from(bank_name: &common_enums::BankNames) -> Result<Self, Self::Error> {
        match bank_name {
            common_enums::BankNames::OpenBankSuccess => Ok(Self::RedirectSuccess),
            common_enums::BankNames::OpenBankFailure => Ok(Self::RedirectFailure),
            common_enums::BankNames::OpenBankCancelled => Ok(Self::RedirectCancelled),
            common_enums::BankNames::Aib => Ok(Self::Aib),
            common_enums::BankNames::BankOfScotland => Ok(Self::BankOfScotland),
            common_enums::BankNames::Barclays => Ok(Self::Barclays),
            common_enums::BankNames::DanskeBank => Ok(Self::DanskeBank),
            common_enums::BankNames::FirstDirect => Ok(Self::FirstDirect),
            common_enums::BankNames::FirstTrust => Ok(Self::FirstTrust),
            common_enums::BankNames::HsbcBank => Ok(Self::HsbcBank),
            common_enums::BankNames::Halifax => Ok(Self::Halifax),
            common_enums::BankNames::Lloyds => Ok(Self::Lloyds),
            common_enums::BankNames::Monzo => Ok(Self::Monzo),
            common_enums::BankNames::NatWest => Ok(Self::NatWest),
            common_enums::BankNames::NationwideBank => Ok(Self::NationwideBank),
            common_enums::BankNames::Revolut => Ok(Self::Revolut),
            common_enums::BankNames::RoyalBankOfScotland => Ok(Self::RoyalBankOfScotland),
            common_enums::BankNames::SantanderPrzelew24 => Ok(Self::SantanderPrzelew24),
            common_enums::BankNames::Starling => Ok(Self::Starling),
            common_enums::BankNames::TsbBank => Ok(Self::TsbBank),
            common_enums::BankNames::TescoBank => Ok(Self::TescoBank),
            common_enums::BankNames::UlsterBank => Ok(Self::UlsterBank),
            _ => Err(IntegrationError::NotImplemented(
                ("payment method").into(),
                Default::default(),
            )
            .into()),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AchDirectDebitData {
    pub(super) bank_account_number: Secret<String>,
    pub(super) bank_location_id: Secret<String>,
    pub(super) owner_name: Secret<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SepaDirectDebitData {
    #[serde(rename = "sepa.ownerName")]
    pub(super) owner_name: Secret<String>,
    #[serde(rename = "sepa.ibanNumber")]
    pub(super) iban_number: Secret<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BacsDirectDebitData {
    pub(super) bank_account_number: Secret<String>,
    pub(super) bank_location_id: Secret<String>,
    pub(super) holder_name: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AdyenBrowserInfo {
    pub(super) user_agent: String,
    pub(super) accept_header: String,
    pub(super) language: String,
    pub(super) color_depth: u8,
    pub(super) screen_height: u32,
    pub(super) screen_width: u32,
    pub(super) time_zone_offset: i32,
    pub(super) java_enabled: bool,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub enum AuthType {
    #[default]
    PreAuth,
}

#[serde_with::skip_serializing_none]
#[derive(Default, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Address {
    pub(super) city: Secret<String>,
    pub(super) country: common_enums::CountryAlpha2,
    pub(super) house_number_or_name: Secret<String>,
    pub(super) postal_code: Secret<String>,
    pub(super) state_or_province: Option<Secret<String>>,
    pub(super) street: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum PaymentMethod<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    AdyenPaymentMethod(Box<AdyenPaymentMethod<T>>),
    AdyenMandatePaymentMethod(Box<AdyenMandate>),
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenMandate {
    #[serde(rename = "type")]
    pub payment_type: PaymentType,
    pub stored_payment_method_id: Secret<String>,
    pub holder_name: Option<Secret<String>>,
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AdyenMpiData {
    pub(super) directory_response: common_enums::TransactionStatus,
    pub(super) authentication_response: common_enums::TransactionStatus,
    pub(super) cavv: Option<Secret<String>>,
    pub(super) token_authentication_verification_value: Option<Secret<String>>,
    pub(super) eci: Option<String>,
    #[serde(rename = "dsTransID")]
    pub(super) ds_trans_id: Option<String>,
    #[serde(rename = "threeDSVersion")]
    pub(super) three_ds_version: Option<SemanticVersion>,
    pub(super) challenge_cancel: Option<String>,
    pub(super) risk_score: Option<String>,
    pub(super) cavv_algorithm: Option<common_enums::CavvAlgorithm>,
}

#[derive(Default, Debug, Serialize, Deserialize)]
pub enum AdyenShopperInteraction {
    #[default]
    Ecommerce,
    #[serde(rename = "ContAuth")]
    ContinuedAuthentication,
    Moto,
    #[serde(rename = "POS")]
    Pos,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub enum AdyenRecurringModel {
    UnscheduledCardOnFile,
    CardOnFile,
    #[serde(other)]
    Unknown,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdditionalData {
    pub(super) authorisation_type: Option<AuthType>,
    pub(super) manual_capture: Option<String>,
    pub(super) execute_three_d: Option<String>,
    pub recurring_processing_model: Option<AdyenRecurringModel>,
    /// Enable recurring details in dashboard to receive this ID, https://docs.adyen.com/online-payments/tokenization/create-and-use-tokens#test-and-go-live
    #[serde(rename = "recurring.recurringDetailReference")]
    pub(super) recurring_detail_reference: Option<Secret<String>>,
    #[serde(rename = "recurring.shopperReference")]
    pub(super) recurring_shopper_reference: Option<String>,
    pub(super) network_tx_reference: Option<Secret<String>>,
    /// Network-issued link id chaining related transactions (`transactionLinkId`).
    #[serde(rename = "transactionLinkId")]
    pub(super) transaction_link_id: Option<String>,
    pub(super) funds_availability: Option<String>,
    pub(super) refusal_reason_raw: Option<String>,
    pub(super) refusal_code_raw: Option<String>,
    /// Google Pay FPAN, see [`AdyenPaymentDataSource`].
    #[serde(flatten)]
    pub(super) paymentdatasource: Option<AdyenPaymentDataSource>,
    pub(super) merchant_advice_code: Option<String>,
    #[serde(flatten)]
    pub(super) riskdata: Option<RiskData>,
    pub(super) sca_exemption: Option<AdyenExemptionValues>,
    pub(super) capture_delay_hours: Option<u64>,
    pub auth_code: Option<String>,
}

/// `additionalData.paymentdatasource.*`, sent for a decrypted Google Pay token that carries a
/// raw PAN and no cryptogram (FPAN / PAN_ONLY). Both the brand `googlepay` and a network token
/// reach Adyen as `paymentMethod.type = scheme`, so without this pair Adyen assumes a network
/// token, expects `mpiData`, and declines the payment with error 158
/// ("Required field 'MpiData' is not provided."). Mirrors the Hyperswitch Adyen connector.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub(super) struct AdyenPaymentDataSource {
    #[serde(rename = "paymentdatasource.type")]
    pub(super) data_type: String,
    #[serde(rename = "paymentdatasource.tokenized")]
    pub(super) tokenized: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AdyenExemptionValues {
    LowValue,
    SecureCorporate,
    TrustedBeneficiary,
    TransactionRiskAnalysis,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RiskData {
    #[serde(rename = "riskdata.basket.item1.itemID")]
    pub(super) item_i_d: Option<String>,
    #[serde(rename = "riskdata.basket.item1.productTitle")]
    pub(super) product_title: Option<String>,
    #[serde(rename = "riskdata.basket.item1.amountPerItem")]
    pub(super) amount_per_item: Option<String>,
    #[serde(rename = "riskdata.basket.item1.currency")]
    pub(super) currency: Option<String>,
    #[serde(rename = "riskdata.basket.item1.upc")]
    pub(super) upc: Option<String>,
    #[serde(rename = "riskdata.basket.item1.brand")]
    pub(super) brand: Option<String>,
    #[serde(rename = "riskdata.basket.item1.manufacturer")]
    pub(super) manufacturer: Option<String>,
    #[serde(rename = "riskdata.basket.item1.category")]
    pub(super) category: Option<String>,
    #[serde(rename = "riskdata.basket.item1.quantity")]
    pub(super) quantity: Option<String>,
    #[serde(rename = "riskdata.basket.item1.color")]
    pub(super) color: Option<String>,
    #[serde(rename = "riskdata.basket.item1.size")]
    pub(super) size: Option<String>,
    #[serde(rename = "riskdata.deviceCountry")]
    pub(super) device_country: Option<String>,
    #[serde(rename = "riskdata.houseNumberorName")]
    pub(super) house_numberor_name: Option<String>,
    #[serde(rename = "riskdata.accountCreationDate")]
    pub(super) account_creation_date: Option<String>,
    #[serde(rename = "riskdata.affiliateChannel")]
    pub(super) affiliate_channel: Option<String>,
    #[serde(rename = "riskdata.avgOrderValue")]
    pub(super) avg_order_value: Option<String>,
    #[serde(rename = "riskdata.deliveryMethod")]
    pub(super) delivery_method: Option<String>,
    #[serde(rename = "riskdata.emailName")]
    pub(super) email_name: Option<Secret<String>>,
    #[serde(rename = "riskdata.emailDomain")]
    pub(super) email_domain: Option<Secret<String>>,
    #[serde(rename = "riskdata.lastOrderDate")]
    pub(super) last_order_date: Option<String>,
    #[serde(rename = "riskdata.merchantReference")]
    pub(super) merchant_reference: Option<String>,
    #[serde(rename = "riskdata.paymentMethod")]
    pub(super) payment_method: Option<String>,
    #[serde(rename = "riskdata.promotionName")]
    pub(super) promotion_name: Option<String>,
    #[serde(rename = "riskdata.secondaryPhoneNumber")]
    pub(super) secondary_phone_number: Option<Secret<String>>,
    #[serde(rename = "riskdata.timefromLogintoOrder")]
    pub(super) timefrom_loginto_order: Option<String>,
    #[serde(rename = "riskdata.totalSessionTime")]
    pub(super) total_session_time: Option<String>,
    #[serde(rename = "riskdata.totalAuthorizedAmountInLast30Days")]
    pub(super) total_authorized_amount_in_last30_days: Option<String>,
    #[serde(rename = "riskdata.totalOrderQuantity")]
    pub(super) total_order_quantity: Option<String>,
    #[serde(rename = "riskdata.totalLifetimeValue")]
    pub(super) total_lifetime_value: Option<String>,
    #[serde(rename = "riskdata.visitsMonth")]
    pub(super) visits_month: Option<String>,
    #[serde(rename = "riskdata.visitsWeek")]
    pub(super) visits_week: Option<String>,
    #[serde(rename = "riskdata.visitsYear")]
    pub(super) visits_year: Option<String>,
    #[serde(rename = "riskdata.shipToName")]
    pub(super) ship_to_name: Option<String>,
    #[serde(rename = "riskdata.first8charactersofAddressLine1Zip")]
    pub(super) first8charactersof_address_line1_zip: Option<String>,
    #[serde(rename = "riskdata.affiliateOrder")]
    pub(super) affiliate_order: Option<bool>,
}

#[serde_with::skip_serializing_none]
#[derive(Default, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShopperName {
    pub(super) first_name: Option<Secret<String>>,
    pub(super) last_name: Option<Secret<String>>,
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineItem {
    pub(super) amount_excluding_tax: Option<MinorUnit>,
    pub(super) amount_including_tax: Option<MinorUnit>,
    pub(super) description: Option<String>,
    pub(super) id: Option<String>,
    pub(super) tax_amount: Option<MinorUnit>,
    pub(super) quantity: Option<u16>,
}

#[derive(Debug, Clone, Serialize)]
pub enum Channel {
    Web,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AdyenSplitData {
    pub(super) amount: Option<Amount>,
    #[serde(rename = "type")]
    pub(super) split_type: common_enums::AdyenSplitType,
    pub(super) account: Option<String>,
    pub(super) reference: String,
    pub(super) description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdyenGPay {
    #[serde(rename = "googlePayToken")]
    google_pay_token: Secret<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdyenApplePay {
    #[serde(rename = "applePayToken")]
    apple_pay_token: Secret<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PaymentType {
    Affirm,
    Afterpaytouch,
    Alipay,
    #[serde(rename = "alipay_hk")]
    AlipayHk,
    #[serde(rename = "doku_alfamart")]
    Alfamart,
    Alma,
    Applepay,
    Bizum,
    Atome,
    Blik,
    #[serde(rename = "boletobancario")]
    BoletoBancario,
    ClearPay,
    Dana,
    Eps,
    Gcash,
    Googlepay,
    #[serde(rename = "gopay_wallet")]
    GoPay,
    Ideal,
    #[serde(rename = "doku_indomaret")]
    Indomaret,
    Klarna,
    Kakaopay,
    Mbway,
    MobilePay,
    #[serde(rename = "momo_wallet")]
    Momo,
    #[serde(rename = "momo_atm")]
    MomoAtm,
    #[serde(rename = "onlineBanking_CZ")]
    OnlineBankingCzechRepublic,
    #[serde(rename = "ebanking_FI")]
    OnlineBankingFinland,
    #[serde(rename = "onlineBanking_PL")]
    OnlineBankingPoland,
    #[serde(rename = "onlineBanking_SK")]
    OnlineBankingSlovakia,
    #[serde(rename = "molpay_ebanking_fpx_MY")]
    OnlineBankingFpx,
    #[serde(rename = "molpay_ebanking_TH")]
    OnlineBankingThailand,
    #[serde(rename = "paybybank")]
    OpenBankingUK,
    #[serde(rename = "oxxo")]
    Oxxo,
    #[serde(rename = "paysafecard")]
    PaySafeCard,
    PayBright,
    Paypal,
    Scheme,
    #[serde(rename = "networkToken")]
    NetworkToken,
    #[serde(rename = "trustly")]
    Trustly,
    #[serde(rename = "touchngo")]
    TouchNGo,
    Walley,
    #[serde(rename = "wechatpayWeb")]
    WeChatPayWeb,
    #[serde(rename = "ach")]
    AchDirectDebit,
    SepaDirectDebit,
    #[serde(rename = "directdebit_GB")]
    BacsDirectDebit,
    Samsungpay,
    Twint,
    Vipps,
    Giftcard,
    Knet,
    Benefit,
    Swish,
    #[serde(rename = "doku_permata_lite_atm")]
    PermataBankTransfer,
    #[serde(rename = "doku_bca_va")]
    BcaBankTransfer,
    #[serde(rename = "doku_bni_va")]
    BniVa,
    #[serde(rename = "doku_bri_va")]
    BriVa,
    #[serde(rename = "doku_cimb_va")]
    CimbVa,
    #[serde(rename = "doku_danamon_va")]
    DanamonVa,
    #[serde(rename = "doku_mandiri_va")]
    MandiriVa,
    #[serde(rename = "econtext_seven_eleven")]
    SevenEleven,
    #[serde(rename = "econtext_stores")]
    Lawson,
    #[serde(rename = "pix")]
    Pix,
}

impl TryFrom<&common_enums::PaymentMethodType> for PaymentType {
    type Error = Error;
    fn try_from(item: &common_enums::PaymentMethodType) -> Result<Self, Self::Error> {
        match item {
            common_enums::PaymentMethodType::Card
            | common_enums::PaymentMethodType::Klarna
            | common_enums::PaymentMethodType::BancontactCard
            | common_enums::PaymentMethodType::Blik
            | common_enums::PaymentMethodType::Eps
            | common_enums::PaymentMethodType::Ideal
            | common_enums::PaymentMethodType::OnlineBankingCzechRepublic
            | common_enums::PaymentMethodType::OnlineBankingFinland
            | common_enums::PaymentMethodType::OnlineBankingPoland
            | common_enums::PaymentMethodType::OnlineBankingSlovakia
            | common_enums::PaymentMethodType::Trustly
            | common_enums::PaymentMethodType::GooglePay
            | common_enums::PaymentMethodType::AliPay
            | common_enums::PaymentMethodType::ApplePay
            | common_enums::PaymentMethodType::AliPayHk
            | common_enums::PaymentMethodType::MbWay
            | common_enums::PaymentMethodType::MobilePay
            | common_enums::PaymentMethodType::WeChatPay
            | common_enums::PaymentMethodType::SamsungPay
            | common_enums::PaymentMethodType::Affirm
            | common_enums::PaymentMethodType::AfterpayClearpay
            | common_enums::PaymentMethodType::PayBright
            | common_enums::PaymentMethodType::Walley => Ok(Self::Scheme),
            common_enums::PaymentMethodType::Sepa => Ok(Self::SepaDirectDebit),
            common_enums::PaymentMethodType::Bacs => Ok(Self::BacsDirectDebit),
            common_enums::PaymentMethodType::Ach => Ok(Self::AchDirectDebit),

            common_enums::PaymentMethodType::Paypal => Ok(Self::Paypal),
            common_enums::PaymentMethodType::Pix => Ok(Self::Pix),
            common_enums::PaymentMethodType::Givex => Ok(Self::Giftcard),
            common_enums::PaymentMethodType::PaySafeCard => Ok(Self::PaySafeCard),
            _ => Err(IntegrationError::NotImplemented(
                utils::get_unimplemented_payment_method_error_message("Adyen"),
                Default::default(),
            )
            .into()),
        }
    }
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenPaymentRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    pub(super) amount: Amount,
    pub(super) merchant_account: Secret<String>,
    pub(super) payment_method: PaymentMethod<T>,
    pub(super) mpi_data: Option<AdyenMpiData>,
    pub(super) reference: String,
    pub(super) return_url: String,
    pub(super) browser_info: Option<AdyenBrowserInfo>,
    pub(super) shopper_interaction: AdyenShopperInteraction,
    pub(super) recurring_processing_model: Option<AdyenRecurringModel>,
    pub(super) additional_data: Option<AdditionalData>,
    pub(super) shopper_reference: Option<String>,
    pub(super) store_payment_method: Option<bool>,
    pub(super) shopper_name: Option<ShopperName>,
    #[serde(rename = "shopperIP")]
    pub(super) shopper_ip: Option<Secret<String, common_utils::pii::IpAddress>>,
    pub(super) shopper_locale: Option<String>,
    pub(super) shopper_email: Option<common_utils::pii::Email>,
    pub(super) shopper_statement: Option<String>,
    pub(super) social_security_number: Option<Secret<String>>,
    pub(super) telephone_number: Option<Secret<String>>,
    pub(super) billing_address: Option<Address>,
    pub(super) delivery_address: Option<Address>,
    pub(super) country_code: Option<common_enums::CountryAlpha2>,
    pub(super) line_items: Option<Vec<LineItem>>,
    pub(super) channel: Option<Channel>,
    pub(super) merchant_order_reference: Option<String>,
    pub(super) splits: Option<Vec<AdyenSplitData>>,
    pub(super) store: Option<String>,
    pub(super) device_fingerprint: Option<Secret<String>>,
    pub(super) metadata: Option<Secret<serde_json::Value>>,
    pub(super) platform_chargeback_logic: Option<AdyenPlatformChargeBackLogicMetadata>,
    #[serde(with = "common_utils::custom_serde::iso8601::option")]
    pub(super) session_validity: Option<PrimitiveDateTime>,
    pub(super) application_info: Option<ApplicationInfo>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    AdyenPaymentRequest<T>
{
    // Apply the v72 address requirements to the shared /payments request.
    // Adyen's upgrade guide calls the state field stateOrProvinceCode, but the /payments
    // request model serializes it as stateOrProvince.
    pub(super) fn prepare_checkout_v72_addresses(
        &mut self,
        billing_state_code: Option<Secret<String>>,
        delivery_state_code: Option<Secret<String>>,
    ) -> Result<(), Error> {
        if let Some(billing) = self.billing_address.as_mut() {
            billing.state_or_province = normalize_checkout_v72_state(
                billing.country,
                billing.state_or_province.take(),
                billing_state_code,
                "billingAddress.stateOrProvince",
            )?;
            validate_checkout_v72_field_length(
                billing.postal_code.peek(),
                CHECKOUT_V72_BILLING_POSTAL_CODE_FIELD,
                CHECKOUT_V72_POSTAL_CODE_MAX_LENGTH,
            )?;
        }

        if let Some(delivery) = self.delivery_address.as_mut() {
            delivery.state_or_province = normalize_checkout_v72_state(
                delivery.country,
                delivery.state_or_province.take(),
                delivery_state_code,
                "deliveryAddress.stateOrProvince",
            )?;
            validate_checkout_v72_field_length(
                delivery.postal_code.peek(),
                CHECKOUT_V72_DELIVERY_POSTAL_CODE_FIELD,
                CHECKOUT_V72_POSTAL_CODE_MAX_LENGTH,
            )?;
        }
        Ok(())
    }

    pub(super) fn validate_checkout_v72_fields(&self) -> Result<(), Error> {
        validate_checkout_v72_field_length(
            &self.reference,
            CHECKOUT_V72_REFERENCE_FIELD,
            CHECKOUT_V72_REFERENCE_MAX_LENGTH,
        )?;
        validate_checkout_v72_return_url(&self.return_url)?;

        if let Some(metadata) = self.metadata.as_ref() {
            validate_checkout_v72_metadata(metadata.peek())?;
        }
        if let Some(email) = self.shopper_email.as_ref() {
            validate_checkout_v72_email(email.peek())?;
        }
        if let Some(ip) = self.shopper_ip.as_ref() {
            validate_checkout_v72_field_length(
                ip.peek(),
                CHECKOUT_V72_SHOPPER_IP_FIELD,
                CHECKOUT_V72_SHOPPER_IP_MAX_LENGTH,
            )?;
        }
        if let Some(name) = self.shopper_name.as_ref() {
            if let Some(first_name) = name.first_name.as_ref() {
                validate_checkout_v72_field_length(
                    first_name.peek(),
                    CHECKOUT_V72_SHOPPER_FIRST_NAME_FIELD,
                    CHECKOUT_V72_SHOPPER_NAME_MAX_LENGTH,
                )?;
            }
            if let Some(last_name) = name.last_name.as_ref() {
                validate_checkout_v72_field_length(
                    last_name.peek(),
                    CHECKOUT_V72_SHOPPER_LAST_NAME_FIELD,
                    CHECKOUT_V72_SHOPPER_NAME_MAX_LENGTH,
                )?;
            }
        }
        if let Some(phone) = self.telephone_number.as_ref() {
            validate_checkout_v72_field_length(
                phone.peek(),
                CHECKOUT_V72_TELEPHONE_NUMBER_FIELD,
                CHECKOUT_V72_TELEPHONE_NUMBER_MAX_LENGTH,
            )?;
        }
        if let Some(ssn) = self.social_security_number.as_ref() {
            validate_checkout_v72_field_length(
                ssn.peek(),
                CHECKOUT_V72_SOCIAL_SECURITY_NUMBER_FIELD,
                CHECKOUT_V72_SOCIAL_SECURITY_NUMBER_MAX_LENGTH,
            )?;
        }
        if self
            .additional_data
            .as_ref()
            .and_then(|data| data.capture_delay_hours)
            .is_some_and(|hours| hours > 672)
        {
            return Err(IntegrationError::InvalidDataFormat {
                field_name: "additionalData.captureDelayHours",
                context: Default::default(),
            }
            .into());
        }
        Ok(())
    }
}

pub(super) type CheckoutV72StateCodes = (Option<Secret<String>>, Option<Secret<String>>);

#[serde_with::skip_serializing_none]
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplicationInfo {
    pub(super) external_platform: Option<ExternalPlatform>,
    pub(super) merchant_application: Option<MerchantApplication>,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalPlatform {
    pub(super) name: Option<String>,
    pub(super) version: Option<String>,
    pub(super) integrator: Option<String>,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MerchantApplication {
    pub(super) name: Option<String>,
    pub(super) version: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct AdyenRouterData1<T> {
    pub amount: MinorUnit,
    pub router_data: T,
}

impl<T> TryFrom<(MinorUnit, T)> for AdyenRouterData1<T> {
    type Error = IntegrationError;
    fn try_from((amount, item): (MinorUnit, T)) -> Result<Self, Self::Error> {
        Ok(Self {
            amount,
            router_data: item,
        })
    }
}

pub struct AdyenAuthType {
    pub(in crate::connectors::adyen) api_key: Secret<String>,
    pub(in crate::connectors::adyen) merchant_account: Secret<String>,
    #[allow(dead_code)]
    pub(in crate::connectors::adyen) review_key: Option<Secret<String>>,
    #[allow(dead_code)]
    pub(in crate::connectors::adyen) endpoint_prefix: Option<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for AdyenAuthType {
    type Error = IntegrationError;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Adyen {
                api_key,
                merchant_account,
                review_key,
                endpoint_prefix,
                ..
            } => Ok(Self {
                api_key: api_key.to_owned(),
                merchant_account: merchant_account.to_owned(),
                review_key: review_key.to_owned(),
                endpoint_prefix: endpoint_prefix.clone(),
            }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            }),
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(&Card<T>, Option<Secret<String>>)> for AdyenPaymentMethod<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (card, card_holder_name): (&Card<T>, Option<Secret<String>>),
    ) -> Result<Self, Self::Error> {
        // Only set brand for cobadged cards
        let brand = if card.card_number.is_cobadged_card()? {
            // Use the detected card network from the card data
            card.card_network.clone().and_then(get_adyen_card_network)
        } else {
            None
        };

        let adyen_card = AdyenCard {
            number: card.card_number.clone(),
            expiry_month: card.card_exp_month.clone(),
            expiry_year: card.get_expiry_year_4_digit(),
            cvc: Some(card.card_cvc.clone()),
            holder_name: card_holder_name,
            brand,
            network_payment_reference: None,
        };
        Ok(Self::AdyenCard(Box::new(adyen_card)))
    }
}

// Takes the flow-agnostic PaymentFlowData (not a flow-specific RouterDataV2) so both Authorize
// and SetupMandate can share this -- the only field ever read off it is the billing phone number.
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(&WalletData, &PaymentFlowData)> for AdyenPaymentMethod<T>
{
    type Error = Error;
    fn try_from(value: (&WalletData, &PaymentFlowData)) -> Result<Self, Self::Error> {
        let (wallet_data, item) = value;
        match wallet_data {
            WalletData::GooglePay(data) => {
                let google_pay_wallet_data = match &data.tokenization_data {
                    GpayTokenizationData::Decrypted(decrypt_data) => {
                        let expiry_year = decrypt_data
                            .get_four_digit_expiry_year()
                            .change_context(IntegrationError::InvalidDataFormat {
                                field_name: "expiry_year",
                                context: Default::default(),
                            })?;

                        let expiry_month = decrypt_data.get_expiry_month().change_context(
                            IntegrationError::InvalidDataFormat {
                                field_name: "expiry_month",
                                context: Default::default(),
                            },
                        )?;

                        let google_pay_decrypt_data = AdyenGooglePayDecryptData {
                            number: decrypt_data.application_primary_account_number.clone(),
                            expiry_month,
                            expiry_year,
                            brand: GOOGLE_PAY_BRAND.to_string(),
                        };

                        Self::GooglePayDecrypt(Box::new(google_pay_decrypt_data))
                    }
                    GpayTokenizationData::Encrypted(_) => {
                        let gpay_data = AdyenGPay {
                            google_pay_token: Secret::new(
                                data.tokenization_data
                                    .get_encrypted_google_pay_token()
                                    .change_context(IntegrationError::InvalidDataFormat {
                                        field_name: "google_pay_token",
                                        context: Default::default(),
                                    })?,
                            ),
                        };

                        Self::Gpay(Box::new(gpay_data))
                    }
                };

                Ok(google_pay_wallet_data)
            }
            WalletData::ApplePay(data) => {
                let apple_pay_wallet_data = match &data.payment_data {
                    ApplePayPaymentData::Decrypted(decrypt_data) => {
                        let expiry_year_4_digit = decrypt_data.get_four_digit_expiry_year();
                        let exp_month = decrypt_data.get_expiry_month();

                        let apple_pay_decrypt_data = AdyenApplePayDecryptData {
                            number: decrypt_data.application_primary_account_number.clone(),
                            expiry_month: exp_month,
                            expiry_year: expiry_year_4_digit,
                            brand: data.payment_method.network.clone(),
                        };

                        Self::ApplePayDecrypt(Box::new(apple_pay_decrypt_data))
                    }
                    ApplePayPaymentData::Encrypted(encrypted_str) => {
                        let apple_pay_data = AdyenApplePay {
                            apple_pay_token: Secret::new(encrypted_str.clone()),
                        };

                        Self::ApplePay(Box::new(apple_pay_data))
                    }
                };
                Ok(apple_pay_wallet_data)
            }

            WalletData::AliPayRedirect(_) => Ok(Self::AliPay),
            WalletData::AliPayHkRedirect(_) => Ok(Self::AliPayHk),
            WalletData::DanaRedirect { .. } => Ok(Self::Dana),
            WalletData::GcashRedirect(_) => Ok(Self::Gcash(Box::new(GcashData {}))),
            WalletData::GoPayRedirect(_) => Ok(Self::GoPay(Box::new(GoPayData {}))),
            WalletData::KakaoPayRedirect(_) => Ok(Self::Kakaopay(Box::new(KakaoPayData {}))),
            WalletData::MbWayRedirect(_) => Ok(Self::Mbway(Box::new(MbwayData {
                telephone_number: item.get_billing_phone_number()?,
            }))),
            WalletData::MobilePayRedirect(_) => Ok(Self::MobilePay),
            WalletData::MomoRedirect(_) => Ok(Self::Momo(Box::new(MomoData {}))),
            WalletData::TouchNGoRedirect(_) => Ok(Self::TouchNGo(Box::new(TouchNGoData {}))),
            WalletData::WeChatPayRedirect(_) => Ok(Self::WeChatPayWeb),
            WalletData::TwintRedirect { .. } => Ok(Self::Twint),
            WalletData::VippsRedirect { .. } => Ok(Self::Vipps),
            WalletData::SwishQr(_) => Ok(Self::Swish),
            WalletData::PaypalRedirect(_) => Ok(Self::AdyenPaypal),
            WalletData::AmazonPayRedirect(_)
            | WalletData::Paze(_)
            | WalletData::RevolutPay(_)
            | WalletData::SamsungPay(_)
            | WalletData::AliPayQr(_)
            | WalletData::ApplePayRedirect(_)
            | WalletData::ApplePayThirdPartySdk(_)
            | WalletData::GooglePayRedirect(_)
            | WalletData::GooglePayThirdPartySdk(_)
            | WalletData::PaypalSdk(_)
            | WalletData::WeChatPayQr(_)
            | WalletData::CashappQr(_)
            | WalletData::Mifinity(_)
            | WalletData::BluecodeRedirect { .. }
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
            | WalletData::AliPayPlusRedirect {}
            | WalletData::BoostRedirect {}
            | WalletData::PayhereRedirect {}
            | WalletData::QwikcilverWalletDirect(_)
            | WalletData::GrabpayRedirect { .. }
            | WalletData::Skrill(_)
            | WalletData::Neteller(_) => Err(IntegrationError::NotImplemented(
                ("payment_method").into(),
                Default::default(),
            )
            .into()),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum AdyenPaymentResponse {
    Response(Box<AdyenResponse>),
    PresentToShopper(Box<PresentToShopperResponse>),
    QrCodeResponse(Box<QrCodeResponseResponse>),
    RedirectionResponse(Box<RedirectionResponse>),
    RedirectionErrorResponse(Box<RedirectionErrorResponse>),
    WebhookResponse(Box<AdyenWebhookResponse>),
}

pub struct AdyenPaymentsResponseData {
    pub status: AttemptStatus,
    pub error: Option<ErrorResponse>,
    pub payments_response_data: PaymentsResponseData,
    pub txn_amount: Option<MinorUnit>,
    pub connector_response: Option<ConnectorResponseData>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenResponse {
    pub(super) psp_reference: String,
    pub(super) result_code: AdyenStatus,
    pub(super) amount: Option<Amount>,
    pub(super) merchant_reference: String,
    pub(super) refusal_reason: Option<String>,
    pub(super) refusal_reason_code: Option<String>,
    pub(super) additional_data: Option<AdditionalData>,
    pub(super) splits: Option<Vec<AdyenSplitData>>,
    pub(super) store: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RedirectionResponse {
    pub(super) result_code: AdyenStatus,
    pub(super) action: AdyenRedirectAction,
    pub(super) amount: Option<Amount>,
    pub(super) refusal_reason: Option<String>,
    pub(super) refusal_reason_code: Option<String>,
    pub(super) psp_reference: Option<String>,
    pub(super) merchant_reference: Option<String>,
    pub(super) store: Option<String>,
    pub(super) splits: Option<Vec<AdyenSplitData>>,
    pub(super) additional_data: Option<AdditionalData>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenRedirectAction {
    pub(super) payment_method_type: PaymentType,
    pub(super) url: Option<Url>,
    pub(super) method: Option<Method>,
    #[serde(rename = "type")]
    type_of_response: ActionType,
    pub(super) data: Option<std::collections::HashMap<String, String>>,
    payment_data: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenPtsAction {
    pub(super) reference: String,
    pub(super) download_url: Option<Url>,
    pub(super) payment_method_type: PaymentType,
    #[serde(rename = "expiresAt")]
    #[serde(
        default,
        with = "common_utils::custom_serde::iso8601::option_without_timezone"
    )]
    pub(super) expires_at: Option<PrimitiveDateTime>,
    initial_amount: Option<Amount>,
    pass_creation_token: Option<String>,
    total_amount: Option<Amount>,
    #[serde(rename = "type")]
    type_of_response: ActionType,
    pub(super) instructions_url: Option<Url>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenQrCodeAction {
    payment_method_type: PaymentType,
    #[serde(rename = "type")]
    type_of_response: ActionType,
    #[serde(rename = "url")]
    pub(super) qr_code_url: Option<Url>,
    pub(super) qr_code_data: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QrCodeAdditionalData {
    #[serde(rename = "pix.expirationDate")]
    #[serde(default, with = "common_utils::custom_serde::iso8601::option")]
    pub(super) pix_expiration_date: Option<PrimitiveDateTime>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ActionType {
    Redirect,
    Await,
    #[serde(rename = "qrCode")]
    QrCode,
    Voucher,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresentToShopperResponse {
    pub(super) psp_reference: Option<String>,
    pub(super) result_code: AdyenStatus,
    pub(super) action: AdyenPtsAction,
    pub(super) amount: Option<Amount>,
    pub(super) refusal_reason: Option<String>,
    pub(super) refusal_reason_code: Option<String>,
    pub(super) merchant_reference: Option<String>,
    pub(super) store: Option<String>,
    pub(super) splits: Option<Vec<AdyenSplitData>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedirectionErrorResponse {
    pub(super) result_code: AdyenStatus,
    pub(super) refusal_reason: Option<String>,
    pub(super) refusal_reason_code: Option<String>,
    pub(super) psp_reference: Option<String>,
    pub(super) merchant_reference: Option<String>,
    pub(super) additional_data: Option<AdditionalData>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QrCodeResponseResponse {
    pub(super) result_code: AdyenStatus,
    pub(super) action: AdyenQrCodeAction,
    pub(super) amount: Option<Amount>,
    pub(super) refusal_reason: Option<String>,
    pub(super) refusal_reason_code: Option<String>,
    pub(super) psp_reference: Option<String>,
    pub(super) merchant_reference: Option<String>,
    pub(super) store: Option<String>,
    pub(super) additional_data: Option<QrCodeAdditionalData>,
    pub(super) splits: Option<Vec<AdyenSplitData>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum AdyenWebhookStatus {
    Authorised,
    AuthorisationFailed,
    Cancelled,
    CancelFailed,
    Captured,
    CaptureFailed,
    Reversed,
    UnexpectedEvent,
    Expired,
    AdjustedAuthorization,
    AdjustAuthorizationFailed,
    #[serde(other)]
    Unknown,
}

//Creating custom struct which can be consumed in Psync Handler triggered from Webhooks
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenWebhookResponse {
    pub(super) transaction_id: String,
    pub(super) payment_reference: Option<String>,
    pub(super) status: AdyenWebhookStatus,
    pub(super) amount: Option<Amount>,
    pub(super) merchant_reference_id: String,
    pub(super) refusal_reason: Option<String>,
    pub(super) refusal_reason_code: Option<String>,
    event_code: WebhookEventCode,
    #[serde(with = "common_utils::custom_serde::iso8601::option")]
    pub(super) event_date: Option<PrimitiveDateTime>,
    // Raw acquirer refusal code
    pub(super) refusal_code_raw: Option<String>,
    // Raw acquirer refusal reason
    pub(super) refusal_reason_raw: Option<String>,
    pub(super) recurring_detail_reference: Option<Secret<String>>,
    pub(super) recurring_shopper_reference: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum AdyenStatus {
    AuthenticationFinished,
    AuthenticationNotRequired,
    Authorised,
    Cancelled,
    ChallengeShopper,
    Error,
    Pending,
    Received,
    RedirectShopper,
    Refused,
    PresentToShopper,
    #[serde(other)]
    Unknown,
}

#[derive(Default, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureMethod {
    /// Post the payment authorization, the capture will be executed on the full amount immediately
    #[default]
    Automatic,
    /// The capture will happen only if the merchant triggers a Capture API request
    Manual,
    /// The capture will happen only if the merchant triggers a Capture API request
    ManualMultiple,
    /// The capture can be scheduled to automatically get triggered at a specific date & time
    Scheduled,
    /// Handles separate auth and capture sequentially; same as `Automatic` for most connectors.
    SequentialAutomatic,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaymentMethodType {
    Credit,
}

pub trait ForeignTryFrom<F>: Sized {
    type Error;

    fn foreign_try_from(from: F) -> Result<Self, Self::Error>;
}

impl ForeignTryFrom<(bool, AdyenWebhookStatus)> for AttemptStatus {
    type Error = error_stack::Report<ConnectorError>;
    fn foreign_try_from(
        (is_manual_capture, adyen_webhook_status): (bool, AdyenWebhookStatus),
    ) -> Result<Self, Self::Error> {
        match adyen_webhook_status {
            AdyenWebhookStatus::Authorised | AdyenWebhookStatus::AdjustedAuthorization => {
                match is_manual_capture {
                    true => Ok(Self::Authorized),
                    // In case of Automatic capture Authorized is the final status of the payment
                    false => Ok(Self::Charged),
                }
            }
            AdyenWebhookStatus::AuthorisationFailed
            | AdyenWebhookStatus::AdjustAuthorizationFailed => Ok(Self::Failure),
            AdyenWebhookStatus::Cancelled => Ok(Self::Voided),
            AdyenWebhookStatus::CancelFailed => Ok(Self::VoidFailed),
            AdyenWebhookStatus::Captured => Ok(Self::Charged),
            AdyenWebhookStatus::CaptureFailed => Ok(Self::CaptureFailed),
            AdyenWebhookStatus::Expired => Ok(Self::Expired),
            //If Unexpected Event is received, need to understand how it reached this point
            //Webhooks with Payment Events only should try to consume this resource object.
            AdyenWebhookStatus::UnexpectedEvent | AdyenWebhookStatus::Reversed => {
                Err(error_stack::report!(
                    ConnectorError::response_handling_failed_http_status_unknown()
                ))
            }
            AdyenWebhookStatus::Unknown => Ok(Self::Unspecified),
        }
    }
}

// Unified ForeignTryFrom for Authorize and Psync Responses
impl<F, Req, T>
    ForeignTryFrom<(
        ResponseRouterData<AdyenPaymentResponse, AdyenRouterData<Self, T>>,
        Option<common_enums::CaptureMethod>,
        bool, // is_multiple_capture_psync_flow
        Option<common_enums::PaymentMethodType>,
        Option<bool>, // request_incremental_authorization
    )> for RouterDataV2<F, PaymentFlowData, Req, PaymentsResponseData>
where
    F: Clone,
    Req: Clone,
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
{
    type Error = error_stack::Report<ConnectorError>;

    fn foreign_try_from(
        (
            value,
            capture_method,
            is_multiple_capture_psync_flow,
            payment_method_type,
            request_incremental_authorization,
        ): (
            ResponseRouterData<AdyenPaymentResponse, AdyenRouterData<Self, T>>,
            Option<common_enums::CaptureMethod>,
            bool,
            Option<common_enums::PaymentMethodType>,
            Option<bool>,
        ),
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = value;
        let connector = router_data.connector;
        let router_data = router_data.router_data;
        let is_manual_capture = is_manual_capture(capture_method);
        let pmt = payment_method_type;

        let mut adyen_payments_response_data = match response {
            AdyenPaymentResponse::Response(response) => {
                get_adyen_response(*response, is_manual_capture, http_code, pmt)?
            }
            AdyenPaymentResponse::PresentToShopper(response) => {
                get_present_to_shopper_response(*response, is_manual_capture, http_code, pmt)?
            }
            AdyenPaymentResponse::QrCodeResponse(response) => {
                get_qr_code_response(*response, is_manual_capture, http_code, pmt)?
            }
            AdyenPaymentResponse::RedirectionResponse(response) => {
                get_redirection_response(*response, is_manual_capture, http_code, pmt)?
            }
            AdyenPaymentResponse::RedirectionErrorResponse(response) => {
                get_redirection_error_response(*response, is_manual_capture, http_code, pmt)?
            }
            AdyenPaymentResponse::WebhookResponse(response) => get_webhook_response(
                *response,
                is_manual_capture,
                is_multiple_capture_psync_flow,
                http_code,
            )?,
        };

        if let PaymentsResponseData::TransactionResponse {
            incremental_authorization_allowed,
            ..
        } = &mut adyen_payments_response_data.payments_response_data
        {
            *incremental_authorization_allowed = request_incremental_authorization;
        }

        let amount_captured = match adyen_payments_response_data.status {
            AttemptStatus::Charged
            | AttemptStatus::PartialCharged
            | AttemptStatus::PartialChargedAndChargeable => adyen_payments_response_data.txn_amount,
            _ => None,
        }
        .map(|amount| {
            let currency = router_data
                .resource_common_data
                .money
                .as_ref()
                .map(|money| money.currency())
                .unwrap_or_default();

            utils::response_amount_to_money(
                &connector,
                amount,
                currency,
                http_code,
                connector_types::ConnectorEnum::Adyen,
            )
        })
        .transpose()?;

        Ok(Self {
            response: adyen_payments_response_data.error.map_or_else(
                || Ok(adyen_payments_response_data.payments_response_data),
                Err,
            ),
            resource_common_data: PaymentFlowData {
                status: adyen_payments_response_data.status,
                captured_money: amount_captured,
                connector_response: adyen_payments_response_data.connector_response,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}

#[derive(Debug, Deserialize)]
pub struct AdyenTestingData {
    pub(super) holder_name: Option<Secret<String>>,
}

impl TryFrom<SecretSerdeValue> for AdyenTestingData {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(testing_data: SecretSerdeValue) -> Result<Self, Self::Error> {
        let testing_data = testing_data
            .expose()
            .parse_value::<Self>("AdyenTestingData")
            .change_context(IntegrationError::InvalidDataFormat {
                field_name: "connector_metadata.adyen.testing",
                context: Default::default(),
            })?;
        Ok(testing_data)
    }
}

// Triggered in PSync handler of webhook response (parity with Hyperswitch)
impl utils::MultipleCaptureSyncResponse for AdyenWebhookResponse {
    fn get_connector_capture_id(&self) -> String {
        self.transaction_id.clone()
    }

    fn get_capture_attempt_status(&self) -> AttemptStatus {
        match self.status {
            AdyenWebhookStatus::Captured => AttemptStatus::Charged,
            _ => AttemptStatus::CaptureFailed,
        }
    }

    fn is_capture_response(&self) -> bool {
        matches!(
            self.event_code,
            WebhookEventCode::Capture | WebhookEventCode::CaptureFailed
        )
    }

    fn get_connector_reference_id(&self) -> Option<String> {
        Some(self.merchant_reference_id.clone())
    }

    fn get_amount_captured(
        &self,
    ) -> Result<Option<MinorUnit>, error_stack::Report<common_utils::errors::ParsingError>> {
        Ok(self.amount.clone().map(|amount| amount.value))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WaitScreenData {
    pub(super) display_from_timestamp: i128,
    pub(super) display_to_timestamp: Option<i128>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenErrorResponse {
    pub status: i32,
    pub error_code: String,
    /// Optional because adyen omits it on some gateway errors, and returns `title`
    /// instead on others. Hyperswitch models both as optional and falls back
    /// `message` -> `title` -> placeholder; requiring either here would fail the whole
    /// parse on bodies hyperswitch handles.
    pub message: Option<String>,
    pub title: Option<String>,
    pub error_type: Option<String>,
    pub psp_reference: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, strum::Display, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
pub enum WebhookEventCode {
    Authorisation,
    AuthorisationAdjustment,
    Cancellation,
    Capture,
    CaptureFailed,
    Refund,
    RefundFailed,
    RefundReversed,
    CancelOrRefund,
    NotificationOfChargeback,
    Chargeback,
    ChargebackReversed,
    SecondChargeback,
    PrearbitrationWon,
    PrearbitrationLost,
    RequestForInformation,
    NotificationOfFraud,
    InformationSupplied,
    PrearbitrationOpen,
    PrearbitrationAccepted,
    PrearbitrationDeclined,
    PrearbitrationIssuerWithdrawn,
    SchemeArbitration,
    SchemeArbitrationWon,
    SchemeArbitrationLost,
    DisputeDefensePeriodEnded,
    IssuerResponseTimeframeExpired,
    IssuerComments,
    OfferClosed,
    RecurringContract,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Deserialize)]
pub enum DisputeStatus {
    Undefended,
    Pending,
    Lost,
    Accepted,
    Won,
    Responded,
    Expired,
    Unresponded,
    #[serde(other)]
    Unknown,
}

pub(super) type RecurringDetails = (Option<AdyenRecurringModel>, Option<bool>, Option<String>);

#[derive(Default, Debug, Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DisputeServiceResult {
    pub(super) error_message: Option<String>,
    pub(super) success: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AdyenPlatformChargeBackBehaviour {
    #[serde(alias = "deduct_from_liable_account")]
    DeductFromLiableAccount,
    #[serde(alias = "deduct_from_one_balance_account")]
    DeductFromOneBalanceAccount,
    #[serde(alias = "deduct_according_to_split_ratio")]
    DeductAccordingToSplitRatio,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenPlatformChargeBackLogicMetadata {
    pub behavior: Option<AdyenPlatformChargeBackBehaviour>,
    #[serde(alias = "target_account")]
    pub target_account: Option<Secret<String>>,
    #[serde(alias = "cost_allocation_account")]
    pub cost_allocation_account: Option<Secret<String>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AdyenMetadata {
    #[serde(alias = "device_fingerprint")]
    pub device_fingerprint: Option<Secret<String>>,
    pub store: Option<String>,
    #[serde(alias = "platform_chargeback_logic")]
    pub platform_chargeback_logic: Option<AdyenPlatformChargeBackLogicMetadata>,
    #[serde(alias = "capture_delay_hours")]
    pub capture_delay_hours: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AdyenConnectorMetadataObject {
    pub endpoint_prefix: Option<String>,
}

impl TryFrom<&Option<SecretSerdeValue>> for AdyenConnectorMetadataObject {
    type Error = Error;
    fn try_from(meta_data: &Option<SecretSerdeValue>) -> Result<Self, Self::Error> {
        match meta_data {
            Some(metadata) => to_connector_meta_from_secret::<Self>(Some(metadata.clone()))
                .change_context(IntegrationError::InvalidConnectorConfig {
                    config: "metadata",
                    context: Default::default(),
                }),
            None => Ok(Self::default()),
        }
    }
}

impl AdditionalData {
    // Split merchant advice code into at most 2 parts and get the first part and trim spaces,
    // Return the first part as a String.
    pub fn extract_network_advice_code(&self) -> Option<String> {
        self.merchant_advice_code.as_ref().and_then(|code| {
            let mut parts = code.splitn(2, ':');
            let first_part = parts.next()?.trim();
            // Ensure there is a second part (meaning ':' was present).
            parts.next()?;
            Some(first_part.to_string())
        })
    }
}
