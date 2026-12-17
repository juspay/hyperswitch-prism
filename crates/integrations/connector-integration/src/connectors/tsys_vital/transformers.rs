use common_enums::AttemptStatus;
use domain_types::{
    connector_flow::{Authorize, Void},
    connector_types::{
        PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData, PaymentsResponseData, ResponseId,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::{
        ApplePayPaymentData, GpayTokenizationData, PaymentMethodData, PaymentMethodDataTypes,
        WalletData,
    },
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
};
use base64::Engine;
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use super::TsysVitalRouterData;
use crate::types::ResponseRouterData;

// ---------------------------------------------------------------- framing ----

/// Start of text. Opens the frame; excluded from the checksum.
const STX: u8 = 0x02;
/// End of text. Closes the message body; *included* in the checksum.
const ETX: u8 = 0x03;
/// Field separator. Terminates every variable-length field, including empty ones.
const FS: u8 = 0x1c;
/// Group separator. Sits between consecutive Group 3 addenda.
const GS: u8 = 0x1d;

/// EIS 1080 §7.7: an 8-bit XOR of every byte after `<STX>`, through and
/// including `<ETX>`.
fn lrc(checked: &[u8]) -> u8 {
    checked.iter().fold(0u8, |acc, b| acc ^ b)
}

/// Wraps a record body in `<STX> … <ETX> <LRC>`.
fn frame(body: Vec<u8>) -> Vec<u8> {
    let mut checked = body;
    checked.push(ETX);
    let checksum = lrc(&checked);
    let mut out = Vec::with_capacity(checked.len() + 2);
    out.push(STX);
    out.extend_from_slice(&checked);
    out.push(checksum);
    out
}

/// Left-justified, space-filled to `width`. Longer input is truncated, which is
/// what the spec requires for descriptive fields such as the merchant name.
fn pad(value: &str, width: usize) -> String {
    let mut s: String = value.chars().take(width).collect();
    while s.len() < width {
        s.push(' ');
    }
    s
}

/// Right-justified, zero-filled to `width`, for the numeric identifier fields.
fn pad_num(value: &str, width: usize) -> String {
    let trimmed: String = value.chars().take(width).collect();
    format!("{trimmed:0>width$}")
}

// ------------------------------------------------------------------ auth ----

/// Credentials and merchant descriptors for one Sierra terminal.
#[derive(Debug, Clone)]
pub struct TsysVitalAuthType {
    pub merchant_number: Secret<String>,
    /// Present once the terminal has been authenticated. Global Payments require
    /// G3v049 on every request thereafter.
    pub gen_key: Option<Secret<String>>,
    /// Terminal hierarchy. With the merchant number these identify the terminal
    /// to the host, so they are credential material rather than descriptors.
    pub bin: Secret<String>,
    pub store_number: Secret<String>,
    pub terminal_number: Secret<String>,
    pub developer_id: Secret<String>,
    pub application_id: Secret<String>,
    pub merchant_category_code: String,
    pub merchant_name: String,
    pub merchant_city: String,
    pub merchant_state: String,
    pub merchant_zip: String,
    pub country_code: String,
    pub industry_code: String,
    pub requested_aci: String,
}

fn missing(field: &'static str) -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::MissingRequiredField {
        field_name: field,
        context: IntegrationErrorContext {
            suggested_action: Some(format!(
                "Set `{field}` in the tsys_vital merchant connector account metadata"
            )),
            doc_url: None,
            additional_context: Some(
                "Sierra builds a fixed-width record, so every identifier must be present"
                    .to_string(),
            ),
        },
    })
}

impl TryFrom<&ConnectorSpecificConfig> for TsysVitalAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(config: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match config {
            ConnectorSpecificConfig::TsysVital {
                merchant_number,
                gen_key,
                bin,
                store_number,
                terminal_number,
                developer_id,
                application_id,
                merchant_category_code,
                merchant_name,
                merchant_city,
                merchant_state,
                merchant_zip,
                merchant_country_code,
                industry_label,
                requested_aci,
                ..
            } => Ok(Self {
                merchant_number: merchant_number.clone(),
                gen_key: gen_key.clone(),
                bin: bin.clone().ok_or_else(|| missing("bin"))?,
                store_number: store_number
                    .clone()
                    .ok_or_else(|| missing("store_number"))?,
                terminal_number: terminal_number
                    .clone()
                    .ok_or_else(|| missing("terminal_number"))?,
                developer_id: developer_id
                    .clone()
                    .ok_or_else(|| missing("developer_id"))?,
                application_id: application_id
                    .clone()
                    .ok_or_else(|| missing("application_id"))?,
                merchant_category_code: merchant_category_code
                    .clone()
                    .ok_or_else(|| missing("merchant_category_code"))?,
                merchant_name: merchant_name
                    .clone()
                    .ok_or_else(|| missing("merchant_name"))?,
                merchant_city: merchant_city
                    .clone()
                    .ok_or_else(|| missing("merchant_city"))?,
                merchant_state: merchant_state
                    .clone()
                    .ok_or_else(|| missing("merchant_state"))?,
                merchant_zip: merchant_zip
                    .clone()
                    .ok_or_else(|| missing("merchant_zip"))?,
                country_code: numeric_country_code(*merchant_country_code)?,
                industry_code: industry_code_from_label(industry_label.as_deref()).to_string(),
                requested_aci: requested_aci.clone().unwrap_or_else(|| "Y".to_string()),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: IntegrationErrorContext {
                        suggested_action: Some(
                            "Configure the connector account with TSYS Vital credentials"
                                .to_string(),
                        ),
                        doc_url: None,
                        additional_context: Some(
                            "ConnectorSpecificConfig variant mismatch: expected TsysVital"
                                .to_string(),
                        ),
                    },
                }
            )),
        }
    }
}

// --------------------------------------------------------------- request ----

#[derive(Debug, Default, Deserialize)]
pub struct TsysVitalRequestMetadata {
    /// EIS 1080 §6.239: a terminal-generated counter in the range 0001-9999,
    /// echoed back so a response can be matched to its request.
    pub transaction_sequence_number: Option<String>,
}

