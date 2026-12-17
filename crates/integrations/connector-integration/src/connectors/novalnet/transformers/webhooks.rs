use super::*;

#[derive(Serialize, Deserialize, Debug)]
pub struct NovalnetWebhookNotificationResponseRefunds {
    pub event: NovalnetWebhookEvent,
    pub result: ResultData,
    pub transaction: NovalnetRefundsTransactionData,
}

pub fn reverse_string(s: &str) -> String {
    s.chars().rev().collect()
}

#[derive(Display, Debug, Serialize, Deserialize)]
pub enum WebhookDisputeStatus {
    DisputeOpened,
    DisputeWon,
    Unknown,
}

pub fn get_novalnet_dispute_status(status: WebhookEventType) -> WebhookDisputeStatus {
    match status {
        // spec: ## Webhook Events (CHARGEBACK / RETURN_DEBIT / REVERSAL -> dispute opened)
        WebhookEventType::Chargeback
        | WebhookEventType::ReturnDebit
        | WebhookEventType::Reversal => WebhookDisputeStatus::DisputeOpened,
        // spec: ## Webhook Events (CREDIT -> DisputeWon)
        WebhookEventType::Credit => WebhookDisputeStatus::DisputeWon,
        // spec: ## Webhook Events (non-dispute events carry no dispute status)
        WebhookEventType::Payment
        | WebhookEventType::TransactionCapture
        | WebhookEventType::TransactionCancel
        | WebhookEventType::TransactionRefund
        | WebhookEventType::Unknown => WebhookDisputeStatus::Unknown,
    }
}

impl ForeignTryFrom<WebhookDisputeStatus> for common_enums::DisputeStatus {
    type Error = IntegrationError;

    fn foreign_try_from(value: WebhookDisputeStatus) -> error_stack::Result<Self, Self::Error> {
        match value {
            WebhookDisputeStatus::DisputeOpened => Ok(Self::DisputeOpened),
            WebhookDisputeStatus::DisputeWon => Ok(Self::DisputeWon),
            WebhookDisputeStatus::Unknown => Err(IntegrationError::NotImplemented(
                "webhook body decoding failed".to_string(),
                Default::default(),
            ))?,
        }
    }
}

