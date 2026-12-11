//! TSYS Sierra (Global Payments Gen2) — EIS 1080 authorization record.
//!
//! Sierra is not a JSON API. An authorization is a fixed-width positional ASCII
//! record: bytes 1-64 sit at exact offsets, everything after is delimited by raw
//! control characters, and the whole thing is framed `<STX> … <ETX> <LRC>` where
//! the LRC is an 8-bit XOR the host verifies.
//!
//! The typed request struct below exists so the macro layer can serialise it for
//! observability; `to_frame` turns it into the bytes that actually go on the wire.

use common_enums::AttemptStatus;
use domain_types::{
    connector_flow::Authorize,
    connector_types::{PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData, ResponseId},
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes},
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use super::TsysSierraRouterData;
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
///
/// `merchant_number` arrives from `connector_account_details`; everything else
/// from the merchant connector account metadata. Sierra has no API key — the
/// terminal is identified entirely by these numbers inside the record.
#[derive(Debug, Clone)]
pub struct TsysSierraAuthType {
    pub merchant_number: Secret<String>,
    /// Present once the terminal has been authenticated. Global Payments require
    /// G3v049 on every request thereafter.
    pub gen_key: Option<Secret<String>>,
    pub bin: String,
    pub store_number: String,
    pub terminal_number: String,
    pub developer_id: String,
    pub application_id: String,
    pub merchant_category_code: String,
    pub merchant_name: String,
    pub merchant_city: String,
    pub merchant_state: String,
    pub merchant_zip: String,
    pub time_zone_differential: String,
    pub device_code: String,
    pub industry_code: String,
    pub requested_aci: String,
}

fn missing(field: &'static str) -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::MissingRequiredField {
        field_name: field,
        context: IntegrationErrorContext {
            suggested_action: Some(format!(
                "Set `{field}` in the tsys_sierra merchant connector account metadata"
            )),
            doc_url: None,
            additional_context: Some(
                "Sierra builds a fixed-width record, so every identifier must be present"
                    .to_string(),
            ),
        },
    })
}

impl TryFrom<&ConnectorSpecificConfig> for TsysSierraAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(config: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match config {
            ConnectorSpecificConfig::TsysSierra {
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
                time_zone_differential,
                device_code,
                industry_code,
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
                time_zone_differential: time_zone_differential
                    .clone()
                    .ok_or_else(|| missing("time_zone_differential"))?,
                // These three have a sensible default for a card-not-present
                // gateway integration, so they stay optional in config.
                device_code: device_code.clone().unwrap_or_else(|| "Q".to_string()),
                industry_code: industry_code.clone().unwrap_or_else(|| "D".to_string()),
                requested_aci: requested_aci.clone().unwrap_or_else(|| "Y".to_string()),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: IntegrationErrorContext {
                        suggested_action: Some(
                            "Configure the connector account with TSYS Sierra credentials"
                                .to_string(),
                        ),
                        doc_url: None,
                        additional_context: Some(
                            "ConnectorSpecificConfig variant mismatch: expected TsysSierra"
                                .to_string(),
                        ),
                    },
                }
            )),
        }
    }
}

// --------------------------------------------------------------- request ----

/// Per-payment values the connector reads from `connector_metadata.tsys_sierra`.
#[derive(Debug, Default, Deserialize)]
pub struct TsysSierraRequestMetadata {
    /// EIS 1080 §6.239: a terminal-generated counter in the range 0001-9999,
    /// echoed back so a response can be matched to its request. Supply it to
    /// own the counter; otherwise the connector derives a stable value from the
    /// attempt reference.
    pub transaction_sequence_number: Option<String>,
}

/// One EIS 1080 `D`-format authorization record, field by field.
///
/// Serialised to JSON by the macro layer for observability only; `to_frame`
/// produces the bytes that reach Sierra.
#[derive(Debug, Serialize, Deserialize)]
pub struct TsysSierraAuthorizeRequest {
    // bytes 4-55: terminal identity and merchant descriptors
    pub bin: String,
    pub merchant_number: Secret<String>,
    pub store_number: String,
    pub terminal_number: String,
    pub device_code: String,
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
    pub moto_ecommerce_indicator: String,
    pub developer_id: String,
    pub application_id: String,
    /// G3v049. Emitted only when the terminal has been authenticated.
    pub gen_key: Option<Secret<String>>,
}

