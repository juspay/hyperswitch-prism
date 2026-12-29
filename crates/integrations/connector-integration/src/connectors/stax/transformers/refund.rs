use super::*;

pub type StaxRefundResponse = StaxPaymentResponse;

// ===== REFUND REQUEST =====
/// Request structure for refunding a settled transaction
///
/// # Amount Handling
/// Note: Stax API expects amounts in dollars (major units).
/// We convert from MinorUnit (cents) to FloatMajorUnit (dollars) at the API boundary.
#[derive(Debug, Serialize)]
pub struct StaxRefundRequest {
    /// Refund amount in dollars (converted from MinorUnit).
    pub total: FloatMajorUnit,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        StaxRouterData<RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>, T>,
    > for StaxRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: StaxRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let converter = FloatMajorUnitForConnector;
        let total = converter
            .convert(&item.router_data.request.refund_money)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: Default::default(),
            })?;

        Ok(Self { total })
    }
}

// ===== REFUND RESPONSE =====
// CRITICAL: Stax returns the PARENT transaction with refund as a child in child_transactions array
// We reuse StaxPaymentResponse since the structure is identical
// The key is to extract and validate the refund child transaction

impl TryFrom<ResponseRouterData<StaxPaymentResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<StaxPaymentResponse, Self>) -> Result<Self, Self::Error> {
        let response = &item.response;

        // Convert refund amount to FloatMajorUnit for filtering (like HS does)
        let converter = FloatMajorUnitForConnector;
        let refund_amount = converter
            .convert(&item.router_data.request.refund_money)
            .change_context(crate::utils::response_handling_fail_for_connector(
                item.http_code,
                "stax",
            ))?;

        // MUST find and validate child transaction with type="refund"
        // Following HS pattern: filter by amount and find most recent by created_at
        let refund_status = get_refund_status(response, refund_amount, item.http_code)?;

        // Extract refund ID from the child transaction
        let connector_refund_id = extract_refund_id(response, refund_amount, item.http_code)?;

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
}

fn get_refund_status(
    response: &StaxPaymentResponse,
    refund_amount: FloatMajorUnit,
    http_status: u16,
) -> Result<RefundStatus, error_stack::Report<ConnectorError>> {
    // Following HS pattern: filter by amount, then find most recent by created_at
    let filtered_refunds: Vec<&ChildTransaction> = response
        .child_transactions
        .iter()
        .filter(|child| {
            child.transaction_type == StaxTransactionType::Refund
                && (child.total == Some(refund_amount))
        })
        .collect();

    let mut refund_child = filtered_refunds.first().ok_or_else(|| {
        error_stack::report!(crate::utils::response_handling_fail_for_connector(
            http_status,
            "stax"
        ))
        .attach_printable("No refund child transaction found with matching amount")
    })?;

    // Find most recent refund by comparing created_at timestamps
    for child in filtered_refunds.iter() {
        if let (Some(child_created_at), Some(current_created_at)) =
            (&child.created_at, &refund_child.created_at)
        {
            if child_created_at > current_created_at {
                refund_child = child;
            }
        }
    }

    if refund_child.success {
        Ok(RefundStatus::Success)
    } else {
        Ok(RefundStatus::Failure)
    }
}

fn extract_refund_id(
    response: &StaxPaymentResponse,
    refund_amount: FloatMajorUnit,
    http_status: u16,
) -> Result<String, error_stack::Report<ConnectorError>> {
    // Following HS pattern: filter by amount, then find most recent by created_at
    let filtered_refunds: Vec<&ChildTransaction> = response
        .child_transactions
        .iter()
        .filter(|child| {
            child.transaction_type == StaxTransactionType::Refund
                && (child.total == Some(refund_amount))
        })
        .collect();

    let mut refund_child = filtered_refunds.first().ok_or_else(|| {
        error_stack::report!(crate::utils::response_handling_fail_for_connector(
            http_status,
            "stax"
        ))
        .attach_printable("No refund child transaction found with matching amount")
    })?;

    // Find most recent refund by comparing created_at timestamps
    for child in filtered_refunds.iter() {
        if let (Some(child_created_at), Some(current_created_at)) =
            (&child.created_at, &refund_child.created_at)
        {
            if child_created_at > current_created_at {
                refund_child = child;
            }
        }
    }

    Ok(refund_child.id.clone())
}
