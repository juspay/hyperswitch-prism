use super::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum GetnetPaymentMethod {
    #[serde(rename = "CREDIT")]
    DirectCredit,
    #[serde(rename = "CREDIT_AUTHORIZATION")]
    DirectCreditAuthorization,
    #[serde(rename = "PIX")]
    Pix,
    #[serde(rename = "PIX_AUTOMATICO")]
    PixAutomatico,
    #[serde(rename = "BOLETO")]
    Boleto,
    #[serde(rename = "BIZUM")]
    Bizum,
}

impl fmt::Display for GetnetPaymentMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DirectCredit => write!(f, "CREDIT"),
            Self::DirectCreditAuthorization => write!(f, "CREDIT_AUTHORIZATION"),
            Self::Pix => write!(f, "PIX"),
            Self::PixAutomatico => write!(f, "PIX_AUTOMATICO"),
            Self::Boleto => write!(f, "BOLETO"),
            Self::Bizum => write!(f, "BIZUM"),
        }
    }
}

impl GetnetPaymentMethod {
    /// Determine payment method based on capture method
    pub(super) fn from_capture_method(capture_method: Option<common_enums::CaptureMethod>) -> Self {
        match capture_method {
            Some(common_enums::CaptureMethod::Manual) => Self::DirectCreditAuthorization,
            _ => Self::DirectCredit,
        }
    }

