use super::*;

/// Feature release version. Required to receive v4 / Feature Version 5.2 response
/// elements; hard-coded because the connector only speaks that dialect.
pub const ORBITAL_VERSION: &str = "5.2";
/// `transType` for authorization + capture (UCS `CaptureMethod::Automatic`).
pub(super) const TRANS_TYPE_AUTH_CAPTURE: &str = "AC";
/// `order.status.procStatus` value meaning "passed all Gateway edit checks".
const PROC_STATUS_SUCCESS: &str = "0";
/// `order.status.procStatus` value meaning "timed out waiting for the transaction to
/// complete". The authorization may still have succeeded at the issuer, so this is the one
/// failure code that must NOT be recorded as terminal.
const PROC_STATUS_TIMED_OUT: &str = "9710";
/// HTTP 408. Orbital returns it when the gateway did not complete in time.
const HTTP_REQUEST_TIMEOUT: u16 = 408;
/// `order.status.approvalStatus` value meaning "approved by the issuer".
const APPROVAL_STATUS_APPROVED: &str = "1";

/// Max length of `order.orderID`.
pub(super) const MAX_ORDER_ID_LEN: usize = 22;
/// Orbital requires `order.orderID` to be unique across transactions within its first 8
/// characters, not merely as a whole.
pub(super) const ORDER_ID_UNIQUE_PREFIX_LEN: usize = 8;

// =============================================================================
// AUTH
// =============================================================================

#[derive(Debug, Clone)]
pub struct JpmorganOrbitalAuthType {
    pub username: Secret<String>,
    pub password: Secret<String>,
    pub merchant_id: Secret<String>,
    pub bin: String,
    pub terminal_id: String,
    /// ISO-4217 alphabetic code the MID is provisioned for. `None` disables the
    /// currency check entirely, which is the behaviour for every config that does
    /// not set it.
    pub merchant_config_currency: Option<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for JpmorganOrbitalAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(config: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match config {
            ConnectorSpecificConfig::JpmorganOrbital {
                username,
                password,
                merchant_id,
                bin,
                terminal_id,
                merchant_config_currency,
                ..
            } => {
                let bin = bin
                    .clone()
                    .filter(|value| !value.trim().is_empty())
                    .ok_or_else(|| {
                        error_stack::report!(IntegrationError::InvalidConnectorConfig {
                        config: "jpmorganorbital.bin",
                        context: IntegrationErrorContext {
                            suggested_action: Some(
                                "Set `bin` on the JpmorganOrbital connector config: \"000001\" \
                                 for the Stratus host (US) or \"000002\" for Tandem (Canada)."
                                    .to_string(),
                            ),
                            ..Default::default()
                        },
                    })
                    })?;
                let terminal_id = terminal_id
                    .clone()
                    .filter(|value| !value.trim().is_empty())
                    .ok_or_else(|| {
                        error_stack::report!(IntegrationError::InvalidConnectorConfig {
                            config: "jpmorganorbital.terminal_id",
                            context: IntegrationErrorContext {
                                suggested_action: Some(
                                    "Set `terminal_id` on the JpmorganOrbital connector config \
                                     (3 digits; \"001\" on Stratus, \"001\"-\"999\" on Tandem)."
                                        .to_string(),
                                ),
                                ..Default::default()
                            },
                        })
                    })?;

                Ok(Self {
                    username: username.clone(),
                    password: password.clone(),
                    merchant_id: merchant_id.clone(),
                    bin: bin.trim().to_string(),
                    terminal_id: terminal_id.trim().to_string(),
                    merchant_config_currency: merchant_config_currency
                        .clone()
                        .filter(|value| !value.trim().is_empty()),
                })
            }
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: IntegrationErrorContext {
                        suggested_action: Some(
                            "Send the JP Morgan Orbital credentials as \
                             x-connector-config: {\"config\":{\"JpmorganOrbital\":{\"username\":…,\
                             \"password\":…,\"merchant_id\":…,\"bin\":…,\"terminal_id\":…}}}."
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                }
            )),
        }
    }
}

// =============================================================================
// ORDER ID + RETRY TRACE
// =============================================================================

/// The `order.orderID` alphabet used when the reference has to be derived. Orbital also
/// allows `- , $ @ &` and space, but restricting the digest to `[0-9a-z]` keeps the value
/// URL-safe, unambiguous in logs, and free of any leading-space risk.
pub(super) const ORDER_ID_DIGEST_ALPHABET: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";

