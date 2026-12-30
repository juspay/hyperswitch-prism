use super::*;

impl TryFrom<ResponseRouterData<JuspayOrderStatusResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<JuspayOrderStatusResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let status = AttemptStatus::from(response.status);

        let connector_txn_id = response
            .txn_uuid
            .clone()
            .or_else(|| response.txn_id.clone())
            .unwrap_or_else(|| response.order_id.clone());

        let network_txn_id = response
            .payment_gateway_response
            .as_ref()
            .and_then(|pg| pg.rrn.clone());

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(connector_txn_id),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id,
                network_txn_link_id: None,
                connector_response_reference_id: response
                    .txn_id
                    .clone()
                    .or_else(|| response.gateway_reference_id.clone()),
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
