pub mod transformers;

use std::fmt::Debug;

use common_enums::CurrencyUnit;
use common_utils::{
    crypto::{constant_time_equal, HmacSha512, SignMessage},
    errors::CustomResult,
    events,
    ext_traits::ByteSliceExt,
    types::MinorUnit,
};
use domain_types::{
    connector_flow::{Authorize, PSync, RSync, Refund},
    connector_types::{
        HttpMethod, PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData, PaymentsSyncData,
        RedirectDetailsResponse, RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData,
        RequestDetails, ResponseId,
    },
    errors,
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
    self as peachpayments_s2s, PeachpaymentsS2sPaymentsRequest, PeachpaymentsS2sPaymentsResponse,
    PeachpaymentsS2sPaymentsResponse as PeachpaymentsS2sPSyncResponse,
    PeachpaymentsS2sRefundRequest, PeachpaymentsS2sRefundResponse,
    PeachpaymentsS2sRefundResponse as PeachpaymentsS2sRSyncResponse,
};

use crate::{connectors::macros, types::ResponseRouterData, with_error_response_body};

pub(crate) mod headers {
    pub(crate) const ACCEPT: &str = "Accept";
    pub(crate) const API_KEY: &str = "api-key";
    pub(crate) const CONTENT_TYPE: &str = "Content-Type";
}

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

fn parse_browser_return(
    request: &RequestDetails,
    mode: BrowserReturnMode,
) -> CustomResult<ParsedBrowserReturn, errors::IntegrationError> {
    let pairs = parse_form_pairs(browser_return_payload(request, mode)?)?;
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
        ConnectorSpecificConfig::PeachpaymentsS2s {
            payment_response_hash_key,
            ..
        } => Ok(payment_response_hash_key.peek().as_bytes()),
        _ => Err(errors::IntegrationError::FailedToObtainAuthType {
            context: Default::default(),
        }
        .into()),
    }
}

/// Verifies a signed Peach `return_url` GET query or form-POST body using only
/// `ConnectorSpecificConfig::PeachpaymentsS2s::payment_response_hash_key`.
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
            context: Default::default(),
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
                    "PeachpaymentsS2s PSync requires the original non-empty Peach payment_id"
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
                    "PeachpaymentsS2s RSync requires the initiated non-empty Peach refund_id; merchant references and downstream processor IDs cannot be substituted"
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
    connector_name: PeachpaymentsS2s,
    amount_type: MinorUnit
);

