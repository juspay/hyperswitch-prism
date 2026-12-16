//! Transformers for the Global Payments **Ecommerce XML API** (legacy *Realex Payments*
//! "XML API" / "Remote API").
//!
//! This is **not** the GP-API JSON product handled by the `globalpay` connector. Everything here
//! speaks XML over a single CGI endpoint and is authenticated by a two-stage SHA-1 digest.
//!
//! Reference: `grace/rulesbook/codegen/references/globalpayments_realex/technical_specification.md`

use base64::Engine;
use common_enums::{
    AttemptStatus, AuthenticationType, CaptureMethod, CardNetwork, CountryAlpha2, RefundStatus,
    TransactionStatus,
};
use common_utils::{
    consts,
    date_time::{self, DateFormat},
    pii::SecretSerdeValue,
    types::{MinorUnit, SemanticVersion},
};
use domain_types::{
    connector_flow::{
        Authenticate, Authorize, Capture, PSync, PreAuthenticate, RSync, Refund, Void,
    },
    connector_types::{
        PaymentFlowData, PaymentVoidData, PaymentsAuthenticateData, PaymentsAuthorizeData,
        PaymentsCaptureData, PaymentsPostAuthenticateData, PaymentsPreAuthenticateData,
        PaymentsResponseData, PaymentsSyncData, RefundFlowData, RefundSyncData, RefundsData,
        RefundsResponseData, ResponseId as DomainResponseId,
    },
    errors::{
        ConnectorError, IntegrationError, IntegrationErrorContext,
        ResponseTransformationErrorContext,
    },
    payment_method_data::{Card, PaymentMethodData, PaymentMethodDataTypes},
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_request_types::{AuthenticationData, BrowserInformation},
    router_response_types::RedirectForm,
    utils::{get_card_issuer, CardIssuer},
};
use error_stack::{report, ResultExt};
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fmt::Debug, str::FromStr};

use super::super::macros::GetSoapXml;
use super::GlobalpaymentsRealexRouterData;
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
pub use utils::*;
pub use void::*;

// =============================================================================
// CONSTANTS
// =============================================================================

/// Root element `type` attribute for the Authorize flow.
pub const REQUEST_TYPE_AUTH: &str = "auth";
/// Root element `type` attribute for the Capture flow. Same endpoint, same envelope — only the
/// `type` attribute and the body elements differ (tech spec §12.1).
pub const REQUEST_TYPE_SETTLE: &str = "settle";
/// Ecommerce channel. The other documented value is `MOTO`, which is out of scope.
pub const CHANNEL_ECOM: &str = "ECOM";
/// `<cvn><presind>` — `1` means "CVN present on the card and supplied by the cardholder".
pub const CVN_PRESENCE_INDICATOR_PRESENT: u8 = 1;
/// Cardholder name is mandatory on the wire; RealEx rejects an empty `<chname>`.
pub const DEFAULT_CARDHOLDER_NAME: &str = "Cardholder";

/// Digest for `type="auth"`: `timestamp.merchantid.orderid.amount.currency.cardnumber`.
///
/// `<account>`, `<channel>`, `<autosettle>` and the whole `<mpi>` block are **not** hashed
/// (verified live — tech spec §3.2).
#[allow(clippy::too_many_arguments)]
fn build_auth_request_hash(
    timestamp: &str,
    merchant_id: &str,
    order_id: &str,
    amount: &str,
    currency: &str,
    card_number: &str,
    shared_secret: &str,
) -> Secret<String> {
    Secret::new(realex_digest(
        &[
            timestamp,
            merchant_id,
            order_id,
            amount,
            currency,
            card_number,
        ],
        shared_secret,
    ))
}

/// The `<card><type>` enum. Case-sensitive uppercase; note `MC`, **not** `MASTERCARD` — the 3DS2
/// JSON API uses a different spelling and the two tables must not be shared (tech spec §5.6).
pub(super) fn map_card_type<T>(
    card: &Card<T>,
) -> Result<&'static str, error_stack::Report<IntegrationError>>
where
    T: PaymentMethodDataTypes,
{
    // Prefer the network supplied by the caller; fall back to BIN detection. Never default to a
    // brand — production cross-validates `<type>` against the PAN.
    if let Some(network) = card.card_network.as_ref() {
        return match network {
            CardNetwork::Visa => Ok("VISA"),
            CardNetwork::Mastercard => Ok("MC"),
            CardNetwork::AmericanExpress => Ok("AMEX"),
            CardNetwork::DinersClub => Ok("DINERS"),
            CardNetwork::Discover => Ok("DISCOVER"),
            CardNetwork::JCB => Ok("JCB"),
            unsupported => Err(report!(IntegrationError::NotImplemented(
                format!("Card network {unsupported:?} is not supported by GlobalpaymentsRealex"),
                IntegrationErrorContext::default(),
            ))),
        };
    }

    match get_card_issuer(card.card_number.peek())? {
        CardIssuer::Visa => Ok("VISA"),
        CardIssuer::Master => Ok("MC"),
        CardIssuer::AmericanExpress => Ok("AMEX"),
        CardIssuer::DinersClub => Ok("DINERS"),
        CardIssuer::Discover => Ok("DISCOVER"),
        CardIssuer::JCB => Ok("JCB"),
        unsupported => Err(report!(IntegrationError::NotImplemented(
            format!("Card issuer {unsupported} is not supported by GlobalpaymentsRealex"),
            IntegrationErrorContext::default(),
        ))),
    }
}

// =============================================================================
// AUTOSETTLE (tech spec §5.7)
// =============================================================================

/// `<autosettle flag="…"/>` is **mandatory** for `type="auth"` — omitting it returns
/// `502 Mandatory Fields missing: [/request/autosettle]`.
///
/// The flag also determines how `result=00` maps to an `AttemptStatus`, so it is threaded through
/// to the response transformer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum GlobalpaymentsRealexAutoSettleFlag {
    /// `flag="1"` — authorize and add to the next settlement file (auth + capture).
    #[serde(rename = "1")]
    AutoSettle,
    /// `flag="0"` — authorize only; a later `type="settle"` is required.
    #[serde(rename = "0")]
    DelayedSettle,
}

impl TryFrom<Option<CaptureMethod>> for GlobalpaymentsRealexAutoSettleFlag {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(capture_method: Option<CaptureMethod>) -> Result<Self, Self::Error> {
        match capture_method {
            None | Some(CaptureMethod::Automatic) | Some(CaptureMethod::SequentialAutomatic) => {
                Ok(Self::AutoSettle)
            }
            Some(CaptureMethod::Manual) => Ok(Self::DelayedSettle),
            // `MULTI` is not enabled on the sandbox account (503 Request type [multisettle] not
            // allowed for this merchant), so multiple partial captures are not claimed here.
            Some(capture_method) => Err(report!(IntegrationError::NotImplemented(
                format!(
                    "Capture method {capture_method:?} is not supported by GlobalpaymentsRealex"
                ),
                IntegrationErrorContext::default(),
            ))),
        }
    }
}

// =============================================================================
// REQUEST (tech spec §4, §6, §7)
// =============================================================================

#[derive(Debug, Serialize)]
#[serde(rename = "request")]
pub struct GlobalpaymentsRealexPaymentsRequest {
    #[serde(rename = "@type")]
    pub request_type: String,
    #[serde(rename = "@timestamp")]
    pub timestamp: String,
    pub merchantid: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<Secret<String>>,
    pub channel: String,
    pub orderid: String,
    pub amount: GlobalpaymentsRealexAmount,
    pub card: GlobalpaymentsRealexCard,
    pub autosettle: GlobalpaymentsRealexAutoSettle,
    /// 3DS2 authentication result, forwarded verbatim. Absent for non-3DS payments.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mpi: Option<GlobalpaymentsRealexMpi>,
    pub sha1hash: Secret<String>,
}

/// `<autosettle flag="1"/>` — attribute only, no text content.
#[derive(Debug, Serialize)]
pub struct GlobalpaymentsRealexAutoSettle {
    #[serde(rename = "@flag")]
    pub flag: GlobalpaymentsRealexAutoSettleFlag,
}

#[derive(Debug, Serialize)]
pub struct GlobalpaymentsRealexCard {
    pub number: Secret<String>,
    /// `MMYY` — four digits, no separator.
    pub expdate: Secret<String>,
    pub chname: Secret<String>,
    #[serde(rename = "type")]
    pub card_type: String,
    /// Omitted entirely when no CVC is available; an empty `<cvn>` is rejected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cvn: Option<GlobalpaymentsRealexCvn>,
}

#[derive(Debug, Serialize)]
pub struct GlobalpaymentsRealexCvn {
    pub number: Secret<String>,
    /// Mandatory whenever `<cvn>` is present.
    pub presind: u8,
}

/// The 3DS2 `<mpi>` block. Populated from an authentication that happened **before** this call —
/// this connector never drives the separate 3DS2 JSON API itself.
///
/// `<exempt_status>` is deliberately not modelled: the sandbox account returns
/// `508 Exemption is not configured for this merchant.` whenever it is sent.
#[derive(Debug, Serialize)]
pub struct GlobalpaymentsRealexMpi {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eci: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ds_trans_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authentication_value: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_version: Option<String>,
}

impl GetSoapXml for GlobalpaymentsRealexPaymentsRequest {
    fn to_soap_xml(&self) -> String {
        // On a serialization failure we emit a minimal, well-formed document rather than panicking;
        // the gateway answers it with `502 Mandatory Fields missing`, which surfaces cleanly.
        quick_xml::se::to_string_with_root("request", self).unwrap_or_else(|error| {
            tracing::error!(
                connector = "globalpayments_realex",
                ?error,
                "Failed to serialize the GlobalpaymentsRealex auth request to XML"
            );
            "<request/>".to_string()
        })
    }
}

impl<T>
    TryFrom<
        GlobalpaymentsRealexRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for GlobalpaymentsRealexPaymentsRequest
where
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: GlobalpaymentsRealexRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;

        let card = match &request.payment_method_data {
            PaymentMethodData::Card(card) => card,
            _ => {
                return Err(report!(IntegrationError::NotImplemented(
                    "Only card payments are supported by GlobalpaymentsRealex".to_string(),
                    IntegrationErrorContext::default(),
                )))
            }
        };

        // Fail closed before anything else: a three_ds payment without a liability-shifting
        // authentication result must never reach the gateway as a bare `auth`.
        ensure_liability_shift(
            router_data.resource_common_data.auth_type,
            request.authentication_data.as_ref(),
        )?;

        let auth = GlobalpaymentsRealexAuthType::try_from(&router_data.connector_config)?;

        // All six digest inputs must be byte-identical to what ends up on the wire, so build the
        // strings once and reuse them for both the body and the hash.
        let timestamp = current_timestamp()?;
        let order_id = mint_order_id(
            &router_data
                .resource_common_data
                .connector_request_reference_id,
        )?;
        let amount = format_amount(request.money.amount(), request.currency)?;
        let currency = request.currency.to_string();
        let card_number = card.card_number.peek().to_string();
        let merchant_id = auth.merchant_id.clone().expose();

        let sha1hash = build_auth_request_hash(
            &timestamp,
            &merchant_id,
            &order_id,
            &amount,
            &currency,
            &card_number,
            auth.shared_secret.peek(),
        );

        // A CVC of "" means the caller had none; sending an empty `<cvn>` is rejected, so the whole
        // element is dropped in that case (verified live: accepted, result 00).
        let cvn = Some(card.card_cvc.clone())
            .filter(|cvc| !cvc.peek().is_empty())
            .map(|cvc| GlobalpaymentsRealexCvn {
                number: cvc,
                presind: CVN_PRESENCE_INDICATOR_PRESENT,
            });

        let card_element = GlobalpaymentsRealexCard {
            number: Secret::new(card_number),
            expdate: card.get_expiry_date_as_mmyy()?,
            chname: card
                .get_optional_cardholder_name()
                .filter(|name| !name.peek().trim().is_empty())
                .unwrap_or_else(|| Secret::new(DEFAULT_CARDHOLDER_NAME.to_string())),
            card_type: map_card_type(card)?.to_string(),
            cvn,
        };

        Ok(Self {
            request_type: REQUEST_TYPE_AUTH.to_string(),
            timestamp,
            merchantid: auth.merchant_id,
            account: Some(auth.account),
            channel: CHANNEL_ECOM.to_string(),
            orderid: order_id,
            amount: GlobalpaymentsRealexAmount {
                currency: request.currency,
                value: amount,
            },
            card: card_element,
            autosettle: GlobalpaymentsRealexAutoSettle {
                flag: GlobalpaymentsRealexAutoSettleFlag::try_from(request.capture_method)?,
            },
            mpi: build_mpi(request),
            sha1hash,
        })
    }
}

