use std::{collections::HashMap, str::FromStr, sync::RwLock, time::Duration};

use base64::Engine;
use common_enums::ApiClientError;
#[cfg(all(feature = "injector-client", feature = "log-transformations"))]
use common_utils::events::{apply_log_fields, ConnectorResponseForLogging};
#[cfg(feature = "injector-client")]
use common_utils::{
    consts::{X_API_TAG, X_API_URL, X_SESSION_ID},
    events::{maskable_headers_to_json, EventStage, MaskedSerdeValue},
    fp_utils::when,
    request::{
        ProxyEncoding, ProxyEncryptScheme, ProxyMessagePart, ProxySerializeFormat,
        ProxySignEncoding, ProxySignScheme, ProxyTransformInstruction, ProxyTransformation,
        TransportType,
    },
};
use common_utils::{
    events::{record_json_fields_on_declaring_span, record_on_declaring_span, CompiledLogFields},
    ext_traits::AsyncExt,
    lineage,
    request::{Method, Request, RequestContent},
    request_metrics::ConnectorLatencyTracker,
};
use domain_types::{
    connector_types::{ConnectorResponseHeaders, RawConnectorRequestResponse},
    errors::ApiErrorResponse,
    router_data_v2::RouterDataV2,
    router_response_types::Response,
    types::{Proxy, ProxyConfig},
    ConnectorError,
};
#[cfg(feature = "injector-client")]
use domain_types::{
    errors::{
        report_common_api_client_to_flow, report_connector_request_to_flow,
        report_connector_response_to_flow, report_kafka_client_to_flow, ConnectorFlowError,
        IntegrationErrorContext,
    },
    IntegrationError,
};
#[cfg(feature = "injector-client")]
use hyperswitch_masking::ExposeInterface;
use hyperswitch_masking::{PeekInterface, Secret};
#[cfg(feature = "injector-client")]
use injector;
pub const BASE64_ENGINE: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;
use url::Url;

/// Test context for mock server integration
#[derive(Debug, Clone)]
pub struct TestContext {
    pub session_id: String,
    pub mock_server_url: String,
}

/// Type of the vault connector
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VaultConnectorType {
    /// Proxy vault - forwards requests through a proxy (e.g., VGS forward proxy)
    Proxy,
    /// Transformation vault - transforms/tokenizes data (e.g., HyperswitchVault)
    Transformation,
}

/// Authentication credentials for vault connectors
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct VaultConnectorAuth {
    /// API key for authenticating with the vault connector
    pub api_key: Secret<String>,
    /// profile ID for authenticating with the vault connector
    pub profile_id: Secret<String>,
}

/// External Vault Proxy Related Metadata
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(untagged)]
pub enum ExternalVaultProxyMetadata {
    /// VGS proxy data variant
    VgsMetadata(VgsMetadata),
    /// HyperswitchVault data variant
    HyperswitchVaultMetadata(HyperswitchVaultMetadata),
}

/// Complete external vault proxy configuration to be serialized and sent to UCS
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct ExternalVaultProxyConfig {
    /// Type of the vault connector (e.g., Proxy or Transformation)
    pub vault_connector_type: VaultConnectorType,
    /// Name/ID of the vault connector (e.g., "vgs", "hyperswitch_vault")
    pub vault_connector_id: Option<String>,
    /// Metadata specific to the vault connector type
    pub metadata: ExternalVaultProxyMetadata,
}

/// VGS proxy data
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct VgsMetadata {
    /// External vault url
    pub proxy_url: Url,
    /// CA certificates to verify the vault server
    pub certificate: Secret<String>,
}

/// HyperswitchVault proxy data
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct HyperswitchVaultMetadata {
    /// External vault url
    pub vault_endpoint: Url,
    /// Authentication data for the vault connector
    pub vault_auth_data: VaultConnectorAuth,
    /// Optional egress proxy URL (e.g. Squid). Absent for in-cluster deployments. Unlike
    /// VGS's MITM proxy, this is a plain CONNECT-tunnel proxy, so no CA certificate is
    /// needed here.
    #[serde(default)]
    pub proxy_url: Option<Url>,
}

pub trait ConnectorRequestReference {
    fn get_connector_request_reference_id(&self) -> &str;
}

pub trait AdditionalHeaders {
    fn get_vault_headers(&self) -> Option<&HashMap<String, Secret<String>>>;

    fn get_payment_method_header(&self) -> Option<String> {
        None
    }

    fn get_payment_method_type_header(&self) -> Option<String> {
        None
    }
}

impl ConnectorRequestReference for domain_types::connector_types::PaymentFlowData {
    fn get_connector_request_reference_id(&self) -> &str {
        &self.connector_request_reference_id
    }
}

impl ConnectorRequestReference for domain_types::connector_types::VerifyWebhookSourceFlowData {
    fn get_connector_request_reference_id(&self) -> &str {
        &self.connector_request_reference_id
    }
}

impl ConnectorRequestReference for domain_types::connector_types::RefreshPaymentMethodFlowData {
    fn get_connector_request_reference_id(&self) -> &str {
        &self.connector_request_reference_id
    }
}

impl AdditionalHeaders for domain_types::connector_types::RefreshPaymentMethodFlowData {
    fn get_vault_headers(&self) -> Option<&HashMap<String, Secret<String>>> {
        None
    }
}

impl AdditionalHeaders for domain_types::connector_types::VerifyWebhookSourceFlowData {
    fn get_vault_headers(&self) -> Option<&HashMap<String, Secret<String>>> {
        None
    }
}

impl AdditionalHeaders for domain_types::connector_types::PaymentFlowData {
    fn get_vault_headers(&self) -> Option<&HashMap<String, Secret<String>>> {
        self.vault_headers.as_ref()
    }

    fn get_payment_method_header(&self) -> Option<String> {
        Some(self.payment_method.to_string())
    }

    fn get_payment_method_type_header(&self) -> Option<String> {
        self.payment_method_type
            .map(|payment_method_type| payment_method_type.to_string())
    }
}

impl ConnectorRequestReference for domain_types::connector_types::RefundFlowData {
    fn get_connector_request_reference_id(&self) -> &str {
        &self.connector_request_reference_id
    }
}

impl AdditionalHeaders for domain_types::connector_types::RefundFlowData {
    fn get_vault_headers(&self) -> Option<&HashMap<String, Secret<String>>> {
        // RefundFlowData might not have vault_headers, so return None
        None
    }
}

impl ConnectorRequestReference for domain_types::connector_types::DisputeFlowData {
    fn get_connector_request_reference_id(&self) -> &str {
        &self.connector_request_reference_id
    }
}

impl AdditionalHeaders for domain_types::connector_types::DisputeFlowData {
    fn get_vault_headers(&self) -> Option<&HashMap<String, Secret<String>>> {
        // DisputeFlowData might not have vault_headers, so return None
        None
    }
}

impl ConnectorRequestReference for domain_types::payouts::payouts_types::PayoutFlowData {
    fn get_connector_request_reference_id(&self) -> &str {
        &self.connector_request_reference_id
    }
}

impl AdditionalHeaders for domain_types::payouts::payouts_types::PayoutFlowData {
    fn get_vault_headers(&self) -> Option<&HashMap<String, Secret<String>>> {
        self.vault_headers.as_ref()
    }
}

impl ConnectorRequestReference for domain_types::surcharge::surcharge_types::SurchargeFlowData {
    fn get_connector_request_reference_id(&self) -> &str {
        &self.connector_request_reference_id
    }
}

impl AdditionalHeaders for domain_types::surcharge::surcharge_types::SurchargeFlowData {
    fn get_vault_headers(&self) -> Option<&HashMap<String, Secret<String>>> {
        None
    }
}

impl ConnectorRequestReference
    for domain_types::merchant_authentication_flow_data::MerchantAuthenticationFlowData
{
    fn get_connector_request_reference_id(&self) -> &str {
        &self.connector_request_reference_id
    }
}

impl AdditionalHeaders
    for domain_types::merchant_authentication_flow_data::MerchantAuthenticationFlowData
{
    fn get_vault_headers(&self) -> Option<&HashMap<String, Secret<String>>> {
        None
    }
}
// `ConnectorRequestReference` is a compile-time bound on `execute_connector_processing_step` but `get_connector_request_reference_id`
// is never called at runtime for FRM flows — the empty string satisfies the trait without affecting behaviour.
impl ConnectorRequestReference for domain_types::frm::frm_types::FrmFlowData {
    fn get_connector_request_reference_id(&self) -> &str {
        ""
    }
}
impl AdditionalHeaders for domain_types::frm::frm_types::FrmFlowData {
    fn get_vault_headers(&self) -> Option<&HashMap<String, Secret<String>>> {
        None
    }
}
use common_utils::events::{Event, EventConfig, FlowName, RuntimeMetadata};
#[cfg(feature = "injector-client")]
use common_utils::types::ExecutionMode;
#[cfg(feature = "injector-client")]
// TokenData is now imported from hyperswitch_injector
use common_utils::{consts, emit_event_with_config};
use error_stack::{report, ResultExt};
use hyperswitch_masking::Maskable;
#[cfg(feature = "injector-client")]
use injector::{injector_core, HttpMethod, TokenData};
use interfaces::connector_integration_v2::BoxedConnectorIntegrationV2;
#[cfg(feature = "injector-client")]
use interfaces::integrity::{CheckIntegrity, FlowIntegrity, GetIntegrityObject};
use once_cell::sync::OnceCell;
use reqwest::Client;
use serde_json::json;
#[cfg(feature = "injector-client")]
use tracing::field::Empty;

use crate::shared_metrics as metrics;
pub type Headers = std::collections::HashSet<(String, Maskable<String>)>;

use common_enums::KafkaClientError;
use common_utils::request::KafkaRecord;
#[cfg(feature = "connector-request-kafka")]
pub use connector_request_kafka::publish_to_kafka;
#[cfg(not(feature = "connector-request-kafka"))]
pub async fn publish_to_kafka(
    _kafka_record: KafkaRecord,
) -> CustomResult<Result<Response, Response>, KafkaClientError> {
    Err(KafkaClientError::NotEnabled)?
}

/// The Kafka-transport egress boundary. Both the real publisher and the feature-off stub
/// flow through this wrapper, so the déjà boundary composes with `connector-request-kafka`
/// on or off (tapes are portable across the two). Replay substitutes the recorded delivery
/// outcome and never publishes to a real broker.
// Gated like its sole caller (`execute_connector_processing_step`); without it the
// private wrapper is dead code in `injector-client`-less builds.
#[cfg(feature = "injector-client")]
#[inline]
#[cfg_attr(
    feature = "deja",
    deja::instrument(
        boundary = "kafka_outgoing",
        component = "external_services::service",
        operation = "publish_connector_record",
        correlation = Option::<String>::None,
        args = crate::deja_codec::kafka_args(&record),
        codec = crate::deja_codec::KafkaOutcomeCodec,
        replay = Substitute,
    )
)]
async fn publish_connector_record(
    record: KafkaRecord,
) -> CustomResult<Result<Response, Response>, KafkaClientError> {
    publish_to_kafka(record).await
}

