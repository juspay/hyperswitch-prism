use common_enums::enums::{self, AttemptStatus, CountryAlpha2};
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    ext_traits::Encode,
    pii,
    request::Method,
    types::{FloatMajorUnit, FloatMajorUnitForConnector, MinorUnit, Money, StringMajorUnit},
};
use domain_types::{
    connector_flow::{
        Authorize, Capture, MandateRevoke, Refund, RepeatPayment, SetupMandate, Void,
    },
    connector_types::{
        ConnectorEnum, MandateReference, MandateReferenceId, MandateRevokeRequestData,
        MandateRevokeResponseData, PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData,
        PaymentsCaptureData, PaymentsResponseData, RefundFlowData, RefundSyncData, RefundsData,
        RefundsResponseData, RepeatPaymentData, ResponseId, SetupMandateRequestData,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    mandates::MandateDataType,
    payment_address::AddressDetails,
    payment_method_data::{
        ApplePayPaymentData, GooglePayPaymentMethodInfo, GpayEncryptedTokenizationData,
        GpayTokenizationData, PaymentMethodData, PaymentMethodDataTypes, RawCardNumber, WalletData,
    },
    router_data::{
        AdditionalPaymentMethodConnectorResponse, ConnectorResponseData, ConnectorSpecificConfig,
        ErrorResponse, FlowStatus,
    },
    router_data_v2::RouterDataV2,
    router_response_types::RedirectForm,
    types::PaymentMethodDataType,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use crate::{types::ResponseRouterData, utils};

use super::NoonRouterData;

mod common;
mod refund;
mod rsync;
mod void;
mod webhooks;

pub use common::*;
pub use refund::*;
pub use rsync::*;
pub use void::*;
pub use webhooks::*;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        NoonRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for NoonPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        data: NoonRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let item = &data.router_data;

        // Refusals come first so that no request is built for an input Noon cannot take:
        // capture method, then payment method, and only then the missing-field checks, so a
        // payment method Noon does not accept is reported as such rather than as a missing
        // order_category / description.
        let payment_action = get_noon_payment_action(
            item.request.capture_method,
            item.request.money.amount() == MinorUnit::zero(),
        )?;

        // 3DS: Noon runs its own 3DS and decides enrolment itself, so there is no
        // `is_three_ds` branch here; an enrolled card comes back 3DS_ENROLL_INITIATED with a
        // `checkoutData.postUrl` redirect. Externally authenticated 3DS data
        // (`authentication_data`: CAVV/ECI) is deliberately not forwarded: the INITIATE
        // order API documents no input field for it (Hyperswitch ignores it for Noon too).
        let payment_data = build_noon_payment_data(
            &item.request.payment_method_data,
            &item.resource_common_data,
            item.request.router_return_url.clone(),
        )?;

        // A blank order_category is treated as absent rather than sent as "".
        let category = item
            .request
            .order_category
            .clone()
            .filter(|category| !category.trim().is_empty())
            .ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingRequiredField {
                    field_name: "order_category",
                    context: IntegrationErrorContext {
                        suggested_action: Some(
                            "Pass order_category with an order category configured on the Noon \
                         business (for example \"pay\")"
                                .to_string(),
                        ),
                        doc_url: Some(NOON_DOCS_URL.to_string()),
                        additional_context: Some(
                            "Noon requires order.category on every INITIATE order".to_string(),
                        ),
                    },
                })
            })?;
        let name = get_noon_order_name(&item.resource_common_data)?;

        let amount = data
            .connector
            .amount_converter
            .convert(&item.request.money)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Check that the amount is valid for the currency".to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "failed to convert the amount to Noon's major-unit string".to_string(),
                    ),
                },
            })?;

        let billing =
            get_optional_billing_address(&item.resource_common_data).map(|address| NoonBilling {
                address: NoonBillingAddress {
                    street: address.line1.clone(),
                    street2: address.line2.clone(),
                    city: address.city.clone(),
                    // If state is passed in request, country becomes mandatory, keep a check while debugging failed payments
                    state_province: address.get_optional_state(),
                    country: address.country,
                    postal_code: address.zip.clone(),
                },
            });

        // Customer-initiated transaction that stores the card for later merchant-initiated
        // charges: only when the request carries mandate details with a mandate amount, because
        // Noon rejects a subscription without subscription.maxAmount (5105). setup_future_usage
        // OFF_SESSION alone is a plain INITIATE (Hyperswitch parity). Mandate details without an
        // amount are refused before any request is sent.
        let subscription = match item.request.setup_mandate_details.as_ref() {
            None => None,
            Some(mandate_data) => {
                let mandate_amount = mandate_data
                    .mandate_type
                    .as_ref()
                    .and_then(|mandate_type| match mandate_type {
                        MandateDataType::SingleUse(amount_data) => Some(amount_data),
                        MandateDataType::MultiUse(amount_data) => amount_data.as_ref(),
                    })
                    .ok_or_else(|| {
                        error_stack::report!(IntegrationError::MissingRequiredField {
                            field_name: "setup_mandate_details.mandate_type",
                            context: IntegrationErrorContext {
                                suggested_action: Some(
                                    "Pass setup_mandate_details.mandate_type with a mandate \
                                     amount (single_use, or multi_use with an amount); Noon \
                                     requires it as subscription.maxAmount"
                                        .to_string(),
                                ),
                                doc_url: Some(NOON_DOCS_URL.to_string()),
                                additional_context: Some(
                                    "Noon rejects a subscription order without \
                                     subscription.maxAmount"
                                        .to_string(),
                                ),
                            },
                        })
                    })?;
                let max_amount = data
                    .connector
                    .amount_converter
                    .convert(&mandate_amount.money)
                    .change_context(IntegrationError::RequestEncodingFailed {
                        context: IntegrationErrorContext {
                            suggested_action: Some(
                                "Check that the mandate amount is valid for its currency"
                                    .to_string(),
                            ),
                            doc_url: None,
                            additional_context: Some(
                                "failed to convert the mandate amount to Noon \
                                 subscription.maxAmount"
                                    .to_string(),
                            ),
                        },
                    })?;
                Some(NoonSubscriptionData {
                    subscription_type: NoonSubscriptionType::Unscheduled,
                    name: name.clone(),
                    max_amount: Some(max_amount),
                })
            }
        };
        let tokenize_c_c = subscription.is_some().then_some(true);

        let order = NoonOrder {
            amount,
            currency: Some(item.request.money.currency()),
            channel: NoonChannels::Web,
            category: Some(category),
            reference: item
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            name,
            nvp: item
                .request
                .metadata
                .as_ref()
                .map(|m| NoonOrderNvp::new(m.peek())),
            ip_address: item.request.get_ip_address_as_optional(),
        };

        Ok(Self {
            api_operation: NoonApiOperations::Initiate,
            order,
            billing,
            configuration: NoonConfiguration {
                payment_action,
                return_url: item.request.router_return_url.clone(),
                tokenize_c_c,
            },
            payment_data,
            subscription,
        })
    }
}