/// Builds the `<mpi>` block from an authentication that already completed elsewhere.
///
/// Returns `None` when there is nothing to forward — sending an empty `<mpi>` would be pointless
/// and the digest is unaffected either way.
/// Refuses to build an `auth` for a payment the merchant asked to be 3DS-authenticated unless a
/// **liability-shifting** authentication result is actually attached.
///
/// Without this guard the connector fails *open*. [`build_mpi`] returns `None` whenever
/// `authentication_data` is absent, and an absent `<mpi>` is not an error to the gateway — it is
/// simply a non-3DS authorization. So a cardholder who failed or abandoned the challenge, or a
/// 3DS2 leg that errored, would be authorized as if no authentication had ever been requested,
/// with the liability that implies. Whether the caller's own orchestration stops first is not
/// something this connector can verify, and it must not be the only thing standing between a
/// failed challenge and a captured payment.
///
/// `Y` (authenticated) and `A` (attempted — the issuer's proof of attempted authentication) both
/// carry liability shift and are accepted. Every other `transStatus` — `N`, `U`, `R`, `C`, `D`,
/// `I` — does not, and is refused here rather than silently downgraded.
///
/// A `NoThreeDs` payment is untouched: it never had an `<mpi>` to begin with.
fn ensure_liability_shift(
    auth_type: AuthenticationType,
    authentication_data: Option<&AuthenticationData>,
) -> Result<(), error_stack::Report<IntegrationError>> {
    if auth_type != AuthenticationType::ThreeDs {
        return Ok(());
    }

    let refuse = |detail: &str| {
        report!(IntegrationError::MissingRequiredField {
            field_name: "authentication_data",
            context: IntegrationErrorContext {
                additional_context: Some(format!(
                    "GlobalpaymentsRealex refuses to send a non-3DS <auth> for a payment requested \
                     as three_ds: {detail}. Complete the 3DS2 authentication legs first, or submit \
                     the payment as no_three_ds if authentication is genuinely not wanted."
                )),
                ..Default::default()
            },
        })
    };

    let authentication_data =
        authentication_data.ok_or_else(|| refuse("no authentication_data is attached"))?;

    match authentication_data.trans_status.as_ref() {
        Some(TransactionStatus::Success) | Some(TransactionStatus::NotVerified) => {}
        Some(other) => {
            let detail = format!(
                "the authentication finished with transStatus {other:?}, which carries no \
                 liability shift"
            );
            return Err(refuse(&detail));
        }
        None => return Err(refuse("the authentication result carries no transStatus")),
    }

    // A liability-shifting status with no cryptogram is not something the schemes accept, and
    // `build_mpi` would drop the whole element rather than send a half-populated one.
    if authentication_data.cavv.is_none() && authentication_data.eci.is_none() {
        return Err(refuse(
            "the authentication result carries neither a cryptogram nor an ECI",
        ));
    }

    Ok(())
}

fn build_mpi<T: PaymentMethodDataTypes>(
    request: &PaymentsAuthorizeData<T>,
) -> Option<GlobalpaymentsRealexMpi> {
    let authentication_data = request.authentication_data.as_ref()?;

    let mpi = GlobalpaymentsRealexMpi {
        eci: authentication_data.eci.clone(),
        // 3DS2 uses `ds_trans_id`; the 3DS1 shape (`xid`) is deliberately not emitted.
        ds_trans_id: authentication_data.ds_trans_id.clone(),
        authentication_value: authentication_data.cavv.clone(),
        message_version: authentication_data
            .message_version
            .as_ref()
            .map(|version| version.to_string()),
    };

    let is_empty = mpi.eci.is_none()
        && mpi.ds_trans_id.is_none()
        && mpi.authentication_value.is_none()
        && mpi.message_version.is_none();

    (!is_empty).then_some(mpi)
}

/// The `settle` response is the **same document shape** as the `auth` response — same root, same
/// optional fields, same `<batchid>`-may-be-empty trap — so it is modelled by the same struct.
///
/// The alias exists because the macro layer derives per-flow helper types from the response type's
/// name and therefore needs a distinct identifier per flow.
pub type GlobalpaymentsRealexCaptureResponse = GlobalpaymentsRealexPaymentsResponse;

/// Deserializes an optional integer that the gateway may send as an **empty element**.
///
/// A declined `auth` answers with `<batchid></batchid>` while a successful one carries a number,
/// and serde cannot turn `""` into an `i64`. Blank text becomes `None` rather than an error.
fn deserialize_optional_i64<'de, D>(deserializer: D) -> Result<Option<i64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw: Option<String> = Option::deserialize(deserializer)?;
    match raw.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(value) => value
            .parse::<i64>()
            .map(Some)
            .map_err(serde::de::Error::custom),
    }
}

/// `result` + the `autosettle` flag we sent → `AttemptStatus` (tech spec §9.3).
///
/// There is no pending/async state in this API: every `auth` resolves synchronously, so
/// `AttemptStatus::Pending` is never correct here and every non-`00` code is a `Failure`.
/// `111` (Strong Customer Authentication Required) is a soft decline — still a failure, but its
/// `error_code` is surfaced verbatim so callers can choose to retry through 3DS.
fn map_attempt_status(
    result: &str,
    auto_settle: GlobalpaymentsRealexAutoSettleFlag,
) -> AttemptStatus {
    match (result, auto_settle) {
        (RESULT_SUCCESS, GlobalpaymentsRealexAutoSettleFlag::AutoSettle) => AttemptStatus::Charged,
        (RESULT_SUCCESS, GlobalpaymentsRealexAutoSettleFlag::DelayedSettle) => {
            AttemptStatus::Authorized
        }
        _ => AttemptStatus::Failure,
    }
}

impl<T> TryFrom<ResponseRouterData<GlobalpaymentsRealexPaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
where
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        value: ResponseRouterData<GlobalpaymentsRealexPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = value;

        // The flag we sent is what decides whether `00` means Charged or Authorized, so recover it
        // from the request rather than guessing from the response.
        let auto_settle =
            GlobalpaymentsRealexAutoSettleFlag::try_from(router_data.request.capture_method)
                .change_context(ConnectorError::ResponseHandlingFailed {
                    context: response_error_context(&response, http_code),
                })?;

        let auth = GlobalpaymentsRealexAuthType::try_from(&router_data.connector_config)
            .change_context(ConnectorError::ResponseHandlingFailed {
                context: response_error_context(&response, http_code),
            })?;

        let hash_verification = verify_response_hash(&response, auth.shared_secret.peek());

        let status = match hash_verification {
            // A tampered response must not be reported as a successful payment.
            HashVerification::Mismatch => AttemptStatus::IntegrityFailure,
            HashVerification::Verified | HashVerification::Skipped => {
                map_attempt_status(&response.result, auto_settle)
            }
        };

        if hash_verification == HashVerification::Mismatch {
            tracing::warn!(
                connector = "globalpayments_realex",
                order_id = ?response.orderid,
                "GlobalpaymentsRealex response sha1hash did not match the computed digest"
            );
        }

        let message = response
            .message
            .clone()
            .unwrap_or_else(|| consts::NO_ERROR_MESSAGE.to_string());

        let payments_response = if response.is_success()
            && hash_verification != HashVerification::Mismatch
        {
            // `pasref` is the gateway transaction reference every follow-up flow needs; a success
            // without one would leave the payment unreferenceable.
            let pasref = response.pasref.clone().ok_or_else(|| {
                report!(ConnectorError::ResponseHandlingFailed {
                    context: Default::default(),
                })
                .attach_printable(
                    "GlobalpaymentsRealex returned result 00 without a <pasref> transaction \
                     reference",
                )
            })?;

            // The order id we actually put on the wire — recomputed rather than read back from
            // the response so that a follow-up `settle` reuses a byte-identical value.
            let sent_order_id = mint_order_id(
                &router_data
                    .resource_common_data
                    .connector_request_reference_id,
            )
            .change_context(ConnectorError::ResponseHandlingFailed {
                context: response_error_context(&response, http_code),
            })?;

            let connector_metadata = serde_json::to_value(GlobalpaymentsRealexPaymentMetadata {
                orderid: sent_order_id,
                authcode: response.authcode.clone(),
                // Nothing has been voided yet; the Void flow republishes this block with the
                // marker filled in.
                void_pasref: None,
                // The authorization's own pasref, pinned here because a later `settle` mints a new
                // one that `void` / `rebate` reject (see the field's doc).
                auth_pasref: Some(pasref.clone()),
            })
            .change_context(ConnectorError::ResponseHandlingFailed {
                context: Default::default(),
            })
            .attach_printable(
                "Failed to serialize the GlobalpaymentsRealex follow-up metadata (orderid / \
                     authcode / auth_pasref)",
            )?;

            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: DomainResponseId::ConnectorTransactionId(pasref),
                redirection_data: None,
                connector_metadata: Some(connector_metadata),
                mandate_reference: None,
                // Scheme Reference Data is the scheme-level transaction id for this payment.
                network_txn_id: response.srd.clone(),
                network_txn_link_id: None,
                connector_response_reference_id: response.orderid.clone(),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: http_code,
                payment_account_reference: None,
            })
        } else {
            Err(ErrorResponse {
                status_code: http_code,
                // The `<result>` code verbatim — `"101"`, `"505"`, `"111"`, …
                code: response.result.clone(),
                message: message.clone(),
                reason: response.message.clone(),
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: response.pasref.clone(),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data
            },
            response: payments_response,
            ..router_data
        })
    }
}

// =============================================================================
// CAPTURE — `type="settle"` (tech spec §12.1)
// =============================================================================

/// The `settle` request.
///
/// It reuses the shared envelope (`<merchantid>`, `<account>`, `<sha1hash>`) but references an
/// existing authorization instead of carrying card data: `<orderid>`, `<pasref>` and `<authcode>`
/// must all be the **original** values from the `auth` that is being settled.
///
/// `<amount>` deliberately has **no** `currency` attribute — unlike `auth` and `rebate`, `settle`
/// takes a bare integer and inherits the currency from the original authorization (tech spec §12.1).
#[derive(Debug, Serialize)]
#[serde(rename = "request")]
pub struct GlobalpaymentsRealexCaptureRequest {
    #[serde(rename = "@type")]
    pub request_type: String,
    #[serde(rename = "@timestamp")]
    pub timestamp: String,
    pub merchantid: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<Secret<String>>,
    /// The `<orderid>` of the transaction being settled, not a new one.
    pub orderid: String,
    /// The gateway reference returned by the original `auth`.
    pub pasref: String,
    /// The issuer authorization code returned by the original `auth`. Omitted when Authorize did
    /// not surface one; the sandbox accepts a `settle` without it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authcode: Option<String>,
    /// Bare integer in the currency's minor unit — **no** `currency` attribute.
    pub amount: String,
    pub sha1hash: Secret<String>,
}

