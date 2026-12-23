use super::*;

#[derive(Debug, Serialize)]
pub struct HyperpgRefundRequest {
    pub unique_request_id: String,
    pub amount: FloatMajorUnit,
}

impl<T: PaymentMethodDataTypes + fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        HyperpgRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for HyperpgRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        wrapper: HyperpgRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = wrapper.router_data;

        let converter = FloatMajorUnitForConnector;
        let amount = converter
            .convert(&router_data.request.refund_money)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: Default::default(),
            })?;

        Ok(Self {
            unique_request_id: router_data.request.connector_transaction_id.clone(),
            amount,
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct HyperpgRefundResponse {
    pub order_id: String,
    pub refunded: bool,
    pub amount_refunded: FloatMajorUnit,
    pub refunds: Option<Vec<HyperpgRefundItem>>,
    pub txn_id: String,
}

impl TryFrom<ResponseRouterData<HyperpgRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<HyperpgRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        // doc - The status of the refund initiated. Initial status will always be PENDING - doc link - https://docs.hyperpg.in/integration-doc/docs/base-integration/refund-order-api
        let refund_status = RefundStatus::Pending;

        let connector_refund_id = response.order_id.clone();

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            resource_common_data: RefundFlowData {
                status: refund_status,
                ..item.router_data.resource_common_data.clone()
            },
            ..item.router_data
        })
    }
}
