use super::*;

// ===== REFUND STRUCTURES =====

// Refund request structure based on Celero API spec for POST /api/transaction/{id}/refund
#[derive(Debug, Serialize)]
pub struct CeleroRefundRequest {
    /// Total amount to refund, in cents (optional - defaults to full amount)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount: Option<MinorUnit>,
    /// Surcharge amount, in cents (optional)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surcharge: Option<MinorUnit>,
}

// ===== REFUND TRANSFORMATIONS =====

// Owned implementation for macro compatibility
impl TryFrom<RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>>
    for CeleroRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
    ) -> Result<Self, Self::Error> {
        Self::try_from(&item)
    }
}

// Reference implementation for efficiency
impl TryFrom<&RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>>
    for CeleroRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            amount: Some(item.request.refund_money.amount()),
            surcharge: None, // Not available in RefundsData - could be added if needed
        })
    }
}

// Response transformation for Refund
impl TryFrom<ResponseRouterData<CeleroRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<CeleroRefundResponse, Self>) -> Result<Self, Self::Error> {
        let response = &item.response;
        let router_data = &item.router_data;

        // Map response status to refund status
        let refund_status = match response.status {
            CeleroResponseStatus::Success => RefundStatus::Success,
            CeleroResponseStatus::Error => RefundStatus::Failure,
        };

        // Extract connector transaction ID from request
        let connector_refund_id =
            format!("refund_{}", router_data.request.connector_transaction_id);

        if response.status != CeleroResponseStatus::Success {
            return Ok(Self {
                response: Err(ErrorResponse {
                    code: "REFUND_ERROR".to_string(),
                    message: response.msg.clone(),
                    reason: Some(format!(
                        "Refund request failed with status: {:?}",
                        response.status
                    )),
                    status_code: item.http_code,
                    attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                    connector_transaction_id: Some(
                        router_data.request.connector_transaction_id.clone(),
                    ),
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

        // Build success response
        let refunds_response_data = RefundsResponseData {
            connector_refund_id,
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

// Refund bridge
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::super::CeleroRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for CeleroRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::super::CeleroRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::try_from(&item.router_data)
    }
}

domain_types::impl_refund_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Celero<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Celero),
    flow: Refund,
    source: CeleroResponseStatus,
    mapping: |_status| {
        CeleroResponseStatus::Success => success(Success),
        CeleroResponseStatus::Error => failure(Failure),
    },
    runtime: {
        request: RefundsData,
        response: CeleroRefundResponse,
        source: |_resource_common_data, _request, response, _http_status_code| { Ok(response.status.clone()) },
    },
}
