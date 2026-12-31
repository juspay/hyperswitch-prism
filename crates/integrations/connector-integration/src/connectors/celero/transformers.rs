use super::Celero;
use crate::types::ResponseRouterData;
use common_enums::{AttemptStatus, RefundStatus};
use common_utils::{pii::Email, MinorUnit};
use domain_types::errors::ConnectorError;
use domain_types::{
    connector_flow::{Authorize, Capture, PSync, RSync, Refund, Void},
    connector_types::{
        PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData, PaymentsCaptureData,
        PaymentsResponseData, PaymentsSyncData, RefundFlowData, RefundSyncData, RefundsData,
        RefundsResponseData, ResponseId,
    },
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes, RawCardNumber},
    router_data::{ConnectorSpecificConfig, ErrorResponse},
    router_data_v2::RouterDataV2,
};
use domain_types::{errors::IntegrationError, router_data::FlowStatus};
use hyperswitch_masking::{ExposeInterface, Secret};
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
pub struct CeleroAuthType {
    pub api_key: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for CeleroAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Celero { api_key, .. } => Ok(Self {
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

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct CeleroPaymentsRequest<T: PaymentMethodDataTypes> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<String>,
    #[serde(rename = "type")]
    pub transaction_type: TransactionType,
    pub amount: MinorUnit,
    pub currency: common_enums::Currency,
    pub order_id: String,
    pub payment_method: CeleroPaymentMethod<T>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum CeleroPaymentMethod<T: PaymentMethodDataTypes> {
    Card { card: CeleroCard<T> },
    Ach { ach: CeleroAch },
}

#[derive(Debug, Serialize)]
pub struct CeleroCard<T: PaymentMethodDataTypes> {
    pub number: RawCardNumber<T>,
    pub expiration_date: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cvc: Option<Secret<String>>,
}

#[derive(Debug, Serialize)]
pub struct CeleroAch {
    pub routing_number: Secret<String>,
    pub account_number: Secret<String>,
    pub sec_code: String,
    pub account_type: String,
}

#[derive(Debug, Serialize)]
pub struct CeleroBillingAddress {
    pub first_name: Option<Secret<String>>,
    pub last_name: Option<Secret<String>>,
    pub address_line_1: Option<Secret<String>>,
    pub address_line_2: Option<Secret<String>>,
    pub city: Option<String>,
    pub state: Option<Secret<String>>,
    pub postal_code: Option<Secret<String>>,
    pub country: Option<common_enums::CountryAlpha2>,
    pub phone: Option<Secret<String>>,
    pub email: Option<Email>,
}

// Bridge implementation for macro compatibility (CeleroRouterData is created by the macro in celero.rs)
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::CeleroRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for CeleroPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::CeleroRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::try_from(&item.router_data)
    }
}

// Owned implementation for efficiency
impl<T: PaymentMethodDataTypes>
    TryFrom<
        RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
    > for CeleroPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: RouterDataV2<
            Authorize,
            PaymentFlowData,
            PaymentsAuthorizeData<T>,
            PaymentsResponseData,
        >,
    ) -> Result<Self, Self::Error> {
        Self::try_from(&item)
    }
}

