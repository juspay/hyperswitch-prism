pub mod transformers;

#[cfg(test)]
mod test;

use std::fmt::Debug;

use common_enums::{AttemptStatus, Currency, CurrencyUnit};
use common_utils::{
    crypto::{constant_time_equal, HmacSha512, SignMessage, VerifySignature},
    errors::CustomResult,
    events,
    ext_traits::ByteSliceExt,
    types::MinorUnit,
};
use domain_types::{
    connector_flow::{Authorize, PSync, RSync, Refund},
    connector_types::{
        ConnectorWebhookSecrets, EventType, HttpMethod, PaymentFlowData, PaymentsAuthorizeData,
        PaymentsResponseData, PaymentsSyncData, RedirectDetailsResponse, RefundFlowData,
        RefundSyncData, RefundWebhookDetailsResponse, RefundsData, RefundsResponseData,
        RequestDetails, ResponseId, WebhookDetailsResponse, WebhookResourceReference,
    },
    errors::{self, WebhookError},
    payment_method_data::PaymentMethodDataTypes,
    router_data::{ConnectorSpecificConfig, ErrorResponse},
    router_data_v2::RouterDataV2,
    router_response_types::Response,
    types::Connectors,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, Mask, Maskable, PeekInterface};
use interfaces::{
    api::ConnectorCommon, connector_integration_v2::ConnectorIntegrationV2, connector_types,
    decode::BodyDecoding, verification::ConnectorSourceVerificationSecrets,
};
use serde::Serialize;
use transformers::{
    self as peachpayments_v2, PeachpaymentsV2PaymentsRequest, PeachpaymentsV2PaymentsResponse,
    PeachpaymentsV2PaymentsResponse as PeachpaymentsV2PSyncResponse, PeachpaymentsV2RefundRequest,
    PeachpaymentsV2RefundResponse, PeachpaymentsV2RefundResponse as PeachpaymentsV2RSyncResponse,
};

use crate::{connectors::macros, types::ResponseRouterData, with_error_response_body};

pub(crate) mod headers {
    pub(crate) const ACCEPT: &str = "Accept";
    pub(crate) const API_KEY: &str = "api-key";
    pub(crate) const CONTENT_TYPE: &str = "Content-Type";
}

const PEACHPAYMENTS_V2_WEBHOOK_SIGNATURE_HEADER: &str = "x-webhook-signature-512";
const BROWSER_RETURN_SIGNATURE_ALGORITHM: &str = "HMAC-SHA512";
const BROWSER_RETURN_SIGNATURE_HEX_BYTES: usize = 128;
const FORM_URLENCODED_CONTENT_TYPE: &str = "application/x-www-form-urlencoded";

/// Transport carrying a Peach browser return. The mode is explicit so a form
/// body can never accidentally be verified with GET amount requirements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserReturnMode {
    GetQuery,
    FormPost,
}

/// Locally verified, non-authoritative browser-return values.
///
/// Values remain exactly as supplied after one form/URL decoding pass. In
/// particular, `amount` and `manual_retry_allowed` are not coerced. A verified
/// browser `status` is not a UCS payment status: the caller must correlate
/// `payment_id` with the original authorization and perform PSync before using
/// an authoritative payment outcome. This helper never performs network I/O.
#[derive(Clone, PartialEq, Eq)]
pub struct VerifiedBrowserReturn {
    pub mode: BrowserReturnMode,
    pub payment_id: String,
    pub status: String,
    pub payment_intent_client_secret: Option<String>,
    pub amount: Option<String>,
    pub manual_retry_allowed: Option<String>,
}

struct ParsedBrowserReturn {
    details: VerifiedBrowserReturn,
    canonical_message: String,
    signature: String,
}

fn browser_return_format_error(
    field_name: &'static str,
    detail: impl Into<String>,
) -> error_stack::Report<errors::IntegrationError> {
    error_stack::report!(errors::IntegrationError::InvalidDataFormat {
        field_name,
        context: errors::IntegrationErrorContext {
            additional_context: Some(detail.into()),
            ..Default::default()
        },
    })
}

fn browser_return_verification_error(
    detail: impl Into<String>,
) -> error_stack::Report<errors::IntegrationError> {
    error_stack::report!(errors::IntegrationError::SourceVerificationFailed {
        context: errors::IntegrationErrorContext {
            additional_context: Some(detail.into()),
            ..Default::default()
        },
    })
}

