use super::*;

// ============================================================================
// RSync — V3 GET /pg/orders/:orderid/refunds/:refundid
// ============================================================================

/// Cashfree V3 refund sync response — same schema as CashfreeRefundResponse
pub type CashfreeRefundSyncResponse = CashfreeRefundResponse;

// TryFrom for CashfreeRefundSyncResponse → RouterDataV2 (RSync response parsing)
impl TryFrom<ResponseRouterData<CashfreeRefundSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<CashfreeRefundSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let router_data = item.router_data;

        let refund_status = map_refund_status(&response.refund_status);

        Ok(Self {
            response: Ok(RefundsResponseData {
                // Use merchant refund_id (not cf_refund_id) as connector_refund_id
                // because the RSync URL uses this value: pg/orders/{order_id}/refunds/{refund_id}
                // and Cashfree expects the merchant-provided refund_id in the URL
                connector_refund_id: response.refund_id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            resource_common_data: RefundFlowData {
                status: refund_status,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}
