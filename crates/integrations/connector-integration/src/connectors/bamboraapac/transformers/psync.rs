use super::*;

// ============================================================================
// PSYNC FLOW TRANSFORMERS
// ============================================================================

// PSync Request Transformation
impl TryFrom<&RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>>
    for BamboraapacSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        router_data: &RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
    ) -> Result<Self, Self::Error> {
        let auth = BamboraapacAuthType::try_from(&router_data.connector_config)?;

        // Get the connector transaction ID to query
        let receipt = router_data
            .request
            .connector_transaction_id
            .clone()
            .get_connector_transaction_id()
            .change_context(IntegrationError::MissingConnectorTransactionID {
                context: Default::default(),
            })?;

        Ok(Self {
            account_number: auth.account_number,
            receipt,
            username: auth.username,
            password: auth.password,
        })
    }
}

// PSync Response Transformation
impl TryFrom<ResponseRouterData<BamboraapacSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<BamboraapacSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        use common_utils::ext_traits::XmlExt;

        let router_data = &item.router_data;

        // Decode the HTML-encoded inner XML
        let inner_xml = item
            .response
            .body
            .query_transaction_response
            .query_transaction_result
            .replace("&lt;", "<")
            .replace("&gt;", ">");

        // Parse the inner QueryResponse XML
        let query_response: QueryResponse = inner_xml.as_str().parse_xml().change_context(
            crate::utils::response_handling_fail_for_connector(item.http_code, "bamboraapac"),
        )?;

        // Check if response element exists
        let response = match &query_response.response {
            Some(resp) => resp,
            None => {
                // No matching transaction found
                return Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status: common_enums::AttemptStatus::Failure,
                        ..router_data.resource_common_data.clone()
                    },
                    response: Err(ErrorResponse {
                        code: "NO_TRANSACTION_FOUND".to_string(),
                        message: "No matching transaction found".to_string(),
                        reason: Some("Transaction not found in query results".to_string()),
                        status_code: item.http_code,
                        attempt_status: Some(FlowStatus::Payment(
                            common_enums::AttemptStatus::Failure,
                        )),
                        connector_transaction_id: None,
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
        };

        // Map Bambora response code to standard status (0 = Approved)
        let status = if response.response_code == 0 {
            if router_data.request.capture_method == Some(common_enums::CaptureMethod::Manual) {
                common_enums::AttemptStatus::Authorized
            } else {
                common_enums::AttemptStatus::Charged
            }
        } else {
            common_enums::AttemptStatus::Failure
        };

        // Handle transaction error responses
        if status == common_enums::AttemptStatus::Failure {
            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    code: response
                        .declined_code
                        .clone()
                        .unwrap_or_else(|| "DECLINED".to_string()),
                    message: response
                        .declined_message
                        .clone()
                        .unwrap_or_else(|| "Payment declined".to_string()),
                    reason: response.declined_message.clone(),
                    status_code: item.http_code,
                    attempt_status: Some(FlowStatus::Payment(common_enums::AttemptStatus::Failure)),
                    connector_transaction_id: Some(response.receipt.clone()),
                    network_decline_code: response.declined_code.clone(),
                    network_advice_code: None,
                    network_error_message: response.declined_message.clone(),
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..router_data.clone()
            });
        }

        // Success response
        let payments_response_data = PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(response.receipt.clone()),
            redirection_data: None,
            mandate_reference: None,
            connector_metadata: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: Some(response.receipt.clone()),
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
pub type BamboraapacPSyncRequest = BamboraapacSyncRequest;
pub type BamboraapacPSyncResponse = BamboraapacSyncResponse;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::super::BamboraapacRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for BamboraapacPSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        data: super::super::BamboraapacRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::try_from(&data.router_data)
    }
}