fn decode_form_component(component: &[u8]) -> CustomResult<String, errors::IntegrationError> {
    fn hex_value(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    }

    let mut decoded = Vec::with_capacity(component.len());
    let mut index = 0;
    while let Some(byte) = component.get(index).copied() {
        match byte {
            b'%' => {
                let (Some(high), Some(low)) = (
                    component.get(index + 1).copied().and_then(hex_value),
                    component.get(index + 2).copied().and_then(hex_value),
                ) else {
                    return Err(browser_return_format_error(
                        "request_details.query_params/body",
                        "Peach browser return contains an invalid percent escape",
                    ));
                };
                decoded.push((high << 4) | low);
                index += 3;
            }
            b'+' => {
                decoded.push(b' ');
                index += 1;
            }
            byte => {
                decoded.push(byte);
                index += 1;
            }
        }
    }

    String::from_utf8(decoded).map_err(|_| {
        browser_return_format_error(
            "request_details.query_params/body",
            "Peach browser return fields must decode to valid UTF-8",
        )
    })
}

/// Parses without a map so repeated fields survive for signing. Splitting only
/// on the first `=` also preserves subsequent equals signs in returned values.
fn parse_form_pairs(
    encoded: &[u8],
) -> CustomResult<Vec<(String, String)>, errors::IntegrationError> {
    if encoded.is_empty() {
        return Err(browser_return_format_error(
            "request_details.query_params/body",
            "Peach browser return has no form-encoded fields",
        ));
    }

    encoded
        .split(|byte| *byte == b'&')
        .map(|field| {
            if field.is_empty() {
                return Err(browser_return_format_error(
                    "request_details.query_params/body",
                    "Peach browser return contains an empty form field",
                ));
            }
            let mut components = field.splitn(2, |byte| *byte == b'=');
            let key = components.next().ok_or_else(|| {
                browser_return_format_error(
                    "request_details.query_params/body",
                    "Peach browser return contains an invalid form field",
                )
            })?;
            let value = components.next().ok_or_else(|| {
                browser_return_format_error(
                    "request_details.query_params/body",
                    "Every Peach browser return field must contain '='",
                )
            })?;
            Ok((decode_form_component(key)?, decode_form_component(value)?))
        })
        .collect()
}

fn unique_browser_return_value<'a>(
    pairs: &'a [(String, String)],
    field_name: &'static str,
) -> CustomResult<Option<&'a str>, errors::IntegrationError> {
    let mut values = pairs
        .iter()
        .filter(|(key, _)| key == field_name)
        .map(|(_, value)| value.as_str());
    let value = values.next();
    if values.next().is_some() {
        return Err(browser_return_format_error(
            field_name,
            format!("Peach browser return field `{field_name}` must occur at most once"),
        ));
    }
    Ok(value)
}

fn required_browser_return_value<'a>(
    pairs: &'a [(String, String)],
    field_name: &'static str,
) -> CustomResult<&'a str, errors::IntegrationError> {
    unique_browser_return_value(pairs, field_name)?.ok_or_else(|| {
        browser_return_format_error(
            field_name,
            format!("Peach browser return is missing required field `{field_name}`"),
        )
    })
}

fn require_form_post_content_type(
    request: &RequestDetails,
) -> CustomResult<(), errors::IntegrationError> {
    let mut content_types = request
        .headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .map(|(_, value)| value);
    let content_type = content_types.next().ok_or_else(|| {
        browser_return_format_error(
            "request_details.headers.content-type",
            "Peach form POST returns require application/x-www-form-urlencoded",
        )
    })?;
    if content_types.next().is_some()
        || !content_type.split(';').next().is_some_and(|media_type| {
            media_type
                .trim()
                .eq_ignore_ascii_case(FORM_URLENCODED_CONTENT_TYPE)
        })
    {
        return Err(browser_return_format_error(
            "request_details.headers.content-type",
            "Peach form POST returns require exactly one form-urlencoded content type",
        ));
    }
    Ok(())
}

fn browser_return_payload(
    request: &RequestDetails,
    mode: BrowserReturnMode,
) -> CustomResult<&[u8], errors::IntegrationError> {
    match mode {
        BrowserReturnMode::GetQuery => {
            if request.method != HttpMethod::Get {
                return Err(browser_return_format_error(
                    "request_details.method",
                    "Peach GET query verification requires RequestDetails.method = GET",
                ));
            }
            request
                .query_params
                .as_deref()
                .map(str::as_bytes)
                .or_else(|| {
                    request
                        .uri
                        .as_deref()
                        .and_then(|uri| uri.split_once('?').map(|(_, query)| query.as_bytes()))
                })
                .ok_or_else(|| {
                    browser_return_format_error(
                        "request_details.query_params",
                        "Peach GET return requires a query string in query_params or uri",
                    )
                })
        }
        BrowserReturnMode::FormPost => {
            if request.method != HttpMethod::Post {
                return Err(browser_return_format_error(
                    "request_details.method",
                    "Peach form POST verification requires RequestDetails.method = POST",
                ));
            }
            require_form_post_content_type(request)?;
            Ok(&request.body)
        }
    }
}

