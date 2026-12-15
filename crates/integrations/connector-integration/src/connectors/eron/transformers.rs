use std::ops::Deref;

use common_enums::{AttemptStatus, CountryAlpha2, Currency};
use common_utils::{
    pii::{self, Email},
    request::Method,
    types::{AmountConvertor, FloatMajorUnit},
};
use domain_types::{
    connector_flow::{Authorize, PSync, RSync, Refund},
    connector_types::{
        PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData, PaymentsSyncData,
        RawConnectorStatus, RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData,
        ResponseId,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::{
        BankTransferData, CardRedirectData, CustomerDocumentDetails, DocumentKind,
        PaymentMethodData, PaymentMethodDataTypes,
    },
    router_data::ConnectorSpecificConfig,
    router_data_v2::RouterDataV2,
    router_response_types::RedirectForm,
    utils,
};
use error_stack::ResultExt;
use hyperswitch_masking::{PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use crate::{connectors::eron::EronRouterData, types::ResponseRouterData};

mod common;
mod psync;
mod refund;
mod rsync;

use common::*;
pub use psync::*;
pub use refund::*;
pub use rsync::*;

/// The Eron `payment_method` codes this integration can emit.
///
/// Eron's own catalogue of method codes is an open, per-country set
/// published on its coverage page — but that is not what this enum models. It
/// models only the codes *this connector emits*, which is a closed set:
///
/// * WebPay (Transbank, Chile) — `PaymentMethodData::CardRedirect(Webpay {})`,
///   or the generic `CardRedirect(CardRedirect {})` that Hyperswitch sends.
/// * The Mexican and Brazilian methods whose Eron payment type is
///   `BANK_TRANSFER` **and** that need no `reported_info` —
///   `PaymentMethodData::BankTransfer(LocalBankTransfer { .. })`. Tech spec
///   §"Per-country bank payment-method codes": only `BANK_TRANSFER`-typed
///   methods are candidates for `LocalBankTransfer`; `BANK_DEPOSIT` methods and
///   the bank methods that require `reported_info` (BR `BB`, `B`) are excluded
///   because no UCS field carries the customer's bank account (UNDECIDED #3,
///   option a). Chile has no `BANK_TRANSFER`-typed method at all.
///
/// The wire code is declared once per variant with `#[strum(serialize = ..)]`:
/// [`EronPaymentMethod::code`] and `Serialize` both read it, so WebPay still
/// serializes as `"WP"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, strum::IntoStaticStr)]
#[serde(into = "&'static str")]
pub enum EronPaymentMethod {
    /// Chile, card redirect.
    #[strum(serialize = "WP")]
    Webpay,
    /// SPEI, Mexico, Bank Transfer.
    #[strum(serialize = "SE")]
    Spei,
    /// CoDi, Mexico, Bank Transfer.
    #[strum(serialize = "COD")]
    Codi,
    /// Banamex, Mexico, Bank Transfer.
    #[strum(serialize = "BM")]
    Banamex,
    /// Santander SuperNet, Mexico, Bank Transfer.
    #[strum(serialize = "STS")]
    SantanderSupernet,
    /// Afirme online banking, Mexico, Bank Transfer.
    #[strum(serialize = "AF")]
    Afirme,
    /// Banorte online banking, Mexico, Bank Transfer.
    #[strum(serialize = "BQL")]
    Banorte,
    /// Pix, Brazil, BANK_TRANSFER.
    #[strum(serialize = "IX")]
    Pix,
    /// Itaú, Brazil, BANK_TRANSFER. Requires the payer address.
    #[strum(serialize = "I")]
    Itau,
    /// Nubank, Brazil, BANK_TRANSFER.
    #[strum(serialize = "NU")]
    Nubank,
    /// MercadoPago, Brazil, BANK_TRANSFER. (`ME` is a *wallet* in Mexico,
    /// which is why codes are only ever resolved together with the billing
    /// country.)
    #[strum(serialize = "ME")]
    MercadoPago,
}

impl EronPaymentMethod {
    /// The Eron `payment_method` code sent on `POST /v3/deposits`.
    pub fn code(self) -> &'static str {
        self.into()
    }

    fn name(self) -> &'static str {
        match self {
            Self::Webpay => "WebPay",
            Self::Spei => "SPEI",
            Self::Codi => "CoDi",
            Self::Banamex => "Banamex",
            Self::SantanderSupernet => "Santander SuperNet",
            Self::Afirme => "Afirme",
            Self::Banorte => "Banorte",
            Self::Pix => "Pix",
            Self::Itau => "Itaú",
            Self::Nubank => "Nubank",
            Self::MercadoPago => "MercadoPago",
        }
    }

    /// The single country each emitted method is offered in.
    fn country(self) -> CountryAlpha2 {
        match self {
            Self::Webpay => CountryAlpha2::CL,
            Self::Spei
            | Self::Codi
            | Self::Banamex
            | Self::SantanderSupernet
            | Self::Afirme
            | Self::Banorte => CountryAlpha2::MX,
            Self::Pix | Self::Itau | Self::Nubank | Self::MercadoPago => CountryAlpha2::BR,
        }
    }

    /// Tech spec §"Country specifications": every documented country accepts
    /// its local currency or USD (CL: CLP/USD, MX: MXN/USD, BR: BRL/USD).
    fn local_currency(self) -> Currency {
        match self {
            Self::Webpay => Currency::CLP,
            Self::Spei
            | Self::Codi
            | Self::Banamex
            | Self::SantanderSupernet
            | Self::Afirme
            | Self::Banorte => Currency::MXN,
            Self::Pix | Self::Itau | Self::Nubank | Self::MercadoPago => Currency::BRL,
        }
    }

    /// Tech spec §"Per-country bank payment-method codes", Brazil table:
    /// Itaú (`I`) requires street, city, state and zip_code.
    fn requires_payer_address(self) -> bool {
        matches!(self, Self::Itau)
    }

    /// WebPay is a mandatory redirect, so its three return URLs are required.
    /// Bank transfers can be completed from the instructions alone (Embedded
    /// Checkout), so the URLs are sent only when present (UNDECIDED #6, option b).
    fn requires_return_url(self) -> bool {
        match self {
            Self::Webpay => true,
            Self::Spei
            | Self::Codi
            | Self::Banamex
            | Self::SantanderSupernet
            | Self::Afirme
            | Self::Banorte
            | Self::Pix
            | Self::Itau
            | Self::Nubank
            | Self::MercadoPago => false,
        }
    }

    /// Resolves the Eron bank-transfer code for a `LocalBankTransfer`
    /// (UNDECIDED #1, options a + b).
    ///
    /// `LocalBankTransfer.bank_code`, when present, is read as the Eron
    /// method code and validated against the closed per-country allow-list.
    /// When absent, the country's default is used: SPEI (`SE`) for Mexico and
    /// Pix (`IX`) for Brazil — the methods of the spec's own bank-transfer
    /// request/response examples. Anything else fails locally rather than as an
    /// opaque `401 PAYMENT_METHOD_NOT_FOUND` from Eron.
    fn from_local_bank_transfer(
        bank_code: Option<&str>,
        country: CountryAlpha2,
    ) -> Result<Self, error_stack::Report<IntegrationError>> {
        let requested = bank_code.map(str::trim).filter(|code| !code.is_empty());

        let Some(code) = requested else {
            return match country {
                CountryAlpha2::MX => Ok(Self::Spei),
                CountryAlpha2::BR => Ok(Self::Pix),
                // `NotSupported` renders as "{message} is not supported by {connector}",
                // so every message in this file is a noun phrase with any guidance in
                // parentheses — never a sentence that already says "not supported".
                _ => Err(error_stack::report!(IntegrationError::NotSupported {
                    message: format!(
                        "LocalBankTransfer in billing country {country} (Eron bank \
                         transfer is offered in MX and BR only)"
                    ),
                    connector: "eron",
                    context: IntegrationErrorContext::default(),
                })),
            };
        };

        match (country, code.to_ascii_uppercase().as_str()) {
            (CountryAlpha2::MX, "SE") => Ok(Self::Spei),
            (CountryAlpha2::MX, "COD") => Ok(Self::Codi),
            (CountryAlpha2::MX, "BM") => Ok(Self::Banamex),
            (CountryAlpha2::MX, "STS") => Ok(Self::SantanderSupernet),
            (CountryAlpha2::MX, "AF") => Ok(Self::Afirme),
            (CountryAlpha2::MX, "BQL") => Ok(Self::Banorte),
            (CountryAlpha2::BR, "IX") => Ok(Self::Pix),
            (CountryAlpha2::BR, "I") => Ok(Self::Itau),
            (CountryAlpha2::BR, "NU") => Ok(Self::Nubank),
            (CountryAlpha2::BR, "ME") => Ok(Self::MercadoPago),
            _ => Err(error_stack::report!(IntegrationError::NotSupported {
                message: format!(
                    "LocalBankTransfer bank_code {code:?} in billing country {country} \
                     (accepted codes: MX SE, COD, BM, STS, AF, BQL; BR IX, I, NU, ME)"
                ),
                connector: "eron",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Send one of the accepted Eron bank-transfer codes for the \
                         billing country, or omit bank_code to use SPEI (MX) or Pix (BR). \
                         BANK_DEPOSIT methods and methods that require reported_info (such \
                         as BB or B) cannot be requested through LocalBankTransfer."
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })),
        }
    }
}

