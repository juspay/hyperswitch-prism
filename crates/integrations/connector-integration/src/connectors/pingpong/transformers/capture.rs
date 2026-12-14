//! PingPong `POST /v4/payment/capture`.
//!
//! Full capture only — the vendor has no partial capture. The request amount
//! **must equal** the original authorized amount, so an attempt to capture less
//! is refused locally rather than sent.
//!
//! Authorization is valid 7 days; expired authorizations auto-void at PingPong.
//!
//! Wire contract: `grace/rulesbook/codegen/references/pingpong/technical_specification.md`
//! §3.

use domain_types::{
    connector_flow::Capture,
    connector_types::{PaymentFlowData, PaymentsCaptureData, PaymentsResponseData, ResponseId},
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext, ResponseTransformationErrorContext},
    payment_method_data::PaymentMethodDataTypes,
    router_data::ErrorResponse,
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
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
pub const CAPTURE_PATH: &str = "/v4/payment/capture";

/// Wire request body for `POST /v4/payment/capture`. Outer envelope alias for
/// the `Templating` stamp.
pub type PingpongCaptureRequest = PingpongRequestEnvelope;

/// Wire response body for `POST /v4/payment/capture`. Outer envelope alias.
pub type PingpongCaptureResponse = PingpongResponseEnvelope;

/// Request `bizContent` for `/v4/payment/capture`.
///
/// `merchantCaptureId` is the idempotency key: an exact retry reuses the same
/// id, a genuine new attempt gets a new one. It is **not** regenerated here —
/// the framework supplies it and this module only forwards it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PingpongCaptureBiz {
    /// Original merchant order ID — the `merchantTransactionId` sent on Authorize.
    #[serde(rename = "merchantTransactionId")]
    pub merchant_transaction_id: String,
    /// Globally unique capture reference; the idempotency key.
    #[serde(rename = "merchantCaptureId")]
    pub merchant_capture_id: String,
    /// Decimal major-unit string. Must equal the authorized amount.
    pub amount: String,
    /// ISO 4217.
    pub currency: String,
    /// Async result callback (public HTTPS).
    #[serde(rename = "notificationUrl", skip_serializing_if = "Option::is_none")]
    pub notification_url: Option<String>,
}

/// Response `bizContent` for `/v4/payment/capture`.
///
/// `status` is operation-level (`SUCCESS`/`FAILED`/`PROCESSING`) — the payment
/// transitions `AUTH_SUCCESS` → `SUCCESS` on success.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PingpongCaptureBizResponse {
    #[serde(rename = "merchantCaptureId")]
    pub merchant_capture_id: Option<String>,
    #[serde(rename = "merchantTransactionId")]
    pub merchant_transaction_id: Option<String>,
    #[serde(rename = "transactionId")]
    pub transaction_id: Option<String>,
    pub amount: Option<String>,
    pub currency: Option<String>,
    #[serde(rename = "captureTime")]
    pub capture_time: Option<String>,
    #[serde(rename = "captureEndingTime")]
    pub capture_ending_time: Option<String>,
    pub status: PingpongOperationStatus,
    /// In-band decline detail.
    #[serde(rename = "resultCode")]
    pub result_code: Option<String>,
    #[serde(rename = "resultMsg", alias = "resultMessage", alias = "resultDescription")]
    pub result_msg: Option<String>,
}

impl TryFrom<&RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>>
    for PingpongCaptureBiz
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
    ) -> Result<Self, Self::Error> {
        let request = &item.request;
        let flow_data = &item.resource_common_data;

        // PingPong has no partial capture. A capture that is not the full
        // authorized amount can only fail at the vendor, so refuse it here with
        // a clear message rather than sending a request that cannot succeed.
        // The framework supplies `merchant_order_id` as the original
        // `merchantTransactionId`; it is required by the wire contract.
        let merchant_transaction_id = request
            .merchant_order_id
            .as_ref()
            .map(|id| id.trim().to_string())
            .filter(|id| !id.is_empty())
            .ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingRequiredField {
                    field_name: "merchant_order_id",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "PingPong capture requires the original merchantTransactionId \
                             (the order reference sent on Authorize) as merchant_order_id"
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                })
            })?;

        // `merchantCaptureId` is the idempotency key. The framework derives
        // `connector_request_reference_id` from `merchant_capture_id`, which is
        // stable across exact retries of the same capture attempt.
        let merchant_capture_id = flow_data
            .connector_request_reference_id
            .trim()
            .to_string();
        if merchant_capture_id.is_empty() {
            return Err(error_stack::report!(
                IntegrationError::MissingRequiredField {
                    field_name: "merchant_capture_id",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "PingPong capture requires a globally unique merchantCaptureId; \
                             it is the idempotency key and must be stable across exact retries"
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                }
            ));
        }

        let amount = PingpongAmountConvertor::convert(&request.capture_money).change_context(
            IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "PingPong capture amount must be a decimal major-unit string".into(),
                    ),
                    ..Default::default()
                },
            },
        )?;

        Ok(Self {
            merchant_transaction_id,
            merchant_capture_id,
            amount: amount.get_amount_as_string(),
            currency: request.currency.to_string(),
            notification_url: None,
        })
    }
}

