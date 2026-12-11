use super::*;

// ============================================================================
// SHARED HELPERS
// ============================================================================

pub(super) fn truncate_retry_id(reference: &str) -> String {
    if reference.len() <= RETRY_ID_MAX_LEN {
        reference.to_string()
    } else {
        // Byte-slice indexing panics on multi-byte UTF-8 char boundaries; walk
        // char boundaries instead so any Unicode in caller-supplied reference IDs
        // is handled safely.
        reference
            .char_indices()
            .take_while(|(i, c)| i + c.len_utf8() <= RETRY_ID_MAX_LEN)
            .map(|(_, c)| c)
            .collect()
    }
}

/// Merchante's Sale (`D`) auto-captures; PreAuth (`P`) requires a later Settle.
pub(super) fn sale_txn_type(is_auto_capture: bool) -> MerchanteTransactionType {
    if is_auto_capture {
        MerchanteTransactionType::Sale
    } else {
        MerchanteTransactionType::PreAuth
    }
}
