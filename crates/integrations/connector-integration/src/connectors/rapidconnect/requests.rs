//! Rapid Connect request wire types. Fields follow the gmfV15.04 XSD element order.

use common_enums::Currency;
use hyperswitch_masking::Secret;
use serde::Serialize;
use serde_with::skip_serializing_none;

use super::responses::CvvResult;

pub(super) const XML_DECLARATION: &str = r#"<?xml version="1.0" encoding="UTF-8"?>"#;
pub(super) const GMF_NAMESPACE: &str = "com/fiserv/Merchant/gmfV15.04";

// ===== Datawire envelope =====

pub(super) const DATAWIRE_NAMESPACE: &str = "http://securetransport.dw/rcservice/xml";
pub(super) const DATAWIRE_VERSION: &str = "3";
// Seconds Datawire waits for Rapid Connect; allowed range 15-35 in production.
pub(super) const DATAWIRE_CLIENT_TIMEOUT_SECS: &str = "30";
// Datawire Parameter Guidelines: App and ServiceID are hard-coded.
pub(super) const DATAWIRE_APP: &str = "RAPIDCONNECTSRS";
pub(super) const DATAWIRE_SERVICE_ID: &str = "160";
pub(super) const DATAWIRE_PAYLOAD_ENCODING: &str = "cdata";

#[derive(Debug, Serialize)]
#[serde(rename = "Request")]
pub struct DatawireRequest {
    #[serde(rename = "@Version")]
    pub version: &'static str,
    #[serde(rename = "@ClientTimeout")]
    pub client_timeout: &'static str,
    #[serde(rename = "@xmlns")]
    pub xmlns: &'static str,
    #[serde(rename = "ReqClientID")]
    pub client_id: DatawireClientId,
    #[serde(rename = "Transaction")]
    pub transaction: DatawireTransaction,
}

#[derive(Debug, Serialize)]
pub struct DatawireClientId {
    #[serde(rename = "DID")]
    pub datawire_id: Secret<String>,
    #[serde(rename = "App")]
    pub app: &'static str,
    /// `{GroupID}{MID}|{TID padded to 8}`.
    #[serde(rename = "Auth")]
    pub auth: Secret<String>,
    /// `0{STAN}V{TPPID}`.
    #[serde(rename = "ClientRef")]
    pub client_ref: Secret<String>,
}

#[derive(Debug, Serialize)]
pub struct DatawireTransaction {
    #[serde(rename = "ServiceID")]
    pub service_id: &'static str,
    #[serde(rename = "Payload")]
    pub payload: DatawirePayload,
}

#[derive(Debug, Serialize)]
pub struct DatawirePayload {
    #[serde(rename = "@Encoding")]
    pub encoding: &'static str,
    /// The rendered GMF document; holds card data.
    #[serde(rename = "$text")]
    pub gmf: Secret<String>,
}

// ===== GMF credit request =====

#[derive(Debug, Serialize)]
#[serde(rename = "GMF")]
pub struct GmfCreditRequest {
    #[serde(rename = "@xmlns")]
    pub xmlns: &'static str,
    #[serde(rename = "CreditRequest")]
    pub credit_request: CreditRequest,
}

#[skip_serializing_none]
#[derive(Debug, Serialize)]
pub struct CreditRequest {
    #[serde(rename = "CommonGrp")]
    pub common: CommonGroup,
    #[serde(rename = "BillPayGrp")]
    pub bill_payment: Option<BillPaymentGroup>,
    #[serde(rename = "AltMerchNameAndAddrGrp")]
    pub merchant_override: Option<MerchantOverrideGroup>,
    #[serde(rename = "CardGrp")]
    pub card: CardGroup,
    #[serde(rename = "AddtlAmtGrp", skip_serializing_if = "Vec::is_empty")]
    pub additional_amounts: Vec<AdditionalAmountGroup>,
    #[serde(rename = "TknGrp")]
    pub token: Option<TokenGroup>,
    #[serde(rename = "EcommGrp")]
    pub ecommerce: EcommerceGroup,
    #[serde(rename = "SecrTxnGrp")]
    pub secure_transaction: Option<SecureTransactionGroup>,
    #[serde(rename = "$value")]
    pub brand: Option<BrandGroup>,
    #[serde(rename = "CustInfoGrp")]
    pub customer_info: Option<CustomerInfoGroup>,
    #[serde(rename = "OrigAuthGrp")]
    pub original_authorization: Option<OriginalAuthorizationGroup>,
}

