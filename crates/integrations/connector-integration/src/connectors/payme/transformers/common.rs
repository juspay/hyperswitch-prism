use super::*;

pub(super) const LANGUAGE: &str = "en";

// Type alias for PaymeRouterData to avoid repetition
pub(super) type PaymeRouterData<RD, T> = crate::connectors::payme::PaymeRouterData<RD, T>;

// ===== AUTHENTICATION TYPE =====
#[derive(Debug, Clone)]
pub struct PaymeAuthType {
    pub seller_payme_id: Secret<String>,
    pub payme_client_key: Option<Secret<String>>,
}

impl TryFrom<&ConnectorSpecificConfig> for PaymeAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Payme {
                seller_payme_id,
                payme_client_key,
                ..
            } => Ok(Self {
                seller_payme_id: seller_payme_id.to_owned(),
                payme_client_key: payme_client_key.to_owned(),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: Default::default()
                }
            )),
        }
    }
}

// ===== SALE STATUS ENUM =====
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, strum::Display)]
#[serde(rename_all = "kebab-case")]
pub enum SaleStatus {
    Initial,
    Completed,
    Refunded,
    PartialRefund,
    Authorized,
    Voided,
    PartialVoid,
    Failed,
    Chargeback,
}

impl From<SaleStatus> for AttemptStatus {
    fn from(item: SaleStatus) -> Self {
        match item {
            SaleStatus::Initial => Self::Pending,
            SaleStatus::Completed => Self::Charged,
            SaleStatus::Refunded | SaleStatus::PartialRefund => Self::AutoRefunded,
            SaleStatus::Authorized => Self::Authorized,
            SaleStatus::Voided | SaleStatus::PartialVoid => Self::Voided,
            SaleStatus::Failed => Self::Failure,
            SaleStatus::Chargeback => Self::AutoRefunded,
        }
    }
}

impl TryFrom<SaleStatus> for RefundStatus {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(sale_status: SaleStatus) -> Result<Self, Self::Error> {
        match sale_status {
            SaleStatus::Completed | SaleStatus::Refunded | SaleStatus::PartialRefund => {
                Ok(Self::Success)
            }
            SaleStatus::Initial | SaleStatus::Authorized => Ok(Self::Pending),
            SaleStatus::Failed => Ok(Self::Failure),
            SaleStatus::Voided | SaleStatus::PartialVoid | SaleStatus::Chargeback => {
                Err(error_stack::report!(IntegrationError::NotSupported {
                    message: "refund status mapping not defined for this sale status".to_string(),
                    connector: "Payme",
                    context: Default::default(),
                }))?
            }
        }
    }
}

// ===== PAYMENT RESPONSE STRUCTURES =====
#[derive(Debug, Deserialize, Serialize)]
pub struct PaymePaymentResponse {
    pub status_code: i32,
    pub payme_status: String,
    pub payme_sale_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payme_sale_code: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sale_created: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payme_sale_status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sale_status: Option<SaleStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<Currency>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transaction_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_token_sale: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Option<MinorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payme_signature: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payme_transaction_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payme_transaction_total: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payme_transaction_card_brand: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payme_transaction_auth_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_error_code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_error_details: Option<String>,
}
