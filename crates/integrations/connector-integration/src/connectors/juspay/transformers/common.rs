use super::*;

#[derive(Debug, Clone)]
pub struct JuspayAuthType {
    pub api_key: Secret<String>,
    pub merchant_id: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for JuspayAuthType {
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Juspay {
                api_key,
                merchant_id,
                ..
            } => Ok(Self {
                api_key: api_key.to_owned(),
                merchant_id: merchant_id.to_owned(),
            }),
            _ => Err(error_stack::report!(
                errors::IntegrationError::FailedToObtainAuthType {
                    context: errors::IntegrationErrorContext::default()
                }
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum JuspayOrderStatus {
    Created,
    New,
    Started,
    JuspayDeclined,
    PendingVbv,
    VbvSuccessful,
    Authorized,
    AuthenticationFailed,
    AuthorizationFailed,
    Authorizing,
    Charged,
    CodInitiated,
    Voided,
    VoidInitiated,
    VoidFailed,
    CaptureInitiated,
    CaptureFailed,
    AutoRefunded,
    NotFound,
}

impl From<JuspayOrderStatus> for AttemptStatus {
    fn from(status: JuspayOrderStatus) -> Self {
        match status {
            JuspayOrderStatus::New | JuspayOrderStatus::Created => Self::Started,
            JuspayOrderStatus::Started
            | JuspayOrderStatus::Authorizing
            | JuspayOrderStatus::VbvSuccessful
            | JuspayOrderStatus::CodInitiated => Self::Pending,
            JuspayOrderStatus::PendingVbv => Self::AuthenticationPending,
            JuspayOrderStatus::Authorized => Self::Authorized,
            JuspayOrderStatus::Charged => Self::Charged,
            JuspayOrderStatus::Voided => Self::Voided,
            JuspayOrderStatus::VoidInitiated => Self::VoidInitiated,
            JuspayOrderStatus::CaptureInitiated => Self::CaptureInitiated,
            JuspayOrderStatus::CaptureFailed => Self::CaptureFailed,
            JuspayOrderStatus::VoidFailed => Self::VoidFailed,
            JuspayOrderStatus::AutoRefunded => Self::AutoRefunded,
            JuspayOrderStatus::AuthenticationFailed
            | JuspayOrderStatus::AuthorizationFailed
            | JuspayOrderStatus::JuspayDeclined
            | JuspayOrderStatus::NotFound => Self::Failure,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct JuspayOrderStatusResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub order_id: String,
    pub status: JuspayOrderStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_id: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub txn_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub txn_uuid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<FloatMajorUnit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount_refunded: Option<FloatMajorUnit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refunded: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gateway_reference_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payment_gateway_response: Option<JuspayPaymentGatewayResponse>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refunds: Option<Vec<JuspayRefundEntry>>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct JuspayPaymentGatewayResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rrn: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epg_txn_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_id_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resp_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resp_message: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct JuspayRefundEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unique_request_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<JuspayRefundStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<FloatMajorUnit>,
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    pub ref_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refund_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refund_source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_to_gateway: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initiated_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pg_processed_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum JuspayRefundStatus {
    Pending,
    Success,
    Failure,
    ManualReview,
    TransferScheduled,
}

impl From<JuspayRefundStatus> for RefundStatus {
    fn from(status: JuspayRefundStatus) -> Self {
        match status {
            JuspayRefundStatus::Success => Self::Success,
            JuspayRefundStatus::Failure => Self::Failure,
            JuspayRefundStatus::ManualReview => Self::ManualReview,
            JuspayRefundStatus::Pending | JuspayRefundStatus::TransferScheduled => Self::Pending,
        }
    }
}

#[derive(Debug, Clone)]
pub struct JuspayCardSyncAuthType {
    pub api_key: Secret<String>,
    pub juspay_encryption_public_key: Secret<String>,
    pub response_decryption_private_key: Secret<String>,
    pub card_sync_key_id: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for JuspayCardSyncAuthType {
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(config: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        let missing = |field_name: &'static str| {
            error_stack::report!(errors::IntegrationError::MissingRequiredField {
                field_name,
                context: Default::default(),
            })
        };

        match config {
            ConnectorSpecificConfig::Juspay {
                api_key,
                juspay_encryption_public_key,
                response_decryption_private_key,
                card_sync_key_id,
                ..
            } => Ok(Self {
                api_key: api_key.to_owned(),
                juspay_encryption_public_key: juspay_encryption_public_key
                    .to_owned()
                    .ok_or_else(|| missing("juspay_encryption_public_key"))?,
                response_decryption_private_key: response_decryption_private_key
                    .to_owned()
                    .ok_or_else(|| missing("response_decryption_private_key"))?,
                card_sync_key_id: card_sync_key_id
                    .to_owned()
                    .ok_or_else(|| missing("card_sync_key_id"))?,
            }),
            _ => Err(error_stack::report!(
                errors::IntegrationError::FailedToObtainAuthType {
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(
                            "Juspay account updater received a connector config for a different \
                             connector; only ConnectorSpecificConfig::Juspay carries the card-sync \
                             keys"
                                .to_owned()
                        ),
                        suggested_action: Some(
                            "Send the Juspay connector config as x-connector-config metadata on \
                             the Refresh request"
                                .to_owned()
                        ),
                        doc_url: None,
                    }
                }
            )),
        }
    }
}
