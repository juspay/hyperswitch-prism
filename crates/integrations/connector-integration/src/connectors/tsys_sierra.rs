//! TSYS Sierra (Global Payments Gen2) — EIS 1080 authorization.
//!
//! Sierra speaks a fixed-width positional ASCII record rather than JSON, so the
//! typed request is serialised for observability and then replaced on the wire
//! by `preprocess_request_bytes`; `preprocess_response_bytes` decodes the
//! `E`-format reply back into JSON for the normal response bridge.
//!
//! Two transport rules are not in EIS 1080 or 1081 — they live in EIS 1051 /
//! 1053, which we do not have, and were established against the live host:
//!   * `Content-Type` must be exactly `x-Visa-II/x-auth`
//!   * the application type (byte 2) must be `4`, interleaved
//!
//! Only `Authorize` is implemented. Capture and refund are rows in an EIS 1081
//! batch file, not online calls, so they are deliberately absent.

pub mod transformers;

use std::fmt::Debug;

use common_enums::CurrencyUnit;
use common_utils::{errors::CustomResult, events, types::StringMinorUnit};
use domain_types::{
    connector_flow::Authorize,
    connector_types::{PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData},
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
    api::ConnectorCommon, connector_integration_v2::ConnectorIntegrationV2, connector_types,
    decode::BodyDecoding, verification::SourceVerification,
};
use serde::Serialize;

use self::transformers::{TsysSierraAuthorizeRequest, TsysSierraAuthorizeResponse};
use crate::{connectors::macros, types::ResponseRouterData, with_error_response_body};

pub(crate) mod headers {
    pub(crate) const CONTENT_TYPE: &str = "Content-Type";
}

/// Established by probing the certification host: any other value is rejected
/// with `507 - Unknown transaction type <value>`.
const SIERRA_CONTENT_TYPE: &str = "x-Visa-II/x-auth";

// ===== CONNECTOR COMMON =====

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> ConnectorCommon
    for TsysSierra<T>
{
    fn id(&self) -> &'static str {
        "tsys_sierra"
    }

    fn get_currency_unit(&self) -> CurrencyUnit {
        // The transaction amount is written with an implied decimal point,
        // so $1.00 goes on the wire as "100".
        CurrencyUnit::Minor
    }

    fn common_get_content_type(&self) -> &'static str {
        SIERRA_CONTENT_TYPE
    }

    fn base_url<'a>(&self, connectors: &'a Connectors) -> &'a str {
        connectors.tsys_sierra.base_url.as_ref()
    }

    fn get_auth_header(
        &self,
        _auth_type: &ConnectorSpecificConfig,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
        // Sierra has no API key. The terminal is identified by the BIN, merchant,
        // store and terminal numbers carried inside the record itself.
        Ok(vec![])
    }

    fn build_error_response(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        _connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, ConnectorError> {
        // The gateway answers HTTP 200 for everything, including its own
        // rejections, so this path only sees transport-level failures in front
        // of it. Decode defensively and surface whatever text came back.
        let decoded = TsysSierraAuthorizeResponse::from_body(&res.response);
        with_error_response_body!(event_builder, decoded);

        Ok(ErrorResponse {
            status_code: res.status_code,
            code: if decoded.response_code.is_empty() {
                common_utils::consts::NO_ERROR_CODE.to_string()
            } else {
                decoded.response_code.clone()
            },
            message: decoded
                .gateway_error
                .clone()
                .or_else(|| decoded.response_text.clone())
                .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string()),
            reason: decoded.response_text.clone(),
            ..Default::default()
        })
    }
}

macros::macro_connector_payout_implementation!(
    connector: TsysSierra,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize]
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ValidationTrait for TsysSierra<T>
{
}

