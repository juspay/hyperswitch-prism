use common_enums::{AttemptStatus, Currency};
use common_utils::{
    consts::NO_ERROR_CODE,
    crypto::{self, GenerateDigest},
    pii::Email,
    types::{MinorUnit, StringMajorUnit, StringMajorUnitForConnector},
};
use domain_types::{
    connector_flow::{Authorize, Capture, PSync, RSync, Refund, Void},
    connector_types::{
        ConnectorEnum, PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData,
        PaymentsCaptureData, PaymentsResponseData, PaymentsSyncData, RawConnectorStatus,
        RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData, ResponseId,
    },
    errors::{self, ConnectorError, IntegrationError},
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes, RawCardNumber},
    router_data::{ConnectorSpecificConfig, ErrorResponse},
    router_data_v2::RouterDataV2,
    router_request_types::{PaymentSynIntegrityObject, RefundIntegrityObject},
    router_response_types::RedirectForm,
};
use error_stack::ResultExt;
use hyperswitch_masking::{PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use crate::{
    connectors::reddot::{Reddot, ReddotAmountConvertor, ReddotRouterData},
    types::ResponseRouterData,
    utils::{get_unimplemented_payment_method_error_message, response_amount_to_money},
};

const RDP_API_MODE_DIRECT: &str = "direct_n3d";
const RDP_PAYMENT_TYPE_AUTH: &str = "A";
const RDP_API_MODE_SOP: &str = "redirection_sop";
const RDP_PAYMENT_TYPE_SALE: &str = "S";
const RDP_ORDER_ID_GENERATED_LEN: usize = 20;

/// RedDot state returned as connector metadata and passed back as feature data.
#[derive(Default, Serialize, Deserialize)]
struct ReddotConnectorMetadata {
    #[serde(rename = "reddot_order_id", skip_serializing_if = "Option::is_none")]
    order_id: Option<String>,
    #[serde(rename = "reddot_direct", skip_serializing_if = "Option::is_none")]
    direct: Option<bool>,
    #[serde(
        rename = "reddot_payment_type",
        skip_serializing_if = "Option::is_none"
    )]
    payment_type: Option<String>,
    #[serde(
        rename = "reddot_authorization_money",
        skip_serializing_if = "Option::is_none"
    )]
    authorization_money: Option<common_utils::types::Money>,
    #[serde(
        rename = "reddot_capture_transaction_id",
        skip_serializing_if = "Option::is_none"
    )]
    capture_transaction_id: Option<String>,
    #[serde(flatten)]
    extra: serde_json::Map<String, serde_json::Value>,
}

impl ReddotConnectorMetadata {
    fn decode(value: &common_utils::pii::SecretSerdeValue) -> Result<Self, serde_json::Error> {
        serde_json::from_value(value.peek().clone())
    }
}

/// Derive a stable 80-bit hexadecimal order ID within RDP's 20-character limit.
///
/// Authorize-only: the ID is deterministic over `(mid, reference)`, so retries
/// of one payment attempt reuse the same order ID without consulting
/// `connector_feature_data`.
fn generate_reddot_order_id(
    mid: &str,
    reference: &str,
) -> Result<String, error_stack::Report<IntegrationError>> {
    use sha2::{Digest, Sha256};

    if reference.is_empty() {
        return Err(IntegrationError::MissingRequiredField {
            field_name: "connector_request_reference_id",
            context: errors::IntegrationErrorContext {
                additional_context: Some(
                    "A payment reference is required to derive a stable RedDot order ID"
                        .to_string(),
                ),
                suggested_action: Some(
                    "Provide a non-empty connector_request_reference_id for this payment attempt"
                        .to_string(),
                ),
                ..Default::default()
            },
        }
        .into());
    }

    // Domain separation and a length-prefixed MID avoid ambiguous inputs.
    let mut hasher = Sha256::new();
    hasher.update(b"reddot-order-v1\0");
    // Supported targets have at most 64-bit usize; this preserves the hash format.
    #[allow(clippy::as_conversions)]
    let mid_len = mid.len() as u64;
    hasher.update(mid_len.to_be_bytes());
    hasher.update(mid.as_bytes());
    hasher.update(reference.as_bytes());
    let mut order_id = hex::encode(hasher.finalize());
    // Hex output is ASCII, so truncating to the gateway limit is always safe.
    order_id.truncate(RDP_ORDER_ID_GENERATED_LEN);
    Ok(order_id)
}

/// Read the order ID sent at authorize from `connector_feature_data` for
/// subsequent flows (e.g. refund).
///
/// Subsequent flows must reuse the exact ID RDP recorded at authorize — a
/// missing or malformed entry is an error, never a freshly generated ID.
fn resolve_reddot_order_id(
    connector_feature_data: &Option<common_utils::pii::SecretSerdeValue>,
) -> Result<String, error_stack::Report<IntegrationError>> {
    let Some(stored) = connector_feature_data
        .as_ref()
        .map(ReddotConnectorMetadata::decode)
        .transpose()
        .map_err(|_| action_validation_error("Invalid RedDot connector metadata"))?
        .and_then(|metadata| metadata.order_id)
    else {
        return Err(IntegrationError::MissingRequiredField {
            field_name: "connector_feature_data.reddot_order_id",
            context: errors::IntegrationErrorContext {
                additional_context: Some(
                    "Original payment order ID missing from connector_feature_data.".to_string(),
                ),
                suggested_action: Some(
                    "Pass the original connector_metadata as connector_feature_data, or use the RDP console"
                        .to_string(),
                ),
                doc_url: Some(
                    "https://developers.reddotpayment.com/merchant/#capture-refund-void"
                        .to_string(),
                ),
            },
        }
        .into());
    };

    Some(stored)
        .filter(|id| !id.is_empty() && id.len() <= RDP_ORDER_ID_GENERATED_LEN)
        .ok_or_else(|| {
            IntegrationError::InvalidDataFormat {
                field_name: "connector_feature_data.reddot_order_id",
                context: errors::IntegrationErrorContext {
                    additional_context: Some("The stored RedDot order ID must be a non-empty string of at most 20 characters".to_string()),
                    suggested_action: Some("Pass the original authorization connector_metadata as connector_feature_data".to_string()),
                    ..Default::default()
                },
            }
            .into()
        })
}

/// Acquiring bank behind a RedDot MID, mirrored from the MGA `acquirer`
/// account detail (same shape as MPGS's acquirer enum).
#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::EnumString)]
#[strum(serialize_all = "UPPERCASE", ascii_case_insensitive)]
pub enum ReddotAcquirer {
    Cybersource,
    Others,
}

/// Red Dot Payment (RDP) credentials.
///
/// Typed RedDot config: `mid` is the RDP merchant id, `secret` is the
/// RDP secret key used to build request signatures. RDP sends no auth headers;
/// credentials travel inside the JSON request body only.
#[derive(Debug, Clone)]
pub struct ReddotAuthType {
    pub mid: Secret<String>,
    pub secret: Secret<String>,
    /// Optional validated acquirer; absent/empty config value maps to `None`,
    /// which behaves like `Others` (no bill_to_* fields sent).
    pub acquirer: Option<ReddotAcquirer>,
}

impl ReddotAuthType {
    fn is_cybersource_acquired(&self) -> bool {
        self.acquirer == Some(ReddotAcquirer::Cybersource)
    }
}

impl TryFrom<&ConnectorSpecificConfig> for ReddotAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Reddot {
                mid,
                secret,
                acquirer,
                ..
            } => Ok(Self {
                mid: mid.to_owned(),
                secret: secret.to_owned(),
                acquirer: match acquirer.as_deref() {
                    None | Some("") => None,
                    Some(value) => Some(value.parse::<ReddotAcquirer>().ok().ok_or_else(|| {
                        error_stack::report!(IntegrationError::InvalidDataFormat {
                            field_name: "acquirer",
                            context: errors::IntegrationErrorContext {
                                additional_context: Some(
                                    "Expected a CYBERSOURCE or OTHERS string".to_string(),
                                ),
                                ..Default::default()
                            },
                        })
                    })?),
                },
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(
                            "reddot connector config must contain `mid` and `secret` under `Reddot` in x-connector-config"
                                .to_string(),
                        ),
                        suggested_action: Some(
                            "Fix the merchant gateway account credentials JSON."
                                .to_string(),
                        ),
                        doc_url: Some(
                            "https://developers.reddotpayment.com/merchant/#capture-refund-void"
                                .to_string(),
                        ),
                    },
                }
            )),
        }
    }
}

/// RDP error responses are unsigned JSON bodies:
/// `{"response_status": "error", "response_code": "<string>", "response_msg": "<string>"}`
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReddotErrorResponse {
    pub response_status: String,
    pub response_code: String,
    pub response_msg: String,
}