/// The injector (vault-card-proxy) egress boundary. Args capture is digest-only — the
/// request carries vault token data and the card-data template (`sensitivity: vault`).
/// Replay substitutes the recorded response; the vault is never contacted.
#[cfg(feature = "injector-client")]
#[inline]
#[cfg_attr(
    feature = "deja",
    deja::instrument(
        boundary = "injector_outgoing",
        component = "external_services::service",
        operation = "call_injector_core",
        correlation = Option::<String>::None,
        args = crate::deja_codec::injector_args(&request),
        codec = crate::deja_codec::InjectorOutcomeCodec,
        replay = Substitute,
    )
)]
async fn call_injector_core(
    request: injector::InjectorRequest,
) -> error_stack::Result<injector::InjectorResponse, injector::InjectorError> {
    injector_core(request).await
}

/// Exposes a flow's outcome as a unified [`FlowStatus`], so the generic connector
/// response handler can record the payment-outcome metric for any flow without
/// knowing the concrete status type. Flows without a payment-style status return
/// `None`.
pub trait GetFlowStatus {
    /// The flow's current outcome as a unified `FlowStatus`, if it has one.
    fn flow_status(&self) -> Option<domain_types::router_data::FlowStatus>;
}

impl GetFlowStatus for domain_types::connector_types::PaymentFlowData {
    fn flow_status(&self) -> Option<domain_types::router_data::FlowStatus> {
        Some(domain_types::router_data::FlowStatus::Payment(self.status))
    }
}
impl GetFlowStatus for domain_types::connector_types::RefundFlowData {
    fn flow_status(&self) -> Option<domain_types::router_data::FlowStatus> {
        Some(domain_types::router_data::FlowStatus::Refund(self.status))
    }
}
impl GetFlowStatus for domain_types::connector_types::DisputeFlowData {
    fn flow_status(&self) -> Option<domain_types::router_data::FlowStatus> {
        None
    }
}
impl GetFlowStatus for domain_types::connector_types::RefreshPaymentMethodFlowData {
    fn flow_status(&self) -> Option<domain_types::router_data::FlowStatus> {
        None
    }
}
impl GetFlowStatus for domain_types::connector_types::VerifyWebhookSourceFlowData {
    fn flow_status(&self) -> Option<domain_types::router_data::FlowStatus> {
        None
    }
}
impl GetFlowStatus for domain_types::payouts::payouts_types::PayoutFlowData {
    fn flow_status(&self) -> Option<domain_types::router_data::FlowStatus> {
        None
    }
}
impl GetFlowStatus for domain_types::surcharge::surcharge_types::SurchargeFlowData {
    fn flow_status(&self) -> Option<domain_types::router_data::FlowStatus> {
        None
    }
}
impl GetFlowStatus
    for domain_types::merchant_authentication_flow_data::MerchantAuthenticationFlowData
{
    fn flow_status(&self) -> Option<domain_types::router_data::FlowStatus> {
        None
    }
}

impl GetFlowStatus for domain_types::frm::frm_types::FrmFlowData {
    fn flow_status(&self) -> Option<domain_types::router_data::FlowStatus> {
        None
    }
}

/// Marks a flow's status as having failed the (server-side) integrity check, for flow types
/// whose status enum has a dedicated outcome for it. No-op by default: most flow types don't
/// have this concept, and their status is left as whatever the connector actually reported.
pub trait SetIntegrityFailureStatus {
    fn set_integrity_failure_status(&mut self) {}
}

impl SetIntegrityFailureStatus for domain_types::connector_types::PaymentFlowData {
    fn set_integrity_failure_status(&mut self) {
        self.set_status(common_enums::AttemptStatus::IntegrityFailure);
    }
}
impl SetIntegrityFailureStatus for domain_types::connector_types::RefundFlowData {
    fn set_integrity_failure_status(&mut self) {
        self.status = common_enums::RefundStatus::ManualReview;
    }
}
impl SetIntegrityFailureStatus for domain_types::connector_types::DisputeFlowData {}
impl SetIntegrityFailureStatus for domain_types::connector_types::RefreshPaymentMethodFlowData {}
impl SetIntegrityFailureStatus for domain_types::connector_types::VerifyWebhookSourceFlowData {}
impl SetIntegrityFailureStatus for domain_types::payouts::payouts_types::PayoutFlowData {}
impl SetIntegrityFailureStatus for domain_types::surcharge::surcharge_types::SurchargeFlowData {}
impl SetIntegrityFailureStatus
    for domain_types::merchant_authentication_flow_data::MerchantAuthenticationFlowData
{
}
impl SetIntegrityFailureStatus for domain_types::frm::frm_types::FrmFlowData {}

/// Stringify a unified `FlowStatus` into a bounded metric label (e.g. `payment_charged`).
#[cfg(feature = "otel")]
fn flow_status_label(flow_status: &domain_types::router_data::FlowStatus) -> String {
    use domain_types::router_data::FlowStatus;
    match flow_status {
        FlowStatus::Payment(status) => format!("payment_{status}"),
        FlowStatus::Refund(status) => format!("refund_{status}"),
        FlowStatus::Dispute(status) => format!("dispute_{status}"),
        FlowStatus::Payout(status) => format!("payout_{status}"),
    }
}

#[cfg(feature = "log-transformations")]
fn capture_connector_reply<E>(
    response: &Result<Result<Response, Response>, E>,
    masking_keys: &common_utils::connector_response_masking::CompiledMaskingKeys,
) -> Option<(bytes::Bytes, Option<String>)> {
    if !masking_keys.enabled {
        return None;
    }

    response.as_ref().ok().map(|result| match result {
        Ok(body) | Err(body) => (
            body.response.clone(),
            body.headers
                .as_ref()
                .and_then(|headers| headers.get("content-type"))
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned),
        ),
    })
}

// Only `execute_connector_processing_step` (gated on `injector-client`) records JSON
// fields on its own span; everything else goes through the declaring-span helpers.
#[cfg(feature = "injector-client")]
use common_utils::events::record_json_fields_on_span;

#[derive(Clone, Copy, Debug)]
pub enum ConnectorHttpErrorHandling {
    /// SDK/FFI callers expose connector HTTP errors through their error result.
    ReturnAsError,
    /// Unified gRPC flows expose a parsed connector HTTP error in the flow response.
    ReturnInRouterData,
}

fn log_connector_parse_failure(
    error: &error_stack::Report<ConnectorError>,
    response: &Response,
    params: Option<&EventProcessingParams<'_>>,
    stage: &'static str,
) {
    if matches!(
        error.current_context(),
        ConnectorError::ResponseDeserializationFailed { .. }
    ) {
        let content_type = response
            .headers
            .as_ref()
            .and_then(|headers| headers.get("content-type"))
            .and_then(|value| value.to_str().ok());
        let masking_enabled = cfg!(feature = "log-transformations")
            && params.is_some_and(|params| params.masking_keys.enabled);
        common_utils::payload_structure::log_payload_structure(
            stage,
            Some(response.status_code),
            &response.response,
            content_type,
            !masking_enabled,
        );
    }
}

