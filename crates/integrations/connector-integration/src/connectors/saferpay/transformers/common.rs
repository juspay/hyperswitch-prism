use super::*;

/// Saferpay JSON API contract version this integration is pinned to. Every
/// `RequestHeader` must carry it; bumping it changes the wire contract.
pub const SAFERPAY_SPEC_VERSION: &str = "1.44";
pub(super) const SAFERPAY_TRANSACTION_DOC_URL: &str =
    "https://docs.saferpay.com/home/open-api-specification-beta/transaction";

/// `RetryIndicator` for a first attempt. Saferpay allows 0-9, incremented per retry
/// of the *same* `RequestId`. The caller supplies the stable logical request id.
const RETRY_INDICATOR_FIRST_ATTEMPT: u8 = 0;

/// `Payment.Description` is documented as optional but the Saferpay Backoffice needs
/// a value to render the transaction, so a fallback is always sent.
pub(super) const DEFAULT_PAYMENT_DESCRIPTION: &str = "Payment";

/// Saferpay caps `OrderId` at 80 characters and rejects longer values outright.
pub(super) const ORDER_ID_MAX_LEN: usize = 80;

/// `Transaction.Type` — which leg of the payment a transaction object describes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SaferpayTransactionType {
    #[serde(rename = "PAYMENT")]
    Payment,
    #[serde(rename = "REFUND")]
    Refund,
    /// Anything Saferpay adds later. Kept so an unknown type is reported rather
    /// than failing the whole response parse.
    #[serde(other)]
    Unknown,
}

/// `Transaction.Status`. Saferpay spells the cancelled state `CANCELED` with a
/// single `L`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SaferpayTransactionStatus {
    #[serde(rename = "AUTHORIZED")]
    Authorized,
    #[serde(rename = "CAPTURED")]
    Captured,
    #[serde(rename = "PENDING")]
    Pending,
    #[serde(rename = "CANCELED")]
    Canceled,
    /// Unrecognised status. Treated as pending rather than rejected, so a status
    /// Saferpay introduces later degrades to "still in flight" instead of
    /// failing the response.
    #[serde(other)]
    Unknown,
}

/// Key under which the Capture flow publishes the `CaptureId` in
/// `connector_metadata`, and under which the Refund flow expects to find it in
/// `RefundsData::refund_connector_metadata`.
pub const CAPTURE_ID_METADATA_KEY: &str = "capture_id";
/// Authorized total used to distinguish a full Capture from a partial Capture.
pub const AUTHORIZED_AMOUNT_METADATA_KEY: &str = "authorized_amount";
/// Marks which leg of the flow last wrote the metadata blob.
pub const SAFERPAY_STAGE_METADATA_KEY: &str = "stage";
/// Stage written by the 3DS `Initialize` leg, while the session token is live.
pub const STAGE_INITIALIZED: &str = "initialized";
/// Key under which the 3DS `Initialize` response publishes the Saferpay session
/// token in `connector_metadata`.
pub const SAFERPAY_TOKEN_METADATA_KEY: &str = "saferpay_token";

// =============================================================================
// AUTH
// =============================================================================

/// Saferpay credentials.
///
/// `username` / `password` form the HTTP Basic header; `customer_id` and
/// `terminal_id` are **not** headers — they travel inside the JSON body
/// (`RequestHeader.CustomerId` and the top-level `TerminalId` respectively).
#[derive(Debug, Clone)]
pub struct SaferpayAuthType {
    pub username: Secret<String>,
    pub password: Secret<String>,
    pub customer_id: Secret<String>,
    pub terminal_id: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for SaferpayAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Saferpay {
                api_key,
                key1,
                api_secret,
                key2,
                ..
            } => Ok(Self {
                username: api_key.to_owned(),
                password: key1.to_owned(),
                customer_id: api_secret.to_owned(),
                terminal_id: key2.to_owned(),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType { context: context() }
            )),
        }
    }
}

impl SaferpayAuthType {
    /// `Authorization: Basic base64(username:password)`.
    pub fn basic_auth_value(&self) -> String {
        use base64::Engine;
        let raw = format!("{}:{}", self.username.peek(), self.password.peek());
        format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(raw)
        )
    }
}

