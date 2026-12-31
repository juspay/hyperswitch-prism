use std::collections::HashMap;

use common_enums::enums;
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    ext_traits::ValueExt,
    types::StringMajorUnit,
};
use domain_types::{
    connector_flow::{
        Authorize, Capture, ClientAuthenticationToken, CreateConnectorCustomer, RSync, Refund,
        RepeatPayment, SetupMandate, Void,
    },
    connector_types::{
        BillingDescriptor, ClientAuthenticationTokenData, ClientAuthenticationTokenRequestData,
        ConnectorCustomerData, ConnectorCustomerResponse,
        ConnectorSpecificClientAuthenticationResponse, MandateReference,
        PayloadClientAuthenticationResponse as PayloadClientAuthenticationResponseDomain,
        PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData, PaymentsCaptureData,
        PaymentsResponseData, RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData,
        ResponseId, SetupMandateRequestData,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    payment_method_data::{BankDebitData, PaymentMethodData, PaymentMethodDataTypes},
    router_data::{
        AdditionalPaymentMethodConnectorResponse, ConnectorResponseData, ConnectorSpecificConfig,
        ErrorResponse,
    },
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeOptionInterface, Secret};
use serde::{Deserialize, Serialize};

use super::{requests, responses};
use crate::connectors::payload::{Payload, PayloadAmountConvertor, PayloadRouterData};
use crate::types::ResponseRouterData;

pub use super::requests::{
    PayloadCaptureRequest, PayloadCardsRequestData, PayloadCustomerRequest, PayloadPaymentsRequest,
    PayloadRefundRequest, PayloadRepeatPaymentRequest, PayloadVoidRequest,
};
pub use super::responses::{
    PayloadAuthorizeResponse, PayloadCaptureResponse, PayloadCustomerResponse,
    PayloadErrorResponse, PayloadEventDetails, PayloadPSyncResponse, PayloadPaymentsResponse,
    PayloadRSyncResponse, PayloadRefundResponse, PayloadRepeatPaymentResponse,
    PayloadSetupMandateResponse, PayloadVoidResponse, PayloadWebhookEvent, PayloadWebhooksTrigger,
};

mod common;
mod psync;
mod refund;
mod rsync;
mod utils;
mod void;
mod webhooks;

pub use common::*;
use utils::*;
pub use webhooks::*;

#[allow(clippy::too_many_arguments)]
fn build_payload_bank_account_request_data<T: PaymentMethodDataTypes>(
    bank_debit_data: &BankDebitData,
    connector_config: &ConnectorSpecificConfig,
    currency: enums::Currency,
    amount: StringMajorUnit,
    capture_method: Option<enums::CaptureMethod>,
    resource_common_data: &PaymentFlowData,
    metadata: Option<&serde_json::Value>,
    billing_descriptor: Option<&BillingDescriptor>,
) -> Result<PayloadCardsRequestData<T>, Error> {
    match bank_debit_data {
        BankDebitData::AchBankDebit {
            account_number,
            routing_number,
            bank_account_holder_name,
            card_holder_name,
            bank_type,
            bank_holder_type,
            ..
        } => {
            let payload_auth = PayloadAuth::try_from((connector_config, currency))?;

            let account_holder = bank_account_holder_name
                .clone()
                .or_else(|| card_holder_name.clone())
                .or_else(|| resource_common_data.get_billing_full_name().ok())
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: "bank_account_holder_name",
                    context: Default::default(),
                })?;

            let account_type = match bank_type {
                Some(enums::BankType::Savings) => requests::PayloadBankAccountType::Savings,
                Some(enums::BankType::Checking) | None => {
                    requests::PayloadBankAccountType::Checking
                }
                Some(enums::BankType::Transmission)
                | Some(enums::BankType::Current)
                | Some(enums::BankType::Bond)
                | Some(enums::BankType::SubscriptionShare)
                | Some(enums::BankType::Salary)
                | Some(enums::BankType::Payment) => {
                    Err(error_stack::report!(IntegrationError::NotSupported {
                        message: format!(
                            "Bank type {:?} is not supported for ACH bank debit",
                            bank_type
                        ),
                        connector: "Payload",
                        context: Default::default(),
                    }))?
                }
            };

            // Mirror hyperswitch: derive account_class from the bank holder type
            // (serialised even when absent, matching the reference `"account_class": null`).
            let account_class = match bank_holder_type {
                Some(enums::BankHolderType::Business) => Some(requests::PayloadAccClass::Business),
                Some(enums::BankHolderType::Personal) => Some(requests::PayloadAccClass::Personal),
                None => None,
            };

            let bank = requests::PayloadBank {
                bank_account: requests::PayloadBankAccountInner {
                    account_class,
                    account_currency: currency.to_string(),
                    account_number: account_number.clone(),
                    account_type,
                    routing_number: routing_number.clone(),
                },
                account_holder,
            };

            // Billing address nested inside `payment_method` (mirrors the card builder
            // and the hyperswitch reference body).
            let billing_addr = resource_common_data.get_billing_address()?;
            let billing_address = Some(requests::BillingAddress {
                city: resource_common_data.get_billing_city()?,
                country_code: resource_common_data.get_billing_country()?,
                postal_code: billing_addr.zip.clone().ok_or(
                    IntegrationError::MissingRequiredField {
                        field_name: "billing.address.zip",
                        context: IntegrationErrorContext {
                            additional_context: Some(
                                "payload bank_debit authorize: billing address postal_code (zip) is required by the Payload /transactions API"
                                    .to_owned(),
                            ),
                            ..Default::default()
                        },
                    },
                )?,
                state_province: billing_addr.get_optional_state().ok_or(
                    IntegrationError::MissingRequiredField {
                        field_name: "billing.address.state",
                        context: IntegrationErrorContext {
                            additional_context: Some(
                                "payload bank_debit authorize: billing address state is required by the Payload /transactions API"
                                    .to_owned(),
                            ),
                            ..Default::default()
                        },
                    },
                )?,
                street_address: resource_common_data.get_billing_line1()?,
            });

            let status = if is_manual_capture(capture_method) {
                Some(responses::PayloadPaymentStatus::Authorized)
            } else {
                None
            };

            Ok(PayloadCardsRequestData {
                amount,
                payment_method: requests::PayloadPaymentMethod {
                    method: requests::PayloadPaymentMethods::BankAccount(bank),
                    billing_address,
                    keep_active: false,
                },
                transaction_types: requests::TransactionTypes::Payment,
                status,
                processing_id: get_processing_account_id_from_metadata(metadata)
                    .or(payload_auth.processing_account_id),
                customer_id: resource_common_data.connector_customer.clone(),
                description: resource_common_data.description.clone(),
                descriptor: get_description_from_billing_descriptor(billing_descriptor),
                attrs: get_filtered_metadata(metadata),
            })
        }
        BankDebitData::SepaBankDebit { .. }
        | BankDebitData::SepaGuaranteedBankDebit { .. }
        | BankDebitData::BecsBankDebit { .. }
        | BankDebitData::EftBankDebit { .. }
        | BankDebitData::BacsBankDebit { .. } => Err(IntegrationError::NotImplemented(
            domain_types::utils::get_unimplemented_payment_method_error_message("Payload"),
            Default::default(),
        )
        .into()),
    }
}

