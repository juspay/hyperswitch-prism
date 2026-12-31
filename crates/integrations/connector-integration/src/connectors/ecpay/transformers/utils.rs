use sha2::{Digest, Sha256};
use time::PrimitiveDateTime;

use super::*;
use crate::connectors::ecpay::EcpayAmountConvertor;

// =============================================================================
// CHECKMACVALUE
// =============================================================================

/// The parameter that carries the signature. It is never part of its own preimage.
pub(crate) const CHECK_MAC_VALUE: &str = "CheckMacValue";

/// Computes ECPay's `CheckMacValue` over form parameters, exactly as specified in
/// https://developers.ecpay.com.tw/?p=2902:
///
/// 1. take every parameter except `CheckMacValue`, **including empty values**, sorted by
///    name A→Z **case-insensitively** — the doc only says "A to Z"; the official PHP SDK
///    sorts with `strcasecmp`, and notifications created with `NeedExtraPaidInfo=Y` mix
///    lower-case (`gwsr`) and upper-case (`MerchantID`) names;
/// 2. join them as `name=value` with `&`, prepend `HashKey=…&`, append `&HashIV=…`;
/// 3. URL-encode the whole string with .NET semantics ([`ecpay_url_encode`]);
/// 4. lower-case it, SHA-256 it and hex-encode the digest in upper case.
///
/// The same function signs outgoing requests and verifies notifications and query
/// responses: pass the fields exactly as received. The preimage necessarily holds HashKey
/// and HashIV in the clear; it lives only inside this function and is never logged.
pub(crate) fn generate_check_mac_value<K: AsRef<str>, V: AsRef<str>>(
    params: &[(K, V)],
    keys: &EcpaySigningKeys,
) -> String {
    let mut signed_params: Vec<(&str, &str)> = params
        .iter()
        .map(|(name, value)| (name.as_ref(), value.as_ref()))
        .filter(|(name, _)| *name != CHECK_MAC_VALUE)
        .collect();
    signed_params.sort_by_cached_key(|(name, _)| name.to_ascii_lowercase());

    let preimage = std::iter::once(format!("HashKey={}", keys.hash_key.peek()))
        .chain(
            signed_params
                .iter()
                .map(|(name, value)| format!("{name}={value}")),
        )
        .chain(std::iter::once(format!("HashIV={}", keys.hash_iv.peek())))
        .collect::<Vec<_>>()
        .join("&");

    hex::encode_upper(Sha256::digest(
        ecpay_url_encode(&preimage).to_lowercase().as_bytes(),
    ))
}

/// Whether `params` carry a `CheckMacValue` that matches their own content.
///
/// Fails closed: a missing `CheckMacValue` is a mismatch. The comparison is constant-time
/// and ignores the hex case of the received value (ECPay sends upper case).
pub(crate) fn check_mac_value_matches<K: AsRef<str>, V: AsRef<str>>(
    params: &[(K, V)],
    keys: &EcpaySigningKeys,
) -> bool {
    params
        .iter()
        .find(|(name, _)| name.as_ref() == CHECK_MAC_VALUE)
        .is_some_and(|(_, received)| {
            crypto::constant_time_equal(
                generate_check_mac_value(params, keys).as_bytes(),
                received.as_ref().to_ascii_uppercase().as_bytes(),
            )
        })
}

/// URL-encodes like .NET `HttpUtility.UrlEncode`, which ECPay's CheckMacValue is defined
/// against (encoding table: https://developers.ecpay.com.tw/?p=2904).
///
/// `form_urlencoded` already leaves alphanumerics and `*-._` alone and encodes a space as
/// `+`. .NET additionally leaves `!`, `(` and `)` unencoded, so those three escapes are
/// reverted — the same thing ECPay's own PHP sample does to PHP's `urlencode` output. Every
/// `%` the encoder emits starts a complete `%XY` escape (a literal `%` becomes `%25`), so
/// `%21`, `%28` and `%29` can only be the escapes of `!`, `(` and `)`. Hex digits come out
/// upper-case; the caller lower-cases the whole string.
pub(crate) fn ecpay_url_encode(input: &str) -> String {
    url::form_urlencoded::byte_serialize(input.as_bytes())
        .collect::<String>()
        .replace("%21", "!")
        .replace("%28", "(")
        .replace("%29", ")")
}

