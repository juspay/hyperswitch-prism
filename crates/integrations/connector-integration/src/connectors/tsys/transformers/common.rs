use super::*;

// ============================================================================
// Card Data Source Enum
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "UPPERCASE")]
pub enum TsysCardDataSource {
    #[default]
    #[serde(rename = "INTERNET")]
    Internet,
    #[serde(rename = "SWIPE")]
    Swipe,
    #[serde(rename = "NFC")]
    Nfc,
    #[serde(rename = "EMV")]
    Emv,
    #[serde(rename = "EMV_CONTACTLESS")]
    EmvContactless,
    #[serde(rename = "BAR_CODE")]
    BarCode,
    #[serde(rename = "MANUAL")]
    Manual,
    #[serde(rename = "PHONE")]
    Phone,
    #[serde(rename = "MAIL")]
    Mail,
    #[serde(rename = "FALLBACK_SWIPE")]
    FallbackSwipe,
}

// ============================================================================
// Terminal Capability Enum
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "UPPERCASE")]
pub enum TsysTerminalCapability {
    #[default]
    #[serde(rename = "NO_TERMINAL_MANUAL")]
    NoTerminalManual,
    #[serde(rename = "UNKNOWN")]
    Unknown,
    #[serde(rename = "MAGSTRIPE_READ_ONLY")]
    MagstripeReadOnly,
    #[serde(rename = "OCR")]
    Ocr,
    #[serde(rename = "ICC_CHIP_READ_ONLY")]
    IccChipReadOnly,
    #[serde(rename = "KEYED_ENTRY_ONLY")]
    KeyedEntryOnly,
    #[serde(rename = "MAGSTRIPE_CONTACTLESS_ONLY")]
    MagstripeContactlessOnly,
    #[serde(rename = "MAGSTRIPE_KEYED_ENTRY_ONLY")]
    MagstripeKeyedEntryOnly,
    #[serde(rename = "MAGSTRIPE_ICC_KEYED_ENTRY_ONLY")]
    MagstripeIccKeyedEntryOnly,
    #[serde(rename = "MAGSTRIPE_ICC_ONLY")]
    MagstripeIccOnly,
    #[serde(rename = "ICC_KEYED_ENTRY_ONLY")]
    IccKeyedEntryOnly,
    #[serde(rename = "ICC_CHIP_CONTACT_CONTACTLESS")]
    IccChipContactContactless,
    #[serde(rename = "ICC_CONTACTLESS_ONLY")]
    IccContactlessOnly,
    #[serde(rename = "OTHER_CAPABILITY_FOR_MASTERCARD")]
    OtherCapabilityForMastercard,
    #[serde(rename = "MAGSTRIPE_SIGNATURE_FOR_AMEX_ONLY")]
    MagstripeSignatureForAmexOnly,
}

// ============================================================================
// Terminal Operating Environment Enum
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "UPPERCASE")]
pub enum TsysTerminalOperatingEnvironment {
    #[default]
    #[serde(rename = "NO_TERMINAL")]
    NoTerminal,
    #[serde(rename = "ON_MERCHANT_PREMISES_ATTENDED")]
    OnMerchantPremisesAttended,
    #[serde(rename = "ON_MERCHANT_PREMISES_UNATTENDED")]
    OnMerchantPremisesUnattended,
    #[serde(rename = "OFF_MERCHANT_PREMISES_ATTENDED")]
    OffMerchantPremisesAttended,
    #[serde(rename = "OFF_MERCHANT_PREMISES_UNATTENDED")]
    OffMerchantPremisesUnattended,
    #[serde(rename = "ON_CUSTOMER_PREMISES_UNATTENDED")]
    OnCustomerPremisesUnattended,
    #[serde(rename = "UNKNOWN")]
    Unknown,
    #[serde(rename = "ELECTRONIC_DELIVERY_AMEX")]
    ElectronicDeliveryAmex,
    #[serde(rename = "PHYSICAL_DELIVERY_AMEX")]
    PhysicalDeliveryAmex,
    #[serde(rename = "OFF_MERCHANT_PREMISES_MPOS")]
    OffMerchantPremisesMpos,
    #[serde(rename = "ON_MERCHANT_PREMISES_MPOS")]
    OnMerchantPremisesMpos,
    #[serde(rename = "OFF_MERCHANT_PREMISES_CUSTOMER_POS")]
    OffMerchantPremisesCustomerPos,
    #[serde(rename = "ON_MERCHANT_PREMISES_CUSTOMER_POS")]
    OnMerchantPremisesCustomerPos,
    #[serde(rename = "OFF_CUSTOMER_PREMISES_UNATTENDED")]
    OffCustomerPremisesUnattended,
}

