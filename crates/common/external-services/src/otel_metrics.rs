//! OpenTelemetry gRPC server metrics (OTLP push).
//!
//! Defines OTel meter instruments mirroring the Prometheus counters in
//! [`crate::shared_metrics`], recorded from the same gRPC middleware. These are
//! exported via the global `MeterProvider` installed by `ucs_env` (OTLP push),
//! and are gated behind the `otel` feature. The Prometheus `/metrics` scrape
//! endpoint continues to work independently.

use std::sync::LazyLock;

use opentelemetry::{
    global,
    metrics::{Counter, Histogram, Meter},
    KeyValue,
};

/// Internal processing boundaries in seconds. Keep finer steps from 1.5 to 2 ms
/// for tracking small changes in the typical processing time.
const INTERNAL_LATENCY_BUCKETS: &[f64] = &[
    0.00025, 0.0005, 0.000625, 0.00075, 0.000875, 0.001, 0.001125, 0.00125, 0.001375, 0.0015,
    0.001525, 0.00155, 0.001575, 0.0016, 0.001625, 0.00165, 0.001675, 0.0017, 0.001725, 0.00175,
    0.001775, 0.0018, 0.001825, 0.00185, 0.001875, 0.0019, 0.001925, 0.00195, 0.001975, 0.002,
    0.0021, 0.0022, 0.0023, 0.0024, 0.0025, 0.0026, 0.0027, 0.0028, 0.0029, 0.003, 0.004, 0.005,
    0.006, 0.007, 0.008, 0.009, 0.01, 0.011, 0.012, 0.013, 0.014, 0.015, 0.016, 0.017, 0.018,
    0.019, 0.02, 0.021, 0.022, 0.023, 0.024, 0.025, 0.03, 0.035, 0.04, 0.045, 0.05, 0.06, 0.075,
    0.1, 0.15, 0.25, 0.5, 1.0,
];

/// Outbound connector and gRPC request boundaries in seconds.
const ROUND_TRIP_LATENCY_BUCKETS: &[f64] = &[
    0.0001, 0.0005, 0.001, 0.002, 0.005, 0.01, 0.02, 0.035, 0.05, 0.075, 0.1, 0.125, 0.15, 0.175,
    0.2, 0.225, 0.25, 0.275, 0.3, 0.35, 0.4, 0.45, 0.5, 0.55, 0.6, 0.65, 0.7, 0.75, 0.8, 0.85, 0.9,
    0.95, 1.0, 1.1, 1.2, 1.3, 1.4, 1.5, 1.6, 1.7, 1.8, 1.9, 2.0, 2.1, 2.2, 2.3, 2.4, 2.5, 2.6, 2.7,
    2.8, 2.9, 3.0, 3.25, 3.5, 3.75, 4.0, 4.25, 4.5, 4.75, 5.0, 5.5, 6.0, 6.5, 7.0, 7.5, 8.0, 8.5,
    9.0, 9.5, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 17.0, 18.0, 19.0, 20.0, 21.0, 22.0, 23.0,
    24.0, 25.0, 26.0, 27.0, 28.0, 29.0, 30.0,
];

// Keep the bucket layout and each pod's cumulative counts identifiable after OTLP ingestion.
const LATENCY_BUCKET_SCHEMA: &str = "fine_v1";
static LATENCY_POD: LazyLock<KeyValue> = LazyLock::new(|| {
    KeyValue::new(
        "pod",
        std::env::var("POD_NAME").unwrap_or_else(|_| "unknown".to_owned()),
    )
});

/// Prefix applied to every UCS metric name so the whole set can be filtered in
/// VictoriaMetrics/Prometheus via `{__name__=~"ucs_.*"}`, regardless of how the
/// OTLP resource (`service.name`) / scope (`otel_scope_name`) attributes are
/// mapped to labels by the collector.
const METRIC_PREFIX: &str = "ucs_";

static METER: LazyLock<Meter> = LazyLock::new(|| global::meter("connector_service"));

/// Total gRPC requests received, labelled by endpoint, flow, connector and status.
static GRPC_SERVER_REQUESTS_TOTAL: LazyLock<Counter<u64>> = LazyLock::new(|| {
    METER
        .u64_counter(format!("{METRIC_PREFIX}grpc_server_requests_total"))
        .with_description("Total number of gRPC requests received, by endpoint and gRPC status")
        .build()
});

/// gRPC request latency in seconds, labelled by endpoint, flow, connector and status class.
static GRPC_SERVER_REQUEST_DURATION: LazyLock<Histogram<f64>> = LazyLock::new(|| {
    METER
        .f64_histogram(format!(
            "{METRIC_PREFIX}grpc_server_request_duration_seconds"
        ))
        .with_description("gRPC request latency in seconds")
        .with_boundaries(ROUND_TRIP_LATENCY_BUCKETS.to_vec())
        .build()
});