/// The event class comes from the signed checksum preimage (`event.type` + `result.status`).
///
/// `transaction_status` is unsigned, so it is used under the same lower-only rule as the
/// attempt status: it may narrow a signed `PAYMENT`/`SUCCESS` to the authorization-success or
/// processing variant (which is what an ON_HOLD or PENDING transaction actually is, and what
/// this returned before the flow was reworked), never widen anything. Editing it on a validly
/// signed body can therefore only under-report an event.
pub fn get_incoming_webhook_event(
    event_type: WebhookEventType,
    result_status: NovalnetAPIStatus,
    transaction_status: Option<NovalnetTransactionStatus>,
) -> EventType {
    // Narrow PAYMENT/SUCCESS to match the status HandleEvent reports for the same body.
    if let (WebhookEventType::Payment, NovalnetAPIStatus::Success) = (&event_type, &result_status) {
        match transaction_status {
            Some(NovalnetTransactionStatus::OnHold) => {
                return EventType::PaymentIntentAuthorizationSuccess
            }
            Some(NovalnetTransactionStatus::Pending | NovalnetTransactionStatus::Progress) => {
                return EventType::PaymentIntentProcessing
            }
            _ => {}
        }
    }
    match (event_type, result_status) {
        // spec: ### Webhook Authentication & Signature Verification (undocumented result.status
        // stays non-terminal)
        (_, NovalnetAPIStatus::Unknown) => EventType::IncomingWebhookEventUnspecified,
        // spec: ## Webhook Events (PAYMENT + SUCCESS)
        (WebhookEventType::Payment, NovalnetAPIStatus::Success) => EventType::PaymentIntentSuccess,
        // spec: ## Webhook Events (PAYMENT + FAILURE)
        (WebhookEventType::Payment, NovalnetAPIStatus::Failure) => EventType::PaymentIntentFailure,
        // spec: ## Webhook Events (TRANSACTION_CAPTURE + SUCCESS)
        (WebhookEventType::TransactionCapture, NovalnetAPIStatus::Success) => {
            EventType::PaymentIntentCaptureSuccess
        }
        // spec: ## Webhook Events (TRANSACTION_CAPTURE + FAILURE)
        (WebhookEventType::TransactionCapture, NovalnetAPIStatus::Failure) => {
            EventType::PaymentIntentCaptureFailure
        }
        // spec: ## Webhook Events (TRANSACTION_CANCEL + SUCCESS)
        (WebhookEventType::TransactionCancel, NovalnetAPIStatus::Success) => {
            EventType::PaymentIntentCancelled
        }
        // spec: ## Webhook Events (TRANSACTION_CANCEL + FAILURE)
        (WebhookEventType::TransactionCancel, NovalnetAPIStatus::Failure) => {
            EventType::PaymentIntentCancelFailure
        }
        // spec: ## Webhook Events (TRANSACTION_REFUND + SUCCESS)
        (WebhookEventType::TransactionRefund, NovalnetAPIStatus::Success) => {
            EventType::RefundSuccess
        }
        // spec: ## Webhook Events (TRANSACTION_REFUND + FAILURE)
        (WebhookEventType::TransactionRefund, NovalnetAPIStatus::Failure) => {
            EventType::RefundFailure
        }
        // spec: ## Webhook Events (CHARGEBACK / RETURN_DEBIT / REVERSAL -> dispute opened)
        (
            WebhookEventType::Chargeback
            | WebhookEventType::ReturnDebit
            | WebhookEventType::Reversal,
            NovalnetAPIStatus::Success | NovalnetAPIStatus::Failure,
        ) => EventType::DisputeOpened,
        // spec: ## Webhook Events (CREDIT -> DisputeWon)
        (WebhookEventType::Credit, NovalnetAPIStatus::Success | NovalnetAPIStatus::Failure) => {
            EventType::DisputeWon
        }
        // spec: ## Webhook Events (TRANSACTION_UPDATE, INSTALMENT, ... -> EventNotSupported)
        (WebhookEventType::Unknown, NovalnetAPIStatus::Success | NovalnetAPIStatus::Failure) => {
            EventType::IncomingWebhookEventUnspecified
        }
    }
}

/// TH-17: reached only on a signed `result.status` = SUCCESS. `transaction.status` is unsigned:
/// it may only lower the outcome to non-terminal, never raise it. Authorized vs Charged for a
/// PAYMENT comes from the original authorize's `capture_method` (EventContext).
pub fn get_novalnet_webhook_attempt_status(
    event_type: &WebhookEventType,
    transaction_status: NovalnetTransactionStatus,
    capture_method: Option<common_enums::CaptureMethod>,
) -> common_enums::AttemptStatus {
    use common_enums::{AttemptStatus, CaptureMethod};
    match event_type {
        // spec: ## Webhook Events (TRANSACTION_CAPTURE + SUCCESS -> captured)
        WebhookEventType::TransactionCapture => AttemptStatus::Charged,
        // spec: ## Webhook Events (TRANSACTION_CANCEL + SUCCESS -> cancelled)
        WebhookEventType::TransactionCancel => AttemptStatus::Voided,
        // spec: ### Webhook Authentication & Signature Verification (PAYMENT + SUCCESS)
        WebhookEventType::Payment => {
            match transaction_status {
                NovalnetTransactionStatus::Confirmed | NovalnetTransactionStatus::Success => {
                    match capture_method {
                        Some(CaptureMethod::Automatic | CaptureMethod::SequentialAutomatic) => {
                            AttemptStatus::Charged
                        }
                        Some(
                            CaptureMethod::Manual
                            | CaptureMethod::ManualMultiple
                            | CaptureMethod::Scheduled,
                        ) => AttemptStatus::Authorized,
                        // PAYMENT/SUCCESS is ambiguous without capture_method (the checksum
                        // does not cover transaction.status, so AUTOMATIC -> Charged vs
                        // MANUAL -> Authorized cannot be told apart here). Hyperswitch leaves
                        // it unset whenever the webhook reference is not a payment id, the
                        // attempt lookup fails, or the attempt carries no capture method, so
                        // erroring would drop those webhooks entirely. The same lower-only
                        // rule applies instead: report the lesser of the two and let PSync
                        // raise it to Charged.
                        None => AttemptStatus::Authorized,
                    }
                }
                // spec: ## Status Mappings (ON_HOLD -> Authorized; lower-only, never raised)
                NovalnetTransactionStatus::OnHold => AttemptStatus::Authorized,
                // spec: ## Status Mappings (PENDING -> Pending)
                NovalnetTransactionStatus::Pending => AttemptStatus::Pending,
                // spec: ## Status Mappings (PROGRESS -> AuthenticationPending)
                NovalnetTransactionStatus::Progress => AttemptStatus::AuthenticationPending,
                // Contradicts the signed SUCCESS (or undocumented): never terminal on an unsigned value.
                NovalnetTransactionStatus::Failure
                | NovalnetTransactionStatus::Error
                | NovalnetTransactionStatus::Deactivated
                | NovalnetTransactionStatus::Unknown => AttemptStatus::Pending,
            }
        }
        // Not a payment-attempt event on this path: non-terminal.
        WebhookEventType::TransactionRefund
        | WebhookEventType::Chargeback
        | WebhookEventType::ReturnDebit
        | WebhookEventType::Reversal
        | WebhookEventType::Credit
        | WebhookEventType::Unknown => AttemptStatus::Pending,
    }
}

