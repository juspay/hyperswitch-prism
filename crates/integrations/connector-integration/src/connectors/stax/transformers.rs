use crate::types::ResponseRouterData;
use common_enums::{AttemptStatus, RefundStatus};
use common_utils::{
    consts,
    pii::Email,
    types::{AmountConvertor, FloatMajorUnit, FloatMajorUnitForConnector, MinorUnit},
};
use domain_types::{
    connector_flow::{
        Authorize, Capture, PSync, PaymentMethodToken, RSync, Refund, RepeatPayment, SetupMandate,
        Void,
    },
    connector_types::{
        MandateReference, MandateReferenceId, PaymentFlowData, PaymentMethodTokenResponse,
        PaymentMethodTokenizationData, PaymentVoidData, PaymentsAuthorizeData, PaymentsCaptureData,
        PaymentsResponseData, PaymentsSyncData, RefundFlowData, RefundSyncData, RefundsData,
        RefundsResponseData, RepeatPaymentData, ResponseId, SetupMandateRequestData,
    },
    payment_method_data::{
        BankDebitData, PaymentMethodData, PaymentMethodDataTypes, RawCardNumber,
    },
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use super::StaxRouterData;
use domain_types::errors::ConnectorError;
use domain_types::errors::IntegrationError;

mod common;
mod psync;
mod refund;
mod rsync;
mod utils;
mod void;

pub use common::*;
pub use psync::*;
pub use refund::*;
pub use rsync::*;
use utils::*;
pub use void::*;

// ===== AUTH TYPE =====
#[derive(Debug, Clone)]
pub struct StaxAuthType {
    pub api_key: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for StaxAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Stax { api_key, .. } => Ok(Self {
                api_key: api_key.to_owned(),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: Default::default()
                }
            )),
        }
    }
}

// ===== ERROR RESPONSE =====
/// Stax returns the full transaction structure for failed payments (HTTP 400)
/// NOT a simple error object. The response is identical to StaxPaymentResponse
/// but with success: false and a message field.
///
/// All fields are optional with defaults since error responses may vary.
///
/// IMPORTANT: Stax validation errors can have different formats:
/// 1. Transaction error: {"success": false, "id": "txn_123", "message": "error"}
/// 2. Validation error: {"error": ["The selected id is invalid."]}
/// 3. Field validation: {"card_number": ["Invalid Card Number"]}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StaxErrorResponse {
    #[serde(default)]
    pub success: bool,
    // id can be a String (transaction ID) OR Array (validation errors)
    pub id: Option<serde_json::Value>,
    pub message: Option<String>,
    #[serde(rename = "type")]
    pub transaction_type: Option<String>,
    pub is_captured: Option<i8>,
    pub is_voided: Option<bool>,
    pub validation: Option<serde_json::Value>,
    pub error: Option<serde_json::Value>,
    pub code: Option<String>,
    /// Capture any other fields for field-level validation errors.
    /// BTreeMap so `get_error_message`'s first-match pick over these fields is
    /// deterministic — with a HashMap, WHICH validation message surfaces is
    /// per-process random when several fields fail.
    #[serde(flatten)]
    pub other: std::collections::BTreeMap<String, serde_json::Value>,
}

impl StaxErrorResponse {
    /// Extract error message from various Stax error response formats
    pub fn get_error_message(&self) -> String {
        // Helper to extract first array element as string
        let extract_array_msg = |value: &serde_json::Value| -> Option<String> {
            value
                .as_array()
                .and_then(|arr| arr.first())
                .and_then(|v| v.as_str())
                .map(String::from)
        };

        // Try different error formats in priority order
        self.message
            .clone()
            .or_else(|| self.id.as_ref().and_then(extract_array_msg))
            .or_else(|| {
                self.error
                    .as_ref()
                    .and_then(|v| v.as_str().map(String::from))
            })
            .or_else(|| self.error.as_ref().and_then(extract_array_msg))
            .or_else(|| {
                self.validation
                    .as_ref()
                    .and_then(|v| v.as_str().map(String::from))
            })
            .or_else(|| self.validation.as_ref().and_then(extract_array_msg))
            .or_else(|| {
                // Check field-level validation errors (e.g., {"card_number": ["Invalid Card Number"]})
                self.other.values().find_map(extract_array_msg)
            })
            .unwrap_or_else(|| consts::NO_ERROR_MESSAGE.to_string())
    }

