pub mod transformers;

use std::fmt::Debug;

use common_enums::{AttemptStatus, CurrencyUnit, PaymentMethod, PaymentMethodType, RefundStatus};
use common_utils::{
    crypto::{self, VerifySignature},
    errors::CustomResult,
    events,
    ext_traits::ByteSliceExt,
};
use domain_types::{
    connector_flow::{
        Authorize, Capture, ClientAuthenticationToken, PSync, PaymentMethodToken, RSync, Refund,
        RepeatPayment, SetupMandate, Void, VoidPC,
    },
    connector_types::{
        ClientAuthenticationTokenRequestData, ConnectorWebhookSecrets, EventContext, EventType,
        MandateReference, PaymentFlowData, PaymentMethodTokenResponse,
        PaymentMethodTokenizationData, PaymentVoidData, PaymentWebhookReference,
        PaymentsAuthorizeData, PaymentsCancelPostCaptureData, PaymentsCaptureData,
        PaymentsResponseData, PaymentsSyncData, RefundFlowData, RefundSyncData,
        RefundWebhookDetailsResponse, RefundWebhookReference, RefundsData, RefundsResponseData,
        RepeatPaymentData, RequestDetails, ResponseId, SetupMandateRequestData,
        WebhookDetailsResponse, WebhookResourceReference,
    },
    errors,
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes, WalletData},
    router_data::{ConnectorSpecificConfig, ErrorResponse},
    router_data_v2::RouterDataV2,
    router_response_types::Response,
    types::Connectors,
};
use error_stack::{report, ResultExt};
use hyperswitch_masking::{Maskable, PeekInterface};
use interfaces::{
    api::ConnectorCommon, connector_integration_v2::ConnectorIntegrationV2, connector_types,
    decode::BodyDecoding, verification::SourceVerification,
};
use serde::Serialize;
use transformers::{
    self as datatrans, DatatransCaptureRequest, DatatransCaptureResponse,
    DatatransClientAuthRequest, DatatransClientAuthResponse, DatatransPaymentsRequest,
    DatatransPaymentsResponse, DatatransRefundRequest, DatatransRefundResponse,
    DatatransRefundSyncResponse, DatatransRepeatPaymentRequest, DatatransRepeatPaymentResponse,
    DatatransSetupMandateRequest, DatatransSetupMandateResponse, DatatransSyncResponse,
    DatatransTokenizeRequest, DatatransTokenizeResponse, DatatransTransactionType,
    DatatransVoidPCRequest, DatatransVoidPCResponse, DatatransVoidRequest, DatatransVoidResponse,
};

use super::macros;
use crate::{types::ResponseRouterData, with_error_response_body};
use domain_types::errors::ConnectorError;
use domain_types::errors::IntegrationError;

pub(crate) mod headers {
    pub(crate) const AUTHORIZATION: &str = "Authorization";
}

// ===== CONNECTOR SERVICE TRAIT IMPLEMENTATIONS =====
// Main service trait - aggregates all other traits

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ConnectorServiceTrait<T> for Datatrans<T>
{
}

