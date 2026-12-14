use super::*;

pub fn value_to_string(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

// All PayConex responses share the same `error_code` / `error_message` /
// `authorization_message` shape, so the error-string mapping lives here once
// rather than being re-implemented on every response struct.
pub(super) fn error_code_string(error_code: &Option<serde_json::Value>) -> String {
    error_code
        .as_ref()
        .map(value_to_string)
        .unwrap_or_else(|| NO_ERROR_CODE.to_string())
}

pub(super) fn error_message_string(
    error_message: &Option<String>,
    authorization_message: &Option<String>,
) -> String {
    error_message
        .clone()
        .or_else(|| authorization_message.clone())
        .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string())
}

// Common payment-status mapping shared by the Authorize and PSync flows. `found` is
// false only for a sync query with no record yet; an approved transaction is `Charged`
// under auto-capture and `Authorized` under manual capture.
pub(super) fn map_payment_status(
    found: bool,
    approved: bool,
    is_auto_capture: bool,
) -> common_enums::AttemptStatus {
    match (found, approved, is_auto_capture) {
        (false, _, _) => common_enums::AttemptStatus::Pending,
        (true, true, true) => common_enums::AttemptStatus::Charged,
        (true, true, false) => common_enums::AttemptStatus::Authorized,
        (true, false, _) => common_enums::AttemptStatus::Failure,
    }
}

// Common refund-status mapping shared by the Refund and RSync flows.
pub(super) fn map_refund_status(found: bool, approved: bool) -> common_enums::RefundStatus {
    match (found, approved) {
        (false, _) => common_enums::RefundStatus::Pending,
        (true, true) => common_enums::RefundStatus::Success,
        (true, false) => common_enums::RefundStatus::Failure,
    }
}
