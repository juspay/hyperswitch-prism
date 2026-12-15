//! PingPong `POST /v4/payment/refund`.
//!
//! Full and partial refunds where the payment method allows; multiple partial
//! refunds are cumulative up to the refundable amount. Refund capability varies
//! by payment method — the vendor, not UCS, decides.
//!
//! Wire contract: `grace/rulesbook/codegen/references/pingpong/technical_specification.md`
//! §7.

use common_enums::Currency;
use common_utils::money::StringMajorUnit;
use domain_types::{
    connector_flow::Refund,
    connector_types::{RefundFlowData, RefundsData, RefundsResponseData},
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::PaymentMethodDataTypes,
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use hyperswitch_masking::Secret;
use serde::{Deserialize, Serialize};

use super::common::{
    serialize_biz_content, PingpongAuthType, PingpongOperationStatus, PingpongRequestEnvelope,
    PingpongResponseEnvelope,
};
use crate::{
    connectors::pingpong::{PingpongAmountConvertor, PingpongRouterData},
    types::ResponseRouterData,
};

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
    pub amount: StringMajorUnit,
    /// ISO 4217.
    pub currency: Currency,
    /// Async result callback (public HTTPS).
    #[serde(rename = "notificationUrl", skip_serializing_if = "Option::is_none")]
    pub notification_url: Option<Secret<String>>,
    /// Free-text reason, max 32 chars.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remark: Option<Secret<String>>,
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
    pub currency: Option<Currency>,
    pub amount: Option<StringMajorUnit>,
    #[serde(rename = "refundTime")]
    pub refund_time: Option<String>,
    #[serde(rename = "refundEndingTime")]
    pub refund_ending_time: Option<String>,
    pub status: PingpongOperationStatus,
    pub remark: Option<Secret<String>>,
    #[serde(rename = "resultCode")]
    pub result_code: Option<String>,
    #[serde(
        rename = "resultMsg",
        alias = "resultMessage",
        alias = "resultDescription"
    )]
    pub result_msg: Option<String>,
}

/// `remark` is documented as max 32 chars. Truncate rather than fail: a
/// free-text reason must never block a refund.
pub(super) fn truncate_remark(reason: &str) -> String {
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
                    doc_url: Some(
                        "https://acquirer-api-docs-v4-en.pingpongx.com/en/notes/checkout/api/uniformly/"
                        .to_string(),
                    ),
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
                        suggested_action: Some("Provide the named field. Preserve original payment references and reuse operation IDs on exact retries.".to_string()),
                        doc_url: Some("https://acquirer-api-docs-v4-en.pingpongx.com/en/notes/checkout/api/uniformly/".to_string()),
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
                    suggested_action: Some(
                        "Verify field types, currency, and amount precision against the PingPong API contract."
                        .to_string(),
                    ),
                    doc_url: Some(
                        "https://acquirer-api-docs-v4-en.pingpongx.com/en/notes/checkout/api/uniformly/"
                        .to_string(),
                    ),
                },
            },
        )?;

        let remark = request.reason.as_ref().map(|r| truncate_remark(r));

        Ok(Self {
            merchant_transaction_id,
            merchant_refund_id,
            amount,
            currency: request.currency,
            notification_url: request.webhook_url.clone().map(Secret::new),
            remark: remark.map(Secret::new),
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
impl TryFrom<ResponseRouterData<PingpongRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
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
            &router_data
                .resource_common_data
                .connector_request_reference_id,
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