// ===== PAYMENT FLOW TRAIT IMPLEMENTATIONS =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentAuthorizeV2<T> for Datatrans<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentSyncV2 for Datatrans<T>
{
    fn validate_psync_reference_id(
        &self,
        data: &PaymentsSyncData,
        _payment_flow_data: &PaymentFlowData,
    ) -> CustomResult<(), IntegrationError> {
        connector_types::validate_psync_connector_transaction_id(data)
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentVoidV2 for Datatrans<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentVoidPostCaptureV2 for Datatrans<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentCapture for Datatrans<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::SetupMandateV2<T> for Datatrans<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RepeatPaymentV2<T> for Datatrans<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ClientAuthentication for Datatrans<T>
{
}

// ===== PAYMENT METHOD TOKEN FLOW TRAIT IMPLEMENTATION =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentTokenV2<T> for Datatrans<T>
{
}

macros::macro_connector_payout_implementation!(
    connector: Datatrans,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize]
);

// ===== REFUND FLOW TRAIT IMPLEMENTATIONS =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RefundV2 for Datatrans<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RefundSyncV2 for Datatrans<T>
{
}

// ===== ADVANCED FLOW TRAIT IMPLEMENTATIONS =====
// ===== AUTHENTICATION FLOW TRAIT IMPLEMENTATIONS =====
// ===== DISPUTE FLOW TRAIT IMPLEMENTATIONS =====
// ===== WEBHOOK TRAIT IMPLEMENTATIONS =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::VerifyRedirectResponse for Datatrans<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> SourceVerification
    for Datatrans<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> BodyDecoding
    for Datatrans<T>
{
}
// ===== VALIDATION TRAIT IMPLEMENTATIONS =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ValidationTrait for Datatrans<T>
{
    fn should_do_payment_method_token(
        &self,
        payment_method: PaymentMethod,
        payment_method_type: Option<PaymentMethodType>,
        _is_wallet_decrypted_network_token: bool,
        payment_method_data: Option<
            &PaymentMethodData<domain_types::payment_method_data::DefaultPCIHolder>,
        >,
    ) -> bool {
        match (payment_method, payment_method_type, payment_method_data) {
            (
                PaymentMethod::Wallet,
                Some(PaymentMethodType::GooglePay),
                Some(PaymentMethodData::Wallet(WalletData::GooglePay(wallet))),
            ) => matches!(
                datatrans::DatatransGooglePayRoute::datatrans_google_pay_route_for_wallet(wallet),
                datatrans::DatatransGooglePayRoute::Tokenize
            ),
            _ => false,
        }
    }
}

// ===== CONNECTOR CUSTOMER TRAIT IMPLEMENTATIONS =====
macros::create_all_prerequisites!(
    connector_name: Datatrans,
    generic_type: T,
    api: [
        (
            flow: Authorize,
            request_body: DatatransPaymentsRequest<T>,
            response_body: DatatransPaymentsResponse,
            router_data: RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ),
        (
            flow: PSync,
            response_body: DatatransSyncResponse,
            router_data: RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ),
        (
            flow: Capture,
            request_body: DatatransCaptureRequest,
            response_body: DatatransCaptureResponse,
            router_data: RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
        ),
        (
            flow: Void,
            request_body: DatatransVoidRequest,
            response_body: DatatransVoidResponse,
            router_data: RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
        ),
        (
            flow: VoidPC,
            request_body: DatatransVoidPCRequest,
            response_body: DatatransVoidPCResponse,
            router_data: RouterDataV2<VoidPC, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>,
        ),
        (
            flow: Refund,
            request_body: DatatransRefundRequest,
            response_body: DatatransRefundResponse,
            router_data: RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ),
        (
            flow: RSync,
            response_body: DatatransRefundSyncResponse,
            router_data: RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
        ),
        (
            flow: ClientAuthenticationToken,
            request_body: DatatransClientAuthRequest,
            response_body: DatatransClientAuthResponse,
            router_data: RouterDataV2<ClientAuthenticationToken, MerchantAuthenticationFlowData, ClientAuthenticationTokenRequestData, PaymentsResponseData>,
        ),
        (
            flow: SetupMandate,
            request_body: DatatransSetupMandateRequest<T>,
            response_body: DatatransSetupMandateResponse,
            router_data: RouterDataV2<SetupMandate, PaymentFlowData, SetupMandateRequestData<T>, PaymentsResponseData>,
        ),
        (
            flow: RepeatPayment,
            request_body: DatatransRepeatPaymentRequest<T>,
            response_body: DatatransRepeatPaymentResponse,
            router_data: RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>,
        ),
        (
            flow: PaymentMethodToken,
            request_body: DatatransTokenizeRequest,
            response_body: DatatransTokenizeResponse,
            router_data: RouterDataV2<PaymentMethodToken, PaymentFlowData, PaymentMethodTokenizationData<T>, PaymentMethodTokenResponse>,
        )
    ],
    amount_converters: [],
    member_functions: {
        pub fn build_headers<F, FCD, Req, Res>(
            &self,
            req: &RouterDataV2<F, FCD, Req, Res>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError>
        where
            Self: ConnectorIntegrationV2<F, FCD, Req, Res>,
        {
            let mut header = vec![(
                "Content-Type".to_string(),
                self.common_get_content_type().to_string().into(),
            )];
            let mut auth_header = self.get_auth_header(&req.connector_config)?;
            header.append(&mut auth_header);
            Ok(header)
        }

        pub fn build_headers_without_content_type<F, FCD, Req, Res>(
            &self,
            req: &RouterDataV2<F, FCD, Req, Res>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError>
        where
            Self: ConnectorIntegrationV2<F, FCD, Req, Res>,
        {
            // For GET requests - only need auth header, no Content-Type
            let auth_header = self.get_auth_header(&req.connector_config)?;
            Ok(auth_header)
        }

        pub fn connector_base_url_payments<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, PaymentFlowData, Req, Res>,
        ) -> &'a str {
            &req.resource_common_data.connectors.datatrans.base_url
        }

        pub fn connector_base_url_refunds<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, RefundFlowData, Req, Res>,
        ) -> &'a str {
            &req.resource_common_data.connectors.datatrans.base_url
        }

        pub fn connector_base_url_merchant_auth<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, MerchantAuthenticationFlowData, Req, Res>,
        ) -> &'a str {
            &req.resource_common_data.connectors.datatrans.base_url
        }
    }
);

