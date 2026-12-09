use super::*;

// ============================================================================
// WIRE-FORMAT ENUMS — typed replacements for the former string constants.
// Each variant serialises to its documented wire value via `#[serde(rename)]`.
// ============================================================================

/// `moto_ecommerce_ind` codes.
#[derive(Debug, Clone, Copy, Serialize)]
pub enum MerchanteEcomIndicator {
    /// `"7"` — standard e-commerce.
    #[serde(rename = "7")]
    Default,
    /// `"2"` — recurring / MOTO.
    #[serde(rename = "2")]
    RecurringMoto,
}

/// `account_data_source` codes.
#[derive(Debug, Clone, Copy, Serialize)]
pub enum MerchanteAccountDataSource {
    /// `"@"` — keyed entry (raw card data submitted by the merchant).
    #[serde(rename = "@")]
    Keyed,
    /// `"Y"` — card on file (token / stored credential).
    #[serde(rename = "Y")]
    CardOnFile,
}

// Approved / partial-approval outcomes; anything else is a decline or gateway error.
const MERCHANTE_APPROVED: &str = "000";
const MERCHANTE_PARTIAL_APPROVED: &str = "010";

// The retry_id field is capped at 16 chars by the gateway. connector_request_reference_id
// can be longer, so we truncate defensively.
pub(super) const RETRY_ID_MAX_LEN: usize = 16;

// ============================================================================
// TRANSACTION TYPE ENUM
// ============================================================================

/// Merchante `transaction_type` single-character codes.
#[derive(Debug, Clone, Copy, Serialize)]
pub enum MerchanteTransactionType {
    /// Sale — authorized and automatically marked for capture.
    #[serde(rename = "D")]
    Sale,
    /// Pre-Authorization — authorized but not yet captured.
    #[serde(rename = "P")]
    PreAuth,
    /// Settle — marks a pre-authorized transaction for capture.
    #[serde(rename = "S")]
    Settle,
    /// Void — cancels a Pre-Authorization.
    #[serde(rename = "V")]
    Void,
    /// Refund — credits the cardholder (full or partial).
    #[serde(rename = "U")]
    Refund,
    /// Inquiry — looks up the response from an earlier transaction by retry_id.
    #[serde(rename = "I")]
    Inquiry,
    /// Verification Only — verifies card without charging; used with store_card=Y.
    #[serde(rename = "A")]
    Verify,
}

// ============================================================================
// AUTHENTICATION
// ============================================================================

pub struct MerchanteAuthType {
    pub profile_id: Secret<String>,
    pub profile_key: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for MerchanteAuthType {
    type Error = Report<IntegrationError>;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Merchante {
                profile_id,
                profile_key,
                ..
            } => Ok(Self {
                profile_id: profile_id.to_owned(),
                profile_key: profile_key.to_owned(),
            }),
            _ => Err(Report::new(IntegrationError::FailedToObtainAuthType {
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Configure this merchant account's Merchante connector with a \
                         profile_id and profile_key (ConnectorSpecificConfig::Merchante)."
                            .to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "The connector_config passed to MerchanteAuthType::try_from was not \
                         the ConnectorSpecificConfig::Merchante variant."
                            .to_string(),
                    ),
                },
            })),
        }
    }
}

// ============================================================================
// COMMON RESPONSE + ERROR TYPES (shared by every flow)
// ============================================================================

/// Merchante returns the same flat urlencoded shape from every endpoint.
#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct MerchantePaymentResponse {
    pub transaction_id: String,
    pub error_code: String,
    pub auth_response_text: Option<String>,
    pub auth_code: Option<String>,
    pub avs_result: Option<Secret<String>>,
    pub cvv2_result: Option<Secret<String>>,
    /// Permanent card token returned when `store_card=Y` was sent in the request.
    pub card_id: Option<Secret<String>>,
    pub payment_account_reference: Option<String>,
    pub retry_count: Option<String>,
    pub partial_auth: Option<String>,
}

