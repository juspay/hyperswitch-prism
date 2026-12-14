use super::*;

// PSync Response Conversion - Handles GET response format which is different from Authorize
impl TryFrom<ResponseRouterData<WellsfargoPaymentsResponse, Self>>
    for RouterDataV2<
        domain_types::connector_flow::PSync,
        PaymentFlowData,
        domain_types::connector_types::PaymentsSyncData,
        PaymentsResponseData,
    >
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<WellsfargoPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;

        // For PSync, check both status (Authorize response) and status_information (GET response)
        let is_success = is_payment_successful(&response.status, &response.status_information);

        let status = if is_success && response.status.is_none() {
            AttemptStatus::Authorized
        } else {
            // For PSync with status field, capture=false to correctly map "Authorized" to "Authorized" not "Charged"
            map_attempt_status(&response.status, false, &response.error_information)
        };

        // Check if the payment was successful
        let response_data = if is_success {
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(response.id.clone()),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: response
                    .processor_information
                    .as_ref()
                    .and_then(|info| info.network_transaction_id.clone()),
                network_txn_link_id: None,
                connector_response_reference_id: response
                    .client_reference_information
                    .as_ref()
                    .and_then(|info| info.code.clone()),
                incremental_authorization_allowed: Some(status == AttemptStatus::Authorized),
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            })
        } else {
            // Build error response using helper function
            Err(build_error_response(
                response,
                item.http_code,
                Some(status),
                consts::NO_ERROR_MESSAGE,
            ))
        };

        Ok(Self {
            response: response_data,
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
