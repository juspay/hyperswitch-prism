use super::*;

// ---------------------------------------------------------------------------------------------
// Connector constants
// ---------------------------------------------------------------------------------------------

/// Connector id as registered in UCS. Used in every error context emitted from this module so a
/// log line always names the connector that produced it.
pub(in crate::connectors::payhound) const PAYHOUND_CONNECTOR: &str = "payhound";

/// Path of the Payhound create-invoice endpoint (Authorize).
///
/// The same constant feeds the request URL and — via the path component of that URL — the
/// `uri_path` element of the HMAC signing string, so the two can never drift.
pub(in crate::connectors::payhound) const PAYHOUND_INVOICES_PATH: &str = "/api/v1/invoices";

/// Base for Payhound's hosted invoice payment page.
///
/// The API returns `invoice_url` as an absolute URL in the documentation but as a path-relative
/// URL in the sandbox (`/invoices/{id}`), so a relative value is resolved against this base.
/// If this ever has to vary per environment it belongs in connector metadata, not in a branch on
/// the API host.
pub(in crate::connectors::payhound) const PAYHOUND_HOSTED_INVOICE_BASE: &str =
    "https://pay.payhound.com";

/// Failure message for a Payhound invoice the shopper cancelled on the hosted page.
///
/// Payhound returns no machine-readable code or reason on a status-driven failure, so the message
/// is supplied by the connector.
pub(in crate::connectors::payhound) const PAYHOUND_ERROR_ABORTED: &str =
    "Invoice was cancelled by the customer";

/// Failure message for a Payhound invoice that expired before sufficient payment arrived.
pub(in crate::connectors::payhound) const PAYHOUND_ERROR_TIMEOUT: &str =
    "Invoice expired before sufficient payment was received";

// ---------------------------------------------------------------------------------------------
// Statuses
// ---------------------------------------------------------------------------------------------

/// Payhound invoice status: the six documented values plus a soft-fail fallback so a status
/// Payhound introduces later is diagnosable rather than an opaque deserialization failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PayhoundInvoiceStatus {
    /// Invoice created, no payment received yet.
    Pending,
    /// Invoice fully paid.
    Completed,
    /// Invoice fully paid, plus surplus funds.
    Overpaid,
    /// Insufficient payment received so far; not terminal.
    Underpaid,
    /// Cancelled by the shopper on the hosted page.
    Aborted,
    /// Expired before sufficient payment arrived.
    Timeout,
    /// Any status Payhound introduces after this integration was written.
    #[serde(other)]
    Unknown,
}

