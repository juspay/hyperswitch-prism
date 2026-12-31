use super::*;

// Create a response type for Void
#[derive(Default, Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FiservVoidResponse {
    pub gateway_response: GatewayResponse,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FiservVoidRequest {
    pub transaction_details: TransactionDetails,
    pub merchant_details: MerchantDetails,
    pub reference_transaction_details: ReferenceTransactionDetails,
}

// Implementation for the Void request
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        FiservRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for FiservVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: FiservRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth: FiservAuthType = FiservAuthType::try_from(&router_data.connector_config)?;

        Ok(Self {
            merchant_details: MerchantDetails {
                merchant_id: auth.merchant_account.clone(),
                terminal_id: auth.terminal_id.clone(),
            },
            reference_transaction_details: ReferenceTransactionDetails {
                reference_transaction_id: router_data.request.connector_transaction_id.clone(),
            },
            transaction_details: TransactionDetails {
                capture_flag: None,
                reversal_reason_code: router_data.request.cancellation_reason.clone(),
                merchant_transaction_id: Some(
                    router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                ),
                operation_type: None,
            },
        })
    }
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: crate::connectors::fiserv::Fiserv<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Fiserv),
    flow: Void,
    source: FiservPaymentStatus,
    mapping: |_status| {
        FiservPaymentStatus::Voided => success(Voided),
        FiservPaymentStatus::Captured | FiservPaymentStatus::Succeeded => failure(VoidFailed),
        FiservPaymentStatus::Declined | FiservPaymentStatus::Failed => failure(Failure),
        FiservPaymentStatus::Processing | FiservPaymentStatus::Created | FiservPaymentStatus::Authorized => non_terminal(Pending),
    },
    runtime: {
        request: PaymentVoidData,
        response: FiservVoidResponse,
        source: |_, _, response, _| { Ok(response.gateway_response.transaction_state.clone()) },
    },
}

// Implementation for the Void flow response
impl<F> TryFrom<ResponseRouterData<FiservVoidResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<FiservVoidResponse, Self>) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;

        let gateway_resp = &response.gateway_response;
        let status = enums::AttemptStatus::from(gateway_resp.transaction_state.clone());

        // Update the status in router_data
        let mut router_data_out = router_data;
        router_data_out.resource_common_data.status = status;

        let response_payload = PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(
                gateway_resp
                    .gateway_transaction_id
                    .clone()
                    .unwrap_or_else(|| {
                        gateway_resp
                            .transaction_processing_details
                            .transaction_id
                            .clone()
                    }),
            ),
            redirection_data: None,
            mandate_reference: None,
            connector_metadata: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: Some(
                gateway_resp.transaction_processing_details.order_id.clone(),
            ),
            incremental_authorization_allowed: None,
            status_code: item.http_code,
            splits: None,
            payment_account_reference: None,
        };

        if status == enums::AttemptStatus::Failure {
            router_data_out.response = Err(ErrorResponse {
                code: gateway_resp
                    .transaction_processing_details
                    .transaction_id
                    .clone(),
                message: format!("Void status: {:?}", gateway_resp.transaction_state),
                reason: None,
                status_code: http_code,
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: gateway_resp.gateway_transaction_id.clone(),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            });
        } else {
            router_data_out.response = Ok(response_payload);
        }

        Ok(router_data_out)
    }
}
