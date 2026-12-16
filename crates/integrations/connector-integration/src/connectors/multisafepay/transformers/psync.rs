use super::*;

// Type aliases for different flows to avoid duplicate templating structs in macros
pub type MultisafepayPaymentsSyncResponse = MultisafepayPaymentsResponse;

// PSync Response Transformer - Reuses MultisafepayPaymentsResponse structure
impl TryFrom<ResponseRouterData<MultisafepayPaymentsResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<MultisafepayPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response_data = match item.response.into_result(item.http_code) {
            Ok(data) => data,
            Err(error) => {
                return Ok(Self {
                    response: Err(error),
                    resource_common_data: PaymentFlowData {
                        status: AttemptStatus::Failure,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                });
            }
        };

        let status = response_data.attempt_status(item.router_data.request.capture_method);
        let redirection_data = response_data.redirection_data(item.http_code)?;

        let transaction_id = response_data
            .connector_id()
            .or_else(|| {
                item.router_data
                    .request
                    .connector_transaction_id
                    .get_connector_transaction_id()
                    .ok()
            })
            .ok_or_else(|| ConnectorError::response_handling_failed(item.http_code))?;

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(transaction_id),
                redirection_data,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: response_data.order_id.clone(),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