// TryFrom implementations for request bodies

// SetupMandate request
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PayloadRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PayloadCardsRequestData<T>
{
    type Error = Error;

    fn try_from(
        item: PayloadRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let metadata = router_data.request.metadata.clone().expose_option();

        match router_data
            .request
            .money
            .as_ref()
            .map(|money| money.amount())
        {
            Some(amount) if amount > common_utils::types::MinorUnit::zero() => {
                Err(IntegrationError::FlowNotSupported {
                    flow: "Setup mandate with non zero amount".to_string(),
                    connector: "Payload".to_string(),
                    context: Default::default(),
                }
                .into())
            }
            // NOTE: prism's SetupMandate is card-only today. If an ACH (bank
            // account) setup-mandate flow is ever added, its /payment_methods
            // request must NOT carry description/descriptor/attrs (HS PR #12710).
            _ => build_payload_card_request_data(
                &router_data.request.payment_method_data,
                &router_data.connector_config,
                router_data.request.currency,
                StringMajorUnit::zero(),
                &router_data.resource_common_data,
                None,
                true,
                metadata.as_ref(),
                router_data.request.billing_descriptor.as_ref(),
            ),
        }
    }
}

// Authorize request
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PayloadRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PayloadPaymentsRequest<T>
{
    type Error = Error;

    fn try_from(
        item: PayloadRouterData<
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
        let metadata = router_data.request.metadata.clone().expose_option();

        // Convert amount using PayloadAmountConvertor
        let amount = PayloadAmountConvertor::convert(&router_data.request.money)?;

        match &router_data.request.payment_method_data {
            PaymentMethodData::Card(_) => {
                let is_mandate = router_data.request.is_mandate_payment();

                let payment_data = build_payload_card_request_data(
                    &router_data.request.payment_method_data,
                    &router_data.connector_config,
                    router_data.request.currency,
                    amount,
                    &router_data.resource_common_data,
                    router_data.request.capture_method,
                    is_mandate,
                    metadata.as_ref(),
                    router_data.request.billing_descriptor.as_ref(),
                )?;

                Ok(Self::PayloadPaymentRequest(Box::new(payment_data)))
            }
            PaymentMethodData::BankDebit(bank_debit_data) => {
                let payment_data = build_payload_bank_account_request_data(
                    bank_debit_data,
                    &router_data.connector_config,
                    router_data.request.currency,
                    amount,
                    router_data.request.capture_method,
                    &router_data.resource_common_data,
                    metadata.as_ref(),
                    router_data.request.billing_descriptor.as_ref(),
                )?;

                Ok(Self::PayloadPaymentRequest(Box::new(payment_data)))
            }
            // Payload connector supports GooglePay and ApplePay wallets, but not yet integrated
            PaymentMethodData::Wallet(wallet_data) => match wallet_data {
                domain_types::payment_method_data::WalletData::GooglePay(_)
                | domain_types::payment_method_data::WalletData::ApplePay(_) => {
                    Err(IntegrationError::NotImplemented(
                        "Payment method".to_string(),
                        Default::default(),
                    )
                    .into())
                }
                _ => Err(IntegrationError::NotSupported {
                    message: "Wallet".to_string(),
                    connector: "Payload",
                    context: Default::default(),
                }
                .into()),
            },
            // Payload.js Secure Inputs return a payment_method_id (pm_xxx) that is
            // sent server-side to /transactions as a top-level `payment_method_id`
            // form field — same wire shape as the repeat-payment path.
            // Docs: https://docs.payload.com/ui/payloadjs/secure-input/handle-results/
            PaymentMethodData::PaymentMethodToken(t) => {
                let token = t.token.clone();

                let status = if is_manual_capture(router_data.request.capture_method) {
                    Some(responses::PayloadPaymentStatus::Authorized)
                } else {
                    None
                };

                Ok(Self::PayloadCardTokenRequest(Box::new(
                    requests::PayloadCardTokenRequestData {
                        amount,
                        transaction_types: requests::TransactionTypes::Payment,
                        payment_method_id: token,
                        status,
                    },
                )))
            }
            _ => Err(IntegrationError::NotSupported {
                message: "Payment method".to_string(),
                connector: "Payload",
                context: Default::default(),
            }
            .into()),
        }
    }
}

