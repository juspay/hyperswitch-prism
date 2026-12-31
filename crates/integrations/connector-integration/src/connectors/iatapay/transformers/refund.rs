use super::*;

// ===== REFUND REQUEST STRUCTURE =====
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IatapayRefundRequest {
    pub merchant_id: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merchant_refund_id: Option<String>,
    pub amount: FloatMajorUnit,
    pub currency: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bank_transfer_description: Option<String>,
    pub notification_url: String,
}

// ===== REFUND REQUEST TRANSFORMER =====
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        crate::connectors::iatapay::IatapayRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for IatapayRefundRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: crate::connectors::iatapay::IatapayRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;
        let connector = item.connector;

        // Extract merchant_id from auth
        let auth = IatapayAuthType::try_from(&router_data.connector_config)?;
        let merchant_id = auth.merchant_id.clone();

        // Convert amount using FloatMajorUnit
        let amount = domain_types::utils::convert_amount(
            connector.amount_converter,
            &router_data.request.refund_money,
        )?;

        Ok(Self {
            merchant_id,
            merchant_refund_id: Some(router_data.request.refund_id.clone()),
            amount,
            currency: router_data.request.currency.to_string(),
            bank_transfer_description: router_data.request.reason.clone(),
            notification_url: router_data.request.webhook_url.clone().ok_or(
                IntegrationError::MissingRequiredField {
                    field_name: "webhook_url",
                    context: Default::default(),
                },
            )?,
        })
    }
}

// ===== REFUND RESPONSE TRANSFORMER =====
domain_types::impl_refund_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: crate::connectors::iatapay::Iatapay<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Iatapay),
    flow: Refund,
    source: IatapayRefundStatus,
    mapping: |status| {
        IatapayRefundStatus::Created
        | IatapayRefundStatus::Locked
        | IatapayRefundStatus::Initiated
        | IatapayRefundStatus::Authorized => non_terminal(Pending),
        IatapayRefundStatus::Settled | IatapayRefundStatus::Cleared => success(Success),
        IatapayRefundStatus::Failed => failure(Failure),
    },
    runtime: {
        request: RefundsData,
        response: IatapayRefundResponse,
        source: |_, _, response, _| Ok(response.status.clone()),
    },
}

impl TryFrom<ResponseRouterData<IatapayRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<IatapayRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let mut router_data = item.router_data;
        let response = item.response;

        let refund_status = RefundStatus::from(response.status.clone());

        // Check if refund failed and return error response
        router_data.response = if refund_status == RefundStatus::Failure {
            Err(ErrorResponse {
                status_code: item.http_code,
                code: response
                    .failure_code
                    .unwrap_or_else(|| "REFUND_FAILED".to_string()),
                message: response
                    .failure_details
                    .clone()
                    .unwrap_or_else(|| "Refund failed".to_string()),
                reason: response.failure_details,
                attempt_status: None,
                connector_transaction_id: Some(response.iata_refund_id.clone()),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        } else {
            Ok(RefundsResponseData {
                connector_refund_id: response.iata_refund_id.clone(),
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            })
        };

        Ok(router_data)
    }
}
