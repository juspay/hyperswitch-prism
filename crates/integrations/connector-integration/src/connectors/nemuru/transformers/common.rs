use domain_types::{errors, router_data::ConnectorSpecificConfig};
use hyperswitch_masking::Secret;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone)]
pub struct NemuruAuthType {
    pub client_id: Secret<String>,
    pub client_secret: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for NemuruAuthType {
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Nemuru {
                client_id,
                client_secret,
                ..
            } => Ok(Self {
                client_id: client_id.to_owned(),
                client_secret: client_secret.to_owned(),
            }),
            _ => Err(error_stack::report!(
                errors::IntegrationError::FailedToObtainAuthType {
                    context: errors::IntegrationErrorContext::default()
                }
            )),
        }
    }
}

// Every field is optional because Nemuru error responses may omit either
// value. The connector applies the named error sentinels at the call site.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NemuruErrorResponse {
    #[serde(alias = "error")]
    pub code: Option<String>,
    #[serde(alias = "error_description")]
    pub message: Option<String>,
}
