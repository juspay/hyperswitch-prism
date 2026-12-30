use super::*;

// -----------------------------------------------------------------------------
// Etisalat EPG semantics
//
// * All operations POST to the same base URL. The outer JSON key selects the
//   operation (Authorization, Capture, Reversal, Refund).
// * `UserName`, `Password` and `Customer` are carried in the body of every
//   request; there is no header-based auth.
// * `ResponseCode == "0"` is the sole authoritative success indicator; the
//   textual `ResponseClassDescription` is display-only per the spec.
// * Amounts travel as decimal strings ("10.00"), not minor units.
// -----------------------------------------------------------------------------

const SUCCESS_RESPONSE_CODE: &str = "0";

/// Response codes the gateway explicitly documents as still in-flight.
/// Anything else non-zero is a terminal failure for the current attempt.
const PENDING_RESPONSE_CODES: &[&str] = &["58", "62", "118", "199", "210", "999"];

/// Etisalat rejects `OrderName` longer than 25 characters with error code 6517
/// ("OrderName length limit is 25 digits"). PDF §14.2 also disallows leading /
/// trailing whitespace on the field.
const ORDER_NAME_MAX_CHARS: usize = 25;

/// Etisalat rejects `OrderID` with error 6515 ("length limit is 16 digits or it
/// contains special characters"). Only ASCII alphanumerics are accepted, up to
/// 16 chars.
const ORDER_ID_MAX_CHARS: usize = 16;

/// Build an `OrderName` value that satisfies EPG's 25-char cap. Prefers a
/// merchant-supplied source when present and non-empty, otherwise falls back
/// to the connector reference id. Truncation is by Unicode codepoints so a
/// non-ASCII merchant order id cannot panic the slice.
pub(super) fn build_order_name(preferred: Option<&str>, fallback: &str) -> String {
    let raw = preferred
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback.trim());
    raw.chars().take(ORDER_NAME_MAX_CHARS).collect()
}

/// Derive a valid `OrderID` from prism's `connector_request_reference_id`.
///
/// Prism is stateless, so we cannot mint and store a fresh id — the value must
/// be a pure function of the reference so PSync/reconciliation always produce
/// the same OrderID. Hyperswitch reference ids look like
/// `pay_<20-char-random>_<attempt-index>`; both the underscores and the length
/// violate EPG's constraints. We keep only ASCII alphanumerics (bytes and
/// codepoints coincide → safe slicing) and take the trailing 16 chars so the
/// attempt-index suffix that distinguishes retries is preserved.
pub(super) fn build_order_id(reference: &str) -> String {
    let alnum: String = reference
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let start = alnum.len().saturating_sub(ORDER_ID_MAX_CHARS);
    alnum[start..].to_string()
}

/// Etisalat payment channel codes accepted by the Authorization endpoint.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub enum EtisalatChannel {
    /// Web (customer-initiated card entry).
    #[serde(rename = "W")]
    Web,
    /// Recurring — merchant-initiated stored-credential payment.
    #[serde(rename = "R")]
    Recurring,
}

// ----------------------------------------------------------------------------
// Auth
// ----------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct EtisalatAuthType {
    pub(in crate::connectors::etisalat) user_name: Secret<String>,
    pub(in crate::connectors::etisalat) password: Secret<String>,
    pub(in crate::connectors::etisalat) customer: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for EtisalatAuthType {
    type Error = Report<IntegrationError>;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Etisalat {
                user_name,
                password,
                customer,
                ..
            } => Ok(Self {
                user_name: user_name.to_owned(),
                password: password.to_owned(),
                customer: customer.to_owned(),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: IntegrationErrorContext {
                        suggested_action: Some(
                            "Configure the Etisalat connector with a user_name, password \
                             and customer identifier (ConnectorSpecificConfig::Etisalat)."
                                .to_string(),
                        ),
                        doc_url: None,
                        additional_context: Some(
                            "The connector_config passed to EtisalatAuthType::try_from was not \
                             the ConnectorSpecificConfig::Etisalat variant — either the wrong \
                             connector's config was routed to Etisalat, or the merchant account \
                             is missing Etisalat credentials."
                                .to_string(),
                        ),
                    }
                }
            )),
        }
    }
}