/// Payment webhook details. The attempt status is derived from the signed `result.status`
/// plus `capture_method` (TH-17); see `get_novalnet_webhook_attempt_status`.
pub fn webhook_payment_details(
    notif: NovalnetWebhookNotificationResponse,
    capture_method: Option<common_enums::CaptureMethod>,
) -> Result<WebhookDetailsResponse, error_stack::Report<WebhookError>> {
    match notif.transaction {
        NovalnetWebhookTransactionData::SyncTransactionData(response) => {
            let transaction_id = response.tid.map(|tid| tid.to_string());

            match notif.result.status {
                NovalnetAPIStatus::Success => {
                    let mandate_reference_id =
                        NovalnetSyncResponseTransactionData::get_token(Some(&response));
                    let status = get_novalnet_webhook_attempt_status(
                        &notif.event.event_type,
                        response.status,
                        capture_method,
                    );

                    Ok(WebhookDetailsResponse {
                        raw_connector_status: None,
                        amount: None,
                        connector_returned_payment_method_details: None,
                        status,
                        resource_id: Some(
                            transaction_id
                                .clone()
                                .map(ResponseId::ConnectorTransactionId)
                                .unwrap_or(ResponseId::NoResponseId),
                        ),
                        mandate_reference: mandate_reference_id
                            .as_ref()
                            .map(|id| MandateReference {
                                connector_mandate_id: Some(id.clone().into()),
                                payment_method_id: None,
                                connector_mandate_request_reference_id: None,
                                mandate_metadata: None,
                            })
                            .map(Box::new),
                        status_code: 200,
                        connector_response_reference_id: transaction_id.clone(),
                        connector_request_reference_id: transaction_id.clone(),
                        error_code: None,
                        error_message: None,
                        raw_connector_response: None,
                        response_headers: None,
                        captured_money: None,
                        error_reason: None,
                        network_txn_id: response.payment_data.and_then(|payment_data| {
                            match payment_data {
                                NovalnetResponsePaymentData::Card(card) => {
                                    card.scheme_tid.map(|tid| tid.expose())
                                }
                                NovalnetResponsePaymentData::Paypal(_) => None,
                            }
                        }),
                        payment_method_update: None,
                        sender_payment_instrument_id: None,
                    })
                }
                // spec: ## Webhook Events (result FAILURE -> payment failed)
                //
                // Which operation failed matters: a rejected capture or cancel leaves the
                // authorization intact, so reporting a flat `Failure` would write off a
                // payment that is still authorized -- and would disagree with the Capture and
                // Void response mappers, which return CaptureFailed / VoidFailed. The event
                // type is inside the signed checksum preimage, so it is safe to branch on.
                NovalnetAPIStatus::Failure => Ok(WebhookDetailsResponse {
                    raw_connector_status: None,
                    amount: None,
                    connector_returned_payment_method_details: None,
                    status: match notif.event.event_type {
                        WebhookEventType::TransactionCapture => {
                            common_enums::AttemptStatus::CaptureFailed
                        }
                        WebhookEventType::TransactionCancel => {
                            common_enums::AttemptStatus::VoidFailed
                        }
                        _ => common_enums::AttemptStatus::Failure,
                    },
                    resource_id: Some(
                        transaction_id
                            .clone()
                            .map(ResponseId::ConnectorTransactionId)
                            .unwrap_or(ResponseId::NoResponseId),
                    ),
                    status_code: 200,
                    mandate_reference: None,
                    connector_response_reference_id: None,
                    connector_request_reference_id: None,
                    error_code: Some(notif.result.status.to_string()),
                    error_message: Some(notif.result.status_text),
                    raw_connector_response: None,
                    response_headers: None,
                    captured_money: None,
                    error_reason: None,
                    network_txn_id: None,
                    payment_method_update: None,
                    sender_payment_instrument_id: None,
                }),
                // Undocumented result.status: never terminal (o-themes-r3); flow mappers keep
                // the current status for an unknown value.
                NovalnetAPIStatus::Unknown => Ok(WebhookDetailsResponse {
                    raw_connector_status: None,
                    amount: None,
                    connector_returned_payment_method_details: None,
                    status: common_enums::AttemptStatus::Pending,
                    resource_id: Some(
                        transaction_id
                            .clone()
                            .map(ResponseId::ConnectorTransactionId)
                            .unwrap_or(ResponseId::NoResponseId),
                    ),
                    status_code: 200,
                    mandate_reference: None,
                    connector_response_reference_id: transaction_id.clone(),
                    connector_request_reference_id: transaction_id,
                    error_code: None,
                    error_message: None,
                    raw_connector_response: None,
                    response_headers: None,
                    captured_money: None,
                    error_reason: None,
                    network_txn_id: None,
                    payment_method_update: None,
                    sender_payment_instrument_id: None,
                }),
            }
        }
        // `SyncTransactionData` requires `transaction.status`, but Novalnet omits it on a
        // capture or cancel of anything other than card/wallet/PayPal (SEPA, for one). Those
        // bodies fall through to the all-optional capture/cancel variants, and rejecting them
        // dropped the webhook. They do not need `transaction.status`: the signed event type
        // alone decides the outcome, exactly as `get_novalnet_webhook_attempt_status` does for
        // TRANSACTION_CAPTURE and TRANSACTION_CANCEL.
        NovalnetWebhookTransactionData::CaptureTransactionData(_)
        | NovalnetWebhookTransactionData::CancelTransactionData(_) => {
            // A capture / cancel event's own tid is the operation; the payment it belongs to
            // is parent_tid. Both are inside the signed checksum preimage.
            let payment_tid = notif
                .event
                .parent_tid
                .unwrap_or(notif.event.tid)
                .to_string();
            let status = match (&notif.event.event_type, &notif.result.status) {
                (WebhookEventType::TransactionCapture, NovalnetAPIStatus::Success) => {
                    common_enums::AttemptStatus::Charged
                }
                (WebhookEventType::TransactionCapture, NovalnetAPIStatus::Failure) => {
                    common_enums::AttemptStatus::CaptureFailed
                }
                (WebhookEventType::TransactionCancel, NovalnetAPIStatus::Success) => {
                    common_enums::AttemptStatus::Voided
                }
                (WebhookEventType::TransactionCancel, NovalnetAPIStatus::Failure) => {
                    common_enums::AttemptStatus::VoidFailed
                }
                // Any other pairing on these variants is not a capture/cancel outcome, and an
                // undocumented result.status is never terminal.
                _ => common_enums::AttemptStatus::Pending,
            };
            let error = matches!(notif.result.status, NovalnetAPIStatus::Failure);
            Ok(WebhookDetailsResponse {
                raw_connector_status: None,
                amount: None,
                connector_returned_payment_method_details: None,
                status,
                resource_id: Some(ResponseId::ConnectorTransactionId(payment_tid.clone())),
                status_code: 200,
                mandate_reference: None,
                connector_response_reference_id: Some(payment_tid.clone()),
                connector_request_reference_id: Some(payment_tid),
                error_code: error.then(|| notif.result.status.to_string()),
                error_message: error.then_some(notif.result.status_text),
                raw_connector_response: None,
                response_headers: None,
                captured_money: None,
                error_reason: None,
                network_txn_id: None,
                payment_method_update: None,
                sender_payment_instrument_id: None,
            })
        }
        NovalnetWebhookTransactionData::RefundsTransactionData(_) => Err(error_stack::report!(
            WebhookError::WebhookBodyDecodingFailed
        )
        .attach_printable(
            "Novalnet payment webhook carried a refund transaction, not a payment transaction",
        )),
    }
}