// ===== GMF reversal request =====

#[derive(Debug, Serialize)]
#[serde(rename = "GMF")]
pub struct GmfReversalRequest {
    #[serde(rename = "@xmlns")]
    pub xmlns: &'static str,
    #[serde(rename = "ReversalRequest")]
    pub reversal_request: ReversalRequest,
}

/// Void/Full Reversal; groups in VoidTOReversalRequestDetails order.
#[skip_serializing_none]
#[derive(Debug, Serialize)]
pub struct ReversalRequest {
    #[serde(rename = "CommonGrp")]
    pub common: CommonGroup,
    #[serde(rename = "BillPayGrp")]
    pub bill_payment: Option<BillPaymentGroup>,
    #[serde(rename = "AltMerchNameAndAddrGrp")]
    pub merchant_override: Option<MerchantOverrideGroup>,
    #[serde(rename = "CardGrp")]
    pub card: CardGroup,
    #[serde(rename = "AddtlAmtGrp")]
    pub additional_amounts: Vec<AdditionalAmountGroup>,
    #[serde(rename = "EcommGrp")]
    pub ecommerce: EcommerceGroup,
    #[serde(rename = "SecrTxnGrp")]
    pub secure_transaction: Option<SecureTransactionGroup>,
    #[serde(rename = "$value")]
    pub brand: Option<BrandGroup>,
    #[serde(rename = "OrigAuthGrp")]
    pub original_authorization: OriginalAuthorizationGroup,
}

#[derive(Debug, Serialize)]
pub struct AdditionalAmountGroup {
    #[serde(rename = "AddAmt")]
    pub amount: String,
    #[serde(
        rename = "AddAmtCrncy",
        serialize_with = "crate::utils::serialize_currency_as_iso4217_numeric"
    )]
    pub currency: Currency,
    #[serde(rename = "AddAmtType")]
    pub amount_type: AdditionalAmountType,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub enum AdditionalAmountType {
    FirstAuthAmt,
    TotalAuthAmt,
}

/// A value we chose, or one Fiserv returned that follow-ups must repeat as is.
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum WireValue<T> {
    Sent(T),
    Returned(String),
}

#[skip_serializing_none]
#[derive(Debug, Serialize)]
pub struct CommonGroup {
    #[serde(rename = "PymtType")]
    pub payment_type: PaymentType,
    #[serde(rename = "ReversalInd")]
    pub reversal_indicator: Option<ReversalIndicator>,
    #[serde(rename = "TxnType")]
    pub transaction_type: TransactionType,
    #[serde(rename = "LocalDateTime")]
    pub local_date_time: String,
    #[serde(rename = "TrnmsnDateTime")]
    pub transmission_date_time: String,
    #[serde(rename = "STAN")]
    pub stan: String,
    #[serde(rename = "RefNum")]
    pub reference_number: String,
    #[serde(rename = "OrderNum")]
    pub order_number: String,
    #[serde(rename = "TPPID")]
    pub tpp_id: Secret<String>,
    #[serde(rename = "TermID")]
    pub terminal_id: Secret<String>,
    #[serde(rename = "MerchID")]
    pub merchant_id: Secret<String>,
    #[serde(rename = "MerchCatCode")]
    pub merchant_category_code: Option<String>,
    #[serde(rename = "POSEntryMode")]
    pub pos_entry_mode: PosEntryMode,
    #[serde(rename = "POSCondCode")]
    pub pos_condition_code: PosConditionCode,
    #[serde(rename = "TermCatCode")]
    pub terminal_category: TerminalCategory,
    #[serde(rename = "TermEntryCapablt")]
    pub terminal_entry_capability: TerminalEntryCapability,
    #[serde(rename = "TxnAmt")]
    pub amount: String,
    #[serde(
        rename = "TxnCrncy",
        serialize_with = "crate::utils::serialize_currency_as_iso4217_numeric"
    )]
    pub currency: Currency,
    #[serde(rename = "TermLocInd")]
    pub terminal_location: TerminalLocation,
    #[serde(rename = "CardCaptCap")]
    pub card_capture_capability: CardCaptureCapability,
    #[serde(rename = "GroupID")]
    pub group_id: Secret<String>,
    #[serde(rename = "DigWltInd")]
    pub digital_wallet_indicator: Option<DigitalWalletIndicator>,
    #[serde(rename = "DigWltProgType")]
    pub digital_wallet_program: Option<DigitalWalletProgram>,
    #[serde(rename = "TranInit")]
    pub transaction_initiation: Option<TransactionInitiation>,
    #[serde(rename = "RefundType")]
    pub refund_type: Option<RefundType>,
    #[serde(rename = "TxnLinkID")]
    pub transaction_link_id: Option<String>,
}

