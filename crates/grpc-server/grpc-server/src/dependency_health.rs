use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    extract::State,
    http::{header, StatusCode},
    response::IntoResponse,
    routing::get,
    Json, Router,
};
use common_utils::events::EventConfig;
use domain_types::types::ProxyConfig;
use grpc_api_types::dependency_health::{
    dependency_health_service_server::DependencyHealthService, DependencyFailureReason,
    DependencyHealthCheckRequest, DependencyHealthCheckResponse, DependencyStatus,
};
use serde::Serialize;
use tokio::sync::Mutex;
use ucs_env::configs::Config;

const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
const REPORT_TTL: Duration = Duration::from_secs(5);
const PRIMARY_PROXY: &str = "primary";
// Match the Hyperswitch outbound health check target.
const PROXY_PROBE_URL: &str = "https://api.stripe.com/healthcheck";

struct Checks {
    events: EventConfig,
    proxy: ProxyConfig,
    latest_report: Arc<Mutex<Option<(Instant, HealthReport)>>>,
}

#[derive(Clone)]
pub(crate) struct DependencyHealth(Arc<Checks>);

impl DependencyHealth {
    pub(crate) fn from_config(config: &Config) -> Self {
        Self(Arc::new(Checks {
            events: config.events.clone(),
            proxy: config.proxy.clone(),
            latest_report: Arc::new(Mutex::new(None)),
        }))
    }

    pub(crate) fn http_router(self) -> Router {
        Router::new()
            .route("/health/dependencies", get(check_dependencies_http))
            .with_state(self)
    }

    async fn run(&self) -> Result<HealthReport, CheckError> {
        let mut latest_report = Arc::clone(&self.0.latest_report)
            .try_lock_owned()
            .map_err(|_| CheckError::Busy)?;
        if let Some((checked_at, report)) = *latest_report {
            if checked_at.elapsed() < REPORT_TTL {
                return Ok(report);
            }
        }
        let checks = Arc::clone(&self.0);
        // Complete the refresh even if the caller disconnects.
        tokio::spawn(async move {
            let (kafka_events, proxy_egress) =
                tokio::join!(check_kafka(&checks.events), check_proxy(&checks.proxy),);
            let report = HealthReport::from_probes(kafka_events, proxy_egress);
            *latest_report = Some((Instant::now(), report));
            report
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

enum ProbeResult {
    Healthy,
    NotConfigured,
    Unhealthy(DependencyFailureReason),
}

impl ProbeResult {
    fn status_and_failure(self) -> (ProbeStatus, Option<DependencyFailureReason>) {
        match self {
            Self::Healthy => (ProbeStatus::Healthy, None),
            Self::NotConfigured => (ProbeStatus::NotConfigured, None),
            Self::Unhealthy(reason) => (ProbeStatus::Unhealthy, Some(reason)),
        }
    }
}

#[derive(Clone, Copy, Serialize)]
struct HealthReport {
    status: ProbeStatus,
    kafka_events: ProbeStatus,
    proxy_egress: ProbeStatus,
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_failure"
    )]
    kafka_events_failure: Option<DependencyFailureReason>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_failure"
    )]
    proxy_egress_failure: Option<DependencyFailureReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    proxy_egress_http_status: Option<u16>,
}

fn serialize_failure<S>(
    reason: &Option<DependencyFailureReason>,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    reason
        .map(|reason| reason.as_str_name())
        .serialize(serializer)
}

impl HealthReport {
    fn from_probes(
        kafka_events: ProbeResult,
        proxy_egress: Result<Option<u16>, DependencyFailureReason>,
    ) -> Self {
        let (kafka_events, kafka_events_failure) = kafka_events.status_and_failure();
        let (proxy_egress, proxy_egress_failure, proxy_egress_http_status) = match proxy_egress {
            Ok(Some(status_code)) => (ProbeStatus::Healthy, None, Some(status_code)),
            Ok(None) => (ProbeStatus::NotConfigured, None, None),
            Err(reason) => (ProbeStatus::Unhealthy, Some(reason), None),
        };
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
            kafka_events_failure,
            proxy_egress_failure,
            proxy_egress_http_status,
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
            kafka_events_failure: report.kafka_events_failure.unwrap_or_default().into(),
            proxy_egress_failure: report.proxy_egress_failure.unwrap_or_default().into(),
            proxy_egress_http_status: report.proxy_egress_http_status.map(u32::from),
        }))
    }
}

async fn check_dependencies_http(
    State(health): State<DependencyHealth>,
) -> Result<impl IntoResponse, StatusCode> {
    let report = health.run().await.map_err(|error| match error {
        CheckError::Busy => StatusCode::TOO_MANY_REQUESTS,
        CheckError::Failed => StatusCode::INTERNAL_SERVER_ERROR,
    })?;
    let code = if report.status == ProbeStatus::Unhealthy {
        StatusCode::SERVICE_UNAVAILABLE
    } else {
        StatusCode::OK
    };
    Ok((code, [(header::CACHE_CONTROL, "no-store")], Json(report)))
}

async fn check_kafka(events: &EventConfig) -> ProbeResult {
    if !events.enabled {
        return ProbeResult::NotConfigured;
    }

    #[cfg(feature = "kafka")]
    {
        use common_utils::event_publisher::{check_event_topic_metadata, EventTopicMetadataError};

        let events = events.clone();
        let probe =
            tokio::task::spawn_blocking(move || check_event_topic_metadata(&events, PROBE_TIMEOUT))
                .await;

        match probe {
            Ok(Ok(())) => ProbeResult::Healthy,
            Ok(Err(EventTopicMetadataError::PublisherUnavailable)) => {
                ProbeResult::Unhealthy(DependencyFailureReason::PublisherUnavailable)
            }
            Ok(Err(EventTopicMetadataError::TopicUnavailable)) => {
                ProbeResult::Unhealthy(DependencyFailureReason::TopicUnavailable)
            }
            Ok(Err(EventTopicMetadataError::MetadataUnavailable)) | Err(_) => {
                ProbeResult::Unhealthy(DependencyFailureReason::MetadataUnavailable)
            }
        }
    }

    #[cfg(not(feature = "kafka"))]
    ProbeResult::Unhealthy(DependencyFailureReason::PublisherUnavailable)
}

async fn check_proxy(proxy: &ProxyConfig) -> Result<Option<u16>, DependencyFailureReason> {
    if proxy.effective_https_url(PRIMARY_PROXY).is_none() {
        return Ok(None);
    }

    // Reuse the connector client's proxy and CA settings and open a fresh connection.
    let client = external_services::service::create_fresh_client(
        proxy,
        false,
        PRIMARY_PROXY,
        None,
        None,
        None,
        false,
    )
    .map_err(|_| DependencyFailureReason::ProxyClientUnavailable)?;

    // A response from the HTTPS destination establishes reachability even if the destination is unhealthy.
    client
        .get(PROXY_PROBE_URL)
        .timeout(PROBE_TIMEOUT)
        .send()
        .await
        .map(|response| Some(response.status().as_u16()))
        .map_err(|error| {
            if error.is_timeout() {
                DependencyFailureReason::TimedOut
            } else {
                DependencyFailureReason::ProxyRequestFailed
            }
        })
}