    /// Extract connector transaction ID if available
    pub fn get_connector_transaction_id(&self) -> Option<String> {
        self.id.as_ref().and_then(|v| v.as_str()).map(String::from)
    }
}

// ===== AUTHORIZE REQUEST =====
/// Request structure for Stax payment authorization
///
/// # Amount Handling
/// Note: Stax API requires amounts in dollars (major units) rather than cents.
/// We convert from MinorUnit (cents) to FloatMajorUnit (dollars) at the API boundary.
/// Example: MinorUnit(1000) -> FloatMajorUnit(10.00) dollars
#[derive(Debug, Serialize)]
pub struct StaxAuthorizeRequest {
    /// Amount in dollars (major units). Converted from MinorUnit at boundary.
    pub total: FloatMajorUnit,
    pub payment_method_id: String,
    pub is_refundable: bool,
    pub pre_auth: bool,
    /// Metadata object - required by Stax API
    pub meta: StaxMeta,
    pub idempotency_id: Option<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        StaxRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for StaxAuthorizeRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: StaxRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let converter = FloatMajorUnitForConnector;
        let total = converter
            .convert(&item.router_data.request.money)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: Default::default(),
            })?;

        let payment_method_id = match &item.router_data.request.payment_method_data {
            PaymentMethodData::PaymentMethodToken(t) => t.token.peek().to_string(),
            PaymentMethodData::Card(_) | PaymentMethodData::BankDebit(_) => {
                if let Some(mandate_id) = item.router_data.request.connector_mandate_id() {
                    mandate_id
                } else {
                    return Err(IntegrationError::MissingRequiredField {
                        field_name: "payment_method_token (from PaymentMethodToken flow) or connector_mandate_id (for saved payment methods)",
                        context: Default::default()
                    })?;
                }
            }
            _ => {
                return Err(IntegrationError::NotImplemented(
                    "Only card and ACH bank debit payments are supported for Stax".to_string(),
                    Default::default(),
                ))?;
            }
        };
        let is_auto_capture = item.router_data.request.is_auto_capture();

        Ok(Self {
            total,
            payment_method_id,
            is_refundable: true,
            pre_auth: !is_auto_capture,
            meta: StaxMeta {
                tax: MinorUnit::zero(),
            },
            idempotency_id: Some(
                item.router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
        })
    }
}

// Type aliases for each flow to avoid macro conflicts
// The macro generates templating structs based on response types, so each flow needs a unique type
pub type StaxAuthorizeResponse = StaxPaymentResponse;
pub type StaxCaptureResponse = StaxPaymentResponse;
pub type StaxRepeatPaymentResponse = StaxPaymentResponse;

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<StaxPaymentResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<StaxPaymentResponse, Self>) -> Result<Self, Self::Error> {
        let response = &item.response;
        let status = get_payment_status(response, item.http_code)?;

        // Store capture_id in metadata when pre-auth is captured (following HS pattern)
        let connector_metadata = if response.transaction_type == StaxTransactionType::PreAuth
            && response.is_captured != 0
        {
            response.child_captures.first().map(|child_captures| {
                serde_json::json!(StaxMetaData {
                    capture_id: child_captures.id.clone()
                })
            })
        } else {
            None
        };

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(response.id.clone()),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: None,
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

// ===== CAPTURE REQUEST =====
/// Request structure for capturing a pre-authorized transaction
///
/// # Amount Handling
/// Note: Stax API expects amounts in dollars (major units).
/// We convert from MinorUnit (cents) to FloatMajorUnit (dollars) at the API boundary.
#[derive(Debug, Serialize)]
pub struct StaxCaptureRequest {
    /// Capture amount in dollars (converted from MinorUnit).
    pub total: FloatMajorUnit,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        StaxRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for StaxCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: StaxRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let converter = FloatMajorUnitForConnector;
        let total = converter
            .convert(&item.router_data.request.capture_money)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: Default::default(),
            })?;

        Ok(Self { total })
    }
}

// ===== CAPTURE RESPONSE TRANSFORMATION =====
// Capture uses the same StaxPaymentResponse structure as Authorize
impl TryFrom<ResponseRouterData<StaxPaymentResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<StaxPaymentResponse, Self>) -> Result<Self, Self::Error> {
        let response = &item.response;