impl TryFrom<&CardRedirectData> for EronPaymentMethod {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(card_redirect_data: &CardRedirectData) -> Result<Self, Self::Error> {
        match card_redirect_data {
            // WebPay is the only card-redirect product Eron offers, so the
            // generic `CardRedirect {}` marker resolves to it unambiguously.
            // Hyperswitch has no `Webpay` card-redirect variant: its Eron
            // configuration enables `card_redirect` / `card_redirect`, which
            // reaches UCS as `CardRedirect {}`. Rejecting it would make WebPay
            // unreachable from Hyperswitch. Guard 2 still pins the payment to a
            // Chilean billing address and CLP/USD.
            CardRedirectData::Webpay {} | CardRedirectData::CardRedirect {} => Ok(Self::Webpay),
            CardRedirectData::Knet {}
            | CardRedirectData::Benefit {}
            | CardRedirectData::MomoAtm {} => {
                Err(error_stack::report!(IntegrationError::NotImplemented(
                    "Eron only supports PaymentMethodData::CardRedirect(Webpay {}) or \
                     the generic CardRedirect {} (both sent as WebPay)"
                        .to_string(),
                    IntegrationErrorContext::default(),
                )))
            }
        }
    }
}

/// The `payer.document_type` values this integration can emit.
///
/// * `Rut` — Chile (WebPay). `DocumentKind` has no `Rut` variant, so
///   `DocumentKind::Other` + a Chilean billing country is its only spelling.
/// * `Cpf` / `Cnpj` — Brazil (bank transfer). Tech spec §"Country
///   specifications": BR document type `CPF`, with `CNPJ` referenced by KYC
///   reason code 114 and by Pix `payer_document_type`.
///
/// Mexico has four document types (`CURP`, `RFC`, `IFE`, `PASS`) and
/// `DocumentKind` distinguishes none of them, so a Mexican payer is sent
/// **without** `document_type` — exactly as the spec's verbatim SPEI request
/// does (UNDECIDED #2, option b for MX / option a for CL and BR).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EronDocumentType {
    Rut,
    Cpf,
    Cnpj,
}

