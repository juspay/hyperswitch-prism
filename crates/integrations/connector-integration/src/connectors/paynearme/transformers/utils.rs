use super::*;

pub(super) fn context() -> IntegrationErrorContext {
    IntegrationErrorContext::default()
}

pub(super) fn not_supported(message: impl Into<String>) -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::NotSupported {
        message: message.into(),
        connector: PAYNEARME,
        context: context(),
    })
}

// =============================================================================
// SIGNING
// =============================================================================

/// Current Unix epoch **seconds**, as the decimal string PayNearMe expects.
pub(super) fn current_timestamp() -> String {
    common_utils::date_time::now_unix_timestamp().to_string()
}

/// Build the `string_to_sign` from an already-serialised request body.
///
/// 1. Drop the exempt parameters (`format`, `signature`, `call`).
/// 2. Drop absent parameters — a field skipped by
///    `skip_serializing_if = "Option::is_none"` is not on the wire either.
/// 3. Sort what remains alphabetically by key (plain lexicographic sort).
/// 4. Concatenate `key + value` with **no** separators.
pub(in crate::connectors::paynearme) fn paynearme_string_to_sign(
    body: &serde_json::Value,
) -> Result<String, error_stack::Report<IntegrationError>> {
    let object = body
        .as_object()
        .ok_or_else(|| IntegrationError::RequestEncodingFailed { context: context() })?;

    for required in SIGNATURE_REQUIRED_FIELDS {
        if !object.contains_key(required) {
            return Err(error_stack::report!(
                IntegrationError::MissingRequiredField {
                    field_name: match required {
                        "site_identifier" => "site_identifier",
                        "timestamp" => "timestamp",
                        _ => "version",
                    },
                    context: context(),
                }
            ));
        }
    }

    let mut pairs: Vec<(&str, String)> = Vec::with_capacity(object.len());
    for (key, value) in object.iter() {
        if SIGNATURE_EXEMPT_FIELDS.contains(&key.as_str()) {
            continue;
        }
        let rendered = match value {
            // Absent is absent: nothing to sign and nothing on the wire.
            serde_json::Value::Null => continue,
            serde_json::Value::String(text) => text.clone(),
            serde_json::Value::Bool(flag) => flag.to_string(),
            serde_json::Value::Number(number) => number.to_string(),
            other => other.to_string(),
        };
        pairs.push((key.as_str(), rendered));
    }
    pairs.sort_by(|left, right| left.0.cmp(right.0));

    Ok(pairs
        .into_iter()
        .map(|(key, value)| format!("{key}{value}"))
        .collect())
}

/// `signature = hex_lowercase(HMAC_SHA256(API_SECRET_KEY, string_to_sign))`.
///
/// The signature is computed over **exactly** the map that will be serialised, so
/// the request struct is built with an empty `signature` first, signed, and only
/// then emitted. Strings retain their contents and numeric fields use their JSON
/// representation so that serialisation and signing agree.
pub fn paynearme_signature<R: Serialize>(
    api_secret_key: &Secret<String>,
    request: &R,
) -> Result<Secret<String>, error_stack::Report<IntegrationError>> {
    let body = serde_json::to_value(request)
        .map_err(|_| IntegrationError::RequestEncodingFailed { context: context() })?;
    let string_to_sign = paynearme_string_to_sign(&body)?;

    let digest = common_utils::crypto::HmacSha256
        .sign_message(api_secret_key.peek().as_bytes(), string_to_sign.as_bytes())
        .map_err(|_| IntegrationError::RequestEncodingFailed { context: context() })?;

    Ok(Secret::new(hex::encode(digest)))
}

/// PayNearMe prices everything in USD; every `*_currency` field is documented as
/// `USD` and no other currency is accepted.
///
/// Returns [`Currency`] rather than a `String` so the type survives all the way
/// on to the wire. `Currency` carries `#[serde(rename_all = "UPPERCASE")]`
/// (`common_enums/src/enums.rs:30`), so it serialises to exactly `"USD"` — the
/// same bytes the previous `Currency::USD.to_string()` produced, which matters
/// because the HMAC is computed over the serialised body (see
/// [`paynearme_string_to_sign`]).
pub(super) fn require_usd(
    currency: Currency,
) -> Result<Currency, error_stack::Report<IntegrationError>> {
    if currency == Currency::USD {
        Ok(Currency::USD)
    } else {
        Err(not_supported(format!("Currency {currency}")))
    }
}

