use super::*;

#[derive(Debug, Clone)]
pub struct SilverflowAuthType {
    pub api_key: Secret<String>,
    pub api_secret: Secret<String>,
    pub merchant_acceptor_key: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for SilverflowAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Silverflow {
                api_key,
                api_secret,
                merchant_acceptor_key,
                ..
            } => Ok(Self {
                api_key: api_key.to_owned(),
                api_secret: api_secret.to_owned(),
                merchant_acceptor_key: merchant_acceptor_key.to_owned(),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: Default::default()
                }
            )),
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(rename_all = "lowercase")]
pub enum SilverflowAuthorizationStatus {
    Approved,
    Declined,
    Failed,
    Pending,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(rename_all = "lowercase")]
pub enum SilverflowClearingStatus {
    Cleared,
    Settled,
    Pending,
    Failed,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SilverflowActionStatus {
    Completed,
    Success,
    Failed,
    Pending,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SilverflowPaymentsResponse {
    pub key: String,
    pub merchant_acceptor_ref: Option<SilverflowMerchantAcceptorRef>,
    pub card: Option<SilverflowCardResponse>,
    pub amount: SilverflowAmountResponse,
    #[serde(rename = "type")]
    pub payment_type: SilverflowPaymentTypeResponse,
    pub clearing_mode: Option<String>,
    pub status: SilverflowStatus,
    pub authentication: Option<SilverflowAuthentication>,
    pub local_transaction_date_time: Option<String>,
    pub fraud_liability: Option<String>,
    pub authorization_iso_fields: Option<SilverflowAuthorizationIsoFields>,
    pub created: Option<String>,
    pub version: Option<i32>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct SilverflowMerchantAcceptorRef {
    pub key: String,
    pub version: i32,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SilverflowCardResponse {
    pub masked_number: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct SilverflowAmountResponse {
    pub value: MinorUnit,
    pub currency: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SilverflowPaymentTypeResponse {
    pub intent: String,
    pub card_entry: String,
    pub order: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct SilverflowStatus {
    pub authentication: String,
    pub authorization: SilverflowAuthorizationStatus,
    pub clearing: SilverflowClearingStatus,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct SilverflowAuthentication {
    pub sca: Option<SilverflowSca>,
    pub cvc: Option<String>,
    pub avs: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SilverflowSca {
    pub compliance: String,
    pub compliance_reason: String,
    pub method: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SilverflowAuthorizationIsoFields {
    pub response_code: String,
    pub response_code_description: String,
    pub authorization_code: String,
    pub network_code: String,
    pub system_trace_audit_number: String,
    pub retrieval_reference_number: String,
    pub eci: String,
    pub network_specific_fields: Option<SilverflowNetworkSpecificFields>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SilverflowNetworkSpecificFields {
    pub transaction_identifier: Option<String>,
    pub cvv2_result_code: Option<String>,
}

// Refund response structure based on Silverflow refund API
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SilverflowRefundResponse {
    #[serde(rename = "type")]
    pub action_type: String,
    pub key: String, // Action key (act-...)
    pub charge_key: String,
    pub refund_charge_key: Option<String>,
    pub reference: Option<String>,
    pub amount: SilverflowAmountResponse,
    pub status: SilverflowActionStatus,
    pub authorization_response: Option<SilverflowAuthorizationResponse>,
    pub created: Option<String>,
    pub last_modified: Option<String>,
    pub version: Option<i32>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SilverflowAuthorizationResponse {
    pub network: Option<String>,
    pub response_code: Option<String>,
    pub response_code_description: Option<String>,
}
