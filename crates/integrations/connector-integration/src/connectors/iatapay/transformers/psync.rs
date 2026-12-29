use super::*;

// Type alias for PSync response (same structure as authorize response)
pub type IatapaySyncResponse = IatapayPaymentsResponse;

// ===== PSYNC RESPONSE TRANSFORMER =====
impl TryFrom<ResponseRouterData<IatapaySyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<IatapaySyncResponse, Self>) -> Result<Self, Self::Error> {
        let response = &item.response;
        let router_data = &item.router_data;

        // Map connector status to standard status
        let status = AttemptStatus::from(response.status.clone());

        // Handle failure cases
        if let Some(failure_code) = &response.failure_code {
            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::Failure,
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    code: failure_code.clone(),
                    message: response.failure_details.clone().unwrap_or_default(),
                    reason: response.failure_details.clone(),
                    status_code: item.http_code,
                    attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                    connector_transaction_id: response.iata_payment_id.clone(),
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..router_data.clone()
            });
        }

        // Determine redirection data or QR code metadata (for PSync, these should be None typically)
        let (redirection_data, connector_metadata) = (None, None);

        // Build success response
        let payments_response_data = PaymentsResponseData::TransactionResponse {
            resource_id: match response.iata_payment_id.clone() {
                Some(id) => ResponseId::ConnectorTransactionId(id),
                None => ResponseId::NoResponseId,
            },
            redirection_data,
            mandate_reference: None,
            connector_metadata,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: response.merchant_payment_id.clone(),
            incremental_authorization_allowed: None,
            status_code: item.http_code,
            splits: None,
            payment_account_reference: None,
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data.clone()
            },
            response: Ok(payments_response_data),
            ..router_data.clone()
        })
    }
}
