use super::*;

/// Newtype wrapper for Void response — distinct type for TryFrom impls
#[derive(Debug, Deserialize, Serialize)]
pub struct PinelabsOnlineVoidResponse(pub PinelabsOnlineResponse);

fn get_void_status(status: &str) -> Option<AttemptStatus> {
    match status {
        "FAILED" => Some(AttemptStatus::VoidFailed),
        "PENDING" => Some(AttemptStatus::VoidInitiated),
        "CANCELLED" => Some(AttemptStatus::Voided),
        _ => None,
    }
}

// ========== TryFrom: Void Response ==========

impl<F, T> TryFrom<ResponseRouterData<PinelabsOnlineVoidResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, T, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PinelabsOnlineVoidResponse, Self>,
    ) -> Result<Self, Self::Error> {
        match item.response.0 {
            PinelabsOnlineResponse::Success(response) => {
                let status_str = response.data.status.as_deref().unwrap_or("PENDING");
                let status = get_void_status(status_str).unwrap_or(AttemptStatus::VoidInitiated);

                let connector_transaction_id = response.data.order_id.clone();

                let response = Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: connector_transaction_id
                        .map(ResponseId::ConnectorTransactionId)
                        .unwrap_or(ResponseId::NoResponseId),
                    redirection_data: None,
                    mandate_reference: None,
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: response.data.merchant_order_reference,
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: None,
                });

                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status,
                        ..item.router_data.resource_common_data
                    },
                    response,
                    ..item.router_data
                })
            }
            PinelabsOnlineResponse::Error(error) => {
                let response = Err(ErrorResponse {
                    status_code: item.http_code,
                    code: error.code.unwrap_or_else(|| "UNKNOWN".to_string()),
                    message: error.message.unwrap_or_else(|| "Unknown error".to_string()),
                    reason: None,
                    attempt_status: Some(FlowStatus::Payment(AttemptStatus::VoidFailed)),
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
                    resource_common_data: PaymentFlowData {
                        status: AttemptStatus::VoidFailed,
                        ..item.router_data.resource_common_data
                    },
                    response,
                    ..item.router_data
                })
            }
        }
    }
}
