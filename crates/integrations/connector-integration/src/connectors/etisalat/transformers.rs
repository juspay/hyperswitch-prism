use common_enums::{AttemptStatus, CaptureMethod, Currency, RefundStatus};
use common_utils::types::StringMajorUnit;
use domain_types::{
    connector_flow::{Authorize, Capture, Refund, RepeatPayment, Void},
    connector_types::{
        MandateReference, PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData,
        PaymentsCaptureData, PaymentsResponseData, RefundFlowData, RefundsData,
        RefundsResponseData, RepeatPaymentData, ResponseId,
    },
    errors::{
        ConnectorError, IntegrationError, IntegrationErrorContext,
        ResponseTransformationErrorContext,
    },
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes, RawCardNumber},
    router_data::{ConnectorResponseData, ConnectorSpecificConfig, FlowStatus},
    router_data_v2::RouterDataV2,
};
use error_stack::{Report, ResultExt};
use hyperswitch_masking::Secret;
use serde::{Deserialize, Serialize};

use super::EtisalatRouterData;
use crate::{types::ResponseRouterData, utils};

mod common;
mod refund;
mod void;

pub use common::*;
pub use refund::*;
pub use void::*;

/// `TransactionHint` primitives used by the flows this connector implements.
mod hint {
    /// Authorization is captured immediately (Authorize + Capture in one call).
    pub const AUTO_CAPTURE: &str = "CPT:Y;";
    /// Authorization is held; a separate Capture call is required to settle.
    pub const MANUAL_CAPTURE: &str = "CPT:N;";
    /// Auto-reverse any leftover balance after a partial capture.
    pub const CAPTURE_AUTO_REVERSE: &str = "RVS:Y";
    /// Keep the leftover balance available after a partial capture.
    pub const CAPTURE_KEEP_BALANCE: &str = "RVS:N";
}

// ----------------------------------------------------------------------------
// Authorize
// ----------------------------------------------------------------------------

/// The outer envelope Etisalat expects for the Authorization endpoint.
#[derive(Debug, Serialize)]
pub struct EtisalatAuthorizeRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    #[serde(rename = "Authorization")]
    pub authorization: EtisalatAuthorizePayload<T>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct EtisalatAuthorizePayload<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    customer: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    store: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    terminal: Option<String>,
    channel: EtisalatChannel,
    currency: Currency,
    amount: StringMajorUnit,
    #[serde(rename = "OrderID")]
    order_id: String,
    order_name: String,
    transaction_hint: String,
    card_number: RawCardNumber<T>,
    expiry_month: Secret<String>,
    expiry_year: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    verify_code: Option<Secret<String>>,
    user_name: Secret<String>,
    password: Secret<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EtisalatRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for EtisalatAuthorizeRequest<T>
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: EtisalatRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let request = &item.router_data.request;
        let router_data = &item.router_data;

        let card = match request.payment_method_data.clone() {
            PaymentMethodData::Card(card) => card,
            other => {
                return Err(IntegrationError::NotImplemented(
                    "Etisalat authorize supports only raw card payments".to_string(),
                    IntegrationErrorContext {
                        suggested_action: Some(
                            "Send `payment_method_data` as PaymentMethodData::Card. \
                             Etisalat does not accept wallet tokens (ApplePay / GooglePay) \
                             on this integration."
                                .to_string(),
                        ),
                        doc_url: None,
                        additional_context: Some(format!(
                            "Received payment_method_data variant: {other:?}"
                        )),
                    },
                )
                .into())
            }
        };

        let auth = EtisalatAuthType::try_from(&router_data.connector_config)?;
        let amount = item
            .connector
            .amount_converter
            .convert(&request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: utils::amount_conversion_ctx(
                    "authorize",
                    &request.money.amount(),
                    &request.currency,
                ),
            })?;

        let transaction_hint = if request.is_auto_capture() {
            hint::AUTO_CAPTURE.to_string()
        } else {
            hint::MANUAL_CAPTURE.to_string()
        };

        let reference_id = router_data
            .resource_common_data
            .connector_request_reference_id
            .as_str();
        let order_id = build_order_id(reference_id);
        let order_name = build_order_name(request.merchant_order_id.as_deref(), reference_id);

        // NOTE: mandate setup is intentionally not attempted on this path even
        // if `setup_future_usage=OffSession` is present on the CIT — EPG's
        // MOTO endpoint rejects `Recurrence: {Type: M}` with 6801 unless the
        // merchant has an explicit enablement flag set by Etisalat, and the
        // documented path for recurrence registration is the 3DS Registration
        // flow (PDF §9.1) which this integration does not implement.
        //
        // The RepeatPayment MIT still works when the caller supplies a
        // RecurrenceID sourced out of band from a 3DS Registration.

        let payload = EtisalatAuthorizePayload {
            customer: auth.customer,
            store: None,
            terminal: None,
            channel: EtisalatChannel::Web,
            currency: request.currency,
            amount,
            order_id,
            order_name,
            transaction_hint,
            card_number: card.card_number.clone(),
            expiry_month: card.card_exp_month.clone(),
            expiry_year: card.get_expiry_year_4_digit(),
            verify_code: Some(card.card_cvc.clone()),
            user_name: auth.user_name,
            password: auth.password,
        };

        Ok(Self {
            authorization: payload,
        })
    }
}

