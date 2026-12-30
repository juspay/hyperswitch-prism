use super::*;

#[derive(Debug, Serialize, Default)]
pub struct StaxRSyncRequest {}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        StaxRouterData<RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>, T>,
    > for StaxRSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        _item: StaxRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self::default())
    }
}
pub type StaxRSyncResponse = StaxPaymentResponse;

// ===== RSYNC RESPONSE =====
// CRITICAL: RSync queries the refund transaction directly using /transaction/{refund_id}
// Stax returns the refund transaction at the TOP LEVEL (not as a child transaction)
// This is different from Refund Execute which returns parent with child_transactions array
impl TryFrom<ResponseRouterData<StaxPaymentResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<StaxPaymentResponse, Self>) -> Result<Self, Self::Error> {
        let response = &item.response;

        // Use top-level fields since Stax returns the refund transaction directly
        // (not in child_transactions array like Refund Execute)
        let refund_status = if response.success {
            RefundStatus::Success
        } else {
            RefundStatus::Failure
        };

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: response.id.clone(), // Top-level ID is the refund ID
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
}
