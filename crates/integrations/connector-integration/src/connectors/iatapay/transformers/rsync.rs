use super::*;

// Type alias for RSync response (same structure as Refund response)
pub type IatapayRefundSyncResponse = IatapayRefundResponse;

// ===== REFUND SYNC RESPONSE TRANSFORMER =====
domain_types::impl_refund_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: crate::connectors::iatapay::Iatapay<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Iatapay),
    flow: RSync,
    source: IatapayRefundStatus,
    mapping: |status| {
        IatapayRefundStatus::Created
        | IatapayRefundStatus::Locked
        | IatapayRefundStatus::Initiated
        | IatapayRefundStatus::Authorized => non_terminal(Pending),
        IatapayRefundStatus::Settled | IatapayRefundStatus::Cleared => success(Success),
        IatapayRefundStatus::Failed => failure(Failure),
    },
    runtime: {
        request: RefundSyncData,
        response: IatapayRefundSyncResponse,
        source: |_, _, response, _| Ok(response.status.clone()),
    },
}

impl TryFrom<ResponseRouterData<IatapayRefundSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<IatapayRefundSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let mut router_data = item.router_data;
        let response = item.response;

        // Map status using the same logic as Refund
        let refund_status = RefundStatus::from(response.status.clone());

        // Check if refund failed and return error response
        router_data.response = if refund_status == RefundStatus::Failure {
            Err(ErrorResponse {
                status_code: item.http_code,
                code: response
                    .failure_code
                    .unwrap_or_else(|| "REFUND_FAILED".to_string()),
                message: response
                    .failure_details
                    .clone()
                    .unwrap_or_else(|| "Refund failed".to_string()),
                reason: response.failure_details,
                attempt_status: None,
                connector_transaction_id: Some(response.iata_refund_id.clone()),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        } else {
            Ok(RefundsResponseData {
                connector_refund_id: response.iata_refund_id.clone(),
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            })
        };

        Ok(router_data)
    }
}
