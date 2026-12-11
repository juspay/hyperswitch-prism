//! Amex GCAG XML connector. HTTPS `POST` to a single path, `Content-Type:
//! text/plain`, body `AuthorizationRequestParam=<xml>`; TLS-server-cert auth
//! only (identity is carried by the GCAG headers + `<MerId>`). Message type is
//! selected by `<MsgTypId>`. Flows: Authorize `1100`, Capture `1220`, Void
//! `1420`, Refund as credit-auth `1100`/`200000`.

pub mod transformers;

use std::fmt::Debug;

use common_enums::CurrencyUnit;
use common_utils::{
    consts::NO_ERROR_CODE,
    errors::CustomResult,
    events,
    ext_traits::{deserialize_xml_to_struct, XmlExt},
    request::{ConnectorRequestData, Method, RequestContent},
};
use domain_types::{
    connector_flow::{Authorize, Capture, Refund, Void},
    connector_types::{
        PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData, PaymentsCaptureData,
        PaymentsResponseData, RefundFlowData, RefundsData, RefundsResponseData,
    },
    errors::{ConnectorError, IntegrationError},
    payment_method_data::PaymentMethodDataTypes,
    router_data::{ConnectorSpecificConfig, ErrorResponse},
    router_data_v2::RouterDataV2,
    router_response_types::Response,
    types::Connectors,
};
use error_stack::ResultExt;
use hyperswitch_masking::Maskable;
use interfaces::{
    api::ConnectorCommon,
    connector_integration_v2::ConnectorIntegrationV2,
    connector_types::{
        ConnectorServiceTrait, PaymentAuthorizeV2, PaymentCapture, PaymentVoidV2, RefundV2,
        ValidationTrait, VerifyRedirectResponse,
    },
    decode::BodyDecoding,
};
use serde::Serialize;
use transformers as amex;

use crate::{
    connectors::macros, finalize_connector_response, types::ResponseRouterData, utils,
    with_response_body,
};

const CARD_AUTH_PATH: &str = "/IPPayments/inter/CardAuthorization.do";
const REQUEST_PARAM: &str = "AuthorizationRequestParam";

pub(crate) mod headers {
    pub(crate) const CONTENT_TYPE: &str = "Content-Type";
    pub(crate) const ACCEPT: &str = "Accept";
    pub(crate) const ACCEPT_LANGUAGE: &str = "Accept-Language";
    pub(crate) const CACHE_CONTROL: &str = "Cache-Control";
    pub(crate) const CONNECTION: &str = "Connection";
    pub(crate) const USER_AGENT: &str = "User-Agent";
    pub(crate) const ORIGIN: &str = "origin";
    pub(crate) const COUNTRY: &str = "country";
    pub(crate) const REGION: &str = "region";
    pub(crate) const MESSAGE: &str = "message";
    pub(crate) const MERCH_NBR: &str = "MerchNbr";
    pub(crate) const RT_IND: &str = "RtInd";
}

#[derive(Debug, Clone)]
pub struct Amex<T: PaymentMethodDataTypes> {
    payment_method_type: std::marker::PhantomData<T>,
}

impl<T: PaymentMethodDataTypes> Amex<T> {
    pub const fn new() -> &'static Self {
        &Self {
            payment_method_type: std::marker::PhantomData,
        }
    }
}

// =============================================================================
// TRANSPORT HELPERS
// =============================================================================

fn build_url(base_url: &str) -> String {
    format!("{}{}", base_url.trim_end_matches('/'), CARD_AUTH_PATH)
}

/// GCAG HTTP header set. `Host` is set by the client from the URL.
fn gcag_headers(auth: &amex::AmexAuthType, content_type: &str) -> Vec<(String, Maskable<String>)> {
    vec![
        (
            headers::CONTENT_TYPE.to_string(),
            content_type.to_string().into(),
        ),
        (headers::ACCEPT.to_string(), "*/*".to_string().into()),
        (
            headers::ACCEPT_LANGUAGE.to_string(),
            "en-us".to_string().into(),
        ),
        (
            headers::CACHE_CONTROL.to_string(),
            "no-cache".to_string().into(),
        ),
        (
            headers::CONNECTION.to_string(),
            "Keep-Alive".to_string().into(),
        ),
        (
            headers::USER_AGENT.to_string(),
            "Hyperswitch-UCS/1.0".to_string().into(),
        ),
        (headers::ORIGIN.to_string(), auth.origin.clone().into()),
        (headers::COUNTRY.to_string(), auth.country.clone().into()),
        (headers::REGION.to_string(), auth.region.clone().into()),
        (headers::MESSAGE.to_string(), "XML GCAG".to_string().into()),
        (
            headers::MERCH_NBR.to_string(),
            auth.merchant_id.clone().into(),
        ),
        (
            headers::RT_IND.to_string(),
            auth.routing_indicator.clone().into(),
        ),
    ]
}

