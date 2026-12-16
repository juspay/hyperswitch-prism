use super::*;

/// Same as [`handle_webhook_response`], but for incoming webhook handling that reports
/// [`IntegrationError`].
pub fn handle_webhook_response_incoming_webhook(
    payment_information: WebhookPaymentInformation,
    status_code: u16,
) -> CustomResult<
    (
        enums::AttemptStatus,
        Option<ErrorResponse>,
        PaymentsResponseData,
    ),
    WebhookError,
> {
    let status = match payment_information.status {
        WebhookStatus::Paid => enums::AttemptStatus::Charged,
        WebhookStatus::Rejected => enums::AttemptStatus::AuthorizationFailed,
        WebhookStatus::Refunded | WebhookStatus::Chargebacked | WebhookStatus::Unknown => {
            return Err(report!(WebhookError::WebhookProcessingFailed));
        }
    };
    let error = if domain_types::utils::is_payment_failure(status) {
        let reason_info = payment_information
            .status_reason_information
            .unwrap_or_default();
        Some(ErrorResponse {
            code: reason_info
                .reason
                .code
                .clone()
                .unwrap_or(NO_ERROR_CODE.to_string()),
            message: reason_info
                .reason
                .reject_reason
                .clone()
                .unwrap_or(NO_ERROR_MESSAGE.to_string()),
            reason: reason_info.reason.reject_reason,
            status_code,
            attempt_status: None,
            connector_transaction_id: payment_information.references.payment_request_id.clone(),
            network_advice_code: None,
            network_decline_code: None,
            network_error_message: None,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        })
    } else {
        None
    };
    let payment_response_data = PaymentsResponseData::TransactionResponse {
        resource_id: ResponseId::NoResponseId,
        redirection_data: None,
        mandate_reference: None,
        connector_metadata: None,
        network_txn_id: None,
        network_txn_link_id: None,
        connector_response_reference_id: None,
        incremental_authorization_allowed: None,
        status_code,
        splits: None,
        payment_account_reference: None,
    };
    Ok((status, error, payment_response_data))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub struct TrustpayWebhookResponse {
    pub payment_information: WebhookPaymentInformation,
    pub signature: String,
}

pub fn get_event_type_from_webhook(
    indicator: &CreditDebitIndicator,
    status: &WebhookStatus,
) -> domain_types::connector_types::EventType {
    match (indicator, status) {
        // Credit (Crdt) = Payment events
        (CreditDebitIndicator::Crdt, WebhookStatus::Paid) => {
            domain_types::connector_types::EventType::PaymentIntentSuccess
        }
        (CreditDebitIndicator::Crdt, WebhookStatus::Rejected) => {
            domain_types::connector_types::EventType::PaymentIntentFailure
        }
        // Debit (Dbit) = Refund events
        (CreditDebitIndicator::Dbit, WebhookStatus::Paid)
        | (CreditDebitIndicator::Dbit, WebhookStatus::Refunded) => {
            domain_types::connector_types::EventType::RefundSuccess
        }
        (CreditDebitIndicator::Dbit, WebhookStatus::Rejected) => {
            domain_types::connector_types::EventType::RefundFailure
        }
        // Chargeback = Dispute event
        (CreditDebitIndicator::Dbit, WebhookStatus::Chargebacked) => {
            domain_types::connector_types::EventType::DisputeLost
        }
        _ => domain_types::connector_types::EventType::IncomingWebhookEventUnspecified,
    }
}

/// Same as [`handle_webhooks_refund_response`], for incoming webhook processing with
/// [`IntegrationError`].
pub fn handle_webhooks_refund_response_incoming_webhook(
    response: WebhookPaymentInformation,
    status_code: u16,
) -> CustomResult<(Option<ErrorResponse>, RefundsResponseData), WebhookError> {
    let refund_status = match response.status {
        WebhookStatus::Paid | WebhookStatus::Refunded => enums::RefundStatus::Success,
        WebhookStatus::Rejected => enums::RefundStatus::Failure,
        WebhookStatus::Chargebacked | WebhookStatus::Unknown => {
            return Err(report!(WebhookError::WebhookProcessingFailed));
        }
    };
    let error = match utils::is_refund_failure(refund_status) {
        true => {
            let reason_info = response.status_reason_information.unwrap_or_default();
            Some(ErrorResponse {
                code: reason_info
                    .reason
                    .code
                    .clone()
                    .unwrap_or(NO_ERROR_CODE.to_string()),
                // message vary for the same code, so relying on code alone as it is unique
                message: reason_info
                    .reason
                    .code
                    .unwrap_or(NO_ERROR_MESSAGE.to_string()),
                reason: reason_info.reason.reject_reason,
                status_code,
                attempt_status: None,
                connector_transaction_id: response.references.payment_id.clone(),
                network_advice_code: None,
                network_decline_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        }
        false => None,
    };
    let refund_response_data = RefundsResponseData {
        connector_refund_id: response
            .references
            .payment_id
            .ok_or_else(|| report!(WebhookError::WebhookProcessingFailed))?,
        refund_status,
        status_code,
        acquirer_reference_number: None,
    };
    Ok((error, refund_response_data))
}
