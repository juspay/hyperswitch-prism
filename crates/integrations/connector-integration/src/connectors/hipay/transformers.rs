use crate::{
    connectors::{hipay::HipayRouterData, macros::GetFormData},
    types::ResponseRouterData,
    utils::build_form_from_struct,
};
use common_enums::{AttemptStatus, RefundStatus};
use common_utils::{request::MultipartData, types::StringMajorUnit};
use domain_types::errors::{ConnectorError, IntegrationError};
use domain_types::{
    connector_flow::{Authorize, Capture, PSync, PaymentMethodToken, RSync, Refund, Void},
    connector_types::{
        PaymentFlowData, PaymentMethodTokenResponse, PaymentMethodTokenizationData,
        PaymentVoidData, PaymentsAuthorizeData, PaymentsCaptureData, PaymentsResponseData,
        PaymentsSyncData, RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData,
        ResponseId,
    },
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes},
    router_data::ConnectorSpecificConfig,
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use hyperswitch_masking::{PeekInterface, Secret};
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

#[derive(Debug, Clone)]
pub struct HipayAuthType {
    pub api_key: Secret<String>,
    pub api_secret: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for HipayAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Hipay {
                api_key,
                api_secret,
                ..
            } => Ok(Self {
                api_key: api_key.to_owned(),
                api_secret: api_secret.to_owned(),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: Default::default()
                }
            )),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HipayErrorResponse {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Operation {
    Authorization,
    Sale,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct HipayPaymentsRequest {
    pub payment_product: String,
    pub orderid: String,
    pub operation: Operation,
    pub description: String,
    pub currency: common_enums::Currency,
    pub amount: StringMajorUnit,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cardtoken: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accept_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decline_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cancel_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notify_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authentication_indicator: Option<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        HipayRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for HipayPaymentsRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: HipayRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        // Get payment method - determine payment_product based on card network
        // Priority order (matching Hyperswitch):
        // 1. For tokenized cards: Use connector_customer (contains domestic_network from tokenization)
        // 2. For raw cards: Map card_network enum to HiPay payment products
        let payment_product = match &item.router_data.request.payment_method_data {
            PaymentMethodData::Card(card_data) => {
                // Map card network to HiPay payment product
                match card_data.card_network.as_ref() {
                    Some(network) => match network {
                        common_enums::CardNetwork::Visa => "visa",
                        common_enums::CardNetwork::Mastercard => "mastercard",
                        common_enums::CardNetwork::AmericanExpress => "american-express",
                        common_enums::CardNetwork::JCB => "jcb",
                        common_enums::CardNetwork::DinersClub => "diners",
                        common_enums::CardNetwork::Discover => "discover",
                        common_enums::CardNetwork::CartesBancaires => "cb",
                        common_enums::CardNetwork::UnionPay => "unionpay",
                        common_enums::CardNetwork::Interac => "interac",
                        common_enums::CardNetwork::RuPay => "rupay",
                        common_enums::CardNetwork::Maestro => "maestro",
                        _ => "", // Empty string for unsupported card networks
                    },
                    None => "", // Empty string when card network is not provided
                }
                .to_string()
            }
            PaymentMethodData::PaymentMethodToken(_) => {
                // For tokenized cards, use connector_customer field which contains
                // the payment product/domestic_network from tokenization response
                item.router_data
                    .resource_common_data
                    .connector_customer
                    .clone()
                    .unwrap_or_default() // Empty string fallback
            }
            _ => {
                return Err(IntegrationError::NotImplemented(
                    "Payment method not supported".to_string(),
                    Default::default(),
                ))
                .change_context(IntegrationError::NotImplemented(
                    "Payment method".to_string(),
                    Default::default(),
                ))
            }
        };

        // Convert amount to StringMajorUnit (HiPay expects string with decimals)
        let amount = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;

        // Determine operation based on capture method (matching HS)
        let operation = match item.router_data.request.capture_method {
            Some(common_enums::CaptureMethod::Manual) => Operation::Authorization,
            _ => Operation::Sale, // Automatic capture or default
        };

        // Extract card token from payment_method_token if present,
        // or from connector_customer as fallback (when token is passed via gRPC)
        let cardtoken = match &item.router_data.request.payment_method_data {
            PaymentMethodData::PaymentMethodToken(t) => Some(t.token.peek().to_string()),
            _ => item
                .router_data
                .resource_common_data
                .connector_customer
                .clone(),
        };

        // Build callback URLs matching HS implementation
        // Use /redirect/response/hipay path (not /redirect/complete/hipay)
        let base_url = item.router_data.request.complete_authorize_url.clone();
        let redirect_base = base_url.map(|url| {
            // Replace /redirect/complete/hipay with /redirect/response/hipay
            url.replace("/redirect/complete/hipay", "/redirect/response/hipay")
        });

        let accept_url = redirect_base.clone();
        let decline_url = redirect_base.clone();
        let pending_url = redirect_base.clone();
        let cancel_url = redirect_base.clone();
        let notify_url = redirect_base;

        // Set authentication_indicator to "0" for non-3DS (matching HS)
        // Can be extended later to support 3DS flows
        let authentication_indicator = Some("0".to_string());

        // Use description from resource_common_data (matching HS)
        // HS uses item.router_data.get_description() which returns this field
        // Default to "Short Description" to match HS if not present
        let description = item
            .router_data
            .resource_common_data
            .description
            .clone()
            .unwrap_or_else(|| "Short Description".to_string());

        Ok(Self {
            payment_product,
            orderid: item
                .router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            operation,
            description,
            currency: item.router_data.request.currency,
            amount,
            cardtoken,
            accept_url,
            decline_url,
            pending_url,
            cancel_url,
            notify_url,
            authentication_indicator,
        })
    }
}

// Response Structures aligned with Hyperswitch
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaymentOrder {
    id: String,
}

// Authorize Response - matches HiPay's order API response (camelCase from HiPay API)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HipayPaymentsResponse {
    status: HipayPaymentStatus,
    message: String,
    order: PaymentOrder,
    #[serde(default)]
    #[serde(rename = "forwardUrl")]
    forward_url: String,
    #[serde(rename = "transactionReference")]
    transaction_reference: String,
}

