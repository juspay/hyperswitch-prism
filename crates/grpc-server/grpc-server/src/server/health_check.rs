use grpc_api_types::{
    dependency_health::{
        dependency_health_service_server::DependencyHealthService, DependencyHealthCheckRequest,
        DependencyHealthCheckResponse, DependencyStatus, OtelExportHealth, OtelExportStatus,
    },
    health_check::{self, health_server},
};
use tonic::{Request, Response, Status};
use ucs_env::logger::otel_export_health::{self, ExportStatus};

use crate::dependency_health::{CheckError, DependencyHealth, ProbeStatus};

pub struct HealthCheck;

#[tonic::async_trait]
impl health_server::Health for HealthCheck {
    async fn check(
        &self,
        request: Request<health_check::HealthCheckRequest>,
    ) -> Result<Response<health_check::HealthCheckResponse>, Status> {
        tracing::debug!(?request, "health_check request");

        let response = health_check::HealthCheckResponse {
            status: health_check::health_check_response::ServingStatus::Serving.into(),
        };
        tracing::info!(?response, "health_check response");

        Ok(Response::new(response))
    }
}

#[tonic::async_trait]
impl DependencyHealthService for DependencyHealth {
    async fn check(
        &self,
        _request: Request<DependencyHealthCheckRequest>,
    ) -> Result<Response<DependencyHealthCheckResponse>, Status> {
        let report = self.report().await.map_err(|error| match error {
            CheckError::Busy => Status::resource_exhausted("dependency check already running"),
            CheckError::TaskFailed => Status::internal("dependency check failed"),
        })?;

        let otel_metrics = otel_export_health::snapshot();
        Ok(Response::new(DependencyHealthCheckResponse {
            status: DependencyStatus::from(report.status()).into(),
            kafka_events: DependencyStatus::from(report.kafka_events.status()).into(),
            proxy_egress: DependencyStatus::from(report.proxy_egress.status()).into(),
            kafka_events_failure: report.kafka_events.failure().unwrap_or_default().into(),
            proxy_egress_failure: report.proxy_egress.failure().unwrap_or_default().into(),
            proxy_egress_http_status: report.proxy_http_status().map(u32::from),
            otel_metrics: Some(OtelExportHealth {
                status: otel_export_status(otel_metrics.status).into(),
                last_result_age_ms: otel_metrics.last_result_age_ms,
                last_success_age_ms: otel_metrics.last_success_age_ms,
            }),
        }))
    }
}

fn otel_export_status(status: ExportStatus) -> OtelExportStatus {
    match status {
        ExportStatus::NotConfigured => OtelExportStatus::NotConfigured,
        ExportStatus::NotObserved => OtelExportStatus::NotObserved,
        ExportStatus::ExporterUnavailable => OtelExportStatus::ExporterUnavailable,
        ExportStatus::Succeeded => OtelExportStatus::Succeeded,
        ExportStatus::Failed => OtelExportStatus::Failed,
        ExportStatus::TimedOut => OtelExportStatus::TimedOut,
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
