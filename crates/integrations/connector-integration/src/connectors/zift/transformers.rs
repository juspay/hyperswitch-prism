use crate::{connectors::zift::ZiftRouterData, types::ResponseRouterData};
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    errors::CustomResult,
    pii::Email,
    types::StringMinorUnit,
};
use error_stack::{report, Report, ResultExt};
use std::fmt::Debug;

use domain_types::{
    connector_flow::{Authorize, Capture, PSync, Refund, RepeatPayment, SetupMandate, Void},
    connector_types::{
        MandateReference, PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData,
        PaymentsCaptureData, PaymentsResponseData, PaymentsSyncData, RefundFlowData, RefundsData,
        RefundsResponseData, RepeatPaymentData, ResponseId, SetupMandateRequestData,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes, RawCardNumber},
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
};

mod common;
mod psync;
mod refund;
mod void;

pub use common::*;
pub use psync::*;
pub use refund::*;
pub use void::*;

pub trait ConnectorTransactionIdExt {
    fn get_connector_transaction_id_i64(&self) -> CustomResult<i64, IntegrationError>;
}

impl ConnectorTransactionIdExt for String {
    fn get_connector_transaction_id_i64(&self) -> CustomResult<i64, IntegrationError> {
        self.parse::<i64>()
            .change_context(IntegrationError::InvalidDataFormat {
                field_name: "connector_transaction_id",
                context: IntegrationErrorContext {
                    additional_context: Some("Expected numeric transaction ID".to_owned()),
                    ..Default::default()
                },
            })
            .attach_printable(format!(
                "Failed to parse connector_transaction_id: {} as i64",
                self
            ))
    }
}

impl ConnectorTransactionIdExt for Option<String> {
    fn get_connector_transaction_id_i64(&self) -> CustomResult<i64, IntegrationError> {
        self.as_ref()
            .ok_or_else(|| {
                report!(IntegrationError::MissingRequiredField {
                    field_name: "connector_transaction_id",
                    context: Default::default(),
                })
            })?
            .get_connector_transaction_id_i64()
    }
}

impl ConnectorTransactionIdExt for ResponseId {
    fn get_connector_transaction_id_i64(&self) -> CustomResult<i64, IntegrationError> {
        self.get_connector_transaction_id()
            .change_context(IntegrationError::MissingRequiredField {
                field_name: "connector_transaction_id",
                context: Default::default(),
            })?
            .get_connector_transaction_id_i64()
    }
}