fn parse_json_browser_return_pairs(
    encoded: &[u8],
) -> CustomResult<Vec<(String, String)>, errors::IntegrationError> {
    let value = serde_json::from_slice::<serde_json::Value>(encoded).map_err(|_| {
        browser_return_format_error(
            "request_details.query_params",
            "Peach browser return parameters contain malformed JSON",
        )
    })?;

    let serde_json::Value::Object(values) = value else {
        return Err(browser_return_format_error(
            "request_details.query_params",
            "Peach browser return JSON parameters must be an object",
        ));
    };

    let mut pairs = Vec::with_capacity(values.len());
    for (key, value) in values {
        let string_value = match value {
            serde_json::Value::String(value) => value,
            serde_json::Value::Number(value) => value.to_string(),
            serde_json::Value::Bool(value) => value.to_string(),
            // Optional callback fields may be serialized as JSON null by callers
            // such as Euler; omitting them preserves their absence for signing.
            serde_json::Value::Null => continue,
            serde_json::Value::Array(_) | serde_json::Value::Object(_) => {
                return Err(browser_return_format_error(
                    "request_details.query_params",
                    format!("Peach browser return field `{key}` must be a primitive value"),
                ));
            }
        };
        pairs.push((key, string_value));
    }

    if pairs.is_empty() {
        return Err(browser_return_format_error(
            "request_details.query_params",
            "Peach browser return has no JSON fields",
        ));
    }

    Ok(pairs)
}

fn parse_browser_return(
    request: &RequestDetails,
    mode: BrowserReturnMode,
) -> CustomResult<ParsedBrowserReturn, errors::IntegrationError> {
    let payload = browser_return_payload(request, mode)?;
    let trimmed_starts_with_json = payload
        .iter()
        .copied()
        .find(|byte| !byte.is_ascii_whitespace())
        .is_some_and(|byte| matches!(byte, b'{' | b'['));
    let pairs = if mode == BrowserReturnMode::GetQuery && trimmed_starts_with_json {
        parse_json_browser_return_pairs(payload)?
    } else {
        parse_form_pairs(payload)?
    };
    let signature = required_browser_return_value(&pairs, "signature")?.to_string();
    let algorithm = required_browser_return_value(&pairs, "signature_algorithm")?;
    if algorithm != BROWSER_RETURN_SIGNATURE_ALGORITHM {
        return Err(browser_return_verification_error(
            "Peach browser return signature_algorithm must be exactly HMAC-SHA512",
        ));
    }

    // Only these two fields are unsigned. Every other pair, including
    // duplicates and unknown fields, remains in canonical order by key then
    // value. Decoded strings are serialized literally: no second encoding.
    let mut signing_pairs = pairs
        .iter()
        .filter(|(key, _)| key != "signature" && key != "signature_algorithm")
        .cloned()
        .collect::<Vec<_>>();
    signing_pairs.sort();
    let canonical_message = signing_pairs
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join("&");

    let amount = match mode {
        BrowserReturnMode::GetQuery => Some(required_browser_return_value(&pairs, "amount")?),
        BrowserReturnMode::FormPost => unique_browser_return_value(&pairs, "amount")?,
    };
    let details = VerifiedBrowserReturn {
        mode,
        payment_id: required_browser_return_value(&pairs, "payment_id")?.to_string(),
        status: required_browser_return_value(&pairs, "status")?.to_string(),
        payment_intent_client_secret: unique_browser_return_value(
            &pairs,
            "payment_intent_client_secret",
        )?
        .map(str::to_string),
        amount: amount.map(str::to_string),
        manual_retry_allowed: unique_browser_return_value(&pairs, "manual_retry_allowed")?
            .map(str::to_string),
    };

    Ok(ParsedBrowserReturn {
        details,
        canonical_message,
        signature,
    })
}

fn configured_payment_response_hash_key(
    connector_config: &ConnectorSpecificConfig,
) -> CustomResult<&[u8], errors::IntegrationError> {
    match connector_config {
        ConnectorSpecificConfig::PeachpaymentsV2 {
            payment_response_hash_key,
            ..
        } => Ok(payment_response_hash_key.peek().as_bytes()),
        _ => Err(errors::IntegrationError::FailedToObtainAuthType {
            context: errors::IntegrationErrorContext {
                suggested_action: Some(
                    "Use a PeachpaymentsV2 connector configuration with a payment_response_hash_key"
                        .to_string(),
                ),
                additional_context: Some(
                    "Cannot verify a Peach browser return with another connector configuration variant"
                        .to_string(),
                ),
                ..Default::default()
            },
        }
        .into()),
    }
}

