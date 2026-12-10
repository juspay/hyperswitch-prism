use std::{sync::Arc, time::Duration};

use axum::{extract::State, http::StatusCode, routing::get, Json, Router};
use common_utils::events::EventConfig;
use domain_types::types::ProxyConfig;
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

pub(crate) fn router(config: Config) -> Router {
    let checks = Checks {
        events: config.events,
        proxy: config.proxy,
        proxy_probe_url: config.metrics.deep_health.proxy_probe_url,
        in_flight: Arc::new(Semaphore::new(1)),
    };

    Router::new()
        .route("/health/deep", get(check_dependencies))
        .with_state(Arc::new(checks))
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
    fn from_probes(
        kafka_events: ProbeStatus,
        proxy_egress: ProbeStatus,
    ) -> (StatusCode, Json<Self>) {
        let probes = [kafka_events, proxy_egress];
        let (code, status) = if probes.contains(&ProbeStatus::Unhealthy) {
            (StatusCode::SERVICE_UNAVAILABLE, ProbeStatus::Unhealthy)
        } else if probes.contains(&ProbeStatus::Healthy) {
            (StatusCode::OK, ProbeStatus::Healthy)
        } else {
            (StatusCode::OK, ProbeStatus::NotConfigured)
        };

        (
            code,
            Json(Self {
                status,
                kafka_events,
                proxy_egress,
            }),
        )
    }
}

async fn check_dependencies(
    State(checks): State<Arc<Checks>>,
) -> Result<(StatusCode, Json<HealthReport>), StatusCode> {
    // Keep the permit for the lifetime of the checks, even if the caller disconnects.
    let permit = Arc::clone(&checks.in_flight)
        .try_acquire_owned()
        .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
    tokio::spawn(async move {
        let (kafka_events, proxy_egress) = tokio::join!(
            check_kafka(&checks.events),
            check_proxy(&checks.proxy, checks.proxy_probe_url.as_deref()),
        );
        drop(permit);
        HealthReport::from_probes(kafka_events, proxy_egress)
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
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

#[cfg(test)]
mod tests {
    use super::*;
    use domain_types::types::Proxy;
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
        time::timeout,
    };

    #[test]
    fn http_status_and_body_reflect_configured_dependencies() {
        let (code, Json(report)) =
            HealthReport::from_probes(ProbeStatus::Healthy, ProbeStatus::Unhealthy);
        assert_eq!(code, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            serde_json::to_value(report).ok(),
            Some(serde_json::json!({
                "status": "unhealthy",
                "kafka_events": "healthy",
                "proxy_egress": "unhealthy"
            }))
        );

        let (code, Json(report)) =
            HealthReport::from_probes(ProbeStatus::Healthy, ProbeStatus::NotConfigured);
        assert_eq!(code, StatusCode::OK);
        assert!(report.status == ProbeStatus::Healthy);
    }

    #[tokio::test]
    async fn proxy_probe_requires_a_configured_https_proxy() {
        let proxy = ProxyConfig::default();
        assert!(check_proxy(&proxy, None).await == ProbeStatus::NotConfigured);
        assert!(
            check_proxy(&proxy, Some("https://health.example.com/")).await
                == ProbeStatus::Unhealthy
        );
    }

    #[tokio::test]
    async fn proxy_probe_uses_connect_and_detects_a_proxy_failure(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await?;
            let mut reader = BufReader::new(&mut socket);
            let mut request_line = String::new();
            reader.read_line(&mut request_line).await?;
            loop {
                let mut header = String::new();
                if reader.read_line(&mut header).await? == 0 || header == "\r\n" {
                    break;
                }
            }
            socket
                .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
                .await?;
            Ok::<_, std::io::Error>(request_line)
        });
        let mut proxy = ProxyConfig::default();
        proxy.proxies.insert(
            PRIMARY_PROXY.to_owned(),
            Proxy {
                https_url: Some(format!("http://{addr}")),
                ..Proxy::default()
            },
        );

        let result = check_proxy(&proxy, Some("https://health.example.com/")).await;
        let server_result = timeout(PROBE_TIMEOUT, server).await?;
        let request_line = server_result??;
        assert_eq!(request_line, "CONNECT health.example.com:443 HTTP/1.1\r\n");
        assert!(result == ProbeStatus::Unhealthy);
        Ok(())
    }
}
