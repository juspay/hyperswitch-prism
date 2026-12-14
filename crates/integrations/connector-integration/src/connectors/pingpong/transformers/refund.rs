//! PingPong `POST /v4/payment/refund`.
//!
//! Full and partial refunds where the payment method allows; multiple partial
//! refunds are cumulative up to the refundable amount. Refund capability varies
//! by payment method — the vendor, not UCS, decides.
//!
//! Wire contract: `grace/rulesbook/codegen/references/pingpong/technical_specification.md`
//! §7.

use domain_types::{
    connector_flow::Refund,
    connector_types::{RefundFlowData, RefundsData, RefundsResponseData},
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::PaymentMethodDataTypes,
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use serde::{Deserialize, Serialize};

use super::common::{
    serialize_biz_content, PingpongAuthType, PingpongOperationStatus, PingpongRequestEnvelope,
    PingpongResponseEnvelope,
};
use crate::{
    connectors::pingpong::{PingpongAmountConvertor, PingpongRouterData},
    types::ResponseRouterData,
};

/// Endpoint path. Absolute URL is `base_url` + this.
pub const REFUND_PATH: &str = "/v4/payment/refund";

/// Wire request body for `POST /v4/payment/refund`. Outer envelope alias.
pub type PingpongRefundRequest = PingpongRequestEnvelope;

/// Wire response body for `POST /v4/payment/refund`. Outer envelope alias.
pub type PingpongRefundResponse = PingpongResponseEnvelope;

/// Request `bizContent` for `/v4/payment/refund`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PingpongRefundBiz {
    /// Original merchant order number (the `merchantTransactionId` from Authorize).
    #[serde(rename = "merchantTransactionId")]
    pub merchant_transaction_id: String,
    /// Globally unique refund reference; the idempotency key.
    #[serde(rename = "merchantRefundId")]
    pub merchant_refund_id: String,
    /// Decimal major-unit string.
    pub amount: String,
    /// ISO 4217.
    pub currency: String,
    /// Async result callback (public HTTPS).
    #[serde(rename = "notificationUrl", skip_serializing_if = "Option::is_none")]
    pub notification_url: Option<String>,
    /// Free-text reason, max 32 chars.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remark: Option<String>,
}

/// Response `bizContent` for `/v4/payment/refund`.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PingpongRefundBizResponse {
    #[serde(rename = "transactionId")]
    pub transaction_id: Option<String>,
    #[serde(rename = "merchantTransactionId")]
    pub merchant_transaction_id: Option<String>,
    #[serde(rename = "merchantRefundId")]
    pub merchant_refund_id: Option<String>,
    /// PingPong's own refund number — distinct from `merchantRefundId`. Persist
    /// it: refund sync and reconciliation key on it.
    #[serde(rename = "refundId")]
    pub refund_id: Option<String>,
    pub currency: Option<String>,
    pub amount: Option<String>,
    #[serde(rename = "refundTime")]
    pub refund_time: Option<String>,
    #[serde(rename = "refundEndingTime")]
    pub refund_ending_time: Option<String>,
    pub status: PingpongOperationStatus,
    pub remark: Option<String>,
    #[serde(rename = "resultCode")]
    pub result_code: Option<String>,
    #[serde(rename = "resultMsg", alias = "resultMessage", alias = "resultDescription")]
    pub result_msg: Option<String>,
}

/// `remark` is documented as max 32 chars. Truncate rather than fail: a
/// free-text reason must never block a refund.
fn truncate_remark(reason: &str) -> String {
    let t = reason.trim();
    if t.chars().count() > 32 {
        t.chars().take(32).collect()
    } else {
        t.to_string()
    }
}

/// Resolve the original `merchantTransactionId` for a refund.///
/// `RefundFlowData::connector_request_reference_id` is derived from
/// `merchant_refund_id`, so it identifies *this refund*, not the payment. The
/// payment reference is `connector_order_id` — the field whose documented
/// purpose is "connector-side identifier for the original payment that this
/// refund targets". Shared with RSync (see `rsync.rs`).
pub(super) fn resolve_original_merchant_transaction_id(
    connector_order_id: Option<&str>,
) -> Result<String, error_stack::Report<IntegrationError>> {
    connector_order_id
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "connector_order_id",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Pass the original Authorize call's merchantTransactionId as \
                         `connector_order_id` on the refund (or refund-sync) request."
                            .to_string(),
                    ),
                    additional_context: Some(
                        "PingPong resolves refunds by merchantTransactionId (the original \
                         merchant order number). `RefundFlowData::connector_request_reference_id` \
                         is derived from merchant_refund_id and identifies this refund call, so \
                         it cannot locate the original payment."
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })
        })
}

