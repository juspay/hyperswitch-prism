use super::*;

// Auth Struct
pub struct MifinityAuthType {
    pub(in crate::connectors::mifinity) key: Secret<String>,
    pub(in crate::connectors::mifinity) brand_id: Option<Secret<String>>,
    pub(in crate::connectors::mifinity) destination_account_number: Option<Secret<String>>,
}

impl TryFrom<&ConnectorSpecificConfig> for MifinityAuthType {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Mifinity {
                key,
                brand_id,
                destination_account_number,
                ..
            } => Ok(Self {
                key: key.to_owned(),
                brand_id: brand_id.clone(),
                destination_account_number: destination_account_number.clone(),
            }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            }
            .into()),
        }
    }
}