impl ReddotErrorResponse {
    /// Synthesize an error from a non-JSON body — RDP's edge WAF (Imperva
    /// / Incapsula) answers IP-blocked traffic with `403 + full HTML page`,
    /// so a strict JSON parse must not blow up. Mirrors the datatrans
    /// fallback: no gateway error code is available; body text (truncated,
    /// decoded lossily) becomes the `message`.
    pub fn from_non_json_body(_status_code: u16, body: &[u8]) -> Self {
        let text = String::from_utf8_lossy(body);
        Self {
            response_status: "ERROR".to_string(),
            response_code: NO_ERROR_CODE.to_string(),
            response_msg: text.chars().take(200).collect(),
        }
    }
}

pub(super) fn is_direct(data: &PaymentFlowData) -> bool {
    data.auth_type == common_enums::AuthenticationType::NoThreeDs
}

fn reddot_payment_type<T: PaymentMethodDataTypes>(
    request: &PaymentsAuthorizeData<T>,
) -> &'static str {
    if request.money.amount() == MinorUnit::zero()
        || request.capture_method == Some(common_enums::CaptureMethod::Manual)
    {
        RDP_PAYMENT_TYPE_AUTH
    } else {
        RDP_PAYMENT_TYPE_SALE
    }
}

#[derive(Debug, Serialize)]
pub struct ReddotAuthorizeRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    pub mid: Secret<String>,
    pub api_mode: String,
    pub payment_type: String,
    pub order_id: String,
    pub amount: StringMajorUnit,
    pub ccy: Currency,
    pub card_no: RawCardNumber<T>,
    /// Card expiry as `MMYYYY` — zero-padded month followed by 4-digit year
    /// (RDP rejects any other format with `-1906`).
    pub exp_date: Secret<String>,
    pub cvv2: Secret<String>,
    pub payer_name: Secret<String>,
    pub payer_email: Email,
    pub redirect_url: String,
    pub notify_url: String,
    /// Free-text reference RDP echoes verbatim in query_redirection and the
    /// notification webhook for caller-side reconciliation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merchant_reference: Option<String>,
    pub signature: Secret<String>,
    // bill_to_* — sent only when the MGA account detail `acquirer`
    // is CYBERSOURCE (mandatory for CyberSource-acquired MIDs, harmless otherwise).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bill_to_forename: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bill_to_surname: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bill_to_address_line1: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bill_to_address_city: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bill_to_address_country: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bill_to_address_postal_code: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bill_to_phone: Option<Secret<String>>,
}

/// Payment signature input, in the exact concatenation order mandated by RDP.
pub(super) struct PaymentSignatureInput<'a> {
    pub(super) mid: &'a str,
    pub(super) order_id: &'a str,
    pub(super) payment_type: &'a str,
    pub(super) amount: &'a str,
    pub(super) ccy: &'a str,
    pub(super) card_no: &'a str,
    pub(super) exp_date: &'a str,
    pub(super) cvv2: &'a str,
    pub(super) secret_key: &'a str,
}

/// RDP payment signature for `/service/payment-api`: SHA-512 hex over
/// `mid + order_id + payment_type + amount + ccy + (card_no first6+last4)
/// + exp_date (MMYYYY) + (cvv2 last digit) + secret_key`.
///
/// `amount`, `exp_date` and `card_no`/`cvv2` contributions MUST use the exact
/// values sent in the outgoing JSON body.
pub(super) fn compute_payment_signature(
    input: PaymentSignatureInput<'_>,
) -> Result<String, IntegrationError> {
    use sha2::{Digest, Sha512};

    let card_details_ctx = |field: &str| errors::IntegrationErrorContext {
        additional_context: Some(format!("RDP payment signature needs slices of {field}")),
        suggested_action: Some(format!(
            "Ensure {field} is a valid value ({})",
            if field.contains("card_number") {
                "card number with at least 10 digits"
            } else {
                "non-empty CVC"
            }
        )),
        doc_url: Some("https://developers.reddotpayment.com/redirect/#payment-api".to_string()),
    };

    let card_first6 = input
        .card_no
        .get(..6)
        .ok_or(IntegrationError::InvalidDataFormat {
            field_name: "payment_method_data.card.card_number",
            context: card_details_ctx("payment_method_data.card.card_number"),
        })?;
    let card_last4 = input
        .card_no
        .get(input.card_no.len().saturating_sub(4)..)
        .ok_or(IntegrationError::InvalidDataFormat {
            field_name: "payment_method_data.card.card_number",
            context: card_details_ctx("payment_method_data.card.card_number"),
        })?;
    let cvv_last_digit = input.cvv2.get(input.cvv2.len().saturating_sub(1)..).ok_or(
        IntegrationError::InvalidDataFormat {
            field_name: "payment_method_data.card.card_cvc",
            context: card_details_ctx("payment_method_data.card.card_cvc"),
        },
    )?;

    let concatenated = [
        input.mid,
        input.order_id,
        input.payment_type,
        input.amount,
        input.ccy,
        card_first6,
        card_last4,
        input.exp_date,
        cvv_last_digit,
        input.secret_key,
    ]
    .concat();

    let mut hasher = Sha512::new();
    hasher.update(concatenated.as_bytes());
    Ok(hex::encode(hasher.finalize()))
}

/// RDP generic signature (used by `query_redirection`/PSync requests and to
/// sign/verify responses and notifications): drop `signature`, ASCII-sort the
/// remaining keys alphabetically, concatenate their values in that order,
/// append `secret_key`, SHA-512 hex.
///
/// This is a DIFFERENT algorithm from [`compute_payment_signature`] — do not
/// conflate them. The input must NOT contain a `signature` entry.
///
/// Crate visibility allows reuse by connector response verification.
pub(crate) fn compute_generic_signature(mut params: Vec<(&str, &str)>, secret_key: &str) -> String {
    use sha2::{Digest, Sha512};

    params.sort_by_key(|(key_a, _)| *key_a);
    let mut concatenated: String = params.into_iter().map(|(_, value)| value).collect();
    concatenated.push_str(secret_key);

    let mut hasher = Sha512::new();
    hasher.update(concatenated.as_bytes());
    hex::encode(hasher.finalize())
}

/// bill_to_* block of [`ReddotAuthorizeRequest`], sourced from the shared
/// billing getters (unified `payment.billing` + `payment_method_data.billing`).
#[derive(Default)]
struct ReddotBillTo {
    forename: Option<Secret<String>>,
    surname: Option<Secret<String>>,
    address_line1: Option<Secret<String>>,
    address_city: Option<Secret<String>>,
    address_country: Option<String>,
    address_postal_code: Option<Secret<String>>,
    phone: Option<Secret<String>>,
}

