use axum::{
    extract::State,
    http::{header, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::Serialize;
use serde_json::json;
use ucs_env::logger::otel_export_health::{self, ExportHealth};

use crate::{
    dependency_health::{CheckError, DependencyHealth, ProbeStatus},
    http::state::AppState,
};

pub async fn health(State(_state): State<AppState>) -> Result<Json<serde_json::Value>, StatusCode> {
    Ok(Json(json!({
        "status": "healthy",
        "service": "connector-service"
    })))
}

pub(crate) async fn check_dependencies(
    State(health): State<DependencyHealth>,
) -> Result<impl IntoResponse, StatusCode> {
    let report = health.report().await.map_err(|error| match error {
        CheckError::Busy => StatusCode::TOO_MANY_REQUESTS,
        CheckError::TaskFailed => StatusCode::INTERNAL_SERVER_ERROR,
    })?;
    let status = report.status();
    let code = match status {
        ProbeStatus::Unhealthy => StatusCode::SERVICE_UNAVAILABLE,
        ProbeStatus::Healthy | ProbeStatus::NotConfigured => StatusCode::OK,
    };

    let body = DependencyHealthResponse {
        status: status_name(status),
        kafka_events: status_name(report.kafka_events.status()),
        proxy_egress: status_name(report.proxy_egress.status()),
        kafka_events_failure: report
            .kafka_events
            .failure()
            .map(|reason| reason.as_str_name()),
        proxy_egress_failure: report
            .proxy_egress
            .failure()
            .map(|reason| reason.as_str_name()),
        proxy_egress_http_status: report.proxy_http_status(),
        otel_metrics: otel_export_health::snapshot(),
    };
    Ok((code, [(header::CACHE_CONTROL, "no-store")], Json(body)))
}

#[derive(Serialize)]
struct DependencyHealthResponse {
    status: &'static str,
    kafka_events: &'static str,
    proxy_egress: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    kafka_events_failure: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    proxy_egress_failure: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    proxy_egress_http_status: Option<u16>,
    otel_metrics: ExportHealth,
}

fn status_name(status: ProbeStatus) -> &'static str {
    match status {
        ProbeStatus::Healthy => "healthy",
        ProbeStatus::Unhealthy => "unhealthy",
        ProbeStatus::NotConfigured => "not_configured",
    }
}
