//! Pay.com (`paydotcom`) request/response transformers.
//!
//! Wire-format notes verified against <https://apiref.pay.com/reference/>:
//!
//! * Card security code is **`cvc`** inside `source_data.card` (not `cvv`).
//! * `amount` is a JSON **integer** in minor units on create; `amount_to_capture` and
//!   `amount_to_refund` are JSON **strings**.
//! * Currency is lower-case ISO-4217 on the wire.
//! * `POST /v1/holds/{id}/capture` returns a **new `chrg_` id** — the Capture transformer
//!   rewrites `connector_transaction_id` so subsequent refunds (which require a `chrg_` id)
//!   are not rejected.
//! * Gateway-driven 3DS spans PreAuthenticate → Authenticate → Authorize; the resource id
//!   travels on `authentication_data`. See `PaydotcomAuthorizeLeg`.
//! * Wallet support is limited to the **pre-decrypted DPAN path** (`source_data.type =
//!   "network_token"`). Encrypted-blob forwarding (direct Apple Pay / Google Pay SDK) is
//!   not implemented — use the DPAN path instead.
use common_enums::{AttemptStatus, DisputeStatus, RefundStatus};
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    errors::CustomResult,
    ext_traits::ByteSliceExt,
    request::Method,
    types::{MinorUnit, StringMinorUnit},
};
use domain_types::{
    connector_flow::{
        Authenticate, Authorize, Capture, PSync, PreAuthenticate, RSync, Refund, RepeatPayment,
        SetupMandate, Void,
    },
    connector_types::{
        EventType, MandateReference, MandateReferenceId, PaymentFlowData, PaymentVoidData,
        PaymentsAuthenticateData, PaymentsAuthorizeData, PaymentsCaptureData,
        PaymentsPreAuthenticateData, PaymentsResponseData, PaymentsSyncData, RefundFlowData,
        RefundSyncData, RefundsData, RefundsResponseData, RepeatPaymentData, RequestDetails,
        ResponseId, SetupMandateRequestData,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext, WebhookError},
    payment_method_data::{
        ApplePayPaymentData, Card, GpayTokenizationData, PaymentMethodData, PaymentMethodDataTypes,
        RawCardNumber, WalletData,
    },
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_request_types::{AuthenticationData, BrowserInformation},
    router_response_types::RedirectForm,
};
use error_stack::ResultExt;
use hyperswitch_masking::{PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use crate::{
    connectors::paydotcom::PaydotcomRouterData, types::ResponseRouterData,
    utils::get_unimplemented_payment_method_error_message,
};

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
pub use utils::*;
pub use void::*;

// ===== FLOW RESPONSE TYPE ALIASES =====
// `create_all_prerequisites!` derives a unique `…Templating` struct from each
// `response_body` identifier, so a response type reused by several flows needs one
// alias per flow.

/// Authorize answers with a Charge (auto capture) or a Hold (manual capture).
pub type PaydotcomAuthorizeResponse = PaydotcomPaymentsResponse;
/// Capture answers with a Charge; Void answers with a canceled Hold.
pub type PaydotcomCaptureResponse = PaydotcomPaymentsResponse;
/// PreAuthenticate answers with the Charge/Hold it parked on `requires_authentication`.
pub type PaydotcomPreAuthenticateResponse = PaydotcomPaymentsResponse;
/// Authenticate answers with the authentication session carrying the challenge URL.
pub type PaydotcomAuthenticateResponse = PaydotcomPaymentsResponse;

// ===== AUTH =====

#[derive(Debug, Clone)]
pub struct PaydotcomAuthType {
    /// Sent as the `x-paycom-api-key` header. `test_…` on sandbox, `live_…` in production.
    pub api_key: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for PaydotcomAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Paydotcom { api_key, .. } => Ok(Self {
                api_key: api_key.to_owned(),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Expected ConnectorSpecificConfig::Paydotcom { api_key }; received a \
                             different connector variant"
                                .to_string(),
                        ),
                        suggested_action: Some(
                            "Configure the connector as Paydotcom with a HeaderKey api_key"
                                .to_string(),
                        ),
                        doc_url: None,
                    },
                }
            )),
        }
    }
}

/// Pay.com spells `currency` as `^[a-z]{3}$` on the wire, while `common_enums::Currency`
/// serialises UPPERCASE. These adapters keep the currency typed as the enum everywhere in
/// this module and normalise the case at the serde boundary, in both directions.
mod paydotcom_currency {
    use std::str::FromStr;

    use common_enums::Currency;
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(
        currency: &Currency,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&currency.to_string().to_lowercase())
    }

    /// Optional counterpart, for the response bodies where Pay.com may omit the field.
    pub(super) mod option {
        use super::{Currency, Deserialize, Deserializer, FromStr, Serializer};

        pub(in super::super) fn serialize<S: Serializer>(
            currency: &Option<Currency>,
            serializer: S,
        ) -> Result<S::Ok, S::Error> {
            match currency {
                Some(currency) => super::serialize(currency, serializer),
                None => serializer.serialize_none(),
            }
        }

        pub(in super::super) fn deserialize<'de, D: Deserializer<'de>>(
            deserializer: D,
        ) -> Result<Option<Currency>, D::Error> {
            let raw = <Option<String>>::deserialize(deserializer)?;
            raw.map(|raw| Currency::from_str(&raw.to_uppercase()).map_err(serde::de::Error::custom))
                .transpose()
        }
    }
}

/// Body of `POST /v1/sessions/authentication/linked` — mints the challenge URL for a
/// charge/hold already parked on `requires_authentication`. This is the Authenticate
/// flow's request body (gateway 3DS leg 2).
#[derive(Debug, Serialize)]
pub struct PaydotcomAuthenticateRequest {
    /// The `chrg_…` / `hld_…` id the session authenticates.
    pub resource: String,
    pub return_url: String,
    /// `false` keeps the authorization on our side: Pay.com redirects straight back and
    /// only authorizes once `/confirm` is sent, so the final status is read synchronously
    /// instead of arriving on a webhook.
    pub confirm: bool,
}

/// PreAuthenticate always creates the Charge/Hold that the challenge will authenticate.
pub type PaydotcomPreAuthenticateRequest<T> = PaydotcomCreateResourceRequest<T>;

/// Which 3DS shape the Authorize body carries.
///
/// * `None` — plain card.
/// * `ExternalMpi` — merchant-supplied `eci`/`cavv` replayed in `card.three_ds`.
/// * `GatewayAuthenticationContext` — Pay.com runs the authentication itself from the
///   browser data in `card.authentication_context`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaydotcomThreeDsMode {
    None,
    ExternalMpi,
    GatewayAuthenticationContext,
}

/// Decides the 3DS shape from the request alone, so `get_url` and the body can never
/// disagree.
pub fn three_ds_mode<T: PaymentMethodDataTypes>(
    request: &PaymentsAuthorizeData<T>,
    auth_type: common_enums::AuthenticationType,
) -> PaydotcomThreeDsMode {
    if request.authentication_data.is_some() {
        PaydotcomThreeDsMode::ExternalMpi
    } else if auth_type == common_enums::AuthenticationType::ThreeDs {
        PaydotcomThreeDsMode::GatewayAuthenticationContext
    } else {
        PaydotcomThreeDsMode::None
    }
}

