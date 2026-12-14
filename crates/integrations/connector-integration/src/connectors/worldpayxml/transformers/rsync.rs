use super::*;

// RSync flow transformers - REUSE PSync request structure via type alias
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayxmlRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for requests::WorldpayxmlRSyncRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: WorldpayxmlRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = WorldpayxmlAuthType::try_from(&router_data.connector_config)?;

        // This could be either the connector_refund_id OR the original connector_transaction_id
        let order_code = router_data.request.connector_refund_id.clone();

        Ok(Self {
            version: API_VERSION.to_string(),
            merchant_code: auth.merchant_code,
            inquiry: requests::WorldpayxmlInquiry {
                order_inquiry: requests::WorldpayxmlOrderInquiry { order_code },
            },
        })
    }
}

/// Maps the `lastEvent` of a refund order onto a refund status.
///
/// Only the events that belong to a refund journey are mapped. `CAPTURED`/`SETTLED` are included
/// because Worldpay keeps reporting the underlying capture until the refund itself moves, so they
/// mean "the refund has not progressed yet" rather than "the refund succeeded". Anything outside
/// that journey means the response does not describe the order we asked about, so it is reported as
/// a protocol violation instead of being flattened into `Pending`, which would leave the refund
/// polling forever.
pub(super) fn map_worldpayxml_refund_status(
    last_event: &WorldpayxmlLastEvent,
    previous_status: RefundStatus,
    http_code: u16,
) -> Result<RefundStatus, ConnectorError> {
    match last_event {
        WorldpayxmlLastEvent::Refunded | WorldpayxmlLastEvent::RefundedByMerchant => {
            Ok(RefundStatus::Success)
        }
        WorldpayxmlLastEvent::SentForRefund
        | WorldpayxmlLastEvent::RefundRequested
        | WorldpayxmlLastEvent::SentForFastRefund => Ok(RefundStatus::Pending),
        WorldpayxmlLastEvent::RefundFailed => Ok(RefundStatus::Failure),
        // An expired order can no longer be refunded, so the refund will never complete.
        WorldpayxmlLastEvent::Expired => Ok(RefundStatus::Failure),
        WorldpayxmlLastEvent::Captured | WorldpayxmlLastEvent::Settled => Ok(RefundStatus::Pending),
        WorldpayxmlLastEvent::Unknown => {
            // An unrecognised event says nothing about the refund, so hold the status we already
            // had rather than reporting a terminal one.
            tracing::warn!(
                retained_status = ?previous_status,
                "worldpayxml: unknown lastEvent received; retaining previous refund status"
            );
            Ok(previous_status)
        }
        _ => Err(utils::unexpected_response_fail(
            http_code,
            "worldpayxml: lastEvent is not part of a refund lifecycle.",
        )),
    }
}

// Response transformers - RSync (REUSE PSync response structure via type alias)
impl TryFrom<ResponseRouterData<responses::WorldpayxmlRsyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<responses::WorldpayxmlRsyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        // Match on the response enum to handle both XML and JSON formats (same as PSync)
        match &item.response {
            responses::WorldpayxmlTransactionResponse::Payment(xml_response) => {
                // Process XML response
                let response = xml_response.as_ref();

                // Check for top-level error first
                if let Some(error) = &response.reply.error {
                    return Ok(Self {
                        response: Err(utils::build_error_response(
                            error.code.clone(),
                            error.message.clone(),
                            item.http_code,
                            None,
                        )),
                        ..router_data.clone()
                    });
                }

                // Extract order status
                let order_status = response.reply.order_status.as_ref().ok_or(
                    utils::response_deserialization_fail(
                        item.http_code,
                    "worldpayxml: response body did not match the expected format; confirm API version and connector documentation."),
                )?;

                // Special handling: If error exists but payment is None, return Pending (don't fail)
                if let Some(_error) = &order_status.error {
                    if order_status.payment.is_none() {
                        // Error exists but no payment data - return current status as Pending
                        let refunds_response_data = RefundsResponseData {
                            connector_refund_id: order_status.order_code.clone(),
                            refund_status: RefundStatus::Pending,
                            status_code: item.http_code,
                            acquirer_reference_number: None,
                        };

                        return Ok(Self {
                            response: Ok(refunds_response_data),
                            ..router_data.clone()
                        });
                    }
                }

                // Extract payment details
                let payment = order_status.payment.as_ref().ok_or(
                    utils::response_deserialization_fail(
                        item.http_code,
                    "worldpayxml: response body did not match the expected format; confirm API version and connector documentation."),
                )?;

                // Map status from lastEvent using refund status mapping
                let refund_status = map_worldpayxml_refund_status(
                    &payment.last_event,
                    router_data.request.refund_status,
                    item.http_code,
                )?;

                // Surface connector and issuer error details for failed refunds.
                if refund_status == RefundStatus::Failure {
                    let return_code = payment.iso8583_return_code.as_ref();
                    return Ok(Self {
                        response: Err(ErrorResponse {
                            code: return_code
                                .and_then(|code| code.code.clone())
                                .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string()),
                            message: return_code
                                .and_then(|code| code.description.clone())
                                .unwrap_or_else(|| {
                                    common_utils::consts::NO_ERROR_MESSAGE.to_string()
                                }),
                            reason: return_code.and_then(|code| code.description.clone()),
                            status_code: item.http_code,
                            attempt_status: None,
                            connector_transaction_id: Some(order_status.order_code.clone()),
                            network_decline_code: payment
                                .issuer_response_code
                                .as_ref()
                                .and_then(|code| code.code.clone()),
                            network_advice_code: None,
                            network_error_message: payment
                                .issuer_response_code
                                .as_ref()
                                .and_then(|code| code.description.clone()),
                            typed_connector_response: None,
                            raw_connector_response: None,
                            raw_connector_request: None,
                            typed_connector_request: None,
                        }),
                        ..router_data.clone()
                    });
                }

                // Build success response
                let refunds_response_data = RefundsResponseData {
                    connector_refund_id: order_status.order_code.clone(),
                    refund_status,
                    status_code: item.http_code,
                    acquirer_reference_number: None,
                };

                Ok(Self {
                    response: Ok(refunds_response_data),
                    ..router_data.clone()
                })
            }
            responses::WorldpayxmlTransactionResponse::Webhook(webhook_response) => {
                // Process order-notification body
                let order_code = webhook_response.order_code.clone();

                // Map status from PaymentStatus using refund status mapping
                let refund_status = map_worldpayxml_refund_status(
                    &webhook_response.payment_status,
                    router_data.request.refund_status,
                    item.http_code,
                )?;

                // Build success response
                let refunds_response_data = RefundsResponseData {
                    connector_refund_id: order_code,
                    refund_status,
                    status_code: item.http_code,
                    acquirer_reference_number: None,
                };

                Ok(Self {
                    response: Ok(refunds_response_data),
                    ..router_data.clone()
                })
            }
        }
    }
}
