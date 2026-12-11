use super::*;

/// Cashfree refund status → internal RefundStatus
pub(super) fn map_refund_status(status: &str) -> common_enums::RefundStatus {
    match status {
        "SUCCESS" | "OK" => common_enums::RefundStatus::Success,
        "PENDING" => common_enums::RefundStatus::Pending,
        "CANCELLED" | "FAILED" => common_enums::RefundStatus::Failure,
        _ => common_enums::RefundStatus::Pending,
    }
}