/// Serialised to JSON by the macro layer for observability only; `to_frame`
/// produces the bytes that reach Sierra.
#[derive(Debug, Serialize, Deserialize)]
pub struct TsysVitalAuthorizeRequest {
    // bytes 4-55: terminal identity and merchant descriptors
    pub bin: Secret<String>,
    pub merchant_number: Secret<String>,
    pub store_number: Secret<String>,
    pub terminal_number: Secret<String>,
    pub industry_code: String,
    pub currency_code: String,
    pub country_code: String,
    pub city_code: String,
    pub time_zone_differential: String,
    pub merchant_category_code: String,
    // bytes 56-64: per-transaction header
    pub requested_aci: String,
    pub transaction_sequence_number: String,
    pub transaction_code: String,
    pub cardholder_id_code: String,
    pub account_data_source: String,
    // variable-length region
    pub card_number: Secret<String>,
    pub expiry_mmyy: Secret<String>,
    pub address_verification_data: Option<String>,
    pub transaction_amount: String,
    pub merchant_name: String,
    pub merchant_city: String,
    pub merchant_state: String,
    // group 3 addenda
    pub verification_code: Option<Secret<String>>,
    /// G3v017. The wallet's online payment cryptogram, absent on a plain card.
    pub online_payment_cryptogram: Option<Secret<String>>,
    pub moto_ecommerce_indicator: String,
    pub developer_id: Secret<String>,
    pub application_id: Secret<String>,
    /// G3v049. Emitted only when the terminal has been authenticated.
    pub gen_key: Option<Secret<String>>,
}

impl TsysVitalAuthorizeRequest {
    pub fn to_frame(&self) -> Vec<u8> {
        let mut body: Vec<u8> = Vec::with_capacity(256);

        // ---- Group 1, bytes 1-64: fixed width, no separators ----
        body.extend_from_slice(b"D"); // 1  record format
        body.extend_from_slice(b"4"); // 2  interleaved
        body.extend_from_slice(b"."); // 3  message delimiter
        body.extend_from_slice(pad_num(self.bin.peek(), 6).as_bytes()); // 4-9
        body.extend_from_slice(pad_num(self.merchant_number.peek(), 12).as_bytes()); // 10-21
        body.extend_from_slice(pad_num(self.store_number.peek(), 4).as_bytes()); // 22-25
        body.extend_from_slice(pad_num(self.terminal_number.peek(), 4).as_bytes()); // 26-29
        body.extend_from_slice(b"Q"); // 30  device code: Third-Party Developers
        body.extend_from_slice(pad(&self.industry_code, 1).as_bytes()); // 31
        body.extend_from_slice(pad_num(&self.currency_code, 3).as_bytes()); // 32-34
        body.extend_from_slice(pad_num(&self.country_code, 3).as_bytes()); // 35-37
        body.extend_from_slice(pad(&self.city_code, 9).as_bytes()); // 38-46 left-justified
        body.extend_from_slice(b"00"); // 47-48 language indicator
        body.extend_from_slice(pad_num(&self.time_zone_differential, 3).as_bytes()); // 49-51
        body.extend_from_slice(pad_num(&self.merchant_category_code, 4).as_bytes()); // 52-55
        body.extend_from_slice(pad(&self.requested_aci, 1).as_bytes()); // 56  requested ACI
        body.extend_from_slice(pad_num(&self.transaction_sequence_number, 4).as_bytes()); // 57-60
        body.extend_from_slice(pad(&self.transaction_code, 2).as_bytes()); // 61-62
        body.extend_from_slice(pad(&self.cardholder_id_code, 1).as_bytes()); // 63
        body.extend_from_slice(pad(&self.account_data_source, 1).as_bytes()); // 64

        // ---- variable-length region, every field closed by <FS> ----
        // Customer data field: account number <FS> expiry <FS>, then the field's
        // own terminator. Three separators in total — sending two shifts every
        // later field and the host rejects the record with 19 or 57.
        body.extend_from_slice(self.card_number.peek().as_bytes());
        body.push(FS);
        body.extend_from_slice(self.expiry_mmyy.peek().as_bytes());
        body.push(FS);
        body.push(FS);
        // cardholder identification data (AVS)
        if let Some(avs) = &self.address_verification_data {
            body.extend_from_slice(avs.as_bytes());
        }
        body.push(FS);
        // receiving institution ID — not used
        body.push(FS);
        // transaction amount
        body.extend_from_slice(self.transaction_amount.as_bytes());
        body.push(FS);
        // secondary amount — not used on a sale
        body.push(FS);
        // market specific data identifier — not used
        body.push(FS);
        // card acceptor data: 25 + 13 + 2 = exactly 40 bytes
        body.extend_from_slice(pad(&self.merchant_name, 25).as_bytes());
        body.extend_from_slice(pad(&self.merchant_city, 13).as_bytes());
        body.extend_from_slice(pad(&self.merchant_state, 2).as_bytes());
        body.push(FS);
        // reversal / incremental / MIT transaction id — not used on a sale
        body.push(FS);
        // reversal and cancel data I — not used on a sale
        body.push(FS);

        // ---- Group 3 addenda, ascending version order, joined by <GS> ----
        let mut first = true;
        let mut open_group = |body: &mut Vec<u8>, version: &[u8]| {
            if first {
                first = false;
            } else {
                body.push(GS);
            }
            body.extend_from_slice(version);
        };

        if let Some(code) = &self.verification_code {
            // G3v007: '1' = code present, '1' = return the result code,
            // positions 3-6 = the CVV right-justified and space-filled.
            open_group(&mut body, b"007");
            body.extend_from_slice(b"11");
            body.extend_from_slice(format!("{:>4}", code.peek()).as_bytes());
        }

        // G3v014: MOTO / e-commerce indicator
        open_group(&mut body, b"014");
        body.extend_from_slice(self.moto_ecommerce_indicator.as_bytes());

        // G3v017 usage 2: the wallet cryptogram in the CAVV field. Table 5.29
        // makes the CAVV mandatory at 40 characters and the preceding XID
        // optional ("0, 40"), and the two are adjacent with no separator — so a
        // single cryptogram goes in the CAVV slot and the XID is omitted, giving
        // 40 characters after the version number.
        if let Some(cryptogram) = &self.online_payment_cryptogram {
            open_group(&mut body, b"017");
            body.extend_from_slice(pad(cryptogram.peek(), 40).as_bytes());
        }

        // G3v020: developer ID + version ID, then an empty Gateway ID field
        open_group(&mut body, b"020");
        body.extend_from_slice(pad(self.developer_id.peek(), 6).as_bytes());
        body.extend_from_slice(pad(self.application_id.peek(), 4).as_bytes());
        body.push(FS);
        body.push(FS);

        // G3v049: the GenKey. Global Payments require this on every request once
        // the terminal has been authenticated.
        if let Some(key) = &self.gen_key {
            open_group(&mut body, b"049");
            body.extend_from_slice(key.peek().as_bytes());
            body.push(FS);
        }

        frame(body)
    }
}

