pub mod transformers;

use std::fmt::Debug;

use common_enums::CurrencyUnit;
use common_utils::{errors::CustomResult, events, ext_traits::ByteSliceExt};
use domain_types::{
    connector_flow::{Authorize, Capture, PSync, RSync, Refund, Void},
    connector_types::{
        ConnectorWebhookSecrets, EventContext, EventType, PaymentFlowData, PaymentVoidData,
        PaymentWebhookReference, PaymentsAuthorizeData, PaymentsCaptureData, PaymentsResponseData,
        PaymentsSyncData, RawConnectorStatus, RedirectDetailsResponse, RefundFlowData,
        RefundSyncData, RefundWebhookDetailsResponse, RefundsData, RefundsResponseData,
        RequestDetails, ResponseId, WebhookDetailsResponse, WebhookResourceReference,
    },
    errors::{self, IntegrationErrorContext},
    payment_method_data::PaymentMethodDataTypes,
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_response_types::Response,
    types::Connectors,
};
use error_stack::ResultExt;
use hyperswitch_masking::{Maskable, PeekInterface};
use interfaces::{
    api::ConnectorCommon, connector_integration_v2::ConnectorIntegrationV2, connector_types,
    decode::BodyDecoding, verification::ConnectorSourceVerificationSecrets,
};
use serde::Serialize;
use transformers as pingpong;

use crate::{connectors::macros, types::ResponseRouterData, with_error_response_body};

use transformers::{
    PingpongCaptureRequest, PingpongCaptureResponse, PingpongPaymentQueryRequest,
    PingpongPaymentQueryResponse, PingpongRefundQueryRequest, PingpongRefundQueryResponse,
    PingpongRefundRequest, PingpongRefundResponse, PingpongUnifiedPayRequest,
    PingpongUnifiedPayResponse, PingpongVoidRequest, PingpongVoidResponse,
};

// =============================================================================
// PREREQUISITES
// =============================================================================
// `create_all_prerequisites!` emits the `Pingpong<T>` connector struct, the
// `PingpongRouterData` wrapper, and the per-flow `BridgeRequestResponse` impls.
// It owns the struct - do NOT also hand-declare `pub struct Pingpong<T>`.
//
// Per-flow request/response type names must be unique: the macro stamps a
// `Templating` marker struct per name, so even a shared envelope shape needs a
// distinct alias per flow (e.g. `PingpongCaptureRequest`).
macros::create_all_prerequisites!(
    connector_name: Pingpong,
    generic_type: T,
    api: [
        (
            flow: Authorize,
            request_body: PingpongUnifiedPayRequest,
            response_body: PingpongUnifiedPayResponse,
            router_data: RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ),
        (
            flow: PSync,
            request_body: PingpongPaymentQueryRequest,
            response_body: PingpongPaymentQueryResponse,
            router_data: RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ),
        (
            flow: Capture,
            request_body: PingpongCaptureRequest,
            response_body: PingpongCaptureResponse,
            router_data: RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
        ),
        (
            flow: Void,
            request_body: PingpongVoidRequest,
            response_body: PingpongVoidResponse,
            router_data: RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
        ),
        (
            flow: Refund,
            request_body: PingpongRefundRequest,
            response_body: PingpongRefundResponse,
            router_data: RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ),
        (
            flow: RSync,
            request_body: PingpongRefundQueryRequest,
            response_body: PingpongRefundQueryResponse,
            router_data: RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
        )
    ],
    amount_converters: [],
    member_functions: {
        pub fn preprocess_response_bytes<F, FCD, Req, Res>(
            &self,
            req: &RouterDataV2<F, FCD, Req, Res>,
            response: bytes::Bytes,
            status_code: u16,
        ) -> CustomResult<bytes::Bytes, errors::ConnectorError> {
            pingpong::verify_api_response(&response, &req.connector_config, status_code)?;
            Ok(response)
        }

        pub fn build_headers<F, FCD, Req, Res>(
            &self,
            req: &RouterDataV2<F, FCD, Req, Res>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            // PingPong signs the payload (SignatureKey). There is NO Authorization
            // header; `get_auth_header` returns empty after resolving credentials so
            // a missing credential still fails loudly.
            let mut header = vec![(
                "Content-Type".to_string(),
                self.common_get_content_type().to_string().into(),
            )];
            let mut auth_header = self.get_auth_header(&req.connector_config)?;
            header.append(&mut auth_header);
            Ok(header)
        }

        pub fn connector_base_url_payments<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, PaymentFlowData, Req, Res>,
        ) -> &'a str {
            req.resource_common_data.connectors.pingpong.base_url.as_ref()
        }

        pub fn connector_base_url_refunds<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, RefundFlowData, Req, Res>,
        ) -> &'a str {
            req.resource_common_data.connectors.pingpong.base_url.as_ref()
        }
    }
);

