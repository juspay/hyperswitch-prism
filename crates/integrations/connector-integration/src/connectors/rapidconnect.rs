#[cfg(test)]
mod flow_test;
mod requests;
mod responses;
mod test;
pub mod transformers;

use std::fmt::Debug;

use common_enums::{AttemptStatus, CurrencyUnit, RefundStatus};
use common_utils::{errors::CustomResult, events};
use domain_types::{
    connector_flow::{
        Authorize, Capture, IncrementalAuthorization, Refund, RepeatPayment, SetupMandate, Void,
        VoidPC,
    },
    connector_types::{
        PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData, PaymentsCancelPostCaptureData,
        PaymentsCaptureData, PaymentsIncrementalAuthorizationData, PaymentsResponseData,
        RefundFlowData, RefundsData, RefundsResponseData, RepeatPaymentData,
        SetupMandateRequestData,
    },
    errors,
    payment_method_data::PaymentMethodDataTypes,
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_response_types::Response,
    types::Connectors,
};
use error_stack::ResultExt;
use hyperswitch_masking::Maskable;
use interfaces::{
    api::ConnectorCommon, connector_integration_v2::ConnectorIntegrationV2, connector_types,
    decode::BodyDecoding,
};
use serde::Serialize;
use transformers::{
    self as rapidconnect, RapidconnectAuthorizeRequest, RapidconnectAuthorizeResponse,
    RapidconnectCaptureRequest, RapidconnectCaptureResponse,
    RapidconnectIncrementalAuthorizationRequest, RapidconnectIncrementalAuthorizationResponse,
    RapidconnectRefundRequest, RapidconnectRefundResponse, RapidconnectRepeatPaymentRequest,
    RapidconnectRepeatPaymentResponse, RapidconnectSetupMandateRequest,
    RapidconnectSetupMandateResponse, RapidconnectVoidPostCaptureRequest,
    RapidconnectVoidPostCaptureResponse, RapidconnectVoidRequest, RapidconnectVoidResponse,
};

use super::macros::{self, GetSoapXml};
use crate::{types::ResponseRouterData, with_error_response_body};

const CONTENT_TYPE_XML: &str = "text/xml";
// Datawire requires "<application> v<version>".
const USER_AGENT: &str = concat!("Prism v", env!("CARGO_PKG_VERSION"));

pub(crate) mod headers {
    pub(crate) const CONTENT_TYPE: &str = "Content-Type";
    pub(crate) const USER_AGENT: &str = "User-Agent";
}

// UMF 1.1.5: amounts are minor units with implied decimals (USD 12034 = 120.34).
macros::create_amount_converter_wrapper!(connector_name: Rapidconnect, amount_type: StringMinorUnit);

macros::create_all_prerequisites!(
    connector_name: Rapidconnect,
    generic_type: T,
    api: [
        (
            flow: Authorize,
            request_body: RapidconnectAuthorizeRequest,
            response_body: RapidconnectAuthorizeResponse,
            response_format: xml,
            router_data: RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ),
        (
            flow: Capture,
            request_body: RapidconnectCaptureRequest,
            response_body: RapidconnectCaptureResponse,
            response_format: xml,
            router_data: RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
        ),
        (
            flow: Void,
            request_body: RapidconnectVoidRequest,
            response_body: RapidconnectVoidResponse,
            response_format: xml,
            router_data: RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
        ),
        (
            flow: VoidPC,
            request_body: RapidconnectVoidPostCaptureRequest,
            response_body: RapidconnectVoidPostCaptureResponse,
            response_format: xml,
            router_data: RouterDataV2<VoidPC, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>,
        ),
        (
            flow: SetupMandate,
            request_body: RapidconnectSetupMandateRequest,
            response_body: RapidconnectSetupMandateResponse,
            response_format: xml,
            router_data: RouterDataV2<SetupMandate, PaymentFlowData, SetupMandateRequestData<T>, PaymentsResponseData>,
        ),
        (
            flow: Refund,
            request_body: RapidconnectRefundRequest,
            response_body: RapidconnectRefundResponse,
            response_format: xml,
            router_data: RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ),
        (
            flow: RepeatPayment,
            request_body: RapidconnectRepeatPaymentRequest,
            response_body: RapidconnectRepeatPaymentResponse,
            response_format: xml,
            router_data: RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>,
        ),
        (
            flow: IncrementalAuthorization,
            request_body: RapidconnectIncrementalAuthorizationRequest,
            response_body: RapidconnectIncrementalAuthorizationResponse,
            response_format: xml,
            router_data: RouterDataV2<IncrementalAuthorization, PaymentFlowData, PaymentsIncrementalAuthorizationData, PaymentsResponseData>,
        )
    ],
    amount_converters: [],
    member_functions: {
        pub fn connector_base_url_payments<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, PaymentFlowData, Req, Res>,
        ) -> &'a str {
            &req.resource_common_data.connectors.rapidconnect.base_url
        }

        pub fn connector_base_url_refunds<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, RefundFlowData, Req, Res>,
        ) -> &'a str {
            &req.resource_common_data.connectors.rapidconnect.base_url
        }
    }
);