// =============================================================================
// AUTH
// =============================================================================

/// Eron Deposits v3 credentials.
///
/// * `api_key`    — the merchant **API Key**. Sent verbatim as `X-Login` on
///   every call — `POST /v3/deposits`, `GET /v3/deposits/{id}`,
///   `POST /v3/refunds` and `GET /v3/refunds/{id}` — and is the second
///   component of the signed string.
/// * `api_secret` — the **API Signature**. HMAC-SHA256 key; never transmitted.
///
/// `ConnectorSpecificConfig::Eron::key1` (the read-only API Key) is
/// deliberately not read. Eron's read-only key is a `Bearer` token for
/// endpoints such as `/v3/exchange_rates`; the deposit and refund status
/// endpoints reject it as `X-Login` with `401 {code: 100, INVALID_CREDENTIALS}`
/// whatever it is signed with. Their documentation names the merchant
/// "X-Login API Key" for both status endpoints.
#[derive(Debug, Clone)]
pub struct EronAuthType {
    pub api_key: Secret<String>,
    pub api_secret: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for EronAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Eron {
                api_key,
                api_secret,
                ..
            } => Ok(Self {
                api_key: api_key.to_owned(),
                api_secret: api_secret.to_owned(),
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
// ERROR
// =============================================================================

/// `details` is `["..."]` on deposit creation and a single nullable string on
/// deposit status. Untagged so one type covers both.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum EronErrorDetails {
    Many(Vec<String>),
    One(String),
}

impl EronErrorDetails {
    fn joined(&self) -> Option<String> {
        match self {
            Self::Many(details) if details.is_empty() => None,
            Self::Many(details) => Some(details.join(", ")),
            Self::One(detail) if detail.is_empty() => None,
            Self::One(detail) => Some(detail.clone()),
        }
    }
}

/// The error payload itself, in the shape shared by both envelopes once the
/// nesting is stripped.
///
/// `code` is an **integer** on `POST /v3/deposits`
/// (`{code: 201, description, details: [..]}`) and a **string** on
/// `GET /v3/deposits/{id}` (`ApiError.error.code`), so it is kept as an
/// untyped `Value` and stringified only when the ErrorResponse is built.
/// `description` / `message` are the two spellings of the same field.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EronErrorBody {
    pub code: Option<serde_json::Value>,
    pub description: Option<String>,
    pub message: Option<String>,
    pub details: Option<EronErrorDetails>,
    #[serde(rename = "type")]
    pub error_type: Option<String>,
    /// KYC rejections (`303 USER_REJECTED_KYC_CHECK`) carry the fraud reason
    /// here, e.g. `"Underage user detected"` (tech spec §"Error Response Body
    /// Format"). It is the only field that says *why* the payer was rejected.
    #[serde(rename = "reason")]
    pub kyc_reason: Option<String>,
    /// The KYC fraud reason code (e.g. `105`). Documented as a number but
    /// kept untyped, like `code`.
    pub reason_code: Option<serde_json::Value>,
}

fn json_scalar_to_string(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(value) => value.clone(),
        other => other.to_string(),
    }
}