/// The caller's stable `customer.id`, required before any card is stored.
///
/// PayNearMe links a stored payment method to the customer of the order it is
/// created on ("Payment Methods are linked to the Customer ID",
/// <https://apidocs.paynearme.com/devdocs/reference/payment-methods>), and that
/// order must have been created with this id as `site_customer_identifier`. The
/// stored-card response is checked against it, so a request without one fails
/// closed here instead of storing a card under an unknown customer. An empty
/// `customer.id` cannot identify a customer and counts as absent, as it does on
/// CreateOrder (see [`PaynearmeOrderSettings`]).
pub(super) fn stored_credential_customer_identifier(
    common: &PaymentFlowData,
) -> Result<&str, error_stack::Report<IntegrationError>> {
    common
        .customer_id
        .as_ref()
        .map(|customer_id| customer_id.get_string_repr())
        .filter(|customer_id| !customer_id.is_empty())
        .ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "customer.id",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Send the stable customer id as customer.id; the PayNearMe order the \
                         card is stored on must have been created with the same value as \
                         site_customer_identifier"
                            .to_string(),
                    ),
                    doc_url: Some(
                        "https://apidocs.paynearme.com/devdocs/reference/payment-methods"
                            .to_string(),
                    ),
                    additional_context: Some(
                        "A stored PayNearMe card belongs to the order's customer".to_string(),
                    ),
                },
            })
        })
}

/// `MM/YYYY`, built from the two-digit month and the four-digit year.
pub(super) fn card_expiry_mm_yyyy<T: PaymentMethodDataTypes>(
    card: &Card<T>,
) -> Result<Secret<String>, error_stack::Report<IntegrationError>> {
    let month = card.get_card_expiry_month_2_digit()?;
    let year = card.get_expiry_year_4_digit();
    Ok(Secret::new(format!("{}/{}", month.peek(), year.peek())))
}

/// `connector_metadata` of a payment written by Authorize or RepeatPayment: the
/// PayNearMe order it was made against. Nothing in this connector reads it back;
/// it is informational. The card token is deliberately left out (see
/// [`PaynearmePayment::payment_method_identifier`]): a merchant-initiated charge
/// reads the token from `connector_mandate_id` only.
pub(super) fn order_connector_metadata(
    pnm_order_identifier: Option<&String>,
) -> Option<serde_json::Value> {
    pnm_order_identifier.map(
        |pnm_order_identifier| serde_json::json!({ "pnm_order_identifier": pnm_order_identifier }),
    )
}

/// Shared `ErrorResponse` construction: `code` is the numeric `response_code`
/// when PayNearMe supplied a non-success one, `message` is the first rendered
/// `errors[]` entry and `reason` joins them all.
pub(super) fn build_error_response(
    status_code: u16,
    flow_status: Option<FlowStatus>,
    response_code: Option<&str>,
    errors: &[PaynearmeErrorItem],
    connector_transaction_id: Option<String>,
) -> ErrorResponse {
    let rendered: Vec<String> = errors.iter().map(PaynearmeErrorItem::render).collect();
    let code = response_code
        .filter(|code| *code != RESPONSE_CODE_SUCCESS)
        .map(str::to_string)
        .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string());
    let message = rendered.first().cloned().unwrap_or_else(|| {
        match response_code.filter(|code| *code != RESPONSE_CODE_SUCCESS) {
            // A non-zero `response_code` *is* PayNearMe's verdict on the card
            // (§11.3: every code but `0` is a decline reason), so naming it a
            // decline is accurate even when `errors[]` was empty.
            Some(code) => format!("Payment declined by Paynearme (response_code {code})"),
            // Neither an `errors[]` entry nor a `response_code`: PayNearMe
            // returned no verdict at all, which is what a signature rejection,
            // a rate limit or a gateway error looks like (§14.5). Calling that
            // a decline sends the merchant chasing the cardholder for what is
            // an integration or availability problem, so report the transport
            // condition instead.
            None => format!("Paynearme request failed with HTTP status {status_code}"),
        }
    });
    let reason = if rendered.is_empty() {
        None
    } else {
        Some(rendered.join("; "))
    };

    ErrorResponse {
        status_code,
        code,
        message,
        reason,
        attempt_status: flow_status,
        connector_transaction_id,
        network_decline_code: None,
        network_advice_code: None,
        network_error_message: None,
        typed_connector_response: None,
        raw_connector_response: None,
        raw_connector_request: None,
        typed_connector_request: None,
    }
}

