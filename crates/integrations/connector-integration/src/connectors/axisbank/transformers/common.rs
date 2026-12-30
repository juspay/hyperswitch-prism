use super::*;

/// Auth configuration for Axis Bank.
/// This struct extracts Axis-specific fields from ConnectorSpecificConfig.
#[derive(Debug, Clone)]
pub struct AxisbankAuthConfig {
    pub merchant_kid: String,
    pub juspay_kid: String,
    pub merchant_private_key: Secret<String>,
    pub juspay_public_key: Secret<String>,
    pub base_url: String,
}

impl TryFrom<&ConnectorSpecificConfig> for AxisbankAuthConfig {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(config: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match config {
            ConnectorSpecificConfig::Axisbank {
                merchant_kid,
                juspay_kid,
                merchant_private_key,
                juspay_public_key,
                base_url,
            } => Ok(Self {
                merchant_kid: merchant_kid.peek().clone(),
                juspay_kid: juspay_kid.peek().clone(),
                merchant_private_key: merchant_private_key.clone(),
                juspay_public_key: juspay_public_key.clone(),
                base_url: base_url.clone().unwrap_or_default(),
            }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: IntegrationErrorContext {
                    suggested_action: Some("Check connector_specific_config in merchant connector account configuration".to_string()),
                    doc_url: Some(crate::connectors::juspay_upi_stack::constants::DOC_URL_REGISTER_INTENT.to_string()),
                    additional_context: Some("Expected Axisbank variant with fields: merchant_kid, juspay_kid, merchant_private_key, juspay_public_key".to_string()),
                },
            }
            .into()),
        }
    }
}

impl From<AxisbankAuthConfig> for SharedAuthConfig {
    fn from(config: AxisbankAuthConfig) -> Self {
        let jwe_kid = config.merchant_kid.clone();
        let merchant_private_key = config.merchant_private_key.clone();
        Self {
            merchant_kid: config.merchant_kid,
            juspay_kid: config.juspay_kid,
            merchant_private_key: config.merchant_private_key,
            juspay_public_key: config.juspay_public_key,
            use_jwe: true, // Axis Bank uses JWE encryption for responses
            jwe_kid: Some(jwe_kid),
            juspay_jwe_public_key: None,
            merchant_jwe_private_key: Some(merchant_private_key),
        }
    }
}
