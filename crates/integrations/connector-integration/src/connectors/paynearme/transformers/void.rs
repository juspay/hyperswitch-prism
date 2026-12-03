use super::*;

/// Void request — `POST /cancel_payment`. Only unprocessed payments can be
/// cancelled; for cards the window closes five minutes before the card network's
/// cutoff, after which a Refund is the correct operation.
#[derive(Debug, Serialize)]
#[serde(transparent)]
pub struct PaynearmeVoidRequest(pub PaynearmePaymentLookupRequest);

type VoidRouterData = RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<PaynearmeRouterData<VoidRouterData, T>> for PaynearmeVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(item: PaynearmeRouterData<VoidRouterData, T>) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = PaynearmeAuthType::try_from(&router_data.connector_config)?;
        Ok(Self(PaynearmePaymentLookupRequest::build(
            &auth,
            router_data.request.connector_transaction_id.clone(),
        )?))
    }
}

/// Void response — `POST /cancel_payment`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PaynearmeVoidResponse(pub PaynearmePaymentEnvelope);

impl TryFrom<ResponseRouterData<PaynearmeVoidResponse, Self>> for VoidRouterData {
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PaynearmeVoidResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response.0;
        let payment = response.payment.as_ref();

        // A `status: "ok"` that still reports `approved` means the cancellation
        // window had already closed and PayNearMe did not cancel anything —
        // that is a VoidFailed, not a success.
        let cancelled = response.is_ok()
            && payment
                .and_then(|payment| payment.payment_status.as_ref())
                .map(|status| *status == PaynearmePaymentStatus::Canceled)
                .unwrap_or(false);

        if !cancelled {
            return Ok(Self {
                response: Err(build_error_response(
                    item.http_code,
                    Some(FlowStatus::Payment(AttemptStatus::VoidFailed)),
                    response.response_code.as_deref(),
                    &response.errors,
                    response.transaction_id(),
                )),
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::VoidFailed,
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            });
        }

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(
                    item.router_data.request.connector_transaction_id.clone(),
                ),
                redirection_data: None,
                mandate_reference: None,
                // As for PSync: no order id to report and no card token to copy.
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                // The same `pnm_order_identifier` reference id as Authorize and
                // PSync (§7.3), never the echoed `site_payment_identifier`. The
                // void request carries no order reference today
                // (`domain_types/src/types.rs:6083` sets `connector_order_id:
                // None`), so this is normally `None` — no new reference rather
                // than a second, different one.
                connector_response_reference_id: item
                    .router_data
                    .resource_common_data
                    .connector_order_id
                    .clone(),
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
