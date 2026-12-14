use std::collections::HashMap;

use common_enums::{AttemptStatus, AuthenticationType, CaptureMethod, RefundStatus};
use common_utils::{
    types::{MinorUnit, StringMinorUnit},
    Method,
};
use domain_types::{
    connector_flow::{Authorize, Capture, PSync, PreAuthenticate, RSync, Refund, Void},
    connector_types::{
        PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData, PaymentsCaptureData,
        PaymentsPreAuthenticateData, PaymentsResponseData, PaymentsSyncData, RefundFlowData,
        RefundSyncData, RefundsData, RefundsResponseData, ResponseId,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes, RawCardNumber},
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_response_types::RedirectForm,
};
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use crate::connectors::saferpay::{SaferpayAmountConvertor, SaferpayRouterData};
use crate::types::ResponseRouterData;

mod common;
mod psync;
mod refund;
mod rsync;
mod utils;
mod void;

pub use common::*;
pub use psync::*;
pub use refund::*;
pub use rsync::*;
use utils::*;
pub use void::*;

/// The Authorize flow speaks to two different endpoints.
///
/// * Non-3DS: `AuthorizeDirect` with the raw card.
/// * 3DS settle: `Authorize {Token}`, finalising the journey `PreAuthenticate` opened.
///
/// Either way this flow is where the money moves. See `is_three_ds_settlement`.
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum SaferpayAuthorizeRequest<T: PaymentMethodDataTypes> {
    /// `POST /Payment/v1/Transaction/AuthorizeDirect`
    Direct(Box<SaferpayCardAuthorizationRequest<T>>),
    /// `POST /Payment/v1/Transaction/Authorize`
    Settle {
        #[serde(rename = "RequestHeader")]
        request_header: SaferpayRequestHeader,
        /// The `Initialize` session token. Presenting it is what finalises and
        /// authorizes the payment, so it is a bearer credential.
        #[serde(rename = "Token")]
        token: Secret<String>,
    },
}

type AuthorizeRouterData<T> =
    RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>;

/// `true` when this Authorize is the 3DS settle leg rather than a fresh charge.
///
/// `PreAuthenticate` opens the journey with `Initialize` and returns a redirect; the caller
/// stops there (`should_continue_after_preauthenticate` defaults to false), so a 3DS attempt
/// never reaches Authorize before the shopper has been away. When it comes back, the caller
/// re-enters through complete-authorize with `redirect_response` populated — that is the
/// signal, and it is the same one Ilixium keys on (`ilixium::is_three_ds_completion`).
pub fn is_three_ds_settlement<T: PaymentMethodDataTypes>(
    request: &PaymentsAuthorizeData<T>,
) -> bool {
    request.redirect_response.is_some()
}

