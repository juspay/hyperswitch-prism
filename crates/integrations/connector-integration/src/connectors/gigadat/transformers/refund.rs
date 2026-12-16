use super::*;

#[derive(Default, Debug, Serialize, Deserialize)]
pub struct GigadatRefundErrorResponse {
    pub error: Vec<GigadatRefundError>,
    pub message: String,
}

#[derive(Default, Debug, Serialize, Deserialize)]
pub struct GigadatRefundError {
    pub code: Option<String>,
    pub detail: String,
}

// ===== REFUND REQUEST =====
#[derive(Default, Debug, Serialize)]
pub struct GigadatRefundRequest {
    pub amount: FloatMajorUnit,
    pub transaction_id: String,
    pub campaign_id: Secret<String>,
}

// ===== REFUND RESPONSE =====
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GigadatRefundResponse {
    pub success: bool,
    pub data: GigadatPaymentData,
}

// ===== REQUEST TRANSFORMER (REFUND) =====
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        GigadatRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for GigadatRefundRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: GigadatRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = GigadatAuthType::try_from(&item.router_data.connector_config)?;

        let amount = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.refund_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;

        Ok(Self {
            amount,
            transaction_id: item.router_data.request.connector_transaction_id.clone(),
            campaign_id: auth.campaign_id,
        })
    }
}

// ===== RESPONSE TRANSFORMER (REFUND) =====
impl TryFrom<ResponseRouterData<GigadatRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<GigadatRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let mut router_data = item.router_data;

        // Determine refund status based on HTTP code
        let refund_status = match item.http_code {
            200 => RefundStatus::Success,
            400 | 401 | 422 => RefundStatus::Failure,
            _ => RefundStatus::Pending,
        };

        router_data.response = Ok(RefundsResponseData {
            connector_refund_id: response.data.transaction_id,
            refund_status,
            status_code: item.http_code,
            acquirer_reference_number: None,
        });

        Ok(router_data)
    }
}
