use super::*;

// ===== PSYNC REQUEST TRANSFORMER =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::super::TrustpaymentsRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for TrustpaymentsPSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::super::TrustpaymentsRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        // Extract auth credentials for alias and sitereference
        let auth = TrustpaymentsAuthType::try_from(&router_data.connector_config)?;

        // Extract transaction reference from connector_transaction_id
        let transaction_reference =
            router_data
                .request
                .get_connector_transaction_id()
                .map_err(|_| IntegrationError::MissingConnectorTransactionID {
                    context: Default::default(),
                })?;

        let filter = TrustpaymentsFilter {
            sitereference: vec![TrustpaymentsFilterValue {
                value: auth.site_reference.peek().to_string(),
            }],
            transactionreference: vec![TrustpaymentsFilterValue {
                value: transaction_reference,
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

// ===== PSYNC RESPONSE TRANSFORMER =====
impl TryFrom<ResponseRouterData<TrustpaymentsPSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<TrustpaymentsPSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        // Get the first response from the array
        let response_item = item.response.response.first().ok_or(
            crate::utils::response_handling_fail_for_connector(item.http_code, "trustpayments"),
        )?;

        // Check for errors at the response level
        if response_item.errorcode != "0" {
            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::Failure,
                    ..router_data.resource_common_data.clone()
                },
                response: Err(domain_types::router_data::ErrorResponse {
                    code: response_item.errorcode.clone(),
                    message: response_item.errormessage.clone(),
                    reason: Some(response_item.errormessage.clone()),
                    status_code: item.http_code,
                    attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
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
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::Failure,
                    ..router_data.resource_common_data.clone()
                },
                response: Err(domain_types::router_data::ErrorResponse {
                    code: record.errorcode.clone(),
                    message: record.errormessage.clone(),
                    reason: Some(record.errormessage.clone()),
                    status_code: item.http_code,
                    attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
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

        // Map status based on settlestatus
        let status =
            get_status_from_settlestatus(record.settlestatus.as_ref(), record.authcode.as_deref());

        let payments_response_data = PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(record.transactionreference.clone()),
            redirection_data: None,
            mandate_reference: None,
            connector_metadata: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: Some(item.response.requestreference.clone()),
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
