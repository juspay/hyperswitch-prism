use super::*;

#[derive(Default, Debug, Deserialize)]
pub struct CashtocodeAuth {
    pub password_classic: Option<Secret<String>>,
    pub password_evoucher: Option<Secret<String>>,
    pub username_classic: Option<Secret<String>>,
    pub username_evoucher: Option<Secret<String>>,
    pub merchant_id_classic: Option<Secret<String>>,
    pub merchant_id_evoucher: Option<Secret<String>>,
}

impl TryFrom<(&ConnectorSpecificConfig, &common_enums::Currency)> for CashtocodeAuth {
    type Error = Report<IntegrationError>;

    fn try_from(
        value: (&ConnectorSpecificConfig, &common_enums::Currency),
    ) -> Result<Self, Self::Error> {
        let (auth_type, currency) = value;

        match auth_type {
            ConnectorSpecificConfig::Cashtocode { auth_key_map, .. } => {
                let identity_auth_key =
                    auth_key_map
                        .get(currency)
                        .ok_or(IntegrationError::CurrencyNotSupported {
                            message: currency.to_string(),
                            connector: "CashToCode",
                            context: Default::default(),
                        })?;

                identity_auth_key
                    .to_owned()
                    .parse_value::<Self>("CashtocodeAuth")
                    .change_context(IntegrationError::FailedToObtainAuthType {
                        context: Default::default(),
                    })
            }
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            }
            .into()),
        }
    }
}

#[derive(Debug, Deserialize, Clone, Serialize)]
pub struct CashtocodeErrors {
    pub message: String,
    pub path: String,
    #[serde(rename = "type")]
    pub event_type: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CashtocodeErrorResponse {
    pub error: serde_json::Value,
    pub error_description: String,
    pub errors: Option<Vec<CashtocodeErrors>>,
}
