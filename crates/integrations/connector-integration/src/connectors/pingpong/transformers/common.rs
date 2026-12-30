//! Shared PingPong Checkout v4 plumbing: credentials, the signed request/response
//! envelope, the SHA-256 signature, and the status vocabulary every flow reuses.
//!
//! Wire contract: `grace/rulesbook/codegen/references/pingpong/technical_specification.md`.
//!
//! This file contains the integration's one novel algorithm — the signature.
//! Known-answer vectors live in the connector’s tests.rs.

use common_utils::errors::CustomResult;
use domain_types::{
    errors::{
        ConnectorError, IntegrationError, IntegrationErrorContext,
        ResponseTransformationErrorContext,
    },
    router_data::ConnectorSpecificConfig,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

// =============================================================================
// CREDENTIALS
// =============================================================================

/// PingPong credentials. Auth is a signed envelope (SignatureKey), never an
/// Authorization header. The salt is a signing prefix only and must never be
/// logged or sent.
#[derive(Debug, Clone)]
pub struct PingpongAuthType {
    pub acc_id: Secret<String>,
    pub client_id: Secret<String>,
    pub secret_salt: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for PingpongAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Pingpong {
                acc_id,
                client_id,
                secret_salt,
                ..
            } => Ok(Self {
                acc_id: acc_id.to_owned(),
                client_id: client_id.to_owned(),
                secret_salt: secret_salt.to_owned(),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: IntegrationErrorContext {
                        additional_context: Some("PingPong requires the Pingpong connector configuration with acc_id, client_id, and secret_salt.".to_string()),
                        suggested_action: Some("Provide Pingpong acc_id, client_id, and secret_salt in connector configuration.".to_string()),
                        doc_url: Some("https://acquirer-api-docs-v4-en.pingpongx.com/en/notes/checkout/api/uniformly/".to_string()),
                    },
                }
            )),
        }
    }
}

// =============================================================================
// SIGNATURE
// =============================================================================
//
// signType = "SHA256", version = "1.0".
//
// This is `SHA256(salt + canonicalString)`, NOT HMAC. Verified against the
// vendor's own signing script and the documented algorithm:
//
//   1. Serialize `bizContent` as a COMPACT JSON string (no spaces). The exact
//      same bytes are used for signing and for transmission.
//   2. Drop `sign` from the signed input.
//   3. Skip outer values that are null or blank after stringification
//      (never emit the literal text `null`).
//   4. Sort remaining keys by ASCII order.
//   5. Join `key=value` pairs with `&`.
//   6. Prefix the secret salt, SHA-256 over UTF-8, uppercase hex.

/// `signType` value sent on every request.
pub(crate) const SIGN_TYPE_SHA256: &str = "SHA256";

/// Envelope `version` value sent on every request.
pub(crate) const ENVELOPE_VERSION: &str = "1.0";

/// Outer response codes documented by PingPong plus the `002000` code that only
/// appears in live sandbox traffic. `002000` is a successful *initiation* with
/// a non-terminal inner `status`, not an error — it is the normal shape for
/// wallet redirect/QR and 3DS card payments.
pub(crate) mod response_code {
    /// Transaction succeeded (request accepted).
    pub(crate) const SUCCESS: &str = "000000";
    /// Successful request — used by the query endpoints.
    pub(crate) const QUERY_OK: &str = "001000";
    /// Transaction processing — request accepted, inner status non-terminal.
    /// Not documented in the API reference; observed in sandbox.
    pub(crate) const PROCESSING: &str = "002000";
    /// Generic internal gateway error. Not matched explicitly — `is_accepted_api_code`
    /// treats every non-accepted code as a failure — but the value is documented here so
    /// it stays searchable and in sync with the vendor reference.
    #[cfg(test)]
    pub(crate) const INTERNAL_ERROR: &str = "500000";
    /// No available payment channel. See `INTERNAL_ERROR` for why it is not matched.
    #[cfg(test)]
    pub(crate) const NO_PAYMENT_CHANNEL: &str = "500008";
}

/// True when the outer API code means "the request was accepted".
///
/// `000000`, `001000` and `002000` all mean the call itself succeeded; the
/// inner `bizContent.status` is what decides the payment. Everything else is a
/// request-level failure.
pub(crate) fn is_accepted_api_code(code: Option<&str>) -> bool {
    matches!(
        code,
        Some(response_code::SUCCESS)
            | Some(response_code::QUERY_OK)
            | Some(response_code::PROCESSING)
    )
}

/// One `key=value` pair contributing to the canonical string.
///
/// Values are pre-stringified. `None` means "skip this key entirely", which is
/// how the vendor's reference implementation treats null and blank values.
pub(crate) struct CanonicalParam<'a> {
    pub(crate) key: &'a str,
    pub(crate) value: Option<String>,
}

