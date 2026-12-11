use super::*;

#[derive(Debug, Clone, Serialize)]
pub struct JuspayRefundRequest {
    pub unique_request_id: String,
    pub amount: StringMajorUnit,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct JuspayRefundResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<JuspayOrderStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<FloatMajorUnit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount_refunded: Option<FloatMajorUnit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refunded: Option<bool>,
    pub refunds: Vec<JuspayRefundEntry>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        crate::connectors::juspay::JuspayRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for JuspayRefundRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        wrapper: crate::connectors::juspay::JuspayRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = wrapper.router_data;

        let amount = JuspayAmountConvertor::convert(&router_data.request.refund_money)?;

        Ok(Self {
            unique_request_id: router_data.request.refund_id.clone(),
            amount,
        })
    }
}

impl TryFrom<ResponseRouterData<JuspayRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(item: ResponseRouterData<JuspayRefundResponse, Self>) -> Result<Self, Self::Error> {
        let response = item.response;
        let router_data = item.router_data;
        let unique_request_id = router_data.request.refund_id.clone();

        let entry = response
            .refunds
            .iter()
            .find(|r| {
                r.unique_request_id
                    .as_deref()
                    .map(|id| id == unique_request_id)
                    .unwrap_or(false)
            })
            .or_else(|| response.refunds.last())
            .ok_or_else(|| {
                error_stack::report!(crate::utils::response_deserialization_fail(
                    item.http_code,
                    "juspay refund response did not contain any refund entries",
                ))
            })?;

        let refund_status = entry
            .status
            .map(RefundStatus::from)
            .unwrap_or(RefundStatus::Pending);

        let connector_refund_id = entry.unique_request_id.clone().unwrap_or(unique_request_id);

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id,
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