impl GetSoapXml for GlobalpaymentsRealexCaptureRequest {
    fn to_soap_xml(&self) -> String {
        // Mirrors the Authorize flow: a serialization failure emits a minimal well-formed document
        // that the gateway answers with `502 Mandatory Fields missing`, rather than panicking.
        quick_xml::se::to_string_with_root("request", self).unwrap_or_else(|error| {
            tracing::error!(
                connector = "globalpayments_realex",
                ?error,
                "Failed to serialize the GlobalpaymentsRealex settle request to XML"
            );
            "<request/>".to_string()
        })
    }
}

impl<T>
    TryFrom<
        GlobalpaymentsRealexRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for GlobalpaymentsRealexCaptureRequest
where
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: GlobalpaymentsRealexRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;

        // RealEx expresses multiple partial captures through `autosettle flag="MULTI"` + repeated
        // `multisettle` requests, which this sandbox account is not provisioned for
        // (`503 Request type [multisettle] not allowed for this merchant` — tech spec §16 item 7).
        // Reject it explicitly rather than silently degrading to a single settle.
        if matches!(request.capture_method, Some(CaptureMethod::ManualMultiple))
            || request.is_multiple_capture()
        {
            return Err(report!(IntegrationError::NotImplemented(
                "Multiple partial captures (ManualMultiple) are not supported by \
                 GlobalpaymentsRealex: the account must be provisioned for the `multisettle` \
                 request type, which returns 503 otherwise"
                    .to_string(),
                IntegrationErrorContext::default(),
            )));
        }

        let auth = GlobalpaymentsRealexAuthType::try_from(&router_data.connector_config)?;
        let metadata = extract_followup_metadata(
            request.connector_feature_data.as_ref(),
            request.metadata.as_ref(),
        );

        // `<orderid>` must be the original one. Preferred source is the metadata Authorize
        // published; `merchant_capture_id` is accepted as a fallback for callers that echo the
        // original reference there.
        let order_id = match metadata.as_ref().map(|metadata| metadata.orderid.clone()) {
            Some(order_id) => sanitize_order_id(&order_id)?,
            None => sanitize_order_id(
                &router_data
                    .resource_common_data
                    .connector_request_reference_id,
            )
            .attach_printable(
                "GlobalpaymentsRealex settle needs the original <orderid>: echo the Authorize \
                 response's connector_feature_data back on the capture request, or set \
                 merchant_capture_id to the original order id",
            )?,
        };

        // `<pasref>` is the gateway reference, i.e. the connector_transaction_id.
        let pasref = request
            .connector_transaction_id
            .get_connector_transaction_id()
            .change_context(IntegrationError::MissingConnectorTransactionID {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "GlobalpaymentsRealex settle needs the original <pasref> as the \
                         connector_transaction_id"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })?;

        // Always sent explicitly, so full and partial settles share one code path and one digest
        // blueprint (both verified live — see `build_reference_request_hash`).
        let amount = format_amount(request.capture_money.amount(), request.currency)?;

        let timestamp = current_timestamp()?;
        let merchant_id = auth.merchant_id.clone().expose();
        let sha1hash = build_reference_request_hash(
            &timestamp,
            &merchant_id,
            &order_id,
            Some(&amount),
            // `settle`'s `<amount>` has no `currency` attribute, so the currency slot stays empty:
            // `timestamp.merchantid.orderid.<amount>..` (verified live).
            None,
            auth.shared_secret.peek(),
        );

        Ok(Self {
            request_type: REQUEST_TYPE_SETTLE.to_string(),
            timestamp,
            merchantid: auth.merchant_id,
            account: Some(auth.account),
            orderid: order_id,
            pasref,
            authcode: metadata.and_then(|metadata| metadata.authcode),
            amount,
            sha1hash,
        })
    }
}

/// `result` → `AttemptStatus` for `settle` (tech spec §9.4).
///
/// As with `auth` there is no asynchronous state: a `settle` either succeeds (`00 Settled
/// Successfully`) or fails outright, so `Pending` is never correct here.
fn map_capture_attempt_status(result: &str) -> AttemptStatus {
    if result == RESULT_SUCCESS {
        AttemptStatus::Charged
    } else {
        AttemptStatus::CaptureFailed
    }
}

impl TryFrom<ResponseRouterData<GlobalpaymentsRealexCaptureResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        value: ResponseRouterData<GlobalpaymentsRealexCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = value;

        let auth = GlobalpaymentsRealexAuthType::try_from(&router_data.connector_config)
            .change_context(ConnectorError::ResponseHandlingFailed {
                context: response_error_context(&response, http_code),
            })?;

        // The `settle` response uses the same check-hash blueprint as `auth` (verified live), and
        // the same "no <sha1hash> on 5xx error documents" rule applies.
        let hash_verification = verify_response_hash(&response, auth.shared_secret.peek());

        let status = match hash_verification {
            HashVerification::Mismatch => AttemptStatus::IntegrityFailure,
            HashVerification::Verified | HashVerification::Skipped => {
                map_capture_attempt_status(&response.result)
            }
        };

        if hash_verification == HashVerification::Mismatch {
            tracing::warn!(
                connector = "globalpayments_realex",
                order_id = ?response.orderid,
                "GlobalpaymentsRealex settle response sha1hash did not match the computed digest"
            );
        }

        let message = response
            .message
            .clone()
            .unwrap_or_else(|| consts::NO_ERROR_MESSAGE.to_string());

        let capture_response =
            if response.is_success() && hash_verification != HashVerification::Mismatch {
                // A settle mints its own `<pasref>`; keep the original one when the gateway does
                // not return a new one so the payment stays referenceable either way.
                let resource_id = response
                    .pasref
                    .clone()
                    .map(DomainResponseId::ConnectorTransactionId)
                    .unwrap_or_else(|| router_data.request.connector_transaction_id.clone());

                // Carry the follow-up metadata across the capture rather than dropping it. This
                // response's `connector_transaction_id` is the settle-minted pasref, so a caller
                // that replaces its stored block here would lose the `<orderid>`, the `<authcode>`
                // and — the reason this matters — the auth pasref that `void` and `rebate` need.
                //
                // The *capture request's* `connector_transaction_id` is still the auth pasref by
                // construction, so it also backfills `auth_pasref` for payments authorized before
                // that field existed. Nothing is republished when the caller sent no metadata:
                // inventing an order id from the request reference could overwrite a correct
                // stored one.
                let connector_metadata = extract_followup_metadata(
                    router_data.request.connector_feature_data.as_ref(),
                    router_data.request.metadata.as_ref(),
                )
                .map(|previous| GlobalpaymentsRealexPaymentMetadata {
                    auth_pasref: previous.auth_pasref.clone().or_else(|| {
                        router_data
                            .request
                            .connector_transaction_id
                            .get_connector_transaction_id()
                            .ok()
                    }),
                    ..previous
                })
                .map(serde_json::to_value)
                .transpose()
                .change_context(ConnectorError::ResponseHandlingFailed {
                    context: Default::default(),
                })
                .attach_printable(
                    "Failed to serialize the GlobalpaymentsRealex follow-up metadata (orderid / \
                     authcode / auth_pasref) on the settle response",
                )?;

                Ok(PaymentsResponseData::TransactionResponse {
                    resource_id,
                    redirection_data: None,
                    connector_metadata,
                    mandate_reference: None,
                    network_txn_id: response.srd.clone(),
                    network_txn_link_id: None,
                    connector_response_reference_id: response.orderid.clone(),
                    incremental_authorization_allowed: None,
                    splits: None,
                    status_code: http_code,
                    payment_account_reference: None,
                })
            } else {
                Err(ErrorResponse {
                    status_code: http_code,
                    code: response.result.clone(),
                    message: message.clone(),
                    reason: response.message.clone(),
                    attempt_status: Some(FlowStatus::Payment(status)),
                    connector_transaction_id: response.pasref.clone(),
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                })
            };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data
            },
            response: capture_response,
            ..router_data
        })
    }
}

/// `POST` — *Check version*.
pub const PATH_PROTOCOL_VERSIONS: &str = "3ds2/protocol-versions";

/// Query marker appended to the **Method** notification URL so the post-DDC browser return can be
/// told apart from the post-challenge one.
///
/// Both ACS returns POST to the same hyperswitch endpoint. Hyperswitch puts the query string into
/// `redirect_response.params` and the form body into `redirect_response.payload`, so:
///
/// * Method Notification URL  = `{continue_redirection_url}?gp3ds=method` → `params` non-empty
/// * Challenge Notification URL = `{continue_redirection_url}` (bare)     → `params` empty
///
/// which is byte-identical to the discriminator Cybersource and Barclaycard already use
/// (params non-empty ⇒ `Authenticate`, else ⇒ `PostAuthenticate`).
pub const METHOD_RETURN_MARKER: &str = "gp3ds=method";

/// Form field the browser posts the base64 CReq to the ACS in.
pub const FIELD_CREQ: &str = "creq";

/// `error_code` surfaced when the card is not enrolled in 3DS2.
///
/// UCS models 3DS outcomes with the EMVCo [`TransactionStatus`] enum, which has no "not enrolled"
/// variant, and silently downgrading a payment the merchant marked `three_ds` would change the
/// liability model without telling anyone. So `enrolled: false` fails the authentication with a
/// code the caller can match on and retry as `no_three_ds` if it wants to.
pub const ERROR_CODE_NOT_ENROLLED: &str = "GP3DS2_NOT_ENROLLED";

// =============================================================================
// BROWSER DATA ENUMS
// =============================================================================

/// `browser_data.color_depth`.
///
/// EMVCo's guidance for a depth that is not one of the accepted values is to submit the closest
/// **lower** one (a browser reporting 30 sends `TWENTY_FOUR_BITS`).
pub fn map_color_depth(color_depth: Option<u8>) -> &'static str {
    match color_depth.unwrap_or(24) {
        0..=1 => "ONE_BIT",
        2..=3 => "TWO_BITS",
        4..=7 => "FOUR_BITS",
        8..=14 => "EIGHT_BITS",
        15 => "FIFTEEN_BITS",
        16..=23 => "SIXTEEN_BITS",
        24..=31 => "TWENTY_FOUR_BITS",
        32..=47 => "THIRTY_TWO_BITS",
        _ => "FORTY_EIGHT_BITS",
    }
}

/// `method_url_completion` — did the ACS device-profiling step run?
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Gp3ds2MethodUrlCompletion {
    /// The ACS returned a Method URL and the browser completed the profiling POST.
    #[serde(rename = "YES")]
    Yes,
    /// The ACS offered no Method URL, so profiling never happened.
    #[serde(rename = "UNAVAILABLE")]
    Unavailable,
}

/// Base64url-encode the `threeDSMethodData` object the ACS would have produced, for the branch
/// where there is no ACS Method URL at all.
fn encode_synthetic_method_data(server_trans_id: &str, notification_url: &str) -> String {
    let payload = serde_json::json!({
        "threeDSServerTransID": server_trans_id,
        "threeDSMethodNotificationURL": notification_url,
    });
    consts::BASE64_ENGINE_URL_SAFE_NO_PAD.encode(payload.to_string())
}

/// The Method Notification URL: the completion endpoint plus the [`METHOD_RETURN_MARKER`] query
/// marker that tells the two browser returns apart.
fn method_notification_url(continue_redirection_url: &url::Url) -> String {
    let base = continue_redirection_url.as_str().trim_end_matches('?');
    if base.contains('?') {
        format!("{base}&{METHOD_RETURN_MARKER}")
    } else {
        format!("{base}?{METHOD_RETURN_MARKER}")
    }
}

/// `merchant_contact_url` is a mandatory field with no home anywhere in the UCS payment model, so
/// it is derived from the origin of the merchant's own return URL.
///
/// A compromise, documented as such: the field is meant to point at a customer-care or "about"
/// page, and the correct long-term fix is a merchant-configurable MCA field. The origin is at
/// least a real, merchant-owned URL on the same site the shopper is already on.
fn merchant_contact_url(continue_redirection_url: &url::Url) -> String {
    let origin = continue_redirection_url.origin().ascii_serialization();
    if origin == "null" {
        continue_redirection_url.as_str().to_owned()
    } else {
        origin
    }
}

