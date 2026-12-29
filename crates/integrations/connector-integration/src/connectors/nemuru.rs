pub mod transformers;

use std::fmt::Debug;

use common_enums::CurrencyUnit;
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    errors::CustomResult,
    events,
    ext_traits::ByteSliceExt,
    types::MinorUnit,
};
use domain_types::{
    connector_flow::{Authorize, PSync, ServerAuthenticationToken},
    connector_types::{
        PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData, PaymentsSyncData,
        ServerAuthenticationTokenRequestData, ServerAuthenticationTokenResponseData,
    },
    errors,
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    payment_method_data::PaymentMethodDataTypes,
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_response_types::Response,
    types::Connectors,
};
use error_stack::ResultExt;
use hyperswitch_masking::{Mask, Maskable};
use interfaces::{
    api::ConnectorCommon, connector_integration_v2::ConnectorIntegrationV2, connector_types,
    decode::BodyDecoding,
};
use serde::Serialize;
use transformers as nemuru;
use transformers::{
    NemuruAuthorizeRequest, NemuruAuthorizeResponse, NemuruServerAuthenticationTokenRequest,
    NemuruServerAuthenticationTokenResponse, NemuruSyncResponse,
};

use crate::{connectors::macros, types::ResponseRouterData, with_error_response_body};

pub(crate) mod headers {
    pub(crate) const CONTENT_TYPE: &str = "Content-Type";
    pub(crate) const AUTHORIZATION: &str = "Authorization";
}

const CONNECTOR_ID: &str = "nemuru";
const CONTENT_TYPE: &str = "application/json";
const AUTH_TOKEN_PATH: &str = "auth/token";
const CHECKOUT_PATH: &str = "checkout";
const PAYMENT_INTENT_PATH: &str = "checkout/payment-intent";
const BEARER_AUTH_SCHEME: &str = "Bearer";

// =============================================================================
// FLOW IMPLEMENTATIONS
// =============================================================================
macros::create_all_prerequisites!(
    connector_name: Nemuru,
    generic_type: T,
    api: [
        (
            flow: ServerAuthenticationToken,
            request_body: NemuruServerAuthenticationTokenRequest,
            response_body: NemuruServerAuthenticationTokenResponse,
            router_data: RouterDataV2<ServerAuthenticationToken, MerchantAuthenticationFlowData, ServerAuthenticationTokenRequestData, ServerAuthenticationTokenResponseData>,
        ),
        (
            flow: Authorize,
            request_body: NemuruAuthorizeRequest,
            response_body: NemuruAuthorizeResponse,
            router_data: RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ),
        (
            flow: PSync,
            response_body: NemuruSyncResponse,
            router_data: RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        )
    ],
    amount_converters: [
        amount_converter: MinorUnit
    ],
    member_functions: {
        pub fn connector_base_url_merchant_auth<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, MerchantAuthenticationFlowData, Req, Res>,
        ) -> &'a str {
            &req.resource_common_data.connectors.nemuru.base_url
        }

        pub fn connector_base_url_payments<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, PaymentFlowData, Req, Res>,
        ) -> &'a str {
            &req.resource_common_data.connectors.nemuru.base_url
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Nemuru,
    curl_request: Json(NemuruServerAuthenticationTokenRequest),
    curl_response: NemuruServerAuthenticationTokenResponse,
    flow_name: ServerAuthenticationToken,
    resource_common_data: MerchantAuthenticationFlowData,
    flow_request: ServerAuthenticationTokenRequestData,
    flow_response: ServerAuthenticationTokenResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            _req: &RouterDataV2<ServerAuthenticationToken, MerchantAuthenticationFlowData, ServerAuthenticationTokenRequestData, ServerAuthenticationTokenResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            Ok(vec![(
                headers::CONTENT_TYPE.to_string(),
                self.common_get_content_type().to_string().into(),
            )])
        }

        fn get_url(
            &self,
            req: &RouterDataV2<ServerAuthenticationToken, MerchantAuthenticationFlowData, ServerAuthenticationTokenRequestData, ServerAuthenticationTokenResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            Ok(format!(
                "{}/{AUTH_TOKEN_PATH}",
                self.connector_base_url_merchant_auth(req).trim_end_matches('/')
            ))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Nemuru,
    curl_response: NemuruSyncResponse,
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
            let access_token = req
                .resource_common_data
                .get_access_token()
                .change_context(errors::IntegrationError::FailedToObtainAuthType {
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(
                            "Nemuru PSync requires the bearer token returned by ServerAuthenticationToken"
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                })?;

            Ok(vec![(
                headers::AUTHORIZATION.to_string(),
                format!("{BEARER_AUTH_SCHEME} {access_token}").into_masked(),
            )])
        }

        fn get_url(
            &self,
            req: &RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            let checkout_session_id = req.request.get_connector_transaction_id()?;
            Ok(format!(
                "{}/{CHECKOUT_PATH}/{checkout_session_id}/",
                self.connector_base_url_payments(req).trim_end_matches('/')
            ))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Nemuru,
    curl_request: Json(NemuruAuthorizeRequest),
    curl_response: NemuruAuthorizeResponse,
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
            let access_token = req
                .resource_common_data
                .get_access_token()
                .change_context(errors::IntegrationError::FailedToObtainAuthType {
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(
                            "Nemuru Authorize requires the bearer token returned by ServerAuthenticationToken"
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                })?;

            Ok(vec![
                (
                    headers::CONTENT_TYPE.to_string(),
                    self.common_get_content_type().to_string().into(),
                ),
                (
                    headers::AUTHORIZATION.to_string(),
                    format!("{BEARER_AUTH_SCHEME} {access_token}").into_masked(),
                ),
            ])
        }

        fn get_url(
            &self,
            req: &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            let path = if nemuru::is_payment_intent_request(
                req.request.connector_feature_data.as_ref(),
            )? {
                PAYMENT_INTENT_PATH
            } else {
                CHECKOUT_PATH
            };
            Ok(format!(
                "{}/{path}/",
                self.connector_base_url_payments(req).trim_end_matches('/')
            ))
        }
    }
);

