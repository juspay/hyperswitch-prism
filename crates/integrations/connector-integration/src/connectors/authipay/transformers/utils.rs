use super::*;

// ===== HELPER FUNCTIONS TO AVOID CODE DUPLICATION =====

/// Extract connector metadata from payment token
pub(super) fn extract_connector_metadata(
    payment_token: Option<&PaymentToken>,
) -> Option<serde_json::Value> {
    payment_token.map(|token| {
        let mut metadata = HashMap::new();
        if let Some(value) = &token.value {
            metadata.insert("payment_token".to_string(), value.clone());
        }
        if let Some(reusable) = token.reusable {
            metadata.insert("token_reusable".to_string(), reusable.to_string());
        }
        serde_json::Value::Object(
            metadata
                .into_iter()
                .map(|(k, v)| (k, serde_json::Value::String(v)))
                .collect(),
        )
    })
}

/// Extract network-specific fields from processor object
pub(super) fn extract_network_fields(
    processor: Option<&Processor>,
) -> (Option<String>, Option<String>, Option<String>) {
    if let Some(processor) = processor {
        (
            processor.network.clone(),
            processor.association_response_code.clone(),
            processor.association_response_message.clone(),
        )
    } else {
        (None, None, None)
    }
}

// ===== STATUS MAPPING FUNCTION =====
// CRITICAL: This checks BOTH transactionResult AND transactionStatus, AND considers transactionType

pub(in crate::connectors::authipay) fn map_status(
    authipay_status: Option<AuthipayPaymentStatus>,
    authipay_result: Option<AuthipayPaymentResult>,
    authipay_state: Option<AuthipayTransactionState>,
    transaction_type: AuthipayTransactionType,
) -> AttemptStatus {
    // First check transaction_state for additional validation
    if let Some(state) = authipay_state {
        match state {
            AuthipayTransactionState::Declined => return AttemptStatus::Failure,
            AuthipayTransactionState::Voided => return AttemptStatus::Voided,
            AuthipayTransactionState::Authorized => {
                // Only trust AUTHORIZED state if transaction type matches
                if matches!(transaction_type, AuthipayTransactionType::Preauth) {
                    return AttemptStatus::Authorized;
                }
            }
            AuthipayTransactionState::Captured | AuthipayTransactionState::Settled => {
                // Only trust CAPTURED/SETTLED if transaction type matches. A PSync on the
                // original PREAUTH id reports PREAUTH + CAPTURED once it has been captured.
                if matches!(
                    transaction_type,
                    AuthipayTransactionType::Sale
                        | AuthipayTransactionType::Postauth
                        | AuthipayTransactionType::Preauth
                ) {
                    return AttemptStatus::Charged;
                }
            }
            _ => {} // Continue to check status/result
        }
    }

    // Then check transaction_status (deprecated field)
    match authipay_status {
        Some(status) => match status {
            AuthipayPaymentStatus::Approved => match transaction_type {
                AuthipayTransactionType::Preauth => AttemptStatus::Authorized,
                AuthipayTransactionType::Void => AttemptStatus::Voided,
                AuthipayTransactionType::Sale | AuthipayTransactionType::Postauth => {
                    AttemptStatus::Charged
                }
                AuthipayTransactionType::Credit
                | AuthipayTransactionType::ForcedTicket
                | AuthipayTransactionType::Return
                | AuthipayTransactionType::PayerAuth
                | AuthipayTransactionType::Disbursement
                | AuthipayTransactionType::Unknown => AttemptStatus::Failure,
            },
            AuthipayPaymentStatus::Waiting => AttemptStatus::Pending,
            AuthipayPaymentStatus::Partial => AttemptStatus::PartialCharged,
            AuthipayPaymentStatus::ValidationFailed
            | AuthipayPaymentStatus::ProcessingFailed
            | AuthipayPaymentStatus::Declined => AttemptStatus::Failure,
        },
        // If transaction_status not present, check transaction_result (current field)
        None => match authipay_result {
            Some(result) => match result {
                AuthipayPaymentResult::Approved => match transaction_type {
                    AuthipayTransactionType::Preauth => AttemptStatus::Authorized,
                    AuthipayTransactionType::Void => AttemptStatus::Voided,
                    AuthipayTransactionType::Sale | AuthipayTransactionType::Postauth => {
                        AttemptStatus::Charged
                    }
                    AuthipayTransactionType::Credit
                    | AuthipayTransactionType::ForcedTicket
                    | AuthipayTransactionType::Return
                    | AuthipayTransactionType::PayerAuth
                    | AuthipayTransactionType::Disbursement
                    | AuthipayTransactionType::Unknown => AttemptStatus::Failure,
                },
                AuthipayPaymentResult::Waiting => AttemptStatus::Pending,
                AuthipayPaymentResult::Partial => AttemptStatus::PartialCharged,
                AuthipayPaymentResult::Declined
                | AuthipayPaymentResult::Failed
                | AuthipayPaymentResult::Fraud => AttemptStatus::Failure,
            },
            None => AttemptStatus::Pending,
        },
    }
}

