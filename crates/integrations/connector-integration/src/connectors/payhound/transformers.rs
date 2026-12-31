//! Payhound request/response transformers.
//!
//! Payhound is a hosted **crypto invoice** gateway: the only thing UCS can create is an invoice
//! (`POST /api/v1/invoices`), and the shopper pays it by sending crypto to the returned address
//! from the hosted invoice page. There is no card, wallet or bank rail, no capture/void/refund
//! endpoint and no stored-credential concept anywhere in the API, which is why this module models
//! exactly one request struct and one response struct.
//!
//! Everything Payhound-specific that goes on the wire is declared as a documented module-level
//! `const` or a closed enum in this file so that no bare literal reaches a transformer.

use std::sync::atomic::{AtomicU64, Ordering};

use common_utils::{
    consts,
    crypto::{self, GenerateDigest, SignMessage},
    errors::CustomResult,
    pii,
    types::{Money, StringMajorUnit},
};
use domain_types::{
    connector_flow::{Authorize, PSync},
    connector_types::{
        PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData, PaymentsSyncData, ResponseId,
        WebhookDetailsResponse,
    },
    errors::{
        ConnectorError, IntegrationError, IntegrationErrorContext,
        ResponseTransformationErrorContext,
    },
    payment_method_data::{CryptoData, PaymentMethodData, PaymentMethodDataTypes},
    router_data::{ConnectorSpecificConfig, ErrorResponse},
    router_data_v2::RouterDataV2,
    router_response_types::RedirectForm,
    utils::{convert_amount, get_unimplemented_payment_method_error_message, is_payment_failure},
};
use error_stack::{report, ResultExt};
use hyperswitch_masking::{PeekInterface, Secret};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{
    connectors::payhound::{Payhound, PayhoundAmountConvertor, PayhoundRouterData},
    types::ResponseRouterData,
};

mod common;
mod psync;
mod utils;
mod webhooks;

pub use common::*;
pub(super) use utils::*;
pub(super) use webhooks::*;

/// Display name used in `IntegrationError::NotSupported { connector }`, which requires a
/// `&'static str` and is surfaced verbatim to the merchant.
pub(super) const PAYHOUND_CONNECTOR_DISPLAY: &str = "Payhound";

/// Media type Payhound mandates on both `Content-Type` and `Accept`.
///
/// `v1_request_response` requires `application/vnd.api+json`; a different content type is answered
/// with `415 {"message":"Invalid Content-Type"}`. The `application/json` shown in the
/// `v1_invoices_create` example is a stale doc snippet and must not be used.
pub(super) const PAYHOUND_CONTENT_TYPE: &str = "application/vnd.api+json";

/// Header carrying the Payhound API key.
pub(super) const PAYHOUND_HEADER_KEY: &str = "X-MB-Key";

/// Header carrying the strictly-increasing request nonce (decimal string).
pub(super) const PAYHOUND_HEADER_NONCE: &str = "X-MB-Nonce";

/// Header carrying the lowercase-hex HMAC-SHA512 request signature (128 chars).
pub(super) const PAYHOUND_HEADER_SIGNATURE: &str = "X-MB-Signature";

/// Complete set of fiat settlement currencies Payhound supports, rendered for error contexts so a
/// merchant that sends an unsupported currency learns which ones are accepted.
const PAYHOUND_SUPPORTED_SETTLEMENT_CURRENCIES: &str = "EUR GBP USD JPY CNY THB MYR IDR CHF TRY KRW INR UAH KZT NOK BRL HKD NGN SEK ZAR PLN DKK NZD AUD CLP PEN VND HUF RON";

/// Complete set of crypto assets Payhound accepts as `invoice_currency`, rendered for error
/// contexts. These are Payhound symbols, not ISO-4217 codes.
const PAYHOUND_SUPPORTED_INVOICE_CURRENCIES: &str = "BTC ETH SOL TRX POL BNB_BSC USDC_ERC20 \
     USDC_SOL USDC_POL USDC_BEP20 USDC_BASE USDT_SOL USDT_TRC20 USDT_ERC20 USDT_POL USDT_BEP20 \
     USDT_BASE EURC_ERC20 ETH_BASE";

// ---------------------------------------------------------------------------------------------
// Nonce
// ---------------------------------------------------------------------------------------------

