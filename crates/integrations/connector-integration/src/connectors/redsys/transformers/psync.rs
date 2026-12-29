use super::*;

impl TryFrom<ResponseRouterData<responses::RedsysSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = ResponseError;

    fn try_from(
        item: ResponseRouterData<responses::RedsysSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let message_data = item
            .response
            .body
            .consultaoperacionesresponse
            .consultaoperacionesreturn
            .messages
            .version
            .message;

        let (status, response) = match (message_data.response, message_data.errormsg) {
            (Some(responses), None) => {
                if let Some(latest_response) = find_latest_response(responses) {
                    if let Some(ds_response) = latest_response.ds_response {
                        let attempt_status = get_redsys_attempt_status(
                            ds_response.clone(),
                            item.router_data.request.capture_method,
                            false,
                            item.http_code,
                        )?;
                        let payment_response = Ok(PaymentsResponseData::TransactionResponse {
                            resource_id: ResponseId::ConnectorTransactionId(
                                latest_response.ds_order.clone(),
                            ),
                            redirection_data: None,
                            mandate_reference: None,
                            connector_metadata: None,
                            network_txn_id: None,
                            network_txn_link_id: None,
                            connector_response_reference_id: Some(latest_response.ds_order.clone()),
                            incremental_authorization_allowed: None,
                            status_code: item.http_code,
                            splits: None,
                            payment_account_reference: None,
                        });
                        (attempt_status, payment_response)
                    } else {
                        // No ds_response - check Ds_State for status mapping
                        let status = match latest_response.ds_state {
                            Some(responses::DsState::A) => {
                                // Authenticating - customer needs to complete 3DS
                                common_enums::AttemptStatus::AuthenticationPending
                            }
                            Some(responses::DsState::P) => common_enums::AttemptStatus::Pending, // Authorizing - payment in progress
                            Some(responses::DsState::S) => common_enums::AttemptStatus::Pending, // Requested - initial state
                            Some(responses::DsState::F) => {
                                // Completed - check capture method for final status
                                match item.router_data.request.capture_method {
                                    Some(enums::CaptureMethod::Automatic) | None => {
                                        common_enums::AttemptStatus::Charged
                                    }
                                    Some(enums::CaptureMethod::Manual) => {
                                        common_enums::AttemptStatus::Authorized
                                    }
                                    _ => common_enums::AttemptStatus::Pending,
                                }
                            }
                            _ => item.router_data.resource_common_data.status, // Fallback to existing status if Ds_State is unknown/missing
                        };

                        let payment_response = Ok(PaymentsResponseData::TransactionResponse {
                            resource_id: ResponseId::ConnectorTransactionId(
                                latest_response.ds_order.clone(),
                            ),
                            redirection_data: None,
                            mandate_reference: None,
                            connector_metadata: None,
                            network_txn_id: None,
                            network_txn_link_id: None,
                            connector_response_reference_id: Some(latest_response.ds_order.clone()),
                            incremental_authorization_allowed: None,
                            status_code: item.http_code,
                            splits: None,
                            payment_account_reference: None,
                        });
                        (status, payment_response)
                    }
                } else {
                    // NEW: No valid responses found
                    let error_response = Err(domain_types::router_data::ErrorResponse {
                        code: "NO_VALID_RESPONSES".to_string(),
                        message: "No valid responses found in Monitor query".to_string(),
                        reason: Some(
                            "Monitor query returned no responses with valid date/hour".to_string(),
                        ),
                        status_code: item.http_code,
                        attempt_status: None,
                        connector_transaction_id: None,
                        network_decline_code: None,
                        network_advice_code: None,
                        network_error_message: None,
                        typed_connector_response: None,
                        raw_connector_response: None,
                        raw_connector_request: None,
                        typed_connector_request: None,
                    });
                    (item.router_data.resource_common_data.status, error_response)
                }
            }
            (None, Some(errormsg)) => {
                let error_code = errormsg.ds_errorcode.clone();
                let response = Err(domain_types::router_data::ErrorResponse {
                    code: error_code.clone(),
                    message: error_code.clone(),
                    reason: Some(error_code),
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: None,
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                });
                (item.router_data.resource_common_data.status, response)
            }
            (Some(_), Some(_)) | (None, None) => Err(utils::response_handling_fail_for_connector(
                item.http_code,
                "redsys",
            ))?,
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            response,
            ..item.router_data
        })
    }
}