/// CyberSource-acquired MIDs are billed by RDP with a mandatory billing
/// block, so a missing billing address is a hard error; individual
/// subfields stay optional and are simply omitted when absent.
fn get_bill_to(
    resource_data: &PaymentFlowData,
) -> Result<ReddotBillTo, error_stack::Report<IntegrationError>> {
    resource_data.get_billing_address()?;
    Ok(ReddotBillTo {
        forename: resource_data.get_optional_billing_first_name(),
        surname: resource_data.get_optional_billing_last_name(),
        address_line1: resource_data.get_optional_billing_line1(),
        address_city: resource_data.get_optional_billing_city(),
        address_country: resource_data
            .get_optional_billing_country()
            .map(|country| country.to_string()),
        address_postal_code: resource_data.get_optional_billing_zip(),
        phone: resource_data.get_optional_billing_phone_number(),
    })
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ReddotRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for ReddotAuthorizeRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: ReddotRouterData<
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
        let payment_type = reddot_payment_type(request);
        if request.money.amount() != MinorUnit::zero()
            && !request.is_auto_capture()
            && request.capture_method != Some(common_enums::CaptureMethod::Manual)
        {
            return Err(IntegrationError::CaptureMethodNotSupported {
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "RedDot supports automatic capture or a single manual capture for non-zero payments"
                            .to_string(),
                    ),
                    suggested_action: Some(
                        "Use automatic capture for a sale or manual capture for a preauthorization"
                            .to_string(),
                    ),
                    doc_url: Some(
                        "https://developers.reddotpayment.com/redirect/#payment-api".to_string(),
                    ),
                },
            }
            .into());
        }

        let auth = ReddotAuthType::try_from(&router_data.connector_config)?;
        let amount = if request.money.amount() == MinorUnit::zero() {
            StringMajorUnit::zero()
        } else {
            ReddotAmountConvertor::convert(&request.money)?
        };
        let redirect_url = router_data.request.get_router_return_url()?;
        let notify_url = router_data.request.get_webhook_url()?;
        let payer_email = router_data.request.get_email()?;
        let ccy = router_data.request.money.currency().to_string();
        // Retries of one payment attempt reuse the same order ID. Keep the
        // full caller reference separately in merchant_reference.
        let order_id = generate_reddot_order_id(
            auth.mid.peek(),
            &router_data
                .resource_common_data
                .connector_request_reference_id,
        )?;
        let merchant_reference = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        match &router_data.request.payment_method_data {
            PaymentMethodData::Card(card_data) => {
                // Prefer the cardholder name, then the supplied customer name.
                let payer_name = card_data
                    .card_holder_name
                    .clone()
                    .map(|name| name.peek().clone())
                    .filter(|name| !name.trim().is_empty())
                    .or_else(|| {
                        router_data
                            .request
                            .customer_name
                            .clone()
                            .map(|customer_name| customer_name.trim().to_string())
                            .filter(|customer_name| !customer_name.is_empty())
                    })
                    .map(Secret::new)
                    .ok_or_else(|| IntegrationError::MissingRequiredField {
                        field_name: "card_holder_name or customer_name",
                        context: errors::IntegrationErrorContext {
                            additional_context: Some(
                                "RedDot requires a payer name for card authorization".to_string(),
                            ),
                            suggested_action: Some(
                                "Provide the cardholder name or customer name".to_string(),
                            ),
                            ..Default::default()
                        },
                    })?;
                let exp_month = card_data.get_card_expiry_month_2_digit()?;
                let exp_year = card_data.get_expiry_year_4_digit();
                let exp_date = Secret::new(format!("{}{}", exp_month.peek(), exp_year.peek()));
                let amount_str = amount.get_amount_as_string();

                let signature = compute_payment_signature(PaymentSignatureInput {
                    mid: auth.mid.peek(),
                    order_id: &order_id,
                    payment_type,
                    amount: &amount_str,
                    ccy: &ccy,
                    card_no: card_data.card_number.peek(),
                    exp_date: exp_date.peek(),
                    cvv2: card_data.card_cvc.peek(),
                    secret_key: auth.secret.peek(),
                })?;

                // bill_to_* only for CyberSource-acquired MIDs (MGA account
                // detail acquirer = CYBERSOURCE); for those accounts billing is mandatory, so a
                // missing billing block is a hard error with a clear message.
                let bill_to = if auth.is_cybersource_acquired() {
                    Some(get_bill_to(&router_data.resource_common_data)?)
                } else {
                    None
                };
                let ReddotBillTo {
                    forename: bill_to_forename,
                    surname: bill_to_surname,
                    address_line1: bill_to_address_line1,
                    address_city: bill_to_address_city,
                    address_country: bill_to_address_country,
                    address_postal_code: bill_to_address_postal_code,
                    phone: bill_to_phone,
                } = bill_to.unwrap_or_default();

                Ok(Self {
                    mid: auth.mid,
                    api_mode: if is_direct(&router_data.resource_common_data) {
                        RDP_API_MODE_DIRECT
                    } else {
                        RDP_API_MODE_SOP
                    }
                    .to_string(),
                    payment_type: payment_type.to_string(),
                    order_id,
                    amount,
                    ccy: router_data.request.money.currency(),
                    card_no: card_data.card_number.clone(),
                    exp_date,
                    cvv2: card_data.card_cvc.clone(),
                    payer_name,
                    payer_email,
                    redirect_url,
                    notify_url,
                    merchant_reference: Some(merchant_reference),
                    signature: Secret::new(signature),
                    bill_to_forename,
                    bill_to_surname,
                    bill_to_address_line1,
                    bill_to_address_city,
                    bill_to_address_country,
                    bill_to_address_postal_code,
                    bill_to_phone,
                })
            }
            _ => Err(IntegrationError::NotImplemented(
                get_unimplemented_payment_method_error_message("reddot"),
                errors::IntegrationErrorContext {
                    additional_context: Some("Only card payments are wired for reddot".to_string()),
                    suggested_action: Some(
                        "Retry with payment_method = card (SOP redirect)".to_string(),
                    ),
                    doc_url: Some(
                        "https://developers.reddotpayment.com/redirect/#payment-api".to_string(),
                    ),
                },
            )
            .into()),
        }
    }
}

/// RDP serializes `response_code` as a JSON number in the success body (`0`)
/// and as a JSON string in error bodies (`"-1003"`).
fn deserialize_response_code<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::Error as _;

    match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::String(code) => Ok(code),
        serde_json::Value::Number(code) => Ok(code.to_string()),
        other => Err(D::Error::custom(format!(
            "unexpected type for response_code: {other}"
        ))),
    }
}

/// RDP serializes timestamps on the payment-api response as an epoch integer in
/// the SOP redirect body and as a `"YYYY-MM-DD HH:MM:SS"` string in the
/// direct-mode body. The untagged enum keeps both shapes typed and round-trips
/// each one verbatim into `raw_connector_response`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ReddotTimestamp {
    Str(String),
    Epoch(i64),
}

