use super::*;

// ============================================================================
// AUTHENTICATION
// ============================================================================

/// AsiaPay credentials, read out of the flat `ConnectorSpecificConfig::Asiapay`
/// variant. `merchant_id` signs/identifies every payment call; `login_id` +
/// `password` are for the Merchant API (Refund/Query); `secure_hash_secret`
/// never leaves the server.
#[derive(Debug, Clone)]
pub struct AsiapayAuthType {
    pub merchant_id: Secret<String>,
    pub login_id: Secret<String>,
    pub password: Secret<String>,
    pub secure_hash_secret: Secret<String>,
    pub secure_hash_algorithm: AsiapaySecureHashAlgorithm,
}

fn missing_secure_hash_algorithm() -> IntegrationError {
    IntegrationError::MissingRequiredField {
        field_name: "secure_hash_algorithm",
        context: IntegrationErrorContext {
            additional_context: Some(
                "asiapay: secure_hash_algorithm must match the merchant panel setting; \
                 missing or UNSPECIFIED values are not inferred"
                    .to_string(),
            ),
            suggested_action: Some(
                "Set secure_hash_algorithm explicitly to SHA1 or SHA256.".to_string(),
            ),
            doc_url: None,
        },
    }
}

/// Lowercase hex digest of the signing string, using the validated domain enum.
pub(super) fn secure_hash_digest(
    secure_hash_algorithm: AsiapaySecureHashAlgorithm,
    input: &str,
) -> Result<String, error_stack::Report<IntegrationError>> {
    use sha2::Digest;
    match secure_hash_algorithm {
        AsiapaySecureHashAlgorithm::Sha1 => Ok(hex::encode(sha1::Sha1::digest(input.as_bytes()))),
        AsiapaySecureHashAlgorithm::Sha256 => {
            Ok(hex::encode(sha2::Sha256::digest(input.as_bytes())))
        }
    }
}

// Auth is read from `ConnectorSpecificConfig`, NOT from a `connector_auth_type`
// field on RouterDataV2 - that field was deleted from RouterDataV2.
impl TryFrom<&ConnectorSpecificConfig> for AsiapayAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Asiapay {
                merchant_id,
                login_id,
                password,
                secure_hash_secret,
                secure_hash_algorithm,
                ..
            } => Ok(Self {
                merchant_id: merchant_id.to_owned(),
                login_id: login_id.to_owned(),
                password: password.to_owned(),
                secure_hash_secret: secure_hash_secret.to_owned(),
                secure_hash_algorithm: secure_hash_algorithm
                    .as_ref()
                    .copied()
                    .ok_or_else(missing_secure_hash_algorithm)?,
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "asiapay: expected ConnectorSpecificConfig::Asiapay".to_string(),
                        ),
                        suggested_action: Some(
                            "Provide merchant_id, login_id, password, secure_hash_secret, and secure_hash_algorithm."
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                }
            )),
        }
    }
}

// ===== ERROR RESPONSE =====
// AsiaPay's in-band error/result payload. Bodies are URL-encoded
// (`application/x-www-form-urlencoded`) with OPTIONAL keys: `errMsg`, `prc`,
// `src`, `successcode` / `resultCode` / `orderStatus`. Every field is `Option`
// on purpose: an error body that omits a key must still deserialize. The
// NO_ERROR_CODE / NO_ERROR_MESSAGE sentinels are applied at the call site in
// the connector's `build_error_response` - never `.unwrap_or_default()`,
// which turns a missing code into an empty string indistinguishable from a
// real empty code.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AsiapayErrorResponse {
    #[serde(rename = "errMsg")]
    pub err_msg: Option<String>,
    pub prc: Option<String>,
    pub src: Option<String>,
    pub successcode: Option<String>,
    #[serde(rename = "resultCode")]
    pub result_code: Option<String>,
    #[serde(rename = "orderStatus")]
    pub order_status: Option<String>,
}

// ============================================================================
// SECURE HASH (SHA-256)
// ============================================================================

