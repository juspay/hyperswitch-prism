use super::*;

pub(super) const MAX_ORDER_ID_LENGTH: usize = 18;
/// Hex characters of the reference digest that end a shortened `order.orderId`, so two
/// references sharing a prefix (every retry attempt of one payment) stay distinct.
pub(super) const ORDER_ID_DIGEST_LENGTH: usize = 9;
pub(super) const MAX_CARD_HOLDER_LENGTH: usize = 255;
pub(super) const MAX_ADDRESS_NAME_LENGTH: usize = 50;
pub(super) const MAX_ADDRESS_STREET_LENGTH: usize = 50;
pub(super) const MAX_ADDRESS_CITY_LENGTH: usize = 40;
pub(super) const MAX_ADDRESS_POST_CODE_LENGTH: usize = 16;

/// Nexi XPay Payment API reference (every S2S endpoint this connector calls).
pub(super) const NEXI_PAYMENT_API_DOC: &str =
    "https://developer.nexigroup.com/xpayglobal/en-EU/api/payment-api-v1/";
pub(super) const NEXI_CONNECTOR: &str = "nexixpay";

// ===== CONNECTOR METADATA STRUCTURE =====
// Used to pass data between 3DS flow steps (PreAuthenticate -> PostAuthenticate -> Authorize)
// Based on Hyperswitch implementation pattern

