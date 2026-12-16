use super::*;

// ============================================================================
// RSYNC FLOW - Request/Response
// ============================================================================

// Wrapper struct for RSync to avoid macro conflicts
#[derive(Debug, Serialize)]
#[serde(transparent)]
pub struct TsysRSyncRequest(TsysSyncRequest);

#[derive(Debug, Deserialize, Serialize)]
#[serde(transparent)]
pub struct TsysRSyncResponse(TsysSyncResponse);

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        TsysRouterData<RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>, T>,
    > for TsysRSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item_data: TsysRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let item = &item_data.router_data;
        let auth: TsysAuthType = TsysAuthType::try_from(&item.connector_config)?;

        let search_transaction = TsysSearchTransactionRequest {
            device_id: auth.device_id,
            transaction_key: auth.transaction_key,
            transaction_id: item.request.connector_refund_id.clone(),
            developer_id: auth.developer_id,
        };

        Ok(Self(TsysSyncRequest { search_transaction }))
    }
}

impl TryFrom<ResponseRouterData<TsysRSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<TsysRSyncResponse, Self>) -> Result<Self, Self::Error> {
        let TsysRSyncResponse(TsysSyncResponse {
            search_transaction_response,
        }) = item.response;
        let response = match search_transaction_response {
            SearchResponseTypes::SuccessResponse(search_response) => Ok(RefundsResponseData {
                connector_refund_id: search_response.transaction_details.transaction_id.clone(),
                refund_status: common_enums::enums::RefundStatus::from(
                    search_response.transaction_details,
                ),
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            SearchResponseTypes::ErrorResponse(error_response) => {
                Err(get_error_response(&error_response, item.http_code))
            }
        };

        Ok(Self {
            response,
            ..item.router_data
        })
    }
}
