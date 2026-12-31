use common_enums::{self, AttemptStatus, CountryAlpha2, RefundStatus};
use common_utils::{consts, pii, types::MinorUnit};
use domain_types::{
    connector_flow::{Authorize, RSync, Refund, RepeatPayment},
    connector_types::{
        EventType, MandateReference, PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData,
        PaymentsSyncData, RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData,
        RepeatPaymentData, ResponseId,
    },
    errors,
    payment_address::AddressDetails,
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes, RawCardNumber},
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    utils::is_payment_failure,
};
use hyperswitch_masking::Secret;
use serde::{Deserialize, Serialize};
use strum::Display;

use crate::{
    connectors::givepayments::{Givepayments, GivepaymentsRouterData},
    types::ResponseRouterData,
    utils,
};

mod common;
mod psync;
mod refund;
mod rsync;
mod webhooks;

pub use common::*;
pub use refund::*;
pub use webhooks::*;

pub struct GivepaymentsAuthType {
    pub(super) api_key: Secret<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GivepaymentsErrorResponse {
    #[serde(rename = "type")]
    pub error_type: GivepaymentsErrorType,
    pub code: GivepaymentsErrorCode,
    pub message: String,
    pub input: Option<Vec<GivePaymentsInputSpecificError>>,
    pub payment: Option<GivepaymentsPaymentProcessingError>,
}

#[derive(Debug, Display, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum GivepaymentsErrorType {
    ClientError,
    AuthError,
    UserError,
    RiskError,
    PaymentError,
    ServiceError,
    ServerError,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Display, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum GivepaymentsErrorCode {
    BadRequest,
    IncorrectCredentials,
    EmailVerificationRequired,
    NotAuthenticated,
    NotAuthorized,
    NotAllowed,
    InvalidInput,
    InvalidResource,
    ResourceNotFound,
    ResourceConflict,
    ResourceLimit,
    ResourceLocked,
    FraudBlock,
    PaymentIssue,
    ServiceUnavailable,
    ServiceIssue,
    ServerIssue,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GivePaymentsInputSpecificError {
    #[serde(rename = "type")]
    pub input_error_type: InputErrorType,
    pub code: InputErrorCode,
    pub param: String,
    pub message: String,
}

#[derive(Debug, Display, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum InputErrorType {
    PathError,
    QueryError,
    HeaderError,
    BodyError,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Display, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum InputErrorCode {
    Missing,
    Invalid,
    Duplicate,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GivepaymentsPaymentProcessingError {
    pub code: GivepaymentsPaymentProcessingErrorCode,
    pub message: String,
}

#[derive(Debug, Display, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum GivepaymentsPaymentProcessingErrorCode {
    ProcessingError,
    ServiceNotAvailable,
    GenericDecline,
    AccountNotFound,
    InvalidAccount,
    ContactIssuer,
    ContactAcquirer,
    InvalidMerchant,
    NoActionTaken,
    ActionNotAllowed,
    ActionNotSupported,
    DoNotHonor,
    InsufficientFunds,
    DuplicateTransaction,
    ReenterTransaction,
    InvalidTransaction,
    InvalidAmount,
    InvalidIssuer,
    InvalidNumber,
    InvalidCvv,
    InvalidExpiry,
    InvalidAddress,
    InvalidCard,
    PickupCard,
    LostCard,
    StolenCard,
    ExpiredCard,
    RestrictedCard,
    IncorrectPin,
    PinTryExceeded,
    PinError,
    SuspectedFraud,
    BankAuthRequired,
    SecurityViolation,
    AmountLimitExceeded,
    RateLimitExceeded,
    Timeout,
    CardNetworkIssue,
    UnknownIssue,
    #[serde(other)]
    Unknown,
}

impl TryFrom<&ConnectorSpecificConfig> for GivepaymentsAuthType {
    type Error = error_stack::Report<errors::IntegrationError>;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Givepayments {
                api_key,
                ..
            } => {
                Ok(Self {
                    api_key: api_key.to_owned(),
                })
            }
            _ => Err(errors::IntegrationError::FailedToObtainAuthType {
                context: errors::IntegrationErrorContext {
                    suggested_action: Some("Provide AuthType as HeaderKey".to_string()),
                    doc_url: Some("https://developer.givepayments.com/merchant/api/general/authentication/api-keys".to_string()),
                    additional_context: Some(
                        "Provided AuthType is incorrect. AuthType should be HeaderKey.".to_string(),
                    ),
                },
            }
            .into()),
        }
    }
}

impl<T> GetEmail for PaymentsAuthorizeData<T>
where
    T: PaymentMethodDataTypes,
{
    fn get_email(&self) -> Result<pii::Email, error_stack::Report<errors::IntegrationError>> {
        self.get_email()
    }
}

