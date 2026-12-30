use super::*;

// ========== Common Types ==========

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaymentAmount {
    pub value: i64,
    pub currency: String,
}

// ========== Authorize Response Types ==========

/// PineLabs returns either a success or error — untagged deserialization
#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum PinelabsOnlineResponse {
    Success(PinelabsOnlineTransactionResponse),
    Error(PinelabsOnlineErrorResponse),
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PinelabsOnlineTransactionResponse {
    #[serde(rename = "event_type")]
    pub event_type: Option<String>,
    #[serde(rename = "data")]
    pub data: TransactionData,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TransactionData {
    pub order_id: Option<String>,
    pub merchant_order_reference: Option<String>,
    pub status: Option<String>,
    pub challenge_url: Option<String>,
    pub merchant_id: Option<String>,
    pub order_amount: Option<PaymentAmount>,
    pub pre_auth: Option<bool>,
    pub payments: Option<Vec<ResponsePaymentInfo>>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ResponsePaymentInfo {
    pub id: Option<String>,
    pub status: Option<String>,
    pub merchant_payment_reference: Option<String>,
    pub payment_method: Option<String>,
    pub payment_amount: Option<PaymentAmount>,
    pub acquirer_data: Option<AcquirerData>,
    pub error_detail: Option<PinelabsOnlineErrorResponse>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AcquirerData {
    pub approval_code: Option<String>,
    pub acquirer_reference: Option<String>,
    pub rrn: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PinelabsOnlineErrorResponse {
    pub code: Option<String>,
    pub message: Option<String>,
}

// ========== Refund Response ==========

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum PinelabsOnlineRefundResponse {
    Success(PinelabsOnlineRefundSuccessResponse),
    Error(PinelabsOnlineErrorResponse),
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PinelabsOnlineRefundSuccessResponse {
    pub data: RefundResponseData,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct RefundResponseData {
    pub order_id: Option<String>,
    pub parent_order_id: Option<String>,
    pub merchant_order_reference: Option<String>,
    #[serde(rename = "type")]
    pub refund_type: Option<String>,
    pub status: Option<String>,
    pub merchant_id: Option<String>,
    pub order_amount: Option<PaymentAmount>,
    pub payments: Option<Vec<RefundPaymentDetails>>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct RefundPaymentDetails {
    pub id: Option<String>,
    pub status: Option<String>,
    pub payment_amount: Option<PaymentAmount>,
}

// ========== TryFrom: Payment Response (Authorize + PSync) ==========

impl<F, Req> TryFrom<ResponseRouterData<PinelabsOnlineResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, Req, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PinelabsOnlineResponse, Self>,
    ) -> Result<Self, Self::Error> {
        match item.response {
            PinelabsOnlineResponse::Success(response) => {
                // Prefer per-payment status from payments[0] over order-level status,
                // as the order may contain multiple payments and the per-payment status
                // is more accurate for the specific transaction.
                let payment_status = response
                    .data
                    .payments
                    .as_ref()
                    .and_then(|payments| payments.first())
                    .and_then(|p| p.status.as_deref());
                let status_str = payment_status
                    .or(response.data.status.as_deref())
                    .unwrap_or("PENDING");
                let pre_auth = response.data.pre_auth;
                let status = get_payment_status(status_str, pre_auth);

                let connector_transaction_id = response.data.order_id.clone();

                let redirection_data = response
                    .data
                    .challenge_url
                    .as_ref()
                    .and_then(|url_str| url::Url::parse(url_str).ok())
                    .map(|url| {
                        Box::new(domain_types::router_response_types::RedirectForm::from((
                            url,
                            common_utils::request::Method::Get,
                        )))
                    });

                let response = Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: connector_transaction_id
                        .map(ResponseId::ConnectorTransactionId)
                        .unwrap_or(ResponseId::NoResponseId),
                    redirection_data,
                    mandate_reference: None,
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: response.data.merchant_order_reference,
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: None,
                });

                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status,
                        ..item.router_data.resource_common_data
                    },
                    response,
                    ..item.router_data
                })
            }
            PinelabsOnlineResponse::Error(error) => {
                let response = Err(ErrorResponse {
                    status_code: item.http_code,
                    code: error.code.unwrap_or_else(|| "UNKNOWN".to_string()),
                    message: error.message.unwrap_or_else(|| "Unknown error".to_string()),
                    reason: None,
                    attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                    connector_transaction_id: None,
                    network_advice_code: None,
                    network_decline_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                });

                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status: AttemptStatus::Failure,
                        ..item.router_data.resource_common_data
                    },
                    response,
                    ..item.router_data
                })
            }
        }
    }
}
