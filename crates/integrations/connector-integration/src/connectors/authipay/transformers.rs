use std::collections::HashMap;

use crate::types::ResponseRouterData;
use base64::{engine::general_purpose, Engine};
use common_enums::AttemptStatus;
use common_utils::{
    crypto::{self, SignMessage},
    types::{AmountConvertor, FloatMajorUnit, FloatMajorUnitForConnector},
};
use domain_types::{
    connector_flow::{Authorize, Capture, PSync, RSync, Refund, Void, VoidPC},
    connector_types::{
        PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData, PaymentsCancelPostCaptureData,
        PaymentsCaptureData, PaymentsResponseData, PaymentsSyncData, RefundFlowData,
        RefundSyncData, RefundsData, RefundsResponseData, ResponseId,
    },
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes, RawCardNumber},
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};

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
pub(super) use utils::*;
pub use void::*;

// ===== ERROR RESPONSE STRUCTURES =====

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthipayErrorResponse {
    pub code: Option<String>,
    pub message: Option<String>,
    pub details: Option<Vec<ErrorDetail>>,
    pub api_trace_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorDetail {
    pub field: Option<String>,
    pub message: Option<String>,
}

impl Default for AuthipayErrorResponse {
    fn default() -> Self {
        Self {
            code: Some("UNKNOWN_ERROR".to_string()),
            message: Some("Unknown error occurred".to_string()),
            details: None,
            api_trace_id: None,
        }
    }
}

// ===== REQUEST STRUCTURES =====

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthipayPaymentsRequest<T: PaymentMethodDataTypes> {
    pub request_type: AuthipayRequestType,
    pub merchant_transaction_id: String,
    pub transaction_amount: TransactionAmount,
    pub order: OrderDetails,
    pub payment_method: PaymentMethod<T>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderDetails {
    pub order_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentMethod<T: PaymentMethodDataTypes> {
    pub payment_card: PaymentCard<T>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentCard<T: PaymentMethodDataTypes> {
    pub number: RawCardNumber<T>,
    pub expiry_date: ExpiryDate,
    pub security_code: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holder: Option<Secret<String>>,
}

// ===== REQUEST TRANSFORMATION =====

impl<T: PaymentMethodDataTypes>
    TryFrom<
        &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
    > for AuthipayPaymentsRequest<T>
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
        // Use FloatMajorUnitForConnector to properly convert minor to major unit
        let converter = FloatMajorUnitForConnector;
        let amount_major = converter.convert(&item.request.money).change_context(
            IntegrationError::RequestEncodingFailed {
                context: Default::default(),
            },
        )?;

        let transaction_amount = TransactionAmount {
            total: amount_major,
            currency: item.request.currency,
        };

        // Extract payment method data
        let payment_method = match &item.request.payment_method_data {
            PaymentMethodData::Card(card_data) => {
                // Use utility function to get year in YY format (2 digits)
                let year_yy = card_data.get_card_expiry_year_2_digit()?;

                let payment_card = PaymentCard {
                    number: card_data.card_number.clone(),
                    expiry_date: ExpiryDate {
                        month: Secret::new(card_data.card_exp_month.peek().clone()),
                        year: year_yy,
                    },
                    security_code: Some(card_data.card_cvc.clone()),
                    holder: item.request.customer_name.clone().map(Secret::new),
                };
                PaymentMethod { payment_card }
            }
            _ => {
                return Err(error_stack::report!(IntegrationError::NotImplemented(
                    "Only card payments are supported".to_string(),
                    Default::default()
                )))
            }
        };

        // Determine transaction type based on capture_method
        let is_manual_capture = item
            .request
            .capture_method
            .map(|cm| matches!(cm, common_enums::CaptureMethod::Manual))
            .unwrap_or(false);

        // Generate unique merchant transaction ID using connector request reference ID
        let merchant_transaction_id = item
            .resource_common_data
            .connector_request_reference_id
            .clone();

        // Create order details with same ID
        let order = OrderDetails {
            order_id: merchant_transaction_id.clone(),
        };

        if is_manual_capture {
            Ok(Self {
                request_type: AuthipayRequestType::PaymentCardPreAuthTransaction,
                merchant_transaction_id,
                transaction_amount,
                order,
                payment_method,
            })
        } else {
            Ok(Self {
                request_type: AuthipayRequestType::PaymentCardSaleTransaction,
                merchant_transaction_id,
                transaction_amount,
                order,
                payment_method,
            })
        }
    }
}

// ===== CAPTURE REQUEST STRUCTURE =====

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthipayCaptureRequest {
    pub request_type: AuthipayRequestType,
    pub transaction_amount: TransactionAmount,
}

// ===== CAPTURE REQUEST TRANSFORMATION =====

impl TryFrom<&RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>>
    for AuthipayCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
    ) -> Result<Self, Self::Error> {
        // Validate connector_transaction_id is present
        // The get_connector_transaction_id() method will validate this in get_url()
        // No validation needed here

        // Convert amount to FloatMajorUnit format
        let converter = FloatMajorUnitForConnector;
        let amount_major = converter
            .convert(&item.request.capture_money)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: Default::default(),
            })?;

        let transaction_amount = TransactionAmount {
            total: amount_major,
            currency: item.request.currency,
        };

        Ok(Self {
            request_type: AuthipayRequestType::PostAuthTransaction,
            transaction_amount,
        })
    }
}

