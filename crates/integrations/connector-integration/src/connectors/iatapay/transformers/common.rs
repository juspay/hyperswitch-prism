use super::*;

// ===== AUTHENTICATION =====
#[derive(Debug, Clone)]
pub struct IatapayAuthType {
    pub(in crate::connectors::iatapay) client_id: Secret<String>,
    pub(in crate::connectors::iatapay) merchant_id: Secret<String>,
    pub(in crate::connectors::iatapay) client_secret: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for IatapayAuthType {
    type Error = Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Iatapay {
                client_id,
                merchant_id,
                client_secret,
                ..
            } => Ok(Self {
                client_id: client_id.to_owned(),
                merchant_id: merchant_id.to_owned(),
                client_secret: client_secret.to_owned(),
            }),
            _ => Err(Report::new(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            })),
        }
    }
}

// ===== STATUS ENUM =====
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum IatapayPaymentStatus {
    Created,
    Initiated,
    Authorized,
    Settled,
    Cleared,
    Failed,
    #[serde(rename = "UNEXPECTED SETTLED")]
    UnexpectedSettled,
}

impl From<IatapayPaymentStatus> for AttemptStatus {
    fn from(status: IatapayPaymentStatus) -> Self {
        match status {
            IatapayPaymentStatus::Created => Self::AuthenticationPending,
            IatapayPaymentStatus::Initiated => Self::Pending,
            IatapayPaymentStatus::Authorized
            | IatapayPaymentStatus::Settled
            | IatapayPaymentStatus::Cleared => Self::Charged,
            IatapayPaymentStatus::Failed | IatapayPaymentStatus::UnexpectedSettled => Self::Failure,
        }
    }
}

// ===== RESPONSE STRUCTURES =====
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IatapayPaymentsResponse {
    pub status: IatapayPaymentStatus,
    #[serde(rename = "iataPaymentId")]
    pub iata_payment_id: Option<String>,
    pub merchant_payment_id: Option<String>,
    pub amount: FloatMajorUnit,
    pub currency: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checkout_methods: Option<CheckoutMethods>,
    pub failure_code: Option<String>,
    pub failure_details: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckoutMethods {
    pub redirect: RedirectMethod,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RedirectMethod {
    pub redirect_url: String,
}

// ===== REFUND STATUS ENUM =====
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum IatapayRefundStatus {
    Created,
    Locked,
    Initiated,
    Authorized,
    Settled,
    Cleared,
    Failed,
}

impl From<IatapayRefundStatus> for RefundStatus {
    fn from(status: IatapayRefundStatus) -> Self {
        match status {
            IatapayRefundStatus::Created
            | IatapayRefundStatus::Locked
            | IatapayRefundStatus::Initiated
            | IatapayRefundStatus::Authorized => Self::Pending,
            IatapayRefundStatus::Settled | IatapayRefundStatus::Cleared => Self::Success,
            IatapayRefundStatus::Failed => Self::Failure,
        }
    }
}

// ===== REFUND RESPONSE STRUCTURE =====
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IatapayRefundResponse {
    pub iata_refund_id: String,
    pub status: IatapayRefundStatus,
    pub merchant_refund_id: Option<String>,
    pub amount: FloatMajorUnit,
    pub currency: String,
    pub bank_transfer_description: Option<String>,
    pub failure_code: Option<String>,
    pub failure_details: Option<String>,
    pub lock_reason: Option<String>,
    pub creation_date_time: Option<String>,
    pub finish_date_time: Option<String>,
    pub update_date_time: Option<String>,
    pub clearance_date_time: Option<String>,
    pub iata_payment_id: Option<String>,
    pub merchant_payment_id: Option<String>,
    pub payment_amount: Option<FloatMajorUnit>,
    pub merchant_id: Option<Secret<String>>,
    pub account_country: Option<String>,
}