// =============================================================================
// SHARED ENVELOPE
// =============================================================================

/// Mandatory envelope on every Saferpay request.
///
/// `RequestId` identifies one logical connector request. Retries must reuse it so
/// Saferpay can recognize the retry instead of executing the operation twice.
#[derive(Debug, Clone, Serialize)]
pub struct SaferpayRequestHeader {
    #[serde(rename = "SpecVersion")]
    pub spec_version: String,
    #[serde(rename = "CustomerId")]
    pub customer_id: Secret<String>,
    #[serde(rename = "RequestId")]
    pub request_id: String,
    #[serde(rename = "RetryIndicator")]
    pub retry_indicator: u8,
}

impl SaferpayRequestHeader {
    pub(super) fn new(auth: &SaferpayAuthType, request_id: String) -> Self {
        Self {
            spec_version: SAFERPAY_SPEC_VERSION.to_string(),
            customer_id: auth.customer_id.clone(),
            request_id,
            retry_indicator: RETRY_INDICATOR_FIRST_ATTEMPT,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaferpayResponseHeader {
    #[serde(rename = "SpecVersion")]
    pub spec_version: Option<String>,
    #[serde(rename = "RequestId")]
    pub request_id: Option<String>,
}

/// `Amount.Value` is a **string** in minor units — Saferpay rejects a numeric value.
#[derive(Debug, Clone, Serialize)]
pub struct SaferpayAmount {
    #[serde(rename = "Value")]
    pub value: StringMinorUnit,
    #[serde(rename = "CurrencyCode")]
    pub currency_code: common_enums::Currency,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaferpayAmountResponse {
    #[serde(rename = "Value")]
    pub value: Option<String>,
    #[serde(rename = "CurrencyCode")]
    pub currency_code: Option<String>,
}

/// Names an existing transaction (payment **or** refund leg) by its Saferpay id.
#[derive(Debug, Clone, Serialize)]
pub struct SaferpayTransactionReference {
    #[serde(rename = "TransactionId")]
    pub transaction_id: String,
}

// =============================================================================
// AUTHORIZE REQUEST (`AuthorizeDirect` and `Initialize`)
// =============================================================================

#[derive(Debug, Clone, Serialize)]
pub struct SaferpayPaymentDetails {
    #[serde(rename = "Amount")]
    pub amount: SaferpayAmount,
    #[serde(rename = "OrderId", skip_serializing_if = "Option::is_none")]
    pub order_id: Option<String>,
    #[serde(rename = "Description")]
    pub description: String,
}

/// `ExpYear` and `ExpMonth` are JSON **numbers**, not strings — the single most
/// common Saferpay integration trap.
#[derive(Debug, Clone, Serialize)]
pub struct SaferpayCardDetails<T: PaymentMethodDataTypes> {
    #[serde(rename = "Number")]
    pub number: RawCardNumber<T>,
    #[serde(rename = "ExpYear")]
    pub exp_year: Secret<u16>,
    #[serde(rename = "ExpMonth")]
    pub exp_month: Secret<u8>,
    #[serde(rename = "VerificationCode", skip_serializing_if = "Option::is_none")]
    pub verification_code: Option<Secret<String>>,
    #[serde(rename = "HolderName", skip_serializing_if = "Option::is_none")]
    pub holder_name: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SaferpayPaymentMeans<T: PaymentMethodDataTypes> {
    #[serde(rename = "Card")]
    pub card: SaferpayCardDetails<T>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SaferpayReturnUrl {
    #[serde(rename = "Url")]
    pub url: String,
}

/// `ThreeDsChallenge: FORCE` makes the challenged flow deterministic instead of
/// leaving frictionless-vs-challenge to the issuer.
#[derive(Debug, Clone, Serialize)]
pub struct SaferpayAuthentication {
    #[serde(rename = "ThreeDsChallenge")]
    pub three_ds_challenge: &'static str,
}

/// Body for `POST /Payment/v1/Transaction/AuthorizeDirect` (non-3DS) and
/// `POST /Payment/v1/Transaction/Initialize` (3DS). The two differ only by the
/// presence of `ReturnUrl` / `Authentication`; `TerminalId` is required on both and
/// on no other endpoint.
#[derive(Debug, Clone, Serialize)]
pub struct SaferpayCardAuthorizationRequest<T: PaymentMethodDataTypes> {
    #[serde(rename = "RequestHeader")]
    pub request_header: SaferpayRequestHeader,
    #[serde(rename = "TerminalId")]
    pub terminal_id: Secret<String>,
    #[serde(rename = "Payment")]
    pub payment: SaferpayPaymentDetails,
    #[serde(rename = "PaymentMeans")]
    pub payment_means: SaferpayPaymentMeans<T>,
    #[serde(rename = "ReturnUrl", skip_serializing_if = "Option::is_none")]
    pub return_url: Option<SaferpayReturnUrl>,
    #[serde(rename = "Authentication", skip_serializing_if = "Option::is_none")]
    pub authentication: Option<SaferpayAuthentication>,
}

// =============================================================================
// SHARED RESPONSE SHAPES
// =============================================================================

/// The `Transaction` object returned by `AuthorizeDirect`, the token-based
/// `Authorize`, `Refund` and `Inquire`. `Type` discriminates a payment leg from a
/// refund leg; `CaptureId` only appears once the leg has been captured.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaferpayTransaction {
    #[serde(rename = "Type")]
    pub transaction_type: Option<SaferpayTransactionType>,
    #[serde(rename = "Status")]
    pub status: Option<SaferpayTransactionStatus>,
    #[serde(rename = "Id")]
    pub id: String,
    #[serde(rename = "CaptureId")]
    pub capture_id: Option<String>,
    #[serde(rename = "Date")]
    pub date: Option<String>,
    #[serde(rename = "Amount")]
    pub amount: Option<SaferpayAmountResponse>,
    #[serde(rename = "OrderId")]
    pub order_id: Option<String>,
    #[serde(rename = "AcquirerName")]
    pub acquirer_name: Option<String>,
    #[serde(rename = "AcquirerReference")]
    pub acquirer_reference: Option<String>,
    #[serde(rename = "SixTransactionReference")]
    pub six_transaction_reference: Option<String>,
    #[serde(rename = "ApprovalCode")]
    pub approval_code: Option<String>,
}

impl SaferpayTransaction {
    fn transaction_status(&self) -> SaferpayTransactionStatus {
        self.status.unwrap_or(SaferpayTransactionStatus::Unknown)
    }

    /// Payment-leg status. Saferpay never auto-captures on this interface: an
    /// `AuthorizeDirect` / token `Authorize` always answers `AUTHORIZED`, and the
    /// caller settles with an explicit Capture regardless of `capture_method`.
    pub(super) fn attempt_status(&self) -> AttemptStatus {
        match self.transaction_status() {
            SaferpayTransactionStatus::Authorized => AttemptStatus::Authorized,
            SaferpayTransactionStatus::Captured => AttemptStatus::Charged,
            SaferpayTransactionStatus::Canceled => AttemptStatus::Voided,
            SaferpayTransactionStatus::Pending | SaferpayTransactionStatus::Unknown => {
                AttemptStatus::Pending
            }
        }
    }

    /// Refund-leg status. A refund that is still `AUTHORIZED` has **not** moved any
    /// money — Saferpay requires the refund transaction itself to be captured — so
    /// it is reported as `Pending`, never `Success`.
    pub(super) fn refund_status(&self) -> RefundStatus {
        match self.transaction_status() {
            SaferpayTransactionStatus::Captured => RefundStatus::Success,
            SaferpayTransactionStatus::Authorized
            | SaferpayTransactionStatus::Pending
            | SaferpayTransactionStatus::Unknown => RefundStatus::Pending,
            SaferpayTransactionStatus::Canceled => RefundStatus::Failure,
        }
    }

    pub(super) fn connector_metadata(&self) -> Option<serde_json::Value> {
        let mut metadata = serde_json::Map::new();

        if let Some(capture_id) = self.capture_id.as_ref() {
            metadata.insert(
                CAPTURE_ID_METADATA_KEY.to_string(),
                serde_json::Value::String(capture_id.clone()),
            );
        }

        if let Some(authorized_amount) = self
            .amount
            .as_ref()
            .and_then(|amount| amount.value.as_ref())
        {
            metadata.insert(
                AUTHORIZED_AMOUNT_METADATA_KEY.to_string(),
                serde_json::Value::String(authorized_amount.clone()),
            );
        }

        (!metadata.is_empty()).then_some(serde_json::Value::Object(metadata))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaferpayRedirect {
    #[serde(rename = "RedirectUrl")]
    pub redirect_url: Option<String>,
    #[serde(rename = "PaymentMeansRequired")]
    pub payment_means_required: Option<bool>,
}

/// Response envelope shared by `AuthorizeDirect`, `Initialize`, the token-based
/// `Authorize` and `Inquire`.
///
/// `Initialize` answers with `Token` + `Redirect` and **no** `Transaction` (no
/// transaction id exists yet); the other three answer with `Transaction`. Every
/// field is therefore optional and the two shapes are discriminated at mapping time.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaferpayPaymentsResponse {
    #[serde(rename = "ResponseHeader")]
    pub response_header: Option<SaferpayResponseHeader>,
    #[serde(rename = "Transaction")]
    pub transaction: Option<SaferpayTransaction>,
    #[serde(rename = "Token")]
    pub token: Option<String>,
    #[serde(rename = "Expiration")]
    pub expiration: Option<String>,
    #[serde(rename = "RedirectRequired")]
    pub redirect_required: Option<bool>,
    #[serde(rename = "Redirect")]
    pub redirect: Option<SaferpayRedirect>,
    #[serde(rename = "LiabilityShift")]
    pub liability_shift: Option<bool>,
}

impl SaferpayPaymentsResponse {
    pub(super) fn redirect_form(&self) -> Option<RedirectForm> {
        // Saferpay hands back an absolute URL whose path already carries the
        // session token; it is opened with a plain GET and has no form fields.
        self.redirect
            .as_ref()
            .and_then(|redirect| redirect.redirect_url.as_deref())
            .map(str::trim)
            .filter(|url| !url.is_empty())
            .map(|url| RedirectForm::Form {
                endpoint: url.to_string(),
                method: Method::Get,
                form_fields: HashMap::new(),
            })
    }

    /// Metadata emitted alongside an `Initialize` response so the token survives to
    /// the settle Authorize that finalises the 3DS transaction.
    pub(super) fn initialize_metadata(&self, token: &str) -> Option<serde_json::Value> {
        Some(serde_json::json!({
            SAFERPAY_TOKEN_METADATA_KEY: token,
            SAFERPAY_STAGE_METADATA_KEY: STAGE_INITIALIZED,
        }))
    }
}

/// The Capture response carries **no `Transaction` object and no transaction id** —
/// only the `CaptureId` that a later Refund must reference.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaferpayCaptureResponse {
    #[serde(rename = "ResponseHeader")]
    pub response_header: Option<SaferpayResponseHeader>,
    #[serde(rename = "CaptureId")]
    pub capture_id: String,
    #[serde(rename = "Status")]
    pub status: Option<SaferpayTransactionStatus>,
    #[serde(rename = "Date")]
    pub date: Option<String>,
}

impl SaferpayCaptureResponse {
    pub(super) fn attempt_status(&self, is_partial: bool) -> AttemptStatus {
        match self.status.unwrap_or(SaferpayTransactionStatus::Unknown) {
            SaferpayTransactionStatus::Captured if is_partial => AttemptStatus::PartialCharged,
            SaferpayTransactionStatus::Captured => AttemptStatus::Charged,
            SaferpayTransactionStatus::Canceled => AttemptStatus::Failure,
            SaferpayTransactionStatus::Authorized
            | SaferpayTransactionStatus::Pending
            | SaferpayTransactionStatus::Unknown => AttemptStatus::Pending,
        }
    }
}