/// The pending resource id for an Authorize execution, from either channel.
pub fn authorize_pending_resource_id<T: PaymentMethodDataTypes>(
    request: &PaymentsAuthorizeData<T>,
) -> Option<String> {
    pending_resource_id_from_authentication_data(request.authentication_data.as_ref())
        .or_else(|| pending_resource_id(request.connector_feature_data.as_ref()))
}

/// Which of Pay.com's calls this Authorize execution is.
///
/// Gateway-driven 3DS needs three HTTP calls and `ConnectorIntegrationV2` issues exactly
/// one per flow execution, so the journey is split across three flows —
/// PreAuthenticate → Authenticate → Authorize:
///
/// | Leg | Flow | Call | Trigger |
/// |---|---|---|---|
/// | 1 | `PreAuthenticate` | `POST /v1/charges\|/v1/holds` with `authentication_context` | 3DS card |
/// | 2 | `Authenticate` | `POST /v1/sessions/authentication/linked` | always, for this connector |
/// | 3 | `Authorize` (`Confirm`) | `POST /v1/{charges\|holds}/{id}/confirm` | a pending resource id is present |
/// | — | `Authorize` (`Create`) | `POST /v1/charges\|/v1/holds` | everything else (no-3DS, external-MPI) |
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaydotcomAuthorizeLeg {
    Create,
    Confirm,
}

/// Decides the leg from the **request alone**, never from a previous response, so
/// `get_url` and `get_request_body` can never disagree about which call is being made.
///
/// An external-MPI Authorize also carries `authentication_data`, and may populate
/// `transaction_id` with its own 3DS id — the `chrg_`/`hld_` filter in
/// `pending_resource_id_from_authentication_data` is what makes it fall through to
/// `Create`, as it must.
pub fn authorize_leg<T: PaymentMethodDataTypes>(
    request: &PaymentsAuthorizeData<T>,
) -> PaydotcomAuthorizeLeg {
    if authorize_pending_resource_id(request).is_some() {
        PaydotcomAuthorizeLeg::Confirm
    } else {
        PaydotcomAuthorizeLeg::Create
    }
}

fn only_cards_error() -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::NotImplemented(
        "Only card payments are supported by paydotcom".to_string(),
        IntegrationErrorContext {
            additional_context: Some(
                "Pay.com is integrated for cards only in this scope; wallets, bank debits and \
                 BNPL are out of scope"
                    .to_string(),
            ),
            suggested_action: None,
            doc_url: None,
        },
    ))
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaydotcomRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PaydotcomAuthorizeRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        value: PaydotcomRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let item = &value.router_data;

        match authorize_leg(&item.request) {
            // Leg 3 — the shopper is back from the challenge; settle synchronously.
            PaydotcomAuthorizeLeg::Confirm => Ok(Self::Confirm(PaydotcomConfirmRequest {})),

            // No 3DS, or external-MPI 3DS: a single create call settles it.
            PaydotcomAuthorizeLeg::Create => {
                // Rejects ManualMultiple / Scheduled before any wire work happens.
                is_manual_capture(item.request.capture_method)?;

                let amount = value
                    .connector
                    .amount_converter
                    .convert(&item.request.money)
                    .change_context(amount_conversion_error(
                        "Failed to convert authorize amount to MinorUnit for the Pay.com \
                         POST /v1/charges|/v1/holds request",
                    ))?;

                match &item.request.payment_method_data {
                    PaymentMethodData::Card(card) => {
                        let (three_ds, authentication_context, request_threed_secure) =
                            match three_ds_mode(&item.request, item.resource_common_data.auth_type)
                            {
                                PaydotcomThreeDsMode::None => {
                                    (None, None, PaydotcomThreeDsRequest::None)
                                }
                                PaydotcomThreeDsMode::ExternalMpi => {
                                    let authentication_data =
                                        item.request.authentication_data.as_ref().ok_or_else(
                                            || {
                                                error_stack::report!(
                                                    IntegrationError::MissingRequiredField {
                                                        field_name: "authentication_data",
                                                        context: IntegrationErrorContext {
                                                            additional_context: Some(
                                                                "Authorize reached the \
                                                                 ExternalMpi branch but \
                                                                 authentication_data is absent; \
                                                                 this branch is only entered \
                                                                 when authentication_data was \
                                                                 present in three_ds_mode()"
                                                                    .to_string(),
                                                            ),
                                                            suggested_action: None,
                                                            doc_url: None,
                                                        },
                                                    }
                                                )
                                            },
                                        )?;
                                    (
                                        Some(build_three_ds_raw(authentication_data)?),
                                        None,
                                        // The authentication already happened off-platform; asking
                                        // Pay.com to run another would double-authenticate the shopper.
                                        PaydotcomThreeDsRequest::None,
                                    )
                                }
                                PaydotcomThreeDsMode::GatewayAuthenticationContext => (
                                    None,
                                    Some(build_authentication_context(
                                        item.request.browser_info.as_ref(),
                                    )?),
                                    // A 3DS Authorize that was not opened by PreAuthenticate can
                                    // only finish here if the authentication turns out frictionless,
                                    // so ask for `automatic` rather than forcing a challenge nobody
                                    // can answer.
                                    PaydotcomThreeDsRequest::Automatic,
                                ),
                            };

                        // Mirror the wallet arm: if the Authorize carries
                        // setup_future_usage: OffSession, tell Pay.com to store the
                        // card for future MIT. Without this, the card arm silently
                        // ignores the flag while the wallet arm honours it.
                        // NOTE: applies only to the direct Create leg (NoThreeDs /
                        // ExternalMPI). Gateway-3DS drives PreAuthenticate first; that
                        // path calls build_create_resource_request with setup_future_usage:
                        // None hardcoded, and the Authorize leg is a bodyless Confirm, so
                        // the flag never reaches Pay.com in the gateway-3DS flow.
                        let setup_future_usage = item
                            .request
                            .is_customer_initiated_mandate_payment()
                            .then_some(PaydotcomSetupFutureUsage::OffSession);
                        let mut create_request = build_create_resource_request(
                            card,
                            amount,
                            item.request.currency,
                            &item.resource_common_data,
                            item.request.email.clone(),
                            item.request
                                .customer_id
                                .as_ref()
                                .map(|customer_id| customer_id.get_string_repr().to_string()),
                            three_ds,
                            authentication_context,
                            request_threed_secure,
                        )?;
                        create_request.source_data.setup_future_usage = setup_future_usage;
                        Ok(Self::Create(Box::new(create_request)))
                    }

                    PaymentMethodData::Wallet(wallet_data) => {
                        let setup_future_usage = item
                            .request
                            .is_customer_initiated_mandate_payment()
                            .then_some(PaydotcomSetupFutureUsage::OffSession);
                        let source_data = build_wallet_source_data(
                            wallet_data,
                            &item.resource_common_data,
                            item.request.email.clone(),
                            setup_future_usage,
                        )?;
                        Ok(Self::Create(Box::new(PaydotcomCreateResourceRequest {
                            amount,
                            currency: item.request.currency,
                            reference: Some(
                                item.resource_common_data
                                    .connector_request_reference_id
                                    .clone(),
                            ),
                            customer_reference_id: item
                                .request
                                .customer_id
                                .as_ref()
                                .map(|id| id.get_string_repr().to_string()),
                            // Wallets bring their own 3DS data (cryptogram / ECI) embedded in
                            // the token; Pay.com does not need a separate card 3DS instruction.
                            payment_method_options: None,
                            source_data,
                        })))
                    }

                    _ => Err(error_stack::report!(IntegrationError::NotImplemented(
                        get_unimplemented_payment_method_error_message("paydotcom"),
                        IntegrationErrorContext {
                            additional_context: Some(
                                "Pay.com is integrated for cards and Apple Pay / Google Pay \
                                 wallets; other payment methods are out of scope"
                                    .to_string(),
                            ),
                            suggested_action: None,
                            doc_url: None,
                        },
                    ))),
                }
            }
        }
    }
}