// Amounts are decimal major-unit strings ("10.00" / "100.000000"). Endpoint-
// specific precision (void 2dp, responses 6dp) is handled per-endpoint in the
// transformers; the wrapper type is StringMajorUnit / Base.
macros::create_amount_converter_wrapper!(connector_name: Pingpong, amount_type: StringMajorUnit);

// =============================================================================
// CONNECTOR COMMON IMPLEMENTATION
// =============================================================================
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> ConnectorCommon
    for Pingpong<T>
{
    fn id(&self) -> &'static str {
        "pingpong"
    }

    // Wire amounts are decimal major-unit strings. See the converter above.
    fn get_currency_unit(&self) -> CurrencyUnit {
        CurrencyUnit::Base
    }

    fn common_get_content_type(&self) -> &'static str {
        "application/json"
    }

    fn base_url<'a>(&self, connectors: &'a Connectors) -> &'a str {
        connectors.pingpong.base_url.as_ref()
    }

    // PingPong signs the payload (SignatureKey); there is NO Authorization header.
    // Still resolve credentials here so a missing credential fails loudly.
    fn get_auth_header(
        &self,
        auth_type: &ConnectorSpecificConfig,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
        let _auth = pingpong::PingpongAuthType::try_from(auth_type).change_context(
            errors::IntegrationError::FailedToObtainAuthType {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "PingPong requires acc_id, client_id, and secret_salt to sign request payloads."
                        .to_string(),
                    ),
                    suggested_action: Some(
                        "Provide the Pingpong connector configuration with all three signing credentials."
                        .to_string(),
                    ),
                    doc_url: Some(
                        "https://acquirer-api-docs-v4-en.pingpongx.com/notes/zh/integrate/overview/"
                        .to_string(),
                    ),
                },
            },
        )?;
        Ok(vec![])
    }

    fn build_error_response(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, errors::ConnectorError> {
        if pingpong::verify_api_response(&res.response, connector_config, res.status_code).is_err()
        {
            return Ok(ErrorResponse {
                code: common_utils::consts::NO_ERROR_CODE.to_string(),
                message: "PingPong HTTP error response could not be authenticated".to_string(),
                status_code: res.status_code,
                ..Default::default()
            });
        }
        // Outer envelope: {code, description, sign, signType, accId, clientId, bizContent}.
        // bizContent may be a JSON string OR an object; parse it loosely so either
        // encoding still yields the inner error detail when present.
        let response: pingpong::PingpongErrorResponse = res
            .response
            .parse_struct("PingpongErrorResponse")
            .change_context(crate::utils::response_deserialization_fail(
                res.status_code,
                "pingpong: error body did not match the documented error shape",
            ))?;

        with_error_response_body!(event_builder, response);

        // Shared by every flow (Authorize, PSync, Capture, Void, Refund, RSync).
        // An API error supplies no payment state, including on a query.
        // Preserve the existing state instead of inferring a terminal failure.
        let attempt_status: Option<FlowStatus> = None;

        let (code, message) = response.error_code_and_message();

        Ok(ErrorResponse {
            status_code: res.status_code,
            code,
            message,
            reason: response.reason(),
            attempt_status,
            typed_connector_response: macros::serialize_typed_connector_payload(
                &response,
                "typed_connector_response",
            ),
            ..Default::default()
        })
    }
}

// =============================================================================
// BODY DECODING IMPLEMENTATION
// =============================================================================
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> BodyDecoding
    for Pingpong<T>
{
}