/// Handles connector responses according to the caller's boundary contract.
// Déjà call-graph skeleton span; inert unless the `deja` feature is on.
#[cfg_attr(
    feature = "deja",
    tracing::instrument(
        name = "ucs::handle_response",
        skip_all,
        fields(
            method = %method,
            // Declared so the record() calls in the body land in the tape
            // instead of silently no-oping against an undeclared field.
            status_code = Empty,
            url = Empty,
        )
    )
)]
#[allow(clippy::too_many_arguments)]
pub fn handle_connector_response<F, ResourceCommonData, Req, Resp>(
    response: CustomResult<Result<Response, Response>, ConnectorError>,
    mut updated_router_data: RouterDataV2<F, ResourceCommonData, Req, Resp>,
    connector: &BoxedConnectorIntegrationV2<'static, F, ResourceCommonData, Req, Resp>,
    mut event: Option<&mut Event>,
    all_keys_required: Option<bool>,
    method: &str,
    url: String,
    event_params: Option<&EventProcessingParams<'_>>,
    connector_http_error_handling: ConnectorHttpErrorHandling,
) -> CustomResult<RouterDataV2<F, ResourceCommonData, Req, Resp>, ConnectorError>
where
    F: Clone + 'static,
    Req: Clone + 'static + std::fmt::Debug,
    Resp: Clone + 'static + std::fmt::Debug,
    ResourceCommonData:
        Clone + RawConnectorRequestResponse + ConnectorResponseHeaders + GetFlowStatus,
{
    let return_raw_connector_data = event_params.is_none_or(|p| p.return_raw_connector_data);
    let return_typed_connector_data = event_params.is_none_or(|p| p.return_typed_connector_data);
    match response {
        Ok(body) => {
            let response = match body {
                Ok(body) => {
                    let status_code = body.status_code;
                    // `status_code` is declared on the (déjà) span this function runs in and
                    // feeds the tape; `res_code` and the `response.*` fields below belong to
                    // the outgoing golden-log span, which may be an ancestor when the déjà
                    // feature wraps this function in its own child span.
                    tracing::Span::current()
                        .record("status_code", tracing::field::display(status_code));
                    record_on_declaring_span("res_code", &u64::from(status_code));

                    if all_keys_required.unwrap_or(true) && return_raw_connector_data {
                        let raw_response_string = strip_bom_and_convert_to_string(&body.response);
                        updated_router_data
                            .resource_common_data
                            .set_raw_connector_response(raw_response_string.map(Into::into));
                    }
                    // Set response headers if available
                    updated_router_data
                        .resource_common_data
                        .set_connector_response_headers(body.headers.clone());

                    // typed_connector_response is now set inside handle_response_v2
                    // (serialized once and used for both event logging and typed response)
                    let handle_response_result = connector.handle_response_v2(
                        &updated_router_data,
                        event.as_deref_mut(),
                        body.clone(),
                    );

                    // Log response body and headers using properly masked data from connector
                    if let Some(evt) = event.as_deref_mut() {
                        let mut json_fields: Vec<(&'static str, serde_json::Value)> = Vec::new();

                        if let Some(response_data) = &evt.response_data {
                            json_fields.push(("response.body", response_data.inner().clone()));
                        }

                        // Log response headers from event (already masked)
                        if let Ok(headers_json) = serde_json::to_value(&evt.headers) {
                            json_fields.push(("response.headers", headers_json));
                        }

                        if !json_fields.is_empty() {
                            record_json_fields_on_declaring_span(json_fields);
                        }
                    }

                    let mut handled_router_data = handle_response_result.inspect_err(|error| {
                        log_connector_parse_failure(
                            error,
                            &body,
                            event_params,
                            "connector_success",
                        );
                    })?;
                    // Headers always reach response transformers; they stay on the
                    // response only when the deployment returns raw connector data,
                    // matching the exposure before headers were always captured.
                    if !(all_keys_required.unwrap_or(true) && return_raw_connector_data) {
                        handled_router_data
                            .resource_common_data
                            .set_connector_response_headers(None);
                        handled_router_data
                            .resource_common_data
                            .set_raw_connector_response(None);
                        handled_router_data
                            .resource_common_data
                            .set_raw_connector_request(None);
                    }
                    if !(all_keys_required.unwrap_or(true) && return_typed_connector_data) {
                        handled_router_data
                            .resource_common_data
                            .set_typed_connector_response(None);
                        handled_router_data
                            .resource_common_data
                            .set_typed_connector_request(None);
                    }
                    handled_router_data
                }
                Err(body) => {
                    // Record metrics only if event_params is provided
                    if let Some(params) = event_params {
                        metrics::EXTERNAL_SERVICE_API_CALLS_ERRORS
                            .with_label_values(&[
                                method,
                                params.service_name,
                                params.connector_name,
                                body.status_code.to_string().as_str(),
                            ])
                            .inc();
                        #[cfg(feature = "otel")]
                        crate::otel_metrics::record_external_error(
                            method,
                            params.service_name,
                            params.connector_name,
                            if params.shadow_mode {
                                "shadow"
                            } else {
                                "primary"
                            },
                            body.status_code.to_string().as_str(),
                        );
                    }

                    if all_keys_required.unwrap_or(true) && return_raw_connector_data {
                        let raw_response_string = strip_bom_and_convert_to_string(&body.response);
                        updated_router_data
                            .resource_common_data
                            .set_raw_connector_response(raw_response_string.map(Into::into));
                        updated_router_data
                            .resource_common_data
                            .set_connector_response_headers(body.headers.clone());
                    }

                    let mut error_response = match body.status_code {
                        500..=511 => connector.get_5xx_error_response(
                            body.clone(),
                            event.as_deref_mut(),
                            &updated_router_data.connector_config,
                        ),
                        _ => connector.get_error_response_v2(
                            body.clone(),
                            event.as_deref_mut(),
                            &updated_router_data.connector_config,
                        ),
                    }
                    .inspect_err(|error| {
                        log_connector_parse_failure(error, &body, event_params, "connector_error");
                    })?;
                    if return_typed_connector_data
                        && error_response.typed_connector_response.is_none()
                    {
                        if let Some(params) = event_params {
                            tracing::warn!(
                                connector = %params.connector_name,
                                flow = %params.flow_name,
                                status_code = body.status_code,
                                "typed_connector_response is missing on error path — connector's build_error_response did not produce a typed error value"
                            );
                        }
                    }

                    if let Some(evt) = event {
                        evt.set_error_response(&error_response);
                        let mut json_fields: Vec<(&'static str, serde_json::Value)> = Vec::new();
                        if let Some(error_data) = &evt.error {
                            json_fields.push(("response.body", error_data.inner().clone()));
                        }
                        // Use event headers (already masked) — consistent with success path
                        if let Ok(headers_json) = serde_json::to_value(&evt.headers) {
                            json_fields.push(("response.headers", headers_json));
                        }
                        if !json_fields.is_empty() {
                            record_json_fields_on_declaring_span(json_fields);
                        }
                    }
                    record_on_declaring_span(
                        "response.error_message",
                        &tracing::field::display(&error_response.message),
                    );
                    record_on_declaring_span(
                        "response.status_code",
                        &tracing::field::display(error_response.status_code),
                    );
                    record_on_declaring_span("res_code", &u64::from(error_response.status_code));
                    // Additive: record the connector flow outcome (FlowStatus) so a
                    // decline is visible even though the gRPC call "succeeded".
                    #[cfg(feature = "otel")]
                    if let (Some(params), Some(flow_status)) =
                        (event_params, error_response.attempt_status.as_ref())
                    {
                        crate::otel_metrics::record_payment_status(
                            params.connector_name,
                            params.flow_name.as_str(),
                            if params.shadow_mode {
                                "shadow"
                            } else {
                                "primary"
                            },
                            &flow_status_label(flow_status),
                        );
                    }
                    {
                        if return_raw_connector_data {
                            error_response.raw_connector_response = updated_router_data
                                .resource_common_data
                                .get_raw_connector_response();
                            error_response.raw_connector_request = updated_router_data
                                .resource_common_data
                                .get_raw_connector_request();
                        } else {
                            error_response.raw_connector_response = None;
                            error_response.raw_connector_request = None;
                        }
                        if return_typed_connector_data {
                            error_response.typed_connector_request = updated_router_data
                                .resource_common_data
                                .get_typed_connector_request();
                        } else {
                            error_response.typed_connector_response = None;
                            error_response.typed_connector_request = None;
                        }
                    }
                    match connector_http_error_handling {
                        ConnectorHttpErrorHandling::ReturnAsError => Err(error_stack::report!(
                            ConnectorError::ConnectorErrorResponse(Box::new(error_response))
                        ))?,
                        ConnectorHttpErrorHandling::ReturnInRouterData => {
                            updated_router_data.response = Err(error_response);
                            updated_router_data
                        }
                    }
                }
            };
            // Centralised success-path payment outcome: every connector flow returns
            // through here, so the final status is recorded once without per-handler
            // code. Additive, feature-gated.
            #[cfg(feature = "otel")]
            if let (Some(params), Some(flow_status)) =
                (event_params, response.resource_common_data.flow_status())
            {
                crate::otel_metrics::record_payment_status(
                    params.connector_name,
                    params.flow_name.as_str(),
                    if params.shadow_mode {
                        "shadow"
                    } else {
                        "primary"
                    },
                    &flow_status_label(&flow_status),
                );
            }
            Ok(response)
        }
        Err(err) => {
            tracing::Span::current().record(
                "url",
                tracing::field::display(connector.sanitize_url_for_logs(&url)),
            );
            Err(err)
        }
    }
}

#[cfg(feature = "injector-client")]
trait ToHttpMethod {
    fn to_http_method(&self) -> HttpMethod;
}

#[cfg(feature = "injector-client")]
impl ToHttpMethod for Method {
    fn to_http_method(&self) -> HttpMethod {
        match self {
            Self::Get => HttpMethod::GET,
            Self::Post => HttpMethod::POST,
            Self::Put => HttpMethod::PUT,
            Self::Patch => HttpMethod::PATCH,
            Self::Delete => HttpMethod::DELETE,
        }
    }
}

#[derive(Debug)]
pub struct EventProcessingParams<'a> {
    pub connector_name: &'a str,
    pub service_name: &'a str,
    pub service_type: &'a str,
    pub flow_name: FlowName,
    pub event_config: &'a EventConfig,
    /// Deployment/runtime identity threaded from application state, stamped onto every event.
    pub runtime_metadata: &'a RuntimeMetadata,
    pub request_id: &'a str,
    pub lineage_ids: &'a lineage::LineageIds<'a>,
    pub reference_id: &'a Option<String>,
    pub resource_id: &'a Option<String>,
    pub shadow_mode: bool,
    /// Explicit proxy name from `x-proxy-name` header. If None, falls back to shadow_mode heuristic.
    pub proxy_name: Option<&'a str>,
    pub tenant_id: &'a str,
    pub merchant_id: &'a str,
    pub org_id: &'a str,
    pub return_raw_connector_data: bool,
    pub return_typed_connector_data: bool,
    pub masking_keys: &'a common_utils::connector_response_masking::CompiledMaskingKeys,
    pub connector_latency: ConnectorLatencyTracker,
    /// Runtime kill-switch for log field application.
    pub log_fields_enabled: bool,
    /// Pre-compiled log fields (transformations + static values) for golden log lines.
    pub log_fields: &'a CompiledLogFields,
}

#[cfg(feature = "injector-client")]
#[tracing::instrument(
    name = "execute_connector_processing_step",
    skip_all,
    fields(
        request.headers = Empty,
        request.body = Empty,
        request.url = Empty,
        request.method = Empty,
        response.body = Empty,
        response.masked_body = Empty,
        response.headers = Empty,
        response.error_message = Empty,
        response.status_code = Empty,
        res_code = Empty,
        api_tag = Empty,
        message_ = "Golden Log Line (outgoing)",
        // `latency` is the pre-existing human-readable string; `latency_ms` is the same
        // duration as a plain number of milliseconds, for numeric downstream consumers.
        latency = Empty,
        latency_ms = Empty,
    )
)]
#[allow(clippy::too_many_arguments)]
pub async fn execute_connector_processing_step<T, F, ResourceCommonData, Req, Resp>(
    proxy: &ProxyConfig,
    connector: BoxedConnectorIntegrationV2<'static, F, ResourceCommonData, Req, Resp>,
    router_data: RouterDataV2<F, ResourceCommonData, Req, Resp>,
    all_keys_required: Option<bool>,
    event_params: EventProcessingParams<'_>,
    token_data: Option<TokenData>,
    call_connector_action: common_enums::CallConnectorAction,
    test_context: Option<TestContext>,
    api_tag: Option<String>,
) -> CustomResult<RouterDataV2<F, ResourceCommonData, Req, Resp>, ConnectorFlowError>
where
    F: Clone + 'static,
    T: FlowIntegrity,
    Req: Clone + 'static + std::fmt::Debug + GetIntegrityObject<T> + CheckIntegrity<Req, T>,
    Resp: Clone + 'static + std::fmt::Debug,
    ResourceCommonData: Clone
        + 'static
        + RawConnectorRequestResponse
        + ConnectorResponseHeaders
        + ConnectorRequestReference
        + AdditionalHeaders
        + GetFlowStatus
        + SetIntegrityFailureStatus,
{
    let start = tokio::time::Instant::now();
    let mut external_call_attempted = false;
    tracing::Span::current().record(
        "api_tag",
        api_tag
            .as_deref()
            .unwrap_or(event_params.flow_name.as_str()),
    );
    let proxy_name = event_params.proxy_name.unwrap_or("primary");
    let transport_type = connector.get_transport_type();
    #[cfg(feature = "log-transformations")]
    let mut connector_reply: Option<(bytes::Bytes, Option<String>)> = None;
    let result = match (call_connector_action, transport_type) {
        (common_enums::CallConnectorAction::HandleResponseWithoutBuildRequest, _) => {
            // The flow makes no outbound call, so `build_request_v2` is expected to
            // return `None` and its value is discarded. It is still run first because it
            // is the only request-phase hook these flows get: a connector can reject the
            // request there with an `IntegrationError` (mapped by status, e.g. a bad
            // merchant config -> FAILED_PRECONDITION) instead of having to report the
            // failure from `handle_response_v2`, which can only produce a `ConnectorError`
            // and therefore always reads as INTERNAL.
            connector
                .build_request_v2(&router_data)
                .map_err(report_connector_request_to_flow)
                .and_then(|_| {
                    let response = Response {
                        headers: None,
                        response: bytes::Bytes::new(),
                        status_code: 200,
                    };
                    connector
                        .handle_response_v2(&router_data, None, response)
                        .map_err(report_connector_response_to_flow)
                })
        }
        // handle_response removed from proto (PaymentServiceGetRequest field 5 reserved)
        (common_enums::CallConnectorAction::HandleResponse(_), _) => {
            return Err(error_stack::report!(ConnectorFlowError::from(
                IntegrationError::NotSupported {
                    message:
                        "The handle_response field has been removed from PaymentServiceGetRequest \
                              (proto field 5 reserved). This flow is no longer supported."
                            .into(),
                    connector: "N/A",
                    context: Default::default(),
                }
            )));
        }
        (common_enums::CallConnectorAction::Trigger, TransportType::Http) => {
            let mut connector_request = connector
                .build_request_v2(&router_data)
                .map_err(report_connector_request_to_flow)?;

            let mut updated_router_data = router_data.clone();
            updated_router_data = match &connector_request {
                Some(request)
                    if event_params.return_raw_connector_data
                        || event_params.return_typed_connector_data =>
                {
                    if event_params.return_raw_connector_data {
                        updated_router_data
                            .resource_common_data
                            .set_raw_connector_request(Some(
                                extract_raw_connector_request(request).into(),
                            ));
                    }
                    if event_params.return_typed_connector_data {
                        if request.typed_connector_request_value.is_none()
                            && request.body.as_ref().is_some_and(|b| {
                                !matches!(
                                    b,
                                    RequestContent::FormData(_) | RequestContent::RawBytes(_)
                                )
                            })
                        {
                            tracing::warn!(
                                connector = %event_params.connector_name,
                                flow = %event_params.flow_name,
                                "typed_connector_request is missing — connector's build_request_v2 did not produce a typed request value"
                            );
                        }
                        updated_router_data
                            .resource_common_data
                            .set_typed_connector_request(
                                request
                                    .typed_connector_request_value
                                    .as_ref()
                                    .and_then(|v| serde_json::to_string(v).ok()),
                            );
                    }
                    updated_router_data
                }
                _ => updated_router_data,
            };
            connector_request = connector_request.map(|mut req| {
                req.add_header(
                    consts::X_REQUEST_ID,
                    Maskable::Masked(Secret::new(event_params.request_id.to_string())),
                );
                if event_params.shadow_mode {
                    req.add_header(
                        consts::X_SOURCE_NAME,
                        Maskable::Masked(Secret::new(consts::X_CONNECTOR_SERVICE.to_string())),
                    );
                    req.add_header(
                        consts::X_FLOW_NAME,
                        Maskable::Masked(Secret::new(event_params.flow_name.to_string())),
                    );

                    req.add_header(
                        consts::X_CONNECTOR_NAME,
                        Maskable::Masked(Secret::new(event_params.connector_name.to_string())),
                    );
                    req.add_header(
                        consts::X_MERCHANT_ID,
                        Maskable::Masked(Secret::new(event_params.merchant_id.to_string())),
                    );
                    if !event_params.org_id.is_empty() {
                        req.add_header(
                            consts::X_ORG_ID,
                            Maskable::Masked(Secret::new(event_params.org_id.to_string())),
                        );
                    }
                    if let Some(payment_method) =
                        router_data.resource_common_data.get_payment_method_header()
                    {
                        req.add_header(consts::X_PAYMENT_METHOD, Maskable::Normal(payment_method));
                    }
                    if let Some(payment_method_type) = router_data
                        .resource_common_data
                        .get_payment_method_type_header()
                    {
                        req.add_header(
                            consts::X_PAYMENT_METHOD_TYPE,
                            Maskable::Normal(payment_method_type),
                        );
                    }
                }
                req
            });

            // Apply test environment modifications if test context is provided
            connector_request = connector_request.map(|mut req| {
                test_context.as_ref().map(|test_ctx| {
                    // Store original URL for x-api-url header
                    let original_url = req.url.clone();

                    // Replace URL with mock server URL
                    req.url = test_ctx.mock_server_url.clone();

                    // Add test headers. Masked values are exposed when the request
                    // is built, so the mock server still receives the real URL.
                    req.add_header(
                        X_API_URL,
                        Maskable::Masked(Secret::new(original_url.clone())),
                    );
                    req.add_header(X_SESSION_ID, test_ctx.session_id.clone().into());

                    // Add API tag if provided
                    api_tag.as_ref().map(|tag| {
                        req.add_header(X_API_TAG, tag.clone().into());
                    });

                    tracing::info!(
                        "Test mode enabled: redirected {} to {}",
                        connector.sanitize_url_for_logs(&original_url),
                        test_ctx.mock_server_url
                    );
                });
                req
            });

            match connector_request {
                Some(request) => {
                    let url = request.url.clone();
                    let method = request.method;
                    metrics::EXTERNAL_SERVICE_TOTAL_API_CALLS
                        .with_label_values(&[
                            &method.to_string(),
                            event_params.service_name,
                            event_params.connector_name,
                        ])
                        .inc();
                    #[cfg(feature = "otel")]
                    crate::otel_metrics::record_external_call(
                        &method.to_string(),
                        event_params.service_name,
                        event_params.connector_name,
                        if event_params.shadow_mode {
                            "shadow"
                        } else {
                            "primary"
                        },
                    );
                    let external_service_start_latency = tokio::time::Instant::now();
                    tracing::Span::current().record(
                        "request.url",
                        tracing::field::display(connector.sanitize_url_for_logs(&url)),
                    );
                    tracing::Span::current()
                        .record("request.method", tracing::field::display(method));

                    let masked_headers = request.headers.clone();
                    record_json_fields_on_span(vec![(
                        "request.headers",
                        maskable_headers_to_json(&masked_headers),
                    )]);

                    let masked_request = request
                        .typed_connector_request_value
                        .clone()
                        .unwrap_or_else(|| mask_connector_request(&request.body));
                    record_json_fields_on_span(vec![("request.body", masked_request.clone())]);

                    let response = if let Some(token_data) = token_data {
                        tracing::debug!(
                            "Creating injector request with token data using unified API"
                        );

                        // Extract template and combine headers
                        let body = request.body.as_ref().ok_or(ConnectorFlowError::from(
                            IntegrationError::RequestEncodingFailed {
                                context: Default::default(),
                            },
                        ))?;
                        // XML connectors serialize to the complete XML string, which
                        // `get_inner_value` (quick-xml, no root tag) cannot serialize; take the
                        // string as the direct HTTP path does.
                        let template = match body {
                            RequestContent::Xml(payload) => match serde_json::to_value(payload) {
                                Ok(serde_json::Value::String(xml)) => xml,
                                other => other
                                    .change_context(ConnectorFlowError::from(
                                        IntegrationError::RequestEncodingFailed {
                                            context: Default::default(),
                                        },
                                    ))?
                                    .to_string(),
                            },
                            _ => body.get_inner_value().expose().to_string(),
                        };

                        // The direct HTTP path sends XML bodies as `text/xml`; the vault needs the
                        // same Content-Type to treat the template as XML.
                        let default_xml_content_type = matches!(body, RequestContent::Xml(_))
                            && !request.headers.iter().any(|(key, _)| {
                                key.eq_ignore_ascii_case(reqwest::header::CONTENT_TYPE.as_str())
                            });

                        // Collect connector request headers (excluding vault metadata)
                        let headers: HashMap<String, Secret<String>> = request
                            .headers
                            .iter()
                            .map(|(key, value)| {
                                (
                                    key.clone(),
                                    Secret::new(match value {
                                        Maskable::Normal(val) => val.clone(),
                                        Maskable::Masked(val) => val.clone().expose().to_string(),
                                    }),
                                )
                            })
                            .chain(default_xml_content_type.then(|| {
                                (
                                    reqwest::header::CONTENT_TYPE.to_string(),
                                    Secret::new(mime::TEXT_XML.to_string()),
                                )
                            }))
                            .collect();

                        // Parse vault metadata and build injector request
                        let vault_headers =
                            updated_router_data.resource_common_data.get_vault_headers();
                        let injector_request = build_injector_request(
                            Url::parse(&request.url).change_context(ConnectorFlowError::from(
                                IntegrationError::RequestEncodingFailed {
                                    context: Default::default(),
                                },
                            ))?,
                            request.method.to_http_method(),
                            template,
                            token_data,
                            headers,
                            proxy
                                .effective_https_url(proxy_name)
                                .or(proxy.effective_http_url(proxy_name))
                                .map(|url| Secret::new(url.to_string())),
                            vault_headers,
                            request
                                .transformation
                                .clone()
                                .map(to_injector_transformation),
                        );

                        // The Hyperswitch vault proxy wraps the connector response in an envelope
                        let wrapped = injector_request
                            .connection_config
                            .uses_hyperswitch_vault_proxy();

                        // New injector handles HTTP request internally and returns enhanced response
                        external_call_attempted = true;
                        let injector_response =
                            call_injector_core(injector_request).await.change_context(
                                ConnectorFlowError::from(IntegrationError::RequestEncodingFailed {
                                    context: Default::default(),
                                }),
                            )?;

                        // The actual connector response: a text body (such as XML) is kept as is
                        let connector_response = injector_response
                            .into_connector_response(wrapped)
                            .map_err(|_| {
                                ConnectorFlowError::from(
                                    ConnectorError::response_handling_failed_http_status_unknown(),
                                )
                            })?;

                        // Convert headers to reqwest::HeaderMap if present
                        let headers = connector_response.headers.map(|h| {
                            let mut header_map = reqwest::header::HeaderMap::new();
                            for (key, value) in h {
                                if let (Ok(header_name), Ok(header_value)) = (
                                    reqwest::header::HeaderName::from_bytes(key.as_bytes()),
                                    reqwest::header::HeaderValue::from_str(&value),
                                ) {
                                    header_map.insert(header_name, header_value);
                                }
                            }
                            header_map
                        });

                        Ok(Ok(Response {
                            headers,
                            response: connector_response.body.into(),
                            status_code: connector_response.status_code, // Use actual status code from connector
                        }))
                    } else {
                        // Only the Hyperswitch vault proxy runs transformation steps; sent
                        // directly, the card block would go out unencrypted and unsigned.
                        when(request.transformation.is_some(), || {
                            Err(report!(ConnectorFlowError::from(
                                IntegrationError::RequestEncodingFailed {
                                    context: IntegrationErrorContext {
                                        additional_context: Some(
                                            "This request must be sent through the Hyperswitch vault proxy"
                                                .to_owned(),
                                        ),
                                        suggested_action: Some(
                                            "Send this payment with the Hyperswitch vault"
                                                .to_owned(),
                                        ),
                                        doc_url: None,
                                    },
                                },
                            )))
                        })?;
                        let test_mode = test_context.is_some();
                        external_call_attempted = true;
                        call_connector_api(
                            proxy,
                            request,
                            "execute_connector_processing_step",
                            test_mode,
                            event_params.proxy_name,
                        )
                        .await
                        .map_err(report_common_api_client_to_flow)
                        .inspect_err(|err| {
                            info_log(
                                "NETWORK_ERROR",
                                &json!(format!(
                                    "Failed getting response from connector (url: {}). Error: {:?}",
                                    connector.sanitize_url_for_logs(&url),
                                    err
                                )),
                            );
                        })
                    };
                    let external_service_elapsed = external_service_start_latency.elapsed();
                    event_params
                        .connector_latency
                        .add_connector_time(external_service_elapsed);
                    metrics::EXTERNAL_SERVICE_API_CALLS_LATENCY
                        .with_label_values(&[
                            &method.to_string(),
                            event_params.service_name,
                            event_params.connector_name,
                        ])
                        .observe(external_service_elapsed.as_secs_f64());
                    #[cfg(feature = "otel")]
                    crate::otel_metrics::record_external_latency(
                        &method.to_string(),
                        event_params.service_name,
                        event_params.connector_name,
                        if event_params.shadow_mode {
                            "shadow"
                        } else {
                            "primary"
                        },
                        external_service_elapsed.as_secs_f64(),
                    );
                    // Extract status code BEFORE creating event - one liner
                    let status_code = response.as_ref().ok().map(|result| match result {
                        Ok(body) | Err(body) => i32::from(body.status_code),
                    });

                    #[cfg(feature = "log-transformations")]
                    {
                        connector_reply =
                            capture_connector_reply(&response, event_params.masking_keys);
                    }

                    let latency =
                        u64::try_from(external_service_elapsed.as_millis()).unwrap_or(u64::MAX);

                    // Create single event (response_data will be set by connector)
                    let mut event = create_event(
                        &event_params,
                        Some(connector.sanitize_url_for_logs(&url).into_owned()),
                        Some(method.to_string()),
                        Some(latency),
                        &masked_headers,
                        status_code,
                        &masked_request,
                    );

                    let result = match response {
                        Ok(body) => handle_connector_response(
                            Ok(body),
                            updated_router_data,
                            &connector,
                            Some(&mut event),
                            all_keys_required,
                            &method.to_string(),
                            url,
                            Some(&event_params),
                            ConnectorHttpErrorHandling::ReturnInRouterData,
                        )
                        .map_err(report_connector_response_to_flow),
                        Err(transport_err) => Err(transport_err),
                    };

                    emit_event_with_config(event, event_params.event_config);
                    result
                }
                None => Ok(router_data),
            }
        }
        (common_enums::CallConnectorAction::Trigger, TransportType::Kafka) => {
            let kafka_record = connector
                .build_kafka_record(&router_data)
                .map_err(report_connector_request_to_flow)?;

            match kafka_record {
                Some(record) => {
                    metrics::EXTERNAL_SERVICE_TOTAL_API_CALLS
                        .with_label_values(&[
                            "PUBLISH",
                            event_params.service_name,
                            event_params.connector_name,
                        ])
                        .inc();
                    #[cfg(feature = "otel")]
                    crate::otel_metrics::record_external_call(
                        "PUBLISH",
                        event_params.service_name,
                        event_params.connector_name,
                        if event_params.shadow_mode {
                            "shadow"
                        } else {
                            "primary"
                        },
                    );
                    let external_service_start_latency = tokio::time::Instant::now();

                    let topic = record.topic.clone();
                    tracing::Span::current().record("request.url", tracing::field::display(&topic));

                    let masked_headers = record.headers.clone();
                    record_json_fields_on_span(vec![(
                        "request.headers",
                        maskable_headers_to_json(&masked_headers),
                    )]);

                    let masked_request = mask_connector_request(&record.payload);
                    record_json_fields_on_span(vec![("request.body", masked_request.clone())]);

                    external_call_attempted = true;
                    let response = publish_connector_record(record)
                        .await
                        .map_err(report_kafka_client_to_flow)
                        .inspect_err(|err| {
                            info_log(
                                "NETWORK_ERROR",
                                &json!(format!(
                                    "Failed to publish connector message to Kafka. Error: {:?}",
                                    err
                                )),
                            );
                        });

                    let external_service_elapsed = external_service_start_latency.elapsed();
                    event_params
                        .connector_latency
                        .add_connector_time(external_service_elapsed);
                    metrics::EXTERNAL_SERVICE_API_CALLS_LATENCY
                        .with_label_values(&[
                            "PUBLISH",
                            event_params.service_name,
                            event_params.connector_name,
                        ])
                        .observe(external_service_elapsed.as_secs_f64());
                    #[cfg(feature = "otel")]
                    crate::otel_metrics::record_external_latency(
                        "PUBLISH",
                        event_params.service_name,
                        event_params.connector_name,
                        if event_params.shadow_mode {
                            "shadow"
                        } else {
                            "primary"
                        },
                        external_service_elapsed.as_secs_f64(),
                    );
                    // Extract status code BEFORE creating event - one liner
                    let status_code = response.as_ref().ok().map(|result| match result {
                        Ok(body) | Err(body) => i32::from(body.status_code),
                    });

                    #[cfg(feature = "log-transformations")]
                    {
                        connector_reply =
                            capture_connector_reply(&response, event_params.masking_keys);
                    }

                    let latency =
                        u64::try_from(external_service_elapsed.as_millis()).unwrap_or(u64::MAX);

                    // Create single event (response_data will be set by connector)
                    let mut event = create_event(
                        &event_params,
                        Some(topic.clone()),
                        None,
                        Some(latency),
                        &masked_headers,
                        status_code,
                        &masked_request,
                    );

                    let result = match response {
                        Ok(body) => handle_connector_response(
                            Ok(body),
                            router_data,
                            &connector,
                            Some(&mut event),
                            all_keys_required,
                            "PUBLISH",
                            topic,
                            Some(&event_params),
                            ConnectorHttpErrorHandling::ReturnInRouterData,
                        )
                        .map_err(report_connector_response_to_flow),
                        Err(publish_err) => Err(publish_err),
                    };

                    emit_event_with_config(event, event_params.event_config);
                    result
                }
                None => Ok(router_data),
            }
        }
    };

    let result_with_integrity_check = match result {
        Ok(mut data) => {
            if data
                .resource_common_data
                .get_typed_connector_response()
                .is_none()
                && data
                    .resource_common_data
                    .get_raw_connector_response()
                    .is_some()
            {
                tracing::warn!(
                    connector = %event_params.connector_name,
                    flow = %event_params.flow_name,
                    "typed_connector_response is missing on success path — connector's handle_response_v2 did not produce a typed response value"
                );
            }
            // Integrity mismatches no longer fail the RPC: hyperswitch runs its own client-side
            // integrity check on every successful response (direct-connector or UCS alike) and
            // already has tolerance logic (partial authorization, overcapture) that this
            // server-side check doesn't have. Log for observability only, and always return the
            // real connector response so hyperswitch's own check can evaluate the mismatch.
            if let Err(err) = data.request.check_integrity(&data.request.clone(), None) {
                tracing::warn!(
                    connector = %event_params.connector_name,
                    flow = %event_params.flow_name,
                    field_names = %err.field_names,
                    connector_transaction_id = ?err.connector_transaction_id,
                    "Integrity check failed"
                );
                data.resource_common_data.set_integrity_failure_status();
            }
            Ok(data)
        }
        Err(err) => Err(err),
    };

    let elapsed = start.elapsed().as_millis();
    tracing::Span::current().record("latency", elapsed);
    // Additive numeric latency alongside the existing string `latency`.
    let elapsed_millis = u64::try_from(elapsed).unwrap_or(u64::MAX);
    tracing::Span::current().record("latency_ms", elapsed_millis);
    #[cfg(feature = "log-transformations")]
    if external_call_attempted
        && (event_params.log_fields_enabled || event_params.masking_keys.enabled)
    {
        let empty_fields = CompiledLogFields::default();
        apply_log_fields(
            // Response masking must not enable transformations disabled by config.
            if event_params.log_fields_enabled {
                event_params.log_fields
            } else {
                &empty_fields
            },
            connector_reply
                .as_ref()
                .map(|(body, content_type)| ConnectorResponseForLogging {
                    body,
                    content_type: content_type.as_deref(),
                    connector_name: event_params.connector_name,
                    masking_keys: event_params.masking_keys,
                }),
        );
    }
    if external_call_attempted {
        tracing::info!(tag = ?Tag::OutgoingApi, log_type = "api", "Outgoing Request completed");
    } else {
        tracing::debug!("Connector processing completed without an external call");
    }
    result_with_integrity_check
}

