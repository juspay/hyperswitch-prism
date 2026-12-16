use super::*;

// Empty request structures for GET requests that don't send request bodies
#[derive(Debug, Serialize, Default)]
pub struct StaxPSyncRequest {}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        StaxRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for StaxPSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        _item: StaxRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self::default())
    }
}
pub type StaxPSyncResponse = StaxPaymentResponse;

// ===== PSYNC RESPONSE TRANSFORMATION =====
// PSync uses the same StaxPaymentResponse structure as Authorize
impl TryFrom<ResponseRouterData<StaxPaymentResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<StaxPaymentResponse, Self>) -> Result<Self, Self::Error> {
        let response = &item.response;
        let status = get_payment_status(response, item.http_code)?;

        // Store capture_id in metadata when pre-auth is captured (following HS pattern)
        let connector_metadata = if response.transaction_type == StaxTransactionType::PreAuth
            && response.is_captured != 0
        {
            response.child_captures.first().map(|child_captures| {
                serde_json::json!(StaxMetaData {
                    capture_id: child_captures.id.clone()
                })
            })
        } else {
            None
        };

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(response.id.clone()),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: None,
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
