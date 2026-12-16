use std::collections::HashSet;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Arc;

use common_utils::{
    connector_request_kafka::{ConnectorRequestKafkaConfig, ConnectorRequestKafkaConfigPatch},
    connector_response_masking::{CompiledMaskingKeys, ConnectorResponseMaskingConfig},
    consts,
    events::{CompiledLogFieldsConfig, EventConfig, RuntimeMetadata, RuntimeMetadataPatch},
    metadata::HeaderMaskingConfig,
    superposition_config::{SuperpositionClientConfig, SuperpositionSource},
    SuperpositionConfig,
};
use domain_types::{
    connector_types::{
        AuthenticatorConnectorEnum, ConnectorEnum, FrmConnectorEnum, PayoutConnectorEnum,
        SurchargeConnectorEnum,
    },
    types::{Connectors, ProxyConfig},
};

use crate::{
    error::ConfigurationError,
    logger::config::{Log, LogPatch},
};
use serde::{de::Error, Deserialize, Deserializer, Serialize};
#[derive(Debug, Deserialize, Serialize, Clone, config_patch_derive::Patch)]
pub struct Config {
    pub common: Common,
    pub server: Server,
    pub metrics: MetricsServer,
    /// Logging configuration, including request-level log field overrides.
    pub log: Log,
    #[patch(ignore)]
    pub proxy: ProxyConfig,
    /// Dependency health settings are loaded at startup.
    #[serde(default)]
    #[patch(ignore)]
    pub health: HealthConfig,
    #[patch(ignore)]
    pub connectors: Connectors,
    /// Requests must not change audit payloads or publication settings.
    #[serde(default)]
    #[patch(ignore)]
    pub events: EventConfig,
    #[serde(default)]
    pub lineage: LineageConfig,
    /// Only operators may decide which metadata headers are safe to log unmasked.
    #[serde(default)]
    #[patch(ignore)]
    pub unmasked_headers: HeaderMaskingConfig,
    /// Requests must not expand the set of connector response fields visible in logs.
    #[serde(default)]
    #[patch(ignore)]
    pub connector_response_masking: ConnectorResponseMaskingConfig,
    #[serde(default)]
    #[patch(ignore)]
    pub test: TestConfig,
    #[serde(default)]
    pub api_tags: ApiTagConfig,
    #[serde(default)]
    #[patch(ignore)]
    pub webhook_source_verification_call: WebhookSourceVerificationCall,
    #[serde(default)]
    pub connector_request_kafka: ConnectorRequestKafkaConfig,
    /// Deployment / runtime identity stamped on every event. `application_name` / `deployment_id` /
    /// `pod_name` come from `CS__RUNTIME_METADATA__*` (optional; deployment-provided via the k8s
    /// Downward API). `version` is not read from config — it is set in `main` from the compiled
    /// build. Absent optional values are simply omitted and never fail startup.
    #[serde(default)]
    pub runtime_metadata: RuntimeMetadata,
    /// Where Superposition policy comes from: the baked file (default) or a remote
    /// workspace. Loadable from the `[superposition]` table and `CS__SUPERPOSITION__*`
    /// env vars, but excluded from the per-request `x-config-override` surface via
    /// `#[patch(ignore)]`: a request header must never be able to repoint the policy
    /// source or hand the process a different token.
    #[serde(default)]
    #[patch(ignore)]
    pub superposition: SuperpositionClientConfig,
    /// Deployment-only secrets backend, matching Hyperswitch.
    #[serde(default)]
    #[patch(ignore)]
    pub secrets_management: external_services::secrets_management::SecretsManagementConfig,
    /// The initialised Superposition provider (connector URL resolution, the déjà
    /// sampler). Built at startup from `superposition` + `config/superposition.toml`.
    #[serde(skip)]
    #[patch(ignore)]
    pub superposition_config: Option<Arc<SuperpositionConfig>>,
    /// Pre-compiled log fields for golden log lines.
    /// Compiled at startup from `[log.fields.incoming]` and `[log.fields.outgoing]`.
    /// Rebuilt from logging configuration after startup loading and request overrides.
    #[serde(skip)]
    #[patch(ignore)]
    pub log_fields: Arc<CompiledLogFieldsConfig>,
    #[serde(skip)]
    #[patch(ignore)]
    pub masking_keys: Arc<CompiledMaskingKeys>,
    /// Déjà record/replay configuration. Loadable from the `[deja]` TOML table and
    /// `CS__DEJA__*` env vars, but deliberately excluded from the per-request
    /// `x-config-override` surface via `#[patch(ignore)]`: a request header must never
    /// be able to enable recording, switch modes, or redirect the sink. The generated
    /// `ConfigPatch` is `deny_unknown_fields`, so an override mentioning `deja` is rejected.
    #[cfg(feature = "deja")]
    #[serde(default)]
    #[patch(ignore)]
    pub deja: crate::deja_config::DejaConfig,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct HealthConfig {
    /// HTTPS destination for the proxy egress probe.
    pub proxy_probe_url: String,
}

impl Default for HealthConfig {
    fn default() -> Self {
        Self {
            proxy_probe_url: "https://api.stripe.com/healthcheck".to_owned(),
        }
    }
}

#[derive(Clone, Deserialize, Debug, Default, Serialize, PartialEq, config_patch_derive::Patch)]
pub struct LineageConfig {
    /// Enable processing of x-lineage-ids header
    pub enabled: bool,
    /// Custom header name (default: x-lineage-ids)
    #[serde(default = "default_lineage_header")]
    pub header_name: String,
    /// Prefix for lineage fields in events
    #[serde(default = "default_lineage_prefix")]
    pub field_prefix: String,
}

fn default_lineage_header() -> String {
    consts::X_LINEAGE_IDS.to_string()
}

fn default_lineage_prefix() -> String {
    consts::LINEAGE_FIELD_PREFIX.to_string()
}

/// Test mode configuration for mock server integration
#[derive(Clone, Deserialize, Debug, Default, Serialize, PartialEq, config_patch_derive::Patch)]
pub struct TestConfig {
    #[serde(default)]
    pub enabled: bool,
    pub mock_server_url: Option<String>,
}

impl TestConfig {
    /// Create test context if enabled, validating configuration
    pub fn create_test_context(
        &self,
        request_id: &str,
    ) -> Result<Option<external_services::service::TestContext>, config::ConfigError> {
        self.enabled
            .then(|| {
                self.mock_server_url
                    .as_ref()
                    .ok_or_else(|| {
                        config::ConfigError::Message(
                            "Test mode enabled but mock_server_url is not set".to_string(),
                        )
                    })
                    .map(|url| external_services::service::TestContext {
                        session_id: request_id.to_string(),
                        mock_server_url: url.clone(),
                    })
            })
            .transpose()
    }
}

/// API tag configuration for flow-based tagging with payment method type support
///
/// Environment variable format (case-insensitive):
/// - Simple flow: CS__API_TAGS__TAGS__PSYNC=GW_TXN_SYNC
/// - With payment method: CS__API_TAGS__TAGS__AUTHORIZE_UPICOLLECT=GW_INIT_COLLECT
///
/// TOML format:
/// ```toml
/// [api_tags.tags]
/// psync = "GW_TXN_SYNC"
/// authorize_upicollect = "GW_INIT_COLLECT"
/// ```
///
/// Note: Config crate lowercases env var keys, lookup is case-insensitive
#[derive(Clone, Deserialize, Debug, Default, Serialize, PartialEq, config_patch_derive::Patch)]
pub struct ApiTagConfig {
    #[serde(default)]
    pub tags: std::collections::HashMap<String, String>,
}

impl ApiTagConfig {
    /// Get API tag for a flow, optionally refined by payment method type
    ///
    /// Lookup order (case-insensitive):
    /// 1. If payment_method_type provided: try "flow_paymentmethodtype" (composite key)
    /// 2. Fall back to "flow" (simple key)
    /// 3. Return None if not found
    ///
    /// Note: Keys are lowercased for lookup because config crate lowercases env var keys
    pub fn get_tag(
        &self,
        flow: common_utils::events::FlowName,
        payment_method_type: Option<common_enums::PaymentMethodType>,
    ) -> Option<String> {
        let flow_str = flow.as_str();

        payment_method_type.map_or_else(
            || {
                let result = self.tags.get(&flow_str.to_lowercase()).cloned();
                if result.is_none() {
                    tracing::debug!(
                        flow = %flow_str,
                        payment_method_type = ?payment_method_type,
                        "No API tag configured for flow"
                    );
                }
                result
            },
            |pmt| {
                let composite_key = format!("{flow_str}_{pmt:?}").to_lowercase();
                let result = self.tags.get(&composite_key).cloned();
                if result.is_none() {
                    tracing::debug!(
                        flow = %flow_str,
                        payment_method_type = ?payment_method_type,
                        "No API tag configured for flow with payment method type"
                    );
                }
                result
            },
        )
    }
}

#[derive(Clone, Deserialize, Debug, Serialize, PartialEq, config_patch_derive::Patch)]
pub struct Common {
    pub environment: consts::Env,
    /// Controls whether raw connector request/response payloads are included in
    /// responses returned to the client.
    ///
    /// Enabling this can significantly increase gRPC response size.
    /// Only operators may enable returning potentially sensitive connector data.
    #[serde(default = "default_return_connector_data")]
    #[patch(ignore)]
    pub return_raw_connector_data: bool,
    /// Controls whether typed connector request/response payloads are included
    /// in responses returned to the client.
    /// Only operators may enable returning potentially sensitive connector data.
    #[serde(default = "default_return_connector_data")]
    #[patch(ignore)]
    pub return_typed_connector_data: bool,
}

fn default_return_connector_data() -> bool {
    true
}

impl Default for Common {
    fn default() -> Self {
        Self {
            environment: consts::Env::Development,
            return_raw_connector_data: true,
            return_typed_connector_data: true,
        }
    }
}

impl Common {
    pub fn validate(&self) -> Result<(), config::ConfigError> {
        let environment = &self.environment;
        match environment {
            consts::Env::Development | consts::Env::Production | consts::Env::Sandbox => Ok(()),
        }
    }
}

#[derive(Clone, Deserialize, Debug, Serialize, PartialEq, config_patch_derive::Patch)]
pub struct Server {
    pub host: String,
    pub port: u16,
    #[serde(rename = "type", default)]
    pub type_: ServiceType,
}

#[derive(Clone, Deserialize, Debug, Serialize, PartialEq, config_patch_derive::Patch)]
pub struct MetricsServer {
    pub host: String,
    pub port: u16,
    /// OpenTelemetry (OTLP) push pipeline configuration. Disabled by default; the
    /// Prometheus scrape endpoint at `/metrics` is unaffected.
    #[serde(default)]
    pub otel: OtelMetricsConfig,
}

/// OpenTelemetry metrics push (OTLP) configuration.
///
/// When `enabled`, the service exports its gRPC metrics over OTLP/gRPC to an
/// OpenTelemetry Collector at `otel_exporter_otlp_endpoint`, mirroring the
/// hyperswitch app's telemetry pipeline. This is additive to the existing
/// Prometheus `/metrics` scrape endpoint.
#[derive(Clone, Deserialize, Debug, Serialize, PartialEq, Default, config_patch_derive::Patch)]
pub struct OtelMetricsConfig {
    /// Whether the OTLP metrics push pipeline is enabled.
    #[serde(default)]
    pub enabled: bool,
    /// OTLP collector endpoint (gRPC), e.g. `http://otel-collector:4317`.
    #[serde(default)]
    pub otel_exporter_otlp_endpoint: Option<String>,
    /// Per-export timeout in milliseconds.
    #[serde(default)]
    pub otel_exporter_otlp_timeout_ms: Option<u64>,
    /// Interval between metric pushes, in seconds (default 3).
    #[serde(default)]
    pub collection_interval_secs: Option<u64>,
    /// Per-export timeout, in seconds (default 10).
    #[serde(default)]
    pub export_timeout_secs: Option<u64>,
}

#[derive(Clone, Deserialize, Serialize, Debug, Default, PartialEq, config_patch_derive::Patch)]
#[serde(rename_all = "snake_case")]
pub enum ServiceType {
    #[default]
    Grpc,
    Http,
}

/// Helper function to deserialize a comma-separated string into a HashSet
fn deserialize_hashset_inner<T>(value: impl AsRef<str>) -> Result<HashSet<T>, String>
where
    T: Eq + FromStr + std::hash::Hash,
    <T as FromStr>::Err: std::fmt::Display,
{
    let (values, errors) = value
        .as_ref()
        .trim()
        .split(',')
        .map(|s| {
            T::from_str(s.trim()).map_err(|error| {
                format!(
                    "Unable to deserialize `{}` as `{}`: {error}",
                    s.trim(),
                    std::any::type_name::<T>()
                )
            })
        })
        .fold(
            (HashSet::new(), Vec::new()),
            |(mut values, mut errors), result| match result {
                Ok(t) => {
                    values.insert(t);
                    (values, errors)
                }
                Err(error) => {
                    errors.push(error);
                    (values, errors)
                }
            },
        );
    if !errors.is_empty() {
        Err(format!("Some errors occurred:\n{}", errors.join("\n")))
    } else {
        Ok(values)
    }
}

/// Deserializer for Option<HashSet> from comma-separated string
/// Handles Option<String> input and returns Option<HashSet> for config_patch_derive::Patch
fn deserialize_hashset<'a, D, T>(deserializer: D) -> Result<Option<HashSet<T>>, D::Error>
where
    D: Deserializer<'a>,
    T: Eq + FromStr + std::hash::Hash,
    <T as FromStr>::Err: std::fmt::Display,
{
    match Option::<String>::deserialize(deserializer)? {
        Some(s) if !s.trim().is_empty() => deserialize_hashset_inner(s)
            .map(Some)
            .map_err(D::Error::custom),
        _ => Ok(None), // Empty string or None -> None
    }
}

/// Configuration for connectors that require external API calls for webhook source verification
/// (e.g., PayPal's verify-webhook-signature endpoint)
#[derive(Clone, Deserialize, Debug, Default, Serialize, PartialEq, config_patch_derive::Patch)]
pub struct WebhookSourceVerificationCall {
    /// Comma-separated list of connector names that require external verification calls
    /// Example: "paypal" or "paypal,adyen"
    #[serde(deserialize_with = "deserialize_hashset")]
    #[patch(ignore)]
    pub connectors_with_webhook_source_verification_call: Option<HashSet<ConnectorEnum>>,
}

impl WebhookSourceVerificationCall {
    /// Check if a connector requires external webhook source verification call
    pub fn requires_external_verification(&self, connector: &ConnectorEnum) -> bool {
        self.connectors_with_webhook_source_verification_call
            .as_ref()
            .map(|set| set.contains(connector))
            .unwrap_or(false)
    }
}

fn is_known_connector(name: &str) -> bool {
    ConnectorEnum::from_str(name).is_ok()
        || SurchargeConnectorEnum::from_str(name).is_ok()
        || PayoutConnectorEnum::from_str(name).is_ok()
        || FrmConnectorEnum::from_str(name).is_ok()
        || AuthenticatorConnectorEnum::from_str(name).is_ok()
}

impl Config {
    /// Resolve deployment secrets once after loading config and before initializing
    /// their consumers. File-only Superposition does not need a secrets client.
    pub async fn resolve_secrets(&mut self) -> Result<(), String> {
        if self.superposition.source != SuperpositionSource::Remote {
            return Ok(());
        }

        let client = self
            .secrets_management
            .get_secret_management_client()
            .await
            .map_err(|error| format!("Failed to initialize secrets management: {error}"))?;
        self.superposition.token = client
            .get_secret(self.superposition.token.clone())
            .await
            .map_err(|error| format!("Failed to decrypt Superposition token: {error}"))?;
        Ok(())
    }

