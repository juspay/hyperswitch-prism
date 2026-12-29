use super::*;

// ===== STATUS MAPPING HELPER =====
pub(super) fn get_status_from_settlestatus(
    settlestatus: Option<&TrustpaymentsSettleStatus>,
    authcode: Option<&str>,
) -> AttemptStatus {
    match settlestatus {
        Some(TrustpaymentsSettleStatus::AutomaticCapture) => {
            // Automatic capture - pending settlement, will be auto-settled
            if authcode.is_some() {
                AttemptStatus::Charged // Authorized and will be captured automatically
            } else {
                AttemptStatus::Pending
            }
        }
        Some(TrustpaymentsSettleStatus::SettledPending) => AttemptStatus::Charged, // Settled but being processed
        Some(TrustpaymentsSettleStatus::SettledComplete) => AttemptStatus::Charged, // Fully settled
        Some(TrustpaymentsSettleStatus::ManualCapture) => {
            // Manual capture - suspended, requires manual capture
            if authcode.is_some() {
                AttemptStatus::Authorized // Authorized but needs manual capture
            } else {
                AttemptStatus::Pending
            }
        }
        Some(TrustpaymentsSettleStatus::Cancelled) => AttemptStatus::Voided, // Cancelled/Reversed
        None => AttemptStatus::Pending,
    }
}

// ===== REFUND STATUS MAPPING HELPER =====
pub(super) fn get_refund_status_from_settlestatus(
    settlestatus: Option<&TrustpaymentsSettleStatus>,
    errorcode: &str,
) -> common_enums::RefundStatus {
    use common_enums::RefundStatus;

    // If errorcode is not "0", it's a failure
    if errorcode != "0" {
        return RefundStatus::Failure;
    }

    // Map settlestatus to refund status
    match settlestatus {
        Some(TrustpaymentsSettleStatus::SettledComplete) => RefundStatus::Success, // Fully settled
        Some(TrustpaymentsSettleStatus::AutomaticCapture) => RefundStatus::Pending, // Pending settlement
        Some(TrustpaymentsSettleStatus::SettledPending) => RefundStatus::Success, // Being processed (settled)
        Some(TrustpaymentsSettleStatus::ManualCapture) => RefundStatus::ManualReview, // Suspended
        Some(TrustpaymentsSettleStatus::Cancelled) => RefundStatus::Failure, // Cancelled/Reversed
        None => RefundStatus::Pending,
    }
}