// =============================================================================
// CONNECTOR COMMON IMPLEMENTATION
// =============================================================================
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> ConnectorCommon
    for Nemuru<T>
{
    fn id(&self) -> &'static str {
        CONNECTOR_ID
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
        CONTENT_TYPE
    }

    fn base_url<'a>(&self, connectors: &'a Connectors) -> &'a str {
        connectors.nemuru.base_url.as_ref()
    }

    fn get_auth_header(
        &self,
        auth_type: &ConnectorSpecificConfig,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
        let _auth = nemuru::NemuruAuthType::try_from(auth_type).change_context(
            errors::IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            },
        )?;
        // Nemuru's client credentials are sent in the access-token request body.
        // Payment calls use the resulting access token, which is supplied by the
        // ServerAuthenticationToken prerequisite rather than connector config.
        Ok(Vec::new())
    }

    fn build_error_response(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        _connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, errors::ConnectorError> {
        let response: nemuru::NemuruErrorResponse = res
            .response
            .parse_struct("NemuruErrorResponse")
            .change_context(crate::utils::response_deserialization_fail(
                res.status_code,
                "nemuru: error body did not match the documented error shape",
            ))?;

        with_error_response_body!(event_builder, response);

        // `attempt_status` is `Option<FlowStatus>`, and this method is shared by
        // EVERY flow of this connector - Authorize, PSync, Capture, Void, Refund,
        // RSync. Two ways to get this wrong:
        //
        //   1. Hardcoding a terminal payment failure
        //      (`Some(FlowStatus::Payment(AttemptStatus::Failure))`). A 4xx on
        //      PSync for an already-charged payment then reports a CHARGED
        //      payment as FAILURE.
        //   2. Hardcoding `None` for everything. A hard-declined refund then
        //      stays Pending and the framework retries it forever.
        //
        // Correct shape: branch on the connector's OWN error code. Set a terminal
        // status only for codes the vendor documents as final, and pick the
        // FlowStatus arm that matches the flow the code came from
        // (`FlowStatus::Refund(RefundStatus::Failure)` for refund-side codes).
        //
        // Exemplars to copy:
        //   connectors/flywire.rs  - full form, refund-aware classification
        //   connectors/noon.rs     - minimal form, one terminal code
        let attempt_status: Option<FlowStatus> = None;

        Ok(ErrorResponse {
            status_code: res.status_code,
            // Never `.unwrap_or_default()` here: an empty `code`/`message` is
            // indistinguishable from a connector that really returned "". The
            // NO_ERROR_CODE / NO_ERROR_MESSAGE sentinels are what the rest of
            // the platform greps for.
            code: response
                .code
                .clone()
                .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
            message: response
                .message
                .clone()
                .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
            reason: response.message.clone(),
            attempt_status,
            typed_connector_response: macros::serialize_typed_connector_payload(
                &response,
                "typed_connector_response",
            ),
            // `ErrorResponse` has 13 fields and `impl Default`
            // (crates/types-traits/domain_types/src/router_data.rs). Use the
            // functional-update tail so a new field upstream does not break this.
            ..Default::default()
        })
    }
}

