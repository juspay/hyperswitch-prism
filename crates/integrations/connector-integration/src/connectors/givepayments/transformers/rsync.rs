use super::*;

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Givepayments<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Givepayments),
    flow: RSync,
    source: GivepaymentsRefundProcessingState,
    mapping: |_status| {
        GivepaymentsRefundProcessingState::Created => non_terminal(Pending),
        GivepaymentsRefundProcessingState::Pending => non_terminal(Pending),
        GivepaymentsRefundProcessingState::Failed => failure(Failure),
        GivepaymentsRefundProcessingState::Declined => failure(Failure),
        GivepaymentsRefundProcessingState::Canceled => failure(Failure),
        GivepaymentsRefundProcessingState::Approved => success(Success),
        GivepaymentsRefundProcessingState::Settled => success(Success),
    },
    runtime: {
        request: RefundSyncData,
        response: GivepaymentsRefundResponseData,
        source: |_resource_common_data, _request, response, _http_status_code| {
            Ok(response.processing_state.clone())
        },
    },
}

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