/// The Saferpay session `Token` published by `PreAuthenticate`.
///
/// It rides in `connector_metadata`, which the caller persists on the attempt and hands back
/// on the settle Authorize as `connector_feature_data` — the same channel Paysafe uses to
/// carry its payment handle across a redirect.
fn settle_token<T: PaymentMethodDataTypes>(request: &PaymentsAuthorizeData<T>) -> Option<String> {
    request
        .connector_feature_data
        .as_ref()
        .and_then(|metadata| {
            metadata
                .peek()
                .get(SAFERPAY_TOKEN_METADATA_KEY)
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|token| !token.is_empty())
                .map(str::to_string)
        })
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<SaferpayRouterData<AuthorizeRouterData<T>, T>> for SaferpayAuthorizeRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(item: SaferpayRouterData<AuthorizeRouterData<T>, T>) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        let common = &router_data.resource_common_data;
        let auth = SaferpayAuthType::try_from(&router_data.connector_config)?;

        // 3DS settle: spend the session token PreAuthenticate obtained. The card is not
        // read here — Saferpay needs only the token — even though the caller rehydrates it
        // from the temp locker to satisfy the framework's payment-method requirement.
        if is_three_ds_settlement(request) {
            let token = settle_token(request)
                .ok_or_else(|| missing_field("connector_feature_data.saferpay_token"))?;
            return Ok(Self::Settle {
                request_header: SaferpayRequestHeader::new(&auth, payment_request_id(common)),
                token: Secret::new(token),
            });
        }

        let card = match &request.payment_method_data {
            PaymentMethodData::Card(card) => card,
            _ => {
                return Err(error_stack::report!(IntegrationError::NotImplemented(
                    "Only card payments are supported by saferpay".to_string(),
                    context(),
                )))
            }
        };

        // Saferpay's Transaction interface has no field to carry an externally
        // obtained CAVV/ECI/dsTransId: 3DS is always run by Saferpay itself through
        // the PreAuthenticate redirect, so merchant-supplied authentication data
        // cannot be honoured. (The 3DS settle leg was handled above.)
        if request.authentication_data.is_some() {
            return Err(not_supported(
                "External/merchant-provided 3DS authentication data".to_string(),
            ));
        }

        // Saferpay has no sale mode. There is no capture field on `AuthorizeDirect` or
        // `Initialize`, no combined authorize+capture endpoint anywhere in the Payment
        // API, and no terminal-level capture setting — the only "auto" switch on a
        // terminal is `AutoCloseDailyStatement`, which closes the daily batch of
        // *already captured* transactions. Saferpay also ignores unknown request fields
        // silently, so there is nothing to send speculatively either.
        //
        // Accepting `Automatic` would therefore mean reporting `requires_capture` and
        // leaving the money unmoved with no error, until the authorization expires.
        // Refuse it instead, so the caller finds out at authorize time.
        if let Some(method @ (CaptureMethod::Automatic | CaptureMethod::SequentialAutomatic)) =
            &request.capture_method
        {
            return Err(capture_method_not_supported(*method));
        }

        // Mandates, MIT and tokenization are out of scope: Saferpay expresses them
        // through Secure Card Data / `Alias`, which this integration does not
        // implement. Reject rather than silently dropping the intent.
        if request.mandate_id.is_some() || request.setup_mandate_details.is_some() {
            return Err(not_supported("Mandates / stored credentials".to_string()));
        }

        let exp_year = card
            .get_expiry_year_4_digit()
            .expose()
            .parse::<u16>()
            .map_err(|_| {
                error_stack::report!(IntegrationError::InvalidDataFormat {
                    field_name: "card_exp_year",
                    context: context(),
                })
            })?;
        let exp_month = card.card_exp_month.peek().parse::<u8>().map_err(|_| {
            error_stack::report!(IntegrationError::InvalidDataFormat {
                field_name: "card_exp_month",
                context: context(),
            })
        })?;

        let amount = SaferpayAmountConvertor::convert(&request.money)?;

        let description = common
            .description
            .clone()
            .unwrap_or_else(|| DEFAULT_PAYMENT_DESCRIPTION.to_string());

        // A 3DS attempt never reaches this flow for the initial charge — PreAuthenticate
        // owns `Initialize`. Reaching here with ThreeDs means the authentication legs did
        // not run, which on the hyperswitch path means the connector's
        // `is_pre_authentication_flow_required` predicate is not wired up. Failing loudly
        // beats silently charging without authentication.
        if common.auth_type == AuthenticationType::ThreeDs {
            return Err(not_supported(
                "3DS on AuthorizeDirect — the PreAuthenticate leg must run first".to_string(),
            ));
        }

        Ok(Self::Direct(Box::new(SaferpayCardAuthorizationRequest {
            request_header: SaferpayRequestHeader::new(&auth, payment_request_id(common)),
            terminal_id: auth.terminal_id.clone(),
            payment: SaferpayPaymentDetails {
                amount: SaferpayAmount {
                    value: amount,
                    currency_code: request.currency,
                },
                order_id: truncate_order_id(&common.connector_request_reference_id),
                description,
            },
            payment_means: SaferpayPaymentMeans {
                card: SaferpayCardDetails {
                    number: card.card_number.clone(),
                    exp_year: Secret::new(exp_year),
                    exp_month: Secret::new(exp_month),
                    verification_code: Some(card.card_cvc.clone()),
                    holder_name: card.get_optional_cardholder_name(),
                },
            },
            return_url: None,
            authentication: None,
        })))
    }
}

// =============================================================================
// ERROR RESPONSE
// =============================================================================

