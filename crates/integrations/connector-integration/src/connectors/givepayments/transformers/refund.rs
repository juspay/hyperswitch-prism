use super::*;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct GivepaymentsRefundRequestData {
    payment: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    amount: Option<MinorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    external_reference: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    metadata: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    notify_customer: Option<bool>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        GivepaymentsRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for GivepaymentsRefundRequestData
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: GivepaymentsRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            payment: item.router_data.request.connector_transaction_id.clone(),
            amount: Some(item.router_data.request.refund_money.amount()),
            reason: item.router_data.request.reason.clone(),
            description: item.router_data.request.reason,
            external_reference: Some(item.router_data.request.refund_id.clone()),
            metadata: None,
            notify_customer: None,
        })
    }
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Givepayments<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Givepayments),
    flow: Refund,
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
        request: RefundsData,
        response: GivepaymentsRefundResponseData,
        source: |_resource_common_data, _request, response, _http_status_code| {
            Ok(response.processing_state.clone())
        },
    },
}

impl TryFrom<ResponseRouterData<GivepaymentsRefundResponseData, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<GivepaymentsRefundResponseData, Self>,
    ) -> Result<Self, Self::Error> {
        let refund_status = item.response.processing_state.into();

        if utils::is_refund_failure(refund_status) {
            let error_response = Err(ErrorResponse {
                status_code: item.http_code,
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
                ..item.router_data
            })
        } else {
            Ok(Self {
                response: Ok(RefundsResponseData {
                    connector_refund_id: item.response.id,
                    refund_status,
                    status_code: item.http_code,
                    acquirer_reference_number: None,
                }),
                ..item.router_data
            })
        }
    }
}
