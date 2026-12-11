use super::*;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(transparent)]
pub struct JuspayRefundSyncResponse(pub JuspayOrderStatusResponse);

impl TryFrom<ResponseRouterData<JuspayRefundSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<JuspayRefundSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response.0;
        let router_data = item.router_data;
        let connector_refund_id = router_data.request.connector_refund_id.clone();

        let matching_entry = response.refunds.as_ref().and_then(|entries| {
            entries.iter().find(|r| {
                r.unique_request_id
                    .as_deref()
                    .map(|id| id == connector_refund_id)
                    .unwrap_or(false)
            })
        });

        let (refund_status, resolved_refund_id) = match matching_entry {
            Some(entry) => {
                let status = entry
                    .status
                    .map(RefundStatus::from)
                    .unwrap_or(RefundStatus::Pending);
                let id = entry
                    .unique_request_id
                    .clone()
                    .unwrap_or_else(|| connector_refund_id.clone());
                (status, id)
            }
            None => (RefundStatus::Pending, connector_refund_id.clone()),
        };

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: resolved_refund_id,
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
