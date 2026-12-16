use crate::types::ResponseRouterData;
use common_enums::{enums::Currency, AttemptStatus, CaptureMethod};
use common_utils::{fp_utils::when, types::MinorUnit};
use domain_types::errors::{ConnectorError, IntegrationError};
use domain_types::{
    connector_flow::{Authorize, Capture, PSync, RSync, Refund, Void},
    connector_types::{
        PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData, PaymentsCaptureData,
        PaymentsResponseData, PaymentsSyncData, RefundFlowData, RefundSyncData, RefundsData,
        RefundsResponseData, ResponseId,
    },
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes, RawCardNumber},
    router_data::ConnectorSpecificConfig,
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};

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

// Error response structures matching Silverflow's nested error format
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SilverflowErrorDetails {
    pub field: Option<String>,
    pub issue: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SilverflowError {
    pub code: String,
    pub message: String,
    pub trace_id: Option<String>,
    pub details: Option<SilverflowErrorDetails>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SilverflowErrorResponse {
    pub error: SilverflowError,
}

impl Default for SilverflowErrorResponse {
    fn default() -> Self {
        Self {
            error: SilverflowError {
                code: "UNKNOWN_ERROR".to_string(),
                message: "An unknown error occurred".to_string(),
                trace_id: None,
                details: None,
            },
        }
    }
}

// Silverflow enums for type safety
#[derive(Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SilverflowPaymentIntent {
    Purchase,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SilverflowCardEntry {
    ECommerce,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SilverflowOrderType {
    Checkout,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SilverflowClearingMode {
    Manual,
    Auto,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SilverflowPaymentsRequest<T: PaymentMethodDataTypes> {
    pub merchant_acceptor_resolver: SilverflowMerchantAcceptorResolver,
    pub card: SilverflowCard<T>,
    #[serde(rename = "type")]
    pub payment_type: SilverflowPaymentType,
    pub amount: SilverflowAmount,
    pub clearing_mode: SilverflowClearingMode,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SilverflowMerchantAcceptorResolver {
    pub merchant_acceptor_key: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SilverflowCard<T: PaymentMethodDataTypes> {
    pub number: RawCardNumber<T>,
    pub expiry_year: Secret<u16>,
    pub expiry_month: Secret<u8>,
    pub cvc: Secret<String>,
    pub holder_name: Option<Secret<String>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SilverflowPaymentType {
    pub intent: SilverflowPaymentIntent,
    pub card_entry: SilverflowCardEntry,
    pub order: SilverflowOrderType,
}

#[derive(Debug, Serialize)]
pub struct SilverflowAmount {
    pub value: MinorUnit,
    pub currency: Currency,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::SilverflowRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for SilverflowPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::SilverflowRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        // Extract auth credentials
        let auth = SilverflowAuthType::try_from(&router_data.connector_config)?;

        // Extract card data from payment method
        let card_data = match &router_data.request.payment_method_data {
            PaymentMethodData::Card(card) => card,
            _ => {
                return Err(error_stack::report!(IntegrationError::NotSupported {
                    message: "Only card payments are supported".to_string(),
                    connector: "Silverflow",
                    context: Default::default(),
                }))
            }
        };

        // Parse expiry year and month
        let exp_year_str = card_data.card_exp_year.peek().to_string();
        let exp_month_str = card_data.card_exp_month.peek().to_string();

        // Vault token placeholders cannot be parsed as numeric types.
        // Silverflow requires numeric expiry values, so proxy flows are not supported.
        when(
            exp_year_str.contains("{{") || exp_month_str.contains("{{"),
            || {
                Err(error_stack::report!(IntegrationError::NotSupported {
                    message: "Silverflow requires numeric expiry values; vault token placeholders are not supported for proxy flows".to_string(),
                    connector: "Silverflow",
                    context: Default::default(),
                }))
            },
        )?;

        use error_stack::ResultExt;
        let expiry_year: u16 = card_data
            .card_exp_year
            .clone()
            .expose()
            .parse::<u16>()
            .change_context(IntegrationError::RequestEncodingFailed {
                context: Default::default(),
            })?;

        let expiry_month: u8 = card_data
            .card_exp_month
            .clone()
            .expose()
            .parse::<u8>()
            .change_context(IntegrationError::RequestEncodingFailed {
                context: Default::default(),
            })?;

        Ok(Self {
            merchant_acceptor_resolver: SilverflowMerchantAcceptorResolver {
                merchant_acceptor_key: auth.merchant_acceptor_key.expose(),
            },
            card: SilverflowCard {
                number: card_data.card_number.clone(),
                expiry_year: Secret::new(expiry_year),
                expiry_month: Secret::new(expiry_month),
                cvc: card_data.card_cvc.clone(),
                holder_name: router_data.request.customer_name.clone().map(Secret::new),
            },
            payment_type: SilverflowPaymentType {
                intent: SilverflowPaymentIntent::Purchase,
                card_entry: SilverflowCardEntry::ECommerce,
                order: SilverflowOrderType::Checkout,
            },
            amount: SilverflowAmount {
                value: router_data.request.money.amount(),
                currency: router_data.request.currency,
            },
            clearing_mode: match router_data.request.capture_method {
                Some(CaptureMethod::Manual) | Some(CaptureMethod::ManualMultiple) => {
                    SilverflowClearingMode::Manual
                }
                _ => SilverflowClearingMode::Auto,
            },
        })
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<SilverflowPaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<SilverflowPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // Map status based on Silverflow's authorization and clearing status
        // This follows the multi-dimensional status mapping pattern as per best practices
        let status = match (
            &item.response.status.authorization,
            &item.response.status.clearing,
        ) {
            // Approved authorization - check clearing status for final determination
            (SilverflowAuthorizationStatus::Approved, SilverflowClearingStatus::Cleared) => {
                AttemptStatus::Charged
            }
            (SilverflowAuthorizationStatus::Approved, SilverflowClearingStatus::Settled) => {
                AttemptStatus::Charged
            }
            (SilverflowAuthorizationStatus::Approved, SilverflowClearingStatus::Pending) => {
                AttemptStatus::Authorized
            }
            (SilverflowAuthorizationStatus::Approved, SilverflowClearingStatus::Failed) => {
                AttemptStatus::Failure
            }
            (SilverflowAuthorizationStatus::Approved, SilverflowClearingStatus::Unknown) => {
                AttemptStatus::Authorized
            }
            // Failed or declined authorization
            (SilverflowAuthorizationStatus::Declined, _) => AttemptStatus::Failure,
            (SilverflowAuthorizationStatus::Failed, _) => AttemptStatus::Failure,
            // Pending authorization
            (SilverflowAuthorizationStatus::Pending, _) => AttemptStatus::Pending,
            // Unknown authorization status
            (SilverflowAuthorizationStatus::Unknown, _) => AttemptStatus::Pending,
        };

        // Extract network transaction ID from authorization ISO fields
        let network_txn_id = item
            .response
            .authorization_iso_fields
            .as_ref()
            .and_then(|iso| iso.network_specific_fields.as_ref())
            .and_then(|nsf| nsf.transaction_identifier.clone());

        // Extract authorization code for connector response reference
        let connector_response_reference_id = item
            .response
            .authorization_iso_fields
            .as_ref()
            .map(|iso| iso.authorization_code.clone());

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(item.response.key),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id,
                network_txn_link_id: None,
                connector_response_reference_id,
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
// Capture flow structures
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SilverflowCaptureRequest {
    pub amount: Option<MinorUnit>,
    pub close_charge: Option<bool>,
    pub reference: Option<String>,
}

// Capture response structure based on Silverflow clear API
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SilverflowCaptureResponse {
    #[serde(rename = "type")]
    pub action_type: String, // Should be "clearing"
    pub key: String, // Action key (act-...)
    pub charge_key: String,
    pub status: SilverflowActionStatus,
    pub reference: Option<String>,
    pub amount: SilverflowAmountResponse,
    pub close_charge: Option<bool>,
    pub clear_after: Option<String>,
    pub created: Option<String>,
    pub last_modified: Option<String>,
    pub version: Option<i32>,
}

// Capture Request Transformation
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::SilverflowRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for SilverflowCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::SilverflowRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        // Use the capture amount for partial capture, omit for full capture
        let amount = Some(router_data.request.capture_money.amount());

        // Get connector transaction ID string for reference
        let reference = Some(
            router_data
                .request
                .connector_transaction_id
                .get_connector_transaction_id()
                .change_context(IntegrationError::MissingConnectorTransactionID {
                    context: Default::default(),
                })?,
        );

        Ok(Self {
            amount,
            close_charge: Some(true), // Close the charge after capture
            reference,
        })
    }
}

// Capture Response Transformation
impl TryFrom<ResponseRouterData<SilverflowCaptureResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<SilverflowCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // Map status based on Silverflow's action status for capture flow
        let status = match item.response.status {
            SilverflowActionStatus::Completed | SilverflowActionStatus::Success => {
                AttemptStatus::Charged
            }
            SilverflowActionStatus::Pending => AttemptStatus::Pending,
            SilverflowActionStatus::Failed => AttemptStatus::Failure,
            SilverflowActionStatus::Unknown => AttemptStatus::Pending,
        };

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(item.response.charge_key),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(item.response.key),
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