// =============================================================================
// FLOW IMPLEMENTATIONS
// =============================================================================

// ===== Authorize: POST /v4/payment/unifiedPay =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentAuthorizeV2<T> for Pingpong<T>
{
}

// ===== PSync: POST /v4/payment/query =====
// PingPong's query accepts either `transactionId` (connector transaction id)
// or `merchantTransactionId` (UCS connector_request_reference_id). Both are
// valid lookup keys, so the reference-id pre-flight must not require the
// connector transaction id — a merchant-reference-only sync is legal and is
// what we fall back to when the attempt has not yet been linked to a
// `transactionId`.
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentSyncV2 for Pingpong<T>
{
    fn validate_psync_reference_id(
        &self,
        data: &PaymentsSyncData,
        payment_flow_data: &PaymentFlowData,
    ) -> CustomResult<(), errors::IntegrationError> {
        pingpong::resolve_query_keys(
            &data.connector_transaction_id,
            &payment_flow_data.connector_request_reference_id,
        )
        .map(|_| ())
    }
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Pingpong,
    curl_request: Json(PingpongUnifiedPayRequest),
    curl_response: PingpongUnifiedPayResponse,
    flow_name: Authorize,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsAuthorizeData<T>,
    flow_response: PaymentsResponseData,
    http_method: Post,
    preprocess_response: true,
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
            Ok(format!(
                "{}{}",
                self.connector_base_url_payments(req),
                "/v4/payment/unifiedPay"
            ))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Pingpong,
    curl_request: Json(PingpongPaymentQueryRequest),
    curl_response: PingpongPaymentQueryResponse,
    flow_name: PSync,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsSyncData,
    flow_response: PaymentsResponseData,
    http_method: Post,
    preprocess_response: true,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            self.build_headers(req)
        }

        fn get_url(
            &self,
            req: &RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            Ok(format!(
                "{}{}",
                self.connector_base_url_payments(req),
                "/v4/payment/query"
            ))
        }
    }
);

// ===== Capture: POST /v4/payment/capture =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentCapture for Pingpong<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Pingpong,
    curl_request: Json(PingpongCaptureRequest),
    curl_response: PingpongCaptureResponse,
    flow_name: Capture,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsCaptureData,
    flow_response: PaymentsResponseData,
    http_method: Post,
    preprocess_response: true,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            self.build_headers(req)
        }

        fn get_url(
            &self,
            req: &RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            Ok(format!(
                "{}{}",
                self.connector_base_url_payments(req),
                "/v4/payment/capture"
            ))
        }
    }
);

// ===== Void: POST /v4/payment/void =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentVoidV2 for Pingpong<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Pingpong,
    curl_request: Json(PingpongVoidRequest),
    curl_response: PingpongVoidResponse,
    flow_name: Void,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentVoidData,
    flow_response: PaymentsResponseData,
    http_method: Post,
    preprocess_response: true,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            self.build_headers(req)
        }

        fn get_url(
            &self,
            req: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            Ok(format!(
                "{}{}",
                self.connector_base_url_payments(req),
                "/v4/payment/void"
            ))
        }
    }
);

// ===== Refund: POST /v4/payment/refund =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RefundV2 for Pingpong<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Pingpong,
    curl_request: Json(PingpongRefundRequest),
    curl_response: PingpongRefundResponse,
    flow_name: Refund,
    resource_common_data: RefundFlowData,
    flow_request: RefundsData,
    flow_response: RefundsResponseData,
    http_method: Post,
    preprocess_response: true,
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
            Ok(format!(
                "{}{}",
                self.connector_base_url_refunds(req),
                "/v4/payment/refund"
            ))
        }
    }
);

// ===== RSync: POST /v4/refund/query =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RefundSyncV2 for Pingpong<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Pingpong,
    curl_request: Json(PingpongRefundQueryRequest),
    curl_response: PingpongRefundQueryResponse,
    flow_name: RSync,
    resource_common_data: RefundFlowData,
    flow_request: RefundSyncData,
    flow_response: RefundsResponseData,
    http_method: Post,
    preprocess_response: true,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            self.build_headers(req)
        }

        fn get_url(
            &self,
            req: &RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            Ok(format!(
                "{}{}",
                self.connector_base_url_refunds(req),
                "/v4/refund/query"
            ))
        }
    }
);

