use common_enums::{self, AttemptStatus};
use domain_types::{
    connector_flow::CreateOrder,
    connector_types::{PaymentCreateOrderData, PaymentCreateOrderResponse, PaymentFlowData},
    payment_method_data::PaymentMethodDataTypes,
    router_data_v2::RouterDataV2,
};
use hyperswitch_masking::Secret;
use serde::{Deserialize, Serialize};

use crate::connectors::adyen::AdyenRouterData;
use crate::types::ResponseRouterData;
use domain_types::errors::ConnectorError;
use domain_types::errors::IntegrationError;

use super::*;

/// Adyen CreateSession request (POST /v72/sessions)
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenOrderCreateRequest {
    pub merchant_account: Secret<String>,
    pub amount: Amount,
    pub reference: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country_code: Option<common_enums::CountryAlpha2>,
}

/// Adyen CreateSession response
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenOrderCreateResponse {
    pub psp_reference: String,
    pub result_code: String,
    pub amount: Amount,
    pub expires_at: String,
    pub order_data: String,
    pub reference: String,
    pub remaining_amount: Amount,
}

// --- TryFrom: RouterDataV2 -> AdyenOrderCreateRequest (via macro wrapper) ---

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        AdyenRouterData<
            RouterDataV2<
                CreateOrder,
                PaymentFlowData,
                PaymentCreateOrderData,
                PaymentCreateOrderResponse,
            >,
            T,
        >,
    > for AdyenOrderCreateRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: AdyenRouterData<
            RouterDataV2<
                CreateOrder,
                PaymentFlowData,
                PaymentCreateOrderData,
                PaymentCreateOrderResponse,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = AdyenAuthType::try_from(&router_data.connector_config)?;

        let amount = Amount {
            currency: router_data.request.currency,
            value: router_data.request.money.amount(),
        };

        let reference = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();
        validate_checkout_v72_field_length(
            &reference,
            CHECKOUT_V72_REFERENCE_FIELD,
            CHECKOUT_V72_REFERENCE_MAX_LENGTH,
        )?;

        let country_code = router_data
            .resource_common_data
            .address
            .get_payment_billing()
            .and_then(|b| b.address.as_ref())
            .and_then(|a| a.country);

        Ok(Self {
            merchant_account: auth.merchant_account,
            amount,
            reference,
            country_code,
        })
    }
}

// --- TryFrom: AdyenOrderCreateResponse -> PaymentCreateOrderResponse ---

impl TryFrom<AdyenOrderCreateResponse> for PaymentCreateOrderResponse {
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(response: AdyenOrderCreateResponse) -> Result<Self, Self::Error> {
        // Use psp_reference as the order_id (this is Adyen's unique reference for the order)
        Ok(Self {
            connector_order_id: response.psp_reference,
            session_data: None,
        })
    }
}

// --- TryFrom: ResponseRouterData -> RouterDataV2 (CreateOrder response handler) ---

impl TryFrom<ResponseRouterData<AdyenOrderCreateResponse, Self>>
    for RouterDataV2<
        CreateOrder,
        PaymentFlowData,
        PaymentCreateOrderData,
        PaymentCreateOrderResponse,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<AdyenOrderCreateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;

        let order_response = PaymentCreateOrderResponse::try_from(response.clone())?;
        let connector_order_id = order_response.connector_order_id.clone();

        let status = if item.http_code == 200 {
            // Update status to indicate successful order creation
            AttemptStatus::Pending
        } else {
            AttemptStatus::Failure
        };

        Ok(Self {
            response: Ok(order_response),
            resource_common_data: PaymentFlowData {
                status,
                connector_order_id: Some(connector_order_id),
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