impl GetSoapXml for RapidconnectAuthorizeRequest {
    fn to_soap_xml(&self) -> String {
        self.xml()
    }
}

impl GetSoapXml for RapidconnectCaptureRequest {
    fn to_soap_xml(&self) -> String {
        self.xml()
    }
}

impl GetSoapXml for RapidconnectSetupMandateRequest {
    fn to_soap_xml(&self) -> String {
        self.xml()
    }
}

impl GetSoapXml for RapidconnectRepeatPaymentRequest {
    fn to_soap_xml(&self) -> String {
        self.xml()
    }
}

impl GetSoapXml for RapidconnectIncrementalAuthorizationRequest {
    fn to_soap_xml(&self) -> String {
        self.xml()
    }
}

impl GetSoapXml for RapidconnectRefundRequest {
    fn to_soap_xml(&self) -> String {
        self.xml()
    }
}

impl GetSoapXml for RapidconnectVoidRequest {
    fn to_soap_xml(&self) -> String {
        self.0.xml()
    }
}

impl GetSoapXml for RapidconnectVoidPostCaptureRequest {
    fn to_soap_xml(&self) -> String {
        self.0.xml()
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> Rapidconnect<T> {
    /// HTTP 4xx from Datawire: the request was refused; `status` is the flow's failed status.
    fn http_error_response(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        status: FlowStatus,
    ) -> CustomResult<ErrorResponse, errors::ConnectorError> {
        // The body is not read: Rapid Connect data only arrives on a 2xx.
        let response = rapidconnect::RapidconnectHttpError {
            http_status: res.status_code,
        };
        with_error_response_body!(event_builder, response);
        Ok(ErrorResponse {
            status_code: res.status_code,
            code: res.status_code.to_string(),
            message: format!("Datawire returned HTTP {}", res.status_code),
            reason: None,
            attempt_status: Some(status),
            typed_connector_response: macros::serialize_typed_connector_payload(
                &response,
                "typed_connector_response",
            ),
            ..Default::default()
        })
    }

    fn xml_headers(&self) -> Vec<(String, Maskable<String>)> {
        vec![
            (
                headers::CONTENT_TYPE.to_string(),
                CONTENT_TYPE_XML.to_string().into(),
            ),
            (
                headers::USER_AGENT.to_string(),
                USER_AGENT.to_string().into(),
            ),
        ]
    }
}

// =============================================================================
// CONNECTOR COMMON IMPLEMENTATION
// =============================================================================
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> ConnectorCommon
    for Rapidconnect<T>
{
    fn id(&self) -> &'static str {
        "rapidconnect"
    }

    fn get_currency_unit(&self) -> CurrencyUnit {
        CurrencyUnit::Minor
    }

    fn common_get_content_type(&self) -> &'static str {
        CONTENT_TYPE_XML
    }

