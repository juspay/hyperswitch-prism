use super::*;

// ===== AUTHENTICATION =====
#[derive(Debug, Clone)]
pub struct GigadatAuthType {
    pub campaign_id: Secret<String>,
    pub access_token: Secret<String>,
    pub security_token: Secret<String>,
    pub site: Option<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for GigadatAuthType {
    type Error = Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Gigadat {
                campaign_id,
                access_token,
                security_token,
                site,
                ..
            } => Ok(Self {
                security_token: security_token.to_owned(),
                access_token: access_token.to_owned(),
                campaign_id: campaign_id.to_owned(),
                site: site.clone(),
            }),
            _ => Err(Report::new(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            })),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GigadatPaymentData {
    pub transaction_id: String,
}
