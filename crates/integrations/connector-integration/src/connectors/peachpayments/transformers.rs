use super::{requests, responses, PeachpaymentsRouterData};

use crate::types::ResponseRouterData;
use common_enums::{AttemptStatus, RefundStatus};
use common_utils::ext_traits::StringExt;
use common_utils::{consts, errors::CustomResult, SecretSerdeValue};
use domain_types::{
    connector_flow::{Authorize, Capture, PSync, RSync, Refund, RepeatPayment, SetupMandate, Void},
    connector_types::{
        MandateReference, PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData,
        PaymentsCaptureData, PaymentsResponseData, PaymentsSyncData, RefundFlowData,
        RefundSyncData, RefundsData, RefundsResponseData, RepeatPaymentData, ResponseId,
        SetupMandateRequestData,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext, WebhookError},
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes},
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    utils::is_payment_failure,
};
use error_stack::ResultExt;
use hyperswitch_masking::{PeekInterface, Secret};
use serde::Serialize;
use std::fmt::Debug;
use time::format_description::well_known::Iso8601;

mod common;
mod psync;
mod refund;
mod rsync;
mod utils;
mod void;

pub use common::*;
pub use utils::*;

pub fn get_webhook_object_from_body(
    body: &[u8],
) -> CustomResult<responses::PeachpaymentsIncomingWebhook, WebhookError> {
    let body_string =
        String::from_utf8(body.to_vec()).change_context(WebhookError::WebhookBodyDecodingFailed)?;
    body_string
        .parse_struct("PeachpaymentsIncomingWebhook")
        .change_context(WebhookError::WebhookBodyDecodingFailed)
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PeachpaymentsRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for requests::PeachpaymentsAuthorizeRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: PeachpaymentsRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        if item.router_data.resource_common_data.is_three_ds() {
            return Err(IntegrationError::NotSupported {
                message: "3DS payments".to_string(),
                connector: "peachpayments",
                context: Default::default(),
            }
            .into());
        }

        let auth = PeachpaymentsAuthType::try_from(&item.router_data.connector_config)?;
        let connector_meta_data = PeachpaymentsConnectorMetadataObject {
            client_merchant_reference_id: auth.client_merchant_reference_id.ok_or(
                IntegrationError::MissingRequiredField {
                    field_name: "client_merchant_reference_id",
                    context: Default::default(),
                },
            )?,
            merchant_payment_method_route_id: auth.merchant_payment_method_route_id.ok_or(
                IntegrationError::MissingRequiredField {
                    field_name: "merchant_payment_method_route_id",
                    context: Default::default(),
                },
            )?,
        };

        let transaction_data = match item.router_data.request.payment_method_data.clone() {
            PaymentMethodData::Card(card_info) => {
                let (routing_reference, routing) =
                    build_routing_fields(connector_meta_data.merchant_payment_method_route_id);
                requests::PeachpaymentsTransactionData::Card(requests::PeachpaymentsCardData {
                    merchant_information: requests::PeachpaymentsMerchantInformation {
                        client_merchant_reference_id: connector_meta_data
                            .client_merchant_reference_id,
                    },
                    routing_reference,
                    routing,
                    card: requests::PeachpaymentsCardDetails {
                        pan: card_info.card_number.clone(),
                        cardholder_name: card_info.card_holder_name.clone(),
                        expiry_year: Some(
                            card_info.get_card_expiry_year_2_digit().change_context(
                                IntegrationError::RequestEncodingFailed {
                                    context: Default::default(),
                                },
                            )?,
                        ),
                        expiry_month: Some(card_info.card_exp_month),
                        cvv: Some(card_info.card_cvc),
                        eci: None,
                    },
                    amount: requests::PeachpaymentsAmount {
                        amount: item.router_data.request.money.amount(),
                        currency_code: item.router_data.request.currency,
                        display_amount: None,
                    },
                    rrn: item.router_data.request.merchant_order_id.clone(),
                    pre_auth_inc_ext_capture_flow: item
                        .router_data
                        .request
                        .capture_method
                        .and_then(|cm| {
                            if cm == common_enums::CaptureMethod::Manual {
                                Some(requests::PeachpaymentsPreAuthFlow {
                                    dcc_mode: requests::DccMode::NoDcc,
                                    txn_ref_nr: item
                                        .router_data
                                        .resource_common_data
                                        .connector_request_reference_id
                                        .clone(),
                                })
                            } else {
                                None
                            }
                        }),
                    cof_data: None,
                })
            }
            PaymentMethodData::NetworkToken(token_data) => {
                let (routing_reference, routing) =
                    build_routing_fields(connector_meta_data.merchant_payment_method_route_id);
                requests::PeachpaymentsTransactionData::NetworkToken(
                    requests::PeachpaymentsNetworkTokenData {
                        merchant_information: requests::PeachpaymentsMerchantInformation {
                            client_merchant_reference_id: connector_meta_data
                                .client_merchant_reference_id,
                        },
                        routing_reference,
                        routing,
                        network_token_data: requests::PeachpaymentsNetworkTokenDetails {
                            token: Secret::new(token_data.token_number.peek().clone()),
                            expiry_year: token_data
                                .get_token_expiry_year_2_digit()
                                .change_context(IntegrationError::RequestEncodingFailed {
                                    context: Default::default(),
                                })?,
                            expiry_month: token_data.token_exp_month,
                            cryptogram: token_data.token_cryptogram,
                            eci: token_data.eci,
                            scheme: token_data
                                .card_network
                                .map(requests::CardNetworkLowercase::try_from)
                                .transpose()
                                .change_context(IntegrationError::RequestEncodingFailed {
                                    context: Default::default(),
                                })?,
                        },
                        amount: requests::PeachpaymentsAmount {
                            amount: item.router_data.request.money.amount(),
                            currency_code: item.router_data.request.currency,
                            display_amount: None,
                        },
                        cof_data: requests::PeachpaymentsCofData::default(),
                        rrn: item.router_data.request.merchant_order_id.clone(),
                        pre_auth_inc_ext_capture_flow: None,
                    },
                )
            }
            _ => {
                return Err(IntegrationError::NotSupported {
                    message: "Payment method not supported".to_string(),
                    connector: "peachpayments",
                    context: Default::default(),
                }
                .into());
            }
        };

        Ok(Self {
            payment_method: requests::PeachpaymentsPaymentMethod::EcommerceCardPaymentOnly,
            reference_id: item
                .router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            ecommerce_card_payment_only_transaction_data: transaction_data,
            pos_data: None,
            send_date_time: common_utils::date_time::now()
                .assume_utc()
                .format(&Iso8601::DEFAULT)
                .map_err(|e| IntegrationError::RequestEncodingFailed {
                    context: IntegrationErrorContext {
                        additional_context: Some(format!(
                            "Failed to format send_date_time as ISO 8601: {e}"
                        )),
                        ..Default::default()
                    },
                })?,
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<responses::PeachpaymentsPaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<responses::PeachpaymentsPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let (status, response) = match item.response {
            responses::PeachpaymentsPaymentsResponse::Response(data) => {
                let status: AttemptStatus = data.transaction_result.clone().into();
                let response = if status == AttemptStatus::Failure {
                    Err(ErrorResponse {
                        code: get_error_code(data.response_code.as_ref()),
                        message: get_error_message(data.response_code.as_ref()),
                        reason: Some(get_error_message(data.response_code.as_ref())),
                        status_code: item.http_code,
                        attempt_status: Some(FlowStatus::Payment(status)),
                        connector_transaction_id: Some(data.transaction_id.clone()),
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
                        resource_id: ResponseId::ConnectorTransactionId(data.transaction_id),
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
                (status, response)
            }
            responses::PeachpaymentsPaymentsResponse::WebhookResponse(webhook) => {
                get_webhook_response(*webhook, item.http_code)?
            }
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

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PeachpaymentsRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for requests::PeachpaymentsCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: PeachpaymentsRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            amount: requests::PeachpaymentsAmount {
                amount: item.router_data.request.capture_money.amount(),
                currency_code: item.router_data.request.currency,
                display_amount: None,
            },
        })
    }
}

impl TryFrom<ResponseRouterData<responses::PeachpaymentsCaptureResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<responses::PeachpaymentsCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let status: AttemptStatus = item.response.transaction_result.into();

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(item.response.transaction_id),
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

impl From<responses::PeachpaymentsPaymentStatus> for AttemptStatus {
    fn from(item: responses::PeachpaymentsPaymentStatus) -> Self {
        match item {
            responses::PeachpaymentsPaymentStatus::Pending
            | responses::PeachpaymentsPaymentStatus::Authorized
            | responses::PeachpaymentsPaymentStatus::Approved => Self::Authorized,
            responses::PeachpaymentsPaymentStatus::Declined
            | responses::PeachpaymentsPaymentStatus::Failed => Self::Failure,
            responses::PeachpaymentsPaymentStatus::Voided
            | responses::PeachpaymentsPaymentStatus::Reversed => Self::Voided,
            responses::PeachpaymentsPaymentStatus::ThreedsRequired => Self::AuthenticationPending,
            responses::PeachpaymentsPaymentStatus::ApprovedConfirmed
            | responses::PeachpaymentsPaymentStatus::Successful => Self::Charged,
        }
    }
}

impl From<responses::PeachpaymentsRefundStatus> for RefundStatus {
    fn from(item: responses::PeachpaymentsRefundStatus) -> Self {
        match item {
            responses::PeachpaymentsRefundStatus::ApprovedConfirmed => Self::Success,
            responses::PeachpaymentsRefundStatus::Failed
            | responses::PeachpaymentsRefundStatus::Declined => Self::Failure,
        }
    }
}

impl TryFrom<common_enums::CardNetwork> for requests::CardNetworkLowercase {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(card_network: common_enums::CardNetwork) -> Result<Self, Self::Error> {
        match card_network {
            common_enums::CardNetwork::Visa => Ok(Self::Visa),
            common_enums::CardNetwork::Mastercard => Ok(Self::Mastercard),
            common_enums::CardNetwork::AmericanExpress => Ok(Self::Amex),
            common_enums::CardNetwork::Discover => Ok(Self::Discover),
            common_enums::CardNetwork::JCB => Ok(Self::Jcb),
            common_enums::CardNetwork::DinersClub => Ok(Self::Diners),
            common_enums::CardNetwork::CartesBancaires => Ok(Self::CartesBancaires),
            common_enums::CardNetwork::UnionPay => Ok(Self::UnionPay),
            common_enums::CardNetwork::Interac => Ok(Self::Interac),
            common_enums::CardNetwork::RuPay => Ok(Self::RuPay),
            common_enums::CardNetwork::Maestro => Ok(Self::Maestro),
            common_enums::CardNetwork::Star => Ok(Self::Star),
            common_enums::CardNetwork::Pulse => Ok(Self::Pulse),
            common_enums::CardNetwork::Accel => Ok(Self::Accel),
            common_enums::CardNetwork::Nyce => Ok(Self::Nyce),
            common_enums::CardNetwork::Prop => Ok(Self::Prop),
            common_enums::CardNetwork::PrivateLabel => Ok(Self::PrivateLabel),
            common_enums::CardNetwork::Dinacard => Ok(Self::Dinacard),
            common_enums::CardNetwork::MyDebit => Err(IntegrationError::NotImplemented(
                "MyDebit card network".into(),
                Default::default(),
            )
            .into()),
            common_enums::CardNetwork::AirPlus => Ok(Self::AirPlus),
            common_enums::CardNetwork::Aurore => Ok(Self::Aurore),
            common_enums::CardNetwork::EftposAustralia => Ok(Self::EftposAustralia),
            common_enums::CardNetwork::GeCapital => Ok(Self::GeCapital),
            common_enums::CardNetwork::Uatp => Ok(Self::Uatp),
            common_enums::CardNetwork::Elo => Ok(Self::Elo),
        }
    }
}

// SetupMandate request transformer (initial CIT)
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PeachpaymentsRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for requests::PeachpaymentsSetupMandateRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: PeachpaymentsRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = PeachpaymentsAuthType::try_from(&item.router_data.connector_config)?;
        let connector_meta_data = PeachpaymentsConnectorMetadataObject {
            client_merchant_reference_id: auth.client_merchant_reference_id.ok_or(
                IntegrationError::MissingRequiredField {
                    field_name: "client_merchant_reference_id",
                    context: Default::default(),
                },
            )?,
            merchant_payment_method_route_id: auth.merchant_payment_method_route_id.ok_or(
                IntegrationError::MissingRequiredField {
                    field_name: "merchant_payment_method_route_id",
                    context: Default::default(),
                },
            )?,
        };

        let cof_data = Some(requests::PeachpaymentsCofData {
            cof_type: requests::CofType::Recurring,
            source: requests::CofSource::Cit,
            mode: requests::CofMode::Initial,
        });

        let transaction_data = match item.router_data.request.payment_method_data.clone() {
            PaymentMethodData::Card(card_info) => {
                let minor_amount = item
                    .router_data
                    .request
                    .money
                    .as_ref()
                    .ok_or(IntegrationError::MissingRequiredField {
                        field_name: "amount",
                        context: Default::default(),
                    })?
                    .amount();
                let (routing_reference, routing) =
                    build_routing_fields(connector_meta_data.merchant_payment_method_route_id);
                requests::PeachpaymentsTransactionData::Card(requests::PeachpaymentsCardData {
                    merchant_information: requests::PeachpaymentsMerchantInformation {
                        client_merchant_reference_id: connector_meta_data
                            .client_merchant_reference_id,
                    },
                    routing_reference,
                    routing,
                    card: requests::PeachpaymentsCardDetails {
                        pan: card_info.card_number.clone(),
                        cardholder_name: card_info.card_holder_name.clone(),
                        expiry_year: Some(
                            card_info.get_card_expiry_year_2_digit().map_err(|e| {
                                IntegrationError::RequestEncodingFailed {
                                    context: IntegrationErrorContext {
                                        additional_context: Some(format!(
                                            "Failed to extract 2-digit expiry year for SetupMandate card: {e:?}"
                                        )),
                                        ..Default::default()
                                    },
                                }
                            })?,
                        ),
                        expiry_month: Some(card_info.card_exp_month),
                        cvv: Some(card_info.card_cvc),
                        eci: None,
                    },
                    amount: requests::PeachpaymentsAmount {
                        amount: minor_amount,
                        currency_code: item.router_data.request.currency,
                        display_amount: None,
                    },
                    rrn: item.router_data.request.merchant_order_id.clone(),
                    pre_auth_inc_ext_capture_flow: None,
                    cof_data,
                })
            }
            _ => {
                return Err(IntegrationError::NotSupported {
                    message: "Payment method not supported for SetupMandate".to_string(),
                    connector: "peachpayments",
                    context: Default::default(),
                }
                .into());
            }
        };

        Ok(Self {
            payment_method: requests::PeachpaymentsPaymentMethod::EcommerceCardPaymentOnly,
            reference_id: item
                .router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            ecommerce_card_payment_only_transaction_data: transaction_data,
            pos_data: None,
            send_date_time: common_utils::date_time::now()
                .assume_utc()
                .format(&Iso8601::DEFAULT)
                .map_err(|e| IntegrationError::RequestEncodingFailed {
                    context: IntegrationErrorContext {
                        additional_context: Some(format!(
                            "Failed to format send_date_time as ISO 8601: {e}"
                        )),
                        ..Default::default()
                    },
                })?,
        })
    }
}

// SetupMandate response transformer
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<responses::PeachpaymentsSetupMandateResponse, Self>>
    for RouterDataV2<
        SetupMandate,
        PaymentFlowData,
        SetupMandateRequestData<T>,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<responses::PeachpaymentsSetupMandateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let (status, response) = match item.response {
            responses::PeachpaymentsPaymentsResponse::Response(data) => {
                let status: AttemptStatus = data.transaction_result.clone().into();
                let response = if is_payment_failure(status) {
                    Err(ErrorResponse {
                        code: get_error_code(data.response_code.as_ref()),
                        message: get_error_message(data.response_code.as_ref()),
                        reason: Some(get_error_message(data.response_code.as_ref())),
                        status_code: item.http_code,
                        attempt_status: Some(FlowStatus::Payment(status)),
                        connector_transaction_id: Some(data.transaction_id.clone()),
                        network_decline_code: None,
                        network_advice_code: None,
                        network_error_message: None,
                        typed_connector_response: None,
                        raw_connector_response: None,
                        raw_connector_request: None,
                        typed_connector_request: None,
                    })
                } else {
                    // Use the transaction_id as the connector_mandate_id
                    // This ID will be used as a reference for subsequent MIT payments
                    let mandate_reference = Some(Box::new(MandateReference {
                        connector_mandate_id: Some(data.transaction_id.clone().into()),
                        payment_method_id: None,
                        connector_mandate_request_reference_id: None,
                        mandate_metadata: None,
                    }));

                    Ok(PaymentsResponseData::TransactionResponse {
                        resource_id: ResponseId::ConnectorTransactionId(
                            data.transaction_id.clone(),
                        ),
                        redirection_data: None,
                        mandate_reference,
                        connector_metadata: None,
                        network_txn_id: None,
                        network_txn_link_id: None,
                        connector_response_reference_id: Some(data.reference_id.clone()),
                        incremental_authorization_allowed: None,
                        status_code: item.http_code,
                        splits: None,
                        payment_account_reference: None,
                    })
                };
                (status, response)
            }
            responses::PeachpaymentsPaymentsResponse::WebhookResponse(webhook) => {
                get_webhook_response(*webhook, item.http_code)?
            }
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

// RepeatPayment request transformer (subsequent MIT)
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PeachpaymentsRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for requests::PeachpaymentsRepeatPaymentRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: PeachpaymentsRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = PeachpaymentsAuthType::try_from(&item.router_data.connector_config)?;
        let connector_meta_data = PeachpaymentsConnectorMetadataObject {
            client_merchant_reference_id: auth.client_merchant_reference_id.ok_or(
                IntegrationError::MissingRequiredField {
                    field_name: "client_merchant_reference_id",
                    context: Default::default(),
                },
            )?,
            merchant_payment_method_route_id: auth.merchant_payment_method_route_id.ok_or(
                IntegrationError::MissingRequiredField {
                    field_name: "merchant_payment_method_route_id",
                    context: Default::default(),
                },
            )?,
        };

        let cof_data = Some(requests::PeachpaymentsCofData {
            cof_type: requests::CofType::Recurring,
            source: requests::CofSource::Mit,
            mode: requests::CofMode::Subsequent,
        });

        let transaction_data = match item.router_data.request.payment_method_data.clone() {
            PaymentMethodData::Card(card_info) => {
                let (routing_reference, routing) =
                    build_routing_fields(connector_meta_data.merchant_payment_method_route_id);
                requests::PeachpaymentsTransactionData::Card(requests::PeachpaymentsCardData {
                    merchant_information: requests::PeachpaymentsMerchantInformation {
                        client_merchant_reference_id: connector_meta_data
                            .client_merchant_reference_id,
                    },
                    routing_reference,
                    routing,
                    card: requests::PeachpaymentsCardDetails {
                        pan: card_info.card_number.clone(),
                        cardholder_name: card_info.card_holder_name.clone(),
                        expiry_year: Some(
                            card_info.get_card_expiry_year_2_digit().map_err(|e| {
                                IntegrationError::RequestEncodingFailed {
                                    context: IntegrationErrorContext {
                                        additional_context: Some(format!(
                                            "Failed to extract 2-digit expiry year for RepeatPayment card: {e:?}"
                                        )),
                                        ..Default::default()
                                    },
                                }
                            })?,
                        ),
                        expiry_month: Some(card_info.card_exp_month),
                        cvv: Some(card_info.card_cvc),
                        eci: None,
                    },
                    amount: requests::PeachpaymentsAmount {
                        amount: item.router_data.request.money.amount(),
                        currency_code: item.router_data.request.currency,
                        display_amount: None,
                    },
                    rrn: item.router_data.request.merchant_order_id.clone(),
                    pre_auth_inc_ext_capture_flow: None,
                    cof_data,
                })
            }
            PaymentMethodData::NetworkToken(token_data) => {
                let (routing_reference, routing) =
                    build_routing_fields(connector_meta_data.merchant_payment_method_route_id);
                requests::PeachpaymentsTransactionData::NetworkToken(
                    requests::PeachpaymentsNetworkTokenData {
                        merchant_information: requests::PeachpaymentsMerchantInformation {
                            client_merchant_reference_id: connector_meta_data
                                .client_merchant_reference_id,
                        },
                        routing_reference,
                        routing,
                        network_token_data: requests::PeachpaymentsNetworkTokenDetails {
                            token: Secret::new(token_data.token_number.peek().clone()),
                            expiry_year: token_data.get_token_expiry_year_2_digit().map_err(
                                |e| IntegrationError::RequestEncodingFailed {
                                    context: IntegrationErrorContext {
                                        additional_context: Some(format!(
                                            "Failed to extract 2-digit expiry year for RepeatPayment network token: {e:?}"
                                        )),
                                        ..Default::default()
                                    },
                                },
                            )?,
                            expiry_month: token_data.token_exp_month,
                            cryptogram: token_data.token_cryptogram,
                            eci: token_data.eci,
                            scheme: token_data
                                .card_network
                                .map(requests::CardNetworkLowercase::try_from)
                                .transpose()
                                .map_err(|e| IntegrationError::RequestEncodingFailed {
                                    context: IntegrationErrorContext {
                                        additional_context: Some(format!(
                                            "Failed to map card network to PeachPayments scheme for RepeatPayment: {e:?}"
                                        )),
                                        ..Default::default()
                                    },
                                })?,
                        },
                        amount: requests::PeachpaymentsAmount {
                            amount: item.router_data.request.money.amount(),
                            currency_code: item.router_data.request.currency,
                            display_amount: None,
                        },
                        cof_data: requests::PeachpaymentsCofData {
                            cof_type: requests::CofType::Recurring,
                            source: requests::CofSource::Mit,
                            mode: requests::CofMode::Subsequent,
                        },
                        rrn: item.router_data.request.merchant_order_id.clone(),
                        pre_auth_inc_ext_capture_flow: None,
                    },
                )
            }
            PaymentMethodData::MandatePayment => {
                return Err(IntegrationError::NotSupported {
                    message: "MandatePayment without card data is not supported for peachpayments. Card data is required for recurring payments.".to_string(),
                    connector: "peachpayments",
                    context: Default::default(),
                }
                .into());
            }
            _ => {
                return Err(IntegrationError::NotSupported {
                    message: "Payment method not supported for RepeatPayment".to_string(),
                    connector: "peachpayments",
                    context: Default::default(),
                }
                .into());
            }
        };

        Ok(Self {
            payment_method: requests::PeachpaymentsPaymentMethod::EcommerceCardPaymentOnly,
            reference_id: item
                .router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            ecommerce_card_payment_only_transaction_data: transaction_data,
            pos_data: None,
            send_date_time: common_utils::date_time::now()
                .assume_utc()
                .format(&Iso8601::DEFAULT)
                .map_err(|e| IntegrationError::RequestEncodingFailed {
                    context: IntegrationErrorContext {
                        additional_context: Some(format!(
                            "Failed to format send_date_time as ISO 8601: {e}"
                        )),
                        ..Default::default()
                    },
                })?,
        })
    }
}

