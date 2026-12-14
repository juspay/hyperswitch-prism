use super::*;

pub(super) const CONNECTOR_NAME: &str = "ecommpay";
const SIGNATURE_DOC_URL: &str = "https://developers.ecommpay.com/en/en_platform_signature.html";
pub(super) const SALE_DOC_URL: &str =
    "https://developers.ecommpay.com/en/en_gate_payment_sale.html";
pub(super) const STATUS_DOC_URL: &str =
    "https://developers.ecommpay.com/en/en_Gate_payment_status_request.html";

/// `general.project_id` is an integer in this range on the wire.
const PROJECT_ID_MAX: i64 = 4_294_967_295;
/// `general.payment_id`, `customer.id`, `card.card_holder`, `payment.description`,
/// `merchant.descriptor` and `receipt_data.positions[].description` are all 1–255 chars.
pub(super) const MAX_ID_LENGTH: usize = 255;
const MAX_BROWSER_LENGTH: usize = 512;
const MAX_BILLING_CITY_LENGTH: usize = 256;
const MAX_BILLING_ADDRESS_LENGTH: usize = 512;
const MAX_POSTAL_LENGTH: usize = 16;
const MAX_SHIPPING_ADDRESS_LENGTH: usize = 150;
const MAX_SHIPPING_CITY_LENGTH: usize = 50;
const MAX_REGION_LENGTH: usize = 255;

pub(super) fn context(
    suggested_action: Option<&str>,
    doc_url: &str,
    detail: String,
) -> IntegrationErrorContext {
    IntegrationErrorContext {
        suggested_action: suggested_action.map(ToString::to_string),
        doc_url: Some(doc_url.to_string()),
        additional_context: Some(detail),
    }
}

pub(super) fn missing_field(
    field_name: &'static str,
    detail: &str,
) -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::MissingRequiredField {
        field_name,
        context: context(
            Some("Supply the field on the payment request and retry."),
            SALE_DOC_URL,
            detail.to_string(),
        ),
    })
}

pub(super) fn invalid_format(
    field_name: &'static str,
    detail: String,
) -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::InvalidDataFormat {
        field_name,
        context: context(
            Some("Correct the value so it satisfies the Ecommpay Gate constraint and retry."),
            SALE_DOC_URL,
            detail,
        ),
    })
}

pub(super) fn too_long(
    field_name: &str,
    max_length: usize,
    received_length: usize,
) -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::MaxFieldLengthViolated {
        connector: CONNECTOR_NAME.to_string(),
        field_name: field_name.to_string(),
        max_length,
        received_length,
        context: context(
            Some("Shorten the value; Ecommpay rejects it and UCS never truncates silently."),
            SALE_DOC_URL,
            format!("{field_name} is limited to {max_length} characters by the Gate API"),
        ),
    })
}

/// Rejects a value longer than `max` characters instead of truncating it.
pub(super) fn within_limit<S: PeekInterface<String>>(
    value: Option<S>,
    field_name: &str,
    max: usize,
) -> Result<Option<S>, error_stack::Report<IntegrationError>> {
    match value {
        Some(inner) => {
            let length = inner.peek().chars().count();
            if length > max {
                Err(too_long(field_name, max, length))
            } else {
                Ok(Some(inner))
            }
        }
        None => Ok(None),
    }
}

// =============================================================================
// Shared helpers
// =============================================================================

/// Trims an optional string and treats an empty or whitespace-only value as absent.
///
/// The gRPC layer turns an omitted string into `Some("")` in places, so `is_none()` alone lets
/// an empty return URL, email or descriptor through to the gateway.
pub fn non_empty(value: Option<String>) -> Option<String> {
    value
        .map(|inner| inner.trim().to_string())
        .filter(|inner| !inner.is_empty())
}

/// [`non_empty`] for secret strings; the value is only peeked, never logged.
pub fn non_empty_secret(value: Option<Secret<String>>) -> Option<Secret<String>> {
    value
        .map(|inner| inner.peek().trim().to_string())
        .filter(|inner| !inner.is_empty())
        .map(Secret::new)
}

fn non_empty_email(value: Option<Email>) -> Option<Email> {
    value.filter(|email| !email.peek().trim().is_empty())
}

/// `customer.phone` must match `^[0-9]{4,24}$`: the billing phone's country code and number,
/// digits only. A value that cannot be normalised is omitted with a warning naming the field
/// (never the value), because the phone is optional for a card payment.
fn normalise_phone(common: &PaymentFlowData) -> Option<Secret<String>> {
    let phone = common
        .address
        .get_payment_method_billing()
        .and_then(|billing| billing.phone.as_ref())?;
    let number = phone.number.as_ref()?;
    // No country code: the number is normalised on its own.
    let digits: String = phone
        .country_code
        .iter()
        .flat_map(|code| code.chars())
        .chain(number.peek().chars())
        .filter(char::is_ascii_digit)
        .collect();
    if (4..=24).contains(&digits.len()) {
        Some(Secret::new(digits))
    } else {
        tracing::warn!(
            field = "customer.phone",
            "Ecommpay: billing phone does not normalise to 4-24 digits; customer.phone omitted"
        );
        None
    }
}

/// `customer.id`: required on every Gate payment, 1-255 characters, never truncated. `missing`
/// says why this call needs it.
pub(super) fn required_customer_id(
    customer_id: Option<&CustomerId>,
    missing: &str,
) -> Result<String, error_stack::Report<IntegrationError>> {
    let customer_id = non_empty(customer_id.map(|id| id.get_string_repr().to_string()))
        .ok_or_else(|| missing_field("customer_id", missing))?;
    let length = customer_id.chars().count();
    if length > MAX_ID_LENGTH {
        return Err(too_long("customer.id", MAX_ID_LENGTH, length));
    }
    Ok(customer_id)
}

/// `customer.language` is ISO 639-1; a browser language tag such as `en-US` is reduced to its
/// primary subtag, and anything that is not two letters is omitted with a warning.
fn browser_language(browser_info: &BrowserInformation) -> Option<String> {
    let tag = non_empty(browser_info.language.clone())?;
    let primary = tag.split(['-', '_']).next()?.to_lowercase();
    if primary.len() == 2 && primary.chars().all(|c| c.is_ascii_alphabetic()) {
        Some(primary)
    } else {
        tracing::warn!(
            field = "customer.language",
            "Ecommpay: browser language is not an ISO 639-1 code; customer.language omitted"
        );
        None
    }
}