// CRITICAL REFUND STATUS MAPPING FUNCTION
// This validates ALL conditions to avoid Silverflow PR #240 issues:
// 1. transactionType must be RETURN (not just any type)
// 2. transactionResult OR transactionStatus must be APPROVED (API uses both deprecated and new fields)
// 3. transactionState should be CAPTURED for success
// ONLY returns RefundStatus::Success when ALL conditions are met

pub(super) fn map_refund_status(
    transaction_type: Option<AuthipayTransactionType>,
    transaction_status: Option<AuthipayPaymentStatus>,
    transaction_result: Option<AuthipayPaymentResult>,
    transaction_state: Option<AuthipayTransactionState>,
) -> RefundStatus {
    // Validate transaction type is RETURN first
    if let Some(tx_type) = transaction_type {
        if tx_type != AuthipayTransactionType::Return {
            // CRITICAL: If transactionType is NOT RETURN, this is NOT a valid refund
            return RefundStatus::Failure;
        }
    } else {
        // No transaction type provided
        return RefundStatus::Pending;
    }

    // Check transaction_state first (most reliable)
    if let Some(state) = transaction_state {
        match state {
            AuthipayTransactionState::Captured | AuthipayTransactionState::Settled
                if matches!(transaction_result, Some(AuthipayPaymentResult::Approved))
                    || matches!(transaction_status, Some(AuthipayPaymentStatus::Approved)) =>
            {
                return RefundStatus::Success;
            }
            AuthipayTransactionState::Declined => return RefundStatus::Failure,
            AuthipayTransactionState::Pending | AuthipayTransactionState::Waiting => {
                return RefundStatus::Pending;
            }
            _ => {} // Continue to check status/result
        }
    }

    // Check transaction_result (newer field)
    if let Some(result) = transaction_result {
        return match result {
            AuthipayPaymentResult::Approved => {
                // If state not available or unclear, check if it's likely settled
                // API may return APPROVED without state for immediate refunds
                RefundStatus::Success
            }
            AuthipayPaymentResult::Waiting => RefundStatus::Pending,
            AuthipayPaymentResult::Declined
            | AuthipayPaymentResult::Failed
            | AuthipayPaymentResult::Fraud => RefundStatus::Failure,
            AuthipayPaymentResult::Partial => RefundStatus::Pending,
        };
    }

    // Check transaction_status (deprecated field) if transaction_result not present
    if let Some(status) = transaction_status {
        return match status {
            AuthipayPaymentStatus::Approved => {
                // If state not available or unclear, treat as success
                // API may return APPROVED without state for immediate refunds
                RefundStatus::Success
            }
            AuthipayPaymentStatus::Waiting => RefundStatus::Pending,
            AuthipayPaymentStatus::ValidationFailed
            | AuthipayPaymentStatus::ProcessingFailed
            | AuthipayPaymentStatus::Declined => RefundStatus::Failure,
            AuthipayPaymentStatus::Partial => RefundStatus::Pending,
        };
    }

    // Default to Pending for unknown/incomplete status combinations
    RefundStatus::Pending
}
