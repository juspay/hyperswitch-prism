use std::sync::LazyLock;

use opentelemetry::{global, metrics::Counter, KeyValue};

// Keep a separate cumulative counter per pod even when the collector drops resource attributes.
static POD: LazyLock<KeyValue> = LazyLock::new(|| {
    KeyValue::new(
        "pod",
        std::env::var("POD_NAME").unwrap_or_else(|_| "unknown".to_owned()),
    )
});

#[derive(Clone, Copy)]
pub(crate) enum AuditEventOutcome {
    Delivered,
    EnqueueFailed,
    DeliveryFailed,
}

impl AuditEventOutcome {
    fn attributes(self) -> [KeyValue; 2] {
        let outcome = match self {
            Self::Delivered => "delivered",
            Self::EnqueueFailed => "enqueue_failed",
            Self::DeliveryFailed => "delivery_failed",
        };
        [KeyValue::new("outcome", outcome), POD.clone()]
    }
}

static AUDIT_EVENTS_TOTAL: LazyLock<Counter<u64>> = LazyLock::new(|| {
    let counter = global::meter("connector_service")
        .u64_counter("ucs_kafka_audit_events_total")
        .with_description("UCS Kafka audit events by enqueue and delivery outcome")
        .build();

    // Report zero for outcomes that have not occurred once the producer reports an outcome.
    for outcome in [
        AuditEventOutcome::Delivered,
        AuditEventOutcome::EnqueueFailed,
        AuditEventOutcome::DeliveryFailed,
    ] {
        counter.add(0, &outcome.attributes());
    }
    counter
});

pub(crate) fn record_audit_event(outcome: AuditEventOutcome) {
    AUDIT_EVENTS_TOTAL.add(1, &outcome.attributes());
}