    fn base_url<'a>(&self, connectors: &'a Connectors) -> &'a str {
        connectors.rapidconnect.base_url.as_ref()
    }

    fn get_auth_header(
        &self,
        auth_type: &ConnectorSpecificConfig,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
        // Datawire carries the credentials in the request envelope, so only validate them here
        rapidconnect::RapidconnectAuthType::try_from(auth_type).change_context(
            errors::IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            },
        )?;
        Ok(vec![])
    }

    /// HTTP 4xx from Datawire: the request was refused, so the payment failed.
    fn build_error_response(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        _connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, errors::ConnectorError> {
        self.http_error_response(
            res,
            event_builder,
            FlowStatus::Payment(AttemptStatus::Failure),
        )
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentAuthorizeV2<T> for Rapidconnect<T>
{
}

// =============================================================================
// AUTHORIZE FLOW: Sale (automatic capture) or Authorization (manual capture)
// =============================================================================
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Rapidconnect,
    curl_request: SoapXml(RapidconnectAuthorizeRequest),
    curl_response: RapidconnectAuthorizeResponse,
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
            _req: &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            Ok(self.xml_headers())
        }

        fn get_url(
            &self,
            req: &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            // Datawire has one endpoint; the payload says what to do.
            Ok(self.connector_base_url_payments(req).to_string())
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentCapture for Rapidconnect<T>
{
}

// =============================================================================
// CAPTURE FLOW: Completion of an Authorization
// =============================================================================
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type],
    connector: Rapidconnect,
    curl_request: SoapXml(RapidconnectCaptureRequest),
    curl_response: RapidconnectCaptureResponse,
    flow_name: Capture,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsCaptureData,
    flow_response: PaymentsResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            _req: &RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            Ok(self.xml_headers())
        }

        fn get_url(
            &self,
            req: &RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            Ok(self.connector_base_url_payments(req).to_string())
        }

        // HTTP 4xx means the capture failed.
        fn get_error_response_v2(
            &self,
            res: Response,
            event_builder: Option<&mut events::Event>,
            _connector_config: &ConnectorSpecificConfig,
        ) -> CustomResult<ErrorResponse, errors::ConnectorError> {
            self.http_error_response(res, event_builder, FlowStatus::Payment(AttemptStatus::CaptureFailed))
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentVoidV2 for Rapidconnect<T>
{
}

// =============================================================================
// VOID FLOW: Void/Full Reversal of an Authorization
// =============================================================================
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type],
    connector: Rapidconnect,
    curl_request: SoapXml(RapidconnectVoidRequest),
    curl_response: RapidconnectVoidResponse,
    flow_name: Void,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentVoidData,
    flow_response: PaymentsResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            _req: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            Ok(self.xml_headers())
        }

        fn get_url(
            &self,
            req: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            Ok(self.connector_base_url_payments(req).to_string())
        }

        // HTTP 4xx means the void failed.
        fn get_error_response_v2(
            &self,
            res: Response,
            event_builder: Option<&mut events::Event>,
            _connector_config: &ConnectorSpecificConfig,
        ) -> CustomResult<ErrorResponse, errors::ConnectorError> {
            self.http_error_response(res, event_builder, FlowStatus::Payment(AttemptStatus::VoidFailed))
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentVoidPostCaptureV2 for Rapidconnect<T>
{
}

// =============================================================================
// VOID POST CAPTURE FLOW: Void/Full Reversal of a Sale or a Completion
// =============================================================================
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type],
    connector: Rapidconnect,
    curl_request: SoapXml(RapidconnectVoidPostCaptureRequest),
    curl_response: RapidconnectVoidPostCaptureResponse,
    flow_name: VoidPC,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsCancelPostCaptureData,
    flow_response: PaymentsResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            _req: &RouterDataV2<VoidPC, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            Ok(self.xml_headers())
        }

        fn get_url(
            &self,
            req: &RouterDataV2<VoidPC, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            Ok(self.connector_base_url_payments(req).to_string())
        }

        // HTTP 4xx means the void failed; Prism reports it as post_capture_void_status Failed.
        fn get_error_response_v2(
            &self,
            res: Response,
            event_builder: Option<&mut events::Event>,
            _connector_config: &ConnectorSpecificConfig,
        ) -> CustomResult<ErrorResponse, errors::ConnectorError> {
            self.http_error_response(res, event_builder, FlowStatus::Payment(AttemptStatus::VoidFailed))
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::SetupMandateV2<T> for Rapidconnect<T>
{
}

// =============================================================================
// SETUP MANDATE FLOW: $0 Verification that creates the mandate
// =============================================================================
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type],
    connector: Rapidconnect,
    curl_request: SoapXml(RapidconnectSetupMandateRequest),
    curl_response: RapidconnectSetupMandateResponse,
    flow_name: SetupMandate,
    resource_common_data: PaymentFlowData,
    flow_request: SetupMandateRequestData<T>,
    flow_response: PaymentsResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            _req: &RouterDataV2<SetupMandate, PaymentFlowData, SetupMandateRequestData<T>, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            Ok(self.xml_headers())
        }

        fn get_url(
            &self,
            req: &RouterDataV2<SetupMandate, PaymentFlowData, SetupMandateRequestData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            Ok(self.connector_base_url_payments(req).to_string())
        }

        fn get_error_response_v2(
            &self,
            res: Response,
            event_builder: Option<&mut events::Event>,
            _connector_config: &ConnectorSpecificConfig,
        ) -> CustomResult<ErrorResponse, errors::ConnectorError> {
            self.http_error_response(res, event_builder, FlowStatus::Payment(AttemptStatus::Failure))
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RefundV2 for Rapidconnect<T>
{
}

// =============================================================================
// REFUND FLOW: standalone online credit
// =============================================================================
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type],
    connector: Rapidconnect,
    curl_request: SoapXml(RapidconnectRefundRequest),
    curl_response: RapidconnectRefundResponse,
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
            _req: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            Ok(self.xml_headers())
        }

        fn get_url(
            &self,
            req: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            Ok(self.connector_base_url_refunds(req).to_string())
        }

        // HTTP 4xx means the refund failed.
        fn get_error_response_v2(
            &self,
            res: Response,
            event_builder: Option<&mut events::Event>,
            _connector_config: &ConnectorSpecificConfig,
        ) -> CustomResult<ErrorResponse, errors::ConnectorError> {
            self.http_error_response(res, event_builder, FlowStatus::Refund(RefundStatus::Failure))
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RepeatPaymentV2<T> for Rapidconnect<T>
{
}

// =============================================================================
// REPEAT PAYMENT FLOW: merchant-initiated Sale or Authorization on the NTID
// =============================================================================
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type],
    connector: Rapidconnect,
    curl_request: SoapXml(RapidconnectRepeatPaymentRequest),
    curl_response: RapidconnectRepeatPaymentResponse,
    flow_name: RepeatPayment,
    resource_common_data: PaymentFlowData,
    flow_request: RepeatPaymentData<T>,
    flow_response: PaymentsResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            _req: &RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            Ok(self.xml_headers())
        }

        fn get_url(
            &self,
            req: &RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            Ok(self.connector_base_url_payments(req).to_string())
        }

        fn get_error_response_v2(
            &self,
            res: Response,
            event_builder: Option<&mut events::Event>,
            _connector_config: &ConnectorSpecificConfig,
        ) -> CustomResult<ErrorResponse, errors::ConnectorError> {
            self.http_error_response(res, event_builder, FlowStatus::Payment(AttemptStatus::Failure))
        }
    }
);