/// Build the canonical string: skip null/blank values, sort by ASCII key order,
/// join `key=value` with `&`.
///
/// Deliberately does NOT sort a pre-sorted list silently: the sort is the
/// contract, and doing it here means no caller can forget it.
pub(crate) fn build_canonical_string(params: Vec<CanonicalParam<'_>>) -> String {
    let mut pairs: Vec<(&str, String)> = params
        .into_iter()
        .filter_map(|p| {
            let v = p.value?;
            // The vendor skips blank values too; an empty string must not
            // become `key=` in the canonical string.
            if v.trim().is_empty() {
                None
            } else {
                Some((p.key, v))
            }
        })
        .collect();

    // ASCII order of the key. `sort_by` is stable; keys here are unique so
    // stability is not load-bearing, but it keeps the output deterministic.
    pairs.sort_by(|a, b| a.0.cmp(b.0));

    pairs
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

/// `UPPERCASE_HEX(SHA256(UTF8(salt + canonical)))`.
pub(crate) fn sign_canonical(salt: &str, canonical: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(salt.as_bytes());
    hasher.update(canonical.as_bytes());
    hex::encode_upper(hasher.finalize())
}

/// Serialize a `bizContent` value to the compact JSON string used both for
/// signing and for transmission.
///
/// Compact means `serde_json::to_string` (no spaces), which is exactly what the
/// vendor's `JSON.stringify` does. The same `String` is stored on the envelope
/// and signed over, so signing and transmission cannot diverge.
pub(crate) fn serialize_biz_content<T: Serialize>(
    biz: &T,
) -> CustomResult<String, IntegrationError> {
    serde_json::to_string(biz).change_context(IntegrationError::RequestEncodingFailed {
        context: IntegrationErrorContext {
            additional_context: Some(
                "PingPong bizContent must serialize to compact JSON for signing".to_string(),
            ),
            suggested_action: Some(
                "Verify field types, currency, and amount precision against the PingPong API contract."
                .to_string(),
            ),
            doc_url: Some(
                "https://acquirer-api-docs-v4-en.pingpongx.com/en/notes/checkout/api/uniformly/"
                .to_string(),
            ),
        },
    })
}

// =============================================================================
// REQUEST ENVELOPE
// =============================================================================

/// Outer request body for every PingPong call.
///
/// `bizContent` is a **compact JSON string**, not an object: the vendor's own
/// reference signer stringifies it before signing and sends the same string.
/// Keeping it a `String` here makes "sign what you send" structural rather than
/// a convention someone can break.
#[derive(Debug, Clone, Serialize)]
pub struct PingpongRequestEnvelope {
    /// Merchant account ID.
    #[serde(rename = "accId")]
    pub acc_id: Secret<String>,
    /// Client ID.
    #[serde(rename = "clientId")]
    pub client_id: Secret<String>,
    /// `"SHA256"`.
    #[serde(rename = "signType")]
    pub sign_type: &'static str,
    /// `"1.0"`.
    pub version: &'static str,
    /// Compact JSON string of the business payload.
    #[serde(rename = "bizContent")]
    pub biz_content: Secret<String>,
    /// Uppercase hex digest. Always last — never part of its own input.
    pub sign: Secret<String>,
}

impl PingpongRequestEnvelope {
    /// Build and sign the envelope.
    ///
    /// `biz_content` must already be the compact JSON string that will go on
    /// the wire. The signature is computed over exactly those bytes.
    pub fn new_signed(
        auth: &PingpongAuthType,
        biz_content: String,
    ) -> CustomResult<Self, IntegrationError> {
        let acc_id = auth.acc_id.clone().expose();
        let client_id = auth.client_id.clone().expose();
        let secret_salt = auth.secret_salt.clone().expose();

        let params = vec![
            CanonicalParam {
                key: "accId",
                value: Some(acc_id.clone()),
            },
            CanonicalParam {
                key: "bizContent",
                value: Some(biz_content.clone()),
            },
            CanonicalParam {
                key: "clientId",
                value: Some(client_id.clone()),
            },
            CanonicalParam {
                key: "signType",
                value: Some(SIGN_TYPE_SHA256.to_string()),
            },
            CanonicalParam {
                key: "version",
                value: Some(ENVELOPE_VERSION.to_string()),
            },
        ];

        let canonical = build_canonical_string(params);
        let sign = sign_canonical(&secret_salt, &canonical);

        Ok(Self {
            acc_id: auth.acc_id.clone(),
            client_id: auth.client_id.clone(),
            sign_type: SIGN_TYPE_SHA256,
            version: ENVELOPE_VERSION,
            biz_content: biz_content.into(),
            sign: sign.into(),
        })
    }
}

// =============================================================================
// RESPONSE ENVELOPE
// =============================================================================

/// `bizContent` on a response may arrive as a JSON object **or** as a JSON
/// string. The vendor does both, sometimes in the same session (capture
/// responses have been observed string-encoded while payment responses arrive
/// as objects). This wrapper accepts either and hands back a `serde_json::Value`.
#[derive(Debug, Clone, Serialize)]
pub struct FlexibleBizContent(pub Secret<serde_json::Value>);

impl<'de> Deserialize<'de> for FlexibleBizContent {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = serde_json::Value::deserialize(deserializer)?;
        let value = match value {
            serde_json::Value::String(s) => serde_json::from_str(&s).map_err(|err| {
                serde::de::Error::custom(format!(
                    "PingPong bizContent was a string but not valid JSON: {err}"
                ))
            })?,
            other => other,
        };
        Ok(Self(value.into()))
    }
}

