use super::*;

// Refund flow structures
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SilverflowRefundRequest {
    pub refund_amount: Option<MinorUnit>,
    pub reference: Option<String>,
}

// Refund Request Transformation
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::super::SilverflowRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for SilverflowRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::super::SilverflowRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        // Use the refund amount for partial refund, omit for full refund
        let amount = Some(router_data.request.refund_money.amount());

        // Get refund ID as reference
        let reference = Some(router_data.request.refund_id.clone());

        Ok(Self {
            refund_amount: amount,
            reference,
        })
    }
}

// Refund Response Transformation
impl TryFrom<ResponseRouterData<SilverflowRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<SilverflowRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // Map refund status based on Silverflow's status
        let refund_status = match item.response.status {
            SilverflowActionStatus::Success | SilverflowActionStatus::Completed => {
                common_enums::RefundStatus::Success
            }
            SilverflowActionStatus::Pending => common_enums::RefundStatus::Pending,
            SilverflowActionStatus::Failed => common_enums::RefundStatus::Failure,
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
}
