use std::{sync::Arc, time::Duration};

use axum::{extract::State, http::StatusCode, routing::get, Json, Router};
use common_utils::events::EventConfig;
use domain_types::types::ProxyConfig;
use grpc_api_types::dependency_health::{
    dependency_health_service_server::DependencyHealthService, DependencyHealthCheckRequest,
    DependencyHealthCheckResponse, DependencyStatus,
};
use reqwest::Url;
use serde::Serialize;
use tokio::sync::Semaphore;
use ucs_env::configs::Config;

const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
const PRIMARY_PROXY: &str = "primary";

struct Checks {
    events: EventConfig,
    proxy: ProxyConfig,
    proxy_probe_url: Option<String>,
    in_flight: Arc<Semaphore>,
}

#[derive(Clone)]
pub(crate) struct DependencyHealth(Arc<Checks>);

impl DependencyHealth {
    pub(crate) fn from_config(config: &Config) -> Option<Self> {
        config.deep_health.enabled.then(|| {
            Self(Arc::new(Checks {
                events: config.events.clone(),
                proxy: config.proxy.clone(),
                proxy_probe_url: config.deep_health.proxy_probe_url.clone(),
                in_flight: Arc::new(Semaphore::new(1)),
            }))
        })
    }

    pub(crate) fn http_router(self) -> Router {
        Router::new()
            .route("/health/deep", get(check_dependencies_http))
            .with_state(self)
    }

    async fn run(&self) -> Result<HealthReport, CheckError> {
        let checks = Arc::clone(&self.0);
        let permit = Arc::clone(&checks.in_flight)
            .try_acquire_owned()
            .map_err(|_| CheckError::Busy)?;
        // Keep the checks and permit alive even if the caller disconnects.
        tokio::spawn(async move {
            let (kafka_events, proxy_egress) = tokio::join!(
                check_kafka(&checks.events),
                check_proxy(&checks.proxy, checks.proxy_probe_url.as_deref()),
            );
            drop(permit);
            HealthReport::from_probes(kafka_events, proxy_egress)
        })
        .await
        .map_err(|_| CheckError::Failed)
    }
}

enum CheckError {
    Busy,
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ProbeStatus {
    Healthy,
    Unhealthy,
    NotConfigured,
}

#[derive(Serialize)]
struct HealthReport {
    status: ProbeStatus,
    kafka_events: ProbeStatus,
    proxy_egress: ProbeStatus,
}

impl HealthReport {
    fn from_probes(kafka_events: ProbeStatus, proxy_egress: ProbeStatus) -> Self {
        let probes = [kafka_events, proxy_egress];
        let status = if probes.contains(&ProbeStatus::Unhealthy) {
            ProbeStatus::Unhealthy
        } else if probes.contains(&ProbeStatus::Healthy) {
            ProbeStatus::Healthy
        } else {
            ProbeStatus::NotConfigured
        };

        Self {
            status,
            kafka_events,
            proxy_egress,
        }
    }
}

impl From<ProbeStatus> for DependencyStatus {
    fn from(status: ProbeStatus) -> Self {
        match status {
            ProbeStatus::Healthy => Self::Healthy,
            ProbeStatus::Unhealthy => Self::Unhealthy,
            ProbeStatus::NotConfigured => Self::NotConfigured,
        }
    }
}

#[tonic::async_trait]
impl DependencyHealthService for DependencyHealth {
    async fn check(
        &self,
        _request: tonic::Request<DependencyHealthCheckRequest>,
    ) -> Result<tonic::Response<DependencyHealthCheckResponse>, tonic::Status> {
        let report = self.run().await.map_err(|error| match error {
            CheckError::Busy => {
                tonic::Status::resource_exhausted("dependency check already running")
            }
            CheckError::Failed => tonic::Status::internal("dependency check failed"),
        })?;

        Ok(tonic::Response::new(DependencyHealthCheckResponse {
            status: DependencyStatus::from(report.status).into(),
            kafka_events: DependencyStatus::from(report.kafka_events).into(),
            proxy_egress: DependencyStatus::from(report.proxy_egress).into(),
        }))
    }
}

async fn check_dependencies_http(
    State(health): State<DependencyHealth>,
) -> Result<(StatusCode, Json<HealthReport>), StatusCode> {
    let report = health.run().await.map_err(|error| match error {
        CheckError::Busy => StatusCode::TOO_MANY_REQUESTS,
        CheckError::Failed => StatusCode::INTERNAL_SERVER_ERROR,
    })?;
    let code = if report.status == ProbeStatus::Unhealthy {
        StatusCode::SERVICE_UNAVAILABLE
    } else {
        StatusCode::OK
    };
    Ok((code, Json(report)))
}

async fn check_kafka(events: &EventConfig) -> ProbeStatus {
    if !events.enabled {
        return ProbeStatus::NotConfigured;
    }

    #[cfg(feature = "kafka")]
    {
        let events = events.clone();
        if tokio::task::spawn_blocking(move || {
            common_utils::event_publisher::check_event_publisher(&events, PROBE_TIMEOUT)
        })
        .await
        .unwrap_or(false)
        {
            return ProbeStatus::Healthy;
        }
    }

    ProbeStatus::Unhealthy
}

async fn check_proxy(proxy: &ProxyConfig, probe_url: Option<&str>) -> ProbeStatus {
    let Some(probe_url) = probe_url else {
        return ProbeStatus::NotConfigured;
    };
    let Ok(url) = Url::parse(probe_url) else {
        return ProbeStatus::Unhealthy;
    };
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || proxy.effective_https_url(PRIMARY_PROXY).is_none()
    {
        return ProbeStatus::Unhealthy;
    }

    // Use the connector client's proxy and CA settings. A fresh connection exercises the full path.
    let Ok(client) = external_services::service::create_fresh_client(
        proxy,
        false,
        PRIMARY_PROXY,
        None,
        None,
        None,
        false,
    ) else {
        return ProbeStatus::Unhealthy;
    };

    match client.get(url).timeout(PROBE_TIMEOUT).send().await {
        Ok(response) if response.status().is_success() => ProbeStatus::Healthy,
        _ => ProbeStatus::Unhealthy,
    }
}