/// Verifies a signed Peach `return_url` GET query or form-POST body using only
/// `ConnectorSpecificConfig::PeachpaymentsV2::payment_response_hash_key`.
///
/// The raw UTF-8 key bytes authenticate `HMAC-SHA512`; no other connector
/// credential participates. The returned status remains untrusted for order
/// fulfilment even after signature verification. Callers must correlate the
/// returned payment ID and call PSync separately; this function does no I/O.
pub fn verify_browser_return(
    request: &RequestDetails,
    mode: BrowserReturnMode,
    connector_config: &ConnectorSpecificConfig,
) -> CustomResult<VerifiedBrowserReturn, errors::IntegrationError> {
    let parsed = parse_browser_return(request, mode)?;
    let signature_is_lowercase_hex = parsed.signature.len() == BROWSER_RETURN_SIGNATURE_HEX_BYTES
        && parsed
            .signature
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    if !signature_is_lowercase_hex {
        return Err(browser_return_verification_error(
            "Peach browser return signature must be 128 lowercase hexadecimal characters",
        ));
    }

    let expected_signature = HmacSha512
        .sign_message(
            configured_payment_response_hash_key(connector_config)?,
            parsed.canonical_message.as_bytes(),
        )
        .change_context(errors::IntegrationError::SourceVerificationFailed {
            context: errors::IntegrationErrorContext {
                suggested_action: Some(
                    "Verify the configured payment_response_hash_key and retry browser-return verification"
                        .to_string(),
                ),
                additional_context: Some(
                    "Failed to compute HMAC-SHA512 for the canonical Peach browser return"
                        .to_string(),
                ),
                ..Default::default()
            },
        })?;
    let expected_signature = hex::encode(expected_signature);

    if !constant_time_equal(expected_signature.as_bytes(), parsed.signature.as_bytes()) {
        return Err(browser_return_verification_error(
            "Peach browser return signature does not match the signed fields",
        ));
    }
    Ok(parsed.details)
}

fn required_peach_payment_id(
    request: &PaymentsSyncData,
) -> CustomResult<String, errors::IntegrationError> {
    let payment_id = request.get_connector_transaction_id()?;
    if payment_id.trim().is_empty() {
        return Err(errors::IntegrationError::MissingRequiredField {
            field_name: "connector_transaction_id",
            context: errors::IntegrationErrorContext {
                suggested_action: Some(
                    "Pass the Peach payment_id returned by Authorize as connector_transaction_id"
                        .to_string(),
                ),
                additional_context: Some(
                    "PeachpaymentsV2 PSync requires the original non-empty Peach payment_id"
                        .to_string(),
                ),
                ..Default::default()
            },
        }
        .into());
    }
    Ok(payment_id)
}

fn required_peach_refund_id(
    request: &RefundSyncData,
) -> CustomResult<String, errors::IntegrationError> {
    let refund_id = request.connector_refund_id.clone();
    if refund_id.trim().is_empty() {
        return Err(errors::IntegrationError::MissingRequiredField {
            field_name: "connector_refund_id",
            context: errors::IntegrationErrorContext {
                suggested_action: Some(
                    "Pass the Peach refund_id returned by Refund as connector_refund_id"
                        .to_string(),
                ),
                additional_context: Some(
                    "PeachpaymentsV2 RSync requires the initiated non-empty Peach refund_id; merchant references and downstream processor IDs cannot be substituted"
                        .to_string(),
                ),
                ..Default::default()
            },
        }
        .into());
    }
    Ok(refund_id)
}

macros::create_amount_converter_wrapper!(
    connector_name: PeachpaymentsV2,
    amount_type: MinorUnit
);