// Capture request
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PayloadRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for PayloadCaptureRequest
{
    type Error = Error;

    fn try_from(
        _item: PayloadRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            status: responses::PayloadPaymentStatus::Processed,
        })
    }
}

// RepeatPayment request - for recurring/mandate payments
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PayloadRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                domain_types::connector_types::RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PayloadRepeatPaymentRequest<T>
{
    type Error = Error;

    fn try_from(
        item: PayloadRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                domain_types::connector_types::RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        // Convert amount using PayloadAmountConvertor
        let amount = PayloadAmountConvertor::convert(&router_data.request.money)?;

        // For manual capture, set status to "authorized"
        let status = if is_manual_capture(router_data.request.capture_method) {
            Some(responses::PayloadPaymentStatus::Authorized)
        } else {
            None
        };

        // RepeatPayment flow requires a mandate reference
        let mandate_id = match &router_data.request.mandate_reference {
            domain_types::connector_types::MandateReferenceId::ConnectorMandateId(
                connector_mandate_ref,
            ) => connector_mandate_ref.get_connector_mandate_id().ok_or(
                IntegrationError::MissingRequiredField {
                    field_name: "connector_mandate_id",
                    context: Default::default(),
                },
            )?,
            _ => {
                return Err(IntegrationError::MissingRequiredField {
                    field_name: "connector_mandate_id for RepeatPayment",
                    context: Default::default(),
                }
                .into())
            }
        };

        let metadata = router_data.request.metadata.clone().expose_option();
        let processing_id = get_processing_account_id_from_metadata(metadata.as_ref());

        Ok(Self::PayloadMandateRequest(Box::new(
            requests::PayloadMandateRequestData {
                amount,
                transaction_types: requests::TransactionTypes::Payment,
                payment_method_id: Secret::new(mandate_id),
                status,
                processing_id,
                description: router_data.resource_common_data.description.clone(),
                descriptor: get_description_from_billing_descriptor(
                    router_data.request.billing_descriptor.as_ref(),
                ),
                attrs: get_filtered_metadata(metadata.as_ref()),
            },
        )))
    }
}

