use super::*;

// ===== RESOURCE ID PREFIXES =====

/// `^chrg_\d{18,20}` — a Charge.
pub const CHARGE_ID_PREFIX: &str = "chrg_";
/// `^hld_\d{18,20}` — a Hold.
pub const HOLD_ID_PREFIX: &str = "hld_";

// ===== REQUEST: CREATE CHARGE / CREATE HOLD =====

/// Body of `POST /v1/charges` **and** `POST /v1/holds` — the two endpoints take an
/// identical payload in this scope, only the URL differs (see `paydotcom.rs`).
#[derive(Debug, Serialize)]
pub struct PaydotcomCreateResourceRequest<T: PaymentMethodDataTypes> {
    pub amount: MinorUnit,
    /// Serialised as lower-case ISO-4217; see `paydotcom_currency`.
    #[serde(serialize_with = "paydotcom_currency::serialize")]
    pub currency: common_enums::Currency,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub customer_reference_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payment_method_options: Option<PaydotcomPaymentMethodOptions>,
    pub source_data: PaydotcomSourceData<T>,
}

/// `POST /v1/{charges|holds}/{id}/confirm` documents no request body. The macro-generated
/// `get_request_body` always emits one, so an empty object is sent; Pay.com ignores it.
#[derive(Debug, Serialize)]
pub struct PaydotcomConfirmRequest {}

/// The Authorize flow covers two different HTTP calls (see `PaydotcomAuthorizeLeg`), so
/// its request body is a union. `untagged` keeps each variant's own JSON shape.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum PaydotcomAuthorizeRequest<T: PaymentMethodDataTypes> {
    /// No-3DS or external-MPI 3DS: create the Charge/Hold outright.
    Create(Box<PaydotcomCreateResourceRequest<T>>),
    /// Gateway 3DS leg 3: settle after the shopper came back from the challenge.
    Confirm(PaydotcomConfirmRequest),
}

#[derive(Debug, Serialize)]
pub struct PaydotcomPaymentMethodOptions {
    pub card: PaydotcomCardOptions,
}