impl MerchantePaymentResponse {
    pub(super) fn is_approved(&self) -> bool {
        self.error_code == MERCHANTE_APPROVED
    }

    /// `010` — issuer approved less than the requested amount. The approved amount
    /// arrives in `partial_auth` (major-unit string). Reported as a decline until
    /// `partial_auth` is parsed and propagated as `PartialCharged` with the real
    /// captured amount; treating it as fully approved silently charges the wrong amount.
    fn is_partial_approved(&self) -> bool {
        self.error_code == MERCHANTE_PARTIAL_APPROVED
    }

    pub(super) fn to_error_response(&self, status_code: u16) -> ErrorResponse {
        // Gateway may return a decline body where the fields are blank; surface
        // NO_ERROR_CODE / NO_ERROR_MESSAGE rather than fabricating a message.
        let code = if self.error_code.is_empty() {
            NO_ERROR_CODE.to_string()
        } else {
            self.error_code.clone()
        };
        let message = if self.is_partial_approved() {
            // Distinguish partial approval from a hard decline so callers can
            // decide whether to void the partial approval or accept the lower amount.
            format!(
                "Partial approval: issuer authorised {} of the requested amount. \
                 Void the transaction or implement partial_auth handling.",
                self.partial_auth.as_deref().unwrap_or("unknown amount")
            )
        } else {
            self.auth_response_text
                .clone()
                .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string())
        };
        ErrorResponse {
            status_code,
            code,
            message: message.clone(),
            reason: Some(message),
            attempt_status: None,
            connector_transaction_id: Some(self.transaction_id.clone()),
            network_advice_code: None,
            network_decline_code: None,
            network_error_message: None,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        }
    }
}

// ============================================================================
// STATUS MAPPINGS
// ============================================================================

/// Merchante's outcome is expressed via `error_code`: `000` (Approved) or
/// `010` (Partial Approval) → approved; anything else → declined. We normalise
/// that into an enum first, then convert into Hyperswitch's status types via
/// `From`. Auth-vs-capture context (needed for AttemptStatus) is supplied via
/// a tuple conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MerchantePaymentStatus {
    Approved,
    Declined,
}

impl From<&MerchantePaymentResponse> for MerchantePaymentStatus {
    fn from(response: &MerchantePaymentResponse) -> Self {
        if response.is_approved() {
            Self::Approved
        } else {
            // Partial approval (010) is explicitly not mapped to Approved: the
            // approved amount differs from the requested amount and must be
            // surfaced to the caller rather than silently reported as fully charged.
            Self::Declined
        }
    }
}

impl MerchantePaymentStatus {
    /// Combine the parsed outcome with the caller's capture intent to produce
    /// a Hyperswitch `AttemptStatus`. Kept as an inherent method rather than a
    /// `From<(Self, bool)>` impl because the orphan rule forbids implementing
    /// `From<(LocalType, bool)>` for `AttemptStatus` (bool + AttemptStatus are
    /// both foreign; the tuple is foreign too).
    pub(super) fn to_attempt_status(self, is_auto_capture: bool) -> AttemptStatus {
        match self {
            Self::Approved if is_auto_capture => AttemptStatus::Charged,
            Self::Approved => AttemptStatus::Authorized,
            Self::Declined => AttemptStatus::Failure,
        }
    }
}

impl From<MerchantePaymentStatus> for RefundStatus {
    fn from(status: MerchantePaymentStatus) -> Self {
        match status {
            MerchantePaymentStatus::Approved => Self::Success,
            MerchantePaymentStatus::Declined => Self::Failure,
        }
    }
}

// ============================================================================
// PSYNC / RSYNC — Inquiry (transaction_type = I, keyed on retry_id)
// ============================================================================

#[derive(Debug, Serialize)]
pub struct MerchanteSyncRequest {
    pub profile_id: Secret<String>,
    pub profile_key: Secret<String>,
    pub transaction_type: MerchanteTransactionType,
    pub retry_id: String,
}