/// Strictly-increasing nonce source for Payhound's `X-MB-Nonce`.
///
/// Payhound rejects any nonce that is not strictly greater than the previous one used with the
/// same API key (`400 {"message":"Invalid nonce"}`), so a bare microsecond clock read is unsafe
/// under concurrency: two requests landing in the same microsecond would emit the same value and
/// one would be rejected.
///
/// **Operational limitation:** this counter is per-process. A horizontally scaled deployment
/// sharing one Payhound API key can still emit a non-increasing nonce across pods, and Payhound
/// offers no server-side mitigation — use one API key per deployment. A `400 "Invalid nonce"` is
/// surfaced to the merchant as an ordinary connector error and is deliberately **not** retried with
/// a bumped nonce, because a retry would re-send a payment intent.
static PAYHOUND_NONCE: AtomicU64 = AtomicU64::new(0);

/// Returns the next `X-MB-Nonce` value: `max(now_micros, previous + 1)`.
///
/// The clock read is propagated with `?` rather than defaulted — a nonce of `0` would be rejected
/// by Payhound and would be far harder to diagnose than the clock error itself.
pub(super) fn next_nonce() -> CustomResult<u64, IntegrationError> {
    // Read the clock through `common_utils::date_time`, the one sanctioned source
    // (`connector-integration/clippy.toml` bans `SystemTime::now` outright). Microseconds rather
    // than `date_time::now_unix_millis` on purpose: a millisecond nonce
    // is ~1000x smaller than a microsecond one, and Payhound requires every nonce to be strictly
    // greater than any previously used with the same API key, with no way to reset it. Narrowing
    // the resolution would permanently brick any key that has already signed with microseconds.
    let now_micros =
        u64::try_from(common_utils::date_time::now_unix_micros())
            .change_context(IntegrationError::RequestEncodingFailed {
            context: payhound_context(
                "payhound: microsecond epoch does not fit in the unsigned 64-bit X-MB-Nonce range",
            ),
        })?;

    let next = |previous: u64| std::cmp::max(now_micros, previous.saturating_add(1));
    Ok(next(PAYHOUND_NONCE.update(
        Ordering::SeqCst,
        Ordering::SeqCst,
        next,
    )))
}

/// Computes `X-MB-Signature` for an outgoing API request.
///
/// `signature = lowercase_hex(HMAC_SHA512(api_secret, uri_path ++ nonce ++ hex(SHA256(request_data))))`
///
/// * `uri_path` — path component only, always leading-slash, no host and no query string.
/// * `request_data` — for POST the exact JSON body bytes that go on the wire; for GET the
///   RFC3986-encoded query string, or the empty string when there is none.
pub(super) fn payhound_request_signature(
    api_secret: &Secret<String>,
    uri_path: &str,
    nonce: u64,
    request_data: &str,
) -> CustomResult<String, IntegrationError> {
    let digest = payhound_sha256_hex(request_data.as_bytes())?;
    let message = format!("{uri_path}{nonce}{digest}");
    crypto::HmacSha512
        .sign_message(api_secret.peek().as_bytes(), message.as_bytes())
        .map(hex::encode)
        .change_context(IntegrationError::RequestEncodingFailed {
            context: payhound_context(
                "payhound: failed to compute the HMAC-SHA512 X-MB-Signature for the request",
            ),
        })
}

/// Payhound returns no machine-readable error code — every 4xx/5xx body is exactly
/// `{"message": "<text>"}` — so the HTTP status is the only stable discriminator available to put
/// in `ErrorResponse::code`.
pub(super) fn payhound_error_code(status_code: u16) -> String {
    status_code.to_string()
}

// ---------------------------------------------------------------------------------------------
// Auth
// ---------------------------------------------------------------------------------------------