fn derive_sequence_number(reference: &str) -> String {
    let hash = reference.bytes().fold(2166136261u32, |acc, b| {
        (acc ^ u32::from(b)).wrapping_mul(16777619)
    });
    format!("{:04}", (hash % 9999) + 1)
}

fn numeric_country_code(
    country: Option<common_enums::CountryAlpha2>,
) -> Result<String, error_stack::Report<IntegrationError>> {
    country
        .map(|country| format!("{:03}", common_enums::CountryAlpha2::to_numeric(country)))
        .ok_or_else(|| missing("merchant_country_code"))
}

const MOTO_NOT_AUTHENTICATED: &str = "7";

/// The card data a Sierra authorization needs, however it arrived — a plain card
/// or a decrypted wallet token.
///
/// A wallet pays with a DPAN: a device-specific surrogate for the funding PAN
/// that goes in the Customer Data Field exactly where a PAN would (EIS 1080
/// p88 — "the Token will be contained in the Customer Data Field just as a PAN
/// would be"). What differs is the authentication: the wallet supplies a
/// cryptogram the issuer validates, carried in G3v017.
struct TsysVitalCardSource {
    pan: Secret<String>,
    /// MMYY, as the Customer Data Field wants it.
    expiry_mmyy: Secret<String>,
    /// CVV2, G3v007. Never present on a wallet — the cryptogram replaces it.
    verification_code: Option<Secret<String>>,
    /// G3v017. The wallet's online payment cryptogram.
    online_payment_cryptogram: Option<Secret<String>>,
    /// G3v014, derived from the wallet's ECI and card network.
    moto_ecommerce_indicator: String,
}

/// EIS 1080 §6.158 Table 6.57, bytes of G3v014.
///
/// The wallet hands us an ECI the token requestor generated, and the spec
/// requires it be submitted unchanged in meaning — but the networks number it
/// differently, so it needs translating rather than copying:
///
/// ```text
/// Visa        05 authenticated   06 attempted   07 not authenticated
/// Mastercard  02 authenticated   01 attempted   00 not authenticated
///              ↓                  ↓              ↓
/// G3v014       5                  6              7
/// ```
///
/// §6.158 warns that "if this field contains a value other than 5, 6, or 7, the
/// transaction will not qualify for CAVV processing for electronic commerce", so
/// anything unrecognised falls to `7` — valid, CAVV-eligible, and declaring no
/// authentication, which is the safe thing to claim when we cannot tell.
/// The cryptogram is what the ECI is a claim *about*, so the two are decided
/// together: a wallet that supplied no cryptogram is a PAN_ONLY token however it
/// labelled itself, and must not claim authentication it cannot evidence.
fn moto_indicator_from_eci(eci: Option<&str>, network: &str, has_cryptogram: bool) -> String {
    if !has_cryptogram {
        return MOTO_NOT_AUTHENTICATED.to_string();
    }
    let Some(eci) = eci.map(str::trim).filter(|e| !e.is_empty()) else {
        return MOTO_NOT_AUTHENTICATED.to_string();
    };
    let mastercard = network.eq_ignore_ascii_case("mastercard")
        || network.eq_ignore_ascii_case("master")
        || network.eq_ignore_ascii_case("mc");

    let indicator = if mastercard {
        match eci.trim_start_matches('0') {
            "2" => "5",
            "1" => "6",
            // "00" trims to empty
            "" => "7",
            _ => MOTO_NOT_AUTHENTICATED,
        }
    } else {
        // Visa, Amex, Discover all use the 05/06/07 series.
        match eci.trim_start_matches('0') {
            "5" => "5",
            "6" => "6",
            "7" => "7",
            _ => MOTO_NOT_AUTHENTICATED,
        }
    };
    indicator.to_string()
}

/// Sierra wants MMYY. Wallets give the month and year separately, and the year
/// may be two or four digits depending on the wallet and network.
fn wallet_expiry_mmyy(month: &str, year: &str) -> Secret<String> {
    let mm = format!("{:0>2}", month.trim());
    let yy: String = year
        .trim()
        .chars()
        .rev()
        .take(2)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    Secret::new(format!("{mm}{yy}"))
}

fn wallet_not_decrypted(wallet: &'static str) -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::NotImplemented(
        format!("TSYS Vital needs decrypted {wallet} payment data"),
        IntegrationErrorContext {
            suggested_action: Some(
                "Decrypt the wallet token before the payment reaches the connector".to_string(),
            ),
            doc_url: None,
            additional_context: Some(
                "Sierra carries the DPAN in the Customer Data Field; it cannot forward an \
                 encrypted wallet payload"
                    .to_string(),
            ),
        },
    ))
}

impl TsysVitalCardSource {
    fn from_payment_method<
        T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
    >(
        payment_method: &PaymentMethodData<T>,
    ) -> Result<Self, error_stack::Report<IntegrationError>> {
        match payment_method {
            PaymentMethodData::Card(card) => Ok(Self {
                pan: Secret::new(card.card_number.peek().to_string()),
                expiry_mmyy: card
                    .get_card_expiry_month_year_2_digit_with_delimiter(String::new())?,
                verification_code: Some(card.card_cvc.clone()),
                online_payment_cryptogram: None,
                // A keyed card carries no authentication of its own.
                moto_ecommerce_indicator: MOTO_NOT_AUTHENTICATED.to_string(),
            }),

            PaymentMethodData::Wallet(WalletData::ApplePay(apple_pay)) => {
                match &apple_pay.payment_data {
                    ApplePayPaymentData::Decrypted(data) => Ok(Self {
                        pan: Secret::new(
                            data.application_primary_account_number.peek().to_string(),
                        ),
                        expiry_mmyy: wallet_expiry_mmyy(
                            data.application_expiration_month.peek(),
                            data.application_expiration_year.peek(),
                        ),
                        // The cryptogram authenticates the transaction; there is
                        // no CVV2 behind a device token.
                        verification_code: None,
                        online_payment_cryptogram: Some(
                            data.payment_data.online_payment_cryptogram.clone(),
                        )
                        .filter(|c| !c.peek().trim().is_empty())
                        .map(|c| cryptogram_as_hex(&c))
                        .transpose()?,
                        moto_ecommerce_indicator: moto_indicator_from_eci(
                            data.payment_data.eci_indicator.as_deref(),
                            &apple_pay.payment_method.network,
                            !data
                                .payment_data
                                .online_payment_cryptogram
                                .peek()
                                .trim()
                                .is_empty(),
                        ),
                    }),
                    ApplePayPaymentData::Encrypted(_) => Err(wallet_not_decrypted("Apple Pay")),
                }
            }

            PaymentMethodData::Wallet(WalletData::GooglePay(google_pay)) => {
                match &google_pay.tokenization_data {
                    // A PAN_ONLY token resolves to a funding PAN with no
                    // cryptogram; the absent cryptogram and absent ECI then fall
                    // through to indicator 7, which is the correct claim.
                    GpayTokenizationData::Decrypted(data) => Ok(Self {
                        pan: Secret::new(
                            data.application_primary_account_number.peek().to_string(),
                        ),
                        expiry_mmyy: wallet_expiry_mmyy(
                            data.card_exp_month.peek(),
                            data.card_exp_year.peek(),
                        ),
                        verification_code: None,
                        online_payment_cryptogram: data
                            .cryptogram
                            .clone()
                            .filter(|c| !c.peek().trim().is_empty())
                            .map(|c| cryptogram_as_hex(&c))
                            .transpose()?,
                        moto_ecommerce_indicator: moto_indicator_from_eci(
                            data.eci_indicator.as_deref(),
                            &google_pay.info.card_network,
                            data.cryptogram
                                .as_ref()
                                .is_some_and(|c| !c.peek().trim().is_empty()),
                        ),
                    }),
                    GpayTokenizationData::Encrypted(_) => Err(wallet_not_decrypted("Google Pay")),
                }
            }

            _ => Err(error_stack::report!(IntegrationError::NotImplemented(
                "TSYS Vital supports cards, Apple Pay and Google Pay".to_string(),
                IntegrationErrorContext::default(),
            ))),
        }
    }
}