        // CRITICAL: Follow reviewer feedback - check transaction type and status
        // After capture, transaction type should be "charge" with pre_auth: false
        let status = get_capture_status(response, item.http_code)?;

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(response.id.clone()),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: None,
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

fn get_capture_status(
    response: &StaxPaymentResponse,
    http_status: u16,
) -> Result<AttemptStatus, error_stack::Report<ConnectorError>> {
    get_payment_status(response, http_status)
}

// ===== CREATE CONNECTOR CUSTOMER =====
/// Request to create a Stax customer account
#[derive(Debug, Serialize)]
pub struct StaxCustomerRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<Email>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub firstname: Option<Secret<String>>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        StaxRouterData<
            RouterDataV2<
                domain_types::connector_flow::CreateConnectorCustomer,
                PaymentFlowData,
                domain_types::connector_types::ConnectorCustomerData,
                domain_types::connector_types::ConnectorCustomerResponse,
            >,
            T,
        >,
    > for StaxCustomerRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: StaxRouterData<
            RouterDataV2<
                domain_types::connector_flow::CreateConnectorCustomer,
                PaymentFlowData,
                domain_types::connector_types::ConnectorCustomerData,
                domain_types::connector_types::ConnectorCustomerResponse,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        if item.router_data.request.email.is_none() {
            Err(IntegrationError::MissingRequiredField {
                field_name: "email",
                context: Default::default(),
            })?
        } else if item.router_data.request.name.is_none() {
            Err(IntegrationError::MissingRequiredField {
                field_name: "name",
                context: Default::default(),
            })?
        } else {
            Ok(Self {
                email: item
                    .router_data
                    .request
                    .email
                    .as_ref()
                    .map(|e| e.peek().clone()),
                firstname: item.router_data.request.name.clone(),
            })
        }
    }
}

/// Response from Stax customer creation
#[derive(Debug, Deserialize, Serialize)]
pub struct StaxCustomerResponse {
    pub id: Secret<String>, // Stax customer ID
}

