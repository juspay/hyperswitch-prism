use super::*;

// =============================================================================
// AUTH
// =============================================================================

/// ECPay credentials, from the system integration settings page of ECPay's vendor back
/// office. There is no HTTP auth header: every request is signed in the body with `CheckMacValue`
/// ([`generate_check_mac_value`]).
#[derive(Debug, Clone)]
pub struct EcpayAuthType {
    pub merchant_id: Secret<String>,
    pub signing_keys: EcpaySigningKeys,
    /// Only the card transaction detail query (QueryTrade/V2, used by PSync and RSync) takes it.
    pub credit_check_code: Secret<String>,
}

/// `HashKey` and `HashIV`: the two secrets every `CheckMacValue` is keyed with. Never sent
/// on the wire. Notifications are signed with the same pair as requests.
#[derive(Debug, Clone)]
pub struct EcpaySigningKeys {
    pub hash_key: Secret<String>,
    pub hash_iv: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for EcpayAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Ecpay {
                merchant_id,
                hash_key,
                hash_iv,
                credit_check_code,
                ..
            } => Ok(Self {
                merchant_id: merchant_id.to_owned(),
                signing_keys: EcpaySigningKeys {
                    hash_key: hash_key.to_owned(),
                    hash_iv: hash_iv.to_owned(),
                },
                credit_check_code: credit_check_code.to_owned(),
            }),
            _ => Err(report!(IntegrationError::FailedToObtainAuthType {
                context: IntegrationErrorContext::default()
            })),
        }
    }
}

/// Response-side auth lookup: a missing ECPay config here is a handling failure, not a
/// request-building one.
pub(super) fn auth_for_response(
    config: &ConnectorSpecificConfig,
    http_code: u16,
) -> Result<EcpayAuthType, error_stack::Report<ConnectorError>> {
    EcpayAuthType::try_from(config).change_context(handling_failed(
        Some(http_code),
        "ecpay: ECPay credentials are needed to verify the response CheckMacValue",
    ))
}

// =============================================================================
// SIGNED REQUESTS
// =============================================================================

/// A request as ECPay accepts it: the flow's own parameters plus their `CheckMacValue`.
///
/// Signing serializes `params` into the exact name/value pairs the wire will carry and
/// signs those same pairs, so the signed set and the sent set cannot drift apart.
#[derive(Debug, Serialize)]
pub struct EcpaySigned<P> {
    #[serde(flatten)]
    pub(super) params: P,
    #[serde(rename = "CheckMacValue")]
    pub(super) check_mac_value: String,
}

impl<P: Serialize> EcpaySigned<P> {
    pub(crate) fn sign(
        params: P,
        keys: &EcpaySigningKeys,
    ) -> Result<Self, error_stack::Report<IntegrationError>> {
        let check_mac_value = generate_check_mac_value(&form_pairs(&params)?, keys);
        Ok(Self {
            params,
            check_mac_value,
        })
    }

    /// The signed request as HTML form fields, for the request the browser submits.
    pub(crate) fn into_form_fields(
        self,
    ) -> Result<HashMap<String, String>, error_stack::Report<IntegrationError>> {
        Ok(form_pairs(&self)?.into_iter().collect())
    }
}

/// `value` as the decoded name/value pairs of its `application/x-www-form-urlencoded` form.
fn form_pairs<S: Serialize>(
    value: &S,
) -> Result<Vec<(String, String)>, error_stack::Report<IntegrationError>> {
    let encoded = serde_urlencoded::to_string(value).change_context(
        IntegrationError::RequestEncodingFailed {
            context: IntegrationErrorContext {
                additional_context: Some(
                    "ecpay: failed to encode the request as form fields".to_string(),
                ),
                ..Default::default()
            },
        },
    )?;
    Ok(url::form_urlencoded::parse(encoded.as_bytes())
        .into_owned()
        .collect())
}

// =============================================================================
// PAID ORDERS
// =============================================================================

/// The status a paid ECPay order is reported as, by PSync and by the webhook alike.
///
/// On a card, "paid" means *authorized*: the capture (ECPay: "close") happens
/// afterwards, by a Capture call (DoAction `C`) or by ECPay itself: the merchant account's
/// daily auto-close is on by default — at 23:59 per the help center
/// (https://support.ecpay.com.tw/7238/), at 20:15 per the API docs and ECPay support
/// (https://developers.ecpay.com.tw/?p=9073).
pub(crate) const PAID_ATTEMPT_STATUS: AttemptStatus = AttemptStatus::Authorized;
pub(crate) const PAID_EVENT_TYPE: EventType = EventType::PaymentIntentAuthorizationSuccess;