// Reference implementation for efficiency
impl<T: PaymentMethodDataTypes>
    TryFrom<
        &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
    > for CeleroPaymentsRequest<T>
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
        let payment_method = match &item.request.payment_method_data {
            PaymentMethodData::Card(card_data) => CeleroPaymentMethod::Card {
                card: CeleroCard {
                    number: card_data.card_number.clone(),
                    expiration_date: Secret::new(format!(
                        "{}/{}",
                        card_data.card_exp_month.clone().expose(),
                        card_data.card_exp_year.clone().expose()
                    )),
                    cvc: Some(card_data.card_cvc.clone()),
                },
            },
            PaymentMethodData::BankDebit(_bank_debit_data) => {
                return Err(IntegrationError::NotImplemented(
                    "ACH payments not yet implemented".to_string(),
                    Default::default(),
                )
                .into())
            }
            _ => {
                return Err(IntegrationError::NotImplemented(
                    "Payment method not supported".to_string(),
                    Default::default(),
                )
                .into())
            }
        };

        let is_auto_capture = item.request.is_auto_capture();

        // Validate reference ID is not empty
        let reference_id = &item.resource_common_data.connector_request_reference_id;
        if reference_id.is_empty() {
            return Err(IntegrationError::MissingRequiredField {
                field_name: "connector_request_reference_id",
                context: Default::default(),
            }
            .into());
        }

        Ok(Self {
            idempotency_key: Some(format!("{reference_id}_idempotency")),
            transaction_type: if is_auto_capture {
                TransactionType::Sale
            } else {
                TransactionType::Authorize
            },
            amount: item.request.money.amount(),
            currency: item.request.currency,
            order_id: reference_id.clone(),
            payment_method,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum CeleroPaymentMethodResponse {
    Card(CeleroCardResponse),
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde_with::skip_serializing_none]
pub struct CeleroTransactionResponseData {
    pub id: String,
    #[serde(rename = "type")]
    pub transaction_type: TransactionType,
    pub amount: i64,
    pub currency: String,
    pub response: CeleroPaymentMethodResponse,
    pub billing_address: Option<CeleroBillingAddressResponse>,
    pub shipping_address: Option<CeleroBillingAddressResponse>,
    // Additional fields from the sample response
    pub status: Option<String>,
    pub response_code: Option<i32>,
    pub customer_id: Option<String>,
    pub payment_method_id: Option<String>,
}

// Matches Hyperswitch CeleroPaymentsResponse structure
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct CeleroPaymentsResponse {
    pub status: CeleroResponseStatus,
    pub msg: String,
    pub data: Option<CeleroTransactionResponseData>,
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Celero<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Celero),
    flow: Authorize,
    source: CeleroTransactionStatus,
    mapping: |_status| {
        CeleroTransactionStatus::Settled => success(Charged),
        CeleroTransactionStatus::Declined => failure(Failure),
        CeleroTransactionStatus::Approved => success(Authorized),
        CeleroTransactionStatus::Error => failure(Failure),
        CeleroTransactionStatus::Pending => non_terminal(Pending),
        CeleroTransactionStatus::PendingSettlement => non_terminal(Pending),
        CeleroTransactionStatus::Voided => non_terminal(Voided),
        CeleroTransactionStatus::Reversed => non_terminal(Voided),
    },
    runtime: {
        request: PaymentsAuthorizeData<T>,
        response: CeleroPaymentsResponse,
        source: |_resource_common_data, _request, response, _http_status_code| { Ok(match response.status {
            CeleroResponseStatus::Success => response.data.as_ref().map_or(
                CeleroTransactionStatus::Error,
                |data| match data.response {
                    CeleroPaymentMethodResponse::Card(ref card) => card.status,
                },
            ),
            CeleroResponseStatus::Error => CeleroTransactionStatus::Error,
        }) },
    },
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<CeleroPaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<CeleroPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        match item.response.status {
            CeleroResponseStatus::Success => {
                if let Some(data) = item.response.data {
                    let CeleroPaymentMethodResponse::Card(response) = &data.response;
                    // Check if transaction itself failed despite successful API call
                    match response.status {
                        CeleroTransactionStatus::Declined | CeleroTransactionStatus::Error => {
                            // Transaction failed - create error response with transaction details
                            let error_details = CeleroErrorDetails::from_transaction_response(
                                response,
                                item.response.msg,
                            );

                            Ok(Self {
                                response: Err(ErrorResponse {
                                    code: error_details
                                        .error_code
                                        .unwrap_or_else(|| "TRANSACTION_FAILED".to_string()),
                                    message: error_details.error_message,
                                    reason: error_details.decline_reason,
                                    status_code: item.http_code,
                                    attempt_status: None,
                                    connector_transaction_id: Some(data.id),
                                    network_decline_code: None,
                                    network_advice_code: None,
                                    network_error_message: None,
                                    typed_connector_response: None,
                                    raw_connector_response: None,
                                    raw_connector_request: None,
                                    typed_connector_request: None,
                                }),
                                resource_common_data: PaymentFlowData {
                                    status: AttemptStatus::Failure,
                                    ..item.router_data.resource_common_data
                                },
                                ..item.router_data
                            })
                        }
                        _ => {
                            let final_status: AttemptStatus = response.status.into();
                            Ok(Self {
                                response: Ok(PaymentsResponseData::TransactionResponse {
                                    resource_id: ResponseId::ConnectorTransactionId(
                                        data.id.clone(),
                                    ),
                                    redirection_data: None,
                                    mandate_reference: None, // Mandates not yet implemented in UCS
                                    connector_metadata: None,
                                    network_txn_id: None,
                                    network_txn_link_id: None,
                                    connector_response_reference_id: response.auth_code.clone(),
                                    incremental_authorization_allowed: None,
                                    status_code: item.http_code,
                                    splits: None,
                                    payment_account_reference: None,
                                }),
                                resource_common_data: PaymentFlowData {
                                    status: final_status,
                                    ..item.router_data.resource_common_data
                                },
                                ..item.router_data
                            })
                        }
                    }
                } else {
                    // No transaction data in successful response
                    Ok(Self {
                        response: Err(ErrorResponse {
                            code: "MISSING_DATA".to_string(),
                            message: "No transaction data in response".to_string(),
                            reason: Some(item.response.msg),
                            status_code: item.http_code,
                            attempt_status: None,
                            connector_transaction_id: None,
                            network_decline_code: None,
                            network_advice_code: None,
                            network_error_message: None,
                            typed_connector_response: None,
                            raw_connector_response: None,
                            raw_connector_request: None,
                            typed_connector_request: None,
                        }),
                        resource_common_data: PaymentFlowData {
                            status: AttemptStatus::Failure,
                            ..item.router_data.resource_common_data
                        },
                        ..item.router_data
                    })
                }
            }
            CeleroResponseStatus::Error => {
                // Top-level API error
                let error_details =
                    CeleroErrorDetails::from_top_level_error(item.response.msg.clone());

                // Extract transaction ID from the top-level data if available
                let connector_transaction_id =
                    item.response.data.as_ref().map(|data| data.id.clone());

                Ok(Self {
                    response: Err(ErrorResponse {
                        code: error_details
                            .error_code
                            .unwrap_or_else(|| "API_ERROR".to_string()),
                        message: error_details.error_message,
                        reason: error_details.decline_reason,
                        status_code: item.http_code,
                        attempt_status: None,
                        connector_transaction_id,
                        network_decline_code: None,
                        network_advice_code: None,
                        network_error_message: None,
                        typed_connector_response: None,
                        raw_connector_response: None,
                        raw_connector_request: None,
                        typed_connector_request: None,
                    }),
                    resource_common_data: PaymentFlowData {
                        status: AttemptStatus::Failure,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                })
            }
        }
    }
}

// ===== CAPTURE STRUCTURES =====

// Capture request structure based on Celero API spec for POST /api/transaction/{id}/capture
#[derive(Debug, Serialize)]
pub struct CeleroCaptureRequest {
    /// Total amount to capture, in cents
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount: Option<MinorUnit>,
    /// Tax amount to capture, in cents
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tax_amount: Option<MinorUnit>,
    /// Shipping amount to capture, in cents
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shipping_amount: Option<MinorUnit>,
    /// Is the transaction tax exempt
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tax_exempt: Option<bool>,
    /// Alphanumeric order identifier (max 17 characters)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order_id: Option<String>,
    /// Alphanumeric PO number (max 17 characters)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub po_number: Option<String>,
    /// IPV4 or IPV6 address
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ip_address: Option<Secret<String>>,
}

// Capture response structure (uses same format as payment response)
#[derive(Debug, Deserialize, Serialize)]
pub struct CeleroCaptureResponse {
    pub status: CeleroResponseStatus,
    pub msg: String,
    pub data: Option<serde_json::Value>, // Celero capture returns null data on success
}

// ===== CAPTURE TRANSFORMATIONS =====

// Owned implementation for macro compatibility
impl TryFrom<RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>>
    for CeleroCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
    ) -> Result<Self, Self::Error> {
        Self::try_from(&item)
    }
}

