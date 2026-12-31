use super::*;

// =============================================================================
// INCOMING WEBHOOKS
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PeachpaymentsV2WebhookEventType {
    PaymentSucceeded,
    PaymentFailed,
    PaymentProcessing,
    PaymentCancelled,
    PaymentCancelledPostCapture,
    PaymentAuthorized,
    PaymentPartiallyAuthorized,
    PaymentCaptured,
    PaymentExpired,
    ActionRequired,
    RefundSucceeded,
    RefundFailed,
    RefundReview,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PeachpaymentsV2WebhookContentType {
    PaymentDetails,
    RefundDetails,
    #[serde(other)]
    Unknown,
}

const PEACHPAYMENTS_V2_PAYMENT_CONTENT_TYPE: PeachpaymentsV2WebhookContentType =
    PeachpaymentsV2WebhookContentType::PaymentDetails;
const PEACHPAYMENTS_V2_REFUND_CONTENT_TYPE: PeachpaymentsV2WebhookContentType =
    PeachpaymentsV2WebhookContentType::RefundDetails;

/// The OpenAPI `OutgoingWebhook` envelope. `content.object` remains untyped so
/// an unknown or out-of-scope event can be classified without decoding its payload
/// as a payment or refund. Serde ignores additional envelope/content properties.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PeachpaymentsV2WebhookBody {
    pub merchant_id: String,
    pub event_id: String,
    pub event_type: PeachpaymentsV2WebhookEventType,
    #[serde(default)]
    pub timestamp: Option<String>,
    /// Documented processing-account metadata; retained for resource inspection only,
    /// never for connector credential or profile selection.
    #[serde(default)]
    pub processor_merchant_id: Option<String>,
    pub content: PeachpaymentsV2WebhookContent,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PeachpaymentsV2WebhookContent {
    #[serde(rename = "type")]
    pub content_type: PeachpaymentsV2WebhookContentType,
    pub object: serde_json::Value,
}

/// Reference-only DTOs deliberately avoid requiring unrelated full-response fields
/// during the stateless ParseEvent phase.
#[derive(Debug, Deserialize)]
struct PeachpaymentsV2PaymentWebhookReference {
    payment_id: String,
    /// Optional caller reference echoed by Peach on the nested PaymentsResponse.
    #[serde(default)]
    merchant_order_reference_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PeachpaymentsV2RefundWebhookReference {
    refund_id: String,
    payment_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PeachpaymentsV2WebhookResourceClass {
    Payment,
    Refund,
}

/// Decode only the tolerant envelope, preserving raw resource data for the
/// selected reference or response parser.
pub fn get_webhook_object_from_body(
    body: &[u8],
) -> Result<PeachpaymentsV2WebhookBody, error_stack::Report<WebhookError>> {
    body.parse_struct("PeachpaymentsV2WebhookBody")
        .change_context(WebhookError::WebhookBodyDecodingFailed)
        .attach_printable("Failed to decode the PeachpaymentsV2 OutgoingWebhook envelope")
}

/// Map only the OpenAPI event names in connector scope. The event classifies the
/// notification; it never supplies or overrides the nested object's status.
pub fn map_webhook_event_type(event_type: &PeachpaymentsV2WebhookEventType) -> EventType {
    match event_type {
        PeachpaymentsV2WebhookEventType::PaymentSucceeded => EventType::PaymentIntentSuccess,
        PeachpaymentsV2WebhookEventType::PaymentFailed => EventType::PaymentIntentFailure,
        PeachpaymentsV2WebhookEventType::PaymentProcessing => EventType::PaymentIntentProcessing,
        PeachpaymentsV2WebhookEventType::PaymentCancelled
        | PeachpaymentsV2WebhookEventType::PaymentCancelledPostCapture => {
            EventType::PaymentIntentCancelled
        }
        PeachpaymentsV2WebhookEventType::PaymentAuthorized => {
            EventType::PaymentIntentAuthorizationSuccess
        }
        PeachpaymentsV2WebhookEventType::PaymentPartiallyAuthorized => {
            EventType::PaymentIntentPartiallyFunded
        }
        PeachpaymentsV2WebhookEventType::PaymentCaptured => EventType::PaymentIntentCaptureSuccess,
        PeachpaymentsV2WebhookEventType::PaymentExpired => EventType::PaymentIntentExpired,
        PeachpaymentsV2WebhookEventType::ActionRequired => EventType::PaymentActionRequired,
        PeachpaymentsV2WebhookEventType::RefundSucceeded => EventType::RefundSuccess,
        PeachpaymentsV2WebhookEventType::RefundFailed => EventType::RefundFailure,
        PeachpaymentsV2WebhookEventType::RefundReview => EventType::RefundReview,
        PeachpaymentsV2WebhookEventType::Unknown => EventType::IncomingWebhookEventUnspecified,
    }
}

/// Classify only supported resource envelopes; a known event name on another
/// content class remains out of scope.
pub fn map_webhook_envelope_event_type(body: &PeachpaymentsV2WebhookBody) -> EventType {
    if body.content.content_type != PEACHPAYMENTS_V2_PAYMENT_CONTENT_TYPE
        && body.content.content_type != PEACHPAYMENTS_V2_REFUND_CONTENT_TYPE
    {
        return EventType::IncomingWebhookEventUnspecified;
    }
    map_webhook_event_type(&body.event_type)
}

fn webhook_resource_class(
    event_type: &PeachpaymentsV2WebhookEventType,
) -> Option<PeachpaymentsV2WebhookResourceClass> {
    match map_webhook_event_type(event_type) {
        EventType::PaymentIntentSuccess
        | EventType::PaymentIntentFailure
        | EventType::PaymentIntentProcessing
        | EventType::PaymentIntentCancelled
        | EventType::PaymentIntentAuthorizationSuccess
        | EventType::PaymentIntentPartiallyFunded
        | EventType::PaymentIntentCaptureSuccess
        | EventType::PaymentIntentExpired
        | EventType::PaymentActionRequired => Some(PeachpaymentsV2WebhookResourceClass::Payment),
        EventType::RefundSuccess | EventType::RefundFailure | EventType::RefundReview => {
            Some(PeachpaymentsV2WebhookResourceClass::Refund)
        }
        _ => None,
    }
}

fn required_webhook_id(
    field_name: &'static str,
    value: &str,
) -> Result<String, error_stack::Report<WebhookError>> {
    if value.trim().is_empty() {
        Err(
            error_stack::report!(WebhookError::WebhookReferenceIdNotFound).attach_printable(
                format!("PeachpaymentsV2 webhook contains a blank required {field_name}"),
            ),
        )
    } else {
        Ok(value.to_string())
    }
}

/// Extract only the provider resource IDs needed by stateless ParseEvent routing.
/// Unknown and out-of-scope events return no reference without inspecting their object.
pub fn get_webhook_reference(
    body: &PeachpaymentsV2WebhookBody,
) -> Result<Option<WebhookResourceReference>, error_stack::Report<WebhookError>> {
    if map_webhook_envelope_event_type(body) == EventType::IncomingWebhookEventUnspecified {
        return Ok(None);
    }
    match webhook_resource_class(&body.event_type) {
        None => Ok(None),
        Some(PeachpaymentsV2WebhookResourceClass::Payment) => {
            if body.content.content_type != PEACHPAYMENTS_V2_PAYMENT_CONTENT_TYPE {
                return Err(
                    error_stack::report!(WebhookError::WebhookReferenceIdNotFound)
                        .attach_printable(
                            "PeachpaymentsV2 payment event must carry content.type payment_details",
                        ),
                );
            }
            let payment: PeachpaymentsV2PaymentWebhookReference =
                serde_json::from_value(body.content.object.clone())
                    .change_context(WebhookError::WebhookReferenceIdNotFound)
                    .attach_printable(
                        "Failed to extract payment_id and optional merchant_order_reference_id from the PeachpaymentsV2 payment webhook object",
                    )?;
            Ok(Some(WebhookResourceReference::Payment(
                PaymentWebhookReference {
                    connector_transaction_id: Some(required_webhook_id(
                        "content.object.payment_id",
                        &payment.payment_id,
                    )?),
                    // Missing/null stays None; a returned string remains verbatim.
                    merchant_transaction_id: payment.merchant_order_reference_id,
                    connector_preprocessing_id: None,
                },
            )))
        }
        Some(PeachpaymentsV2WebhookResourceClass::Refund) => {
            if body.content.content_type != PEACHPAYMENTS_V2_REFUND_CONTENT_TYPE {
                return Err(
                    error_stack::report!(WebhookError::WebhookReferenceIdNotFound)
                        .attach_printable(
                            "PeachpaymentsV2 refund event must carry content.type refund_details",
                        ),
                );
            }
            let refund: PeachpaymentsV2RefundWebhookReference =
                serde_json::from_value(body.content.object.clone())
                    .change_context(WebhookError::WebhookReferenceIdNotFound)
                    .attach_printable(
                        "Failed to extract refund_id and payment_id from the PeachpaymentsV2 refund webhook object",
                    )?;
            Ok(Some(WebhookResourceReference::Refund(
                RefundWebhookReference {
                    connector_refund_id: Some(required_webhook_id(
                        "content.object.refund_id",
                        &refund.refund_id,
                    )?),
                    merchant_refund_id: None,
                    connector_transaction_id: Some(required_webhook_id(
                        "content.object.payment_id",
                        &refund.payment_id,
                    )?),
                    merchant_transaction_id: None,
                },
            )))
        }
    }
}

fn parse_webhook_payment_response(
    body: &PeachpaymentsV2WebhookBody,
) -> Result<PeachpaymentsV2PaymentsResponse, error_stack::Report<WebhookError>> {
    if webhook_resource_class(&body.event_type)
        != Some(PeachpaymentsV2WebhookResourceClass::Payment)
    {
        return Err(error_stack::report!(WebhookError::WebhookEventTypeNotFound)
            .attach_printable("PeachpaymentsV2 event is not an in-scope payment event"));
    }
    if body.content.content_type != PEACHPAYMENTS_V2_PAYMENT_CONTENT_TYPE {
        return Err(
            error_stack::report!(WebhookError::WebhookResourceObjectNotFound).attach_printable(
                "PeachpaymentsV2 payment event must carry content.type payment_details",
            ),
        );
    }
    serde_json::from_value(body.content.object.clone())
        .change_context(WebhookError::WebhookBodyDecodingFailed)
        .attach_printable("Failed to decode the PeachpaymentsV2 PaymentsResponse webhook object")
}

fn parse_webhook_refund_response(
    body: &PeachpaymentsV2WebhookBody,
) -> Result<PeachpaymentsV2RefundResponse, error_stack::Report<WebhookError>> {
    if webhook_resource_class(&body.event_type) != Some(PeachpaymentsV2WebhookResourceClass::Refund)
    {
        return Err(error_stack::report!(WebhookError::WebhookEventTypeNotFound)
            .attach_printable("PeachpaymentsV2 event is not an in-scope refund event"));
    }
    if body.content.content_type != PEACHPAYMENTS_V2_REFUND_CONTENT_TYPE {
        return Err(
            error_stack::report!(WebhookError::WebhookResourceObjectNotFound).attach_printable(
                "PeachpaymentsV2 refund event must carry content.type refund_details",
            ),
        );
    }
    serde_json::from_value(body.content.object.clone())
        .change_context(WebhookError::WebhookBodyDecodingFailed)
        .attach_printable("Failed to decode the PeachpaymentsV2 RefundResponse webhook object")
}

fn payment_webhook_error_details(
    response: &PeachpaymentsV2PaymentsResponse,
) -> (Option<String>, Option<String>) {
    let code = response
        .error_code
        .clone()
        .or_else(|| response.unified_code.clone())
        .or_else(|| response.issuer_error_code.clone());
    let message = response
        .error_message
        .clone()
        .or_else(|| response.unified_message.clone())
        .or_else(|| response.issuer_error_message.clone());
    (code, message)
}

/// Preserve the original wire status rather than reserializing a typed enum,
/// whose forward-compatible unknown variant would erase the source token.
fn raw_webhook_status_code(
    body: &PeachpaymentsV2WebhookBody,
) -> Result<String, error_stack::Report<WebhookError>> {
    body.content
        .object
        .get("status")
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| {
            error_stack::report!(WebhookError::WebhookBodyDecodingFailed).attach_printable(
                "PeachpaymentsV2 webhook content.object.status must be a JSON string",
            )
        })
}

/// Build a payment HandleEvent response exclusively from the matching full
/// `PaymentsResponse` object. Event names never force a payment outcome.
pub fn build_webhook_payment_response(
    body: &PeachpaymentsV2WebhookBody,
    raw_body: &[u8],
) -> Result<WebhookDetailsResponse, error_stack::Report<WebhookError>> {
    let payment = parse_webhook_payment_response(body)?;
    let payment_id = required_webhook_id("content.object.payment_id", &payment.payment_id)?;
    let status: AttemptStatus = payment.status.into();
    let raw_status = raw_webhook_status_code(body)?;
    let amount = crate::utils::webhook_amount_to_money(
        MinorUnitForConnector.convert_back(payment.amount, payment.currency),
        payment.currency,
    )?;
    let captured_money = payment
        .amount_received
        .map(|amount| {
            crate::utils::webhook_amount_to_money(
                MinorUnitForConnector.convert_back(amount, payment.currency),
                payment.currency,
            )
        })
        .transpose()?;
    let (error_code, error_message) = payment_webhook_error_details(&payment);

    Ok(WebhookDetailsResponse {
        raw_connector_status: Some(RawConnectorStatus {
            code: Some(raw_status),
            message: error_message.clone(),
            reason: None,
        }),
        amount: Some(amount),
        resource_id: Some(ResponseId::ConnectorTransactionId(payment_id)),
        status,
        connector_response_reference_id: None,
        connector_request_reference_id: payment.merchant_order_reference_id,
        mandate_reference: None,
        error_code,
        error_message: error_message.clone(),
        error_reason: error_message,
        // Diagnostics use lossy text only after verification consumed the exact raw bytes.
        raw_connector_response: Some(String::from_utf8_lossy(raw_body).into_owned()),
        status_code: 200,
        response_headers: None,
        captured_money,
        network_txn_id: None,
        payment_method_update: None,
        sender_payment_instrument_id: None,
        connector_returned_payment_method_details: None,
    })
}

/// Build a refund HandleEvent response exclusively from the matching full
/// `RefundResponse` object. Parent payment correlation is exposed by
/// `get_webhook_reference`; it is not repurposed as a merchant reference here.
pub fn build_webhook_refund_response(
    body: &PeachpaymentsV2WebhookBody,
    raw_body: &[u8],
) -> Result<RefundWebhookDetailsResponse, error_stack::Report<WebhookError>> {
    let refund = parse_webhook_refund_response(body)?;
    let refund_id = required_webhook_id("content.object.refund_id", &refund.refund_id)?;
    required_webhook_id("content.object.payment_id", &refund.payment_id)?;
    let status: RefundStatus = refund.status.into();
    let raw_status = raw_webhook_status_code(body)?;
    let (error_code, error_message) = refund_error_details(&refund);

    Ok(RefundWebhookDetailsResponse {
        raw_connector_status: Some(RawConnectorStatus {
            code: Some(raw_status),
            message: error_message.clone(),
            reason: None,
        }),
        connector_refund_id: Some(refund_id),
        merchant_transaction_id: None,
        status,
        connector_response_reference_id: None,
        error_code,
        error_message,
        raw_connector_response: Some(String::from_utf8_lossy(raw_body).into_owned()),
        status_code: 200,
        response_headers: None,
    })
}

/// Structurally valid synthetic probe payload for the V2 payment webhook path.
/// Authentication travels in headers; this body intentionally has no signature field.
pub const PEACHPAYMENTS_V2_SAMPLE_PAYMENT_WEBHOOK: &[u8] = br#"{
  "merchant_id": "probe_merchant",
  "event_id": "evt_peachpayments_v2_probe_001",
  "event_type": "payment_succeeded",
  "timestamp": "2026-01-01T00:00:00Z",
  "processor_merchant_id": "processor_probe_merchant",
  "content": {
    "type": "payment_details",
    "object": {
      "payment_id": "pay_peachpayments_v2_probe_001",
      "merchant_order_reference_id": "probe_txn_001",
      "merchant_id": "probe_merchant",
      "status": "succeeded",
      "amount": 6000,
      "net_amount": 6000,
      "amount_capturable": 0,
      "amount_received": 6000,
      "processor_merchant_id": "processor_probe_merchant",
      "currency": "ZAR",
      "payment_method": "card",
      "attempt_count": 1
    }
  }
}"#;
