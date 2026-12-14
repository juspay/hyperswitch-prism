use super::*;

#[derive(Default, Debug, Serialize)]
pub struct XenditRefundRequest {
    pub amount: FloatMajorUnit,
    pub payment_request_id: String,
    pub reason: String,
}

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<XenditRouterData<RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>, T>>
    for XenditRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: XenditRouterData<
            RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let amount = XenditAmountConvertor::convert(&item.router_data.request.refund_money)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: Default::default(),
            })?;
        Ok(Self {
            amount: amount.to_owned(),
            payment_request_id: item.router_data.request.connector_transaction_id.clone(),
            reason: "REQUESTED_BY_CUSTOMER".to_string(),
        })
    }
}

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<RefundResponse, XenditRouterData<Self, T>>>
    for RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<RefundResponse, XenditRouterData<Self, T>>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;
        let connector = router_data.connector;
        let router_data = router_data.router_data;

        let response_amount = connector
            .convert_back(response.amount, response.currency)
            .change_context(crate::utils::response_handling_fail_for_connector(
                http_code, "xendit",
            ))?;

        let response_integrity_object = {
            Some(RefundIntegrityObject {
                refund_amount: response_amount.amount(),
                currency: response.currency,
            })
        };

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: response.id,
                refund_status: common_enums::RefundStatus::from(response.status),
                status_code: http_code,
                acquirer_reference_number: None,
            }),
            request: RefundsData {
                integrity_object: response_integrity_object,
                ..router_data.request
            },
            ..router_data
        })
    }
}