// Auth Struct
pub struct NoonAuthType {
    pub(super) api_key: Secret<String>,
    pub(super) application_identifier: Secret<String>,
    pub(super) business_identifier: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for NoonAuthType {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Noon {
                api_key,
                application_identifier,
                business_identifier,
                ..
            } => Ok(Self {
                api_key: api_key.to_owned(),
                application_identifier: application_identifier.to_owned(),
                business_identifier: business_identifier.to_owned(),
            }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            }
            .into()),
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        NoonRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for NoonPaymentsActionRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        data: NoonRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let item = &data.router_data;
        // The order id from Authorize (result.order.id) is required; refuse before building
        // the request when it is absent.
        let order = NoonActionOrder {
            id: item
                .request
                .connector_transaction_id
                .get_connector_transaction_id()
                .change_context(IntegrationError::MissingRequiredField {
                    field_name: "connector_transaction_id",
                    context: IntegrationErrorContext {
                        suggested_action: Some(
                            "Pass the connector_transaction_id (Noon result.order.id) returned \
                             by Authorize"
                                .to_string(),
                        ),
                        doc_url: Some(NOON_DOCS_URL.to_string()),
                        additional_context: Some(
                            "Noon CAPTURE requires order.id of an AUTHORIZED order".to_string(),
                        ),
                    },
                })?,
        };
        // Partial capture is allowed: Noon reports PARTIALLY_CAPTURED for an amount below
        // the authorized total.
        let amount = data
            .connector
            .amount_converter
            .convert(&item.request.capture_money)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Check that the capture amount is valid for the currency".to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "failed to convert the capture amount to Noon's major-unit string"
                            .to_string(),
                    ),
                },
            })?;
        let transaction = NoonActionTransaction {
            amount,
            currency: item.request.capture_money.currency(),
            transaction_reference: None,
        };
        Ok(Self {
            api_operation: NoonApiOperations::Capture,
            order,
            transaction,
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonRevokeMandateRequest {
    api_operation: NoonApiOperations,
    subscription: NoonSubscriptionObject,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        NoonRouterData<
            RouterDataV2<
                MandateRevoke,
                PaymentFlowData,
                MandateRevokeRequestData,
                MandateRevokeResponseData,
            >,
            T,
        >,
    > for NoonRevokeMandateRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: NoonRouterData<
            RouterDataV2<
                MandateRevoke,
                PaymentFlowData,
                MandateRevokeRequestData,
                MandateRevokeResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            api_operation: NoonApiOperations::CancelSubscription,
            subscription: NoonSubscriptionObject {
                identifier: item.router_data.request.mandate_id,
            },
        })
    }
}
#[derive(Debug, Deserialize, Serialize)]
pub enum NoonRevokeStatus {
    Cancelled,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct NoonCancelSubscriptionObject {
    status: NoonRevokeStatus,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct NoonRevokeMandateResult {
    subscription: NoonCancelSubscriptionObject,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct NoonRevokeMandateResponse {
    result: NoonRevokeMandateResult,
}

impl TryFrom<ResponseRouterData<NoonRevokeMandateResponse, Self>>
    for RouterDataV2<
        MandateRevoke,
        PaymentFlowData,
        MandateRevokeRequestData,
        MandateRevokeResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<NoonRevokeMandateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        match item.response.result.subscription.status {
            NoonRevokeStatus::Cancelled => Ok(Self {
                response: Ok(MandateRevokeResponseData {
                    mandate_status: common_enums::MandateStatus::Revoked,
                    status_code: item.http_code,
                }),
                ..item.router_data
            }),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonWebhookOrderId {
    pub order_id: u64,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonErrorResponse {
    pub result_code: u32,
    pub message: String,
    pub result_class: Option<u32>,
    pub class_description: Option<String>,
    pub action_hint: Option<String>,
    pub request_reference: Option<String>,
    /// Issuer / acquirer text, when Noon relays one.
    pub raw_external_message: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SetupMandateRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(NoonPaymentsRequest<T>);

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        NoonRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for SetupMandateRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        data: NoonRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let item = &data.router_data;

        // Refusals come first so that no request is built for an input Noon cannot take:
        // capture method, then payment method, and only then the missing-field checks, so a
        // payment method Noon does not accept is reported as such rather than as a missing
        // order_category / description.
        let payment_action = get_noon_payment_action(
            item.request.capture_method,
            item.request
                .money
                .as_ref()
                .is_some_and(|money| money.amount() == MinorUnit::zero()),
        )?;
        let payment_data = match &item.request.payment_method_data {
            PaymentMethodData::Wallet(WalletData::PaypalRedirect(_)) => Err(
                noon_payment_method_not_supported("PayPal for a mandate setup"),
            ),
            payment_method_data => build_noon_payment_data(
                payment_method_data,
                &item.resource_common_data,
                item.request.router_return_url.clone(),
            ),
        }?;

        // A blank order_category (request field or metadata) is treated as absent.
        let category = item
            .request
            .order_category
            .clone()
            .filter(|category| !category.trim().is_empty())
            .or_else(|| {
                item.request
                    .metadata
                    .as_ref()
                    .and_then(|metadata| metadata.peek().get("order_category"))
                    .and_then(|value| value.as_str())
                    .filter(|category| !category.trim().is_empty())
                    .map(|category| category.to_string())
            })
            .ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingRequiredField {
                    field_name: "order_category",
                    context: IntegrationErrorContext {
                        suggested_action: Some(
                            "Pass order_category (or metadata.order_category) with an order \
                             category configured on the Noon business (for example \"pay\")"
                                .to_string(),
                        ),
                        doc_url: Some(NOON_DOCS_URL.to_string()),
                        additional_context: Some(
                            "Noon requires order.category on every INITIATE order".to_string(),
                        ),
                    },
                })
            })?;
        // PaymentServiceSetupRecurringRequest has no description field and
        // PaymentFlowData.description is always None on this path, so Noon's mandatory
        // order.name is read from the request `metadata` JSON key `description`. The error
        // below names that key so a caller finds the contract the first time it misses it.
        let name = get_noon_order_name(&item.resource_common_data).or_else(|_| {
            item.request
                .metadata
                .as_ref()
                .and_then(|metadata| metadata.peek().get("description"))
                .and_then(|value| value.as_str())
                .and_then(normalize_noon_order_name)
                .ok_or_else(|| {
                    error_stack::report!(IntegrationError::MissingRequiredField {
                        field_name: "metadata.description",
                        context: IntegrationErrorContext {
                            suggested_action: Some(
                                "Noon requires order.name on every order and SetupRecurring has \
                                 no description field: pass it as the `description` key of the \
                                 request `metadata` JSON object, e.g. {\"description\": \"Card on file\"}"
                                    .to_string(),
                            ),
                            doc_url: Some(NOON_DOCS_URL.to_string()),
                            additional_context: None,
                        },
                    })
                })
        })?;
        let order_money = item.request.money.as_ref().ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "amount",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Pass the mandate-setup amount (zero is allowed for a card-on-file setup)"
                            .to_string(),
                    ),
                    doc_url: Some(NOON_DOCS_URL.to_string()),
                    additional_context: Some(
                        "Noon requires order.amount on the subscription CIT order".to_string(),
                    ),
                },
            })
        })?;
        let mandate_amount = item
            .request
            .setup_mandate_details
            .as_ref()
            .and_then(|mandate_data| mandate_data.mandate_type.as_ref())
            .and_then(|mandate_type| match mandate_type {
                MandateDataType::SingleUse(amount_data) => Some(amount_data),
                MandateDataType::MultiUse(amount_data) => amount_data.as_ref(),
            })
            .ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingRequiredField {
                    field_name: "setup_mandate_details.mandate_type",
                    context: IntegrationErrorContext {
                        suggested_action: Some(
                            "Pass setup_mandate_details.mandate_type with a mandate amount \
                             (single_use, or multi_use with an amount); Noon requires it as \
                             subscription.maxAmount"
                                .to_string(),
                        ),
                        doc_url: Some(NOON_DOCS_URL.to_string()),
                        additional_context: Some(
                            "Noon rejects a subscription order without subscription.maxAmount"
                                .to_string(),
                        ),
                    },
                })
            })?;

        let amount = data
            .connector
            .amount_converter
            .convert(order_money)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Check that the amount is valid for the currency".to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "failed to convert the amount to Noon's major-unit string".to_string(),
                    ),
                },
            })?;

        let ip_address = item.request.browser_info.as_ref().and_then(|browser_info| {
            browser_info
                .ip_address
                .map(|ip| Secret::new(ip.to_string()))
        });

        let billing =
            get_optional_billing_address(&item.resource_common_data).map(|address| NoonBilling {
                address: NoonBillingAddress {
                    street: address.line1.clone(),
                    street2: address.line2.clone(),
                    city: address.city.clone(),
                    state_province: address.get_optional_state(),
                    country: address.country,
                    postal_code: address.zip.clone(),
                },
            });

        // A mandate setup is always a subscription CIT, and Noon rejects a subscription
        // without subscription.maxAmount (5105); the mandate amount has no default.
        let max_amount = data
            .connector
            .amount_converter
            .convert(&mandate_amount.money)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Check that the mandate amount is valid for its currency".to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "failed to convert the mandate amount to Noon subscription.maxAmount"
                            .to_string(),
                    ),
                },
            })?;
        let subscription = NoonSubscriptionData {
            subscription_type: NoonSubscriptionType::Unscheduled,
            name: name.clone(),
            max_amount: Some(max_amount),
        };

        let order = NoonOrder {
            amount,
            currency: Some(order_money.currency()),
            channel: NoonChannels::Web,
            category: Some(category),
            reference: item
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            name,
            nvp: item
                .request
                .metadata
                .as_ref()
                .map(|m| NoonOrderNvp::new(m.peek())),
            ip_address,
        };

        Ok(Self(NoonPaymentsRequest {
            api_operation: NoonApiOperations::Initiate,
            order,
            billing,
            configuration: NoonConfiguration {
                payment_action,
                return_url: item.request.router_return_url.clone(),
                tokenize_c_c: Some(true),
            },
            payment_data,
            subscription: Some(subscription),
        }))
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupMandateResponse {
    pub result_code: Option<u32>,
    pub message: Option<String>,
    pub result_class: Option<u32>,
    pub class_description: Option<String>,
    pub action_hint: Option<String>,
    pub request_reference: Option<String>,
    pub result: NoonPaymentsResponseResult,
}

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<SetupMandateResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, SetupMandateRequestData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<SetupMandateResponse, Self>) -> Result<Self, Self::Error> {
        // Same mapping as every other Noon order response, including the mandate reference
        // from result.subscription.identifier and the 3DS redirect from checkoutData.
        let NoonPaymentsResponseOutcome {
            status,
            response,
            connector_response,
            amount_captured,
        } = map_noon_payments_response(
            item.response.result,
            &item.router_data.resource_common_data,
            item.http_code,
        );
        let resource_common_data = item.router_data.resource_common_data;
        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                connector_response: connector_response
                    .or(resource_common_data.connector_response.clone()),
                captured_money: amount_captured.or(resource_common_data.captured_money.clone()),
                ..resource_common_data
            },
            response,
            ..item.router_data
        })
    }
}