/// Sign an AsiaPay DPC payment request.
///
/// Signing string (docs, "Transaction Security by Secure Hash"):
/// `merchantId|orderRef|currCode|amount|payType|<Secure Hash Secret>`, where
/// `amount` is the raw major-unit string exactly as sent on the wire.
///
/// The digest function comes from the `secure_hash_algorithm` credential
/// (`AsiapaySecureHashAlgorithm`): the merchant's Secure Hash setting in the
/// AsiaPay admin panel must match it. AsiaPay's docs default to **SHA-1** —
/// their worked example is `56100908|1280204670187|344|10|N|<secret>`
/// → `13068c0ef09139ea711d36bde16785a2d30b9a30` — and support SHA-256 as the
/// alternative. Output is lowercase hex in both cases.
pub fn sign_payment_request(
    merchant_id: &str,
    order_ref: &str,
    curr_code: &str,
    amount: &str,
    pay_type: &str,
    secure_hash_secret: &str,
    secure_hash_algorithm: AsiapaySecureHashAlgorithm,
) -> Result<String, error_stack::Report<IntegrationError>> {
    let signing_string =
        format!("{merchant_id}|{order_ref}|{curr_code}|{amount}|{pay_type}|{secure_hash_secret}");
    secure_hash_digest(secure_hash_algorithm, &signing_string)
}

// ============================================================================
// SHARED WIRE RESULT CODE (Data Feed/webhook)
// ============================================================================

/// AsiaPay `successcode` (payment status classification, vendor docs):
/// `0` = succeeded, `1` = failure, `2` = pending.
/// `#[serde(other)]` keeps an unrecognised value parseable — it lands in
/// `Other` instead of failing the whole response/payload. Mapping sites keep
/// unknown and missing codes non-terminal rather than inferring failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AsiapaySuccessCode {
    #[serde(rename = "0")]
    Succeeded,
    #[serde(rename = "1")]
    Failed,
    #[serde(rename = "2")]
    Pending,
    #[serde(other)]
    Other,
}

impl AsiapaySuccessCode {
    /// Parse a wire `successcode` string for surfaces that carry the code
    /// inside a raw string container, notably the webhook body (kept raw
    /// because the exact bytes are re-signed for `secureHash` verification).
    /// Unrecognised values map to `Other`, matching `#[serde(other)]`.
    pub fn from_wire(code: &str) -> Self {
        match code {
            "0" => Self::Succeeded,
            "1" => Self::Failed,
            "2" => Self::Pending,
            _ => Self::Other,
        }
    }
}

/// Parse AsiaPay's echoed `Amt` (major-unit string, e.g. `"80.00"`) back into
/// `Money` via the connector's own StringMajorUnit converter (inverse
/// direction).
pub(super) fn parse_echoed_money(
    amt: &StringMajorUnit,
    currency: Currency,
    http_code: u16,
) -> Result<Money, error_stack::Report<ConnectorError>> {
    let amt_string = amt.get_amount_as_string();
    AsiapayAmountConvertor::convert_back(amt.clone(), currency).map_err(|conversion_error| {
        error_stack::report!(ConnectorError::response_handling_failed_with_context(
            http_code,
            Some(format!(
                "asiapay: could not convert echoed Amt `{amt_string}` ({conversion_error:?})"
            )),
        ))
    })
}

pub(super) fn parse_echoed_amount(
    amt: &StringMajorUnit,
    currency: Currency,
    http_code: u16,
) -> Result<MinorUnit, error_stack::Report<ConnectorError>> {
    parse_echoed_money(amt, currency, http_code).map(|money| money.amount())
}

/// AsiaPay `actionType`: the operation a Merchant API (`orderApi.jsp`) call
/// performs. serde renames match the wire values exactly.
#[derive(Debug, Clone, Copy, Serialize)]
pub enum AsiapayActionType {
    #[serde(rename = "Query")]
    Query,
    #[serde(rename = "RequestRefund")]
    RequestRefund,
}

