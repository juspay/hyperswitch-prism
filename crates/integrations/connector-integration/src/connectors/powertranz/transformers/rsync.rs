use super::*;

pub type PowertranzRSyncResponse = PowertranzRefundResponse;

impl<F> TryFrom<ResponseRouterData<PowertranzRSyncResponse, Self>>
    for RouterDataV2<F, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PowertranzRSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;
        // Determine approval status: use approved field if present, otherwise check ISO code
        let is_approved = response
            .approved
            .unwrap_or_else(|| ISO_SUCCESS_CODES.contains(&response.iso_response_code.as_str()));
        let refund_status = if is_approved {
            enums::RefundStatus::Success
        } else {
            enums::RefundStatus::Failure
        };

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: response.transaction_identifier.clone(),
                refund_status,
                status_code: http_code,
                acquirer_reference_number: None,
            }),
            ..router_data
        })
    }
}