// =============================================================================
// CALL 1 — POST /3ds2/protocol-versions  (PreAuthenticate)
// =============================================================================

/// *Check version*: does this PAN support 3DS2, and does its ACS want to profile the device?
#[derive(Debug, Clone, Serialize)]
pub struct Gp3ds2ProtocolVersionsRequest {
    /// **Must** be the same string the `securehash` header was computed over.
    pub request_timestamp: String,
    pub merchant_id: Secret<String>,
    pub account_id: Secret<String>,
    pub number: Secret<String>,
    /// `VISA` | `MASTERCARD` | `AMEX` | `DINERS` | `DISCOVER` | `JCB` — see [`map_3ds2_scheme`].
    pub scheme: String,
    pub method_notification_url: String,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &RouterDataV2<
            PreAuthenticate,
            PaymentFlowData,
            PaymentsPreAuthenticateData<T>,
            PaymentsResponseData,
        >,
        &str,
    )> for Gp3ds2ProtocolVersionsRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        (router_data, request_timestamp): (
            &RouterDataV2<
                PreAuthenticate,
                PaymentFlowData,
                PaymentsPreAuthenticateData<T>,
                PaymentsResponseData,
            >,
            &str,
        ),
    ) -> Result<Self, Self::Error> {
        let auth = GlobalpaymentsRealexAuthType::try_from(&router_data.connector_config)?;
        let card = require_card(&router_data.request.payment_method_data)?;
        let continue_redirection_url = require_continue_redirection_url(
            router_data.request.continue_redirection_url.as_ref(),
        )?;

        Ok(Self {
            request_timestamp: request_timestamp.to_owned(),
            merchant_id: auth.merchant_id,
            account_id: auth.account,
            number: Secret::new(card.card_number.peek().to_string()),
            scheme: map_3ds2_scheme(&card)?.to_owned(),
            method_notification_url: method_notification_url(&continue_redirection_url),
        })
    }
}

/// `method_data` — the object the browser POSTs to the ACS Method URL.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Gp3ds2MethodData {
    pub three_ds_server_trans_id: Option<String>,
    pub three_ds_method_notification_url: Option<String>,
    /// Base64url JSON of the two fields above; this is the literal `threeDSMethodData` form value.
    pub encoded_method_data: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Gp3ds2ProtocolVersionsResponse {
    pub server_trans_id: Option<String>,
    pub enrolled: Option<Gp3ds2Bool>,
    pub ds_protocol_version_start: Option<String>,
    pub ds_protocol_version_end: Option<String>,
    pub acs_protocol_version_start: Option<String>,
    pub acs_protocol_version_end: Option<String>,
    pub acs_info_indicator: Option<Vec<String>>,
    /// Absent when the issuer's ACS does not support device profiling.
    pub method_url: Option<String>,
    pub method_data: Option<Gp3ds2MethodData>,
}

