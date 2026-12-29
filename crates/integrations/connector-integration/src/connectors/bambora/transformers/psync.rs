use super::*;

pub type BamboraPSyncResponse = BamboraPaymentsResponse;

// PSync uses GET request, so no request body is needed
#[derive(Debug, Serialize)]
pub struct BamboraSyncRequest;

impl TryFrom<&RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>>
    for BamboraSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        _item: &RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
    ) -> Result<Self, Self::Error> {
        // GET request - no body needed
        Ok(Self)
    }
}

// PSync Response Transformation
// The GET /payments/{transId} endpoint returns the same structure as authorization
impl TryFrom<ResponseRouterData<BamboraPaymentsResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<BamboraPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // Status mapping using Bambora's payment_type field for accuracy
        // payment_type indicates the actual transaction state:
        // "P" = Payment (auto-captured or completed)
        // "PA" = Pre-authorization (authorized, not captured)
        // "PAC" = Pre-auth completion (captured)
        let is_approved = item.response.approved == "1";

        let status = if is_approved {
            // Use payment_type to determine if captured or just authorized
            match item.response.payment_type {
                BamboraPaymentType::PreAuth => AttemptStatus::Authorized, // Pre-auth only
                BamboraPaymentType::Payment | BamboraPaymentType::PreAuthCompletion => {
                    AttemptStatus::Charged // Payment or Pre-auth completion
                }
                BamboraPaymentType::VoidPayment | BamboraPaymentType::VoidRefund => {
                    AttemptStatus::Voided // Void types map to Voided status
                }
                BamboraPaymentType::Return => {
                    // Return/Refund is handled separately in refund flows
                    // If seen in PSync, mark as pending for investigation
                    AttemptStatus::Pending
                }
            }
        } else {
            // For failed transactions, check if it was meant to be auto-capture or manual
            let is_auto_capture = item
                .router_data
                .request
                .capture_method
                .map(|cm| matches!(cm, common_enums::CaptureMethod::Automatic))
                .unwrap_or(true);

            if is_auto_capture {
                AttemptStatus::Failure
            } else {
                AttemptStatus::AuthorizationFailed
            }
        };

        let response = if is_approved {
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(item.response.id.clone()),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(item.response.order_number.clone()),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            })
        } else {
            Err(ErrorResponse {
                code: item.response.message_id.clone(),
                message: item.response.message.clone(),
                reason: Some(item.response.message.clone()),
                status_code: item.http_code,
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: Some(item.response.id.clone()),
                network_advice_code: None,
                network_decline_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        };

        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
