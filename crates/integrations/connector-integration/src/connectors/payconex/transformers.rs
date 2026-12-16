use std::fmt::Debug;

use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    errors::CustomResult,
    types::StringMajorUnit,
};
use domain_types::{
    connector_flow::{Authorize, Capture, PSync, RSync, Refund, Void},
    connector_types::{
        PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData, PaymentsCaptureData,
        PaymentsResponseData, PaymentsSyncData, RefundFlowData, RefundSyncData, RefundsData,
        RefundsResponseData, ResponseId,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes, RawCardNumber},
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
};
use error_stack::{report, Report, ResultExt};
use hyperswitch_masking::Secret;
use serde::{Deserialize, Serialize};

use crate::{connectors::payconex::PayconexRouterData, types::ResponseRouterData};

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
pub use utils::*;
pub use void::*;

/// PayConex QSAPI `payment_type` — the source/nature of the transaction.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum PaymentType {
    Ecommerce,
    Installment,
    Recurring,
    Moto,
}

// Maps the UCS request to PayConex `payment_type`. MOTO has a real signal
// (`payment_channel` = mail / telephone order); a merchant-initiated payment
// (`off_session`) maps to RECURRING, which PayConex accepts without a stored
// credential. INSTALLMENT needs `installment_count` / `installment_number`, which
// UCS does not surface, so it is not inferred here.
fn map_payment_type(
    payment_channel: Option<&common_enums::PaymentChannel>,
    off_session: Option<bool>,
) -> PaymentType {
    match payment_channel {
        Some(common_enums::PaymentChannel::MailOrder)
        | Some(common_enums::PaymentChannel::TelephoneOrder) => PaymentType::Moto,
        _ => match off_session {
            Some(true) => PaymentType::Recurring,
            _ => PaymentType::Ecommerce,
        },
    }
}

// =============================================================================
// FLEXIBLE BOOLEAN — PayConex returns "1"/"0"/true/false/null for booleans
// =============================================================================
fn de_flexible_bool<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize as _;
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum FlexibleBool {
        Bool(bool),
        Int(i64),
        Str(String),
    }
    let value = Option::<FlexibleBool>::deserialize(deserializer)?;
    Ok(match value {
        Some(FlexibleBool::Bool(b)) => b,
        Some(FlexibleBool::Int(i)) => i != 0,
        Some(FlexibleBool::Str(s)) => {
            let s = s.trim().to_ascii_lowercase();
            s == "1" || s == "true" || s == "y" || s == "yes"
        }
        None => false,
    })
}

// =============================================================================
// AUTHORIZE / SALE REQUEST
// =============================================================================
#[derive(Debug, Serialize)]
pub struct PayconexPaymentsRequest<T: PaymentMethodDataTypes + Serialize + Debug> {
    pub account_id: Secret<String>,
    pub api_accesskey: Secret<String>,
    pub tender_type: TenderType,
    pub transaction_type: TransactionType,
    pub payment_type: PaymentType,
    pub transaction_amount: StringMajorUnit,
    pub card_number: RawCardNumber<T>,
    pub card_expiration: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_verification: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_name: Option<Secret<String>>,
    pub custom_id: String,
    pub response_format: ResponseFormat,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PayconexRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PayconexPaymentsRequest<T>
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: PayconexRouterData<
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
        let request = &router_data.request;
        let auth = PayconexAuthType::try_from(&router_data.connector_config)?;

        if router_data.resource_common_data.is_three_ds() {
            return Err(report!(IntegrationError::NotSupported {
                message: "3DS card payments".to_string(),
                connector: "Payconex",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Route 3DS card payments to a 3DS-capable connector; PayConex \
                         supports no-3DS card payments only."
                            .to_string(),
                    ),
                    additional_context: Some(
                        "Authorize received a card flagged for 3DS authentication, which PayConex \
                         QSAPI does not support."
                            .to_string(),
                    ),
                    ..Default::default()
                },
            }));
        }

        // Manual / scheduled capture maps to an AUTHORIZATION hold; everything else
        // (auto-capture) is a SALE. Mirrors `PaymentsAuthorizeData::is_auto_capture`.
        let transaction_type = match request.capture_method {
            Some(common_enums::CaptureMethod::Manual)
            | Some(common_enums::CaptureMethod::ManualMultiple)
            | Some(common_enums::CaptureMethod::Scheduled) => TransactionType::Authorization,
            _ => TransactionType::Sale,
        };

        let payment_type = map_payment_type(request.payment_channel.as_ref(), request.off_session);

        let transaction_amount = item
            .connector
            .amount_converter
            .convert(&request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;

        match request.payment_method_data.clone() {
            PaymentMethodData::Card(card) => Ok(Self {
                account_id: auth.account_id,
                api_accesskey: auth.api_accesskey,
                tender_type: TenderType::Card,
                transaction_type,
                payment_type,
                transaction_amount,
                card_number: card.card_number.clone(),
                card_expiration: card
                    .get_card_expiry_month_year_2_digit_with_delimiter("".to_string())?,
                card_verification: Some(card.card_cvc.clone()),
                first_name: card.card_holder_name.clone(),
                last_name: None,
                custom_id: router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
                response_format: ResponseFormat::Json,
            }),
            _ => Err(report!(IntegrationError::NotImplemented(
                "Payment method".to_string(),
                IntegrationErrorContext {
                    suggested_action: Some(
                        "Use a card payment method; PayConex currently supports card \
                         payments only."
                            .to_string(),
                    ),
                    additional_context: Some(
                        "Received a non-card payment method for the PayConex Authorize flow."
                            .to_string(),
                    ),
                    ..Default::default()
                },
            ))),
        }
    }
}