// ===== REQUEST / RESPONSE: SETUP MANDATE =====

/// SetupMandate uses the same wire format as Authorize (Create leg). The distinction
/// is that `source_data.setup_future_usage = "off_session"` is always set, and the
/// response returns `underlying_network_id` as the mandate reference.
pub type PaydotcomSetupMandateRequest<T> = PaydotcomAuthorizeRequest<T>;

/// Separate alias for the SetupMandate response body — reusing `PaydotcomAuthorizeResponse`
/// would produce a duplicate `…Templating` struct in the macro.
pub type PaydotcomSetupMandateResponse = PaydotcomPaymentsResponse;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaydotcomRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PaydotcomSetupMandateRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        value: PaydotcomRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let item = &value.router_data;

        // SetupMandate always creates a new Charge/Hold; there is no Confirm leg.
        is_manual_capture(item.request.capture_method)?;

        // Zero-amount card-on-file setup is the normal shape for this flow; default to
        // MinorUnit::zero() rather than erroring before any wire call.
        let money = item
            .request
            .money
            .clone()
            .unwrap_or_else(|| common_utils::types::Money::zero(item.request.currency));

        let amount = value
            .connector
            .amount_converter
            .convert(&money)
            .change_context(amount_conversion_error(
                "Failed to convert setup-mandate amount to MinorUnit for the Pay.com \
                 POST /v1/charges|/v1/holds request",
            ))?;

        match &item.request.payment_method_data {
            PaymentMethodData::Card(card) => {
                // Route through the same three-way mode as Authorize so that
                // NoThreeDs merchants are not required to supply browser_info.
                let (three_ds, authentication_context, request_threed_secure) =
                    if item.request.authentication_data.is_some() {
                        // External-MPI: replay the merchant-supplied eci/cavv.
                        let authentication_data =
                            item.request.authentication_data.as_ref().ok_or_else(|| {
                                error_stack::report!(IntegrationError::MissingRequiredField {
                                    field_name: "authentication_data",
                                    context: IntegrationErrorContext {
                                        additional_context: Some(
                                            "SetupMandate reached the external-MPI branch but \
                                             authentication_data is absent; this branch is only \
                                             entered when authentication_data.is_some() is true"
                                                .to_string(),
                                        ),
                                        suggested_action: None,
                                        doc_url: None,
                                    },
                                })
                            })?;
                        (
                            Some(build_three_ds_raw(authentication_data)?),
                            None,
                            PaydotcomThreeDsRequest::None,
                        )
                    } else if item.resource_common_data.auth_type
                        == common_enums::AuthenticationType::ThreeDs
                    {
                        // Gateway-driven: use Automatic, not Challenge. SetupMandate has
                        // no Confirm leg — if Pay.com returns requires_authentication
                        // (Challenge path) the AuthenticationSession arm at the response
                        // side yields no mandate reference and the setup is silently lost.
                        // Automatic lets frictionless auth complete in a single call and
                        // return underlying_network_id immediately.
                        (
                            None,
                            Some(build_authentication_context(
                                item.request.browser_info.as_ref(),
                            )?),
                            PaydotcomThreeDsRequest::Automatic,
                        )
                    } else {
                        // NoThreeDs: no browser context or challenge required.
                        (None, None, PaydotcomThreeDsRequest::None)
                    };

                let mut create_request = build_create_resource_request(
                    card,
                    amount,
                    item.request.currency,
                    &item.resource_common_data,
                    item.request.email.clone(),
                    item.request
                        .customer_id
                        .as_ref()
                        .map(|customer_id| customer_id.get_string_repr().to_string()),
                    three_ds,
                    authentication_context,
                    request_threed_secure,
                )?;
                // Signal Pay.com to store the payment method for future off-session use.
                create_request.source_data.setup_future_usage =
                    Some(PaydotcomSetupFutureUsage::OffSession);
                Ok(Self::Create(Box::new(create_request)))
            }

            PaymentMethodData::Wallet(wallet_data) => {
                let source_data = build_wallet_source_data(
                    wallet_data,
                    &item.resource_common_data,
                    item.request.email.clone(),
                    Some(PaydotcomSetupFutureUsage::OffSession),
                )?;
                Ok(Self::Create(Box::new(PaydotcomCreateResourceRequest {
                    amount,
                    currency: item.request.currency,
                    reference: Some(
                        item.resource_common_data
                            .connector_request_reference_id
                            .clone(),
                    ),
                    customer_reference_id: item
                        .request
                        .customer_id
                        .as_ref()
                        .map(|id| id.get_string_repr().to_string()),
                    payment_method_options: None,
                    source_data,
                })))
            }

            _ => Err(error_stack::report!(IntegrationError::NotImplemented(
                get_unimplemented_payment_method_error_message("paydotcom"),
                IntegrationErrorContext {
                    additional_context: Some(
                        "Pay.com SetupMandate is integrated for cards and Apple Pay / Google Pay \
                         wallets; other payment methods are out of scope"
                            .to_string(),
                    ),
                    suggested_action: None,
                    doc_url: None,
                },
            ))),
        }
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<PaydotcomPaymentsResponse, Self>>
    for RouterDataV2<
        SetupMandate,
        PaymentFlowData,
        SetupMandateRequestData<T>,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PaydotcomPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let status = item.response.attempt_status();

        // Extract `underlying_network_id` as the mandate reference.
        // Round-trip Pay.com's pm_… id through `mandate_metadata` so RepeatPayment can
        // use it for Variant B/C without conflating it with Hyperswitch's own
        // payment_method_id (see RepeatPayment transformer).
        let mandate_reference = match &item.response {
            PaydotcomPaymentsResponse::Charge(charge) => {
                charge.underlying_network_id.clone().map(|id| {
                    Box::new(MandateReference {
                        connector_mandate_id: Some(id),
                        payment_method_id: None,
                        connector_mandate_request_reference_id: None,
                        mandate_metadata: charge.source.as_ref().and_then(|v| v.as_str()).map(
                            |pm_id| Secret::new(serde_json::json!({ "payment_method_id": pm_id })),
                        ),
                    })
                })
            }
            // Pay.com returns underlying_network_id on a Hold too when
            // setup_future_usage: "off_session" is set — same extraction as Charge.
            PaydotcomPaymentsResponse::Hold(hold) => hold.underlying_network_id.clone().map(|id| {
                Box::new(MandateReference {
                    connector_mandate_id: Some(id),
                    payment_method_id: None,
                    connector_mandate_request_reference_id: None,
                    mandate_metadata: hold.source.as_ref().and_then(|v| v.as_str()).map(|pm_id| {
                        Secret::new(serde_json::json!({ "payment_method_id": pm_id }))
                    }),
                })
            }),
            PaydotcomPaymentsResponse::AuthenticationSession(_) => None,
        };

        let connector_feature_data = item.response.pending_metadata().map(Secret::new);

        let response = match status {
            AttemptStatus::Failure => Err(item.response.in_band_error(item.http_code, status)),
            // /v1/charges is auto-capture: Pay.com has already settled the funds.
            // Returning Failure here leaves an orphaned charge — the caller must
            // issue a manual refund. The mandate goal of SetupMandate was not met.
            AttemptStatus::Charged if mandate_reference.is_none() => Err(ErrorResponse {
                status_code: item.http_code,
                code: NO_ERROR_CODE.to_string(),
                message: NO_ERROR_MESSAGE.to_string(),
                reason: Some(
                    "Pay.com Charge succeeded but returned no underlying_network_id; mandate \
                     not stored. The payment was already captured — a manual refund may be \
                     required."
                        .to_string(),
                ),
                attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                connector_transaction_id: Some(item.response.id().to_string()),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            }),
            // Hold terminal-success without underlying_network_id: mandate not stored.
            // No money was captured; the Hold is still voidable.
            AttemptStatus::Authorized if mandate_reference.is_none() => Err(ErrorResponse {
                status_code: item.http_code,
                code: NO_ERROR_CODE.to_string(),
                message: NO_ERROR_MESSAGE.to_string(),
                reason: Some(
                    "Pay.com Hold succeeded but returned no underlying_network_id; mandate \
                     not stored. No capture occurred — the Hold may be voided."
                        .to_string(),
                ),
                attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                connector_transaction_id: Some(item.response.id().to_string()),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            }),
            _ => {
                let mut transaction_response = item.response.transaction_response(item.http_code);
                // Inject the mandate reference into the transaction response.
                if let PaymentsResponseData::TransactionResponse {
                    mandate_reference: ref mut mr,
                    ..
                } = transaction_response
                {
                    *mr = mandate_reference;
                }
                Ok(transaction_response)
            }
        };

        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                connector_feature_data,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