impl EronErrorBody {
    pub fn code_string(&self) -> Option<String> {
        self.code.as_ref().map(json_scalar_to_string)
    }

    pub fn message_string(&self) -> Option<String> {
        self.description.clone().or_else(|| self.message.clone())
    }

    /// The KYC fraud reason, suffixed with its reason code when present.
    fn kyc_reason_string(&self) -> Option<String> {
        let reason = self
            .kyc_reason
            .as_deref()
            .filter(|reason| !reason.is_empty())?;
        Some(match self.reason_code.as_ref() {
            Some(reason_code) => {
                format!(
                    "{reason} (reason_code {})",
                    json_scalar_to_string(reason_code)
                )
            }
            None => reason.to_string(),
        })
    }

    pub fn reason(&self) -> Option<String> {
        self.details
            .as_ref()
            .and_then(|details| details.joined())
            .or_else(|| self.kyc_reason_string())
            .or_else(|| self.error_type.clone())
            .or_else(|| self.message_string())
    }
}

/// Eron answers with two structurally different error envelopes on the
/// same connector:
///
/// * `POST /v3/deposits` → flat `{code: integer, description, details: [string]}`
/// * `GET /v3/deposits/{id}` → nested `ApiError`
///   `{"error": {code: string, message, details: string|null}}`
///
/// `build_error_response` is a single shared `ConnectorCommon` method, so both
/// must parse. `Nested` is listed first because every field of `EronErrorBody`
/// is optional — `Flat` would otherwise swallow the nested envelope and produce
/// an all-`None` error.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum EronErrorResponse {
    Nested { error: EronErrorBody },
    Flat(EronErrorBody),
}

impl EronErrorResponse {
    pub fn body(&self) -> &EronErrorBody {
        match self {
            Self::Nested { error } => error,
            Self::Flat(error) => error,
        }
    }
}

// =============================================================================
// REQUEST
// =============================================================================

/// `POST {base}/v3/deposits` — Eron "OneShot" deposit creation for the
/// WebPay (`WP`) redirect method and for local bank transfers (`SE`, `IX`, ...).
/// Field names are snake_case exactly as documented; `amount` is a JSON
/// **number in major units**.
///
/// There are **no card fields on this endpoint**: WebPay is a hosted redirect,
/// Transbank collects the card details and runs its own authentication; a bank
/// transfer is pushed by the customer from their own bank.
#[derive(Debug, Serialize)]
pub struct EronPaymentsRequest {
    pub country: CountryAlpha2,
    pub amount: FloatMajorUnit,
    pub currency: Currency,
    pub invoice_id: String,
    pub payer: EronPayer,
    /// Serializes as the Eron method code (`"WP"`, `"SE"`, `"IX"`, ...).
    pub payment_method: EronPaymentMethod,
    /// Always sent for WebPay: it is a mandatory redirect, and
    /// `get_router_return_url()` fails the request locally rather than letting
    /// a deposit be created that the customer cannot return from. For bank
    /// transfers they are sent only when the caller supplied a return URL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub success_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub back_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_ip: Option<Secret<String, pii::IpAddress>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Where Eron POSTs `{"deposit_id": N}` on every status change. Eron only
    /// accepts HTTPS, so a plain-HTTP webhook URL is dropped rather than
    /// failing the deposit; status then resolves by PSync alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notification_url: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct EronPayer {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub document: Secret<String>,
    /// Always present for WebPay (`RUT`) and Brazil (`CPF`/`CNPJ`); omitted for
    /// Mexico — see [`EronDocumentType`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document_type: Option<EronDocumentType>,
    pub email: Email,
    pub first_name: Secret<String>,
    pub last_name: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<EronPayerAddress>,
}

#[derive(Debug, Serialize)]
pub struct EronPayerAddress {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub street: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub city: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zip_code: Option<Secret<String>>,
}