impl<F, T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<Gp3ds2ProtocolVersionsResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsPreAuthenticateData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<Gp3ds2ProtocolVersionsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;

        let enrolled = response
            .enrolled
            .as_ref()
            .map(Gp3ds2Bool::is_true)
            .unwrap_or(false);

        let server_trans_id = match response.server_trans_id.clone() {
            Some(id) if enrolled => id,
            // Not enrolled (or enrolled with no id, which cannot be driven further): decline
            // rather than silently downgrading a `three_ds` payment to a non-3DS auth.
            _ => {
                return Ok(Self {
                    response: Err(ErrorResponse {
                        status_code: item.http_code,
                        code: ERROR_CODE_NOT_ENROLLED.to_string(),
                        message: "Card is not enrolled in 3D Secure 2".to_string(),
                        reason: Some(
                            "GlobalpaymentsRealex 3DS2 returned enrolled=false for this card. \
                             The payment was requested as three_ds; retry as no_three_ds if a \
                             non-authenticated authorisation is acceptable."
                                .to_string(),
                        ),
                        attempt_status: Some(FlowStatus::Payment(
                            AttemptStatus::AuthenticationFailed,
                        )),
                        connector_transaction_id: response.server_trans_id.clone(),
                        network_decline_code: None,
                        network_advice_code: None,
                        network_error_message: None,
                        typed_connector_response: None,
                        raw_connector_response: None,
                        raw_connector_request: None,
                        typed_connector_request: None,
                    }),
                    ..item.router_data
                });
            }
        };

        // Highest common protocol version, matching what Netcetera reports. If the ACS range is
        // narrower than the DS range this is the ACS end, which is the correct choice.
        let message_version = response
            .acs_protocol_version_end
            .as_deref()
            .or(response.ds_protocol_version_end.as_deref())
            .and_then(|version| SemanticVersion::from_str(version).ok());

        let continue_redirection_url = require_continue_redirection_url(
            item.router_data.request.continue_redirection_url.as_ref(),
        )
        .change_context(ConnectorError::ResponseHandlingFailed {
            context: Default::default(),
        })?;
        let notification_url = method_notification_url(&continue_redirection_url);

        // `RedirectForm::Form` and not one of the richer variants: the domain->proto converter and
        // hyperswitch's proto->domain converter between them only round-trip `Form`, `Html`,
        // `Braintree`, `Mifinity` and `Nmi`. Everything else is rejected as "Invalid response type
        // received from connector".
        let redirection_data = match (
            response.method_url.as_ref(),
            response
                .method_data
                .as_ref()
                .and_then(|data| data.encoded_method_data.clone()),
        ) {
            // The ACS wants to profile the device: POST the encoded method data at it. It will
            // then redirect the browser to our Method Notification URL.
            (Some(method_url), Some(encoded_method_data)) => {
                let mut form_fields = HashMap::new();
                form_fields.insert(FIELD_THREE_DS_METHOD_DATA.to_string(), encoded_method_data);
                RedirectForm::Form {
                    endpoint: method_url.clone(),
                    method: common_utils::Method::Post,
                    form_fields,
                }
            }
            // No Method URL: normalise the no-DDC case into the *same shape* by self-POSTing
            // straight back to the Method Notification URL with a synthesised `threeDSMethodData`
            // plus the `threeDSMethodCompletion` marker. Both branches then land on the same URL
            // with the same field names, so `Authenticate` has exactly one code path instead of
            // two that can drift apart.
            _ => {
                let mut form_fields = HashMap::new();
                form_fields.insert(
                    FIELD_THREE_DS_METHOD_DATA.to_string(),
                    encode_synthetic_method_data(&server_trans_id, &notification_url),
                );
                form_fields.insert(
                    FIELD_THREE_DS_METHOD_COMPLETION.to_string(),
                    "UNAVAILABLE".to_string(),
                );
                RedirectForm::Form {
                    endpoint: notification_url,
                    method: common_utils::Method::Post,
                    form_fields,
                }
            }
        };

        let authentication_data = AuthenticationData {
            trans_status: None,
            eci: None,
            cavv: None,
            ucaf_collection_indicator: None,
            threeds_server_transaction_id: Some(server_trans_id.clone()),
            message_version,
            ds_trans_id: None,
            acs_transaction_id: None,
            transaction_id: None,
            network_params: None,
            exemption_indicator: None,
            created_at: None,
            challenge_code: None,
            challenge_cancel: None,
            challenge_code_reason: None,
            message_extension: None,
            authentication_type: None,
            acs_signed_content: None,
            acs_reference_number: None,
            directory_server_id: None,
            scheme_id: None,
            authentication_stage: None,
        };

        Ok(Self {
            response: Ok(PaymentsResponseData::PreAuthenticateResponse {
                resource_id: None,
                authentication_data: Some(authentication_data),
                redirection_data: Some(Box::new(redirection_data)),
                connector_response_reference_id: Some(server_trans_id),
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}

// =============================================================================
// CALL 3 — POST /3ds2/authentications  (Authenticate)
// =============================================================================

#[derive(Debug, Clone, Serialize)]
pub struct Gp3ds2CardDetail {
    pub number: Secret<String>,
    pub scheme: String,
    /// `MM`.
    pub expiry_month: Secret<String>,
    /// `YY`.
    pub expiry_year: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub full_name: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Gp3ds2Order {
    /// `yyyy-MM-ddTHH:mm:ss.SSSSSSZ` — unlike `request_timestamp`, this one carries a zone.
    pub date_time_created: String,
    /// Smallest unit of the currency, as a string.
    pub amount: String,
    pub currency: String,
    /// The **same** value the XML `<orderid>` carries, so the two systems reconcile in the GP
    /// portal.
    pub id: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Gp3ds2Address {
    pub line1: Secret<String>,
    /// Documented mandatory but explicitly allowed to be blank.
    pub line2: Secret<String>,
    /// Documented mandatory but explicitly allowed to be blank.
    pub line3: Secret<String>,
    pub city: Secret<String>,
    pub postal_code: Secret<String>,
    /// ISO 3166-2 subdivision minus the country prefix; applicable to US/CA addresses.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<Secret<String>>,
    /// ISO 3166-1 **numeric**, zero padded to three digits (US = `840`).
    pub country: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Gp3ds2Phone {
    pub country_code: Secret<String>,
    pub subscriber_number: Secret<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Gp3ds2Payer {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<common_utils::pii::Email>,
    pub billing_address: Gp3ds2Address,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mobile_phone: Option<Gp3ds2Phone>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Gp3ds2BrowserData {
    pub accept_header: String,
    pub color_depth: String,
    pub ip: Secret<String>,
    pub java_enabled: bool,
    pub javascript_enabled: bool,
    pub language: String,
    pub screen_height: String,
    pub screen_width: String,
    /// Hyperswitch renders the ACS challenge as a top-level auto-submitting page, not a sized
    /// iframe, so the only honest value is full screen.
    pub challenge_window_size: String,
    /// Minutes of offset between UTC and the browser's local time.
    pub timezone: String,
    pub user_agent: String,
}

/// *Initiate authentication* — the AReq.
#[derive(Debug, Clone, Serialize)]
pub struct Gp3ds2AuthenticationsRequest {
    /// **Must** be the same string the `securehash` header was computed over.
    pub request_timestamp: String,
    pub authentication_source: String,
    pub authentication_request_type: String,
    pub message_category: String,
    pub message_version: String,
    pub challenge_request_indicator: String,
    pub server_trans_id: String,
    pub merchant_id: Secret<String>,
    pub account_id: Secret<String>,
    pub card_detail: Gp3ds2CardDetail,
    pub order: Gp3ds2Order,
    pub payer: Gp3ds2Payer,
    pub challenge_notification_url: String,
    pub method_url_completion: Gp3ds2MethodUrlCompletion,
    pub browser_data: Gp3ds2BrowserData,
    pub merchant_contact_url: String,
}

/// Everything the `Authenticate` leg has to recover from the post-DDC browser POST.
pub struct Gp3ds2MethodReturn {
    pub server_trans_id: String,
    pub method_url_completion: Gp3ds2MethodUrlCompletion,
}

/// Read the DDC outcome out of `redirect_response.payload`.
///
/// The `server_trans_id` **cannot** travel via `authentication_data`: hyperswitch sources the
/// `Authenticate` leg's authentication data from its own authentication table, which a
/// connector-driven 3DS never writes. Recovering it from the ACS's own echo is both self-contained
/// and authoritative.
pub fn read_method_return(
    payload: Option<&serde_json::Value>,
) -> Result<Gp3ds2MethodReturn, error_stack::Report<IntegrationError>> {
    let payload = payload.ok_or_else(|| missing("redirect_response.payload"))?;

    // A `cres` in this payload means the ACS is returning from the **challenge**, not from device
    // profiling — this leg has been reached by mistake. The two returns are told apart by whether
    // the browser came back with a query string, which silently misclassifies every merchant whose
    // `continue_redirection_url` already carries one (the method marker is then not the only
    // parameter, and the bare challenge return is no longer bare). Refuse loudly instead of
    // building an AReq out of a challenge result.
    if payload_field(payload, FIELD_CRES).is_some() {
        return Err(report!(IntegrationError::InvalidDataFormat {
            field_name: "redirect_response.payload",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "redirect_response.payload carries a `cres`, so this is the post-challenge \
                     return and belongs to PostAuthenticate, not Authenticate. This misrouting \
                     happens when continue_redirection_url already contains a query string, which \
                     defeats the params/no-params discriminator the caller routes on."
                        .to_string(),
                ),
                ..Default::default()
            },
        }));
    }

    let encoded = payload_field(payload, FIELD_THREE_DS_METHOD_DATA)
        .ok_or_else(|| missing("redirect_response.payload.threeDSMethodData"))?;

    let server_trans_id = server_trans_id_from_encoded(&encoded).ok_or_else(|| {
        report!(IntegrationError::InvalidDataFormat {
            field_name: "redirect_response.payload.threeDSMethodData",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "threeDSMethodData did not base64-decode into a JSON object carrying \
                     threeDSServerTransID"
                        .to_string(),
                ),
                ..Default::default()
            },
        })
    })?;

    // Same shape check the challenge return applies. There is no injection path here — this id
    // travels in the AReq's JSON body and its digest, never in a URL — but a value that is not a
    // 3DS Server transaction id cannot identify an authentication either way, and the asymmetry
    // between the two browser returns is not worth keeping.
    validate_server_trans_id(&server_trans_id)?;

    // Our own synthesised no-DDC form is the only thing that ever sets this field; a real ACS
    // echo carries only `threeDSMethodData`.
    let method_url_completion =
        if payload_field(payload, FIELD_THREE_DS_METHOD_COMPLETION).is_some() {
            Gp3ds2MethodUrlCompletion::Unavailable
        } else {
            Gp3ds2MethodUrlCompletion::Yes
        };

    Ok(Gp3ds2MethodReturn {
        server_trans_id,
        method_url_completion,
    })
}

fn build_billing_address(
    billing: Option<&domain_types::payment_address::Address>,
) -> Result<Gp3ds2Address, error_stack::Report<IntegrationError>> {
    let details = billing
        .and_then(|address| address.address.as_ref())
        .ok_or_else(|| missing("billing.address"))?;

    let country = details
        .country
        .ok_or_else(|| missing("billing.address.country"))?;

    Ok(Gp3ds2Address {
        line1: details
            .line1
            .clone()
            .ok_or_else(|| missing("billing.address.line1"))?,
        line2: details
            .line2
            .clone()
            .unwrap_or_else(|| Secret::new(String::new())),
        line3: details
            .line3
            .clone()
            .unwrap_or_else(|| Secret::new(String::new())),
        city: details
            .city
            .clone()
            .ok_or_else(|| missing("billing.address.city"))?,
        postal_code: details
            .zip
            .clone()
            .ok_or_else(|| missing("billing.address.zip"))?,
        state: details.get_optional_state(),
        country: format!("{:03}", CountryAlpha2::to_numeric(country)),
    })
}

fn build_phone(billing: Option<&domain_types::payment_address::Address>) -> Option<Gp3ds2Phone> {
    let phone = billing.and_then(|address| address.phone.as_ref())?;
    // GP wants digits only in both halves; a `+` prefix on the country code is rejected.
    let digits = |value: &str| -> String { value.chars().filter(char::is_ascii_digit).collect() };
    let country_code = digits(phone.country_code.as_deref()?);
    let number = digits(phone.number.as_ref()?.peek());
    (!country_code.is_empty() && !number.is_empty()).then(|| Gp3ds2Phone {
        country_code: Secret::new(country_code),
        subscriber_number: Secret::new(number),
    })
}

fn build_browser_data(
    browser_info: &BrowserInformation,
) -> Result<Gp3ds2BrowserData, error_stack::Report<IntegrationError>> {
    Ok(Gp3ds2BrowserData {
        accept_header: browser_info
            .accept_header
            .clone()
            .ok_or_else(|| missing("browser_info.accept_header"))?,
        color_depth: map_color_depth(browser_info.color_depth).to_owned(),
        ip: Secret::new(
            browser_info
                .ip_address
                .ok_or_else(|| missing("browser_info.ip_address"))?
                .to_string(),
        ),
        java_enabled: browser_info.java_enabled.unwrap_or(false),
        javascript_enabled: browser_info.java_script_enabled.unwrap_or(true),
        language: browser_info
            .language
            .clone()
            .ok_or_else(|| missing("browser_info.language"))?,
        screen_height: browser_info
            .screen_height
            .ok_or_else(|| missing("browser_info.screen_height"))?
            .to_string(),
        screen_width: browser_info
            .screen_width
            .ok_or_else(|| missing("browser_info.screen_width"))?
            .to_string(),
        challenge_window_size: "FULL_SCREEN".to_string(),
        timezone: browser_info
            .time_zone
            .ok_or_else(|| missing("browser_info.time_zone"))?
            .to_string(),
        user_agent: browser_info
            .user_agent
            .clone()
            .ok_or_else(|| missing("browser_info.user_agent"))?,
    })
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &RouterDataV2<
            Authenticate,
            PaymentFlowData,
            PaymentsAuthenticateData<T>,
            PaymentsResponseData,
        >,
        &str,
    )> for Gp3ds2AuthenticationsRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        (router_data, request_timestamp): (
            &RouterDataV2<
                Authenticate,
                PaymentFlowData,
                PaymentsAuthenticateData<T>,
                PaymentsResponseData,
            >,
            &str,
        ),
    ) -> Result<Self, Self::Error> {
        let auth = GlobalpaymentsRealexAuthType::try_from(&router_data.connector_config)?;
        let card = require_card(&router_data.request.payment_method_data)?;
        let request = &router_data.request;

        let method_return = read_method_return(
            request
                .redirect_response
                .as_ref()
                .and_then(|redirect| redirect.payload.as_ref())
                .map(|payload| payload.peek()),
        )?;

        let continue_redirection_url =
            require_continue_redirection_url(request.continue_redirection_url.as_ref())?;

        let currency = request.currency.ok_or_else(|| missing("currency"))?;
        let browser_info = request
            .browser_info
            .as_ref()
            .ok_or_else(|| missing("browser_info"))?;

        let billing = router_data
            .resource_common_data
            .address
            .get_payment_method_billing();

        // Hyperswitch never writes the connector-driven authentication into its authentication
        // table, so `authentication_data.message_version` is normally absent on this leg; fall
        // back to the protocol version the `X-GP-VERSION` header declares.
        let message_version = request
            .authentication_data
            .as_ref()
            .and_then(|data| data.message_version.as_ref())
            .map(|version| version.to_string())
            .unwrap_or_else(|| GP_3DS2_VERSION.to_string());

        Ok(Self {
            request_timestamp: request_timestamp.to_owned(),
            authentication_source: "BROWSER".to_string(),
            authentication_request_type: "PAYMENT_TRANSACTION".to_string(),
            message_category: "PAYMENT_AUTHENTICATION".to_string(),
            message_version,
            // SCA exemptions are out of scope: this sandbox account rejects the XML
            // `<exempt_status>` with `508`, and requesting an exemption forfeits the liability
            // shift the merchant asked for by choosing three_ds.
            challenge_request_indicator: "NO_PREFERENCE".to_string(),
            server_trans_id: method_return.server_trans_id,
            merchant_id: auth.merchant_id,
            account_id: auth.account,
            card_detail: Gp3ds2CardDetail {
                number: Secret::new(card.card_number.peek().to_string()),
                scheme: map_3ds2_scheme(&card)?.to_owned(),
                expiry_month: card.get_card_expiry_month_2_digit()?,
                expiry_year: card.get_card_expiry_year_2_digit()?,
                full_name: card.card_holder_name.clone(),
            },
            order: Gp3ds2Order {
                date_time_created: format!("{request_timestamp}Z"),
                amount: format_amount(request.money.amount(), currency)?,
                currency: currency.to_string(),
                id: mint_order_id(
                    &router_data
                        .resource_common_data
                        .connector_request_reference_id,
                )?,
            },
            payer: Gp3ds2Payer {
                email: request.email.clone(),
                billing_address: build_billing_address(billing)?,
                mobile_phone: build_phone(billing),
            },
            // Bare, with no query marker: the empty `params` on the return is what tells
            // hyperswitch to run PostAuthenticate rather than Authenticate again.
            challenge_notification_url: continue_redirection_url.as_str().to_owned(),
            method_url_completion: method_return.method_url_completion,
            browser_data: build_browser_data(browser_info)?,
            merchant_contact_url: merchant_contact_url(&continue_redirection_url),
        })
    }
}

impl<F, T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<Gp3ds2AuthenticationResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsAuthenticateData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<Gp3ds2AuthenticationResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let status = response.status();

        if status.is_challenge() {
            // Branch on the status, never on field presence — see `Gp3ds2Status::is_challenge`.
            let (Some(acs_url), Some(creq)) = (
                response.challenge_request_url.clone(),
                response.encoded_creq.clone(),
            ) else {
                return Ok(Self {
                    response: Err(ErrorResponse {
                        status_code: item.http_code,
                        code: ERROR_CODE_AUTHENTICATION_REJECTED.to_string(),
                        message: "GlobalpaymentsRealex 3DS2 requested a challenge but returned no \
                                  challenge_request_url / encoded_creq"
                            .to_string(),
                        reason: response.status_reason.clone(),
                        attempt_status: Some(FlowStatus::Payment(
                            AttemptStatus::AuthenticationFailed,
                        )),
                        connector_transaction_id: response.server_trans_id.clone(),
                        network_decline_code: None,
                        network_advice_code: None,
                        network_error_message: None,
                        typed_connector_response: None,
                        raw_connector_response: None,
                        raw_connector_request: None,
                        typed_connector_request: None,
                    }),
                    ..item.router_data
                });
            };

            // The CReq must reach the ACS within 30 seconds of this response or the challenge
            // times out at the issuer.
            let mut form_fields = HashMap::new();
            form_fields.insert(FIELD_CREQ.to_string(), creq);

            return Ok(Self {
                response: Ok(PaymentsResponseData::AuthenticateResponse {
                    resource_id: None,
                    redirection_data: Some(Box::new(RedirectForm::Form {
                        endpoint: acs_url,
                        method: common_utils::Method::Post,
                        form_fields,
                    })),
                    authentication_data: Some(response.authentication_data()),
                    connector_feature_data: None,
                    connector_response_reference_id: response.server_trans_id.clone(),
                    status_code: item.http_code,
                    // This connector authenticates only; it charges on the later XML
                    // auth call, so the authenticating leg carries no mandate or
                    // network identifiers to hand back.
                    mandate_reference: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                }),
                ..item.router_data
            });
        }

        if !status.is_authorisable() {
            return Ok(Self {
                response: Err(response.rejection_error(item.http_code)),
                ..item.router_data
            });
        }

        // Frictionless success (or a liability-shifting "attempted"): no browser leg, no results
        // fetch — this response already carries the eci / cavv / ds_trans_id the XML auth needs.
        Ok(Self {
            response: Ok(PaymentsResponseData::AuthenticateResponse {
                resource_id: None,
                redirection_data: None,
                authentication_data: Some(response.authentication_data()),
                connector_feature_data: None,
                connector_response_reference_id: response.server_trans_id.clone(),
                status_code: item.http_code,
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
            }),
            ..item.router_data
        })
    }
}

// =============================================================================
// CALL 5 — GET /3ds2/authentications/{sid}  (PostAuthenticate)
// =============================================================================

