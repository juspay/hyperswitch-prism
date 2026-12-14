use crate::utils::{
    url_utils::validate_http_url,
    validation::{is_ascii_digits_in_range, is_non_blank_with_max_length},
};
use common_enums::CountryAlpha2;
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
    if request.destination_currency != request.money.currency() {
        return Err(unsupported(
            "Eron accepts a single cashout currency; separately specified source and destination currencies require a confirmed FX contract",
        ));
    }
    if request
        .get_optional_billing_country()
        .is_some_and(|country| country != CountryAlpha2::CL)
    {
        return Err(invalid(
            "address.billing.address.country",
            "Eron Bank::Tes requires Chile beneficiary details",
        ));
    }
    for (provided, field) in [
        (request.priority.is_some(), "priority"),
        (request.source_bank_data.is_some(), "source_bank_data"),
        (request.purpose.is_some(), "purpose"),
        (request.funds_transfer_type.is_some(), "funds_transfer_type"),
        (request.connector_quote_id.is_some(), "connector_quote_id"),
        (
            request.connector_payout_method_id.is_some(),
            "connector_payout_method_id",
        ),
        (
            request.vendor_account_details.is_some(),
            "vendor_account_details",
        ),
    ] {
        if provided {
            return Err(unsupported(&format!(
                "Eron cashouts do not support `{field}`"
            )));
        }
    }
    if request.connector_payout_id.is_some() {
        return Err(unsupported(
            "A submitted Eron cashout must be queried with Get, not submitted again",
        ));
    }
    request.get_customer()?.get_merchant_customer_id()?;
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

pub(super) fn validate_notification_url(value: &str) -> CustomResult<(), IntegrationError> {
    let url = validate_http_url(value, "webhook_url")?;
    // Eron specifically restricts notification URLs to these ports.
    if !matches!(url.port_or_known_default(), Some(80 | 443)) {
        return Err(invalid(
            "webhook_url",
            "Eron notification URLs must use port 80 or 443",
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

pub(super) fn normalize_document_id(
    document: &Secret<String>,
) -> CustomResult<Secret<String>, IntegrationError> {
    // Eron specifies length 8/9 for ID, RUN and RUT, but no checksum rule.
    // Require an unformatted identity, allowing the Chilean K check digit.
    let document_value = document.peek();
    if !(8..=9).contains(&document_value.len())
        || !document_value
            .as_bytes()
            .split_last()
            .is_some_and(|(last, body)| {
                body.iter().all(u8::is_ascii_digit)
                    && (last.is_ascii_digit() || matches!(last, b'K' | b'k'))
            })
    {
        return Err(invalid(
            "payout_method_data.tes.tax_id",
            "Supply an unformatted 8 or 9 character Chilean ID/RUN/RUT; the final check digit may be K",
        ));
    }

    Ok(Secret::new(document_value.to_ascii_uppercase()))
}
