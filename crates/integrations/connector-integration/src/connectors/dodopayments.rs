pub mod transformers;

use std::fmt::Debug;

use base64::Engine;
use common_enums::{AttemptStatus, CurrencyUnit, DisputeStage, DisputeStatus, RefundStatus};
use common_utils::{
    consts::{BASE64_ENGINE, NO_ERROR_CODE, NO_ERROR_MESSAGE},
    crypto::{self, VerifySignature},
    errors::CustomResult,
    events,
    ext_traits::ByteSliceExt,
};
use domain_types::{
    connector_flow::{
        Authorize, Dsync, MandateRevoke, MandateSync, PSync, RSync, Refund, RepeatPayment,
        ServerSessionAuthenticationToken, SetupMandate,
    },
    connector_types::{
        ConnectorWebhookSecrets, DisputeFlowData, DisputeSyncData, DisputeSyncResponseData,
        DisputeWebhookDetailsResponse, DisputeWebhookReference, EventContext, EventType,
        MandateReference, MandateReferenceId, MandateRevokeRequestData, MandateRevokeResponseData,
        MandateSyncRequestData, MandateSyncResponseData, MandateWebhookReference, PaymentFlowData,
        PaymentWebhookReference, PaymentsAuthorizeData, PaymentsResponseData, PaymentsSyncData,
        RefundFlowData, RefundSyncData, RefundWebhookDetailsResponse, RefundWebhookReference,
        RefundsData, RefundsResponseData, RepeatPaymentData, RequestDetails, ResponseId,
        ServerSessionAuthenticationTokenRequestData, ServerSessionAuthenticationTokenResponseData,
        SetupMandateRequestData, WebhookDetailsResponse, WebhookResourceReference,
    },
    errors,
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    payment_method_data::PaymentMethodDataTypes,
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_response_types::Response,
    types::Connectors,
    utils::is_payment_failure,
};
use error_stack::{report, ResultExt};
use hyperswitch_masking::{ExposeInterface, Mask, Maskable, PeekInterface};
use interfaces::{
    api::ConnectorCommon, connector_integration_v2::ConnectorIntegrationV2, connector_types,
    decode::BodyDecoding,
};
use serde::Serialize;
use transformers::{
    self as dodopayments, DodopaymentsAuthorizeRequest,
    DodopaymentsAuthorizeRequest as DodopaymentsSetupMandateRequest, DodopaymentsAuthorizeResponse,
    DodopaymentsAuthorizeResponse as DodopaymentsSetupMandateResponse,
    DodopaymentsMandateRevokeRequest, DodopaymentsMandateRevokeResponse,
    DodopaymentsMandateRevokeResponse as DodopaymentsMandateSyncResponse,
    DodopaymentsPSyncResponse, DodopaymentsRSyncResponse, DodopaymentsRefundRequest,
    DodopaymentsRefundResponse, DodopaymentsRepeatPaymentRequest,
    DodopaymentsRepeatPaymentResponse, DodopaymentsServerSessionAuthenticationTokenRequest,
    DodopaymentsServerSessionAuthenticationTokenResponse, DodopaymentsSessionToken,
    DodopaymentsWebhookBody, DodopaymentsWebhookData,
    DodopaymentsWebhookDispute as DodopaymentsDisputeSyncResponse, DodopaymentsWebhookHeaders,
};

use crate::{connectors::macros, types::ResponseRouterData, with_error_response_body};

pub(crate) mod headers {
    pub(crate) const API_KEY: &str = "api-key";
    pub(crate) const AUTHORIZATION: &str = "Authorization";
    pub(crate) const CONTENT_TYPE: &str = "Content-Type";
    pub(crate) const USER_AGENT: &str = "User-Agent";
    pub(crate) const RETRY_AFTER: &str = "retry-after";
    pub(crate) const IDEMPOTENCY_KEY: &str = "Idempotency-Key";
    // Standard Webhooks headers on every incoming webhook.
    pub(crate) const WEBHOOK_ID: &str = "webhook-id";
    pub(crate) const WEBHOOK_SIGNATURE: &str = "webhook-signature";
    pub(crate) const WEBHOOK_TIMESTAMP: &str = "webhook-timestamp";
}

/// Dodo's rate limiter answers with HTTP 429, an empty body, and a
/// `retry-after` header in seconds. Observed on `test.dodopayments.com` with
/// `x-envoy-ratelimited: true`, and confirmed by Dodo, who add that the request
/// is rejected before it reaches the API, so nothing is created.
const TOO_MANY_REQUESTS: u16 = 429;

/// Error codes from Dodo's "Refunds" error reference that fail the refund: the
/// amount is below Dodo's minimum (`LINE_ITEM_REFUND_AMOUNT_TOO_LOW`), the
/// payment had a zero amount (`ZERO_AMOUNT_PAYMENT_REFUND_NOT_ALLOWED`), the
/// refund window has closed (`REFUND_WINDOW_EXPIRED`), or the item is not on the
/// payment (`LINE_ITEM_NOT_FOUND`: "The item ID is not part of the referenced
/// payment"). A retry of an already-processed refund never returns these,
/// except `REFUND_WINDOW_EXPIRED`: a retry that crosses the window boundary
/// could. It is kept terminal deliberately, because a refund first requested
/// after the window is far more common and would otherwise stay pending forever.
/// `PARTIAL_REFUND_NOT_ALLOWED` is terminal too. Dodo returns it for a partial
/// refund on an INR payment that its India partner has not verified yet, which
/// takes 5 to 10 days. It applies only when the merchant settles in another
/// currency. No refund is created. A retry of a partial refund that already
/// went through cannot return it, because that refund was allowed. Leaving it
/// pending would leave a refund with no Dodo `refund_id`, which RSync can never
/// resolve.
const REFUND_REJECTION_CODES: [&str; 12] = [
    "LINE_ITEM_REFUND_AMOUNT_TOO_LOW",
    "ZERO_AMOUNT_PAYMENT_REFUND_NOT_ALLOWED",
    "REFUND_WINDOW_EXPIRED",
    "LINE_ITEM_NOT_FOUND",
    "PARTIAL_REFUND_NOT_ALLOWED",
    "PAYMENT_ALREADY_REFUNDED",
    "PAYMENT_HAS_BEEN_REFUNDED",
    "NOTHING_TO_REFUND",
    "LINE_ITEM_FULLY_REFUNDED",
    "REFUND_AMOUNT_EXCEEDS_PAID_AMOUNT",
    "LINE_ITEM_REFUND_AMOUNT_TOO_HIGH",
    "EXISTING_REFUND_REQUEST_PROCESSING",
];

/// The Payment Confirmation host sits behind a CloudFront WAF that answers any
/// request without a `User-Agent` header with an HTML 403 ("Request blocked"),
/// and reqwest sends none by default (observed on api.custom.hs.dodopayments.com,
/// 2026-11-23; the same confirm body with any User-Agent succeeds).
const DODOPAYMENTS_USER_AGENT: &str = "hyperswitch-prism";

macros::create_amount_converter_wrapper!(connector_name: Dodopayments, amount_type: MinorUnit);