/// UCS-internal processing latency (total request time minus connector RTT) in seconds.
static UCS_INTERNAL_PROCESSING_LATENCY: LazyLock<Histogram<f64>> = LazyLock::new(|| {
    METER
        .f64_histogram(format!(
            "{METRIC_PREFIX}internal_processing_duration_seconds"
        ))
        .with_description("UCS-internal processing latency (total minus connector RTT) in seconds")
        .with_boundaries(INTERNAL_LATENCY_BUCKETS.to_vec())
        .build()
});

/// Total outbound external/connector API calls, by method, service and connector.
static EXTERNAL_SERVICE_TOTAL_API_CALLS: LazyLock<Counter<u64>> = LazyLock::new(|| {
    METER
        .u64_counter(format!("{METRIC_PREFIX}external_service_total_api_calls"))
        .with_description("Total number of outbound external/connector API calls")
        .build()
});

/// Outbound external/connector API call latency in seconds.
static EXTERNAL_SERVICE_API_CALLS_LATENCY: LazyLock<Histogram<f64>> = LazyLock::new(|| {
    METER
        .f64_histogram(format!(
            "{METRIC_PREFIX}external_service_api_calls_latency_seconds"
        ))
        .with_description("Latency of outbound external/connector API calls, in seconds")
        .with_boundaries(ROUND_TRIP_LATENCY_BUCKETS.to_vec())
        .build()
});

/// Errors from outbound external/connector API calls, by method, service, connector and error.
static EXTERNAL_SERVICE_API_CALLS_ERRORS: LazyLock<Counter<u64>> = LazyLock::new(|| {
    METER
        .u64_counter(format!("{METRIC_PREFIX}external_service_api_calls_errors"))
        .with_description("Number of errored outbound external/connector API calls")
        .build()
});

/// Automatic retries triggered by "connection closed before message completed".
static AUTO_RETRY_CONNECTION_CLOSED: LazyLock<Counter<u64>> = LazyLock::new(|| {
    METER
        .u64_counter(format!("{METRIC_PREFIX}auto_retry_connection_closed"))
        .with_description(
            "Number of automatic retries due to connection closed before message completed",
        )
        .build()
});

/// Superposition policy resolutions, by consumer (`connector_urls` | `sampler`) and
/// outcome (`hit` | `miss` | `key_missing` | `error` | `timeout` | `no_source`).
static SUPERPOSITION_RESOLVE_TOTAL: LazyLock<Counter<u64>> = LazyLock::new(|| {
    METER
        .u64_counter(format!("{METRIC_PREFIX}superposition_resolve_total"))
        .with_description("Superposition policy resolutions by consumer and outcome")
        .build()
});

/// Record one Superposition policy resolution. Both attributes are bounded enums.
pub fn record_superposition_resolution(consumer: &str, outcome: &str) {
    SUPERPOSITION_RESOLVE_TOTAL.add(
        1,
        &[
            KeyValue::new("consumer", consumer.to_string()),
            KeyValue::new("outcome", outcome.to_string()),
        ],
    );
}

/// Record one automatic retry due to "connection closed before message completed".
pub fn record_auto_retry_connection_closed(connector: &str) {
    AUTO_RETRY_CONNECTION_CLOSED.add(1, &[KeyValue::new("connector", connector.to_string())]);
}

/// Record one outbound connector API call (count). `mode` is "primary"/"shadow".
pub fn record_external_call(method: &str, service: &str, connector: &str, mode: &str) {
    EXTERNAL_SERVICE_TOTAL_API_CALLS.add(
        1,
        &[
            KeyValue::new("method", method.to_string()),
            KeyValue::new("service", service.to_string()),
            KeyValue::new("connector", connector.to_string()),
            KeyValue::new("mode", mode.to_string()),
        ],
    );
}

/// Record UCS-internal processing latency (total minus connector RTT). `mode` is "primary"/"shadow".
pub fn record_internal_latency(
    method: &str,
    service: &str,
    connector: &str,
    mode: &str,
    duration_secs: f64,
) {
    UCS_INTERNAL_PROCESSING_LATENCY.record(
        duration_secs,
        &[
            KeyValue::new("method", method.to_string()),
            KeyValue::new("service", service.to_string()),
            KeyValue::new("connector", connector.to_string()),
            KeyValue::new("mode", mode.to_string()),
            KeyValue::new("bucket_schema", LATENCY_BUCKET_SCHEMA),
            LATENCY_POD.clone(),
        ],
    );
}

