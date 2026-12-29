use super::*;

pub(super) type Error = error_stack::Report<IntegrationError>;
pub(super) type ResponseError = error_stack::Report<ConnectorError>;

// Auth Struct
#[derive(Debug, Clone, Deserialize)]
pub struct PayloadAuth {
    pub api_key: Secret<String>,
    pub processing_account_id: Option<Secret<String>>,
}

#[derive(Debug, Clone)]
pub struct PayloadAuthType {
    pub auths: HashMap<enums::Currency, PayloadAuth>,
}

impl TryFrom<(&ConnectorSpecificConfig, enums::Currency)> for PayloadAuth {
    type Error = Error;
    fn try_from(value: (&ConnectorSpecificConfig, enums::Currency)) -> Result<Self, Self::Error> {
        let (auth_type, currency) = value;
        match auth_type {
            ConnectorSpecificConfig::Payload { auth_key_map, .. } => auth_key_map
                .get(&currency)
                .ok_or(IntegrationError::CurrencyNotSupported {
                    message: currency.to_string(),
                    connector: "Payload",
                    context: Default::default(),
                })?
                .to_owned()
                .parse_value::<Self>("PayloadAuth")
                .change_context(IntegrationError::FailedToObtainAuthType {
                    context: Default::default(),
                }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            }
            .into()),
        }
    }
}

impl TryFrom<&ConnectorSpecificConfig> for PayloadAuthType {
    type Error = Error;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Payload { auth_key_map, .. } => Ok(Self {
                auths: auth_key_map
                    .iter()
                    .map(|(currency, auth_value)| {
                        let auth = auth_value
                            .to_owned()
                            .parse_value::<PayloadAuth>("PayloadAuth")
                            .change_context(IntegrationError::FailedToObtainAuthType {
                                context: Default::default(),
                            })?;
                        Ok((*currency, auth))
                    })
                    .collect::<Result<_, Self::Error>>()?,
            }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            }
            .into()),
        }
    }
}

impl PayloadAuthType {
    // The api_key / processing_account_id pair is the same across currencies in
    // the Payload sandbox — an unenforced invariant, so scan in currency order
    // rather than HashMap iteration's per-process arbitrary one.
    pub(super) fn primary_processing_id(&self) -> Option<Secret<String>> {
        let mut entries: Vec<_> = self.auths.iter().collect();
        entries.sort_by_key(|(currency, _)| currency.to_string());
        entries
            .into_iter()
            .find_map(|(_, auth)| auth.processing_account_id.clone())
    }
}
