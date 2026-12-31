use domain_types::connector_flow::PSync;

use super::*;

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Givepayments<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Givepayments),
    flow: PSync,
    source: GivepaymentsPaymentProcessingState,
    mapping: |_status| {
        GivepaymentsPaymentProcessingState::Created => non_terminal(Pending),
        GivepaymentsPaymentProcessingState::Failed => failure(Failure),
        GivepaymentsPaymentProcessingState::Voided => success(Voided),
        GivepaymentsPaymentProcessingState::Declined => failure(Failure),
        GivepaymentsPaymentProcessingState::Authorized => non_terminal(Pending),
        GivepaymentsPaymentProcessingState::Captured => success(Charged),
        GivepaymentsPaymentProcessingState::Settled => success(Charged),
    },
    runtime: {
        request: PaymentsSyncData,
        response: GivepaymentsPaymentResponseData,
        source: |_resource_common_data, _request, response, _http_status_code| {
            Ok(response.processing_state.clone())
        },
    },
}

impl<F> TryFrom<ResponseRouterData<GivepaymentsPaymentResponseData, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;
    fn try_from(
        item: ResponseRouterData<GivepaymentsPaymentResponseData, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;

        let status = response.processing_state.clone().into();

        if is_payment_failure(status) {
            let error_response = ErrorResponse {
                code: consts::NO_ERROR_CODE.to_string(),
                message: consts::NO_ERROR_MESSAGE.to_string(),
                reason: None,
                status_code: http_code,
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: Some(response.id),
                network_advice_code: None,
                network_decline_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            };

            Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    ..router_data.resource_common_data
                },
                response: Err(error_response),
                ..router_data
            })
        } else {
            Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    ..router_data.resource_common_data
                },
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(response.id.clone()),
                    redirection_data: None,
                    mandate_reference: None,
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: Some(response.id.clone()),
                    incremental_authorization_allowed: None,
                    status_code: http_code,
                    splits: None,
                    payment_account_reference: None,
                }),
                ..router_data
            })
        }
    }
}
