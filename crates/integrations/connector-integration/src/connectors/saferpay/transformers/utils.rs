use super::*;

pub(super) fn context() -> IntegrationErrorContext {
    IntegrationErrorContext {
        additional_context: Some("while building a Saferpay Transaction API request".to_string()),
        suggested_action: Some(
            "Check the required Saferpay fields and the connector flow configuration".to_string(),
        ),
        doc_url: Some(SAFERPAY_TRANSACTION_DOC_URL.to_string()),
    }
}

pub(super) fn missing_field(field_name: &'static str) -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::MissingRequiredField {
        field_name,
        context: context(),
    })
}

pub(super) fn not_supported(message: String) -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::NotSupported {
        message,
        connector: "saferpay",
        context: context(),
    })
}

pub(super) fn capture_method_not_supported(
    method: CaptureMethod,
) -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::CaptureMethodNotSupported {
        context: IntegrationErrorContext {
            // The framework renders this as "<context> is not implemented", so keep it
            // a noun phrase.
            additional_context: Some(format!(
                "{method} capture on saferpay, whose Transaction interface has no sale \
                 mode — an authorization is always settled by an explicit Capture —"
            )),
            suggested_action: Some(
                "Set capture_method = manual and issue the Capture explicitly".to_string(),
            ),
            doc_url: Some(SAFERPAY_TRANSACTION_DOC_URL.to_string()),
        },
    })
}

/// Saferpay `OrderId` is limited to 80 characters; UCS references can be longer.
pub(super) fn truncate_order_id(reference: &str) -> Option<String> {
    if reference.is_empty() {
        return None;
    }
    Some(reference.chars().take(ORDER_ID_MAX_LEN).collect())
}

fn stable_request_id(
    merchant_request_id: Option<&str>,
    connector_request_reference_id: &str,
) -> String {
    merchant_request_id
        .map(str::trim)
        .filter(|request_id| !request_id.is_empty())
        .unwrap_or(connector_request_reference_id)
        .to_string()
}

pub(super) fn payment_request_id(common: &PaymentFlowData) -> String {
    stable_request_id(
        common.merchant_request_id.as_deref(),
        &common.connector_request_reference_id,
    )
}

pub(super) fn refund_request_id(common: &RefundFlowData) -> String {
    stable_request_id(
        common.merchant_request_id.as_deref(),
        &common.connector_request_reference_id,
    )
}
