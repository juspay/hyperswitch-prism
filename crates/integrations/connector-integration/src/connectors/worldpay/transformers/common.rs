use super::*;

// Form field keys
pub(super) const FORM_FIELD_JWT: &str = "JWT";
pub(super) const FORM_FIELD_BIN: &str = "Bin";
const METADATA_3DS_VERSION: &str = "3ds_version";
const METADATA_ECI: &str = "eci";
const METADATA_AUTH_APPLIED: &str = "authentication_applied";
const METADATA_DDC_REFERENCE: &str = "device_data_collection";

// Dangling helper: strip a phone number down to ASCII digits (Worldpay rejects
// `+`, spaces and separators in instruction.customer.phone)
pub(super) fn normalize_phone_number(phone: Secret<String>) -> Option<Secret<String>> {
    let digits: String = phone
        .expose()
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect();
    (!digits.is_empty()).then(|| Secret::new(digits))
}

// Dangling helper: additional Mastercard authentication data; omitted entirely
// when no field is available
pub(super) fn create_instruction_customer(
    email: Option<pii::Email>,
    phone: Option<Secret<String>>,
    ip_address: Option<Secret<String, pii::IpAddress>>,
) -> Option<InstructionCustomer> {
    (email.is_some() || phone.is_some() || ip_address.is_some()).then_some(InstructionCustomer {
        email,
        phone,
        ip_address,
    })
}

// Dangling helper: shipping details require line1 + city + zip + country to be
// meaningful to Worldpay; omitted entirely otherwise
pub(super) fn create_shipping(
    shipping: Option<&domain_types::payment_address::Address>,
) -> Option<Shipping> {
    let shipping = shipping?;
    let details = shipping.address.as_ref()?;
    match (
        details.line1.clone(),
        details.city.clone(),
        details.zip.clone(),
        details.country,
    ) {
        (Some(address1), Some(city), Some(postal_code), Some(country_code)) => Some(Shipping {
            first_name: details.first_name.clone(),
            last_name: details.last_name.clone(),
            address: ShippingAddress {
                address1,
                address2: details.line2.clone(),
                address3: details.line3.clone(),
                city,
                state: details.get_optional_state(),
                postal_code,
                country_code,
            },
        }),
        _ => None,
    }
}

pub struct WorldpayAuthType {
    pub(in crate::connectors::worldpay) api_key: Secret<String>,
    pub(in crate::connectors::worldpay) entity_id: Secret<String>,
    pub(in crate::connectors::worldpay) merchant_name: Option<Secret<String>>,
}

impl TryFrom<&ConnectorSpecificConfig> for WorldpayAuthType {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Worldpay {
                username,
                password,
                entity_id,
                merchant_name,
                ..
            } => {
                let auth_key = format!("{}:{}", username.peek(), password.peek());
                let auth_header = format!(
                    "Basic {}",
                    base64::Engine::encode(&base64::engine::general_purpose::STANDARD, auth_key)
                );
                Ok(Self {
                    api_key: Secret::new(auth_header),
                    entity_id: entity_id.clone(),
                    merchant_name: merchant_name.clone(),
                })
            }
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            })?,
        }
    }
}

pub(super) fn extract_redirection_data(
    response: &WorldpayPaymentsResponse,
) -> Result<(Option<RedirectForm>, Option<String>), error_stack::Report<ConnectorError>> {
    match &response.other_fields {
        Some(WorldpayPaymentResponseFields::ThreeDsChallenged(challenged)) => {
            let redirect_form = RedirectForm::Form {
                endpoint: challenged.challenge.url.to_string(),
                method: common_utils::request::Method::Post,
                form_fields: HashMap::from([(
                    "JWT".to_string(),
                    challenged.challenge.jwt.clone().expose(),
                )]),
            };
            Ok((
                Some(redirect_form),
                Some(challenged.challenge.reference.clone()),
            ))
        }
        Some(WorldpayPaymentResponseFields::DDCResponse(ddc)) => {
            let link_data = ddc
                .actions
                .supply_ddc_data
                .href
                .split('/')
                .nth_back(1)
                .map(|s| s.to_string());
            let redirect_form = RedirectForm::WorldpayDDCForm {
                endpoint: ddc.device_data_collection.url.clone(),
                method: common_utils::request::Method::Post,
                collection_id: link_data,
                form_fields: HashMap::from([
                    (
                        FORM_FIELD_BIN.to_string(),
                        ddc.device_data_collection.bin.clone().expose(),
                    ),
                    (
                        FORM_FIELD_JWT.to_string(),
                        ddc.device_data_collection.jwt.clone().expose(),
                    ),
                ]),
            };
            Ok((
                Some(redirect_form),
                Some(METADATA_DDC_REFERENCE.to_string()),
            ))
        }
        _ => Ok((None, None)),
    }
}

// Helper function to extract 3DS authentication metadata
pub(super) fn extract_three_ds_metadata(
    response: &WorldpayPaymentsResponse,
) -> Option<serde_json::Value> {
    match &response.other_fields {
        Some(WorldpayPaymentResponseFields::RefusedResponse(refused)) => {
            // Check for 3DS data in refused response
            if let Some(three_ds) = &refused.three_ds {
                let mut metadata = serde_json::Map::new();
                if let Some(version) = &three_ds.version {
                    metadata.insert(
                        METADATA_3DS_VERSION.to_string(),
                        serde_json::Value::String(version.clone()),
                    );
                }
                if let Some(eci) = &three_ds.eci {
                    metadata.insert(
                        METADATA_ECI.to_string(),
                        serde_json::Value::String(eci.clone()),
                    );
                }
                if let Some(applied) = &three_ds.applied {
                    metadata.insert(
                        METADATA_AUTH_APPLIED.to_string(),
                        serde_json::Value::String(applied.clone()),
                    );
                }
                if !metadata.is_empty() {
                    return Some(serde_json::Value::Object(metadata));
                }
            }
            None
        }
        Some(WorldpayPaymentResponseFields::ThreeDsChallenged(challenged)) => {
            let mut metadata = serde_json::Map::new();
            metadata.insert(
                METADATA_3DS_VERSION.to_string(),
                serde_json::Value::String(challenged.authentication.version.clone()),
            );
            if let Some(eci) = &challenged.authentication.eci {
                metadata.insert(
                    METADATA_ECI.to_string(),
                    serde_json::Value::String(eci.clone()),
                );
            }
            // Extract linkData and stage for Authenticate response with 3DS challenge
            if let Some(link_data) = challenged
                .actions
                .complete_three_ds_challenge
                .href
                .split('/')
                .nth_back(1)
            {
                metadata.insert(
                    "link_data".to_string(),
                    serde_json::Value::String(link_data.to_string()),
                );
                metadata.insert(
                    "3ds_stage".to_string(),
                    serde_json::Value::String("challenge".to_string()),
                );
            }
            Some(serde_json::Value::Object(metadata))
        }
        Some(WorldpayPaymentResponseFields::DDCResponse(ddc)) => {
            // Extract linkData and stage for Authenticate response with DDC
            let mut metadata = serde_json::Map::new();
            if let Some(link_data) = ddc.actions.supply_ddc_data.href.split('/').nth_back(1) {
                metadata.insert(
                    "link_data".to_string(),
                    serde_json::Value::String(link_data.to_string()),
                );
                metadata.insert(
                    "3ds_stage".to_string(),
                    serde_json::Value::String("ddc".to_string()),
                );
            }
            if !metadata.is_empty() {
                Some(serde_json::Value::Object(metadata))
            } else {
                None
            }
        }
        _ => None,
    }
}