impl TsysSierraAuthorizeRequest {
    /// Assembles the framed record. Byte offsets in the comments are the spec's.
    pub fn to_frame(&self) -> Vec<u8> {
        let mut body: Vec<u8> = Vec::with_capacity(256);

        // ---- Group 1, bytes 1-64: fixed width, no separators ----
        body.extend_from_slice(b"D"); // 1  record format
        body.extend_from_slice(b"4"); // 2  interleaved
        body.extend_from_slice(b"."); // 3  message delimiter
        body.extend_from_slice(pad_num(&self.bin, 6).as_bytes()); // 4-9
        body.extend_from_slice(pad_num(self.merchant_number.peek(), 12).as_bytes()); // 10-21
        body.extend_from_slice(pad_num(&self.store_number, 4).as_bytes()); // 22-25
        body.extend_from_slice(pad_num(&self.terminal_number, 4).as_bytes()); // 26-29
        body.extend_from_slice(pad(&self.device_code, 1).as_bytes()); // 30
        body.extend_from_slice(pad(&self.industry_code, 1).as_bytes()); // 31
        body.extend_from_slice(pad_num(&self.currency_code, 3).as_bytes()); // 32-34
        body.extend_from_slice(pad_num(&self.country_code, 3).as_bytes()); // 35-37
        body.extend_from_slice(pad(&self.city_code, 9).as_bytes()); // 38-46 left-justified
        body.extend_from_slice(b"00"); // 47-48 language
        body.extend_from_slice(pad_num(&self.time_zone_differential, 3).as_bytes()); // 49-51
        body.extend_from_slice(pad_num(&self.merchant_category_code, 4).as_bytes()); // 52-55
        body.extend_from_slice(pad(&self.requested_aci, 1).as_bytes()); // 56
        body.extend_from_slice(pad_num(&self.transaction_sequence_number, 4).as_bytes()); // 57-60
        body.extend_from_slice(pad(&self.transaction_code, 2).as_bytes()); // 61-62
        body.extend_from_slice(pad(&self.cardholder_id_code, 1).as_bytes()); // 63
        body.extend_from_slice(pad(&self.account_data_source, 1).as_bytes()); // 64

        // ---- variable region: order fixed by Table 5.5. Every field below is
        // terminated by <FS>, present even when the field itself is empty. ----

        // customer data field: PAN <FS> expiry
        body.extend_from_slice(self.card_number.peek().as_bytes());
        body.push(FS);
        body.extend_from_slice(self.expiry_mmyy.peek().as_bytes());
        body.push(FS);
        // cardholder identification data (AVS)
        if let Some(avs) = &self.address_verification_data {
            body.extend_from_slice(avs.as_bytes());
        }
        body.push(FS);
        // receiving institution ID — not used
        body.push(FS);
        body.extend_from_slice(self.transaction_amount.as_bytes());
        body.push(FS);
        // secondary amount — not used
        body.push(FS);
        // market specific data identifier — not used
        body.push(FS);
        // card acceptor data: 25 + 13 + 2 = exactly 40 bytes
        body.extend_from_slice(pad(&self.merchant_name, 25).as_bytes());
        body.extend_from_slice(pad(&self.merchant_city, 13).as_bytes());
        body.extend_from_slice(pad(&self.merchant_state, 2).as_bytes());
        body.push(FS);
        // reversal / incremental / MIT transaction id — not used
        body.push(FS);
        // reversal and cancel data I — not used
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

        // G3v020: developer ID + version ID, then an empty Gateway ID field
        open_group(&mut body, b"020");
        body.extend_from_slice(pad(&self.developer_id, 6).as_bytes());
        body.extend_from_slice(pad(&self.application_id, 4).as_bytes());
        body.push(FS);
        body.push(FS);

        // G3v049: the GenKey, 24 characters on an authorization request.
        // Global Payments require this on every request once the terminal has
        // been authenticated.
        if let Some(key) = &self.gen_key {
            open_group(&mut body, b"049");
            body.extend_from_slice(key.peek().as_bytes());
            body.push(FS);
        }

        frame(body)
    }
}

