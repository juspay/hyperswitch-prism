use super::*;

// ===== REFUND FLOW STRUCTURES =====

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NexixpayRefundRequest {
    pub amount: StringMinorUnit,
    pub currency: common_enums::Currency,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        NexixpayRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for NexixpayRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        value: NexixpayRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let item = &value.router_data;
        // The refund amount may be lower than the captured amount (partial refund); Nexi
        // rejects an amount above it with PS0168.
        let refund_amount = StringMinorUnitForConnector
            .convert(&item.request.refund_money)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: nexi_ctx(
                    "Send refund_amount in minor units of a currency Nexixpay supports.",
                    "Nexi POST /operations/{operationId}/refunds takes amount as a string in minor units.",
                ),
            })?;

        Ok(Self {
            amount: refund_amount,
            currency: item.request.refund_money.currency(),
            description: item.request.reason.clone(),
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NexixpayRefundResponse {
    pub operation_id: String,
    pub operation_time: String,
}

impl TryFrom<ResponseRouterData<NexixpayRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<NexixpayRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // spec: Status Mappings — the refund POST response carries only operationId and
        // operationTime, no status. A 2xx means Nexi accepted the refund, not that it
        // completed, so the status is Pending; RSync resolves it via
        // GET /operations/{operationId} using the operationId returned here as
        // connector_refund_id.
        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: item.response.operation_id.clone(),
                refund_status: RefundStatus::Pending,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
}