#[cfg(feature = "injector-client")]
fn mask_connector_request(request_content: &Option<RequestContent>) -> serde_json::Value {
    match request_content {
        Some(request) => request
            .masked_serialize_inner()
            .map(|(v, _)| v)
            .unwrap_or_else(|| match request {
                RequestContent::FormData(_) => json!({"request_type": "FORM_DATA"}),
                RequestContent::RawBytes(_) => json!({"request_type": "RAW_BYTES"}),
                _ => serde_json::Value::Null,
            }),
        None => serde_json::Value::Null,
    }
}

#[cfg(feature = "injector-client")]
fn create_event(
    event_params: &EventProcessingParams<'_>,
    url: Option<String>,
    method: Option<String>,
    latency_ms: Option<u64>,
    headers: &Headers,
    status_code: Option<i32>,
    masked_request: &serde_json::Value,
) -> Event {
    let request_id = event_params.request_id.to_string();
    let event_headers = headers
        .iter()
        .map(|(k, v)| (k.clone(), format!("{v:?}")))
        .collect();

    let mut event = Event {
        request_id: request_id.to_string(),
        timestamp: chrono::Utc::now().timestamp_millis().into(),
        flow_type: event_params.flow_name,
        connector: event_params.connector_name.to_string(),
        url,
        method,
        stage: EventStage::ConnectorCall,
        execution_mode: ExecutionMode::from_shadow_flag(event_params.shadow_mode),
        latency_ms,
        status_code,
        request_data: MaskedSerdeValue::from_masked_optional(masked_request, "connector_request"),
        response_data: None, // Will be set by connector via set_response_body
        error: None,
        headers: event_headers,
        additional_fields: HashMap::new(),
        lineage_ids: event_params.lineage_ids.to_owned(),
        // Deployment/runtime identity (compiled version + optional app/deployment/pod), threaded
        // from application state; serialized as top-level event fields.
        runtime_metadata: event_params.runtime_metadata.clone(),
    };

    event.add_reference_id(event_params.reference_id.as_deref());
    event.add_resource_id(event_params.resource_id.as_deref());
    event.add_service_type(event_params.service_type);
    event.add_service_name(event_params.service_name);
    event.add_tenant_id(event_params.tenant_id);

    event
}