// Type aliases for different flows - operation-specific types
pub type HipayAuthorizeResponse = HipayPaymentsResponse;
pub type HipayCaptureResponse = HipayMaintenanceResponse<HipayPaymentStatus>;

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<HipayAuthorizeResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<HipayAuthorizeResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // Convert HipayPaymentStatus enum directly to AttemptStatus using From trait
        let status = AttemptStatus::from(item.response.status.clone());

        // Check if status is failure to return error response
        let response = if status == AttemptStatus::Failure {
            Err(domain_types::router_data::ErrorResponse {
                code: "DECLINED".to_string(),
                message: item.response.message.clone(),
                reason: Some(item.response.message.clone()),
                status_code: item.http_code,
                attempt_status: None,
                connector_transaction_id: Some(item.response.transaction_reference.clone()),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        } else {
            // Check if redirection is needed (for 3DS flows)
            let redirection_data = if !item.response.forward_url.is_empty() {
                Some(Box::new(
                    domain_types::router_response_types::RedirectForm::Uri {
                        uri: item.response.forward_url.clone(),
                    },
                ))
            } else {
                None
            };

            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(
                    item.response.transaction_reference.clone(),
                ),
                redirection_data,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(item.response.order.id.clone()),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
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

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: crate::connectors::hipay::Hipay<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Hipay),
    flow: Authorize,
    source: HipayPaymentStatus,
    mapping: |_status| {
        HipayPaymentStatus::Blocked
        | HipayPaymentStatus::Denied
        | HipayPaymentStatus::Refused
        | HipayPaymentStatus::Expired
        | HipayPaymentStatus::ChargedBack
        | HipayPaymentStatus::SoftDeclined
        | HipayPaymentStatus::AcquirerNotFound
        | HipayPaymentStatus::AuthorizationRefused => failure(Failure),
        HipayPaymentStatus::AuthenticationFailed
        | HipayPaymentStatus::UnableToAuthenticate
        | HipayPaymentStatus::CouldNotAuthenticate => failure(AuthenticationFailed),
        HipayPaymentStatus::CaptureRefused => failure(CaptureFailed),
        HipayPaymentStatus::Captured
        | HipayPaymentStatus::Collected
        | HipayPaymentStatus::PartiallyCollected
        | HipayPaymentStatus::Settled
        | HipayPaymentStatus::PartiallySettled => success(Charged),
        HipayPaymentStatus::PartiallyCaptured => success(PartialCharged),
        HipayPaymentStatus::Authorized
        | HipayPaymentStatus::CaptureRequested => success(Authorized),
        HipayPaymentStatus::AuthorizedAndPending
        | HipayPaymentStatus::AwaitingTerminal
        | HipayPaymentStatus::PendingPayment
        | HipayPaymentStatus::CardholderAuthenticated
        | HipayPaymentStatus::RiskAccepted
        | HipayPaymentStatus::AuthorizationCancellationRequested => non_terminal(Pending),
        HipayPaymentStatus::ChallengeRequested
        | HipayPaymentStatus::AuthenticationAttempted
        | HipayPaymentStatus::AuthenticationRequested => non_terminal(AuthenticationPending),
        HipayPaymentStatus::Created => non_terminal(Started),
        HipayPaymentStatus::Authenticated => non_terminal(AuthenticationSuccessful),
        HipayPaymentStatus::Cancelled => non_terminal(Voided),
    },
    runtime: {
        request: PaymentsAuthorizeData<T>,
        response: HipayAuthorizeResponse,
        source: |_, _, response, _| {
            Ok(response.status.clone())
        },
    },
}

// Tokenization Structures
#[derive(Debug, Serialize, Deserialize)]
pub struct HipayTokenRequest<T: PaymentMethodDataTypes> {
    pub card_number: domain_types::payment_method_data::RawCardNumber<T>,
    pub card_expiry_month: Secret<String>,
    pub card_expiry_year: Secret<String>,
    pub card_holder: Secret<String>,
    pub cvc: Secret<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        HipayRouterData<
            RouterDataV2<
                PaymentMethodToken,
                PaymentFlowData,
                PaymentMethodTokenizationData<T>,
                PaymentMethodTokenResponse,
            >,
            T,
        >,
    > for HipayTokenRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: HipayRouterData<
            RouterDataV2<
                PaymentMethodToken,
                PaymentFlowData,
                PaymentMethodTokenizationData<T>,
                PaymentMethodTokenResponse,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        match &item.router_data.request.payment_method_data {
            PaymentMethodData::Card(card_data) => Ok(Self {
                card_number: card_data.card_number.clone(),
                card_expiry_month: card_data.card_exp_month.clone(),
                card_expiry_year: card_data.card_exp_year.clone(),
                card_holder: item
                    .router_data
                    .resource_common_data
                    .get_optional_billing_full_name()
                    .unwrap_or(Secret::new("".to_string())),
                cvc: card_data.card_cvc.clone(),
            }),
            PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::Wallet(_)
            | PaymentMethodData::PayLater(_)
            | PaymentMethodData::BankRedirect(_)
            | PaymentMethodData::BankDebit(_)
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
            | PaymentMethodData::PaymentMethodToken(_)
            | PaymentMethodData::OpenBanking(_)
            | PaymentMethodData::NetworkToken(_)
            | PaymentMethodData::WalletProxy(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_) => {
                Err(IntegrationError::NotImplemented(
                    "Payment method not supported for tokenization".to_string(),
                    Default::default(),
                ))
                .change_context(IntegrationError::NotImplemented(
                    "Payment method".to_string(),
                    Default::default(),
                ))
            }
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct HipayTokenResponse {
    pub token: Secret<String>,
    pub request_id: String,
    pub brand: String,
    pub pan: Secret<String>,
    pub card_holder: Secret<String>,
    pub card_expiry_month: Secret<String>,
    pub card_expiry_year: Secret<String>,
    pub issuer: Option<String>,
    pub country: Option<common_enums::CountryAlpha2>,
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<HipayTokenResponse, Self>>
    for RouterDataV2<
        PaymentMethodToken,
        PaymentFlowData,
        PaymentMethodTokenizationData<T>,
        PaymentMethodTokenResponse,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<HipayTokenResponse, Self>) -> Result<Self, Self::Error> {
        use hyperswitch_masking::ExposeInterface;
        Ok(Self {
            response: Ok(PaymentMethodTokenResponse {
                token: item.response.token.expose(),
                connector_payment_method_id: None,
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}

// Capture Request Structure
#[derive(Debug, Serialize, Deserialize)]
pub struct HipayCaptureRequest {
    pub operation: HipayOperation,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<common_enums::Currency>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount: Option<StringMajorUnit>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        HipayRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for HipayCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: HipayRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        // Convert amount to StringMajorUnit (HiPay expects decimal format)
        let amount = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.capture_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;

        Ok(Self {
            operation: HipayOperation::Capture,
            currency: Some(item.router_data.request.currency),
            amount: Some(amount),
        })
    }
}

// Capture Response Implementation
// Uses HipayMaintenanceResponse<HipayPaymentStatus> with direct enum conversion
impl TryFrom<ResponseRouterData<HipayCaptureResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<HipayCaptureResponse, Self>) -> Result<Self, Self::Error> {
        // Convert HipayPaymentStatus enum directly to AttemptStatus using From trait
        let status = AttemptStatus::from(item.response.status.clone());

        // Check if status indicates failure
        let response = if status == AttemptStatus::Failure || status == AttemptStatus::CaptureFailed
        {
            Err(domain_types::router_data::ErrorResponse {
                code: "CAPTURE_FAILED".to_string(),
                message: item.response.message.clone(),
                reason: Some(item.response.message.clone()),
                status_code: item.http_code,
                attempt_status: None,
                connector_transaction_id: Some(item.response.transaction_reference.clone()),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        } else {
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(
                    item.response.transaction_reference.clone(),
                ),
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

// ========================================================================================
// GetFormData TRAIT IMPLEMENTATIONS
// ========================================================================================
// These implementations enable multipart/form-data request format for HiPay API

// GetFormData implementation for HipayTokenRequest
impl<T: PaymentMethodDataTypes + Serialize> GetFormData for HipayTokenRequest<T> {
    fn get_form_data(&self) -> MultipartData {
        build_form_from_struct(self).unwrap_or_else(|_| MultipartData::new())
    }
}

// GetFormData implementation for HipayPaymentsRequest
impl GetFormData for HipayPaymentsRequest {
    fn get_form_data(&self) -> MultipartData {
        build_form_from_struct(self).unwrap_or_else(|_| MultipartData::new())
    }
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: crate::connectors::hipay::Hipay<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Hipay),
    flow: Capture,
    source: HipayPaymentStatus,
    mapping: |_status| {
        HipayPaymentStatus::Blocked
        | HipayPaymentStatus::Denied
        | HipayPaymentStatus::Refused
        | HipayPaymentStatus::Expired
        | HipayPaymentStatus::ChargedBack
        | HipayPaymentStatus::SoftDeclined
        | HipayPaymentStatus::AcquirerNotFound
        | HipayPaymentStatus::AuthorizationRefused
        | HipayPaymentStatus::AuthenticationFailed
        | HipayPaymentStatus::UnableToAuthenticate
        | HipayPaymentStatus::CouldNotAuthenticate
        | HipayPaymentStatus::CaptureRefused
        | HipayPaymentStatus::Cancelled => failure(CaptureFailed),
        HipayPaymentStatus::Captured
        | HipayPaymentStatus::Collected
        | HipayPaymentStatus::PartiallyCollected
        | HipayPaymentStatus::Settled
        | HipayPaymentStatus::PartiallySettled => success(Charged),
        HipayPaymentStatus::PartiallyCaptured => success(PartialCharged),
        HipayPaymentStatus::AuthorizedAndPending
        | HipayPaymentStatus::AwaitingTerminal
        | HipayPaymentStatus::PendingPayment
        | HipayPaymentStatus::CardholderAuthenticated
        | HipayPaymentStatus::RiskAccepted
        | HipayPaymentStatus::ChallengeRequested
        | HipayPaymentStatus::AuthenticationAttempted
        | HipayPaymentStatus::AuthenticationRequested
        | HipayPaymentStatus::Authorized
        | HipayPaymentStatus::CaptureRequested
        | HipayPaymentStatus::AuthorizationCancellationRequested
        | HipayPaymentStatus::Created
        | HipayPaymentStatus::Authenticated => non_terminal(Pending),
    },
    runtime: {
        request: PaymentsCaptureData,
        response: HipayCaptureResponse,
        source: |_, _, response, _| {
            Ok(response.status.clone())
        },
    },
}

// GetFormData implementation for HipayCaptureRequest
impl GetFormData for HipayCaptureRequest {
    fn get_form_data(&self) -> MultipartData {
        build_form_from_struct(self).unwrap_or_else(|_| MultipartData::new())
    }
}
