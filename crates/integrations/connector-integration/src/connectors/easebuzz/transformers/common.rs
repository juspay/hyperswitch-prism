use super::*;

// ============================================================================
// Authentication
// ============================================================================

#[derive(Debug, Clone)]
pub struct EasebuzzAuthType {
    pub api_key: Secret<String>,
    pub api_salt: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for EasebuzzAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Easebuzz {
                api_key, api_salt, ..
            } => Ok(Self {
                api_key: api_key.clone(),
                api_salt: api_salt.clone(),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: errors::IntegrationErrorContext {
                        suggested_action: Some(
                            "Provide ConnectorSpecificConfig::Easebuzz with api_key and api_salt".to_string(),
                        ),
                        doc_url: None,
                        additional_context: Some(
                            "Expected ConnectorSpecificConfig::Easebuzz variant with api_key and api_salt fields".to_string()
                        ),
                    },
                }
            )),
        }
    }
}

// ============================================================================
// Error Response
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EasebuzzErrorResponse {
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub message: String,
    pub status: Option<serde_json::Value>,
    pub error: Option<String>,
}

impl Default for EasebuzzErrorResponse {
    fn default() -> Self {
        Self {
            code: "UNKNOWN_ERROR".to_string(),
            message: "Unknown error occurred".to_string(),
            status: None,
            error: None,
        }
    }
}
