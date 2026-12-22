use super::*;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WellsfargoRefundStatus {
    Succeeded,
    Transmitted,
    Failed,
    Pending,
    Voided,
    Cancelled,
}

impl From<WellsfargoRefundStatus> for RefundStatus {
    fn from(item: WellsfargoRefundStatus) -> Self {
        match item {
            WellsfargoRefundStatus::Succeeded | WellsfargoRefundStatus::Transmitted => {
                Self::Success
            }
            WellsfargoRefundStatus::Cancelled
            | WellsfargoRefundStatus::Failed
            | WellsfargoRefundStatus::Voided => Self::Failure,
            WellsfargoRefundStatus::Pending => Self::Pending,
        }
    }
}

// Response structure for TSS (Transaction Search Service) endpoint
// Used for RSync (Refund Sync) to query transaction status
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WellsfargoRSyncResponse {
    pub id: String,
    pub application_information: Option<RSyncApplicationInformation>,
    pub error_information: Option<WellsfargoErrorInformation>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RSyncApplicationInformation {
    pub status: Option<WellsfargoRefundStatus>,
}

// RESPONSE CONVERSIONS - RSYNC (REFUND SYNC)

impl TryFrom<ResponseRouterData<WellsfargoRSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<WellsfargoRSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;

        // Extract status from application_information (TSS endpoint structure)
        let response_data = match response
            .application_information
            .as_ref()
            .and_then(|app_info| app_info.status.clone())
        {
            Some(refund_status) => {
                let status: RefundStatus = refund_status.clone().into();

                // Check if this is a failure status
                if matches!(status, RefundStatus::Failure) {
                    // Special handling for VOIDED status
                    if refund_status == WellsfargoRefundStatus::Voided {
                        Err(ErrorResponse {
                            code: consts::REFUND_VOIDED.to_string(),
                            message: consts::REFUND_VOIDED.to_string(),
                            reason: Some(consts::REFUND_VOIDED.to_string()),
                            status_code: item.http_code,
                            attempt_status: None,
                            connector_transaction_id: Some(response.id.clone()),
                            network_decline_code: None,
                            network_advice_code: None,
                            network_error_message: None,
                            typed_connector_response: None,
                            raw_connector_response: None,
                            raw_connector_request: None,
                            typed_connector_request: None,
                        })
                    } else {
                        // Other failure cases
                        Err(ErrorResponse {
                            code: response
                                .error_information
                                .as_ref()
                                .and_then(|info| info.reason.clone())
                                .unwrap_or_else(|| consts::NO_ERROR_CODE.to_string()),
                            message: response
                                .error_information
                                .as_ref()
                                .and_then(|info| info.message.clone())
                                .unwrap_or_else(|| consts::NO_ERROR_MESSAGE.to_string()),
                            reason: response
                                .error_information
                                .as_ref()
                                .and_then(|info| info.message.clone()),
                            status_code: item.http_code,
                            attempt_status: None,
                            connector_transaction_id: Some(response.id.clone()),
                            network_decline_code: None,
                            network_advice_code: None,
                            network_error_message: None,
                            typed_connector_response: None,
                            raw_connector_response: None,
                            raw_connector_request: None,
                            typed_connector_request: None,
                        })
                    }
                } else {
                    // Success or pending status
                    Ok(RefundsResponseData {
                        connector_refund_id: response.id.clone(),
                        refund_status: status,
                        status_code: item.http_code,
                        acquirer_reference_number: None,
                    })
                }
            }
            None => {
                // No status found - check for error information
                if let Some(error_info) = &response.error_information {
                    Err(ErrorResponse {
                        code: error_info
                            .reason
                            .clone()
                            .unwrap_or_else(|| consts::NO_ERROR_CODE.to_string()),
                        message: error_info
                            .message
                            .clone()
                            .unwrap_or_else(|| consts::NO_ERROR_MESSAGE.to_string()),
                        reason: error_info.message.clone(),
                        status_code: item.http_code,
                        attempt_status: None,
                        connector_transaction_id: Some(response.id.clone()),
                        network_decline_code: None,
                        network_advice_code: None,
                        network_error_message: None,
                        typed_connector_response: None,
                        raw_connector_response: None,
                        raw_connector_request: None,
                        typed_connector_request: None,
                    })
                } else {
                    // No status and no error - return unknown status error
                    Err(ErrorResponse {
                        code: consts::NO_ERROR_CODE.to_string(),
                        message: "Unable to determine refund status".to_string(),
                        reason: Some(consts::NO_ERROR_MESSAGE.to_string()),
                        status_code: item.http_code,
                        attempt_status: None,
                        connector_transaction_id: Some(response.id.clone()),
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
        };

        Ok(Self {
            response: response_data,
            resource_common_data: RefundFlowData {
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
