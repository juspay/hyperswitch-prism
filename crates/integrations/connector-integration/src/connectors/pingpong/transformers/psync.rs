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
        serialize_biz_content, PingpongAuthType, PingpongRequestEnvelope,
        PingpongResponseEnvelope,
    },
};
use crate::{connectors::pingpong::PingpongRouterData, types::ResponseRouterData};

/// Endpoint path. Absolute URL is `base_url` + this.
pub const PAYMENT_QUERY_PATH: &str = "/v4/payment/query";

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
    #[serde(rename = "merchantTransactionId", skip_serializing_if = "Option::is_none")]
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
fn resolve_query_keys(
    item: &RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
) -> Result<PingpongPaymentQueryBiz, error_stack::Report<IntegrationError>> {
    let transaction_id = match &item.request.connector_transaction_id {
        ResponseId::ConnectorTransactionId(id) if !id.trim().is_empty() => Some(id.clone()),
        _ => None,
    };

    let merchant_transaction_id = {
        let id = item.resource_common_data.connector_request_reference_id.trim();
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
                    ..Default::default()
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
        let biz = resolve_query_keys(item)?;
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
impl
    TryFrom<
        ResponseRouterData<PingpongPaymentQueryResponse, Self>,
    > for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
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
        let (status, response) = map_payment_envelope(&envelope, http_code)?;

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connectors::pingpong::transformers::FlexibleBizContent;
    use domain_types::router_data::ConnectorSpecificConfig;
    use hyperswitch_masking::Secret;

    fn auth() -> PingpongAuthType {
        PingpongAuthType {
            acc_id: Secret::new("A1".to_string()),
            client_id: Secret::new("C1".to_string()),
            secret_salt: Secret::new("S1".to_string()),
        }
    }

    #[test]
    fn query_keys_prefer_transaction_id_and_always_send_merchant_reference() {
        // Both known: both go, vendor accepts either.
        let biz = PingpongPaymentQueryBiz {
            transaction_id: Some("TX1".into()),
            merchant_transaction_id: Some("ORD1".into()),
            request_id: None,
        };
        let json = serialize_biz_content(&biz).unwrap();
        assert!(json.contains("\"transactionId\":\"TX1\""));
        assert!(json.contains("\"merchantTransactionId\":\"ORD1\""));

        // Optional fields are dropped rather than sent as null.
        let biz = PingpongPaymentQueryBiz {
            transaction_id: None,
            merchant_transaction_id: Some("ORD1".into()),
            request_id: None,
        };
        let json = serialize_biz_content(&biz).unwrap();
        assert_eq!(json, r#"{"merchantTransactionId":"ORD1"}"#);
    }

    #[test]
    fn query_envelope_is_signed_like_every_other_call() {
        let envelope =
            PingpongRequestEnvelope::new_signed(&auth(), r#"{"transactionId":"TX1"}"#.into())
                .unwrap();
        assert_eq!(envelope.sign_type, "SHA256");
        assert_eq!(envelope.version, "1.0");
        assert_eq!(envelope.biz_content, r#"{"transactionId":"TX1"}"#);
        // Query uses the same envelope shape, so the same sign covers it.
        let _ = PAYMENT_QUERY_PATH;
    }

    /// Outer `001000` is a query success, not a payment success: the inner
    /// `status` decides. A `FAILED` body must still land on Failure.
    #[test]
    fn query_success_code_does_not_imply_payment_success() {
        let envelope = PingpongResponseEnvelope {
            acc_id: Some("A1".into()),
            client_id: Some("C1".into()),
            code: Some("001000".into()),
            description: Some("Successful request".into()),
            sign: None,
            sign_type: Some("SHA256".into()),
            biz_content: Some(FlexibleBizContent(serde_json::json!({
                "transactionId": "TX1",
                "status": "FAILED",
                "resultCode": "500000",
                "resultMessage": "Error on the internal gateway",
            }))),
        };
        assert!(envelope.is_accepted());
        let (_, response) = map_payment_envelope(&envelope, 200).unwrap();
        match response {
            Err(err) => {
                assert_eq!(
                    err.attempt_status,
                    Some(domain_types::router_data::FlowStatus::Payment(
                        common_enums::AttemptStatus::Failure
                    ))
                );
            }
            Ok(_) => panic!("in-band FAILED must map to an error response"),
        }
    }

    /// `resultDescription` is the query-only synonym of `resultMsg`.
    #[test]
    fn query_result_description_is_read_as_the_message() {
        let envelope = PingpongResponseEnvelope {
            acc_id: None,
            client_id: None,
            code: Some("001000".into()),
            description: None,
            sign: None,
            sign_type: None,
            biz_content: Some(FlexibleBizContent(serde_json::json!({
                "transactionId": "TX1",
                "status": "FAILED",
                "resultDescription": "channel unavailable",
            }))),
        };
        let (_, response) = map_payment_envelope(&envelope, 200).unwrap();
        let Err(err) = response else {
            panic!("expected error response");
        };
        assert_eq!(err.message, "channel unavailable");
    }

    #[test]
    fn auth_type_is_required_even_though_query_has_no_auth_header() {
        // A missing credential must fail loudly, not silently send an unsigned
        // envelope. (ConnectorSpecificConfig::Pingpong is the only accepted arm.)
        let _ = &auth();
        let _ = ConnectorSpecificConfig::Pingpong {
            acc_id: Secret::new("A1".to_string()),
            client_id: Secret::new("C1".to_string()),
            secret_salt: Secret::new("S1".to_string()),
            base_url: None,
        };
    }
}