macros::create_all_prerequisites!(
    connector_name: Dodopayments,
    generic_type: T,
    api: [
        (
            flow: ServerSessionAuthenticationToken,
            request_body: DodopaymentsServerSessionAuthenticationTokenRequest,
            response_body: DodopaymentsServerSessionAuthenticationTokenResponse,
            router_data: RouterDataV2<ServerSessionAuthenticationToken, MerchantAuthenticationFlowData, ServerSessionAuthenticationTokenRequestData, ServerSessionAuthenticationTokenResponseData>,
        ),
        (
            flow: Authorize,
            request_body: DodopaymentsAuthorizeRequest<T>,
            response_body: DodopaymentsAuthorizeResponse,
            router_data: RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ),
        (
            flow: PSync,
            response_body: DodopaymentsPSyncResponse,
            router_data: RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ),
        (
            flow: Refund,
            request_body: DodopaymentsRefundRequest,
            response_body: DodopaymentsRefundResponse,
            router_data: RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ),
        (
            flow: RSync,
            response_body: DodopaymentsRSyncResponse,
            router_data: RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
        ),
        (
            flow: SetupMandate,
            request_body: DodopaymentsSetupMandateRequest<T>,
            response_body: DodopaymentsSetupMandateResponse,
            router_data: RouterDataV2<SetupMandate, PaymentFlowData, SetupMandateRequestData<T>, PaymentsResponseData>,
        ),
        (
            flow: RepeatPayment,
            request_body: DodopaymentsRepeatPaymentRequest,
            response_body: DodopaymentsRepeatPaymentResponse,
            router_data: RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>,
        ),
        (
            flow: MandateRevoke,
            request_body: DodopaymentsMandateRevokeRequest,
            response_body: DodopaymentsMandateRevokeResponse,
            router_data: RouterDataV2<MandateRevoke, PaymentFlowData, MandateRevokeRequestData, MandateRevokeResponseData>,
        ),
        (
            flow: MandateSync,
            response_body: DodopaymentsMandateSyncResponse,
            router_data: RouterDataV2<MandateSync, PaymentFlowData, MandateSyncRequestData, MandateSyncResponseData>,
        ),
        (
            flow: Dsync,
            response_body: DodopaymentsDisputeSyncResponse,
            router_data: RouterDataV2<Dsync, DisputeFlowData, DisputeSyncData, DisputeSyncResponseData>,
        )
    ],
    amount_converters: [],
    member_functions: {
        pub fn build_headers<F, FCD, Req, Res>(
            &self,
            req: &RouterDataV2<F, FCD, Req, Res>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            let mut header = vec![
                (
                    headers::CONTENT_TYPE.to_string(),
                    self.common_get_content_type().to_string().into(),
                ),
                (
                    headers::USER_AGENT.to_string(),
                    DODOPAYMENTS_USER_AGENT.to_string().into(),
                ),
            ];
            let mut auth_header = self.get_auth_header(&req.connector_config)?;
            header.append(&mut auth_header);
            Ok(header)
        }

        pub fn connector_base_url_merchant_auth<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, MerchantAuthenticationFlowData, Req, Res>,
        ) -> &'a str {
            &req.resource_common_data.connectors.dodopayments.base_url
        }

        pub fn connector_base_url_payments<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, PaymentFlowData, Req, Res>,
        ) -> &'a str {
            &req.resource_common_data.connectors.dodopayments.base_url
        }

        pub fn confirm_headers<F, Req, Res>(
            &self,
            req: &RouterDataV2<F, PaymentFlowData, Req, Res>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            let session = DodopaymentsSessionToken::try_from(&req.resource_common_data)?;
            Ok(vec![
                (
                    headers::CONTENT_TYPE.to_string(),
                    self.common_get_content_type().to_string().into(),
                ),
                (
                    headers::API_KEY.to_string(),
                    session.publishable_key.expose().into_masked(),
                ),
                (
                    headers::USER_AGENT.to_string(),
                    DODOPAYMENTS_USER_AGENT.to_string().into(),
                ),
            ])
        }

        pub fn confirm_url<F, Req, Res>(
            &self,
            req: &RouterDataV2<F, PaymentFlowData, Req, Res>,
        ) -> CustomResult<String, errors::IntegrationError> {
            // `connectors` already carries a `secondary_base_url` override from
            // `ConnectorSpecificConfig::Dodopayments` (merged via
            // `connector_config_override_patch`), so this reads the effective URL.
            let secondary_base_url = req
                .resource_common_data
                .connectors
                .dodopayments
                .secondary_base_url
                .as_deref()
                .ok_or(errors::IntegrationError::InvalidConnectorConfig {
                    config: "secondary_base_url",
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(
                            "dodopayments: the Payment Confirmation API URL (secondary_base_url) is not configured"
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                })?;
            let session = DodopaymentsSessionToken::try_from(&req.resource_common_data)?;
            Ok(format!(
                "{secondary_base_url}/payments/{}/confirm",
                session.payment_id
            ))
        }

        pub fn confirm_error_response(
            &self,
            res: Response,
            event_builder: Option<&mut events::Event>,
        ) -> CustomResult<ErrorResponse, errors::ConnectorError> {
            let response: dodopayments::DodopaymentsConfirmErrorResponse =
                match res.response.parse_struct("DodopaymentsConfirmErrorResponse") {
                    Ok(response) => response,
                    Err(_) => {
                        return crate::utils::handle_json_response_deserialization_failure(
                            res,
                            "dodopayments",
                        );
                    }
                };

            with_error_response_body!(event_builder, response);

            let typed_connector_response =
                macros::serialize_typed_connector_payload(&response, "typed_connector_response");
            let error = response.error;
            Ok(ErrorResponse {
                status_code: res.status_code,
                code: error.code,
                message: error
                    .message
                    .clone()
                    .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                reason: error.message,
                // An error from the confirm call does not by itself decide the
                // payment; PSync reads the outcome.
                attempt_status: None,
                typed_connector_response,
                ..Default::default()
            })
        }

        pub fn connector_base_url_disputes<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, DisputeFlowData, Req, Res>,
        ) -> &'a str {
            &req.resource_common_data.connectors.dodopayments.base_url
        }

        pub fn connector_base_url_refunds<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, RefundFlowData, Req, Res>,
        ) -> &'a str {
            &req.resource_common_data.connectors.dodopayments.base_url
        }
    }
);

// =============================================================================
// FLOW IMPLEMENTATIONS
// =============================================================================