impl From<PayhoundInvoiceStatus> for common_enums::AttemptStatus {
    fn from(status: PayhoundInvoiceStatus) -> Self {
        match status {
            // The shopper still has to open `invoice_url` and send funds, i.e. the attempt is
            // waiting on customer action at a redirect.
            PayhoundInvoiceStatus::Pending => Self::AuthenticationPending,
            // Payhound has already converted to the settlement currency; there is no separate
            // capture step.
            PayhoundInvoiceStatus::Completed => Self::Charged,
            // Deliberate: the ordered amount is fully covered, so the order must be fulfilled. The
            // surplus is an account-level deposit into the merchant's Payhound balance, not an
            // attribute of this attempt — `Unresolved` would leave a fully-paid order permanently
            // unfulfilled and `PartialCharged` would be wrong in the other direction.
            PayhoundInvoiceStatus::Overpaid => Self::Charged,
            // Deliberate: `underpaid` is explicitly non-terminal — the shopper can still top up,
            // and the invoice always resolves to completed/overpaid/timeout/aborted. `Failure`
            // would kill a recoverable order, `Charged` would credit an unpaid one, and
            // `PartialCharged` would assert a partial capture Payhound does not model.
            // Operational note: an `underpaid` invoice that reaches `timeout` leaves the partial
            // funds deposited in the merchant's Payhound account out-of-band; that reconciliation
            // is a merchant-dashboard concern and is deliberately not modelled as a partial capture.
            PayhoundInvoiceStatus::Underpaid => Self::Pending,
            // Shopper-initiated cancellation on the hosted page. Not `Voided`, which implies a
            // merchant-initiated cancellation through a void endpoint Payhound does not expose.
            PayhoundInvoiceStatus::Aborted => Self::Failure,
            // Terminal. Together with `aborted` this guarantees every non-terminal state has a
            // terminal failure path, so nothing can poll forever.
            PayhoundInvoiceStatus::Timeout => Self::Failure,
            // Soft fail: an unrecognised status must never be optimistically treated as success,
            // nor hard-failed (a status Payhound adds later would decline every affected payment).
            // `Pending` keeps PSync/webhooks alive so a later poll can resolve it. `serde(other)`
            // discards the raw text, so `raw_connector_response` is what makes the actual value
            // recoverable from the event log.
            PayhoundInvoiceStatus::Unknown => {
                tracing::warn!(
                    connector = PAYHOUND_CONNECTOR,
                    "payhound: unrecognised invoice status received; mapped to Pending. Inspect \
                     raw_connector_response for the literal value"
                );
                Self::Pending
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Invoice response (shared by Authorize, PSync and webhooks — the shapes are identical)
// ---------------------------------------------------------------------------------------------

/// One of the alternative deposit addresses Payhound offers for an invoice (for example a
/// `base58` and a `bech32` rendering of the same Bitcoin address).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PayhoundAltAddress {
    /// The deposit address itself.
    pub address: Secret<String>,
    /// Address encoding, e.g. `base58`.
    #[serde(rename = "type")]
    pub address_type: Option<String>,
    /// Whether this is the address the hosted page shows by default.
    pub default: Option<bool>,
}

/// Payhound invoice object.
///
/// Returned verbatim by `POST /api/v1/invoices` (201), `GET /api/v1/invoices/{id}` (200) and as the
/// entire body of an incoming callback, so one struct serves all three.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PayhoundInvoiceResponse {
    /// Payhound invoice id — the connector transaction id.
    pub id: String,
    /// Invoice state.
    pub status: PayhoundInvoiceStatus,
    /// Crypto deposit address the shopper sends funds to.
    pub address: Option<Secret<String>>,
    /// Alternative encodings of the deposit address.
    pub alt_addresses: Option<Vec<PayhoundAltAddress>>,
    /// Fiat settlement currency the merchant receives.
    pub merchant_currency: Option<common_enums::Currency>,
    /// Settlement amount in `merchant_currency`, decimal major-unit string.
    pub merchant_amount: Option<StringMajorUnit>,
    /// Crypto asset symbol. A free `String`: these are Payhound symbols, not ISO-4217 codes.
    pub invoice_currency: Option<String>,
    /// Crypto-denominated invoice amount. Deliberately **not** `StringMajorUnit`:
    /// `common_enums::Currency` cannot represent BTC, so it must never reach the amount converter.
    pub invoice_amount: Option<String>,
    /// Crypto asset actually paid in.
    pub paid_currency: Option<String>,
    /// Crypto-denominated amount received so far. Informational only, see `invoice_amount`.
    pub paid_amount: Option<String>,
    /// Crypto asset of funds seen but not yet accepted.
    pub pending_currency: Option<String>,
    /// Crypto-denominated amount seen but not yet accepted. Informational only.
    pub pending_amount: Option<String>,
    /// Merchant-level percentage of the settlement Payhound keeps in BTC.
    pub share_to_keep_in_btc: Option<u8>,
    /// Invoice name shown to the shopper.
    pub name: Option<String>,
    /// Invoice description shown to the shopper.
    pub description: Option<String>,
    /// Merchant correlation key echoed back from the request.
    pub reference: Option<String>,
    /// Addresses the funds were sent from.
    pub sender_addresses: Option<Vec<Secret<String>>>,
    /// Blockchain transaction ids backing the payment (PSync/webhook only).
    pub blockchain_txid: Option<Vec<String>>,
    /// Hosted invoice page. May be **relative** — resolve with [`build_invoice_redirect`].
    pub invoice_url: Option<String>,
    /// Callback target for this invoice.
    pub callback_url: Option<String>,
    /// Success return URL for this invoice.
    pub success_url: Option<String>,
    /// Cancel return URL for this invoice.
    pub cancel_url: Option<String>,
    /// Address Payhound notifies about this invoice.
    pub notify_email: Option<Secret<String, pii::EmailStrategy>>,
    /// Creation time, epoch seconds. A **float** on the wire (`1560168720.0`), so `i64` would fail
    /// to deserialize.
    pub create_time: Option<f64>,
    /// Expiry time, epoch seconds. Also a float — see `create_time`.
    pub valid_until_time: Option<f64>,
    /// Highest risk rating among the transactions related to this invoice.
    pub max_risk_rating_of_related_txes: Option<String>,
    /// Entity Payhound attributes the incoming funds to, when known.
    pub entity_name: Option<String>,
    /// Wallet category Payhound attributes the incoming funds to, when known.
    pub wallet_category: Option<String>,
}

/// Whether the caller must have a usable redirect target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::connectors::payhound) enum PayhoundRedirectRequirement {
    /// Authorize: Payhound is redirect-only, so a successful authorization without a resolvable
    /// `invoice_url` is a dead end and must fail loudly.
    Required,
    /// PSync and webhooks: surfacing the redirect is useful when a shopper resumes a `pending`
    /// invoice, but its absence is not by itself a failure of the sync.
    Optional,
}

/// The parts of a Payhound invoice every flow needs, derived in exactly one place so that the
/// Authorize, PSync and webhook paths cannot drift apart.
pub(in crate::connectors::payhound) struct PayhoundInvoiceOutcome {
    /// Mapped attempt status.
    pub(in crate::connectors::payhound) status: common_enums::AttemptStatus,
    /// Settlement amount, populated only when the status is `Charged`.
    pub(in crate::connectors::payhound) amount_captured: Option<Money>,
    /// Failure message when the mapped status is a terminal failure, otherwise `None`. Payhound
    /// supplies no code or reason on a status-driven failure, so the message comes from a const.
    pub(in crate::connectors::payhound) failure_message: Option<&'static str>,
}