// =============================================================================
// AMOUNT
// =============================================================================

/// An ECPay amount: whole New Taiwan dollars.
///
/// ECPay amounts (`TotalAmount`, `TradeAmt`, `CreditAmount`) are integers, have no currency
/// parameter and are TWD only (https://developers.ecpay.com.tw/?p=2862). The framework
/// treats TWD as a two-decimal currency (ISO 4217), so TWD 100 arrives as 10000 minor
/// units. Amounts with a non-zero fractional part are rejected rather than rounded: a
/// rounded charge would silently differ from what Hyperswitch recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct EcpayAmount(i64);

/// Minor units per whole TWD (ISO 4217: two decimal places).
const TWD_MINOR_UNITS_PER_DOLLAR: i64 = 100;

impl EcpayAmount {
    pub(crate) fn from_money(money: &Money) -> Result<Self, error_stack::Report<IntegrationError>> {
        if money.currency() != Currency::TWD {
            return Err(report!(IntegrationError::NotSupported {
                message: format!("currency {}", money.currency()),
                connector: ECPAY,
                context: IntegrationErrorContext {
                    suggested_action: Some("ECPay AIO only accepts TWD".to_string()),
                    doc_url: Some(CREATE_ORDER_DOC_URL.to_string()),
                    ..Default::default()
                },
            }));
        }

        // `EcpayAmountConvertor` is the framework's minor-unit converter; the ECPay-specific
        // step is the whole-dollar scaling below.
        let minor_units = EcpayAmountConvertor::convert(money)?.get_amount_as_i64();
        if minor_units % TWD_MINOR_UNITS_PER_DOLLAR != 0 {
            return Err(report!(IntegrationError::InvalidDataFormat {
                field_name: "amount",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "ECPay accepts whole TWD only: send an amount that is a multiple of 100 \
                         minor units"
                            .to_string(),
                    ),
                    doc_url: Some(CREATE_ORDER_DOC_URL.to_string()),
                    ..Default::default()
                },
            }));
        }

        Ok(Self(minor_units / TWD_MINOR_UNITS_PER_DOLLAR))
    }

    /// An amount ECPay itself reported earlier (the `trade_amt` kept in connector metadata).
    pub(crate) fn from_whole_twd(whole_twd: i64) -> Self {
        Self(whole_twd)
    }

    /// Parses an amount ECPay reports (`TradeAmt`, `amount`), a whole-TWD integer string.
    pub(crate) fn from_wire(value: &str) -> Option<Self> {
        value.trim().parse().ok().map(Self)
    }

    pub(crate) fn whole_twd(self) -> i64 {
        self.0
    }

    /// Converts back to framework `Money` through the shared converter. `None` only if the
    /// value overflows minor units.
    pub(crate) fn to_money(self) -> Option<Money> {
        let minor_units = self.0.checked_mul(TWD_MINOR_UNITS_PER_DOLLAR)?;
        EcpayAmountConvertor::convert_back(MinorUnit::new(minor_units), Currency::TWD).ok()
    }
}

impl std::fmt::Display for EcpayAmount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

// =============================================================================
// MERCHANTTRADENO
// =============================================================================

/// Length of an ECPay `MerchantTradeNo`: at most 20 characters, alphanumeric only
/// (https://developers.ecpay.com.tw/?p=2862).
const MERCHANT_TRADE_NO_LENGTH: usize = 20;