/// Rejects every capture method except `Manual`.
///
/// The checkout form has no capture field, so no order can ask ECPay to capture it once
/// paid. An absent capture method means automatic repo-wide and is rejected too.
pub(crate) fn ensure_supported_capture_method(
    capture_method: Option<common_enums::CaptureMethod>,
) -> Result<(), error_stack::Report<IntegrationError>> {
    match capture_method {
        Some(common_enums::CaptureMethod::Manual) => Ok(()),
        Some(common_enums::CaptureMethod::Automatic)
        | Some(common_enums::CaptureMethod::SequentialAutomatic)
        | Some(common_enums::CaptureMethod::ManualMultiple)
        | Some(common_enums::CaptureMethod::Scheduled)
        | None => {
            let method = capture_method.unwrap_or_default();
            Err(report!(IntegrationError::CaptureMethodNotSupported {
                context: IntegrationErrorContext {
                    // Hyperswitch appends "is not supported by ecpay" to a text that does not
                    // contain the connector's name.
                    additional_context: Some(format!(
                        "{method} capture is not supported by ecpay: its checkout form cannot \
                         ask for a capture, so only manual capture works"
                    )),
                    suggested_action: Some(
                        "Set capture_method = manual and issue the Capture explicitly".to_string(),
                    ),
                    doc_url: Some(DO_ACTION_DOC_URL.to_string()),
                },
            }))
        }
    }
}

// =============================================================================
// RECEIVED FIELDS
// =============================================================================

/// The fields of an ECPay `name=value&…` body, values exactly as ECPay signed them.
///
/// Kept as a map rather than a struct because `CheckMacValue` covers **every** field ECPay
/// sends — including the ~30 `NeedExtraPaidInfo=Y` fields and any field ECPay adds later —
/// so verification must see them all. Typed views are read from it after verification
/// ([`EcpayFields::to_typed`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EcpayFields(BTreeMap<String, String>);

impl EcpayFields {
    /// Parses an API response (QueryTradeInfo, DoAction). ECPay sends these values raw:
    /// spaces, `/` and CJK are not percent-encoded (seen on stage). They are
    /// decoded the way ECPay's PHP SDK does it, `parse_str(str_replace('+', '%2B', $body))`:
    /// percent escapes are decoded and a `+` stays a literal plus.
    pub fn from_api_response(body: &[u8]) -> Self {
        let plus_preserved: Vec<u8> = body
            .iter()
            .flat_map(|&byte| match byte {
                b'+' => b"%2B".to_vec(),
                other => vec![other],
            })
            .collect();
        Self::from_form_body(&plus_preserved)
    }

    /// Parses an `application/x-www-form-urlencoded` body with standard form rules: what the
    /// payment-result notification is, and how `$_POST` reads it in ECPay's PHP SDK.
    pub fn from_form_body(body: &[u8]) -> Self {
        Self(url::form_urlencoded::parse(body).into_owned().collect())
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }

    pub(crate) fn has_valid_check_mac_value(&self, keys: &EcpaySigningKeys) -> bool {
        let pairs: Vec<(&str, &str)> = self
            .0
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        check_mac_value_matches(&pairs, keys)
    }

    /// A typed view of the fields, deserialized through serde renames.
    pub(crate) fn to_typed<T: serde::de::DeserializeOwned>(&self) -> Result<T, serde_json::Error> {
        serde_json::to_value(&self.0).and_then(serde_json::from_value)
    }
}

// =============================================================================
// CONNECTOR METADATA
// =============================================================================

/// What Capture, Void, Refund and later payment syncs need from the order once it is paid.
///
/// PSync stores it in `connector_metadata`; Hyperswitch sends it back as
/// `connector_feature_data` on later flows. It only exists once the order is paid: `gwsr`
/// is issued with the card authorization.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EcpayConnectorMetadata {
    /// ECPay's own trade number (`TradeNo`). DoAction rejects a request without it
    /// (`10200027 TradeNo Error.`, seen on stage).
    pub trade_no: String,
    /// The card authorization serial (`gwsr`). QueryTrade/V2 is keyed by it.
    pub gwsr: String,
    /// The order amount ECPay holds (`TradeAmt`), whole TWD.
    pub trade_amt: i64,
}

const CONNECTOR_FEATURE_DATA: &str = "connector_feature_data";

impl EcpayConnectorMetadata {
    /// The metadata of a paid order, when ECPay reported all three values. PSync and the
    /// payment notification both record it; `gwsr` is only sent with `NeedExtraPaidInfo=Y`.
    pub(super) fn for_paid_order(
        trade_no: &str,
        gwsr: &str,
        trade_amount: Option<EcpayAmount>,
    ) -> Option<Self> {
        let amount = trade_amount?;
        (!trade_no.is_empty() && !gwsr.is_empty()).then(|| Self {
            trade_no: trade_no.to_string(),
            gwsr: gwsr.to_string(),
            trade_amt: amount.whole_twd(),
        })
    }

    pub(crate) fn to_value(&self) -> Result<serde_json::Value, serde_json::Error> {
        serde_json::to_value(self)
    }