/// `POST /service/payment-api` response. Success bodies carry
/// `transaction_id` + `payment_url`; error bodies carry only
/// `response_status`/`response_code`/`response_msg`, so every other field is
/// optional. The synchronous response never reports the final payment outcome
/// (that arrives asynchronously via `notify_url`).
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ReddotAuthorizeResponse {
    pub mid: Option<String>,
    pub order_id: Option<String>,
    pub transaction_id: Option<String>,
    pub payment_url: Option<String>,
    pub created_timestamp: Option<ReddotTimestamp>,
    pub transaction_type: Option<String>,
    pub authorized_amount: Option<StringMajorUnit>,
    pub authorized_ccy: Option<Currency>,
    pub expired_timestamp: Option<ReddotTimestamp>,
    #[serde(deserialize_with = "deserialize_response_code")]
    pub response_code: String,
    pub response_msg: Option<String>,
    pub response_status: Option<String>,
    pub signature: Option<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<ReddotAuthorizeResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<ReddotAuthorizeResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;

        let direct = is_direct(&router_data.resource_common_data);
        let payment_type = reddot_payment_type(&router_data.request);
        let mut captured_money = None;
        let mut authorized_money = None;
        let mut approval_needs_sync = false;
        if direct && response.response_code == "0" {
            let money = response
                .authorized_amount
                .clone()
                .zip(response.authorized_ccy)
                .and_then(|(amount, currency)| {
                    response_amount_to_money(
                        &StringMajorUnitForConnector,
                        amount,
                        currency,
                        http_code,
                        ConnectorEnum::Reddot,
                    )
                    .ok()
                });
            approval_needs_sync = response.transaction_type.as_deref() != Some(payment_type)
                || money.as_ref() != Some(&router_data.request.money);
            if !approval_needs_sync {
                if payment_type == RDP_PAYMENT_TYPE_SALE {
                    captured_money = money;
                } else if router_data.request.money.amount() != MinorUnit::zero() {
                    authorized_money = money;
                }
            }
        }

        let raw_connector_response = serde_json::to_string(&response).ok().map(Secret::new);
        // Surface RDP's response_code/response_msg as rawConnectorStatus so the
        // caller can persist the PG resp_code/resp_message from the data body.
        let raw_connector_status = Some(RawConnectorStatus {
            code: Some(response.response_code.clone()),
            message: response.response_msg.clone(),
            reason: approval_needs_sync.then(|| {
                "Reddot direct approval requires sync to confirm type, amount and currency"
                    .to_string()
            }),
        });

        let (status, payment_response) = match response.response_code.as_str() {
            // A redirect requires customer authentication before the payment
            // is final. An explicit -01 remains pending even with a redirect.
            "0" | "-01" => {
                let auth = ReddotAuthType::try_from(&router_data.connector_config).change_context(
                    ConnectorError::response_handling_failed_with_context(
                        http_code,
                        Some("reddot: could not resolve request order_id".to_string()),
                    ),
                )?;
                let order_id = generate_reddot_order_id(
                    auth.mid.peek(),
                    &router_data
                        .resource_common_data
                        .connector_request_reference_id,
                )
                .change_context(
                    ConnectorError::response_handling_failed_with_context(
                        http_code,
                        Some("reddot: could not resolve request order_id".to_string()),
                    ),
                )?;

                let transaction_id = response.transaction_id.ok_or_else(|| {
                    ConnectorError::response_handling_failed_with_context(
                        http_code,
                        Some("reddot: success response missing transaction_id".to_string()),
                    )
                })?;
                let payment_url = if response.response_code == "0" && !direct {
                    Some(response.payment_url.ok_or_else(|| {
                        ConnectorError::response_handling_failed_with_context(
                            http_code,
                            Some("reddot: success response missing payment_url".to_string()),
                        )
                    })?)
                } else {
                    response.payment_url
                };
                let redirection_data = payment_url
                    .filter(|_| !direct)
                    .map(|uri| Box::new(RedirectForm::Uri { uri }));
                let status = if response.response_code == "-01" || approval_needs_sync {
                    AttemptStatus::Pending
                } else if !direct {
                    AttemptStatus::AuthenticationPending
                } else if payment_type == RDP_PAYMENT_TYPE_AUTH
                    && router_data.request.money.amount() != MinorUnit::zero()
                {
                    AttemptStatus::Authorized
                } else {
                    AttemptStatus::Charged
                };
                (
                    status,
                    Ok(PaymentsResponseData::TransactionResponse {
                        resource_id: ResponseId::ConnectorTransactionId(transaction_id),
                        redirection_data,
                        mandate_reference: None,
                        // Persist the ID sent on the request even when the
                        // gateway omits order_id. Refund needs this exact value.
                        connector_metadata: Some(
                            serde_json::to_value(ReddotConnectorMetadata {
                                order_id: Some(order_id),
                                direct: Some(direct),
                                payment_type: Some(payment_type.to_string()),
                                authorization_money: Some(router_data.request.money.clone()),
                                ..Default::default()
                            })
                            .change_context(
                                ConnectorError::response_handling_failed_with_context(
                                    http_code,
                                    Some(
                                        "Could not encode RedDot authorization metadata"
                                            .to_string(),
                                    ),
                                ),
                            )?,
                        ),
                        network_txn_id: None,
                        network_txn_link_id: None,
                        connector_response_reference_id: Some(
                            router_data
                                .resource_common_data
                                .connector_request_reference_id
                                .clone(),
                        ),
                        incremental_authorization_allowed: None,
                        splits: None,
                        payment_account_reference: None,
                        status_code: http_code,
                    }),
                )
            }
            // Initiation rejections occur before customer authentication.
            error_code => {
                let attempt_status = AttemptStatus::Failure;
                let response_msg = response.response_msg;
                (
                    attempt_status,
                    Err(ErrorResponse {
                        code: error_code.to_string(),
                        status_code: http_code,
                        message: response_msg.clone().unwrap_or_default(),
                        reason: response_msg,
                        attempt_status: Some(domain_types::router_data::FlowStatus::Payment(
                            attempt_status,
                        )),
                        connector_transaction_id: response.transaction_id,
                        network_advice_code: None,
                        network_decline_code: None,
                        network_error_message: None,
                        typed_connector_response: None,
                        // Same body as the success arm — keep raw on the
                        // failure path too (flywire/kount convention).
                        raw_connector_response: raw_connector_response.clone(),
                        raw_connector_request: None,
                        typed_connector_request: None,
                    }),
                )
            }
        };

        Ok(Self {
            response: payment_response,
            resource_common_data: PaymentFlowData {
                captured_money,
                authorized_money,
                status,
                raw_connector_status,
                raw_connector_response,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}

// =============================================================================
// PSYNC FLOW (POST /service/Merchant_processor/query_redirection)
// =============================================================================

/// RDP redirection-enquiry (PSync) request body — exactly these 3 fields, no
/// others. `signature` is the GENERIC signature over the two data keys
/// (ASCII-sorted: `request_mid`, `transaction_id`), NOT the payment signature
/// used by `/service/payment-api`.
#[derive(Debug, Serialize)]
pub struct ReddotPSyncRequest {
    /// Merchant ID — the same credential value as `mid` (this API names the
    /// field `request_mid`).
    pub request_mid: Secret<String>,
    /// RDP transaction id returned by the Authorize response
    /// (`connector_transaction_id`).
    pub transaction_id: String,
    pub signature: Secret<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ReddotRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for ReddotPSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: ReddotRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        Self::new(
            &router_data.connector_config,
            router_data.request.get_connector_transaction_id()?,
        )
    }
}

impl ReddotPSyncRequest {
    fn new(
        config: &ConnectorSpecificConfig,
        transaction_id: String,
    ) -> Result<Self, error_stack::Report<IntegrationError>> {
        let auth = ReddotAuthType::try_from(config)?;
        let signature = compute_generic_signature(
            vec![
                ("request_mid", auth.mid.peek().as_str()),
                ("transaction_id", transaction_id.as_str()),
            ],
            auth.secret.peek(),
        );

        Ok(Self {
            request_mid: auth.mid,
            transaction_id,
            signature: Secret::new(signature),
        })
    }
}

/// RDP confirmed that only -01 is pending; all other nonzero payment codes
/// indicate an unsuccessful payment.
pub(crate) fn reddot_payment_status(code: &str) -> AttemptStatus {
    match code {
        "0" => AttemptStatus::Charged,
        "-01" => AttemptStatus::Pending,
        _ => AttemptStatus::AuthenticationFailed,
    }
}

/// `POST /service/Merchant_processor/query_redirection` response. BOTH the
/// success body (`response_code == "0"`) and final-failure bodies (e.g.
/// `-1`, `-7997`) are signed data responses carrying the full transaction
/// record, while processing errors (e.g. `-1003` invalid signature) are the
/// unsigned 3-field bodies `{response_status, response_code, response_msg}` —
/// so every field except `response_code` is optional.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ReddotPSyncResponse {
    pub transaction_id: Option<String>,
    pub order_id: Option<String>,
    /// Echo of the caller's transaction reference sent at authorization.
    pub merchant_reference: Option<String>,
    pub authorized_amount: Option<StringMajorUnit>,
    pub authorized_ccy: Option<Currency>,
    #[serde(default, deserialize_with = "deserialize_response_code")]
    pub response_code: String,
    #[serde(default)]
    pub transaction_status: Option<String>,
    pub authorized_currency: Option<Currency>,
    pub capture: Option<Vec<ReddotCaptureRecord>>,
    pub response_msg: Option<String>,
    pub response_status: Option<String>,
    // ---- remaining fields of RDP's signed transaction record ----
    // Modeled (all optional) so the typed round-trip in
    // `raw_connector_response` recreates the full body — orderstatus's
    // `gateway_response` and any strmap-key lookups (e.g. `mid`) depend
    // on these keys surviving. Mirrors how maya's webhook-body struct
    // models the entire Maya response.
    pub mid: Option<String>,
    pub request_mid: Option<String>,
    pub request_amount: Option<String>,
    pub request_ccy: Option<String>,
    pub acquirer_transaction_id: Option<String>,
    pub acquirer_authorized_amount: Option<String>,
    pub acquirer_authorized_ccy: Option<String>,
    pub acquirer_response_code: Option<String>,
    pub acquirer_response_msg: Option<String>,
    pub acquirer_authorization_code: Option<String>,
    pub acquirer_mpi_eci: Option<String>,
    pub created_timestamp: Option<String>,
    pub acquirer_created_timestamp: Option<String>,
    pub request_timestamp: Option<String>,
    pub first_6: Option<Secret<String>>,
    pub last_4: Option<Secret<String>>,
    pub payer_name: Option<Secret<String>>,
    pub payer_id: Option<String>,
    pub transaction_type: Option<String>,
    pub payment_mode: Option<String>,
    pub signature: Option<String>,
}

pub(super) fn use_merchant_enquiry(
    data: &RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
) -> bool {
    let metadata = data
        .request
        .connector_feature_data
        .as_ref()
        .or(data.resource_common_data.connector_feature_data.as_ref())
        .and_then(|value| ReddotConnectorMetadata::decode(value).ok())
        .unwrap_or_default();
    let direct = metadata.direct == Some(true);
    let authorization = metadata.payment_type.as_deref() == Some(RDP_PAYMENT_TYPE_AUTH)
        || data.request.capture_method == Some(common_enums::CaptureMethod::Manual)
        || data.request.money.amount() == MinorUnit::zero();
    // Get requests do not carry auth type or the prior attempt status. For
    // preauth, Merchant Enquiry reports pending during authentication as well
    // as the later authorization, capture and void states.
    direct || authorization
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReddotCaptureRecord {
    capture_amount: Option<StringMajorUnit>,
    capture_currency: Option<Currency>,
    capture_transaction_id: Option<String>,
    capture_status: Option<String>,
}

impl TryFrom<ResponseRouterData<ReddotPSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<ReddotPSyncResponse, Self>) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;

        if response.transaction_status.is_some() {
            return reconcile_merchant_payment(router_data, response, http_code);
        }

        let raw_connector_response = serde_json::to_string(&response).ok().map(Secret::new);
        // Surface RDP's response_code/response_msg as rawConnectorStatus so the
        // caller can persist the PG resp_code/resp_message from the data body.
        let raw_connector_status = Some(RawConnectorStatus {
            code: Some(response.response_code.clone()),
            message: response.response_msg.clone(),
            reason: None,
        });

        // Echo RDP's authorized amount/currency through the money framework into
        // the PSync integrity object, but only when both are present (RDP omits
        // them on non-final states). Same shape as maya's PSync transform.
        let response_money = response
            .authorized_amount
            .clone()
            .zip(response.authorized_ccy)
            .map(|(amount, currency)| {
                response_amount_to_money(
                    &StringMajorUnitForConnector,
                    amount,
                    currency,
                    http_code,
                    ConnectorEnum::Reddot,
                )
            })
            .transpose()?;
        let integrity_object = response_money
            .as_ref()
            .map(|money| PaymentSynIntegrityObject {
                amount: money.amount(),
                currency: money.currency(),
            });

        // An enquiry-level error without a transaction record cannot establish
        // a new payment state. Preserve the current status and surface the error.
        if !matches!(response.response_code.as_str(), "0" | "-01")
            && response.transaction_id.as_deref().is_none_or(str::is_empty)
        {
            return Ok(Self {
                response: Err(ErrorResponse {
                    code: response.response_code,
                    status_code: http_code,
                    message: response.response_msg.clone().unwrap_or_default(),
                    reason: response.response_msg,
                    attempt_status: None,
                    raw_connector_response: raw_connector_response.clone(),
                    ..ErrorResponse::default()
                }),
                resource_common_data: PaymentFlowData {
                    raw_connector_status,
                    raw_connector_response,
                    ..router_data.resource_common_data
                },
                ..router_data
            });
        }

        let (status, amount_captured, payment_response) = match response.response_code.as_str() {
            // The redirect enquiry reports success for both sales and authorizations.
            "0" => {
                let transaction_id = response.transaction_id.ok_or_else(|| {
                    ConnectorError::response_handling_failed_with_context(
                        http_code,
                        Some("reddot: PSync success response missing transaction_id".to_string()),
                    )
                })?;
                let zero_auth = router_data.request.money.amount() == MinorUnit::zero()
                    && response_money.as_ref() == Some(&router_data.request.money);
                let authorization = response.transaction_type.as_deref()
                    == Some(RDP_PAYMENT_TYPE_AUTH)
                    || router_data.request.capture_method
                        == Some(common_enums::CaptureMethod::Manual);
                let (status, captured_amount) = if zero_auth {
                    (AttemptStatus::Charged, None)
                } else if authorization {
                    (AttemptStatus::Authorized, None)
                } else {
                    (AttemptStatus::Charged, response_money)
                };
                (
                    status,
                    captured_amount,
                    Ok(PaymentsResponseData::TransactionResponse {
                        resource_id: ResponseId::ConnectorTransactionId(transaction_id),
                        redirection_data: None,
                        mandate_reference: None,
                        connector_metadata: None,
                        network_txn_id: None,
                        network_txn_link_id: None,
                        // Keep the caller reference consistent across payment flows.
                        connector_response_reference_id: response.merchant_reference.clone(),
                        incremental_authorization_allowed: None,
                        splits: None,
                        payment_account_reference: None,
                        status_code: http_code,
                    }),
                )
            }
            // Pending — the final state has not been reached yet.
            "-01" => {
                let transaction_id = response.transaction_id.ok_or_else(|| {
                    ConnectorError::response_handling_failed_with_context(
                        http_code,
                        Some("reddot: PSync pending response missing transaction_id".to_string()),
                    )
                })?;
                (
                    AttemptStatus::Pending,
                    None,
                    Ok(PaymentsResponseData::TransactionResponse {
                        resource_id: ResponseId::ConnectorTransactionId(transaction_id),
                        redirection_data: None,
                        mandate_reference: None,
                        connector_metadata: None,
                        network_txn_id: None,
                        network_txn_link_id: None,
                        connector_response_reference_id: response.merchant_reference.clone(),
                        incremental_authorization_allowed: None,
                        splits: None,
                        payment_account_reference: None,
                        status_code: http_code,
                    }),
                )
            }
            // RDP confirms every nonzero code except -01 is an unsuccessful payment.
            error_code => {
                let attempt_status = reddot_payment_status(error_code);
                let response_msg = response.response_msg;
                (
                    attempt_status,
                    None,
                    Err(ErrorResponse {
                        code: error_code.to_string(),
                        status_code: http_code,
                        message: response_msg.clone().unwrap_or_default(),
                        reason: response_msg,
                        attempt_status: Some(domain_types::router_data::FlowStatus::Payment(
                            attempt_status,
                        )),
                        connector_transaction_id: response.transaction_id,
                        network_advice_code: None,
                        network_decline_code: None,
                        network_error_message: None,
                        typed_connector_response: None,
                        raw_connector_response: raw_connector_response.clone(),
                        raw_connector_request: None,
                        typed_connector_request: None,
                    }),
                )
            }
        };

        Ok(Self {
            response: payment_response,
            request: PaymentsSyncData {
                integrity_object,
                ..router_data.request
            },
            resource_common_data: PaymentFlowData {
                status,
                captured_money: amount_captured,
                raw_connector_status,
                raw_connector_response,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}

fn reconcile_merchant_payment(
    mut data: RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
    response: ReddotPSyncResponse,
    http_code: u16,
) -> Result<
    RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
    error_stack::Report<ConnectorError>,
> {
    let bad_response = |message: &str| {
        ConnectorError::response_handling_failed_with_context(http_code, Some(message.to_string()))
    };
    let expected_id = match &data.request.connector_transaction_id {
        ResponseId::ConnectorTransactionId(id) if response.transaction_id.as_ref() == Some(id) => {
            Ok(id)
        }
        ResponseId::ConnectorTransactionId(_) => Err(bad_response(
            "Reddot enquiry returned a different transaction ID",
        )),
        _ => Err(bad_response(
            "Reddot enquiry requires the original transaction ID",
        )),
    }?;

    let authorized = response
        .authorized_amount
        .clone()
        .zip(response.authorized_currency)
        .map(|(amount, currency)| {
            response_amount_to_money(
                &StringMajorUnitForConnector,
                amount,
                currency,
                http_code,
                ConnectorEnum::Reddot,
            )
        })
        .transpose()?;
    let capture = response
        .capture
        .as_deref()
        .unwrap_or_default()
        .iter()
        .find(|record| record.capture_status.as_deref() == Some("captured"));
    let transaction_status = response.transaction_status.as_deref();
    let (status, captured_money) =
        match transaction_status {
            Some("authorized")
                if authorized.as_ref().is_some_and(|money| {
                    money.amount() == MinorUnit::zero() && data.request.money == *money
                }) =>
            {
                (AttemptStatus::Charged, None)
            }
            Some("authorized") => (AttemptStatus::Authorized, None),
            Some("paid") => (AttemptStatus::Charged, authorized.clone()),
            Some("refunded" | "refund pending") if capture.is_none() => {
                (AttemptStatus::Charged, authorized.clone())
            }
            Some("captured" | "refunded" | "refund pending") => {
                let record = capture
                    .ok_or_else(|| bad_response("Reddot enquiry is missing capture history"))?;
                let captured = record
                    .capture_amount
                    .clone()
                    .zip(record.capture_currency)
                    .map(|(amount, currency)| {
                        response_amount_to_money(
                            &StringMajorUnitForConnector,
                            amount,
                            currency,
                            http_code,
                            ConnectorEnum::Reddot,
                        )
                    })
                    .transpose()?;
                if !captured.as_ref().zip(authorized.as_ref()).is_some_and(
                    |(captured, authorized)| valid_capture_amount(captured, authorized),
                ) {
                    return Err(bad_response(
                        "Reddot capture history contains an invalid amount or currency",
                    )
                    .into());
                }
                (AttemptStatus::Charged, captured)
            }
            Some("voided") => (AttemptStatus::Voided, None),
            Some("rejected") => (AttemptStatus::Failure, None),
            Some("capture pending") => (AttemptStatus::CaptureInitiated, None),
            Some("pending") => (AttemptStatus::Pending, None),
            _ => return Err(bad_response("Unrecognized Reddot enquiry status").into()),
        };

    // Validate authorization sync against the authorized amount and partial capture
    // sync against the amount in capture history.
    let integrity_money = if matches!(
        transaction_status,
        Some("captured" | "refunded" | "refund pending")
    ) && capture.is_some()
        && authorized.as_ref() != Some(&data.request.money)
    {
        captured_money.as_ref()
    } else {
        authorized.as_ref()
    };
    data.request.integrity_object = integrity_money.map(|money| PaymentSynIntegrityObject {
        amount: money.amount(),
        currency: money.currency(),
    });

    let mut metadata = data
        .request
        .connector_feature_data
        .as_ref()
        .or(data.resource_common_data.connector_feature_data.as_ref())
        .map(ReddotConnectorMetadata::decode)
        .transpose()
        .change_context(bad_response("Invalid RedDot connector metadata"))?
        .unwrap_or_default();
    if let Some(order_id) = response.order_id.as_ref() {
        if metadata
            .order_id
            .as_ref()
            .is_some_and(|expected| expected != order_id)
        {
            return Err(bad_response("Reddot enquiry returned a different order ID").into());
        }
        metadata.order_id = Some(order_id.clone());
    }
    if let Some(record) = capture {
        metadata.capture_transaction_id = record.capture_transaction_id.clone();
    }
    if status == AttemptStatus::Authorized
        && (metadata.payment_type.as_deref() == Some(RDP_PAYMENT_TYPE_AUTH)
            || data.request.capture_method == Some(common_enums::CaptureMethod::Manual))
    {
        metadata.payment_type = Some(RDP_PAYMENT_TYPE_AUTH.to_string());
        metadata.authorization_money = authorized;
    }
    let metadata = serde_json::to_value(metadata)
        .change_context(bad_response("Could not encode RedDot enquiry metadata"))?;
    data.resource_common_data.raw_connector_response =
        serde_json::to_string(&response).ok().map(Secret::new);
    data.resource_common_data.raw_connector_status = Some(RawConnectorStatus {
        code: if response.response_code.is_empty() {
            None
        } else {
            Some(response.response_code.clone())
        },
        message: response.response_msg.clone(),
        reason: response.transaction_status.clone(),
    });
    data.resource_common_data.status = status;
    data.resource_common_data.captured_money = captured_money;
    data.response = Ok(reddot_transaction_response(
        expected_id.clone(),
        Some(metadata),
        response.merchant_reference,
        http_code,
    ));
    Ok(data)
}

fn reddot_transaction_response(
    transaction_id: String,
    connector_metadata: Option<serde_json::Value>,
    connector_response_reference_id: Option<String>,
    status_code: u16,
) -> PaymentsResponseData {
    PaymentsResponseData::TransactionResponse {
        resource_id: ResponseId::ConnectorTransactionId(transaction_id),
        redirection_data: None,
        mandate_reference: None,
        connector_metadata,
        network_txn_id: None,
        network_txn_link_id: None,
        connector_response_reference_id,
        incremental_authorization_allowed: None,
        splits: None,
        payment_account_reference: None,
        status_code,
    }
}

// =============================================================================
// WEBHOOK TYPES (notify_url callback)
// =============================================================================

/// RDP notify_url callback body. Same field shapes as the query_redirection
/// data response (`response_code` serialized the same string-or-number way),
/// so the status mapping intentionally mirrors the PSync transform.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReddotWebhookBody {
    pub mid: Option<String>,
    /// Connector order ID sent at authorization and echoed by RDP.
    pub order_id: Option<String>,
    /// RDP's gateway-side id for this payment (`transaction_id`).
    pub transaction_id: Option<String>,
    /// Echo of the caller transaction reference sent at authorization.
    pub merchant_reference: Option<String>,
    #[serde(deserialize_with = "deserialize_response_code")]
    pub response_code: String,
    pub response_msg: Option<String>,
    pub authorized_amount: Option<StringMajorUnit>,
    pub authorized_ccy: Option<String>,
    pub response_status: Option<String>,
    // ---- remaining fields of the notify_url record (same shape as the
    // query_redirection data response) — modeled so the webhook's
    // `raw_connector_response` round-trip is lossless, like the psync one.
    pub request_mid: Option<String>,
    pub request_amount: Option<String>,
    pub request_ccy: Option<String>,
    pub acquirer_transaction_id: Option<String>,
    pub acquirer_authorized_amount: Option<String>,
    pub acquirer_authorized_ccy: Option<String>,
    pub acquirer_response_code: Option<String>,
    pub acquirer_response_msg: Option<String>,
    pub acquirer_authorization_code: Option<String>,
    pub acquirer_mpi_eci: Option<String>,
    pub created_timestamp: Option<String>,
    pub acquirer_created_timestamp: Option<String>,
    pub request_timestamp: Option<String>,
    pub first_6: Option<Secret<String>>,
    pub last_4: Option<Secret<String>>,
    pub payer_name: Option<Secret<String>>,
    pub payer_id: Option<String>,
    pub exp_date: Option<Secret<String>>,
    pub transaction_type: Option<String>,
    pub payment_mode: Option<String>,
    pub signature: Option<String>,
}

impl ReddotWebhookBody {
    pub(super) fn payment_status(&self) -> AttemptStatus {
        if self.response_code == "0"
            && self.transaction_type.as_deref() == Some(RDP_PAYMENT_TYPE_AUTH)
        {
            // Only classify the amount as zero or positive — never compute money.
            // `convert_back` does the decimal parsing instead of scanning the raw
            // string; any real currency gives the same classification because the
            // scale is a positive multiplier. A missing/unparseable amount or
            // currency falls through to Pending and lets sync settle the state.
            let currency = self
                .authorized_ccy
                .as_deref()
                .and_then(|ccy| ccy.parse::<Currency>().ok())
                .unwrap_or(Currency::SGD);
            let amount = self
                .authorized_amount
                .clone()
                .and_then(|amount| ReddotAmountConvertor::convert_back(amount, currency).ok());
            return match amount {
                Some(money) if money.amount() == MinorUnit::zero() => AttemptStatus::Charged,
                Some(money) if money.amount() > MinorUnit::zero() => AttemptStatus::Authorized,
                _ => AttemptStatus::Pending,
            };
        }
        reddot_payment_status(&self.response_code)
    }
}

// =============================================================================
// REFUND FLOW (RDP Merchant API — POST /instanpanel/api/payment, form-encoded)
// =============================================================================

/// Merchant API negotiation: data format + operation selector.
const RDP_MERCHANT_API_RESPONSE_TYPE_JSON: &str = "json";
const RDP_MERCHANT_API_ACTION_REFUND: &str = "refund";

/// RDP Merchant API signature (docs §"Capture, Refund and Void API calls"):
/// ASCII-sort the request keys, build a `k=v&k=v` query string (excluding
/// `signature`), append `secret_key=<secret>` as the FINAL pair, hash with
/// MD5 (hex). Distinct from BOTH the SHA-512 payment-api signature
/// (`compute_payment_signature`) and the SHA-512 generic enquiry signature
/// (`compute_generic_signature`).
pub(crate) fn compute_merchant_api_signature(
    mut params: Vec<(&str, String)>,
    secret_key: &str,
) -> Result<String, error_stack::Report<IntegrationError>> {
    params.sort_by_key(|(key_a, _)| *key_a);
    let mut pairs: Vec<String> = params
        .into_iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect();
    pairs.push(format!("secret_key={secret_key}"));
    let message = pairs.join("&");

    Ok(hex::encode(
        crypto::Md5
            .generate_digest(message.as_bytes())
            .change_context(IntegrationError::RequestEncodingFailed {
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "failed to MD5-hash the RDP Merchant API signature string (sort params + append secret_key)"
                            .to_string(),
                    ),
                    suggested_action: Some(
                        "Investigate the signing internals; parameter set should be ASCII-sorted k=v pairs"
                            .to_string(),
                    ),
                    doc_url: Some(
                        "https://developers.reddotpayment.com/merchant/#capture-refund-void"
                            .to_string(),
                    ),
                },
            })?,
    ))
}