/// UMF 11.1.1: bill payment or merchant-initiated payment type.
#[derive(Debug, Serialize)]
pub struct BillPaymentGroup {
    #[serde(rename = "BillPymtTxnInd")]
    pub indicator: BillPaymentIndicator,
}

/// Soft descriptor: per-transaction override of Fiserv's merchant record.
#[skip_serializing_none]
#[derive(Debug, Serialize)]
pub struct MerchantOverrideGroup {
    #[serde(rename = "MerchName")]
    pub name: Option<String>,
    #[serde(rename = "MerchAddr")]
    pub street_address: Option<Secret<String>>,
    #[serde(rename = "MerchCity")]
    pub city: Option<String>,
    #[serde(rename = "MerchState")]
    pub state: Option<String>,
    #[serde(rename = "MerchPostalCode")]
    pub postal_code: Option<String>,
}

#[skip_serializing_none]
#[derive(Debug, Serialize)]
pub struct CardGroup {
    #[serde(rename = "AcctNum")]
    pub account_number: Option<Secret<String>>,
    /// YYYYMM.
    #[serde(rename = "CardExpiryDate")]
    pub expiry_date: Option<Secret<String>>,
    #[serde(rename = "CardType")]
    pub card_type: CardType,
    /// The Authorization's AVS result, repeated on a Completion (UMF 3.2.4).
    #[serde(rename = "AVSResultCode")]
    pub avs_result: Option<String>,
    #[serde(rename = "CCVInd")]
    pub cvv_indicator: Option<CvvIndicator>,
    #[serde(rename = "CCVData")]
    pub cvv: Option<Secret<String>>,
    /// The Authorization's CCV result, repeated on a Completion (UMF 3.2.7).
    #[serde(rename = "CCVResultCode")]
    pub cvv_result: Option<CvvResult>,
}

#[derive(Debug, Serialize)]
pub struct TokenGroup {
    /// Amex wallet cryptogram.
    #[serde(rename = "TknBlkA")]
    pub token_block_a: Secret<String>,
}

#[skip_serializing_none]
#[derive(Debug, Serialize)]
pub struct EcommerceGroup {
    /// UMF 19.1.1: not permitted on a Visa Recurring or Installment bill payment.
    #[serde(rename = "EcommTxnInd")]
    pub transaction_indicator: Option<WireValue<EcommerceIndicator>>,
    #[serde(rename = "CustSvcPhoneNumber")]
    pub customer_service_phone_number: Option<Secret<String>>,
    #[serde(rename = "EcommURL")]
    pub website_url: Option<String>,
}

