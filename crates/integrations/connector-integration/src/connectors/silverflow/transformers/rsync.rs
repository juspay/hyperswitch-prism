use super::*;

// Refund Sync flow structures
#[derive(Debug, Serialize)]
pub struct SilverflowRefundSyncRequest;

// Refund sync returns the refund action details, not the charge details
// The response structure is the same as the refund execute response
pub type SilverflowRefundSyncResponse = SilverflowRefundResponse;

// Refund Sync Request Transformation (empty for GET-based connector)
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::super::SilverflowRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for SilverflowRefundSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        _item: super::super::SilverflowRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        // Empty request for GET-based sync
        Ok(Self)
    }
}

// Refund Sync Response Transformation
impl TryFrom<ResponseRouterData<SilverflowRefundSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<SilverflowRefundSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // Map refund status based on Silverflow's refund action status
        // This is the CORRECT way - check the action status, not authorization status
        let refund_status = match item.response.status {
            SilverflowActionStatus::Success | SilverflowActionStatus::Completed => {
                common_enums::RefundStatus::Success
            }
            SilverflowActionStatus::Failed => common_enums::RefundStatus::Failure,
            SilverflowActionStatus::Pending => common_enums::RefundStatus::Pending,
            SilverflowActionStatus::Unknown => common_enums::RefundStatus::Pending,
        };

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: item.response.key,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
} // Void flow structures