/// Payhound credentials: an API key (`X-MB-Key`) and the secret used to sign requests and to
/// verify incoming callbacks.
pub struct PayhoundAuthType {
    pub(super) api_key: Secret<String>,
    pub(super) api_secret: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for PayhoundAuthType {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        if let ConnectorSpecificConfig::Payhound {
            api_key,
            api_secret,
            ..
        } = auth_type
        {
            Ok(Self {
                api_key: api_key.to_owned(),
                api_secret: api_secret.to_owned(),
            })
        } else {
            Err(IntegrationError::FailedToObtainAuthType {
                context: payhound_context(
                    "payhound: connector config is not ConnectorSpecificConfig::Payhound; \
                     Payhound requires api_key + api_secret (SignatureKey)",
                ),
            }
            .into())
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Currencies
// ---------------------------------------------------------------------------------------------

/// The complete set of crypto assets Payhound accepts as `invoice_currency`.
///
/// Each symbol encodes the asset **and** its settlement network in a single token. These are
/// **not** ISO-4217 codes and are **not** all three characters — the docs' `string(3)` annotation
/// is wrong (`USDT_TRC20` is ten characters), so no length check or ISO parse may be applied here.
///
/// Every variant carries an explicit `#[serde(rename)]`: a `SCREAMING_SNAKE_CASE` blanket rename
/// would not reproduce `USDC_ERC20`/`BNB_BSC` reliably, and a silent drift would invoice the
/// shopper in the wrong asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PayhoundInvoiceCurrency {
    /// Bitcoin.
    #[serde(rename = "BTC")]
    Btc,
    /// Ethereum.
    #[serde(rename = "ETH")]
    Eth,
    /// Solana.
    #[serde(rename = "SOL")]
    Sol,
    /// Tron.
    #[serde(rename = "TRX")]
    Trx,
    /// Polygon.
    #[serde(rename = "POL")]
    Pol,
    /// Binance Coin on the BSC network.
    #[serde(rename = "BNB_BSC")]
    BnbBsc,
    /// USDC on the ERC20 network.
    #[serde(rename = "USDC_ERC20")]
    UsdcErc20,
    /// USDC on the Solana network.
    #[serde(rename = "USDC_SOL")]
    UsdcSol,
    /// USDC on the Polygon network.
    #[serde(rename = "USDC_POL")]
    UsdcPol,
    /// USDC on the BEP20 network.
    #[serde(rename = "USDC_BEP20")]
    UsdcBep20,
    /// USDC on the Base network.
    #[serde(rename = "USDC_BASE")]
    UsdcBase,
    /// USDT on the Solana network.
    #[serde(rename = "USDT_SOL")]
    UsdtSol,
    /// USDT on the TRC20 network.
    #[serde(rename = "USDT_TRC20")]
    UsdtTrc20,
    /// USDT on the ERC20 network.
    #[serde(rename = "USDT_ERC20")]
    UsdtErc20,
    /// USDT on the Polygon network.
    #[serde(rename = "USDT_POL")]
    UsdtPol,
    /// USDT on the BEP20 network.
    #[serde(rename = "USDT_BEP20")]
    UsdtBep20,
    /// USDT on the Base network.
    #[serde(rename = "USDT_BASE")]
    UsdtBase,
    /// EURC on the ERC20 network.
    #[serde(rename = "EURC_ERC20")]
    EurcErc20,
    /// Ethereum on the Base network.
    #[serde(rename = "ETH_BASE")]
    EthBase,
}

impl PayhoundInvoiceCurrency {
    /// The exact token Payhound expects on the wire.
    pub(super) fn as_symbol(self) -> &'static str {
        match self {
            Self::Btc => "BTC",
            Self::Eth => "ETH",
            Self::Sol => "SOL",
            Self::Trx => "TRX",
            Self::Pol => "POL",
            Self::BnbBsc => "BNB_BSC",
            Self::UsdcErc20 => "USDC_ERC20",
            Self::UsdcSol => "USDC_SOL",
            Self::UsdcPol => "USDC_POL",
            Self::UsdcBep20 => "USDC_BEP20",
            Self::UsdcBase => "USDC_BASE",
            Self::UsdtSol => "USDT_SOL",
            Self::UsdtTrc20 => "USDT_TRC20",
            Self::UsdtErc20 => "USDT_ERC20",
            Self::UsdtPol => "USDT_POL",
            Self::UsdtBep20 => "USDT_BEP20",
            Self::UsdtBase => "USDT_BASE",
            Self::EurcErc20 => "EURC_ERC20",
            Self::EthBase => "ETH_BASE",
        }
    }

    /// The network half of the symbol, or `None` for symbols that name a chain's native asset and
    /// therefore carry no separate network component.
    pub(super) fn network_component(self) -> Option<&'static str> {
        match self {
            Self::Btc | Self::Eth | Self::Sol | Self::Trx | Self::Pol => None,
            Self::BnbBsc => Some("BSC"),
            Self::UsdcErc20 | Self::UsdtErc20 | Self::EurcErc20 => Some("ERC20"),
            Self::UsdcSol | Self::UsdtSol => Some("SOL"),
            Self::UsdtTrc20 => Some("TRC20"),
            Self::UsdcPol | Self::UsdtPol => Some("POL"),
            Self::UsdcBep20 | Self::UsdtBep20 => Some("BEP20"),
            Self::UsdcBase | Self::UsdtBase | Self::EthBase => Some("BASE"),
        }
    }