// ----------------------------------------------------------------------------
// Response types (shared shape — every Etisalat response is wrapped in
// `{ "Transaction": { ... } }`)
// ----------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct EtisalatMoney {
    pub value: Option<String>,
    pub printable: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct EtisalatPayer {
    pub information: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct EtisalatTransactionBody {
    pub response_code: String,
    pub response_class: Option<String>,
    pub response_description: Option<String>,
    pub response_class_description: Option<String>,
    #[serde(rename = "TransactionID")]
    pub transaction_id: Option<String>,
    pub approval_code: Option<String>,
    #[serde(rename = "OrderID")]
    pub order_id: Option<String>,
    pub amount: Option<EtisalatMoney>,
    pub balance: Option<EtisalatMoney>,
    pub fees: Option<EtisalatMoney>,
    pub card_number: Option<Secret<String>>,
    pub card_token: Option<Secret<String>>,
    pub card_brand: Option<String>,
    pub card_type: Option<String>,
    pub language: Option<String>,
    pub account: Option<String>,
    #[serde(rename = "UniqueID")]
    pub unique_id: Option<String>,
    pub payer: Option<EtisalatPayer>,
}

/// Every Etisalat operation returns `{"Transaction": {...}}`.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct EtisalatResponse {
    #[serde(rename = "Transaction")]
    pub transaction: EtisalatTransactionBody,
}

impl EtisalatTransactionBody {
    pub(super) fn is_success(&self) -> bool {
        self.response_code == SUCCESS_RESPONSE_CODE
    }

    pub(super) fn is_pending(&self) -> bool {
        PENDING_RESPONSE_CODES.contains(&self.response_code.as_str())
    }

    fn error_message(&self) -> String {
        self.response_description
            .clone()
            .or_else(|| self.response_class_description.clone())
            .unwrap_or_else(|| format!("Etisalat responded with code {}", self.response_code))
    }
}

fn missing_transaction_id_err() -> ConnectorError {
    ConnectorError::ResponseDeserializationFailed {
        context: ResponseTransformationErrorContext {
            http_status_code: None,
            additional_context: Some(
                "Etisalat success response did not include a Transaction.TransactionID."
                    .to_string(),
            ),
        },
    }
}

/// Map the Etisalat response code to an AttemptStatus, given the flow-specific
/// success mapping (Authorize can settle to Authorized or Charged depending on
/// capture mode; Capture → Charged; Void → Voided; RepeatPayment → Charged).
/// Map the Etisalat response code to an AttemptStatus. `on_failure` must be
/// flow-specific — a rejected Capture should surface as `CaptureFailed`, a
/// rejected Void as `VoidFailed`, not as a generic `Failure` that would imply
/// the authorization itself was declined.
pub(super) fn map_attempt_status(
    body: &EtisalatTransactionBody,
    on_success: AttemptStatus,
    on_failure: AttemptStatus,
) -> AttemptStatus {
    if body.is_success() {
        on_success
    } else if body.is_pending() {
        AttemptStatus::Pending
    } else {
        on_failure
    }
}

/// Build a PaymentsResponseData for a success transaction body.
pub(super) fn success_payments_response(
    body: &EtisalatTransactionBody,
    http_status_code: u16,
    mandate_reference: Option<Box<MandateReference>>,
) -> Result<PaymentsResponseData, Report<ConnectorError>> {
    let transaction_id = body
        .transaction_id
        .clone()
        .ok_or_else(|| Report::new(missing_transaction_id_err()))?;
    Ok(PaymentsResponseData::TransactionResponse {
        resource_id: ResponseId::ConnectorTransactionId(transaction_id.clone()),
        redirection_data: None,
        mandate_reference,
        connector_metadata: None,
        // approval_code is an acquirer auth code, not a network transaction id.
        // Callers set connector_response via ConnectorResponseData::with_auth_code.
        network_txn_id: None,
        network_txn_link_id: None,
        connector_response_reference_id: body.order_id.clone().or(Some(transaction_id)),
        incremental_authorization_allowed: None,
        splits: None,
        status_code: http_status_code,
        payment_account_reference: None,
    })
}

// ----------------------------------------------------------------------------
// Error mapping
// ----------------------------------------------------------------------------

pub fn build_error_response(
    body: &EtisalatTransactionBody,
    status_code: u16,
    flow_status: Option<FlowStatus>,
) -> domain_types::router_data::ErrorResponse {
    let message = body.error_message();
    domain_types::router_data::ErrorResponse {
        status_code,
        code: body.response_code.clone(),
        message: message.clone(),
        reason: Some(message),
        attempt_status: flow_status,
        connector_transaction_id: body.transaction_id.clone(),
        network_advice_code: None,
        network_decline_code: None,
        network_error_message: None,
        typed_connector_response: None,
        raw_connector_response: None,
        raw_connector_request: None,
        typed_connector_request: None,
    }
}