/// Success is a three-way test, because a decline can arrive as HTTP 400, as
/// `status: "error"`, as `response_code != "0"`, or as
/// `payment_status: "rejected"` on an otherwise fine `201`.
pub(super) fn envelope_is_ok(status: Option<&str>, response_code: Option<&str>) -> bool {
    let status_ok = status
        .map(|value| value == ENVELOPE_STATUS_OK)
        .unwrap_or(true);
    let code_ok = response_code
        .map(|value| value == RESPONSE_CODE_SUCCESS)
        .unwrap_or(true);
    status_ok && code_ok
}

/// Last four digits of the PAN that was sent, to find its account in `accounts[]`,
/// which reports only the last four.
fn card_last4<T: PaymentMethodDataTypes>(card: &Card<T>) -> Option<String> {
    let digits: Vec<char> = card
        .card_number
        .peek()
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    let start = digits.len().checked_sub(4)?;
    digits.get(start..).map(|last4| last4.iter().collect())
}

/// The `connector_mandate_id` for a card a `/create_payment_method` call has just
/// stored. Shared by SetupMandate (tokenise only, `charged_token: None`) and an
/// customer-initiated Authorize (tokenise and charge), which establish the same
/// credential and must therefore check the same things:
///
/// 1. The order is standing. RepeatPayment charges it again for every
///    merchant-initiated payment, and "Non-standing orders can only be paid once"
///    (<https://apidocs.paynearme.com/devdocs/docs/learning-the-basics>).
/// 2. The order belongs to `customer.id`. The card is linked to the order's
///    customer; an order keyed on a per-order fallback, or on another customer,
///    would orphan it.
/// 3. Exactly one active card account is the card that was sent.
pub(super) fn stored_card_mandate_id<T: PaymentMethodDataTypes>(
    order: &PaynearmeStoredCredentialOrder,
    pnm_order_identifier: &str,
    common: &PaymentFlowData,
    payment_method_data: &PaymentMethodData<T>,
    charged_token: Option<&Secret<String>>,
) -> Result<String, String> {
    if order.order_is_standing != Some(true) {
        return Err(format!(
            "PayNearMe order {pnm_order_identifier} is not a standing order, so the stored \
             card could not be charged against it again; create the order with \
             setup_future_usage OFF_SESSION and this customer.id"
        ));
    }

    let expected_customer = stored_credential_customer_identifier(common)
        .map_err(|_| "the request carried no customer.id".to_string())?;
    let order_customer = order
        .customer
        .as_ref()
        .and_then(|customer| customer.site_customer_identifier.as_deref());
    if order_customer != Some(expected_customer) {
        return Err(format!(
            "PayNearMe order {pnm_order_identifier} does not belong to customer.id; its \
             site_customer_identifier must equal the customer.id sent with this request"
        ));
    }

    let card = match payment_method_data {
        PaymentMethodData::Card(card) => card,
        _ => return Err("the stored payment method is not a card".to_string()),
    };
    let last4 =
        card_last4(card).ok_or_else(|| "the card number has fewer than four digits".to_string())?;
    let expiry = card_expiry_mm_yyyy(card)
        .map_err(|_| "the card expiry could not be formatted as MM/YYYY".to_string())?;

    PaynearmeMandateReference {
        payment_method_identifier: order.identify_card_token(
            &last4,
            expiry.peek(),
            charged_token,
        )?,
        pnm_order_identifier: pnm_order_identifier.to_string(),
    }
    .to_connector_mandate_id()
}