    /// Parses an already-normalised (trimmed, upper-cased) Payhound symbol. Membership only — no
    /// length validation, because the symbols are three to ten characters long.
    pub(super) fn from_symbol(symbol: &str) -> Option<Self> {
        match symbol {
            "BTC" => Some(Self::Btc),
            "ETH" => Some(Self::Eth),
            "SOL" => Some(Self::Sol),
            "TRX" => Some(Self::Trx),
            "POL" => Some(Self::Pol),
            "BNB_BSC" => Some(Self::BnbBsc),
            "USDC_ERC20" => Some(Self::UsdcErc20),
            "USDC_SOL" => Some(Self::UsdcSol),
            "USDC_POL" => Some(Self::UsdcPol),
            "USDC_BEP20" => Some(Self::UsdcBep20),
            "USDC_BASE" => Some(Self::UsdcBase),
            "USDT_SOL" => Some(Self::UsdtSol),
            "USDT_TRC20" => Some(Self::UsdtTrc20),
            "USDT_ERC20" => Some(Self::UsdtErc20),
            "USDT_POL" => Some(Self::UsdtPol),
            "USDT_BEP20" => Some(Self::UsdtBep20),
            "USDT_BASE" => Some(Self::UsdtBase),
            "EURC_ERC20" => Some(Self::EurcErc20),
            "ETH_BASE" => Some(Self::EthBase),
            _ => None,
        }
    }
}

/// The complete set of fiat settlement currencies Payhound supports (`currency` on the invoice).
///
/// Modelled as a closed enum rather than passing `common_enums::Currency` straight through, so an
/// unsupported currency is rejected at the UCS boundary with an actionable message instead of
/// producing an opaque `400 {"message":"Unsupported currency"}` from Payhound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PayhoundSettlementCurrency {
    /// Payhound settlement currency `EUR`.
    #[serde(rename = "EUR")]
    EUR,
    /// Payhound settlement currency `GBP`.
    #[serde(rename = "GBP")]
    GBP,
    /// Payhound settlement currency `USD`.
    #[serde(rename = "USD")]
    USD,
    /// Payhound settlement currency `JPY`.
    #[serde(rename = "JPY")]
    JPY,
    /// Payhound settlement currency `CNY`.
    #[serde(rename = "CNY")]
    CNY,
    /// Payhound settlement currency `THB`.
    #[serde(rename = "THB")]
    THB,
    /// Payhound settlement currency `MYR`.
    #[serde(rename = "MYR")]
    MYR,
    /// Payhound settlement currency `IDR`.
    #[serde(rename = "IDR")]
    IDR,
    /// Payhound settlement currency `CHF`.
    #[serde(rename = "CHF")]
    CHF,
    /// Payhound settlement currency `TRY`.
    #[serde(rename = "TRY")]
    TRY,
    /// Payhound settlement currency `KRW`.
    #[serde(rename = "KRW")]
    KRW,
    /// Payhound settlement currency `INR`.
    #[serde(rename = "INR")]
    INR,
    /// Payhound settlement currency `UAH`.
    #[serde(rename = "UAH")]
    UAH,
    /// Payhound settlement currency `KZT`.
    #[serde(rename = "KZT")]
    KZT,
    /// Payhound settlement currency `NOK`.
    #[serde(rename = "NOK")]
    NOK,
    /// Payhound settlement currency `BRL`.
    #[serde(rename = "BRL")]
    BRL,
    /// Payhound settlement currency `HKD`.
    #[serde(rename = "HKD")]
    HKD,
    /// Payhound settlement currency `NGN`.
    #[serde(rename = "NGN")]
    NGN,
    /// Payhound settlement currency `SEK`.
    #[serde(rename = "SEK")]
    SEK,
    /// Payhound settlement currency `ZAR`.
    #[serde(rename = "ZAR")]
    ZAR,
    /// Payhound settlement currency `PLN`.
    #[serde(rename = "PLN")]
    PLN,
    /// Payhound settlement currency `DKK`.
    #[serde(rename = "DKK")]
    DKK,
    /// Payhound settlement currency `NZD`.
    #[serde(rename = "NZD")]
    NZD,
    /// Payhound settlement currency `AUD`.
    #[serde(rename = "AUD")]
    AUD,
    /// Payhound settlement currency `CLP`.
    #[serde(rename = "CLP")]
    CLP,
    /// Payhound settlement currency `PEN`.
    #[serde(rename = "PEN")]
    PEN,
    /// Payhound settlement currency `VND`.
    #[serde(rename = "VND")]
    VND,
    /// Payhound settlement currency `HUF`.
    #[serde(rename = "HUF")]
    HUF,
    /// Payhound settlement currency `RON`.
    #[serde(rename = "RON")]
    RON,
}