/// EIS 1080 §6.239 wants a terminal counter in 0001-9999. A stateless connector
/// has no counter, so when the caller does not supply one we derive a stable
/// value from the attempt reference. The field's purpose is matching a response
/// to its request, which HTTP already gives us; a per-request value satisfies
/// that even though it does not strictly increment.
fn derive_sequence_number(reference: &str) -> String {
    let hash = reference.bytes().fold(2166136261u32, |acc, b| {
        (acc ^ u32::from(b)).wrapping_mul(16777619)
    });
    format!("{:04}", (hash % 9999) + 1)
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
        TsysSierraRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for TsysSierraAuthorizeRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: TsysSierraRouterData<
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
        let auth = TsysSierraAuthType::try_from(&router_data.connector_config)?;

        // Sierra authorizes only. Capture is a row in an EIS 1081 batch file, so
        // there is no online call that could settle an automatic-capture request
        // — accepting one would hold the cardholder's funds against a payment the
        // merchant has no way to complete. Fail loudly at request-build time.
        if router_data.request.is_auto_capture() {
            return Err(error_stack::report!(IntegrationError::NotImplemented(
                "TSYS Sierra cannot capture online; use manual capture and settle \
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

        let card = match &router_data.request.payment_method_data {
            PaymentMethodData::Card(card) => card,
            _ => {
                return Err(error_stack::report!(IntegrationError::NotImplemented(
                    "TSYS Sierra supports card payments only".to_string(),
                    IntegrationErrorContext::default(),
                )))
            }
        };

        let amount = item
            .connector
            .amount_converter
            .convert(&router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;

        // Per-payment values arrive as `connector_metadata.tsys_sierra`. A badly
        // shaped object falls back to the default rather than failing the
        // payment: every field in it is optional.
        let request_metadata: TsysSierraRequestMetadata = router_data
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

        let country_code = router_data
            .resource_common_data
            .get_optional_billing_country()
            .map(|country| format!("{:03}", common_enums::CountryAlpha2::to_numeric(country)))
            .unwrap_or_else(|| "840".to_string());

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
            device_code: auth.device_code,
            industry_code: auth.industry_code,
            currency_code: router_data.request.currency.iso_4217().to_string(),
            country_code,
            city_code: auth.merchant_zip.clone(),
            time_zone_differential: auth.time_zone_differential,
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
            card_number: Secret::new(card.card_number.peek().to_string()),
            expiry_mmyy: card.get_card_expiry_month_year_2_digit_with_delimiter(String::new())?,
            address_verification_data: avs,
            transaction_amount: amount.to_string(),
            merchant_name: auth.merchant_name,
            merchant_city: auth.merchant_city,
            merchant_state: auth.merchant_state,
            verification_code: Some(card.card_cvc.clone()),
            // 7 = non-authenticated security transaction, i.e. plain e-commerce.
            moto_ecommerce_indicator: "7".to_string(),
            developer_id: auth.developer_id,
            application_id: auth.application_id,
            gen_key: auth.gen_key,
        })
    }
}

// -------------------------------------------------------------- response ----

/// Decoded EIS 1080 `E`-format authorization response.
///
/// Built by `preprocess_response_bytes` from the positional record, then handed
/// to the macro layer as JSON so the normal response bridge can pick it up.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TsysSierraAuthorizeResponse {
    pub response_code: String,
    pub approval_code: Option<String>,
    pub local_transaction_date: Option<String>,
    pub local_transaction_time: Option<String>,
    pub response_text: Option<String>,
    pub avs_result_code: Option<String>,
    pub retrieval_reference_number: Option<String>,
    pub transaction_identifier: Option<String>,
    pub transaction_sequence_number: Option<String>,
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

impl TsysSierraAuthorizeResponse {
    /// Decodes the body returned by the gateway.
    ///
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
            transaction_sequence_number: slice_field(record, 14, 17),
            approval_code: slice_field(record, 20, 25),
            local_transaction_date: slice_field(record, 26, 31),
            local_transaction_time: slice_field(record, 32, 37),
            response_text: slice_field(record, 38, 53),
            avs_result_code: slice_field(record, 54, 54),
            retrieval_reference_number: slice_field(record, 55, 66),
            // Byte 67 is the market-specific data identifier; the transaction
            // identifier follows it and runs to the first <FS>.
            transaction_identifier: record
                .get(67..)
                .and_then(|rest| rest.split(|b| *b == FS).next())
                .map(|bytes| String::from_utf8_lossy(bytes).trim().to_string())
                .filter(|s| !s.is_empty()),
            gateway_error: None,
        }
    }

    /// A later reversal needs approval code, local date, local time and the
    /// retrieval reference number together — Sierra returns no single handle —
    /// so they travel as one delimited composite.
    fn connector_transaction_id(&self) -> String {
        [
            self.approval_code.as_deref().unwrap_or_default(),
            self.local_transaction_date.as_deref().unwrap_or_default(),
            self.local_transaction_time.as_deref().unwrap_or_default(),
            self.retrieval_reference_number
                .as_deref()
                .unwrap_or_default(),
            self.transaction_identifier.as_deref().unwrap_or_default(),
        ]
        .join("|")
    }
}

/// EIS 1080 §6.184. The spec is explicit that the POS must branch on the
/// response code and never on the response text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TsysSierraResponseCode {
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

impl From<&str> for TsysSierraResponseCode {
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

impl From<TsysSierraResponseCode> for AttemptStatus {
    fn from(code: TsysSierraResponseCode) -> Self {
        match code {
            // Sierra authorizes only — funds are captured by an EIS 1081 batch.
            // Automatic capture is rejected before the request is built, so an
            // approval here is always an authorization, never a charge.
            TsysSierraResponseCode::Approved => Self::Authorized,
            // We never send the partial-authorization indicator (G3v026), so the
            // host should not return this. If it does, the authorized amount is
            // in G3v022, which this flow does not request.
            TsysSierraResponseCode::PartialApproval => Self::Authorized,
            TsysSierraResponseCode::ReferToIssuer => Self::Failure,
            TsysSierraResponseCode::Declined => Self::Failure,
            TsysSierraResponseCode::IntegrationFault => Self::Failure,
            TsysSierraResponseCode::Retryable => Self::Failure,
            TsysSierraResponseCode::Unknown => Self::Failure,
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<TsysSierraAuthorizeResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<TsysSierraAuthorizeResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        let router_data = &item.router_data;

        let code = TsysSierraResponseCode::from(response.response_code.as_str());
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
            // Everything a reversal will need is already inside the composite
            // transaction id, so there is nothing extra to carry here.
            connector_metadata: None,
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

/// Sierra never returns a non-2xx status, so this only covers transport-level
/// failures in front of the gateway.
#[derive(Debug, Default, Deserialize, Serialize)]
pub struct TsysSierraErrorResponse {
    pub response_code: Option<String>,
    pub gateway_error: Option<String>,
}
