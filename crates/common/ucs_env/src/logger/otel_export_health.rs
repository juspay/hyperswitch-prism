//! Process-local status of the OTLP metrics exporter.

use std::{
    sync::{Mutex, PoisonError},
    time::Instant,
};

use serde::Serialize;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportStatus {
    NotConfigured,
    NotObserved,
    ExporterUnavailable,
    Succeeded,
    Failed,
    TimedOut,
}

#[derive(Serialize)]
pub struct ExportHealth {
    pub status: ExportStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_result_age_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_success_age_ms: Option<u64>,
}

struct ExportState {
    status: ExportStatus,
    last_result_at: Option<Instant>,
    last_success_at: Option<Instant>,
}

static EXPORT_STATE: Mutex<ExportState> = Mutex::new(ExportState {
    status: ExportStatus::NotConfigured,
    last_result_at: None,
    last_success_at: None,
});

/// Reads the latest export result without contacting the collector.
pub fn snapshot() -> ExportHealth {
    let state = EXPORT_STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Instant::now();
    let age_ms = |at| u64::try_from(now.duration_since(at).as_millis()).unwrap_or(u64::MAX);
    ExportHealth {
        status: state.status,
        last_result_age_ms: state.last_result_at.map(age_ms),
        last_success_age_ms: state.last_success_at.map(age_ms),
    }
}

#[cfg(feature = "otel")]
pub(super) fn record_status(status: ExportStatus) {
    let mut state = EXPORT_STATE.lock().unwrap_or_else(PoisonError::into_inner);
    state.status = status;
}

#[cfg(feature = "otel")]
pub(super) fn record_result(status: ExportStatus) {
    let mut state = EXPORT_STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Instant::now();
    state.status = status;
    state.last_result_at = Some(now);
    if matches!(status, ExportStatus::Succeeded) {
        state.last_success_at = Some(now);
    }
}