impl FlexibleBizContent {
    /// Deserialize the inner value as `T`.
    pub fn parse_as<T: for<'de> Deserialize<'de>>(
        &self,
        http_code: u16,
    ) -> CustomResult<T, ConnectorError> {
        serde_json::from_value(self.0.peek().clone()).change_context(
            ConnectorError::ResponseDeserializationFailed {
                context: ResponseTransformationErrorContext {
                    http_status_code: Some(http_code),
                    additional_context: Some(
                        "PingPong bizContent did not match the expected shape".to_string(),
                    ),
                },
            },
        )
    }
}

/// Outer response envelope for PingPong API calls.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PingpongResponseEnvelope {
    /// Merchant account ID (echo).
    #[serde(rename = "accId")]
    pub acc_id: Secret<String>,
    /// Client ID (echo).
    #[serde(rename = "clientId")]
    pub client_id: Secret<String>,
    /// Outer API result code — see [`response_code`].
    pub code: String,
    /// Outer API result description, e.g. `"Transaction succeeded"`.
    pub description: String,
    /// Response signature.
    pub sign: Secret<String>,
    /// `"SHA256"`.
    #[serde(rename = "signType")]
    pub sign_type: String,
    /// Business payload — object **or** JSON string.
    #[serde(rename = "bizContent")]
    pub biz_content: Option<FlexibleBizContent>,
}

/// Incoming notification envelope. Source verification checks the signature separately.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub(crate) struct PingpongWebhookEnvelope {
    /// Business payload — object **or** JSON string.
    #[serde(rename = "bizContent")]
    pub biz_content: Option<FlexibleBizContent>,
}

impl PingpongResponseEnvelope {
    /// True when the outer code says the request itself was accepted.
    pub fn is_accepted(&self) -> bool {
        is_accepted_api_code(Some(&self.code))
    }
}

// =============================================================================
// STATUS VOCABULARY
// =============================================================================

/// Payment-level `bizContent.status` on `unifiedPay` and `payment/query`.
///
/// Deserialization uses `#[serde(other)] Unknown` so a vendor-added status does
/// not hard-fail the parse and lose the payment. The status-mapping `match`
/// downstream stays exhaustive over named variants with **no** `_ =>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PingpongPaymentStatus {
    /// Initial state.
    Init,
    /// In progress.
    Processing,
    /// Pre-authorized, not yet captured.
    AuthSuccess,
    /// Captured / paid.
    Success,
    /// Pre-auth void **or** manual-review rejection. Never a success.
    Cancel,
    /// Failed.
    Failed,
    /// Order closed.
    Closed,
    /// Unrecognized status string.
    #[serde(other)]
    Unknown,
}

/// Operation-level `bizContent.status` on capture / void / refund and their
/// queries. Same deserialization rule as [`PingpongPaymentStatus`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PingpongOperationStatus {
    /// Operation completed.
    Success,
    /// Operation failed.
    Failed,
    /// Operation in progress — poll the operation-specific sync.
    Processing,
    /// Unrecognized status string.
    #[serde(other)]
    Unknown,
}

/// `captureDelayHours` — PingPong's auto-vs-manual capture knob.
///
/// The wire type is an integer that only admits these two values (tech spec:
/// `0` = auto capture, `-1` = manual authorization). Local wallets are forced
/// to [`Self::AutoCapture`] regardless of the requested capture method.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PingpongCaptureDelayHours {
    /// Capture immediately on authorization (`0`). Forced for local wallets.
    AutoCapture,
    /// Authorize only; capture is a separate call (`-1`).
    ManualAuthorization,
}

impl Serialize for PingpongCaptureDelayHours {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::AutoCapture => serializer.serialize_i32(0),
            Self::ManualAuthorization => serializer.serialize_i32(-1),
        }
    }
}