impl<T> GetEmail for RepeatPaymentData<T>
where
    T: PaymentMethodDataTypes,
{
    fn get_email(&self) -> Result<pii::Email, error_stack::Report<errors::IntegrationError>> {
        self.get_email()
    }
}

fn get_billing_details<F, Req>(
    item: &RouterDataV2<F, PaymentFlowData, Req, PaymentsResponseData>,
) -> Result<Option<GivepaymentsAddressDetails>, error_stack::Report<errors::IntegrationError>> {
    item.resource_common_data
        .get_optional_payment_billing()
        .and_then(|billing| billing.address.as_ref())
        .filter(|address| {
            address.line1.is_some()
                && address.city.is_some()
                && address.state.is_some()
                && address.zip.is_some()
                && address.country.is_some()
        })
        .map(GivepaymentsAddressDetails::try_from)
        .transpose()
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        GivepaymentsRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for GivepaymentsPaymentsRequestData<T>
{
    type Error = error_stack::Report<errors::IntegrationError>;
    fn try_from(
        item: GivepaymentsRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        if !item.router_data.request.is_auto_capture() {
            Err(errors::IntegrationError::CaptureMethodNotSupported {
                context: errors::IntegrationErrorContext {
                    suggested_action: Some(
                        "Use Automatic capture method for Givepayments connector.".to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "Givepayments connector supports Automatic capture method.".to_string(),
                    ),
                },
            })?
        }

        let paymethod = match &item.router_data.request.payment_method_data {
            PaymentMethodData::Card(ref card_data) => {
                let card = CardDetails {
                    name: card_data.get_cardholder_name()?,
                    number: card_data.card_number.clone(),
                    cvv: Some(card_data.card_cvc.clone()),
                    exp_year: card_data.get_expiry_year_as_i32()?,
                    exp_month: card_data.get_expiry_month_as_i8()?,
                    tokenize: item.router_data.request.is_customer_initiated_mandate_payment(),
                };

                let billing_address = get_billing_details(&item.router_data)?;

                GivepaymentsPaymentDetails {
                    payment_method: GivepaymentsPaymentMethod::Card {
                        card,
                        billing_address: Box::new(billing_address),
                    },
                }
            }
            PaymentMethodData::Wallet(_)
            | PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::CardWithNoCvc(_)
            | PaymentMethodData::BankRedirect(_)
            | PaymentMethodData::BankTransfer(_)
            | PaymentMethodData::BankDebit(_)
            | PaymentMethodData::GiftCard(_)
            | PaymentMethodData::Voucher(_)
            | PaymentMethodData::PayLater(_)
            | PaymentMethodData::Crypto(_)
            | PaymentMethodData::MandatePayment
            | PaymentMethodData::Reward
            | PaymentMethodData::RealTimePayment(_)
            | PaymentMethodData::Upi(_)
            | PaymentMethodData::OpenBanking(_)
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
            | PaymentMethodData::NetworkToken(_)
            | PaymentMethodData::MobilePayment(_)
            | PaymentMethodData::PaymentMethodToken(_)
            | PaymentMethodData::WalletProxy(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_) => {
                Err(errors::IntegrationError::NotImplemented(
                    utils::get_unimplemented_payment_method_error_message("Givepayments"),
                    errors::IntegrationErrorContext {
                        suggested_action: Some("Use a payment method supported by the Givepayments connector or choose a different connector that supports the requested payment method.".to_string()),
                        doc_url: None,
                        additional_context: Some("The requested payment method is not currently supported by the Givepayments connector implementation.".to_string()),
                    }
                ))?
            }
        };

        let customer = get_customer_details(&item.router_data)?;

        Ok(Self {
            amount: item.router_data.request.money.amount(),
            description: item.router_data.resource_common_data.description,
            paymethod,
            customer,
            fee_payer: None,
            external_reference: item.router_data.resource_common_data.reference_id.clone(),
            metadata: None,
            send_receipt: None,
        })
    }
}

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<GivepaymentsPaymentResponseData, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;
    fn try_from(
        item: ResponseRouterData<GivepaymentsPaymentResponseData, Self>,
    ) -> Result<Self, Self::Error> {
        let status = item.response.processing_state.clone().into();

        if is_payment_failure(status) {
            let error_response = ErrorResponse {
                code: consts::NO_ERROR_CODE.to_string(),
                message: consts::NO_ERROR_MESSAGE.to_string(),
                reason: None,
                status_code: item.http_code,
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: Some(item.response.id),
                network_advice_code: None,
                network_decline_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            };

            Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    ..item.router_data.resource_common_data
                },
                response: Err(error_response),
                ..item.router_data
            })
        } else {
            let connector_mandate_id = item
                .response
                .paymethod_token
                .as_ref()
                .map(|data| data.id.clone());

            let mandate_reference = connector_mandate_id.map(|mandate_id| {
                Box::new(MandateReference {
                    connector_mandate_id: Some(mandate_id),
                    payment_method_id: None,
                    connector_mandate_request_reference_id: None,
                    mandate_metadata: None,
                })
            });

            Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    ..item.router_data.resource_common_data
                },
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(item.response.id.clone()),
                    redirection_data: None,
                    mandate_reference,
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: Some(item.response.id.clone()),
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: None,
                }),
                ..item.router_data
            })
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        GivepaymentsRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for GivepaymentsPaymentsRequestData<T>
{
    type Error = error_stack::Report<errors::IntegrationError>;
    fn try_from(
        item: GivepaymentsRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let card_token_data = item
            .router_data
            .request
            .connector_mandate_id()
            .ok_or_else(|| errors::IntegrationError::MissingRequiredField {
                field_name: "connector_mandate_id",
                context: errors::IntegrationErrorContext {
                    suggested_action: Some(
                        "Pass a valid `connector_mandate_id` for recurring or mandate payments."
                            .to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some("Expected connector mandate ID not found".to_string()),
                },
            })?;

        let paymethod = GivepaymentsPaymentDetails {
            payment_method: GivepaymentsPaymentMethod::CardToken {
                card_token: CardTokenDetails {
                    id: Secret::new(card_token_data),
                },
            },
        };

        let customer = get_customer_details(&item.router_data)?;

        Ok(Self {
            amount: item.router_data.request.money.amount(),
            description: item.router_data.resource_common_data.description,
            paymethod,
            customer,
            fee_payer: None,
            external_reference: item.router_data.resource_common_data.reference_id.clone(),
            metadata: None,
            send_receipt: None,
        })
    }
}

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<GivepaymentsPaymentResponseData, Self>>
    for RouterDataV2<F, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;
    fn try_from(
        item: ResponseRouterData<GivepaymentsPaymentResponseData, Self>,
    ) -> Result<Self, Self::Error> {
        let status = item.response.processing_state.clone().into();

        if is_payment_failure(status) {
            let error_response = ErrorResponse {
                code: consts::NO_ERROR_CODE.to_string(),
                message: consts::NO_ERROR_MESSAGE.to_string(),
                reason: None,
                status_code: item.http_code,
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: Some(item.response.id),
                network_advice_code: None,
                network_decline_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            };

            Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    ..item.router_data.resource_common_data
                },
                response: Err(error_response),
                ..item.router_data
            })
        } else {
            Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    ..item.router_data.resource_common_data
                },
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(item.response.id.clone()),
                    redirection_data: None,
                    mandate_reference: None,
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: Some(item.response.id.clone()),
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: None,
                }),
                ..item.router_data
            })
        }
    }
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Givepayments<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Givepayments),
    flow: Authorize,
    source: GivepaymentsPaymentProcessingState,
    mapping: |_status| {
        GivepaymentsPaymentProcessingState::Created => non_terminal(Pending),
        GivepaymentsPaymentProcessingState::Failed => failure(Failure),
        GivepaymentsPaymentProcessingState::Voided => non_terminal(Voided),
        GivepaymentsPaymentProcessingState::Declined => failure(Failure),
        GivepaymentsPaymentProcessingState::Authorized => non_terminal(Pending),
        GivepaymentsPaymentProcessingState::Captured => success(Charged),
        GivepaymentsPaymentProcessingState::Settled => success(Charged),
    },
    runtime: {
        request: PaymentsAuthorizeData<T>,
        response: GivepaymentsPaymentResponseData,
        source: |_resource_common_data, _request, response, _http_status_code| {
            Ok(response.processing_state.clone())
        },
    },
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Givepayments<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Givepayments),
    flow: RepeatPayment,
    source: GivepaymentsPaymentProcessingState,
    mapping: |_status| {
        GivepaymentsPaymentProcessingState::Created => non_terminal(Pending),
        GivepaymentsPaymentProcessingState::Failed => failure(Failure),
        GivepaymentsPaymentProcessingState::Voided => non_terminal(Voided),
        GivepaymentsPaymentProcessingState::Declined => failure(Failure),
        GivepaymentsPaymentProcessingState::Authorized => non_terminal(Pending),
        GivepaymentsPaymentProcessingState::Captured => success(Charged),
        GivepaymentsPaymentProcessingState::Settled => success(Charged),
    },
    runtime: {
        request: RepeatPaymentData<T>,
        response: GivepaymentsPaymentResponseData,
        source: |_resource_common_data, _request, response, _http_status_code| {
            Ok(response.processing_state.clone())
        },
    },
}
