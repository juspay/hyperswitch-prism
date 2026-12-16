use super::*;

/// PSync request body (Status 360) — JWS object.
pub type AxisbankSyncRequest = JwsObject;
/// PSync response — Status 360 response wrapper.
pub type AxisbankSyncResponse = Status360Response;

// ============================================================
// PSYNC FLOW (Status 360) — Delegate to shared
// ============================================================

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        AxisbankRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for AxisbankSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        wrapper: AxisbankRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &wrapper.router_data;
        let auth = AxisbankAuthConfig::try_from(&router_data.connector_config)?;
        let shared_auth: SharedAuthConfig = auth.into();

        let merchant_transaction_id = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        build_psync_request(merchant_transaction_id, &shared_auth)
    }
}

impl TryFrom<ResponseRouterData<AxisbankSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(resp: ResponseRouterData<AxisbankSyncResponse, Self>) -> Result<Self, Self::Error> {
        handle_psync_response(resp.response, resp.http_code, resp.router_data)
    }
}