// =============================================================================
// Authentication
// =============================================================================

#[derive(Debug, Clone)]
pub struct EcommpayAuthType {
    /// `general.project_id`, already parsed into the integer the Gate API expects.
    pub project_id: Secret<i64>,
    /// HMAC-SHA512 signing key. Never transmitted.
    pub secret_key: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for EcommpayAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Ecommpay {
                project_id,
                secret_key,
                ..
            } => {
                let project_id = project_id
                    .peek()
                    .trim()
                    .parse::<i64>()
                    .ok()
                    .filter(|id| (1..=PROJECT_ID_MAX).contains(id))
                    .ok_or_else(|| {
                        error_stack::report!(IntegrationError::InvalidConnectorConfig {
                            config: "project_id",
                            context: context(
                                Some(
                                    "Configure the Ecommpay project_id as the integer project \
                                     identifier issued by Ecommpay.",
                                ),
                                SIGNATURE_DOC_URL,
                                "Ecommpay project_id must be an integer between 1 and \
                                 4294967295 (general.project_id)"
                                    .to_string(),
                            ),
                        })
                    })?;
                Ok(Self {
                    project_id: Secret::new(project_id),
                    secret_key: secret_key.to_owned(),
                })
            }
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: context(
                        Some("Configure the Ecommpay connector with project_id and secret_key."),
                        SIGNATURE_DOC_URL,
                        "The connector_config routed to Ecommpay is not the \
                     ConnectorSpecificConfig::Ecommpay variant"
                            .to_string(),
                    ),
                }
            )),
        }
    }
}

// =============================================================================
// Signature
// =============================================================================
//
// Preimage rules (techspec "Creating the Authentication Header", worked examples there):
//   * every leaf becomes `path:value`, the path being the parent keys joined by `:` from the
//     top level down; array elements use their zero-based index as the key
//     (`receipt_data:positions:0:amount:1000`);
//   * JSON booleans become `1` / `0`; numbers are rendered in decimal; strings verbatim,
//     including the empty string (`payment_description:`); `null` renders as an empty value;
//   * empty arrays and empty objects contribute nothing;
//   * the top-level `signature` and `general.signature` are never part of the preimage;
//   * the strings are sorted in natural order (digit runs compare numerically, so
//     `positions:2` precedes `positions:10`; otherwise plain byte order) and joined with `;`;
//   * signature = Base64(HMAC-SHA512(secret_key, preimage)).
//
// The integration harness re-implements these rules independently
// (`tests/regression/src/webhook_signatures.rs`) and so acts as an oracle for them; the
// baseline probe pins them against the documentation's worked examples.

fn flatten_leaves(path: &str, value: &Value, out: &mut Vec<String>) {
    let child_path = |key: &str| {
        if path.is_empty() {
            key.to_string()
        } else {
            format!("{path}:{key}")
        }
    };
    match value {
        Value::Object(map) => map
            .iter()
            .for_each(|(key, child)| flatten_leaves(&child_path(key), child, out)),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .for_each(|(index, child)| flatten_leaves(&child_path(&index.to_string()), child, out)),
        Value::Bool(flag) => out.push(format!("{path}:{}", if *flag { "1" } else { "0" })),
        Value::Number(number) => out.push(format!("{path}:{number}")),
        Value::String(text) => out.push(format!("{path}:{text}")),
        Value::Null => out.push(format!("{path}:")),
    }
}

fn take_digit_run(bytes: &mut Peekable<Bytes<'_>>) -> String {
    let mut run = String::new();
    while let Some(digit) = bytes.next_if(u8::is_ascii_digit) {
        run.push(char::from(digit));
    }
    run
}

/// Natural-order comparison: digit runs compare by numeric value, everything else by byte.
fn natural_cmp(left: &str, right: &str) -> Ordering {
    let mut left_bytes = left.bytes().peekable();
    let mut right_bytes = right.bytes().peekable();
    loop {
        match (left_bytes.peek().copied(), right_bytes.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(l), Some(r)) if l.is_ascii_digit() && r.is_ascii_digit() => {
                let left_run = take_digit_run(&mut left_bytes);
                let right_run = take_digit_run(&mut right_bytes);
                let left_value = left_run.trim_start_matches('0');
                let right_value = right_run.trim_start_matches('0');
                let ordering = left_value
                    .len()
                    .cmp(&right_value.len())
                    .then_with(|| left_value.cmp(right_value))
                    .then_with(|| left_run.len().cmp(&right_run.len()));
                if ordering != Ordering::Equal {
                    return ordering;
                }
            }
            (Some(l), Some(r)) => {
                if l != r {
                    return l.cmp(&r);
                }
                left_bytes.next();
                right_bytes.next();
            }
        }
    }
}

/// The signature preimage of a JSON body, with `signature` and `general.signature` removed.
pub fn ecommpay_canonical_string(body: &Value) -> String {
    let mut unsigned = body.clone();
    if let Some(top) = unsigned.as_object_mut() {
        top.remove("signature");
        if let Some(general) = top.get_mut("general").and_then(Value::as_object_mut) {
            general.remove("signature");
        }
    }
    let mut leaves = Vec::new();
    flatten_leaves("", &unsigned, &mut leaves);
    leaves.sort_by(|left, right| natural_cmp(left, right));
    leaves.join(";")
}

fn signing_error(detail: &str) -> IntegrationError {
    IntegrationError::RequestEncodingFailed {
        context: context(
            None,
            SIGNATURE_DOC_URL,
            format!("Failed to compute the Ecommpay general.signature: {detail}"),
        ),
    }
}

/// Computes `general.signature` over a typed request whose signature is still `None`.
pub fn sign_request<S: Serialize>(
    request: &S,
    secret_key: &Secret<String>,
) -> Result<Secret<String>, error_stack::Report<IntegrationError>> {
    let body = serde_json::to_value(request)
        .change_context(signing_error("the request did not serialise to JSON"))?;
    let preimage = ecommpay_canonical_string(&body);
    let mac = HmacSha512
        .sign_message(secret_key.peek().as_bytes(), preimage.as_bytes())
        .change_context(signing_error("HMAC-SHA512 failed"))?;
    Ok(Secret::new(BASE64_ENGINE.encode(mac)))
}