// POST {base_url}/checkouts creates the confirmed checkout session and the
// payment; Authorize later confirms it on the secondary host.
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2, get_headers],
    connector: Dodopayments,
    curl_request: Json(DodopaymentsServerSessionAuthenticationTokenRequest),
    curl_response: DodopaymentsServerSessionAuthenticationTokenResponse,
    flow_name: ServerSessionAuthenticationToken,
    resource_common_data: MerchantAuthenticationFlowData,
    flow_request: ServerSessionAuthenticationTokenRequestData,
    flow_response: ServerSessionAuthenticationTokenResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_url(
            &self,
            req: &RouterDataV2<ServerSessionAuthenticationToken, MerchantAuthenticationFlowData, ServerSessionAuthenticationTokenRequestData, ServerSessionAuthenticationTokenResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            Ok(format!("{}/checkouts", self.connector_base_url_merchant_auth(req)))
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ServerSessionAuthentication for Dodopayments<T>
{
}

// POST {secondary_base_url}/payments/{payment_id}/confirm sends the card to the
// Payment Confirmation API. That host authenticates with the per-session
// `publishable_key` (`api-key` header), not the merchant's Bearer API key, so
// `build_headers` is not used here.
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type],
    connector: Dodopayments,
    curl_request: Json(DodopaymentsAuthorizeRequest),
    curl_response: DodopaymentsAuthorizeResponse,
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
            self.confirm_headers(req)
        }

        fn get_url(
            &self,
            req: &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            self.confirm_url(req)
        }

        fn get_error_response_v2(
            &self,
            res: Response,
            event_builder: Option<&mut events::Event>,
            _connector_config: &ConnectorSpecificConfig,
        ) -> CustomResult<ErrorResponse, errors::ConnectorError> {
            self.confirm_error_response(res, event_builder)
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentAuthorizeV2<T> for Dodopayments<T>
{
}

// GET {base_url}/payments/{payment_id} - the source of truth for payment status.
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2, get_headers],
    connector: Dodopayments,
    curl_response: DodopaymentsPSyncResponse,
    flow_name: PSync,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsSyncData,
    flow_response: PaymentsResponseData,
    http_method: Get,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_url(
            &self,
            req: &RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            let payment_id = req.request.get_connector_transaction_id().change_context(
                errors::IntegrationError::MissingRequiredField {
                    field_name: "connector_transaction_id",
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(
                            "dodopayments: PSync needs the payment_id returned by Authorize"
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                },
            )?;
            Ok(format!(
                "{}/payments/{payment_id}",
                self.connector_base_url_payments(req)
            ))
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentSyncV2 for Dodopayments<T>
{
    fn validate_psync_reference_id(
        &self,
        data: &PaymentsSyncData,
        _payment_flow_data: &PaymentFlowData,
    ) -> CustomResult<(), errors::IntegrationError> {
        // PSync looks the payment up by its Dodo payment_id only.
        connector_types::validate_psync_connector_transaction_id(data)
    }
}

// POST {base_url}/refunds
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type],
    connector: Dodopayments,
    curl_request: Json(DodopaymentsRefundRequest),
    curl_response: DodopaymentsRefundResponse,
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
            let mut header = self.build_headers(req)?;
            let merchant_refund_id = &req.resource_common_data.connector_request_reference_id;
            if !merchant_refund_id.is_empty() {
                header.push((
                    headers::IDEMPOTENCY_KEY.to_string(),
                    merchant_refund_id.clone().into(),
                ));
            }
            Ok(header)
        }

        fn get_url(
            &self,
            req: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            Ok(format!("{}/refunds", self.connector_base_url_refunds(req)))
        }

        fn get_error_response_v2(
            &self,
            res: Response,
            event_builder: Option<&mut events::Event>,
            connector_config: &ConnectorSpecificConfig,
        ) -> CustomResult<ErrorResponse, errors::ConnectorError> {
            let mut error = self.build_error_response(res, event_builder, connector_config)?;
            // A documented refund rejection or a rate-limited request fails the
            // refund, because neither creates one.
            if error.status_code == TOO_MANY_REQUESTS
                || REFUND_REJECTION_CODES.contains(&error.code.as_str())
            {
                error.attempt_status = Some(FlowStatus::Refund(RefundStatus::Failure));
            } else if error.code == "IDEMPOTENCY_OUTCOME_UNKNOWN" {
                error.attempt_status = Some(FlowStatus::Refund(RefundStatus::ManualReview));
            }
            Ok(error)
        }

        fn get_5xx_error_response(
            &self,
            res: Response,
            event_builder: Option<&mut events::Event>,
            _connector_config: &ConnectorSpecificConfig,
        ) -> CustomResult<ErrorResponse, errors::ConnectorError> {
            if let Some(event) = event_builder {
                event.set_connector_response(&serde_json::json!({"status_code": res.status_code}));
            }
            Ok(ErrorResponse {
                status_code: res.status_code,
                code: res.status_code.to_string(),
                message: reqwest::StatusCode::from_u16(res.status_code)
                    .ok()
                    .and_then(|status| status.canonical_reason())
                    .unwrap_or(NO_ERROR_MESSAGE)
                    .to_string(),
                reason: String::from_utf8(res.response.to_vec()).ok(),
                attempt_status: matches!(res.status_code, 500 | 502)
                    .then_some(FlowStatus::Refund(RefundStatus::ManualReview)),
                ..Default::default()
            })
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RefundV2 for Dodopayments<T>
{
}

// GET {base_url}/refunds/{refund_id}
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2, get_headers],
    connector: Dodopayments,
    curl_response: DodopaymentsRSyncResponse,
    flow_name: RSync,
    resource_common_data: RefundFlowData,
    flow_request: RefundSyncData,
    flow_response: RefundsResponseData,
    http_method: Get,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_url(
            &self,
            req: &RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            let refund_id = &req.request.connector_refund_id;
            // An empty id would hit GET /refunds/, the list endpoint.
            if refund_id.is_empty() {
                return Err(crate::utils::missing_field_err("connector_refund_id")());
            }
            Ok(format!(
                "{}/refunds/{refund_id}",
                self.connector_base_url_refunds(req)
            ))
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RefundSyncV2 for Dodopayments<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type],
    connector: Dodopayments,
    curl_request: Json(DodopaymentsSetupMandateRequest),
    curl_response: DodopaymentsSetupMandateResponse,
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
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            self.confirm_headers(req)
        }

        fn get_url(
            &self,
            req: &RouterDataV2<SetupMandate, PaymentFlowData, SetupMandateRequestData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            self.confirm_url(req)
        }

        fn get_error_response_v2(
            &self,
            res: Response,
            event_builder: Option<&mut events::Event>,
            _connector_config: &ConnectorSpecificConfig,
        ) -> CustomResult<ErrorResponse, errors::ConnectorError> {
            self.confirm_error_response(res, event_builder)
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::SetupMandateV2<T> for Dodopayments<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Dodopayments,
    curl_request: Json(DodopaymentsRepeatPaymentRequest),
    curl_response: DodopaymentsRepeatPaymentResponse,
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
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            let mut header = self.build_headers(req)?;
            let merchant_transaction_id = &req.resource_common_data.connector_request_reference_id;
            if !merchant_transaction_id.is_empty() {
                header.push((
                    headers::IDEMPOTENCY_KEY.to_string(),
                    merchant_transaction_id.clone().into(),
                ));
            }
            Ok(header)
        }

        fn get_url(
            &self,
            req: &RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            let subscription_id = match &req.request.mandate_reference {
                MandateReferenceId::ConnectorMandateId(connector_mandate) => {
                    connector_mandate.get_connector_mandate_id()
                }
                MandateReferenceId::NetworkMandateId(_)
                | MandateReferenceId::NetworkTokenWithNTI(_) => None,
            }
            .ok_or_else(crate::utils::missing_field_err("connector_mandate_id"))?;
            Ok(format!(
                "{}/subscriptions/{subscription_id}/charge",
                self.connector_base_url_payments(req)
            ))
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RepeatPaymentV2<T> for Dodopayments<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2, get_headers],
    connector: Dodopayments,
    curl_request: Json(DodopaymentsMandateRevokeRequest),
    curl_response: DodopaymentsMandateRevokeResponse,
    flow_name: MandateRevoke,
    resource_common_data: PaymentFlowData,
    flow_request: MandateRevokeRequestData,
    flow_response: MandateRevokeResponseData,
    http_method: Patch,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_url(
            &self,
            req: &RouterDataV2<MandateRevoke, PaymentFlowData, MandateRevokeRequestData, MandateRevokeResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            let subscription_id = req
                .request
                .connector_mandate_id
                .as_ref()
                .ok_or_else(crate::utils::missing_field_err("connector_mandate_id"))?
                .peek();
            Ok(format!(
                "{}/subscriptions/{subscription_id}",
                self.connector_base_url_payments(req)
            ))
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::MandateRevokeV2 for Dodopayments<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2, get_headers],
    connector: Dodopayments,
    curl_response: DodopaymentsMandateSyncResponse,
    flow_name: MandateSync,
    resource_common_data: PaymentFlowData,
    flow_request: MandateSyncRequestData,
    flow_response: MandateSyncResponseData,
    http_method: Get,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_url(
            &self,
            req: &RouterDataV2<MandateSync, PaymentFlowData, MandateSyncRequestData, MandateSyncResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            Ok(format!(
                "{}/subscriptions/{}",
                self.connector_base_url_payments(req),
                req.request.connector_mandate_id.peek()
            ))
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::MandateSyncV2 for Dodopayments<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2, get_headers],
    connector: Dodopayments,
    curl_response: DodopaymentsDisputeSyncResponse,
    flow_name: Dsync,
    resource_common_data: DisputeFlowData,
    flow_request: DisputeSyncData,
    flow_response: DisputeSyncResponseData,
    http_method: Get,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_url(
            &self,
            req: &RouterDataV2<Dsync, DisputeFlowData, DisputeSyncData, DisputeSyncResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            Ok(format!(
                "{}/disputes/{}",
                self.connector_base_url_disputes(req),
                req.request.connector_dispute_id
            ))
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::DisputeSyncV2 for Dodopayments<T>
{
}

// =============================================================================
// CONNECTOR COMMON IMPLEMENTATION
// =============================================================================
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> ConnectorCommon
    for Dodopayments<T>
{
    fn id(&self) -> &'static str {
        "dodopayments"
    }

    fn get_currency_unit(&self) -> CurrencyUnit {
        CurrencyUnit::Minor
    }

    fn common_get_content_type(&self) -> &'static str {
        "application/json"
    }

    fn base_url<'a>(&self, connectors: &'a Connectors) -> &'a str {
        &connectors.dodopayments.base_url
    }

    fn get_auth_header(
        &self,
        auth_type: &ConnectorSpecificConfig,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
        let auth = dodopayments::DodopaymentsAuthType::try_from(auth_type).change_context(
            errors::IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            },
        )?;
        Ok(vec![(
            headers::AUTHORIZATION.to_string(),
            format!("Bearer {}", auth.api_key.expose()).into_masked(),
        )])
    }

    fn build_error_response(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        _connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, errors::ConnectorError> {
        // The empty 429 body would otherwise be reported as "Unsupported response type".
        if res.status_code == TOO_MANY_REQUESTS {
            let retry_after = res
                .headers
                .as_ref()
                .and_then(|response_headers| response_headers.get(headers::RETRY_AFTER))
                .and_then(|value| value.to_str().ok())
                .map(|seconds| format!("Retry after {seconds} seconds"));
            return Ok(ErrorResponse {
                status_code: res.status_code,
                code: res.status_code.to_string(),
                message: "Too many requests".to_string(),
                reason: retry_after,
                attempt_status: None,
                ..Default::default()
            });
        }

        // A non-JSON body (e.g. an HTML 5xx page from an upstream proxy) becomes an
        // ErrorResponse carrying the raw body. JSON matching neither Dodo error
        // shape (`{}` or another API's error body) stays a deserialization failure.
        let response: dodopayments::DodopaymentsErrorResponse =
            match res.response.parse_struct("DodopaymentsErrorResponse") {
                Ok(response) => response,
                Err(_) => {
                    return crate::utils::handle_json_response_deserialization_failure(
                        res,
                        "dodopayments",
                    );
                }
            };

        with_error_response_body!(event_builder, response);

        let (code, message) = match &response {
            dodopayments::DodopaymentsErrorResponse::Coded { code, message } => {
                (code.clone(), message.clone())
            }
            // The 401 body carries only a message, so there is no Dodo code.
            dodopayments::DodopaymentsErrorResponse::Unauthenticated { error } => {
                (NO_ERROR_CODE.to_string(), Some(error.clone()))
            }
        };

        Ok(ErrorResponse {
            status_code: res.status_code,
            code,
            message: message
                .clone()
                .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
            reason: message,
            // This path is shared by every flow, so it never decides a terminal
            // status; a flow that needs one sets it in its own error handling.
            attempt_status: None,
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
    for Dodopayments<T>
{
}

// ===== CONNECTOR SERVICE TRAIT IMPLEMENTATION =====
// Aggregate trait - composes all other connector traits.
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ConnectorServiceTrait<T> for Dodopayments<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ValidationTrait for Dodopayments<T>
{
    fn should_do_session_token(
        &self,
        _connector_feature_data: Option<&hyperswitch_masking::Secret<String>>,
    ) -> bool {
        true // POST /checkouts (ServerSessionAuthenticationToken) creates the payment before Authorize confirms it
    }

    fn should_do_order_create(&self) -> bool {
        false // No separate order resource; the checkout session is created in the session-token step
    }
}

// Dodo signs webhooks per Standard Webhooks: `webhook-signature` carries
// `v1,base64(HMAC-SHA256(key, "{webhook-id}.{webhook-timestamp}.{raw body}"))`,
// where `key` is the merchant's webhook secret without its `whsec_` prefix,
// base64-decoded.
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::webhooks::IncomingWebhook for Dodopayments<T>
{
    /// The signed content `{webhook-id}.{webhook-timestamp}.{raw body}`. The
    /// body bytes are used exactly as received, never re-serialized.
    fn get_webhook_source_verification_message(
        &self,
        request: &RequestDetails,
        _connector_webhook_secret: &ConnectorWebhookSecrets,
    ) -> Result<Vec<u8>, error_stack::Report<errors::WebhookError>> {
        let webhook_headers = DodopaymentsWebhookHeaders::try_from(&request.headers)?;
        Ok([
            webhook_headers.webhook_id.as_bytes(),
            b".",
            webhook_headers.webhook_timestamp.as_bytes(),
            b".",
            &request.body,
        ]
        .concat())
    }

    /// Verified when any `v1` entry of `webhook-signature` matches, as Dodo's
    /// webhook guide specifies (the header may hold several, e.g. while a secret
    /// is rotated). Every entry is checked with `HmacSha256::verify_signature`,
    /// which compares in constant time.
    ///
    /// The 5-minute `webhook-timestamp` tolerance of the Standard Webhooks
    /// libraries is not enforced: this service is stateless and its caller may
    /// hand it a stored delivery long after receipt, so a fixed window would
    /// reject authentic events. The timestamp is still authenticated (it is part
    /// of the signed content), and replay protection stays with the caller's
    /// `webhook-id` de-duplication.
    fn verify_webhook_source(
        &self,
        request: RequestDetails,
        connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
    ) -> Result<bool, error_stack::Report<errors::WebhookError>> {
        let connector_webhook_secrets = connector_webhook_secret
            .filter(|secrets| !secrets.secret.is_empty())
            .ok_or_else(|| report!(errors::WebhookError::WebhookVerificationSecretNotFound))?;

        // The secret is `whsec_<base64 key>`; without the prefix it is the
        // base64 key itself.
        let key = BASE64_ENGINE
            .decode(
                connector_webhook_secrets
                    .secret
                    .strip_prefix(b"whsec_")
                    .unwrap_or(&connector_webhook_secrets.secret),
            )
            .change_context(errors::WebhookError::WebhookVerificationSecretInvalid)?;
        // An empty HMAC key is public knowledge, so it can never verify.
        if key.is_empty() {
            return Err(report!(
                errors::WebhookError::WebhookVerificationSecretInvalid
            ));
        }

        let webhook_headers = DodopaymentsWebhookHeaders::try_from(&request.headers)?;
        let message =
            self.get_webhook_source_verification_message(&request, &connector_webhook_secrets)?;

        let mut verified = false;
        for candidate in &webhook_headers.v1_signatures {
            // An entry that is not valid base64 can never match.
            let Ok(signature) = BASE64_ENGINE.decode(candidate) else {
                continue;
            };
            verified |= crypto::HmacSha256
                .verify_signature(&key, &signature, &message)
                .change_context(errors::WebhookError::WebhookSourceVerificationFailed)?;
        }
        Ok(verified)
    }

    fn get_event_type(
        &self,
        request: RequestDetails,
    ) -> Result<EventType, error_stack::Report<errors::WebhookError>> {
        let webhook: DodopaymentsWebhookBody = request
            .body
            .parse_struct("DodopaymentsWebhookBody")
            .change_context(errors::WebhookError::WebhookEventTypeNotFound)?;
        Ok(EventType::from(webhook.event_type))
    }

    fn get_webhook_event_reference(
        &self,
        request: RequestDetails,
    ) -> Result<Option<WebhookResourceReference>, error_stack::Report<errors::WebhookError>> {
        let webhook: DodopaymentsWebhookBody = request
            .body
            .parse_struct("DodopaymentsWebhookBody")
            .change_context(errors::WebhookError::WebhookReferenceIdNotFound)?;

        let reference = match webhook.data {
            DodopaymentsWebhookData::Payment(payment) => {
                WebhookResourceReference::Payment(PaymentWebhookReference {
                    connector_transaction_id: Some(payment.payment_id),
                    merchant_transaction_id: payment
                        .metadata
                        .and_then(|metadata| metadata.merchant_transaction_id),
                    connector_preprocessing_id: None,
                })
            }
            DodopaymentsWebhookData::Refund(refund) => {
                WebhookResourceReference::Refund(RefundWebhookReference {
                    connector_refund_id: Some(refund.refund_id),
                    merchant_refund_id: refund
                        .metadata
                        .and_then(|metadata| metadata.merchant_refund_id),
                    connector_transaction_id: Some(refund.payment_id),
                    // The Refund object carries the refund's own metadata, not
                    // the payment's merchant_transaction_id.
                    merchant_transaction_id: None,
                })
            }
            DodopaymentsWebhookData::Subscription(subscription) => {
                WebhookResourceReference::Mandate(MandateWebhookReference {
                    connector_mandate_id: Some(subscription.subscription_id),
                    merchant_transaction_id: subscription
                        .metadata
                        .and_then(|metadata| metadata.merchant_transaction_id),
                })
            }
            DodopaymentsWebhookData::Dispute(dispute) => {
                WebhookResourceReference::Dispute(DisputeWebhookReference {
                    connector_dispute_id: Some(dispute.dispute_id),
                    connector_transaction_id: Some(dispute.payment_id),
                })
            }
            DodopaymentsWebhookData::Other => return Ok(None),
        };
        Ok(Some(reference))
    }

    fn process_payment_webhook(
        &self,
        request: RequestDetails,
        _connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
        _event_context: Option<EventContext>,
    ) -> Result<WebhookDetailsResponse, error_stack::Report<errors::WebhookError>> {
        let webhook: DodopaymentsWebhookBody = request
            .body
            .parse_struct("DodopaymentsWebhookBody")
            .change_context(errors::WebhookError::WebhookBodyDecodingFailed)?;
        let payment = match webhook.data {
            DodopaymentsWebhookData::Payment(payment) => payment,
            DodopaymentsWebhookData::Subscription(subscription) => {
                return Ok(WebhookDetailsResponse {
                    raw_connector_status: None,
                    amount: None,
                    resource_id: Some(
                        subscription
                            .payment_id
                            .map_or(ResponseId::NoResponseId, ResponseId::ConnectorTransactionId),
                    ),
                    status: AttemptStatus::Unspecified,
                    connector_response_reference_id: None,
                    connector_request_reference_id: subscription
                        .metadata
                        .and_then(|metadata| metadata.merchant_transaction_id),
                    mandate_reference: Some(Box::new(MandateReference {
                        connector_mandate_id: Some(subscription.subscription_id),
                        payment_method_id: subscription.payment_method_id,
                        connector_mandate_request_reference_id: None,
                        mandate_metadata: None,
                    })),
                    error_code: None,
                    error_message: None,
                    error_reason: None,
                    raw_connector_response: Some(
                        String::from_utf8_lossy(&request.body).to_string(),
                    ),
                    status_code: 200,
                    response_headers: None,
                    captured_money: None,
                    network_txn_id: None,
                    payment_method_update: None,
                    sender_payment_instrument_id: None,
                    connector_returned_payment_method_details: None,
                });
            }
            DodopaymentsWebhookData::Refund(_)
            | DodopaymentsWebhookData::Dispute(_)
            | DodopaymentsWebhookData::Other => {
                return Err(report!(errors::WebhookError::WebhookResourceObjectNotFound))
                    .attach_printable(
                    "dodopayments: expected a Payment or Subscription payload (data.payload_type)",
                );
            }
        };

        // `status` is nullable on Dodo's Payment object. A payment without a
        // status is not decided yet, as in PSync.
        let status = payment
            .status
            .map_or(AttemptStatus::Pending, AttemptStatus::from);
        let money =
            DodopaymentsAmountConvertor::convert_back(payment.total_amount, payment.currency)
                .change_context(errors::WebhookError::WebhookAmountConversionFailed {
                    reason: "dodopayments: failed to convert the payment total_amount".to_string(),
                })?;
        let (error_code, error_message, error_reason) = if is_payment_failure(status) {
            (
                Some(
                    payment
                        .error_code
                        .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                ),
                Some(
                    payment
                        .error_message
                        .clone()
                        .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                ),
                payment.error_message,
            )
        } else {
            (None, None, None)
        };

        Ok(WebhookDetailsResponse {
            raw_connector_status: None,
            amount: Some(money.clone()),
            resource_id: Some(ResponseId::ConnectorTransactionId(payment.payment_id)),
            status,
            connector_response_reference_id: None,
            // The id Authorize's checkout step put in `metadata`.
            connector_request_reference_id: payment
                .metadata
                .and_then(|metadata| metadata.merchant_transaction_id),
            mandate_reference: None,
            error_code,
            error_message,
            error_reason,
            raw_connector_response: Some(String::from_utf8_lossy(&request.body).to_string()),
            status_code: 200,
            response_headers: None,
            // Dodo captures automatically, so a charged payment captured its total.
            captured_money: (status == AttemptStatus::Charged).then_some(money),
            network_txn_id: None,
            payment_method_update: None,
            sender_payment_instrument_id: None,
            connector_returned_payment_method_details: None,
        })
    }

    fn process_refund_webhook(
        &self,
        request: RequestDetails,
        _connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
    ) -> Result<RefundWebhookDetailsResponse, error_stack::Report<errors::WebhookError>> {
        let webhook: DodopaymentsWebhookBody = request
            .body
            .parse_struct("DodopaymentsWebhookBody")
            .change_context(errors::WebhookError::WebhookBodyDecodingFailed)?;
        let DodopaymentsWebhookData::Refund(refund) = webhook.data else {
            return Err(report!(errors::WebhookError::WebhookResourceObjectNotFound))
                .attach_printable("dodopayments: expected a Refund payload (data.payload_type)");
        };

        let status = RefundStatus::from(refund.status);
        // The Refund object carries no error code or message.
        let (error_code, error_message) = if crate::utils::is_refund_failure(status) {
            (
                Some(NO_ERROR_CODE.to_string()),
                Some(NO_ERROR_MESSAGE.to_string()),
            )
        } else {
            (None, None)
        };

        let (merchant_transaction_id, merchant_refund_id) = refund
            .metadata
            .map(|metadata| {
                (
                    metadata.merchant_transaction_id,
                    metadata.merchant_refund_id,
                )
            })
            .unwrap_or_default();

        Ok(RefundWebhookDetailsResponse {
            raw_connector_status: None,
            connector_refund_id: Some(refund.refund_id),
            merchant_transaction_id,
            status,
            connector_response_reference_id: merchant_refund_id,
            error_code,
            error_message,
            raw_connector_response: Some(String::from_utf8_lossy(&request.body).to_string()),
            status_code: 200,
            response_headers: None,
        })
    }

    fn process_dispute_webhook(
        &self,
        request: RequestDetails,
        _connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
    ) -> Result<DisputeWebhookDetailsResponse, error_stack::Report<errors::WebhookError>> {
        let webhook: DodopaymentsWebhookBody = request
            .body
            .parse_struct("DodopaymentsWebhookBody")
            .change_context(errors::WebhookError::WebhookBodyDecodingFailed)?;
        let DodopaymentsWebhookData::Dispute(dispute) = webhook.data else {
            return Err(report!(errors::WebhookError::WebhookResourceObjectNotFound))
                .attach_printable("dodopayments: expected a Dispute payload (data.payload_type)");
        };

        Ok(DisputeWebhookDetailsResponse {
            amount: dispute.amount,
            currency: dispute.currency,
            dispute_id: dispute.dispute_id,
            status: DisputeStatus::try_from(dispute.dispute_status)?,
            stage: DisputeStage::try_from(dispute.dispute_stage)?,
            connector_response_reference_id: Some(dispute.payment_id),
            dispute_message: dispute.reason_title,
            raw_connector_response: Some(String::from_utf8_lossy(&request.body).to_string()),
            status_code: 200,
            response_headers: None,
            connector_reason_code: dispute.network_reason_code,
            additional_details: None,
        })
    }

    /// Field-probe fixture built from the documented example event and the
    /// documented Payment fields; not a captured delivery.
    fn sample_webhook_body(&self) -> &'static [u8] {
        br#"{"business_id":"bus_H4ekzPSlcg","type":"payment.succeeded","timestamp":"2024-01-15T10:30:00Z","data":{"payload_type":"Payment","payment_id":"pay_test456","status":"succeeded","total_amount":2999,"currency":"USD","error_code":null,"error_message":null,"metadata":{"merchant_transaction_id":"probe_txn_001"}}}"#
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::VerifyRedirectResponse for Dodopayments<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::verification::SourceVerification for Dodopayments<T>
{
}

// ===== PAYOUT TRAIT IMPLEMENTATIONS =====
// Emits payout marker-trait impls and default no-op ConnectorIntegrationV2
// impls for all PayoutXxxV2 flows.
crate::connectors::macros::macro_connector_payout_implementation!(
    connector: Dodopayments,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize]
);

crate::connectors::macros::macro_connector_flow_status_impls!(
    connector: Dodopayments,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    not_implemented: [
        Accept,
        ClientAuthenticationToken,
        CreateConnectorCustomer,
        DefendDispute,
        GetConnectorCustomer,
        PaymentMethodToken,
        ServerAuthenticationToken,
        SubmitEvidence
    ],
    // No separate capture or void; no order resource or incremental
    // authorization; Dodo runs 3DS itself (`next_action.redirect_to_url`).
    not_supported: [
        Capture,
        Void,
        VoidPC,
        VoidPostRefund,
        CreateOrder,
        IncrementalAuthorization,
        PreAuthenticate,
        Authenticate,
        PostAuthenticate
    ],
);

#[cfg(test)]
mod tests {
    use domain_types::{
        connector_types::{
            ConnectorWebhookSecrets, DisputeWebhookReference, EventType, HttpMethod,
            MandateReference, MandateWebhookReference, PaymentWebhookReference,
            RefundWebhookReference, RequestDetails, ResponseId, WebhookResourceReference,
        },
        errors::WebhookError,
        payment_method_data::DefaultPCIHolder,
    };
    use interfaces::webhooks::IncomingWebhook;

    use super::Dodopayments;

    // Known-answer vector, cross-checked with Python's hmac/hashlib/base64:
    // key = b"dodopayments-webhook-test-key-32".
    const SECRET: &str = "whsec_ZG9kb3BheW1lbnRzLXdlYmhvb2stdGVzdC1rZXktMzI=";
    const WEBHOOK_ID: &str = "msg_2Xk7fR9vLq3mZt8Hn1Wc";
    const WEBHOOK_TIMESTAMP: &str = "1731705121";
    const PAYMENT_BODY: &[u8] = br#"{"business_id":"bus_H4ekzPSlcg","type":"payment.succeeded","timestamp":"2024-11-15T21:12:01Z","data":{"payload_type":"Payment","payment_id":"pay_2Xk7fR9vLq3mZt8Hn1Wc","status":"succeeded","total_amount":2999,"currency":"USD","error_code":null,"error_message":null,"metadata":{"merchant_transaction_id":"mti_kat_001"}}}"#;
    const SIGNATURE: &str = "v1,5jvlEIu/tSFtWJyzuUBzzniZQ18OE4ZhjhWKtQ8rVUk=";

    fn request(headers: &[(&str, &str)], body: &[u8]) -> RequestDetails {
        RequestDetails {
            method: HttpMethod::Post,
            uri: None,
            headers: headers
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            body: body.to_vec(),
            query_params: None,
        }
    }

    fn signed(signature: &str, body: &[u8]) -> RequestDetails {
        request(
            &[
                ("webhook-id", WEBHOOK_ID),
                ("Webhook-Timestamp", WEBHOOK_TIMESTAMP),
                ("webhook-signature", signature),
            ],
            body,
        )
    }

    fn secret(secret: &str) -> Option<ConnectorWebhookSecrets> {
        Some(ConnectorWebhookSecrets {
            secret: secret.as_bytes().to_vec(),
            additional_secret: None,
        })
    }

    #[test]
    fn webhook_signature_known_answer() {
        let connector = Dodopayments::<DefaultPCIHolder>::new();
        let verify = |request: RequestDetails, webhook_secret: Option<ConnectorWebhookSecrets>| {
            connector.verify_webhook_source(request, webhook_secret, None)
        };

        assert!(matches!(
            verify(signed(SIGNATURE, PAYMENT_BODY), secret(SECRET)),
            Ok(true)
        ));
        // Standard Webhooks' published example (docs.svix.com, "Verifying
        // manually"), an independent check of the signing scheme.
        assert!(matches!(
            verify(
                request(
                    &[
                        ("webhook-id", "msg_loFOjxBNrRLzqYUf"),
                        ("webhook-timestamp", "1731705121"),
                        (
                            "webhook-signature",
                            "v1,rAvfW3dJ/X/qxhsaXPOyyCGmRKsaKWcsNccKXlIktD0="
                        ),
                    ],
                    br#"{"event_type":"ping","data":{"success":true}}"#,
                ),
                secret("whsec_plJ3nmyCDGBKInavdOK15jsl"),
            ),
            Ok(true)
        ));
        // During secret rotation any matching `v1` entry verifies; other
        // versions and non-base64 entries are skipped.
        assert!(matches!(
            verify(
                signed(
                    &format!("v2,abc v1,not-base64! v1,rAvfW3dJ/X/qxhsaXPOyyCGmRKsaKWcsNccKXlIktD0= {SIGNATURE}"),
                    PAYMENT_BODY,
                ),
                secret(SECRET),
            ),
            Ok(true)
        ));
        // Tampered body (total_amount 2999 -> 2998) and wrong key.
        assert!(matches!(
            verify(
                signed(
                    SIGNATURE,
                    &String::from_utf8_lossy(PAYMENT_BODY)
                        .replace("2999", "2998")
                        .into_bytes(),
                ),
                secret(SECRET),
            ),
            Ok(false)
        ));
        assert!(matches!(
            verify(
                signed(SIGNATURE, PAYMENT_BODY),
                secret("whsec_plJ3nmyCDGBKInavdOK15jsl")
            ),
            Ok(false)
        ));
        // Missing secret or headers are errors, never a verified webhook.
        assert!(matches!(
            verify(signed(SIGNATURE, PAYMENT_BODY), None),
            Err(ref error)
                if matches!(error.current_context(), WebhookError::WebhookVerificationSecretNotFound)
        ));
        assert!(matches!(
            verify(signed(SIGNATURE, PAYMENT_BODY), secret("whsec_")),
            Err(ref error)
                if matches!(error.current_context(), WebhookError::WebhookVerificationSecretInvalid)
        ));
        assert!(matches!(
            verify(
                request(
                    &[
                        ("webhook-id", WEBHOOK_ID),
                        ("webhook-timestamp", WEBHOOK_TIMESTAMP)
                    ],
                    PAYMENT_BODY,
                ),
                secret(SECRET),
            ),
            Err(ref error)
                if matches!(error.current_context(), WebhookError::WebhookSignatureNotFound)
        ));
        assert!(matches!(
            verify(
                request(
                    &[
                        ("webhook-timestamp", WEBHOOK_TIMESTAMP),
                        ("webhook-signature", SIGNATURE)
                    ],
                    PAYMENT_BODY,
                ),
                secret(SECRET),
            ),
            Err(ref error)
                if matches!(error.current_context(), WebhookError::WebhookMissingRequiredField { .. })
        ));
    }

    #[test]
    fn webhook_events_map_to_references() {
        let connector = Dodopayments::<DefaultPCIHolder>::new();
        let payment = request(&[], PAYMENT_BODY);
        assert!(matches!(
            connector.get_event_type(payment.clone()),
            Ok(EventType::PaymentIntentSuccess)
        ));
        assert!(matches!(
            connector.get_webhook_event_reference(payment.clone()),
            Ok(Some(WebhookResourceReference::Payment(PaymentWebhookReference {
                connector_transaction_id: Some(ref payment_id),
                merchant_transaction_id: Some(ref merchant_transaction_id),
                ..
            }))) if payment_id == "pay_2Xk7fR9vLq3mZt8Hn1Wc" && merchant_transaction_id == "mti_kat_001"
        ));
        assert!(matches!(
            connector.process_payment_webhook(payment, None, None, None),
            Ok(ref details)
                if details.status == common_enums::AttemptStatus::Charged
                    && details.captured_money.is_some()
                    && details.error_code.is_none()
        ));

        let refund = request(
            &[],
            br#"{"business_id":"bus_H4ekzPSlcg","type":"refund.failed","timestamp":"2024-11-15T21:12:01Z","data":{"payload_type":"Refund","refund_id":"ref_1","payment_id":"pay_1","status":"failed","amount":100,"currency":"USD","metadata":{"merchant_refund_id":"mrf_1"}}}"#,
        );
        assert!(matches!(
            connector.get_event_type(refund.clone()),
            Ok(EventType::RefundFailure)
        ));
        assert!(matches!(
            connector.get_webhook_event_reference(refund.clone()),
            Ok(Some(WebhookResourceReference::Refund(RefundWebhookReference {
                connector_refund_id: Some(ref refund_id),
                merchant_refund_id: Some(ref merchant_refund_id),
                connector_transaction_id: Some(ref payment_id),
                ..
            }))) if refund_id == "ref_1" && merchant_refund_id == "mrf_1" && payment_id == "pay_1"
        ));
        assert!(matches!(
            connector.process_refund_webhook(refund, None, None),
            Ok(ref details)
                if details.status == common_enums::RefundStatus::Failure
                    && details.error_code.is_some()
        ));

        let license_key = request(
            &[],
            br#"{"business_id":"bus_H4ekzPSlcg","type":"license_key.created","timestamp":"2024-11-15T21:12:01Z","data":{"payload_type":"LicenseKey","id":"lic_1"}}"#,
        );
        assert!(matches!(
            connector.get_event_type(license_key.clone()),
            Ok(EventType::IncomingWebhookEventUnspecified)
        ));
        assert!(matches!(
            connector.get_webhook_event_reference(license_key),
            Ok(None)
        ));
    }

    #[test]
    fn subscription_events_carry_the_mandate() {
        let connector = Dodopayments::<DefaultPCIHolder>::new();
        let body = |event_type: &str, payment_id: &str| {
            format!(
                r#"{{"business_id":"bus_1","type":"{event_type}","timestamp":"2026-12-24T07:39:31Z","data":{{"payload_type":"Subscription","subscription_id":"sub_1","status":"active","payment_id":{payment_id},"payment_method_id":"pm_1","on_demand":false,"metadata":{{"merchant_transaction_id":"mti_1"}}}}}}"#
            )
        };
        for (event_type, expected) in [
            ("subscription.active", EventType::MandateActive),
            ("subscription.renewed", EventType::MandateActive),
            ("subscription.on_hold", EventType::MandateFailed),
            ("subscription.cancelled", EventType::MandateRevoked),
        ] {
            let event = request(&[], body(event_type, "null").as_bytes());
            assert_eq!(connector.get_event_type(event.clone()).ok(), Some(expected));
            assert!(matches!(
                connector.get_webhook_event_reference(event),
                Ok(Some(WebhookResourceReference::Mandate(MandateWebhookReference {
                    connector_mandate_id: Some(ref subscription_id),
                    merchant_transaction_id: Some(ref merchant_transaction_id),
                }))) if subscription_id == "sub_1" && merchant_transaction_id == "mti_1"
            ));
        }

        let renewed = request(&[], body("subscription.renewed", r#""pay_1""#).as_bytes());
        assert!(matches!(
            connector.process_payment_webhook(renewed, None, None, None),
            Ok(ref details)
                if details.status == common_enums::AttemptStatus::Unspecified
                    && matches!(details.resource_id, Some(ResponseId::ConnectorTransactionId(ref id)) if id == "pay_1")
                    && matches!(
                        details.mandate_reference.as_deref(),
                        Some(MandateReference { connector_mandate_id: Some(ref mandate), payment_method_id: Some(ref pm), .. })
                            if mandate == "sub_1" && pm == "pm_1"
                    )
        ));
    }

    #[test]
    fn dispute_opened_is_read() {
        let connector = Dodopayments::<DefaultPCIHolder>::new();
        let dispute = request(
            &[],
            br#"{"business_id":"bus_1","type":"dispute.opened","timestamp":"2026-12-24T07:46:14Z","data":{"payload_type":"Dispute","dispute_id":"dp_1","payment_id":"pay_1","amount":"1404","currency":"EUR","dispute_stage":"dispute","dispute_status":"dispute_opened","reason":"customer_initiated","reason_title":"Customer canceled the payment with their bank","network_reason_code":null}}"#,
        );
        assert!(matches!(
            connector.get_event_type(dispute.clone()),
            Ok(EventType::DisputeOpened)
        ));
        assert!(matches!(
            connector.get_webhook_event_reference(dispute.clone()),
            Ok(Some(WebhookResourceReference::Dispute(DisputeWebhookReference {
                connector_dispute_id: Some(ref dispute_id),
                connector_transaction_id: Some(ref payment_id),
            }))) if dispute_id == "dp_1" && payment_id == "pay_1"
        ));
        assert!(matches!(
            connector.process_dispute_webhook(dispute, None, None),
            Ok(ref details)
                if details.dispute_id == "dp_1"
                    && details.status == common_enums::DisputeStatus::DisputeOpened
                    && details.stage == common_enums::DisputeStage::Dispute
                    && details.currency == common_enums::Currency::EUR
                    && details.amount.to_string() == "1404"
        ));
    }

    #[test]
    fn every_dispute_event_is_a_dispute_trigger() {
        let connector = Dodopayments::<DefaultPCIHolder>::new();
        let cases = [
            ("dispute.opened", "dispute_opened", EventType::DisputeOpened),
            (
                "dispute.expired",
                "dispute_expired",
                EventType::DisputeExpired,
            ),
            (
                "dispute.accepted",
                "dispute_accepted",
                EventType::DisputeAccepted,
            ),
            (
                "dispute.cancelled",
                "dispute_cancelled",
                EventType::DisputeCancelled,
            ),
            (
                "dispute.challenged",
                "dispute_challenged",
                EventType::DisputeChallenged,
            ),
            ("dispute.won", "dispute_won", EventType::DisputeWon),
            ("dispute.lost", "dispute_lost", EventType::DisputeLost),
        ];
        for (event, status, expected) in cases {
            let body = format!(
                r#"{{"business_id":"bus_1","type":"{event}","timestamp":"2026-12-24T07:46:14Z","data":{{"payload_type":"Dispute","dispute_id":"dp_1","payment_id":"pay_1","amount":"1404","currency":"EUR","dispute_stage":"dispute","dispute_status":"{status}","reason":"customer_initiated","reason_title":null,"network_reason_code":null}}}}"#
            );
            let dispute = request(&[], body.as_bytes());
            assert_eq!(
                connector.get_event_type(dispute.clone()).ok(),
                Some(expected),
                "{event}"
            );
            assert!(
                matches!(
                    connector.get_webhook_event_reference(dispute),
                    Ok(Some(WebhookResourceReference::Dispute(DisputeWebhookReference {
                        connector_dispute_id: Some(ref dispute_id),
                        connector_transaction_id: Some(ref payment_id),
                    }))) if dispute_id == "dp_1" && payment_id == "pay_1"
                ),
                "{event}"
            );
        }
    }

    /// Error bodies the test hosts returned for an invalid key (captured 2026-11-20),
    /// plus the documented `{code, message}` shape.
    #[test]
    fn error_bodies_parse() {
        use super::transformers::{DodopaymentsConfirmErrorResponse, DodopaymentsErrorResponse};

        // test.dodopayments.com, HTTP 401
        assert!(matches!(
            serde_json::from_str::<DodopaymentsErrorResponse>(r#"{"error": "Unauthorized"}"#),
            Ok(DodopaymentsErrorResponse::Unauthenticated { error }) if error == "Unauthorized"
        ));
        // Documented shape (Dodo "Error Codes" reference)
        assert!(matches!(
            serde_json::from_str::<DodopaymentsErrorResponse>(
                r#"{"code":"PAYMENT_ALREADY_REFUNDED","message":null}"#
            ),
            Ok(DodopaymentsErrorResponse::Coded { code, message: None })
                if code == "PAYMENT_ALREADY_REFUNDED"
        ));
        // Neither shape stays a deserialization failure.
        assert!(serde_json::from_str::<DodopaymentsErrorResponse>("{}").is_err());

        // api.custom.hs.dodopayments.com (payment confirmation host), HTTP 401
        let confirm = serde_json::from_str::<DodopaymentsConfirmErrorResponse>(
            r#"{"error":{"type":"invalid_request","message":"API key not provided or invalid API key used","code":"IR_01"}}"#,
        );
        assert!(matches!(confirm, Ok(ref body) if body.error.code == "IR_01"));
    }

    /// The rate limiter's 429 (empty body, `retry-after`), captured on
    /// test.dodopayments.com. It gets its own error, and fails a refund.
    #[test]
    fn rate_limited_response() {
        use common_enums::RefundStatus;
        use domain_types::{
            connector_flow::Refund,
            connector_types::{RefundFlowData, RefundsData, RefundsResponseData},
            router_data::{ConnectorSpecificConfig, FlowStatus},
            router_response_types::Response,
        };
        use hyperswitch_masking::Secret;
        use interfaces::{api::ConnectorCommon, connector_integration_v2::ConnectorIntegrationV2};
        use reqwest::header::{HeaderMap, HeaderValue};

        let connector = Dodopayments::<DefaultPCIHolder>::new();
        let config = ConnectorSpecificConfig::Dodopayments {
            api_key: Secret::new("api_key".to_string()),
            product_id: Secret::new("pdt_test".to_string()),
            base_url: None,
            secondary_base_url: None,
            merchant_config_currency: Some("USD".to_string()),
            subscription_product_id: None,
        };
        let response = || {
            let mut headers = HeaderMap::new();
            headers.insert("retry-after", HeaderValue::from_static("1"));
            headers.insert("x-envoy-ratelimited", HeaderValue::from_static("true"));
            Response {
                headers: Some(headers),
                response: bytes::Bytes::new(),
                status_code: 429,
            }
        };

        assert!(matches!(
            connector.build_error_response(response(), None, &config),
            Ok(ref error) if error.code == "429"
                && error.message == "Too many requests"
                && error.reason.as_deref() == Some("Retry after 1 seconds")
                && error.attempt_status.is_none()
        ));
        assert!(matches!(
            <Dodopayments<DefaultPCIHolder> as ConnectorIntegrationV2<
                Refund,
                RefundFlowData,
                RefundsData,
                RefundsResponseData,
            >>::get_error_response_v2(connector, response(), None, &config),
            Ok(ref error)
                if matches!(error.attempt_status, Some(FlowStatus::Refund(RefundStatus::Failure)))
        ));
    }

    #[test]
    fn refund_errors_with_idempotency_key() {
        use common_enums::RefundStatus;
        use domain_types::{
            connector_flow::Refund,
            connector_types::{RefundFlowData, RefundsData, RefundsResponseData},
            router_data::{ConnectorSpecificConfig, FlowStatus},
            router_response_types::Response,
        };
        use hyperswitch_masking::Secret;
        use interfaces::connector_integration_v2::ConnectorIntegrationV2;

        let connector = Dodopayments::<DefaultPCIHolder>::new();
        let config = ConnectorSpecificConfig::Dodopayments {
            api_key: Secret::new("api_key".to_string()),
            product_id: Secret::new("pdt_test".to_string()),
            base_url: None,
            secondary_base_url: None,
            merchant_config_currency: Some("USD".to_string()),
            subscription_product_id: None,
        };
        let status = |status_code: u16, code: &str| {
            let response = Response {
                headers: None,
                response: bytes::Bytes::from(format!(r#"{{"code":"{code}","message":"m"}}"#)),
                status_code,
            };
            <Dodopayments<DefaultPCIHolder> as ConnectorIntegrationV2<
                Refund,
                RefundFlowData,
                RefundsData,
                RefundsResponseData,
            >>::get_error_response_v2(connector, response, None, &config)
            .map(|error| error.attempt_status)
        };

        for code in [
            "PAYMENT_ALREADY_REFUNDED",
            "LINE_ITEM_REFUND_AMOUNT_TOO_HIGH",
            "EXISTING_REFUND_REQUEST_PROCESSING",
        ] {
            assert!(matches!(
                status(400, code),
                Ok(Some(FlowStatus::Refund(RefundStatus::Failure)))
            ));
        }
        assert!(matches!(
            status(409, "IDEMPOTENCY_KEY_IN_PROGRESS"),
            Ok(None)
        ));
        assert!(matches!(
            status(409, "IDEMPOTENCY_OUTCOME_UNKNOWN"),
            Ok(Some(FlowStatus::Refund(RefundStatus::ManualReview)))
        ));
        assert!(matches!(status(422, "IDEMPOTENCY_KEY_REUSED"), Ok(None)));
        assert!(matches!(status(400, "PAYMENT_NOT_SUCCEEDED"), Ok(None)));

        let server_error = |status_code: u16| {
            let response = Response {
                headers: None,
                response: bytes::Bytes::from_static(b"upstream connect error"),
                status_code,
            };
            <Dodopayments<DefaultPCIHolder> as ConnectorIntegrationV2<
                Refund,
                RefundFlowData,
                RefundsData,
                RefundsResponseData,
            >>::get_5xx_error_response(connector, response, None, &config)
        };
        for status_code in [500, 502] {
            assert!(matches!(
                server_error(status_code),
                Ok(ref error) if error.code == status_code.to_string()
                    && matches!(error.attempt_status, Some(FlowStatus::Refund(RefundStatus::ManualReview)))
            ));
        }
        assert!(matches!(
            server_error(503),
            Ok(ref error) if error.code == "503"
                && error.message == "Service Unavailable"
                && error.attempt_status.is_none()
        ));
    }
}
