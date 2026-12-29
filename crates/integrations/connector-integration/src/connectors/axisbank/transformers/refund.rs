use super::*;

/// Refund request body (Refund 360) — JWS object.
pub type AxisbankRefundRequest = JwsObject;
/// Refund response — Refund 360 response wrapper.
pub type AxisbankRefundResponse = Refund360Response;

// ============================================================
// REFUND FLOW (Refund 360) — Delegate to shared
// ============================================================

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        AxisbankRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for AxisbankRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        wrapper: AxisbankRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &wrapper.router_data;
        let auth = AxisbankAuthConfig::try_from(&router_data.connector_config)?;
        let shared_auth: SharedAuthConfig = auth.into();

        build_refund_request(&router_data.request, &shared_auth)
    }
}

impl TryFrom<ResponseRouterData<AxisbankRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        resp: ResponseRouterData<AxisbankRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        handle_refund_response(resp.response, resp.http_code, resp.router_data)
    }
}
