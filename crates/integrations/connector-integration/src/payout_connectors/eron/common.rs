use crate::utils::validation::{is_ascii_digits_in_range, is_non_blank_with_max_length};
use common_utils::errors::CustomResult;
use domain_types::{
    errors::{IntegrationError, IntegrationErrorContext},
    payment_method_data::PaymentMethodDataTypes,
    payouts::payouts_types::PayoutTransferRequest,
};
use error_stack::Report;
use hyperswitch_masking::{PeekInterface, Secret};

pub(super) const DOC_URL: &str = "https://docs.eroninternational.com/api-reference/cashouts-api/banks-and-countries-validations/america/chile";

pub(super) fn context(message: impl Into<String>) -> IntegrationErrorContext {
    IntegrationErrorContext {
        doc_url: Some(DOC_URL.into()),
        ..crate::utils::integration_ctx(
            message,
            "Supply Chile TES bank details matching Eron's cashout requirements",
        )
    }
}

pub(super) fn missing(field_name: &'static str) -> Report<IntegrationError> {
    IntegrationError::MissingRequiredField {
        field_name,
        context: context("Required Eron payout field is absent"),
    }
    .into()
}

pub(super) fn invalid(field_name: &'static str, message: &str) -> Report<IntegrationError> {
    IntegrationError::InvalidDataFormat {
        field_name,
        context: context(message),
    }
    .into()
}

pub(super) fn unsupported(message: &str) -> Report<IntegrationError> {
    IntegrationError::NotSupported {
        message: message.into(),
        connector: "eron",
        context: context(message),
    }
    .into()
}

pub(super) fn validate_transfer_request<T: PaymentMethodDataTypes>(
    request: &PayoutTransferRequest<T>,
) -> Result<(), Report<IntegrationError>> {
    if request.connector_payout_id.is_some() {
        return Err(unsupported(
            "A submitted Eron cashout must be queried with Get, not submitted again",
        ));
    }
    Ok(())
}

pub(super) fn validate_external_id(
    value: &str,
    field_name: &'static str,
) -> CustomResult<(), IntegrationError> {
    if !is_non_blank_with_max_length(value, 100) {
        return Err(invalid(
            field_name,
            "Eron external_id must contain 1 to 100 characters",
        ));
    }
    Ok(())
}

pub(super) fn validate_bank_code(value: &str) -> CustomResult<(), IntegrationError> {
    if !is_ascii_digits_in_range(value, 3..=3) || value == "000" {
        return Err(invalid(
            "payout_method_data.tes.bank_code",
            "Use Eron's three-digit Chile bank code, preserving leading zeros",
        ));
    }
    Ok(())
}

pub(super) fn validate_bank_account(value: &Secret<String>) -> CustomResult<(), IntegrationError> {
    if !is_ascii_digits_in_range(value.peek(), 6..=16) {
        return Err(invalid(
            "payout_method_data.tes.bank_account_number",
            "Chile bank accounts must contain 6 to 16 ASCII digits",
        ));
    }
    Ok(())
}

pub(super) fn validate_beneficiary_name(
    value: &Secret<String>,
) -> CustomResult<(), IntegrationError> {
    if !is_non_blank_with_max_length(value.peek(), 100) {
        return Err(invalid(
            "payout_method_data.tes.account_holder_name",
            "Beneficiary name must contain 1 to 100 characters",
        ));
    }
    Ok(())
}