macros::create_all_prerequisites!(
    connector_name: TsysSierra,
    generic_type: T,
    api: [
        (
            flow: Authorize,
            request_body: TsysSierraAuthorizeRequest,
            response_body: TsysSierraAuthorizeResponse,
            router_data: RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        )
    ],
    amount_converters: [
        amount_converter: StringMinorUnit
    ],
    member_functions: {
        pub fn connector_base_url_payments<F, Req, Res>(
            &self,
            req: &RouterDataV2<F, PaymentFlowData, Req, Res>,
        ) -> String {
            req.resource_common_data
                .connectors
                .tsys_sierra
                .base_url
                .trim_end_matches('/')
                .to_string()
        }

        /// Replaces the serialised JSON with the framed EIS 1080 record.
        ///
        /// The macro layer serialises the typed request first so it still shows
        /// up, masked, in logs; only the bytes on the wire change here.
        pub fn preprocess_request_bytes<F, FCD, Req, Res>(
            &self,
            _req: &RouterDataV2<F, FCD, Req, Res>,
            bytes: Vec<u8>,
        ) -> CustomResult<Vec<u8>, IntegrationError> {
            let request: TsysSierraAuthorizeRequest = serde_json::from_slice(&bytes)
                .change_context(IntegrationError::RequestEncodingFailed {
                    context: domain_types::errors::IntegrationErrorContext {
                        suggested_action: Some(
                            "Check the TsysSierraAuthorizeRequest field types".to_string(),
                        ),
                        doc_url: None,
                        additional_context: Some(
                            "Could not read back the serialised Sierra request before framing"
                                .to_string(),
                        ),
                    },
                })?;
            Ok(request.to_frame())
        }

        /// Decodes the positional `E`-format reply into JSON for the response
        /// bridge. Gateway rejections arrive here too, as plain text with an
        /// HTTP 200, and are folded into the same shape.
        pub fn preprocess_response_bytes<F, FCD, Req, Res>(
            &self,
            _req: &RouterDataV2<F, FCD, Req, Res>,
            bytes: bytes::Bytes,
            status_code: u16,
        ) -> CustomResult<bytes::Bytes, ConnectorError> {
            let decoded = TsysSierraAuthorizeResponse::from_body(&bytes);
            let json = serde_json::to_vec(&decoded).change_context(
                ConnectorError::response_deserialization_failed_with_context(
                    status_code,
                    Some("tsys_sierra: could not re-encode the decoded record".to_string()),
                ),
            )?;
            Ok(bytes::Bytes::from(json))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_error_response_v2],
    connector: TsysSierra,
    curl_request: Json(TsysSierraAuthorizeRequest),
    curl_response: TsysSierraAuthorizeResponse,
    flow_name: Authorize,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsAuthorizeData<T>,
    flow_response: PaymentsResponseData,
    http_method: Post,
    preprocess_request: true,
    preprocess_response: true,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            _req: &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            Ok(vec![(
                headers::CONTENT_TYPE.to_string(),
                SIERRA_CONTENT_TYPE.to_string().into(),
            )])
        }

        fn get_content_type(&self) -> &'static str {
            SIERRA_CONTENT_TYPE
        }

        fn get_url(
            &self,
            req: &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            let base_url = self.connector_base_url_payments(req);
            // The query string is ignored by the gateway, which dispatches on
            // Content-Type, but it is what the VAR sheet documents.
            Ok(format!("{base_url}/scripts/gateway.dll?transact"))
        }
    }
);

// Marker traits: auto-satisfied by ConnectorIntegrationV2, but ConnectorServiceTrait
// still requires the explicit impls.
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentAuthorizeV2<T> for TsysSierra<T>
{
}

// Sierra never calls out, so there is no webhook to parse.
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::webhooks::IncomingWebhook for TsysSierra<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::VerifyRedirectResponse for TsysSierra<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> SourceVerification
    for TsysSierra<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> BodyDecoding
    for TsysSierra<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ConnectorServiceTrait<T> for TsysSierra<T>
{
}

macros::macro_connector_flow_status_impls!(
    connector: TsysSierra,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    not_implemented: [
        // Supported by EIS 1080 (transaction code 59) but out of scope for v1.
        Void,
        SetupMandate,
        RepeatPayment,
    ],
    not_supported: [
        // Capture and refund are rows in an EIS 1081 batch file, not online calls.
        Capture,
        Refund,
        // Sierra offers no per-transaction query and never calls out.
        PSync,
        RSync,
        VoidPostRefund,
        IncrementalAuthorization,
        PreAuthenticate,
        Authenticate,
        PostAuthenticate,
        ClientAuthenticationToken,
        MandateRevoke,
        CreateOrder,
        ServerAuthenticationToken,
        ServerSessionAuthenticationToken,
        VoidPC,
        SubmitEvidence,
        DefendDispute,
        Accept,
        CreateConnectorCustomer,
        GetConnectorCustomer,
        PaymentMethodToken,
    ],
);
