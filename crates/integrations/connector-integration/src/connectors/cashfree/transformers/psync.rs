use super::*;

// ============================================================================
// Payment Sync (PSync) — V3 GET /pg/orders/:orderid/payments
// ============================================================================

/// Unit struct for GET-based PSync (no request body)
#[derive(Debug, Serialize)]
pub struct CashfreeSyncRequest;

/// V2/V3 Payment Status Response — matches CashfreePaymentStatusSucResponse
#[derive(Debug, Serialize, Deserialize)]
pub struct CashfreePaymentStatusItem {
    pub cf_payment_id: Option<serde_json::Value>,
    pub order_id: String,
    pub payment_status: String,
    pub payment_amount: Option<serde_json::Value>,
    pub payment_message: Option<String>,
    pub bank_reference: Option<String>,
    pub error_details: Option<CashfreeSyncErrorDetails>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CashfreeSyncErrorDetails {
    pub error_code: Option<String>,
    pub error_description: Option<String>,
}

/// The API returns an array of payment objects
pub type CashfreeSyncResponse = Vec<CashfreePaymentStatusItem>;

/// Cashfree V2/V3 payment_status values
#[derive(Debug, Clone)]
pub enum CashfreePaymentStatus {
    Success,
    Pending,
    NotAttempted,
    Failed,
    Cancelled,
    UserDropped,
    Unknown(String),
}

impl From<&str> for CashfreePaymentStatus {
    fn from(s: &str) -> Self {
        match s {
            "SUCCESS" => Self::Success,
            "PENDING" => Self::Pending,
            "NOT_ATTEMPTED" => Self::NotAttempted,
            "FAILED" => Self::Failed,
            "CANCELLED" => Self::Cancelled,
            "USER_DROPPED" => Self::UserDropped,
            other => Self::Unknown(other.to_string()),
        }
    }
}

impl From<CashfreePaymentStatus> for common_enums::AttemptStatus {
    fn from(status: CashfreePaymentStatus) -> Self {
        match status {
            CashfreePaymentStatus::Success => Self::Charged,
            CashfreePaymentStatus::Pending | CashfreePaymentStatus::NotAttempted => Self::Pending,
            CashfreePaymentStatus::Failed
            | CashfreePaymentStatus::Cancelled
            | CashfreePaymentStatus::UserDropped => Self::Failure,
            CashfreePaymentStatus::Unknown(_) => Self::Pending,
        }
    }
}

/// TryFrom for CashfreeSyncRequest (GET — empty body, URL built from connector_transaction_id)
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        crate::connectors::cashfree::CashfreeRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for CashfreeSyncRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        _wrapper: crate::connectors::cashfree::CashfreeRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self)
    }
}

/// TryFrom for PSync response — picks the first SUCCESS item, or falls back to first item
impl TryFrom<ResponseRouterData<CashfreeSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<CashfreeSyncResponse, Self>) -> Result<Self, Self::Error> {
        let payments = item.response;
        let router_data = item.router_data;

        // Pick the best payment record: SUCCESS first, then PENDING, then any
        let payment = payments
            .iter()
            .find(|p| p.payment_status == "SUCCESS")
            .or_else(|| payments.iter().find(|p| p.payment_status == "PENDING"))
            .or_else(|| payments.first())
            .ok_or(ConnectorError::ResponseDeserializationFailed {
                context: ResponseTransformationErrorContext {
                    http_status_code: Some(item.http_code),
                    additional_context: Some(
                        "PSync response returned empty payments array".to_string(),
                    ),
                },
            })?;

        let attempt_status = common_enums::AttemptStatus::from(CashfreePaymentStatus::from(
            payment.payment_status.as_str(),
        ));

        // Use order_id as connector_transaction_id for consistency with Cashfree APIs
        let order_id = payment.order_id.clone();

        let cf_payment_id = payment
            .cf_payment_id
            .as_ref()
            .map(|id| id.to_string())
            .unwrap_or_default();

        // Check for error details on failure
        if matches!(attempt_status, common_enums::AttemptStatus::Failure) {
            if let Some(error) = &payment.error_details {
                return Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status: attempt_status,
                        ..router_data.resource_common_data
                    },
                    response: Err(domain_types::router_data::ErrorResponse {
                        status_code: item.http_code,
                        code: error.error_code.clone().unwrap_or_default(),
                        message: error
                            .error_description
                            .clone()
                            .unwrap_or_else(|| payment.payment_message.clone().unwrap_or_default()),
                        reason: error.error_description.clone(),
                        attempt_status: Some(FlowStatus::Payment(attempt_status)),
                        connector_transaction_id: Some(order_id),
                        network_decline_code: None,
                        network_advice_code: None,
                        network_error_message: None,
                        typed_connector_response: None,
                        raw_connector_response: None,
                        raw_connector_request: None,
                        typed_connector_request: None,
                    }),
                    ..router_data
                });
            }
        }

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status: attempt_status,
                ..router_data.resource_common_data
            },
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(order_id),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(cf_payment_id),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            ..router_data
        })
    }
}