impl TryFrom<ResponseRouterData<StaxCustomerResponse, Self>>
    for RouterDataV2<
        domain_types::connector_flow::CreateConnectorCustomer,
        PaymentFlowData,
        domain_types::connector_types::ConnectorCustomerData,
        domain_types::connector_types::ConnectorCustomerResponse,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<StaxCustomerResponse, Self>) -> Result<Self, Self::Error> {
        Ok(Self {
            response: Ok(domain_types::connector_types::ConnectorCustomerResponse {
                connector_customer_id: item.response.id.expose(),
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}

// ===== PAYMENT METHOD TOKENIZATION =====
/// Card tokenization request data
///
/// # Security
/// All sensitive fields are masked with Secret<> or RawCardNumber (auto-masked)
#[derive(Debug, Serialize)]
pub struct StaxCardTokenizeData<T: PaymentMethodDataTypes> {
    pub person_name: Secret<String>,
    pub card_number: RawCardNumber<T>, // Generic card number type (auto-masked)
    pub card_exp: Secret<String>,      // MMYY format (e.g., "1225")
    pub card_cvv: Secret<String>,
    pub customer_id: Secret<String>, // From CreateConnectorCustomer
}

/// Bank tokenization request data for ACH (BankDebit)
///
/// # Security
/// All sensitive fields are masked with Secret<> as appropriate
#[derive(Debug, Serialize)]
pub struct StaxBankTokenizeData {
    pub person_name: Secret<String>,
    pub bank_account: Secret<String>,
    pub bank_routing: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bank_name: Option<common_enums::BankNames>,
    pub bank_type: common_enums::BankType,
    pub bank_holder_type: common_enums::BankHolderType,
    pub customer_id: Secret<String>,
}

/// Tagged enum for different payment method types
///
/// Stax API uses a `method` field to distinguish between card and bank tokenization
#[derive(Debug, Serialize)]
#[serde(tag = "method")]
#[serde(rename_all = "lowercase")]
pub enum StaxTokenRequest<T: PaymentMethodDataTypes> {
    Card(StaxCardTokenizeData<T>),
    Bank(StaxBankTokenizeData),
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        StaxRouterData<
            RouterDataV2<
                PaymentMethodToken,
                PaymentFlowData,
                PaymentMethodTokenizationData<T>,
                PaymentMethodTokenResponse,
            >,
            T,
        >,
    > for StaxTokenRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: StaxRouterData<
            RouterDataV2<
                PaymentMethodToken,
                PaymentFlowData,
                PaymentMethodTokenizationData<T>,
                PaymentMethodTokenResponse,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        // Get customer_id from connector metadata or error
        let customer_id = item
            .router_data
            .resource_common_data
            .connector_customer
            .clone()
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "connector_customer_id",
                context: Default::default(),
            })?;

        // Extract card data from payment_method_data
        match &item.router_data.request.payment_method_data {
            PaymentMethodData::Card(card_data) => {
                // Format expiry as MMYY (Stax requirement)
                // Use card data helper method to format as MMYY (no delimiter)
                let card_exp =
                    card_data.get_card_expiry_month_year_2_digit_with_delimiter("".to_string())?;

                // Get cardholder name - Stax requires full name (first + last)
                // Try to construct from billing address first, then fallback to card_holder_name
                let person_name = if let Some(billing) = item
                    .router_data
                    .resource_common_data
                    .address
                    .get_payment_method_billing()
                {
                    // Try to get first and last name from billing address
                    let first_name = billing.get_optional_first_name();
                    let last_name = billing.get_optional_last_name();

                    match (first_name, last_name) {
                        (Some(first), Some(last)) => {
                            // Both available - concatenate
                            Secret::new(format!("{} {}", first.peek(), last.peek()))
                        }
                        (Some(first), None) => {
                            // Only first name - use card_holder_name if available, otherwise just first
                            card_data
                                .card_holder_name
                                .clone()
                                .unwrap_or_else(|| first.clone())
                        }
                        (None, Some(last)) => {
                            // Only last name (unusual) - use it
                            last.clone()
                        }
                        (None, None) => {
                            // No names in billing - try card_holder_name
                            card_data.card_holder_name.clone().ok_or(IntegrationError::MissingRequiredField {
                                field_name: "card_holder_name or billing.first_name+last_name (required by Stax for payment method tokenization)",
                context: Default::default()
                            })?
                        }
                    }
                } else {
                    // No billing address - use card_holder_name
                    card_data.card_holder_name.clone().ok_or(IntegrationError::MissingRequiredField {
                        field_name: "card_holder_name or billing.first_name+last_name (required by Stax for payment method tokenization)",
                context: Default::default()
                    })?
                };

                Ok(Self::Card(StaxCardTokenizeData {
                    person_name,
                    card_number: card_data.card_number.clone(),
                    card_exp,
                    card_cvv: card_data.card_cvc.clone(),
                    customer_id: Secret::new(customer_id),
                }))
            }
            PaymentMethodData::BankDebit(BankDebitData::AchBankDebit {
                account_number,
                routing_number,
                card_holder_name,
                bank_account_holder_name,
                bank_name,
                bank_type,
                bank_holder_type,
            }) => {
                // Get account holder name
                let person_name = item
                    .router_data
                    .resource_common_data
                    .address
                    .get_payment_method_billing()
                    .and_then(|billing| {
                        let first = billing.get_optional_first_name()?;
                        let last = billing.get_optional_last_name();
                        match last {
                            Some(last) => Some(Secret::new(format!("{} {}", first.peek(), last.peek()))),
                            None => Some(first)
}
                    })
                    .or_else(|| bank_account_holder_name.clone())
                    .or_else(|| card_holder_name.clone())
                    .ok_or(IntegrationError::MissingRequiredField {
                        field_name: "billing.first_name or bank_account_holder_name (required by Stax for bank tokenization)",
                context: Default::default()
                    })?;

                // bank_name is already None if Unspecified was sent in gRPC request
                let bank_type = bank_type.ok_or(IntegrationError::MissingRequiredField {
                    field_name: "bank_type",
                    context: Default::default(),
                })?;
                let bank_holder_type =
                    bank_holder_type.ok_or(IntegrationError::MissingRequiredField {
                        field_name: "bank_holder_type",
                        context: Default::default(),
                    })?;

                Ok(Self::Bank(StaxBankTokenizeData {
                    person_name,
                    bank_account: account_number.clone(),
                    bank_routing: routing_number.clone(),
                    bank_name: *bank_name,
                    bank_type,
                    bank_holder_type,
                    customer_id: Secret::new(customer_id),
                }))
            }
            PaymentMethodData::BankDebit(_)
            | PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::Wallet(_)
            | PaymentMethodData::PayLater(_)
            | PaymentMethodData::BankRedirect(_)
            | PaymentMethodData::BankTransfer(_)
            | PaymentMethodData::Crypto(_)
            | PaymentMethodData::MandatePayment
            | PaymentMethodData::Reward
            | PaymentMethodData::RealTimePayment(_)
            | PaymentMethodData::CardWithNoCvc(_)
            | PaymentMethodData::MobilePayment(_)
            | PaymentMethodData::Upi(_)
            | PaymentMethodData::Voucher(_)
            | PaymentMethodData::GiftCard(_)
            | PaymentMethodData::OpenBanking(_)
            | PaymentMethodData::PaymentMethodToken(_)
            | PaymentMethodData::NetworkToken(_)
            | PaymentMethodData::WalletProxy(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_) => {
                Err(IntegrationError::NotImplemented(
                    "Only card and ACH bank debit tokenization are supported for Stax".to_string(),
                    Default::default(),
                ))?
            }
        }
    }
}

/// Response from Stax payment method tokenization
#[derive(Debug, Deserialize, Serialize)]
pub struct StaxTokenResponse {
    pub id: Secret<String>, // payment_method_id to use in Authorize
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<StaxTokenResponse, Self>>
    for RouterDataV2<
        PaymentMethodToken,
        PaymentFlowData,
        PaymentMethodTokenizationData<T>,
        PaymentMethodTokenResponse,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<StaxTokenResponse, Self>) -> Result<Self, Self::Error> {
        Ok(Self {
            response: Ok(PaymentMethodTokenResponse {
                token: item.response.id.expose(),
                connector_payment_method_id: None,
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}

// ===== SETUP MANDATE (SetupRecurring) =====
// Stax uses the same `/charge` endpoint for SetupMandate, with `pre_auth: true`
// to authorize (verify) the card without capturing funds. A saved payment method
// token (payment_method_id) is required — produced by the PaymentMethodToken flow.
#[derive(Debug, Serialize)]
pub struct StaxSetupMandateRequest {
    pub total: FloatMajorUnit,
    pub payment_method_id: String,
    pub is_refundable: bool,
    pub pre_auth: bool,
    pub meta: StaxMeta,
    pub idempotency_id: Option<String>,
}

pub type StaxSetupMandateResponse = StaxPaymentResponse;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        StaxRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for StaxSetupMandateRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: StaxRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        // Stax's /charge endpoint requires a non-zero total. Fail fast if the
        // caller omits an amount rather than silently authorizing $0.01, which
        // would leave a surprise charge on the cardholder's statement.
        let money =
            item.router_data
                .request
                .money
                .as_ref()
                .ok_or(IntegrationError::MissingRequiredField {
                field_name:
                    "minor_amount (Stax requires a non-zero authorization amount for SetupMandate)",
                context: Default::default(),
            })?;
        let total = domain_types::utils::convert_amount(item.connector.amount_converter, money)?;

        let mandate_reference_id = item
            .router_data
            .request
            .mandate_id
            .as_ref()
            .and_then(|m| m.mandate_reference_id.as_ref());
        let payment_method_id = extract_stax_mandate_token(
            &item.router_data.request.payment_method_data,
            mandate_reference_id,
        )?;

        Ok(Self {
            total,
            payment_method_id,
            is_refundable: false,
            pre_auth: true,
            meta: StaxMeta {
                tax: MinorUnit::zero(),
            },
            idempotency_id: Some(
                item.router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
        })
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<StaxSetupMandateResponse, Self>>
    for RouterDataV2<
        SetupMandate,
        PaymentFlowData,
        SetupMandateRequestData<T>,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<StaxSetupMandateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        let status = get_payment_status(response, item.http_code)?;

        // Surface the saved payment_method_id as mandate_reference so that
        // RecurringPaymentService.Charge (RepeatPayment) can reuse it.
        // Prefer the value echoed back by Stax, fall back to the request-side
        // token we sent in (which may have been sourced from PaymentMethodToken
        // or a prior connector_mandate_id).
        let mandate_token = match response.payment_method_id.clone() {
            Some(token) => Some(token),
            None => match extract_stax_mandate_token(
                &item.router_data.request.payment_method_data,
                item.router_data
                    .request
                    .mandate_id
                    .as_ref()
                    .and_then(|m| m.mandate_reference_id.as_ref()),
            ) {
                Ok(token) => Some(token),
                Err(err) => {
                    tracing::warn!(
                        error = ?err,
                        transaction_id = %response.id,
                        "Stax SetupMandate: response did not include payment_method_id and fallback extraction failed; RepeatPayment will fail without a mandate reference"
                    );
                    None
                }
            },
        };

        let mandate_reference = mandate_token.map(|token| {
            Box::new(MandateReference {
                connector_mandate_id: Some(token.into()),
                payment_method_id: None,
                connector_mandate_request_reference_id: None,
                mandate_metadata: None,
            })
        });

        // A Stax 200 OK with `success: false` is an application-level failure
        // (declined auth, bad card, etc.). Surface it on the error channel so
        // downstream flows short-circuit instead of treating it as an
        // AUTHORIZED mandate.
        let response_payload = if response.success {
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(response.id.clone()),
                redirection_data: None,
                mandate_reference,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: None,
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            })
        } else {
            Err(ErrorResponse {
                status_code: item.http_code,
                code: consts::NO_ERROR_CODE.to_string(),
                message: response
                    .message
                    .clone()
                    .unwrap_or_else(|| consts::NO_ERROR_MESSAGE.to_string()),
                reason: response.message.clone(),
                attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                connector_transaction_id: Some(response.id.clone()),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        };

        Ok(Self {
            response: response_payload,
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

// ===== REPEAT PAYMENT (RecurringPaymentService.Charge) =====
// Stax does not have a dedicated MIT endpoint: the existing /charge endpoint
// supports merchant-initiated charges by passing the saved `payment_method_id`
// that was previously tokenized (and optionally verified via SetupRecurring).
#[derive(Debug, Serialize)]
pub struct StaxRepeatPaymentRequest {
    pub total: FloatMajorUnit,
    pub payment_method_id: String,
    pub is_refundable: bool,
    pub pre_auth: bool,
    pub meta: StaxMeta,
    pub idempotency_id: Option<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        StaxRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for StaxRepeatPaymentRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: StaxRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let total = domain_types::utils::convert_amount(
            item.connector.amount_converter,
            &item.router_data.request.money,
        )?;

        let payment_method_id = extract_stax_mandate_token(
            &item.router_data.request.payment_method_data,
            Some(&item.router_data.request.mandate_reference),
        )?;

        let is_auto_capture = item.router_data.request.is_auto_capture();

        Ok(Self {
            total,
            payment_method_id,
            is_refundable: true,
            pre_auth: !is_auto_capture,
            meta: StaxMeta {
                tax: MinorUnit::zero(),
            },
            idempotency_id: Some(
                item.router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
        })
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<StaxRepeatPaymentResponse, Self>>
    for RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<StaxRepeatPaymentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        let status = get_payment_status(response, item.http_code)?;

        // Preserve capture_id metadata when a pre-auth gets captured, matching
        // the Authorize flow's handling.
        let connector_metadata = if response.transaction_type == StaxTransactionType::PreAuth
            && response.is_captured != 0
        {
            response.child_captures.first().map(|child_captures| {
                serde_json::json!(StaxMetaData {
                    capture_id: child_captures.id.clone()
                })
            })
        } else {
            None
        };

        // See SetupMandate response handler for rationale — a 200 OK with
        // `success: false` is a decline, not a successful MIT charge.
        let response_payload = if response.success {
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(response.id.clone()),
                redirection_data: None,
                // RepeatPayment reuses an existing mandate — no new mandate is
                // established, so we do not return a mandate_reference here.
                mandate_reference: None,
                connector_metadata,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: None,
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            })
        } else {
            Err(ErrorResponse {
                status_code: item.http_code,
                code: consts::NO_ERROR_CODE.to_string(),
                message: response
                    .message
                    .clone()
                    .unwrap_or_else(|| consts::NO_ERROR_MESSAGE.to_string()),
                reason: response.message.clone(),
                attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                connector_transaction_id: Some(response.id.clone()),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        };

        Ok(Self {
            response: response_payload,
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