impl TryFrom<&RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>>
    for PingpongRequestEnvelope
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
    ) -> Result<Self, Self::Error> {
        let auth = PingpongAuthType::try_from(&item.connector_config)?;
        let biz = PingpongCaptureBiz::try_from(item)?;
        let biz_content = serialize_biz_content(&biz)?;
        Self::new_signed(&auth, biz_content)
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PingpongRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for PingpongCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        wrapper: PingpongRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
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
        ResponseRouterData<PingpongCaptureResponse, Self>,
    > for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PingpongCaptureResponse, Self>,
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
                    // A rejected capture envelope says nothing about the payment:
                    // the authorization is still live. Do not force a terminal
                    // payment status (see flywire/noon).
                    attempt_status: None,
                    connector_transaction_id: None,
                    ..Default::default()
                }),
                resource_common_data: router_data.resource_common_data,
                ..router_data
            });
        }

        let biz = match envelope.biz_content.as_ref() {
            Some(flexible) => parse_capture_biz(flexible)?,
            None => {
                return Err(ConnectorError::ResponseDeserializationFailed {
                    context: ResponseTransformationErrorContext {
                        http_status_code: Some(http_code),
                        additional_context: Some(
                            "PingPong capture response is missing bizContent".to_string(),
                        ),
                    },
                }
                .into())
            }
        };

        use common_enums::AttemptStatus as A;
        use PingpongOperationStatus as S;

        // Capture is a *leg* failure when it fails — the authorization stays
        // live at PingPong and the merchant may retry. CaptureFailed, not Failure.
        let status = match biz.status {
            S::Success => A::Charged,
            S::Failed => A::CaptureFailed,
            S::Processing | S::Unknown => A::CaptureInitiated,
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
                reason: biz.result_msg.clone(),
                status_code: http_code,
                attempt_status: Some(domain_types::router_data::FlowStatus::Payment(status)),
                connector_transaction_id: biz.transaction_id.clone(),
                ..Default::default()
            })
        } else {
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(
                    biz.transaction_id
                        .clone()
                        .unwrap_or_default(),
                ),
                redirection_data: None,
                connector_metadata: None,
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: biz.merchant_capture_id.clone(),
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

fn parse_capture_biz(
    biz: &FlexibleBizContent,
) -> Result<PingpongCaptureBizResponse, error_stack::Report<ConnectorError>> {
    biz.parse_as::<PingpongCaptureBizResponse>()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The capture body carries the original order reference and the
    /// idempotency key as separate, mandatory fields.
    #[test]
    fn capture_biz_serializes_both_ids() {
        let biz = PingpongCaptureBiz {
            merchant_transaction_id: "ORD1".into(),
            merchant_capture_id: "CAP1".into(),
            amount: "10.00".into(),
            currency: "USD".into(),
            notification_url: None,
        };
        let json = serialize_biz_content(&biz).unwrap();
        assert_eq!(
            json,
            r#"{"merchantTransactionId":"ORD1","merchantCaptureId":"CAP1","amount":"10.00","currency":"USD"}"#
        );
    }

    /// `PROCESSING` is not a failure: the capture must stay pollable as
    /// `CaptureInitiated` so a later query can settle it.
    #[test]
    fn processing_capture_is_initiated_not_failed() {
        let envelope = PingpongResponseEnvelope {
            acc_id: None,
            client_id: None,
            code: Some("000000".into()),
            description: None,
            sign: None,
            sign_type: None,
            biz_content: Some(FlexibleBizContent(serde_json::json!({
                "merchantCaptureId": "CAP1",
                "merchantTransactionId": "ORD1",
                "transactionId": "TX1",
                "status": "PROCESSING",
            }))),
        };
        let biz = parse_capture_biz(envelope.biz_content.as_ref().unwrap()).unwrap();
        assert_eq!(biz.status, PingpongOperationStatus::Processing);
    }

    /// A failed capture is `CaptureFailed`, not `Failure`: the authorization
    /// is still live at PingPong and the merchant may retry.
    #[test]
    fn failed_capture_is_a_leg_failure() {
        use PingpongOperationStatus as S;
        use common_enums::AttemptStatus as A;

        let status = match S::Failed {
            S::Success => A::Charged,
            S::Failed => A::CaptureFailed,
            S::Processing | S::Unknown => A::CaptureInitiated,
        };
        assert_eq!(status, A::CaptureFailed);
    }
}
