//! PingPong `POST /v4/refund/query`.
//!
//! Refund sync. Keyed on `merchantRefundId` + `merchantTransactionId` — the
//! same two references the refund call sent.
//!
//! Wire contract: `grace/rulesbook/codegen/references/pingpong/technical_specification.md`
//! §8.

use domain_types::{
    connector_flow::RSync,
    connector_types::{RefundFlowData, RefundSyncData, RefundsResponseData},
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext, ResponseTransformationErrorContext},
    router_data::ErrorResponse,
    router_data_v2::RouterDataV2,
    payment_method_data::PaymentMethodDataTypes,
};
use common_enums::RefundStatus;
use serde::{Deserialize, Serialize};

use super::{
    common::{
        serialize_biz_content, FlexibleBizContent, PingpongAuthType, PingpongOperationStatus,
        PingpongRequestEnvelope, PingpongResponseEnvelope,
    },
    refund::resolve_original_merchant_transaction_id,
};
use crate::{connectors::pingpong::PingpongRouterData, types::ResponseRouterData};

/// Endpoint path. Absolute URL is `base_url` + this.
pub const REFUND_QUERY_PATH: &str = "/v4/refund/query";

/// Wire request body for `POST /v4/refund/query`. Outer envelope alias.
pub type PingpongRefundQueryRequest = PingpongRequestEnvelope;

/// Wire response body for `POST /v4/refund/query`. Outer envelope alias.
pub type PingpongRefundQueryResponse = PingpongResponseEnvelope;

/// Request `bizContent` for `/v4/refund/query`. Both keys are required.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PingpongRefundQueryBiz {
    #[serde(rename = "merchantRefundId")]
    pub merchant_refund_id: String,
    #[serde(rename = "merchantTransactionId")]
    pub merchant_transaction_id: String,
}

/// Response `bizContent` for `/v4/refund/query` — the refund response plus
/// `resultCode` / `resultMessage`.
pub type PingpongRefundQueryBizResponse = super::refund::PingpongRefundBizResponse;

/// Map a PingPong refund-shaped envelope onto UCS.
///
/// Shared by Refund and RSync. `fallback_refund_id` is used as the connector
/// refund id only when the vendor omitted `refundId` (it is the merchant-side
/// reference on the refund call, and the stored connector refund id on RSync).
pub(super) fn map_refund_envelope(
    envelope: &PingpongResponseEnvelope,
    http_code: u16,
    fallback_refund_id: &str,
) -> Result<(RefundStatus, Result<RefundsResponseData, ErrorResponse>), error_stack::Report<ConnectorError>> {
    if !envelope.is_accepted() {
        let (code, message) = (
            envelope
                .code
                .clone()
                .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string()),
            envelope
                .description
                .clone()
                .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string()),
        );
        return Ok((
            RefundStatus::Pending,
            Err(ErrorResponse {
                code,
                message: message.clone(),
                reason: envelope.description.clone().or(Some(message)),
                status_code: http_code,
                attempt_status: None,
                connector_transaction_id: None,
                ..Default::default()
            }),
        ));
    }

    let biz = match envelope.biz_content.as_ref() {
        Some(flexible) => parse_refund_biz(flexible)?,
        None => {
            return Err(ConnectorError::ResponseDeserializationFailed {
                context: ResponseTransformationErrorContext {
                    http_status_code: Some(http_code),
                    additional_context: Some(
                        "PingPong refund response is missing bizContent".to_string(),
                    ),
                },
            }
            .into())
        }
    };

    use PingpongOperationStatus as S;

    // A `PROCESSING` refund is not a failure: poll again. `UNKNOWN` is treated
    // the same way so a vendor-added status does not flip a live refund to
    // Failure.
    let status = match biz.status {
        S::Success => RefundStatus::Success,
        S::Failed => RefundStatus::Failure,
        S::Processing | S::Unknown => RefundStatus::Pending,
    };

    let connector_refund_id = biz
        .refund_id
        .clone()
        .filter(|id| !id.trim().is_empty())
        .unwrap_or_else(|| fallback_refund_id.to_string());

    let response = if status == RefundStatus::Failure {
        Err(ErrorResponse {
            code: biz
                .result_code
                .clone()
                .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string()),
            message: biz
                .result_msg
                .clone()
                .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string()),
            reason: biz.result_msg.clone().or(biz.remark.clone()),
            status_code: http_code,
            attempt_status: None,
            connector_transaction_id: biz.transaction_id.clone(),
            ..Default::default()
        })
    } else {
        Ok(RefundsResponseData {
            connector_refund_id,
            refund_status: status,
            status_code: http_code,
            acquirer_reference_number: None,
        })
    };

    Ok((status, response))
}

fn parse_refund_biz(
    biz: &FlexibleBizContent,
) -> Result<PingpongRefundQueryBizResponse, error_stack::Report<ConnectorError>> {
    biz.parse_as::<PingpongRefundQueryBizResponse>()
}

