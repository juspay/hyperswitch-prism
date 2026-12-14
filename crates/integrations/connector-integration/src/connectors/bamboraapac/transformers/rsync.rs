use super::*;

// ============================================================================
// RSYNC FLOW TRANSFORMERS
// ============================================================================

// RSync Request Transformation (reuses BamboraapacSyncRequest)
impl TryFrom<&RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>>
    for BamboraapacSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        router_data: &RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
    ) -> Result<Self, Self::Error> {
        let auth = BamboraapacAuthType::try_from(&router_data.connector_config)?;

        // Get the refund connector transaction ID to query
        let receipt = router_data.request.connector_refund_id.clone();

        Ok(Self {
            account_number: auth.account_number,
            receipt,
            username: auth.username,
            password: auth.password,
        })
    }
}

// RSync Response Transformation
impl TryFrom<ResponseRouterData<BamboraapacSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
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
                    resource_common_data: RefundFlowData {
                        status: common_enums::RefundStatus::Failure,
                        ..router_data.resource_common_data.clone()
                    },
                    response: Err(ErrorResponse {
                        code: "NO_TRANSACTION_FOUND".to_string(),
                        message: "No matching refund transaction found".to_string(),
                        reason: Some("Refund transaction not found in query results".to_string()),
                        status_code: item.http_code,
                        attempt_status: None,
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

        // Map Bambora response code to standard refund status (0 = Approved)
        let refund_status = if response.response_code == 0 {
            common_enums::RefundStatus::Success
        } else {
            common_enums::RefundStatus::Failure
        };

        // Handle transaction error responses
        if refund_status == common_enums::RefundStatus::Failure {
            return Ok(Self {
                resource_common_data: RefundFlowData {
                    status: refund_status,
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
                        .unwrap_or_else(|| "Refund status check failed".to_string()),
                    reason: response.declined_message.clone(),
                    status_code: item.http_code,
                    attempt_status: None,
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
        let refund_response_data = RefundsResponseData {
            connector_refund_id: response.receipt.clone(),
            refund_status,
            status_code: item.http_code,
            acquirer_reference_number: None,
        };

        Ok(Self {
            resource_common_data: RefundFlowData {
                status: refund_status,
                ..router_data.resource_common_data.clone()
            },
            response: Ok(refund_response_data),
            ..router_data.clone()
        })
    }
}
pub type BamboraapacRSyncRequest = BamboraapacSyncRequest;
pub type BamboraapacRSyncResponse = BamboraapacSyncResponse;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::super::BamboraapacRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for BamboraapacRSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        data: super::super::BamboraapacRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::try_from(&data.router_data)
    }
}