// ===== CONNECTOR SERVICE TRAIT IMPLEMENTATION =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ConnectorServiceTrait<T> for Pingpong<T>
{
}

// ===== BASE (NON-FLOW) TRAIT IMPLEMENTATIONS =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ValidationTrait for Pingpong<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::webhooks::IncomingWebhook for Pingpong<T>
{
    // A structurally valid RECHARGE notification. The field-probe
    // (`get_webhook_sample_body`) uses this to verify webhook handling is real.
    fn sample_webhook_body(&self) -> &'static [u8] {
        br#"{
    "accId": "A1",
    "clientId": "C1",
    "code": "000000",
    "description": "Transaction succeeded",
    "sign": "ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789",
    "signType": "SHA256",
    "bizContent": {
        "notifyType": "RECHARGE",
        "status": "SUCCESS",
        "transactionId": "2024050750046460",
        "merchantTransactionId": "PMT-2S7RR3K4LQ1715047351210",
        "amount": "10.00",
        "currency": "USD"
    }
}"#
    }

    // PingPong signs the notification with the SAME algorithm as every API
    // response: SHA256(salt + canonicalString(outer fields except `sign`)).
    // Constant-time, case-insensitive hex comparison (the docs uppercase both
    // sides; a lowercase-hex sender still verifies). Uses the webhook secret
    // (the signing salt).
    fn verify_webhook_source(
        &self,
        request: RequestDetails,
        connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        connector_account_details: Option<ConnectorSpecificConfig>,
    ) -> Result<bool, error_stack::Report<errors::WebhookError>> {
        let webhook_secret = connector_webhook_secret.or_else(|| match connector_account_details {
            Some(ConnectorSpecificConfig::Pingpong { secret_salt, .. }) => {
                Some(ConnectorWebhookSecrets {
                    secret: secret_salt.peek().as_bytes().to_vec(),
                    additional_secret: None,
                })
            }
            _ => None,
        });
        pingpong::webhooks::verify_webhook_source(&request, webhook_secret)
    }

    // Stateless (ParseEvent phase): decode + classify, no secrets.
    fn get_event_type(
        &self,
        request: RequestDetails,
    ) -> Result<EventType, error_stack::Report<errors::WebhookError>> {
        let classified = pingpong::webhooks::classify_notification(&request.body)?;
        Ok(pingpong::webhooks::event_type(&classified.kind))
    }

    // Stateless (ParseEvent phase): typed resource reference for the caller's
    // lookup. The default `Ok(None)` is a silent failure — overridden.
    fn get_webhook_event_reference(
        &self,
        request: RequestDetails,
    ) -> Result<Option<WebhookResourceReference>, error_stack::Report<errors::WebhookError>> {
        let classified = pingpong::webhooks::classify_notification(&request.body)?;
        let reference = match &classified.kind {
            pingpong::webhooks::PingpongNotificationKind::Payment(n) => {
                Some(pingpong::webhooks::payment_webhook_reference(n))
            }
            pingpong::webhooks::PingpongNotificationKind::Refund(n) => {
                Some(pingpong::webhooks::refund_webhook_reference(n))
            }
            // Capture and void notifications describe payment-flow operations;
            // the parent payment is the lookup key.
            pingpong::webhooks::PingpongNotificationKind::Capture(n) => {
                Some(WebhookResourceReference::Payment(PaymentWebhookReference {
                    connector_transaction_id: n.transaction_id.clone(),
                    merchant_transaction_id: n.merchant_transaction_id.clone(),
                    connector_preprocessing_id: None,
                }))
            }
            pingpong::webhooks::PingpongNotificationKind::Void(n) => {
                Some(WebhookResourceReference::Payment(PaymentWebhookReference {
                    connector_transaction_id: n.transaction_id.clone(),
                    merchant_transaction_id: n.merchant_transaction_id.clone(),
                    connector_preprocessing_id: None,
                }))
            }
        };
        Ok(reference)
    }

    // HandleEvent phase: payment-class notifications (RECHARGE, CAPTURE, VOID).
    fn process_payment_webhook(
        &self,
        request: RequestDetails,
        _connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
        _event_context: Option<EventContext>,
    ) -> Result<WebhookDetailsResponse, error_stack::Report<errors::WebhookError>> {
        let classified = pingpong::webhooks::classify_notification(&request.body)?;

        let (resource_id, status, raw_status): (
            Option<ResponseId>,
            common_enums::AttemptStatus,
            Option<String>,
        ) = match &classified.kind {
            pingpong::webhooks::PingpongNotificationKind::Payment(n) => (
                n.transaction_id
                    .clone()
                    .map(ResponseId::ConnectorTransactionId),
                n.attempt_status(),
                serde_json::to_value(n.status)
                    .ok()
                    .and_then(|status| status.as_str().map(str::to_owned)),
            ),
            pingpong::webhooks::PingpongNotificationKind::Capture(n) => (
                n.transaction_id
                    .clone()
                    .map(ResponseId::ConnectorTransactionId),
                n.attempt_status(),
                serde_json::to_value(n.status)
                    .ok()
                    .and_then(|status| status.as_str().map(str::to_owned)),
            ),
            pingpong::webhooks::PingpongNotificationKind::Void(n) => (
                n.transaction_id
                    .clone()
                    .map(ResponseId::ConnectorTransactionId),
                n.attempt_status(),
                serde_json::to_value(n.status)
                    .ok()
                    .and_then(|status| status.as_str().map(str::to_owned)),
            ),
            pingpong::webhooks::PingpongNotificationKind::Refund(_) => {
                // Wrong fan-out: the caller routed a refund notification here.
                return Err(
                    error_stack::report!(errors::WebhookError::WebhookBodyDecodingFailed)
                        .attach_printable(
                            "PingPong REFUND notification routed to process_payment_webhook",
                        ),
                );
            }
        };

        let amount = match &classified.kind {
            pingpong::webhooks::PingpongNotificationKind::Payment(n) => n
                .amount
                .clone()
                .zip(n.currency)
                .map(|(amount, currency)| {
                    common_utils::money::AmountConvertor::convert_back(
                        &common_utils::money::StringMajorUnitForConnector,
                        amount,
                        currency,
                    )
                })
                .transpose()
                .change_context(errors::WebhookError::WebhookBodyDecodingFailed)?,
            _ => None,
        };

        let merchant_transaction_id = match &classified.kind {
            pingpong::webhooks::PingpongNotificationKind::Payment(n) => {
                n.merchant_transaction_id.clone()
            }
            pingpong::webhooks::PingpongNotificationKind::Capture(n) => {
                n.merchant_transaction_id.clone()
            }
            pingpong::webhooks::PingpongNotificationKind::Void(n) => {
                n.merchant_transaction_id.clone()
            }
            pingpong::webhooks::PingpongNotificationKind::Refund(_) => None,
        };

        Ok(WebhookDetailsResponse {
            raw_connector_status: raw_status.map(|code| RawConnectorStatus {
                code: Some(code),
                message: None,
                reason: None,
            }),
            amount,
            resource_id,
            status,
            connector_response_reference_id: merchant_transaction_id.clone(),
            connector_request_reference_id: merchant_transaction_id,
            mandate_reference: None,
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
            connector_returned_payment_method_details: None,
        })
    }

    // HandleEvent phase: refund notifications (REFUND).
    fn process_refund_webhook(
        &self,
        request: RequestDetails,
        _connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
    ) -> Result<RefundWebhookDetailsResponse, error_stack::Report<errors::WebhookError>> {
        let classified = pingpong::webhooks::classify_notification(&request.body)?;

        let pingpong::webhooks::PingpongNotificationKind::Refund(n) = &classified.kind else {
            return Err(
                error_stack::report!(errors::WebhookError::WebhookBodyDecodingFailed)
                    .attach_printable(
                        "PingPong non-refund notification routed to process_refund_webhook",
                    ),
            );
        };

        Ok(RefundWebhookDetailsResponse {
            raw_connector_status: Some(RawConnectorStatus {
                code: serde_json::to_value(n.status)
                    .ok()
                    .and_then(|status| status.as_str().map(str::to_owned)),
                message: None,
                reason: None,
            }),
            connector_refund_id: n.refund_id.clone(),
            merchant_transaction_id: n.merchant_transaction_id.clone(),
            status: n.refund_status(),
            connector_response_reference_id: n.merchant_refund_id.clone(),
            error_code: None,
            error_message: None,
            raw_connector_response: Some(String::from_utf8_lossy(&request.body).to_string()),
            status_code: 200,
            response_headers: None,
        })
    }

    // HandleEvent phase: surfaced as `typed_connector_response`.
    fn get_webhook_resource_object(
        &self,
        request: RequestDetails,
    ) -> Result<
        Box<dyn hyperswitch_masking::ErasedMaskSerialize>,
        error_stack::Report<errors::WebhookError>,
    > {
        let classified = pingpong::webhooks::classify_notification(&request.body)?;
        Ok(Box::new(classified.kind))
    }

    // Ack contract (current vendor docs): 2xx + body `OK`
    // (`text/plain; charset=UTF-8`); failure = non-2xx or 2xx + `FAIL`.
    fn get_webhook_api_response(
        &self,
        _request: RequestDetails,
        _error_kind: Option<interfaces::webhooks::IncomingWebhookFlowError>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
    ) -> Result<interfaces::api::EventAckResponse, error_stack::Report<errors::WebhookError>> {
        Ok(interfaces::api::EventAckResponse {
            status_code: 200,
            headers: vec![(
                "Content-Type".to_string(),
                "text/plain; charset=UTF-8".to_string(),
            )],
            body: Some(b"OK".to_vec()),
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::VerifyRedirectResponse for Pingpong<T>
{
    fn decode_redirect_response_body(
        &self,
        request: &RequestDetails,
        _secrets: Option<ConnectorSourceVerificationSecrets>,
    ) -> CustomResult<Vec<u8>, errors::IntegrationError> {
        Ok(request.body.clone())
    }

    fn verify_redirect_response_source(
        &self,
        _request: &RequestDetails,
        _secrets: Option<ConnectorSourceVerificationSecrets>,
    ) -> CustomResult<bool, errors::IntegrationError> {
        // The browser return is unverified. Confirm the outcome through PSync
        // or a verified webhook.
        Ok(false)
    }

    fn process_redirect_response(
        &self,
        _request: &RequestDetails,
        _connector_feature_data: Option<&hyperswitch_masking::Secret<String>>,
    ) -> CustomResult<RedirectDetailsResponse, errors::IntegrationError> {
        // A return to payResultUrl only indicates that the shopper came back.
        Ok(RedirectDetailsResponse {
            resource_id: None,
            status: None,
            response_money: None,
            connector_response_reference_id: None,
            error_code: None,
            error_message: None,
            error_reason: None,
            raw_connector_response: None,
            connector_feature_data: None,
        })
    }
}

// ===== SOURCE VERIFICATION IMPLEMENTATION =====
// `VerifyRedirectResponse: SourceVerification + BodyDecoding`, so both
// supertraits must be impl'd. BodyDecoding is above; do not duplicate it.
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::verification::SourceVerification for Pingpong<T>
{
}

// ===== PAYOUT TRAIT IMPLEMENTATIONS =====
crate::connectors::macros::macro_connector_payout_implementation!(
    connector: Pingpong,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize]
);

// ===== FLOW STATUS IMPLEMENTATIONS =====
// Authorize, PSync, Capture, Void, Refund and RSync are implemented above and
// are deliberately absent from this list.
crate::connectors::macros::macro_connector_flow_status_impls!(
    connector: Pingpong,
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
        IncrementalAuthorization,
        CreateOrder,
        PostAuthenticate,
        PreAuthenticate,
        PaymentMethodToken,
        VoidPC,
        VoidPostRefund,
        RepeatPayment,
        ServerAuthenticationToken,
        ServerSessionAuthenticationToken,
        SetupMandate,
        SubmitEvidence
    ],
);