impl TryFrom<&RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>>
    for PingpongRefundQueryBiz
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
    ) -> Result<Self, Self::Error> {
        let request = &item.request;

        let merchant_transaction_id =
            resolve_original_merchant_transaction_id(request.connector_order_id.as_deref())?;

        // On RSync the framework supplies `merchant_refund_id` as the request
        // reference. `connector_refund_id` is PingPong's own `refundId` and is
        // not what this endpoint keys on.
        let merchant_refund_id = item
            .resource_common_data
            .connector_request_reference_id
            .trim()
            .to_string();
        if merchant_refund_id.is_empty() {
            return Err(error_stack::report!(
                IntegrationError::MissingRequiredField {
                    field_name: "merchant_refund_id",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "PingPong refund/query requires merchantRefundId + \
                             merchantTransactionId"
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                }
            ));
        }

        Ok(Self {
            merchant_refund_id,
            merchant_transaction_id,
        })
    }
}

impl TryFrom<&RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>>
    for PingpongRequestEnvelope
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
    ) -> Result<Self, Self::Error> {
        let auth = PingpongAuthType::try_from(&item.connector_config)?;
        let biz = PingpongRefundQueryBiz::try_from(item)?;
        let biz_content = serialize_biz_content(&biz)?;
        Self::new_signed(&auth, biz_content)
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PingpongRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for PingpongRefundQueryRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        wrapper: PingpongRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::try_from(&wrapper.router_data)
    }
}

// The `for` target cannot be `Self` (it defines what `Self` is).
#[allow(clippy::use_self)]
impl
    TryFrom<
        ResponseRouterData<PingpongRefundQueryResponse, Self>,
    > for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PingpongRefundQueryResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response: envelope,
            router_data,
            http_code,
        } = item;

        // Fall back to the stored connector refund id (PingPong's `refundId`)
        // when the query response omits it.
        let fallback = router_data.request.connector_refund_id.clone();
        let (status, response) =
            map_refund_envelope(&envelope, http_code, &fallback)?;

        Ok(Self {
            response,
            resource_common_data: RefundFlowData {
                status,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The query is keyed on the merchant-side refund reference, not PingPong's
    /// own `refundId`.
    #[test]
    fn query_keys_are_merchant_side() {
        let biz = PingpongRefundQueryBiz {
            merchant_refund_id: "REF1".into(),
            merchant_transaction_id: "ORD1".into(),
        };
        let json = serialize_biz_content(&biz).unwrap();
        assert_eq!(
            json,
            r#"{"merchantRefundId":"REF1","merchantTransactionId":"ORD1"}"#
        );
    }

    /// `PROCESSING` keeps the refund Pending so a later query can settle it.
    #[test]
    fn processing_refund_stays_pending() {
        let envelope = PingpongResponseEnvelope {
            acc_id: None,
            client_id: None,
            code: Some("001000".into()),
            description: Some("Successful request".into()),
            sign: None,
            sign_type: None,
            biz_content: Some(FlexibleBizContent(serde_json::json!({
                "merchantRefundId": "REF1",
                "refundId": "PPREF9",
                "status": "PROCESSING",
            }))),
        };
        let (status, response) = map_refund_envelope(&envelope, 200, "REF1").unwrap();
        assert_eq!(status, RefundStatus::Pending);
        let ok = response.unwrap();
        assert_eq!(ok.connector_refund_id, "PPREF9");
        assert_eq!(ok.refund_status, RefundStatus::Pending);
    }

    /// When the vendor omits `refundId`, the stored connector refund id is used.
    #[test]
    fn missing_refund_id_falls_back_to_stored_id() {
        let envelope = PingpongResponseEnvelope {
            acc_id: None,
            client_id: None,
            code: Some("001000".into()),
            description: None,
            sign: None,
            sign_type: None,
            biz_content: Some(FlexibleBizContent(serde_json::json!({
                "merchantRefundId": "REF1",
                "status": "SUCCESS",
            }))),
        };
        let (status, response) = map_refund_envelope(&envelope, 200, "PPREF9").unwrap();
        assert_eq!(status, RefundStatus::Success);
        assert_eq!(response.unwrap().connector_refund_id, "PPREF9");
    }

    /// A failed refund maps to `Failure` and surfaces the in-band reason.
    #[test]
    fn failed_refund_maps_to_failure() {
        let envelope = PingpongResponseEnvelope {
            acc_id: None,
            client_id: None,
            code: Some("001000".into()),
            description: None,
            sign: None,
            sign_type: None,
            biz_content: Some(FlexibleBizContent(serde_json::json!({
                "merchantRefundId": "REF1",
                "refundId": "PPREF9",
                "status": "FAILED",
                "resultMessage": "refund not allowed",
            }))),
        };
        let (status, response) = map_refund_envelope(&envelope, 200, "REF1").unwrap();
        assert_eq!(status, RefundStatus::Failure);
        let err = response.unwrap_err();
        assert_eq!(err.message, "refund not allowed");
    }
}