#[derive(Debug, Serialize)]
pub struct PaydotcomCardOptions {
    pub request_threed_secure: PaydotcomThreeDsRequest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PaydotcomThreeDsRequest {
    None,
    Automatic,
    Challenge,
    Exemption,
}

#[derive(Debug, Serialize)]
pub struct PaydotcomSourceData<T: PaymentMethodDataTypes> {
    #[serde(rename = "type")]
    pub source_type: PaydotcomSourceType,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<PaydotcomCardSourceDetails<T>>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub network_token: Option<PaydotcomNetworkTokenDetails>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub billing_details: Option<PaydotcomBillingDetails>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub setup_future_usage: Option<PaydotcomSetupFutureUsage>,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PaydotcomSourceType {
    Card,
    NetworkToken,
    /// MIT Variant C — explicit payment-method + network mandate id in source_data.
    Source,
}

/// Controls storage of payment details for future off-session use.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PaydotcomSetupFutureUsage {
    OffSession,
}

/// Pre-decrypted DPAN source — used for both Apple Pay and Google Pay when the
/// merchant has already decrypted the payment token.
/// `source_data.type = "network_token"`
#[derive(Debug, Serialize)]
pub struct PaydotcomNetworkTokenDetails {
    pub token: Secret<String>,
    pub token_type: PaydotcomNetworkTokenType,
    pub expiry_month: Secret<String>,
    pub expiry_year: Secret<String>,
    pub three_ds: PaydotcomNetworkTokenThreeDs,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PaydotcomNetworkTokenType {
    Applepay,
    Googlepay,
}

#[derive(Debug, Serialize)]
pub struct PaydotcomNetworkTokenThreeDs {
    /// ECI is optional — Amex/Discover Apple Pay tokens routinely omit it. Absent
    /// ECI is passed through rather than rejected client-side; Pay.com decides.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eci: Option<String>,
    pub cryptogram: Secret<String>,
}

// Encrypted Apple Pay / Google Pay blob forwarding (source_data.type = "applepay" /
// "googlepay") is not implemented. Use the pre-decrypted DPAN path (network_token).

#[derive(Debug, Serialize)]
pub struct PaydotcomCardSourceDetails<T: PaymentMethodDataTypes> {
    pub number: RawCardNumber<T>,
    pub expiry_month: Secret<String>,
    pub expiry_year: Secret<String>,
    /// `cvc`, **not** `cvv` — see the module docs.
    pub cvc: Secret<String>,
    /// Cardholder name. Mandatory: Pay.com expects the name as it appears on the card,
    /// so the billing name is deliberately NOT used as a fallback — the two can differ.
    pub name: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub billing_address: Option<PaydotcomAddress>,
    /// External-MPI pass-through. Mutually exclusive with `authentication_context`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub three_ds: Option<PaydotcomThreeDsRaw>,
    /// Gateway-driven 3DS input. Mutually exclusive with `three_ds`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authentication_context: Option<PaydotcomAuthenticationContext>,
}

#[derive(Debug, Serialize)]
pub struct PaydotcomThreeDsRaw {
    pub eci: String,
    pub cavv: Secret<String>,
    /// Masked alongside `cavv`: both are authentication artefacts that should never
    /// surface in a log line, even though the domain model keeps this one unmasked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ds_trans_id: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub xid: Option<String>,
    /// Always sent explicitly so a 2.x authentication is not downgraded to the
    /// documented `1.0.0` default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct PaydotcomAuthenticationContext {
    pub browser_details: PaydotcomBrowserDetails,
    pub customer_ip_address: Secret<String, common_utils::pii::IpAddress>,
}

#[derive(Debug, Serialize)]
pub struct PaydotcomBrowserDetails {
    pub java_enabled: bool,
    /// UCS spells this `java_script_enabled`; Pay.com spells it `javascript_enabled`.
    pub javascript_enabled: bool,
    pub user_agent: String,
    pub accept_header: String,
    pub language: String,
    pub color_depth: u8,
    pub screen_height: u32,
    pub screen_width: u32,
    /// UCS spells this `time_zone`.
    pub timezone_offset: i32,
}

#[derive(Debug, Serialize)]
pub struct PaydotcomBillingDetails {
    pub email: common_utils::pii::Email,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<PaydotcomAddress>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaydotcomAddress {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line1: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line2: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub city: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub postal_code: Option<Secret<String>>,
    /// ISO 3166-1 alpha-2.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<common_enums::CountryAlpha2>,
}

impl PaydotcomAddress {
    pub(super) fn is_empty(&self) -> bool {
        self.line1.is_none()
            && self.line2.is_none()
            && self.city.is_none()
            && self.state.is_none()
            && self.postal_code.is_none()
            && self.country.is_none()
    }
}

/// Metadata key under which the `chrg_…` / `hld_…` id is mirrored on
/// `connector_feature_data`, for callers that drive the gRPC flows directly instead of
/// letting an orchestrator carry `authentication_data` between them.
pub const PAYDOTCOM_RESOURCE_METADATA_KEY: &str = "paydotcom_resource";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaydotcomChargeStatus {
    Succeeded,
    Failed,
    Pending,
    RequiresAuthentication,
    RequiresConfirmation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaydotcomHoldStatus {
    RequiresCapture,
    Succeeded,
    Failed,
    RequiresAuthentication,
    RequiresConfirmation,
    /// Absent from the OpenAPI enum but returned by `POST /v1/holds/{id}/cancel`.
    Canceled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaydotcomRefundStatus {
    Succeeded,
    Failed,
    Pending,
}

impl From<PaydotcomChargeStatus> for AttemptStatus {
    fn from(status: PaydotcomChargeStatus) -> Self {
        match status {
            // A Charge *is* a captured payment; `paid` describes settlement, not capture,
            // so it must not gate this mapping.
            PaydotcomChargeStatus::Succeeded => Self::Charged,
            PaydotcomChargeStatus::Pending => Self::Pending,
            PaydotcomChargeStatus::RequiresAuthentication
            | PaydotcomChargeStatus::RequiresConfirmation => Self::AuthenticationPending,
            PaydotcomChargeStatus::Failed => Self::Failure,
        }
    }
}

impl From<PaydotcomHoldStatus> for AttemptStatus {
    fn from(status: PaydotcomHoldStatus) -> Self {
        match status {
            PaydotcomHoldStatus::RequiresCapture => Self::Authorized,
            PaydotcomHoldStatus::Succeeded => Self::Charged,
            PaydotcomHoldStatus::Canceled => Self::Voided,
            PaydotcomHoldStatus::RequiresAuthentication
            | PaydotcomHoldStatus::RequiresConfirmation => Self::AuthenticationPending,
            PaydotcomHoldStatus::Failed => Self::Failure,
        }
    }
}

impl From<PaydotcomRefundStatus> for RefundStatus {
    fn from(status: PaydotcomRefundStatus) -> Self {
        match status {
            PaydotcomRefundStatus::Succeeded => Self::Success,
            PaydotcomRefundStatus::Pending => Self::Pending,
            PaydotcomRefundStatus::Failed => Self::Failure,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PaydotcomChargeResponse {
    pub id: String,
    pub status: PaydotcomChargeStatus,
    pub amount: Option<MinorUnit>,
    pub amount_refunded: Option<MinorUnit>,
    #[serde(
        default,
        serialize_with = "paydotcom_currency::option::serialize",
        deserialize_with = "paydotcom_currency::option::deserialize"
    )]
    pub currency: Option<common_enums::Currency>,
    pub reference: Option<String>,
    /// Set when the Charge was produced by capturing a Hold.
    pub hold: Option<String>,
    pub failure_code: Option<String>,
    pub failure_message: Option<String>,
    /// The network transaction identifier returned by Pay.com after mandate setup.
    /// Used as `connector_mandate_id` in the SetupMandate response.
    pub underlying_network_id: Option<String>,
    /// Pay.com payment-method id (`pm_card_…`) tied to this charge. Typed as
    /// `serde_json::Value` rather than `String` because the wire shape is unverified —
    /// if Pay.com ever returns an object (`{"id":"pm_…"}`) a bare `String` would cause
    /// all five flows sharing this struct to fail deserialization. `as_str()` extracts
    /// the bare id when present; mismatched shapes are silently ignored at no cost.
    pub source: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PaydotcomHoldResponse {
    pub id: String,
    pub status: PaydotcomHoldStatus,
    pub amount: Option<MinorUnit>,
    pub amount_capturable: Option<MinorUnit>,
    #[serde(
        default,
        serialize_with = "paydotcom_currency::option::serialize",
        deserialize_with = "paydotcom_currency::option::deserialize"
    )]
    pub currency: Option<common_enums::Currency>,
    pub reference: Option<String>,
    pub canceled: Option<bool>,
    pub failure_code: Option<String>,
    pub failure_message: Option<String>,
    /// The network transaction identifier returned by Pay.com after mandate setup.
    /// Used as `connector_mandate_id` in the SetupMandate response.
    pub underlying_network_id: Option<String>,
    /// Same as `PaydotcomChargeResponse::source` — typed as `serde_json::Value` for the
    /// same reason (unverified wire shape; soft-fail on mismatch).
    pub source: Option<serde_json::Value>,
}

/// `POST /v1/sessions/authentication/linked` — carries the challenge URL the shopper is
/// redirected to.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PaydotcomAuthenticationSessionResponse {
    pub id: String,
    pub status: PaydotcomAuthenticationSessionStatus,
    /// The challenge page, e.g. `https://sca.pay.com/authenticate?client_secret=<jwt>`.
    pub url: Option<String>,
    /// Set when the session authenticates a Charge.
    pub charge: Option<String>,
    /// Set when the session authenticates a Hold.
    pub hold: Option<String>,
    pub return_url: Option<String>,
    // `client_secret` is a Pay Components (browser SDK) credential and is out of scope;
    // it is deliberately not deserialized so it can never reach a log.
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaydotcomAuthenticationSessionStatus {
    Open,
    Authenticated,
    Failed,
}

/// All three objects carry a `resource` discriminator; an internally tagged enum is used
/// rather than `untagged` because Charge and Hold overlap heavily and `untagged` would
/// silently pick the wrong arm.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "resource", rename_all = "snake_case")]
pub enum PaydotcomPaymentsResponse {
    Charge(Box<PaydotcomChargeResponse>),
    Hold(Box<PaydotcomHoldResponse>),
    AuthenticationSession(Box<PaydotcomAuthenticationSessionResponse>),
}

impl PaydotcomPaymentsResponse {
    /// The id this response is *about*. For an authentication session that is the linked
    /// Charge/Hold, never the `sca_…` id — the attempt's connector transaction id must not
    /// change across the challenge leg.
    pub fn id(&self) -> &str {
        match self {
            Self::Charge(charge) => &charge.id,
            Self::Hold(hold) => &hold.id,
            Self::AuthenticationSession(session) => session
                .charge
                .as_deref()
                .or(session.hold.as_deref())
                .unwrap_or(&session.id),
        }
    }

    pub fn challenge_url(&self) -> Option<&str> {
        match self {
            Self::AuthenticationSession(session) => session.url.as_deref(),
            _ => None,
        }
    }

    pub fn attempt_status(&self) -> AttemptStatus {
        match self {
            Self::Charge(charge) => AttemptStatus::from(charge.status),
            Self::Hold(hold) => {
                // `cancel` answers with `canceled: true`; trust the boolean over any
                // status value the enum did not expect.
                if hold.canceled.unwrap_or(false) {
                    AttemptStatus::Voided
                } else {
                    AttemptStatus::from(hold.status)
                }
            }
            // The session exists only to hand the shopper a challenge page.
            Self::AuthenticationSession(session) => match session.status {
                PaydotcomAuthenticationSessionStatus::Failed => AttemptStatus::AuthenticationFailed,
                PaydotcomAuthenticationSessionStatus::Open
                | PaydotcomAuthenticationSessionStatus::Authenticated => {
                    AttemptStatus::AuthenticationPending
                }
            },
        }
    }

    pub fn reference(&self) -> Option<String> {
        match self {
            Self::Charge(charge) => charge.reference.clone(),
            Self::Hold(hold) => hold.reference.clone(),
            Self::AuthenticationSession(_) => None,
        }
    }

    pub fn amount(&self) -> Option<MinorUnit> {
        match self {
            Self::Charge(charge) => charge.amount,
            Self::Hold(hold) => hold.amount,
            Self::AuthenticationSession(_) => None,
        }
    }

    /// True while the resource is parked waiting for the shopper to authenticate.
    pub fn awaits_authentication(&self) -> bool {
        matches!(
            self,
            Self::Charge(charge)
                if matches!(charge.status, PaydotcomChargeStatus::RequiresAuthentication)
        ) || matches!(
            self,
            Self::Hold(hold)
                if matches!(hold.status, PaydotcomHoldStatus::RequiresAuthentication)
        )
    }

    /// Republished on every leg so the caller keeps handing the resource id back until the journey ends.
    pub fn pending_metadata(&self) -> Option<serde_json::Value> {
        (self.awaits_authentication() || matches!(self, Self::AuthenticationSession(_)))
            .then(|| serde_json::json!({ PAYDOTCOM_RESOURCE_METADATA_KEY: self.id() }))
    }

    fn failure(&self) -> (Option<String>, Option<String>) {
        match self {
            Self::Charge(charge) => (charge.failure_code.clone(), charge.failure_message.clone()),
            Self::Hold(hold) => (hold.failure_code.clone(), hold.failure_message.clone()),
            Self::AuthenticationSession(_) => (None, None),
        }
    }

    /// A 2xx carrying `status: "failed"` is the normal decline path; `attempt_status` is
    /// caller-derived so a declined capture is not misreported as a failed payment.
    pub(super) fn in_band_error(
        &self,
        http_code: u16,
        attempt_status: AttemptStatus,
    ) -> ErrorResponse {
        let (failure_code, failure_message) = self.failure();
        ErrorResponse {
            status_code: http_code,
            code: failure_code
                .clone()
                .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
            message: failure_message
                .clone()
                .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
            reason: failure_message,
            attempt_status: Some(FlowStatus::Payment(attempt_status)),
            connector_transaction_id: Some(self.id().to_string()),
            network_decline_code: failure_code,
            network_advice_code: None,
            network_error_message: None,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        }
    }

    pub(super) fn transaction_response(&self, http_code: u16) -> PaymentsResponseData {
        PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(self.id().to_string()),
            // The shopper is sent to the challenge page with a plain GET.
            redirection_data: self.challenge_url().map(|url| {
                Box::new(RedirectForm::Form {
                    endpoint: url.to_string(),
                    method: Method::Get,
                    form_fields: std::collections::HashMap::new(),
                })
            }),
            mandate_reference: None,
            // While the gateway-3DS journey is unfinished the resource id has to be
            // republished HERE, not only on `PaymentFlowData::connector_feature_data`:
            // the Authorize response maps `PaymentsResponseData::connector_metadata` (and
            // only that) onto the gRPC `connector_feature_data`, so anything left on the
            // flow data is dropped and the caller cannot drive the `/confirm` leg.
            connector_metadata: self.pending_metadata().or_else(|| match self {
                Self::Charge(charge) => charge
                    .hold
                    .as_ref()
                    .map(|hold| serde_json::json!({ "hold": hold })),
                Self::Hold(_) | Self::AuthenticationSession(_) => None,
            }),
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: self.reference(),
            incremental_authorization_allowed: None,
            status_code: http_code,
            splits: None,
            payment_account_reference: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PaydotcomRefundResponse {
    pub id: String,
    pub status: PaydotcomRefundStatus,
    pub amount: Option<MinorUnit>,
    #[serde(
        default,
        serialize_with = "paydotcom_currency::option::serialize",
        deserialize_with = "paydotcom_currency::option::deserialize"
    )]
    pub currency: Option<common_enums::Currency>,
    pub charge: Option<String>,
    pub reference: Option<String>,
    pub failure_code: Option<String>,
    pub failure_message: Option<String>,
}

impl PaydotcomRefundResponse {
    /// A 2xx carrying `status: "failed"` is how Pay.com reports a declined refund.
    pub(super) fn in_band_error(&self, http_code: u16) -> ErrorResponse {
        ErrorResponse {
            status_code: http_code,
            code: self
                .failure_code
                .clone()
                .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
            message: self
                .failure_message
                .clone()
                .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
            reason: self.failure_message.clone(),
            attempt_status: Some(FlowStatus::Refund(RefundStatus::Failure)),
            connector_transaction_id: self.charge.clone(),
            network_decline_code: self.failure_code.clone(),
            network_advice_code: None,
            network_error_message: self.failure_message.clone(),
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        }
    }
}
