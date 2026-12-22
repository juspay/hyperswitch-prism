use super::*;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonPaymentsCancelRequest {
    api_operation: NoonApiOperations,
    order: NoonActionOrder,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        NoonRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for NoonPaymentsCancelRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: NoonRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let order = NoonActionOrder {
            id: item.router_data.request.connector_transaction_id.clone(),
        };
        Ok(Self {
            api_operation: NoonApiOperations::Reverse,
            order,
        })
    }
}

/// Response to a `REVERSE` (Void). Same envelope as every order response; only the
/// status interpretation differs.
#[derive(Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NoonVoidResponse(pub NoonPaymentsResponse);

impl TryFrom<ResponseRouterData<NoonVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<NoonVoidResponse, Self>) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response: NoonVoidResponse(NoonPaymentsResponse { result }),
            router_data,
            http_code,
        } = item;

        // Noon answers a REVERSE that did not release the hold with the order still
        // AUTHORIZED: the reverse failed (spec ## Webhook Events, Reverse: AUTHORIZED =
        // reverse failed). The shared mapper would report that as a successful Authorized
        // response, so it is handled here.
        let (status, response, connector_response, amount_captured) = match result.order.status {
            NoonPaymentStatus::Authorized => {
                let NoonPaymentsResponseResult {
                    order, transaction, ..
                } = result;
                // Forward the gateway advice code and raw message, as the shared mapper does.
                let (network_advice_code, network_error_message) = transaction
                    .map(|transaction| (transaction.advice_code, transaction.raw_external_message))
                    .unwrap_or((None, None));
                (
                    AttemptStatus::VoidFailed,
                    Err(ErrorResponse {
                        code: if order.error_code == 0 {
                            NO_ERROR_CODE.to_string()
                        } else {
                            order.error_code.to_string()
                        },
                        message: order
                            .error_message
                            .clone()
                            .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                        reason: order.error_message.clone(),
                        status_code: http_code,
                        attempt_status: Some(FlowStatus::Payment(AttemptStatus::VoidFailed)),
                        connector_transaction_id: Some(order.id.to_string()),
                        network_advice_code,
                        network_decline_code: None,
                        network_error_message,
                        typed_connector_response: None,
                        raw_connector_response: None,
                        raw_connector_request: None,
                        typed_connector_request: None,
                    }),
                    None,
                    None,
                )
            }
            // REVERSED / PARTIALLY_REVERSED map to Voided; every other status follows the
            // shared order-status mapping.
            NoonPaymentStatus::Initiated
            | NoonPaymentStatus::PaymentInfoAdded
            | NoonPaymentStatus::Authenticated
            | NoonPaymentStatus::ThreeDsEnrollInitiated
            | NoonPaymentStatus::ThreeDsEnrollChecked
            | NoonPaymentStatus::ThreeDsResultVerified
            | NoonPaymentStatus::Captured
            | NoonPaymentStatus::PartiallyCaptured
            | NoonPaymentStatus::PartiallyRefunded
            | NoonPaymentStatus::Refunded
            | NoonPaymentStatus::Reversed
            | NoonPaymentStatus::PartiallyReversed
            | NoonPaymentStatus::Cancelled
            | NoonPaymentStatus::Expired
            | NoonPaymentStatus::Failed
            | NoonPaymentStatus::Rejected
            | NoonPaymentStatus::Pending
            | NoonPaymentStatus::MarkedForReview
            | NoonPaymentStatus::Locked
            | NoonPaymentStatus::Unknown => {
                let NoonPaymentsResponseOutcome {
                    status,
                    response,
                    connector_response,
                    amount_captured,
                } = map_noon_payments_response(
                    result,
                    &router_data.resource_common_data,
                    http_code,
                );
                (status, response, connector_response, amount_captured)
            }
        };

        let resource_common_data = router_data.resource_common_data;
        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                connector_response: connector_response
                    .or(resource_common_data.connector_response.clone()),
                captured_money: amount_captured.or(resource_common_data.captured_money.clone()),
                ..resource_common_data
            },
            response,
            ..router_data
        })
    }
}