/// `POST /instanpanel/api/payment` (action_type=refund) request body.
/// Form-url-encoded; credentials once again live inside the body.
/// `refund_id` carries the caller's unique refund reference and is included in the
/// signed parameters so each refund can be enquired independently.
#[derive(Debug, Serialize)]
pub struct ReddotRefundRequest {
    pub refund_id: String,
    pub response_type: String,
    pub action_type: String,
    pub mid: Secret<String>,
    /// Original payment order number — the order_id we sent at authorize.
    pub order_number: String,
    /// Original RDP transaction id of the payment being refunded.
    pub transaction_id: String,
    pub amount: StringMajorUnit,
    pub currency: Currency,
    pub signature: Secret<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ReddotRouterData<RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>, T>,
    > for ReddotRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: ReddotRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = ReddotAuthType::try_from(&router_data.connector_config)?;

        let amount = item
            .connector
            .amount_converter
            .convert(&router_data.request.refund_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Failed to convert the RDP refund amount from minor units to major units"
                            .to_string(),
                    ),
                    suggested_action: Some(
                        "Ensure refund_amount is positive and currency is a supported 3-letter ISO code"
                            .to_string(),
                    ),
                    doc_url: Some(
                        "https://developers.reddotpayment.com/merchant/#capture-refund-void"
                            .to_string(),
                    ),
                },
            })?;

        let amount_str = amount.get_amount_as_string();
        let ccy = router_data.request.refund_money.currency().to_string();
        // RDP `order_number` must equal the exact order_id RDP recorded at
        // authorize. It is persisted in connector_metadata["reddot_order_id"]
        // and handed back here through connector_feature_data.
        let order_number = resolve_reddot_order_id(&router_data.request.connector_feature_data)?;
        let transaction_id = router_data.request.connector_transaction_id.clone();

        let refund_id = required_refund_reference(&router_data.request.refund_id)?.to_string();
        let signature = compute_merchant_api_signature(
            vec![
                ("action_type", RDP_MERCHANT_API_ACTION_REFUND.to_string()),
                ("amount", amount_str.clone()),
                ("currency", ccy.clone()),
                ("mid", auth.mid.peek().clone()),
                ("order_number", order_number.clone()),
                ("refund_id", refund_id.clone()),
                (
                    "response_type",
                    RDP_MERCHANT_API_RESPONSE_TYPE_JSON.to_string(),
                ),
                ("transaction_id", transaction_id.clone()),
            ],
            auth.secret.peek(),
        )?;

        Ok(Self {
            refund_id,
            response_type: RDP_MERCHANT_API_RESPONSE_TYPE_JSON.to_string(),
            action_type: RDP_MERCHANT_API_ACTION_REFUND.to_string(),
            mid: auth.mid,
            order_number,
            transaction_id,
            amount,
            currency: router_data.request.refund_money.currency(),
            signature: Secret::new(signature),
        })
    }
}

