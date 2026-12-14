use super::*;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::super::BluesnapRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for BluesnapRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::super::BluesnapRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        let amount =
            super::super::BluesnapAmountConvertor::convert(&router_data.request.refund_money)?;

        Ok(Self {
            amount: Some(amount),
            reason: router_data.request.reason.clone(),
        })
    }
}

impl TryFrom<ResponseRouterData<BluesnapRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<BluesnapRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let refund_status = item.response.refund_status.clone().into();

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: item.response.refund_transaction_id.to_string(),
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
}
