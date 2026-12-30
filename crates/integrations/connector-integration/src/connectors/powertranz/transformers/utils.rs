use super::*;

// PowerTranz rejects TransactionIdentifier values that are not UUID-shaped
// (ISO error code 38). When the hyperswitch `connector_request_reference_id`
// already parses as a UUID we forward it so retries are idempotent at the
// PowerTranz level; otherwise we fall back to a freshly-minted v4 UUID.
pub(super) fn powertranz_transaction_identifier(reference_id: &str) -> String {
    match uuid::Uuid::parse_str(reference_id) {
        Ok(u) => u.to_string(),
        Err(_) => common_utils::fp_utils::generate_uuid_v4(),
    }
}

/// Determine payment status from PowerTranz response
///
/// Maps PowerTranz transaction type and approval status to payment status
/// Transaction types:
/// 1 = Auth, 2 = Sale, 3 = Capture, 4 = Void, 5 = Refund
pub(super) fn get_payment_status(
    transaction_type: u8,
    approved: Option<bool>,
    iso_response_code: &str,
) -> enums::AttemptStatus {
    use enums::AttemptStatus;

    // Determine if transaction is approved
    let is_approved = approved.unwrap_or_else(|| ISO_SUCCESS_CODES.contains(&iso_response_code));

    // Check if this is a 3DS flow
    let is_3ds = iso_response_code.starts_with("3D");

    match transaction_type {
        // Auth
        1 => match is_approved {
            true => AttemptStatus::Authorized,
            false => match is_3ds {
                true => AttemptStatus::AuthenticationPending,
                false => AttemptStatus::Failure,
            },
        },
        // Sale
        2 => match is_approved {
            true => AttemptStatus::Charged,
            false => match is_3ds {
                true => AttemptStatus::AuthenticationPending,
                false => AttemptStatus::Failure,
            },
        },
        // Capture
        3 => match is_approved {
            true => AttemptStatus::Charged,
            false => AttemptStatus::Failure,
        },
        // Void
        4 => match is_approved {
            true => AttemptStatus::Voided,
            false => AttemptStatus::VoidFailed,
        },
        // Refund
        5 => match is_approved {
            true => AttemptStatus::AutoRefunded,
            false => AttemptStatus::Failure,
        },
        // Risk Management or other
        _ => match is_approved {
            true => AttemptStatus::Pending,
            false => AttemptStatus::Failure,
        },
    }
}

pub fn build_powertranz_error_response(
    errors: &Option<Vec<PowertranzError>>,
    iso_response_code: &str,
    response_message: &str,
    status_code: u16,
) -> domain_types::router_data::ErrorResponse {
    use common_utils::consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE};

    if let Some(errors) = errors {
        if !errors.is_empty() {
            let first_error = errors.first();
            return domain_types::router_data::ErrorResponse {
                status_code,
                code: first_error
                    .map(|e| e.code.clone())
                    .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                message: first_error
                    .map(|e| e.message.clone())
                    .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                reason: Some(
                    errors
                        .iter()
                        .map(|error| format!("{} : {}", error.code, error.message))
                        .collect::<Vec<_>>()
                        .join(", "),
                ),
                attempt_status: None,
                connector_transaction_id: None,
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            };
        }
    }

    // ISO Error Case
    if !ISO_SUCCESS_CODES.contains(&iso_response_code) {
        return domain_types::router_data::ErrorResponse {
            status_code,
            code: iso_response_code.to_string(),
            message: response_message.to_string(),
            reason: Some(response_message.to_string()),
            attempt_status: None,
            connector_transaction_id: None,
            network_decline_code: None,
            network_advice_code: None,
            network_error_message: None,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        };
    }

    domain_types::router_data::ErrorResponse {
        status_code,
        code: NO_ERROR_CODE.to_string(),
        message: NO_ERROR_MESSAGE.to_string(),
        reason: None, // or Some("Success".into())
        attempt_status: None,
        connector_transaction_id: None,
        network_decline_code: None,
        network_advice_code: None,
        network_error_message: None,
        typed_connector_response: None,
        raw_connector_response: None,
        raw_connector_request: None,
        typed_connector_request: None,
    }
}
