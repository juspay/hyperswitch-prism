use super::*;

// Status mapping function - mimics Hyperswitch's ForeignTryFrom pattern
// Note: txn_type is optional because ACH/ECP responses don't include cardTransactionType
pub(super) fn get_attempt_status_from_bluesnap_status(
    txn_type: Option<BluesnapTxnType>,
    processing_status: BluesnapProcessingStatus,
) -> AttemptStatus {
    match processing_status {
        BluesnapProcessingStatus::Success => match txn_type {
            Some(BluesnapTxnType::AuthOnly) => AttemptStatus::Authorized,
            Some(BluesnapTxnType::AuthReversal) => AttemptStatus::Voided,
            Some(BluesnapTxnType::AuthCapture) | Some(BluesnapTxnType::Capture) => {
                AttemptStatus::Charged
            }
            Some(BluesnapTxnType::Refund) => AttemptStatus::Charged,
            // Default for ACH/ECP (no transaction type) - treat as charged on success
            None => AttemptStatus::Charged,
        },
        BluesnapProcessingStatus::Pending | BluesnapProcessingStatus::PendingMerchantReview => {
            AttemptStatus::Pending
        }
        BluesnapProcessingStatus::Fail => AttemptStatus::Failure,
    }
}
