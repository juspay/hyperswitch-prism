use super::*;

// RSync

impl TryFrom<ResponseRouterData<responses::RedsysSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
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

        let response = match (message_data.response, message_data.errormsg) {
            (Some(responses), None) => {
                // NEW: Use latest response for consistency (even for RSync)
                if let Some(latest_response) = find_latest_response(responses) {
                    if let Some(ds_response) = latest_response.ds_response {
                        let refund_status =
                            refund_status_from_ds_response(ds_response.clone(), item.http_code)?;
                        Ok(RefundsResponseData {
                            connector_refund_id: latest_response.ds_order,
                            refund_status,
                            status_code: item.http_code,
                            acquirer_reference_number: None,
                        })
                    } else {
                        Ok(RefundsResponseData {
                            connector_refund_id: latest_response.ds_order,
                            refund_status: common_enums::RefundStatus::Pending,
                            status_code: item.http_code,
                            acquirer_reference_number: None,
                        })
                    }
                } else {
                    Err(domain_types::router_data::ErrorResponse {
                        code: "NO_VALID_RESPONSES".to_string(),
                        message: "No valid responses found in Monitor/Transaction query"
                            .to_string(),
                        reason: Some(
                            "Query returned no responses with valid date/hour".to_string(),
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
                    })
                }
            }
            (None, Some(errormsg)) => {
                let error_code = errormsg.ds_errorcode.clone();
                Err(domain_types::router_data::ErrorResponse {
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
                })
            }
            (Some(_), Some(_)) | (None, None) => Err(utils::response_handling_fail_for_connector(
                item.http_code,
                "redsys",
            ))?,
        };

        Ok(Self {
            response,
            ..item.router_data
        })
    }
}
