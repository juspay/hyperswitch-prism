use super::*;

/// RSync request — the same `POST /find_payment` as PSync, keyed on the payment
/// id, because PayNearMe mints no refund identifier of its own (§8.6.3) and the
/// refund is surfaced as a nested object on the payment record.
#[derive(Debug, Serialize)]
#[serde(transparent)]
pub struct PaynearmeRefundSyncRequest(pub PaynearmePaymentLookupRequest);

type RefundSyncRouterData =
    RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<PaynearmeRouterData<RefundSyncRouterData, T>> for PaynearmeRefundSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(item: PaynearmeRouterData<RefundSyncRouterData, T>) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = PaynearmeAuthType::try_from(&router_data.connector_config)?;
        Ok(Self(PaynearmePaymentLookupRequest::build(
            &auth,
            router_data.request.connector_transaction_id.clone(),
        )?))
    }
}

/// RSync response — the same `/find_payment` envelope, read for its nested
/// `refund` object.
///
/// Limitation: `payment.refund` is a single object, so a payment carrying
/// multiple partial refunds exposes only one refund state through this API and
/// concurrent partial refunds cannot be disambiguated.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PaynearmeRefundSyncResponse(pub PaynearmePaymentEnvelope);

impl TryFrom<ResponseRouterData<PaynearmeRefundSyncResponse, Self>> for RefundSyncRouterData {
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PaynearmeRefundSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response.0;

        let payment = match (response.is_ok(), response.payment.as_ref()) {
            (true, Some(payment)) => payment,
            // Deliberately NOT split the way the Refund handler above is.
            // Refund is a write: a declared error there is PayNearMe refusing to
            // create the refund, which is terminal. RSync is a *read*, and it
            // looks up `connector_transaction_id` — the payment id (§8.6.3: the
            // payment id doubles as `connector_refund_id`, so there is no refund
            // identifier that could be unknown). A declared error here is
            // therefore about reading the *payment* and says nothing about
            // whether the refund exists; failing the refund on it would be a
            // false failure, and a false failure invites a second refund.
            // `Pending` matches what PSync does with this same condition.
            _ => {
                return Ok(Self {
                    response: Err(build_error_response(
                        item.http_code,
                        Some(FlowStatus::Refund(RefundStatus::Pending)),
                        response.response_code.as_deref(),
                        &response.errors,
                        response.transaction_id(),
                    )),
                    resource_common_data: RefundFlowData {
                        status: RefundStatus::Pending,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                })
            }
        };

        let refund_status = payment
            .refund
            .as_ref()
            .and_then(|refund| refund.refund_status.as_ref())
            .map(PaynearmeRefundStatus::refund_status)
            .unwrap_or(RefundStatus::Pending);

        let connector_refund_id = payment
            .pnm_payment_identifier
            .clone()
            .unwrap_or_else(|| item.router_data.request.connector_refund_id.clone());

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            resource_common_data: RefundFlowData {
                status: refund_status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
