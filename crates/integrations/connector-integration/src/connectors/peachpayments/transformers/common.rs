use super::*;

#[derive(Debug, Clone)]
pub struct PeachpaymentsAuthType {
    pub api_key: Secret<String>,
    pub tenant_id: Secret<String>,
    pub client_merchant_reference_id: Option<Secret<String>>,
    pub merchant_payment_method_route_id: Option<Secret<String>>,
}

#[derive(Debug, Clone)]
pub struct PeachpaymentsConnectorMetadataObject {
    pub client_merchant_reference_id: Secret<String>,
    pub merchant_payment_method_route_id: Secret<String>,
}

impl TryFrom<&Option<SecretSerdeValue>> for PeachpaymentsConnectorMetadataObject {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(meta_data: &Option<SecretSerdeValue>) -> Result<Self, Self::Error> {
        let metadata = meta_data
            .as_ref()
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "connector_meta_data",
                context: Default::default(),
            })?;

        let metadata_obj =
            metadata
                .peek()
                .as_object()
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: "connector_meta_data",
                    context: Default::default(),
                })?;

        let client_merchant_reference_id = metadata_obj
            .get("client_merchant_reference_id")
            .and_then(|v: &serde_json::Value| v.as_str())
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "connector_meta_data.client_merchant_reference_id",
                context: Default::default(),
            })?;

        let merchant_payment_method_route_id = metadata_obj
            .get("merchant_payment_method_route_id")
            .and_then(|v: &serde_json::Value| v.as_str())
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "connector_meta_data.merchant_payment_method_route_id",
                context: Default::default(),
            })?;

        Ok(Self {
            client_merchant_reference_id: Secret::new(client_merchant_reference_id.to_string()),
            merchant_payment_method_route_id: Secret::new(
                merchant_payment_method_route_id.to_string(),
            ),
        })
    }
}

impl TryFrom<&ConnectorSpecificConfig> for PeachpaymentsAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Peachpayments {
                api_key,
                tenant_id,
                client_merchant_reference_id,
                merchant_payment_method_route_id,
                ..
            } => Ok(Self {
                api_key: api_key.to_owned(),
                tenant_id: tenant_id.to_owned(),
                client_merchant_reference_id: client_merchant_reference_id.clone(),
                merchant_payment_method_route_id: merchant_payment_method_route_id.clone(),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: Default::default()
                }
            )),
        }
    }
}