// TryFrom implementations for response bodies

impl From<responses::PayloadPaymentStatus> for common_enums::AttemptStatus {
    fn from(item: responses::PayloadPaymentStatus) -> Self {
        match item {
            responses::PayloadPaymentStatus::Authorized => Self::Authorized,
            responses::PayloadPaymentStatus::Processed => Self::Charged,
            responses::PayloadPaymentStatus::Processing => Self::Pending,
            responses::PayloadPaymentStatus::Rejected
            | responses::PayloadPaymentStatus::Declined => Self::Failure,
            responses::PayloadPaymentStatus::Voided => Self::Voided,
        }
    }
}

// Authorize response
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<PayloadPaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = ResponseError;

    fn try_from(
        item: ResponseRouterData<PayloadPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let is_mandate_payment = item.router_data.request.is_mandate_payment();
        Ok(handle_payment_response(
            item.response,
            item.router_data,
            item.http_code,
            is_mandate_payment,
        ))
    }
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Payload<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Payload),
    flow: SetupMandate,
    source: responses::PayloadPaymentStatus,
    mapping: |_status| {
        responses::PayloadPaymentStatus::Processed => success(Charged),
        responses::PayloadPaymentStatus::Authorized | responses::PayloadPaymentStatus::Processing => non_terminal(Pending),
        responses::PayloadPaymentStatus::Voided | responses::PayloadPaymentStatus::Declined | responses::PayloadPaymentStatus::Rejected => failure(Failure),
    },
    runtime: {
        request: SetupMandateRequestData<T>,
        response: PayloadPaymentsResponse,
        source: |_, _, response, _| {
            let PayloadPaymentsResponse::PayloadCardsResponse(data) = response;
            Ok(data.status)
        },
    },
}

// SetupMandate response
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<PayloadPaymentsResponse, Self>>
    for RouterDataV2<
        SetupMandate,
        PaymentFlowData,
        SetupMandateRequestData<T>,
        PaymentsResponseData,
    >
{
    type Error = ResponseError;

    fn try_from(
        item: ResponseRouterData<PayloadPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // SetupMandate is always a mandate payment
        Ok(handle_payment_response(
            item.response,
            item.router_data,
            item.http_code,
            true,
        ))
    }
}

// RepeatPayment response - for recurring/mandate payments
impl<
        T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize + Serialize,
    > TryFrom<ResponseRouterData<PayloadPaymentsResponse, Self>>
    for RouterDataV2<
        RepeatPayment,
        PaymentFlowData,
        domain_types::connector_types::RepeatPaymentData<T>,
        PaymentsResponseData,
    >
{
    type Error = ResponseError;

    fn try_from(
        item: ResponseRouterData<PayloadPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // RepeatPayment must return mandate_reference so HS's payment_response post-processing
        // can populate `mandate_reference_id` on the payment_attempt row.
        // See: hyperswitch/crates/router/src/core/payments/operations/payment_response.rs:3330
        // (HS legacy treats RepeatPayment as Authorize-with-mandate and extracts
        // `response.connector_payment_method_id` into MandateReference — we mirror that here).
        Ok(handle_payment_response(
            item.response,
            item.router_data,
            item.http_code,
            true,
        ))
    }
}