    /// Recompute derived / cached fields from the raw config values.
    ///
    /// Call this after deserialization **and** after applying a config-override patch.
    /// Any `#[serde(skip)] #[patch(ignore)]` field that is derived from patchable
    /// config should be rebuilt here.
    pub fn post_patch_processing(&mut self) {
        #[cfg(feature = "log-transformations")]
        {
            self.log_fields = Arc::new(CompiledLogFieldsConfig::compile(
                self.log.fields.enabled,
                &self.log.fields.incoming,
                &self.log.fields.outgoing,
            ));
            self.masking_keys = Arc::new(CompiledMaskingKeys::compile(
                &self.connector_response_masking,
            ));
        }
    }

    /// Function to build the configuration by picking it from default locations
    pub fn new() -> Result<Self, config::ConfigError> {
        Self::new_with_config_path(None)
    }

    /// Function to build the configuration by picking it from default locations
    pub fn new_with_config_path(
        explicit_config_path: Option<PathBuf>,
    ) -> Result<Self, config::ConfigError> {
        let env = consts::Env::current_env();
        let config_path = Self::config_path(&env, explicit_config_path);

        let config_builder =
            Self::builder(&env)?.add_source(config::File::from(config_path).required(false));

        let environment_source = config::Environment::with_prefix(consts::ENV_PREFIX)
            .try_parsing(true)
            .separator("__")
            .list_separator(",")
            .with_list_parse_key("proxy.bypass_hosts")
            .with_list_parse_key("proxy.bypass_urls")
            .with_list_parse_key("redis.cluster_urls")
            .with_list_parse_key("database.tenants")
            .with_list_parse_key("log.kafka.brokers")
            .with_list_parse_key("events.brokers")
            .with_list_parse_key("connector_request_kafka.brokers")
            .with_list_parse_key("unmasked_headers.keys");
        #[cfg(feature = "deja")]
        let environment_source =
            environment_source.with_list_parse_key("deja.recording.kafka.brokers");
        let config = config_builder.add_source(environment_source).build()?;

        #[allow(clippy::print_stderr)]
        let config: Self = serde_path_to_error::deserialize(config).map_err(|error| {
            eprintln!("Unable to deserialize application configuration: {error}");
            error.into_inner()
        })?;

        let config = {
            let mut config = config;
            config.post_patch_processing();

            // Superposition is never a reason to refuse boot. A remote source whose
            // settings cannot describe a workspace (no endpoint/token/org/workspace) is
            // reported — the logger is not up yet, so to stderr — and the source is set
            // back to the file: the process serves policy from the baked
            // config/superposition.toml, the same fail-open posture as a déjà record
            // misconfiguration. Payments are never blocked by a policy source.
            if config.superposition.source == SuperpositionSource::Remote {
                #[allow(clippy::print_stderr)]
                if let Err(error) = config.superposition.validate() {
                    eprintln!(
                        "superposition configuration error: {error}; source set to file, \
                         policy comes from the baked config/superposition.toml"
                    );
                    config.superposition.source = SuperpositionSource::File;
                }
            }
            config
        };

        // Validate the environment field
        config.common.validate()?;

        // Fail loud at boot on an unsafe déjà configuration (e.g. replay in production).
        #[cfg(feature = "deja")]
        config.deja.validate(&config.common.environment)?;

        // Fail fast on malformed platform CA config, using the same PEM parser as
        // runtime client construction. Iterates the hand-maintained list in
        // `Connectors::server_ca_bundles` — a new connector with a CA bundle must be
        // registered there to be validated here.
        for (connector, pem) in config.connectors.server_ca_bundles() {
            let pem = pem.trim();
            if !pem.is_empty() {
                external_services::service::parse_ca_pem_bundle(pem.as_bytes()).map_err(|err| {
                    config::ConfigError::Message(format!(
                        "Invalid `connectors.{connector}.server_ca_bundle`: expected a valid PEM \
                         CA bundle: {err}"
                    ))
                })?;
            }
        }

        let unknown = config
            .connector_response_masking
            .unknown_connectors(is_known_connector);
        if !unknown.is_empty() {
            return Err(config::ConfigError::Message(format!(
                "connector_response_masking.connector_keys: unknown connector(s) `{}`",
                unknown.join("`, `")
            )));
        }

        Ok(config)
    }