/// `errMsg` value AsiaPay attaches to a SUCCESSFUL Query response. Any other
/// message — and any message on a response whose `orderStatus` says Rejected —
/// is an in-band failure (the endpoint always answers HTTP 200).
/// The Merchant API Query answers HTTP 200 even for found orders; its
/// success sentinel text varies by merchant block/brand: DPC sandbox
/// (observed live) replies `Query Successfully`, the DPC/EOC block uses
/// `EOC Query Successfully`. Both are success — anything else is an in-band
/// error (order not found, bad credentials, ...).
pub(super) const ASIAPAY_QUERY_SUCCESS_MESSAGES: &[&str] =
    &["Query Successfully", "EOC Query Successfully"];
pub(super) const ASIAPAY_EMPTY_SYNC_RESPONSE_MESSAGE: &str =
    "AsiaPay returned an empty sync response";

pub(super) fn is_query_err_msg(err_msg: Option<&str>) -> bool {
    err_msg.is_some_and(|err_msg| {
        let err_msg = err_msg.trim();
        !ASIAPAY_QUERY_SUCCESS_MESSAGES.contains(&err_msg)
    })
}

/// Message for a payment/refund the connector reports as `Rejected` via a
/// SUCCESSFUL Merchant API Query. On that path `errMsg` carries the Query
/// operation's own outcome — the success sentinel `Query Successfully` /
/// `EOC Query Successfully` — which describes the query, never the payment,
/// and must not surface as the payment/refund error message. Keep the raw
/// `prc`/`src` codes in the message instead, so the downstream status-map
/// key stays a code pair rather than free text. Also used by
/// `build_error_response` when a transport error body carries the code pair
/// but no `errMsg`.
pub fn failed_with_codes_message(prc: Option<&str>, src: Option<&str>) -> String {
    format!(
        "AsiaPay failed with prc: {}, src: {}",
        prc.unwrap_or("unknown"),
        src.unwrap_or("unknown"),
    )
}

/// AsiaPay `orderStatus` wire values (payment status classification, Appendix A
/// of the integration guide). `#[serde(other)]` keeps an unrecognised value
/// parseable — it lands in `Unknown` instead of failing the whole response,
/// and the mapping below funnels it to the non-terminal `Pending`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum AsiapayOrderStatus {
    Accepted,
    Captured,
    ChargeBack,
    PartialChargeBack,
    #[serde(rename = "Accepted_Adj")]
    AcceptedAdj,
    Authorized,
    #[serde(rename = "Authorized_Adj")]
    AuthorizedAdj,
    Pending,
    #[serde(rename = "Pending_feedback")]
    PendingFeedback,
    Capturing,
    Voiding,
    RequestRefund,
    RequestPartialRefund,
    #[serde(rename = "Pending_3D")]
    Pending3d,
    Voided,
    #[serde(rename = "Reversal-Auth")]
    ReversalAuth,
    Refunded,
    PartialRefunded,
    Rejected,
    #[serde(other)]
    Unknown,
}

impl From<AsiapayOrderStatus> for AttemptStatus {
    fn from(status: AsiapayOrderStatus) -> Self {
        // Exhaustive on purpose — no `_ =>` arm. A new variant on
        // AsiapayOrderStatus must break compilation here, not be silently
        // funnelled into a catch-all.
        match status {
            // A requested or completed refund changes the refund object, not
            // the completed charge. PSync reports the payment; RSync/Refund
            // track the refund's pending or successful operation separately.
            AsiapayOrderStatus::Accepted
            | AsiapayOrderStatus::Captured
            | AsiapayOrderStatus::AcceptedAdj
            | AsiapayOrderStatus::RequestRefund
            | AsiapayOrderStatus::RequestPartialRefund
            | AsiapayOrderStatus::Refunded
            | AsiapayOrderStatus::PartialRefunded => Self::Charged,
            AsiapayOrderStatus::Authorized => Self::Authorized,
            // Vendor Appendix A: Authorized_Adj means the transaction was
            // partially captured, so the charge is only partially complete.
            AsiapayOrderStatus::AuthorizedAdj => Self::PartialCharged,
            AsiapayOrderStatus::Pending
            | AsiapayOrderStatus::PendingFeedback
            | AsiapayOrderStatus::Capturing
            | AsiapayOrderStatus::Voiding
            // A dispute is not a refund or partial capture. Preserve the
            // existing nonterminal payment behavior until disputes are supported.
            | AsiapayOrderStatus::ChargeBack
            | AsiapayOrderStatus::PartialChargeBack
            // Pending-safe: an unrecognised status is not proof of failure.
            | AsiapayOrderStatus::Unknown => Self::Pending,
            AsiapayOrderStatus::Pending3d => Self::AuthenticationPending,
            AsiapayOrderStatus::Voided | AsiapayOrderStatus::ReversalAuth => Self::Voided,
            AsiapayOrderStatus::Rejected => Self::Failure,
        }
    }
}