/// G3v017 carries the cryptogram as 40 hexadecimal characters.
///
/// Both wallets deliver it base64-encoded over 20 raw bytes, and 20 bytes is
/// exactly 40 hex characters — the field is sized for it. The host rejects the
/// base64 form outright: we probed it and got `19 RE ENTER`, where the same
/// cryptogram hex-encoded returned `00`. A cryptogram that is already 40 hex
/// characters is passed through, since some callers decode it themselves.
fn cryptogram_as_hex(
    cryptogram: &Secret<String>,
) -> Result<Secret<String>, error_stack::Report<IntegrationError>> {
    let raw = cryptogram.peek().trim();

    if raw.len() == 40 && raw.chars().all(|c| c.is_ascii_hexdigit()) {
        return Ok(Secret::new(raw.to_ascii_uppercase()));
    }

    base64::engine::general_purpose::STANDARD
        .decode(raw)
        .map(|bytes| Secret::new(hex::encode_upper(bytes)))
        .change_context(IntegrationError::InvalidDataFormat {
            field_name: "online_payment_cryptogram",
            context: IntegrationErrorContext {
                suggested_action: Some(
                    "Supply the wallet cryptogram as base64, or as 40 hexadecimal characters"
                        .to_string(),
                ),
                doc_url: None,
                additional_context: Some(
                    "EIS 1080 G3v017 carries the cryptogram as 40 hex characters; the host \
                     rejects any other encoding with 19"
                        .to_string(),
                ),
            },
        })
}

fn industry_code_from_label(label: Option<&str>) -> &'static str {
    match label
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "auto rental" => "A",
        "bank/financial institution" => "B",
        "direct marketing" => "D",
        "hotel" => "H",
        "limited amount terminal" => "L",
        "oil company/automated fueling system" => "O",
        "passenger transport" => "P",
        "retail/restaurant/grocery" => "R",
        // "unknown or unsure", and everything unrecognised
        _ => "0",
    }
}

/// The first digit encodes direction, increment unit and whether daylight saving
/// is observed; the last two are the magnitude. Every US zone is a whole-hour
/// negative offset, so the first digit is 7 where DST applies and 1 where it does
/// not. The spec's own worked examples - Virginia 705, California 708, Arizona
/// 107 - all fall out of this.
///
/// Resolved from the merchant's state. Split states take their predominant zone.
fn time_zone_differential(state: &str) -> &'static str {
    match state.trim().to_ascii_uppercase().as_str() {
        // no daylight saving
        "AZ" => "107",        // Mountain, no DST
        "HI" => "110",        // Hawaii-Aleutian, no DST
        "PR" | "VI" => "104", // Atlantic, no DST
        "GU" | "MP" => "010", // Chamorro, ahead of GMT
        "AS" => "111",        // Samoa, no DST
        // daylight saving observed
        "AK" => "709",
        "CA" | "NV" | "OR" | "WA" => "708", // Pacific
        "CO" | "ID" | "MT" | "NM" | "UT" | "WY" => "707", // Mountain
        "AL" | "AR" | "IA" | "IL" | "KS" | "LA" | "MN" | "MO" | "MS" | "ND" | "NE" | "OK"
        | "SD" | "TN" | "TX" | "WI" => "706", // Central
        // Eastern, and the default: it is the most populous zone, and a wrong
        // guess shifts timestamps rather than breaking the record.
        _ => "705",
    }
}