/// Shared form body for capture and void. Refund also sends a refund reference.
#[derive(Debug, Serialize)]
pub struct ReddotMerchantActionRequest {
    response_type: &'static str,
    action_type: &'static str,
    mid: Secret<String>,
    order_number: String,
    transaction_id: String,
    amount: StringMajorUnit,
    currency: Currency,
    signature: Secret<String>,
}

pub type ReddotCaptureRequest = ReddotMerchantActionRequest;
pub type ReddotVoidRequest = ReddotMerchantActionRequest;
pub type ReddotCaptureResponse = ReddotRefundResponse;
pub type ReddotVoidResponse = ReddotRefundResponse;

fn action_validation_error(message: &str) -> error_stack::Report<IntegrationError> {
    IntegrationError::InvalidDataFormat {
        field_name: "authorization",
        context: errors::IntegrationErrorContext {
            additional_context: Some(message.to_string()),
            ..Default::default()
        },
    }
    .into()
}

fn stored_authorized_money(
    feature_data: &Option<common_utils::pii::SecretSerdeValue>,
) -> Result<common_utils::types::Money, error_stack::Report<IntegrationError>> {
    let metadata = feature_data
        .as_ref()
        .map(ReddotConnectorMetadata::decode)
        .transpose()
        .map_err(|_| action_validation_error("Invalid RedDot authorization metadata"))?
        .ok_or_else(|| action_validation_error("Missing Reddot authorization metadata"))?;
    if metadata.payment_type.as_deref() != Some(RDP_PAYMENT_TYPE_AUTH) {
        return Err(action_validation_error(
            "Reddot requires the original preauthorization",
        ));
    }
    metadata
        .authorization_money
        .filter(|money| money.amount().get_amount_as_i64() > 0)
        .ok_or_else(|| {
            action_validation_error("A positive original authorization amount is required")
        })
}