/// Refund-context mapping of AsiaPay's `orderStatus`. Reuses the shared
/// `AsiapayOrderStatus` wire enum; per the tech spec, a RequestRefund response
/// normally echoes `RequestRefund` / `RequestPartialRefund` — the refund is
/// ACCEPTED and settles asynchronously (RSync observes the terminal state) —
/// while a synchronously settled refund echoes `Refunded` / `PartialRefunded` /
/// `Accepted_Adj` (a completed transaction partially refunded). A present
/// nonzero `resultCode`, or a missing result code, cannot establish success
/// from an apparently successful orderStatus. A present failure keeps
/// non-terminal error handling except for an explicit Rejected status.
/// Exhaustive on purpose — no `_` arm — so a new `AsiapayOrderStatus` variant
/// breaks compilation here rather than being silently misclassified.
pub(super) fn map_refund_status(
    status: AsiapayOrderStatus,
    success_unconfirmed: bool,
) -> RefundStatus {
    if success_unconfirmed && !matches!(status, AsiapayOrderStatus::Rejected) {
        return RefundStatus::Pending;
    }

    match status {
        // Refund settled synchronously. Accepted_Adj denotes a completed
        // transaction partially refunded, not a partial capture.
        AsiapayOrderStatus::Refunded
        | AsiapayOrderStatus::PartialRefunded
        | AsiapayOrderStatus::AcceptedAdj => RefundStatus::Success,
        // Preserve the existing reversal-style refund behavior, supported by a
        // prior live observation of resultCode=0 + Voided. The official
        // RequestRefund examples do not establish that case, and Reversal-Auth
        // can arise from cancellation or failed payment. These terminal refund
        // mappings remain connector-local assumptions needing provider evidence.
        AsiapayOrderStatus::Voided | AsiapayOrderStatus::ReversalAuth => RefundStatus::Success,
        // Refund accepted by the gateway, settling asynchronously — the normal
        // success outcome of `actionType=RequestRefund`.
        AsiapayOrderStatus::RequestRefund | AsiapayOrderStatus::RequestPartialRefund => {
            RefundStatus::Pending
        }
        // The connector itself reports the refund rejected: a terminal,
        // refund-specific failure.
        AsiapayOrderStatus::Rejected => RefundStatus::Failure,
        // Payment-side states a Refund response is not expected to echo, and
        // any unrecognised value: the refund is not proven accepted, but not
        // proven failed either — stay non-terminal; RSync reconciles.
        AsiapayOrderStatus::Accepted
        | AsiapayOrderStatus::Captured
        | AsiapayOrderStatus::Authorized
        | AsiapayOrderStatus::AuthorizedAdj
        | AsiapayOrderStatus::Pending
        | AsiapayOrderStatus::PendingFeedback
        | AsiapayOrderStatus::Capturing
        | AsiapayOrderStatus::Voiding
        | AsiapayOrderStatus::Pending3d
        | AsiapayOrderStatus::ChargeBack
        | AsiapayOrderStatus::PartialChargeBack
        | AsiapayOrderStatus::Unknown => RefundStatus::Pending,
    }
}