// =============================================================================
// BODY DECODING IMPLEMENTATION
// =============================================================================
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> BodyDecoding
    for Nemuru<T>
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
//            connector_types::PaymentAuthorizeV2<T> for Nemuru<T> {}
//      PaymentSyncV2 is the exception: it has a required
//      `validate_psync_reference_id` method (usually
//      `connector_types::validate_psync_connector_transaction_id(data)`).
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
    connector_types::ConnectorServiceTrait<T> for Nemuru<T>
{
}

// ===== BASE (NON-FLOW) TRAIT IMPLEMENTATIONS =====
// These are simple marker traits that are NOT flows and therefore have no arm
// in expand_flow_status_impl!. They must be impl'd manually.
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ValidationTrait for Nemuru<T>
{
    fn should_do_access_token(&self, _payment_method: Option<common_enums::PaymentMethod>) -> bool {
        true
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ServerAuthentication for Nemuru<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentAuthorizeV2<T> for Nemuru<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentSyncV2 for Nemuru<T>
{
    fn validate_psync_reference_id(
        &self,
        data: &PaymentsSyncData,
        _payment_flow_data: &PaymentFlowData,
    ) -> CustomResult<(), errors::IntegrationError> {
        connector_types::validate_psync_connector_transaction_id(data)
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::webhooks::IncomingWebhook for Nemuru<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::VerifyRedirectResponse for Nemuru<T>
{
}

// ===== SOURCE VERIFICATION IMPLEMENTATION =====
// `VerifyRedirectResponse: SourceVerification + BodyDecoding`
// (crates/types-traits/interfaces/src/connector_types.rs), so both supertraits
// must be impl'd or the VerifyRedirectResponse impl above does not compile.
// SourceVerification is emitted here; BodyDecoding already comes from
// template-generation/connector.rs.template - do NOT emit a second one here,
// two impls of the same trait for the same type do not compile.
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::verification::SourceVerification for Nemuru<T>
{
}

// ===== PAYOUT TRAIT IMPLEMENTATIONS =====
// Emits payout marker-trait impls and default no-op ConnectorIntegrationV2
// impls for all PayoutXxxV2 flows.
crate::connectors::macros::macro_connector_payout_implementation!(
    connector: Nemuru,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize]
);

// ===== FLOW STATUS IMPLEMENTATIONS =====
// Emits marker-trait impls AND stub ConnectorIntegrationV2 impls for every
// flow listed. Each stub's get_url returns
// IntegrationError::connector_flow_not_implemented(...).
crate::connectors::macros::macro_connector_flow_status_impls!(
    connector: Nemuru,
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
        RSync,
        Refund,
        VoidPostRefund,
        RepeatPayment,
        ServerSessionAuthenticationToken,
        SetupMandate,
        SubmitEvidence
    ],
);
