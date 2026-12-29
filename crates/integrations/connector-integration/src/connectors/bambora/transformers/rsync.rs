use super::*;

pub type BamboraRSyncResponse = BamboraPaymentsResponse;

// Refund Sync (RSync) Implementation

impl TryFrom<ResponseRouterData<BamboraPaymentsResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<BamboraPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // Status mapping following hyperswitch pattern
        // Only check approved field for refund sync
        let is_approved = item.response.approved == "1";

        let refund_status = if is_approved {
            RefundStatus::Success
        } else {
            RefundStatus::Failure
        };

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: item.response.id.clone(),
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
}
