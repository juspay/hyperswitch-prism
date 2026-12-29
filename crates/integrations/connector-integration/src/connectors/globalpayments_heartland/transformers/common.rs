use super::*;

// =============================================================================
// PINNED CONSTANTS
// =============================================================================

/// Sent on every verified pre-flight call. Optional per the Portico guide, pinned here so
/// the wire format matches exactly what was verified.
const DEVELOPER_ID: &str = "002914";
/// Ditto — pinned alongside `DeveloperID`.
const VERSION_NBR: &str = "3333";

/// `Ver1.0/Header/GatewayRspCode` value meaning "the gateway accepted the request".
const GATEWAY_RSP_CODE_SUCCESS: &str = "0";
/// Issuer `RspCode` for an approval (`RspText = APPROVAL`).
pub(super) const ISSUER_RSP_CODE_APPROVAL: &str = "00";
/// Issuer `RspCode` returned by `CreditAccountVerify` (`RspText = CARD OK`). Out of scope
/// here, but treated as an approval so a stray `85` is never read as a decline.
pub(super) const ISSUER_RSP_CODE_CARD_OK: &str = "85";

/// `ReportTxnDetail` `Data/TxnStatus` for an approved / active transaction.
pub(super) const TXN_STATUS_ACTIVE: &str = "A";

/// `ReportTxnDetail` `Data/TxnStatus` for a transaction that has been reversed — i.e. voided.
///
/// This is reported on the **original** transaction (the `CreditAuth` / `CreditSale` that was
/// voided), alongside a non-zero `Data/ReversalAmtInfo`. Verified live: `200139845260`
/// (voided `CreditSale`) and `200139841418` (voided `CreditAuth`) both report `R`, while
/// `200139837897` (an auth that was captured, not voided) still reports `A`.
pub(super) const TXN_STATUS_REVERSED: &str = "R";
pub(super) const SERVICE_NAME_CREDIT_RETURN: &str = "CreditReturn";

pub(super) const NO_ERROR_CODE: &str = "NO_ERROR_CODE";
pub(super) const NO_ERROR_MESSAGE: &str = "NO_ERROR_MESSAGE";

// =============================================================================
// AUTH
// =============================================================================

/// Portico credentials.
///
/// The `SecretAPIKey` is **not** an HTTP header: it is written into the SOAP body at
/// `Ver1.0/Header/SecretAPIKey`. `ConnectorCommon::get_auth_header` therefore returns an
/// empty vector and this type is threaded into every request transformer instead.
#[derive(Debug, Clone)]
pub struct GlobalpaymentsHeartlandAuthType {
    pub secret_api_key: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for GlobalpaymentsHeartlandAuthType {
    type Error = Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::GlobalpaymentsHeartland { api_key, .. } => Ok(Self {
                secret_api_key: api_key.to_owned(),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: IntegrationErrorContext::default(),
                }
            )),
        }
    }
}

// =============================================================================
// SOAP ENVELOPE
// =============================================================================

/// `Ver1.0/Header` on a **request**.
#[derive(Debug, Clone, Serialize)]
#[serde(rename = "Header")]
pub struct GlobalpaymentsHeartlandRequestHeader {
    #[serde(rename = "SecretAPIKey")]
    pub secret_api_key: Secret<String>,
    #[serde(rename = "DeveloperID")]
    pub developer_id: &'static str,
    #[serde(rename = "VersionNbr")]
    pub version_nbr: &'static str,
}

impl GlobalpaymentsHeartlandRequestHeader {
    pub(super) fn new(secret_api_key: Secret<String>) -> Self {
        Self {
            secret_api_key,
            developer_id: DEVELOPER_ID,
            version_nbr: VERSION_NBR,
        }
    }
}

// =============================================================================
// RESPONSE ENVELOPE
// =============================================================================
//
// `preprocess_response_bytes` strips the `soap:` prefix and the namespace declarations
// before these structs see the body, so the root element is a bare `<Envelope>`. quick-xml
// ignores the root element name and binds the root's children onto the struct fields.

/// `Ver1.0/Header` on a **response**. Present on every reply, including gateway-level
/// rejections, which carry nothing else.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct GlobalpaymentsHeartlandResponseHeader {
    /// The id of **this** transaction. For an authorization it is the payment's
    /// `connector_transaction_id`; for a capture/void it is the follow-up leg's own id;
    /// for a refund it is the `connector_refund_id`.
    #[serde(rename = "GatewayTxnId")]
    pub gateway_txn_id: Option<String>,
    /// `0` = accepted. Anything else = rejected, and there is no `<Transaction>` element.
    #[serde(rename = "GatewayRspCode")]
    pub gateway_rsp_code: Option<String>,
    #[serde(rename = "GatewayRspMsg")]
    pub gateway_rsp_msg: Option<String>,
}

impl GlobalpaymentsHeartlandResponseHeader {
    pub(super) fn is_gateway_accepted(&self) -> bool {
        self.gateway_rsp_code.as_deref() == Some(GATEWAY_RSP_CODE_SUCCESS)
    }

    pub(super) fn error_code(&self) -> String {
        self.gateway_rsp_code
            .clone()
            .unwrap_or_else(|| NO_ERROR_CODE.to_string())
    }

    pub(super) fn error_message(&self) -> String {
        self.gateway_rsp_msg
            .clone()
            .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string())
    }
}

