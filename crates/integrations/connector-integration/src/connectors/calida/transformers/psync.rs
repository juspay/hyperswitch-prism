use super::*;
use domain_types::connector_flow::PSync;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalidaSyncResponse {
    pub id: Option<i64>,
    pub order_id: String,
    pub status: CalidaPaymentStatus,
    pub amount: FloatMajorUnit,
    pub currency: enums::Currency,
}

impl<F> TryFrom<ResponseRouterData<CalidaSyncResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<CalidaSyncResponse, Self>) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;
        let status = AttemptStatus::from(response.status);
        let response = if status == AttemptStatus::Failure {
            Err(ErrorResponse {
                code: NO_ERROR_CODE.to_string(),
                message: NO_ERROR_MESSAGE.to_string(),
                reason: Some(NO_ERROR_MESSAGE.to_string()),
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: Some(response.order_id.clone()),
                status_code: http_code,
                network_advice_code: None,
                network_decline_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        } else {
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(response.order_id.clone()),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: None,
                incremental_authorization_allowed: None,
                status_code: http_code,
                splits: None,
                payment_account_reference: None,
            })
        };
        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Calida<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Calida),
    flow: PSync,
    source: CalidaPaymentStatus,
    mapping: |status| {
        CalidaPaymentStatus::Completed => success(Charged),
        CalidaPaymentStatus::Failed => failure(Failure),
        CalidaPaymentStatus::Pending
        | CalidaPaymentStatus::PaymentInitiated => non_terminal(AuthenticationPending),
        CalidaPaymentStatus::ManualProcessing => non_terminal(Pending),
    },
    runtime: {
        request: PaymentsSyncData,
        response: CalidaSyncResponse,
        source: |_common_data, _request, response, _http_status_code| Ok(response.status),
    },
}