// ----------------------------------------------------------------------------
// Capture
// ----------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct EtisalatCaptureRequest {
    #[serde(rename = "Capture")]
    pub capture: EtisalatCapturePayload,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct EtisalatCapturePayload {
    customer: Secret<String>,
    #[serde(rename = "TransactionID")]
    transaction_id: String,
    amount: StringMajorUnit,
    currency: Currency,
    transaction_hint: String,
    user_name: Secret<String>,
    password: Secret<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EtisalatRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for EtisalatCaptureRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: EtisalatRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let request = &item.router_data.request;
        let auth = EtisalatAuthType::try_from(&item.router_data.connector_config)?;

        let amount = item
            .connector
            .amount_converter
            .convert(&request.capture_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: utils::amount_conversion_ctx(
                    "capture",
                    &request.capture_money.amount(),
                    &request.currency,
                ),
            })?;

        // `amount_capturable` is None on this path (domain_types hardcodes it);
        // derive partial vs full from the authorized amount in resource_common_data.amount.
        // Partial captures keep the residual balance (RVS:N). Full captures release it (RVS:Y).
        let authorized = item
            .router_data
            .resource_common_data
            .money
            .as_ref()
            .map(|m| m.amount());
        let is_partial = match authorized {
            Some(auth_amount) => request.capture_money.amount() < auth_amount,
            None => false,
        };
        let transaction_hint = if is_partial {
            hint::CAPTURE_KEEP_BALANCE.to_string()
        } else {
            hint::CAPTURE_AUTO_REVERSE.to_string()
        };

        Ok(Self {
            capture: EtisalatCapturePayload {
                customer: auth.customer,
                transaction_id: request.get_connector_transaction_id()?,
                amount,
                currency: request.currency,
                transaction_hint,
                user_name: auth.user_name,
                password: auth.password,
            },
        })
    }
}

// ----------------------------------------------------------------------------
// RepeatPayment (MIT — sends TransactionID of the master mandate txn,
// no card details, Channel=R)
// ----------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct EtisalatRepeatPaymentRequest {
    #[serde(rename = "Authorization")]
    pub authorization: EtisalatRepeatPaymentPayload,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct EtisalatRepeatPaymentPayload {
    customer: Secret<String>,
    channel: EtisalatChannel,
    currency: Currency,
    amount: StringMajorUnit,
    #[serde(rename = "OrderID")]
    order_id: String,
    order_name: String,
    transaction_hint: String,
    #[serde(rename = "TransactionID")]
    transaction_id: String,
    user_name: Secret<String>,
    password: Secret<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EtisalatRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for EtisalatRepeatPaymentRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: EtisalatRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let request = &item.router_data.request;
        let router_data = &item.router_data;

        // Etisalat MIT charges always auto-capture; there is no hold/manual-capture
        // variant for off-session transactions.
        if matches!(
            request.capture_method,
            Some(CaptureMethod::Manual) | Some(CaptureMethod::ManualMultiple)
        ) {
            return Err(Report::new(IntegrationError::NotImplemented(
                "Manual capture is not supported for Etisalat MIT charges".to_string(),
                IntegrationErrorContext {
                    additional_context: Some(
                        "Etisalat's recurring Authorization endpoint always settles immediately \
                         (CPT:Y); no Hold variant exists for off-session transactions."
                            .to_string(),
                    ),
                    suggested_action: Some(
                        "Use capture_method: AUTOMATIC for merchant-initiated transactions."
                            .to_string(),
                    ),
                    doc_url: None,
                },
            )));
        }

        // Etisalat's recurrence design keys off the master TransactionID (the one
        // returned by the original 3DS Registration + Finalization that set up the
        // mandate). Prism carries this as `connector_mandate_id`.
        let mandate_id = request.connector_mandate_id().ok_or_else(|| {
            IntegrationError::MissingRequiredField {
                field_name: "connector_mandate_id",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "RepeatPayment requires the RecurrenceID (master TransactionID) from \
                         the original Etisalat Registration + Finalization that provisioned \
                         the mandate. Pass it as connector_mandate_id."
                            .to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "Etisalat MIT reuses stored card data referenced by a prior \
                         TransactionID. Without connector_mandate_id there is nothing to charge."
                            .to_string(),
                    ),
                },
            }
        })?;

        let auth = EtisalatAuthType::try_from(&router_data.connector_config)?;
        let amount = item
            .connector
            .amount_converter
            .convert(&request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: utils::amount_conversion_ctx(
                    "repeat_payment",
                    &request.money.amount(),
                    &request.currency,
                ),
            })?;

        let reference_id = router_data
            .resource_common_data
            .connector_request_reference_id
            .as_str();
        let order_id = build_order_id(reference_id);
        let order_name = build_order_name(None, reference_id);

        Ok(Self {
            authorization: EtisalatRepeatPaymentPayload {
                customer: auth.customer,
                channel: EtisalatChannel::Recurring,
                currency: request.currency,
                amount,
                order_id,
                order_name,
                transaction_hint: hint::AUTO_CAPTURE.to_string(),
                transaction_id: mandate_id,
                user_name: auth.user_name,
                password: auth.password,
            },
        })
    }
}