// ===== STUB IMPLEMENTATIONS FOR UNSUPPORTED FLOWS =====

// Payment Void Post Capture

// Setup Mandate

// Repeat Payment

// Order Create

// Session Token

// Dispute Accept

// Dispute Defend

// Submit Evidence

// Payment Token (required by PaymentTokenV2 trait)

// Access Token (required by ServerAuthentication trait)

// ===== AUTHENTICATION FLOW CONNECTOR INTEGRATIONS =====
// Pre Authentication

// Authentication

// Post Authentication

// ===== CONNECTOR CUSTOMER CONNECTOR INTEGRATIONS =====
// Create Connector Customer

// ===== SOURCE VERIFICATION IMPLEMENTATIONS =====

// ===== AUTHENTICATION FLOW SOURCE VERIFICATION =====

// ===== CONNECTOR CUSTOMER SOURCE VERIFICATION =====

// ===== CONNECTOR COMMON IMPLEMENTATION =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> ConnectorCommon
    for Datatrans<T>
{
    fn id(&self) -> &'static str {
        "datatrans"
    }

    fn get_currency_unit(&self) -> CurrencyUnit {
        CurrencyUnit::Minor
    }

    fn common_get_content_type(&self) -> &'static str {
        "application/json"
    }

    fn base_url<'a>(&self, connectors: &'a Connectors) -> &'a str {
        // Return the configured base_url (prod vs sandbox per environment), like HS Direct,
        // instead of a hardcoded sandbox literal. Flow URLs are built via
        // `connector_base_url_payments/refunds/merchant_auth`, which read the same config value.
        &connectors.datatrans.base_url
    }

    fn get_auth_header(
        &self,
        auth_type: &ConnectorSpecificConfig,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
        let auth = datatrans::DatatransAuthType::try_from(auth_type).change_context(
            IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            },
        )?;
        Ok(vec![(
            headers::AUTHORIZATION.to_string(),
            auth.generate_basic_auth().into(),
        )])
    }

    fn build_error_response(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        _connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, ConnectorError> {
        let response: datatrans::DatatransErrorResponse = if res.response.is_empty() {
            datatrans::DatatransErrorResponse::default()
        } else {
            // Datatrans normally returns `{"error":{"code","message"}}`, but some gateway errors
            // come back as a non-JSON (HTML) page. Fall back to surfacing the raw body text
            // instead of failing with a deserialization error (mirrors HS Direct).
            res.response
                .parse_struct("DatatransErrorResponse")
                .ok()
                .unwrap_or_else(|| {
                    datatrans::DatatransErrorResponse::from_non_json_body(res.response.as_ref())
                })
        };

        with_error_response_body!(event_builder, response);

        let typed =
            macros::serialize_typed_connector_payload(&response, "typed_connector_response");
        Ok(ErrorResponse {
            status_code: res.status_code,
            code: response.code(),
            message: response.message(),
            reason: Some(response.message()),
            attempt_status: None,
            connector_transaction_id: None,
            network_decline_code: None,
            network_advice_code: None,
            network_error_message: None,
            typed_connector_response: typed,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        })
    }
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Datatrans,
    curl_request: Json(DatatransPaymentsRequest<T>),
    curl_response: DatatransPaymentsResponse,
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
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            let base_url = self.connector_base_url_payments(req);
            // Endpoint selection mirrors HS Direct:
            // - Native 3DS (Datatrans-driven challenge, no external authentication data) OR a CIT
            //   alias registration (`is_mandate_payment`) use the redirect-capable
            //   `/v1/transactions` endpoint (both may return a 3DS redirect).
            // - Passthrough external 3DS (cavv present) and no-3DS payments use the split
            //   `/v1/transactions/authorize` endpoint that authorizes immediately, no redirect.
            // (MIT is served by the separate RepeatPayment flow -> `/v1/transactions/authorize`.)
            let native_three_ds =
                req.resource_common_data.is_three_ds() && req.request.authentication_data.is_none();
            // A Google Pay alias charge (produced by the PaymentMethodToken flow) is
            // card-like: native 3DS on the alias needs the redirect-capable
            // `/v1/transactions` endpoint, exactly like a raw-card 3DS charge.
            let is_alias_charge = matches!(
                req.request.payment_method_data,
                PaymentMethodData::PaymentMethodToken(_)
            );
            if (req.request.is_card()
                && (native_three_ds || req.request.is_mandate_payment()))
                || (is_alias_charge && native_three_ds)
            {
                Ok(format!("{base_url}/v1/transactions"))
            } else {
                Ok(format!("{base_url}/v1/transactions/authorize"))
            }
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Datatrans,
    curl_response: DatatransSyncResponse,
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
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers_without_content_type(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            let transaction_id = req
                .request
                .get_connector_transaction_id()
                .change_context(IntegrationError::MissingConnectorTransactionID { context: Default::default() })?;
            Ok(format!("{}/v1/transactions/{}", self.connector_base_url_payments(req), transaction_id))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Datatrans,
    curl_request: Json(DatatransCaptureRequest),
    curl_response: DatatransCaptureResponse,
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
            req: &RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            let transaction_id = req
                .request
                .connector_transaction_id
                .get_connector_transaction_id()
                .change_context(IntegrationError::MissingConnectorTransactionID { context: Default::default() })?;
            Ok(format!("{}/v1/transactions/{}/settle", self.connector_base_url_payments(req), transaction_id))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Datatrans,
    curl_request: Json(DatatransVoidRequest),
    curl_response: DatatransVoidResponse,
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
            req: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            let transaction_id = req.request.connector_transaction_id.clone();
            Ok(format!("{}/v1/transactions/{}/cancel", self.connector_base_url_payments(req), transaction_id))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Datatrans,
    curl_request: Json(DatatransVoidPCRequest),
    curl_response: DatatransVoidPCResponse,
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
            req: &RouterDataV2<VoidPC, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<VoidPC, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            let transaction_id = req.request.connector_transaction_id.clone();
            Ok(format!("{}/v1/transactions/{}/cancel", self.connector_base_url_payments(req), transaction_id))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Datatrans,
    curl_request: Json(DatatransRefundRequest),
    curl_response: DatatransRefundResponse,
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
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            let transaction_id = req.request.connector_transaction_id.clone();
            Ok(format!("{}/v1/transactions/{}/credit", self.connector_base_url_refunds(req), transaction_id))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Datatrans,
    curl_response: DatatransRefundSyncResponse,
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
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers_without_content_type(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            let refund_transaction_id = req.request.connector_refund_id.clone();
            Ok(format!("{}/v1/transactions/{}", self.connector_base_url_refunds(req), refund_transaction_id))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Datatrans,
    curl_request: Json(DatatransClientAuthRequest),
    curl_response: DatatransClientAuthResponse,
    flow_name: ClientAuthenticationToken,
    resource_common_data: MerchantAuthenticationFlowData,
    flow_request: ClientAuthenticationTokenRequestData,
    flow_response: PaymentsResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<ClientAuthenticationToken, MerchantAuthenticationFlowData, ClientAuthenticationTokenRequestData, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<ClientAuthenticationToken, MerchantAuthenticationFlowData, ClientAuthenticationTokenRequestData, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            Ok(format!("{}/v1/transactions/secureFields", self.connector_base_url_merchant_auth(req)))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Datatrans,
    curl_request: Json(DatatransSetupMandateRequest<T>),
    curl_response: DatatransSetupMandateResponse,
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
            req: &RouterDataV2<SetupMandate, PaymentFlowData, SetupMandateRequestData<T>, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<SetupMandate, PaymentFlowData, SetupMandateRequestData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            // Raw wallet zero-auth mandate setup (Apple Pay / eligible Google Pay DPAN)
            // uses the wallet-validation endpoint `POST /v1/transactions/validate`.
            // Card / alias registration keeps the redirect-capable `/v1/transactions`
            // endpoint (createAlias + native 3DS), never the split authorize endpoint.
            let base_url = self.connector_base_url_payments(req);
            let path = if datatrans::uses_wallet_validate(&req.request.payment_method_data) {
                "/v1/transactions/validate"
            } else {
                "/v1/transactions"
            };
            Ok(format!("{}{path}", base_url.trim_end_matches('/')))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Datatrans,
    curl_request: Json(DatatransRepeatPaymentRequest<T>),
    curl_response: DatatransRepeatPaymentResponse,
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
            req: &RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            // MIT charges the stored alias via the split authorize endpoint (no redirect):
            // the alias was already 3DS-authenticated at SetupMandate time.
            Ok(format!("{}/v1/transactions/authorize", self.connector_base_url_payments(req)))
        }
    }
);