/// EIS 1080 §6.57.4: `<street address><space><zip>`, 29 characters at most.
fn build_avs_data(line1: Option<String>, zip: Option<String>) -> Option<String> {
    let avs = match (line1, zip) {
        (Some(street), Some(zip)) => format!("{} {}", street.trim(), zip.trim()),
        (Some(street), None) => street.trim().to_string(),
        (None, Some(zip)) => zip.trim().to_string(),
        (None, None) => return None,
    };
    if avs.is_empty() {
        return None;
    }
    Some(avs.chars().take(29).collect())
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        TsysVitalRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for TsysVitalAuthorizeRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: TsysVitalRouterData<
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
        let auth = TsysVitalAuthType::try_from(&router_data.connector_config)?;

        // Sierra authorizes only. Capture is a row in an EIS 1081 batch file, so
        // there is no online call that could settle an automatic-capture request
        // — accepting one would hold the cardholder's funds against a payment the
        // merchant has no way to complete. Fail loudly at request-build time.
        if router_data.request.is_auto_capture() {
            return Err(error_stack::report!(IntegrationError::NotImplemented(
                "TSYS Vital cannot capture online; use manual capture and settle \
                 through an EIS 1081 batch"
                    .to_string(),
                IntegrationErrorContext {
                    suggested_action: Some(
                        "Set capture_method to MANUAL on the payment".to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "EIS 1080 has no capture transaction code; captures are \
                         Detail rows in an EIS 1081 settlement batch"
                            .to_string(),
                    ),
                },
            )));
        }

        let source =
            TsysVitalCardSource::from_payment_method(&router_data.request.payment_method_data)?;

        let amount = item
            .connector
            .amount_converter
            .convert(&router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;

        // Per-payment values arrive as `connector_metadata.tsys_vital`. A badly
        // shaped object falls back to the default rather than failing the
        // payment: every field in it is optional.
        let request_metadata: TsysVitalRequestMetadata = router_data
            .request
            .metadata
            .clone()
            .and_then(|meta| serde_json::from_value(meta.expose()).ok())
            .unwrap_or_default();

        let sequence_number = request_metadata
            .transaction_sequence_number
            .unwrap_or_else(|| {
                derive_sequence_number(
                    &router_data
                        .resource_common_data
                        .connector_request_reference_id,
                )
            });

        let avs = build_avs_data(
            router_data
                .resource_common_data
                .get_optional_billing_line1()
                .map(|line| line.peek().to_owned()),
            router_data
                .resource_common_data
                .get_optional_billing_zip()
                .map(|zip| zip.peek().to_owned()),
        );

        Ok(Self {
            bin: auth.bin,
            merchant_number: auth.merchant_number,
            store_number: auth.store_number,
            terminal_number: auth.terminal_number,
            industry_code: auth.industry_code,
            currency_code: router_data.request.currency.iso_4217().to_string(),
            country_code: auth.country_code,
            city_code: auth.merchant_zip.clone(),
            time_zone_differential: time_zone_differential(&auth.merchant_state).to_string(),
            merchant_category_code: auth.merchant_category_code,
            requested_aci: auth.requested_aci,
            transaction_sequence_number: sequence_number,
            // 56 = card not present. Sierra authorizes only; capture is an
            // EIS 1081 batch row, so the capture method does not change the code.
            transaction_code: "56".to_string(),
            // N = card not present, including e-commerce, with full AVS.
            cardholder_id_code: "N".to_string(),
            // @ = terminal has no card-reading capability.
            account_data_source: "@".to_string(),
            card_number: source.pan,
            expiry_mmyy: source.expiry_mmyy,
            address_verification_data: avs,
            transaction_amount: amount.to_string(),
            merchant_name: auth.merchant_name,
            merchant_city: auth.merchant_city,
            merchant_state: auth.merchant_state,
            verification_code: source.verification_code,
            online_payment_cryptogram: source.online_payment_cryptogram,
            // G3v014, §6.158: 5 fully authenticated, 6 attempted, 7 not
            // authenticated. A wallet cryptogram makes this 5.
            moto_ecommerce_indicator: source.moto_ecommerce_indicator,
            developer_id: auth.developer_id,
            application_id: auth.application_id,
            gen_key: auth.gen_key,
        })
    }
}

// -------------------------------------------------------------- response ----

/// What later flows replay off the authorization response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TsysVitalPaymentMetadata {
    /// Reversal and Cancel Data I, bytes 1-6. Detail record bytes 45-50.
    pub approval_code: Option<String>,
    /// MMDDYY. Reversal and Cancel Data I bytes 7-12; the Detail record takes
    /// only MMDD, at bytes 51-54.
    pub local_transaction_date: Option<String>,
    /// HHMMSS. Reversal and Cancel Data I bytes 13-18. Detail record bytes 55-60.
    pub local_transaction_time: Option<String>,
    /// Reversal and Cancel Data I bytes 19-30. Not carried in the Detail record.
    pub retrieval_reference_number: Option<String>,
    /// Its own field on a reversal. Detail record bytes 62-76.
    pub transaction_identifier: Option<String>,
    /// Byte 56 of a reversal. Detail record byte 37.
    pub returned_aci: Option<String>,
    /// Detail record byte 38.
    pub authorization_source_code: Option<String>,
    /// Detail record bytes 43-44.
    pub response_code: Option<String>,
    /// Detail record byte 61.
    pub avs_result_code: Option<String>,
    /// Detail record bytes 77-80.
    pub validation_code: Option<String>,
    /// Detail record bytes 39-42. A capture replays the authorization's value.
    pub transaction_sequence_number: Option<String>,
}

/// Decoded EIS 1080 `E`-format authorization response.
///
/// Built by `preprocess_response_bytes` from the positional record, then handed
/// to the macro layer as JSON so the normal response bridge can pick it up.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TsysVitalAuthorizeResponse {
    pub response_code: String,
    /// Byte 4. A reversal must echo this back in byte 56, and the settlement
    /// Detail record carries it too.
    pub returned_aci: Option<String>,
    pub approval_code: Option<String>,
    pub local_transaction_date: Option<String>,
    pub local_transaction_time: Option<String>,
    pub response_text: Option<String>,
    pub avs_result_code: Option<String>,
    pub retrieval_reference_number: Option<String>,
    pub transaction_identifier: Option<String>,
    pub transaction_sequence_number: Option<String>,
    /// Byte 13. Replayed into byte 38 of the settlement Detail record.
    pub authorization_source_code: Option<String>,
    /// Follows the transaction identifier. Bytes 77-80 of the Detail record.
    pub validation_code: Option<String>,
    /// Set when the gateway rejected the record before it reached the host, in
    /// which case the body is plain text such as
    /// `501 - Bad BIN or Host Disconnect.` rather than an `E`-format record.
    pub gateway_error: Option<String>,
}

fn slice_field(record: &[u8], from: usize, to: usize) -> Option<String> {
    record
        .get(from - 1..to)
        .map(|bytes| String::from_utf8_lossy(bytes).trim().to_string())
        .filter(|s| !s.is_empty())
}

impl TsysVitalAuthorizeResponse {
    /// The gateway answers HTTP 200 for everything, so this also has to
    /// recognise its plain-text error bodies.
    pub fn from_body(body: &[u8]) -> Self {
        // Gateway-level rejection: no framing, just text like "507 - Unknown ...".
        if body.first() != Some(&STX) {
            let text = String::from_utf8_lossy(body).trim().to_string();
            let code = text
                .split(" - ")
                .next()
                .map(|c| c.trim().to_string())
                .filter(|c| !c.is_empty())
                .unwrap_or_else(|| "GATEWAY".to_string());
            return Self {
                response_code: code,
                gateway_error: Some(text),
                ..Default::default()
            };
        }

        // Strip <STX> at the front and <ETX><LRC> at the back so that byte 1 of
        // the spec lines up with index 0 of `record`.
        // A truncated body yields an empty record rather than panicking; it then
        // decodes to an empty response code, which maps to a failure.
        let record = body
            .get(1..body.len().saturating_sub(2))
            .unwrap_or_default();

        Self {
            response_code: slice_field(record, 18, 19).unwrap_or_default(),
            returned_aci: slice_field(record, 4, 4),
            transaction_sequence_number: slice_field(record, 14, 17),
            approval_code: slice_field(record, 20, 25),
            local_transaction_date: slice_field(record, 26, 31),
            local_transaction_time: slice_field(record, 32, 37),
            response_text: slice_field(record, 38, 53),
            avs_result_code: slice_field(record, 54, 54),
            retrieval_reference_number: slice_field(record, 55, 66),
            transaction_identifier: record
                .get(67..)
                .and_then(|rest| rest.split(|b| *b == FS).next())
                .map(|bytes| String::from_utf8_lossy(bytes).trim().to_string())
                .filter(|s| !s.is_empty()),
            authorization_source_code: slice_field(record, 13, 13),
            validation_code: record
                .get(67..)
                .and_then(|rest| rest.split(|b| *b == FS).nth(1))
                .map(|bytes| String::from_utf8_lossy(bytes).trim().to_string())
                .filter(|s| !s.is_empty()),
            gateway_error: None,
        }
    }