fn valid_capture_amount(
    requested: &common_utils::types::Money,
    authorized: &common_utils::types::Money,
) -> bool {
    let amount = requested.amount().get_amount_as_i64();
    amount > 0
        && amount <= authorized.amount().get_amount_as_i64()
        && requested.currency() == authorized.currency()
}

impl ReddotMerchantActionRequest {
    fn new(
        action_type: &'static str,
        connector_config: &ConnectorSpecificConfig,
        feature_data: &Option<common_utils::pii::SecretSerdeValue>,
        transaction_id: String,
        money: &common_utils::types::Money,
    ) -> Result<Self, error_stack::Report<IntegrationError>> {
        let auth = ReddotAuthType::try_from(connector_config)?;
        let order_number = resolve_reddot_order_id(feature_data)?;
        if transaction_id.is_empty() {
            return Err(action_validation_error(
                "Reddot requires the original preauthorization ID",
            ));
        }
        let amount = ReddotAmountConvertor::convert(money)?;
        let currency = money.currency();
        let signature = compute_merchant_api_signature(
            vec![
                ("action_type", action_type.to_string()),
                ("amount", amount.get_amount_as_string()),
                ("currency", currency.to_string()),
                ("mid", auth.mid.peek().clone()),
                ("order_number", order_number.clone()),
                (
                    "response_type",
                    RDP_MERCHANT_API_RESPONSE_TYPE_JSON.to_string(),
                ),
                ("transaction_id", transaction_id.clone()),
            ],
            auth.secret.peek(),
        )?;
        Ok(Self {
            response_type: RDP_MERCHANT_API_RESPONSE_TYPE_JSON,
            action_type,
            mid: auth.mid,
            order_number,
            transaction_id,
            amount,
            currency,
            signature: Secret::new(signature),
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ReddotRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for ReddotCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: ReddotRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let data = &item.router_data;
        // A single partial capture can carry capture sequence 1.
        if data
            .request
            .multiple_capture_data
            .as_ref()
            .is_some_and(|capture| capture.capture_sequence != 1)
        {
            return Err(action_validation_error(
                "Reddot supports one capture per authorization",
            ));
        }
        let capture_money = &data.request.capture_money;
        if capture_money.amount().get_amount_as_i64() <= 0 {
            return Err(action_validation_error(
                "Reddot capture amount must be positive",
            ));
        }
        Self::new(
            "capture",
            &data.connector_config,
            &data.request.connector_feature_data,
            data.request.get_connector_transaction_id()?,
            capture_money,
        )
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ReddotRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for ReddotVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: ReddotRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let data = &item.router_data;
        let authorized_money = stored_authorized_money(&data.request.connector_feature_data)?;
        if data
            .request
            .money
            .as_ref()
            .is_some_and(|money| money != &authorized_money)
        {
            return Err(action_validation_error(
                "Reddot authorization cancellation requires the original amount and currency",
            ));
        }
        Self::new(
            "auth_cancel",
            &data.connector_config,
            &data.request.connector_feature_data,
            data.request.connector_transaction_id.clone(),
            &authorized_money,
        )
    }
}

fn merchant_action_result<F, Req>(
    item: ResponseRouterData<
        ReddotRefundResponse,
        RouterDataV2<F, PaymentFlowData, Req, PaymentsResponseData>,
    >,
    transaction_id: String,
    completed: AttemptStatus,
    initiated: AttemptStatus,
    failed: AttemptStatus,
) -> RouterDataV2<F, PaymentFlowData, Req, PaymentsResponseData> {
    let ResponseRouterData {
        response,
        mut router_data,
        http_code,
    } = item;
    let status = response.result_status.as_deref();
    let raw_response = serde_json::to_string(&response).ok().map(Secret::new);
    router_data.resource_common_data.raw_connector_response = raw_response.clone();
    router_data.resource_common_data.raw_connector_status = Some(RawConnectorStatus {
        code: response.reason_code.clone(),
        message: response.description.clone(),
        reason: response.result_status.clone(),
    });
    let transaction_matches = response
        .transaction_id
        .as_ref()
        .is_none_or(|id| id == &transaction_id);
    if transaction_matches && status == Some("failed") {
        router_data.resource_common_data.status = failed;
        router_data.response = Err(ErrorResponse {
            code: response
                .reason_code
                .unwrap_or_else(|| "REDDOT_ACTION_ERROR".to_string()),
            message: response
                .description
                .unwrap_or_else(|| "Reddot merchant action could not be confirmed".to_string()),
            status_code: http_code,
            attempt_status: Some(domain_types::router_data::FlowStatus::Payment(failed)),
            connector_transaction_id: Some(transaction_id),
            raw_connector_response: raw_response,
            ..ErrorResponse::default()
        });
    } else {
        router_data.resource_common_data.status =
            if transaction_matches && status == Some("accepted") {
                completed
            } else {
                // Let sync settle ambiguous replies against the original transaction.
                initiated
            };
        router_data.response = Ok(reddot_transaction_response(
            transaction_id,
            None,
            None,
            http_code,
        ));
    }
    router_data
}

impl TryFrom<ResponseRouterData<ReddotCaptureResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<ReddotCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseId::ConnectorTransactionId(id) =
            &item.router_data.request.connector_transaction_id
        else {
            return Err(ConnectorError::response_handling_failed_with_context(
                item.http_code,
                Some("Missing original Reddot transaction ID".to_string()),
            )
            .into());
        };
        let id = id.clone();
        let response_money = if item.response.result_status.as_deref() == Some("accepted") {
            item.response
                .amount
                .clone()
                .zip(item.response.currency)
                .and_then(|(amount, currency)| {
                    response_amount_to_money(
                        &StringMajorUnitForConnector,
                        amount,
                        currency,
                        item.http_code,
                        ConnectorEnum::Reddot,
                    )
                    .ok()
                })
                .filter(|money| money == &item.router_data.request.capture_money)
        } else {
            None
        };
        // An approval without matching money remains pending until Enquiry confirms it.
        let completed = if response_money.is_some() {
            AttemptStatus::Charged
        } else {
            AttemptStatus::CaptureInitiated
        };
        let mut result = merchant_action_result(
            item,
            id,
            completed,
            AttemptStatus::CaptureInitiated,
            AttemptStatus::CaptureFailed,
        );
        if result.resource_common_data.status == AttemptStatus::Charged {
            result.resource_common_data.captured_money = response_money;
        }
        Ok(result)
    }
}

impl TryFrom<ResponseRouterData<ReddotVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<ReddotVoidResponse, Self>) -> Result<Self, Self::Error> {
        let id = item.router_data.request.connector_transaction_id.clone();
        Ok(merchant_action_result(
            item,
            id,
            AttemptStatus::Voided,
            AttemptStatus::VoidInitiated,
            AttemptStatus::VoidFailed,
        ))
    }
}

/// RDP Merchant API refund response body. `result_status` values per docs:
/// accepted | failed | pending | capture pending | pending third party.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ReddotRefundResponse {
    /// Some gateway versions additionally return a transaction identifier.
    pub transaction_id: Option<String>,
    pub result_status: Option<String>,
    pub reason_code: Option<String>,
    pub refund_id: Option<String>,
    pub order_number: Option<String>,
    pub amount: Option<StringMajorUnit>,
    pub currency: Option<Currency>,
    pub timestamp: Option<String>,
    pub description: Option<String>,
    pub signature: Option<String>,
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Reddot<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(ConnectorEnum::Reddot),
    flow: Refund,
    source: Option<String>,
    mapping: |status| {
        Some(ref value) if value == "accepted" => success(Success),
        Some(ref value) if value == "failed" => failure(Failure),
        _ => non_terminal(Pending),
    },
    runtime: {
        request: RefundsData,
        response: ReddotRefundResponse,
        source: |_common_data, _request, response, _http_code| { Ok(response.result_status.clone()) },
    },
}