// =============================================================================
// CAPTURE REQUEST
// =============================================================================
#[derive(Debug, Serialize)]
pub struct PayconexCaptureRequest {
    pub account_id: Secret<String>,
    pub api_accesskey: Secret<String>,
    pub tender_type: TenderType,
    pub transaction_type: TransactionType,
    pub token_id: String,
    pub transaction_amount: StringMajorUnit,
    pub response_format: ResponseFormat,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PayconexRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for PayconexCaptureRequest
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: PayconexRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = PayconexAuthType::try_from(&router_data.connector_config)?;
        let transaction_amount = item
            .connector
            .amount_converter
            .convert(&router_data.request.capture_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;
        Ok(Self {
            account_id: auth.account_id,
            api_accesskey: auth.api_accesskey,
            tender_type: TenderType::Card,
            transaction_type: TransactionType::Capture,
            token_id: router_data.request.get_connector_transaction_id()?,
            transaction_amount,
            response_format: ResponseFormat::Json,
        })
    }
}

// =============================================================================
// RESPONSES
// =============================================================================
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PayconexErrorResponse {
    #[serde(default, deserialize_with = "de_flexible_bool")]
    pub error: bool,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub authorization_message: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PayconexPaymentsResponse {
    pub transaction_id: Option<String>,
    #[serde(default, deserialize_with = "de_flexible_bool")]
    pub transaction_approved: bool,
    pub authorization_message: Option<String>,
    pub error_code: Option<serde_json::Value>,
    pub error_message: Option<String>,
}

impl PayconexPaymentsResponse {
    fn is_approved(&self) -> bool {
        self.transaction_approved
    }

    fn get_transaction_id(&self, http_code: u16) -> CustomResult<String, ConnectorError> {
        self.transaction_id.clone().ok_or_else(|| {
            report!(ConnectorError::response_handling_failed_with_context(
                http_code,
                Some("missing transaction_id in PayConex response".to_string()),
            ))
        })
    }
}

// ---- Authorize response ----
impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<PayconexPaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PayconexPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let is_auto_capture = item.router_data.request.is_auto_capture();
        let status = map_payment_status(true, item.response.is_approved(), is_auto_capture);
        let response = match status {
            common_enums::AttemptStatus::Failure => Err(ErrorResponse {
                code: error_code_string(&item.response.error_code),
                message: error_message_string(
                    &item.response.error_message,
                    &item.response.authorization_message,
                ),
                reason: item.response.authorization_message.clone(),
                status_code: item.http_code,
                attempt_status: None,
                connector_transaction_id: item.response.transaction_id.clone(),
                network_advice_code: None,
                network_decline_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            }),
            _ => Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(
                    item.response.get_transaction_id(item.http_code)?,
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
            }),
        };
        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            response,
            ..item.router_data
        })
    }
}

// ---- Capture response ----
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PayconexCaptureResponse {
    pub transaction_id: Option<String>,
    #[serde(default, deserialize_with = "de_flexible_bool")]
    pub transaction_approved: bool,
    pub authorization_message: Option<String>,
    pub error_code: Option<serde_json::Value>,
    pub error_message: Option<String>,
}

impl PayconexCaptureResponse {
    fn is_approved(&self) -> bool {
        self.transaction_approved
    }
    fn get_transaction_id(&self, http_code: u16) -> CustomResult<String, ConnectorError> {
        self.transaction_id.clone().ok_or_else(|| {
            report!(ConnectorError::response_handling_failed_with_context(
                http_code,
                Some("missing transaction_id in PayConex capture response".to_string()),
            ))
        })
    }
}

impl TryFrom<ResponseRouterData<PayconexCaptureResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PayconexCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        if item.response.is_approved() {
            let transaction_id = item.response.get_transaction_id(item.http_code)?;
            Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: common_enums::AttemptStatus::Charged,
                    ..item.router_data.resource_common_data
                },
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(transaction_id),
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
                ..item.router_data
            })
        } else {
            Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: common_enums::AttemptStatus::CaptureFailed,
                    ..item.router_data.resource_common_data
                },
                response: Err(ErrorResponse {
                    code: error_code_string(&item.response.error_code),
                    message: error_message_string(
                        &item.response.error_message,
                        &item.response.authorization_message,
                    ),
                    reason: item.response.authorization_message.clone(),
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: None,
                    network_advice_code: None,
                    network_decline_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..item.router_data
            })
        }
    }
}