    /// Reads the metadata back. Fails closed: without `TradeNo` no DoAction can be sent.
    pub(super) fn from_feature_data(
        feature_data: Option<&SecretSerdeValue>,
    ) -> Result<Self, error_stack::Report<IntegrationError>> {
        let feature_data = feature_data.ok_or_else(|| {
            report!(IntegrationError::MissingRequiredField {
                field_name: CONNECTOR_FEATURE_DATA,
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "ecpay: ECPay's TradeNo and gwsr are recorded when a payment sync or \
                         the payment notification reports the order paid; this payment has none"
                            .to_string(),
                    ),
                    suggested_action: Some(
                        "Sync the payment with ECPay (PaymentService.Get) so its TradeNo is \
                         recorded, then retry"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })
        })?;
        Self::deserialize(feature_data.peek()).change_context(IntegrationError::InvalidDataFormat {
            field_name: CONNECTOR_FEATURE_DATA,
            context: IntegrationErrorContext {
                additional_context: Some(
                    "ecpay: connector_feature_data must hold trade_no, gwsr and trade_amt as \
                         recorded by a payment sync"
                        .to_string(),
                ),
                ..Default::default()
            },
        })
    }
}

// =============================================================================
// WIRE CONSTANTS (closed sets ECPay defines; serialized, never deserialized)
// =============================================================================

/// `PaymentType`: always `aio` (https://developers.ecpay.com.tw/?p=2862).
#[derive(Debug, Clone, Copy, Serialize)]
pub enum EcpayPaymentType {
    #[serde(rename = "aio")]
    Aio,
}

/// `ChoosePayment`: only the card page is in scope
/// (https://developers.ecpay.com.tw/?p=2866).
#[derive(Debug, Clone, Copy, Serialize)]
pub enum EcpayChoosePayment {
    #[serde(rename = "Credit")]
    Credit,
}

/// `UnionPay=2` hides the UnionPay option (https://developers.ecpay.com.tw/?p=2866). ECPay
/// captures a UnionPay payment at once, whatever the account's settings
/// (https://support.ecpay.com.tw/7238/), so manual capture cannot be honoured for it. Without
/// the field the option is offered (seen on stage).
#[derive(Debug, Clone, Copy, Serialize)]
pub enum EcpayUnionPay {
    #[serde(rename = "2")]
    Hidden,
}

/// `EncryptType`: always `1`, SHA-256 (https://developers.ecpay.com.tw/?p=2862).
#[derive(Debug, Clone, Copy, Serialize)]
pub enum EcpayEncryptType {
    #[serde(rename = "1")]
    Sha256,
}

/// `NeedExtraPaidInfo=Y` makes ECPay return `gwsr`, without which QueryTrade/V2 (PSync of a
/// paid order, RSync) cannot be called (https://developers.ecpay.com.tw/?p=5675).
#[derive(Debug, Clone, Copy, Serialize)]
pub enum EcpayNeedExtraPaidInfo {
    #[serde(rename = "Y")]
    Yes,
}

// =============================================================================
// ERRORS
// =============================================================================

pub(super) fn handling_failed(http_status_code: Option<u16>, detail: &str) -> ConnectorError {
    ConnectorError::ResponseHandlingFailed {
        context: ResponseTransformationErrorContext {
            http_status_code,
            additional_context: Some(detail.to_string()),
        },
    }
}

pub(super) fn deserialization_failed(http_status_code: u16, detail: &str) -> ConnectorError {
    ConnectorError::ResponseDeserializationFailed {
        context: ResponseTransformationErrorContext {
            http_status_code: Some(http_status_code),
            additional_context: Some(detail.to_string()),
        },
    }
}

/// The body of a non-2xx ECPay response, for `build_error_response`.
///
/// QueryTradeInfo answers a bad request signature with HTTP 500 and its normal
/// `name=value` body (`TradeStatus=10200073`, seen on stage); the HTTP 403 rate
/// limit (https://developers.ecpay.com.tw/?p=2858) documents no body. Both shapes are
/// read without failing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcpayErrorResponse {
    pub code: Option<String>,
    pub message: Option<String>,
}

impl EcpayErrorResponse {
    pub fn from_body(body: &[u8]) -> Self {
        let fields = EcpayFields::from_api_response(body);
        Self {
            code: fields
                .get("TradeStatus")
                .or_else(|| fields.get("RtnCode"))
                .filter(|code| !code.is_empty())
                .map(str::to_string),
            message: fields
                .get("RtnMsg")
                .filter(|message| !message.is_empty())
                .map(str::to_string),
        }
    }
}

/// Builds the error for an in-band (HTTP 200) failure.
pub(super) fn in_band_error(
    code: Option<&str>,
    message: Option<&str>,
    reason: Option<String>,
    http_code: u16,
    attempt_status: Option<FlowStatus>,
    connector_transaction_id: Option<String>,
) -> ErrorResponse {
    ErrorResponse {
        status_code: http_code,
        code: code
            .filter(|code| !code.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
        message: message
            .filter(|message| !message.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
        reason,
        attempt_status,
        connector_transaction_id,
        ..Default::default()
    }
}
