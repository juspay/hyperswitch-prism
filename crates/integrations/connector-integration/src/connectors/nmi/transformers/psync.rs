use super::*;

// ===== PAYMENT SYNC (PSYNC) REQUEST =====

#[derive(Debug, Serialize)]
pub struct NmiSyncRequest {
    security_key: Secret<String>,
    order_id: String, // Uses attempt_id, NOT connector_transaction_id
}

// Implementation for NmiRouterData wrapper (needed by macros)
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::super::NmiRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for NmiSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::super::NmiRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = NmiAuthType::try_from(&router_data.connector_config)?;

        // PSync uses attempt_id as order_id (NOT connector_transaction_id)
        // The connector_transaction_id contains the attempt_id for sync operations
        let order_id = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        Ok(Self {
            security_key: auth.api_key,
            order_id,
        })
    }
}

impl TryFrom<ResponseRouterData<SyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<SyncResponse, Self>) -> Result<Self, Self::Error> {
        let response = &item.response;

        // Get the requested transaction_id to find the correct transaction
        let requested_transaction_id = item
            .router_data
            .request
            .connector_transaction_id
            .get_connector_transaction_id()
            .change_context(ConnectorError::ResponseDeserializationFailed {
                context: Default::default(),
            })?;

        // Find the transaction matching the requested transaction_id
        // If not found, use the most recent one (last in list)
        let transaction = response
            .transaction
            .iter()
            .find(|txn| txn.transaction_id == requested_transaction_id)
            .or_else(|| {
                // Log when using fallback to most recent transaction
                if let Some(last_txn) = response.transaction.last() {
                    tracing::warn!(
                        requested_txn = %requested_transaction_id,
                        fallback_txn = %last_txn.transaction_id,
                        "PSync: Transaction not found in response, using most recent transaction instead"
                    );
                }
                response.transaction.last()
            });

        // Handle empty response (NMI has no record of the order) or transaction data
        let (status, transaction_id) = if let Some(transaction) = transaction {
            // Map condition field from XML to AttemptStatus using NmiStatus enum
            let status = AttemptStatus::from(NmiStatus::from(transaction.condition.clone()));
            (status, Some(transaction.transaction_id.clone()))
        } else {
            // Empty XML response: NMI has no record of this order, so it is telling us nothing about
            // the attempt. Report Unspecified rather than inventing a status -- it reaches the router
            // as PaymentStatus::UNSPECIFIED, which resolves to the attempt's existing status. Claiming
            // AuthenticationPending here happened to suit the 3DS flow (where the attempt already is
            // authentication-pending), but it is wrong for every other way an order goes unknown to
            // NMI -- e.g. an attempt that never reached the connector at all.
            (AttemptStatus::Unspecified, None)
        };

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: transaction_id
                    .map(ResponseId::ConnectorTransactionId)
                    .unwrap_or(ResponseId::NoResponseId),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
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
