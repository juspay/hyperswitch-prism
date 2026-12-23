use super::*;

impl TryFrom<ResponseRouterData<GivepaymentsRefundResponseData, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;
    fn try_from(
        item: ResponseRouterData<GivepaymentsRefundResponseData, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;

        let refund_status = response.processing_state.clone().into();

        if utils::is_refund_failure(refund_status) {
            let error_response = Err(ErrorResponse {
                status_code: http_code,
                code: consts::NO_ERROR_CODE.to_string(),
                message: consts::NO_ERROR_MESSAGE.to_string(),
                reason: None,
                attempt_status: Some(FlowStatus::Refund(refund_status)),
                connector_transaction_id: None,
                network_advice_code: None,
                network_decline_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            });

            Ok(Self {
                response: error_response,
                ..router_data
            })
        } else {
            Ok(Self {
                response: Ok(RefundsResponseData {
                    connector_refund_id: response.id,
                    refund_status,
                    status_code: http_code,
                    acquirer_reference_number: None,
                }),
                ..router_data
            })
        }
    }
}
