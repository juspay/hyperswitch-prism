use super::*;

/// Newtype wrapper for RSync response — reuses refund response format
/// PineLabs returns the same refund response structure for both Refund and RSync
#[derive(Debug, Deserialize, Serialize)]
pub struct PinelabsOnlineRSyncResponse(pub PinelabsOnlineRefundResponse);

// ========== TryFrom: RSync Response ==========
// PineLabs uses the same response format for both Refund and RSync
// (GET /api/pay/v1/orders/reference/{merchant_order_reference})

impl TryFrom<ResponseRouterData<PinelabsOnlineRSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PinelabsOnlineRSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        match item.response.0 {
            PinelabsOnlineRefundResponse::Success(response) => {
                let status_str = response.data.status.as_deref().unwrap_or("PENDING");
                let refund_status = get_refund_status(status_str);

                let connector_refund_id = response.data.order_id;

                let response = Ok(RefundsResponseData {
                    connector_refund_id: connector_refund_id.unwrap_or_default(),
                    refund_status,
                    status_code: item.http_code,
                    acquirer_reference_number: None,
                });

                Ok(Self {
                    response,
                    ..item.router_data
                })
            }
            PinelabsOnlineRefundResponse::Error(error) => {
                let response = Err(ErrorResponse {
                    status_code: item.http_code,
                    code: error.code.unwrap_or_else(|| "UNKNOWN".to_string()),
                    message: error.message.unwrap_or_else(|| "Unknown error".to_string()),
                    reason: None,
                    attempt_status: None,
                    connector_transaction_id: None,
                    network_advice_code: None,
                    network_decline_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                });

                Ok(Self {
                    response,
                    ..item.router_data
                })
            }
        }
    }
}
