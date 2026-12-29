use super::*;

// ===== RSYNC REQUEST STRUCTURES =====
// RSync uses /get-transactions endpoint (different from PSync!)
// We need to pass the payme_transaction_id from the refund response
#[derive(Debug, Serialize)]
pub struct PaymeRSyncRequest {
    pub seller_payme_id: Secret<String>,
    pub payme_transaction_id: String,
}

// ===== RSYNC RESPONSE STRUCTURES =====
// RSync response structure for transaction query
#[derive(Debug, Deserialize, Serialize)]
pub struct PaymeRSyncResponse {
    pub items: Vec<PaymeTransactionItem>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PaymeTransactionItem {
    pub sale_status: Option<SaleStatus>,
    pub payme_transaction_id: String,
}

// ===== RSYNC REQUEST TRANSFORMATION =====
impl TryFrom<&RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>>
    for PaymeRSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
    ) -> Result<Self, Self::Error> {
        // Get authentication
        let auth = PaymeAuthType::try_from(&item.connector_config)?;

        // Extract payme_transaction_id (this is the connector_refund_id from refund response)
        let payme_transaction_id = item.request.connector_refund_id.clone();

        Ok(Self {
            seller_payme_id: auth.seller_payme_id,
            payme_transaction_id,
        })
    }
}

// Implementation for the macro-generated PaymeRouterData wrapper type
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaymeRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for PaymeRSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: PaymeRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        (&item.router_data).try_into()
    }
}

// ===== RSYNC RESPONSE TRANSFORMATION =====
impl TryFrom<ResponseRouterData<PaymeRSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<PaymeRSyncResponse, Self>) -> Result<Self, Self::Error> {
        let response = &item.response;
        let router_data = &item.router_data;

        // Get the first transaction item from the items array
        let transaction_item = response.items.first().ok_or(
            crate::utils::response_deserialization_fail(item.http_code, "payme: response body did not match the expected format; confirm API version and connector documentation."),
        )?;

        // Map PayMe sale status to RefundStatus using SaleStatus enum
        let refund_status = transaction_item
            .sale_status
            .clone()
            .and_then(|s| RefundStatus::try_from(s).ok())
            .unwrap_or(RefundStatus::Pending);

        // Build success response
        let refunds_response_data = RefundsResponseData {
            connector_refund_id: transaction_item.payme_transaction_id.clone(),
            refund_status,
            status_code: item.http_code,
            acquirer_reference_number: None,
        };

        Ok(Self {
            response: Ok(refunds_response_data),
            ..router_data.clone()
        })
    }
}