// Capture response
domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Payload<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Payload),
    flow: Capture,
    source: responses::PayloadPaymentStatus,
    mapping: |_status| {
        responses::PayloadPaymentStatus::Processed => success(Charged),
        responses::PayloadPaymentStatus::Processing => non_terminal(Pending),
        responses::PayloadPaymentStatus::Declined | responses::PayloadPaymentStatus::Rejected => failure(Failure),
        responses::PayloadPaymentStatus::Voided => failure(CaptureFailed),
        responses::PayloadPaymentStatus::Authorized => non_terminal(Pending),
    },
    runtime: {
        request: PaymentsCaptureData,
        response: PayloadPaymentsResponse,
        source: |_common, _request, response, _http_code| {
            let PayloadPaymentsResponse::PayloadCardsResponse(data) = response;
            Ok(data.status)
        },
    },
}

impl TryFrom<ResponseRouterData<PayloadPaymentsResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = ResponseError;

    fn try_from(
        item: ResponseRouterData<PayloadPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Ok(handle_payment_response(
            item.response,
            item.router_data,
            item.http_code,
            false,
        ))
    }
}

// Refund status conversion
impl From<responses::RefundStatus> for enums::RefundStatus {
    fn from(item: responses::RefundStatus) -> Self {
        match item {
            responses::RefundStatus::Processed => Self::Success,
            responses::RefundStatus::Processing => Self::Pending,
            responses::RefundStatus::Declined | responses::RefundStatus::Rejected => Self::Failure,
        }
    }
}

// Webhook helper function to parse incoming webhook events
pub fn parse_webhook_event(
    body: &[u8],
) -> Result<PayloadWebhookEvent, error_stack::Report<IntegrationError>> {
    serde_json::from_slice::<PayloadWebhookEvent>(body).change_context(
        IntegrationError::NotImplemented(
            "webhook body decoding failed".to_string(),
            Default::default(),
        ),
    )
}

// ClientAuthenticationToken request — POST /access_tokens
#[derive(Debug, Serialize)]
pub struct PayloadClientAuthRequest {
    #[serde(rename = "type")]
    pub token_type: String,
    pub intent: PayloadClientAuthIntent,
}

#[derive(Debug, Serialize)]
pub struct PayloadClientAuthIntent {
    pub payment_form: PayloadClientAuthPaymentForm,
}

#[derive(Debug, Serialize)]
pub struct PayloadClientAuthPaymentForm {
    pub payment: PayloadClientAuthPayment,
}

#[derive(Debug, Serialize)]
pub struct PayloadClientAuthPayment {
    pub amount: StringMajorUnit,
    pub description: String,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PayloadRouterData<
            RouterDataV2<
                ClientAuthenticationToken,
                MerchantAuthenticationFlowData,
                ClientAuthenticationTokenRequestData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PayloadClientAuthRequest
{
    type Error = Error;
    fn try_from(
        item: PayloadRouterData<
            RouterDataV2<
                ClientAuthenticationToken,
                MerchantAuthenticationFlowData,
                ClientAuthenticationTokenRequestData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;

        let amount = PayloadAmountConvertor::convert(&router_data.request.money)?;

        let description = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        Ok(Self {
            token_type: "client".to_string(),
            intent: PayloadClientAuthIntent {
                payment_form: PayloadClientAuthPaymentForm {
                    payment: PayloadClientAuthPayment {
                        amount,
                        description,
                    },
                },
            },
        })
    }
}

// ClientAuthenticationToken response
#[derive(Debug, Deserialize, Serialize)]
pub struct PayloadClientAuthResponse {
    pub id: Secret<String>,
}

impl TryFrom<ResponseRouterData<PayloadClientAuthResponse, Self>>
    for RouterDataV2<
        ClientAuthenticationToken,
        MerchantAuthenticationFlowData,
        ClientAuthenticationTokenRequestData,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PayloadClientAuthResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;