use hyperswitch_masking::Secret;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum ZiftPaymentsRequest<T: PaymentMethodDataTypes + Serialize + Debug> {
    Card(ZiftCardPaymentRequest<T>),
    Mandate(ZiftMandatePaymentRequest),
    ExternalThreeDs(ZiftExternalThreeDsPaymentRequest<T>),
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum ZiftRepeatPaymentsRequest<T: PaymentMethodDataTypes + Serialize + Debug> {
    Card(ZiftCardPaymentRequest<T>),
    Mandate(ZiftMandatePaymentRequest),
    ExternalThreeDs(ZiftExternalThreeDsPaymentRequest<T>),
}

pub trait ResponseCodeExt {
    fn is_pending(&self) -> bool;
    fn is_approved(&self) -> bool;
    fn is_failed(&self) -> bool;
}

impl ResponseCodeExt for String {
    fn is_pending(&self) -> bool {
        self == "X02"
    }
    fn is_approved(&self) -> bool {
        self.starts_with('A')
    }
    fn is_failed(&self) -> bool {
        !(self.is_approved() || self.is_pending())
    }
}

#[derive(Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ZiftErrorResponse {
    pub response_code: String,
    pub response_message: String,
    pub failure_code: String,
    pub failure_message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ZiftCaptureResponse {
    pub response_code: String,
    pub response_message: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZiftCaptureRequest {
    request_type: RequestType,
    #[serde(flatten)]
    auth: ZiftAuthType,
    transaction_id: i64,
    amount: StringMinorUnit,
}

// Enum for payment method specific fields
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum SetupMandatePaymentMethod<T: PaymentMethodDataTypes + Serialize + Debug> {
    Card(CardVerificationDetails<T>),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZiftSetupMandateRequest<T: PaymentMethodDataTypes + Serialize + Debug> {
    request_type: RequestType,
    #[serde(flatten)]
    auth: ZiftAuthType,
    transaction_industry_type: TransactionIndustryType,
    transaction_category_code: TransactionCategoryCode,
    holder_name: Secret<String>,
    holder_type: HolderType,
    transaction_code: String,
    #[serde(flatten)]
    payment_method_details: SetupMandatePaymentMethod<T>,
    //Billing address fields are intentionally not passed to Zift.As confirmed by the Zift connector team, billing-related parameters must not be sent in payment or mandate requests. Passing billing address details was causing transaction failures in production. To ensure successful processing and alignment with Zift’s API expectations, all billing address fields have been removed.
}

// Card specific fields for account verification
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardVerificationDetails<T: PaymentMethodDataTypes + Serialize + Debug> {
    account_type: AccountType,
    account_number: RawCardNumber<T>,
    account_accessory: Secret<String>,
    csc: Secret<String>,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ZiftRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for ZiftPaymentsRequest<T>
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: ZiftRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data.clone();
        let request_data = &router_data.request;
        let auth = ZiftAuthType::try_from(&item.router_data.connector_config)?;
        let request_type = if item.router_data.request.is_auto_capture() {
            RequestType::Sale
        } else {
            RequestType::Auth
        };
        let amount = item
            .connector
            .amount_converter
            .convert(&request_data.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;

        match item.router_data.request.payment_method_data.clone() {
            PaymentMethodData::Card(card) => {
                match (
                    item.router_data.resource_common_data.is_three_ds(),
                    item.router_data.request.authentication_data.is_some(),
                ) {
                    (true, false) => Err(IntegrationError::NotSupported {
                        message: "3DS flow".to_string(),
                        connector: "Zift",
                        context: Default::default(),
                    }
                    .into()),
                    (true, true) => {
                        let auth_data = item
                            .router_data
                            .request
                            .authentication_data
                            .as_ref()
                            .ok_or(IntegrationError::MissingRequiredField {
                                field_name: "authentication_data",
                                context: Default::default(),
                            })?;

                        let authentication_status = AuthenticationStatus::try_from(auth_data)?;

                        let external_3ds_request = ZiftExternalThreeDsPaymentRequest {
                            request_type,
                            auth,
                            account_number: card.card_number.clone(),
                            account_accessory: card
                                .get_card_expiry_month_year_2_digit_with_delimiter(
                                    "".to_string(),
                                )?,
                            transaction_industry_type: TransactionIndustryType::Ecommerce,
                            transaction_category_code: TransactionCategoryCode::Ecommerce,
                            holder_name: item
                                .router_data
                                .resource_common_data
                                .get_billing_full_name()?,
                            amount,
                            account_type: AccountType::PaymentCard,
                            holder_type: HolderType::Personal,
                            email: item
                                .router_data
                                .resource_common_data
                                .get_optional_billing_email()
                                .or_else(|| item.router_data.request.email.clone()),
                            authentication_status,
                            authentication_code: auth_data.ds_trans_id.clone().map(Secret::new),
                            authentication_verification_value: auth_data.cavv.clone().ok_or(
                                IntegrationError::MissingRequiredField {
                                    field_name: "cavv",
                                    context: Default::default(),
                                },
                            )?,
                            authentication_version: auth_data
                                .message_version
                                .as_ref()
                                .map(|v| Secret::new(v.to_string())),
                            transaction_code: item
                                .router_data
                                .resource_common_data
                                .connector_request_reference_id
                                .clone(),
                        };
                        Ok(Self::ExternalThreeDs(external_3ds_request))
                    }
                    _ => {
                        let card_request = ZiftCardPaymentRequest {
                            request_type,
                            auth,
                            account_number: card.card_number.clone(),
                            account_accessory: card
                                .get_card_expiry_month_year_2_digit_with_delimiter(
                                    "".to_string(),
                                )?,
                            transaction_industry_type: TransactionIndustryType::Ecommerce,
                            transaction_category_code: TransactionCategoryCode::Ecommerce,
                            holder_name: item
                                .router_data
                                .resource_common_data
                                .get_billing_full_name()?,
                            amount,
                            account_type: AccountType::PaymentCard,
                            holder_type: HolderType::Personal,
                            email: item
                                .router_data
                                .resource_common_data
                                .get_optional_billing_email()
                                .or_else(|| item.router_data.request.email.clone()),
                            csc: card.card_cvc,
                            transaction_code: item
                                .router_data
                                .resource_common_data
                                .connector_request_reference_id
                                .clone(),
                        };
                        Ok(Self::Card(card_request))
                    }
                }
            }
            _ => Err(error_stack::report!(IntegrationError::NotImplemented(
                "Payment method".to_string(),
                Default::default()
            ),)),
        }
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<ZiftAuthPaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<ZiftAuthPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let is_approved = item.response.response_code.is_approved();
        let is_auto_capture = item.router_data.request.is_auto_capture();

        let status = match (is_approved, is_auto_capture) {
            (true, true) => common_enums::AttemptStatus::Charged,
            (true, false) => common_enums::AttemptStatus::Authorized,
            _ if item.response.response_code.is_pending() => common_enums::AttemptStatus::Pending,
            _ => common_enums::AttemptStatus::Failure,
        };

        match status {
            common_enums::AttemptStatus::Failure => Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    ..item.router_data.resource_common_data
                },
                response: Err(ErrorResponse {
                    code: item.response.response_code.clone(),
                    message: item.response.response_message.clone(),
                    reason: Some(item.response.response_message.clone()),
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: item.response.transaction_id.map(|id| id.to_string()),
                    network_advice_code: None,
                    network_decline_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..item.router_data
            }),
            _ => {
                let mandate_reference = if item
                    .router_data
                    .request
                    .is_customer_initiated_mandate_payment()
                {
                    item.response.token.clone().map(|token| {
                        Box::new(MandateReference {
                            connector_mandate_id: Some(token.into()),
                            payment_method_id: None,
                            connector_mandate_request_reference_id: None,
                            mandate_metadata: None,
                        })
                    })
                } else {
                    None
                };

                let transaction_id = item.response.get_transaction_id(item.http_code)?;

                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status,
                        ..item.router_data.resource_common_data
                    },
                    response: Ok(PaymentsResponseData::TransactionResponse {
                        resource_id: ResponseId::ConnectorTransactionId(transaction_id.to_string()),
                        redirection_data: None,
                        mandate_reference,
                        connector_metadata: None,
                        network_txn_id: None,
                        network_txn_link_id: None,
                        connector_response_reference_id: item.response.transaction_code.clone(),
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
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ZiftRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for ZiftRepeatPaymentsRequest<T>
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: ZiftRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data.clone();
        let request_data = &router_data.request;
        let auth = ZiftAuthType::try_from(&item.router_data.connector_config)?;
        let request_type = if item.router_data.request.is_auto_capture() {
            RequestType::Sale
        } else {
            RequestType::Auth
        };
        let amount = item
            .connector
            .amount_converter
            .convert(&request_data.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;

        match item.router_data.request.payment_method_data.clone() {
            PaymentMethodData::MandatePayment => {
                let card_details = match &item.router_data.request.payment_method_data {
                    PaymentMethodData::Card(card) => Ok(card),
                    _ => Err(error_stack::report!(IntegrationError::NotSupported {
                        message: "Payment Method Not Supported".to_string(),
                        connector: "Zift",
                        context: Default::default()
                    })),
                }?;

                let mandate_request = ZiftMandatePaymentRequest {
                    request_type,
                    auth,
                    account_type: AccountType::PaymentCard,
                    token: Secret::new(item.router_data.request.connector_mandate_id().ok_or(
                        IntegrationError::MissingRequiredField {
                            field_name: "connector_mandate_id",
                            context: Default::default(),
                        },
                    )?),
                    account_accessory: card_details
                        .get_card_expiry_month_year_2_digit_with_delimiter("".to_string())?,
                    transaction_industry_type: TransactionIndustryType::Ecommerce,
                    transaction_category_code: TransactionCategoryCode::Ecommerce,
                    holder_name: card_details.get_cardholder_name()?,
                    holder_type: HolderType::Personal,
                    email: item
                        .router_data
                        .resource_common_data
                        .get_optional_billing_email()
                        .or_else(|| item.router_data.request.email.clone()),
                    amount,
                    transaction_mode_type: TransactionModeType::CardNotPresent,
                    transaction_category_type: TransactionCategoryType::Recurring,
                    sequence_number: 2, // Its required for MIT
                    transaction_code: item
                        .router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                };
                Ok(Self::Mandate(mandate_request))
            }
            _ => Err(error_stack::report!(IntegrationError::NotImplemented(
                "Payment method".to_string(),
                Default::default()
            ),)),
        }
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<ZiftAuthPaymentsResponse, Self>>
    for RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<ZiftAuthPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let is_approved = item.response.response_code.is_approved();
        let is_auto_capture = item.router_data.request.is_auto_capture();

        let status = match (is_approved, is_auto_capture) {
            (true, true) => common_enums::AttemptStatus::Charged,
            (true, false) => common_enums::AttemptStatus::Authorized,
            _ if item.response.response_code.is_pending() => common_enums::AttemptStatus::Pending,
            _ => common_enums::AttemptStatus::Failure,
        };
        match status {
            common_enums::AttemptStatus::Failure => Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    ..item.router_data.resource_common_data
                },
                response: Err(ErrorResponse {
                    code: item.response.response_code.clone(),
                    message: item.response.response_message.clone(),
                    reason: Some(item.response.response_message.clone()),
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: item.response.transaction_id.map(|id| id.to_string()),
                    network_advice_code: None,
                    network_decline_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..item.router_data
            }),

            _ => {
                let transaction_id = item.response.get_transaction_id(item.http_code)?;

                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status,
                        ..item.router_data.resource_common_data
                    },
                    response: Ok(PaymentsResponseData::TransactionResponse {
                        resource_id: ResponseId::ConnectorTransactionId(transaction_id.to_string()),
                        redirection_data: None,
                        mandate_reference: None,
                        connector_metadata: None,
                        network_txn_id: None,
                        network_txn_link_id: None,
                        connector_response_reference_id: item.response.transaction_code.clone(),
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
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ZiftRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for ZiftCaptureRequest
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: ZiftRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = ZiftAuthType::try_from(&item.router_data.connector_config)?;
        let amount = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.capture_money)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: Default::default(),
            })?;
        Ok(Self {
            request_type: RequestType::Capture,
            auth,
            transaction_id: item
                .router_data
                .request
                .connector_transaction_id
                .get_connector_transaction_id_i64()?,
            amount,
        })
    }
}

impl<F> TryFrom<ResponseRouterData<ZiftCaptureResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<ZiftCaptureResponse, Self>) -> Result<Self, Self::Error> {
        let capture_response = &item.response;

        match capture_response.response_code.is_approved() {
            true => Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: common_enums::AttemptStatus::Charged,
                    ..item.router_data.resource_common_data
                },
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::NoResponseId,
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
            }),

            false => Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: common_enums::AttemptStatus::CaptureFailed,
                    ..item.router_data.resource_common_data
                },
                response: Err(ErrorResponse {
                    code: capture_response.response_code.clone(),
                    message: capture_response.response_message.clone(),
                    reason: Some(capture_response.response_message.clone()),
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
            }),
        }
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ZiftRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for ZiftSetupMandateRequest<T>
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: ZiftRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        if item
            .router_data
            .request
            .money
            .as_ref()
            .map(|money| money.amount())
            .is_some_and(|amount| amount > common_utils::types::MinorUnit::zero())
        {
            return Err(IntegrationError::FlowNotSupported {
                flow: "Setup Mandate with non zero amount".to_string(),
                connector: "Zift".to_string(),
                context: Default::default(),
            }
            .into());
        }
        let auth = ZiftAuthType::try_from(&item.router_data.connector_config)?;

        let (transaction_industry_type, transaction_category_code, payment_method_details) =
            match &item.router_data.request.payment_method_data {
                PaymentMethodData::Card(card) => (
                    TransactionIndustryType::Ecommerce,
                    TransactionCategoryCode::Ecommerce,
                    SetupMandatePaymentMethod::Card(CardVerificationDetails {
                        account_type: AccountType::PaymentCard,
                        account_number: card.card_number.clone(),
                        account_accessory: card
                            .get_card_expiry_month_year_2_digit_with_delimiter("".to_string())?,
                        csc: card.card_cvc.clone(),
                    }),
                ),
                _ => Err(IntegrationError::NotSupported {
                    message: "Only card supported for mandate setup".to_string(),
                    connector: "Zift",
                    context: Default::default(),
                })?,
            };

        Ok(Self {
            request_type: RequestType::AccountVerification,
            auth,
            transaction_industry_type,
            transaction_category_code,
            holder_name: item
                .router_data
                .resource_common_data
                .get_billing_full_name()?,
            holder_type: HolderType::Personal,
            transaction_code: item
                .router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            payment_method_details,
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<ZiftAuthPaymentsResponse, Self>>
    for RouterDataV2<
        SetupMandate,
        PaymentFlowData,
        SetupMandateRequestData<T>,
        PaymentsResponseData,
    >
{
    type Error = Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<ZiftAuthPaymentsResponse, Self>,
    ) -> Result<Self, Report<ConnectorError>> {
        let status = if item.response.response_code.is_approved() {
            common_enums::AttemptStatus::Charged
        } else if item.response.response_code.is_pending() {
            common_enums::AttemptStatus::Pending
        } else {
            common_enums::AttemptStatus::Failure
        };
        if status != common_enums::AttemptStatus::Failure {
            let transaction_id = item.response.get_transaction_id(item.http_code)?;

            Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    ..item.router_data.resource_common_data
                },
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(transaction_id.to_string()),
                    redirection_data: None,
                    mandate_reference: item.response.token.clone().map(|token| {
                        Box::new(MandateReference {
                            connector_mandate_id: Some(token.into()),
                            payment_method_id: None,
                            connector_mandate_request_reference_id: None,
                            mandate_metadata: None,
                        })
                    }),
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: item.response.transaction_code.clone(),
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
                    status: common_enums::AttemptStatus::Failure,
                    ..item.router_data.resource_common_data
                },
                response: Err(ErrorResponse {
                    code: item.response.response_code.clone(),
                    message: item.response.response_message.clone(),
                    reason: Some(item.response.response_message.clone()),
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: item.response.transaction_id.map(|id| id.to_string()),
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
