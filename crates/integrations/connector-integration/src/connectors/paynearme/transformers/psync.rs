use super::*;

/// PSync request — `POST /find_payment`.
#[derive(Debug, Serialize)]
#[serde(transparent)]
pub struct PaynearmeSyncRequest(pub PaynearmePaymentLookupRequest);

type SyncRouterData = RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<PaynearmeRouterData<SyncRouterData, T>> for PaynearmeSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(item: PaynearmeRouterData<SyncRouterData, T>) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = PaynearmeAuthType::try_from(&router_data.connector_config)?;
        let pnm_payment_identifier = router_data
            .request
            .connector_transaction_id
            .get_connector_transaction_id()
            .map_err(|_| IntegrationError::MissingConnectorTransactionID { context: context() })?;
        Ok(Self(PaynearmePaymentLookupRequest::build(
            &auth,
            pnm_payment_identifier,
        )?))
    }
}

/// PSync response — `POST /find_payment`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PaynearmeSyncResponse(pub PaynearmePaymentEnvelope);

impl TryFrom<ResponseRouterData<PaynearmeSyncResponse, Self>> for SyncRouterData {
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PaynearmeSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response.0;

        let payment = match (response.is_ok(), response.payment.as_ref()) {
            (true, Some(payment)) => payment,
            _ => {
                return Ok(Self {
                    response: Err(build_error_response(
                        item.http_code,
                        Some(FlowStatus::Payment(AttemptStatus::Pending)),
                        response.response_code.as_deref(),
                        &response.errors,
                        response.transaction_id(),
                    )),
                    resource_common_data: PaymentFlowData {
                        status: AttemptStatus::Pending,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                })
            }
        };

        let status = payment.attempt_status();
        let resource_id = payment
            .resource_id()
            .unwrap_or_else(|| item.router_data.request.connector_transaction_id.clone());
        // `pnm_order_identifier`, the same reference id Authorize reported
        // (§7.3), taken from `connector_order_id` — which the sync request
        // carries as `connector_order_reference_id`
        // (`domain_types/src/types.rs:6004`). It is deliberately **not**
        // `payment.site_payment_identifier`: that is merely the echo of our own
        // attempt reference, and reporting it here made the same payment come
        // back with a different `connector_response_reference_id` depending on
        // whether Authorize or PSync was the last call. When the caller sent no
        // order reference there is nothing new to report, and `None` says so
        // rather than contradicting what Authorize already recorded.
        let order_identifier = item
            .router_data
            .resource_common_data
            .connector_order_id
            .clone();

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id,
                redirection_data: None,
                mandate_reference: None,
                // `/find_payment` carries no order id, and the card token is never
                // copied into `connector_metadata` (see `order_connector_metadata`).
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: order_identifier,
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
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