/// Payment token and 3DS cryptograms; each network uses its own fields (XSD order).
#[skip_serializing_none]
#[derive(Debug, Default, Serialize)]
pub struct SecureTransactionGroup {
    /// Visa CAVV, or a Visa token cryptogram without 3DS.
    #[serde(rename = "VisaSecrTxnAD")]
    pub visa_cryptogram: Option<Secret<String>>,
    /// Amex SafeKey AEVV.
    #[serde(rename = "AmexSecrAD")]
    pub amex_cryptogram: Option<Secret<String>>,
    #[serde(rename = "UCAFCollectInd")]
    pub ucaf_collection: Option<WireValue<UcafCollection>>,
    /// Mastercard Identity Check AAV.
    #[serde(rename = "MCSecrAD")]
    pub mastercard_cryptogram: Option<Secret<String>>,
    #[serde(rename = "DiscAuthType")]
    pub discover_authentication_type: Option<DiscoverAuthenticationType>,
    /// Discover CAVV, or a Discover token cryptogram without 3DS.
    #[serde(rename = "DiscSecData")]
    pub discover_cryptogram: Option<Secret<String>>,
    /// Payment token cryptogram (TAVV/DSRP): Mastercard always, Visa and Discover with 3DS.
    #[serde(rename = "TknAVD")]
    pub token_cryptogram: Option<Secret<String>>,
    #[serde(rename = "ProgramProtocol")]
    pub program_protocol: Option<ProgramProtocol>,
    #[serde(rename = "DirServerTransID")]
    pub directory_server_transaction_id: Option<String>,
}

/// UMF 19.2.14: the Mastercard EMV 3-D Secure version.
#[derive(Debug, Clone, Copy, Serialize)]
pub enum ProgramProtocol {
    /// 3DS 1.0 or EMV 3DS 2.1.
    #[serde(rename = "1")]
    Version2_1,
    #[serde(rename = "2")]
    Version2_2,
    #[serde(rename = "3")]
    Version2_3,
    #[serde(rename = "4")]
    Version2_4,
    #[serde(rename = "5")]
    Version2_5,
    #[serde(rename = "6")]
    Version2_6,
    #[serde(rename = "7")]
    Version2_7,
    #[serde(rename = "8")]
    Version2_8,
    #[serde(rename = "9")]
    Version2_9,
}

/// XSD choice: at most one card-brand group per request.
#[derive(Debug, Serialize)]
pub enum BrandGroup {
    #[serde(rename = "VisaGrp")]
    Visa(VisaGroup),
    #[serde(rename = "MCGrp")]
    Mastercard(MastercardGroup),
    #[serde(rename = "DSGrp")]
    Discover(DiscoverGroup),
    #[serde(rename = "AmexGrp")]
    Amex(AmexGroup),
}

#[skip_serializing_none]
#[derive(Debug, Default, Serialize)]
pub struct VisaGroup {
    #[serde(rename = "ACI")]
    pub aci: Option<WireValue<VisaAci>>,
    #[serde(rename = "MrktSpecificDataInd")]
    pub market_data: Option<MarketSpecificData>,
    #[serde(rename = "CardLevelResult")]
    pub card_level_result: Option<String>,
    #[serde(rename = "TransID")]
    pub transaction_id: Option<String>,
    #[serde(rename = "VisaAuthInd")]
    pub auth_indicator: Option<VisaAuthIndicator>,
    #[serde(rename = "StoredCredInd")]
    pub stored_credential: Option<StoredCredential>,
    #[serde(rename = "CofSchedInd")]
    pub card_on_file_schedule: Option<CardOnFileSchedule>,
}