/// A customer document that fails Eron's format rule for the billing
/// country. The cause goes into `additional_context`, so a bad CPF, a bad CNPJ
/// and a malformed Mexican document stay distinguishable at the gRPC boundary
/// instead of collapsing into one bare `InvalidDataFormat`. The document number
/// itself is never echoed.
fn invalid_payer_document(reason: String) -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::InvalidDataFormat {
        field_name: "payer.document",
        context: IntegrationErrorContext {
            suggested_action: Some(
                "Send customer_document_details.document_number in the format Eron \
                 accepts for the billing country: BR CPF (11 digits) or CNPJ (14 digits) with \
                 valid check digits, separators allowed; MX 7-18 letters and digits."
                    .to_string(),
            ),
            additional_context: Some(reason),
            ..Default::default()
        },
    })
}

/// Brazil: separators stripped, check digits validated.
fn brazilian_payer_document(
    document: &CustomerDocumentDetails,
    document_type: EronDocumentType,
    label: &str,
) -> Result<(Option<EronDocumentType>, Secret<String>), error_stack::Report<IntegrationError>> {
    let digits: String = document
        .document_number
        .peek()
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    document.document_type.validate(&digits).map_err(|_| {
        invalid_payer_document(format!(
            "{label} has {} digits after removing separators and failed the length or \
             check-digit validation",
            digits.len()
        ))
    })?;
    Ok((Some(document_type), Secret::new(digits)))
}

/// Maps the UCS customer document onto Eron's `payer.document` /
/// `payer.document_type` pair for the billing country, normalising and
/// validating the number locally (tech spec §"Country specifications").
///
/// * `Other` + CL → `RUT`, mod-11 validated. `DocumentKind` carries no `Rut`
///   variant, so this is the only spelling a RUT has. WebPay-only.
/// * `Cpf` + BR → `CPF`, `Cnpj` + BR → `CNPJ`: separators stripped, check digits
///   validated ("CPF: numeric, length 11, validate verifier digits").
/// * `Other` + MX → no `document_type` (CURP/RFC/IFE/PASS cannot be told
///   apart from `DocumentKind`); the number must be alphanumeric, 7–18
///   characters.
///
/// Every other combination is rejected locally: sending it would only come back
/// as `411 INVALID_USER_DOCUMENT` or a `201` bean-validation error.
fn eron_payer_document(
    document: &CustomerDocumentDetails,
    country: CountryAlpha2,
) -> Result<(Option<EronDocumentType>, Secret<String>), error_stack::Report<IntegrationError>> {
    match (document.document_type, country) {
        (DocumentKind::Other, CountryAlpha2::CL) => Ok((
            Some(EronDocumentType::Rut),
            crate::utils::validate_and_normalize_chilean_rut(&document.document_number)?,
        )),
        (DocumentKind::Cpf, CountryAlpha2::BR) => {
            brazilian_payer_document(document, EronDocumentType::Cpf, "CPF")
        }
        (DocumentKind::Cnpj, CountryAlpha2::BR) => {
            brazilian_payer_document(document, EronDocumentType::Cnpj, "CNPJ")
        }
        (DocumentKind::Other, CountryAlpha2::MX) => {
            let normalized = document.document_number.peek().trim().to_ascii_uppercase();
            // Characters, not bytes: the error message below reports the same
            // unit, and Eron documents the limit as a character count.
            let length = normalized.chars().count();
            if !(7..=18).contains(&length) || !normalized.chars().all(|c| c.is_ascii_alphanumeric())
            {
                return Err(invalid_payer_document(format!(
                    "a Mexican document (CURP, RFC, IFE or passport) must be 7-18 ASCII \
                     letters and digits; received {length} characters"
                )));
            }
            Ok((None, Secret::new(normalized)))
        }
        (kind, country) => Err(error_stack::report!(IntegrationError::NotSupported {
            message: format!("customer document type {kind:?} for billing country {country}"),
            connector: "eron",
            context: IntegrationErrorContext::default(),
        })),
    }
}

/// `payer.id` is constrained to `^[A-Za-z0-9]*$` (max 128). UCS customer ids may
/// contain separators, so anything that does not fit is dropped — Eron then
/// autogenerates the payer id.
fn sanitize_payer_id(customer_id: Option<String>) -> Option<String> {
    customer_id.filter(|id| {
        !id.is_empty() && id.len() <= 128 && id.chars().all(|c| c.is_ascii_alphanumeric())
    })
}

/// `language` is ISO 639-1, length 2, one of `es`, `en`, `pt`, `ja` (tech spec
/// §"Request Parameters — top level"). `browser_info.language` carries a BCP 47
/// tag such as `es-MX`, so only its primary subtag is sent, and only when
/// Eron supports it — the field is optional, so anything else is omitted
/// rather than rejected.
fn eron_language(language: Option<String>) -> Option<String> {
    language.and_then(|tag| {
        let primary = tag.split(['-', '_']).next()?.trim().to_ascii_lowercase();
        matches!(primary.as_str(), "es" | "en" | "pt" | "ja").then_some(primary)
    })
}

