use crate::types::ResponseRouterData;
use common_enums::{AttemptStatus, RefundStatus};
use common_utils::types::{AmountConvertor, FloatMajorUnit, FloatMajorUnitForConnector};
use domain_types::{
    connector_flow::{Authorize, Capture, PSync, RSync, Refund, Void},
    connector_types::{
        PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData, PaymentsCaptureData,
        PaymentsResponseData, PaymentsSyncData, RefundFlowData, RefundSyncData, RefundsData,
        RefundsResponseData, ResponseId,
    },
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes, RawCardNumber},
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Deserializer, Serialize};

mod common;
mod psync;
mod refund;
mod rsync;
mod void;

pub use common::*;
pub use psync::*;
pub use refund::*;
pub use rsync::*;
pub use void::*;

// Authentication Types

#[derive(Debug, Clone)]
pub struct BamboraAuthType {
    pub api_key: Secret<String>,
}

impl BamboraAuthType {
    /// Generates the Passcode authorization header
    /// Format: "Passcode base64(merchant_id:api_key)"
    pub fn generate_authorization_header(&self) -> String {
        self.api_key.peek().to_string()
    }
}

impl TryFrom<&ConnectorSpecificConfig> for BamboraAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Bambora {
                merchant_id,
                api_key,
                ..
            } => {
                let auth_string = format!("{}:{}", merchant_id.peek(), api_key.peek());
                let encoded = base64::Engine::encode(
                    &base64::engine::general_purpose::STANDARD,
                    auth_string.as_bytes(),
                );
                Ok(Self {
                    api_key: Secret::new(format!("Passcode {encoded}")),
                })
            }
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: Default::default()
                }
            )),
        }
    }
}

// Error Response Types

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BamboraErrorResponse {
    pub code: i32,
    pub category: i32,
    pub message: String,
    pub reference: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transaction_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<serde_json::Value>,
}

// Request Types

#[derive(Debug, Serialize)]
pub struct BamboraPaymentsRequest<T: PaymentMethodDataTypes> {
    pub order_number: String,
    pub amount: FloatMajorUnit,
    pub payment_method: PaymentMethodType,
    pub card: BamboraCard<T>,
    pub billing: BamboraBillingAddress,
}

#[derive(Debug, Serialize)]
pub struct BamboraCard<T: PaymentMethodDataTypes> {
    pub name: Secret<String>,
    pub number: RawCardNumber<T>,
    pub expiry_month: Secret<String>,
    pub expiry_year: Secret<String>,
    pub cvd: Secret<String>,
    pub complete: bool, // true for auto-capture, false for manual capture
}

#[derive(Debug, Serialize)]
pub struct BamboraBillingAddress {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address_line1: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address_line2: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub city: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub province: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<common_enums::CountryAlpha2>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub postal_code: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone_number: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email_address: Option<common_utils::pii::Email>,
}

/// Helper function to deserialize string or i32 as String
fn str_or_i32<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum StrOrI32 {
        Str(String),
        I32(i32),
    }

    let value = StrOrI32::deserialize(deserializer)?;
    Ok(match value {
        StrOrI32::Str(v) => v,
        StrOrI32::I32(v) => v.to_string(),
    })
}

// Type aliases for macro-based flow implementations
// Each flow needs a unique response type name to avoid duplicate templating struct definitions
pub type BamboraAuthorizeResponse = BamboraPaymentsResponse;
pub type BamboraCaptureResponse = BamboraPaymentsResponse;

// Request Transformation

impl<T: PaymentMethodDataTypes>
    TryFrom<
        &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
    > for BamboraPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<
            Authorize,
            PaymentFlowData,
            PaymentsAuthorizeData<T>,
            PaymentsResponseData,
        >,
    ) -> Result<Self, Self::Error> {
        // Extract card data
        let payment_method_data = &item.request.payment_method_data;
        let card = match payment_method_data {
            PaymentMethodData::Card(card_data) => {
                // Get cardholder name - prefer billing full name, fallback to customer name
                let cardholder_name = item
                    .resource_common_data
                    .get_optional_billing_full_name()
                    .or_else(|| item.request.customer_name.clone().map(Secret::new))
                    .ok_or(IntegrationError::MissingRequiredField {
                        field_name: "billing.first_name or customer_name",
                        context: Default::default(),
                    })?;

                // Determine if this should be auto-capture or authorization
                let is_auto_capture = !crate::utils::is_manual_capture(item.request.capture_method);

                // Get 2-digit expiry year using utility function
                let expiry_year = card_data.get_card_expiry_year_2_digit()?;

                BamboraCard {
                    name: cardholder_name,
                    number: card_data.card_number.clone(),
                    expiry_month: card_data.card_exp_month.clone(),
                    expiry_year,
                    cvd: card_data.card_cvc.clone(),
                    complete: is_auto_capture,
                }
            }
            PaymentMethodData::Wallet(_)
            | PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::PayLater(_)
            | PaymentMethodData::BankRedirect(_)
            | PaymentMethodData::BankDebit(_)
            | PaymentMethodData::BankTransfer(_)
            | PaymentMethodData::Crypto(_)
            | PaymentMethodData::MandatePayment
            | PaymentMethodData::Reward
            | PaymentMethodData::RealTimePayment(_)
            | PaymentMethodData::Upi(_)
            | PaymentMethodData::Voucher(_)
            | PaymentMethodData::GiftCard(_)
            | PaymentMethodData::PaymentMethodToken(_)
            | PaymentMethodData::NetworkToken(_)
            | PaymentMethodData::CardWithNoCvc(_)
            | PaymentMethodData::MobilePayment(_)
            | PaymentMethodData::OpenBanking(_)
            | PaymentMethodData::WalletProxy(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_) => {
                return Err(IntegrationError::NotSupported {
                    message: "Selected payment method".to_string(),
                    connector: "bambora",
                    context: Default::default(),
                }
                .into());
            }
        };

        // Extract billing address - mandatory field
        let payment_billing = item
            .resource_common_data
            .address
            .get_payment_billing()
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "billing",
                context: Default::default(),
            })?;

        let billing_address =
            payment_billing
                .address
                .as_ref()
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: "billing.address",
                    context: Default::default(),
                })?;

        // Bambora requires province/state for US and CA addresses in 2-letter format
        // Convert full state names (e.g., "California", "New York") to 2-letter codes (e.g., "CA", "NY")
        let province = billing_address
            .state
            .as_ref()
            .and_then(|state| state.code_or_name())
            .and_then(|state| {
                crate::utils::get_state_code_for_country(state, billing_address.country)
            });

        let billing = BamboraBillingAddress {
            name: billing_address
                .first_name
                .clone()
                .or(billing_address.last_name.clone()),
            address_line1: billing_address.line1.clone(),
            address_line2: billing_address.line2.clone(),
            city: billing_address.city.clone().map(|s| s.expose()),
            province,
            country: billing_address.country,
            postal_code: billing_address.zip.clone(),
            phone_number: payment_billing
                .phone
                .as_ref()
                .and_then(|p| p.number.clone()),
            email_address: payment_billing.email.clone(),
        };

        // Convert amount from minor units to major units using FloatMajorUnitForConnector
        let converter = FloatMajorUnitForConnector;
        let amount = converter
            .convert(&item.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })
            .attach_printable("Failed to convert amount from minor to major units")?;

        Ok(Self {
            order_number: item
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            amount,
            payment_method: PaymentMethodType::Card,
            card,
            billing,
        })
    }
}