// Reference implementation for efficiency
impl TryFrom<&RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>>
    for CeleroCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            amount: Some(item.request.capture_money.amount()),
            tax_amount: None,      // Not available in PaymentsCaptureData
            shipping_amount: None, // Not available in PaymentsCaptureData
            tax_exempt: None,      // Not available in PaymentsCaptureData
            order_id: None,        // Not available in PaymentsCaptureData
            po_number: None,       // Not available in PaymentsCaptureData
            ip_address: None,      // Not available in PaymentsCaptureData
        })
    }
}

// Response transformation for Capture

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Celero<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Celero),
    flow: Capture,
    source: CeleroResponseStatus,
    mapping: |_status| {
        CeleroResponseStatus::Success => success(Charged),
        CeleroResponseStatus::Error => failure(Failure),
    },
    runtime: {
        request: PaymentsCaptureData,
        response: CeleroCaptureResponse,
        source: |_resource_common_data, _request, response, _http_status_code| { Ok(response.status.clone()) },
    },
}

impl TryFrom<ResponseRouterData<CeleroCaptureResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<CeleroCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        let router_data = &item.router_data;

        // Check if response status indicates success
        let status = match response.status {
            CeleroResponseStatus::Success => AttemptStatus::Charged,
            CeleroResponseStatus::Error => AttemptStatus::Failure,
        };

        // Extract connector transaction ID from the request (should be available)
        let connector_transaction_id = match &router_data.request.connector_transaction_id {
            ResponseId::ConnectorTransactionId(id) => id.clone(),
            ResponseId::NoResponseId => "unknown".to_string(),
            _ => "unknown".to_string(),
        };

        if response.status != CeleroResponseStatus::Success {
            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::Failure,
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    code: "CAPTURE_ERROR".to_string(),
                    message: response.msg.clone(),
                    reason: Some(format!(
                        "Capture request failed with status: {:?}",
                        response.status
                    )),
                    status_code: item.http_code,
                    attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                    connector_transaction_id: Some(connector_transaction_id.clone()),
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..router_data.clone()
            });
        }

        // Build success response
        let payments_response_data = PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(connector_transaction_id),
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
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data.clone()
            },
            response: Ok(payments_response_data),
            ..router_data.clone()
        })
    }
}

// Additional bridge implementations for macro compatibility

// Capture bridge
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::CeleroRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for CeleroCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::CeleroRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::try_from(&item.router_data)
    }
}