/// Record the latency of one outbound connector API call. `mode` is "primary"/"shadow".
pub fn record_external_latency(
    method: &str,
    service: &str,
    connector: &str,
    mode: &str,
    duration_secs: f64,
) {
    EXTERNAL_SERVICE_API_CALLS_LATENCY.record(
        duration_secs,
        &[
            KeyValue::new("method", method.to_string()),
            KeyValue::new("service", service.to_string()),
            KeyValue::new("connector", connector.to_string()),
            KeyValue::new("mode", mode.to_string()),
            KeyValue::new("bucket_schema", LATENCY_BUCKET_SCHEMA),
            LATENCY_POD.clone(),
        ],
    );
}

/// Record one errored outbound connector API call (`error` is typically the status code).
pub fn record_external_error(
    method: &str,
    service: &str,
    connector: &str,
    mode: &str,
    error: &str,
) {
    EXTERNAL_SERVICE_API_CALLS_ERRORS.add(
        1,
        &[
            KeyValue::new("method", method.to_string()),
            KeyValue::new("service", service.to_string()),
            KeyValue::new("connector", connector.to_string()),
            KeyValue::new("mode", mode.to_string()),
            KeyValue::new("error", error.to_string()),
        ],
    );
}

/// Connector flow outcome (FlowStatus: payment/refund/dispute status), by
/// connector, flow and mode. This is the payment-outcome signal — a connector
/// decline is recorded here even when the transport/gRPC call "succeeded".
static PAYMENT_STATUS_TOTAL: LazyLock<Counter<u64>> = LazyLock::new(|| {
    METER
        .u64_counter(format!("{METRIC_PREFIX}payment_status_total"))
        .with_description(
            "Connector flow outcome (payment/refund/dispute status), by connector and mode",
        )
        .build()
});

/// Record one connector flow outcome. `payment_status` is a `FlowStatus` label
/// (e.g. `payment_failure`); cardinality is bounded by the finite status enums.
pub fn record_payment_status(connector: &str, flow: &str, mode: &str, payment_status: &str) {
    PAYMENT_STATUS_TOTAL.add(
        1,
        &[
            KeyValue::new("connector", connector.to_string()),
            KeyValue::new("flow", flow.to_string()),
            KeyValue::new("mode", mode.to_string()),
            KeyValue::new("payment_status", payment_status.to_string()),
        ],
    );
}

/// Classify a gRPC status code into a coarse outcome class, the gRPC way.
///
/// `success` for OK(0); `client_error` for codes attributable to the caller
/// (analogous to HTTP 4xx); `server_error` for everything else (analogous to
/// HTTP 5xx). See <https://grpc.io/docs/guides/status-codes/>.
pub fn classify_grpc_status(code: tonic::Code) -> &'static str {
    use tonic::Code;
    match code {
        Code::Ok => "success",
        Code::Cancelled
        | Code::InvalidArgument
        | Code::NotFound
        | Code::AlreadyExists
        | Code::PermissionDenied
        | Code::FailedPrecondition
        | Code::OutOfRange
        | Code::Unauthenticated => "client_error",
        _ => "server_error",
    }
}

/// Record one completed gRPC request against the OTLP-exported instruments.
///
/// `method` is the RPC/flow name (e.g. `Authorize`), `service` the gRPC service,
/// `connector` the target connector, and `grpc_status` the gRPC status code.
pub fn record_grpc_request(
    method: &str,
    service: &str,
    connector: &str,
    mode: &str,
    grpc_status: tonic::Code,
    duration_secs: f64,
) {
    let status_class = classify_grpc_status(grpc_status);
    // Human-readable gRPC code name (e.g. "Ok", "Internal", "Unavailable") for a
    // legible dashboard label. Bounded cardinality (gRPC defines <= 17 codes);
    // kept alongside the coarse `status_class`.
    let grpc_status_name = format!("{grpc_status:?}");

    // `mode` is "primary"/"shadow" (bounded) for rollout observability.
    GRPC_SERVER_REQUESTS_TOTAL.add(
        1,
        &[
            KeyValue::new("method", method.to_string()),
            KeyValue::new("flow", method.to_string()),
            KeyValue::new("service", service.to_string()),
            KeyValue::new("connector", connector.to_string()),
            KeyValue::new("mode", mode.to_string()),
            KeyValue::new("grpc_status", grpc_status_name),
            KeyValue::new("status_class", status_class),
        ],
    );

    GRPC_SERVER_REQUEST_DURATION.record(
        duration_secs,
        &[
            KeyValue::new("method", method.to_string()),
            KeyValue::new("flow", method.to_string()),
            KeyValue::new("service", service.to_string()),
            KeyValue::new("connector", connector.to_string()),
            KeyValue::new("mode", mode.to_string()),
            KeyValue::new("status_class", status_class),
            KeyValue::new("bucket_schema", LATENCY_BUCKET_SCHEMA),
            LATENCY_POD.clone(),
        ],
    );
}
