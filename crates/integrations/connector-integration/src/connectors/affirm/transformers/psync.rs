use super::*;

// ===== PSYNC =====
// GET /api/v1/transactions/{id}

#[derive(Debug, Deserialize, Serialize)]
pub struct AffirmSyncResponse {
    pub id: String,
    pub status: AffirmTransactionStatus,
    pub order_id: Option<String>,
    pub amount_refunded: Option<MinorUnit>,
    pub events: Option<Vec<AffirmEvent>>,
}

impl TryFrom<ResponseRouterData<AffirmSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(item: ResponseRouterData<AffirmSyncResponse, Self>) -> Result<Self, Self::Error> {
        let status = AttemptStatus::from(item.response.status);

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data.clone()
            },
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(item.response.id.clone()),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: item.response.order_id.clone(),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            ..item.router_data.clone()
        })
    }
}