// ===== REQUEST: PRE-AUTHENTICATE (gateway 3DS, leg 1) =====

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaydotcomRouterData<
            RouterDataV2<
                PreAuthenticate,
                PaymentFlowData,
                PaymentsPreAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PaydotcomPreAuthenticateRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        value: PaydotcomRouterData<
            RouterDataV2<
                PreAuthenticate,
                PaymentFlowData,
                PaymentsPreAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let item = &value.router_data;

        is_manual_capture(item.request.capture_method)?;

        let card = match &item.request.payment_method_data {
            Some(PaymentMethodData::Card(card)) => card,
            _ => return Err(only_cards_error()),
        };

        let currency = item.request.currency.ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "currency",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Pay.com POST /v1/charges|/v1/holds requires an ISO-4217 currency code; \
                         currency must be present on the PreAuthenticate request"
                            .to_string(),
                    ),
                    suggested_action: Some(
                        "Provide the transaction currency in the payment request".to_string(),
                    ),
                    doc_url: None,
                },
            })
        })?;

        let amount = value
            .connector
            .amount_converter
            .convert(&item.request.money)
            .change_context(amount_conversion_error(
                "Failed to convert pre-authenticate amount to MinorUnit for the Pay.com \
                 POST /v1/charges|/v1/holds request",
            ))?;

        build_create_resource_request(
            card,
            amount,
            currency,
            &item.resource_common_data,
            item.request.email.clone(),
            None,
            None,
            Some(build_authentication_context(
                item.request.browser_info.as_ref(),
            )?),
            // `challenge`, deliberately: it is what makes the leg deterministic. With
            // `automatic` a frictionless authentication would come back `succeeded`, and the
            // following linked-session call would target a resource that no longer requires
            // authentication.
            PaydotcomThreeDsRequest::Challenge,
        )
    }
}

// ===== REQUEST: AUTHENTICATE (gateway 3DS, leg 2) =====

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaydotcomRouterData<
            RouterDataV2<
                Authenticate,
                PaymentFlowData,
                PaymentsAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PaydotcomAuthenticateRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        value: PaydotcomRouterData<
            RouterDataV2<
                Authenticate,
                PaymentFlowData,
                PaymentsAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let item = &value.router_data;

        let resource =
            pending_resource_id_from_authentication_data(item.request.authentication_data.as_ref())
                .or_else(|| {
                    pending_resource_id(item.resource_common_data.connector_feature_data.as_ref())
                })
                .ok_or_else(|| {
                    error_stack::report!(IntegrationError::MissingRequiredField {
                        field_name: "authentication_data.transaction_id",
                        context: IntegrationErrorContext {
                            additional_context: Some(
                                "Pay.com's linked authentication session authenticates a Charge \
                                 or Hold that PreAuthenticate must have created first; its id \
                                 arrives on the PreAuthenticate response's authentication_data."
                                    .to_string(),
                            ),
                            suggested_action: Some(
                                "Ensure PreAuthenticate ran before Authenticate and that \
                                 authentication_data.transaction_id (or connector_feature_data) \
                                 carries the chrg_/hld_ id from the PreAuthenticate response."
                                    .to_string(),
                            ),
                            doc_url: None,
                        },
                    })
                })?;

        // Where the shopper lands after the challenge. This MUST be the
        // continue-redirection ("complete authorize") URL, not the plain return URL:
        // landing on the plain one makes the orchestrator treat the return as a sync, and
        // leg 3 (`/confirm`) never runs — the resource is then left parked on
        // `requires_authentication` forever. `router_return_url` is only a fallback for
        // callers that drive the flows themselves and set nothing else.
        let return_url = item
            .request
            .continue_redirection_url
            .as_ref()
            .map(ToString::to_string)
            .or_else(|| {
                item.request
                    .router_return_url
                    .as_ref()
                    .map(ToString::to_string)
            })
            .or_else(|| item.resource_common_data.return_url.clone())
            .ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingRequiredField {
                    field_name: "continue_redirection_url",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Pay.com linked-authentication-session return_url must be the \
                             complete-authorize URL so the orchestrator triggers leg 3 \
                             (/confirm) when the shopper returns; a plain return URL causes \
                             the resource to remain parked on requires_authentication"
                                .to_string(),
                        ),
                        suggested_action: Some(
                            "Set continue_redirection_url to the orchestrator's \
                             complete-authorize endpoint, not the merchant's plain return URL"
                                .to_string(),
                        ),
                        doc_url: None,
                    },
                })
            })?;

        Ok(Self {
            resource,
            return_url,
            confirm: false,
        })
    }
}