// Response Transformation

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<BamboraPaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<BamboraPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // Status mapping using Bambora's payment_type field for robustness
        // payment_type: "P" = Payment (auto-captured), "PA" = Pre-authorization (manual)
        let is_approved = item.response.approved == "1";

        let status = if is_approved {
            // Use payment_type to determine if captured or just authorized
            match item.response.payment_type {
                BamboraPaymentType::PreAuth => AttemptStatus::Authorized, // Pre-auth (manual capture)
                BamboraPaymentType::Payment => AttemptStatus::Charged,    // Payment (auto-capture)
                BamboraPaymentType::PreAuthCompletion => AttemptStatus::Charged,
                BamboraPaymentType::Return
                | BamboraPaymentType::VoidPayment
                | BamboraPaymentType::VoidRefund => {
                    // Unexpected types for Authorize flow - mark as pending
                    AttemptStatus::Pending
                }
            }
        } else {
            // For failed transactions, check if it was meant to be auto-capture or manual
            let is_auto_capture = item
                .router_data
                .request
                .capture_method
                .map(|cm| matches!(cm, common_enums::CaptureMethod::Automatic))
                .unwrap_or(true);

            if is_auto_capture {
                AttemptStatus::Failure
            } else {
                AttemptStatus::AuthorizationFailed
            }
        };

        // Bambora signals decline via approved="0" with a human-readable message.
        // Surface declined payments as Err(ErrorResponse) so harness assertions on
        // error.must_exist and error.connector_details.message work correctly.
        let response = if is_approved {
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(item.response.id.clone()),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(item.response.order_number.clone()),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            })
        } else {
            Err(ErrorResponse {
                code: item.response.message_id.clone(),
                message: item.response.message.clone(),
                reason: Some(item.response.message.clone()),
                status_code: item.http_code,
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: Some(item.response.id.clone()),
                network_advice_code: None,
                network_decline_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        };

        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

// Capture (Complete Pre-Authorization) Implementation

#[derive(Debug, Serialize)]
pub struct BamboraCaptureRequest {
    pub amount: FloatMajorUnit,
    pub payment_method: PaymentMethodType,
}

impl TryFrom<&RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>>
    for BamboraCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
    ) -> Result<Self, Self::Error> {
        let _transaction_id = match &item.request.connector_transaction_id {
            ResponseId::ConnectorTransactionId(id) => id,
            ResponseId::EncodedData(_) | ResponseId::NoResponseId => {
                return Err(IntegrationError::MissingConnectorTransactionID {
                    context: Default::default(),
                }
                .into());
            }
        };

        // Convert amount from minor units to major units using FloatMajorUnitForConnector
        let converter = FloatMajorUnitForConnector;
        let amount = converter
            .convert(&item.request.capture_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })
            .attach_printable("Failed to convert capture amount from minor to major units")?;

        Ok(Self {
            amount,
            payment_method: PaymentMethodType::Card,
        })
    }
}

impl TryFrom<ResponseRouterData<BamboraPaymentsResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<BamboraPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // Status mapping for capture completion
        // For approved captures, payment_type should be "PAC" (Pre-auth Completion)
        let is_approved = item.response.approved == "1";

        let status = if is_approved {
            AttemptStatus::Charged
        } else {
            AttemptStatus::Failure
        };

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(item.response.id.clone()),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(item.response.order_number.clone()),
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

// Macro Wrapper Type Implementations

use crate::connectors::bambora::BamboraRouterData;
use domain_types::errors::{ConnectorError, IntegrationError};

// Authorize - wrapper to RouterDataV2
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        BamboraRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for BamboraPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        wrapper: BamboraRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::try_from(&wrapper.router_data)
    }
}

// Capture - wrapper to RouterDataV2
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        BamboraRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for BamboraCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        wrapper: BamboraRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::try_from(&wrapper.router_data)
    }
}
