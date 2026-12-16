use super::*;

#[derive(Debug, Clone)]
pub struct HyperpgAuthType {
    pub username: Secret<String>,
    pub password: Secret<String>,
    pub merchant_id: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for HyperpgAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Hyperpg {
                username,
                password,
                merchant_id,
                ..
            } => Ok(Self {
                username: username.to_owned(),
                password: password.to_owned(),
                merchant_id: merchant_id.to_owned(),
            }),
            _other => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: Default::default()
                }
            )),
        }
    }
}

// ===== STATUS ENUMS =====
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum HyperpgPaymentStatus {
    New,
    Pending,
    PendingVbv,
    Charged,
    Failed,
    Cancelled,
    AuthenticationFailed,
    AuthorizationFailed,
    Authorizing,
}

impl From<&HyperpgPaymentStatus> for AttemptStatus {
    fn from(status: &HyperpgPaymentStatus) -> Self {
        match status {
            HyperpgPaymentStatus::Charged => Self::Charged,
            HyperpgPaymentStatus::New
            | HyperpgPaymentStatus::Authorizing
            | HyperpgPaymentStatus::Pending
            | HyperpgPaymentStatus::PendingVbv => Self::Pending,
            HyperpgPaymentStatus::Failed => Self::Failure,
            HyperpgPaymentStatus::Cancelled => Self::Voided,
            HyperpgPaymentStatus::AuthorizationFailed => Self::AuthorizationFailed,
            HyperpgPaymentStatus::AuthenticationFailed => Self::AuthenticationFailed,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "UPPERCASE")]
pub enum HyperpgRefundStatus {
    Pending,
    Success,
    Failed,
}

impl From<&HyperpgRefundStatus> for RefundStatus {
    fn from(status: &HyperpgRefundStatus) -> Self {
        match status {
            HyperpgRefundStatus::Success => Self::Success,
            HyperpgRefundStatus::Pending => Self::Pending,
            HyperpgRefundStatus::Failed => Self::Failure,
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct HyperpgRefundItem {
    pub status: HyperpgRefundStatus,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct HyperpgMeta {
    pub order_id: Option<String>,
}
