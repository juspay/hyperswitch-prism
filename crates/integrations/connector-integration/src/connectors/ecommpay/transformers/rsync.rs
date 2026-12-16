use super::*;

// =============================================================================
// RSync
// =============================================================================

/// RSync reads the refund from `POST /v2/payment/status` of the original purchase, so its body
/// is the PSync body; the alias gives the RSync flow its own name in the connector macros.
pub type EcommpayRefundSyncRequest = EcommpayStatusRequest;

/// The RSync response is the signed status body of the original purchase.
pub type EcommpayRefundSyncResponse = EcommpayRawStatusResponse;

impl<T: PaymentMethodDataTypes + fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EcommpayRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for EcommpayStatusRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: EcommpayRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        // The refund is found by the request_id its acceptance returned; without it
        // no operation of the payment can be identified as this refund.
        if non_empty(Some(request.connector_refund_id.clone())).is_none() {
            return Err(error_stack::report!(
                IntegrationError::MissingConnectorRefundID {
                    context: context(
                        Some(
                            "Pass the connector_refund_id returned by Refund (the Ecommpay \
                             request_id of the refund acceptance).",
                        ),
                        STATUS_DOC_URL,
                        "Ecommpay has no refund-status endpoint; the refund is matched by \
                         operations[].request_id and no connector refund id was supplied"
                            .to_string(),
                    ),
                }
            ));
        }
        // The status is addressed by the original purchase's general.payment_id.
        let payment_id =
            non_empty(Some(request.connector_transaction_id.clone())).ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingConnectorTransactionID {
                    context: context(
                        Some(
                            "Pass the connector_transaction_id returned by Authorize (the \
                             Ecommpay general.payment_id of the refunded purchase).",
                        ),
                        STATUS_DOC_URL,
                        "Ecommpay refund status is read from /v2/payment/status of the original \
                         purchase; no connector transaction id was supplied"
                            .to_string(),
                    ),
                })
            })?;
        let auth = EcommpayAuthType::try_from(&router_data.connector_config)?;
        let mut body = Self {
            general: EcommpayGeneral {
                project_id: auth.project_id.clone(),
                payment_id,
                signature: None,
                merchant_callback_url: None,
            },
        };
        body.general.signature = Some(sign_request(&body, &auth.secret_key)?);
        Ok(body)
    }
}

/// The refund operation of a status body: type `refund` or `reversal` **and** `request_id`
/// equal to the connector refund id — never selected by array position.
fn refund_operation<'a>(
    response: &'a EcommpayStatusResponse,
    connector_refund_id: &str,
) -> Option<&'a EcommpayOperation> {
    let is_this_refund = |operation: &&EcommpayOperation| {
        matches!(
            operation.operation_type,
            EcommpayOperationType::Refund | EcommpayOperationType::Reversal
        ) && operation.request_id.as_deref() == Some(connector_refund_id)
    };
    response
        .operations
        .as_ref()
        .and_then(|operations| operations.iter().find(is_this_refund))
        .or_else(|| response.operation.as_ref().filter(is_this_refund))
}

/// A refund error carries the refund status, never a payment attempt status: a failed refund
/// must not move the payment.
fn refund_failure(mut error: ErrorResponse) -> ErrorResponse {
    error.attempt_status = Some(FlowStatus::Refund(RefundStatus::Failure));
    error
}

impl TryFrom<ResponseRouterData<EcommpayRefundSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<EcommpayRefundSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let http_code = item.http_code;
        // Nothing from an unverified body is used.
        let response = verified_status_response(
            &item.response,
            &item.router_data.connector_config,
            http_code,
        )?;
        let connector_refund_id = item.router_data.request.connector_refund_id.clone();

        let (refund_status, error) = match refund_operation(&response, &connector_refund_id) {
            Some(operation) => {
                let refund_status = map_refund_operation_status(operation.status);
                // Review rule 2: a declined refund keeps the operation's own code, message and
                // provider result.
                let error = (refund_status == RefundStatus::Failure).then(|| {
                    refund_failure(error_from_operation(
                        operation,
                        &connector_refund_id,
                        http_code,
                        None,
                    ))
                });
                (refund_status, error)
            }
            None => match response
                .last_failed_request
                .as_ref()
                .filter(|failed| failed.id.as_deref() == Some(connector_refund_id.as_str()))
            {
                // The Gate rejected this refund request without creating an operation (e.g.
                // 3283 "Refund amount more than init amount"): every error item is kept.
                Some(failed) => (
                    RefundStatus::Failure,
                    Some(refund_failure(error_from_items(
                        failed.errors.as_deref().unwrap_or(&[]),
                        &connector_refund_id,
                        http_code,
                        None,
                    ))),
                ),
                // Requirement row 30: the refund operation is not listed yet (asynchronous
                // registration) — a sync miss is never terminal.
                None => {
                    tracing::warn!(
                        "Ecommpay: no refund/reversal operation with the connector refund id \
                         in the status response; the refund stays pending"
                    );
                    (RefundStatus::Pending, None)
                }
            },
        };

        let response = match error {
            Some(error) => Err(error),
            None => Ok(RefundsResponseData {
                connector_refund_id,
                refund_status,
                status_code: http_code,
                acquirer_reference_number: None,
            }),
        };
        Ok(Self {
            response,
            resource_common_data: RefundFlowData {
                status: refund_status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
