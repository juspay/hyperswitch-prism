use super::*;

// ===== AUTH =====

#[derive(Debug, Clone)]
pub struct AffirmAuthType {
    pub public_key: Secret<String>,
    pub private_key: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for AffirmAuthType {
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Affirm {
                public_key,
                private_key,
                ..
            } => Ok(Self {
                public_key: public_key.to_owned(),
                private_key: private_key.to_owned(),
            }),
            _ => Err(error_stack::report!(
                errors::IntegrationError::FailedToObtainAuthType {
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(
                            "Expected Affirm public_key and private_key".to_string()
                        ),
                        ..Default::default()
                    }
                }
            )),
        }
    }
}

// ===== STATUS =====

#[derive(Debug, Deserialize, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AffirmTransactionStatus {
    Authorized,
    Captured,
    PartiallyCaptured,
    Voided,
    Refunded,
    PartiallyRefunded,
    Disputed,
    DisputeRefunded,
    Declined,
    #[serde(other)]
    Unknown,
}

impl From<AffirmTransactionStatus> for AttemptStatus {
    fn from(status: AffirmTransactionStatus) -> Self {
        match status {
            AffirmTransactionStatus::Authorized => Self::Authorized,
            AffirmTransactionStatus::Captured => Self::Charged,
            AffirmTransactionStatus::PartiallyCaptured => Self::PartialCharged,
            AffirmTransactionStatus::Voided => Self::Voided,
            // Full/partial refunds and disputes need manual reconciliation — surface as
            // Unresolved (mirrors hyperswitch's upstream Affirm mapping, which groups
            // Refunded | PartiallyRefunded | Disputed | DisputeRefunded => Unresolved).
            // There is no AttemptStatus::Refunded; the refund itself is tracked separately
            // via the Refund/RSync flow (RefundStatus).
            AffirmTransactionStatus::Refunded
            | AffirmTransactionStatus::Disputed
            | AffirmTransactionStatus::DisputeRefunded
            | AffirmTransactionStatus::PartiallyRefunded => Self::Unresolved,
            AffirmTransactionStatus::Declined => Self::Failure,
            // An unrecognised/unmapped Affirm status is surfaced as `Unknown` (not `Pending`)
            // so a genuinely unknown state is never silently treated as still-processing
            // (mirrors the hyperswitch connector's `Unknown => AttemptStatus::Unknown`).
            AffirmTransactionStatus::Unknown => Self::Unknown,
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct AffirmEvent {
    pub id: String,
    #[serde(rename = "type")]
    pub event_type: String,
    pub amount: Option<MinorUnit>,
    pub currency: Option<String>,
    pub created: Option<String>,
}
