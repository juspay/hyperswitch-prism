use super::*;

impl<F>
    TryFrom<(
        &RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>,
        MinorUnit,
    )> for WorldpayPartialRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        req: (
            &RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>,
            MinorUnit,
        ),
    ) -> Result<Self, Self::Error> {
        let (item, amount) = req;
        Ok(Self {
            reference: item.request.refund_id.replace('_', "-"),
            value: PaymentValue {
                amount,
                currency: item.request.currency,
            },
        })
    }
}

// Steps 85-94: TryFrom implementations for Refund flow
impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayRouterData<RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>, T>,
    > for WorldpayPartialRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: WorldpayRouterData<
            RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            reference: item.router_data.request.refund_id.replace('_', "-"),
            value: PaymentValue {
                amount: utils::convert_amount(
                    &super::super::AMOUNT_CONVERTER,
                    &item.router_data.request.refund_money,
                )?,
                currency: item.router_data.request.currency,
            },
        })
    }
}

impl<F> TryFrom<ResponseRouterData<WorldpayPaymentsResponse, Self>>
    for RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<WorldpayPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let refund_status = enums::RefundStatus::from(item.response.outcome.clone());
        let response = Ok(RefundsResponseData {
            connector_refund_id: item.router_data.request.refund_id.clone(),
            refund_status,
            status_code: item.http_code,
            acquirer_reference_number: None,
        });

        Ok(Self {
            resource_common_data: RefundFlowData {
                ..item.router_data.resource_common_data
            },
            response,
            ..item.router_data
        })
    }
}
