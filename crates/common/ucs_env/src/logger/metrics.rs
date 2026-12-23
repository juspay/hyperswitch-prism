//! OpenTelemetry (OTLP push) metrics pipeline.
//!
//! Mirrors the hyperswitch app's `setup_metrics_pipeline`: builds an OTLP/gRPC
//! metric exporter, wires it to a `PeriodicReader`, and installs a global
//! `MeterProvider`. Once installed, metric instruments created via
//! `opentelemetry::global::meter(..)` anywhere in the process are pushed to the
//! configured collector. This is gated behind the `otel` feature and is
//! additive to the Prometheus `/metrics` scrape endpoint.

use std::{
    future::Future,
    time::{Duration, Instant},
};

use opentelemetry::KeyValue;
use opentelemetry_otlp::{MetricExporter, WithExportConfig};
use opentelemetry_sdk::{
    error::{OTelSdkError, OTelSdkResult},
    metrics::{
        data::ResourceMetrics, exporter::PushMetricExporter,
        periodic_reader_with_async_runtime::PeriodicReader, SdkMeterProvider, Temporality,
    },
    runtime, Resource,
};

use crate::configs::OtelMetricsConfig;

use super::otel_export_health::{self, ExportStatus};

/// Default interval between metric pushes, in seconds.
const DEFAULT_COLLECTION_INTERVAL_SECS: u64 = 3;
/// Default per-export timeout, in seconds.
const DEFAULT_EXPORT_TIMEOUT_SECS: u64 = 10;

/// Set up the OTLP metrics push pipeline if enabled in config.
///
/// No-op when `config.enabled` is false. On exporter build failure the error is
/// logged and the process continues without metrics push (never fatal).
pub fn setup_metrics_pipeline(config: &OtelMetricsConfig, service_name: &str) {
    if !config.enabled {
        return;
    }

    let mut exporter = MetricExporter::builder()
        .with_tonic()
        .with_temporality(Temporality::Cumulative)
        .with_protocol(opentelemetry_otlp::Protocol::Grpc)
        .with_timeout(Duration::from_millis(
            config.otel_exporter_otlp_timeout_ms.unwrap_or(10_000),
        ));
    if let Some(endpoint) = &config.otel_exporter_otlp_endpoint {
        exporter = exporter.with_endpoint(endpoint);
    }

    let exporter = match exporter.build() {
        Ok(exporter) => exporter,
        Err(error) => {
            otel_export_health::record_status(ExportStatus::ExporterUnavailable);
            tracing::warn!(
                ?error,
                "failed to build OTLP metric exporter; metrics push disabled"
            );
            return;
        }
    };

    let timeout = Duration::from_secs(
        config
            .export_timeout_secs
            .unwrap_or(DEFAULT_EXPORT_TIMEOUT_SECS),
    );
    otel_export_health::record_status(ExportStatus::NotObserved);
    let reader = PeriodicReader::builder(
        HealthReportingExporter { exporter, timeout },
        runtime::TokioCurrentThread,
    )
    .with_interval(Duration::from_secs(
        config
            .collection_interval_secs
            .unwrap_or(DEFAULT_COLLECTION_INTERVAL_SECS),
    ))
    .with_timeout(timeout)
    .build();

    let provider = SdkMeterProvider::builder()
        .with_reader(reader)
        .with_resource(
            Resource::builder_empty()
                .with_attributes([
                    KeyValue::new("service.name", service_name.to_string()),
                    KeyValue::new(
                        "pod",
                        std::env::var("POD_NAME")
                            .unwrap_or_else(|_| "connector-service-default".to_string()),
                    ),
                ])
                .build(),
        )
        .build();

    opentelemetry::global::set_meter_provider(provider);

    tracing::info!(
        endpoint = ?config.otel_exporter_otlp_endpoint,
        "OTLP metrics push pipeline initialised"
    );
}

struct HealthReportingExporter {
    exporter: MetricExporter,
    timeout: Duration,
}

impl PushMetricExporter for HealthReportingExporter {
    fn export(&self, metrics: &ResourceMetrics) -> impl Future<Output = OTelSdkResult> + Send {
        let attempt = ExportAttempt {
            started_at: Instant::now(),
            timeout: self.timeout,
            completed: false,
        };
        async move {
            let result = self.exporter.export(metrics).await;
            let status = match &result {
                Ok(()) => ExportStatus::Succeeded,
                Err(OTelSdkError::Timeout(_)) => ExportStatus::TimedOut,
                Err(_) => ExportStatus::Failed,
            };
            attempt.finish(status);
            result
        }
    }

    fn force_flush(&self) -> OTelSdkResult {
        self.exporter.force_flush()
    }

    fn shutdown_with_timeout(&self, timeout: Duration) -> OTelSdkResult {
        self.exporter.shutdown_with_timeout(timeout)
    }

    fn temporality(&self) -> Temporality {
        self.exporter.temporality()
    }
}

struct ExportAttempt {
    started_at: Instant,
    timeout: Duration,
    completed: bool,
}

impl ExportAttempt {
    fn finish(mut self, status: ExportStatus) {
        self.completed = true;
        otel_export_health::record_result(status);
    }
}

impl Drop for ExportAttempt {
    fn drop(&mut self) {
        // PeriodicReader drops the export future if its deadline wins the race.
        if !self.completed {
            let status = if self.started_at.elapsed() >= self.timeout {
                ExportStatus::TimedOut
            } else {
                ExportStatus::Failed
            };
            otel_export_health::record_result(status);
        }
    }
}
