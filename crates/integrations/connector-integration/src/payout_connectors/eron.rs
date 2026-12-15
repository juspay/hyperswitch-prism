mod common;
#[cfg(test)]
mod tests;
pub mod transformers;
mod webhooks;

use std::fmt::Debug;

use common_enums::CurrencyUnit;
use common_utils::{
    errors::CustomResult,
    events::{self, MaskedSerdeValue},
    request::{Method, Request, RequestBuilder, RequestContent},
    types::StringMajorUnitWithTwoDecimals,
};
use domain_types::{
    connector_flow::{PayoutGet, PayoutTransfer},
    errors::{ConnectorError, IntegrationError},
    payment_method_data::PaymentMethodDataTypes,
    payouts::payouts_types::{
        PayoutFlowData, PayoutGetRequest, PayoutGetResponse, PayoutTransferRequest,
        PayoutTransferResponse,
    },
    router_data::{ConnectorSpecificConfig, ErrorResponse},
    router_data_v2::RouterDataV2,
    router_response_types::Response,
    types::Connectors,
};
use error_stack::ResultExt;
use hyperswitch_masking::{Mask, PeekInterface};
use interfaces::{
    api::ConnectorCommon,
    connector_integration_v2::ConnectorIntegrationV2,
    connector_types::{self, PayoutGetV2, PayoutServiceTrait, PayoutTransferV2},
};
use serde::Serialize;

use crate::{connectors::macros, types::ResponseRouterData};
use common::context;
use transformers::{
    EronAuth, EronError, EronErrorResponse, EronGetRequest, EronGetResponse, EronSubmissionError,
    EronTransferRequest, EronTransferResponse,
};

macros::create_all_prerequisites!(
    connector_name: EronPayouts,
    generic_type: T,
    api: [
        (
            flow: PayoutTransfer,
            request_body: EronTransferRequest,
            response_body: EronTransferResponse,
            router_data: RouterDataV2<PayoutTransfer, PayoutFlowData, PayoutTransferRequest<T>, PayoutTransferResponse>,
        ),
        (
            flow: PayoutGet,
            request_body: EronGetRequest,
            response_body: EronGetResponse,
            router_data: RouterDataV2<PayoutGet, PayoutFlowData, PayoutGetRequest, PayoutGetResponse>,
        )
    ],
    amount_converters: [amount_converter: StringMajorUnitWithTwoDecimals],
    member_functions: {}
);

impl<T: PaymentMethodDataTypes + Debug + Send + Sync + 'static + Serialize> EronPayouts<T> {
    fn endpoint(
        &self,
        connectors: &Connectors,
        path: &str,
    ) -> CustomResult<String, IntegrationError> {
        let base_url = self.base_url(connectors).trim_end_matches('/');
        if base_url.trim().is_empty() {
            return Err(IntegrationError::InvalidConnectorConfig {
                config: "eron.base_url",
                context: crate::utils::integration_ctx(
                    "Eron base URL is empty",
                    "Configure a non-empty Eron API root in connector settings or the Superposition override",
                ),
            }
            .into());
        }
        crate::utils::url_utils::validate_api_root_url(base_url, "eron.base_url")?;
        Ok(format!("{base_url}{path}"))
    }

    fn signed_request<B: Serialize>(
        &self,
        config: &ConnectorSpecificConfig,
        connectors: &Connectors,
        path: &str,
        payload: &B,
    ) -> CustomResult<Option<Request>, IntegrationError> {
        let auth = EronAuth::try_from(config)?;
        let body = serde_json::to_vec(payload).change_context(
            IntegrationError::RequestEncodingFailed {
                context: context("Could not serialize Eron request"),
            },
        )?;
        let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, auth.secret.peek().as_bytes());
        let mut headers = vec![
            ("Content-Type".into(), "application/json".to_string().into()),
            ("Accept".into(), "application/json".to_string().into()),
            (
                "User-Agent".into(),
                "hyperswitch-prism/eron".to_string().into(),
            ),
        ];
        headers.push((
            "Payload-Signature".into(),
            hex::encode(ring::hmac::sign(&key, &body).as_ref()).into_masked(),
        ));
        let typed = MaskedSerdeValue::from_masked_optional(payload, "typed_connector_request")
            .map(|v| v.inner().clone());
        Ok(Some(
            RequestBuilder::new()
                .method(Method::Post)
                .url(&self.endpoint(connectors, path)?)
                .attach_default_headers()
                .headers(headers)
                .set_body(RequestContent::RawBytes(body))
                .set_typed_connector_request(typed)
                .build(),
        ))
    }
}

impl<T: PaymentMethodDataTypes + Debug + Send + Sync + 'static + Serialize> ConnectorCommon
    for EronPayouts<T>
{
    fn id(&self) -> &'static str {
        "eron"
    }
    fn get_currency_unit(&self) -> CurrencyUnit {
        CurrencyUnit::Base
    }
    fn common_get_content_type(&self) -> &'static str {
        "application/json"
    }
    fn base_url<'a>(&self, connectors: &'a Connectors) -> &'a str {
        &connectors.eron.base_url
    }

    fn build_error_response(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        _config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, ConnectorError> {
        let response = serde_json::from_slice::<EronError>(&res.response)
            .ok()
            .filter(EronError::has_error);
        match response {
            Some(response) => {
                if let Some(event) = event_builder {
                    event.set_connector_response(&response);
                }
                Ok(ErrorResponse::from(EronErrorResponse {
                    error: response,
                    status_code: res.status_code,
                }))
            }
            None => {
                // Never echo an HTML gateway response or an untyped body containing PII.
                if let Some(event) = event_builder {
                    event.set_connector_response(&serde_json::json!({"error": "Unrecognized Eron error response", "status_code": res.status_code}));
                }
                Ok(ErrorResponse {
                    status_code: res.status_code,
                    code: res.status_code.to_string(),
                    message:
                        "Unrecognized Eron error response; reconcile uncertain cashouts using Get"
                            .into(),
                    ..Default::default()
                })
            }
        }
    }
}

