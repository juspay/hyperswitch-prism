use super::*;

// ========== Status Mapping ==========

pub(super) fn get_payment_status(status: &str, pre_auth: Option<bool>) -> AttemptStatus {
    match (status, pre_auth) {
        // Manual capture: AUTHORIZED means payment is authorized, awaiting capture
        ("AUTHORIZED", Some(true)) => AttemptStatus::Authorized,
        // Auto capture: AUTHORIZED means authorization + capture completed
        ("AUTHORIZED", None | Some(false)) => AttemptStatus::Charged,
        ("CANCELLED", _) => AttemptStatus::Failure,
        ("PROCESSED", _) => AttemptStatus::Charged,
        ("FAILED", _) => AttemptStatus::Failure,
        _ => AttemptStatus::AuthenticationPending,
    }
}

pub(super) fn get_refund_status(status: &str) -> RefundStatus {
    match status {
        "PROCESSED" => RefundStatus::Success,
        "FAILED" => RefundStatus::Failure,
        _ => RefundStatus::Pending,
    }
}
