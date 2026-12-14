//! Shared PingPong Checkout v4 plumbing: credentials, the signed request/response
//! envelope, the SHA-256 signature, and the status vocabulary every flow reuses.
//!
//! Wire contract: `grace/rulesbook/codegen/references/pingpong/technical_specification.md`.
//!
//! This file contains the integration's one novel algorithm — the signature.
//! Known-answer vectors are pinned in the `signing` tests at the bottom of this
//! file so a refactor cannot silently change the bytes we send.

use common_utils::errors::CustomResult;
use domain_types::{
    errors::{
        ConnectorError, IntegrationError, IntegrationErrorContext,
        ResponseTransformationErrorContext,
    },
    router_data::ConnectorSpecificConfig,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, Secret};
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
                    context: IntegrationErrorContext::default()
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
    /// Generic internal gateway error.
    pub(crate) const INTERNAL_ERROR: &str = "500000";
    /// No available payment channel.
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
pub(crate) struct CanonicalParam {
    pub(crate) key: &'static str,
    pub(crate) value: Option<String>,
}

/// Build the canonical string: skip null/blank values, sort by ASCII key order,
/// join `key=value` with `&`.
///
/// Deliberately does NOT sort a pre-sorted list silently: the sort is the
/// contract, and doing it here means no caller can forget it.
pub(crate) fn build_canonical_string(params: Vec<CanonicalParam>) -> String {
    let mut pairs: Vec<(&'static str, String)> = params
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
            ..Default::default()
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
    pub acc_id: String,
    /// Client ID.
    pub client_id: String,
    /// `"SHA256"`.
    #[serde(rename = "signType")]
    pub sign_type: String,
    /// `"1.0"`.
    pub version: String,
    /// Compact JSON string of the business payload.
    #[serde(rename = "bizContent")]
    pub biz_content: String,
    /// Uppercase hex digest. Always last — never part of its own input.
    pub sign: String,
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
            acc_id,
            client_id,
            sign_type: SIGN_TYPE_SHA256.to_string(),
            version: ENVELOPE_VERSION.to_string(),
            biz_content,
            sign,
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
pub struct FlexibleBizContent(pub serde_json::Value);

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
        Ok(Self(value))
    }
}

impl FlexibleBizContent {
    /// Deserialize the inner value as `T`.
    pub fn parse_as<T: for<'de> Deserialize<'de>>(&self) -> CustomResult<T, ConnectorError> {
        serde_json::from_value(self.0.clone()).change_context(
            ConnectorError::ResponseDeserializationFailed {
                context: ResponseTransformationErrorContext {
                    http_status_code: None,
                    additional_context: Some(
                        "PingPong bizContent did not match the expected shape".to_string(),
                    ),
                },
            },
        )
    }
}

/// Outer response envelope shared by every PingPong call and every webhook.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PingpongResponseEnvelope {
    /// Merchant account ID (echo).
    pub acc_id: Option<String>,
    /// Client ID (echo).
    pub client_id: Option<String>,
    /// Outer API result code — see [`response_code`].
    pub code: Option<String>,
    /// Outer API result description, e.g. `"Transaction succeeded"`.
    pub description: Option<String>,
    /// Response signature. Verified when present.
    pub sign: Option<String>,
    /// `"SHA256"`.
    #[serde(rename = "signType")]
    pub sign_type: Option<String>,
    /// Business payload — object **or** JSON string.
    #[serde(rename = "bizContent")]
    pub biz_content: Option<FlexibleBizContent>,
}

