use super::*;

impl TryFrom<ResponseRouterData<PeachpaymentsV2RefundResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PeachpaymentsV2RefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let response_integrity_object = RefundResponseIntegrityObject::from(&response);
        let refund_id = required_refund_response_id(
            "refund_id",
            &response_integrity_object.refund_id,
            item.http_code,
        )?;
        let payment_id = required_refund_response_id(
            "payment_id",
            &response_integrity_object.payment_id,
            item.http_code,
        )?;
        let refund_status = RefundStatus::from(response_integrity_object.status);
        let (error_code, error_message) = refund_error_details(&response);
        let connector_metadata = serde_json::to_value(&response_integrity_object).change_context(
            crate::utils::response_handling_fail(
                item.http_code,
                "peachpayments_v2: failed to serialize RSync refund response metadata",
            ),
        )?;
        let typed_connector_response = crate::connectors::macros::serialize_typed_connector_payload(
            &response,
            "typed_connector_response",
        );

        // RSync compares the lookup IDs to the current response. Peach returns
        // both IDs, so never substitute stale source-request values here.
        let integrity_object = Some(RefundSyncIntegrityObject {
            connector_transaction_id: payment_id.clone(),
            connector_refund_id: refund_id.clone(),
        });
        let raw_connector_status = Some(RawConnectorStatus {
            code: error_code.clone(),
            message: error_message.clone(),
            reason: None,
        });
        let router_data = item.router_data;

        let response_data = if refund_status == RefundStatus::Failure {
            Err(ErrorResponse {
                status_code: item.http_code,
                code: error_code.unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                message: error_message
                    .clone()
                    .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                reason: error_message,
                attempt_status: Some(FlowStatus::Refund(RefundStatus::Failure)),
                connector_transaction_id: Some(payment_id),
                typed_connector_response,
                ..Default::default()
            })
        } else {
            Ok(RefundsResponseData {
                connector_refund_id: refund_id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            })
        };

        Ok(Self {
            response: response_data,
            request: RefundSyncData {
                integrity_object,
                refund_connector_metadata: Some(Secret::new(connector_metadata)),
                ..router_data.request
            },
            resource_common_data: RefundFlowData {
                status: refund_status,
                raw_connector_status,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}