impl TryFrom<common_enums::Currency> for PayhoundSettlementCurrency {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(currency: common_enums::Currency) -> Result<Self, Self::Error> {
        // Matched exhaustively (no `_` arm) so that a currency added to `common_enums::Currency`
        // breaks this build and forces a deliberate decision rather than silently becoming
        // "supported" or silently unreachable.
        match currency {
            common_enums::Currency::EUR => Ok(Self::EUR),
            common_enums::Currency::GBP => Ok(Self::GBP),
            common_enums::Currency::USD => Ok(Self::USD),
            common_enums::Currency::JPY => Ok(Self::JPY),
            common_enums::Currency::CNY => Ok(Self::CNY),
            common_enums::Currency::THB => Ok(Self::THB),
            common_enums::Currency::MYR => Ok(Self::MYR),
            common_enums::Currency::IDR => Ok(Self::IDR),
            common_enums::Currency::CHF => Ok(Self::CHF),
            common_enums::Currency::TRY => Ok(Self::TRY),
            common_enums::Currency::KRW => Ok(Self::KRW),
            common_enums::Currency::INR => Ok(Self::INR),
            common_enums::Currency::UAH => Ok(Self::UAH),
            common_enums::Currency::KZT => Ok(Self::KZT),
            common_enums::Currency::NOK => Ok(Self::NOK),
            common_enums::Currency::BRL => Ok(Self::BRL),
            common_enums::Currency::HKD => Ok(Self::HKD),
            common_enums::Currency::NGN => Ok(Self::NGN),
            common_enums::Currency::SEK => Ok(Self::SEK),
            common_enums::Currency::ZAR => Ok(Self::ZAR),
            common_enums::Currency::PLN => Ok(Self::PLN),
            common_enums::Currency::DKK => Ok(Self::DKK),
            common_enums::Currency::NZD => Ok(Self::NZD),
            common_enums::Currency::AUD => Ok(Self::AUD),
            common_enums::Currency::CLP => Ok(Self::CLP),
            common_enums::Currency::PEN => Ok(Self::PEN),
            common_enums::Currency::VND => Ok(Self::VND),
            common_enums::Currency::HUF => Ok(Self::HUF),
            common_enums::Currency::RON => Ok(Self::RON),
            common_enums::Currency::AED | common_enums::Currency::AFN | common_enums::Currency::ALL | common_enums::Currency::AMD | common_enums::Currency::ANG |
            common_enums::Currency::AOA | common_enums::Currency::ARS | common_enums::Currency::AWG | common_enums::Currency::AZN | common_enums::Currency::BAM |
            common_enums::Currency::BBD | common_enums::Currency::BDT | common_enums::Currency::BGN | common_enums::Currency::BHD | common_enums::Currency::BIF |
            common_enums::Currency::BMD | common_enums::Currency::BND | common_enums::Currency::BOB | common_enums::Currency::BSD | common_enums::Currency::BTN |
            common_enums::Currency::BWP | common_enums::Currency::BYN | common_enums::Currency::BZD | common_enums::Currency::CAD | common_enums::Currency::CDF |
            common_enums::Currency::CLF | common_enums::Currency::COP | common_enums::Currency::CRC | common_enums::Currency::CUC | common_enums::Currency::CUP |
            common_enums::Currency::CVE | common_enums::Currency::CZK | common_enums::Currency::DJF | common_enums::Currency::DOP | common_enums::Currency::DZD |
            common_enums::Currency::EGP | common_enums::Currency::ERN | common_enums::Currency::ETB | common_enums::Currency::FJD | common_enums::Currency::FKP |
            common_enums::Currency::GEL | common_enums::Currency::GHS | common_enums::Currency::GIP | common_enums::Currency::GMD | common_enums::Currency::GNF |
            common_enums::Currency::GTQ | common_enums::Currency::GYD | common_enums::Currency::HNL | common_enums::Currency::HRK | common_enums::Currency::HTG |
            common_enums::Currency::ILS | common_enums::Currency::IQD | common_enums::Currency::IRR | common_enums::Currency::ISK | common_enums::Currency::JMD |
            common_enums::Currency::JOD | common_enums::Currency::KES | common_enums::Currency::KGS | common_enums::Currency::KHR | common_enums::Currency::KMF |
            common_enums::Currency::KPW | common_enums::Currency::KWD | common_enums::Currency::KYD | common_enums::Currency::LAK | common_enums::Currency::LBP |
            common_enums::Currency::LKR | common_enums::Currency::LRD | common_enums::Currency::LSL | common_enums::Currency::LYD | common_enums::Currency::MAD |
            common_enums::Currency::MDL | common_enums::Currency::MGA | common_enums::Currency::MKD | common_enums::Currency::MMK | common_enums::Currency::MNT |
            common_enums::Currency::MOP | common_enums::Currency::MRU | common_enums::Currency::MUR | common_enums::Currency::MVR | common_enums::Currency::MWK |
            common_enums::Currency::MXN | common_enums::Currency::MZN | common_enums::Currency::NAD | common_enums::Currency::NIO | common_enums::Currency::NPR |
            common_enums::Currency::OMR | common_enums::Currency::PAB | common_enums::Currency::PGK | common_enums::Currency::PHP | common_enums::Currency::PKR |
            common_enums::Currency::PYG | common_enums::Currency::QAR | common_enums::Currency::RSD | common_enums::Currency::RUB | common_enums::Currency::RWF |
            common_enums::Currency::SAR | common_enums::Currency::SBD | common_enums::Currency::SCR | common_enums::Currency::SDG | common_enums::Currency::SGD |
            common_enums::Currency::SHP | common_enums::Currency::SLE | common_enums::Currency::SLL | common_enums::Currency::SOS | common_enums::Currency::SRD |
            common_enums::Currency::SSP | common_enums::Currency::STD | common_enums::Currency::STN | common_enums::Currency::SVC | common_enums::Currency::SYP |
            common_enums::Currency::SZL | common_enums::Currency::TJS | common_enums::Currency::TMT | common_enums::Currency::TND | common_enums::Currency::TOP |
            common_enums::Currency::TTD | common_enums::Currency::TWD | common_enums::Currency::TZS | common_enums::Currency::UGX | common_enums::Currency::UYU |
            common_enums::Currency::UZS | common_enums::Currency::VES | common_enums::Currency::VUV | common_enums::Currency::WST | common_enums::Currency::XAF |
            common_enums::Currency::XCD | common_enums::Currency::XOF | common_enums::Currency::XPF | common_enums::Currency::YER | common_enums::Currency::ZMW |
            common_enums::Currency::ZWL | common_enums::Currency::Unspecified => {
                Err(report!(IntegrationError::CurrencyNotSupported {
                    message: currency.to_string(),
                    connector: PAYHOUND_CONNECTOR_DISPLAY,
                    context: payhound_context(&format!(
                        "payhound: Authorize settlement currency `{currency}` is not one of the \
                         currencies Payhound settles in. Supported: {PAYHOUND_SUPPORTED_SETTLEMENT_CURRENCIES}"
                    )),
                }))
            }
        }
    }
}

