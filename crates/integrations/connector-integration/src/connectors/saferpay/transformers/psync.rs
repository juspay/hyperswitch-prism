use super::*;

// =============================================================================
// PSYNC — `Inquire`
// =============================================================================

/// PSync body: `POST /Payment/v1/Transaction/Inquire`.
///
/// A sync is strictly read-only. The 3DS second leg is the settle `Authorize`.
#[derive(Debug, Clone, Serialize)]
pub struct SaferpayPSyncRequest {
    #[serde(rename = "RequestHeader")]
    pub request_header: SaferpayRequestHeader,
    #[serde(rename = "TransactionReference")]
    pub transaction_reference: SaferpayTransactionReference,
}

type SyncRouterData = RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<SaferpayRouterData<SyncRouterData, T>> for SaferpayPSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(item: SaferpayRouterData<SyncRouterData, T>) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = SaferpayAuthType::try_from(&router_data.connector_config)?;

        let transaction_id = router_data
            .request
            .connector_transaction_id
            .get_connector_transaction_id()
            .map_err(|_| missing_field("connector_transaction_id"))?;

        Ok(Self {
            request_header: SaferpayRequestHeader::new(
                &auth,
                payment_request_id(&router_data.resource_common_data),
            ),
            transaction_reference: SaferpayTransactionReference { transaction_id },
        })
    }
}

/// The newtype only gives the macro framework a distinct response type per flow.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SaferpayPSyncResponse(pub SaferpayPaymentsResponse);

impl TryFrom<ResponseRouterData<SaferpayPSyncResponse, Self>> for SyncRouterData {
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<SaferpayPSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response.0;

        let transaction = response.transaction.as_ref().ok_or_else(|| {
            error_stack::report!(crate::utils::unexpected_response_fail(
                item.http_code,
                "saferpay: sync response carried no Transaction object",
            ))
        })?;

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(transaction.id.clone()),
                // A sync has no browser to redirect: the redirect instruction, if
                // any, was handed out by Authorize.
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: transaction.connector_metadata(),
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: transaction
                    .six_transaction_reference
                    .clone()
                    .or_else(|| transaction.order_id.clone()),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status: transaction.attempt_status(),
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