/// `Ver1.0` on a response.
///
/// `transaction` **must** stay `Option`: a gateway-level rejection (`GatewayRspCode != 0`)
/// omits the element entirely, and a required field there would turn every readable
/// gateway error into an opaque deserialization failure.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GlobalpaymentsHeartlandVer<TXN> {
    #[serde(rename = "Header")]
    pub header: GlobalpaymentsHeartlandResponseHeader,
    #[serde(rename = "Transaction")]
    pub transaction: Option<TXN>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GlobalpaymentsHeartlandPosResponse<TXN> {
    #[serde(rename = "Ver1.0")]
    pub ver: GlobalpaymentsHeartlandVer<TXN>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GlobalpaymentsHeartlandBody<TXN> {
    #[serde(rename = "PosResponse")]
    pub pos_response: GlobalpaymentsHeartlandPosResponse<TXN>,
}

/// Full `<Envelope>` for a response that carries a `<Transaction>` payload.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GlobalpaymentsHeartlandEnvelope<TXN> {
    #[serde(rename = "Body")]
    pub body: GlobalpaymentsHeartlandBody<TXN>,
}

impl<TXN> GlobalpaymentsHeartlandEnvelope<TXN> {
    pub(super) fn header(&self) -> &GlobalpaymentsHeartlandResponseHeader {
        &self.body.pos_response.ver.header
    }

    pub(super) fn transaction(&self) -> Option<&TXN> {
        self.body.pos_response.ver.transaction.as_ref()
    }
}

// -----------------------------------------------------------------------------
// Header-only envelope — capture / void / refund
// -----------------------------------------------------------------------------
//
// `CreditAddToBatch`, `CreditVoid` and `CreditReturn` all answer with an **empty**
// element (`<CreditAddToBatch />`). There is no `RspCode` inside them, so there is
// nothing to bind: the `<Transaction>` element is simply not modelled and quick-xml skips
// it as an unknown child. Success is `Header/GatewayRspCode == 0`, and nothing else.

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GlobalpaymentsHeartlandAckVer {
    #[serde(rename = "Header")]
    pub header: GlobalpaymentsHeartlandResponseHeader,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GlobalpaymentsHeartlandAckPosResponse {
    #[serde(rename = "Ver1.0")]
    pub ver: GlobalpaymentsHeartlandAckVer,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GlobalpaymentsHeartlandAckBody {
    #[serde(rename = "PosResponse")]
    pub pos_response: GlobalpaymentsHeartlandAckPosResponse,
}

/// `<Envelope>` for the three flows whose transaction element is empty.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GlobalpaymentsHeartlandAckEnvelope {
    #[serde(rename = "Body")]
    pub body: GlobalpaymentsHeartlandAckBody,
}

impl GlobalpaymentsHeartlandAckEnvelope {
    pub(super) fn header(&self) -> &GlobalpaymentsHeartlandResponseHeader {
        &self.body.pos_response.ver.header
    }
}

// =============================================================================
// REPORT TXN DETAIL — shared by PSync and RSync
// =============================================================================

#[derive(Debug, Clone, Serialize)]
#[serde(rename = "ReportTxnDetail")]
pub struct GlobalpaymentsHeartlandReportTxnDetail {
    #[serde(rename = "TxnId")]
    pub txn_id: String,
}

/// `ReportTxnDetail/Data`. Amounts are major-unit decimal strings and are **negative for
/// a return** (`-5.00`), so they are parsed as `String`, never as an unsigned type.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct GlobalpaymentsHeartlandReportData {
    /// `A` is the only value observed live.
    #[serde(rename = "TxnStatus")]
    pub txn_status: Option<String>,
    /// Issuer result — **empty for a `CreditReturn`**, which is not a failure.
    #[serde(rename = "RspCode")]
    pub rsp_code: Option<String>,
    #[serde(rename = "RspText")]
    pub rsp_text: Option<String>,
    #[serde(rename = "Amt")]
    pub amt: Option<String>,
    #[serde(rename = "AuthAmt")]
    pub auth_amt: Option<String>,
    #[serde(rename = "SettlementAmt")]
    pub settlement_amt: Option<String>,
    #[serde(rename = "AuthCode")]
    pub auth_code: Option<String>,
    /// `S` = sale, `R` = return.
    #[serde(rename = "SaleReturnInd")]
    pub sale_return_ind: Option<String>,
    #[serde(rename = "ReturnAmtInfo")]
    pub return_amt_info: Option<String>,
    #[serde(rename = "ReversalAmtInfo")]
    pub reversal_amt_info: Option<String>,
    #[serde(rename = "MaskedCardNbr")]
    pub masked_card_nbr: Option<String>,
    #[serde(rename = "CardType")]
    pub card_type: Option<String>,
    #[serde(rename = "RefNbr")]
    pub ref_nbr: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct GlobalpaymentsHeartlandReportBody {
    #[serde(rename = "GatewayTxnId")]
    pub gateway_txn_id: Option<String>,
    /// `CreditAuth` | `CreditSale` | `CreditReturn` | `CreditVoid`.
    #[serde(rename = "ServiceName")]
    pub service_name: Option<String>,
    /// `0` for a fresh transaction; the parent id for a `CreditReturn`.
    #[serde(rename = "OriginalGatewayTxnId")]
    pub original_gateway_txn_id: Option<String>,
    #[serde(rename = "GatewayRspCode")]
    pub gateway_rsp_code: Option<String>,
    #[serde(rename = "GatewayRspMsg")]
    pub gateway_rsp_msg: Option<String>,
    #[serde(rename = "Data")]
    pub data: Option<GlobalpaymentsHeartlandReportData>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct GlobalpaymentsHeartlandReportTransaction {
    #[serde(rename = "ReportTxnDetail")]
    pub report_txn_detail: Option<GlobalpaymentsHeartlandReportBody>,
}