// ============================================================================
// Cardholder Authentication Method Enum
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "UPPERCASE")]
pub enum TsysCardholderAuthenticationMethod {
    #[default]
    #[serde(rename = "NOT_AUTHENTICATED")]
    NotAuthenticated,
    #[serde(rename = "PIN")]
    Pin,
    #[serde(rename = "ELECTRONIC_SIGNATURE_ANALYSIS")]
    ElectronicSignatureAnalysis,
    #[serde(rename = "MANUAL_SIGNATURE")]
    ManualSignature,
    #[serde(rename = "MANUAL_OTHER")]
    ManualOther,
    #[serde(rename = "UNKNOWN")]
    Unknown,
    #[serde(rename = "SYSTEMATIC_OTHER")]
    SystematicOther,
    #[serde(rename = "E_TICKET_ENV_AMEX")]
    ETicketEnvAmex,
    #[serde(rename = "OFFLINE_PIN")]
    OfflinePin,
}

// ============================================================================
// Authentication Type
// ============================================================================

#[derive(Debug, Clone)]
pub struct TsysAuthType {
    pub device_id: Secret<String>,
    pub transaction_key: Secret<String>,
    pub developer_id: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for TsysAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Tsys {
                device_id,
                transaction_key,
                developer_id,
                ..
            } => Ok(Self {
                device_id: device_id.to_owned(),
                transaction_key: transaction_key.to_owned(),
                developer_id: developer_id.to_owned(),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: Default::default()
                }
            )),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TsysPaymentAuthSaleRequest<T: PaymentMethodDataTypes> {
    #[serde(rename = "deviceID")]
    pub(super) device_id: Secret<String>,
    pub(super) transaction_key: Secret<String>,
    pub(super) card_data_source: TsysCardDataSource,
    pub(super) transaction_amount: StringMinorUnit,
    pub(super) currency_code: common_enums::enums::Currency,
    pub(super) card_number: RawCardNumber<T>,
    pub(super) expiration_date: Secret<String>,
    pub(super) cvv2: Secret<String>,
    pub(super) order_number: String,
    pub(super) terminal_capability: TsysTerminalCapability,
    pub(super) terminal_operating_environment: TsysTerminalOperatingEnvironment,
    pub(super) cardholder_authentication_method: TsysCardholderAuthenticationMethod,
    #[serde(rename = "developerID")]
    pub(super) developer_id: Secret<String>,
}

// Response types for Authorize
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum TsysPaymentStatus {
    Pass,
    Fail,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum TsysTransactionStatus {
    Approved,
    Declined,
    Void,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TsysResponse {
    pub status: TsysPaymentStatus,
    pub response_code: String,
    pub response_message: String,
    #[serde(rename = "transactionID")]
    pub transaction_id: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TsysErrorResponse {
    pub status: TsysPaymentStatus,
    pub response_code: String,
    pub response_message: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum TsysResponseTypes {
    SuccessResponse(TsysResponse),
    ErrorResponse(TsysErrorResponse),
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[allow(clippy::enum_variant_names)]
pub enum TsysPaymentsResponse {
    AuthResponse(TsysResponseTypes),
    SaleResponse(TsysResponseTypes),
    CaptureResponse(TsysResponseTypes),
    VoidResponse(TsysResponseTypes),
}

// ============================================================================
// PSYNC FLOW - Request/Response
// ============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TsysSearchTransactionRequest {
    #[serde(rename = "deviceID")]
    pub(super) device_id: Secret<String>,
    pub(super) transaction_key: Secret<String>,
    #[serde(rename = "transactionID")]
    pub(super) transaction_id: String,
    #[serde(rename = "developerID")]
    pub(super) developer_id: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct TsysSyncRequest {
    pub(super) search_transaction: TsysSearchTransactionRequest,
}

// PSync Response
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TsysTransactionDetails {
    #[serde(rename = "transactionID")]
    pub(super) transaction_id: String,
    transaction_type: String,
    transaction_status: TsysTransactionStatus,
}

impl From<TsysTransactionDetails> for AttemptStatus {
    fn from(item: TsysTransactionDetails) -> Self {
        match item.transaction_status {
            TsysTransactionStatus::Approved => {
                if item.transaction_type.contains("Auth-Only") {
                    Self::Authorized
                } else {
                    Self::Charged
                }
            }
            TsysTransactionStatus::Void => Self::Voided,
            TsysTransactionStatus::Declined => Self::Failure,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TsysPaymentsSyncResponse {
    pub status: TsysPaymentStatus,
    pub response_code: String,
    pub response_message: String,
    pub transaction_details: TsysTransactionDetails,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum SearchResponseTypes {
    SuccessResponse(TsysPaymentsSyncResponse),
    ErrorResponse(TsysErrorResponse),
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct TsysSyncResponse {
    pub(super) search_transaction_response: SearchResponseTypes,
}

// Refund Response
impl From<TsysPaymentStatus> for common_enums::enums::RefundStatus {
    fn from(item: TsysPaymentStatus) -> Self {
        match item {
            TsysPaymentStatus::Pass => Self::Success,
            TsysPaymentStatus::Fail => Self::Failure,
        }
    }
}

impl From<TsysTransactionDetails> for common_enums::enums::RefundStatus {
    fn from(item: TsysTransactionDetails) -> Self {
        match item.transaction_status {
            // TSYS API uses Approved status for processing refunds
            TsysTransactionStatus::Approved => Self::Pending,
            TsysTransactionStatus::Void => Self::Success, // TSYS marks successful refunds as VOID
            TsysTransactionStatus::Declined => Self::Failure,
        }
    }
}