/// Verifies the top-level `signature` of a received status response or callback.
///
/// Returns `Ok(false)` for a missing, non-string or non-Base64 signature and for a mismatch; the
/// comparison is constant-time (`HmacSha512::verify_signature`).
pub fn verify_signature(
    body: &Value,
    secret_key: &Secret<String>,
) -> Result<bool, error_stack::Report<common_utils::errors::CryptoError>> {
    let Some(received) = body.get("signature").and_then(Value::as_str) else {
        return Ok(false);
    };
    let Ok(received) = BASE64_ENGINE.decode(received) else {
        return Ok(false);
    };
    let preimage = ecommpay_canonical_string(body);
    HmacSha512.verify_signature(secret_key.peek().as_bytes(), &received, preimage.as_bytes())
}

// =============================================================================
// Payment route
// =============================================================================

/// Which Gate path family a payment was created on. Card and wallet payments are captured,
/// cancelled and refunded on their own path (`/v2/payment/{card|applepay|googlepay}/…`), so
/// Authorize records the route in `connector_metadata` and the follow-up flows read it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EcommpayRoute {
    Card,
    Applepay,
    Googlepay,
}

impl EcommpayRoute {
    pub fn path_segment(self) -> &'static str {
        match self {
            Self::Card => "card",
            Self::Applepay => "applepay",
            Self::Googlepay => "googlepay",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcommpayRouteMetadata {
    pub ecommpay_route: EcommpayRoute,
}

/// The route recorded by Authorize; a payment without one was created on the card path.
pub fn route_from_feature_data(connector_feature_data: Option<&SecretSerdeValue>) -> EcommpayRoute {
    connector_feature_data
        .and_then(|data| serde_json::from_value::<EcommpayRouteMetadata>(data.peek().clone()).ok())
        .map(|metadata| metadata.ecommpay_route)
        .unwrap_or(EcommpayRoute::Card)
}

// =============================================================================
// Shared request structs
// =============================================================================
//
// Every `Option` is skipped when `None`, so no `null` ever reaches the wire or the signature.

#[derive(Debug, Clone, Serialize)]
pub struct EcommpayGeneral {
    pub project_id: Secret<i64>,
    pub payment_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signature: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merchant_callback_url: Option<String>,
}

/// `customer.billing` and `customer.shipping` carry the same five address fields.
#[derive(Debug, Clone, Default, Serialize)]
pub struct EcommpayAddress {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<CountryAlpha2>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub city: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub postal: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct EcommpayCustomer {
    pub id: String,
    pub ip_address: Secret<String, IpAddress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<Email>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen_res: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub billing: Option<EcommpayAddress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shipping: Option<EcommpayAddress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accept_header: Option<String>,
    /// The browser User-Agent (max 512).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_depth: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub java_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub js_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// Minutes from UTC as a string ("-60"): the Gate drops a payment whose
    /// timezone_offset is a JSON integer (status 3061 on every later status request).
    pub timezone_offset: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EcommpayPaymentInfo {
    pub amount: MinorUnit,
    pub currency: Currency,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EcommpayReturnUrl {
    pub success: String,
    pub decline: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct EcommpayAcsReturnUrl {
    pub return_url: String,
    #[serde(rename = "3ds_notification_url")]
    pub notification_url: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct EcommpayCard<T: PaymentMethodDataTypes> {
    pub pan: RawCardNumber<T>,
    /// Four-digit year, sent as an integer.
    pub year: Secret<u16>,
    /// 1–12 without a leading zero, sent as an integer.
    pub month: Secret<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_holder: Option<Secret<String>>,
    pub cvv: Secret<String>,
}

/// `card` of a merchant-stored COF debit (NTID-based MIT, RepeatPayment): the stored card,
/// linked to its registration by the network transaction id. No CVV is sent for an
/// on-demand / regular COF debit.
#[derive(Debug, Clone, Serialize)]
pub struct EcommpayStoredCard<T: PaymentMethodDataTypes> {
    pub pan: RawCardNumber<T>,
    /// Four-digit year, sent as an integer.
    pub year: Secret<u16>,
    /// 1–12 without a leading zero, sent as an integer.
    pub month: Secret<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_holder: Option<Secret<String>>,
    pub stored_card_type: EcommpayStoredCardType,
    pub scheme_id: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transaction_link_id: Option<Secret<String>>,
}

/// `card.stored_card_type` of a merchant-initiated COF debit, sent as an integer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EcommpayStoredCardType {
    /// `4` — on-demand (autopurchase); the only type `/v2/payment/card/auth` accepts.
    OnDemand,
    /// `6` — regular (scheduled) COF debit.
    Regular,
}

impl Serialize for EcommpayStoredCardType {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u8(match self {
            Self::OnDemand => 4,
            Self::Regular => 6,
        })
    }
}

/// The `card` object: a raw card or a merchant-stored COF card.
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum EcommpayPaymentCard<T: PaymentMethodDataTypes> {
    Raw(EcommpayCard<T>),
    StoredCard(EcommpayStoredCard<T>),
}

/// `etoken.google_tokenization_type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EcommpayGoogleTokenizationType {
    PaymentGateway,
    Direct,
}

/// `etoken` of a PSP-decrypted wallet: the encrypted token Ecommpay decrypts itself.
#[derive(Debug, Clone, Serialize)]
pub struct EcommpayEncryptedEtoken {
    /// Apple Pay: the payment token JSON as a string (not Base64). Google Pay: the encrypted
    /// `tokenizationData.token` unchanged.
    pub token: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub google_tokenization_type: Option<EcommpayGoogleTokenizationType>,
}

/// `etoken` of a Hyperswitch-decrypted Google Pay token (`/v2/payment/googlepay/…`).
#[derive(Debug, Clone, Serialize)]
pub struct EcommpayGoogleDecryptedEtoken {
    pub google_gateway_type: &'static str,
    pub google_gateway_id: &'static str,
    pub google_tokenization_type: EcommpayGoogleTokenizationType,
    pub decrypted_token: EcommpayGoogleDecryptedToken,
}

#[derive(Debug, Clone, Serialize)]
pub struct EcommpayGoogleDecryptedToken {
    /// Unix time in milliseconds; Ecommpay silently drops a sale whose token has expired.
    #[serde(rename = "messageExpiration")]
    pub message_expiration: i64,
    #[serde(rename = "paymentMethodDetails")]
    pub payment_method_details: EcommpayGooglePaymentMethodDetails,
}

#[derive(Debug, Clone, Serialize)]
pub struct EcommpayGooglePaymentMethodDetails {
    pub pan: cards::CardNumber,
    /// 1-12 as an integer; a string is silently dropped.
    #[serde(rename = "expirationMonth")]
    pub expiration_month: Secret<u8>,
    /// Four-digit year as an integer; a string is silently dropped.
    #[serde(rename = "expirationYear")]
    pub expiration_year: Secret<u16>,
    #[serde(rename = "eciIndicator", skip_serializing_if = "Option::is_none")]
    pub eci_indicator: Option<String>,
    /// The device cryptogram (TAVV). Never logged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cryptogram: Option<Secret<String>>,
    #[serde(rename = "authMethod")]
    pub auth_method: EcommpayGoogleAuthMethod,
}

/// `paymentMethodDetails.authMethod`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum EcommpayGoogleAuthMethod {
    #[serde(rename = "CRYPTOGRAM_3DS")]
    Cryptogram3ds,
    #[serde(rename = "PAN_ONLY")]
    PanOnly,
}

/// `etoken` of a Hyperswitch-decrypted Apple Pay token (`/v2/payment/applepay/…`).
#[derive(Debug, Clone, Serialize)]
pub struct EcommpayAppleDecryptedEtoken {
    #[serde(rename = "type")]
    pub token_type: &'static str,
    pub decrypted_token: EcommpayAppleDecryptedToken,
}

#[derive(Debug, Clone, Serialize)]
pub struct EcommpayAppleDecryptedToken {
    #[serde(rename = "applicationPrimaryAccountNumber")]
    pub application_primary_account_number: cards::CardNumber,
    /// `YYMMDD`.
    #[serde(rename = "applicationExpirationDate")]
    pub application_expiration_date: Secret<String>,
    /// ISO 4217 numeric code, e.g. `978`.
    #[serde(rename = "currencyCode")]
    pub currency_code: String,
    /// Minor units. Apple defines this field inside the decrypted token, so it is always
    /// minor units of `currency_code` and deliberately does not go through the connector's
    /// `amount_converter` (which encodes Ecommpay's own request convention, not Apple's).
    #[serde(rename = "transactionAmount")]
    pub transaction_amount: MinorUnit,
    #[serde(rename = "paymentDataType")]
    pub payment_data_type: &'static str,
    #[serde(rename = "deviceManufacturerIdentifier")]
    pub device_manufacturer_identifier: Secret<String>,
    #[serde(rename = "paymentData")]
    pub payment_data: EcommpayApplePaymentData,
}

#[derive(Debug, Clone, Serialize)]
pub struct EcommpayApplePaymentData {
    #[serde(rename = "onlinePaymentCryptogram")]
    pub online_payment_cryptogram: Secret<String>,
    #[serde(rename = "eciIndicator", skip_serializing_if = "Option::is_none")]
    pub eci_indicator: Option<String>,
}

/// `etoken`: a wallet token, encrypted (Ecommpay decrypts it) or already decrypted by Hyperswitch.
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum EcommpayEtoken {
    Encrypted(EcommpayEncryptedEtoken),
    GoogleDecrypted(EcommpayGoogleDecryptedEtoken),
    AppleDecrypted(EcommpayAppleDecryptedEtoken),
}

impl EcommpayEtoken {
    /// Whether the issuer may still interpose 3-D Secure. A Google Pay token with a device
    /// cryptogram is already authenticated; a PAN-only or still-encrypted one may not be.
    pub(super) fn may_require_three_ds(&self) -> bool {
        match self {
            Self::Encrypted(_) => true,
            Self::GoogleDecrypted(token) => {
                token.decrypted_token.payment_method_details.auth_method
                    == EcommpayGoogleAuthMethod::PanOnly
            }
            Self::AppleDecrypted(_) => false,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct EcommpayAvsData {
    pub avs_post_code: Secret<String>,
    pub avs_street_address: Secret<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EcommpayMerchant {
    pub descriptor: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct EcommpayReceiptPosition {
    /// Line total (unit amount × quantity), minor units.
    pub amount: MinorUnit,
    pub quantity: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tax_amount: Option<MinorUnit>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EcommpayReceiptData {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub positions: Vec<EcommpayReceiptPosition>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_tax_amount: Option<MinorUnit>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EcommpayAuthenticationData {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cavv: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eci: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ds_operation_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub threeds_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub threeds_full_version: Option<String>,
    pub xid: String,
    pub authentication_status: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct EcommpayRecurring {
    pub register: bool,
    #[serde(rename = "type")]
    pub recurring_type: String,
}

// =============================================================================
// Authorize request
// =============================================================================

/// `POST /v2/payment/card/sale` and `/v2/payment/card/auth` body.
#[derive(Debug, Clone, Serialize)]
pub struct EcommpayPaymentRequest<T: PaymentMethodDataTypes> {
    pub general: EcommpayGeneral,
    pub customer: EcommpayCustomer,
    pub payment: EcommpayPaymentInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub return_url: Option<EcommpayReturnUrl>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acs_return_url: Option<EcommpayAcsReturnUrl>,
    /// The card. Absent for a wallet payment (`etoken`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<EcommpayPaymentCard<T>>,
    /// Apple Pay / Google Pay token, encrypted or decrypted (`/v2/payment/{applepay|googlepay}/…`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub etoken: Option<EcommpayEtoken>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avs_data: Option<EcommpayAvsData>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merchant: Option<EcommpayMerchant>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub receipt_data: Option<EcommpayReceiptData>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authentication_data: Option<EcommpayAuthenticationData>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recurring: Option<EcommpayRecurring>,
}

/// `general.payment_id` is the UCS reference, 1–255 characters.
pub(super) fn payment_id(
    common: &PaymentFlowData,
) -> Result<String, error_stack::Report<IntegrationError>> {
    let reference = common.connector_request_reference_id.clone();
    let length = reference.chars().count();
    if length > MAX_ID_LENGTH {
        return Err(too_long("general.payment_id", MAX_ID_LENGTH, length));
    }
    Ok(reference)
}

/// `payment.description` (max 255): sent when present; an over-long description is omitted
/// with a warning because the field is informational only.
pub(super) fn description(common: &PaymentFlowData) -> Option<String> {
    non_empty(common.description.clone()).filter(|text| {
        let fits = text.chars().count() <= MAX_ID_LENGTH;
        if !fits {
            tracing::warn!(
                field = "payment.description",
                "Ecommpay: description exceeds 255 characters; payment.description omitted"
            );
        }
        fits
    })
}

pub(super) fn build_card<T: PaymentMethodDataTypes>(
    card: &Card<T>,
) -> Result<EcommpayCard<T>, error_stack::Report<IntegrationError>> {
    let year = utils::parse_expiry_year_four_digit(
        card.get_expiry_year_4_digit().peek(),
        "card_exp_year",
    )?;
    let month = utils::parse_expiry_month(card.card_exp_month.peek(), "card_exp_month")?;
    let card_holder = within_limit(
        non_empty_secret(card.card_holder_name.clone()),
        "card.card_holder",
        MAX_ID_LENGTH,
    )?;
    Ok(EcommpayCard {
        pan: card.card_number.clone(),
        year: Secret::new(year),
        month: Secret::new(month),
        card_holder,
        cvv: card.card_cvc.clone(),
    })
}

pub(super) fn unimplemented_payment_method(
    doc_url: &str,
    detail: &str,
) -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::NotImplemented(
        utils::get_unimplemented_payment_method_error_message(CONNECTOR_NAME),
        context(None, doc_url, detail.to_string()),
    ))
}

fn join_lines(
    line1: Option<Secret<String>>,
    line2: Option<Secret<String>>,
) -> Option<Secret<String>> {
    match (non_empty_secret(line1), non_empty_secret(line2)) {
        (Some(first), Some(second)) => {
            Some(Secret::new(format!("{} {}", first.peek(), second.peek())))
        }
        (Some(first), None) => Some(first),
        (None, second) => second,
    }
}

/// `customer.billing.*` (requirement row 22). `None` when no billing field is present.
fn build_billing(
    common: &PaymentFlowData,
) -> Result<Option<EcommpayAddress>, error_stack::Report<IntegrationError>> {
    let billing = EcommpayAddress {
        country: common.get_optional_billing_country(),
        region: within_limit(
            non_empty_secret(common.get_optional_billing_state()),
            "customer.billing.region",
            MAX_REGION_LENGTH,
        )?,
        city: within_limit(
            non_empty_secret(common.get_optional_billing_city()),
            "customer.billing.city",
            MAX_BILLING_CITY_LENGTH,
        )?,
        address: within_limit(
            join_lines(
                common.get_optional_billing_line1(),
                common.get_optional_billing_line2(),
            ),
            "customer.billing.address",
            MAX_BILLING_ADDRESS_LENGTH,
        )?,
        postal: within_limit(
            non_empty_secret(common.get_optional_billing_zip()),
            "customer.billing.postal",
            MAX_POSTAL_LENGTH,
        )?,
    };
    let any = billing.country.is_some()
        || billing.region.is_some()
        || billing.city.is_some()
        || billing.address.is_some()
        || billing.postal.is_some();
    Ok(any.then_some(billing))
}

/// `customer.shipping.*` (requirement row 23). `None` when no shipping field is present.
fn build_shipping(
    common: &PaymentFlowData,
) -> Result<Option<EcommpayAddress>, error_stack::Report<IntegrationError>> {
    let shipping = EcommpayAddress {
        address: within_limit(
            join_lines(
                common.get_optional_shipping_line1(),
                common.get_optional_shipping_line2(),
            ),
            "customer.shipping.address",
            MAX_SHIPPING_ADDRESS_LENGTH,
        )?,
        city: within_limit(
            non_empty_secret(common.get_optional_shipping_city()),
            "customer.shipping.city",
            MAX_SHIPPING_CITY_LENGTH,
        )?,
        country: common.get_optional_shipping_country(),
        postal: within_limit(
            non_empty_secret(common.get_optional_shipping_zip()),
            "customer.shipping.postal",
            MAX_POSTAL_LENGTH,
        )?,
        region: within_limit(
            non_empty_secret(common.get_optional_shipping_state()),
            "customer.shipping.region",
            MAX_REGION_LENGTH,
        )?,
    };
    let any = shipping.address.is_some()
        || shipping.city.is_some()
        || shipping.country.is_some()
        || shipping.postal.is_some()
        || shipping.region.is_some();
    Ok(any.then_some(shipping))
}

/// `customer.*` shared by the Authorize and SetupMandate legs: every optional field is sent
/// whenever the request carries it.
pub(super) fn build_customer(
    browser_info: Option<&BrowserInformation>,
    email: Option<Email>,
    common: &PaymentFlowData,
    id: String,
    ip_address: Secret<String, IpAddress>,
) -> Result<EcommpayCustomer, error_stack::Report<IntegrationError>> {
    let screen_res = browser_info.and_then(BrowserInformation::get_optional_screen_resolution);
    let browser = browser_info
        .and_then(|info| non_empty(info.user_agent.clone()))
        .filter(|agent| {
            let fits = agent.chars().count() <= MAX_BROWSER_LENGTH;
            if !fits {
                tracing::warn!(
                    field = "customer.browser",
                    "Ecommpay: user agent exceeds 512 characters; customer.browser omitted"
                );
            }
            fits
        });
    Ok(EcommpayCustomer {
        id,
        ip_address,
        email: non_empty_email(email)
            .or_else(|| non_empty_email(common.get_optional_billing_email())),
        phone: normalise_phone(common),
        screen_res,
        first_name: within_limit(
            non_empty_secret(common.get_optional_billing_first_name()),
            "customer.first_name",
            MAX_ID_LENGTH,
        )?,
        last_name: within_limit(
            non_empty_secret(common.get_optional_billing_last_name()),
            "customer.last_name",
            MAX_ID_LENGTH,
        )?,
        billing: build_billing(common)?,
        shipping: build_shipping(common)?,
        accept_header: browser_info.and_then(|info| non_empty(info.accept_header.clone())),
        browser,
        language: browser_info.and_then(browser_language),
        color_depth: browser_info.and_then(|info| info.color_depth),
        java_enabled: browser_info.and_then(|info| info.java_enabled),
        js_enabled: browser_info.and_then(|info| info.java_script_enabled),
        timezone_offset: browser_info
            .and_then(|info| info.time_zone)
            .map(|minutes| minutes.to_string()),
    })
}

// =============================================================================
// Acceptance response
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EcommpayAcceptanceStatus {
    Success,
    #[serde(other)]
    Unknown,
}

/// `GateSuccessResponse`: the asynchronous acceptance of every payment-processing request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcommpayAcceptanceResponse {
    pub status: EcommpayAcceptanceStatus,
    pub request_id: String,
    pub payment_id: String,
}

/// An acceptance is never a payment result: both rows of the status map are `Pending`.
pub(super) fn acceptance_status(status: EcommpayAcceptanceStatus) -> AttemptStatus {
    match status {
        EcommpayAcceptanceStatus::Success => AttemptStatus::Pending,
        EcommpayAcceptanceStatus::Unknown => AttemptStatus::Pending,
    }
}

// =============================================================================
// Error body
// =============================================================================

/// "Clients must accept error codes as either strings or numbers."
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum EcommpayCode {
    Text(String),
    Number(i64),
}

impl fmt::Display for EcommpayCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(code) => write!(f, "{code}"),
            Self::Number(code) => write!(f, "{code}"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcommpayErrorItem {
    pub code: Option<EcommpayCode>,
    pub message: Option<String>,
    pub field: Option<String>,
    pub constraint: Option<String>,
}

impl EcommpayErrorItem {
    fn render(&self) -> String {
        let message = self.message.as_deref().unwrap_or(NO_ERROR_MESSAGE);
        let code = self
            .code
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_else(|| NO_ERROR_CODE.to_string());
        match self.field.as_deref() {
            Some(field) => format!("{field}: {message} ({code})"),
            None => format!("{message} ({code})"),
        }
    }
}

/// `ErrorItems` (400 with `errors[]`) or the basic `ErrorResponse` (`status`, `code`,
/// `message`). `Items` is tried first because every field of `Basic` is optional.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum EcommpayErrorResponse {
    Items {
        errors: Vec<EcommpayErrorItem>,
    },
    Basic {
        status: Option<String>,
        code: Option<EcommpayCode>,
        message: Option<String>,
    },
}

/// `(code, message, reason)` with no error item dropped.
pub struct EcommpayErrorDetails {
    pub code: String,
    pub message: String,
    pub reason: Option<String>,
}

impl EcommpayErrorResponse {
    pub fn details(&self) -> EcommpayErrorDetails {
        match self {
            Self::Basic { code, message, .. } => EcommpayErrorDetails {
                code: code
                    .as_ref()
                    .map(ToString::to_string)
                    .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                message: message
                    .clone()
                    .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                reason: message.clone(),
            },
            Self::Items { errors } => {
                let rendered = errors
                    .iter()
                    .map(EcommpayErrorItem::render)
                    .collect::<Vec<_>>()
                    .join("; ");
                let first = errors.first();
                let code = first
                    .and_then(|item| item.code.as_ref())
                    .map(ToString::to_string)
                    .unwrap_or_else(|| NO_ERROR_CODE.to_string());
                let message = if errors.len() > 1 {
                    rendered.clone()
                } else {
                    first
                        .and_then(|item| item.message.clone())
                        .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string())
                };
                EcommpayErrorDetails {
                    code,
                    message,
                    reason: (!rendered.is_empty()).then_some(rendered),
                }
            }
        }
    }
}

// =============================================================================
// Status response, callbacks and status mapping
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EcommpayPaymentStatus {
    #[serde(rename = "processing")]
    Processing,
    #[serde(rename = "awaiting 3ds result")]
    Awaiting3dsResult,
    #[serde(rename = "awaiting redirect result")]
    AwaitingRedirectResult,
    #[serde(rename = "awaiting customer action")]
    AwaitingCustomerAction,
    #[serde(rename = "awaiting merchant auth")]
    AwaitingMerchantAuth,
    #[serde(rename = "awaiting clarification")]
    AwaitingClarification,
    #[serde(rename = "awaiting customer")]
    AwaitingCustomer,
    #[serde(rename = "awaiting capture")]
    AwaitingCapture,
    #[serde(rename = "success")]
    Success,
    #[serde(rename = "decline")]
    Decline,
    #[serde(rename = "error")]
    Error,
    #[serde(rename = "canceled")]
    Canceled,
    #[serde(rename = "partially reversed")]
    PartiallyReversed,
    #[serde(rename = "reversed")]
    Reversed,
    #[serde(rename = "partially refunded")]
    PartiallyRefunded,
    #[serde(rename = "refunded")]
    Refunded,
    #[serde(rename = "scheduled recurring processing")]
    ScheduledRecurringProcessing,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EcommpayOperationStatus {
    #[serde(rename = "processing")]
    Processing,
    #[serde(rename = "success")]
    Success,
    #[serde(rename = "decline")]
    Decline,
    #[serde(rename = "error")]
    Error,
    #[serde(rename = "awaiting 3ds result")]
    Awaiting3dsResult,
    #[serde(rename = "awaiting redirect result")]
    AwaitingRedirectResult,
    #[serde(rename = "awaiting clarification")]
    AwaitingClarification,
    #[serde(rename = "awaiting customer action")]
    AwaitingCustomerAction,
    #[serde(rename = "awaiting merchant auth")]
    AwaitingMerchantAuth,
    #[serde(rename = "awaiting customer")]
    AwaitingCustomer,
    #[serde(rename = "awaiting capture")]
    AwaitingCapture,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EcommpayOperationType {
    #[serde(rename = "sale")]
    Sale,
    #[serde(rename = "auth")]
    Auth,
    #[serde(rename = "capture")]
    Capture,
    #[serde(rename = "cancel")]
    Cancel,
    #[serde(rename = "refund")]
    Refund,
    #[serde(rename = "reversal")]
    Reversal,
    #[serde(rename = "recurring")]
    Recurring,
    #[serde(rename = "account verification")]
    AccountVerification,
    #[serde(rename = "incremental")]
    Incremental,
    #[serde(rename = "payment confirmation")]
    PaymentConfirmation,
    #[serde(rename = "recurring_cancel")]
    RecurringCancel,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EcommpayPaymentType {
    #[serde(rename = "purchase")]
    Purchase,
    #[serde(rename = "recurring")]
    Recurring,
    #[serde(rename = "account_verification")]
    AccountVerification,
    #[serde(rename = "payout")]
    Payout,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcommpaySum {
    pub amount: MinorUnit,
    pub currency: Currency,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcommpayPaymentDetails {
    /// Absent on an unregistered payment (`payment.status` `error`, code 3061).
    pub id: Option<String>,
    #[serde(rename = "type")]
    pub payment_type: Option<EcommpayPaymentType>,
    pub status: EcommpayPaymentStatus,
    pub method: Option<String>,
    pub sum: Option<EcommpaySum>,
    pub scheme_id: Option<Secret<String>>,
    pub transaction_link_id: Option<Secret<String>>,
    pub merchant_refund_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcommpayProvider {
    pub auth_code: Option<String>,
    pub result_code: Option<EcommpayCode>,
    pub result_message: Option<String>,
    pub payment_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcommpayOperation {
    pub id: u64,
    #[serde(rename = "type")]
    pub operation_type: EcommpayOperationType,
    pub status: EcommpayOperationStatus,
    pub request_id: Option<String>,
    pub code: Option<EcommpayCode>,
    pub message: Option<String>,
    pub eci: Option<String>,
    pub provider: Option<EcommpayProvider>,
    pub sum_initial: Option<EcommpaySum>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcommpayAccount {
    pub number: Option<Secret<String>>,
    pub token: Option<Secret<String>>,
    #[serde(rename = "type")]
    pub account_type: Option<String>,
    pub card_holder: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcommpayRecurringInfo {
    pub id: u64,
    pub currency: Option<Currency>,
    /// Expiry date of the stored credential's card.
    pub valid_thru: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcommpayAcs {
    pub acs_url: String,
    pub pa_req: Secret<String>,
    pub md: Secret<String>,
    pub term_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcommpayThreeDsRedirect {
    pub url: String,
    pub params: HashMap<String, Secret<String>>,
}

/// `threeds2` of a status response. Ecommpay also returns `threeds2.iframe` for an
/// iframe-only 3DS state, which is not deserialised: UCS has no iframe to hand back, and the
/// state is recognised by `redirect` being absent (see `status_redirect_form`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcommpayThreeDs2 {
    pub redirect: Option<EcommpayThreeDsRedirect>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcommpayRedirectData {
    pub url: String,
    pub method: Option<String>,
    pub body: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcommpayAvsResult {
    pub avs_result: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcommpayFailedRequest {
    pub id: Option<String>,
    #[serde(rename = "type")]
    pub request_type: Option<String>,
    pub errors: Option<Vec<EcommpayErrorItem>>,
}

/// `POST /v2/payment/status` response and the callback body. Status responses carry
/// `operations[]`; callbacks carry a single `operation`. Both are modelled.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcommpayStatusResponse {
    pub payment: EcommpayPaymentDetails,
    pub operations: Option<Vec<EcommpayOperation>>,
    pub operation: Option<EcommpayOperation>,
    pub account: Option<EcommpayAccount>,
    pub recurring: Option<EcommpayRecurringInfo>,
    pub acs: Option<EcommpayAcs>,
    pub threeds2: Option<EcommpayThreeDs2>,
    pub redirect_data: Option<EcommpayRedirectData>,
    pub avs_data: Option<EcommpayAvsResult>,
    pub last_failed_request: Option<EcommpayFailedRequest>,
    pub errors: Option<Vec<EcommpayErrorItem>>,
    pub signature: Secret<String>,
}

/// The raw status body, kept as JSON until its signature has been verified.
/// `Serialize` (connector event log) and `Debug` (the shared macro's `response from connector` log
/// line) both mask card/holder/token data.
#[derive(Clone, Deserialize)]
#[serde(transparent)]
pub struct EcommpayRawStatusResponse(pub Value);

const STATUS_LOG_MASK: &str = "*** masked ***";

/// Keys of the status/callback body that may be logged in clear; every other key is masked.
///
/// This is an allowlist on purpose. A denylist logs in clear whatever it fails to name, which
/// over this body would mean `acs.pa_req`, `acs.md`, `threeds2.redirect.params`,
/// `threeds2.iframe`, `redirect_data.body` and any field Ecommpay adds later. Defaulting to
/// masked means a new sensitive field cannot leak by simply not being listed here.
///
/// The first group is containers, which are walked into rather than kept; the second is the
/// non-sensitive leaves worth having in a log.
const STATUS_LOG_CLEAR_KEYS: &[&str] = &[
    "payment",
    "operation",
    "operations",
    "provider",
    "sum",
    "sum_initial",
    "account",
    "recurring",
    "acs",
    "threeds2",
    "redirect",
    "redirect_data",
    "avs_data",
    "last_failed_request",
    "errors",
    "id",
    "type",
    "status",
    "method",
    "amount",
    "currency",
    "merchant_refund_id",
    "request_id",
    "code",
    "message",
    "eci",
    "auth_code",
    "result_code",
    "result_message",
    "payment_id",
    "field",
    "constraint",
    "acs_url",
    "term_url",
    "url",
    "avs_result",
];

fn mask_status_log_value(value: &mut Value) {
    match value {
        Value::Object(map) => map.iter_mut().for_each(|(key, inner)| {
            if STATUS_LOG_CLEAR_KEYS.contains(&key.as_str()) {
                mask_status_log_value(inner);
            } else if !inner.is_null() {
                *inner = Value::String(STATUS_LOG_MASK.to_string());
            }
        }),
        Value::Array(items) => items.iter_mut().for_each(mask_status_log_value),
        _ => {}
    }
}

impl fmt::Debug for EcommpayRawStatusResponse {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut masked = self.0.clone();
        mask_status_log_value(&mut masked);
        formatter
            .debug_tuple("EcommpayRawStatusResponse")
            .field(&masked)
            .finish()
    }
}

impl Serialize for EcommpayRawStatusResponse {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut masked = self.0.clone();
        mask_status_log_value(&mut masked);
        masked.serialize(serializer)
    }
}

/// Verifies the top-level signature with the merchant's `secret_key` and only then parses the
/// body. Data from an unverified response is never used: a mismatch is an error, so the router
/// keeps the status it already had.
pub fn verified_status_response(
    raw: &EcommpayRawStatusResponse,
    connector_config: &ConnectorSpecificConfig,
    http_code: u16,
) -> Result<EcommpayStatusResponse, error_stack::Report<errors::ConnectorError>> {
    let auth = EcommpayAuthType::try_from(connector_config).change_context(
        utils::response_deserialization_fail(
            http_code,
            "Ecommpay credentials unavailable to verify the status response signature",
        ),
    )?;
    let verified = verify_signature(&raw.0, &auth.secret_key).change_context(
        utils::response_deserialization_fail(
            http_code,
            "Ecommpay status response signature could not be computed",
        ),
    )?;
    if !verified {
        return Err(error_stack::report!(utils::response_deserialization_fail(
            http_code,
            "Ecommpay status response signature mismatch",
        )));
    }
    serde_json::from_value::<EcommpayStatusResponse>(raw.0.clone()).change_context(
        utils::response_deserialization_fail(
            http_code,
            "Ecommpay status response did not match the documented shape",
        ),
    )
}

/// The shared payment-status table (PSync and callbacks). Exhaustive on purpose: a new
/// upstream status must be classified, never absorbed by a catch-all.
pub fn map_payment_status(status: EcommpayPaymentStatus) -> AttemptStatus {
    match status {
        EcommpayPaymentStatus::Processing => AttemptStatus::Pending,
        // The customer has to act (3DS, redirect, payment-system step, merchant-requested
        // authentication) before the payment can move on.
        EcommpayPaymentStatus::Awaiting3dsResult
        | EcommpayPaymentStatus::AwaitingRedirectResult
        | EcommpayPaymentStatus::AwaitingCustomerAction
        | EcommpayPaymentStatus::AwaitingMerchantAuth => AttemptStatus::AuthenticationPending,
        // Waiting on additional data or a customer retry: nothing to redirect to.
        EcommpayPaymentStatus::AwaitingClarification | EcommpayPaymentStatus::AwaitingCustomer => {
            AttemptStatus::Pending
        }
        EcommpayPaymentStatus::AwaitingCapture => AttemptStatus::Authorized,
        EcommpayPaymentStatus::Success => AttemptStatus::Charged,
        EcommpayPaymentStatus::Decline | EcommpayPaymentStatus::Error => AttemptStatus::Failure,
        EcommpayPaymentStatus::Canceled => AttemptStatus::Voided,
        // Refunds and reversals do not change the payment attempt: it stays charged.
        EcommpayPaymentStatus::PartiallyReversed
        | EcommpayPaymentStatus::Reversed
        | EcommpayPaymentStatus::PartiallyRefunded
        | EcommpayPaymentStatus::Refunded
        | EcommpayPaymentStatus::ScheduledRecurringProcessing => AttemptStatus::Charged,
        // Undocumented: keep the payment pollable rather than guess a terminal state.
        EcommpayPaymentStatus::Unknown => AttemptStatus::Pending,
    }
}

/// The error a declined operation maps to: Ecommpay's own code and message, the provider's raw
/// result, and the payment id, so GSM can key on the distinct code.
pub fn error_from_operation(
    operation: &EcommpayOperation,
    payment_id: &str,
    http_code: u16,
    attempt_status: Option<AttemptStatus>,
) -> ErrorResponse {
    let provider = operation.provider.as_ref();
    ErrorResponse {
        status_code: http_code,
        code: operation
            .code
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
        message: operation
            .message
            .clone()
            .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
        reason: provider.and_then(|provider| provider.result_message.clone()),
        attempt_status: attempt_status.map(FlowStatus::Payment),
        connector_transaction_id: Some(payment_id.to_string()),
        network_decline_code: provider
            .and_then(|provider| provider.result_code.as_ref())
            .map(ToString::to_string),
        ..Default::default()
    }
}

// =============================================================================
// PSync
// =============================================================================

/// `POST /v2/payment/status` body.
#[derive(Debug, Clone, Serialize)]
pub struct EcommpayStatusRequest {
    pub general: EcommpayGeneral,
}

/// The error of a list of Gate error items: the first item's code and every item's message,
/// so no message is dropped. An empty list yields `NO_ERROR_CODE` / `NO_ERROR_MESSAGE`.
pub(super) fn error_from_items(
    items: &[EcommpayErrorItem],
    payment_id: &str,
    http_code: u16,
    attempt_status: Option<AttemptStatus>,
) -> ErrorResponse {
    let details = EcommpayErrorResponse::Items {
        errors: items.to_vec(),
    }
    .details();
    ErrorResponse {
        status_code: http_code,
        code: details.code,
        message: details.message,
        reason: details.reason,
        attempt_status: attempt_status.map(FlowStatus::Payment),
        connector_transaction_id: Some(payment_id.to_string()),
        ..Default::default()
    }
}

/// RSync status table. Exhaustive on purpose: a new upstream status must be classified, never
/// absorbed by a catch-all. Only `success` and `decline`/`error` are final. Shared with the
/// refund callback.
pub fn map_refund_operation_status(status: EcommpayOperationStatus) -> RefundStatus {
    match status {
        EcommpayOperationStatus::Success => RefundStatus::Success,
        EcommpayOperationStatus::Decline | EcommpayOperationStatus::Error => RefundStatus::Failure,
        EcommpayOperationStatus::Processing
        | EcommpayOperationStatus::Awaiting3dsResult
        | EcommpayOperationStatus::AwaitingRedirectResult
        | EcommpayOperationStatus::AwaitingClarification
        | EcommpayOperationStatus::AwaitingCustomerAction
        | EcommpayOperationStatus::AwaitingMerchantAuth
        | EcommpayOperationStatus::AwaitingCustomer
        | EcommpayOperationStatus::AwaitingCapture => RefundStatus::Pending,
        // Undocumented: keep the refund pollable rather than guess a terminal state.
        EcommpayOperationStatus::Unknown => RefundStatus::Pending,
    }
}
