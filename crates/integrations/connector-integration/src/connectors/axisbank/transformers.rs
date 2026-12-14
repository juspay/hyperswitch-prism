//! Axis Bank Transformer — Delegates to shared Juspay UPI Stack utilities

use crate::connectors::{
    axisbank::AxisbankRouterData,
    juspay_upi_stack::{
        transformers::{
            build_authorize_request, build_psync_request, build_refund_request,
            build_rsync_request, handle_authorize_response, handle_psync_response,
            handle_refund_response, handle_rsync_response,
        },
        types::{
            JuspayUpiAuthConfig as SharedAuthConfig, JwsObject, Refund360Response,
            RegisterIntentResponse, Status360Response,
        },
    },
};
use crate::types::ResponseRouterData;
use domain_types::{
    connector_flow::{Authorize, PSync, RSync, Refund},
    connector_types::{
        PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData, PaymentsSyncData,
        RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::PaymentMethodDataTypes,
    router_data::ConnectorSpecificConfig,
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use hyperswitch_masking::{PeekInterface, Secret};
use serde::Serialize;

// Re-export shared utilities for use in axisbank.rs
pub use crate::connectors::juspay_upi_stack::crypto::get_current_timestamp_ms;
pub use crate::connectors::juspay_upi_stack::transformers::build_error_response;
pub use crate::connectors::juspay_upi_stack::transformers::extract_merchant_identifiers_from_metadata;

mod common;
mod psync;
mod refund;
mod rsync;

pub use common::*;
pub use psync::*;
pub use refund::*;
pub use rsync::*;

/// Error response structure from Axis Bank API.
#[derive(Debug, serde::Deserialize, serde::Serialize)]
pub struct AxisbankErrorResponse {
    pub status: String,
    #[serde(rename = "responseCode")]
    pub response_code: String,
    #[serde(rename = "responseMessage")]
    pub response_message: String,
}

// ============================================================
// TYPE ALIASES — Point to shared types in juspay_upi_stack
// ============================================================

/// Authorize request body (Register Intent) — JWS object.
pub type AxisbankPaymentsRequest = JwsObject;
/// Authorize response — Register Intent response wrapper.
pub type AxisbankPaymentsResponse = RegisterIntentResponse;

// ============================================================
// AUTHORIZE FLOW (Register Intent) — Delegate to shared
// ============================================================

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        AxisbankRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for AxisbankPaymentsRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        wrapper: AxisbankRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &wrapper.router_data;
        let auth = AxisbankAuthConfig::try_from(&router_data.connector_config)?;
        let shared_auth: SharedAuthConfig = auth.into();

        // Convert amount from minor to major units
        let amount = wrapper
            .connector
            .amount_converter
            .convert(&router_data.request.money)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    suggested_action: Some("Verify amount and currency values are valid".to_string()),
                    doc_url: Some(crate::connectors::juspay_upi_stack::constants::DOC_URL_REGISTER_INTENT.to_string()),
                    additional_context: Some("Amount must be a positive integer in minor units (paise). Currency should be INR for UPI transactions.".to_string()),
                },
            })?;

        build_authorize_request(router_data, &shared_auth, amount.get_amount_as_string())
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static>
    TryFrom<ResponseRouterData<AxisbankPaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        resp: ResponseRouterData<AxisbankPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        handle_authorize_response(resp.response, resp.http_code, resp.router_data)
    }
}
