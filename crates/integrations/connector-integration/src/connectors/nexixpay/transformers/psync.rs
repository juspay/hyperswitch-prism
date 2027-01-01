use super::*;

// ===== PSYNC FLOW STRUCTURES =====

// Empty request structure for GET-based sync
#[derive(Debug, Serialize)]
pub struct NexixpaySyncRequest;

impl TryFrom<&RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>>
    for NexixpaySyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        _item: &RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
    ) -> Result<Self, Self::Error> {
        // Empty request for GET-based sync - operation_id extracted from URL
        Ok(Self)
    }
}

// PSync response structure - single operation object
// CRITICAL: GET /operations/{operation_id} returns a single operation, not an order with operations array
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NexixpaySyncResponse {
    pub order_id: String,
    pub operation_id: String,
    pub operation_result: NexixpayPaymentStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operation_type: Option<NexixpayOperationType>,
    /// Carries `authorizationStatus`, the issuer response code surfaced on a failed operation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub additional_data: Option<NexixpayAdditionalData>,
}

// Response transformer implementation for PSync
impl TryFrom<ResponseRouterData<NexixpaySyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<NexixpaySyncResponse, Self>) -> Result<Self, Self::Error> {
        // An unknown operationResult retains the previous status (never terminal). PENDING is
        // read against the operation type, so a capture or cancel still in flight is not
        // reported as needing authentication (`get_sync_attempt_status`).
        let status = get_sync_attempt_status(
            item.response.operation_type.as_ref(),
            item.response.operation_result.clone(),
            item.router_data.resource_common_data.status,
        );

        // A 2xx whose operationResult is a failure is an error response (Hyperswitch
        // PSync: Failure -> Err(get_error_response)).
        if status == AttemptStatus::Failure {
            return Ok(Self {
                response: Err(nexixpay_operation_failure_response(
                    &item.response.operation_result,
                    &item.response.order_id,
                    item.response.additional_data.as_ref(),
                    item.http_code,
                    AttemptStatus::Failure,
                )),
                resource_common_data: PaymentFlowData {
                    status,
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            });
        }

        let resource_id = ResponseId::ConnectorTransactionId(item.response.order_id.clone());

        let connector_metadata = item
            .router_data
            .request
            .connector_feature_data
            .as_ref()
            .map(|secret| secret.peek().clone());

        let mandate_reference = if item.router_data.request.is_mandate_payment() {
            item.router_data
                .request
                .mandate_reference
                .as_ref()
                .map(|m| {
                    Box::new(MandateReference {
                        connector_mandate_id: m.connector_mandate_id.clone().map(Into::into),
                        payment_method_id: m.payment_method_id.clone().map(Into::into),
                        connector_mandate_request_reference_id: m
                            .connector_mandate_request_reference_id
                            .clone()
                            .map(Into::into),
                        mandate_metadata: None,
                    })
                })
        } else {
            None
        };

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id,
                redirection_data: None,
                mandate_reference,
                connector_metadata,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(item.response.order_id.clone()),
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

/// Maps a notification onto its UCS event. Nexi has no event-type field: the event is
/// `operationType` x `operationResult` (spec: ## Webhook Events, Event Types). `None` means
/// the pair is not a supported event.
/// Attempt status of a PSync (`GET /operations/{operationId}`).
///
/// `PENDING` means different things per operation. On an authorization the cardholder still
/// has to authenticate, and PSync *can* hand back the ACS redirect, so `AuthenticationPending`
/// is right. On a capture, void, cancel or refund operation the payment is already authorized
/// and the operation is merely in flight -- reporting `AuthenticationPending` there would move
/// an accepted capture back to authentication. `operation_type` decides, as it does for
/// notifications in [`get_webhook_attempt_status`].
pub fn get_sync_attempt_status(
    operation_type: Option<&NexixpayOperationType>,
    status: NexixpayPaymentStatus,
    prev_status: AttemptStatus,
) -> AttemptStatus {
    match (operation_type, &status) {
        (
            Some(
                NexixpayOperationType::Capture
                | NexixpayOperationType::Void
                | NexixpayOperationType::Cancel
                | NexixpayOperationType::Refund,
            ),
            NexixpayPaymentStatus::Pending,
        ) => AttemptStatus::Pending,
        _ => get_payment_attempt_status(status, prev_status),
    }
}
