use super::*;

// ---------------------------------------------------------------------------------------------
// Signing
// ---------------------------------------------------------------------------------------------

/// Builds an `IntegrationErrorContext` carrying a Payhound-specific explanation.
pub(in crate::connectors::payhound) fn payhound_context(detail: &str) -> IntegrationErrorContext {
    IntegrationErrorContext {
        additional_context: Some(detail.to_owned()),
        ..Default::default()
    }
}

/// Lowercase hex SHA-256 of the given bytes — the `request_digest` element of Payhound's signing
/// string, and also the body digest used for callback verification.
pub(in crate::connectors::payhound) fn payhound_sha256_hex(
    data: &[u8],
) -> CustomResult<String, IntegrationError> {
    crypto::Sha256
        .generate_digest(data)
        .map(hex::encode)
        .change_context(IntegrationError::RequestEncodingFailed {
            context: payhound_context("payhound: failed to SHA-256 the request data for signing"),
        })
}

/// Turns the `invoice_url` Payhound returned into an absolute redirect target.
///
/// The documentation shows an absolute URL while the sandbox returns a path-relative one
/// (`/invoices/{id}`), and `RedirectForm::from((Url, Method))` needs a fully-qualified URL, so a
/// relative value is resolved against [`PAYHOUND_HOSTED_INVOICE_BASE`].
///
/// A parse failure is an error rather than a missing redirect: Payhound is redirect-only, so an
/// authorization whose invoice URL cannot be resolved leaves the shopper with no way to pay.
pub(in crate::connectors::payhound) fn build_invoice_redirect(
    invoice_url: &str,
) -> CustomResult<Url, ConnectorError> {
    let trimmed = invoice_url.trim();
    let parsed = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        Url::parse(trimmed)
    } else {
        Url::parse(PAYHOUND_HOSTED_INVOICE_BASE).and_then(|base| base.join(trimmed))
    };

    parsed.change_context(ConnectorError::UnexpectedResponseError {
        context: ResponseTransformationErrorContext {
            http_status_code: None,
            additional_context: Some(format!(
                "payhound: could not resolve the hosted invoice URL `{trimmed}` into an absolute \
                 redirect target"
            )),
        },
    })
}

/// Derives status, captured amount and failure detail from a Payhound invoice body.
///
/// `fallback_currency` is the currency the invoice was created in, used only when Payhound omits
/// `merchant_currency` from the body (the docs do not promise it is always present). The webhook
/// path has no router request to source it from and passes `None`; in that case no captured amount
/// is reported rather than a fabricated one.
pub(in crate::connectors::payhound) fn payhound_invoice_outcome(
    response: &PayhoundInvoiceResponse,
    http_code: u16,
    fallback_currency: Option<common_enums::Currency>,
) -> CustomResult<PayhoundInvoiceOutcome, ConnectorError> {
    let status = common_enums::AttemptStatus::from(response.status);

    let failure_message = match response.status {
        PayhoundInvoiceStatus::Aborted => Some(PAYHOUND_ERROR_ABORTED),
        PayhoundInvoiceStatus::Timeout => Some(PAYHOUND_ERROR_TIMEOUT),
        PayhoundInvoiceStatus::Pending
        | PayhoundInvoiceStatus::Completed
        | PayhoundInvoiceStatus::Overpaid
        | PayhoundInvoiceStatus::Underpaid
        | PayhoundInvoiceStatus::Unknown => None,
    };

    // Only the settlement leg the merchant actually receives is reported as captured, and only once
    // the invoice is fully paid. `invoice_amount`/`paid_amount` are crypto-denominated and cannot
    // be expressed as a `common_enums::Currency` amount.
    let amount_captured = match (&response.merchant_amount, status) {
        (Some(amount), common_enums::AttemptStatus::Charged) => {
            match response.merchant_currency.or(fallback_currency) {
                Some(currency) => Some(
                    PayhoundAmountConvertor::convert_back(amount.clone(), currency)
                        .change_context(crate::utils::response_handling_fail(
                            http_code,
                            "payhound: merchant_amount could not be converted back to minor units",
                        ))?,
                ),
                // Deliberate, logged degradation: a settlement amount cannot be interpreted
                // without its currency, and guessing one would report a wrong captured amount.
                None => {
                    tracing::warn!(
                        connector = PAYHOUND_CONNECTOR,
                        "payhound: invoice is charged but carries no merchant_currency and no \
                         fallback currency was available, so no captured amount is reported"
                    );
                    None
                }
            }
        }
        _ => None,
    };

    Ok(PayhoundInvoiceOutcome {
        status,
        amount_captured,
        failure_message,
    })
}

/// Builds the `PaymentsResponseData`/`ErrorResponse` pair shared by Authorize and PSync.
pub(super) fn payhound_payments_response(
    response: &PayhoundInvoiceResponse,
    outcome: &PayhoundInvoiceOutcome,
    http_code: u16,
    redirect_requirement: PayhoundRedirectRequirement,
) -> CustomResult<Result<PaymentsResponseData, ErrorResponse>, ConnectorError> {
    if is_payment_failure(outcome.status) {
        let message = outcome
            .failure_message
            .unwrap_or(consts::NO_ERROR_MESSAGE)
            .to_owned();
        return Ok(Err(ErrorResponse {
            // Payhound emits no machine-readable code on a status-driven failure.
            code: consts::NO_ERROR_CODE.to_owned(),
            message: message.clone(),
            reason: Some(message),
            status_code: http_code,
            attempt_status: None,
            connector_transaction_id: Some(response.id.clone()),
            network_advice_code: None,
            network_decline_code: None,
            network_error_message: None,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        }));
    }

    let redirection_data = match (&response.invoice_url, redirect_requirement) {
        (Some(invoice_url), _) => Some(RedirectForm::from((
            build_invoice_redirect(invoice_url)?,
            common_utils::request::Method::Get,
        ))),
        (None, PayhoundRedirectRequirement::Required) => {
            return Err(report!(crate::utils::unexpected_response_fail(
                http_code,
                "payhound: Authorize succeeded without an invoice_url, so the shopper has no \
                 hosted page to pay on",
            )))
        }
        (None, PayhoundRedirectRequirement::Optional) => None,
    };

    Ok(Ok(PaymentsResponseData::TransactionResponse {
        resource_id: ResponseId::ConnectorTransactionId(response.id.clone()),
        // Payhound is a crypto invoice gateway: there is no card, so no PAR.
        payment_account_reference: None,
        redirection_data: redirection_data.map(Box::new),
        // Payhound has no stored-credential concept.
        mandate_reference: None,
        connector_metadata: None,
        network_txn_id: None,
        network_txn_link_id: None,
        connector_response_reference_id: response
            .reference
            .clone()
            .or_else(|| Some(response.id.clone())),
        incremental_authorization_allowed: None,
        status_code: http_code,
        splits: None,
    }))
}