// RepeatPayment types - wrapper around NoonPaymentsRequest
#[derive(Debug, Serialize)]
pub struct NoonRepeatPaymentRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(pub NoonPaymentsRequest<T>);

#[derive(Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NoonRepeatPaymentResponse(pub NoonPaymentsResponse);

// TryFrom for NoonRepeatPaymentRequest - creates a payment using the saved mandate
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        NoonRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for NoonRepeatPaymentRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: NoonRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        // Refusals come first so that no request is built for an input Noon cannot take.
        let payment_action = get_noon_payment_action(
            router_data.request.capture_method,
            router_data.request.money.amount() == MinorUnit::zero(),
        )?;

        // A Noon MIT charges the subscription created by the mandate setup; Noon has no
        // network-transaction-id based MIT, so only the connector mandate id is usable.
        let payment_data = match &router_data.request.mandate_reference {
            MandateReferenceId::ConnectorMandateId(mandate_ids) => {
                let connector_mandate_id =
                    mandate_ids.get_connector_mandate_id().ok_or_else(|| {
                        error_stack::report!(IntegrationError::MissingRequiredField {
                            field_name: "connector_mandate_id",
                            context: IntegrationErrorContext {
                                suggested_action: Some(
                                    "Pass the connector_mandate_id returned by the Noon mandate \
                                 setup (result.subscription.identifier)"
                                        .to_string(),
                                ),
                                doc_url: Some(NOON_DOCS_URL.to_string()),
                                additional_context: Some(
                                    "Noon requires paymentData.data.subscriptionIdentifier on a \
                                 recurring charge"
                                        .to_string(),
                                ),
                            },
                        })
                    })?;
                NoonPaymentData::Subscription(NoonSubscription {
                    subscription_identifier: Secret::new(connector_mandate_id),
                })
            }
            MandateReferenceId::NetworkMandateId(_)
            | MandateReferenceId::NetworkTokenWithNTI(_) => {
                return Err(error_stack::report!(IntegrationError::NotSupported {
                    message: "network transaction id based recurring charge".to_string(),
                    connector: "Noon",
                    context: IntegrationErrorContext {
                        suggested_action: Some(
                            "Set up the mandate with Noon and charge it with the returned \
                             connector_mandate_id"
                                .to_string(),
                        ),
                        doc_url: Some(NOON_DOCS_URL.to_string()),
                        additional_context: Some(
                            "Noon recurring charges reference a Noon subscription identifier; \
                             Noon accepts no network transaction id"
                                .to_string(),
                        ),
                    },
                }));
            }
        };

        let name = get_noon_order_name(&router_data.resource_common_data)?;

        let amount = item
            .connector
            .amount_converter
            .convert(&router_data.request.money)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Check that the amount is valid for the currency".to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "failed to convert the amount to Noon's major-unit string".to_string(),
                    ),
                },
            })?;

        // Get IP address
        let ip_address = router_data.request.get_ip_address_as_optional();

        let channel = NoonChannels::Web;

        let billing =
            get_optional_billing_address(&router_data.resource_common_data).map(|address| {
                NoonBilling {
                    address: NoonBillingAddress {
                        street: address.line1.clone(),
                        street2: address.line2.clone(),
                        city: address.city.clone(),
                        state_province: address.get_optional_state(),
                        country: address.country,
                        postal_code: address.zip.clone(),
                    },
                }
            });

        // Noon doesn't accept currency and category in order for repeat payments using mandate
        let order = NoonOrder {
            amount,
            currency: None,
            channel,
            category: None,
            reference: router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            name,
            nvp: router_data
                .request
                .metadata
                .as_ref()
                .map(|m| NoonOrderNvp::new(m.peek())),
            ip_address,
        };

        Ok(Self(NoonPaymentsRequest {
            api_operation: NoonApiOperations::Initiate,
            order,
            billing,
            configuration: NoonConfiguration {
                payment_action,
                return_url: router_data.request.router_return_url.clone(),
                tokenize_c_c: None, // Already tokenized via mandate
            },
            payment_data,
            subscription: None, // Not needed for repeat payment using existing mandate
        }))
    }
}

// TryFrom for NoonRepeatPaymentResponse - the MIT order response is mapped exactly like every
// other Noon order response (status, failure predicate, mandate reference, connector response).
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<NoonRepeatPaymentResponse, Self>>
    for RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<NoonRepeatPaymentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let NoonPaymentsResponseOutcome {
            status,
            response,
            connector_response,
            amount_captured,
        } = map_noon_payments_response(
            item.response.0.result,
            &item.router_data.resource_common_data,
            item.http_code,
        );
        let resource_common_data = item.router_data.resource_common_data;
        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                connector_response: connector_response
                    .or(resource_common_data.connector_response.clone()),
                captured_money: amount_captured.or(resource_common_data.captured_money.clone()),
                ..resource_common_data
            },
            response,
            ..item.router_data
        })
    }
}