impl PingpongResponseEnvelope {
    /// True when the outer code says the request itself was accepted.
    pub fn is_accepted(&self) -> bool {
        is_accepted_api_code(self.code.as_deref())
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

/// `paymentMethod.type` values for the payment methods this connector supports.
/// Not all are consumed until the corresponding flow module lands.
#[allow(dead_code)]
pub(crate) mod payment_method_type {
    /// International card. `paymentMethod.cardInfo` is required alongside it.
    pub(crate) const SCHEME: &str = "scheme";
    /// Alipay CN.
    pub(crate) const ALIPAY: &str = "Alipay";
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
/// Not all are consumed until the Authorize flow lands.
#[allow(dead_code)]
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

#[cfg(test)]
mod signing {
    use super::*;

    /// Known-answer vector. `salt = S1`, envelope fields as below.
    /// Canonical string:
    ///   `accId=A1&bizContent={"amount":"1.00"}&clientId=C1&signType=SHA256&version=1.0`
    /// Sign is `UPPERCASE_HEX(SHA256("S1" + canonical))`.
    #[test]
    fn signs_documented_worked_example() {
        let auth = PingpongAuthType {
            acc_id: Secret::new("A1".to_string()),
            client_id: Secret::new("C1".to_string()),
            secret_salt: Secret::new("S1".to_string()),
        };
        let envelope =
            PingpongRequestEnvelope::new_signed(&auth, r#"{"amount":"1.00"}"#.to_string())
                .expect("envelope");

        assert_eq!(
            envelope.sign,
            "154FC89637A86B71C19B73D8A0361E68591964D86ECB93E591864813E19C720A"
        );
        // The envelope must carry the exact bytes that were signed.
        assert_eq!(envelope.biz_content, r#"{"amount":"1.00"}"#);
        assert_eq!(envelope.sign_type, "SHA256");
        assert_eq!(envelope.version, "1.0");
    }

    /// Second known-answer vector with a longer bizContent and a different salt.
    #[test]
    fn signs_longer_biz_content() {
        let biz = r#"{"amount":"10.00","currency":"USD","merchantTransactionId":"ORD1"}"#;
        let canonical =
            format!("accId=ACC1&bizContent={biz}&clientId=CLI1&signType=SHA256&version=1.0");
        let sign = sign_canonical("salt-xyz", &canonical);
        assert_eq!(
            sign,
            "9532BB7DBB341C7943FC2CF193AE68470BDFC191BB09DED0F8F815CF6F891D4B"
        );
    }

    /// Keys are sorted by ASCII order regardless of input order.
    #[test]
    fn canonical_sorts_keys_ascii() {
        let canonical = build_canonical_string(vec![
            CanonicalParam {
                key: "version",
                value: Some("1.0".into()),
            },
            CanonicalParam {
                key: "accId",
                value: Some("A1".into()),
            },
            CanonicalParam {
                key: "signType",
                value: Some("SHA256".into()),
            },
            CanonicalParam {
                key: "clientId",
                value: Some("C1".into()),
            },
            CanonicalParam {
                key: "bizContent",
                value: Some(r#"{"a":1}"#.into()),
            },
        ]);
        assert_eq!(
            canonical,
            r#"accId=A1&bizContent={"a":1}&clientId=C1&signType=SHA256&version=1.0"#
        );
    }

    /// Null and blank values are skipped — never emitted as `key=` or `key=null`.
    #[test]
    fn canonical_skips_null_and_blank() {
        let canonical = build_canonical_string(vec![
            CanonicalParam {
                key: "accId",
                value: Some("A1".into()),
            },
            CanonicalParam {
                key: "blank",
                value: Some("   ".into()),
            },
            CanonicalParam {
                key: "missing",
                value: None,
            },
            CanonicalParam {
                key: "version",
                value: Some("1.0".into()),
            },
        ]);
        assert_eq!(canonical, "accId=A1&version=1.0");
    }

    /// `bizContent` accepts both the object encoding and the string encoding
    /// the vendor uses interchangeably.
    #[test]
    fn flexible_biz_content_accepts_both_encodings() {
        #[derive(Deserialize)]
        struct Biz {
            amount: String,
        }

        // Object encoding.
        let object: FlexibleBizContent =
            serde_json::from_value(serde_json::json!({"amount": "1.00"})).unwrap();
        let parsed: Biz = object.parse_as().unwrap();
        assert_eq!(parsed.amount, "1.00");

        // String encoding (compact JSON as a JSON string).
        let string: FlexibleBizContent =
            serde_json::from_value(serde_json::json!(r#"{"amount":"1.00"}"#)).unwrap();
        let parsed: Biz = string.parse_as().unwrap();
        assert_eq!(parsed.amount, "1.00");

        // And through a full response envelope, since that is how it arrives.
        #[derive(Deserialize)]
        struct Envelope {
            #[serde(rename = "bizContent")]
            biz_content: FlexibleBizContent,
        }
        let env: Envelope = serde_json::from_str(r#"{"bizContent":{"amount":"1.00"}}"#).unwrap();
        let parsed: Biz = env.biz_content.parse_as().unwrap();
        assert_eq!(parsed.amount, "1.00");

        let env: Envelope =
            serde_json::from_str(r#"{"bizContent":"{\"amount\":\"1.00\"}"}"#).unwrap();
        let parsed: Biz = env.biz_content.parse_as().unwrap();
        assert_eq!(parsed.amount, "1.00");
    }

    /// Outer code classification: `002000` is an accepted initiation, not an
    /// error. `500000`/`500008` are not.
    #[test]
    fn classifies_outer_codes() {
        assert!(is_accepted_api_code(Some("000000")));
        assert!(is_accepted_api_code(Some("001000")));
        assert!(is_accepted_api_code(Some("002000")));
        assert!(!is_accepted_api_code(Some("500000")));
        assert!(!is_accepted_api_code(Some("500008")));
        assert!(!is_accepted_api_code(None));
    }
}
