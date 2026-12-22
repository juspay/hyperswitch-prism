use common_enums::Currency;
use common_utils::{ext_traits::ByteSliceExt, types::MinorUnit};
use domain_types::{
    connector_flow::RepeatPayment,
    connector_types::{
        EventType, MandateReferenceId, PaymentFlowData, PaymentWebhookReference,
        PaymentsResponseData, PaymentsSyncData, RepeatPaymentData, ResponseId,
        WebhookDetailsResponse, WebhookResourceReference,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext, WebhookError},
    payment_method_data::PaymentMethodDataTypes,
    router_data::{ConnectorSpecificConfig, ErrorResponse},
    router_data_v2::RouterDataV2,
};
use error_stack::{report, ResultExt};
use hyperswitch_masking::Secret;
use serde::{Deserialize, Serialize};

use crate::{connectors::hyperswitch::HyperswitchRouterData, types::ResponseRouterData};

mod common;
mod psync;
mod utils;
mod webhooks;

pub use common::*;
pub use psync::*;
use utils::*;
pub use webhooks::*;

// =============================================================================
// AUTH
// =============================================================================
pub struct HyperswitchAuthType {
    pub(super) api_key: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for HyperswitchAuthType {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Hyperswitch { api_key, .. } => Ok(Self {
                api_key: api_key.to_owned(),
            }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            }
            .into()),
        }
    }
}

// =============================================================================
// REQUEST: REPEAT PAYMENT (MIT recurring charge)  (POST /payments + recurring_details)
// =============================================================================
// RepeatPayment charges off-session against a payment method vaulted by a prior
// SetupMandate. Hyperswitch references its own vaulted payment method by id, so
// the request uses `recurring_details { type: "payment_method_id", data: "pm_..." }`
// together with the owning `customer_id` — NOT the `processor_payment_token`
// object (that form is for raw processor tokens and leaves Hyperswitch with no
// card data, which the underlying gateway rejects). See tech spec
// "RepeatPayment — Merchant-Initiated Recurring Charge (MIT)".
#[derive(Debug, Serialize)]
pub struct HyperswitchPaymentMethodIdRecurringDetails {
    #[serde(rename = "type")]
    pub recurring_type: String,
    pub data: String,
}

#[derive(Debug, Serialize)]
pub struct HyperswitchRepeatPaymentRequest {
    pub amount: MinorUnit,
    pub currency: Currency,
    pub confirm: bool,
    pub off_session: bool,
    pub customer_id: String,
    pub recurring_details: HyperswitchPaymentMethodIdRecurringDetails,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        HyperswitchRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for HyperswitchRepeatPaymentRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: HyperswitchRouterData<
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

        let amount = item
            .connector
            .amount_converter
            .convert(&router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "hyperswitch repeat payment: failed to convert amount to minor units"
                            .to_owned(),
                    ),
                    ..Default::default()
                },
            })?;

        // The vaulted payment-method id comes from the mandate reference
        // established by a prior SetupMandate (the connector maps Hyperswitch's
        // `payment_method_id` into `connector_mandate_id`). Only a connector
        // mandate id is supported here.
        let payment_method_id = match &router_data.request.mandate_reference {
            MandateReferenceId::ConnectorMandateId(connector_mandate) => connector_mandate
                .get_connector_mandate_id()
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: "connector_mandate_id",
                    context: Default::default(),
                })?,
            MandateReferenceId::NetworkMandateId(_)
            | MandateReferenceId::NetworkTokenWithNTI(_) => {
                return Err(IntegrationError::NotImplemented(
                    "hyperswitch repeat payment only supports connector mandate id references"
                        .to_string(),
                    Default::default(),
                )
                .into())
            }
        };

        // Hyperswitch requires the owning `customer_id` to charge a vaulted
        // payment method off-session. Mirror SetupMandate's resolution.
        let customer_id = router_data
            .resource_common_data
            .customer_id
            .as_ref()
            .map(|id| id.get_string_repr().to_string())
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "customer_id",
                context: Default::default(),
            })?;

        Ok(Self {
            amount,
            currency: router_data.request.currency,
            confirm: true,
            off_session: true,
            customer_id,
            recurring_details: HyperswitchPaymentMethodIdRecurringDetails {
                recurring_type: "payment_method_id".to_string(),
                data: payment_method_id,
            },
        })
    }
}
pub type HyperswitchRepeatPaymentResponse = HyperswitchPaymentsResponse;

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<HyperswitchPaymentsResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<HyperswitchPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;
        let is_auto_capture = router_data.request.is_auto_capture();
        let status = map_intent_status(&response.status, is_auto_capture);
        let payment_response = build_payments_response(response, http_code, status);
        Ok(Self {
            response: payment_response,
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}

// =============================================================================
// ERROR RESPONSE
// =============================================================================
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct HyperswitchErrorResponse {
    pub error: HyperswitchErrorDetail,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct HyperswitchErrorDetail {
    #[serde(rename = "type")]
    pub error_type: Option<String>,
    pub message: Option<String>,
    // Hyperswitch always returns an error `code` in its error envelope; keeping
    // it mandatory ensures this struct doesn't match arbitrary JSON objects.
    pub code: String,
}