// ===== RESPONSE TRANSFORMATION =====

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<AuthipayPaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<AuthipayPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // Map transaction status using status/result, state, AND transaction type
        // CRITICAL: This validates BOTH status fields and transaction state
        let status = map_status(
            item.response.transaction_status.clone(),
            item.response.transaction_result.clone(),
            item.response.transaction_state.clone(),
            item.response.transaction_type.clone(),
        );

        // Extract connector metadata from payment token using helper function
        let connector_metadata = extract_connector_metadata(item.response.payment_token.as_ref());

        // Extract network-specific fields from processor object using helper function

        let (network_txn_id, _network_decline_code, _network_error_message) =
            extract_network_fields(item.response.processor.as_ref());

        // Authipay signals decline via transactionStatus/transactionResult/transactionState.
        // Surface declined payments as Err(ErrorResponse) so harness assertions on
        // error.must_exist and error.connector_details.message work correctly.
        let is_failure = matches!(
            status,
            AttemptStatus::Failure | AttemptStatus::AuthorizationFailed
        );
        let response = if is_failure {
            let decline_message = item
                .response
                .error_message
                .clone()
                .or_else(|| {
                    item.response
                        .processor
                        .as_ref()
                        .and_then(|p| p.response_message.clone())
                })
                .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string());
            Err(ErrorResponse {
                code: item
                    .response
                    .processor
                    .as_ref()
                    .and_then(|p| p.association_response_code.clone())
                    .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string()),
                message: decline_message.clone(),
                reason: Some(decline_message),
                status_code: item.http_code,
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: Some(item.response.ipg_transaction_id.clone()),
                network_advice_code: None,
                network_decline_code: _network_decline_code,
                network_error_message: _network_error_message,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        } else {
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(
                    item.response.ipg_transaction_id.clone(),
                ),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata,
                network_txn_id: network_txn_id.or(item.response.api_trace_id.clone()),
                network_txn_link_id: None,
                connector_response_reference_id: item.response.client_request_id.clone(),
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

// ===== CAPTURE RESPONSE TRANSFORMATION =====
// Reuses AuthipayPaymentsResponse structure from authorize flow
// Capture returns the same response format as the original transaction

impl TryFrom<ResponseRouterData<AuthipayPaymentsResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<AuthipayPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // Map transaction status using status/result, state, AND transaction type
        // CRITICAL: This validates BOTH status fields and transaction state
        // For successful capture: transactionType=POSTAUTH, transactionResult=APPROVED, transactionState=CAPTURED
        let status = map_status(
            item.response.transaction_status.clone(),
            item.response.transaction_result.clone(),
            item.response.transaction_state.clone(),
            item.response.transaction_type.clone(),
        );

        // Extract connector metadata from payment token using helper function
        let connector_metadata = extract_connector_metadata(item.response.payment_token.as_ref());

        // Extract network-specific fields from processor object using helper function
        let (network_txn_id, _network_decline_code, _network_error_message) =
            extract_network_fields(item.response.processor.as_ref());

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(
                    item.response.ipg_transaction_id.clone(),
                ),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata,
                network_txn_id: network_txn_id.or(item.response.api_trace_id.clone()),
                network_txn_link_id: None,
                connector_response_reference_id: item.response.client_request_id.clone(),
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

// ===== REFUND RESPONSE TRANSFORMATION =====
// Reuses AuthipayPaymentsResponse structure from payment flows
// Refunds return the same response format as primary transactions

use common_enums::RefundStatus;

// ===== VOIDPC REQUEST STRUCTURE =====
// VoidPostCapture (Reverse) — cancels a captured (PostAuth) transaction before settlement
// Uses requestType: VoidTransaction (distinct from Void which uses VoidPreAuthTransactions)
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthipayVoidPCRequest {
    pub request_type: AuthipayRequestType,
    /// Amount to void; optional on VoidTransaction.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transaction_amount: Option<TransactionAmount>,
}

// ===== VOIDPC REQUEST TRANSFORMATION =====

impl
    TryFrom<
        &RouterDataV2<VoidPC, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>,
    > for AuthipayVoidPCRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<
            VoidPC,
            PaymentFlowData,
            PaymentsCancelPostCaptureData,
            PaymentsResponseData,
        >,
    ) -> Result<Self, Self::Error> {
        // VoidTransaction voids the full original amount unless transactionAmount is sent.
        let transaction_amount = item
            .request
            .money
            .as_ref()
            .map(|amount| {
                FloatMajorUnitForConnector
                    .convert(amount)
                    .change_context(IntegrationError::RequestEncodingFailed {
                        context: Default::default(),
                    })
                    .map(|total| TransactionAmount {
                        total,
                        currency: amount.currency(),
                    })
            })
            .transpose()?;
        Ok(Self {
            request_type: AuthipayRequestType::VoidTransaction,
            transaction_amount,
        })
    }
}