pub enum ApplicationResponse<R> {
    Json(R),
}

pub type CustomResult<T, E> = error_stack::Result<T, E>;
pub type RouterResult<T> = CustomResult<T, ApiErrorResponse>;
pub type RouterResponse<T> = CustomResult<ApplicationResponse<T>, ApiErrorResponse>;

#[cfg_attr(
    feature = "deja",
    deja::http(
        outgoing,
        component = "external_services::service",
        operation = "call_connector_api",
        correlation = Option::<String>::None,
        args = crate::deja_codec::http_args(&request),
        codec = crate::deja_codec::HttpOutcomeCodec,
    )
)]
pub async fn call_connector_api(
    proxy: &ProxyConfig,
    request: Request,
    _flow_name: &str,
    test_mode: bool,
    header_proxy_name: Option<&str>,
) -> CustomResult<Result<Response, Response>, ApiClientError> {
    let url = Url::parse(&request.url).change_context(ApiClientError::UrlEncodingFailed)?;
    let connector_host = url.host_str().unwrap_or("unknown").to_string();

    let should_bypass_proxy = proxy.bypass_urls.contains(&url.to_string())
        || proxy.bypass_hosts.contains(&connector_host);

    let proxy_name = header_proxy_name.unwrap_or("primary");

    // Keep the certificate material on the request so both the initial client
    // and the lazily-created retry client can borrow it without copying PEMs.
    let client_certificate = request.certificate.as_ref();
    let client_certificate_key = request.certificate_key.as_ref();
    let ca_certificate = request.ca_certificate.as_ref();

    let client = create_client(
        proxy,
        should_bypass_proxy,
        proxy_name,
        client_certificate,
        client_certificate_key,
        ca_certificate,
        test_mode,
    )?;

    let headers = request.headers.construct_header_map()?;

    // Process and log the request body based on content type
    let request = {
        match request.method {
            Method::Get => client.get(url),
            Method::Post => {
                let client = client.post(url);
                match request.body {
                    Some(RequestContent::Json(payload)) => client.json(&payload),
                    Some(RequestContent::FormUrlEncoded(payload)) => client.form(&payload),
                    Some(RequestContent::Xml(payload)) => {
                        // For XML content, we need to extract the XML string properly
                        // The payload implements a custom Serialize that generates XML content
                        let body = serde_json::to_string(&payload)
                            .change_context(ApiClientError::UrlEncodingFailed)?;

                        // Properly deserialize the JSON string to extract clean XML
                        let xml_body = if body.starts_with('"') && body.ends_with('"') {
                            // This is a JSON-encoded string, deserialize it properly
                            serde_json::from_str::<String>(&body)
                                .change_context(ApiClientError::UrlEncodingFailed)?
                        } else {
                            // This is already the raw body content
                            body
                        };
                        client.body(xml_body).header("Content-Type", "text/xml")
                    }
                    Some(RequestContent::FormData(data)) => {
                        let (bytes, boundary) = data
                            .render_as_bytes()
                            .change_context(ApiClientError::BodySerializationFailed)?;
                        client.body(bytes).header(
                            "Content-Type",
                            format!("multipart/form-data; boundary={}", boundary),
                        )
                    }
                    Some(RequestContent::RawBytes(payload)) => client.body(payload),
                    _ => client,
                }
            }
            Method::Put => {
                let client = client.put(url);
                match request.body {
                    Some(RequestContent::Json(payload)) => client.json(&payload),
                    Some(RequestContent::FormUrlEncoded(payload)) => client.form(&payload),
                    Some(RequestContent::Xml(payload)) => {
                        let body = serde_json::to_string(&payload)
                            .change_context(ApiClientError::UrlEncodingFailed)?;
                        let xml_body = if body.starts_with('"') && body.ends_with('"') {
                            serde_json::from_str::<String>(&body)
                                .change_context(ApiClientError::UrlEncodingFailed)?
                        } else {
                            body
                        };
                        client.body(xml_body).header("Content-Type", "text/xml")
                    }
                    Some(RequestContent::FormData(data)) => {
                        let (bytes, boundary) = data
                            .render_as_bytes()
                            .change_context(ApiClientError::BodySerializationFailed)?;
                        client.body(bytes).header(
                            "Content-Type",
                            format!("multipart/form-data; boundary={}", boundary),
                        )
                    }
                    Some(RequestContent::RawBytes(payload)) => client.body(payload),
                    _ => client,
                }
            }
            Method::Patch => {
                let client = client.patch(url);
                match request.body {
                    Some(RequestContent::Json(payload)) => client.json(&payload),
                    Some(RequestContent::FormUrlEncoded(payload)) => client.form(&payload),
                    Some(RequestContent::Xml(payload)) => {
                        let body = serde_json::to_string(&payload)
                            .change_context(ApiClientError::UrlEncodingFailed)?;
                        let xml_body = if body.starts_with('"') && body.ends_with('"') {
                            serde_json::from_str::<String>(&body)
                                .change_context(ApiClientError::UrlEncodingFailed)?
                        } else {
                            body
                        };
                        client.body(xml_body).header("Content-Type", "text/xml")
                    }
                    Some(RequestContent::FormData(data)) => {
                        let (bytes, boundary) = data
                            .render_as_bytes()
                            .change_context(ApiClientError::BodySerializationFailed)?;
                        client.body(bytes).header(
                            "Content-Type",
                            format!("multipart/form-data; boundary={}", boundary),
                        )
                    }
                    Some(RequestContent::RawBytes(payload)) => client.body(payload),
                    _ => client,
                }
            }
            Method::Delete => {
                let client = client.delete(url);
                match request.body {
                    Some(RequestContent::Json(payload)) => client.json(&payload),
                    Some(RequestContent::FormUrlEncoded(payload)) => client.form(&payload),
                    Some(RequestContent::Xml(payload)) => {
                        let body = serde_json::to_string(&payload)
                            .change_context(ApiClientError::UrlEncodingFailed)?;
                        let xml_body = if body.starts_with('"') && body.ends_with('"') {
                            serde_json::from_str::<String>(&body)
                                .change_context(ApiClientError::UrlEncodingFailed)?
                        } else {
                            body
                        };
                        client.body(xml_body).header("Content-Type", "text/xml")
                    }
                    Some(RequestContent::FormData(data)) => {
                        let (bytes, boundary) = data
                            .render_as_bytes()
                            .change_context(ApiClientError::BodySerializationFailed)?;
                        client.body(bytes).header(
                            "Content-Type",
                            format!("multipart/form-data; boundary={}", boundary),
                        )
                    }
                    Some(RequestContent::RawBytes(payload)) => client.body(payload),
                    _ => client,
                }
            }
        }
        .add_headers(headers)
    };
    // On "connection closed before message completed", the retry is sent over
    // a NEW TCP connection: a fresh client owns a fresh pool, so nothing stale
    // can be checked out. The fresh client is built lazily, only on the error.
    let (response, retried) = crate::http_client::send_request_with_retry(request, move || {
        create_fresh_client(
            proxy,
            should_bypass_proxy,
            proxy_name,
            client_certificate,
            client_certificate_key,
            ca_certificate,
            test_mode,
        )
    })
    .await;

    if retried {
        #[cfg(feature = "otel")]
        crate::otel_metrics::record_auto_retry_connection_closed(&connector_host);
        tracing::info!(
            connector = %connector_host,
            retry_received_http_response = response.is_ok(),
            "Auto-retried request due to connection closed before message completed"
        );
    }

    if response.is_err() {
        info_log(
            "REQUEST_FAILURE",
            &json!("Unable to send request to connector."),
        );
    }

    handle_response(response).await
}

