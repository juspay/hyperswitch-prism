use super::*;

/// RSync request body (Refund Status 360) — JWS object.
pub type AxisbankRefundSyncRequest = JwsObject;
/// RSync response — Refund 360 response wrapper (same as Refund).
pub type AxisbankRefundSyncResponse = Refund360Response;

// ============================================================
// RSYNC FLOW (Refund Status 360) — Delegate to shared
// ============================================================

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        AxisbankRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for AxisbankRefundSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        wrapper: AxisbankRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &wrapper.router_data;
        let auth = AxisbankAuthConfig::try_from(&router_data.connector_config)?;
        let shared_auth: SharedAuthConfig = auth.into();

        build_rsync_request(&router_data.request, &shared_auth)
    }
}

impl TryFrom<ResponseRouterData<AxisbankRefundSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        resp: ResponseRouterData<AxisbankRefundSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        handle_rsync_response(resp.response, resp.http_code, resp.router_data)
    }
}