/// Eron caps `description` at 100 characters (tech spec §"Request
/// Parameters — top level"). It is display text shown to the customer, carrying
/// no identity and no routing meaning, so an over-long merchant description is
/// truncated rather than forwarded — forwarding it would make Eron reject the
/// whole deposit with a `201` bean-validation error. Same rule as the refund
/// `comments` below.
const ERON_DESCRIPTION_MAX_LEN: usize = 100;

fn eron_description(description: Option<&str>) -> Option<String> {
    description.and_then(|description| {
        let truncated: String = description.chars().take(ERON_DESCRIPTION_MAX_LEN).collect();
        (!truncated.is_empty()).then_some(truncated)
    })
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EronRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for EronPaymentsRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: EronRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;

        // --- Guard 1: payment method -----------------------------------------
        // WebPay is a hosted redirect — Transbank collects the card details on
        // its own page, so the only representable domain shape is the empty
        // `Webpay` marker (or the generic `CardRedirect {}` marker, which is
        // how Hyperswitch sends it). No card data may reach this endpoint.
        //
        // A local bank transfer carries no country and at most a `bank_code`,
        // so its Eron code is resolved together with the billing country.
        let payment_method = match &request.payment_method_data {
            PaymentMethodData::CardRedirect(card_redirect_data) => {
                EronPaymentMethod::try_from(card_redirect_data)?
            }
            PaymentMethodData::BankTransfer(bank_transfer_data) => {
                match bank_transfer_data.deref() {
                    BankTransferData::LocalBankTransfer { bank_code } => {
                        let country = *router_data
                            .resource_common_data
                            .get_billing_address()?
                            .get_country()?;
                        EronPaymentMethod::from_local_bank_transfer(bank_code.as_deref(), country)?
                    }
                    BankTransferData::AchBankTransfer {}
                    | BankTransferData::SepaBankTransfer {}
                    | BankTransferData::BacsBankTransfer {}
                    | BankTransferData::MultibancoBankTransfer {}
                    | BankTransferData::PermataBankTransfer {}
                    | BankTransferData::BcaBankTransfer {}
                    | BankTransferData::BniVaBankTransfer {}
                    | BankTransferData::BriVaBankTransfer {}
                    | BankTransferData::CimbVaBankTransfer {}
                    | BankTransferData::DanamonVaBankTransfer {}
                    | BankTransferData::MandiriVaBankTransfer {}
                    | BankTransferData::Pix { .. }
                    | BankTransferData::Pse {}
                    | BankTransferData::InstantBankTransfer {}
                    | BankTransferData::InstantBankTransferFinland {}
                    | BankTransferData::InstantBankTransferPoland {}
                    | BankTransferData::IndonesianBankTransfer { .. } => {
                        return Err(error_stack::report!(IntegrationError::NotImplemented(
                            "Eron only supports \
                             PaymentMethodData::BankTransfer(LocalBankTransfer { .. }) among \
                             bank transfers"
                                .to_string(),
                            IntegrationErrorContext::default(),
                        )))
                    }
                }
            }
            _ => {
                return Err(error_stack::report!(IntegrationError::NotImplemented(
                    "Eron only supports PaymentMethodData::CardRedirect(Webpay {}) or the \
                     generic CardRedirect {} (both sent as WebPay), and \
                     PaymentMethodData::BankTransfer(LocalBankTransfer { .. }) — no card data \
                     is sent to /v3/deposits"
                        .to_string(),
                    IntegrationErrorContext::default(),
                )))
            }
        };

        // --- Guard 2: billing country ----------------------------------------
        // Every emitted method is offered in exactly one country: WebPay in
        // Chile, the bank-transfer codes in Mexico or Brazil.
        let billing = router_data.resource_common_data.get_billing_address()?;
        let country = *billing.get_country()?;
        let method_country = payment_method.country();
        if country != method_country {
            return Err(error_stack::report!(IntegrationError::NotSupported {
                message: format!(
                    "{name} ({code}) in billing country {country} ({name} is offered in \
                     {method_country} only)",
                    name = payment_method.name(),
                    code = payment_method.code(),
                ),
                connector: "eron",
                context: IntegrationErrorContext::default(),
            }));
        }

        // --- Guard 3: currency -----------------------------------------------
        // Local currency or USD (CL: CLP/USD, MX: MXN/USD, BR: BRL/USD).
        let local_currency = payment_method.local_currency();
        if request.currency != local_currency && request.currency != Currency::USD {
            return Err(error_stack::report!(IntegrationError::NotSupported {
                message: format!(
                    "currency {} for {} ({}) (accepted: {local_currency}, USD)",
                    request.currency,
                    payment_method.name(),
                    payment_method.code(),
                ),
                connector: "eron",
                context: IntegrationErrorContext::default(),
            }));
        }

        // --- Guard 4: capture method -----------------------------------------
        // Eron documents no capture endpoint at all — deposits are
        // sale-only. Reject a manual-capture request before it reaches Eron.
        if !request.is_auto_capture() {
            return Err(error_stack::report!(IntegrationError::NotImplemented(
                "manual capture is not supported by Eron (no capture endpoint)".to_string(),
                IntegrationErrorContext::default(),
            )));
        }

        let amount = utils::convert_amount(item.connector.amount_converter, &request.money)?;

        let document = request.get_customer_document_details()?;
        let (document_type, document_number) = eron_payer_document(&document, country)?;

        let payer_address = {
            let street = billing.get_optional_line1();
            let city = billing.get_optional_city();
            let state = billing.get_optional_state();
            let zip_code = billing.get_optional_zip();
            // Itaú: the shared address getters fail with `MissingRequiredField`
            // naming the first absent field.
            if payment_method.requires_payer_address() {
                billing.get_line1()?;
                billing.get_city()?;
                billing.get_state()?;
                billing.get_zip()?;
            }
            if street.is_some() || city.is_some() || state.is_some() || zip_code.is_some() {
                Some(EronPayerAddress {
                    street,
                    city,
                    state,
                    zip_code,
                })
            } else {
                None
            }
        };

        // UCS carries a single return URL; Eron wants three. All three land back
        // on the same HS redirect-sync endpoint, which is what triggers PSync.
        //
        // WebPay: required, not optional. It is a mandatory redirect; dropping
        // the three URLs would strand the customer on Transbank with nowhere to
        // return, and HS would never receive the redirect-sync that starts
        // PSync. Failing locally is the only honest outcome.
        //
        // Bank transfer: sent when present. The customer can pay from the
        // `payment_info` instructions alone (Embedded Checkout), so a missing
        // return URL is not a reason to refuse the deposit.
        let return_url = if payment_method.requires_return_url() {
            Some(request.get_router_return_url()?)
        } else {
            request.router_return_url.clone()
        };

        Ok(Self {
            country,
            amount,
            currency: request.currency,
            invoice_id: sanitize_invoice_id(
                &router_data
                    .resource_common_data
                    .connector_request_reference_id,
            ),
            payer: EronPayer {
                id: sanitize_payer_id(
                    request
                        .customer_id
                        .as_ref()
                        .map(|customer_id| customer_id.get_string_repr().to_string()),
                ),
                document: document_number,
                document_type,
                email: request.get_email()?,
                first_name: billing.get_first_name()?.clone(),
                last_name: billing.get_last_name()?.clone(),
                phone: router_data
                    .resource_common_data
                    .get_optional_billing()
                    .and_then(|address| address.phone.as_ref())
                    .and_then(|phone| phone.get_number_with_country_code().ok()),
                address: payer_address,
            },
            payment_method,
            success_url: return_url.clone(),
            back_url: return_url.clone(),
            error_url: return_url,
            client_ip: request.get_ip_address_as_optional(),
            description: eron_description(router_data.resource_common_data.description.as_deref()),
            language: eron_language(request.get_optional_language_from_browser_info()),
            notification_url: request
                .webhook_url
                .clone()
                .filter(|url| url.starts_with("https://")),
        })
    }
}