    pub fn builder(
        environment: &consts::Env,
    ) -> Result<config::ConfigBuilder<config::builder::DefaultState>, config::ConfigError> {
        config::Config::builder()
            // Here, it should be `set_override()` not `set_default()`.
            // "env" can't be altered by config field.
            // Should be single source of truth.
            .set_override("env", environment.to_string())
    }

    /// Config path.
    pub fn config_path(
        environment: &consts::Env,
        explicit_config_path: Option<PathBuf>,
    ) -> PathBuf {
        let mut config_path = PathBuf::new();
        if let Some(explicit_config_path_val) = explicit_config_path {
            config_path.push(explicit_config_path_val);
        } else {
            let config_directory: String = "config".into();
            let config_file_name = environment.config_path();

            config_path.push(workspace_path());
            config_path.push(config_directory);
            config_path.push(config_file_name);
        }
        config_path
    }
}

impl Server {
    pub async fn tcp_listener(&self) -> Result<tokio::net::TcpListener, ConfigurationError> {
        let loc = format!("{}:{}", self.host, self.port);

        tracing::info!(loc = %loc, "binding the server");

        Ok(tokio::net::TcpListener::bind(loc).await?)
    }
}

impl MetricsServer {
    pub async fn tcp_listener(&self) -> Result<tokio::net::TcpListener, ConfigurationError> {
        let loc = format!("{}:{}", self.host, self.port);

        tracing::info!(loc = %loc, "binding the server");

        Ok(tokio::net::TcpListener::bind(loc).await?)
    }
}

pub fn workspace_path() -> PathBuf {
    if let Ok(manifest_dir) = std::env::var("CARGO_MANIFEST_DIR") {
        let mut path = PathBuf::from(manifest_dir.clone());

        // Traverse up until we find the workspace root (a Cargo.toml with [workspace])
        while path.parent().is_some() {
            let cargo_toml = path.join("Cargo.toml");
            if cargo_toml.exists() {
                if let Ok(content) = std::fs::read_to_string(&cargo_toml) {
                    if content.contains("[workspace]") {
                        return path;
                    }
                }
            }
            path.pop();
        }

        // Fallback: return current dir if workspace not found
        PathBuf::from(manifest_dir)
    } else {
        PathBuf::from(".")
    }
}