    /// EIS 1080 §6.185. The authorizing system's own 12-character handle, which
    /// is what Global Payments support and retrieval requests are keyed on. It is
    /// required on reversals and incremental authorizations, though it is not
    /// carried in the settlement Detail record.
    ///
    /// Everything else a reversal or settlement row needs travels in
    /// `connector_metadata` — see [`TsysVitalPaymentMetadata`].
    fn connector_transaction_id(&self) -> String {
        self.retrieval_reference_number.clone().unwrap_or_default()
    }

    /// The values later flows replay, collected off the authorization response.
    fn payment_metadata(&self) -> TsysVitalPaymentMetadata {
        TsysVitalPaymentMetadata {
            approval_code: self.approval_code.clone(),
            local_transaction_date: self.local_transaction_date.clone(),
            local_transaction_time: self.local_transaction_time.clone(),
            retrieval_reference_number: self.retrieval_reference_number.clone(),
            transaction_identifier: self.transaction_identifier.clone(),
            returned_aci: self.returned_aci.clone(),
            authorization_source_code: self.authorization_source_code.clone(),
            response_code: Some(self.response_code.clone()),
            avs_result_code: self.avs_result_code.clone(),
            validation_code: self.validation_code.clone(),
            transaction_sequence_number: self.transaction_sequence_number.clone(),
        }
    }
}

/// EIS 1080 §6.184. The spec is explicit that the POS must branch on the
/// response code and never on the response text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TsysVitalResponseCode {
    Approved,
    PartialApproval,
    ReferToIssuer,
    Declined,
    /// Our message was malformed, or the terminal is not set up.
    IntegrationFault,
    /// Host unavailable; the spec's remedy is to resend with a Repeat code.
    Retryable,
    /// Anything the host adds later. Never treated as an approval.
    Unknown,
}

impl From<&str> for TsysVitalResponseCode {
    fn from(code: &str) -> Self {
        match code {
            "00" | "08" | "11" | "85" => Self::Approved,
            "10" => Self::PartialApproval,
            "01" | "02" => Self::ReferToIssuer,
            "04" | "05" | "07" | "14" | "15" | "41" | "43" | "46" | "51" | "54" | "57" | "58"
            | "59" | "61" | "62" | "63" | "65" | "75" | "82" | "93" | "6P" | "CV" | "D3" => {
                Self::Declined
            }
            "03" | "12" | "13" | "30" | "E1" | "E2" | "E3" | "EA" | "EB" | "EC" => {
                Self::IntegrationFault
            }
            "06" | "28" | "91" | "92" | "96" => Self::Retryable,
            _ => Self::Unknown,
        }
    }
}

impl From<TsysVitalResponseCode> for AttemptStatus {
    fn from(code: TsysVitalResponseCode) -> Self {
        match code {
            // Sierra authorizes only — funds are captured by an EIS 1081 batch.
            // Automatic capture is rejected before the request is built, so an
            // approval here is always an authorization, never a charge.
            TsysVitalResponseCode::Approved => Self::Authorized,
            // We never send the partial-authorization indicator (G3v026), so the
            // host should not return this. If it does, the authorized amount is
            // in G3v022, which this flow does not request.
            TsysVitalResponseCode::PartialApproval => Self::Authorized,
            TsysVitalResponseCode::ReferToIssuer => Self::Failure,
            TsysVitalResponseCode::Declined => Self::Failure,
            TsysVitalResponseCode::IntegrationFault => Self::Failure,
            TsysVitalResponseCode::Retryable => Self::Failure,
            TsysVitalResponseCode::Unknown => Self::Failure,
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<TsysVitalAuthorizeResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<TsysVitalAuthorizeResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        let router_data = &item.router_data;

        let code = TsysVitalResponseCode::from(response.response_code.as_str());
        let status = AttemptStatus::from(code);

        if domain_types::utils::is_payment_failure(status) {
            // The gateway answers HTTP 200 even for its own rejections, so a
            // gateway error surfaces here rather than in `build_error_response`.
            let message = response
                .gateway_error
                .clone()
                .or_else(|| response.response_text.clone())
                .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string());

            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    code: if response.response_code.is_empty() {
                        common_utils::consts::NO_ERROR_CODE.to_string()
                    } else {
                        response.response_code.clone()
                    },
                    message,
                    reason: response.response_text.clone(),
                    status_code: item.http_code,
                    attempt_status: Some(FlowStatus::Payment(status)),
                    ..Default::default()
                }),
                ..router_data.clone()
            });
        }

        let payments_response_data = PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(response.connector_transaction_id()),
            redirection_data: None,
            // The transaction id carries only the retrieval reference number;
            // everything a reversal or settlement row replays travels here.
            connector_metadata: serde_json::to_value(response.payment_metadata()).ok(),
            mandate_reference: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: response.retrieval_reference_number.clone(),
            incremental_authorization_allowed: None,
            splits: None,
            status_code: item.http_code,
            payment_account_reference: None,
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data.clone()
            },
            response: Ok(payments_response_data),
            ..router_data.clone()
        })
    }
}

// ------------------------------------------------------------------ void ----