    /// Determine payment method from payment method data + capture method.
    /// For 3DS cards the payment_method string is still `CREDIT` — the 3DS payload
    /// goes into `additional_data.three_ds`.
    pub fn from_payment_method_data<T: PaymentMethodDataTypes>(
        payment_method_data: &PaymentMethodData<T>,
        capture_method: Option<common_enums::CaptureMethod>,
        setup_future_usage: Option<common_enums::FutureUsage>,
    ) -> Result<Self, IntegrationError> {
        match payment_method_data {
            PaymentMethodData::Card(_) => Ok(Self::from_capture_method(capture_method)),
            PaymentMethodData::BankTransfer(bt) => match bt.as_ref() {
                BankTransferData::Pix { .. } => {
                    if matches!(
                        setup_future_usage,
                        Some(common_enums::FutureUsage::OffSession)
                    ) {
                        Ok(Self::PixAutomatico)
                    } else {
                        Ok(Self::Pix)
                    }
                }
                _ => Err(IntegrationError::NotSupported {
                    message: "BankTransfer variant".to_string(),
                    connector: "Getnet",
                    context: Default::default(),
                }),
            },
            PaymentMethodData::Voucher(VoucherData::Boleto(_)) => Ok(Self::Boleto),
            PaymentMethodData::BankRedirect(BankRedirectData::Bizum {}) => Ok(Self::Bizum),
            _ => Err(IntegrationError::NotSupported {
                message: "Payment method".to_string(),
                connector: "Getnet",
                context: Default::default(),
            }),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum GetnetCardBrand {
    Mastercard,
    Visa,
    Amex,
    Elo,
    Hipercard,
}

// ===== STATUS ENUMS =====
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "UPPERCASE")]
pub enum GetnetPaymentStatus {
    Approved,
    Captured,
    Pending,
    Waiting,
    Authorized,
    Denied,
    Failed,
    Error,
    Canceled,
    Cancelled,
    /// Pix QR has elapsed its expiration window without payment — terminal failure.
    Expired,
    #[serde(rename = "REQUIRES_ACTION")]
    RequiresAction,
    Redirect,
    /// Boleto-specific terminal-pending status returned by Globalgetnet
    /// (the literal `"EM ABERTO"` from the sandbox, plus common variants).
    /// Boleto is paid offline, so "open" maps to `AttemptStatus::Pending`.
    #[serde(rename = "EM ABERTO", alias = "em aberto", alias = "EM_ABERTO")]
    Open,
    #[serde(other)]
    Unknown,
}

impl From<&GetnetPaymentStatus> for AttemptStatus {
    fn from(status: &GetnetPaymentStatus) -> Self {
        match status {
            GetnetPaymentStatus::Approved | GetnetPaymentStatus::Captured => Self::Charged,
            GetnetPaymentStatus::Authorized => Self::Authorized,
            GetnetPaymentStatus::Pending
            | GetnetPaymentStatus::Waiting
            | GetnetPaymentStatus::Open => Self::Pending,
            GetnetPaymentStatus::Denied
            | GetnetPaymentStatus::Failed
            | GetnetPaymentStatus::Error
            | GetnetPaymentStatus::Expired => Self::Failure,
            GetnetPaymentStatus::Canceled | GetnetPaymentStatus::Cancelled => Self::Voided,
            GetnetPaymentStatus::RequiresAction | GetnetPaymentStatus::Redirect => {
                Self::AuthenticationPending
            }
            GetnetPaymentStatus::Unknown => Self::Pending,
        }
    }
}

impl From<&GetnetPaymentStatus> for RefundStatus {
    fn from(status: &GetnetPaymentStatus) -> Self {
        match status {
            GetnetPaymentStatus::Canceled | GetnetPaymentStatus::Cancelled => Self::Success,
            GetnetPaymentStatus::Pending
            | GetnetPaymentStatus::Waiting
            | GetnetPaymentStatus::Open => Self::Pending,
            GetnetPaymentStatus::Denied
            | GetnetPaymentStatus::Failed
            | GetnetPaymentStatus::Error
            | GetnetPaymentStatus::Expired => Self::Failure,
            _ => Self::Pending,
        }
    }
}

// ===== PSYNC RESPONSE =====
#[derive(Debug, Deserialize, Serialize)]
pub struct GetnetSyncResponse {
    pub payment_id: String,
    #[serde(default)]
    pub order_id: Option<String>,
    pub status: GetnetPaymentStatus,
    #[serde(default)]
    pub payment: Option<GetnetSyncPaymentDetails>,
    #[serde(default)]
    pub records: Option<Vec<GetnetSyncRecord>>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct GetnetSyncPaymentDetails {
    #[serde(default)]
    pub payment_method: String,
    #[serde(default)]
    pub transaction_type: String,
    #[serde(default)]
    pub card: Option<GetnetSyncCardDetails>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct GetnetSyncCardDetails {
    pub number: Secret<String>,
    pub brand: GetnetCardBrand,
    pub expiration_year: Secret<String>,
    pub expiration_month: Secret<String>,
    pub cardholder_name: Option<Secret<String>>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct GetnetSyncRecord {
    pub rel: Option<String>,
    pub registered_at: Option<String>,
    pub idempotency_key: Option<String>,
    pub href: Option<String>,
}

// ===== REFUND REQUEST =====
#[derive(Debug, Serialize)]
pub struct GetnetRefundRequest {
    pub idempotency_key: String,
    pub payment_id: String,
    pub amount: MinorUnit,
    pub payment_method: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct GetnetRefundResponse {
    pub idempotency_key: Option<String>,
    pub seller_id: Option<String>,
    pub payment_id: String,
    pub order_id: Option<String>,
    pub amount: MinorUnit,
    pub status: GetnetPaymentStatus,
    pub reason_code: Option<String>,
    pub reason_message: Option<String>,
    pub canceled_at: Option<String>,
}

/// Shared response schema across the three 3DS endpoints. Field semantics:
///   * `transaction_id` / `xid` — opaque correlators. `transaction_id` is
///     the long string set by `enrolments-initial`; `xid` is the short
///     Base64-ish token also set on initial. After `enrolments-continue`
///     the server may rotate `md` to a new opaque token but `transaction_id`
///     and `xid` remain stable.
///   * `protocol` — e.g. `"3DS2.3.1"` or `"3DS2.2.0"`. The `tdsver` field
///     on `/payments` wants the version *without* the `"3DS"` prefix
///     (see `protocol_to_msg_version`).
///   * `tds_method_content` — HTML fragment for the DDC iframe form
///     (empty when DDC is not required).
///   * `redirect_html_template` — auto-POSTing HTML form to the ACS for the
///     challenge (empty when frictionless).
///   * `acs_redirect_form` — structured representation of the same
///     auto-POST form. Preferred over `redirect_html_template` when both
///     are populated because it lets the caller render the form natively
///     instead of injecting HTML.
///   * `eci` / `cavv` / `ds_trans_id` — final authentication artifacts
///     produced on the frictionless `enrolments-continue` exit or after
///     `validations` for the challenge path. These flow back to
///     `data.payment.{xid,eci,ucaf,tdsdsxid,tdsver}` on `/payments`.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GetnetThreeDsResponse {
    #[serde(default)]
    pub transaction_id: Option<String>,
    #[serde(default)]
    pub xid: Option<String>,
    #[serde(default)]
    pub tx_id: Option<i64>,
    #[serde(default)]
    pub md: Option<String>,
    #[serde(default)]
    pub protocol: Option<String>,
    #[serde(default)]
    pub status: Option<GetnetThreeDsStatus>,
    #[serde(default)]
    pub operation: Option<String>,
    #[serde(default)]
    pub tds_method_content: Option<String>,
    #[serde(default)]
    pub redirect_html_template: Option<String>,
    #[serde(default)]
    pub acs_redirect_form: Option<GetnetAcsRedirectForm>,
    #[serde(default)]
    pub eci: Option<String>,
    #[serde(default)]
    pub cavv: Option<Secret<String>>,
    #[serde(default)]
    pub ds_trans_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GetnetAcsRedirectForm {
    pub action_url: String,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub creq: Option<Secret<String>>,
    #[serde(rename = "threeDSSessionData", default)]
    pub three_ds_session_data: Option<Secret<String>>,
}

/// `StatusTransaction` enum from the Globalgetnet API. Sandbox lowercases
/// the values so all variants carry case-insensitive aliases. The
/// `Enrolment`/`Enrollment` doublet matches both UK and US spellings.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub enum GetnetThreeDsStatus {
    #[serde(rename = "Authenticated", alias = "authenticated")]
    Authenticated,
    #[serde(rename = "Denied", alias = "denied")]
    Denied,
    #[serde(rename = "Pending", alias = "pending")]
    Pending,
    #[serde(rename = "Pending Challenge", alias = "pending challenge")]
    PendingChallenge,
    #[serde(
        rename = "Pending Enrolment Continue",
        alias = "pending enrolment continue",
        alias = "Pending Enrollment Continue",
        alias = "pending enrollment continue"
    )]
    PendingEnrolmentContinue,
    #[serde(other)]
    Unknown,
}