pub fn create_client(
    proxy_config: &ProxyConfig,
    should_bypass_proxy: bool,
    proxy_name: &str,
    client_certificate: Option<&Secret<String>>,
    client_certificate_key: Option<&Secret<String>>,
    ca_certificate_pem: Option<&Secret<String>>,
    test_mode: bool,
) -> CustomResult<Client, ApiClientError> {
    create_client_impl(
        proxy_config,
        should_bypass_proxy,
        proxy_name,
        client_certificate,
        client_certificate_key,
        ca_certificate_pem,
        test_mode,
        true,
    )
}

/// Builds a brand-new client bypassing the shared client caches. The returned
/// client owns a fresh connection pool, so its first request always dials a
/// new TCP connection. Used as the retry client after a "connection closed
/// before message completed" error: retrying through the shared pool risks
/// checking out another equally stale keep-alive connection.
pub fn create_fresh_client(
    proxy_config: &ProxyConfig,
    should_bypass_proxy: bool,
    proxy_name: &str,
    client_certificate: Option<&Secret<String>>,
    client_certificate_key: Option<&Secret<String>>,
    ca_certificate_pem: Option<&Secret<String>>,
    test_mode: bool,
) -> CustomResult<Client, ApiClientError> {
    create_client_impl(
        proxy_config,
        should_bypass_proxy,
        proxy_name,
        client_certificate,
        client_certificate_key,
        ca_certificate_pem,
        test_mode,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
fn create_client_impl(
    proxy_config: &ProxyConfig,
    should_bypass_proxy: bool,
    proxy_name: &str,
    client_certificate: Option<&Secret<String>>,
    client_certificate_key: Option<&Secret<String>>,
    ca_certificate_pem: Option<&Secret<String>>,
    test_mode: bool,
    use_client_cache: bool,
) -> CustomResult<Client, ApiClientError> {
    match (client_certificate, client_certificate_key) {
        (Some(encoded_certificate), Some(encoded_certificate_key)) => {
            let client_builder =
                get_client_builder(proxy_config, should_bypass_proxy, proxy_name, test_mode)?;

            let identity = create_identity_from_certificate_and_key(
                encoded_certificate,
                encoded_certificate_key,
            )?;
            // NOTE: the client identity certificate is no longer registered as a root CA.
            // Server verification now uses webpki roots plus ca_certificate_pem only.
            let client_builder = ca_certificate_pem
                .map(create_certificate)
                .transpose()?
                .unwrap_or_default()
                .into_iter()
                .fold(
                    client_builder.identity(identity).use_rustls_tls(),
                    |b, ca| b.add_root_certificate(ca),
                );
            client_builder
                .build()
                .change_context(ApiClientError::ClientConstructionFailed)
                .attach_printable("Failed to construct client with certificate and certificate key")
        }
        _ if use_client_cache => {
            get_base_client(proxy_config, should_bypass_proxy, proxy_name, test_mode)
        }
        _ => get_client_builder(proxy_config, should_bypass_proxy, proxy_name, test_mode)?
            .build()
            .change_context(ApiClientError::ClientConstructionFailed)
            .attach_printable("Failed to construct fresh client"),
    }
}

/// Default total timeout (seconds) for a single connector API call.
const DEFAULT_CONNECTOR_REQUEST_TIMEOUT_SECS: u64 = 30;

static DEFAULT_CLIENT: OnceCell<Client> = OnceCell::new();
static PROXY_CLIENT_CACHE: OnceCell<RwLock<HashMap<(Proxy, String), Client>>> = OnceCell::new();

fn get_or_create_proxy_client(
    cache: &RwLock<HashMap<(Proxy, String), Client>>,
    cache_key: (Proxy, String),
    proxy_config: &ProxyConfig,
    should_bypass_proxy: bool,
    proxy_name: &str,
    test_mode: bool,
) -> CustomResult<Client, ApiClientError> {
    let read_result = cache
        .read()
        .ok()
        .and_then(|read_lock| read_lock.get(&cache_key).cloned());

    let client = match read_result {
        Some(cached_client) => {
            tracing::debug!("Retrieved cached proxy client for config: {:?}", cache_key);
            cached_client
        }
        None => {
            let mut write_lock = cache
                .try_write()
                .map_err(|_| ApiClientError::ClientConstructionFailed)?;

            match write_lock.get(&cache_key) {
                Some(cached_client) => {
                    tracing::debug!(
                        "Retrieved cached proxy client after write lock for config: {:?}",
                        cache_key
                    );
                    cached_client.clone()
                }
                None => {
                    tracing::info!("Creating new proxy client for config: {:?}", cache_key);

                    let new_client = get_client_builder(
                        proxy_config,
                        should_bypass_proxy,
                        proxy_name,
                        test_mode,
                    )?
                    .build()
                    .change_context(ApiClientError::ClientConstructionFailed)
                    .attach_printable("Failed to construct proxy client")?;

                    write_lock.insert(cache_key.clone(), new_client.clone());
                    tracing::debug!("Cached new proxy client for config: {:?}", cache_key);
                    new_client
                }
            }
        }
    };

    Ok(client)
}

fn get_base_client(
    proxy_config: &ProxyConfig,
    should_bypass_proxy: bool,
    proxy_name: &str,
    test_mode: bool,
) -> CustomResult<Client, ApiClientError> {
    if let Some(cache_key) = proxy_config.cache_key(should_bypass_proxy, proxy_name) {
        tracing::debug!(
            "Using proxy-specific client cache with key: {:?}",
            cache_key
        );

        let cache = PROXY_CLIENT_CACHE.get_or_init(|| RwLock::new(HashMap::new()));

        let client = get_or_create_proxy_client(
            cache,
            cache_key,
            proxy_config,
            should_bypass_proxy,
            proxy_name,
            test_mode,
        )?;

        Ok(client)
    } else {
        tracing::debug!("No proxy configuration detected, using DEFAULT_CLIENT");

        let client = DEFAULT_CLIENT
            .get_or_try_init(|| {
                tracing::info!("Initializing DEFAULT_CLIENT (no proxy configuration)");
                get_client_builder(proxy_config, should_bypass_proxy, proxy_name, test_mode)?
                    .build()
                    .change_context(ApiClientError::ClientConstructionFailed)
                    .attach_printable("Failed to construct default client")
            })?
            .clone();

        Ok(client)
    }
}

fn load_custom_ca_certificate_from_content(
    mut client_builder: reqwest::ClientBuilder,
    cert_content: &str,
) -> CustomResult<reqwest::ClientBuilder, ApiClientError> {
    let certificate = reqwest::Certificate::from_pem(cert_content.as_bytes())
        .change_context(ApiClientError::InvalidProxyConfiguration)
        .attach_printable("Failed to parse certificate PEM from provided content")?;
    client_builder = client_builder.add_root_certificate(certificate);
    Ok(client_builder)
}

fn get_client_builder(
    proxy_config: &ProxyConfig,
    should_bypass_proxy: bool,
    proxy_name: &str,
    test_mode: bool,
) -> CustomResult<reqwest::ClientBuilder, ApiClientError> {
    let mut client_builder = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .pool_idle_timeout(Duration::from_secs(
            proxy_config
                .idle_pool_connection_timeout
                .unwrap_or_default(),
        ))
        .timeout(Duration::from_secs(
            proxy_config
                .connector_request_timeout
                .unwrap_or(DEFAULT_CONNECTOR_REQUEST_TIMEOUT_SECS),
        ));

    // Disable automatic gzip decompression in test mode
    // Mock server returns decompressed responses, so we need to bypass reqwest's gzip handling
    if test_mode {
        client_builder = client_builder.no_gzip();
    }

    if should_bypass_proxy {
        return Ok(client_builder);
    }

    if !proxy_name.is_empty() && !proxy_config.proxies.contains_key(proxy_name) {
        tracing::warn!(
            proxy_name,
            "x-proxy-name header refers to unknown proxy — falling back to direct connection"
        );
    }

    if let Some(cert) = proxy_config
        .get(proxy_name)
        .and_then(|p| p.active_ca_cert())
    {
        client_builder = load_custom_ca_certificate_from_content(client_builder, cert)?;
    }

    if let Some(url) = proxy_config.effective_https_url(proxy_name) {
        client_builder = client_builder.proxy(
            reqwest::Proxy::https(url)
                .change_context(ApiClientError::InvalidProxyConfiguration)
                .inspect_err(|err| {
                    info_log(
                        "PROXY_ERROR",
                        &json!(format!("HTTPS proxy configuration error. Error: {:?}", err)),
                    );
                })?,
        );
    }

    if let Some(url) = proxy_config.effective_http_url(proxy_name) {
        client_builder = client_builder.proxy(
            reqwest::Proxy::http(url)
                .change_context(ApiClientError::InvalidProxyConfiguration)
                .inspect_err(|err| {
                    info_log(
                        "PROXY_ERROR",
                        &json!(format!("HTTP proxy configuration error. Error: {:?}", err)),
                    );
                })?,
        );
    }

    Ok(client_builder)
}

pub fn create_identity_from_certificate_and_key(
    encoded_certificate: &Secret<String>,
    encoded_certificate_key: &Secret<String>,
) -> Result<reqwest::Identity, error_stack::Report<ApiClientError>> {
    let decoded_certificate = BASE64_ENGINE
        .decode(encoded_certificate.peek().as_bytes())
        .change_context(ApiClientError::CertificateDecodeFailed)?;

    let decoded_certificate_key = BASE64_ENGINE
        .decode(encoded_certificate_key.peek().as_bytes())
        .change_context(ApiClientError::CertificateDecodeFailed)?;

    let certificate = String::from_utf8(decoded_certificate)
        .change_context(ApiClientError::CertificateDecodeFailed)?;

    let certificate_key = String::from_utf8(decoded_certificate_key)
        .change_context(ApiClientError::CertificateDecodeFailed)?;

    let key_chain = format!("{}{}", certificate_key, certificate);
    reqwest::Identity::from_pem(key_chain.as_bytes())
        .change_context(ApiClientError::CertificateDecodeFailed)
}

/// Single PEM-bundle parser used by BOTH runtime client construction
/// ([`create_certificate`]) and config-load validation, so the two can never
/// drift apart (e.g. one switching to `from_pem` while the other doesn't).
pub fn parse_ca_pem_bundle(
    pem: &[u8],
) -> Result<Vec<reqwest::Certificate>, error_stack::Report<ApiClientError>> {
    reqwest::Certificate::from_pem_bundle(pem)
        .change_context(ApiClientError::CertificateDecodeFailed)
}

pub fn create_certificate(
    encoded_certificate: &Secret<String>,
) -> Result<Vec<reqwest::Certificate>, error_stack::Report<ApiClientError>> {
    let decoded_certificate = BASE64_ENGINE
        .decode(encoded_certificate.peek().as_bytes())
        .change_context(ApiClientError::CertificateDecodeFailed)?;

    let certificate = String::from_utf8(decoded_certificate)
        .change_context(ApiClientError::CertificateDecodeFailed)?;
    parse_ca_pem_bundle(certificate.as_bytes())
}

async fn handle_response(
    response: CustomResult<reqwest::Response, ApiClientError>,
) -> CustomResult<Result<Response, Response>, ApiClientError> {
    response
        .async_map(|resp| async {
            let status_code = resp.status().as_u16();
            let headers = Some(resp.headers().to_owned());
            match status_code {
                200..=202 | 302 | 204 => {
                    let response = resp
                        .bytes()
                        .await
                        .change_context(ApiClientError::ResponseDecodingFailed)?;
                    Ok(Ok(Response {
                        headers,
                        response,
                        status_code,
                    }))
                }
                500..=599 => {
                    let bytes = resp.bytes().await.map_err(|error| {
                        report!(error).change_context(ApiClientError::ResponseDecodingFailed)
                    })?;

                    Ok(Err(Response {
                        headers,
                        response: bytes,
                        status_code,
                    }))
                }

                400..=499 => {
                    let bytes = resp.bytes().await.map_err(|error| {
                        report!(error).change_context(ApiClientError::ResponseDecodingFailed)
                    })?;

                    Ok(Err(Response {
                        headers,
                        response: bytes,
                        status_code,
                    }))
                }
                _ => {
                    info_log(
                        "UNEXPECTED_RESPONSE",
                        &json!("Unexpected response from server."),
                    );
                    Err(report!(ApiClientError::UnexpectedServerResponse))
                }
            }
        })
        .await?
}

/// Helper function to remove BOM from response bytes and convert to string
fn strip_bom_and_convert_to_string(response_bytes: &[u8]) -> Option<String> {
    let stripped = common_utils::bytes_utils::strip_utf8_bom(response_bytes);
    String::from_utf8(stripped.to_vec()).ok()
}

#[cfg(feature = "injector-client")]
fn extract_raw_connector_request(connector_request: &Request) -> String {
    // Extract actual body content
    let body_content = match connector_request.body.as_ref() {
        Some(request) => {
            match request {
                // For RawBytes (e.g., SOAP XML), use the string directly without JSON parsing
                RequestContent::RawBytes(_) => {
                    serde_json::Value::String(request.get_inner_value().expose())
                }
                // For other content types, try to parse as JSON
                RequestContent::Json(_)
                | RequestContent::FormUrlEncoded(_)
                | RequestContent::FormData(_)
                | RequestContent::Xml(_) => {
                    let exposed_value = request.get_inner_value().expose();
                    serde_json::from_str(&exposed_value).unwrap_or_else(|_| {
                        tracing::warn!("failed to parse body as JSON, treating as string in extract_raw_connector_request");
                        serde_json::Value::String(exposed_value)
                    })
                }
            }
        }
        None => serde_json::Value::Null,
    };
    // Extract unmasked headers
    let headers_content = connector_request
        .headers
        .iter()
        .map(|(k, v)| {
            let value = match v {
                Maskable::Normal(val) => val.clone(),
                Maskable::Masked(val) => val.clone().expose().to_string(),
            };
            (k.clone(), value)
        })
        .collect::<HashMap<_, _>>();

    // Create complete request with actual content
    json!({
        "url": connector_request.url,
        "method": connector_request.method.to_string(),
        "headers": headers_content,
        "body": body_content
    })
    .to_string()
}

pub(super) trait HeaderExt {
    fn construct_header_map(self) -> CustomResult<reqwest::header::HeaderMap, ApiClientError>;
}

impl HeaderExt for Headers {
    fn construct_header_map(self) -> CustomResult<reqwest::header::HeaderMap, ApiClientError> {
        use reqwest::header::{HeaderMap, HeaderName, HeaderValue};

        self.into_iter().try_fold(
            HeaderMap::new(),
            |mut header_map, (header_name, header_value)| {
                let header_name = HeaderName::from_str(&header_name)
                    .change_context(ApiClientError::HeaderMapConstructionFailed)?;
                let header_value = header_value.into_inner();
                let header_value = HeaderValue::from_str(&header_value)
                    .change_context(ApiClientError::HeaderMapConstructionFailed)?;
                header_map.append(header_name, header_value);
                Ok(header_map)
            },
        )
    }
}

pub(super) trait RequestBuilderExt {
    fn add_headers(self, headers: reqwest::header::HeaderMap) -> Self;
}

impl RequestBuilderExt for reqwest::RequestBuilder {
    fn add_headers(mut self, headers: reqwest::header::HeaderMap) -> Self {
        self = self.headers(headers);
        self
    }
}

/// Parse the `x-external-vault-metadata` header from vault headers and return the config.
///
/// The header value is expected to be a **base64-encoded** JSON string representing
/// an [`ExternalVaultProxyConfig`]. This function decodes the base64 payload, converts
/// it to a UTF-8 string, and then deserializes the JSON.
#[cfg(feature = "injector-client")]
fn parse_external_vault_config(
    vault_headers: Option<&HashMap<String, Secret<String>>>,
) -> Option<ExternalVaultProxyConfig> {
    use base64::{engine::general_purpose::STANDARD as BASE64_ENGINE, Engine};

    vault_headers
        .and_then(|vh| vh.get(consts::X_EXTERNAL_VAULT_METADATA))
        .and_then(|header_value| {
            let encoded = header_value.clone().expose();
            let decoded_bytes = BASE64_ENGINE
                .decode(&encoded)
                .inspect_err(|e| {
                    tracing::warn!("Failed to base64-decode external vault metadata: {:?}", e);
                })
                .ok()?;

            let json_str = String::from_utf8(decoded_bytes)
                .inspect_err(|e| {
                    tracing::warn!("External vault metadata is not valid UTF-8: {:?}", e);
                })
                .ok()?;

            serde_json::from_str::<ExternalVaultProxyConfig>(&json_str)
                .inspect_err(|e| {
                    tracing::warn!("Failed to parse external vault metadata JSON: {:?}", e);
                })
                .ok()
        })
}

#[cfg(feature = "injector-client")]
/// Apply parsed external vault proxy config to the injector request's connection config.
fn apply_vault_config_to_injector(
    injector_request: &mut injector::InjectorRequest,
    vault_cfg: ExternalVaultProxyConfig,
) {
    tracing::info!(
        vault_connector_type = ?vault_cfg.vault_connector_type,
        vault_connector_id = ?vault_cfg.vault_connector_id,
        "Applying external vault proxy config to injector request"
    );

    // Map local VaultConnectorType to injector's VaultConnectorType
    injector_request.connection_config.vault_connector_type =
        Some(match vault_cfg.vault_connector_type {
            VaultConnectorType::Proxy => injector::VaultConnectorType::Proxy,
            VaultConnectorType::Transformation => injector::VaultConnectorType::Transformation,
        });

    // Map vault_connector_id string to injector's VaultConnectors enum
    injector_request.connection_config.vault_connector_id = vault_cfg
        .vault_connector_id
        .as_deref()
        .and_then(|id| match id.to_lowercase().as_str() {
            "vgs" => Some(injector::VaultConnectors::VGS),
            "hyperswitch_vault" => Some(injector::VaultConnectors::HyperswitchVault),
            _ => {
                tracing::warn!("Unknown vault_connector_id: {}", id);
                None
            }
        });

    // Apply metadata-specific config (proxy_url/ca_cert or vault_endpoint/auth)
    match vault_cfg.metadata {
        ExternalVaultProxyMetadata::VgsMetadata(vgs) => {
            injector_request.connection_config.proxy_url =
                Some(Secret::new(vgs.proxy_url.to_string()));
            injector_request.connection_config.ca_cert = Some(vgs.certificate);
        }
        ExternalVaultProxyMetadata::HyperswitchVaultMetadata(hsv) => {
            injector_request.connection_config.vault_endpoint = Some(hsv.vault_endpoint);
            injector_request.connection_config.vault_auth_data =
                Some(injector::VaultConnectorAuth {
                    api_key: hsv.vault_auth_data.api_key,
                    profile_id: hsv.vault_auth_data.profile_id,
                });
            // Thread optional proxy egress (e.g. Squid) through to the injector. Sourced
            // from the router's own [proxy] config, not per-MCA metadata — HyperswitchVault
            // is a plain CONNECT-tunnel egress, so no CA certificate is needed here (unlike
            // VGS's MITM proxy above).
            injector_request.connection_config.proxy_url =
                hsv.proxy_url.map(|u| Secret::new(u.to_string()));
        }
    }
}

/// Build an `InjectorRequest` from connector request components and vault metadata.
///
/// Constructs the base request and enriches the `connection_config` with external vault
/// proxy metadata (VGS proxy_url/ca_cert, or HyperswitchVault endpoint/auth) if the
/// `x-external-vault-metadata` header is present in vault headers.
#[cfg(feature = "injector-client")]
#[allow(clippy::too_many_arguments)]
fn build_injector_request(
    endpoint: Url,
    http_method: HttpMethod,
    template: String,
    token_data: TokenData,
    headers: HashMap<String, Secret<String>>,
    backup_proxy_url: Option<Secret<String>>,
    vault_headers: Option<&HashMap<String, Secret<String>>>,
    transformation: Option<injector::ProxyTransformation>,
) -> injector::InjectorRequest {
    let mut injector_request = injector::InjectorRequest::new(
        endpoint,
        http_method,
        template,
        token_data,
        Some(headers),
        backup_proxy_url,
        None,
        None,
        None,
    );

    injector_request.connection_config.transformation = transformation;

    if let Some(vault_cfg) = parse_external_vault_config(vault_headers) {
        apply_vault_config_to_injector(&mut injector_request, vault_cfg);
    }

    injector_request
}

/// The connector's transformation as the injector's type, which has the same shape.
#[cfg(feature = "injector-client")]
fn to_injector_transformation(
    transformation: ProxyTransformation,
) -> injector::ProxyTransformation {
    let encoding = |encoding| match encoding {
        ProxyEncoding::Base64 => injector::ProxyEncoding::Base64,
        ProxyEncoding::LowerHex => injector::ProxyEncoding::LowerHex,
        ProxyEncoding::Base64UrlPadded => injector::ProxyEncoding::Base64UrlPadded,
    };
    injector::ProxyTransformation {
        steps: transformation
            .steps
            .into_iter()
            .map(|step| match step {
                ProxyTransformInstruction::Encrypt {
                    field,
                    scheme,
                    key,
                    encoding: ciphertext_encoding,
                } => injector::ProxyTransformInstruction::Encrypt {
                    field,
                    scheme: match scheme {
                        ProxyEncryptScheme::RsaOaepSha256 => {
                            injector::ProxyEncryptScheme::RsaOaepSha256
                        }
                    },
                    key,
                    encoding: encoding(ciphertext_encoding),
                },
                ProxyTransformInstruction::Serialize { format } => {
                    injector::ProxyTransformInstruction::Serialize {
                        format: match format {
                            ProxySerializeFormat::Json => injector::ProxySerializeFormat::Json,
                        },
                    }
                }
                ProxyTransformInstruction::Sign {
                    message,
                    scheme,
                    key,
                    encoding: signature_encoding,
                    header,
                } => injector::ProxyTransformInstruction::Sign {
                    message: message
                        .into_iter()
                        .map(|part| match part {
                            ProxyMessagePart::Literal(text) => {
                                injector::ProxyMessagePart::Literal(text)
                            }
                            ProxyMessagePart::SigningKey => injector::ProxyMessagePart::SigningKey,
                            ProxyMessagePart::Header(name) => {
                                injector::ProxyMessagePart::Header(name)
                            }
                            ProxyMessagePart::Body => injector::ProxyMessagePart::Body,
                        })
                        .collect(),
                    scheme: match scheme {
                        ProxySignScheme::HmacSha256 => injector::ProxySignScheme::HmacSha256,
                    },
                    key,
                    encoding: match signature_encoding {
                        ProxySignEncoding::Single(value) => {
                            injector::ProxySignEncoding::Single(encoding(value))
                        }
                        ProxySignEncoding::Multiple(values) => {
                            injector::ProxySignEncoding::Multiple(
                                values.into_iter().map(encoding).collect(),
                            )
                        }
                    },
                    header,
                },
            })
            .collect(),
    }
}

#[derive(Debug, Default, serde::Deserialize, Clone, strum::EnumString)]
pub enum Tag {
    /// General.
    #[default]
    General,
    /// Redis: get.
    RedisGet,
    /// Redis: set.
    RedisSet,
    /// API: incoming web request.
    ApiIncomingRequest,
    /// API: outgoing web request body.
    ApiOutgoingRequestBody,
    /// API: outgoingh headers
    ApiOutgoingRequestHeaders,
    /// End Request
    EndRequest,
    /// Call initiated to connector.
    InitiatedToConnector,
    /// Incoming response
    IncomingApi,
    /// Api Outgoing Request
    OutgoingApi,
}

#[inline]
pub fn debug_log(action: &str, message: &serde_json::Value) {
    tracing::debug!(tags = %action, json_value= %message);
}

#[inline]
pub fn info_log(action: &str, message: &serde_json::Value) {
    tracing::info!(tags = %action, json_value= %message);
}

#[inline]
pub fn error_log(action: &str, message: &serde_json::Value) {
    tracing::error!(tags = %action, json_value= %message);
}

#[inline]
pub fn warn_log(action: &str, message: &serde_json::Value) {
    tracing::warn!(tags = %action, json_value= %message);
}
