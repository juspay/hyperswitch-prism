use super::*;

// Create a distinct type for RefundSync to avoid templating conflicts
#[derive(Default, Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[serde(transparent)]
pub struct FiservRefundSyncResponse {
    pub sync_responses: Vec<FiservPaymentsResponse>,
}

// Create a distinct type for RefundSync to avoid templating conflicts
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FiservRefundSyncRequest {
    pub merchant_details: MerchantDetails,
    pub reference_transaction_details: ReferenceTransactionDetails,
}

// Implementation for the RefundSync request
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        FiservRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for FiservRefundSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: FiservRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth: FiservAuthType = FiservAuthType::try_from(&router_data.connector_config)?;
        Ok(Self {
            merchant_details: MerchantDetails {
                merchant_id: auth.merchant_account.clone(),
                terminal_id: None,
            },
            reference_transaction_details: ReferenceTransactionDetails {
                reference_transaction_id: router_data.request.connector_refund_id.clone(),
            },
        })
    }
}

// Refund Sync response handling
domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: crate::connectors::fiserv::Fiserv<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Fiserv),
    flow: RSync,
    source: FiservPaymentStatus,
    mapping: |_status| {
        FiservPaymentStatus::Captured | FiservPaymentStatus::Succeeded | FiservPaymentStatus::Authorized => success(Success),
        FiservPaymentStatus::Declined | FiservPaymentStatus::Failed => failure(Failure),
        FiservPaymentStatus::Voided | FiservPaymentStatus::Processing | FiservPaymentStatus::Created => non_terminal(Pending),
    },
    runtime: {
        request: RefundSyncData,
        response: FiservRefundSyncResponse,
        source: |_, _, response, http_code| {
            response
                .sync_responses
                .first()
                .map(|payment| payment.gateway_response.transaction_state.clone())
                .ok_or_else(|| crate::utils::response_handling_fail_for_connector(http_code, "fiserv"))
        },
    },
}

impl<F> TryFrom<ResponseRouterData<FiservRefundSyncResponse, Self>>
    for RouterDataV2<F, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<FiservRefundSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;

        // Get first transaction from array
        let fiserv_payment_response = response
            .sync_responses
            .first()
            .ok_or(crate::utils::response_handling_fail_for_connector(
                item.http_code,
                "fiserv",
            ))
            .attach_printable("Fiserv Sync response array was empty")?;

        let gateway_resp = &fiserv_payment_response.gateway_response;
        let refund_status = enums::RefundStatus::from(gateway_resp.transaction_state.clone());

        // Update the router data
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