impl TryFrom<ResponseRouterData<ReddotRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<ReddotRefundResponse, Self>) -> Result<Self, Self::Error> {
        let raw_connector_response = serde_json::to_string(&item.response).ok().map(Secret::new);

        // Only `accepted` is a definitive refund; `failed` is terminal.
        // RDP processes settlement asynchronously with the acquirer, so every
        // other explicit status (`pending`, `capture pending`,
        // `pending third party`) means "not final" → Pending, and the
        // follow-up RSync decides.
        let refund_status = match item.response.result_status.as_deref() {
            Some("accepted") => common_enums::RefundStatus::Success,
            Some("failed") => common_enums::RefundStatus::Failure,
            _ => common_enums::RefundStatus::Pending,
        };

        // RDP accepts the refund_id we sent as the enquiry transaction_id.
        // Preserve that known lookup key when the optional echo is omitted.
        let connector_refund_id = item
            .response
            .refund_id
            .clone()
            .filter(|id| !id.is_empty())
            .unwrap_or_else(|| item.router_data.request.refund_id.clone());

        // Echo the refund amount/currency into the refund integrity object
        // when RDP returns both (mirrors maya's refund transform).
        let integrity_object = match (item.response.amount.clone(), item.response.currency) {
            (Some(amount), Some(currency)) => {
                let refund_amount = ReddotAmountConvertor::convert_back(amount, currency)
                    .change_context(ConnectorError::response_handling_failed_with_context(
                        item.http_code,
                        Some(
                            "reddot: failed to parse refund amount from refund response"
                                .to_string(),
                        ),
                    ))?;
                Some(RefundIntegrityObject {
                    refund_amount: refund_amount.amount(),
                    currency,
                })
            }
            _ => None,
        };

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            request: RefundsData {
                integrity_object,
                ..item.router_data.request
            },
            resource_common_data: RefundFlowData {
                status: refund_status,
                raw_connector_status: Some(RawConnectorStatus {
                    // code = RDP machine reason code ("05"), message = human
                    // description, reason = lifecycle verdict — same ordering
                    // as the RSync transform below.
                    code: item.response.reason_code.clone(),
                    message: item.response.description.clone(),
                    reason: item.response.result_status.clone(),
                }),
                raw_connector_response,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

// =============================================================================
// REFUND SYNC FLOW (RDP Enquiry API on the secondary host, generic signature)
// =============================================================================

const RDP_ENQUIRY_STATUS_REFUNDED: &str = "refunded";

/// RSync re-enquires with the same three-field shape as psync — an alias
/// keeps `create_all_prerequisites!` from emitting a duplicate templating
/// struct while still letting the flow's bridge types stay distinct.
pub type ReddotRefundSyncRequest = ReddotPSyncRequest;

/// Enquire using the refund_id echoed by RDP, in the transaction_id field
/// (Merchant API, Enquiry request, page 6). This scopes partial refunds separately.
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ReddotRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for ReddotPSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: ReddotRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = ReddotAuthType::try_from(&router_data.connector_config)?;
        let transaction_id = router_data.request.connector_refund_id.clone();
        if transaction_id.is_empty() {
            return Err(IntegrationError::MissingRequiredField {
                field_name: "connector_refund_id",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Refund enquiry requires the refund ID used when creating the refund"
                            .to_string(),
                    ),
                    suggested_action: Some(
                        "Pass connector_refund_id from the refund response".to_string(),
                    ),
                    ..Default::default()
                },
            }
            .into());
        }
        let signature = compute_generic_signature(
            vec![
                ("request_mid", auth.mid.peek().as_str()),
                ("transaction_id", transaction_id.as_str()),
            ],
            auth.secret.peek(),
        );
        Ok(Self {
            request_mid: auth.mid,
            transaction_id,
            signature: Secret::new(signature),
        })
    }
}

/// Enquiry response for refund sync. `transaction_status` is the low-case
/// lifecycle state; the optional `refund` array carries per-refund records.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ReddotRefundSyncResponse {
    #[serde(default, deserialize_with = "deserialize_optional_response_code")]
    pub response_code: Option<String>,
    pub response_status: Option<String>,
    pub response_msg: Option<String>,
    pub refund_transaction_id: Option<String>,
    pub order_id: Option<String>,
    pub transaction_id: Option<String>,
    pub refund_id: Option<String>,
    pub merchant_reference: Option<String>,
    pub authorized_amount: Option<StringMajorUnit>,
    pub authorized_currency: Option<String>,
    pub transaction_status: Option<String>,
    pub refund_response_code: Option<String>,
    pub refund_response_message: Option<String>,
    pub refund: Option<Vec<ReddotRefundHistoryEntry>>,
    pub signature: Option<String>,
}

fn deserialize_optional_response_code<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::Error;

    Option::<serde_json::Value>::deserialize(deserializer)?
        .map(|value| match value {
            serde_json::Value::String(code) => Ok(code),
            serde_json::Value::Number(code) => Ok(code.to_string()),
            other => Err(D::Error::custom(format!(
                "unexpected type for response_code: {other}"
            ))),
        })
        .transpose()
}

/// One entry of the Enquiry `refund` history array.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ReddotRefundHistoryEntry {
    pub refund_id: Option<String>,
    pub refund_transaction_id: Option<String>,
    pub refund_status: Option<String>,
    pub refund_amount: Option<StringMajorUnit>,
    pub refund_currency: Option<String>,
    pub refund_at: Option<String>,
    pub refund_response_code: Option<String>,
    pub refund_response_message: Option<String>,
}

fn required_refund_reference(id: &str) -> Result<&str, error_stack::Report<IntegrationError>> {
    if id.is_empty() {
        Err(IntegrationError::MissingRequiredField {
            field_name: "merchant_refund_id",
            context: errors::IntegrationErrorContext {
                additional_context: Some("RedDot requires a unique reference for each refund".to_string()),
                suggested_action: Some("Provide a non-empty merchant_refund_id and reuse it when retrying the same refund".to_string()),
                ..Default::default()
            },
        }
        .into())
    } else {
        Ok(id)
    }
}

fn reddot_refund_sync_status(status: Option<&str>) -> common_enums::RefundStatus {
    // Payment response_code semantics do not establish the meaning of
    // refund_response_code. Refund enquiry has its own lifecycle status.
    match status {
        Some(RDP_ENQUIRY_STATUS_REFUNDED | "voided") => common_enums::RefundStatus::Success,
        Some("rejected" | "failed") => common_enums::RefundStatus::Failure,
        _ => common_enums::RefundStatus::Pending,
    }
}

impl TryFrom<ResponseRouterData<ReddotRefundSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<ReddotRefundSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let raw_connector_response = serde_json::to_string(&item.response).ok().map(Secret::new);

        // An enquiry failure does not establish that the refund failed. Return
        // the connector error and preserve the refund's previous status.
        if item
            .response
            .response_code
            .as_deref()
            .is_some_and(|code| code != "0")
            || item
                .response
                .response_status
                .as_deref()
                .is_some_and(|status| {
                    status.eq_ignore_ascii_case("error") || status.eq_ignore_ascii_case("failed")
                })
        {
            let code = item.response.response_code.clone();
            let message = item.response.response_msg.clone();
            return Ok(Self {
                response: Err(ErrorResponse {
                    status_code: item.http_code,
                    code: code.clone().unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                    message: message
                        .clone()
                        .unwrap_or_else(|| "Refund enquiry failed".to_string()),
                    reason: message.clone(),
                    raw_connector_response: raw_connector_response.clone(),
                    ..ErrorResponse::default()
                }),
                resource_common_data: RefundFlowData {
                    raw_connector_status: Some(RawConnectorStatus {
                        code,
                        message,
                        reason: item.response.response_status.clone(),
                    }),
                    raw_connector_response,
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            });
        }

        if item
            .response
            .transaction_status
            .as_deref()
            .is_none_or(|status| status.is_empty())
            && item
                .response
                .refund
                .as_ref()
                .is_none_or(|history| history.is_empty())
        {
            return Err(ConnectorError::response_handling_failed_with_context(
                item.http_code,
                Some("reddot: enquiry response contains neither transaction_status nor refund history".to_string()),
            ).into());
        }

        // The request is scoped to the echoed refund_id, so the top-level
        // transaction_status describes this refund, including partial refunds.
        let connector_refund_id = item.router_data.request.connector_refund_id.clone();
        let status = item.response.transaction_status.clone();
        let code = item.response.refund_response_code.clone();
        let message = item.response.refund_response_message.clone();
        let refund_status = reddot_refund_sync_status(status.as_deref());

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            resource_common_data: RefundFlowData {
                status: refund_status,
                raw_connector_status: Some(RawConnectorStatus {
                    code,
                    message,
                    reason: status,
                }),
                raw_connector_response,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
