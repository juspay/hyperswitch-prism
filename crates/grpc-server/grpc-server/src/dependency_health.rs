use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use common_utils::events::EventConfig;
use domain_types::types::ProxyConfig;
use grpc_api_types::dependency_health::DependencyFailureReason;
use reqwest::Url;
use tokio::sync::Mutex;
use ucs_env::configs::Config;

const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
const REPORT_TTL: Duration = Duration::from_secs(5);
const PRIMARY_PROXY: &str = "primary";

struct Checks {
    events: EventConfig,
    proxy: ProxyConfig,
    proxy_probe_url: String,
    latest_report: Arc<Mutex<Option<CachedReport>>>,
}

#[derive(Clone)]
pub(crate) struct DependencyHealth(Arc<Checks>);

impl DependencyHealth {
    pub(crate) fn from_config(config: &Config) -> Self {
        Self(Arc::new(Checks {
            events: config.events.clone(),
            proxy: config.proxy.clone(),
            proxy_probe_url: config.health.proxy_probe_url.clone(),
            latest_report: Arc::new(Mutex::new(None)),
        }))
    }

    pub(crate) async fn report(&self) -> Result<HealthReport, CheckError> {
        let mut latest_report = Arc::clone(&self.0.latest_report)
            .try_lock_owned()
            .map_err(|_| CheckError::Busy)?;
        if let Some(cached) = *latest_report {
            if cached.completed_at.elapsed() < REPORT_TTL {
                return Ok(cached.report);
            }
        }

        let checks = Arc::clone(&self.0);
        // Keep the refresh and its lock alive if the caller disconnects.
        tokio::spawn(async move {
            let (kafka_events, proxy_egress) = tokio::join!(
                check_kafka(&checks),
                check_proxy(&checks.proxy, &checks.proxy_probe_url),
            );
            let report = HealthReport {
                kafka_events,
                proxy_egress,
            };
            *latest_report = Some(CachedReport {
                completed_at: Instant::now(),
                report,
            });
            report
        })
        .await
        .map_err(|_| CheckError::TaskFailed)
    }
}

#[derive(Clone, Copy)]
struct CachedReport {
    completed_at: Instant,
    report: HealthReport,
}

pub(crate) enum CheckError {
    Busy,
    TaskFailed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProbeStatus {
    Healthy,
    Unhealthy,
    NotConfigured,
}

#[derive(Clone, Copy)]
pub(crate) enum ProbeResult<T> {
    Healthy(T),
    Unhealthy(DependencyFailureReason),
    NotConfigured,
}

impl<T> ProbeResult<T> {
    pub(crate) fn status(&self) -> ProbeStatus {
        match self {
            Self::Healthy(_) => ProbeStatus::Healthy,
            Self::Unhealthy(_) => ProbeStatus::Unhealthy,
            Self::NotConfigured => ProbeStatus::NotConfigured,
        }
    }

    pub(crate) fn failure(&self) -> Option<DependencyFailureReason> {
        match self {
            Self::Unhealthy(reason) => Some(*reason),
            Self::Healthy(_) | Self::NotConfigured => None,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct HealthReport {
    pub(crate) kafka_events: ProbeResult<()>,
    pub(crate) proxy_egress: ProbeResult<u16>,
}

impl HealthReport {
    pub(crate) fn status(&self) -> ProbeStatus {
        let statuses = [self.kafka_events.status(), self.proxy_egress.status()];
        if statuses.contains(&ProbeStatus::Unhealthy) {
            ProbeStatus::Unhealthy
        } else if statuses.contains(&ProbeStatus::Healthy) {
            ProbeStatus::Healthy
        } else {
            ProbeStatus::NotConfigured
        }
    }

    pub(crate) fn proxy_http_status(&self) -> Option<u16> {
        match self.proxy_egress {
            ProbeResult::Healthy(status) => Some(status),
            ProbeResult::Unhealthy(_) | ProbeResult::NotConfigured => None,
        }
    }
}

async fn check_kafka(checks: &Arc<Checks>) -> ProbeResult<()> {
    if !checks.events.enabled {
        return ProbeResult::NotConfigured;
    }

    #[cfg(feature = "kafka")]
    {
        use common_utils::event_publisher::{check_event_topic_metadata, EventTopicMetadataError};

        let checks = Arc::clone(checks);
        let probe = tokio::task::spawn_blocking(move || {
            check_event_topic_metadata(&checks.events, PROBE_TIMEOUT)
        })
        .await;

        match probe {
            Ok(Ok(())) => ProbeResult::Healthy(()),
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

async fn check_proxy(proxy: &ProxyConfig, probe_url: &str) -> ProbeResult<u16> {
    if proxy.effective_https_url(PRIMARY_PROXY).is_none() {
        return ProbeResult::NotConfigured;
    }

    let Ok(probe_url) = Url::parse(probe_url) else {
        return ProbeResult::Unhealthy(DependencyFailureReason::ProxyRequestFailed);
    };
    if probe_url.scheme() != "https" {
        return ProbeResult::Unhealthy(DependencyFailureReason::ProxyRequestFailed);
    }

    // Use the connector client's shared pool for the primary proxy.
    let Ok(client) = external_services::service::create_client(
        proxy,
        false,
        PRIMARY_PROXY,
        None,
        None,
        None,
        false,
    ) else {
        return ProbeResult::Unhealthy(DependencyFailureReason::ProxyClientUnavailable);
    };

    // An HTTPS response establishes reachability even when the destination reports an error.
    match client.get(probe_url).timeout(PROBE_TIMEOUT).send().await {
        Ok(response) => ProbeResult::Healthy(response.status().as_u16()),
        Err(error) if error.is_timeout() => {
            ProbeResult::Unhealthy(DependencyFailureReason::TimedOut)
        }
        Err(_) => ProbeResult::Unhealthy(DependencyFailureReason::ProxyRequestFailed),
    }
}