/// Resolves UCS's two independent `CryptoData` fields onto the single token Payhound expects.
///
/// Payhound encodes asset **and** network in one symbol (`USDT_TRC20`) whereas `CryptoData` carries
/// `pay_currency` and `network` separately. Resolution order:
///
/// 1. `pay_currency` is required. It is fetched through `CryptoData::get_pay_currency`, which
///    already reports the caller-facing path `crypto_data.pay_currency` when absent. Requiring it
///    rather than letting Payhound silently default to Bitcoin makes the misconfiguration visible.
/// 2. If the normalised `pay_currency` already **is** a Payhound symbol, it wins — and a supplied
///    `network` must agree with that symbol's network component. A mismatch is an error, never a
///    silent ignore: dropping the caller's chain choice would put the shopper's funds on the wrong
///    chain.
/// 3. Otherwise, if `network` is present, the composed `{pay_currency}_{network}` token is tried.
/// 4. Otherwise the pair is rejected, naming what was received and enumerating the supported set.
///
/// A network is never appended to a symbol that already has one, and a suffix is never stripped.
pub(super) fn resolve_invoice_currency(
    crypto_data: &CryptoData,
) -> CustomResult<PayhoundInvoiceCurrency, IntegrationError> {
    let pay_currency = crypto_data.get_pay_currency()?;
    let normalized_currency = pay_currency.trim().to_uppercase();
    let normalized_network = crypto_data
        .network
        .as_ref()
        .map(|network| network.trim().to_uppercase());

    let unsupported = |detail: String| {
        report!(IntegrationError::NotSupported {
            message: format!("Crypto currency `{normalized_currency}`"),
            connector: PAYHOUND_CONNECTOR_DISPLAY,
            context: payhound_context(&detail),
        })
    };

    match PayhoundInvoiceCurrency::from_symbol(&normalized_currency) {
        Some(symbol) => match (normalized_network.as_deref(), symbol.network_component()) {
            // No network supplied: the symbol already names the chain.
            (None, _) => Ok(symbol),
            // Symbol carries a network component and the caller agrees with it.
            (Some(network), Some(component)) if network == component => Ok(symbol),
            // Symbol names a chain's native asset; the only network the caller may name is the
            // symbol itself (e.g. pay_currency = "BTC", network = "BTC").
            (Some(network), None) if network == symbol.as_symbol() => Ok(symbol),
            (Some(network), _) => Err(unsupported(format!(
                "payhound: crypto_data.network `{network}` conflicts with the network encoded in \
                 crypto_data.pay_currency `{normalized_currency}`. Payhound accepts exactly one \
                 currency token per invoice, so the conflicting chain choice cannot be honoured. \
                 Supported symbols: {PAYHOUND_SUPPORTED_INVOICE_CURRENCIES}"
            ))),
        },
        None => match normalized_network.as_deref() {
            Some(network) => {
                let composed = format!("{normalized_currency}_{network}");
                PayhoundInvoiceCurrency::from_symbol(&composed).ok_or_else(|| {
                    unsupported(format!(
                        "payhound: neither crypto_data.pay_currency `{normalized_currency}` nor \
                         the composed token `{composed}` is a Payhound invoice currency. \
                         Supported symbols: {PAYHOUND_SUPPORTED_INVOICE_CURRENCIES}"
                    ))
                })
            }
            None => Err(unsupported(format!(
                "payhound: crypto_data.pay_currency `{normalized_currency}` is not a Payhound \
                 invoice currency and no crypto_data.network was supplied to compose one. \
                 Supported symbols: {PAYHOUND_SUPPORTED_INVOICE_CURRENCIES}"
            ))),
        },
    }
}