/// `POST /v1/holds/{id}/capture`. Every field is optional — an empty body captures the
/// full hold.
#[derive(Debug, Serialize)]
pub struct PaydotcomCaptureRequest {
    /// Minor units as a **JSON string** (see the module docs).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount_to_capture: Option<StringMinorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaydotcomRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for PaydotcomCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        value: PaydotcomRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let item = &value.router_data;
        let amount_to_capture = value
            .connector
            .string_amount_converter
            .convert(&item.request.capture_money)
            .change_context(amount_conversion_error(
                "Failed to convert capture amount to StringMinorUnit for the Pay.com \
                 POST /v1/holds/{id}/capture request",
            ))?;

        Ok(Self {
            amount_to_capture: Some(amount_to_capture),
            reference: Some(
                item.resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
        })
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<PaydotcomPaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PaydotcomPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let status = item.response.attempt_status();
        // Keep republishing the resource id while the journey is unfinished, so the caller
        // can hand it back on the next leg (linked session, then confirm).
        let connector_feature_data = item.response.pending_metadata().map(Secret::new);

        // When setup_future_usage: "off_session" was set on the request Pay.com returns
        // underlying_network_id so RepeatPayment can reference the stored method. Extract
        // it here so it is not silently dropped by transaction_response (which always sets
        // mandate_reference: None). When setup_future_usage was absent the field is not
        // returned and mandate_reference correctly stays None.
        let mandate_reference = match &item.response {
            PaydotcomPaymentsResponse::Charge(charge) => {
                charge.underlying_network_id.clone().map(|id| {
                    Box::new(MandateReference {
                        connector_mandate_id: Some(id),
                        payment_method_id: None,
                        connector_mandate_request_reference_id: None,
                        mandate_metadata: charge.source.as_ref().and_then(|v| v.as_str()).map(
                            |pm_id| Secret::new(serde_json::json!({ "payment_method_id": pm_id })),
                        ),
                    })
                })
            }
            PaydotcomPaymentsResponse::Hold(hold) => hold.underlying_network_id.clone().map(|id| {
                Box::new(MandateReference {
                    connector_mandate_id: Some(id),
                    payment_method_id: None,
                    connector_mandate_request_reference_id: None,
                    mandate_metadata: hold.source.as_ref().and_then(|v| v.as_str()).map(|pm_id| {
                        Secret::new(serde_json::json!({ "payment_method_id": pm_id }))
                    }),
                })
            }),
            PaydotcomPaymentsResponse::AuthenticationSession(_) => None,
        };

        let response = match status {
            AttemptStatus::Failure => Err(item.response.in_band_error(item.http_code, status)),
            _ => {
                let mut transaction_response = item.response.transaction_response(item.http_code);
                if let PaymentsResponseData::TransactionResponse {
                    mandate_reference: ref mut mr,
                    ..
                } = transaction_response
                {
                    *mr = mandate_reference;
                }
                Ok(transaction_response)
            }
        };

        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                connector_feature_data,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<PaydotcomPaymentsResponse, Self>>
    for RouterDataV2<
        PreAuthenticate,
        PaymentFlowData,
        PaymentsPreAuthenticateData<T>,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PaydotcomPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let status = item.response.attempt_status();
        let resource_id = item.response.id().to_string();

        // `request_threed_secure: "challenge"` forces `requires_authentication`, so anything
        // else means the leg cannot be continued and the caller must not be handed a
        // resource id it would then try to authenticate.
        let pending = item.response.pending_metadata();
        // `connector_feature_data` mirrors the pending id for callers driving gRPC flows
        // directly; the primary channel is `authentication_data.transaction_id`.
        let connector_feature_data = pending.as_ref().cloned().map(Secret::new);
        let authentication_data = pending
            .as_ref()
            .map(|_| resource_id_authentication_data(&resource_id));

        let response = match status {
            AttemptStatus::Failure => Err(item.response.in_band_error(item.http_code, status)),
            _ => Ok(PaymentsResponseData::PreAuthenticateResponse {
                resource_id: Some(ResponseId::ConnectorTransactionId(resource_id)),
                // The challenge URL does not exist yet — it is minted by the linked-session
                // call the following Authenticate leg makes.
                redirection_data: None,
                authentication_data,
                connector_response_reference_id: item.response.reference(),
                status_code: item.http_code,
            }),
        };

        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                connector_feature_data,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<PaydotcomPaymentsResponse, Self>>
    for RouterDataV2<
        Authenticate,
        PaymentFlowData,
        PaymentsAuthenticateData<T>,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PaydotcomPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let status = item.response.attempt_status();
        let resource_id = item.response.id().to_string();

        let pending = item.response.pending_metadata();
        let authentication_data = pending
            .clone()
            .is_some()
            .then(|| resource_id_authentication_data(&resource_id));

        let response = match status {
            AttemptStatus::Failure | AttemptStatus::AuthenticationFailed => {
                Err(item.response.in_band_error(item.http_code, status))
            }
            _ => Ok(PaymentsResponseData::AuthenticateResponse {
                resource_id: Some(ResponseId::ConnectorTransactionId(resource_id)),
                // The challenge page; the shopper is sent there with a plain GET.
                redirection_data: item.response.challenge_url().map(|url| {
                    Box::new(RedirectForm::Form {
                        endpoint: url.to_string(),
                        method: Method::Get,
                        form_fields: std::collections::HashMap::new(),
                    })
                }),
                authentication_data,
                connector_feature_data: pending,
                connector_response_reference_id: item.response.reference(),
                status_code: item.http_code,
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
            }),
        };

        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<PaydotcomPaymentsResponse, PaydotcomRouterData<Self, T>>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PaydotcomPaymentsResponse, PaydotcomRouterData<Self, T>>,
    ) -> Result<Self, Self::Error> {
        let connector = item.router_data.connector;
        let item = ResponseRouterData {
            response: item.response,
            router_data: item.router_data.router_data,
            http_code: item.http_code,
        };
        let captured_amount = item.response.amount();
        let authorized_amount = item
            .router_data
            .resource_common_data
            .money
            .as_ref()
            .map(|money| money.amount());

        let status = match item.response.attempt_status() {
            // A capture smaller than the amount originally held leaves the payment
            // partially charged, not fully charged.
            AttemptStatus::Charged => match (captured_amount, authorized_amount) {
                (Some(captured), Some(authorized)) if captured < authorized => {
                    AttemptStatus::PartialCharged
                }
                _ => AttemptStatus::Charged,
            },
            AttemptStatus::Pending => AttemptStatus::CaptureInitiated,
            AttemptStatus::Failure => AttemptStatus::CaptureFailed,
            other => other,
        };

        let response = match status {
            AttemptStatus::CaptureFailed => {
                Err(item.response.in_band_error(item.http_code, status))
            }
            // `resource_id` is the **new** `chrg_` id minted by the capture. Rewriting the
            // attempt's connector_transaction_id here is what makes a later refund work,
            // because `POST /v1/refunds` only accepts `^chrg_` ids.
            _ => Ok(item.response.transaction_response(item.http_code)),
        };

        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                captured_money: captured_amount
                    .map(|amount| {
                        crate::utils::response_amount_to_money(
                            &connector,
                            amount,
                            item.router_data.request.currency,
                            item.http_code,
                            domain_types::connector_types::ConnectorEnum::Paydotcom,
                        )
                    })
                    .transpose()?,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PaydotcomErrorResponse {
    pub error: PaydotcomError,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PaydotcomError {
    /// `api_error` | `payment_method_error` | `idempotency_error` | `invalid_request_error`.
    #[serde(rename = "type")]
    pub error_type: String,
    pub code: Option<String>,
    pub message: Option<String>,
    pub decline_code: Option<String>,
    /// Present on `invalid_request_error`.
    pub params: Option<Vec<PaydotcomErrorParam>>,
    /// A declined Charge still has an id — propagating it lets PSync find the attempt.
    pub charge: Option<String>,
    pub hold: Option<String>,
    pub payment_method: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PaydotcomErrorParam {
    pub key: String,
    pub error: String,
}

const ERROR_TYPE_PAYMENT_METHOD: &str = "payment_method_error";

impl PaydotcomErrorResponse {
    fn fallback_reason(&self) -> Option<String> {
        self.error.decline_code.clone().or_else(|| {
            self.error.params.as_ref().map(|params| {
                params
                    .iter()
                    .map(|param| format!("{}: {}", param.key, param.error))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
        })
    }

    pub fn to_error_response(&self, status_code: u16) -> ErrorResponse {
        ErrorResponse {
            status_code,
            code: self
                .error
                .code
                .clone()
                .unwrap_or_else(|| self.error.error_type.clone()),
            message: self
                .error
                .message
                .clone()
                .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
            reason: self
                .error
                .message
                .clone()
                .or_else(|| self.fallback_reason()),
            // Only `payment_method_error` maps to a payment decline; other types leave status untouched.
            attempt_status: (self.error.error_type == ERROR_TYPE_PAYMENT_METHOD)
                .then_some(FlowStatus::Payment(AttemptStatus::Failure)),
            connector_transaction_id: self
                .error
                .charge
                .clone()
                .or_else(|| self.error.hold.clone()),
            network_decline_code: self.error.decline_code.clone(),
            network_advice_code: None,
            network_error_message: self.error.message.clone(),
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        }
    }

    pub fn to_refund_error_response(&self, status_code: u16) -> ErrorResponse {
        let mut error_response = self.to_error_response(status_code);
        error_response.attempt_status = Some(FlowStatus::Refund(RefundStatus::Failure));
        error_response
    }
}

// ===== REQUEST / RESPONSE: REPEAT PAYMENT (MIT — Merchant-Initiated Transaction) =====

/// Body of `POST /v1/charges` with `off_session: true`.
///
/// Pay.com accepts three variants:
/// * Variant A — `customer_reference_id` only: Pay.com auto-selects the latest eligible PM.
/// * Variant B — with `source` (payment method id): explicit PM selection.
/// * Variant C — with `source_data` containing `source.id` + `underlying_network_id`:
///   most explicit form, used when both PM and network mandate id are available.
///
/// The struct covers all three; `skip_serializing_if` ensures only the populated fields
/// travel on the wire.
#[derive(Debug, Serialize)]
pub struct PaydotcomRepeatPaymentRequest {
    pub off_session: bool,
    #[serde(serialize_with = "paydotcom_currency::serialize")]
    pub currency: common_enums::Currency,
    pub amount: MinorUnit,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub customer_reference_id: Option<String>,
    /// Variant B: explicit payment method id (e.g. `pm_card_…`). Masked in logs —
    /// a pm id can be used to charge a customer and must not appear in plaintext.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<Secret<String>>,
    /// Variant C: payment method id + underlying_network_id in the source_data envelope.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_data: Option<PaydotcomMitSourceData>,
    /// Merchant-supplied idempotency reference, replayed verbatim.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct PaydotcomMitSourceData {
    #[serde(rename = "type")]
    pub source_type: PaydotcomSourceType,
    pub source: PaydotcomMitSourceRef,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub underlying_network_id: Option<Secret<String>>,
}

#[derive(Debug, Serialize)]
pub struct PaydotcomMitSourceRef {
    pub id: Secret<String>,
}

/// Distinct alias so `create_all_prerequisites!` can generate a unique `…Templating` struct.
pub type PaydotcomRepeatPaymentResponse = PaydotcomPaymentsResponse;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaydotcomRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PaydotcomRepeatPaymentRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        value: PaydotcomRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let item = &value.router_data;

        let amount = value
            .connector
            .amount_converter
            .convert(&item.request.money)
            .change_context(amount_conversion_error(
                "Failed to convert repeat-payment amount to MinorUnit for the Pay.com \
                 POST /v1/charges (off_session) request",
            ))?;

        let reference = Some(
            item.resource_common_data
                .connector_request_reference_id
                .clone(),
        );

        // `payment_method_id` comes from mandate_metadata, NOT get_payment_method_id() —
        // that returns Hyperswitch's own pm id, not Pay.com's pm_card_…, which Pay.com rejects.
        let (connector_mandate_id, payment_method_id) = match &item.request.mandate_reference {
            MandateReferenceId::ConnectorMandateId(mandate_data) => {
                let pm_id = mandate_data.get_mandate_metadata().and_then(|meta| {
                    meta.peek()
                        .get("payment_method_id")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_string)
                });
                (mandate_data.get_connector_mandate_id(), pm_id)
            }
            // Pay.com MIT uses its own underlying_network_id, not a scheme-issued NTI.
            MandateReferenceId::NetworkMandateId(_) => {
                return Err(error_stack::report!(IntegrationError::NotImplemented(
                    "PSP-agnostic NetworkMandateId recurring is not supported by paydotcom"
                        .to_string(),
                    IntegrationErrorContext {
                        additional_context: Some(
                            "Pay.com MIT uses its own underlying_network_id (returned on the \
                             CIT response) as the mandate reference, not a scheme-issued \
                             network transaction ID from another PSP. Use ConnectorMandateId \
                             populated from a Pay.com SetupMandate."
                                .to_string(),
                        ),
                        suggested_action: Some(
                            "Perform the CIT via Pay.com SetupMandate to obtain an \
                             underlying_network_id, then use that as the mandate reference \
                             for subsequent MIT charges."
                                .to_string(),
                        ),
                        doc_url: None,
                    },
                )));
            }
            MandateReferenceId::NetworkTokenWithNTI(_) => {
                return Err(error_stack::report!(IntegrationError::NotImplemented(
                    "PSP-agnostic NetworkTokenWithNTI recurring is not supported by paydotcom"
                        .to_string(),
                    IntegrationErrorContext {
                        additional_context: Some(
                            "Pay.com MIT uses its own underlying_network_id (returned on the \
                             CIT response) as the mandate reference. Network tokens combined \
                             with a scheme NTI from another PSP are not accepted."
                                .to_string(),
                        ),
                        suggested_action: Some(
                            "Perform the CIT via Pay.com SetupMandate to obtain an \
                             underlying_network_id, then use that as the mandate reference \
                             for subsequent MIT charges."
                                .to_string(),
                        ),
                        doc_url: None,
                    },
                )));
            }
        };

        // Variant C (pm_id + network_id) > Variant B (pm_id only) > Variant A (customer_id only).
        let (source, source_data) = match (payment_method_id, connector_mandate_id) {
            (Some(pm_id), Some(network_id)) => (
                None,
                Some(PaydotcomMitSourceData {
                    source_type: PaydotcomSourceType::Source,
                    source: PaydotcomMitSourceRef {
                        id: Secret::new(pm_id),
                    },
                    underlying_network_id: Some(Secret::new(network_id)),
                }),
            ),
            (Some(pm_id), None) => (Some(Secret::new(pm_id)), None),
            _ => (None, None),
        };

        let customer_reference_id = item
            .resource_common_data
            .customer_id
            .as_ref()
            .map(|id| id.get_string_repr().to_string());

        // All three identifiers absent — Pay.com will 400 with no useful body.
        // Report field_name as "customer_id" (not the compound form) so the field
        // prober resolves it via Variant A and keeps the flow in generated docs.
        if source.is_none() && source_data.is_none() && customer_reference_id.is_none() {
            return Err(
                error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "customer_id",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Pay.com RepeatPayment requires at least one payment source identifier: \
                         a connector mandate id (underlying_network_id), a Pay.com pm_card_… id \
                         in mandate_metadata, or a customer_reference_id. All three are absent."
                            .to_string(),
                    ),
                    suggested_action: Some(
                        "Provide customer_id on the payment (Variant A — Pay.com auto-selects \
                         the latest stored method), or ensure SetupMandate returned an \
                         underlying_network_id."
                            .to_string(),
                    ),
                    doc_url: None,
                },
            }),
            );
        }