/// Read the 3DS Server transaction id out of the `cres` the ACS posted after the challenge.
///
/// Like the method return, this is recovered from the browser POST rather than from
/// `authentication_data`: hyperswitch builds `PostAuthenticateRequest` with
/// `authentication_data: None`, so there is nothing else to read it from.
pub fn read_challenge_return(
    payload: &serde_json::Value,
) -> Result<String, error_stack::Report<IntegrationError>> {
    let encoded = payload_field(payload, FIELD_CRES)
        .ok_or_else(|| missing("redirect_response.payload.cres"))?;

    let server_trans_id = server_trans_id_from_encoded(&encoded).ok_or_else(|| {
        report!(IntegrationError::InvalidDataFormat {
            field_name: "redirect_response.payload.cres",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "cres did not base64-decode into a JSON object carrying threeDSServerTransID"
                        .to_string(),
                ),
                ..Default::default()
            },
        })
    })?;

    validate_server_trans_id(&server_trans_id)?;
    Ok(server_trans_id)
}

/// The *Obtain authentication data* body.
///
/// Byte-for-byte the same document as [`Gp3ds2AuthenticationResponse`] — the results endpoint is
/// the same resource read back. It exists as a distinct newtype only because the connector macro
/// derives one `…Templating` marker type per registered `response_body`, so two flows cannot name
/// the same struct.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(transparent)]
pub struct Gp3ds2PostAuthenticationResponse(pub Gp3ds2AuthenticationResponse);