// ===== VOIDPC RESPONSE TRANSFORMATION =====

fn map_void_pc_status(
    transaction_type: AuthipayTransactionType,
    transaction_status: Option<AuthipayPaymentStatus>,
    transaction_result: Option<AuthipayPaymentResult>,
    transaction_state: Option<AuthipayTransactionState>,
) -> common_enums::PostCaptureVoidStatus {
    if transaction_type != AuthipayTransactionType::Void {
        return common_enums::PostCaptureVoidStatus::Failed;
    }

    if let Some(state) = transaction_state {
        match state {
            AuthipayTransactionState::Voided => {
                return common_enums::PostCaptureVoidStatus::Succeeded;
            }
            AuthipayTransactionState::Declined => {
                return common_enums::PostCaptureVoidStatus::Failed;
            }
            AuthipayTransactionState::Pending | AuthipayTransactionState::Waiting => {
                return common_enums::PostCaptureVoidStatus::Pending;
            }
            _ => {}
        }
    }

    if let Some(result) = transaction_result {
        return match result {
            AuthipayPaymentResult::Approved => common_enums::PostCaptureVoidStatus::Succeeded,
            AuthipayPaymentResult::Waiting | AuthipayPaymentResult::Partial => {
                common_enums::PostCaptureVoidStatus::Pending
            }
            AuthipayPaymentResult::Declined
            | AuthipayPaymentResult::Failed
            | AuthipayPaymentResult::Fraud => common_enums::PostCaptureVoidStatus::Failed,
        };
    }

    if let Some(status) = transaction_status {
        return match status {
            AuthipayPaymentStatus::Approved => common_enums::PostCaptureVoidStatus::Succeeded,
            AuthipayPaymentStatus::Waiting | AuthipayPaymentStatus::Partial => {
                common_enums::PostCaptureVoidStatus::Pending
            }
            AuthipayPaymentStatus::ValidationFailed
            | AuthipayPaymentStatus::ProcessingFailed
            | AuthipayPaymentStatus::Declined => common_enums::PostCaptureVoidStatus::Failed,
        };
    }

    common_enums::PostCaptureVoidStatus::Pending
}

impl TryFrom<ResponseRouterData<AuthipayPaymentsResponse, Self>>
    for RouterDataV2<VoidPC, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<AuthipayPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let post_capture_void_status = map_void_pc_status(
            item.response.transaction_type.clone(),
            item.response.transaction_status.clone(),
            item.response.transaction_result.clone(),
            item.response.transaction_state.clone(),
        );

        let response = if post_capture_void_status.is_post_capture_void_failure() {
            let message = item.response.error_message.clone();
            let code = item
                .response
                .processor
                .as_ref()
                .and_then(|p| p.response_message.clone())
                .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string());

            Err(ErrorResponse {
                code,
                message: message
                    .clone()
                    .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string()),
                reason: message,
                status_code: item.http_code,
                attempt_status: None,
                connector_transaction_id: Some(item.response.ipg_transaction_id.clone()),
                network_advice_code: None,
                network_decline_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        } else {
            Ok(PaymentsResponseData::PostCaptureVoidResponse {
                post_capture_void_status,
                connector_reference_id: Some(item.response.ipg_transaction_id.clone()),
                status_code: item.http_code,
            })
        };

        Ok(Self {
            response,
            ..item.router_data
        })
    }
}

// ===== TYPE ALIASES FOR MACRO COMPATIBILITY =====
// Each flow needs its own response type for the macro system
// Even though they all use the same underlying AuthipayPaymentsResponse struct
pub type AuthipayAuthorizeResponse = AuthipayPaymentsResponse;
pub type AuthipayVoidPCResponse = AuthipayPaymentsResponse;
pub type AuthipayCaptureResponse = AuthipayPaymentsResponse;

// ===== TRYFROM IMPLEMENTATIONS FOR MACRO COMPATIBILITY =====
// These delegate to the existing TryFrom<&RouterDataV2> implementations

use crate::connectors::authipay::AuthipayRouterData;
use domain_types::errors::{ConnectorError, IntegrationError};

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        AuthipayRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for AuthipayPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: AuthipayRouterData<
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

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        AuthipayRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for AuthipayCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: AuthipayRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::try_from(&item.router_data)
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        AuthipayRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for AuthipayVoidPCRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: AuthipayRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::try_from(&item.router_data)
    }
}