        Ok(Self {
            off_session: true,
            currency: item.request.currency,
            amount,
            customer_reference_id,
            source,
            source_data,
            reference,
        })
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<PaydotcomRepeatPaymentResponse, Self>>
    for RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PaydotcomRepeatPaymentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let status = item.response.attempt_status();
        let response = match status {
            AttemptStatus::Failure => Err(item.response.in_band_error(item.http_code, status)),
            _ => Ok(item.response.transaction_response(item.http_code)),
        };

        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

/// `POST /v1/{charges|holds}/{id}/confirm` — the settle leg after a challenge.
pub fn confirm_path(
    connector_transaction_id: &str,
) -> Result<String, error_stack::Report<IntegrationError>> {
    Ok(format!(
        "{}/confirm",
        payment_resource_path(connector_transaction_id)?
    ))
}

/// `capture` likewise exists only on Holds.
pub fn hold_capture_path(
    connector_transaction_id: &str,
) -> Result<String, error_stack::Report<IntegrationError>> {
    if connector_transaction_id.starts_with(HOLD_ID_PREFIX) {
        Ok(format!("/v1/holds/{connector_transaction_id}/capture"))
    } else {
        Err(error_stack::report!(IntegrationError::NotImplemented(
            "Capturing a Pay.com resource that is not a Hold".to_string(),
            IntegrationErrorContext {
                additional_context: Some(format!(
                    "Only a Hold (^hld_) can be captured; got `{connector_transaction_id}`. An \
                     auto-capture Authorize already produced a Charge."
                )),
                suggested_action: None,
                doc_url: None,
            },
        )))
    }
}

// Pay.com sends a resource snapshot in `data`. The envelope id identifies the
// notification, not the payment, refund or dispute.
#[derive(Deserialize)]
pub(super) struct PaydotcomWebhook {
    #[serde(rename = "type")]
    event: String,
    data: WebhookResource,
}

#[derive(Deserialize)]
#[serde(tag = "resource", rename_all = "snake_case")]
enum WebhookResource {
    Charge {
        #[serde(flatten)]
        payment: PaymentSnapshot,
        hold: Option<String>,
    },
    Hold {
        #[serde(flatten)]
        payment: PaymentSnapshot,
        cancellation_reason: Option<String>,
        amount_capturable: Option<MinorUnit>,
        charges: Option<HoldCharges>,
    },
    Refund {
        #[serde(flatten)]
        refund: PaymentSnapshot,
        charge: String,
    },
    Dispute(DisputeSnapshot),
    #[serde(other)]
    Unsupported,
}

#[derive(Deserialize)]
struct HoldCharges {
    data: Vec<CaptureSnapshot>,
}

#[derive(Deserialize)]
struct CaptureSnapshot {
    status: WebhookStatus,
    amount: MinorUnit,
}

#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "snake_case")]
enum WebhookStatus {
    Succeeded,
    SucceededPartially,
    Pending,
    AwaitingFinalConfirmation,
    RequiresConfirmation,
    RequiresAuthentication,
    RequiresPartialApprovalAction,
    RequiresCapture,
    Canceled,
    Failed,
    Blocked,
    #[serde(other)]
    Unknown,
}

#[derive(Deserialize)]
pub(super) struct PaymentSnapshot {
    pub(super) id: String,
    status: WebhookStatus,
    pub(super) amount: MinorUnit,
    pub(super) currency: String,
    pub(super) reference: Option<String>,
    pub(super) failure_code: Option<String>,
    pub(super) failure_message: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct DisputeSnapshot {
    pub(super) id: String,
    pub(super) charge: String,
    pub(super) status: PaydotcomDisputeStatus,
    pub(super) amount: MinorUnit,
    pub(super) currency: String,
    pub(super) reason: String,
    pub(super) reason_code: Option<String>,
    pub(super) charge_reference: Option<String>,
    pub(super) chargeback_type: Option<String>,
}

#[derive(Deserialize, Clone, Copy, PartialEq, strum::AsRefStr)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub(super) enum PaydotcomDisputeStatus {
    New,
    Open,
    EvidenceUnderReview,
    EvidenceUnderReviewAutoDefend,
    ChargebackAccepted,
    ChargebackCanceled,
    Expired,
    Won,
    Lost,
    PreArbitration,
    ArbitrationUnderReview,
    ArbitrationWon,
    ArbitrationLost,
    ResolvedRapidDisputeResolution,
    #[serde(other)]
    Unknown,
}

pub(super) enum WebhookOutcome {
    Payment(EventType, AttemptStatus, PaymentSnapshot),
    Refund(EventType, RefundStatus, PaymentSnapshot, String),
    Dispute(EventType, DisputeStatus, DisputeSnapshot),
    Unsupported,
}

impl PaydotcomWebhook {
    pub(super) fn parse(request: &RequestDetails) -> CustomResult<WebhookOutcome, WebhookError> {
        use WebhookStatus as Status;

        let Self { event, data } = request
            .body
            .parse_struct("PaydotcomWebhook")
            .change_context(WebhookError::WebhookBodyDecodingFailed)?;
        let Some((resource, action)) = event.split_once('.') else {
            return Ok(WebhookOutcome::Unsupported);
        };
        let missing_id = match &data {
            WebhookResource::Charge { payment, .. } | WebhookResource::Hold { payment, .. } => {
                payment.id.trim().is_empty()
            }
            WebhookResource::Refund { refund, charge } => {
                refund.id.trim().is_empty() || charge.trim().is_empty()
            }
            WebhookResource::Dispute(dispute) => {
                dispute.id.trim().is_empty() || dispute.charge.trim().is_empty()
            }
            WebhookResource::Unsupported => false,
        };
        if missing_id {
            return Err(WebhookError::WebhookReferenceIdNotFound.into());
        }
        match (resource, data) {
            ("charge", WebhookResource::Charge { payment, hold }) => {
                // A charge against a hold can be one of several captures.
                // Only the hold reports the amount remaining on the authorization.
                if hold.is_some() {
                    return Ok(WebhookOutcome::Unsupported);
                }
                let (event, status) = match (action, payment.status) {
                    ("succeeded" | "updated" | "accepted", Status::Succeeded) => {
                        (EventType::PaymentIntentSuccess, AttemptStatus::Charged)
                    }
                    ("failed" | "updated", Status::Failed | Status::Blocked) => {
                        (EventType::PaymentIntentFailure, AttemptStatus::Failure)
                    }
                    (
                        "pending" | "updated" | "accepted",
                        Status::Pending | Status::AwaitingFinalConfirmation,
                    ) => (EventType::PaymentIntentProcessing, AttemptStatus::Pending),
                    ("requires_confirmation", Status::RequiresConfirmation)
                    | ("requires_partial_approval_action", Status::RequiresPartialApprovalAction)
                    | (
                        "updated",
                        Status::RequiresAuthentication
                        | Status::RequiresConfirmation
                        | Status::RequiresPartialApprovalAction,
                    ) => (
                        EventType::PaymentActionRequired,
                        AttemptStatus::AuthenticationPending,
                    ),
                    ("failed" | "succeeded" | "pending", _) => {
                        return Err(WebhookError::WebhookBodyDecodingFailed.into())
                    }
                    _ => return Ok(WebhookOutcome::Unsupported),
                };
                Ok(WebhookOutcome::Payment(event, status, payment))
            }
            (
                "hold",
                WebhookResource::Hold {
                    payment,
                    cancellation_reason,
                    amount_capturable,
                    charges,
                },
            ) => {
                let (event, status) = match (action, payment.status) {
                    ("requires_capture", Status::RequiresCapture) => (
                        EventType::PaymentIntentAuthorizationSuccess,
                        AttemptStatus::Authorized,
                    ),
                    ("failed", Status::Failed | Status::Blocked) => (
                        EventType::PaymentIntentAuthorizationFailure,
                        AttemptStatus::Failure,
                    ),
                    ("requires_confirmation", Status::RequiresConfirmation) => (
                        EventType::PaymentActionRequired,
                        AttemptStatus::AuthenticationPending,
                    ),
                    ("canceled", Status::Canceled)
                        if cancellation_reason.as_deref() == Some("hold_on_funds_expired") =>
                    {
                        (EventType::PaymentIntentExpired, AttemptStatus::Expired)
                    }
                    ("canceled", Status::Canceled) => {
                        (EventType::PaymentIntentCancelled, AttemptStatus::Voided)
                    }
                    ("captured" | "succeeded", Status::Succeeded | Status::SucceededPartially) => {
                        let status = match amount_capturable {
                            Some(left) if left > MinorUnit::zero() && left < payment.amount => {
                                AttemptStatus::PartialCharged
                            }
                            // Zero remaining can also mean the unused funds were released.
                            Some(left)
                                if left == MinorUnit::zero()
                                    && charges.is_some_and(|list| {
                                        list.data
                                            .iter()
                                            .filter(|c| c.status == Status::Succeeded)
                                            .try_fold(0_i64, |sum, c| {
                                                sum.checked_add(c.amount.get_amount_as_i64())
                                            })
                                            == Some(payment.amount.get_amount_as_i64())
                                    }) =>
                            {
                                AttemptStatus::Charged
                            }
                            _ => return Ok(WebhookOutcome::Unsupported),
                        };
                        (EventType::PaymentIntentCaptureSuccess, status)
                    }
                    _ => return Ok(WebhookOutcome::Unsupported),
                };
                Ok(WebhookOutcome::Payment(event, status, payment))
            }
            ("refund", WebhookResource::Refund { refund, charge }) => {
                let (event, status) = match (action, refund.status) {
                    ("succeeded" | "updated", Status::Succeeded) => {
                        (EventType::RefundSuccess, RefundStatus::Success)
                    }
                    ("failed" | "updated", Status::Failed | Status::Blocked) => {
                        (EventType::RefundFailure, RefundStatus::Failure)
                    }
                    ("pending" | "updated", Status::Pending) => {
                        (EventType::RefundProcessing, RefundStatus::Pending)
                    }
                    ("succeeded" | "failed" | "pending", _) => {
                        return Err(WebhookError::WebhookBodyDecodingFailed.into())
                    }
                    _ => return Ok(WebhookOutcome::Unsupported),
                };
                Ok(WebhookOutcome::Refund(event, status, refund, charge))
            }
            ("dispute", WebhookResource::Dispute(dispute)) => {
                use PaydotcomDisputeStatus as D;
                // A rejected evidence submission reopens the case, not a loss.
                if action != dispute.status.as_ref()
                    && !(action == "evidence_rejected"
                        && matches!(dispute.status, D::Open | D::PreArbitration))
                {
                    return Ok(WebhookOutcome::Unsupported);
                }
                let (event, status) = match dispute.status {
                    D::New | D::Open | D::PreArbitration => {
                        (EventType::DisputeOpened, DisputeStatus::DisputeOpened)
                    }
                    D::EvidenceUnderReview
                    | D::EvidenceUnderReviewAutoDefend
                    | D::ArbitrationUnderReview => (
                        EventType::DisputeChallenged,
                        DisputeStatus::DisputeChallenged,
                    ),
                    D::ChargebackAccepted | D::ResolvedRapidDisputeResolution => {
                        (EventType::DisputeAccepted, DisputeStatus::DisputeAccepted)
                    }
                    D::ChargebackCanceled => {
                        (EventType::DisputeCancelled, DisputeStatus::DisputeCancelled)
                    }
                    D::Expired => (EventType::DisputeExpired, DisputeStatus::DisputeExpired),
                    D::Won | D::ArbitrationWon => {
                        (EventType::DisputeWon, DisputeStatus::DisputeWon)
                    }
                    D::Lost | D::ArbitrationLost => {
                        (EventType::DisputeLost, DisputeStatus::DisputeLost)
                    }
                    D::Unknown => return Ok(WebhookOutcome::Unsupported),
                };
                Ok(WebhookOutcome::Dispute(event, status, dispute))
            }
            ("charge" | "hold" | "refund" | "dispute", _) => {
                Err(WebhookError::WebhookBodyDecodingFailed.into())
            }
            _ => Ok(WebhookOutcome::Unsupported),
        }
    }
}