/// Rejects capture methods Payhound cannot honour.
///
/// Payhound settles a hosted crypto invoice automatically on payment and exposes **no** capture and
/// **no** void endpoint, so accepting a manual-capture Authorize would create a payment that can
/// never be settled or released. `Automatic`, `SequentialAutomatic` and an absent capture method
/// are the auto-capture set used repo-wide.
pub(super) fn ensure_supported_capture_method(
    capture_method: Option<common_enums::CaptureMethod>,
) -> CustomResult<(), IntegrationError> {
    match capture_method {
        Some(common_enums::CaptureMethod::Automatic)
        | Some(common_enums::CaptureMethod::SequentialAutomatic)
        | None => Ok(()),
        Some(common_enums::CaptureMethod::Manual)
        | Some(common_enums::CaptureMethod::ManualMultiple)
        | Some(common_enums::CaptureMethod::Scheduled) => {
            Err(report!(IntegrationError::CaptureMethodNotSupported {
                context: payhound_context(
                    "payhound: Payhound settles hosted crypto invoices automatically and exposes \
                     no capture or void endpoint; only automatic capture is supported",
                ),
            }))
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Authorize request
// ---------------------------------------------------------------------------------------------

/// Body of `POST /api/v1/invoices`.
///
/// No `Default` derive: `currency`, `price` and `invoice_currency` are required and must never be
/// fillable by a default. Every optional field is skipped when `None` rather than serialized as
/// `null` — an explicit `null` changes the SHA-256 digest for no reason and, for the three URL
/// fields, is not the documented way to inherit the merchant-profile default (omission is).
#[derive(Debug, Serialize)]
pub struct PayhoundInvoiceRequest {
    /// Merchant settlement currency.
    pub(super) currency: PayhoundSettlementCurrency,
    /// Invoice amount as a decimal major-unit string, e.g. `"266.45"`.
    pub(super) price: StringMajorUnit,
    /// Crypto asset (and chain) the shopper pays in.
    pub(super) invoice_currency: PayhoundInvoiceCurrency,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) reference: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) callback_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) success_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) cancel_url: Option<String>,
    /// Percentage of the settlement Payhound keeps in BTC.
    ///
    /// Always `None`: this mirrors a merchant-level Payhound setting (Payouts → *Percentage Kept
    /// in BTC*) that UCS has no field for, and sending a fabricated value would override the
    /// merchant's own configuration.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) share_to_keep_in_btc: Option<u8>,
}