// RepeatPayment response transformer
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<responses::PeachpaymentsRepeatPaymentResponse, Self>>
    for RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<responses::PeachpaymentsRepeatPaymentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let (status, response) = match item.response {
            responses::PeachpaymentsPaymentsResponse::Response(data) => {
                let status: AttemptStatus = data.transaction_result.clone().into();
                let response = if is_payment_failure(status) {
                    Err(ErrorResponse {
                        code: get_error_code(data.response_code.as_ref()),
                        message: get_error_message(data.response_code.as_ref()),
                        reason: Some(get_error_message(data.response_code.as_ref())),
                        status_code: item.http_code,
                        attempt_status: Some(FlowStatus::Payment(status)),
                        connector_transaction_id: Some(data.transaction_id.clone()),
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
                            data.transaction_id.clone(),
                        ),
                        redirection_data: None,
                        mandate_reference: None,
                        connector_metadata: None,
                        network_txn_id: None,
                        network_txn_link_id: None,
                        connector_response_reference_id: Some(data.reference_id.clone()),
                        incremental_authorization_allowed: None,
                        status_code: item.http_code,
                        splits: None,
                        payment_account_reference: None,
                    })
                };
                (status, response)
            }
            responses::PeachpaymentsPaymentsResponse::WebhookResponse(webhook) => {
                get_webhook_response(*webhook, item.http_code)?
            }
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

impl Default for requests::CardOnFileData {
    fn default() -> Self {
        Self {
            _type: requests::CofType::Adhoc,
            source: requests::CofSource::Cit,
            mode: requests::CofMode::Initial,
        }
    }
}

impl Default for requests::PeachpaymentsCofData {
    fn default() -> Self {
        Self {
            cof_type: requests::CofType::Adhoc,
            source: requests::CofSource::Cit,
            mode: requests::CofMode::Initial,
        }
    }
}