/// One EIS 1080 `D`-format reversal record (Table 8.10).
#[derive(Debug, Serialize, Deserialize)]
pub struct TsysVitalVoidRequest {
    pub bin: Secret<String>,
    pub merchant_number: Secret<String>,
    pub store_number: Secret<String>,
    pub terminal_number: Secret<String>,
    pub industry_code: String,
    pub currency_code: String,
    pub country_code: String,
    pub city_code: String,
    pub time_zone_differential: String,
    pub merchant_category_code: String,
    /// Byte 56. On a reversal this is the Returned ACI from the original
    /// authorization response, not the Requested ACI we sent (§6.186).
    pub returned_aci: String,
    pub transaction_sequence_number: String,
    pub card_number: Secret<String>,
    pub expiry_mmyy: Secret<String>,
    /// §6.231. The total of every authorization for this transaction, including
    /// any incrementals — not the amount being released.
    pub total_authorized_amount: String,
    /// §6.206. Empty for a full void; set to the amount being kept for a partial
    /// reversal, and the host derives the release itself.
    pub settlement_amount: Option<String>,
    pub merchant_name: String,
    pub merchant_city: String,
    pub merchant_state: String,
    /// §6.237, copied from the original authorization response.
    pub transaction_identifier: String,
    /// §6.187 Reversal and Cancel Data I: one 30-byte block of approval code (6)
    /// + local date (6) + local time (6) + retrieval reference number (12), all
    /// taken from the original response.
    pub reversal_and_cancel_data: String,
    pub developer_id: Secret<String>,
    pub application_id: Secret<String>,
    pub gen_key: Option<Secret<String>>,
}

impl TsysVitalVoidRequest {
    /// Assembles the framed reversal. Byte offsets in the comments are the
    /// spec's (EIS 1080 Table 8.10).
    pub fn to_frame(&self) -> Vec<u8> {
        let mut body: Vec<u8> = Vec::with_capacity(256);

        // ---- Group 1, bytes 1-64: fixed width, no separators ----
        body.extend_from_slice(b"D"); // 1  record format
        body.extend_from_slice(b"4"); // 2  interleaved
        body.extend_from_slice(b"."); // 3  message delimiter
        body.extend_from_slice(pad_num(self.bin.peek(), 6).as_bytes()); // 4-9
        body.extend_from_slice(pad_num(self.merchant_number.peek(), 12).as_bytes()); // 10-21
        body.extend_from_slice(pad_num(self.store_number.peek(), 4).as_bytes()); // 22-25
        body.extend_from_slice(pad_num(self.terminal_number.peek(), 4).as_bytes()); // 26-29
        body.extend_from_slice(b"Q"); // 30  device code: Third-Party Developers
        body.extend_from_slice(pad(&self.industry_code, 1).as_bytes()); // 31
        body.extend_from_slice(pad_num(&self.currency_code, 3).as_bytes()); // 32-34
        body.extend_from_slice(pad_num(&self.country_code, 3).as_bytes()); // 35-37
        body.extend_from_slice(pad(&self.city_code, 9).as_bytes()); // 38-46 left-justified
        body.extend_from_slice(b"00"); // 47-48 language indicator
        body.extend_from_slice(pad_num(&self.time_zone_differential, 3).as_bytes()); // 49-51
        body.extend_from_slice(pad_num(&self.merchant_category_code, 4).as_bytes()); // 52-55
                                                                                     // 56  the ACI the host RETURNED on the original authorization, not the
                                                                                     //     one we asked for on the sale (§6.186).
        body.extend_from_slice(pad(&self.returned_aci, 1).as_bytes());
        body.extend_from_slice(pad_num(&self.transaction_sequence_number, 4).as_bytes()); // 57-60
                                                                                          // 61-62  59 = pre-settlement reversal. 5A (store and forward, after the
                                                                                          //        batch cut) is deliberately not implemented: Global Payments call
                                                                                          //        it "rarely, if ever used" and route post-cut cancellations to a
                                                                                          //        CR Credit/Return row in the next batch instead.
        body.extend_from_slice(b"59");
        body.extend_from_slice(b"@"); // 63  cardholder ID code
        body.extend_from_slice(b"@"); // 64  account data source

        // ---- variable-length region, every field closed by <FS> ----
        // Customer data field: account number <FS> expiry <FS>, then the field's
        // own terminator. Three separators in total — sending two shifts every
        // later field and the host rejects the record with 19 or 57.
        body.extend_from_slice(self.card_number.peek().as_bytes());
        body.push(FS);
        body.extend_from_slice(self.expiry_mmyy.peek().as_bytes());
        body.push(FS);
        body.push(FS);
        // cardholder identification data — no AVS on a reversal
        body.push(FS);
        // receiving institution ID — not used
        body.push(FS);
        // total authorized amount: every authorization for this transaction,
        // including incrementals — not the amount being released (§6.231)
        body.extend_from_slice(self.total_authorized_amount.as_bytes());
        body.push(FS);
        // settlement amount: empty = full void, populated = partial reversal and
        // the host derives the release itself (§6.206)
        if let Some(amount) = &self.settlement_amount {
            body.extend_from_slice(amount.as_bytes());
        }
        body.push(FS);
        // market specific data identifier — not used
        body.push(FS);
        // card acceptor data: 25 + 13 + 2 = exactly 40 bytes
        body.extend_from_slice(pad(&self.merchant_name, 25).as_bytes());
        body.extend_from_slice(pad(&self.merchant_city, 13).as_bytes());
        body.extend_from_slice(pad(&self.merchant_state, 2).as_bytes());
        body.push(FS);
        // transaction identifier, copied from the original response
        body.extend_from_slice(pad(&self.transaction_identifier, 15).as_bytes());
        body.push(FS);
        // reversal and cancel data I: approval code (6) + local date (6) +
        // local time (6) + retrieval reference number (12), no separators
        body.extend_from_slice(self.reversal_and_cancel_data.as_bytes());
        body.push(FS);

        // ---- Group 3 addenda, ascending version order, joined by <GS> ----
        let mut first = true;
        let mut open_group = |body: &mut Vec<u8>, version: &[u8]| {
            if first {
                first = false;
            } else {
                body.push(GS);
            }
            body.extend_from_slice(version);
        };

        // G3v014: MOTO / e-commerce indicator. Global Payments advise sending
        // the same values on a reversal as were sent on the sale.
        open_group(&mut body, b"014");
        body.extend_from_slice(b"7");

        // G3v020: developer ID + version ID, then an empty Gateway ID field
        open_group(&mut body, b"020");
        body.extend_from_slice(pad(self.developer_id.peek(), 6).as_bytes());
        body.extend_from_slice(pad(self.application_id.peek(), 4).as_bytes());
        body.push(FS);
        body.push(FS);

        // G3v049: the GenKey. Global Payments require this on every request once
        // the terminal has been authenticated.
        if let Some(key) = &self.gen_key {
            open_group(&mut body, b"049");
            body.extend_from_slice(key.peek().as_bytes());
            body.push(FS);
        }

        frame(body)
    }
}