// =============================================================================
// AUTHORIZE RESPONSE
// =============================================================================

/// The 201 `oneOf` declares `checkout_type` with **no enum**, so an unannounced
/// value must not break deserialization. It is informational only — the flow
/// decision is driven off `redirect_url`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EronCheckoutType {
    Hosted,
    OneShot,
    #[serde(other)]
    Unknown,
}

/// `201` from `POST /v3/deposits`. The HOSTED and ONE_SHOT branches of the
/// documented `oneOf` differ only by the extra `payment_info` (and `iframe`),
/// so one struct with everything optional covers both.
///
/// There is no result/decline field on this response — a rejected deposit
/// arrives as an HTTP 400 (handled by `build_error_response`) or later as
/// `DECLINED` on PSync. `AttemptStatus::Charged` is therefore unreachable here.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EronPaymentsResponse {
    pub deposit_id: i64,
    pub checkout_type: Option<EronCheckoutType>,
    pub redirect_url: Option<url::Url>,
    /// Whether the checkout page may be embedded in an iframe.
    pub iframe: Option<bool>,
    /// Eron's payer id. Never read; `Secret` like `EronSyncResponse::user_id`.
    pub user_id: Option<Secret<String>>,
    pub merchant_invoice_id: Option<String>,
    /// ONE_SHOT only: the payment instructions for the chosen method.
    pub payment_info: Option<EronPaymentInfo>,
}