// PaymentMethodToken (Google Pay alias tokenization) Flow — converts the Google Pay
// wallet payload into a Datatrans alias via POST /v1/aliases/tokenize, so the
// subsequent Authorize can charge it as an `ALIAS` card with native 3DS support.
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Datatrans,
    curl_request: Json(DatatransTokenizeRequest),
    curl_response: DatatransTokenizeResponse,
    flow_name: PaymentMethodToken,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentMethodTokenizationData<T>,
    flow_response: PaymentMethodTokenResponse,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<PaymentMethodToken, PaymentFlowData, PaymentMethodTokenizationData<T>, PaymentMethodTokenResponse>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<PaymentMethodToken, PaymentFlowData, PaymentMethodTokenizationData<T>, PaymentMethodTokenResponse>,
        ) -> CustomResult<String, IntegrationError> {
            Ok(format!("{}/v1/aliases/tokenize", self.connector_base_url_payments(req)))
        }
    }
);

fn get_datatrans_signature_elements_from_header(
    headers: &std::collections::HashMap<String, String>,
) -> Result<(String, String), error_stack::Report<errors::WebhookError>> {
    let security_header = headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("Datatrans-Signature"))
        .map(|(_, value)| value.as_str())
        .ok_or_else(|| report!(errors::WebhookError::WebhookSignatureNotFound))?;

    let mut timestamp = None;
    let mut signature = None;

    for element in security_header.split(',') {
        let (key, value) = element
            .split_once('=')
            .ok_or_else(|| report!(errors::WebhookError::WebhookSourceVerificationFailed))?;

        match key.trim() {
            "t" => timestamp = Some(value.trim().to_string()),
            "s0" => signature = Some(value.trim().to_string()),
            _ => {}
        }
    }

    let timestamp =
        timestamp.ok_or_else(|| report!(errors::WebhookError::WebhookSignatureNotFound))?;
    if timestamp.is_empty() || !timestamp.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(
            report!(errors::WebhookError::WebhookSourceVerificationFailed)
                .attach_printable("Invalid Datatrans webhook timestamp"),
        );
    }
    let signature = signature
        .filter(|signature| !signature.is_empty())
        .ok_or_else(|| report!(errors::WebhookError::WebhookSignatureNotFound))?;

    Ok((timestamp, signature))
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::webhooks::IncomingWebhook for Datatrans<T>
{
    fn sample_webhook_body(&self) -> &'static [u8] {
        br#"{"transactionId":"271230071053486664","merchantId":"1234523456","type":"payment","status":"settled","currency":"USD","refno":"pay_YHCQAjnO4Gsq9sEv1kis_1","paymentMethod":"VIS","detail":{"authorize":{"amount":6000,"acquirerAuthorizationCode":"050103"},"settle":{"amount":6000}},"card":{"masked":"411111xxxxxx1111","expiryMonth":"06","expiryYear":"28","info":{"brand":"VISA","type":"debit","usage":"consumer","country":"US","issuer":""}},"history":[{"action":"authorize","autoSettle":true,"amount":6000,"source":"api","date":"2026-11-19T04:10:53Z","success":true,"ip":"69.36.10.169"}]}"#
    }

    fn get_webhook_source_verification_signature(
        &self,
        request: &RequestDetails,
        _connector_webhook_secret: &ConnectorWebhookSecrets,
    ) -> Result<Vec<u8>, error_stack::Report<errors::WebhookError>> {
        let (_, signature) = get_datatrans_signature_elements_from_header(&request.headers)?;

        hex::decode(signature).change_context(errors::WebhookError::WebhookSourceVerificationFailed)
    }

    fn get_webhook_source_verification_message(
        &self,
        request: &RequestDetails,
        _connector_webhook_secrets: &ConnectorWebhookSecrets,
    ) -> Result<Vec<u8>, error_stack::Report<errors::WebhookError>> {
        let (timestamp, _) = get_datatrans_signature_elements_from_header(&request.headers)?;

        let mut message = timestamp.as_bytes().to_vec();
        message.extend_from_slice(&request.body);

        Ok(message)
    }

    fn verify_webhook_source(
        &self,
        request: RequestDetails,
        connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
    ) -> Result<bool, error_stack::Report<errors::WebhookError>> {
        let algorithm = crypto::HmacSha256;

        let connector_webhook_secrets = connector_webhook_secret
            .ok_or_else(|| report!(errors::WebhookError::WebhookVerificationSecretNotFound))
            .attach_printable("Missing webhook secret for Datatrans verification")?;

        let raw_key = hex::decode(&connector_webhook_secrets.secret)
            .change_context(errors::WebhookError::WebhookVerificationSecretInvalid)
            .attach_printable("Failed to decode hex webhook secret for Datatrans")?;

        if raw_key.is_empty() {
            return Err(
                report!(errors::WebhookError::WebhookVerificationSecretInvalid)
                    .attach_printable("Decoded Datatrans webhook secret is empty"),
            );
        }

        let signature =
            self.get_webhook_source_verification_signature(&request, &connector_webhook_secrets)?;

        let message =
            self.get_webhook_source_verification_message(&request, &connector_webhook_secrets)?;

        algorithm
            .verify_signature(&raw_key, &signature, &message)
            .change_context(errors::WebhookError::WebhookSourceVerificationFailed)
            .attach_printable("Webhook source verification failed for datatrans connector")
    }

    fn get_event_type(
        &self,
        request: RequestDetails,
    ) -> Result<EventType, error_stack::Report<errors::WebhookError>> {
        let webhook_body: DatatransSyncResponse = request
            .body
            .parse_struct("DatatransWebhook")
            .change_context(errors::WebhookError::WebhookBodyDecodingFailed)?;

        let event_type =
            datatrans::get_datatrans_event_type(webhook_body.transaction_type, webhook_body.status);

        Ok(event_type)
    }

    fn get_webhook_resource_object(
        &self,
        request: RequestDetails,
    ) -> Result<
        Box<dyn hyperswitch_masking::ErasedMaskSerialize>,
        error_stack::Report<errors::WebhookError>,
    > {
        let webhook_body: DatatransSyncResponse = request
            .body
            .parse_struct("DatatransWebhook")
            .change_context(errors::WebhookError::WebhookBodyDecodingFailed)?;

        Ok(Box::new(webhook_body))
    }

    fn get_webhook_event_reference(
        &self,
        request: RequestDetails,
    ) -> Result<Option<WebhookResourceReference>, error_stack::Report<errors::WebhookError>> {
        let webhook_body: DatatransSyncResponse = request
            .body
            .parse_struct("DatatransWebhook")
            .change_context(errors::WebhookError::WebhookBodyDecodingFailed)?;

        let webhook_resource_reference = match webhook_body.transaction_type {
            DatatransTransactionType::Payment | DatatransTransactionType::CardCheck => {
                WebhookResourceReference::Payment(PaymentWebhookReference {
                    connector_transaction_id: Some(webhook_body.transaction_id),
                    merchant_transaction_id: None,
                    connector_preprocessing_id: None,
                })
            }
            DatatransTransactionType::Credit => {
                WebhookResourceReference::Refund(RefundWebhookReference {
                    connector_refund_id: Some(webhook_body.transaction_id),
                    merchant_refund_id: None,
                    connector_transaction_id: None,
                    merchant_transaction_id: None,
                })
            }
        };

        Ok(Some(webhook_resource_reference))
    }

    fn process_payment_webhook(
        &self,
        request: RequestDetails,
        _connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
        _event_context: Option<EventContext>,
    ) -> Result<WebhookDetailsResponse, error_stack::Report<errors::WebhookError>> {
        let webhook_body: DatatransSyncResponse = request
            .body
            .parse_struct("DatatransWebhook")
            .change_context(errors::WebhookError::WebhookBodyDecodingFailed)?;

        let (resource_id, status, connector_response_reference_id, connector_mandate_id): (
            Option<ResponseId>,
            AttemptStatus,
            Option<String>,
            Option<String>,
        ) = match &webhook_body.transaction_type {
            DatatransTransactionType::Payment | DatatransTransactionType::CardCheck => Ok((
                Some(ResponseId::ConnectorTransactionId(
                    webhook_body.transaction_id.clone(),
                )),
                datatrans::sync_attempt_status(
                    &webhook_body.transaction_type,
                    webhook_body.status.clone(),
                ),
                webhook_body.detail.as_ref().and_then(|d| {
                    d.authorize
                        .as_ref()
                        .and_then(|a| a.acquirer_authorization_code.clone())
                        .or_else(|| {
                            d.settle
                                .as_ref()
                                .and_then(|s| s.acquirer_authorization_code.clone())
                        })
                }),
                webhook_body
                    .card
                    .as_ref()
                    .and_then(|card| card.alias.as_ref())
                    .map(|alias| alias.peek().clone()),
            )),

            DatatransTransactionType::Credit => {
                Err(errors::WebhookError::WebhookBodyDecodingFailed)
            }
        }?;

        let mandate_reference = connector_mandate_id.map(|mandate_id| {
            Box::new(MandateReference {
                connector_mandate_id: Some(mandate_id.into()),
                payment_method_id: None,
                connector_mandate_request_reference_id: None,
                mandate_metadata: None,
            })
        });

        Ok(WebhookDetailsResponse {
            raw_connector_status: None,
            amount: None,
            connector_returned_payment_method_details: None,
            resource_id,
            status,
            connector_response_reference_id,
            connector_request_reference_id: None,
            mandate_reference,
            error_code: None,
            error_message: None,
            error_reason: None,
            raw_connector_response: Some(String::from_utf8_lossy(&request.body).to_string()),
            status_code: 200,
            response_headers: None,
            captured_money: None,
            network_txn_id: None,
            payment_method_update: None,
            sender_payment_instrument_id: None,
        })
    }

    fn process_refund_webhook(
        &self,
        request: RequestDetails,
        _connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
    ) -> Result<RefundWebhookDetailsResponse, error_stack::Report<errors::WebhookError>> {
        let webhook_body: DatatransRefundSyncResponse = request
            .body
            .parse_struct("DatatransWebhook")
            .change_context(errors::WebhookError::WebhookBodyDecodingFailed)?;

        let (connector_refund_id, status): (Option<String>, RefundStatus) =
            match &webhook_body.transaction_type {
                DatatransTransactionType::Payment | DatatransTransactionType::CardCheck => {
                    Err(errors::WebhookError::WebhookBodyDecodingFailed)
                }
                DatatransTransactionType::Credit => Ok((
                    Some(webhook_body.transaction_id.clone()),
                    datatrans::sync_refund_status(
                        &webhook_body.transaction_type,
                        webhook_body.status.clone(),
                    ),
                )),
            }?;

        Ok(RefundWebhookDetailsResponse {
            raw_connector_status: None,
            connector_refund_id,
            merchant_transaction_id: None,
            status,
            connector_response_reference_id: None,
            error_code: None,
            error_message: None,
            raw_connector_response: Some(String::from_utf8_lossy(&request.body).to_string()),
            status_code: 200,
            response_headers: None,
        })
    }
}

macros::macro_connector_flow_status_impls!(
    connector: Datatrans,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    not_implemented: [
        IncrementalAuthorization,
        CreateOrder,
        ServerSessionAuthenticationToken,
        Accept,
        DefendDispute,
        SubmitEvidence,
        ServerAuthenticationToken,
        PreAuthenticate,
        Authenticate,
        PostAuthenticate,
        MandateRevoke,
        CreateConnectorCustomer,
        GetConnectorCustomer,
    ],
    not_supported: [
        VoidPostRefund,
    ],
);
