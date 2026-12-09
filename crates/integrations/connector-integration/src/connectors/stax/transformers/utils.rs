use super::*;

pub(super) fn get_payment_status(
    response: &StaxPaymentResponse,
    http_status: u16,
) -> Result<AttemptStatus, error_stack::Report<ConnectorError>> {
    let mut status = if !response.success {
        AttemptStatus::Failure
    } else {
        match response.transaction_type {
            StaxTransactionType::PreAuth => match response.is_captured {
                0 => AttemptStatus::Authorized,
                _ => AttemptStatus::Charged,
            },
            StaxTransactionType::Charge => AttemptStatus::Charged,
            _ => {
                return Err(error_stack::report!(
                    crate::utils::response_handling_fail_for_connector(http_status, "stax")
                )
                .attach_printable("Unsupported transaction type"))
            }
        }
    };

    if response.is_voided {
        status = AttemptStatus::Voided;
    }

    Ok(status)
}

/// Extract the Stax `payment_method_id` (saved card/bank token) from a
/// SetupMandate or RepeatPayment request. Stax uses the same token for both
/// setup and subsequent merchant-initiated charges, so this helper centralizes
/// the resolution logic: prefer an explicit PaymentMethodToken, otherwise pull
/// the connector_mandate_id threaded in by a previous SetupRecurring.
pub(super) fn extract_stax_mandate_token<T: PaymentMethodDataTypes>(
    payment_method_data: &PaymentMethodData<T>,
    mandate_reference: Option<&MandateReferenceId>,
) -> Result<String, error_stack::Report<IntegrationError>> {
    let resolved_token = match payment_method_data {
        PaymentMethodData::PaymentMethodToken(t) => Some(t.token.peek().to_string()),
        _ => match mandate_reference {
            Some(MandateReferenceId::ConnectorMandateId(c)) => c.get_connector_mandate_id(),
            _ => None,
        },
    };

    match resolved_token {
        Some(token) => Ok(token),
        None => match payment_method_data {
            PaymentMethodData::Card(_) | PaymentMethodData::BankDebit(_) => {
                Err(IntegrationError::MissingRequiredField {
                    field_name: "payment_method_token (from PaymentMethodToken flow) or connector_mandate_id (for saved payment methods)",
                    context: Default::default(),
                }
                .into())
            }
            _ => Err(IntegrationError::NotImplemented(
                "Only card and ACH bank debit payments are supported for Stax".to_string(),
                Default::default(),
            )
            .into()),
        },
    }
}