impl TryFrom<&RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>>
    for PingpongRefundBiz
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
    ) -> Result<Self, Self::Error> {
        let request = &item.request;
        let flow_data = &item.resource_common_data;

        let merchant_transaction_id =
            resolve_original_merchant_transaction_id(request.connector_order_id.as_deref())?;

        let merchant_refund_id = flow_data.connector_request_reference_id.trim().to_string();
        if merchant_refund_id.is_empty() {
            return Err(error_stack::report!(
                IntegrationError::MissingRequiredField {
                    field_name: "merchant_refund_id",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "PingPong refund requires a globally unique merchantRefundId; it is \
                             the idempotency key and must be stable across exact retries"
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                }
            ));
        }

        let amount = PingpongAmountConvertor::convert(&request.refund_money).change_context(
            IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "PingPong refund amount must be a decimal major-unit string".into(),
                    ),
                    ..Default::default()
                },
            },
        )?;

        let remark = request.reason.as_ref().map(|r| truncate_remark(r));

        Ok(Self {
            merchant_transaction_id,
            merchant_refund_id,
            amount: amount.get_amount_as_string(),
            currency: request.currency.to_string(),
            notification_url: request.webhook_url.clone(),
            remark,
        })
    }
}

impl TryFrom<&RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>>
    for PingpongRequestEnvelope
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
    ) -> Result<Self, Self::Error> {
        let auth = PingpongAuthType::try_from(&item.connector_config)?;
        let biz = PingpongRefundBiz::try_from(item)?;
        let biz_content = serialize_biz_content(&biz)?;
        Self::new_signed(&auth, biz_content)
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PingpongRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for PingpongRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        wrapper: PingpongRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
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
        ResponseRouterData<PingpongRefundResponse, Self>,
    > for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PingpongRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response: envelope,
            router_data,
            http_code,
        } = item;

        let (status, response) = super::rsync::map_refund_envelope(
            &envelope,
            http_code,
            // On the refund call the merchant-side id is already known; prefer
            // PingPong's own `refundId` as the connector refund id and fall back
            // to the merchant reference only if the vendor omitted it.
            &router_data.resource_common_data.connector_request_reference_id,
        )?;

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

    #[test]
    fn refund_biz_carries_both_refs_and_truncates_remark() {
        let remark = truncate_remark(&"x".repeat(40));
        assert_eq!(remark.chars().count(), 32);

        let biz = PingpongRefundBiz {
            merchant_transaction_id: "ORD1".into(),
            merchant_refund_id: "REF1".into(),
            amount: "5.00".into(),
            currency: "USD".into(),
            notification_url: None,
            remark: Some(remark),
        };
        assert_eq!(biz.remark.as_deref().unwrap().chars().count(), 32);

        let json = serialize_biz_content(&biz).unwrap();
        assert!(json.contains(r#""merchantTransactionId":"ORD1""#));
        assert!(json.contains(r#""merchantRefundId":"REF1""#));
        // notificationUrl omitted when absent — never sent as null.
        assert!(!json.contains("notificationUrl"));
    }

    /// The refund id and the merchant refund reference are different fields and
    /// must not be conflated.
    #[test]
    fn refund_response_keeps_refund_id_distinct() {
        let biz: PingpongRefundBizResponse =
            serde_json::from_value(serde_json::json!({
                "transactionId": "TX1",
                "merchantTransactionId": "ORD1",
                "merchantRefundId": "REF1",
                "refundId": "PPREF9",
                "status": "PROCESSING",
            }))
            .unwrap();
        assert_eq!(biz.refund_id.as_deref(), Some("PPREF9"));
        assert_eq!(biz.merchant_refund_id.as_deref(), Some("REF1"));
        assert_eq!(biz.status, PingpongOperationStatus::Processing);
    }
}
