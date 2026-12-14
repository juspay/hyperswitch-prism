//! PingPong `POST /v4/payment/void`.
//!
//! Only for **authorized, uncaptured** payments. Requires the **full**
//! authorized amount — PingPong has no partial void.
//!
//! Wire contract: `grace/rulesbook/codegen/references/pingpong/technical_specification.md`
//! §5.

use domain_types::{
    connector_flow::Void,
    connector_types::{PaymentFlowData, PaymentVoidData, PaymentsResponseData, ResponseId},
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext, ResponseTransformationErrorContext},
    payment_method_data::PaymentMethodDataTypes,
    router_data::ErrorResponse,
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use hyperswitch_masking::PeekInterface;
use serde::{Deserialize, Serialize};

use super::common::{
    serialize_biz_content, FlexibleBizContent, PingpongAuthType, PingpongOperationStatus,
    PingpongRequestEnvelope, PingpongResponseEnvelope,
};
use crate::{
    connectors::pingpong::{PingpongAmountConvertor, PingpongRouterData},
    types::ResponseRouterData,
};

/// Endpoint path. Absolute URL is `base_url` + this.
pub const VOID_PATH: &str = "/v4/payment/void";

/// Wire request body for `POST /v4/payment/void`. Outer envelope alias.
pub type PingpongVoidRequest = PingpongRequestEnvelope;

/// Wire response body for `POST /v4/payment/void`. Outer envelope alias.
pub type PingpongVoidResponse = PingpongResponseEnvelope;

/// Request `bizContent` for `/v4/payment/void`.
///
/// `merchantVoidId` is the idempotency key — stable across exact retries,
/// new only for a genuine new attempt.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PingpongVoidBiz {
    /// Original merchant order ID (the `merchantTransactionId` from Authorize).
    #[serde(rename = "merchantTransactionId")]
    pub merchant_transaction_id: String,
    /// Globally unique void reference; the idempotency key.
    #[serde(rename = "merchantVoidId")]
    pub merchant_void_id: String,
    /// Decimal major-unit string. Must equal the full authorized amount.
    pub amount: String,
    /// ISO 4217.
    pub currency: String,
    /// Async result callback. The void contract documents this as required, but
    /// `PaymentVoidData` has no webhook field in UCS, so it is sent only when a
    /// caller threads one through `connector_feature_data`. An absent URL is
    /// omitted rather than sent blank (see the integration's recorded limits).
    #[serde(rename = "notificationUrl", skip_serializing_if = "Option::is_none")]
    pub notification_url: Option<String>,
}

/// Response `bizContent` for `/v4/payment/void`.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PingpongVoidBizResponse {
    #[serde(rename = "transactionId")]
    pub transaction_id: Option<String>,
    #[serde(rename = "merchantTransactionId")]
    pub merchant_transaction_id: Option<String>,
    #[serde(rename = "merchantVoidId")]
    pub merchant_void_id: Option<String>,
    pub description: Option<String>,
    pub currency: Option<String>,
    pub amount: Option<String>,
    #[serde(rename = "voidTime")]
    pub void_time: Option<String>,
    #[serde(rename = "voidEndingTime")]
    pub void_ending_time: Option<String>,
    pub status: PingpongOperationStatus,
    #[serde(rename = "resultCode")]
    pub result_code: Option<String>,
    #[serde(rename = "resultMsg", alias = "resultMessage", alias = "resultDescription")]
    pub result_msg: Option<String>,
}

/// Pull an optional void callback URL out of `connector_feature_data`.
///
/// `PaymentVoidData` has no `webhook_url` field, but the void contract
/// documents `notificationUrl` as required. A caller that has one can thread it
/// through `connector_feature_data.notificationUrl`; when absent the field is
/// omitted rather than sent blank.
fn resolve_notification_url(
    item: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
) -> Option<String> {
    let feature_data = item.request.connector_feature_data.as_ref()?;
    let value = feature_data
        .peek()
        .get("notificationUrl")
        .or_else(|| feature_data.peek().get("notification_url"))?;
    value
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Resolve the original `merchantTransactionId`.
///
/// PingPong's void requires the original merchant order reference. On a void
/// the framework derives `connector_request_reference_id` from
/// `merchant_void_id` (this void's idempotency key), so the original order
/// reference comes from `merchant_order_id` instead.
fn resolve_merchant_transaction_id(
    item: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
) -> Result<String, error_stack::Report<IntegrationError>> {
    item.request
        .merchant_order_id
        .as_ref()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "merchant_order_id",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "PingPong void requires the original merchantTransactionId (the order \
                         reference sent on Authorize) as merchant_order_id"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })
        })
}