/// Serialize to `<CardTransaction>` XML wrapped in the `AuthorizationRequestParam=`
/// body parameter as raw (un-encoded) bytes.
fn build_request_body<R: Serialize>(
    request: &R,
) -> CustomResult<Option<ConnectorRequestData>, IntegrationError> {
    let xml = utils::serialize_to_xml_string_with_root("CardTransaction", request)?;
    let body = format!("{REQUEST_PARAM}={xml}");
    let typed = events::MaskedSerdeValue::from_masked_optional(request, "typed_connector_request");
    Ok(Some(ConnectorRequestData::new(
        RequestContent::RawBytes(body.into_bytes()),
        typed,
    )))
}

/// Extract the XML from the response body (defensively unwrapping a JSON-quoted string).
fn response_xml(bytes: &[u8], status_code: u16) -> CustomResult<String, ConnectorError> {
    let text = std::str::from_utf8(bytes)
        .change_context(utils::response_deserialization_fail(
            status_code,
            "amex: response body was not valid UTF-8",
        ))?
        .trim();
    let xml = if text.starts_with('"') {
        serde_json::from_str::<String>(text).change_context(
            utils::response_deserialization_fail(
                status_code,
                "amex: failed to unwrap JSON-wrapped XML response",
            ),
        )?
    } else {
        text.to_string()
    };
    Ok(xml)
}

// =============================================================================
// CONNECTOR COMMON IMPLEMENTATION
// =============================================================================
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> ConnectorCommon
    for Amex<T>
{
    fn id(&self) -> &'static str {
        "amex"
    }

    fn get_currency_unit(&self) -> CurrencyUnit {
        CurrencyUnit::Minor
    }

    fn common_get_content_type(&self) -> &'static str {
        // `text/plain` per the spec; confirm vs `text/xml` at certification.
        "text/plain"
    }

    fn base_url<'a>(&self, connectors: &'a Connectors) -> &'a str {
        connectors.amex.base_url.as_ref()
    }

    fn build_error_response(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        _connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, ConnectorError> {
        let body = std::str::from_utf8(&res.response)
            .unwrap_or_default()
            .trim()
            .to_string();

        // A decline comes back as a well-formed `<CardTransaction>` with a
        // non-approved `TransActCd`.
        if let Ok(response) = body
            .as_str()
            .parse_xml::<amex::AmexCardTransactionResponse>()
        {
            with_response_body!(event_builder, response);
            let typed =
                macros::serialize_typed_connector_payload(&response, "typed_connector_response");
            let message = amex::action_code_message(&response.trans_act_cd).to_string();
            return Ok(ErrorResponse {
                status_code: res.status_code,
                code: response.trans_act_cd.clone(),
                message: message.clone(),
                reason: Some(message),
                connector_transaction_id: response.trans_id.clone(),
                // Shared across every flow — never force a terminal status here.
                attempt_status: None,
                typed_connector_response: typed,
                ..Default::default()
            });
        }

        // A blank body = format rejection (our serialization is wrong), not a decline.
        let message = if body.is_empty() {
            "amex: blank response body — request not recognised (format rejection)".to_string()
        } else {
            body
        };
        Ok(ErrorResponse {
            status_code: res.status_code,
            code: NO_ERROR_CODE.to_string(),
            message: message.clone(),
            reason: Some(message),
            attempt_status: None,
            ..Default::default()
        })
    }
}

// =============================================================================
// BODY DECODING IMPLEMENTATION
// =============================================================================
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> BodyDecoding
    for Amex<T>
{
}

// =============================================================================
// FLOW MARKER TRAIT IMPLEMENTATIONS
// =============================================================================
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> PaymentAuthorizeV2<T>
    for Amex<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> PaymentCapture
    for Amex<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> PaymentVoidV2
    for Amex<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> RefundV2 for Amex<T> {}

