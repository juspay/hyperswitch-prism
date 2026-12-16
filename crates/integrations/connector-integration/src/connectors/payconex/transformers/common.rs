use super::*;

// =============================================================================
// AUTH
// =============================================================================
#[derive(Debug, Clone)]
pub struct PayconexAuthType {
    pub api_accesskey: Secret<String>,
    pub account_id: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for PayconexAuthType {
    type Error = Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Payconex {
                api_key,
                account_id,
                ..
            } => Ok(Self {
                api_accesskey: api_key.to_owned(),
                account_id: account_id.to_owned(),
            }),
            _ => Err(report!(IntegrationError::FailedToObtainAuthType {
                context: Default::default()
            })),
        }
    }
}

// =============================================================================
// COMMON ENUMS
// =============================================================================
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum TenderType {
    Card,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum TransactionType {
    Sale,
    Authorization,
    Capture,
    Refund,
    // PayConex names the reversal action "REVERSAL", not "REVERSE".
    #[serde(rename = "REVERSAL")]
    Reverse,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum ResponseFormat {
    Json,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TsapiAction {
    GetTransactionStatus,
}