/// Saferpay error body (HTTP 400/401/402/403/406/415/500).
///
/// `ErrorDetail` is an **array of strings**, not a string.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaferpayErrorResponse {
    #[serde(rename = "ResponseHeader")]
    pub response_header: Option<SaferpayResponseHeader>,
    #[serde(rename = "Behavior")]
    pub behavior: Option<String>,
    #[serde(rename = "ErrorName")]
    pub error_name: Option<String>,
    #[serde(rename = "ErrorMessage")]
    pub error_message: Option<String>,
    #[serde(rename = "ErrorDetail")]
    pub error_detail: Option<Vec<String>>,
    #[serde(rename = "TransactionId")]
    pub transaction_id: Option<String>,
    #[serde(rename = "OrderId")]
    pub order_id: Option<String>,
    #[serde(rename = "PayerMessage")]
    pub payer_message: Option<String>,
    #[serde(rename = "ProcessorName")]
    pub processor_name: Option<String>,
    #[serde(rename = "ProcessorResult")]
    pub processor_result: Option<String>,
    #[serde(rename = "ProcessorMessage")]
    pub processor_message: Option<String>,
}

impl SaferpayErrorResponse {
    pub fn to_error_response(&self, status_code: u16) -> ErrorResponse {
        let message = self
            .error_message
            .clone()
            .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string());
        let reason = self
            .error_detail
            .as_ref()
            .filter(|details| !details.is_empty())
            .map(|details| details.join(" "))
            .or_else(|| self.payer_message.clone())
            .or_else(|| self.error_message.clone());

        ErrorResponse {
            status_code,
            code: self
                .error_name
                .clone()
                .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string()),
            message,
            reason,
            attempt_status: None,
            connector_transaction_id: self.transaction_id.clone(),
            // Saferpay explicitly documents that ProcessorResult must not drive
            // decisions; it is surfaced verbatim and nothing more.
            network_decline_code: self.processor_result.clone(),
            network_advice_code: None,
            network_error_message: self.processor_message.clone(),
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_response: None,
            typed_connector_request: None,
        }
    }

    pub fn to_refund_error_response(&self, status_code: u16) -> ErrorResponse {
        ErrorResponse {
            attempt_status: Some(FlowStatus::Refund(RefundStatus::Failure)),
            ..self.to_error_response(status_code)
        }
    }
}

// =============================================================================
// AUTHORIZE RESPONSE
// =============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SaferpayAuthorizeResponse(pub SaferpayPaymentsResponse);

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<SaferpayAuthorizeResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<SaferpayAuthorizeResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response.0;

        // Both arms of this flow — `AuthorizeDirect` (non-3DS) and the read-only
        // `Inquire` that tails a completed 3DS journey — answer with a `Transaction`.
        // There is no token-bearing arm any more: `Initialize` lives in PreAuthenticate.
        let transaction = response.transaction.as_ref().ok_or_else(|| {
            error_stack::report!(crate::utils::unexpected_response_fail(
                item.http_code,
                "saferpay: Authorize response carried no Transaction object",
            ))
        })?;

        {
            let status = transaction.attempt_status();
            Ok(Self {
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(transaction.id.clone()),
                    redirection_data: None,
                    mandate_reference: None,
                    connector_metadata: transaction.connector_metadata(),
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: transaction
                        .six_transaction_reference
                        .clone()
                        .or_else(|| transaction.order_id.clone()),
                    incremental_authorization_allowed: None,
                    splits: None,
                    status_code: item.http_code,
                    payment_account_reference: None,
                }),
                resource_common_data: PaymentFlowData {
                    status,
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            })
        }
    }
}

// =============================================================================
// PRE-AUTHENTICATE — `Initialize` (opens the 3DS journey)
// =============================================================================

/// Body for `POST /Payment/v1/Transaction/Initialize`.
///
/// Same shape as `AuthorizeDirect` plus `ReturnUrl` and `Authentication`; the
/// presence of `ReturnUrl` is what makes Saferpay return a redirect instead of
/// authorizing inline.
#[derive(Debug, Clone, Serialize)]
#[serde(transparent)]
pub struct SaferpayPreAuthenticateRequest<T: PaymentMethodDataTypes>(
    pub SaferpayCardAuthorizationRequest<T>,
);

type PreAuthenticateRouterData<T> = RouterDataV2<
    PreAuthenticate,
    PaymentFlowData,
    PaymentsPreAuthenticateData<T>,
    PaymentsResponseData,
