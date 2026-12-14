use super::*;

impl TryFrom<ResponseRouterData<responses::BarclaycardRsyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<responses::BarclaycardRsyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = match item
            .response
            .application_information
            .and_then(|app_info| app_info.status)
        {
            Some(status) => {
                let error_reason = item
                    .response
                    .error_information
                    .as_ref()
                    .and_then(|error_info| error_info.reason.clone());

                let refund_status = map_barclaycard_refund_status(status.clone(), error_reason);

                if utils::is_refund_failure(refund_status) {
                    if status == responses::BarclaycardRefundStatus::Voided {
                        Err(get_error_response(
                            &Some(responses::BarclaycardErrorInformation {
                                message: Some("Refund voided".to_string()),
                                reason: Some("REFUND_VOIDED".to_string()),
                                details: None,
                            }),
                            &None,
                            &None,
                            None,
                            item.http_code,
                            item.response.id.clone(),
                        ))
                    } else {
                        Err(get_error_response(
                            &item.response.error_information,
                            &None,
                            &None,
                            None,
                            item.http_code,
                            item.response.id.clone(),
                        ))
                    }
                } else {
                    Ok(RefundsResponseData {
                        connector_refund_id: item.response.id,
                        refund_status,
                        status_code: item.http_code,
                        acquirer_reference_number: None,
                    })
                }
            }
            None => Ok(RefundsResponseData {
                connector_refund_id: item.response.id.clone(),
                refund_status: match item.router_data.response {
                    Ok(ref response) => response.refund_status,
                    Err(_) => common_enums::RefundStatus::Pending,
                },
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
        };

        Ok(Self {
            response,
            ..item.router_data
        })
    }
}