impl TryFrom<NovalnetWebhookNotificationResponseRefunds> for RefundWebhookDetailsResponse {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(notif: NovalnetWebhookNotificationResponseRefunds) -> Result<Self, Self::Error> {
        // spec: ### Webhook Payload Structure (TRANSACTION_REFUND -> refund id = event.tid).
        // `transaction.refund` is absent on a FAILURE body, so fall back to the signed
        // `event.tid`, which is part of the checksum preimage.
        let refund_id = notif
            .transaction
            .refund
            .as_ref()
            .and_then(|refund| refund.tid)
            .unwrap_or(notif.event.tid)
            .to_string();

        match notif.result.status {
            NovalnetAPIStatus::Success => {
                // TH-17: the signed TRANSACTION_REFUND + SUCCESS decides; the unsigned
                // transaction.status may only lower the outcome to non-terminal.
                let status = match notif.transaction.status {
                    // spec: ## Status Mappings (CONFIRMED / SUCCESS -> Success)
                    NovalnetTransactionStatus::Confirmed | NovalnetTransactionStatus::Success => {
                        common_enums::RefundStatus::Success
                    }
                    // Lower-only: never terminal on an unsigned value.
                    NovalnetTransactionStatus::Pending
                    | NovalnetTransactionStatus::Progress
                    | NovalnetTransactionStatus::OnHold
                    | NovalnetTransactionStatus::Failure
                    | NovalnetTransactionStatus::Error
                    | NovalnetTransactionStatus::Deactivated
                    | NovalnetTransactionStatus::Unknown => common_enums::RefundStatus::Pending,
                };

                Ok(Self {
                    raw_connector_status: None,
                    connector_refund_id: Some(refund_id),
                    merchant_transaction_id: None,
                    status,
                    status_code: 200,
                    connector_response_reference_id: None,
                    error_code: None,
                    error_message: None,
                    raw_connector_response: None,
                    response_headers: None,
                })
            }
            // Undocumented result.status: never terminal (o-themes-r3).
            NovalnetAPIStatus::Unknown => Ok(Self {
                raw_connector_status: None,
                status: common_enums::RefundStatus::Pending,
                connector_refund_id: Some(refund_id),
                merchant_transaction_id: None,
                status_code: 200,
                connector_response_reference_id: None,
                error_code: None,
                error_message: None,
                raw_connector_response: None,
                response_headers: None,
            }),
            // spec: ## Webhook Events (result FAILURE -> refund failed)
            NovalnetAPIStatus::Failure => Ok(Self {
                raw_connector_status: None,
                status: common_enums::RefundStatus::Failure,
                connector_refund_id: Some(refund_id),
                merchant_transaction_id: None,
                status_code: 200,
                connector_response_reference_id: None,
                error_code: Some(notif.result.status.to_string()),
                error_message: Some(notif.result.status_text),
                raw_connector_response: None,
                response_headers: None,
            }),
        }
    }
}
