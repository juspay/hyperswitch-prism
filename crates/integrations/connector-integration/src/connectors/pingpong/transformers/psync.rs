//! PingPong `POST /v4/payment/query`.
//!
//! Payment sync. The query response is a documented **superset** of the
//! authorize response plus `resultCode` / `resultDescription`, and the outer
//! envelope code is `001000` ("Successful request") — that is a *query*
//! success, not a payment success. `bizContent.status` is authoritative.
//!
//! PSync tracks the overall payment only. It cannot by itself distinguish a
//! pending capture/void from a failed attempt — that is what the
//! operation-specific syncs are for. Do not infer capture state here.
//!
//! Wire contract: `grace/rulesbook/codegen/references/pingpong/technical_specification.md`
//! §2.

use domain_types::{
    connector_flow::PSync,
    connector_types::{PaymentFlowData, PaymentsResponseData, PaymentsSyncData, ResponseId},
    errors::{IntegrationError, IntegrationErrorContext},
    payment_method_data::PaymentMethodDataTypes,
    router_data_v2::RouterDataV2,
};
use serde::{Deserialize, Serialize};

use super::{
    authorize::map_payment_envelope,
    common::{
        serialize_biz_content, PingpongAuthType, PingpongRequestEnvelope, PingpongResponseEnvelope,
    },
};
use crate::{connectors::pingpong::PingpongRouterData, types::ResponseRouterData};

/// Wire request body for `POST /v4/payment/query`.
///
/// Same outer envelope as every other PingPong call. The alias exists because
/// `create_all_prerequisites!` stamps a `Templating` marker struct per request
/// type *name*, so every flow needs its own ident even when they share a shape.
pub type PingpongPaymentQueryRequest = PingpongRequestEnvelope;

/// Wire response body for `POST /v4/payment/query`.
///
/// Outer envelope; `bizContent` inside it is parsed as
/// [`super::authorize::PingpongUnifiedPayBizResponse`] (the query response is a
/// superset of that shape).
pub type PingpongPaymentQueryResponse = PingpongResponseEnvelope;

/// Request `bizContent` for `/v4/payment/query`.
///
/// At least one of `transactionId` / `merchantTransactionId` is required;
/// `requestId` is an optional extra filter.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PingpongPaymentQueryBiz {
    /// PingPong transaction number returned by `unifiedPay`.
    #[serde(rename = "transactionId", skip_serializing_if = "Option::is_none")]
    pub transaction_id: Option<String>,
    /// Merchant order ID — the UCS `connector_request_reference_id`.
    #[serde(
        rename = "merchantTransactionId",
        skip_serializing_if = "Option::is_none"
    )]
    pub merchant_transaction_id: Option<String>,
    /// Original request number — the UCS attempt id.
    #[serde(rename = "requestId", skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
}

/// Resolve the query keys PingPong accepts.
///
/// The connector transaction id is preferred: it is the vendor's own
/// `transactionId` and is unambiguous across retries. When only the merchant
/// reference is available it is sent alone, which the vendor accepts as the
/// other half of the "at least one" contract. Both are never sent together
/// unless both are known, so a mismatch cannot silently mask a lookup.
pub(crate) fn resolve_query_keys(
    connector_transaction_id: &ResponseId,
    connector_request_reference_id: &str,
) -> Result<PingpongPaymentQueryBiz, error_stack::Report<IntegrationError>> {
    let transaction_id = match connector_transaction_id {
        ResponseId::ConnectorTransactionId(id) if !id.trim().is_empty() => Some(id.clone()),
        _ => None,
    };

    let merchant_transaction_id = {
        let id = connector_request_reference_id.trim();
        if id.is_empty() {
            None
        } else {
            Some(id.to_string())
        }
    };

    if transaction_id.is_none() && merchant_transaction_id.is_none() {
        return Err(error_stack::report!(
            IntegrationError::MissingRequiredField {
                field_name: "transactionId or merchantTransactionId",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "PingPong payment/query requires at least one of transactionId / merchantTransactionId"
                        .to_string(),
                    ),
                    suggested_action: Some("Provide the named field. Preserve original payment references and reuse operation IDs on exact retries.".to_string()),
                    doc_url: Some("https://acquirer-api-docs-v4-en.pingpongx.com/en/notes/checkout/api/uniformly/".to_string()),
                },
            }
        ));
    }

    Ok(PingpongPaymentQueryBiz {
        transaction_id,
        merchant_transaction_id,
        request_id: None,
    })
}

impl TryFrom<&RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>>
    for PingpongRequestEnvelope
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
    ) -> Result<Self, Self::Error> {
        let auth = PingpongAuthType::try_from(&item.connector_config)?;
        let biz = resolve_query_keys(
            &item.request.connector_transaction_id,
            &item.resource_common_data.connector_request_reference_id,
        )?;
        let biz_content = serialize_biz_content(&biz)?;
        Self::new_signed(&auth, biz_content)
    }
}

/// Macro wrapper conversion: `create_all_prerequisites!` builds the request
/// body from a `PingpongRouterData<...>`, not a bare `&RouterDataV2`.
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PingpongRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for PingpongPaymentQueryRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        wrapper: PingpongRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::try_from(&wrapper.router_data)
    }
}

// The `for` target cannot be `Self` (it defines what `Self` is).
#[allow(clippy::use_self)]
impl TryFrom<ResponseRouterData<PingpongPaymentQueryResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<domain_types::errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PingpongPaymentQueryResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response: envelope,
            router_data,
            http_code,
        } = item;

        // Same payment-shaped mapping as Authorize: `payment/query` returns a
        // superset of the `unifiedPay` response, so `status` (not the outer
        // `001000`) decides the attempt.
        let (status, response) = map_payment_envelope(
            &envelope,
            http_code,
            router_data.resource_common_data.status,
            None,
        )?;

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