/// `payment_info` of a ONE_SHOT `201` (tech spec §"Response 201 — Created
/// (ONE_SHOT)").
///
/// Deliberately permissive — the deposit already exists by the time this is
/// parsed, and a failure here would discard its `deposit_id`:
///
/// * `type` is informational only: the spec documents SPEI and Pix with both
///   `VOUCHER` and `BANK_TRANSFER`, so nothing branches on it, and an
///   unannounced value degrades to [`EronPaymentInfoType::Unknown`].
/// * `expiration_date` / `created_at` arrive both as `2025-07-27 19:57:40` and
///   as `2020-06-17T07:04:16Z`, so they are kept as strings.
/// * `metadata` / `secondary_metadata` are method-specific (CLABE, agency,
///   account, CNPJ, Pix QR code, digitable line, and the payer's own document
///   and name) and `reference` is typed string but emitted as an integer, so
///   both are kept as raw JSON. They are `Secret`: the payer's CPF and name and
///   the CLABE must not reach the logs or the masked typed connector response.
///   Serializing them into `connector_metadata` still writes the plain JSON.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EronPaymentInfo {
    #[serde(rename = "type")]
    pub payment_type: Option<EronPaymentInfoType>,
    pub payment_method: Option<String>,
    pub payment_method_name: Option<String>,
    /// The exact amount the customer must pay — may differ from the requested
    /// amount when fees or surcharges are on the payer.
    pub amount: Option<FloatMajorUnit>,
    pub currency: Option<Currency>,
    pub expiration_date: Option<String>,
    pub created_at: Option<String>,
    pub metadata: Option<pii::SecretSerdeValue>,
    pub secondary_metadata: Option<pii::SecretSerdeValue>,
}

/// `payment_info.type` of a ONE_SHOT `201`. Informational only, see
/// [`EronPaymentInfo`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EronPaymentInfoType {
    Voucher,
    BankTransfer,
    #[serde(other)]
    Unknown,
}

/// Serialized into `connector_metadata` (gRPC `connector_feature_data`) when a
/// ONE_SHOT deposit carries `payment_info`, so the caller can render the
/// bank-transfer instructions itself — Eron's recommended "Embedded
/// Checkout" — instead of, or as well as, redirecting to `redirect_url`.
#[derive(Debug, Serialize)]
pub struct EronDepositInstructionsMetadata<'a> {
    pub checkout_type: Option<EronCheckoutType>,
    pub iframe: Option<bool>,
    pub payment_info: &'a EronPaymentInfo,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<EronPaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<EronPaymentsResponse, Self>) -> Result<Self, Self::Error> {
        let response = item.response;
        let deposit_id = response.deposit_id.to_string();

        // Status is driven off `redirect_url`, NOT `checkout_type`: the OpenAPI
        // declares no enum for `checkout_type`, so an unannounced value must not
        // decide whether the customer is redirected. A URL means the customer
        // still has to act — authenticate on Transbank's page (WebPay), or open
        // Eron's instructions page and push the transfer from their bank
        // (bank transfer). No URL means the deposit exists but nothing is
        // actionable yet — PSync resolves it. Bank transfers are never final
        // here: completion arrives later as `COMPLETED` on PSync.
        let (status, redirection_data) = match response.redirect_url.clone() {
            Some(url) => (
                AttemptStatus::AuthenticationPending,
                Some(RedirectForm::from((url, Method::Get))),
            ),
            None => (AttemptStatus::Pending, None),
        };

        // ONE_SHOT bank-transfer deposits carry the instructions (CLABE,
        // beneficiary, Pix QR code, exact amount, expiry) in `payment_info`.
        // They are surfaced as connector metadata; responses without
        // `payment_info` (HOSTED, WebPay) keep `connector_metadata: None`.
        let connector_metadata = response
            .payment_info
            .as_ref()
            .map(|payment_info| {
                serde_json::to_value(EronDepositInstructionsMetadata {
                    checkout_type: response.checkout_type,
                    iframe: response.iframe,
                    payment_info,
                })
                .change_context(crate::utils::response_handling_fail(
                    item.http_code,
                    "eron: failed to serialize the deposit payment_info into connector_metadata",
                ))
            })
            .transpose()?;

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(deposit_id),
                redirection_data: redirection_data.map(Box::new),
                mandate_reference: None,
                connector_metadata,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: response.merchant_invoice_id.clone(),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            ..item.router_data
        })
    }
}
