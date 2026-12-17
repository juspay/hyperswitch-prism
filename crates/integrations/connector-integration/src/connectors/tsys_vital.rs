pub mod transformers;

use std::fmt::Debug;

use common_enums::CurrencyUnit;
use common_utils::{errors::CustomResult, events, types::StringMinorUnit};
use domain_types::{
    connector_flow::{Authorize, Void},
    connector_types::{
        PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData, PaymentsResponseData,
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
    api::ConnectorCommon, connector_integration_v2::ConnectorIntegrationV2, connector_types,
    decode::BodyDecoding, verification::SourceVerification,
};
use serde::Serialize;

use self::transformers::{
    TsysVitalAuthorizeRequest, TsysVitalAuthorizeResponse, TsysVitalVoidRequest,
    TsysVitalVoidResponse,
};
use crate::{connectors::macros, types::ResponseRouterData, with_error_response_body};

pub(crate) mod headers {
    pub(crate) const CONTENT_TYPE: &str = "Content-Type";
}

/// Established by probing the certification host: any other value is rejected
/// with `507 - Unknown transaction type <value>`.
const VITAL_AUTH_CONTENT_TYPE: &str = "x-Visa-II/x-auth";

// ===== CONNECTOR COMMON =====

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> ConnectorCommon
    for TsysVital<T>
{
    fn id(&self) -> &'static str {
        "tsys_vital"
    }

    fn get_currency_unit(&self) -> CurrencyUnit {
        // The transaction amount is written with an implied decimal point,
        // so $1.00 goes on the wire as "100".
        CurrencyUnit::Minor
    }

    fn common_get_content_type(&self) -> &'static str {
        VITAL_AUTH_CONTENT_TYPE
    }

    fn base_url<'a>(&self, connectors: &'a Connectors) -> &'a str {
        connectors.tsys_vital.base_url.as_ref()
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
        let decoded = TsysVitalAuthorizeResponse::from_body(&res.response);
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
    connector: TsysVital,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize]
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ValidationTrait for TsysVital<T>
{
}

macros::create_all_prerequisites!(
    connector_name: TsysVital,
    generic_type: T,
    api: [
        (
            flow: Authorize,
            request_body: TsysVitalAuthorizeRequest,
            response_body: TsysVitalAuthorizeResponse,
            router_data: RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ),
        (
            flow: Void,
            request_body: TsysVitalVoidRequest,
            response_body: TsysVitalVoidResponse,
            router_data: RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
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
                .tsys_vital
                .base_url
                .trim_end_matches('/')
                .to_string()
        }

        /// Replaces the serialised JSON with the framed EIS 1080 record.
        ///
        /// The macro layer serialises the typed request first so it still shows
        /// up, masked, in logs; only the bytes on the wire change here. One hook
        /// serves every flow, so the record type is recovered from the payload:
        /// only a reversal carries Reversal and Cancel Data I.
        pub fn preprocess_request_bytes<F, FCD, Req, Res>(
            &self,
            _req: &RouterDataV2<F, FCD, Req, Res>,
            bytes: Vec<u8>,
        ) -> CustomResult<Vec<u8>, IntegrationError> {
            let encoding_error = |what: &str| IntegrationError::RequestEncodingFailed {
                context: domain_types::errors::IntegrationErrorContext {
                    suggested_action: Some(format!("Check the {what} field types")),
                    doc_url: None,
                    additional_context: Some(
                        "Could not read back the serialised Sierra request before framing"
                            .to_string(),
                    ),
                },
            };

            let value: serde_json::Value = serde_json::from_slice(&bytes)
                .change_context(encoding_error("serialised Sierra request"))?;

            if value.get("reversal_and_cancel_data").is_some() {
                let request: TsysVitalVoidRequest = serde_json::from_value(value)
                    .change_context(encoding_error("TsysVitalVoidRequest"))?;
                Ok(request.to_frame())
            } else {
                let request: TsysVitalAuthorizeRequest = serde_json::from_value(value)
                    .change_context(encoding_error("TsysVitalAuthorizeRequest"))?;
                Ok(request.to_frame())
            }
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
            let decoded = TsysVitalAuthorizeResponse::from_body(&bytes);
            let json = serde_json::to_vec(&decoded).change_context(
                ConnectorError::response_deserialization_failed_with_context(
                    status_code,
                    Some("tsys_vital: could not re-encode the decoded record".to_string()),
                ),
            )?;
            Ok(bytes::Bytes::from(json))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_error_response_v2],
    connector: TsysVital,
    curl_request: Json(TsysVitalAuthorizeRequest),
    curl_response: TsysVitalAuthorizeResponse,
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
                VITAL_AUTH_CONTENT_TYPE.to_string().into(),
            )])
        }

        fn get_content_type(&self) -> &'static str {
            VITAL_AUTH_CONTENT_TYPE
        }

        fn get_url(
            &self,
            req: &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            let base_url = self.connector_base_url_payments(req);
            Ok(format!("{base_url}/scripts/gateway.dll?transact"))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_error_response_v2],
    connector: TsysVital,
    curl_request: Json(TsysVitalVoidRequest),
    curl_response: TsysVitalVoidResponse,
    flow_name: Void,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentVoidData,
    flow_response: PaymentsResponseData,
    http_method: Post,
    preprocess_request: true,
    preprocess_response: true,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            _req: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            Ok(vec![(
                headers::CONTENT_TYPE.to_string(),
                VITAL_AUTH_CONTENT_TYPE.to_string().into(),
            )])
        }

        fn get_content_type(&self) -> &'static str {
            VITAL_AUTH_CONTENT_TYPE
        }

        fn get_url(
            &self,
            req: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            let base_url = self.connector_base_url_payments(req);
            Ok(format!("{base_url}/scripts/gateway.dll?transact"))
        }
    }
);

// Marker traits: auto-satisfied by ConnectorIntegrationV2, but ConnectorServiceTrait
// still requires the explicit impls.
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentAuthorizeV2<T> for TsysVital<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentVoidV2 for TsysVital<T>
{
}

// Sierra never calls out, so there is no webhook to parse.
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::webhooks::IncomingWebhook for TsysVital<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::VerifyRedirectResponse for TsysVital<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> SourceVerification
    for TsysVital<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> BodyDecoding
    for TsysVital<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ConnectorServiceTrait<T> for TsysVital<T>
{
}

macros::macro_connector_flow_status_impls!(
    connector: TsysVital,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    not_implemented: [
        SetupMandate,
        RepeatPayment,
    ],
    not_supported: [
        Capture,
        Refund,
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