// =============================================================================
// BODY DECODING IMPLEMENTATION
// =============================================================================
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> BodyDecoding
    for Rapidconnect<T>
{
}

// ===== CONNECTOR SERVICE TRAIT IMPLEMENTATION =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ConnectorServiceTrait<T> for Rapidconnect<T>
{
}

// ===== BASE (NON-FLOW) TRAIT IMPLEMENTATIONS =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ValidationTrait for Rapidconnect<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentIncrementalAuthorization for Rapidconnect<T>
{
}

// =============================================================================
// INCREMENTAL AUTHORIZATION FLOW: an Authorization raising an estimated one
// =============================================================================
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type],
    connector: Rapidconnect,
    curl_request: SoapXml(RapidconnectIncrementalAuthorizationRequest),
    curl_response: RapidconnectIncrementalAuthorizationResponse,
    flow_name: IncrementalAuthorization,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsIncrementalAuthorizationData,
    flow_response: PaymentsResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            _req: &RouterDataV2<IncrementalAuthorization, PaymentFlowData, PaymentsIncrementalAuthorizationData, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            Ok(self.xml_headers())
        }

        fn get_url(
            &self,
            req: &RouterDataV2<IncrementalAuthorization, PaymentFlowData, PaymentsIncrementalAuthorizationData, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            Ok(self.connector_base_url_payments(req).to_string())
        }

        // HTTP 4xx: the increase failed and the Authorization stands.
        fn get_error_response_v2(
            &self,
            res: Response,
            event_builder: Option<&mut events::Event>,
            _connector_config: &ConnectorSpecificConfig,
        ) -> CustomResult<ErrorResponse, errors::ConnectorError> {
            self.http_error_response(res, event_builder, FlowStatus::Payment(AttemptStatus::Authorized))
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::webhooks::IncomingWebhook for Rapidconnect<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::VerifyRedirectResponse for Rapidconnect<T>
{
}

// ===== SOURCE VERIFICATION IMPLEMENTATION =====
// VerifyRedirectResponse needs SourceVerification; BodyDecoding is implemented above.
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::verification::SourceVerification for Rapidconnect<T>
{
}

// ===== PAYOUT TRAIT IMPLEMENTATIONS =====
// Payouts are not supported.
crate::connectors::macros::macro_connector_payout_implementation!(
    connector: Rapidconnect,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize]
);

// ===== FLOW STATUS IMPLEMENTATIONS =====
// Flows Rapid Connect does not implement; each returns connector_flow_not_implemented.
crate::connectors::macros::macro_connector_flow_status_impls!(
    connector: Rapidconnect,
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
        CreateOrder,
        PostAuthenticate,
        PreAuthenticate,
        PSync,
        PaymentMethodToken,
        RSync,
        VoidPostRefund,
        ServerAuthenticationToken,
        ServerSessionAuthenticationToken,
        SubmitEvidence
    ],
);
