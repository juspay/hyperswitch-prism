use super::*;

// ============================================================================
// Void (Pre-Auth Void) — V3 POST /pg/orders/:orderid/authorization
// ============================================================================

/// Cashfree V3 void request body — action: "VOID"
#[derive(Debug, Serialize)]
pub struct CashfreeVoidRequest {
    pub action: String, // "VOID"
}

/// Cashfree V3 void response — same shape as capture response
#[derive(Debug, Serialize, Deserialize)]
pub struct CashfreeVoidResponse {
    pub payment_status: Option<String>,
    pub cf_payment_id: Option<serde_json::Value>,
    pub order_id: Option<String>,
    pub action: Option<String>,
    pub status: Option<String>,
}

/// Status mapping for void flow per techspec section 9.5
fn map_void_payment_status(payment_status: &str) -> common_enums::AttemptStatus {
    match payment_status {
        "VOID" => common_enums::AttemptStatus::Voided,
        "FAILED" => common_enums::AttemptStatus::VoidFailed,
        "PENDING" => common_enums::AttemptStatus::Pending,
        _ => common_enums::AttemptStatus::Pending,
    }
}

// TryFrom for macro-generated CashfreeRouterData wrapper → CashfreeVoidRequest
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        crate::connectors::cashfree::CashfreeRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for CashfreeVoidRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        _wrapper: crate::connectors::cashfree::CashfreeRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            action: "VOID".to_string(),
        })
    }
}

// TryFrom for CashfreeVoidResponse → RouterDataV2 (response parsing)
impl TryFrom<ResponseRouterData<CashfreeVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<CashfreeVoidResponse, Self>) -> Result<Self, Self::Error> {
        let response = item.response;
        let router_data = item.router_data;

        // Map payment_status or action status to attempt status
        let status = response
            .payment_status
            .as_deref()
            .or(response.status.as_deref())
            .or(response.action.as_deref())
            .map(map_void_payment_status)
            .unwrap_or(common_enums::AttemptStatus::Pending);

        // Use order_id as connector_transaction_id for consistency with Cashfree APIs
        let order_id = response
            .order_id
            .as_deref()
            .unwrap_or(&router_data.request.connector_transaction_id)
            .to_string();

        let cf_payment_id = response
            .cf_payment_id
            .as_ref()
            .map(|id| id.to_string())
            .unwrap_or_default();

        Ok(Self {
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
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}