macros::create_all_prerequisites!(
    connector_name: PeachpaymentsS2s,
    generic_type: T,
    api: [
        (
            flow: Authorize,
            request_body: PeachpaymentsS2sPaymentsRequest<T>,
            response_body: PeachpaymentsS2sPaymentsResponse,
            router_data: RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ),
        (
            flow: PSync,
            response_body: PeachpaymentsS2sPSyncResponse,
            router_data: RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ),
        (
            flow: Refund,
            request_body: PeachpaymentsS2sRefundRequest,
            response_body: PeachpaymentsS2sRefundResponse,
            router_data: RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ),
        (
            flow: RSync,
            response_body: PeachpaymentsS2sRSyncResponse,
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
            req.resource_common_data.connectors.peachpayments_s2s.base_url.trim_end_matches('/')
        }

        pub fn connector_base_url_refunds<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, RefundFlowData, Req, Res>,
        ) -> &'a str {
            req.resource_common_data.connectors.peachpayments_s2s.base_url.trim_end_matches('/')
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentAuthorizeV2<T> for PeachpaymentsS2s<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentSyncV2 for PeachpaymentsS2s<T>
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
    connector_types::RefundV2 for PeachpaymentsS2s<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RefundSyncV2 for PeachpaymentsS2s<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: PeachpaymentsS2s,
    curl_request: Json(PeachpaymentsS2sPaymentsRequest),
    curl_response: PeachpaymentsS2sPaymentsResponse,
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
    connector: PeachpaymentsS2s,
    curl_response: PeachpaymentsS2sPSyncResponse,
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
    connector: PeachpaymentsS2s,
    curl_request: Json(PeachpaymentsS2sRefundRequest),
    curl_response: PeachpaymentsS2sRefundResponse,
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
    connector: PeachpaymentsS2s,
    curl_response: PeachpaymentsS2sRSyncResponse,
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
    for PeachpaymentsS2s<T>
{
    fn id(&self) -> &'static str {
        "peachpayments_s2s"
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
        &connectors.peachpayments_s2s.base_url
    }

    fn get_auth_header(
        &self,
        auth_type: &ConnectorSpecificConfig,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
        let auth = peachpayments_s2s::PeachpaymentsS2sAuthType::try_from(auth_type)
            .change_context(errors::IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            })?;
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
        let response: peachpayments_s2s::PeachpaymentsS2sErrorResponse = res
            .response
            .parse_struct("PeachpaymentsS2sErrorResponse")
            .change_context(crate::utils::response_deserialization_fail(
                res.status_code,
                "peachpayments_s2s: error body did not match the documented error shape",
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
    for PeachpaymentsS2s<T>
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
//            connector_types::PaymentAuthorizeV2<T> for PeachpaymentsS2s<T> {}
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
    connector_types::ConnectorServiceTrait<T> for PeachpaymentsS2s<T>
{
}

// ===== BASE (NON-FLOW) TRAIT IMPLEMENTATIONS =====
// These are simple marker traits that are NOT flows and therefore have no arm
// in expand_flow_status_impl!. They must be impl'd manually.
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ValidationTrait for PeachpaymentsS2s<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::webhooks::IncomingWebhook for PeachpaymentsS2s<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::VerifyRedirectResponse for PeachpaymentsS2s<T>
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
                field_name: "PeachpaymentsS2s connector account details",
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
        _connector_feature_data: Option<&hyperswitch_masking::Secret<String>>,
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

        // The framework response deliberately carries no browser status or
        // amount. `source_verified` authenticates this ID separately; callers
        // must correlate it and perform PSync. A signed "CHARGED" browser value
        // must never become an authoritative Charged status here.
        Ok(RedirectDetailsResponse {
            resource_id: Some(ResponseId::ConnectorTransactionId(
                parsed.details.payment_id.clone(),
            )),
            status: None,
            response_money: None,
            connector_response_reference_id: Some(parsed.details.payment_id),
            error_code: None,
            error_message: None,
            error_reason: None,
            raw_connector_response: None,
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
    interfaces::verification::SourceVerification for PeachpaymentsS2s<T>
{
}

// ===== PAYOUT TRAIT IMPLEMENTATIONS =====
// Emits payout marker-trait impls and default no-op ConnectorIntegrationV2
// impls for all PayoutXxxV2 flows.
crate::connectors::macros::macro_connector_payout_implementation!(
    connector: PeachpaymentsS2s,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize]
);

// ===== FLOW STATUS IMPLEMENTATIONS =====
// Emits marker-trait impls AND stub ConnectorIntegrationV2 impls for every
// flow listed. Each stub's get_url returns
// IntegrationError::connector_flow_not_implemented(...).
crate::connectors::macros::macro_connector_flow_status_impls!(
    connector: PeachpaymentsS2s,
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

#[cfg(test)]
mod browser_return_tests {
    #![allow(clippy::expect_used, clippy::indexing_slicing)]

    use std::collections::HashMap;

    use domain_types::payment_method_data::DefaultPCIHolder;
    use hyperswitch_masking::Secret;
    use interfaces::connector_types::VerifyRedirectResponse;

    use super::*;

    // Simplified three-field vector independently computed with raw key
    // `pay_resp`; it is not represented as an upstream-published signature.
    const SIMPLIFIED_INDEPENDENT_GET_QUERY: &str = "payment_id=JusPay_2503051629241224ORD3162&amount=1000&status=CHARGED&signature=1e24a3417c9f0a57bff62900c1a3db63bb7f68c5cbf7537e3616c9d987a531f27879f225b36e0ed520fa0d80c380b8b68a20400951aa57c233c9d73ee919d99e&signature_algorithm=HMAC-SHA512";
    const DUPLICATE_FIELDS_SIGNATURE: &str = "f0b3aa85d95fdcd09b7a29b26abdaac185571aab41b524b33035fe76dec3c6bd5171c6d99731f489dc95ce81a033bb41e2bd0579c9d6e2365072571be1ad4b54";
    // The signature below was independently calculated with Python
    // hmac.new(..., hashlib.sha512) over manual_retry_allowed=false&
    // payment_id=peach_payment_123&payment_intent_client_secret=secret_123&
    // status=processing, using raw key pay_resp.
    const FORM_POST_BODY: &str = "status=processing&payment_id=peach_payment_123&payment_intent_client_secret=secret_123&manual_retry_allowed=false&signature=2fb2e81868f598b9a0297738e68698c11916d08e5d73042fd4209ed36a1b99444d3f46783583f2a6092aad96077995822a26f86a4c2c1f2143d3ab32663f5d32&signature_algorithm=HMAC-SHA512";

    fn config_with_key(key: &str) -> ConnectorSpecificConfig {
        ConnectorSpecificConfig::PeachpaymentsS2s {
            threeds_profile_id: Secret::new("not-an-hmac-key".to_string()),
            no_threeds_profile_id: None,
            publishable_key: Secret::new("also-not-an-hmac-key".to_string()),
            merchant_id: Secret::new("merchant-id".to_string()),
            payment_response_hash_key: Secret::new(key.to_string()),
            api_key: Secret::new("api-key-must-not-be-used".to_string()),
            base_url: None,
        }
    }

    fn config() -> ConnectorSpecificConfig {
        config_with_key("pay_resp")
    }

    fn get_request(query: &str) -> RequestDetails {
        RequestDetails {
            method: HttpMethod::Get,
            uri: None,
            headers: HashMap::new(),
            body: Vec::new(),
            query_params: Some(query.to_string()),
        }
    }

    fn post_request(body: &str) -> RequestDetails {
        RequestDetails {
            method: HttpMethod::Post,
            uri: None,
            headers: HashMap::from([(
                "Content-Type".to_string(),
                "application/x-www-form-urlencoded; charset=UTF-8".to_string(),
            )]),
            body: body.as_bytes().to_vec(),
            query_params: None,
        }
    }

    fn duplicate_fields_query() -> String {
        format!(
            "audit=z&payment_id=peach_payment_123&amount=001000%2E00&audit=a&status=CHARGED&signature={DUPLICATE_FIELDS_SIGNATURE}&signature_algorithm=HMAC-SHA512"
        )
    }

    #[test]
    fn simplified_independent_get_vector_verifies_and_preserves_raw_values() {
        let verified = verify_browser_return(
            &get_request(SIMPLIFIED_INDEPENDENT_GET_QUERY),
            BrowserReturnMode::GetQuery,
            &config(),
        )
        .expect("independently computed simplified signature must verify with tuple sorting");
        assert_eq!(verified.mode, BrowserReturnMode::GetQuery);
        assert_eq!(verified.payment_id, "JusPay_2503051629241224ORD3162");
        assert_eq!(verified.status, "CHARGED");
        assert_eq!(verified.amount.as_deref(), Some("1000"));
        assert_eq!(verified.payment_intent_client_secret, None);
        assert_eq!(verified.manual_retry_allowed, None);
    }

    #[test]
    fn wrong_key_and_tampered_signed_fields_or_algorithms_are_rejected() {
        assert!(verify_browser_return(
            &get_request(SIMPLIFIED_INDEPENDENT_GET_QUERY),
            BrowserReturnMode::GetQuery,
            &config_with_key("wrong-key"),
        )
        .is_err());

        for tampered in [
            SIMPLIFIED_INDEPENDENT_GET_QUERY.replace("amount=1000", "amount=1001"),
            SIMPLIFIED_INDEPENDENT_GET_QUERY.replace("status=CHARGED", "status=FAILED"),
            SIMPLIFIED_INDEPENDENT_GET_QUERY.replace("ORD3162", "ORD3163"),
            SIMPLIFIED_INDEPENDENT_GET_QUERY.replace("HMAC-SHA512", "HMAC-SHA256"),
        ] {
            assert!(
                verify_browser_return(
                    &get_request(&tampered),
                    BrowserReturnMode::GetQuery,
                    &config(),
                )
                .is_err(),
                "tampered return unexpectedly verified"
            );
        }
    }

    #[test]
    fn missing_duplicate_and_noncanonical_signatures_are_rejected() {
        let signature_start = SIMPLIFIED_INDEPENDENT_GET_QUERY
            .find("signature=")
            .expect("fixture has a signature");
        let without_signature = format!(
            "{}signature_algorithm=HMAC-SHA512",
            &SIMPLIFIED_INDEPENDENT_GET_QUERY[..signature_start]
        );
        assert!(verify_browser_return(
            &get_request(&without_signature),
            BrowserReturnMode::GetQuery,
            &config(),
        )
        .is_err());

        for malformed in [
            format!("{SIMPLIFIED_INDEPENDENT_GET_QUERY}&signature=duplicate"),
            format!("{SIMPLIFIED_INDEPENDENT_GET_QUERY}&signature_algorithm=HMAC-SHA512"),
            SIMPLIFIED_INDEPENDENT_GET_QUERY.replace("signature=1e24", "signature=1E24"),
            SIMPLIFIED_INDEPENDENT_GET_QUERY.replace("signature=1e24", "signature=zz24"),
            SIMPLIFIED_INDEPENDENT_GET_QUERY.replace("signature=1e24", "signature=e24"),
        ] {
            assert!(verify_browser_return(
                &get_request(&malformed),
                BrowserReturnMode::GetQuery,
                &config(),
            )
            .is_err());
        }
    }

    #[test]
    fn duplicate_ordinary_fields_sort_by_key_then_value_and_decode_once() {
        let request = get_request(&duplicate_fields_query());
        let verified = verify_browser_return(&request, BrowserReturnMode::GetQuery, &config())
            .expect("independently signed duplicate-field vector");
        assert_eq!(verified.amount.as_deref(), Some("001000.00"));

        // The same decoded pairs in another wire order have the same canonical
        // signing string; no map collision or key-only sorting is permitted.
        let reordered = format!(
            "status=CHARGED&audit=a&signature_algorithm=HMAC-SHA512&amount=001000.00&audit=z&payment_id=peach_payment_123&signature={DUPLICATE_FIELDS_SIGNATURE}"
        );
        assert!(verify_browser_return(
            &get_request(&reordered),
            BrowserReturnMode::GetQuery,
            &config(),
        )
        .is_ok());
    }

    #[test]
    fn form_post_without_amount_verifies_and_trait_uses_body() {
        let request = post_request(FORM_POST_BODY);
        let verified = verify_browser_return(&request, BrowserReturnMode::FormPost, &config())
            .expect("independently signed form POST vector");
        assert_eq!(verified.mode, BrowserReturnMode::FormPost);
        assert_eq!(verified.amount, None);
        assert_eq!(verified.manual_retry_allowed.as_deref(), Some("false"));
        assert_eq!(
            verified.payment_intent_client_secret.as_deref(),
            Some("secret_123")
        );

        let connector = PeachpaymentsS2s::<DefaultPCIHolder>::new();
        assert!(connector
            .verify_redirect_response_source(
                &request,
                Some(ConnectorSourceVerificationSecrets::AuthHeaders(config())),
            )
            .expect("valid form POST trait verification"));
        assert!(!connector
            .verify_redirect_response_source(
                &post_request(&FORM_POST_BODY.replacen("processing", "succeeded", 1)),
                Some(ConnectorSourceVerificationSecrets::AuthHeaders(config())),
            )
            .expect("tampered form POST is unverified"));
    }

    #[test]
    fn redirect_trait_supports_get_and_processing_stays_neutral_for_psync() {
        let connector = PeachpaymentsS2s::<DefaultPCIHolder>::new();
        let request = get_request(&duplicate_fields_query());
        assert!(connector
            .verify_redirect_response_source(
                &request,
                Some(ConnectorSourceVerificationSecrets::AuthHeaders(config())),
            )
            .expect("valid GET trait verification"));

        let processed = connector
            .process_redirect_response(&request, None)
            .expect("parse neutral redirect details");
        assert_eq!(processed.status, None);
        assert!(processed.response_money.is_none());
        assert!(matches!(
            processed.resource_id,
            Some(ResponseId::ConnectorTransactionId(ref id)) if id == "peach_payment_123"
        ));
        // No network call belongs here: the caller must perform PSync after
        // correlating the verified payment_id, despite status=CHARGED above.
    }

    #[test]
    fn malformed_encoding_and_ambiguous_output_fields_fail_closed() {
        for query in [
            "payment_id=%GG&amount=1000&status=CHARGED&signature=00&signature_algorithm=HMAC-SHA512",
            "payment_id=%FF&amount=1000&status=CHARGED&signature=00&signature_algorithm=HMAC-SHA512",
            "payment_id&amount=1000&status=CHARGED&signature=00&signature_algorithm=HMAC-SHA512",
            "payment_id=one&payment_id=two&amount=1000&status=CHARGED&signature=00&signature_algorithm=HMAC-SHA512",
            "payment_id=one&&amount=1000&status=CHARGED&signature=00&signature_algorithm=HMAC-SHA512",
        ] {
            assert!(verify_browser_return(
                &get_request(query),
                BrowserReturnMode::GetQuery,
                &config(),
            )
            .is_err());
        }

        let mut wrong_content_type = post_request(FORM_POST_BODY);
        wrong_content_type
            .headers
            .insert("content-type".to_string(), "application/json".to_string());
        assert!(
            verify_browser_return(&wrong_content_type, BrowserReturnMode::FormPost, &config(),)
                .is_err()
        );
    }

    #[test]
    fn combined_secrets_without_caller_secret_verify_and_reject_tampering() {
        let connector = PeachpaymentsS2s::<DefaultPCIHolder>::new();
        let secrets = || {
            Some(
                ConnectorSourceVerificationSecrets::AuthWithRedirectResponseSecret {
                    auth_headers: config(),
                    redirect_response_secret: None,
                },
            )
        };

        assert!(connector
            .verify_redirect_response_source(&post_request(FORM_POST_BODY), secrets())
            .expect("valid combined-secret verification"));
        assert!(!connector
            .verify_redirect_response_source(
                &post_request(&FORM_POST_BODY.replacen("processing", "succeeded", 1)),
                secrets(),
            )
            .expect("tampered combined-secret verification"));
    }

    #[test]
    fn combined_secrets_ignore_wrong_caller_secret_and_use_configured_hash_key() {
        let connector = PeachpaymentsS2s::<DefaultPCIHolder>::new();
        let secrets = Some(
            ConnectorSourceVerificationSecrets::AuthWithRedirectResponseSecret {
                auth_headers: config(),
                redirect_response_secret: Some(
                    domain_types::connector_types::ConnectorRedirectResponseSecrets {
                        secret: b"deliberately-wrong-caller-secret".to_vec(),
                        additional_secret: None,
                    },
                ),
            },
        );

        assert!(connector
            .verify_redirect_response_source(&post_request(FORM_POST_BODY), secrets)
            .expect("configured hash key must override the caller-supplied secret"));
    }

    #[test]
    fn trait_requires_configured_hash_key_not_caller_supplied_secret_bytes() {
        let request = post_request(FORM_POST_BODY);
        let connector = PeachpaymentsS2s::<DefaultPCIHolder>::new();
        let result = connector.verify_redirect_response_source(
            &request,
            Some(ConnectorSourceVerificationSecrets::RedirectResponseSecret(
                domain_types::connector_types::ConnectorRedirectResponseSecrets {
                    secret: b"pay_resp".to_vec(),
                    additional_secret: None,
                },
            )),
        );
        assert!(result.is_err());
        assert!(connector
            .verify_redirect_response_source(&request, None)
            .is_err());
    }

    fn non2xx_response(body: &str) -> Response {
        Response {
            headers: None,
            response: body.as_bytes().to_vec().into(),
            status_code: 400,
        }
    }

    #[test]
    fn non2xx_error_response_propagates_nested_gateway_fields_exactly() {
        let connector = PeachpaymentsS2s::<DefaultPCIHolder>::new();
        let message = "This Payment could not be refund because it has a status of requires_customer_action. The expected state is succeeded, partially_captured";
        let error = connector
            .build_error_response(
                non2xx_response(&format!(
                    r#"{{"error":{{"type":"invalid_request","message":"{message}","code":"IR_14"}}}}"#
                )),
                None,
                &config(),
            )
            .expect("documented non-2xx error body must deserialize");

        assert_eq!(error.status_code, 400);
        assert_eq!(error.code, "IR_14");
        assert_eq!(error.message, message);
        assert_eq!(error.reason.as_deref(), Some("invalid_request"));
        assert!(error
            .typed_connector_response
            .as_deref()
            .is_some_and(|body| body.contains("IR_14")));
    }

    #[test]
    fn non2xx_error_response_rejects_missing_required_fields_without_fallbacks() {
        let connector = PeachpaymentsS2s::<DefaultPCIHolder>::new();
        for body in [
            r#"{"error":{"message":"amount is invalid","code":"PEACH_AMOUNT_001"}}"#,
            r#"{"error":{"type":"invalid_request","code":"PEACH_AMOUNT_001"}}"#,
            r#"{"error":{"type":"invalid_request","message":"amount is invalid"}}"#,
            r#"{"error":{"type":"invalid_request","message":"amount is invalid","code":null}}"#,
        ] {
            assert!(
                connector
                    .build_error_response(non2xx_response(body), None, &config())
                    .is_err(),
                "malformed mandatory error field must be rejected: {body}"
            );
        }
    }
}