// =============================================================================
// FLOW: AUTHORIZE (1100 -> 1110)
// =============================================================================
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    ConnectorIntegrationV2<
        Authorize,
        PaymentFlowData,
        PaymentsAuthorizeData<T>,
        PaymentsResponseData,
    > for Amex<T>
{
    fn get_headers(
        &self,
        req: &RouterDataV2<
            Authorize,
            PaymentFlowData,
            PaymentsAuthorizeData<T>,
            PaymentsResponseData,
        >,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
        let auth = amex::AmexAuthType::try_from(&req.connector_config)?;
        Ok(gcag_headers(&auth, self.common_get_content_type()))
    }

    fn get_content_type(&self) -> &'static str {
        self.common_get_content_type()
    }

    fn get_http_method(&self) -> Method {
        Method::Post
    }

    fn get_url(
        &self,
        req: &RouterDataV2<
            Authorize,
            PaymentFlowData,
            PaymentsAuthorizeData<T>,
            PaymentsResponseData,
        >,
    ) -> CustomResult<String, IntegrationError> {
        Ok(build_url(
            req.resource_common_data.connectors.amex.base_url.as_ref(),
        ))
    }

    fn get_request_body(
        &self,
        req: &RouterDataV2<
            Authorize,
            PaymentFlowData,
            PaymentsAuthorizeData<T>,
            PaymentsResponseData,
        >,
    ) -> CustomResult<Option<ConnectorRequestData>, IntegrationError> {
        let request = amex::AmexCreditAuthRequest::try_from(req)?;
        build_request_body(&request)
    }

    fn handle_response_v2(
        &self,
        data: &RouterDataV2<
            Authorize,
            PaymentFlowData,
            PaymentsAuthorizeData<T>,
            PaymentsResponseData,
        >,
        event_builder: Option<&mut events::Event>,
        res: Response,
    ) -> CustomResult<
        RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ConnectorError,
    > {
        let xml = response_xml(&res.response, res.status_code)?;
        let response: amex::AmexCardTransactionResponse =
            deserialize_xml_to_struct(&xml).change_context(
                utils::response_handling_fail_for_connector(res.status_code, "amex"),
            )?;
        finalize_connector_response!(event_builder, response, data, res.status_code)
    }

    fn get_error_response_v2(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, ConnectorError> {
        self.build_error_response(res, event_builder, connector_config)
    }
}

// =============================================================================
// FLOW: CAPTURE (1220 -> 1230)
// =============================================================================
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    ConnectorIntegrationV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
    for Amex<T>
{
    fn get_headers(
        &self,
        req: &RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
        let auth = amex::AmexAuthType::try_from(&req.connector_config)?;
        Ok(gcag_headers(&auth, self.common_get_content_type()))
    }

    fn get_content_type(&self) -> &'static str {
        self.common_get_content_type()
    }

    fn get_http_method(&self) -> Method {
        Method::Post
    }

    fn get_url(
        &self,
        req: &RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
    ) -> CustomResult<String, IntegrationError> {
        Ok(build_url(
            req.resource_common_data.connectors.amex.base_url.as_ref(),
        ))
    }

    fn get_request_body(
        &self,
        req: &RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
    ) -> CustomResult<Option<ConnectorRequestData>, IntegrationError> {
        let request = amex::AmexAdjustmentRequest::try_from(req)?;
        build_request_body(&request)
    }

    fn handle_response_v2(
        &self,
        data: &RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
        event_builder: Option<&mut events::Event>,
        res: Response,
    ) -> CustomResult<
        RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
        ConnectorError,
    > {
        let xml = response_xml(&res.response, res.status_code)?;
        let response: amex::AmexCardTransactionResponse =
            deserialize_xml_to_struct(&xml).change_context(
                utils::response_handling_fail_for_connector(res.status_code, "amex"),
            )?;
        finalize_connector_response!(event_builder, response, data, res.status_code)
    }

    fn get_error_response_v2(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, ConnectorError> {
        self.build_error_response(res, event_builder, connector_config)
    }
}

