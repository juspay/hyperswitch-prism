use super::*;

pub(super) type HsInterfacesConnectorRequestError = IntegrationError;
#[derive(Debug, Serialize, Deserialize)]
pub struct BillingAddress {
    pub(super) first_name: Secret<String>,
    pub(super) last_name: Secret<String>,
}

// Auth Struct
pub struct ForteAuthType {
    pub(in crate::connectors::forte) api_access_id: Secret<String>,
    pub(in crate::connectors::forte) organization_id: Secret<String>,
    pub(in crate::connectors::forte) location_id: Secret<String>,
    pub(in crate::connectors::forte) api_secret_key: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for ForteAuthType {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Forte {
                api_access_id,
                organization_id,
                location_id,
                api_secret_key,
                ..
            } => {
                let organization_id_str = organization_id.peek();
                let location_id_str = location_id.peek();
                Ok(Self {
                    api_access_id: api_access_id.to_owned(),
                    organization_id: if organization_id_str.starts_with("org_") {
                        organization_id.to_owned()
                    } else {
                        Secret::new(format!("org_{organization_id_str}"))
                    },
                    location_id: if location_id_str.starts_with("loc_") {
                        location_id.to_owned()
                    } else {
                        Secret::new(format!("loc_{location_id_str}"))
                    },
                    api_secret_key: api_secret_key.to_owned(),
                })
            }
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            })?,
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CardResponse {
    pub name_on_card: Option<Secret<String>>,
    pub last_4_account_number: String,
    pub masked_account_number: String,
    pub card_type: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct EcheckResponse {
    pub account_holder: Option<Secret<String>>,
    pub masked_account_number: Secret<String>,
    pub last_4_account_number: Secret<String>,
    pub routing_number: String,
    pub account_type: String,
    pub sec_code: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub enum ForteResponseCode {
    A01,
    A05,
    A06,
    U13,
    U14,
    U18,
    U20,
    #[serde(other)]
    Unknown,
}

impl From<ForteResponseCode> for enums::AttemptStatus {
    fn from(item: ForteResponseCode) -> Self {
        match item {
            ForteResponseCode::A01 | ForteResponseCode::A05 | ForteResponseCode::A06 => {
                Self::Pending
            }
            ForteResponseCode::U13
            | ForteResponseCode::U14
            | ForteResponseCode::U18
            | ForteResponseCode::U20 => Self::Failure,
            ForteResponseCode::Unknown => Self::Failure,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ResponseStatus {
    pub environment: String,
    pub response_type: String,
    pub response_code: ForteResponseCode,
    pub response_desc: String,
    pub authorization_code: String,
    pub avs_result: Option<String>,
    pub cvv_result: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ForteAction {
    Sale,
    Authorize,
    Verify,
    Capture,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RefundStatus {
    Complete,
    Ready,
    Failed,
}

impl From<RefundStatus> for enums::RefundStatus {
    fn from(item: RefundStatus) -> Self {
        match item {
            RefundStatus::Complete => Self::Success,
            RefundStatus::Ready => Self::Pending,
            RefundStatus::Failed => Self::Failure,
        }
    }
}
impl From<ForteResponseCode> for enums::RefundStatus {
    fn from(item: ForteResponseCode) -> Self {
        match item {
            ForteResponseCode::A01 | ForteResponseCode::A05 | ForteResponseCode::A06 => {
                Self::Pending
            }
            _ => Self::Failure,
        }
    }
}
