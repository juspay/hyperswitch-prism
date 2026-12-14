use super::*;

pub(super) fn map_intent_status(
    status: &HyperswitchIntentStatus,
    _is_auto_capture: bool,
) -> common_enums::AttemptStatus {
    match status {
        // Hyperswitch returns `requires_capture` (not `succeeded`) for an
        // authorized-but-uncaptured manual-capture payment, so `succeeded`
        // always means a charge has completed.
        HyperswitchIntentStatus::Succeeded => common_enums::AttemptStatus::Charged,
        HyperswitchIntentStatus::Failed
        | HyperswitchIntentStatus::Conflicted
        | HyperswitchIntentStatus::Expired => common_enums::AttemptStatus::Failure,
        HyperswitchIntentStatus::Cancelled | HyperswitchIntentStatus::CancelledPostCapture => {
            common_enums::AttemptStatus::Voided
        }
        HyperswitchIntentStatus::Processing
        | HyperswitchIntentStatus::PartiallyCapturedAndProcessing
        | HyperswitchIntentStatus::RequiresMerchantAction => common_enums::AttemptStatus::Pending,
        HyperswitchIntentStatus::RequiresCapture
        | HyperswitchIntentStatus::PartiallyAuthorizedAndRequiresCapture => {
            common_enums::AttemptStatus::Authorized
        }
        HyperswitchIntentStatus::PartiallyCaptured => common_enums::AttemptStatus::PartialCharged,
        HyperswitchIntentStatus::PartiallyCapturedAndCapturable => {
            common_enums::AttemptStatus::PartialChargedAndChargeable
        }
        HyperswitchIntentStatus::RequiresPaymentMethod => {
            common_enums::AttemptStatus::PaymentMethodAwaited
        }
        HyperswitchIntentStatus::RequiresConfirmation => {
            common_enums::AttemptStatus::ConfirmationAwaited
        }
        HyperswitchIntentStatus::RequiresCustomerAction => {
            common_enums::AttemptStatus::AuthenticationPending
        }
        HyperswitchIntentStatus::Unknown => common_enums::AttemptStatus::Unknown,
    }
}

pub(super) fn build_payments_response(
    response: HyperswitchPaymentsResponse,
    http_code: u16,
    status: common_enums::AttemptStatus,
) -> Result<PaymentsResponseData, ErrorResponse> {
    if status == common_enums::AttemptStatus::Failure {
        Err(ErrorResponse {
            code: response
                .error_code
                .clone()
                .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string()),
            message: response
                .error_message
                .clone()
                .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string()),
            reason: response.error_message.clone(),
            attempt_status: None,
            connector_transaction_id: Some(response.payment_id.clone()),
            status_code: http_code,
            network_advice_code: None,
            network_decline_code: None,
            network_error_message: None,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        })
    } else {
        Ok(PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(response.payment_id.clone()),
            redirection_data: None,
            mandate_reference: None,
            connector_metadata: None,
            network_txn_id: response.connector_transaction_id.clone(),
            network_txn_link_id: None,
            connector_response_reference_id: Some(response.payment_id.clone()),
            incremental_authorization_allowed: None,
            status_code: http_code,
            splits: None,
            payment_account_reference: None,
        })
    }
}
