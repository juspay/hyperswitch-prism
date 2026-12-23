use super::*;

pub(super) const IMERCHANTSOLUTIONS: &str = "imerchantsolutions";

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImerchantsolutionsPaymentsRequestData<T: PaymentMethodDataTypes> {
    pub(super) amount: MinorUnit,
    pub currency: Currency,
    pub(super) reference: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) card: Option<CardDetails<T>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) wallet_token: Option<WalletToken>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) shopper_email: Option<pii::Email>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) shopper_name: Option<ShopperName>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) telephone_number: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) billing: Option<AddressDetails>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) delivery_address: Option<AddressDetails>,
    pub(super) manual_capture: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) capture_delay_hours: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) shopper_reference: Option<String>,
    pub(super) store_payment_method: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) shopper_interaction: Option<ShopperInteraction>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) stored_payment_method_id: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) recurring_processing_model: Option<RecurringProcessingModel>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) scheme_transaction_id: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WalletToken {
    #[serde(rename = "type")]
    pub(super) wallet_type: WalletType,
    pub(super) number: cards::CardNumber,
    pub(super) expiry_month: Secret<String>,
    pub(super) expiry_year: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) nonce: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) eci: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum WalletType {
    Applepay,
    Googlepay,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct ImerchantsolutionsMetadata {
    capture_delay_hours: Option<u32>,
}

pub(super) fn get_imerchantsolutions_metadata(
    metadata: Option<serde_json::Value>,
) -> error_stack::Result<ImerchantsolutionsMetadata, errors::IntegrationError> {
    metadata
        .map(|meta| {
            serde_json::from_value::<ImerchantsolutionsMetadata>(meta).change_context(
                errors::IntegrationError::InvalidDataFormat {
                    field_name: "connector_metadata",
                    context: errors::IntegrationErrorContext {
                        suggested_action: None,
                        doc_url: None,
                        additional_context: Some(
                            "Failed to deserialize Imerchantsolutions metadata".to_string(),
                        ),
                    },
                },
            )
        })
        .transpose()
        .map(|opt| opt.unwrap_or_default())
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub(super) struct CardDetails<T: PaymentMethodDataTypes> {
    pub(super) number: RawCardNumber<T>,
    pub(super) cvv: Secret<String>,
    pub(super) expiry_month: Secret<String>,
    pub(super) expiry_year: Secret<String>,
    pub(super) holder: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(super) struct ShopperName {
    pub(super) first_name: Option<Secret<String>>,
    pub(super) last_name: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(super) struct AddressDetails {
    pub(super) address: Option<Secret<String>>,
    pub(super) city: Option<Secret<String>>,
    pub(super) state: Option<Secret<String>>,
    pub(super) postal_code: Option<Secret<String>>,
    pub(super) country: Option<CountryAlpha2>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub(super) enum ShopperInteraction {
    Moto,
    Ecommerce,
    #[serde(rename = "ContAuth")]
    ContinuedAuthentication,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub(super) enum RecurringProcessingModel {
    UnscheduledCardOnFile,
    CardOnFile,
}

pub(super) fn get_imerchantsolutions_capture_delay_hours(
    imerchantsolutions_metadata: ImerchantsolutionsMetadata,
    is_auto_capture: bool,
) -> Result<Option<u32>, errors::IntegrationError> {
    let metadata_capture_delay = imerchantsolutions_metadata.capture_delay_hours;

    if is_auto_capture {
        match metadata_capture_delay {
            Some(0) | None => Ok(metadata_capture_delay),
            Some(_) => Err(errors::IntegrationError::InvalidDataFormat {
                field_name: "metadata.capture_delay_hours",
                context: errors::IntegrationErrorContext {
                    suggested_action: Some(
                        "Remove `capture_delay_hours` or set it to 0 when using auto-capture."
                            .to_string(),
                    ),
                    doc_url: Some(
                        "https://imerchantsolutions.com/docs/api#post--payments".to_string(),
                    ),
                    additional_context: Some(
                        "Positive `capture_delay_hours` does not enable delayed auto-capture. \
                            For immediate capture, omit this field or set it to 0."
                            .to_string(),
                    ),
                },
            }),
        }
    } else {
        match metadata_capture_delay {
            Some(0) => {
                Err(errors::IntegrationError::InvalidDataFormat {
                    field_name: "metadata.capture_delay_hours",
                    context: errors::IntegrationErrorContext {
                        suggested_action: Some("Use a positive integer for `capture_delay_hours` or omit it for manual capture.".to_string()),
                        doc_url: Some("https://imerchantsolutions.com/docs/api#post--payments".to_string()),
                        additional_context: Some(
                            "`capture_delay_hours = 0` does not enable manual capture. \
                            To enable manual capture, provide a positive value or use `manualCapture: true`.".to_string()
                        ),
                    },
                })
            }
            Some(_) | None => Ok(metadata_capture_delay),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImerchantsolutionsPaymentsResponseData {
    pub(super) payment_id: String,
    pub(super) psp_reference: String,
    merchant_reference: Option<String>,
    pub(super) amount: AmountDetails,
    result_code: ResultCode,
    pub(super) status: ImerchantsolutionsPaymentStatus,
    pub(super) additional_data: Option<AdditionalData>,
    capture_mode: Option<CaptureMode>,
    capture_delay_hours: Option<i32>,
    message: Option<String>,
    shopper_interaction: Option<ShopperInteraction>,
    pub(super) stored_payment_method_id: Option<Secret<String>>,
    scheme_transaction_id: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub(super) struct AmountDetails {
    pub(super) value: MinorUnit,
    pub currency: Currency,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
enum ResultCode {
    Authorised,
    Refused,
    Pending,
    Error,
    Cancelled,
    RedirectShopper,
    ChallengeShopper,
    IdentifyShopper,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(super) enum ImerchantsolutionsPaymentStatus {
    #[serde(alias = "AUTHORISED")]
    Authorised,
    Authorized,
    #[serde(rename = "pending_3ds")]
    Pending3ds,
    Cancelled,
    #[serde(alias = "PENDING_CAPTURE")]
    PendingCapture,
    PartiallyCaptured,
    Captured,
    Pending,
    Refused,
    Failed,
    PartiallyRefunded,
    Refunded,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(super) struct AdditionalData {
    card_summary: Option<String>,
    card_bin: Option<String>,
    #[serde(rename = "recurring.recurringDetailReference")]
    pub(super) recurring_detail_reference: Option<Secret<String>>,
    #[serde(rename = "recurring.storedPaymentMethodId")]
    pub(super) stored_payment_method_id: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum CaptureMode {
    Auto,
    Manual,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImerchantsolutionsWebhookData {
    #[serde(rename = "type")]
    pub event_type: ImerchantsolutionsWebhookEventType,
    pub payment_id: String,
    pub psp_reference: String,
    pub original_reference: Option<String>,
    pub reference: Option<String>,
    pub merchant_reference: Option<String>,
    pub status: ImerchantsolutionsWebhookStatus,
    pub reason: Option<String>,
    pub error: Option<String>,
    pub amount: Option<MinorUnit>,
    pub captured_amount: Option<MinorUnit>,
    pub total_captured: Option<MinorUnit>,
    refunded_amount: Option<MinorUnit>,
    total_refunded: Option<MinorUnit>,
    pub currency: Currency,
    processor: Option<String>,
    card_last4: Option<String>,
    card_brand: Option<String>,
    customer_email: Option<pii::Email>,
    partner_id: Option<Secret<String>>,
    merchant_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum ImerchantsolutionsWebhookEventType {
    #[serde(rename = "payment.completed")]
    PaymentCompleted,
    #[serde(rename = "payment.cancelled")]
    PaymentCancelled,
    #[serde(rename = "payment.failed")]
    PaymentFailed,
    #[serde(rename = "payment.refunded")]
    PaymentRefunded,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ImerchantsolutionsWebhookStatus {
    Authorized,
    PartiallyCaptured,
    Captured,
    PartiallyRefunded,
    Refunded,
    Cancelled,
    Failed,
    Refused,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(super) enum ImerchantsolutionsRefundStatus {
    Received,
    PartiallyRefunded,
    Refunded,
}

impl From<ImerchantsolutionsPaymentStatus> for AttemptStatus {
    fn from(item: ImerchantsolutionsPaymentStatus) -> Self {
        match item {
            ImerchantsolutionsPaymentStatus::Authorised
            | ImerchantsolutionsPaymentStatus::Authorized
            | ImerchantsolutionsPaymentStatus::PendingCapture => Self::Authorized,

            ImerchantsolutionsPaymentStatus::Pending3ds => Self::AuthenticationPending,

            ImerchantsolutionsPaymentStatus::Cancelled => Self::Voided,

            ImerchantsolutionsPaymentStatus::PartiallyCaptured => Self::PartialCharged,

            ImerchantsolutionsPaymentStatus::Captured
            | ImerchantsolutionsPaymentStatus::PartiallyRefunded
            | ImerchantsolutionsPaymentStatus::Refunded => Self::Charged,

            ImerchantsolutionsPaymentStatus::Pending => Self::Pending,

            ImerchantsolutionsPaymentStatus::Refused | ImerchantsolutionsPaymentStatus::Failed => {
                Self::Failure
            }
        }
    }
}

impl From<ImerchantsolutionsWebhookStatus> for AttemptStatus {
    fn from(item: ImerchantsolutionsWebhookStatus) -> Self {
        match item {
            ImerchantsolutionsWebhookStatus::Authorized => Self::Authorized,

            ImerchantsolutionsWebhookStatus::PartiallyCaptured => Self::PartialCharged,

            ImerchantsolutionsWebhookStatus::Cancelled => Self::Voided,

            ImerchantsolutionsWebhookStatus::Captured
            | ImerchantsolutionsWebhookStatus::PartiallyRefunded
            | ImerchantsolutionsWebhookStatus::Refunded => Self::Charged,

            ImerchantsolutionsWebhookStatus::Failed | ImerchantsolutionsWebhookStatus::Refused => {
                Self::Failure
            }
        }
    }
}

impl From<ImerchantsolutionsRefundStatus> for RefundStatus {
    fn from(status: ImerchantsolutionsRefundStatus) -> Self {
        match status {
            ImerchantsolutionsRefundStatus::Received => Self::Pending,
            ImerchantsolutionsRefundStatus::PartiallyRefunded
            | ImerchantsolutionsRefundStatus::Refunded => Self::Success,
        }
    }
}

impl TryFrom<ImerchantsolutionsWebhookStatus> for RefundStatus {
    type Error = error_stack::Report<errors::WebhookError>;

    fn try_from(status: ImerchantsolutionsWebhookStatus) -> Result<Self, Self::Error> {
        match status {
            ImerchantsolutionsWebhookStatus::PartiallyRefunded
            | ImerchantsolutionsWebhookStatus::Refunded => Ok(Self::Success),

            ImerchantsolutionsWebhookStatus::Failed | ImerchantsolutionsWebhookStatus::Refused => {
                Ok(Self::Failure)
            }

            ImerchantsolutionsWebhookStatus::Authorized
            | ImerchantsolutionsWebhookStatus::Cancelled
            | ImerchantsolutionsWebhookStatus::PartiallyCaptured
            | ImerchantsolutionsWebhookStatus::Captured => {
                Err(errors::WebhookError::WebhookBodyDecodingFailed.into())
            }
        }
    }
}
