//! Rapid Connect response wire types. Only fields Prism consumes are read: the echoed
//! card number and the original request a reject echoes back are never deserialized.

use std::borrow::Cow;

use common_utils::types::StringMinorUnit;
use serde::{Deserialize, Deserializer, Serialize};

/// Wire enum for a code list, keeping any value outside the spec verbatim.
macro_rules! wire_code_enum {
    (
        $(#[$meta:meta])*
        $name:ident { $($(#[$variant_meta:meta])* $variant:ident => $code:literal,)+ }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(from = "String", into = "String")]
        pub enum $name {
            $($(#[$variant_meta])* $variant,)+
            /// A value the spec does not list, kept as received.
            Unrecognized(String),
        }

        impl From<String> for $name {
            fn from(code: String) -> Self {
                match code.as_str() {
                    $($code => Self::$variant,)+
                    _ => Self::Unrecognized(code),
                }
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                match value {
                    $($name::$variant => $code.to_string(),)+
                    $name::Unrecognized(code) => code,
                }
            }
        }
    };
}

// ===== Datawire envelope =====

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename = "Response", rename_all = "PascalCase")]
pub struct DatawireResponse {
    pub status: DatawireStatus,
    #[serde(rename = "TransactionResponse")]
    pub transaction: Option<DatawireTransactionResponse>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DatawireStatus {
    #[serde(rename = "@StatusCode")]
    pub code: DatawireStatusCode,
    #[serde(rename = "$text")]
    pub message: Option<String>,
}

wire_code_enum!(
    /// Whether Datawire delivered the request; any other status means it did not.
    DatawireStatusCode {
        Delivered => "OK",
    }
);

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct DatawireTransactionResponse {
    pub return_code: DatawireReturnCode,
    pub payload: Option<GmfPayload>,
}

wire_code_enum!(
    /// Datawire Error Management table (Secure Transport guide).
    DatawireReturnCode {
        Success => "000",
        InvalidSession => "006",
        HostBusy => "200",
        HostConnectError => "202",
        HostDrop => "203",
        HostCommunicationError => "204",
        NoResponse => "205",
        HostSendError => "206",
        NetworkTimeout => "405",
        NetworkError => "505",
        NetworkErrorLegacy => "008",
    }
);

impl DatawireReturnCode {
    pub fn description(&self) -> &str {
        match self {
            Self::Success => "Success",
            Self::InvalidSession => "Invalid session",
            Self::HostBusy => "Host busy",
            Self::HostConnectError => "Host connect error",
            Self::HostDrop => "Host drop",
            Self::HostCommunicationError => "Host communication error",
            Self::NoResponse => "No response from host",
            Self::HostSendError => "Host send error",
            Self::NetworkTimeout => "Datawire network timeout",
            Self::NetworkError | Self::NetworkErrorLegacy => "Network error",
            Self::Unrecognized(_) => "Unrecognized Datawire return code",
        }
    }
}

/// The GMF document carried in the Payload CDATA.
#[derive(Debug, Serialize)]
#[serde(transparent)]
pub struct GmfPayload(pub GmfResponse);

impl<'de> Deserialize<'de> for GmfPayload {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let payload = RawPayload::deserialize(deserializer)?;
        quick_xml::de::from_str(&without_rejected_request_echo(&payload.text))
            .map(Self)
            .map_err(serde::de::Error::custom)
    }
}

/// Payload text before parsing; dropped right after.
#[derive(Deserialize)]
struct RawPayload {
    #[serde(rename = "$text", default)]
    text: String,
}

const REJECT_RESPONSE_START: &str = "<RejectResponse>";
const ECHO_START: &str = "<![CDATA[";
const REJECT_RESPONSE_END: &str = "</RejectResponse></GMF>";

/// A RejectResponse echoes our request (expiry, CVV) after RespGrp in a nested CDATA;
/// cut it off so it is never parsed, stored or logged. Other responses are left as they are.
pub(super) fn without_rejected_request_echo(payload: &str) -> Cow<'_, str> {
    let echo_start = payload
        .find(REJECT_RESPONSE_START)
        .and_then(|reject_start| {
            payload[reject_start..]
                .find(ECHO_START)
                .map(|echo| reject_start + echo)
        });
    match echo_start {
        Some(echo_start) => Cow::Owned(format!("{}{REJECT_RESPONSE_END}", &payload[..echo_start])),
        None => Cow::Borrowed(payload),
    }
}

// ===== GMF =====

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename = "GMF")]
pub struct GmfResponse {
    #[serde(rename = "$value")]
    pub message: GmfMessage,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum GmfMessage {
    #[serde(rename = "CreditResponse")]
    Credit(Box<CreditResponse>),
    /// Answer to a Void/Full Reversal; same groups as a CreditResponse.
    #[serde(rename = "ReversalResponse")]
    Reversal(Box<CreditResponse>),
    /// Fiserv rejected the request before processing it.
    #[serde(rename = "RejectResponse")]
    Reject(RejectResponse),
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CreditResponse {
    #[serde(rename = "CommonGrp")]
    pub common: Option<CommonResponseGroup>,
    #[serde(rename = "BillPayGrp")]
    pub bill_payment: Option<BillPaymentResponseGroup>,
    #[serde(rename = "CardGrp")]
    pub card: Option<CardResponseGroup>,
    #[serde(rename = "EcommGrp")]
    pub ecommerce: Option<EcommerceResponseGroup>,
    #[serde(rename = "SecrTxnGrp")]
    pub secure_transaction: Option<SecureTransactionResponseGroup>,
    #[serde(rename = "VisaGrp")]
    pub visa: Option<VisaResponseGroup>,
    #[serde(rename = "MCGrp")]
    pub mastercard: Option<MastercardResponseGroup>,
    #[serde(rename = "DSGrp")]
    pub discover: Option<DiscoverResponseGroup>,
    #[serde(rename = "AmexGrp")]
    pub amex: Option<AmexResponseGroup>,
    #[serde(rename = "RespGrp")]
    pub response: Option<ResponseGroup>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RejectResponse {
    #[serde(rename = "RespGrp")]
    pub response: Option<ResponseGroup>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct CommonResponseGroup {
    #[serde(rename = "STAN")]
    pub stan: Option<String>,
    pub local_date_time: Option<String>,
    #[serde(rename = "TrnmsnDateTime")]
    pub transmission_date_time: Option<String>,
    /// Approved amount; lower than requested on a partial approval.
    #[serde(rename = "TxnAmt")]
    pub amount: Option<StringMinorUnit>,
    /// ISO 4217 numeric code.
    #[serde(rename = "TxnCrncy")]
    pub currency: Option<String>,
    /// Mastercard transaction link id, repeated on follow-ups (UMF 3.1.69).
    #[serde(rename = "TxnLinkID")]
    pub transaction_link_id: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct BillPaymentResponseGroup {
    #[serde(rename = "MerchAdviceCode")]
    pub merchant_advice_code: Option<String>,
}

/// Card group without AcctNum: the echoed card number is never read.
#[derive(Debug, Serialize, Deserialize)]
pub struct CardResponseGroup {
    #[serde(rename = "AVSResultCode")]
    pub avs_result: Option<String>,
    #[serde(rename = "CCVResultCode")]
    pub cvv_result: Option<CvvResult>,
}

/// Fiserv may change the indicator we sent; follow-ups repeat the returned one (UMF 19.1.1).
#[derive(Debug, Serialize, Deserialize)]
pub struct EcommerceResponseGroup {
    #[serde(rename = "EcommTxnInd")]
    pub transaction_indicator: Option<String>,
}

/// Mastercard may change the UCAF indicator we sent (UMF 19.2.7).
#[derive(Debug, Serialize, Deserialize)]
pub struct SecureTransactionResponseGroup {
    #[serde(rename = "UCAFCollectInd")]
    pub ucaf_collection: Option<String>,
}

wire_code_enum!(
    /// UMF 3.2.7 CCV Result Code.
    CvvResult {
        Match => "Match",
        NoMatch => "NoMtch",
        NotProcessed => "NotPrc",
        NotProvided => "NotPrv",
        IssuerNotParticipating => "NotPrt",
        Unknown => "Unknwn",
        MatchedButSuspicious => "Susp",
    }
);

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct VisaResponseGroup {
    #[serde(rename = "ACI")]
    pub aci: Option<String>,
    pub card_level_result: Option<String>,
    /// Network transaction id, kept exactly as returned (it may end in spaces).
    #[serde(rename = "TransID")]
    pub transaction_id: Option<String>,
    #[serde(rename = "AcctFundingSrc")]
    pub funding_source: Option<VisaFundingSource>,
    #[serde(rename = "AppProdPlatCode")]
    pub product_platform: Option<VisaProductPlatform>,
    #[serde(rename = "AppCHIDMethod")]
    pub cardholder_id_method: Option<VisaCardholderIdMethod>,
}

wire_code_enum!(
    /// UMF 13.1.18.
    VisaProductPlatform {
        Business => "BZ",
        Consumer => "CN",
        Commercial => "CO",
        Government => "GV",
        Payouts => "PO",
    }
);

wire_code_enum!(
    /// UMF 13.1.19.
    VisaCardholderIdMethod {
        NotSpecified => "0",
        Signature => "1",
        OnlinePin => "2",
        UnattendedNoPinPad => "3",
        MailTelephoneEcommerce => "4",
    }
);

wire_code_enum!(
    /// UMF 13.1.17.
    VisaFundingSource {
        Credit => "Credit",
        Debit => "Debit",
        Prepaid => "Prepaid",
        Charge => "Charge",
        DeferredDebit => "DfDebit",
    }
);

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct MastercardResponseGroup {
    /// Network transaction id.
    pub banknet_data: Option<String>,
    #[serde(rename = "MCPOSData")]
    pub pos_data: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DiscoverResponseGroup {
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
    /// Network transaction id.
    #[serde(rename = "DiscNRID")]
    pub network_reference_id: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AmexResponseGroup {
    #[serde(rename = "AmExPOSData")]
    pub pos_data: Option<String>,
    /// Network transaction id.
    #[serde(rename = "AmExTranID")]
    pub transaction_id: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct ResponseGroup {
    #[serde(rename = "RespCode")]
    pub response_code: Option<ResponseCode>,
    #[serde(rename = "AuthID")]
    pub auth_id: Option<String>,
    #[serde(rename = "AddtlRespData")]
    pub additional_response_data: Option<String>,
    #[serde(rename = "AthNtwkID")]
    pub network_id: Option<String>,
    #[serde(rename = "AthNtwkNm")]
    pub network_name: Option<String>,
    pub error_data: Option<String>,
    pub category_code: Option<VisaDeclineCategory>,
}

wire_code_enum!(
    /// UMF Appendix A response codes Prism treats specially; every other code is a decline.
    ResponseCode {
        Approved => "000",
        PartiallyApproved => "002",
        ApprovedVip => "003",
        /// UMF 23.1: an approval, but only on a $0 Verification or an Online Refund.
        NoReasonToDecline => "785",
        /// UMF 23.1: still being processed, so the outcome is unknown.
        RequestInProgress => "923",
        /// UMF 25.2: needs a timeout reversal, so the outcome is unknown.
        IssuerTimedOut => "911",
    }
);

wire_code_enum!(
    /// UMF 5.1.14 Category Code of a Visa decline.
    VisaDeclineCategory {
        IssuerNeverApproves => "1",
        IssuerCannotApproveNow => "2",
        RevalidatePaymentData => "3",
    }
);

impl VisaDeclineCategory {
    pub fn description(&self) -> &str {
        match self {
            Self::IssuerNeverApproves => "Issuer never approves",
            Self::IssuerCannotApproveNow => "Issuer cannot approve at this time",
            Self::RevalidatePaymentData => "Data quality/revalidate payment information",
            Self::Unrecognized(code) => code,
        }
    }
}
