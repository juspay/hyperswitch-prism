use super::*;

// =============================================================================
// VOID / CANCEL
// =============================================================================

/// `POST /Payment/v1/Transaction/Cancel`. Full void only — the wire format has
/// neither an `Amount` nor a cancellation-reason field.
#[derive(Debug, Clone, Serialize)]
pub struct SaferpayVoidRequest {
    #[serde(rename = "RequestHeader")]
    pub request_header: SaferpayRequestHeader,
    #[serde(rename = "TransactionReference")]
    pub transaction_reference: SaferpayTransactionReference,
}

type VoidRouterData = RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<SaferpayRouterData<VoidRouterData, T>> for SaferpayVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(item: SaferpayRouterData<VoidRouterData, T>) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = SaferpayAuthType::try_from(&router_data.connector_config)?;

        Ok(Self {
            request_header: SaferpayRequestHeader::new(
                &auth,
                payment_request_id(&router_data.resource_common_data),
            ),
            transaction_reference: SaferpayTransactionReference {
                transaction_id: router_data.request.connector_transaction_id.clone(),
            },
        })
    }
}

/// The Cancel response has **no `Status` field**: HTTP 200 *is* the success signal.
/// A later `Inquire` reports `CANCELED`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaferpayVoidResponse {
    #[serde(rename = "ResponseHeader")]
    pub response_header: Option<SaferpayResponseHeader>,
    #[serde(rename = "TransactionId")]
    pub transaction_id: Option<String>,
    #[serde(rename = "OrderId")]
    pub order_id: Option<String>,
    #[serde(rename = "Date")]
    pub date: Option<String>,
}

impl TryFrom<ResponseRouterData<SaferpayVoidResponse, Self>> for VoidRouterData {
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<SaferpayVoidResponse, Self>) -> Result<Self, Self::Error> {
        let response = item.response;
        let transaction_id = response
            .transaction_id
            .clone()
            .unwrap_or_else(|| item.router_data.request.connector_transaction_id.clone());

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(transaction_id),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: response.order_id.clone(),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status: AttemptStatus::Voided,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