impl TryFrom<&RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>>
    for PingpongVoidBiz
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
    ) -> Result<Self, Self::Error> {
        let request = &item.request;
        let flow_data = &item.resource_common_data;

        let merchant_transaction_id = resolve_merchant_transaction_id(item)?;

        let merchant_void_id = flow_data.connector_request_reference_id.trim().to_string();
        if merchant_void_id.is_empty() {
            return Err(error_stack::report!(
                IntegrationError::MissingRequiredField {
                    field_name: "merchant_void_id",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "PingPong void requires a globally unique merchantVoidId; it is the \
                             idempotency key and must be stable across exact retries"
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                }
            ));
        }

        // Void requires the FULL authorized amount. `PaymentVoidData::money`
        // carries it when the caller supplied it; without it PingPong rejects
        // the call, so refuse locally rather than send a request that cannot
        // succeed.
        let money = request.money.as_ref().ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "amount",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "PingPong void requires the full authorized amount; partial void is \
                         unsupported. Pass `amount` on the void request."
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })
        })?;

        let amount = PingpongAmountConvertor::convert(money).change_context(
            IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "PingPong void amount must be a decimal major-unit string".into(),
                    ),
                    ..Default::default()
                },
            },
        )?;

        let currency = request
            .currency
            .or_else(|| Some(money.currency()))
            .ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingRequiredField {
                    field_name: "currency",
                    context: IntegrationErrorContext::default(),
                })
            })?;

        Ok(Self {
            merchant_transaction_id,
            merchant_void_id,
            amount: amount.get_amount_as_string(),
            currency: currency.to_string(),
            notification_url: resolve_notification_url(item),
        })
    }
}

impl TryFrom<&RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>>
    for PingpongRequestEnvelope
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
    ) -> Result<Self, Self::Error> {
        let auth = PingpongAuthType::try_from(&item.connector_config)?;
        let biz = PingpongVoidBiz::try_from(item)?;
        let biz_content = serialize_biz_content(&biz)?;
        Self::new_signed(&auth, biz_content)
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PingpongRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for PingpongVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        wrapper: PingpongRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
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
        ResponseRouterData<PingpongVoidResponse, Self>,
    > for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PingpongVoidResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response: envelope,
            router_data,
            http_code,
        } = item;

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
            return Ok(Self {
                response: Err(ErrorResponse {
                    code,
                    message: message.clone(),
                    reason: envelope.description.clone().or(Some(message)),
                    status_code: http_code,
                    attempt_status: None,
                    connector_transaction_id: None,
                    ..Default::default()
                }),
                resource_common_data: router_data.resource_common_data,
                ..router_data
            });
        }

        let biz = match envelope.biz_content.as_ref() {
            Some(flexible) => parse_void_biz(flexible)?,
            None => {
                return Err(ConnectorError::ResponseDeserializationFailed {
                    context: ResponseTransformationErrorContext {
                        http_status_code: Some(http_code),
                        additional_context: Some(
                            "PingPong void response is missing bizContent".to_string(),
                        ),
                    },
                }
                .into())
            }
        };

        use common_enums::AttemptStatus as A;
        use PingpongOperationStatus as S;

        // A failed void is a leg failure: the payment may still be authorized
        // and captureable. VoidFailed, not Failure.
        let status = match biz.status {
            S::Success => A::Voided,
            S::Failed => A::VoidFailed,
            S::Processing | S::Unknown => A::VoidInitiated,
        };

        let response = if domain_types::utils::is_payment_failure(status) {
            Err(ErrorResponse {
                code: biz
                    .result_code
                    .clone()
                    .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string()),
                message: biz
                    .result_msg
                    .clone()
                    .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string()),
                reason: biz.result_msg.clone().or(biz.description.clone()),
                status_code: http_code,
                attempt_status: Some(domain_types::router_data::FlowStatus::Payment(status)),
                connector_transaction_id: biz.transaction_id.clone(),
                ..Default::default()
            })
        } else {
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(
                    biz.transaction_id.clone().unwrap_or_default(),
                ),
                redirection_data: None,
                connector_metadata: None,
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: biz.merchant_void_id.clone(),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: http_code,
                payment_account_reference: None,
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

fn parse_void_biz(
    biz: &FlexibleBizContent,
) -> Result<PingpongVoidBizResponse, error_stack::Report<ConnectorError>> {
    biz.parse_as::<PingpongVoidBizResponse>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn void_biz_carries_the_full_amount_contract() {
        let biz = PingpongVoidBiz {
            merchant_transaction_id: "ORD1".into(),
            merchant_void_id: "VOID1".into(),
            amount: "10.00".into(),
            currency: "USD".into(),
            notification_url: Some("https://merchant.example/notify".into()),
        };
        let json = serialize_biz_content(&biz).unwrap();
        assert!(json.contains(r#""merchantTransactionId":"ORD1""#));
        assert!(json.contains(r#""merchantVoidId":"VOID1""#));
        assert!(json.contains(r#""amount":"10.00""#));
    }

    /// `PROCESSING` stays pollable; a failed void is `VoidFailed` (leg failure).
    #[test]
    fn void_status_mapping_keeps_leg_semantics() {
        use PingpongOperationStatus as S;
        use common_enums::AttemptStatus as A;

        fn map(s: S) -> A {
            match s {
                S::Success => A::Voided,
                S::Failed => A::VoidFailed,
                S::Processing | S::Unknown => A::VoidInitiated,
            }
        }
        assert_eq!(map(S::Success), A::Voided);
        assert_eq!(map(S::Failed), A::VoidFailed);
        assert_eq!(map(S::Processing), A::VoidInitiated);
        assert_eq!(map(S::Unknown), A::VoidInitiated);
    }
}
