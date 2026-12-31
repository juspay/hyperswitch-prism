use super::*;

// Create Refund response type
#[derive(Default, Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FiservRefundResponse {
    pub gateway_response: GatewayResponse,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FiservRefundRequest {
    pub amount: Amount,
    pub merchant_details: MerchantDetails,
    pub reference_transaction_details: ReferenceTransactionDetails,
}

// Implementation for the Refund request
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        FiservRouterData<RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>, T>,
    > for FiservRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: FiservRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth: FiservAuthType = FiservAuthType::try_from(&router_data.connector_config)?;

        // Convert minor amount to float major unit
        let converter = FloatMajorUnitForConnector;
        let amount_major = converter
            .convert(&router_data.request.refund_money)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: Default::default(),
            })?;

        Ok(Self {
            amount: Amount {
                total: amount_major,
                currency: router_data.request.currency.to_string(),
            },
            merchant_details: MerchantDetails {
                merchant_id: auth.merchant_account.clone(),
                terminal_id: auth.terminal_id.clone(),
            },
            reference_transaction_details: ReferenceTransactionDetails {
                reference_transaction_id: router_data.request.connector_transaction_id.to_string(),
            },
        })
    }
}

// Refund flow response handling
impl<F> TryFrom<ResponseRouterData<FiservRefundResponse, Self>>
    for RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<FiservRefundResponse, Self>) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;

        let gateway_resp = &response.gateway_response;
        let refund_status = enums::RefundStatus::from(gateway_resp.transaction_state.clone());

        // Update the status in router_data
        let mut router_data_out = router_data;

        let response_payload = RefundsResponseData {
            connector_refund_id: gateway_resp
                .gateway_transaction_id
                .clone()
                .unwrap_or_else(|| {
                    gateway_resp
                        .transaction_processing_details
                        .transaction_id
                        .clone()
                }),
            refund_status,
            status_code: http_code,
            acquirer_reference_number: None,
        };

        if refund_status == enums::RefundStatus::Failure {
            router_data_out.response = Err(ErrorResponse {
                code: gateway_resp
                    .transaction_processing_details
                    .transaction_id
                    .clone(),
                message: format!("Refund status: {:?}", gateway_resp.transaction_state),
                reason: None,
                status_code: http_code,
                attempt_status: None,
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

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: crate::connectors::fiserv::Fiserv<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Fiserv),
    flow: Refund,
    source: FiservPaymentStatus,
    mapping: |_status| {
        FiservPaymentStatus::Captured | FiservPaymentStatus::Succeeded | FiservPaymentStatus::Authorized => success(Success),
        FiservPaymentStatus::Declined | FiservPaymentStatus::Failed => failure(Failure),
        FiservPaymentStatus::Voided | FiservPaymentStatus::Processing | FiservPaymentStatus::Created => non_terminal(Pending),
    },
    runtime: {
        request: RefundsData,
        response: FiservRefundResponse,
        source: |_, _, response, _| {
            Ok(response.gateway_response.transaction_state.clone())
        },
    },
}
