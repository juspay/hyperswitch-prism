use common_enums::{self};
use domain_types::{
    connector_flow::IncrementalAuthorization,
    connector_types::{
        PaymentFlowData, PaymentsIncrementalAuthorizationData, PaymentsResponseData,
    },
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

// Adyen endpoint: POST /v72/payments/{paymentPspReference}/amountUpdates
// The `amount.value` is the new total authorized amount (replaces original).
// Response HTTP 201 indicates the adjustment request was accepted; the final
// outcome is delivered asynchronously via the AUTHORISATION_ADJUSTMENT webhook.
// Ref: https://docs.adyen.com/api-explorer/Checkout/72/post/payments/_paymentPspReference_/amountUpdates

// Adyen's /amountUpdates endpoint is documented to return exactly one synchronous
// status value — `"received"` — acknowledging that the adjustment has been queued.
// The eventual Authorised/Refused outcome is delivered asynchronously via the
// AUTHORISATION_ADJUSTMENT webhook (handled separately). The casing below matches
// Adyen's documented response verbatim, so we do not normalize casing here.
const ADYEN_INCREMENTAL_AUTH_STATUS_RECEIVED: &str = "received";

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenIncrementalAuthRequest {
    pub merchant_account: Secret<String>,
    pub amount: Amount,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        AdyenRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for AdyenIncrementalAuthRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: AdyenRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let auth_type = AdyenAuthType::try_from(&item.router_data.connector_config)?;
        let reference = item
            .router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();
        validate_checkout_v72_field_length(
            &reference,
            CHECKOUT_V72_REFERENCE_FIELD,
            CHECKOUT_V72_REFERENCE_MAX_LENGTH,
        )?;
        Ok(Self {
            merchant_account: auth_type.merchant_account,
            amount: Amount {
                currency: item.router_data.request.currency,
                value: item.router_data.request.money.amount().to_owned(),
            },
            reference: Some(reference),
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenIncrementalAuthResponse {
    pub psp_reference: String,
    pub payment_psp_reference: Option<String>,
    pub amount: Option<Amount>,
    pub merchant_account: Option<String>,
    pub reference: Option<String>,
    pub status: Option<String>,
}

// Maps the /amountUpdates synchronous status string to AuthorizationStatus.
//
// Adyen's /amountUpdates synchronous body carries only `status: "received"`
// (see doc link above). Final Authorised/Refused outcomes arrive asynchronously
// via the AUTHORISATION_ADJUSTMENT webhook. Non-2xx responses are handled
// upstream by get_error_response_v2, so this only runs on 2xx.
//   - status = "received"  -> Success (adjustment accepted)
//   - any other / missing  -> Processing (Adyen changed API; fall back
//                              to Processing and rely on the webhook)
fn map_incremental_auth_status(status: Option<&str>) -> common_enums::AuthorizationStatus {
    match status {
        Some(s) if s == ADYEN_INCREMENTAL_AUTH_STATUS_RECEIVED => {
            common_enums::AuthorizationStatus::Success
        }
        _ => common_enums::AuthorizationStatus::Processing,
    }
}

impl TryFrom<ResponseRouterData<AdyenIncrementalAuthResponse, Self>>
    for RouterDataV2<
        IncrementalAuthorization,
        PaymentFlowData,
        PaymentsIncrementalAuthorizationData,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<AdyenIncrementalAuthResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let authorization_status = map_incremental_auth_status(item.response.status.as_deref());

        Ok(Self {
            response: Ok(PaymentsResponseData::IncrementalAuthorizationResponse {
                status: authorization_status,
                connector_authorization_id: Some(item.response.psp_reference.clone()),
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}
