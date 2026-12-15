use super::*;

// Helper function to determine payment flow type from merchant transaction ID
fn get_payment_flow_type(
    merchant_txn_id: &str,
) -> Result<WorldpayvantivPaymentFlow, Report<ConnectorError>> {
    let merchant_txn_id_lower = merchant_txn_id.to_lowercase();
    if merchant_txn_id_lower.contains("auth") {
        Ok(WorldpayvantivPaymentFlow::Auth)
    } else if merchant_txn_id_lower.contains("sale") {
        Ok(WorldpayvantivPaymentFlow::Sale)
    } else if merchant_txn_id_lower.contains("voidpc") {
        Ok(WorldpayvantivPaymentFlow::VoidPC)
    } else if merchant_txn_id_lower.contains("void") {
        Ok(WorldpayvantivPaymentFlow::Void)
    } else if merchant_txn_id_lower.contains("capture") {
        Ok(WorldpayvantivPaymentFlow::Capture)
    } else {
        Err(Report::new(ConnectorError::UnexpectedResponseError {
            context: ResponseTransformationErrorContext {
                http_status_code: None,
                additional_context: Some(format!(
                    "Unable to determine payment flow type from merchant transaction ID: {merchant_txn_id}"
                )),
            },
        }))
    }
}

// Helper function to determine attempt status based on payment flow and Vantiv response status
fn determine_attempt_status_for_psync(
    payment_status: PaymentStatus,
    merchant_txn_id: &str,
    current_status: common_enums::AttemptStatus,
) -> Result<common_enums::AttemptStatus, Report<ConnectorError>> {
    let flow_type = get_payment_flow_type(merchant_txn_id)?;

    match payment_status {
        PaymentStatus::ProcessedSuccessfully => match flow_type {
            WorldpayvantivPaymentFlow::Sale | WorldpayvantivPaymentFlow::Capture => {
                Ok(common_enums::AttemptStatus::Charged)
            }
            WorldpayvantivPaymentFlow::Auth => Ok(common_enums::AttemptStatus::Authorized),
            WorldpayvantivPaymentFlow::Void => Ok(common_enums::AttemptStatus::Voided),
            WorldpayvantivPaymentFlow::VoidPC => Ok(common_enums::AttemptStatus::VoidedPostCapture),
        },
        PaymentStatus::TransactionDeclined => match flow_type {
            WorldpayvantivPaymentFlow::Sale | WorldpayvantivPaymentFlow::Capture => {
                Ok(common_enums::AttemptStatus::Failure)
            }
            WorldpayvantivPaymentFlow::Auth => Ok(common_enums::AttemptStatus::AuthorizationFailed),
            WorldpayvantivPaymentFlow::Void | WorldpayvantivPaymentFlow::VoidPC => {
                Ok(common_enums::AttemptStatus::VoidFailed)
            }
        },
        PaymentStatus::PaymentStatusNotFound
        | PaymentStatus::NotYetProcessed
        | PaymentStatus::StatusUnavailable => Ok(current_status),
    }
}

// Step 94-98: TryFrom for PSync response
impl TryFrom<ResponseRouterData<VantivSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<VantivSyncResponse, Self>) -> Result<Self, Self::Error> {
        let status = if let Some(merchant_txn_id) = item
            .response
            .payment_detail
            .as_ref()
            .and_then(|detail| detail.merchant_txn_id.as_ref())
        {
            determine_attempt_status_for_psync(
                item.response.payment_status,
                merchant_txn_id,
                item.router_data.resource_common_data.status,
            )?
        } else {
            // Without a transaction reference, preserve the status instead of guessing the flow.
            item.router_data.resource_common_data.status
        };

        let payments_response = PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(
                item.response
                    .payment_id
                    .map(|id| id.to_string())
                    .unwrap_or_else(|| "unknown".to_string()),
            ),
            redirection_data: None,
            mandate_reference: None,
            connector_metadata: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: item
                .response
                .payment_detail
                .as_ref()
                .and_then(|detail| detail.merchant_txn_id.clone()),
            incremental_authorization_allowed: None,
            status_code: item.http_code,
            splits: None,
            payment_account_reference: None,
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            response: Ok(payments_response),
            ..item.router_data
        })
    }
}
