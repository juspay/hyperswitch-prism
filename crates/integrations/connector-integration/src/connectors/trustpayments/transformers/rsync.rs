use super::*;

// ===== RSYNC REQUEST/RESPONSE (Reuse TRANSACTIONQUERY structures from PSync) =====
// RSync uses the same TRANSACTIONQUERY endpoint as PSync, so we reuse the structures
pub type TrustpaymentsRSyncRequest = TrustpaymentsPSyncRequest;
pub type TrustpaymentsRSyncResponse = TrustpaymentsPSyncResponse;

// ===== RSYNC REQUEST TRANSFORMER =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::super::TrustpaymentsRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for TrustpaymentsRSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::super::TrustpaymentsRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        // Extract auth credentials for alias and sitereference
        let auth = TrustpaymentsAuthType::try_from(&router_data.connector_config)?;

        // Extract refund transaction reference from connector_refund_id
        let refund_transaction_reference = router_data.request.connector_refund_id.clone();

        let filter = TrustpaymentsFilter {
            sitereference: vec![TrustpaymentsFilterValue {
                value: auth.site_reference.peek().to_string(),
            }],
            transactionreference: vec![TrustpaymentsFilterValue {
                value: refund_transaction_reference,
            }],
        };

        let request_item = TrustpaymentsPSyncRequestItem {
            requesttypedescriptions: vec![TrustpaymentsRequestType::Transactionquery],
            filter,
        };

        Ok(Self {
            alias: auth.username.expose(),
            version: TRUSTPAYMENTS_API_VERSION.to_string(),
            request: vec![request_item],
        })
    }
}

// ===== RSYNC RESPONSE TRANSFORMER =====
impl TryFrom<ResponseRouterData<TrustpaymentsRSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<TrustpaymentsRSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        // Get the first response from the array
        let response_item = item.response.response.first().ok_or(
            crate::utils::response_handling_fail_for_connector(item.http_code, "trustpayments"),
        )?;

        // Check for errors at the response level
        if response_item.errorcode != "0" {
            return Ok(Self {
                response: Err(domain_types::router_data::ErrorResponse {
                    code: response_item.errorcode.clone(),
                    message: response_item.errormessage.clone(),
                    reason: Some(response_item.errormessage.clone()),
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

        // Get the first record from the records array
        let record = response_item
            .records
            .as_ref()
            .and_then(|records| records.first())
            .ok_or(crate::utils::response_handling_fail_for_connector(
                item.http_code,
                "trustpayments",
            ))?;

        // Check for errors at the record level
        if record.errorcode != "0" {
            return Ok(Self {
                response: Err(domain_types::router_data::ErrorResponse {
                    code: record.errorcode.clone(),
                    message: record.errormessage.clone(),
                    reason: Some(record.errormessage.clone()),
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: Some(record.transactionreference.clone()),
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

        // Map refund status using the shared helper function
        let refund_status =
            get_refund_status_from_settlestatus(record.settlestatus.as_ref(), &record.errorcode);

        let refunds_response_data = RefundsResponseData {
            connector_refund_id: record.transactionreference.clone(),
            refund_status,
            status_code: item.http_code,
            acquirer_reference_number: None,
        };

        Ok(Self {
            response: Ok(refunds_response_data),
            ..router_data.clone()
        })
    }
}
