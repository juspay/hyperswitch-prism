use super::*;

pub fn get_error_code(response_code: Option<&responses::PeachpaymentsResponseCode>) -> String {
    match response_code {
        Some(responses::PeachpaymentsResponseCode::Text(code)) => code.clone(),
        Some(responses::PeachpaymentsResponseCode::Structured { value, .. }) => value.clone(),
        None => consts::NO_ERROR_CODE.to_string(),
    }
}

pub fn get_error_message(response_code: Option<&responses::PeachpaymentsResponseCode>) -> String {
    match response_code {
        Some(responses::PeachpaymentsResponseCode::Text(msg)) => msg.clone(),
        Some(responses::PeachpaymentsResponseCode::Structured { description, .. }) => {
            description.clone()
        }
        None => consts::NO_ERROR_CODE.to_string(),
    }
}

pub(super) fn get_webhook_response(
    response: responses::PeachpaymentsIncomingWebhook,
    status_code: u16,
) -> CustomResult<(AttemptStatus, Result<PaymentsResponseData, ErrorResponse>), ConnectorError> {
    let transaction =
        response
            .transaction
            .ok_or(crate::utils::response_handling_fail_for_connector(
                status_code,
                "peachpayments",
            ))?;

    let status: AttemptStatus = transaction.transaction_result.clone().into();

    let response_data = if status == AttemptStatus::Failure {
        Err(ErrorResponse {
            code: get_error_code(transaction.response_code.as_ref()),
            message: transaction
                .error_message
                .clone()
                .unwrap_or_else(|| get_error_message(transaction.response_code.as_ref())),
            reason: transaction.error_message.clone(),
            status_code,
            attempt_status: Some(FlowStatus::Payment(status)),
            connector_transaction_id: Some(transaction.transaction_id.clone()),
            network_decline_code: None,
            network_advice_code: None,
            network_error_message: None,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        })
    } else {
        Ok(PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(transaction.transaction_id.clone()),
            redirection_data: None,
            mandate_reference: None,
            connector_metadata: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: Some(transaction.reference_id.clone()),
            incremental_authorization_allowed: None,
            status_code,
            splits: None,
            payment_account_reference: None,
        })
    };

    Ok((status, response_data))
}

/// Determines routing fields based on whether the route ID is a UUID or a route name.
/// Peach Payments API accepts either:
/// - `routingReference.merchantPaymentMethodRouteId` (UUID format, hyphenated or simple)
/// - `routing.route` (route name string)
///
/// Uses `uuid::Uuid::parse_str` to accept any format supported by the `uuid` crate
/// (hyphenated, simple 32-char, mixed case, urn-prefixed), falling back to the route-name
/// field for anything that is not a valid UUID.
pub(super) fn build_routing_fields(
    route_id: Secret<String>,
) -> (
    Option<requests::PeachpaymentsRoutingReference>,
    Option<requests::PeachpaymentsRouting>,
) {
    if uuid::Uuid::parse_str(route_id.peek()).is_ok() {
        (
            Some(requests::PeachpaymentsRoutingReference {
                merchant_payment_method_route_id: route_id,
            }),
            None,
        )
    } else {
        (
            None,
            Some(requests::PeachpaymentsRouting { route: route_id }),
        )
    }
}