// ----------------------------------------------------------------------------
// Authorize response
// ----------------------------------------------------------------------------

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<EtisalatResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<EtisalatResponse, Self>) -> Result<Self, Self::Error> {
        let body = item.response.transaction;
        let is_auto_capture = item.router_data.request.is_auto_capture();
        let success_status = if is_auto_capture {
            AttemptStatus::Charged
        } else {
            AttemptStatus::Authorized
        };
        let status = map_attempt_status(&body, success_status, AttemptStatus::Failure);

        // The plain Authorization TransactionID is not a chargeable recurrence handle
        // — Etisalat's MIT requires a 3DS Registration flow that this connector does
        // not yet implement. Emitting a mandate_reference here would record a saved
        // mandate that fails on every subsequent MIT charge.
        let response = if body.is_success() {
            Ok(success_payments_response(&body, item.http_code, None)?)
        } else {
            Err(build_error_response(
                &body,
                item.http_code,
                Some(FlowStatus::Payment(status)),
            ))
        };

        // Route the acquirer approval_code through connector_response rather than
        // network_txn_id, which is reserved for the network transaction identifier
        // used for MIT continuity.
        let connector_response = body.approval_code.clone().and_then(|code| {
            item.router_data
                .resource_common_data
                .payment_method_type
                .map(|pmt| ConnectorResponseData::with_auth_code(code, pmt))
        });

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                connector_response,
                ..item.router_data.resource_common_data
            },
            response,
            ..item.router_data
        })
    }
}

// ----------------------------------------------------------------------------
// Capture response
// ----------------------------------------------------------------------------

impl TryFrom<ResponseRouterData<EtisalatResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<EtisalatResponse, Self>) -> Result<Self, Self::Error> {
        let body = item.response.transaction;

        // `amount_capturable` is None on the Capture path; derive partial/full
        // from the authorized amount in resource_common_data.amount instead.
        let authorized = item
            .router_data
            .resource_common_data
            .money
            .as_ref()
            .map(|m| m.amount());
        let is_partial = match authorized {
            Some(auth_amount) => item.router_data.request.capture_money.amount() < auth_amount,
            None => false,
        };
        let success_status = if is_partial {
            AttemptStatus::PartialCharged
        } else {
            AttemptStatus::Charged
        };
        let status = map_attempt_status(&body, success_status, AttemptStatus::CaptureFailed);

        let response = if body.is_success() {
            // Capture responses do not include a fresh TransactionID (PDF §6.3
            // — the successful sample only carries ResponseCode, Balance,
            // UniqueID). Reuse the txn id we just captured against so the
            // resource stays addressable downstream.
            let txn_id = item
                .router_data
                .request
                .connector_transaction_id
                .get_connector_transaction_id()
                .change_context(ConnectorError::ResponseHandlingFailed {
                    context: ResponseTransformationErrorContext {
                        http_status_code: Some(item.http_code),
                        additional_context: Some(
                            "Etisalat Capture response omitted TransactionID and the request's \
                             connector_transaction_id was not a ConnectorTransactionId variant."
                                .to_string(),
                        ),
                    },
                })?;
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(txn_id.clone()),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: body.unique_id.clone().or(Some(txn_id)),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            })
        } else {
            Err(build_error_response(
                &body,
                item.http_code,
                Some(FlowStatus::Payment(status)),
            ))
        };

        let connector_response = body.approval_code.clone().and_then(|code| {
            item.router_data
                .resource_common_data
                .payment_method_type
                .map(|pmt| ConnectorResponseData::with_auth_code(code, pmt))
        });

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                connector_response,
                ..item.router_data.resource_common_data
            },
            response,
            ..item.router_data
        })
    }
}

// ----------------------------------------------------------------------------
// RepeatPayment response
// ----------------------------------------------------------------------------

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<EtisalatResponse, Self>>
    for RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<EtisalatResponse, Self>) -> Result<Self, Self::Error> {
        let body = item.response.transaction;
        // Payer-not-present recurring charges always auto-capture on Etisalat.
        let status = map_attempt_status(&body, AttemptStatus::Charged, AttemptStatus::Failure);

        let response = if body.is_success() {
            Ok(success_payments_response(&body, item.http_code, None)?)
        } else {
            Err(build_error_response(
                &body,
                item.http_code,
                Some(FlowStatus::Payment(status)),
            ))
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            response,
            ..item.router_data
        })
    }
}