#[skip_serializing_none]
#[derive(Debug, Default, Serialize)]
pub struct MastercardGroup {
    #[serde(rename = "BanknetData")]
    pub banknet_data: Option<String>,
    #[serde(rename = "MCMSDI")]
    pub market_data: Option<MarketSpecificData>,
    #[serde(rename = "MCPOSData")]
    pub pos_data: Option<String>,
    #[serde(rename = "MCACI")]
    pub aci: Option<IncrementalAci>,
    /// UMF 15.1.9: zero-filled with MCACI I.
    #[serde(rename = "MCAddData")]
    pub additional_data: Option<String>,
    #[serde(rename = "FinAuthInd")]
    pub final_auth_indicator: Option<MastercardFinalAuth>,
    #[serde(rename = "MCAuthInd")]
    pub auth_indicator: Option<MastercardAuthIndicator>,
    #[serde(rename = "StoredCredenInd")]
    pub stored_credential: Option<StoredCredential>,
    #[serde(rename = "CofSchdInd")]
    pub card_on_file_schedule: Option<CardOnFileSchedule>,
    #[serde(rename = "CITMITFrameInd")]
    pub cit_mit_framework: Option<CitMitFramework>,
}

#[skip_serializing_none]
#[derive(Debug, Default, Serialize)]
pub struct DiscoverGroup {
    #[serde(rename = "DiscProcCode")]
    pub processing_code: Option<String>,
    #[serde(rename = "DiscPOSEntry")]
    pub pos_entry_mode: Option<String>,
    #[serde(rename = "DiscRespCode")]
    pub response_code: Option<String>,
    #[serde(rename = "DiscPOSData")]
    pub pos_data: Option<String>,
    #[serde(rename = "DiscTransQualifier")]
    pub transaction_qualifier: Option<String>,
    #[serde(rename = "DiscNRID")]
    pub network_reference_id: Option<String>,
    #[serde(rename = "DiscAuthInd")]
    pub auth_indicator: Option<DiscoverAuthIndicator>,
    #[serde(rename = "DiscACI")]
    pub aci: Option<IncrementalAci>,
    #[serde(rename = "StoredCrdnInd")]
    pub stored_credential: Option<StoredCredential>,
    #[serde(rename = "CofSchInd")]
    pub card_on_file_schedule: Option<CardOnFileSchedule>,
}

#[skip_serializing_none]
#[derive(Debug, Default, Serialize)]
pub struct AmexGroup {
    #[serde(rename = "AmExPOSData")]
    pub pos_data: Option<String>,
    #[serde(rename = "AmExTranID")]
    pub transaction_id: Option<String>,
    #[serde(rename = "AmexAuthInd")]
    pub auth_indicator: Option<AmexAuthIndicator>,
    #[serde(rename = "StoredCrdInd")]
    pub stored_credential: Option<StoredCredential>,
    #[serde(rename = "AmexACI")]
    pub aci: Option<IncrementalAci>,
}

/// AVS data (both fields or neither) and, for name matching, the cardholder name in XSD order.
#[skip_serializing_none]
#[derive(Debug, Serialize)]
pub struct CustomerInfoGroup {
    #[serde(rename = "AVSBillingAddr")]
    pub billing_address: Secret<String>,
    #[serde(rename = "AVSBillingPostalCode")]
    pub billing_postal_code: Secret<String>,
    #[serde(rename = "CHFirstNm")]
    pub first_name: Option<Secret<String>>,
    #[serde(rename = "CHLastNm")]
    pub last_name: Option<Secret<String>>,
    #[serde(rename = "CHMidNm")]
    pub middle_name: Option<Secret<String>>,
}

impl BrandGroup {
    /// An empty brand group is left out of the message.
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Visa(group) => matches!(
                group,
                VisaGroup {
                    aci: None,
                    market_data: None,
                    card_level_result: None,
                    transaction_id: None,
                    auth_indicator: None,
                    stored_credential: None,
                    card_on_file_schedule: None,
                }
            ),
            Self::Mastercard(group) => matches!(
                group,
                MastercardGroup {
                    banknet_data: None,
                    market_data: None,
                    pos_data: None,
                    aci: None,
                    additional_data: None,
                    final_auth_indicator: None,
                    auth_indicator: None,
                    stored_credential: None,
                    card_on_file_schedule: None,
                    cit_mit_framework: None,
                }
            ),
            Self::Discover(group) => matches!(
                group,
                DiscoverGroup {
                    processing_code: None,
                    pos_entry_mode: None,
                    response_code: None,
                    pos_data: None,
                    transaction_qualifier: None,
                    network_reference_id: None,
                    auth_indicator: None,
                    aci: None,
                    stored_credential: None,
                    card_on_file_schedule: None,
                }
            ),
            Self::Amex(group) => matches!(
                group,
                AmexGroup {
                    pos_data: None,
                    transaction_id: None,
                    auth_indicator: None,
                    stored_credential: None,
                    aci: None,
                }
            ),
        }
    }
}