impl<T: PaymentMethodDataTypes + Debug + Send + Sync + 'static + Serialize> PayoutServiceTrait<T>
    for EronPayouts<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Send + Sync + 'static + Serialize> PayoutTransferV2<T>
    for EronPayouts<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Send + Sync + 'static + Serialize> PayoutGetV2
    for EronPayouts<T>
{
}
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type],
    connector: EronPayouts,
    curl_request: Json(EronTransferRequest),
    curl_response: EronTransferResponse,
    flow_name: PayoutTransfer,
    resource_common_data: PayoutFlowData,
    flow_request: PayoutTransferRequest<T>,
    flow_response: PayoutTransferResponse,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_url(&self, data: &RouterDataV2<PayoutTransfer, PayoutFlowData, PayoutTransferRequest<T>, PayoutTransferResponse>) -> CustomResult<String, IntegrationError> {
            self.endpoint(&data.resource_common_data.connectors, "/v3/cashout")
        }

        // Eron signs the exact transmitted JSON bytes. Keep this request hook so
        // the signed buffer is also the wire body, with no second serialization.
        fn build_request_v2(&self, data: &RouterDataV2<PayoutTransfer, PayoutFlowData, PayoutTransferRequest<T>, PayoutTransferResponse>) -> CustomResult<Option<Request>, IntegrationError> {
            let body = self.payout_transfer.request_body(EronPayoutsRouterData {
                connector: self.clone(),
                router_data: data.clone(),
            })?;
            self.signed_request(&data.connector_config, &data.resource_common_data.connectors, "/v3/cashout", &body)
        }

        fn get_error_response_v2(
            &self,
            res: Response,
            event: Option<&mut events::Event>,
            config: &ConnectorSpecificConfig,
        ) -> CustomResult<ErrorResponse, ConnectorError> {
            self.build_error_response(res, event, config)
                .map(|error| EronSubmissionError(error).into())
        }

        // A server error does not establish whether the transfer was submitted.
        fn get_5xx_error_response(
            &self,
            res: Response,
            event: Option<&mut events::Event>,
            config: &ConnectorSpecificConfig,
        ) -> CustomResult<ErrorResponse, ConnectorError> {
            self.build_error_response(res, event, config)
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: EronPayouts,
    curl_request: Json(EronGetRequest),
    curl_response: EronGetResponse,
    flow_name: PayoutGet,
    resource_common_data: PayoutFlowData,
    flow_request: PayoutGetRequest,
    flow_response: PayoutGetResponse,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_url(&self, data: &RouterDataV2<PayoutGet, PayoutFlowData, PayoutGetRequest, PayoutGetResponse>) -> CustomResult<String, IntegrationError> {
            self.endpoint(&data.resource_common_data.connectors, "/v3/cashout/status")
        }

        // Eron signs the exact transmitted JSON bytes. Keep this request hook so
        // the signed buffer is also the wire body, with no second serialization.
        fn build_request_v2(&self, data: &RouterDataV2<PayoutGet, PayoutFlowData, PayoutGetRequest, PayoutGetResponse>) -> CustomResult<Option<Request>, IntegrationError> {
            let body = self.payout_get.request_body(EronPayoutsRouterData {
                connector: self.clone(),
                router_data: data.clone(),
            })?;
            self.signed_request(&data.connector_config, &data.resource_common_data.connectors, "/v3/cashout/status", &body)
        }

        fn get_5xx_error_response(
            &self,
            res: Response,
            event: Option<&mut events::Event>,
            config: &ConnectorSpecificConfig,
        ) -> CustomResult<ErrorResponse, ConnectorError> {
            self.build_error_response(res, event, config)
        }
    }
);

macros::macro_connector_payout_implementation!(
    connector: EronPayouts, generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    payout_flows: [PayoutEligibility, PayoutCreate, PayoutVoid, PayoutStage, PayoutCreateLink, PayoutCreateRecipient, PayoutEnrollDisburseAccount]
);

// The common connector registration is used by EventService. Payment operations
// stay explicitly unsupported; payout HTTP lives exclusively in this module.
impl<T: PaymentMethodDataTypes + Debug + Send + Sync + 'static + Serialize>
    connector_types::ConnectorServiceTrait<T> for EronPayouts<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Send + Sync + 'static + Serialize>
    connector_types::ValidationTrait for EronPayouts<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Send + Sync + 'static + Serialize>
    connector_types::VerifyRedirectResponse for EronPayouts<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Send + Sync + 'static + Serialize>
    interfaces::verification::SourceVerification for EronPayouts<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Send + Sync + 'static + Serialize>
    interfaces::decode::BodyDecoding for EronPayouts<T>
{
}

macros::macro_connector_flow_status_impls!(
    connector: EronPayouts, generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    not_supported: [Authorize, PSync, Refund, RSync, SetupMandate, ServerSessionAuthenticationToken, RepeatPayment, VoidPostRefund, IncrementalAuthorization, Void, Capture, Accept, SubmitEvidence, DefendDispute, CreateOrder, ServerAuthenticationToken, CreateConnectorCustomer, GetConnectorCustomer, PaymentMethodToken, PreAuthenticate, Authenticate, PostAuthenticate, ClientAuthenticationToken, MandateRevoke, VoidPC]
);