>;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<SaferpayRouterData<PreAuthenticateRouterData<T>, T>>
    for SaferpayPreAuthenticateRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: SaferpayRouterData<PreAuthenticateRouterData<T>, T>,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        let common = &router_data.resource_common_data;

        let card = match &request.payment_method_data {
            Some(PaymentMethodData::Card(card)) => card,
            _ => {
                return Err(error_stack::report!(IntegrationError::NotImplemented(
                    "Only card payments are supported by saferpay".to_string(),
                    context(),
                )))
            }
        };

        if request.mandate_reference.is_some() {
            return Err(not_supported("Mandates / stored credentials".to_string()));
        }

        // Same reasoning as the Authorize leg: Saferpay has no sale mode, so an
        // authorization opened here still has to be settled by an explicit Capture.
        // Refuse at the opening leg rather than after the shopper has completed 3DS.
        if let Some(method @ (CaptureMethod::Automatic | CaptureMethod::SequentialAutomatic)) =
            &request.capture_method
        {
            return Err(capture_method_not_supported(*method));
        }

        let auth = SaferpayAuthType::try_from(&router_data.connector_config)?;

        let exp_year = card
            .get_expiry_year_4_digit()
            .expose()
            .parse::<u16>()
            .map_err(|_| {
                error_stack::report!(IntegrationError::InvalidDataFormat {
                    field_name: "card_exp_year",
                    context: context(),
                })
            })?;
        let exp_month = card.card_exp_month.peek().parse::<u8>().map_err(|_| {
            error_stack::report!(IntegrationError::InvalidDataFormat {
                field_name: "card_exp_month",
                context: context(),
            })
        })?;

        let amount = SaferpayAmountConvertor::convert(&request.money)?;

        // `continue_redirection_url` first, deliberately. It is the URL that routes the
        // returning shopper into the caller's complete-authorize path, which is what
        // dispatches the settle Authorize. Landing on the plain return URL instead would
        // leave the payment stuck at `AuthenticationPending`, because the second leg
        // would never be issued.
        let url = request
            .continue_redirection_url
            .clone()
            .map(|url| url.to_string())
            .or_else(|| request.router_return_url.clone().map(|url| url.to_string()))
            .or_else(|| common.return_url.clone())
            .ok_or_else(|| missing_field("continue_redirection_url"))?;

        Ok(Self(SaferpayCardAuthorizationRequest {
            request_header: SaferpayRequestHeader::new(&auth, payment_request_id(common)),
            terminal_id: auth.terminal_id.clone(),
            payment: SaferpayPaymentDetails {
                amount: SaferpayAmount {
                    value: amount,
                    currency_code: request.currency.ok_or_else(|| missing_field("currency"))?,
                },
                order_id: truncate_order_id(&common.connector_request_reference_id),
                description: common
                    .description
                    .clone()
                    .unwrap_or_else(|| DEFAULT_PAYMENT_DESCRIPTION.to_string()),
            },
            payment_means: SaferpayPaymentMeans {
                card: SaferpayCardDetails {
                    number: card.card_number.clone(),
                    exp_year: Secret::new(exp_year),
                    exp_month: Secret::new(exp_month),
                    verification_code: Some(card.card_cvc.clone()),
                    holder_name: card.get_optional_cardholder_name(),
                },
            },
            return_url: Some(SaferpayReturnUrl { url }),
            authentication: Some(SaferpayAuthentication {
                three_ds_challenge: "FORCE",
            }),
        }))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SaferpayPreAuthenticateResponse(pub SaferpayPaymentsResponse);

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<SaferpayPreAuthenticateResponse, Self>>
    for PreAuthenticateRouterData<T>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<SaferpayPreAuthenticateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response.0;

        let token = response.token.clone().ok_or_else(|| {
            error_stack::report!(crate::utils::unexpected_response_fail(
                item.http_code,
                "saferpay: Initialize response carried no Token",
            ))
        })?;

        // `RedirectRequired: false` means Saferpay resolved authentication inline and
        // no browser step is needed. The token still has to be spent by
        // the settle Authorize, so the only difference is that no redirect is emitted.
        let redirection_data = if response.redirect_required.unwrap_or(false) {
            response.redirect_form().map(Box::new)
        } else {
            None
        };

        // The token travels in `connector_feature_data` on the common data — the channel
        // the framework reads for this leg (it does not read it off the response variant).
        // The caller persists it as `connector_metadata` on the attempt and hands it back
        // on the settle Authorize.
        Ok(Self {
            response: Ok(PaymentsResponseData::PreAuthenticateResponse {
                resource_id: Some(ResponseId::ConnectorTransactionId(token.clone())),
                redirection_data,
                // The token's carrier is `connector_feature_data` below; the caller
                // persists that as `connector_metadata` and hands it back on the settle
                // Authorize. No 3DS protocol data exists to report here — Saferpay runs
                // the authentication itself and never returns a CAVV/ECI.
                authentication_data: None,
                connector_response_reference_id: None,
                status_code: item.http_code,
            }),
            resource_common_data: PaymentFlowData {
                status: AttemptStatus::AuthenticationPending,
                connector_feature_data: response.initialize_metadata(&token).map(Secret::new),
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

// =============================================================================
// CAPTURE
// =============================================================================

/// `POST /Payment/v1/Transaction/Capture`. Carries no `TerminalId`; the optional
/// `Amount` block makes it a partial capture.
#[derive(Debug, Clone, Serialize)]
pub struct SaferpayCaptureRequest {
    #[serde(rename = "RequestHeader")]
    pub request_header: SaferpayRequestHeader,
    #[serde(rename = "TransactionReference")]
    pub transaction_reference: SaferpayTransactionReference,
    #[serde(rename = "Amount", skip_serializing_if = "Option::is_none")]
    pub amount: Option<SaferpayAmount>,
}

type CaptureRouterData =
    RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<SaferpayRouterData<CaptureRouterData, T>> for SaferpayCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(item: SaferpayRouterData<CaptureRouterData, T>) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;

        // Saferpay settles an authorization with a single Capture. Splitting one
        // authorization across several captures needs MultipartCapture /
        // MultipartFinalize, which are out of scope.
        if request.is_multiple_capture() {
            return Err(not_supported("Multiple partial captures".to_string()));
        }
        if let Some(method @ (CaptureMethod::ManualMultiple | CaptureMethod::Scheduled)) =
            &request.capture_method
        {
            return Err(not_supported(format!("{method} capture")));
        }

        let auth = SaferpayAuthType::try_from(&router_data.connector_config)?;
        let transaction_id = request
            .connector_transaction_id
            .get_connector_transaction_id()
            .map_err(|_| missing_field("connector_transaction_id"))?;

        let amount = SaferpayAmountConvertor::convert(&request.capture_money)?;

        Ok(Self {
            request_header: SaferpayRequestHeader::new(
                &auth,
                payment_request_id(&router_data.resource_common_data),
            ),
            transaction_reference: SaferpayTransactionReference { transaction_id },
            amount: Some(SaferpayAmount {
                value: amount,
                currency_code: request.currency,
            }),
        })
    }
}

fn authorized_amount_from_metadata(request: &PaymentsCaptureData) -> Option<MinorUnit> {
    let value = request
        .connector_feature_data
        .as_ref()?
        .peek()
        .get(AUTHORIZED_AMOUNT_METADATA_KEY)?;

    value
        .as_str()
        .and_then(|amount| amount.parse::<i64>().ok())
        .or_else(|| value.as_i64())
        .map(MinorUnit::new)
}

impl TryFrom<ResponseRouterData<SaferpayCaptureResponse, Self>> for CaptureRouterData {
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<SaferpayCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let request = &item.router_data.request;

        // Capture carries only the amount being captured, not the authorization
        // total. Prefer the common-data total when a caller supplies it, otherwise
        // use the total persisted from Authorize/PSync connector metadata. If an old
        // caller supplies neither, report PartialCharged conservatively rather than
        // claiming that the entire authorization was settled.
        let authorized_amount = item
            .router_data
            .resource_common_data
            .money
            .as_ref()
            .map(|money| money.amount())
            .or_else(|| authorized_amount_from_metadata(request));
        let is_partial = authorized_amount
            .map(|amount| amount > request.capture_money.amount())
            .unwrap_or(true);

        let status = response.attempt_status(is_partial);

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                // Echoed from the request: the response has no transaction id, and
                // every later operation still keys off the authorization's id.
                resource_id: request.connector_transaction_id.clone(),
                redirection_data: None,
                mandate_reference: None,
                // The Refund flow references `CaptureId`, never the transaction id,
                // so it has to survive this response.
                connector_metadata: Some(
                    serde_json::json!({ CAPTURE_ID_METADATA_KEY: response.capture_id }),
                ),
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: None,
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