/// The Authorization a follow-up refers to (UMF 7.1).
#[skip_serializing_none]
#[derive(Debug, Serialize)]
pub struct OriginalAuthorizationGroup {
    #[serde(rename = "OrigAuthID")]
    pub auth_id: Option<String>,
    /// Not on an incremental authorization (staging RE008), which sends only OrigSTAN.
    #[serde(rename = "OrigLocalDateTime")]
    pub local_date_time: Option<String>,
    #[serde(rename = "OrigTranDateTime")]
    pub transmission_date_time: Option<String>,
    #[serde(rename = "OrigSTAN")]
    pub stan: String,
    #[serde(rename = "OrigRespCode")]
    pub response_code: Option<String>,
}

// ===== Wire values =====

#[derive(Debug, Clone, Copy, Serialize)]
pub enum PaymentType {
    Credit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum TransactionType {
    /// Authorization only; captured later with a Completion.
    Authorization,
    /// Authorization and capture in one message.
    Sale,
    /// Captures an approved Authorization.
    Completion,
    /// A $0 check that the card is active (UMF 3.1.3).
    Verification,
    /// A standalone credit to the card.
    Refund,
}

/// UMF 3.1.40: Online authorizes the refund with the issuer.
#[derive(Debug, Clone, Copy, Serialize)]
pub enum RefundType {
    Online,
}

/// UMF 3.1.2: why a message is reversed.
#[derive(Debug, Clone, Copy, Serialize)]
pub enum ReversalIndicator {
    Void,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub enum CardType {
    Visa,
    MasterCard,
    Amex,
    Discover,
    Diners,
    #[serde(rename = "JCB")]
    Jcb,
}

/// Entry mode (2 digits) + PIN capability (1 digit, 0 = unspecified).
#[derive(Debug, Clone, Copy, Serialize)]
pub enum PosEntryMode {
    #[serde(rename = "010")]
    ManualKeyEntry,
    #[serde(rename = "080")]
    AmexDigitalWallet,
    #[serde(rename = "820")]
    DiscoverInApp,
    /// Stored credential used by the merchant.
    #[serde(rename = "100")]
    CredentialOnFile,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub enum PosConditionCode {
    #[serde(rename = "59")]
    Ecommerce,
    /// UMF 3.1.15: cardholder not present, merchant-initiated.
    #[serde(rename = "04")]
    CardholderNotPresent,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub enum TerminalCategory {
    #[serde(rename = "00")]
    Unspecified,
    #[serde(rename = "07")]
    EcommerceCustomerPresent,
    #[serde(rename = "09")]
    MobilePos,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub enum TerminalEntryCapability {
    #[serde(rename = "01")]
    TerminalNotUsed,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub enum TerminalLocation {
    #[serde(rename = "1")]
    OffPremises,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub enum CardCaptureCapability {
    #[serde(rename = "0")]
    NoCaptureCapability,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub enum DigitalWalletIndicator {
    #[serde(rename = "Passthru")]
    PassThrough,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub enum DigitalWalletProgram {
    ApplePay,
    #[serde(rename = "AndroidPay")]
    GooglePay,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub enum CvvIndicator {
    #[serde(rename = "Prvded")]
    Provided,
}

#[derive(Debug, Clone, Copy, Serialize, serde::Deserialize)]
pub enum EcommerceIndicator {
    /// Fully authenticated, or an in-app wallet payment with ECI 05.
    #[serde(rename = "01")]
    Secure,
    /// Merchant attempted 3DS (issuer or cardholder not participating).
    #[serde(rename = "02")]
    Attempted,
    #[serde(rename = "03")]
    ChannelEncrypted,
    /// UMF 19.1.1: digital wallet carrying Token Block A, which every Amex wallet sends.
    #[serde(rename = "05")]
    AmexDigitalWallet,
    /// UMF 19.1.1: Mastercard Digital Enablement Service; Apple Pay and Google Pay Mastercard tokens are MDES tokens.
    #[serde(rename = "07")]
    MastercardDigitalEnablement,
}

#[derive(Debug, Clone, Copy, Serialize, serde::Deserialize)]
pub enum UcafCollection {
    /// Attempted AAV.
    #[serde(rename = "1")]
    Attempted,
    #[serde(rename = "2")]
    FullyAuthenticated,
    /// UMF 19.2.7: required on a payment token merchant-initiated payment.
    #[serde(rename = "8")]
    MerchantInitiated,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub enum TransactionInitiation {
    Customer,
    Merchant,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub enum StoredCredential {
    /// The credential is stored now.
    Initial,
    /// A credential stored earlier is used.
    Subsequent,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub enum CardOnFileSchedule {
    Scheduled,
    Unscheduled,
}

/// Mastercard CIT/MIT framework value.
#[derive(Debug, Clone, Copy, Serialize)]
pub enum CitMitFramework {
    /// Customer-initiated, credential stored for future use.
    #[serde(rename = "C101")]
    CredentialOnFileSetup,
    #[serde(rename = "M101")]
    UnscheduledCredentialOnFile,
    #[serde(rename = "M102")]
    StandingOrder,
    #[serde(rename = "M103")]
    Subscription,
    #[serde(rename = "M104")]
    Installment,
}

/// UMF 11.1.1 value set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum BillPaymentIndicator {
    /// Visa only.
    Single,
    Recurring,
    Installment,
}

/// Visa MrktSpecificDataInd and Mastercard MCMSDI.
#[derive(Debug, Clone, Copy, Serialize)]
pub enum MarketSpecificData {
    BillPayment,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub enum MastercardAuthIndicator {
    #[serde(rename = "CrdOnFile")]
    CardOnFile,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub enum DiscoverAuthenticationType {
    #[serde(rename = "1")]
    InAppCryptogram,
    /// Discover ProtectBuy (3DS).
    #[serde(rename = "2")]
    ProtectBuy,
    /// ProtectBuy CAVV in DiscSecData plus a token cryptogram in TknAVD.
    #[serde(rename = "4")]
    MultiForm,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub enum VisaAci {
    /// The normal value for ecommerce Auth/Sale, and the one in the Fiserv samples.
    #[serde(rename = "Y")]
    RequestsCps,
    #[serde(rename = "I")]
    Incremental,
}

/// UMF 15.1.8, 16.1.12, 17.1.7: marks an incremental authorization and the messages after it.
#[derive(Debug, Clone, Copy, Serialize)]
pub enum IncrementalAci {
    #[serde(rename = "I")]
    Incremental,
}

#[derive(Debug, Clone, Copy, Serialize, serde::Deserialize)]
pub enum MastercardFinalAuth {
    #[serde(rename = "0")]
    PreAuthorization,
    #[serde(rename = "1")]
    Final,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub enum VisaAuthIndicator {
    #[serde(rename = "CrdOnFile")]
    CardOnFile,
    /// The final amount is not known yet; incremental authorizations may follow.
    #[serde(rename = "EstAuth")]
    EstimatedAuthorization,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub enum AmexAuthIndicator {
    #[serde(rename = "CrdOnFile")]
    CardOnFile,
    #[serde(rename = "EstAuth")]
    EstimatedAuthorization,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub enum DiscoverAuthIndicator {
    #[serde(rename = "CrdOnFile")]
    CardOnFile,
    /// Discover's estimated authorization (staging rejects it on a Sale, RE3988).
    #[serde(rename = "PreAuth")]
    PreAuthorization,
}