macros::create_all_prerequisites!(
    connector_name: PeachpaymentsV2,
    generic_type: T,
    api: [
        (
            flow: Authorize,
            request_body: PeachpaymentsV2PaymentsRequest<T>,
            response_body: PeachpaymentsV2PaymentsResponse,
            router_data: RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ),
        (
            flow: PSync,
            response_body: PeachpaymentsV2PSyncResponse,
            router_data: RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ),
        (
            flow: Refund,
            request_body: PeachpaymentsV2RefundRequest,
            response_body: PeachpaymentsV2RefundResponse,
            router_data: RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ),
        (
            flow: RSync,
            response_body: PeachpaymentsV2RSyncResponse,
            router_data: RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
        )
    ],
    amount_converters: [amount_converter: MinorUnit],
    member_functions: {
        pub fn build_headers<F, FCD, Req, Res>(
            &self,
            req: &RouterDataV2<F, FCD, Req, Res>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            let mut headers = vec![
                (
                    headers::CONTENT_TYPE.to_string(),
                    self.common_get_content_type().to_string().into(),
                ),
                (
                    headers::ACCEPT.to_string(),
                    self.common_get_content_type().to_string().into(),
                ),
            ];
            let mut auth_headers = self.get_auth_header(&req.connector_config)?;
            headers.append(&mut auth_headers);
            Ok(headers)
        }

        pub fn connector_base_url<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, PaymentFlowData, Req, Res>,
        ) -> &'a str {
            req.resource_common_data.connectors.peachpayments_v2.base_url.trim_end_matches('/')
        }

        pub fn connector_base_url_refunds<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, RefundFlowData, Req, Res>,
        ) -> &'a str {
            req.resource_common_data.connectors.peachpayments_v2.base_url.trim_end_matches('/')
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentAuthorizeV2<T> for PeachpaymentsV2<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentSyncV2 for PeachpaymentsV2<T>
{
    fn validate_psync_reference_id(
        &self,
        data: &PaymentsSyncData,
        _payment_flow_data: &PaymentFlowData,
    ) -> CustomResult<(), errors::IntegrationError> {
        required_peach_payment_id(data).map(|_| ())
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RefundV2 for PeachpaymentsV2<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RefundSyncV2 for PeachpaymentsV2<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: PeachpaymentsV2,
    curl_request: Json(PeachpaymentsV2PaymentsRequest),
    curl_response: PeachpaymentsV2PaymentsResponse,
    flow_name: Authorize,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsAuthorizeData<T>,
    flow_response: PaymentsResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            self.build_headers(req)
        }

        fn get_url(
            &self,
            req: &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            Ok(format!("{}/payments", self.connector_base_url(req)))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: PeachpaymentsV2,
    curl_response: PeachpaymentsV2PSyncResponse,
    flow_name: PSync,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsSyncData,
    flow_response: PaymentsResponseData,
    http_method: Get,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            let mut headers = vec![(
                headers::ACCEPT.to_string(),
                self.common_get_content_type().to_string().into(),
            )];
            let mut auth_headers = self.get_auth_header(&req.connector_config)?;
            headers.append(&mut auth_headers);
            Ok(headers)
        }

        fn get_url(
            &self,
            req: &RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            let payment_id = required_peach_payment_id(&req.request)?;
            Ok(format!(
                "{}/payments/{payment_id}?force_sync=true",
                self.connector_base_url(req)
            ))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: PeachpaymentsV2,
    curl_request: Json(PeachpaymentsV2RefundRequest),
    curl_response: PeachpaymentsV2RefundResponse,
    flow_name: Refund,
    resource_common_data: RefundFlowData,
    flow_request: RefundsData,
    flow_response: RefundsResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            self.build_headers(req)
        }

        fn get_url(
            &self,
            req: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            Ok(format!("{}/refunds", self.connector_base_url_refunds(req)))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: PeachpaymentsV2,
    curl_response: PeachpaymentsV2RSyncResponse,
    flow_name: RSync,
    resource_common_data: RefundFlowData,
    flow_request: RefundSyncData,
    flow_response: RefundsResponseData,
    http_method: Get,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            let mut headers = vec![(
                headers::ACCEPT.to_string(),
                self.common_get_content_type().to_string().into(),
            )];
            let mut auth_headers = self.get_auth_header(&req.connector_config)?;
            headers.append(&mut auth_headers);
            Ok(headers)
        }

        fn get_url(
            &self,
            req: &RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            let refund_id = required_peach_refund_id(&req.request)?;
            Ok(format!(
                "{}/refunds/{refund_id}",
                self.connector_base_url_refunds(req)
            ))
        }
    }
);

