use super::*;

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        BarclaycardRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for requests::BarclaycardRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: BarclaycardRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let amount = BarclaycardAmountConvertor::convert(&router_data.request.refund_money)?;

        Ok(Self {
            order_information: requests::OrderInformation {
                amount_details: requests::Amount {
                    total_amount: amount,
                    currency: router_data.request.currency,
                },
            },
            client_reference_information: requests::ClientReferenceInformation {
                code: Some(router_data.request.refund_id.clone()),
            },
        })
    }
}

impl TryFrom<ResponseRouterData<responses::BarclaycardRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<responses::BarclaycardRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let error_reason = item
            .response
            .error_information
            .as_ref()
            .and_then(|error_info| error_info.reason.clone());

        let refund_status =
            map_barclaycard_refund_status(item.response.status.clone(), error_reason);

        let response = if utils::is_refund_failure(refund_status) {
            Err(get_error_response(
                &item.response.error_information,
                &None,
                &None,
                None,
                item.http_code,
                item.response.id.clone(),
            ))
        } else {
            Ok(RefundsResponseData {
                connector_refund_id: item.response.id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            })
        };

        Ok(Self {
            response,
            ..item.router_data
        })
    }
}
