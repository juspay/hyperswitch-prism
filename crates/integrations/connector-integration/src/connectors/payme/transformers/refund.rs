use super::*;

// ===== REFUND REQUEST STRUCTURES =====
#[derive(Debug, Serialize)]
pub struct PaymeRefundRequest {
    pub seller_payme_id: Secret<String>,
    pub payme_sale_id: String,
    pub sale_refund_amount: MinorUnit,
    pub language: String,
}

// ===== REFUND RESPONSE STRUCTURES =====
// Based on similar connectors and PayMe's response patterns
#[derive(Debug, Deserialize, Serialize)]
pub struct PaymeRefundResponse {
    pub status_code: i32,
    pub payme_status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payme_refund_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payme_sale_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refund_status: Option<SaleStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_error_code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_error_details: Option<String>,
}

// ===== REFUND REQUEST TRANSFORMATION =====
impl TryFrom<&RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>>
    for PaymeRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
    ) -> Result<Self, Self::Error> {
        // Get authentication
        let auth = PaymeAuthType::try_from(&item.connector_config)?;

        // Extract the original payment transaction ID (payme_sale_id)
        let payme_sale_id = item.request.connector_transaction_id.clone();

        Ok(Self {
            seller_payme_id: auth.seller_payme_id,
            payme_sale_id,
            sale_refund_amount: item.request.refund_money.amount(),
            language: LANGUAGE.to_string(),
        })
    }
}

// Implementation for the macro-generated PaymeRouterData wrapper type
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaymeRouterData<RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>, T>,
    > for PaymeRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: PaymeRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        (&item.router_data).try_into()
    }
}

// ===== REFUND RESPONSE TRANSFORMATION =====
impl TryFrom<ResponseRouterData<PaymeRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<PaymeRefundResponse, Self>) -> Result<Self, Self::Error> {
        let response = &item.response;

        // Check for error responses based on status_code or error fields
        if response.status_code != 0 || response.payme_status != "success" {
            let error_code = response
                .status_error_code
                .map(|c| c.to_string())
                .unwrap_or_else(|| response.status_code.to_string());
            let error_message = response
                .status_error_details
                .clone()
                .unwrap_or_else(|| "Refund failed".to_string());

            Ok(Self {
                response: Err(domain_types::router_data::ErrorResponse {
                    code: error_code,
                    message: error_message.clone(),
                    reason: Some(error_message),
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: response.payme_sale_id.clone(),
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..item.router_data.clone()
            })
        } else {
            // Map PayMe refund status to RefundStatus using SaleStatus enum
            let refund_status = response
                .refund_status
                .clone()
                .and_then(|s| RefundStatus::try_from(s).ok())
                .unwrap_or(RefundStatus::Pending);

            // Extract refund ID - use payme_refund_id if available, otherwise payme_sale_id
            let connector_refund_id = response
                .payme_refund_id
                .clone()
                .or_else(|| response.payme_sale_id.clone())
                .unwrap_or_else(|| "unknown".to_string());

            // Build success response
            let refunds_response_data = RefundsResponseData {
                connector_refund_id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            };

            Ok(Self {
                response: Ok(refunds_response_data),
                ..item.router_data.clone()
            })
        }
    }
}
