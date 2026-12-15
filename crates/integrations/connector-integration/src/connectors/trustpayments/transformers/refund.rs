use super::*;

// ===== REFUND REQUEST =====
#[derive(Debug, Serialize)]
pub struct TrustpaymentsRefundRequest {
    pub alias: String,
    pub version: String,
    pub request: Vec<TrustpaymentsRefundRequestItem>,
}

#[derive(Debug, Serialize)]
pub struct TrustpaymentsRefundRequestItem {
    pub requesttypedescriptions: Vec<TrustpaymentsRequestType>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baseamount: Option<StringMinorUnit>,
    pub currencyiso3a: Currency,
    pub parenttransactionreference: String,
    pub sitereference: Secret<String>,
}

// ===== REFUND RESPONSE =====
#[derive(Debug, Deserialize, Serialize)]
pub struct TrustpaymentsRefundResponse {
    pub requestreference: String,
    // Trust Payments API inconsistently uses "response" and "responses"
    #[serde(alias = "response")]
    pub responses: Vec<TrustpaymentsRefundResponseItem>,
    pub version: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct TrustpaymentsRefundResponseItem {
    pub errorcode: String,
    pub errormessage: String,
    pub transactionreference: Option<String>,
    pub authcode: Option<String>,
    pub baseamount: Option<StringMinorUnit>,
    pub currencyiso3a: Option<Currency>,
    pub settlestatus: Option<TrustpaymentsSettleStatus>,
    pub requesttypedescription: String,
    pub paymenttypedescription: Option<String>,
    pub parenttransactionreference: Option<String>,
}

// ===== REFUND REQUEST TRANSFORMER =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::super::TrustpaymentsRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for TrustpaymentsRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::super::TrustpaymentsRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        // Extract auth credentials for alias and sitereference
        let auth = TrustpaymentsAuthType::try_from(&router_data.connector_config)?;

        // Extract parent transaction reference from connector_transaction_id
        let parent_transaction_reference = router_data.request.connector_transaction_id.clone();

        // Check if this is a partial refund
        // For partial refunds, include baseamount; for full refunds, omit it
        let base_amount = if router_data
            .request
            .refund_money
            .amount()
            .get_amount_as_i64()
            > 0
        {
            // Partial refund - include the amount
            let amount = item
                .connector
                .amount_converter
                .convert(&router_data.request.refund_money)
                .map_err(|_| IntegrationError::RequestEncodingFailed {
                    context: Default::default(),
                })?;
            Some(amount)
        } else {
            // Full refund - no amount needed
            None
        };

        let refund_request_item = TrustpaymentsRefundRequestItem {
            requesttypedescriptions: vec![TrustpaymentsRequestType::Refund],
            baseamount: base_amount,
            currencyiso3a: router_data.request.currency,
            parenttransactionreference: parent_transaction_reference,
            sitereference: auth.site_reference.clone(),
        };

        Ok(Self {
            alias: auth.username.expose(),
            version: TRUSTPAYMENTS_API_VERSION.to_string(),
            request: vec![refund_request_item],
        })
    }
}

// ===== REFUND RESPONSE TRANSFORMER =====
impl TryFrom<ResponseRouterData<TrustpaymentsRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<TrustpaymentsRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        // Get the first response from the array
        let response = item.response.responses.first().ok_or(
            crate::utils::response_handling_fail_for_connector(item.http_code, "trustpayments"),
        )?;

        // Map refund status
        let refund_status = get_refund_status_from_settlestatus(
            response.settlestatus.as_ref(),
            &response.errorcode,
        );

        // Extract connector refund ID
        let connector_refund_id = response
            .transactionreference
            .clone()
            .unwrap_or_else(|| item.response.requestreference.clone());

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
