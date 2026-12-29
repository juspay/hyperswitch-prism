use super::*;

fn get_psync_razorpay_payment_status(razorpay_status: RazorpayStatus) -> AttemptStatus {
    match razorpay_status {
        RazorpayStatus::Created => AttemptStatus::Pending,
        RazorpayStatus::Authorized => AttemptStatus::Authorized,
        RazorpayStatus::Captured => AttemptStatus::Charged,
        RazorpayStatus::Refunded => AttemptStatus::AutoRefunded,
        RazorpayStatus::Failed => AttemptStatus::Failure,
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RazorpayV2OrderPaymentsCollectionResponse {
    pub entity: String,
    pub count: i32,
    pub items: Vec<RazorpayV2PaymentsResponse>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RazorpayV2SyncResponse {
    PaymentResponse(Box<RazorpayV2PaymentsResponse>),
    OrderPaymentsCollection(RazorpayV2OrderPaymentsCollectionResponse),
}

impl
    ForeignTryFrom<(
        RazorpayV2SyncResponse,
        Self,
        u16,
        Vec<u8>, // raw_response
    )> for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = ConnectorError;

    fn foreign_try_from(
        (sync_response, data, _status_code, _raw_response): (
            RazorpayV2SyncResponse,
            Self,
            u16,
            Vec<u8>,
        ),
    ) -> Result<Self, Self::Error> {
        // Extract the payment response from either format
        let payment_response = match sync_response {
            RazorpayV2SyncResponse::PaymentResponse(payment) => *payment,
            RazorpayV2SyncResponse::OrderPaymentsCollection(collection) => {
                // Get the first (and typically only) payment from the collection
                collection.items.into_iter().next().ok_or(
                    crate::utils::response_handling_fail_for_connector(_status_code, "razorpayv2"),
                )?
            }
        };

        // Map Razorpay payment status to internal status, preserving original status
        let status = get_psync_razorpay_payment_status(payment_response.status);

        let payments_response_data = match payment_response.status {
            RazorpayStatus::Created
            | RazorpayStatus::Authorized
            | RazorpayStatus::Captured
            | RazorpayStatus::Refunded => Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(payment_response.id),
                redirection_data: None,
                connector_metadata: None,
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: payment_response.order_id,
                incremental_authorization_allowed: None,
                status_code: _status_code,
                splits: None,
                payment_account_reference: None,
            }),
            RazorpayStatus::Failed => Err(ErrorResponse {
                code: payment_response
                    .error_code
                    .unwrap_or_else(|| consts::NO_ERROR_CODE.to_string()),
                message: payment_response
                    .error_description
                    .unwrap_or_else(|| consts::NO_ERROR_MESSAGE.to_string()),
                reason: payment_response.error_reason,
                status_code: _status_code,
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: Some(payment_response.id),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            }),
        };

        Ok(Self {
            response: payments_response_data,
            resource_common_data: PaymentFlowData {
                status,
                ..data.resource_common_data.clone()
            },
            ..data
        })
    }
}