/// Payment flow intent for determining which operation ID to use in PSync
#[derive(Debug, Clone, Serialize, Deserialize, Display)]
pub enum NexixpayPaymentIntent {
    Capture,
    Cancel,
    Authorize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NexixpayConnectorMetaData {
    /// 3DS authentication result (CAVV, ECI, XID) from PostAuthenticate (/validate)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub three_d_s_auth_result: Option<NexixpayThreeDSAuthResult>,

    /// operationId from PreAuthenticate (/init) - used in Authorize (/payment)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authorization_operation_id: Option<String>,

    /// operationId from Capture operation
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capture_operation_id: Option<String>,

    /// operationId from Cancel/Void operation
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cancel_operation_id: Option<String>,

    /// Payment flow type for PSync operations - required by Hyperswitch
    pub psync_flow: NexixpayPaymentIntent,
}

/// Fields a response mapper wants to merge into `connector_feature_data`.
#[derive(Debug, Clone)]
pub struct UpdateNexixpayConnectorMetaData {
    pub three_d_s_auth_result: Option<NexixpayThreeDSAuthResult>,
    pub authorization_operation_id: Option<String>,
    pub capture_operation_id: Option<String>,
    pub cancel_operation_id: Option<String>,
    pub psync_flow: Option<NexixpayPaymentIntent>,
    /// The payment was captured in the same operation (EXECUTED): the authorization
    /// operation is also the capture operation a Refund has to address.
    pub is_auto_capture: bool,
}

// Note: NexixpayThreeDSAuthResult is defined later in the file

// ===== AUTHORIZE FLOW STRUCTURES =====

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NexixpayCaptureType {
    Implicit,
    Explicit,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NexixpayRecurringAction {
    NoRecurring,
    ContractCreation,
    SubsequentPayment,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ContractType {
    MitUnscheduled,
    MitScheduled,
    Cit,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NexixpayOrderData {
    pub order_id: String,
    pub amount: StringMinorUnit,
    pub currency: common_enums::Currency,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub customer_info: NexixpayCustomerInfo,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NexixpayCardData {
    pub pan: Secret<String>,
    #[serde(rename = "expiryDate")]
    pub expiry_date: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cvv: Option<Secret<String>>,
}

// ===== RESPONSE STRUCTURES =====

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NexixpayPaymentsResponse {
    pub operation: NexixpayOperation,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct NexixpayOperation {
    pub order_id: String,
    pub operation_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operation_type: Option<String>,
    pub operation_result: NexixpayPaymentStatus,
    pub operation_time: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payment_method: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payment_circuit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payment_instrument_info: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payment_end_to_end_id: Option<String>,
    pub operation_amount: String,
    pub operation_currency: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub additional_data: Option<NexixpayAdditionalData>,
}

// Payment-specific operation result status enum
// CRITICAL: Matches Hyperswitch implementation exactly
#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Display)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
pub enum NexixpayPaymentStatus {
    Authorized,
    Executed,
    Declined,
    DeniedByRisk,
    ThreedsValidated,
    ThreedsFailed,
    Pending,
    Canceled,
    Voided,
    Refunded,
    Failed,
    /// An operationResult this connector does not know; never terminal.
    #[serde(other)]
    Unknown,
}

/// `additionalData` of an operation. `authorizationStatus` is documented, so it is a typed
/// field rather than a map lookup; anything else Nexi sends alongside it is kept flattened so
/// the shape still round-trips.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NexixpayAdditionalData {
    /// The issuer response code (ISO, e.g. "101") Nexi reports on a failed operation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authorization_status: Option<String>,
    #[serde(flatten)]
    pub other: HashMap<String, serde_json::Value>,
}

// ===== PRE-AUTHENTICATE FLOW STRUCTURES (Step 1 - Init 3DS) =====

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NexixpayPreAuthenticateRequest {
    pub order: NexixpayPreAuthOrder,
    pub card: NexixpayCardData,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recurrence: Option<NexixpayRecurrence>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action_type: Option<NexixpayPaymentRequestActionType>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NexixpayPreAuthOrder {
    pub order_id: String,
    pub amount: StringMinorUnit,
    pub currency: common_enums::Currency,
    pub customer_info: NexixpayCustomerInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NexixpayCustomerInfo {
    pub card_holder_name: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub billing_address: Option<NexixpayBillingAddress>,
    pub shipping_address: Option<NexixpayShippingAddress>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NexixpayBillingAddress {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub street: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub city: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub post_code: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<common_enums::CountryAlpha3>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NexixpayShippingAddress {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub street: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub city: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub post_code: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<common_enums::CountryAlpha3>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NexixpayRecurrence {
    pub action: NexixpayRecurringAction,
    pub contract_id: Option<Secret<String>>,
    pub contract_type: Option<ContractType>,
}

/// Fields of one Nexi `billingAddress` / `shippingAddress`, validated against Nexi's
/// documented limits.
pub(super) struct ValidatedNexiAddress {
    pub(super) name: Option<Secret<String>>,
    pub(super) street: Option<Secret<String>>,
    pub(super) city: Option<String>,
    pub(super) post_code: Option<Secret<String>>,
    pub(super) country: Option<common_enums::CountryAlpha3>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum NexixpayPaymentRequestActionType {
    Verify,
    Pay,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NexixpayPreAuthenticateResponse {
    pub operation: NexixpayOperation,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "threeDSEnrollmentStatus")]
    pub three_ds_enrollment_status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "threeDSAuthRequest")]
    pub three_ds_auth_request: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "threeDSAuthUrl")]
    pub three_ds_auth_url: Option<String>,
}

// Redirect payload structure - returned from NexiXPay 3DS challenge
// Following Hyperswitch pattern for redirect response parsing
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NexixpayRedirectPayload {
    #[serde(rename = "PaRes")]
    pub pa_res: Option<Secret<String>>,
    #[serde(rename = "paymentId")]
    pub payment_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NexixpayThreeDSAuthResult {
    /// The CAVV / AAV Nexi echoes back; masked like the value sent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authentication_value: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eci: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub xid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NexixpayClientAuthOrder {
    pub order_id: String,
    pub amount: StringMinorUnit,
    pub currency: common_enums::Currency,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

// ===== INCOMING WEBHOOK (XPay notification) =====

/// Nexi `operation.operationType` (spec: ## Status Mappings, operationType).
#[derive(Debug, Deserialize, Serialize, Clone, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NexixpayOperationType {
    Authorization,
    Capture,
    Void,
    Refund,
    Cancel,
    CardVerification,
    /// An operationType this connector does not map (NOSHOW, INCREMENTAL, ...).
    #[serde(other)]
    Unknown,
}