        let session_data = ClientAuthenticationTokenData::ConnectorSpecific(Box::new(
            ConnectorSpecificClientAuthenticationResponse::Payload(
                PayloadClientAuthenticationResponseDomain {
                    client_token: response.id,
                },
            ),
        ));

        Ok(Self {
            response: Ok(PaymentsResponseData::ClientAuthenticationTokenResponse {
                session_data,
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}

// ===== CREATE CONNECTOR CUSTOMER =====
// Mirrors the hyperswitch reference at
// hyperswitch/crates/hyperswitch_connectors/src/connectors/payload/transformers.rs
// (TryFrom<&ConnectorCustomerRouterData> for CustomerRequest). UCS wires this
// ahead of Authorize via ValidationTrait::should_create_connector_customer().
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PayloadRouterData<
            RouterDataV2<
                CreateConnectorCustomer,
                PaymentFlowData,
                ConnectorCustomerData,
                ConnectorCustomerResponse,
            >,
            T,
        >,
    > for PayloadCustomerRequest
{
    type Error = Error;

    fn try_from(
        item: PayloadRouterData<
            RouterDataV2<
                CreateConnectorCustomer,
                PaymentFlowData,
                ConnectorCustomerData,
                ConnectorCustomerResponse,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        let email = router_data.request.get_email()?;
        let name = router_data.request.get_name()?;

        let primary_processing_id =
            PayloadAuthType::try_from(&router_data.connector_config)?.primary_processing_id();

        Ok(Self {
            // `keep_active` controls whether the saved payment methods on this
            // customer stay active. UCS calls CreateConnectorCustomer ahead of
            // Authorize before we know if this is a mandate, so default to
            // false (one-time). Subsequent Authorize-time `keep_active` is set
            // independently on the transaction request.
            keep_active: false,
            email,
            name,
            primary_processing_id,
        })
    }
}

impl TryFrom<ResponseRouterData<PayloadCustomerResponse, Self>>
    for RouterDataV2<
        CreateConnectorCustomer,
        PaymentFlowData,
        ConnectorCustomerData,
        ConnectorCustomerResponse,
    >
{
    type Error = ResponseError;

    fn try_from(
        item: ResponseRouterData<PayloadCustomerResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            response: Ok(ConnectorCustomerResponse {
                connector_customer_id: item.response.id,
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Payload<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Payload),
    flow: Authorize,
    source: responses::PayloadPaymentStatus,
    mapping: |_status| {
        responses::PayloadPaymentStatus::Authorized => success(Authorized),
        responses::PayloadPaymentStatus::Declined => failure(Failure),
        responses::PayloadPaymentStatus::Processed => success(Charged),
        responses::PayloadPaymentStatus::Processing => non_terminal(Pending),
        responses::PayloadPaymentStatus::Rejected => failure(Failure),
        responses::PayloadPaymentStatus::Voided => non_terminal(Voided),
    },
    runtime: {
        request: PaymentsAuthorizeData<T>,
        response: PayloadPaymentsResponse,
        source: |_resource_common_data, _request, response, _http_status_code| {
            let PayloadPaymentsResponse::PayloadCardsResponse(data) = response;
            Ok(data.status)
        },
    },
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Payload<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Payload),
    flow: RepeatPayment,
    source: responses::PayloadPaymentStatus,
    mapping: |_status| {
        responses::PayloadPaymentStatus::Authorized => non_terminal(Authorized),
        responses::PayloadPaymentStatus::Declined => failure(Failure),
        responses::PayloadPaymentStatus::Processed => success(Charged),
        responses::PayloadPaymentStatus::Processing => non_terminal(Pending),
        responses::PayloadPaymentStatus::Rejected => failure(Failure),
        responses::PayloadPaymentStatus::Voided => non_terminal(Voided),
    },
    runtime: {
        request: domain_types::connector_types::RepeatPaymentData<T>,
        response: PayloadPaymentsResponse,
        source: |_resource_common_data, _request, response, _http_status_code| {
            let PayloadPaymentsResponse::PayloadCardsResponse(data) = response;
            Ok(data.status)
        },
    },
}