// =============================================================================
// CONNECTOR COMMON IMPLEMENTATION
// =============================================================================
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> ConnectorCommon
    for PeachpaymentsV2<T>
{
    fn id(&self) -> &'static str {
        "peachpayments_v2"
    }

    // Read the vendor spec and match its wire format. There is no safe default:
    // on HEAD the split across real connectors is StringMajorUnit 34,
    // FloatMajorUnit 26, MinorUnit 21, StringMinorUnit 19 - guessing
    // `StringMinorUnit` is wrong roughly four times out of five.
    //
    // The five amount types live in crates/common/common_utils/src/types.rs:
    //   MinorUnit             - integer minor units      (1000)
    //   StringMinorUnit       - string minor units       ("1000")
    //   StringMajorUnit       - string major units       ("10.00")
    //   FloatMajorUnit        - float major units        (10.0)
    //   StringTwoDecimalUnit  - string, always 2 dp      ("10.00")
    //
    // `get_currency_unit` only says Base vs Minor; the concrete conversion type
    // is chosen in the `amount_converter` on the connector struct. Set both to
    // whatever the vendor's request/response examples actually show.
    fn get_currency_unit(&self) -> CurrencyUnit {
        CurrencyUnit::Minor
    }

    fn common_get_content_type(&self) -> &'static str {
        "application/json"
    }

    fn base_url<'a>(&self, connectors: &'a Connectors) -> &'a str {
        &connectors.peachpayments_v2.base_url
    }

    fn get_auth_header(
        &self,
        auth_type: &ConnectorSpecificConfig,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
        let auth = peachpayments_v2::PeachpaymentsV2AuthType::try_from(auth_type).change_context(
            errors::IntegrationError::FailedToObtainAuthType {
                context: errors::IntegrationErrorContext {
                    suggested_action: Some(
                        "Provide valid PeachpaymentsV2 credentials, including api_key".to_string(),
                    ),
                    additional_context: Some(
                        "PeachpaymentsV2 could not build its api-key request header from the supplied connector configuration"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            },
        )?;
        Ok(vec![(
            headers::API_KEY.to_string(),
            auth.api_key.expose().to_string().into_masked(),
        )])
    }

    fn build_error_response(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        _connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, errors::ConnectorError> {
        let response: peachpayments_v2::PeachpaymentsV2ErrorResponse = res
            .response
            .parse_struct("PeachpaymentsV2ErrorResponse")
            .change_context(crate::utils::response_deserialization_fail(
                res.status_code,
                "peachpayments_v2: error body did not match the documented error shape",
            ))?;

        with_error_response_body!(event_builder, response);

        let typed_connector_response =
            macros::serialize_typed_connector_payload(&response, "typed_connector_response");

        Ok(ErrorResponse {
            status_code: res.status_code,
            code: response.error.code,
            message: response.error.message,
            reason: Some(response.error.error_type),
            typed_connector_response,
            ..Default::default()
        })
    }
}

// =============================================================================
// BODY DECODING IMPLEMENTATION
// =============================================================================
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> BodyDecoding
    for PeachpaymentsV2<T>
{
}
// =============================================================================
// DYNAMICALLY GENERATED IMPLEMENTATIONS
// =============================================================================
// Auto-generated by add_connector.sh using the macro-based pattern. All flow
// traits are stubbed via `macros::macro_connector_flow_status_impls!` with
// `not_implemented` status, which emits both the marker-trait impl and a stub
// `ConnectorIntegrationV2` impl per flow.
//
// To implement a flow:
//   1. Remove that flow's name from the `not_implemented` list below.
//   2. Add a manual marker-trait impl, e.g.
//        impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
//            connector_types::PaymentAuthorizeV2<T> for PeachpaymentsV2<T> {}
//   3. Add a `macros::macro_connector_implementation!(...)` block with the
//      flow's request/response types, HTTP method, and `get_url`/`get_headers`.
//      For a flow with NO outbound HTTP call (everything decided locally), use
//      `macros::macro_connector_local_flow_implementation!` instead - its keys
//      are connector / flow_name / resource_common_data / flow_request /
//      flow_response / handle_response / generic_type / [bounds], and it wires
//      `CallConnectorAction::HandleResponseWithoutBuildRequest` for you.
//
// See crates/integrations/connector-integration/src/connectors/xendit.rs for a
// reference implementation that follows this pattern.
// =============================================================================

// ===== CONNECTOR SERVICE TRAIT IMPLEMENTATION =====
// Aggregate trait - composes all other connector traits.
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ConnectorServiceTrait<T> for PeachpaymentsV2<T>
{
}

// ===== BASE (NON-FLOW) TRAIT IMPLEMENTATIONS =====
// These are simple marker traits that are NOT flows and therefore have no arm
// in expand_flow_status_impl!. They must be impl'd manually.
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ValidationTrait for PeachpaymentsV2<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::webhooks::IncomingWebhook for PeachpaymentsV2<T>
{
    fn get_webhook_source_verification_signature(
        &self,
        request: &RequestDetails,
        _connector_webhook_secret: &ConnectorWebhookSecrets,
    ) -> Result<Vec<u8>, error_stack::Report<WebhookError>> {
        let signature = request
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(PEACHPAYMENTS_V2_WEBHOOK_SIGNATURE_HEADER))
            .map(|(_, value)| value)
            .ok_or_else(|| error_stack::report!(WebhookError::WebhookSignatureNotFound))
            .attach_printable(
                "Missing x-webhook-signature-512 header in PeachpaymentsV2 webhook",
            )?;

        hex::decode(signature)
            .change_context(WebhookError::WebhookSignatureNotFound)
            .attach_printable("Failed to hex-decode x-webhook-signature-512 header")
    }

    fn get_webhook_source_verification_message(
        &self,
        request: &RequestDetails,
        _connector_webhook_secret: &ConnectorWebhookSecrets,
    ) -> Result<Vec<u8>, error_stack::Report<WebhookError>> {
        Ok(request.body.clone())
    }

    fn verify_webhook_source(
        &self,
        request: RequestDetails,
        _connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        connector_account_details: Option<ConnectorSpecificConfig>,
    ) -> Result<bool, error_stack::Report<WebhookError>> {
        let payment_response_hash_key = match connector_account_details {
            Some(ConnectorSpecificConfig::PeachpaymentsV2 {
                payment_response_hash_key,
                ..
            }) if !payment_response_hash_key.peek().is_empty() => payment_response_hash_key,
            Some(ConnectorSpecificConfig::PeachpaymentsV2 { .. }) => {
                return Err(error_stack::report!(
                    WebhookError::WebhookVerificationSecretNotFound
                ))
                .attach_printable("PeachpaymentsV2 payment_response_hash_key is empty");
            }
            _ => {
                return Err(error_stack::report!(
                    WebhookError::WebhookVerificationSecretNotFound
                ))
                .attach_printable(
                    "PeachpaymentsV2 connector configuration with payment_response_hash_key is required",
                );
            }
        };
        let secrets = ConnectorWebhookSecrets {
            secret: payment_response_hash_key.peek().as_bytes().to_vec(),
            additional_secret: None,
        };
        let signature = self.get_webhook_source_verification_signature(&request, &secrets)?;
        let message = self.get_webhook_source_verification_message(&request, &secrets)?;

        HmacSha512
            .verify_signature(&secrets.secret, &signature, &message)
            .change_context(WebhookError::WebhookSourceVerificationFailed)
    }

    fn get_event_type(
        &self,
        request: RequestDetails,
    ) -> Result<EventType, error_stack::Report<WebhookError>> {
        let body = peachpayments_v2::get_webhook_object_from_body(&request.body)?;
        Ok(peachpayments_v2::map_webhook_envelope_event_type(&body))
    }

    fn get_webhook_event_reference(
        &self,
        request: RequestDetails,
    ) -> Result<Option<WebhookResourceReference>, error_stack::Report<WebhookError>> {
        let body = peachpayments_v2::get_webhook_object_from_body(&request.body)?;
        peachpayments_v2::get_webhook_reference(&body)
    }

    fn process_payment_webhook(
        &self,
        request: RequestDetails,
        _connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
        _event_context: Option<domain_types::connector_types::EventContext>,
    ) -> Result<WebhookDetailsResponse, error_stack::Report<WebhookError>> {
        let body = peachpayments_v2::get_webhook_object_from_body(&request.body)?;
        peachpayments_v2::build_webhook_payment_response(&body, &request.body)
    }

    fn process_refund_webhook(
        &self,
        request: RequestDetails,
        _connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
    ) -> Result<RefundWebhookDetailsResponse, error_stack::Report<WebhookError>> {
        let body = peachpayments_v2::get_webhook_object_from_body(&request.body)?;
        peachpayments_v2::build_webhook_refund_response(&body, &request.body)
    }

    fn get_webhook_resource_object(
        &self,
        request: RequestDetails,
    ) -> Result<Box<dyn hyperswitch_masking::ErasedMaskSerialize>, error_stack::Report<WebhookError>>
    {
        let body = peachpayments_v2::get_webhook_object_from_body(&request.body)?;
        let resource: Box<dyn hyperswitch_masking::ErasedMaskSerialize> = Box::new(body);
        Ok(resource)
    }

    fn sample_webhook_body(&self) -> &'static [u8] {
        peachpayments_v2::PEACHPAYMENTS_V2_SAMPLE_PAYMENT_WEBHOOK
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::VerifyRedirectResponse for PeachpaymentsV2<T>
{
    fn verify_redirect_response_source(
        &self,
        request: &RequestDetails,
        secrets: Option<ConnectorSourceVerificationSecrets>,
    ) -> CustomResult<bool, errors::IntegrationError> {
        // This is redirect-return verification, not IncomingWebhook or payment
        // webhook event parsing. Only configured account credentials are
        // accepted; arbitrary caller-supplied redirect bytes are not a key.
        let connector_config = match secrets {
            Some(ConnectorSourceVerificationSecrets::AuthHeaders(config))
            | Some(ConnectorSourceVerificationSecrets::AuthWithWebHookSecret {
                auth_headers: config,
                ..
            })
            | Some(ConnectorSourceVerificationSecrets::AuthWithRedirectResponseSecret {
                auth_headers: config,
                ..
            }) => config,
            _ => return Err(errors::IntegrationError::MissingRequiredField {
                field_name: "PeachpaymentsV2 connector account details",
                context: errors::IntegrationErrorContext {
                    suggested_action: Some(
                        "Provide AuthHeaders containing the configured payment_response_hash_key"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            }
            .into()),
        };
        let mode = match request.method {
            HttpMethod::Get => BrowserReturnMode::GetQuery,
            HttpMethod::Post => BrowserReturnMode::FormPost,
            _ => {
                return Err(browser_return_format_error(
                    "request_details.method",
                    "Peach browser returns support only GET query and form POST",
                ))
            }
        };

        match verify_browser_return(request, mode, &connector_config) {
            Ok(_) => Ok(true),
            Err(report)
                if matches!(
                    report.current_context(),
                    errors::IntegrationError::SourceVerificationFailed { .. }
                ) =>
            {
                Ok(false)
            }
            Err(report) => Err(report),
        }
    }

    fn process_redirect_response(
        &self,
        request: &RequestDetails,
        connector_feature_data: Option<&hyperswitch_masking::Secret<String>>,
    ) -> CustomResult<RedirectDetailsResponse, errors::IntegrationError> {
        let mode = match request.method {
            HttpMethod::Get => BrowserReturnMode::GetQuery,
            HttpMethod::Post => BrowserReturnMode::FormPost,
            _ => {
                return Err(browser_return_format_error(
                    "request_details.method",
                    "Peach browser returns support only GET query and form POST",
                ))
            }
        };
        let parsed = parse_browser_return(request, mode)?;

        let intent_status =
            serde_json::from_value::<peachpayments_v2::PeachpaymentsV2IntentStatus>(
                serde_json::Value::String(parsed.details.status.clone()),
            )
            .unwrap_or(peachpayments_v2::PeachpaymentsV2IntentStatus::Unknown);
        let status = AttemptStatus::from(intent_status);

        let feature_data = connector_feature_data
            .and_then(|data| serde_json::from_str::<serde_json::Value>(data.peek()).ok());
        let currency = feature_data
            .as_ref()
            .and_then(|value| value.get("currency"))
            .and_then(|currency| serde_json::from_value::<Currency>(currency.clone()).ok());
        let merchant_transaction_id = feature_data
            .as_ref()
            .and_then(|value| value.get("merchant_transaction_id"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_string);
        let minor_amount = parsed
            .details
            .amount
            .as_deref()
            .and_then(|amount| amount.parse::<i64>().ok())
            .map(MinorUnit::new);
        let response_money = match (minor_amount, currency) {
            (Some(amount), Some(currency)) => {
                self.amount_converter.convert_back(amount, currency).ok()
            }
            _ => None,
        };

        Ok(RedirectDetailsResponse {
            resource_id: Some(ResponseId::ConnectorTransactionId(
                parsed.details.payment_id.clone(),
            )),
            status: Some(status),
            response_money,
            connector_response_reference_id: merchant_transaction_id,
            error_code: None,
            error_message: None,
            error_reason: None,
            raw_connector_response: request.query_params.clone(),
            connector_feature_data: None,
        })
    }
}

// ===== SOURCE VERIFICATION IMPLEMENTATION =====
// `VerifyRedirectResponse: SourceVerification + BodyDecoding`
// (crates/types-traits/interfaces/src/connector_types.rs), so both supertraits
// must be impl'd or the VerifyRedirectResponse impl above does not compile.
// SourceVerification is emitted here; BodyDecoding already comes from
// template-generation/connector.rs.template - do NOT emit a second one here,
// two impls of the same trait for the same type do not compile.
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::verification::SourceVerification for PeachpaymentsV2<T>
{
}

// ===== PAYOUT TRAIT IMPLEMENTATIONS =====
// Emits payout marker-trait impls and default no-op ConnectorIntegrationV2
// impls for all PayoutXxxV2 flows.
crate::connectors::macros::macro_connector_payout_implementation!(
    connector: PeachpaymentsV2,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize]
);

// ===== FLOW STATUS IMPLEMENTATIONS =====
// Emits marker-trait impls AND stub ConnectorIntegrationV2 impls for every
// flow listed. Each stub's get_url returns
// IntegrationError::connector_flow_not_implemented(...).
crate::connectors::macros::macro_connector_flow_status_impls!(
    connector: PeachpaymentsV2,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    not_implemented: [
        Accept,
        ClientAuthenticationToken,
        CreateConnectorCustomer,
        DefendDispute,
        GetConnectorCustomer,
        MandateRevoke,
        Authenticate,
        Capture,
        IncrementalAuthorization,
        CreateOrder,
        PostAuthenticate,
        PreAuthenticate,
        PaymentMethodToken,
        VoidPC,
        Void,
        VoidPostRefund,
        RepeatPayment,
        ServerAuthenticationToken,
        ServerSessionAuthenticationToken,
        SetupMandate,
        SubmitEvidence
    ],
);