// =============================================================================
// REQUEST — POST /payments
// =============================================================================

#[derive(Debug, Clone, Serialize)]
pub struct JpmorganOrbitalMerchant {
    /// `000001` = Stratus (US), `000002` = Tandem (Canada).
    pub bin: String,
    /// Documented mandatory in the Payments Request guide but absent from every
    /// OpenAPI example; the header is authoritative. Sent here too because it cannot
    /// conflict (there is only one credential) and it satisfies the stricter reading.
    #[serde(rename = "merchantID")]
    pub merchant_id: Secret<String>,
    #[serde(rename = "terminalID")]
    pub terminal_id: String,
}

// =============================================================================
// RESPONSE
// =============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JpmorganOrbitalStatus {
    #[serde(rename = "procStatus")]
    pub proc_status: Option<String>,
    #[serde(rename = "procStatusMessage")]
    pub proc_status_message: Option<String>,
    #[serde(rename = "hostRespCode")]
    pub host_resp_code: Option<String>,
    #[serde(rename = "actualRespCd")]
    pub actual_resp_cd: Option<String>,
    /// Normalized authorization response code. `"00"` = approved; every other value
    /// is passed through verbatim.
    #[serde(rename = "respCode")]
    pub resp_code: Option<String>,
    #[serde(rename = "respCodeMessage")]
    pub resp_code_message: Option<String>,
    /// `0` declined, `1` approved, `2` message/system error.
    #[serde(rename = "approvalStatus")]
    pub approval_status: Option<String>,
    #[serde(rename = "authorizationCode")]
    pub authorization_code: Option<String>,
    #[serde(rename = "partialAuthOccurred")]
    pub partial_auth_occurred: Option<String>,
    /// CAVV response code for Visa Secure. Informational only — never derive the
    /// attempt status from it.
    #[serde(rename = "visaVbVRespCode")]
    pub visa_vbv_resp_code: Option<String>,
    #[serde(rename = "pymtBrandAuthResponseCode")]
    pub pymt_brand_auth_response_code: Option<String>,
    #[serde(rename = "pymtBrandResponseCodeCategory")]
    pub pymt_brand_response_code_category: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JpmorganOrbitalOrderResponse {
    #[serde(rename = "orderID")]
    pub order_id: Option<String>,
    #[serde(rename = "industryType")]
    pub industry_type: Option<String>,
    /// Gateway Transaction Reference Number → `connector_transaction_id`.
    #[serde(rename = "txRefNum")]
    pub tx_ref_num: Option<String>,
    /// Gateway Transaction Index. Required *alongside* `txRefNum` by any later
    /// Capture / Void / Refund, so it is persisted even though those flows are out of
    /// scope — without it a follow-up PR would need a data migration.
    #[serde(rename = "txRefIdx")]
    pub tx_ref_idx: Option<String>,
    #[serde(rename = "respDateTime")]
    pub resp_date_time: Option<String>,
    #[serde(rename = "authNetwkID")]
    pub auth_netwk_id: Option<String>,
    /// `0` = first response for this `retryTrace`; `>= 1` = an echoed duplicate.
    #[serde(rename = "retryAttempCount")]
    pub retry_attempt_count: Option<String>,
    pub status: Option<JpmorganOrbitalStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JpmorganOrbitalCardResponse {
    #[serde(rename = "cardBrand")]
    pub card_brand: Option<String>,
    /// Masked in the response (`545454XXXXXX5454`) — never a usable PAN.
    #[serde(rename = "ccAccountNum")]
    pub cc_account_num: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JpmorganOrbitalPaymentInstrumentResponse {
    pub card: Option<JpmorganOrbitalCardResponse>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JpmorganOrbitalAvsBilling {
    #[serde(rename = "avsRespCode")]
    pub avs_resp_code: Option<String>,
    #[serde(rename = "hostAVSRespCode")]
    pub host_avs_resp_code: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JpmorganOrbitalCardholderVerificationResponse {
    #[serde(rename = "cvvRespCode")]
    pub cvv_resp_code: Option<String>,
    #[serde(rename = "hostCVVRespCode")]
    pub host_cvv_resp_code: Option<String>,
}

/// `paymentsResponse`, and also the flat `{procStatus, procStatusMessage}` error body
/// every non-2xx uses.
///
/// Orbital nests the status at `order.status` on a 200 but puts the very same two
/// fields at the **top level** on an error, so both shapes are modelled here and
/// [`JpmorganOrbitalPaymentsResponse::proc_status_value`] reads whichever is present.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JpmorganOrbitalPaymentsResponse {
    pub version: Option<String>,
    #[serde(rename = "transType")]
    pub trans_type: Option<String>,
    #[serde(rename = "paymentInstrument")]
    pub payment_instrument: Option<JpmorganOrbitalPaymentInstrumentResponse>,
    pub order: Option<JpmorganOrbitalOrderResponse>,
    #[serde(rename = "avsBilling")]
    pub avs_billing: Option<JpmorganOrbitalAvsBilling>,
    #[serde(rename = "cardholderVerification")]
    pub cardholder_verification: Option<JpmorganOrbitalCardholderVerificationResponse>,
    /// Top-level, error-body-only form.
    #[serde(rename = "procStatus")]
    pub proc_status: Option<String>,
    /// Top-level, error-body-only form.
    #[serde(rename = "procStatusMessage")]
    pub proc_status_message: Option<String>,
}

impl JpmorganOrbitalPaymentsResponse {
    fn status(&self) -> Option<&JpmorganOrbitalStatus> {
        self.order.as_ref()?.status.as_ref()
    }

    /// `procStatus` from wherever this response carries it.
    fn proc_status_value(&self) -> Option<&str> {
        self.status()
            .and_then(|status| status.proc_status.as_deref())
            .or(self.proc_status.as_deref())
    }

    fn proc_status_message_value(&self) -> Option<&str> {
        self.status()
            .and_then(|status| status.proc_status_message.as_deref())
            .or(self.proc_status_message.as_deref())
    }

    fn approval_status_value(&self) -> Option<&str> {
        self.status()
            .and_then(|status| status.approval_status.as_deref())
    }

    fn gateway_accepted(&self) -> bool {
        self.proc_status_value()
            .map(|value| value.trim() == PROC_STATUS_SUCCESS)
            .unwrap_or(false)
    }

    fn issuer_approved(&self) -> bool {
        self.approval_status_value()
            .map(|value| value.trim() == APPROVAL_STATUS_APPROVED)
            .unwrap_or(false)
    }

    /// Orbital is a two-level protocol: the Gateway edit checks must pass **and** the
    /// issuer must approve. Both levels are checked, in that order.
    pub fn is_success(&self) -> bool {
        self.gateway_accepted() && self.issuer_approved()
    }

    pub fn connector_transaction_id(&self) -> Option<String> {
        self.order
            .as_ref()?
            .tx_ref_num
            .as_ref()
            .filter(|value| !value.trim().is_empty())
            .cloned()
    }

    pub(super) fn order_id(&self) -> Option<String> {
        self.order.as_ref()?.order_id.clone()
    }

    /// Persist everything a later Capture / Void / Refund or PSync will need.
    /// `txRefIdx` in particular is useless to this flow but mandatory for those.
    pub(super) fn connector_metadata(&self, retry_trace: &str) -> Option<serde_json::Value> {
        let order = self.order.as_ref()?;
        Some(serde_json::json!({
            "tx_ref_idx": order.tx_ref_idx,
            "order_id": order.order_id,
            "retry_trace": retry_trace,
            "retry_attempt_count": order.retry_attempt_count,
            "auth_netwk_id": order.auth_netwk_id,
            "authorization_code": self.status().and_then(|s| s.authorization_code.clone()),
            "visa_vbv_resp_code": self.status().and_then(|s| s.visa_vbv_resp_code.clone()),
            "avs_resp_code": self.avs_billing.as_ref().and_then(|a| a.avs_resp_code.clone()),
            "cvv_resp_code": self
                .cardholder_verification
                .as_ref()
                .and_then(|c| c.cvv_resp_code.clone()),
        }))
    }

    /// `Charged` vs `Authorized` is decided by the `transType` **sent**, not by
    /// anything in the response: an `AC` approval and an `A` approval produce byte
    /// identical `status` objects.
    pub(super) fn success_status(sent_trans_type: &str) -> AttemptStatus {
        if sent_trans_type == TRANS_TYPE_AUTH_CAPTURE {
            AttemptStatus::Charged
        } else {
            AttemptStatus::Authorized
        }
    }

    /// Almost every failure mode of this connector is terminal: `/payments` is
    /// synchronous, there is no challenge state and no webhook, so nothing here may map
    /// to `Pending` / `AuthenticationPending` / `Started`.
    ///
    /// The one exception is `procStatus` 9710, which means Orbital gave up waiting past
    /// its own 90-second ceiling. The original authorization may still have been
    /// approved, so recording it as `Failure` would both defeat the PSync recovery path
    /// and invite a double charge on re-attempt. It is `Unresolved` instead.
    ///
    /// This is the single funnel for the attempt status of every failure path — the
    /// `ErrorResponse` below and the `PaymentFlowData` of both the Authorize and PSync
    /// transforms all read it, so the 9710 carve-out cannot drift between them.
    pub(super) fn failure_status(&self) -> AttemptStatus {
        if self.proc_status_value().map(str::trim) == Some(PROC_STATUS_TIMED_OUT) {
            AttemptStatus::Unresolved
        } else {
            AttemptStatus::Failure
        }
    }

    /// The same question asked of an `/inquiry` answer, where a non-zero `procStatus` means
    /// something different than it does on `/payments`.
    ///
    /// On `/inquiry` a non-zero `procStatus` says the **inquiry** did not complete: no record
    /// for this `retryTrace`, past Orbital's 48-hour window, or a lookup keyed on a different
    /// reference. It says nothing at all about the payment. A payment that was found and
    /// declined answers `procStatus "0"` with `approvalStatus "0"` instead, and that is the
    /// only PSync answer that may be recorded as terminal.
    ///
    /// Reusing [`Self::failure_status`] here would stamp `Failure` on exactly the
    /// charged-but-response-lost payment PSync exists to recover, so anything short of a
    /// completed inquiry stays `Unresolved`.
    pub(super) fn inquiry_failure_status(&self) -> AttemptStatus {
        if self.gateway_accepted() {
            self.failure_status()
        } else {
            AttemptStatus::Unresolved
        }
    }

    /// Build an `ErrorResponse` covering all three of Orbital's failure layers:
    /// a non-2xx with the flat `messages` body, a 200 whose `procStatus != "0"`
    /// (gateway edit-check failure) and a 200 whose `approvalStatus != "1"`
    /// (issuer decline or host error).
    pub fn to_error_response(&self, http_code: u16) -> ErrorResponse {
        self.error_response_with_status(http_code, self.failure_status())
    }

    /// [`Self::to_error_response`] with the attempt status supplied by the caller, for flows
    /// that read a failure differently than Authorize does — see
    /// [`Self::inquiry_failure_status`]. `PaymentFlowData.status` and the status carried on
    /// the `ErrorResponse` are set independently, so both must come from the same decision or
    /// they drift apart.
    pub(super) fn error_response_with_status(
        &self,
        http_code: u16,
        attempt_status: AttemptStatus,
    ) -> ErrorResponse {
        let gateway_failure = !self.gateway_accepted();

        let (code, message, reason) = if gateway_failure {
            (
                self.proc_status_value()
                    .map(str::to_string)
                    .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string()),
                self.proc_status_message_value()
                    .map(str::to_string)
                    .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string()),
                self.proc_status_message_value().map(str::to_string),
            )
        } else {
            let status = self.status();
            (
                status
                    .and_then(|s| s.resp_code.clone())
                    .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string()),
                status
                    .and_then(|s| s.resp_code_message.clone())
                    .or_else(|| self.proc_status_message_value().map(str::to_string))
                    .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string()),
                status
                    .and_then(|s| s.host_resp_code.clone())
                    .or_else(|| status.and_then(|s| s.resp_code_message.clone())),
            )
        };

        ErrorResponse {
            status_code: http_code,
            code,
            message,
            reason,
            // A 408 means Orbital did not finish inside its own ceiling; the
            // authorization may still land, so the attempt is left unresolved for PSync
            // to settle. 5xx never reaches here — the framework default handles it.
            attempt_status: (http_code != HTTP_REQUEST_TIMEOUT)
                .then_some(FlowStatus::Payment(attempt_status)),
            // The attempt exists at the gateway whenever a txRefNum came back, even
            // on a decline, so surface it.
            connector_transaction_id: self.connector_transaction_id(),
            // Orbital exposes no network decline/advice fields of its own.
            network_decline_code: None,
            network_advice_code: None,
            network_error_message: None,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        }
    }
}
