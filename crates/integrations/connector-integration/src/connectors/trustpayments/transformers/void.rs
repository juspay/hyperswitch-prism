use super::*;

// ===== VOID REQUEST =====
#[derive(Debug, Serialize)]
pub struct TrustpaymentsVoidRequest {
    pub alias: String,
    pub version: String,
    pub request: Vec<TrustpaymentsVoidRequestItem>,
}

#[derive(Debug, Serialize)]
pub struct TrustpaymentsVoidRequestItem {
    pub requesttypedescriptions: Vec<TrustpaymentsRequestType>,
    pub filter: TrustpaymentsFilter,
    pub updates: TrustpaymentsVoidUpdates,
}

#[derive(Debug, Serialize)]
pub struct TrustpaymentsVoidUpdates {
    pub settlestatus: TrustpaymentsSettleStatus,
}

// ===== VOID RESPONSE =====
// Void response has the same structure as Capture response
pub type TrustpaymentsVoidResponse = TrustpaymentsCaptureResponse;

// ===== VOID REQUEST TRANSFORMER =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::super::TrustpaymentsRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for TrustpaymentsVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::super::TrustpaymentsRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        // Extract auth credentials for alias and sitereference
        let auth = TrustpaymentsAuthType::try_from(&router_data.connector_config)?;

        // Extract transaction reference from connector_transaction_id
        let transaction_reference = router_data.request.connector_transaction_id.clone();

        let filter = TrustpaymentsFilter {
            sitereference: vec![TrustpaymentsFilterValue {
                value: auth.site_reference.peek().to_string(),
            }],
            transactionreference: vec![TrustpaymentsFilterValue {
                value: transaction_reference,
            }],
        };

        // settlestatus="3" means Cancelled/Reversed (Void)
        let updates = TrustpaymentsVoidUpdates {
            settlestatus: TrustpaymentsSettleStatus::Cancelled,
        };

        let request_item = TrustpaymentsVoidRequestItem {
            requesttypedescriptions: vec![TrustpaymentsRequestType::Transactionupdate],
            filter,
            updates,
        };

        Ok(Self {
            alias: auth.username.expose(),
            version: TRUSTPAYMENTS_API_VERSION.to_string(),
            request: vec![request_item],
        })
    }
}

// ===== VOID RESPONSE TRANSFORMER =====
impl TryFrom<ResponseRouterData<TrustpaymentsVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<TrustpaymentsVoidResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        // Get the first response from the array
        let response_item = item.response.response.first().ok_or(
            crate::utils::response_handling_fail_for_connector(item.http_code, "trustpayments"),
        )?;

        // Check for errors
        if response_item.errorcode != "0" {
            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::VoidFailed,
                    ..router_data.resource_common_data.clone()
                },
                response: Err(domain_types::router_data::ErrorResponse {
                    code: response_item.errorcode.clone(),
                    message: response_item.errormessage.clone(),
                    reason: Some(response_item.errormessage.clone()),
                    status_code: item.http_code,
                    attempt_status: Some(FlowStatus::Payment(AttemptStatus::VoidFailed)),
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

        // Successful void - TRANSACTIONUPDATE returns success
        // Mark as Voided since the void was accepted
        let payments_response_data = PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(
                router_data.request.connector_transaction_id.clone(),
            ),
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
                status: AttemptStatus::Voided,
                ..router_data.resource_common_data.clone()
            },
            response: Ok(payments_response_data),
            ..router_data.clone()
        })
    }
}
