use common_enums::{self};
use common_utils::consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE};
use domain_types::{
    connector_flow::VoidPC,
    connector_types::{PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData},
    payment_method_data::PaymentMethodDataTypes,
    router_data::ErrorResponse,
    router_data_v2::RouterDataV2,
};
use hyperswitch_masking::Secret;
use serde::{Deserialize, Serialize};

use crate::connectors::adyen::AdyenRouterData;
use crate::types::ResponseRouterData;
use domain_types::errors::ConnectorError;

use super::*;

/// Request for Adyen post-capture reversal via /reversals endpoint.
/// Adyen's /reversals API cancels a captured payment before settlement.
#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenReversalRequest {
    merchant_account: Secret<String>,
    reference: Option<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        AdyenRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for AdyenReversalRequest
{
    type Error = Error;
    fn try_from(
        item: AdyenRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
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
            reference: Some(reference),
        })
    }
}

/// Response from Adyen /reversals endpoint.
/// Status is always "received"; outcome delivered via CANCEL_OR_REFUND webhook.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenReversalResponse {
    pub psp_reference: String,
    pub payment_psp_reference: String,
    pub merchant_account: String,
    pub reference: Option<String>,
    pub status: AdyenReversalStatus,
    pub refusal_reason: Option<String>,
    pub refusal_reason_code: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AdyenReversalStatus {
    Received,
}

impl TryFrom<ResponseRouterData<AdyenReversalResponse, Self>>
    for RouterDataV2<VoidPC, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        value: ResponseRouterData<AdyenReversalResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = value;
        // Adyen always returns "received" — actual void outcome arrives via webhook.
        // Preserve the existing attempt status; do not override it here.
        let status = router_data.resource_common_data.status;

        let post_capture_void_status =
            if response.refusal_reason.is_some() || response.refusal_reason_code.is_some() {
                common_enums::PostCaptureVoidStatus::Failed
            } else {
                common_enums::PostCaptureVoidStatus::Pending
            };
        let response = if post_capture_void_status.is_post_capture_void_failure() {
            let message = response.refusal_reason.clone();

            Err(ErrorResponse {
                code: response
                    .refusal_reason_code
                    .clone()
                    .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                message: message
                    .clone()
                    .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                reason: message,
                status_code: http_code,
                attempt_status: None,
                connector_transaction_id: Some(response.payment_psp_reference),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        } else {
            Ok(PaymentsResponseData::PostCaptureVoidResponse {
                post_capture_void_status,
                connector_reference_id: Some(response.payment_psp_reference),
                status_code: http_code,
            })
        };

        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}
