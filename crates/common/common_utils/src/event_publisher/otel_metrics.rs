use std::sync::LazyLock;

use opentelemetry::{global, metrics::Counter, KeyValue};
use tracing_kafka::KafkaEventOutcome;

// Keep a separate cumulative counter per pod even when the collector drops resource attributes.
static POD: LazyLock<KeyValue> = LazyLock::new(|| {
    KeyValue::new(
        "pod",
        std::env::var("POD_NAME").unwrap_or_else(|_| "unknown".to_owned()),
    )
});

fn attributes(outcome: KafkaEventOutcome) -> [KeyValue; 2] {
    let outcome = match outcome {
        KafkaEventOutcome::Delivered => "delivered",
        KafkaEventOutcome::EnqueueFailed => "enqueue_failed",
        KafkaEventOutcome::DeliveryFailed => "delivery_failed",
    };
    [KeyValue::new("outcome", outcome), POD.clone()]
}

static AUDIT_EVENTS_TOTAL: LazyLock<Counter<u64>> = LazyLock::new(|| {
    let counter = global::meter("connector_service")
        .u64_counter("ucs_kafka_audit_events_total")
        .with_description("UCS Kafka audit events by enqueue and delivery outcome")
        .build();

    // Report zero for outcomes that have not occurred once the producer reports an outcome.
    for outcome in [
        KafkaEventOutcome::Delivered,
        KafkaEventOutcome::EnqueueFailed,
        KafkaEventOutcome::DeliveryFailed,
    ] {
        counter.add(0, &attributes(outcome));
    }
    counter
});

pub(super) fn record_audit_event(outcome: KafkaEventOutcome) {
    AUDIT_EVENTS_TOTAL.add(1, &attributes(outcome));
}