/// The merchant order number sent to ECPay.
///
/// ECPay requires it to be unique per merchant, and an order that failed cannot be paid
/// again under the same number (ECPay technical support, 2026-12-08): every attempt needs a
/// new one. It is therefore not derived from the caller's reference id, which a retried
/// payment, or a second Hyperswitch merchant on the same ECPay account, can repeat. Each
/// Authorize generates a new number: `HS` and 18 random letters and digits.
///
/// It is returned as the connector transaction id; every later flow and the payment
/// notification read it from there. Re-opening the checkout page re-posts the stored form,
/// so the same number reaches ECPay again and ECPay refuses the second submission
/// (`10300028`, duplicate order number) instead of creating a second order. Only a second
/// Authorize call for the same payment produces a second, separately payable order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct EcpayMerchantTradeNo(String);

impl EcpayMerchantTradeNo {
    pub(crate) fn generate() -> Self {
        // `generate_id` returns `HS_` and the random part; ECPay accepts letters and digits
        // only. Its alphabet is `[0-9a-zA-Z]`, and it is replayable under the `deja` feature.
        Self(
            common_utils::fp_utils::generate_id(MERCHANT_TRADE_NO_LENGTH - 2, "HS")
                .replace('_', ""),
        )
    }

    pub(crate) fn into_string(self) -> String {
        self.0
    }
}

// =============================================================================
// TIME
// =============================================================================

/// ECPay timestamps (`MerchantTradeDate`, `TradeDate`, `PaymentDate`) are Taiwan time. The
/// docs do not name a time zone; stage notifications carried a `PaymentDate` within seconds
/// of their UTC+8 arrival time (stage, 2026-11-30).
const ECPAY_UTC_OFFSET: time::Duration = time::Duration::hours(8);

/// `yyyy/MM/dd HH:mm:ss` (https://developers.ecpay.com.tw/?p=2862).
const ECPAY_DATE_TIME_FORMAT: &[time::format_description::FormatItem<'static>] =
    time::macros::format_description!("[year]/[month]/[day] [hour]:[minute]:[second]");

/// Formats a UTC instant as ECPay's Taiwan-time `yyyy/MM/dd HH:mm:ss`.
pub(crate) fn to_ecpay_date_time(
    utc: PrimitiveDateTime,
) -> Result<String, error_stack::Report<IntegrationError>> {
    (utc + ECPAY_UTC_OFFSET)
        .format(ECPAY_DATE_TIME_FORMAT)
        .change_context(IntegrationError::RequestEncodingFailed {
            context: IntegrationErrorContext {
                additional_context: Some(
                    "ecpay: failed to format MerchantTradeDate as yyyy/MM/dd HH:mm:ss".to_string(),
                ),
                ..Default::default()
            },
        })
}

/// Parses ECPay's Taiwan-time `yyyy/MM/dd HH:mm:ss` into a UTC instant.
pub(crate) fn from_ecpay_date_time(value: &str) -> Option<PrimitiveDateTime> {
    PrimitiveDateTime::parse(value, ECPAY_DATE_TIME_FORMAT)
        .ok()
        .map(|taiwan_time| taiwan_time - ECPAY_UTC_OFFSET)
}

// =============================================================================
// FREE TEXT
// =============================================================================

/// Keeps only what ECPay accepts in `TradeDesc` / `ItemName`: letters and digits of any
/// script and single spaces, at most `max_chars` characters.
///
/// ECPay rejects special characters in these fields
/// (https://developers.ecpay.com.tw/?p=2862), and its CDN blocks requests that combine words
/// such as `echo` or `rm` with `;`, `|` or a backtick
/// (https://developers.ecpay.com.tw/?p=2858). Truncation happens **before** signing:
/// ECPay truncates `ItemName` past 400 characters itself, which breaks the signature.
pub(crate) fn sanitize_text(input: &str, max_chars: usize) -> String {
    input
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max_chars)
        .collect::<String>()
        .trim_end()
        .to_string()
}

/// The machine-readable reason ECPay puts in parentheses at the end of a DoAction
/// `RtnMsg`, e.g. `error_close` in `<message>.(error_close)` (seen on stage).
pub(crate) fn rtn_msg_reason(rtn_msg: &str) -> Option<&str> {
    let inner = rtn_msg.trim_end().strip_suffix(')')?;
    let start = inner.rfind('(')?;
    inner.get(start + 1..).filter(|reason| !reason.is_empty())
}