// =============================================================================
// FLOW: VOID / REVERSAL (1420 -> 1430)
// =============================================================================
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    ConnectorIntegrationV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
    for Amex<T>
{
    fn get_headers(
        &self,
        req: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
        let auth = amex::AmexAuthType::try_from(&req.connector_config)?;
        Ok(gcag_headers(&auth, self.common_get_content_type()))
    }

    fn get_content_type(&self) -> &'static str {
        self.common_get_content_type()
    }

    fn get_http_method(&self) -> Method {
        Method::Post
    }

    fn get_url(
        &self,
        req: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
    ) -> CustomResult<String, IntegrationError> {
        Ok(build_url(
            req.resource_common_data.connectors.amex.base_url.as_ref(),
        ))
    }

    fn get_request_body(
        &self,
        req: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
    ) -> CustomResult<Option<ConnectorRequestData>, IntegrationError> {
        let request = amex::AmexReversalRequest::try_from(req)?;
        build_request_body(&request)
    }

    fn handle_response_v2(
        &self,
        data: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
        event_builder: Option<&mut events::Event>,
        res: Response,
    ) -> CustomResult<
        RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
        ConnectorError,
    > {
        let xml = response_xml(&res.response, res.status_code)?;
        let response: amex::AmexCardTransactionResponse =
            deserialize_xml_to_struct(&xml).change_context(
                utils::response_handling_fail_for_connector(res.status_code, "amex"),
            )?;
        finalize_connector_response!(event_builder, response, data, res.status_code)
    }

    fn get_error_response_v2(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, ConnectorError> {
        self.build_error_response(res, event_builder, connector_config)
    }
}

// =============================================================================
// FLOW: REFUND (credit authorization, 1100 / 200000 -> 1110)
// =============================================================================
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    ConnectorIntegrationV2<Refund, RefundFlowData, RefundsData, RefundsResponseData> for Amex<T>
{
    fn get_headers(
        &self,
        req: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
        let auth = amex::AmexAuthType::try_from(&req.connector_config)?;
        Ok(gcag_headers(&auth, self.common_get_content_type()))
    }

    fn get_content_type(&self) -> &'static str {
        self.common_get_content_type()
    }

    fn get_http_method(&self) -> Method {
        Method::Post
    }

    fn get_url(
        &self,
        req: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
    ) -> CustomResult<String, IntegrationError> {
        Ok(build_url(
            req.resource_common_data.connectors.amex.base_url.as_ref(),
        ))
    }

    fn get_request_body(
        &self,
        req: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
    ) -> CustomResult<Option<ConnectorRequestData>, IntegrationError> {
        let request = amex::AmexCreditAuthRequest::try_from(req)?;
        build_request_body(&request)
    }

    fn handle_response_v2(
        &self,
        data: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        event_builder: Option<&mut events::Event>,
        res: Response,
    ) -> CustomResult<
        RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ConnectorError,
    > {
        let xml = response_xml(&res.response, res.status_code)?;
        let response: amex::AmexCardTransactionResponse =
            deserialize_xml_to_struct(&xml).change_context(
                utils::response_handling_fail_for_connector(res.status_code, "amex"),
            )?;
        finalize_connector_response!(event_builder, response, data, res.status_code)
    }

    fn get_error_response_v2(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, ConnectorError> {
        self.build_error_response(res, event_builder, connector_config)
    }
}

// =============================================================================
// CONNECTOR SERVICE TRAIT + BASE (NON-FLOW) TRAIT IMPLEMENTATIONS
// =============================================================================
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> ConnectorServiceTrait<T>
    for Amex<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> ValidationTrait
    for Amex<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::webhooks::IncomingWebhook for Amex<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> VerifyRedirectResponse
    for Amex<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::verification::SourceVerification for Amex<T>
{
}

// ===== PAYOUT TRAIT IMPLEMENTATIONS =====
crate::connectors::macros::macro_connector_payout_implementation!(
    connector: Amex,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize]
);

// Stub impls for the not-yet-implemented flows. The four implemented above must
// NOT be listed here (that would emit a duplicate impl -> E0119).
crate::connectors::macros::macro_connector_flow_status_impls!(
    connector: Amex,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    not_implemented: [
        Accept,
        ClientAuthenticationToken,
        CreateConnectorCustomer,
        DefendDispute,
        GetConnectorCustomer,
        GetPaymentMethodAccountDetails,
        MandateRevoke,
        Authenticate,
        IncrementalAuthorization,
        CreateOrder,
        PostAuthenticate,
        PreAuthenticate,
        PSync,
        PaymentMethodToken,
        VoidPC,
        RSync,
        VoidPostRefund,
        RepeatPayment,
        ServerAuthenticationToken,
        ServerSessionAuthenticationToken,
        SetupMandate,
        SubmitEvidence
    ],
);