impl TsysVitalPaymentMetadata {
    /// Recovered from `connector_feature_data` on a follow-up request.
    fn from_connector_feature_data(
        data: Option<&common_utils::pii::SecretSerdeValue>,
    ) -> Result<Self, error_stack::Report<IntegrationError>> {
        let data = data.ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "connector_feature_data",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Pass the authorization's connector_metadata back as \
                         connector_feature_data on the void request"
                            .to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "A Sierra reversal needs the approval code, local date, local time and \
                         retrieval reference number from the original authorization response"
                            .to_string(),
                    ),
                },
            })
        })?;

        Self::deserialize(data.peek()).change_context(IntegrationError::InvalidDataFormat {
            field_name: "connector_feature_data",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "Expected the TSYS Vital authorization metadata written by Authorize"
                        .to_string(),
                ),
                ..Default::default()
            },
        })
    }

    /// EIS 1080 §6.187. One 30-byte block, fixed widths, no separators.
    fn reversal_and_cancel_data(&self) -> String {
        format!(
            "{}{}{}{}",
            pad(self.approval_code.as_deref().unwrap_or_default(), 6),
            pad(
                self.local_transaction_date.as_deref().unwrap_or_default(),
                6
            ),
            pad(
                self.local_transaction_time.as_deref().unwrap_or_default(),
                6
            ),
            pad(
                self.retrieval_reference_number
                    .as_deref()
                    .unwrap_or_default(),
                12
            ),
        )
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        TsysVitalRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for TsysVitalVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: TsysVitalRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = TsysVitalAuthType::try_from(&router_data.connector_config)?;
        let original = TsysVitalPaymentMetadata::from_connector_feature_data(
            router_data.request.connector_feature_data.as_ref(),
        )?;

        // A Sierra reversal repeats the account number and expiry — for a wallet
        // that is the DPAN, the same value the sale carried. There is no token or
        // handle that stands in for them.
        let source = router_data
            .request
            .payment_method_data
            .as_ref()
            .ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingRequiredField {
                    field_name: "payment_method_data",
                    context: IntegrationErrorContext {
                        suggested_action: Some(
                            "Send the original payment method on the void request".to_string(),
                        ),
                        doc_url: None,
                        additional_context: Some(
                            "EIS 1080 Table 8.10 requires the account number and expiry in the \
                             Customer Data Field of a reversal"
                                .to_string(),
                        ),
                    },
                })
            })
            .and_then(TsysVitalCardSource::from_payment_method)?;

        // §6.231: the amount field of a reversal carries the TOTAL authorized,
        // not the amount being released.
        let money = router_data.request.money.as_ref().ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "amount",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Send the originally authorized amount on the void request".to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "EIS 1080 §6.231 requires the total authorized amount on a reversal"
                            .to_string(),
                    ),
                },
            })
        })?;
        let total_authorized_amount = item
            .connector
            .amount_converter
            .convert(money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;

        let request_metadata: TsysVitalRequestMetadata = router_data
            .request
            .metadata
            .clone()
            .and_then(|meta| serde_json::from_value(meta.expose()).ok())
            .unwrap_or_default();

        // A reversal is itself an authorization request message, so it draws a
        // NEW sequence number. It bears no arithmetic relationship to the
        // original's — the link is Reversal and Cancel Data I.
        let transaction_sequence_number = request_metadata
            .transaction_sequence_number
            .unwrap_or_else(|| {
                derive_sequence_number(
                    &router_data
                        .resource_common_data
                        .connector_request_reference_id,
                )
            });

        Ok(Self {
            bin: auth.bin,
            merchant_number: auth.merchant_number,
            store_number: auth.store_number,
            terminal_number: auth.terminal_number,
            industry_code: auth.industry_code,
            currency_code: money.currency().iso_4217().to_string(),
            country_code: auth.country_code,
            city_code: auth.merchant_zip,
            time_zone_differential: time_zone_differential(&auth.merchant_state).to_string(),
            merchant_category_code: auth.merchant_category_code,
            returned_aci: original.returned_aci.clone().unwrap_or_default(),
            transaction_sequence_number,
            card_number: source.pan,
            expiry_mmyy: source.expiry_mmyy,
            total_authorized_amount: total_authorized_amount.to_string(),
            settlement_amount: None,
            merchant_name: auth.merchant_name,
            merchant_city: auth.merchant_city,
            merchant_state: auth.merchant_state,
            transaction_identifier: original.transaction_identifier.clone().unwrap_or_default(),
            reversal_and_cancel_data: original.reversal_and_cancel_data(),
            developer_id: auth.developer_id,
            application_id: auth.application_id,
            gen_key: auth.gen_key,
        })
    }
}

/// Sierra answers a reversal with the same `E`-format record as an
/// authorization. A distinct type is required because the macro layer generates
/// one templating struct per response body, so the two flows cannot share one.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TsysVitalVoidResponse(pub TsysVitalAuthorizeResponse);

impl TryFrom<ResponseRouterData<TsysVitalVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<TsysVitalVoidResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response.0;
        let router_data = item.router_data;

        // An approval here means the hold has been released, not that money
        // moved — a reversal never settles.
        let status = if TsysVitalResponseCode::from(response.response_code.as_str())
            == TsysVitalResponseCode::Approved
        {
            AttemptStatus::Voided
        } else {
            AttemptStatus::VoidFailed
        };

        if status == AttemptStatus::VoidFailed {
            let message = response
                .gateway_error
                .clone()
                .or_else(|| response.response_text.clone())
                .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string());

            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    code: if response.response_code.is_empty() {
                        common_utils::consts::NO_ERROR_CODE.to_string()
                    } else {
                        response.response_code.clone()
                    },
                    message,
                    reason: response.response_text.clone(),
                    status_code: item.http_code,
                    attempt_status: Some(FlowStatus::Payment(status)),
                    ..Default::default()
                }),
                ..router_data
            });
        }

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data.clone()
            },
            response: Ok(PaymentsResponseData::TransactionResponse {
                // The host issues a fresh transaction identifier for the reversal
                // itself; the retrieval reference number stays the handle.
                resource_id: ResponseId::ConnectorTransactionId(
                    response.connector_transaction_id(),
                ),
                redirection_data: None,
                connector_metadata: serde_json::to_value(response.payment_metadata()).ok(),
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: response.retrieval_reference_number.clone(),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            }),
            ..router_data
        })
    }
}

/// Sierra never returns a non-2xx status, so this only covers transport-level
/// failures in front of the gateway.
#[derive(Debug, Default, Deserialize, Serialize)]
pub struct TsysVitalErrorResponse {
    pub response_code: Option<String>,
    pub gateway_error: Option<String>,
}