impl<F, T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<Gp3ds2PostAuthenticationResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsPostAuthenticateData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<Gp3ds2PostAuthenticationResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response.0;

        if !response.status().is_authorisable() {
            // Covers the shopper cancelling at the ACS (CRes `transStatus: N` →
            // `AUTHENTICATION_FAILED`): the payment must not go on to the XML auth.
            return Ok(Self {
                response: Err(response.rejection_error(item.http_code)),
                ..item.router_data
            });
        }

        Ok(Self {
            response: Ok(PaymentsResponseData::PostAuthenticateResponse {
                authentication_data: Some(response.authentication_data()),
                connector_response_reference_id: response.server_trans_id.clone(),
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}

// =============================================================================
// ERRORS
// =============================================================================

/// The structured body a `400 Bad Request` carries.
///
/// Only 400 has one. A `401` (bad `securehash`) returns **no body at all**, which is why the
/// per-flow `get_error_response_v2` falls through to
/// `handle_json_response_deserialization_failure` instead of insisting on this shape.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Gp3ds2ErrorResponse {
    pub three_dsserver_trans_id: Option<String>,
    pub error_code: Option<Gp3ds2Scalar>,
    /// `C` (SDK) | `S` (GP 3DS server) | `D` (directory server) | `A` (issuer ACS).
    pub error_component: Option<String>,
    pub error_description: Option<String>,
    /// Lists each individual offending field.
    pub error_detail: Option<String>,
    pub error_message_type: Option<String>,
    pub message_type: Option<String>,
    pub message_version: Option<String>,
}

impl Gp3ds2ErrorResponse {
    /// Whether the body actually looks like a 3DS2 error rather than an unrelated JSON document
    /// that happens to deserialize into an all-optional struct.
    pub fn is_populated(&self) -> bool {
        self.error_code.is_some()
            || self.error_description.is_some()
            || self.error_detail.is_some()
            || self.message_type.is_some()
    }

    pub fn into_error_response(
        self,
        status_code: u16,
        typed: Option<common_utils::events::TypedConnectorResponse>,
    ) -> ErrorResponse {
        ErrorResponse {
            status_code,
            code: self
                .error_code
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_else(|| consts::NO_ERROR_CODE.to_string()),
            message: self
                .error_description
                .clone()
                .unwrap_or_else(|| consts::NO_ERROR_MESSAGE.to_string()),
            reason: self.error_detail.clone().or(self.error_description.clone()),
            // Any non-2xx means the authentication cannot proceed — a 502/503 from the 3DS2 API
            // is no more resumable than a 400 — so mark the attempt failed rather than leaving a
            // non-terminal status that would let the XML auth follow unauthenticated.
            attempt_status: (!(200..300).contains(&status_code))
                .then_some(FlowStatus::Payment(AttemptStatus::AuthenticationFailed)),
            connector_transaction_id: self.three_dsserver_trans_id.clone(),
            network_decline_code: None,
            network_advice_code: None,
            network_error_message: None,
            typed_connector_response: typed,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        }
    }
}

// =============================================================================
// TESTS
// =============================================================================

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[allow(clippy::expect_used)]
mod tests {
    use domain_types::payment_method_data::DefaultPCIHolder;

    use super::*;

    fn card(network: CardNetwork, number: &str) -> Card<DefaultPCIHolder> {
        Card {
            card_number: domain_types::payment_method_data::RawCardNumber::<DefaultPCIHolder>(
                cards::CardNumber::from_str(number).expect("valid test PAN"),
            ),
            card_exp_month: Secret::new("12".to_string()),
            card_exp_year: Secret::new("30".to_string()),
            card_cvc: Secret::new("123".to_string()),
            card_issuer: None,
            card_network: Some(network),
            card_type: None,
            card_issuing_country: None,
            bank_code: None,
            nick_name: None,
            card_holder_name: None,
            co_badged_card_data: None,
        }
    }

    /// The single most load-bearing invariant in this connector: one payment sends **both**
    /// spellings of Mastercard, `MASTERCARD` on the 3DS2 JSON leg and `MC` on the XML auth leg.
    /// If someone ever "simplifies" the two mappers into one, this test fails loudly instead of
    /// the connector failing quietly at the gateway.
    #[test]
    fn the_two_scheme_mappers_disagree_on_mastercard() {
        let mastercard = card(CardNetwork::Mastercard, "5571596304025153");

        let xml = map_card_type(&mastercard).expect("xml scheme");
        let json = map_3ds2_scheme(&mastercard).expect("3ds2 scheme");

        assert_eq!(xml, "MC", "the XML API's <type> for Mastercard is MC");
        assert_eq!(
            json, "MASTERCARD",
            "the 3DS2 JSON API's scheme for Mastercard is MASTERCARD"
        );
        assert_ne!(
            xml, json,
            "the XML and 3DS2 card-scheme mappers must stay separate: they disagree on Mastercard"
        );
    }

    #[test]
    fn the_two_scheme_mappers_agree_on_visa() {
        let visa = card(CardNetwork::Visa, "4222000009719489");
        assert_eq!(
            map_card_type(&visa).expect("xml scheme"),
            map_3ds2_scheme(&visa).expect("3ds2 scheme"),
        );
    }

    #[test]
    fn base64_decoding_accepts_every_alphabet_gp_emits() {
        // base64url, unpadded — how GP encodes `threeDSMethodData`.
        let url_safe =
            consts::BASE64_ENGINE_URL_SAFE_NO_PAD.encode(r#"{"threeDSServerTransID":"abc-123"}"#);
        // standard, padded — how an ACS typically encodes `cres`.
        let standard = consts::BASE64_ENGINE.encode(r#"{"threeDSServerTransID":"abc-123"}"#);

        assert_eq!(
            server_trans_id_from_encoded(&url_safe).as_deref(),
            Some("abc-123")
        );
        assert_eq!(
            server_trans_id_from_encoded(&standard).as_deref(),
            Some("abc-123")
        );
    }

    #[test]
    fn method_completion_is_unavailable_only_for_the_synthesised_no_ddc_form() {
        let encoded = encode_synthetic_method_data(SERVER_TRANS_ID, "https://example.com/complete");

        let ddc = serde_json::json!({ FIELD_THREE_DS_METHOD_DATA: encoded.clone() });
        let no_ddc = serde_json::json!({
            FIELD_THREE_DS_METHOD_DATA: encoded,
            FIELD_THREE_DS_METHOD_COMPLETION: "UNAVAILABLE",
        });

        assert_eq!(
            read_method_return(Some(&ddc))
                .expect("ddc")
                .method_url_completion,
            Gp3ds2MethodUrlCompletion::Yes
        );
        assert_eq!(
            read_method_return(Some(&no_ddc))
                .expect("no ddc")
                .method_url_completion,
            Gp3ds2MethodUrlCompletion::Unavailable
        );
    }

    // ── shared fixtures ──────────────────────────────────────────────────────────────────────
    //
    // Nothing here is a real credential. `SHARED_SECRET` is the literal string "password", whose
    // SHA-1 is a published test vector, and the merchant/order values are obvious placeholders.
    const SHARED_SECRET: &str = "password";
    /// The published SHA-1 of the ASCII string "password" — an independent oracle, not a value
    /// copied out of this connector's own output.
    const SHA1_OF_PASSWORD: &str = "5baa61e4c9b93f3f0682250b6cf8331b7ee68fd8";
    /// A syntactically valid 3DS Server transaction id. EMVCo defines the field as a UUID and both
    /// browser-return paths now enforce that, so the fixtures have to look like the real thing.
    const SERVER_TRANS_ID: &str = "6d8b0a1e-6f5f-4d67-9d1e-2f0b6a1c9e33";

    /// The digest the RealEx spec describes, computed from the **joined wire string** rather than
    /// from a field array.
    ///
    /// This is the whole point of the digest tests: the production code builds the stage-1 input
    /// by joining a `&[&str]`, so a refactor that "tidies up" by dropping empty entries would keep
    /// producing a plausible hash. Spelling the dotted string out here — separators and all — is an
    /// oracle that such a refactor cannot satisfy.
    fn expected_digest(stage1_input: &str) -> String {
        sha1_hex(&format!("{}.{SHARED_SECRET}", sha1_hex(stage1_input)))
    }

    fn authn(
        trans_status: Option<TransactionStatus>,
        eci: Option<&str>,
        cavv: Option<&str>,
    ) -> AuthenticationData {
        AuthenticationData {
            trans_status,
            eci: eci.map(str::to_string),
            cavv: cavv.map(|c| Secret::new(c.to_string())),
            ucaf_collection_indicator: None,
            threeds_server_transaction_id: None,
            message_version: None,
            ds_trans_id: None,
            acs_transaction_id: None,
            transaction_id: None,
            network_params: None,
            exemption_indicator: None,
            created_at: None,
            challenge_code: None,
            challenge_cancel: None,
            challenge_code_reason: None,
            message_extension: None,
            authentication_type: None,
            acs_signed_content: None,
            acs_reference_number: None,
            directory_server_id: None,
            scheme_id: None,
            authentication_stage: None,
        }
    }

    #[test]
    fn every_positional_slot_of_the_request_digest_is_load_bearing() {
        // `auth`: timestamp.merchantid.orderid.amount.currency.cardnumber — all six filled.
        assert_eq!(
            build_auth_request_hash(
                "20260101120000",
                "merchant-under-test",
                "order-1",
                "1001",
                "EUR",
                "4263970000005262",
                SHARED_SECRET,
            )
            .peek(),
            &expected_digest(
                "20260101120000.merchant-under-test.order-1.1001.EUR.4263970000005262"
            )
        );

        // `settle`: an amount but no currency attribute, and never a card number. The two trailing
        // separators must still be emitted for the empty slots.
        let settle = build_reference_request_hash(
            "20260101120000",
            "merchant-under-test",
            "order-1",
            Some("599"),
            None,
            SHARED_SECRET,
        );
        assert_eq!(
            settle.peek(),
            &expected_digest("20260101120000.merchant-under-test.order-1.599..")
        );

        // `void` / `query`: no amount and no currency — four empty-slot separators.
        let void = build_reference_request_hash(
            "20260101120000",
            "merchant-under-test",
            "order-1",
            None,
            None,
            SHARED_SECRET,
        );
        assert_eq!(
            void.peek(),
            &expected_digest("20260101120000.merchant-under-test.order-1...")
        );

        // `rebate`: the only reference request whose currency slot is filled.
        let rebate = build_reference_request_hash(
            "20260101120000",
            "merchant-under-test",
            "order-1",
            Some("599"),
            Some("EUR"),
            SHARED_SECRET,
        );
        assert_eq!(
            rebate.peek(),
            &expected_digest("20260101120000.merchant-under-test.order-1.599.EUR.")
        );

        // Same inputs, three different blueprints: collapsing any two of them is a `505`.
        assert_ne!(settle.peek(), void.peek());
        assert_ne!(settle.peek(), rebate.peek());
        assert_ne!(void.peek(), rebate.peek());
    }

    #[test]
    fn the_rebate_password_hash_is_a_single_sha1_not_the_two_stage_digest() {
        // `<refundhash>` is SHA1(rebate password) — one stage, unsalted, no shared secret. Deriving
        // it the way every other hash on this connector is derived returns `505 The refund password
        // you entered was incorrect.`
        assert_eq!(
            build_refund_password_hash(SHARED_SECRET).peek(),
            SHA1_OF_PASSWORD
        );
        assert_ne!(
            build_refund_password_hash(SHARED_SECRET).peek(),
            &realex_digest(&[SHARED_SECRET], SHARED_SECRET)
        );
    }

    #[test]
    fn the_response_hash_is_verified_skipped_or_mismatched_and_never_assumed() {
        // Built from a JSON document rather than a struct literal so the test also exercises the
        // deserialization the wire actually goes through.
        let document = |sha1hash: Option<&str>| -> GlobalpaymentsRealexPaymentsResponse {
            let mut value = serde_json::json!({
                "@timestamp": "20260101120000",
                "merchantid": "merchant-under-test",
                "orderid": "order-1",
                "result": "00",
                "message": "[ test system ] AUTHORISED",
                "pasref": "1234567890",
                "authcode": "123456",
            });
            if let (Some(hash), Some(object)) = (sha1hash, value.as_object_mut()) {
                object.insert(
                    "sha1hash".to_string(),
                    serde_json::Value::String(hash.to_string()),
                );
            }
            serde_json::from_value(value).expect("response document")
        };

        // The documented response blueprint: timestamp.merchantid.orderid.result.message.pasref.authcode
        let correct = expected_digest(
            "20260101120000.merchant-under-test.order-1.00.[ test system ] AUTHORISED.1234567890.123456",
        );
        assert_eq!(build_response_hash(&document(None), SHARED_SECRET), correct);

        assert_eq!(
            verify_response_hash(&document(Some(&correct)), SHARED_SECRET),
            HashVerification::Verified
        );
        // Case-insensitive: the gateway has been observed emitting either case.
        assert_eq!(
            verify_response_hash(&document(Some(&correct.to_uppercase())), SHARED_SECRET),
            HashVerification::Verified
        );
        assert_eq!(
            verify_response_hash(&document(Some("deadbeef")), SHARED_SECRET),
            HashVerification::Mismatch
        );
        // The small 5xx error documents carry no <sha1hash> at all.
        assert_eq!(
            verify_response_hash(&document(None), SHARED_SECRET),
            HashVerification::Skipped
        );
    }

    #[test]
    fn timestamps_keep_the_exact_shape_that_is_hashed_into_the_digest() {
        // Both timestamps are hashed into their respective digests, not merely sent, so their
        // rendering is load-bearing: a stray separator or a 12-hour clock means every request is
        // rejected for a hash mismatch. The clock now comes from the shared `date_time` helper
        // (connector clippy.toml forbids reading it directly), so pin the two shapes here — this
        // fails if that helper's format ever drifts from what this gateway expects.
        let xml = current_timestamp().expect("xml timestamp");
        assert_eq!(xml.len(), 14, "XML timestamp must be YYYYMMDDHHMMSS: {xml}");
        assert!(
            xml.chars().all(|c| c.is_ascii_digit()),
            "XML timestamp must be digits only, no separators: {xml}"
        );

        let json = current_3ds2_timestamp().expect("3ds2 timestamp");
        // yyyy-MM-ddTHH:mm:ss.SSSSSS — no trailing `Z` and no offset (see the fn docs).
        assert_eq!(json.len(), 26, "3DS2 timestamp must be 26 chars: {json}");
        assert!(
            !json.ends_with('Z') && !json.contains('+'),
            "3DS2 timestamp must carry no zone designator: {json}"
        );
        let (date, time) = json.split_once('T').expect("T separator");
        assert_eq!(date.len(), 10, "date part must be yyyy-MM-dd: {json}");
        assert_eq!(
            time.split_once('.').map(|(_, frac)| frac.len()),
            Some(6),
            "3DS2 timestamp must carry exactly 6 fractional digits: {json}"
        );
    }

    #[test]
    fn amount_element_currency_matches_the_digest_input_byte_for_byte() {
        use common_enums::Currency;

        // The `<amount>` element carries the Currency enum while the SHA-1 digest is fed
        // `currency.to_string()`. Those are two different code paths (serde's `rename_all` vs
        // strum's `serialize_all`) and the connector is only correct while they agree, so pin it:
        // if either attribute is ever changed, this fails instead of the gateway rejecting every
        // request with a hash mismatch.
        for currency in [Currency::EUR, Currency::USD, Currency::GBP, Currency::JPY] {
            let element = GlobalpaymentsRealexAmount {
                currency,
                value: format_amount(MinorUnit::new(1001), currency).expect("amount"),
            };
            let xml = quick_xml::se::to_string_with_root("amount", &element).expect("serialise");
            assert_eq!(
                xml,
                format!(
                    "<amount currency=\"{}\">{}</amount>",
                    currency,
                    format_amount(MinorUnit::new(1001), currency).expect("amount")
                ),
                "serde and Display disagree for {currency}"
            );
        }
    }

    #[test]
    fn format_amount_applies_the_jpy_rule_documented_but_never_verified_live() {
        use common_enums::Currency;

        // KNOWN-UNVERIFIED: the x100 rule for JPY comes from the vendor documentation
        // (tech spec 5.4) and could not be exercised against the sandbox account. This test pins
        // the implemented behaviour so a change is deliberate; it is NOT live-verified evidence
        // that the gateway wants it.
        assert_eq!(
            format_amount(MinorUnit::new(1000), Currency::JPY).expect("jpy"),
            "100000"
        );

        // Every other currency, zero-exponent ones included, is passed through untouched.
        assert_eq!(
            format_amount(MinorUnit::new(1001), Currency::EUR).expect("eur"),
            "1001"
        );
        assert_eq!(
            format_amount(MinorUnit::new(1000), Currency::KRW).expect("krw"),
            "1000"
        );

        // The gateway answers `508 Zero, negative or insufficient amount specified`, so these are
        // refused before the request is built.
        assert!(format_amount(MinorUnit::new(0), Currency::EUR).is_err());
        assert!(format_amount(MinorUnit::new(-1), Currency::EUR).is_err());
        // The JPY multiply is checked, not wrapping.
        assert!(format_amount(MinorUnit::new(i64::MAX), Currency::JPY).is_err());
    }

    #[test]
    fn sanitize_order_id_rewrites_illegal_characters_and_caps_the_length() {
        // `[a-zA-Z0-9_-]` survives; everything else becomes `-`.
        assert_eq!(
            sanitize_order_id("pay_ABC-123").expect("already legal"),
            "pay_ABC-123"
        );
        assert_eq!(
            sanitize_order_id("pay/abc def.ghi").expect("rewritten"),
            "pay-abc-def-ghi"
        );

        // The cap is a truncation at ORDER_ID_MAX_LEN, applied at the boundary.
        let at_cap = "a".repeat(ORDER_ID_MAX_LEN);
        assert_eq!(
            sanitize_order_id(&at_cap).expect("at cap").len(),
            ORDER_ID_MAX_LEN
        );
        let over_cap = "b".repeat(ORDER_ID_MAX_LEN + 1);
        assert_eq!(
            sanitize_order_id(&over_cap).expect("over cap"),
            "b".repeat(ORDER_ID_MAX_LEN)
        );

        // Only a genuinely empty reference is rejected: every character maps to something, so an
        // all-illegal reference becomes all dashes and is accepted rather than erroring.
        assert_eq!(sanitize_order_id("!!!").expect("all illegal"), "---");
        assert!(sanitize_order_id("").is_err());
    }

    #[test]
    fn the_payment_status_maps_are_settlement_aware_and_never_optimistic() {
        use GlobalpaymentsRealexAutoSettleFlag::{AutoSettle, DelayedSettle};

        // The autosettle flag is what separates an authorization from a capture: the gateway says
        // `00 AUTHORISED` either way.
        assert_eq!(
            map_attempt_status(RESULT_SUCCESS, AutoSettle),
            AttemptStatus::Charged
        );
        assert_eq!(
            map_attempt_status(RESULT_SUCCESS, DelayedSettle),
            AttemptStatus::Authorized
        );
        // A decline is a failure under either flag — never "authorized, we'll settle later".
        for flag in [AutoSettle, DelayedSettle] {
            assert_eq!(map_attempt_status("101", flag), AttemptStatus::Failure);
            assert_eq!(map_attempt_status("505", flag), AttemptStatus::Failure);
        }

        // settle / void have their own failure states so a failed capture is not read as a failed
        // payment.
        assert_eq!(
            map_capture_attempt_status(RESULT_SUCCESS),
            AttemptStatus::Charged
        );
        assert_eq!(
            map_capture_attempt_status("512"),
            AttemptStatus::CaptureFailed
        );
        assert_eq!(
            map_void_attempt_status(RESULT_SUCCESS),
            AttemptStatus::Voided
        );
        assert_eq!(map_void_attempt_status("508"), AttemptStatus::VoidFailed);
    }

    #[test]
    fn the_rsync_decision_table_never_guesses() {
        use GlobalpaymentsRealexRSyncOutcome as Outcome;
        let refund_id = "17883871686509730";

        // Rule 1 — the ONLY route to Success: a leg exists and its own pasref is our refund's.
        assert!(matches!(
            map_rsync_outcome(RESULT_SUCCESS, Some(refund_id), refund_id),
            Outcome::Refunded
        ));
        // ... and it survives the whitespace a caller may carry.
        assert!(matches!(
            map_rsync_outcome(RESULT_SUCCESS, Some("  17883871686509730 "), refund_id),
            Outcome::Refunded
        ));

        // Rule 3 — the trap the identity check exists for: a leg from a *different* rebate on the
        // same payment must never be credited to this refund.
        assert!(matches!(
            map_rsync_outcome(RESULT_SUCCESS, Some("9999999999999999"), refund_id),
            Outcome::Indeterminate(_)
        ));
        // Rule 2 — a leg exists but we hold no reference to attribute it with.
        assert!(matches!(
            map_rsync_outcome(RESULT_SUCCESS, Some(refund_id), "   "),
            Outcome::Indeterminate(_)
        ));
        // Rule 1 needs a pasref, not merely a `00`.
        assert!(matches!(
            map_rsync_outcome(RESULT_SUCCESS, None, refund_id),
            Outcome::Indeterminate(_)
        ));

        // Rule 4 — the ONLY route to Failure: no leg, and we never held a reference either.
        assert!(matches!(
            map_rsync_outcome(RESULT_ORIGINAL_TRANSACTION_NOT_FOUND, None, ""),
            Outcome::NotRefunded
        ));
        // Rule 5 — contradictory: we hold a gateway-minted pasref yet it reports no leg. Almost
        // always a wrong <orderid>; flipping a successful refund to Failure on that is inventing a
        // terminal state.
        assert!(matches!(
            map_rsync_outcome(RESULT_ORIGINAL_TRANSACTION_NOT_FOUND, None, refund_id),
            Outcome::Indeterminate(_)
        ));

        // Rules 6 and 7 — integration and configuration faults are not refund outcomes.
        for fault in ["502", "503", "505", "506", "101"] {
            assert!(
                matches!(
                    map_rsync_outcome(fault, Some(refund_id), refund_id),
                    Outcome::Indeterminate(_)
                ),
                "{fault} must not be mapped onto a refund state"
            );
        }
    }

    #[test]
    fn a_three_ds_authorize_needs_a_liability_shifting_result() {
        // Y — authenticated, and A — the issuer's proof of attempted authentication. Both shift
        // liability, so both proceed.
        assert!(ensure_liability_shift(
            AuthenticationType::ThreeDs,
            Some(&authn(
                Some(TransactionStatus::Success),
                Some("05"),
                Some("cavv")
            )),
        )
        .is_ok());
        assert!(ensure_liability_shift(
            AuthenticationType::ThreeDs,
            Some(&authn(
                Some(TransactionStatus::NotVerified),
                Some("06"),
                None
            )),
        )
        .is_ok());

        // Everything else must be refused. `Failure` is the failed challenge that started this:
        // before the guard, it authorized as a plain non-3DS payment because `build_mpi` simply
        // returns None and an absent <mpi> is not an error to the gateway.
        for status in [
            TransactionStatus::Failure,
            TransactionStatus::VerificationNotPerformed,
            TransactionStatus::Rejected,
            TransactionStatus::ChallengeRequired,
        ] {
            assert!(
                ensure_liability_shift(
                    AuthenticationType::ThreeDs,
                    Some(&authn(Some(status.clone()), Some("07"), Some("cavv"))),
                )
                .is_err(),
                "{status:?} carries no liability shift and must not reach the gateway"
            );
        }

        // No result at all, and a result with no transStatus.
        assert!(ensure_liability_shift(AuthenticationType::ThreeDs, None).is_err());
        assert!(ensure_liability_shift(
            AuthenticationType::ThreeDs,
            Some(&authn(None, Some("05"), Some("cavv"))),
        )
        .is_err());
        // A liability-shifting status with neither cryptogram nor ECI is not something the schemes
        // accept, and `build_mpi` would drop the element entirely rather than send half of one.
        assert!(ensure_liability_shift(
            AuthenticationType::ThreeDs,
            Some(&authn(Some(TransactionStatus::Success), None, None)),
        )
        .is_err());

        // A no_three_ds payment never had an <mpi> and is untouched by any of this.
        assert!(ensure_liability_shift(AuthenticationType::NoThreeDs, None).is_ok());
    }

    #[test]
    fn a_query_lookup_fault_does_not_fail_the_payment() {
        // 508 is what a caller that dropped connector_feature_data gets: the order id fell back to
        // the request reference and the gateway has never heard of it. The payment is fine.
        for fault in ["502", "503", "505", "506", "508"] {
            assert_eq!(
                map_psync_attempt_status(fault, Some(1), false),
                AttemptStatus::Unresolved,
                "{fault} must not be reported as a failed payment"
            );
        }

        // A real decline still fails, and the happy paths are untouched.
        assert_eq!(
            map_psync_attempt_status("101", None, false),
            AttemptStatus::Failure
        );
        assert_eq!(
            map_psync_attempt_status(RESULT_SUCCESS, Some(42), false),
            AttemptStatus::Charged
        );
        assert_eq!(
            map_psync_attempt_status(RESULT_SUCCESS, Some(-1), false),
            AttemptStatus::Authorized
        );
        assert_eq!(
            map_psync_attempt_status(RESULT_SUCCESS, Some(42), true),
            AttemptStatus::Voided
        );
    }

    #[test]
    fn the_pasref_ladder_prefers_the_authorization_over_the_transaction_id() {
        let metadata = GlobalpaymentsRealexPaymentMetadata {
            orderid: "order-1".to_string(),
            authcode: Some("123456".to_string()),
            void_pasref: None,
            auth_pasref: Some("auth-pasref".to_string()),
        };

        // The whole point of the field: the settle-minted id must lose.
        assert_eq!(
            resolve_reference_pasref(Some(&metadata), Some("settle-pasref"), REQUEST_TYPE_REBATE)
                .expect("metadata wins"),
            "auth-pasref"
        );

        // Metadata written before `auth_pasref` existed, and auto-captured payments: fall back.
        let old_shape = GlobalpaymentsRealexPaymentMetadata {
            auth_pasref: None,
            ..metadata.clone()
        };
        assert_eq!(
            resolve_reference_pasref(Some(&old_shape), Some(" auth-pasref "), REQUEST_TYPE_VOID)
                .expect("fallback"),
            "auth-pasref"
        );
        assert_eq!(
            resolve_reference_pasref(None, Some("auth-pasref"), REQUEST_TYPE_VOID)
                .expect("no metadata at all"),
            "auth-pasref"
        );

        // Neither source yields anything: an actionable error, not a request that would 508.
        assert!(
            resolve_reference_pasref(Some(&old_shape), Some("   "), REQUEST_TYPE_REBATE).is_err()
        );
        assert!(resolve_reference_pasref(None, None, REQUEST_TYPE_REBATE).is_err());
    }

    #[test]
    fn a_minted_order_id_leaves_room_for_the_rebate_prefix() {
        // The trap: `<orderid>` accepts 50 characters, but a refund is only ever readable back
        // under `_rebate_<orderid>`, which must also fit in 50. A 43-50 character reference used to
        // authorize, capture and refund perfectly and then fail every RSync — at the far end of the
        // flow, long after the id could have been chosen differently.
        let long_reference = "r".repeat(ORDER_ID_MAX_LEN);
        let minted = mint_order_id(&long_reference).expect("minted");
        assert_eq!(minted.len(), MINTED_ORDER_ID_MAX_LEN);
        assert!(
            REBATE_LEG_ORDER_ID_PREFIX.len() + minted.len() <= ORDER_ID_MAX_LEN,
            "a minted order id must still address its own rebate leg"
        );
        // The RSync guard is the same number, by construction rather than by coincidence.
        assert_eq!(MINTED_ORDER_ID_MAX_LEN, RSYNC_ORIGINAL_ORDER_ID_MAX_LEN);

        // Ids that arrive from stored metadata are still round-tripped at full length: truncating
        // one the gateway has already accepted would break every follow-up on that payment.
        assert_eq!(
            sanitize_order_id(&long_reference)
                .expect("round-tripped")
                .len(),
            ORDER_ID_MAX_LEN
        );

        // Minting is otherwise just sanitizing.
        assert_eq!(mint_order_id("pay_ABC-123").expect("short"), "pay_ABC-123");
        assert!(mint_order_id("").is_err());
    }

    #[test]
    fn both_browser_returns_check_the_transaction_id_shape() {
        // The challenge return validates because its id reaches a URL. The method return has no
        // injection path — its id travels in the AReq body and digest — but a value that is not a
        // 3DS Server transaction id cannot identify an authentication either way.
        let bad = serde_json::json!({
            FIELD_THREE_DS_METHOD_DATA:
                encode_synthetic_method_data("../../protocol-versions", "https://example.com/x"),
        });
        assert!(read_method_return(Some(&bad)).is_err());

        let good = serde_json::json!({
            FIELD_THREE_DS_METHOD_DATA:
                encode_synthetic_method_data(SERVER_TRANS_ID, "https://example.com/x"),
        });
        assert_eq!(
            read_method_return(Some(&good))
                .expect("good")
                .server_trans_id,
            SERVER_TRANS_ID
        );
    }

    #[test]
    fn a_rejected_rebate_request_is_not_a_refused_refund() {
        assert_eq!(map_refund_status(RESULT_SUCCESS), RefundStatus::Success);

        // The gateway refused to act on the request: a bad digest, the wrong rebate password, a
        // malformed element, an unknown transaction. `Failure` is terminal, so recording one here
        // turns a fixable misconfiguration — `505 The refund password you entered was incorrect.`
        // is simply the wrong `api_secret` — into a refund nobody can retry.
        for fault in ["502", "503", "505", "506", "508"] {
            assert_eq!(
                map_refund_status(fault),
                RefundStatus::ManualReview,
                "{fault} is a rejected request, not a refused refund"
            );
        }

        // These are the gateway's actual answer about this refund, and they are terminal.
        assert_eq!(map_refund_status("512"), RefundStatus::Failure); // already rebated / over ceiling
        assert_eq!(map_refund_status("101"), RefundStatus::Failure);

        // A tampered document is handled one level up, in the response transformer, and lands on
        // ManualReview for the same reason: the money almost certainly moved.
        assert_ne!(RefundStatus::ManualReview, RefundStatus::Failure);
    }

    #[test]
    fn a_browser_supplied_server_trans_id_must_be_uuid_shaped() {
        // The happy path: exactly what an ACS returns.
        assert!(validate_server_trans_id(SERVER_TRANS_ID).is_ok());

        // Everything that would rewrite the results URL or its digest-covered query.
        for hostile in [
            "../../3ds2/protocol-versions",
            "6d8b0a1e-6f5f-4d67-9d1e-2f0b6a1c9e33?merchant_id=someone-else",
            "6d8b0a1e-6f5f-4d67-9d1e-2f0b6a1c9e33#frag",
            "6d8b0a1e-6f5f-4d67-9d1e-2f0b6a1c9e33&request_timestamp=0",
            "6d8b0a1e/6f5f/4d67/9d1e/2f0b6a1c9e33",
            "",
            "not-a-uuid",
            // Right length, wrong alphabet: `z` is not a hex digit.
            "zd8b0a1e-6f5f-4d67-9d1e-2f0b6a1c9e33",
        ] {
            assert!(
                validate_server_trans_id(hostile).is_err(),
                "expected {hostile:?} to be refused"
            );
        }
    }

    #[test]
    fn a_challenge_return_is_refused_by_the_device_profiling_leg() {
        // A `cres` payload reaching `Authenticate` means the params/no-params discriminator
        // misrouted the browser return — most often because the merchant's
        // continue_redirection_url already carries a query string.
        let challenge_return = serde_json::json!({ FIELD_CRES: "irrelevant" });
        assert!(read_method_return(Some(&challenge_return)).is_err());

        // A genuine device-profiling return still works.
        let ddc = serde_json::json!({
            FIELD_THREE_DS_METHOD_DATA:
                encode_synthetic_method_data(SERVER_TRANS_ID, "https://example.com/complete"),
        });
        assert!(read_method_return(Some(&ddc)).is_ok());
    }

    #[test]
    fn the_method_notification_url_carries_the_discriminating_query_marker() {
        let url = url::Url::parse("https://example.com/redirect/complete").expect("url");
        assert_eq!(
            method_notification_url(&url),
            "https://example.com/redirect/complete?gp3ds=method"
        );

        let with_query = url::Url::parse("https://example.com/redirect/complete?a=b").expect("url");
        assert_eq!(
            method_notification_url(&with_query),
            "https://example.com/redirect/complete?a=b&gp3ds=method"
        );
    }

    #[test]
    fn attempted_but_not_successful_is_a_success() {
        assert!(Gp3ds2Status::AuthenticationAttemptedButNotSuccessful.is_authorisable());
        assert!(Gp3ds2Status::AuthenticationSuccessful.is_authorisable());
        for rejected in [
            Gp3ds2Status::AuthenticationFailed,
            Gp3ds2Status::AuthenticationIssuerRejected,
            Gp3ds2Status::AuthenticationCouldNotBePerformed,
            Gp3ds2Status::Unknown,
        ] {
            assert!(
                !rejected.is_authorisable(),
                "{rejected:?} must not authorise"
            );
        }
    }

    #[test]
    fn an_unknown_status_deserialises_instead_of_failing_the_whole_response() {
        let response: Gp3ds2AuthenticationResponse =
            serde_json::from_str(r#"{"server_trans_id":"sid","status":"SOME_FUTURE_STATUS"}"#)
                .expect("tolerant deserialization");
        assert_eq!(response.status(), Gp3ds2Status::Unknown);
        assert!(!response.status().is_authorisable());
    }
}