/// Resolves the Payhound invoice currency from the payment method data.
///
/// The match is exhaustive with no `_` arm so that adding a `PaymentMethodData` variant to the repo
/// breaks Payhound's build and forces a deliberate decision.
pub(super) fn invoice_currency_from_payment_method<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    payment_method_data: &PaymentMethodData<T>,
) -> CustomResult<PayhoundInvoiceCurrency, IntegrationError> {
    match payment_method_data {
        PaymentMethodData::Crypto(crypto_data) => resolve_invoice_currency(crypto_data),
        PaymentMethodData::Card(_)
        | PaymentMethodData::CardWithNoCvc(_)
        | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
        | PaymentMethodData::WalletProxy(_)
        | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
        | PaymentMethodData::CardRedirect(_)
        | PaymentMethodData::Wallet(_)
        | PaymentMethodData::PayLater(_)
        | PaymentMethodData::BankRedirect(_)
        | PaymentMethodData::BankDebit(_)
        | PaymentMethodData::BankTransfer(_)
        | PaymentMethodData::MandatePayment
        | PaymentMethodData::Reward
        | PaymentMethodData::RealTimePayment(_)
        | PaymentMethodData::Upi(_)
        | PaymentMethodData::Voucher(_)
        | PaymentMethodData::GiftCard(_)
        | PaymentMethodData::PaymentMethodToken(_)
        | PaymentMethodData::OpenBanking(_)
        | PaymentMethodData::NetworkToken(_)
        | PaymentMethodData::MobilePayment(_) => Err(report!(IntegrationError::NotSupported {
            message: get_unimplemented_payment_method_error_message(PAYHOUND_CONNECTOR_DISPLAY),
            connector: PAYHOUND_CONNECTOR_DISPLAY,
            context: payhound_context(
                "payhound: Payhound is a hosted crypto invoice gateway and accepts only \
                     PaymentMethodData::Crypto; it has no card, wallet or bank rails",
            ),
        })),
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PayhoundRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PayhoundInvoiceRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: PayhoundRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let request = &item.router_data.request;
        let common = &item.router_data.resource_common_data;

        ensure_supported_capture_method(request.capture_method)?;

        let invoice_currency = invoice_currency_from_payment_method(&request.payment_method_data)?;
        let currency = PayhoundSettlementCurrency::try_from(request.money.currency())?;
        // Payhound's `price` is a decimal major-unit string ("266.45"); minor units would be
        // rejected as a wildly different amount.
        let price = convert_amount(item.connector.amount_converter, &request.money)?;

        Ok(Self {
            currency,
            price,
            invoice_currency,
            // Shown to the shopper on the hosted invoice page. Only populated from a descriptor the
            // merchant actually supplied — never fabricated.
            name: request
                .billing_descriptor
                .as_ref()
                .and_then(|descriptor| descriptor.statement_descriptor.clone()),
            description: common.description.clone(),
            // Echoed back by Payhound and read back as `connector_response_reference_id`.
            reference: Some(common.connector_request_reference_id.clone()),
            callback_url: request.webhook_url.clone(),
            success_url: request.router_return_url.clone(),
            // UCS carries a single return URL, so success and cancel deliberately point at the same
            // place; this duplication is not a copy-paste slip.
            cancel_url: request.router_return_url.clone(),
            share_to_keep_in_btc: None,
        })
    }
}

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<PayhoundInvoiceResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PayhoundInvoiceResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response: payhound_response,
            router_data,
            http_code,
        } = item;

        let outcome = payhound_invoice_outcome(
            &payhound_response,
            http_code,
            Some(router_data.request.money.currency()),
        )?;
        let response = payhound_payments_response(
            &payhound_response,
            &outcome,
            http_code,
            PayhoundRedirectRequirement::Required,
        )?;

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status: outcome.status,
                captured_money: outcome.amount_captured,
                ..router_data.resource_common_data
            },
            response,
            ..router_data
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------------------------

/// Payhound's error envelope. Every 4xx/5xx body is exactly `{"message": "<text>"}` — there is no
/// `code`, `error`, `errors[]` or `type` field, and Payhound never signals an error inside a 2xx
/// envelope, so there is no in-band error branch to write.
#[derive(Debug, Serialize, Deserialize)]
pub struct PayhoundErrorResponse {
    /// Human-readable failure description.
    pub message: String,
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Payhound<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Payhound),
    flow: Authorize,
    source: PayhoundInvoiceStatus,
    mapping: |_status| {
        PayhoundInvoiceStatus::Completed | PayhoundInvoiceStatus::Overpaid => success(Charged),
        PayhoundInvoiceStatus::Pending => non_terminal(AuthenticationPending),
        PayhoundInvoiceStatus::Underpaid | PayhoundInvoiceStatus::Unknown => non_terminal(Pending),
        PayhoundInvoiceStatus::Aborted | PayhoundInvoiceStatus::Timeout => failure(Failure),
    },
    runtime: {
        request: PaymentsAuthorizeData<T>,
        response: PayhoundInvoiceResponse,
        source: |_common, _request, response, _http_status_code| Ok(response.status),
    },
}