/// `paymentMethod.type` values for the payment methods this connector supports.
pub(crate) mod payment_method_type {
    /// International card. `paymentMethod.cardInfo` is required alongside it.
    pub(crate) const SCHEME: &str = "scheme";
    /// Alipay CN.
    pub(crate) const ALIPAY: &str = "Alipay";
    /// Alipay HK.
    pub(crate) const ALIPAY_HK: &str = "AlipayHK";
    /// WeChat Pay.
    pub(crate) const WECHAT_PAY: &str = "WeChat Pay";
    /// Rabbit LINE Pay (TH).
    pub(crate) const RABBIT_LINE_PAY: &str = "Rabbit LINE Pay";
    /// TrueMoney Wallet (TH).
    pub(crate) const TRUEMONEY_WALLET: &str = "TrueMoney Wallet";
    /// PayPay (JP).
    pub(crate) const PAYPAY: &str = "PayPay";
    /// Naver Pay (KR).
    pub(crate) const NAVERPAY: &str = "Naverpay";
    /// Kakao Pay (KR).
    pub(crate) const KAKAOPAY: &str = "Kakaopay";
}

/// `device.orderTerminal` values.
pub(crate) mod order_terminal {
    /// Mobile browser / app.
    pub(crate) const MOBILE: &str = "01";
    /// PC browser.
    pub(crate) const WEB: &str = "02";
    /// iOS SDK.
    pub(crate) const IOS_SDK: &str = "04";
    /// Android SDK.
    pub(crate) const ANDROID_SDK: &str = "05";
}

/// Verify the original envelope before decoding bizContent or mapping status.
/// In particular, a string-encoded bizContent must be signed byte-for-byte,
/// not parsed and re-serialized first.
pub(crate) fn verify_api_response(
    body: &[u8],
    config: &ConnectorSpecificConfig,
    http_code: u16,
) -> CustomResult<(), ConnectorError> {
    let failure = || ConnectorError::response_handling_failed(http_code);
    let auth = PingpongAuthType::try_from(config).change_context(failure())?;
    let envelope: serde_json::Value = serde_json::from_slice(body).change_context(failure())?;
    let fields = envelope.as_object().ok_or_else(failure)?;
    let received = fields
        .get("sign")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(failure)?;
    if fields.get("signType").and_then(serde_json::Value::as_str) != Some(SIGN_TYPE_SHA256) {
        return Err(failure().into());
    }
    for (key, expected) in [
        ("accId", auth.acc_id.peek()),
        ("clientId", auth.client_id.peek()),
    ] {
        if let Some(value) = fields.get(key) {
            if value.as_str() != Some(expected.as_str()) {
                return Err(failure().into());
            }
        }
    }
    let expected = envelope_signature(fields, auth.secret_salt.peek()).change_context(failure())?;
    if !constant_time_hex_eq(&expected, received) {
        return Err(failure().into());
    }
    Ok(())
}

/// Sign all outer fields except sign, preserving string values verbatim.
pub(super) fn envelope_signature(
    fields: &serde_json::Map<String, serde_json::Value>,
    salt: &str,
) -> Result<String, serde_json::Error> {
    let mut params = Vec::new();
    for (key, value) in fields {
        if key == "sign" {
            continue;
        }
        let value = match value {
            serde_json::Value::Null => None,
            serde_json::Value::String(value) => Some(value.clone()),
            value => Some(serde_json::to_string(value)?),
        };
        params.push(CanonicalParam { key, value });
    }
    let canonical = build_canonical_string(params);
    let expected = sign_canonical(salt, &canonical);
    Ok(expected)
}

/// Compare hex digests without early exit on a differing byte.
pub(super) fn constant_time_hex_eq(expected: &str, received: &str) -> bool {
    if expected.len() != received.len() {
        return false;
    }
    expected
        .bytes()
        .zip(received.bytes())
        .fold(0u8, |diff, (e, r)| {
            diff | (e.to_ascii_uppercase() ^ r.to_ascii_uppercase())
        })
        == 0
}

/// Resolve the original merchant order reference, separate from the operation ID.
pub(super) fn resolve_original_merchant_transaction_id(
    value: Option<&str>,
    field_name: &'static str,
) -> CustomResult<String, IntegrationError> {
    value
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| {
            IntegrationError::MissingRequiredField {
                field_name,
                context: IntegrationErrorContext {
                    additional_context: Some("PingPong requires the original Authorize merchantTransactionId.".into()),
                    suggested_action: Some(format!("Pass the original merchant order reference as {field_name}.")),
                    doc_url: Some("https://acquirer-api-docs-v4-en.pingpongx.com/notes/zh/checkout/api/uniformly/".into()),
                },
            }
            .into()
        })
}
