use super::*;

/// Header Payhound stamps on every outgoing callback; it is part of the callback signing string.
/// Incoming webhook headers are looked up lowercased, matching how `RequestDetails` normalises them.
pub(in crate::connectors::payhound) const PAYHOUND_HEADER_CALLBACK_ID_LOWER: &str =
    "x-mb-callback-id";

/// Lowercase lookup key for the signature header on an incoming callback.
pub(in crate::connectors::payhound) const PAYHOUND_HEADER_SIGNATURE_LOWER: &str = "x-mb-signature";

/// HTTP status reported on a webhook-derived response. A callback that reached the handler was
/// delivered successfully, so there is no connector HTTP status of its own to propagate.
const PAYHOUND_WEBHOOK_STATUS_CODE: u16 = 200;

/// Builds the callback verification message.
///
/// Callback signing differs from request signing: the message is
/// `X-MB-Callback-Id ++ hex(SHA256(raw_body))` — **no** `uri_path` and **no** nonce.
pub(in crate::connectors::payhound) fn payhound_callback_message(
    callback_id: &str,
    raw_body: &[u8],
) -> CustomResult<Vec<u8>, IntegrationError> {
    let digest = payhound_sha256_hex(raw_body)?;
    Ok(format!("{callback_id}{digest}").into_bytes())
}

// ---------------------------------------------------------------------------------------------
// Webhooks
// ---------------------------------------------------------------------------------------------

/// Builds the webhook response from a callback body.
///
/// There is no router request behind a callback, so the invoice's own `merchant_currency` is the
/// only currency available; when it is absent no captured amount is reported rather than guessing
/// one.
pub(in crate::connectors::payhound) fn payhound_webhook_details(
    response: &PayhoundInvoiceResponse,
) -> CustomResult<WebhookDetailsResponse, ConnectorError> {
    let outcome = payhound_invoice_outcome(response, PAYHOUND_WEBHOOK_STATUS_CODE, None)?;

    let reference = response
        .reference
        .clone()
        .or_else(|| Some(response.id.clone()));

    let (error_code, error_message, error_reason) = match outcome.failure_message {
        Some(message) => (
            Some(consts::NO_ERROR_CODE.to_owned()),
            Some(message.to_owned()),
            Some(message.to_owned()),
        ),
        None => (None, None, None),
    };

    Ok(WebhookDetailsResponse {
        status: outcome.status,
        raw_connector_status: None,
        amount: None,
        // The callback body is the invoice object; it carries no payment-method details.
        connector_returned_payment_method_details: None,
        resource_id: Some(ResponseId::ConnectorTransactionId(response.id.clone())),
        connector_response_reference_id: reference.clone(),
        connector_request_reference_id: reference,
        // Payhound has no stored credentials.
        mandate_reference: None,
        status_code: PAYHOUND_WEBHOOK_STATUS_CODE,
        error_code,
        error_message,
        error_reason,
        captured_money: outcome.amount_captured,
        raw_connector_response: None,
        response_headers: None,
        network_txn_id: None,
        payment_method_update: None,
        sender_payment_instrument_id: None,
    })
}
