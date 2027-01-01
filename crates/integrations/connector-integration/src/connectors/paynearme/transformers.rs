//! PayNearMe API v3.0 transformers.
//!
//! PayNearMe is an RPC-over-JSON gateway: every operation is a `POST` to
//! `{base_url}/{operation}` with `Content-Type: application/json`. There is no
//! `Authorization` header — each request carries a per-request HMAC-SHA256
//! `signature` field computed over the alphabetically sorted, `key + value`
//! concatenation of the body it is about to be sent with (see
//! [`paynearme_signature`]).
//!
//! Scope of this module: Card — one-time payments, storing a card for later
//! merchant-initiated use, and charging the stored card.
//! * `CreateOrder` -> `POST /create_order` (a standing order for
//!   `setup_future_usage = OffSession`, see [`PaynearmeOrderSettings`])
//! * `Authorize`   -> `POST /create_payment_method` with `send_payment=true`
//!   (tokenises the card and charges it in one round trip; for a
//!   customer-initiated mandate payment the stored card is also returned as the
//!   mandate reference, see [`stores_card_for_later`])
//! * `SetupMandate` -> `POST /create_payment_method` without `send_payment`
//!   (tokenises only; the token becomes the mandate reference, see
//!   [`PaynearmeMandateReference`])
//! * `RepeatPayment` -> `POST /make_payment` (charges the stored token against the
//!   standing order, both read from `connector_mandate_id`)
//! * `PSync`       -> `POST /find_payment`
//! * `Void`        -> `POST /cancel_payment`
//! * `Refund`      -> `POST /refund_payment`
//! * `RSync`       -> `POST /find_payment` (reads the nested `refund` object)
//!
//! `Capture` has **no** counterpart in the PayNearMe API: card payments are
//! sale / auto-capture. The flow is wired as `not_implemented` in `paynearme.rs`
//! and must never be routed at `/make_payment`, which would charge a second time.
//!
//! 3-D Secure does not exist anywhere in the PayNearMe API surface, so a
//! `ThreeDs` authorize is rejected outright rather than silently downgraded.
//!
//! Apple Pay and Google Pay cannot be sent through this API in any form, so an
//! authorize with either wallet is rejected with `NotSupported` (see
//! [`apple_pay_not_supported`] and [`google_pay_not_supported`]).

use common_enums::{AttemptStatus, AuthenticationType, Currency, FutureUsage, RefundStatus};
use common_utils::{
    crypto::SignMessage,
    types::{FloatMajorUnit, StringMajorUnit},
};
use domain_types::{
    connector_flow::{
        Authorize, CreateOrder, PSync, RSync, Refund, RepeatPayment, SetupMandate, Void,
    },
    connector_types::{
        MandateReference, MandateReferenceId, PaymentCreateOrderData, PaymentCreateOrderResponse,
        PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData, PaymentsResponseData,
        PaymentsSyncData, RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData,
        RepeatPaymentData, ResponseId, SetupMandateRequestData,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::{
        ApplePayPaymentData, ApplePayWalletData, Card, GooglePayWalletData, GpayTokenizationData,
        PaymentMethodData, PaymentMethodDataTypes, WalletData,
    },
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use hyperswitch_masking::{PeekInterface, Secret};
use serde::{Deserialize, Deserializer, Serialize};

use crate::connectors::paynearme::PaynearmeRouterData;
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

/// `order_type` for a one-time payment of a known amount (`any` | `exact` | `up-to`).
pub(super) const ORDER_TYPE_EXACT: &str = "exact";
/// `order_type` for a standing order that holds a stored card: later
/// merchant-initiated charges need not equal the order amount. This is the value
/// PayNearMe's own standing-order recipe pairs with `order_is_standing="true"`.
const ORDER_TYPE_ANY: &str = "any";
/// A one-time order: paid once, then done.
pub(super) const ORDER_IS_STANDING_FALSE: &str = "false";
/// "If the order can be repeatedly paid for, enter `true`" — required for an order
/// a stored card will be charged against more than once.
const ORDER_IS_STANDING_TRUE: &str = "true";
/// Tokenise **and** charge in the same `/create_payment_method` call.
const SEND_PAYMENT_TRUE: &str = "true";
/// `/make_payment` `recurring`: "Pass `true` to make the payment recurring." Sent on
/// every RepeatPayment, which by definition charges a stored credential.
pub(super) const RECURRING_TRUE: &str = "true";
/// Keep `payments[]` down to the single entry this Authorize just created.
const LAST_PMT_ONLY_TRUE: &str = "true";
/// `/create_order` returns only the identifiers we need when this is set.
const RETURN_MINIMAL_INFO_TRUE: &str = "true";

// =============================================================================
// STORED CREDENTIALS — shared by Authorize (off-session), SetupMandate, RepeatPayment
// =============================================================================

/// Whether an Authorize stores the card for later merchant-initiated charges.
///
/// Exactly when the payment is a customer-initiated mandate payment:
/// `setup_future_usage == OffSession` together with `customer_acceptance` or
/// `setup_mandate_details`. That is the gate Hyperswitch uses to persist the
/// returned connector mandate (`is_connector_mandate` / `is_legacy_mandate` in
/// `router/src/core/payments/operations/payment_response.rs`); an off-session
/// payment without either is saved with no connector mandate even when one comes
/// back. Such a payment is therefore charged here as a plain one-off: no
/// `customer.id` requirement, no stored-card lookup and no mandate reference.
fn stores_card_for_later<T: PaymentMethodDataTypes>(request: &PaymentsAuthorizeData<T>) -> bool {
    request.is_customer_initiated_mandate_payment()
}

// =============================================================================
// CREATE ORDER — `POST /create_order`
// =============================================================================

/// The three `/create_order` fields that decide whether an order can be paid
/// again and whose it is. PayNearMe fixes them when the order is created:
/// `/create_payment_method` and `/make_payment` have no field to change them
/// (<https://apidocs.paynearme.com/devdocs/reference/post_create-order>).
#[derive(Debug)]
pub struct PaynearmeOrderSettings {
    pub(super) order_type: &'static str,
    pub(super) order_is_standing: &'static str,
    pub(super) site_customer_identifier: Secret<String>,
}

impl PaynearmeOrderSettings {
    /// Chooses the order from the payment it is created for.
    ///
    /// * `setup_future_usage = OffSession`: the payment stores the card for
    ///   merchant-initiated charges (a customer-initiated Authorize, or a SetupMandate),
    ///   and each of those charges pays this same order again. So the order is
    ///   standing ("If the order can be repeatedly paid for, enter `true`"), with
    ///   `order_type="any"` because those charges need not equal the order amount.
    ///   The stored card is linked to the order's customer, and the Authorize /
    ///   SetupMandate response is checked against `customer.id`, so `customer.id`
    ///   is required. A per-order fallback would mint a fresh PayNearMe customer
    ///   and orphan the card.
    /// * `OnSession` or unset: a one-time `exact` order that is paid once.
    ///   `site_customer_identifier` is required and is a client-created unique
    ///   string, so without a `customer.id` it falls back to the attempt reference.
    ///
    /// An empty `customer.id` counts as absent: it cannot identify a customer.
    pub(super) fn new(
        setup_future_usage: Option<FutureUsage>,
        customer_id: Option<&str>,
        connector_request_reference_id: &str,
    ) -> Result<Self, error_stack::Report<IntegrationError>> {
        let customer_id = customer_id.filter(|customer_id| !customer_id.is_empty());
        match setup_future_usage {
            Some(FutureUsage::OffSession) => {
                let site_customer_identifier = customer_id.ok_or_else(|| {
                    error_stack::report!(IntegrationError::MissingRequiredField {
                        field_name: "customer.id",
                        context: IntegrationErrorContext {
                            suggested_action: Some(
                                "Send customer.id on CreateOrder when setup_future_usage is \
                                 OFF_SESSION, with the same value later sent as customer.id on \
                                 the Authorize or SetupRecurring that stores the card"
                                    .to_string(),
                            ),
                            doc_url: Some(
                                "https://apidocs.paynearme.com/devdocs/reference/post_create-order"
                                    .to_string(),
                            ),
                            additional_context: Some(
                                "setup_future_usage=OFF_SESSION creates a standing PayNearMe \
                                 order, and its site_customer_identifier owns the stored card"
                                    .to_string(),
                            ),
                        },
                    })
                })?;
                Ok(Self {
                    order_type: ORDER_TYPE_ANY,
                    order_is_standing: ORDER_IS_STANDING_TRUE,
                    site_customer_identifier: Secret::new(site_customer_identifier.to_string()),
                })
            }
            Some(FutureUsage::OnSession) | None => Ok(Self {
                order_type: ORDER_TYPE_EXACT,
                order_is_standing: ORDER_IS_STANDING_FALSE,
                site_customer_identifier: Secret::new(
                    customer_id
                        .unwrap_or(connector_request_reference_id)
                        .to_string(),
                ),
            }),
        }
    }
}

/// `/create_order` request. "With PayNearMe, an order is required any time money
/// moves or is scheduled to move", so this runs ahead of every Authorize, and a
/// caller runs it ahead of SetupMandate (passing the id on as `order_id`).
#[derive(Debug, Serialize)]
pub struct PaynearmeCreateOrderRequest {
    pub site_identifier: Secret<String>,
    pub timestamp: String,
    pub version: String,
    pub signature: Secret<String>,
    pub order_amount: StringMajorUnit,
    pub order_currency: Currency,
    /// The order's customer, see [`PaynearmeOrderSettings`].
    pub site_customer_identifier: Secret<String>,
    pub order_type: String,
    pub order_is_standing: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site_order_identifier: Option<String>,
    /// Returns only `pnm_order_identifier` / `pnm_customer_identifier`, which is
    /// all this flow consumes, and keeps the cash/slip payload out of the response.
    pub return_minimal_info: String,
}

impl PaynearmeCreateOrderRequest {
    /// Builds the body and signs exactly what will be serialised. `timestamp` is a
    /// parameter so the unit tests can pin the signature of a fixed body.
    pub(super) fn signed(
        auth: PaynearmeAuthType,
        timestamp: String,
        order_amount: StringMajorUnit,
        order_currency: Currency,
        settings: PaynearmeOrderSettings,
        site_order_identifier: String,
    ) -> Result<Self, error_stack::Report<IntegrationError>> {
        let mut request = Self {
            site_identifier: auth.site_identifier,
            timestamp,
            version: PAYNEARME_API_VERSION.to_string(),
            signature: Secret::new(String::new()),
            order_amount,
            order_currency,
            site_customer_identifier: settings.site_customer_identifier,
            order_type: settings.order_type.to_string(),
            order_is_standing: settings.order_is_standing.to_string(),
            site_order_identifier: Some(site_order_identifier),
            return_minimal_info: RETURN_MINIMAL_INFO_TRUE.to_string(),
        };
        request.signature = paynearme_signature(&auth.api_secret_key, &request)?;
        Ok(request)
    }
}

type CreateOrderRouterData =
    RouterDataV2<CreateOrder, PaymentFlowData, PaymentCreateOrderData, PaymentCreateOrderResponse>;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<PaynearmeRouterData<CreateOrderRouterData, T>> for PaynearmeCreateOrderRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(item: PaynearmeRouterData<CreateOrderRouterData, T>) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = PaynearmeAuthType::try_from(&router_data.connector_config)?;
        let common = &router_data.resource_common_data;

        let order_currency = require_usd(router_data.request.currency)?;
        let order_amount = item
            .connector
            .amount_converter
            .convert(&router_data.request.money)
            .change_context(IntegrationError::InvalidDataFormat {
                field_name: "amount",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "PayNearMe CreateOrder amount conversion failed.".to_string(),
                    ),
                    ..Default::default()
                },
            })?;

        // CreateOrder carries its `customer.id` on the request data: `PaymentFlowData`
        // has none on this flow. It is the same value the off-session Authorize and
        // SetupMandate later send as `customer.id` (their `PaymentFlowData.customer_id`)
        // and compare the order's customer against.
        let settings = PaynearmeOrderSettings::new(
            router_data.request.setup_future_usage,
            router_data
                .request
                .customer_id
                .as_ref()
                .map(|customer_id| customer_id.get_string_repr()),
            &common.connector_request_reference_id,
        )?;

        Self::signed(
            auth,
            current_timestamp(),
            order_amount,
            order_currency,
            settings,
            common.connector_request_reference_id.clone(),
        )
    }
}

// =============================================================================
// AUTHORIZE — `POST /create_payment_method` with `send_payment=true`
// =============================================================================

/// `/create_payment_method` request, card variant, charging in the same call.
#[derive(Debug, Serialize)]
pub struct PaynearmeAuthorizeRequest {
    pub site_identifier: Secret<String>,
    pub timestamp: String,
    pub version: String,
    pub signature: Secret<String>,
    /// The order created by the `CreateOrder` flow.
    pub pnm_order_identifier: String,
    #[serde(flatten)]
    pub card: PaynearmeCardPaymentMethod,
    pub send_payment: String,
    pub payment_amount: StringMajorUnit,
    pub payment_currency: Currency,
    pub site_channel: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site_payment_identifier: Option<String>,
    /// Response shaping only: keeps `payments[]` to the entry this call created.
    pub last_pmt_only: String,
}

type AuthorizeRouterData<T> =
    RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>;

/// The error for an Apple Pay Authorize, in either token form.
///
/// PayNearMe's server-to-server API cannot receive Apple Pay payment data:
/// * <https://apidocs.paynearme.com/devdocs/docs/payment-methods-matrix>: the
///   ApplePay row is marked unavailable under both "API - Create Payment Method"
///   and "API - Make Payment". Apple Pay exists only in PayNearMe-hosted UIs
///   (Embedded Client / Web-JS, Smart Links, Agent Interface), where PayNearMe
///   runs the Apple Pay session itself.
/// * <https://apidocs.paynearme.com/devdocs/reference/post_create-payment-method>:
///   `payment_method_type` is one of `card`, `ach`, `paypal` or `venmo`, and there
///   is no cryptogram, ECI, network-token (DPAN), token-requestor or wallet field.
/// * <https://apidocs.paynearme.com/devdocs/reference/post_make-payment>: only
///   charges an existing `payment_method_identifier`; no wallet field.
///
/// A decrypted token is not sent as a plain card either. That would drop the
/// cryptogram and ECI and present a device-token transaction as a keyed PAN.
///
/// The match is exhaustive, so a new Apple Pay payment-data variant has to be
/// decided here. Neither message carries any token data (DPAN, cryptogram, ECI
/// or the encrypted payload). The `apple_pay_*` values of
/// [`PaynearmeStoredMethodType`] only describe hosted-UI options in responses.
pub(super) fn apple_pay_not_supported(
    apple_pay: &ApplePayWalletData,
) -> error_stack::Report<IntegrationError> {
    const MATRIX_ROW: &str = "PayNearMe's payment-methods matrix marks ApplePay unavailable \
                              under both \"API - Create Payment Method\" and \"API - Make Payment\"";
    match &apple_pay.payment_data {
        ApplePayPaymentData::Decrypted(_) => wallet_not_supported(
            "Apple Pay (Hyperswitch-decrypted DPAN + cryptogram; the PayNearMe API has no \
             wallet or network-token fields)",
            MATRIX_ROW,
        ),
        ApplePayPaymentData::Encrypted(_) => wallet_not_supported(
            "Apple Pay (Apple-encrypted payment token; PayNearMe offers Apple Pay only in its \
             hosted UIs, not through the API)",
            MATRIX_ROW,
        ),
    }
}

/// The error for a Google Pay Authorize, in either token form:
/// `GpayTokenizationData::Decrypted` (a Hyperswitch-decrypted PAN or DPAN, with a
/// cryptogram and ECI for `CRYPTOGRAM_3DS`, without them for `PAN_ONLY`) and
/// `GpayTokenizationData::Encrypted` (the Google-encrypted token).
///
/// PayNearMe's server-to-server API cannot receive Google Pay payment data:
/// * <https://apidocs.paynearme.com/devdocs/docs/payment-methods-matrix>: the
///   GooglePay row is marked unavailable under "API - Create Payment Method", and
///   "API - Make Payment" is limited by the note "The /make_payment API call with a
///   GooglePay payment method can only be used for disbursement orders (i.e., push
///   orders)". Google Pay payments exist only in PayNearMe-hosted UIs (Smart Links
///   Consumer Portal, Embedded Client `flow_google_pay`, Web/JS library
///   `google_pay: true`), where PayNearMe runs the Google Pay session itself.
/// * <https://apidocs.paynearme.com/devdocs/reference/post_create-payment-method>:
///   `payment_method_type` is one of `card`, `ach`, `paypal` or `venmo`, and there
///   is no cryptogram, ECI, DPAN, network-token, wallet-type or Google Pay token
///   field.
/// * <https://apidocs.paynearme.com/devdocs/reference/post_make-payment>: only
///   charges a PayNearMe-created `payment_method_identifier`; no wallet field.
///
/// The decrypted PAN is not sent as a plain card either. For `CRYPTOGRAM_3DS` that
/// would drop the cryptogram and ECI and present a device-token transaction as a
/// keyed PAN; a `PAN_ONLY` PAN is still a Google Pay credential, not a card the
/// cardholder entered.
///
/// The match is exhaustive, so a new tokenization variant has to be decided here.
/// Neither message carries any token data (PAN/DPAN, expiry, cryptogram, ECI or
/// the encrypted token). The `gpay` value of [`PaynearmeStoredMethodType`] only
/// describes a hosted-UI option in responses.
pub(super) fn google_pay_not_supported(
    google_pay: &GooglePayWalletData,
) -> error_stack::Report<IntegrationError> {
    const MATRIX_ROW: &str = "PayNearMe's payment-methods matrix marks GooglePay unavailable \
                              under \"API - Create Payment Method\", and allows it on \"API - \
                              Make Payment\" only for disbursement (push) orders";
    match &google_pay.tokenization_data {
        GpayTokenizationData::Decrypted(_) => wallet_not_supported(
            "Google Pay (Hyperswitch-decrypted PAN or DPAN, with or without a cryptogram; the \
             PayNearMe API has no wallet or network-token fields)",
            MATRIX_ROW,
        ),
        GpayTokenizationData::Encrypted(_) => wallet_not_supported(
            "Google Pay (Google-encrypted payment token; PayNearMe offers Google Pay only in its \
             hosted UIs, not through the API)",
            MATRIX_ROW,
        ),
    }
}

/// `NotSupported` for a wallet the PayNearMe API cannot carry, shared by
/// [`apple_pay_not_supported`] and [`google_pay_not_supported`] so both refusals
/// give the caller the same guidance: `additional_context` quotes the wallet's
/// row in the payment-methods matrix, `doc_url` links the matrix, and
/// `suggested_action` names the paths PayNearMe does offer. Callers pass only
/// fixed text, never token data.
fn wallet_not_supported(message: &str, matrix_row: &str) -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::NotSupported {
        message: message.to_string(),
        connector: PAYNEARME,
        context: IntegrationErrorContext {
            suggested_action: Some(
                "Pay by card, or take the wallet payment in a PayNearMe-hosted UI (Embedded \
                 Client / Web-JS library, Smart Links), where PayNearMe runs the wallet session"
                    .to_string(),
            ),
            doc_url: Some(
                "https://apidocs.paynearme.com/devdocs/docs/payment-methods-matrix".to_string(),
            ),
            additional_context: Some(matrix_row.to_string()),
        },
    })
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<PaynearmeRouterData<AuthorizeRouterData<T>, T>> for PaynearmeAuthorizeRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(item: PaynearmeRouterData<AuthorizeRouterData<T>, T>) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let common = &router_data.resource_common_data;
        let request = &router_data.request;

        // Charging a stored card is RecurringPaymentService/Charge (RepeatPayment,
        // `/make_payment`). Refused here rather than charged as a one-off: this call
        // needs raw card data and would store a second token. UCS maps no Authorize
        // field onto `mandate_id` today (`domain_types/src/types.rs` sets it `None`)
        // and Hyperswitch routes a mandate payment to Charge, so this guards the
        // contract rather than a live path.
        if request
            .mandate_id
            .as_ref()
            .is_some_and(|mandate_ids| mandate_ids.mandate_reference_id.is_some())
            || matches!(
                request.payment_method_data,
                PaymentMethodData::MandatePayment
            )
        {
            return Err(not_supported(
                "Merchant-initiated payments through Authorize (use RecurringPaymentService/Charge)",
            ));
        }

        let card = match &request.payment_method_data {
            PaymentMethodData::Card(card) => card,
            // `NotSupported` rather than the generic `NotImplemented` below: the
            // PayNearMe API has no field that could ever carry Apple Pay data, so
            // this is not a gap to fill later. Refused before anything else is
            // read or sent.
            PaymentMethodData::Wallet(WalletData::ApplePay(apple_pay)) => {
                return Err(apple_pay_not_supported(apple_pay))
            }
            // Same reasoning for Google Pay, decrypted (CRYPTOGRAM_3DS or PAN_ONLY)
            // or encrypted: its PAN is never sent as a card.
            PaymentMethodData::Wallet(WalletData::GooglePay(google_pay)) => {
                return Err(google_pay_not_supported(google_pay))
            }
            _ => {
                return Err(error_stack::report!(IntegrationError::NotImplemented(
                    "Only card payments are supported by paynearme".to_string(),
                    context(),
                )))
            }
        };

        // The PayNearMe API v3.0 has no 3-D Secure surface at all: no enrolment or
        // verification endpoint, no CAVV/ECI/XID/dsTransId field, no ACS redirect.
        // Refuse rather than silently downgrade to a non-3DS charge.
        //
        // The test is `auth_type` (per the spec) plus the presence of real
        // authentication results. It deliberately does NOT look at
        // `enrolled_for_3ds`: that flag reports whether the *merchant* is
        // enrolled in 3DS, not whether *this* payment is a 3DS one, and
        // Hyperswitch hardcodes it to `true` on every card authorize
        // (`router/src/core/payments/transformers.rs`), so keying off it
        // rejected every single PayNearMe payment that came from Hyperswitch.
        if common.auth_type == AuthenticationType::ThreeDs || request.authentication_data.is_some()
        {
            return Err(not_supported("Three DS payments"));
        }

        // A customer-initiated mandate payment (see `stores_card_for_later`) stores
        // the card for later merchant-initiated charges. The wire request is the same
        // `/create_payment_method` with `send_payment=true`; the response handler
        // returns the stored card as the mandate reference. PayNearMe files the card
        // under the order's customer, so require the stable customer id before any
        // card data is sent.
        if stores_card_for_later(request) {
            stored_credential_customer_identifier(common)?;
        }

        // There is no capture endpoint anywhere in the API (see `Capture` in
        // `paynearme.rs`): card payments are sale / auto-capture only, so any
        // capture method that would need a second call is refused.
        // `is_auto_capture()` is false for exactly Manual / ManualMultiple /
        // Scheduled; `capture_method` is read only to name the offender.
        if !request.is_auto_capture() {
            return Err(not_supported(match request.capture_method {
                Some(method) => format!("{method} capture"),
                None => "This capture method".to_string(),
            }));
        }

        let auth = PaynearmeAuthType::try_from(&router_data.connector_config)?;

        let payment_currency = require_usd(request.currency)?;
        let payment_amount = item
            .connector
            .amount_converter
            .convert(&request.money)
            .change_context(IntegrationError::InvalidDataFormat {
                field_name: "amount",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "PayNearMe Authorize amount conversion failed.".to_string(),
                    ),
                    ..Default::default()
                },
            })?;

        // Written by the CreateOrder flow (or supplied by the caller as
        // `connector_order_id`); `/create_payment_method` cannot run without it.
        let pnm_order_identifier =
            common
                .connector_order_id
                .clone()
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: "connector_order_id",
                    context: context(),
                })?;

        let card = PaynearmeCardPaymentMethod::try_from((card, common))?;

        Ok({
            let mut built = Self {
                site_identifier: auth.site_identifier,
                timestamp: current_timestamp(),
                version: PAYNEARME_API_VERSION.to_string(),
                signature: Secret::new(String::new()),
                pnm_order_identifier,
                card,
                send_payment: SEND_PAYMENT_TRUE.to_string(),
                payment_amount,
                payment_currency,
                site_channel: SITE_CHANNEL_CONSUMER.to_string(),
                site_payment_identifier: Some(common.connector_request_reference_id.clone()),
                last_pmt_only: LAST_PMT_ONLY_TRUE.to_string(),
            };
            built.signature = paynearme_signature(&auth.api_secret_key, &built)?;
            built
        })
    }
}

// =============================================================================
// SETUP MANDATE — `POST /create_payment_method`, tokenise only
// =============================================================================

/// `/create_payment_method` request, card variant, **without** `send_payment`:
/// PayNearMe tokenises the card (running issuer AVS/CVV validation) and charges
/// nothing. The `payment_method_identifier` it creates is what a later
/// `/make_payment` charges.
///
/// Optional fields deliberately not sent:
/// * `send_payment` / `payment_amount` / `payment_currency`: nothing is charged,
///   and a non-zero setup amount is refused (see the `TryFrom`).
/// * `site_channel` / `pricing_schedule_name`: both describe the channel of a
///   *payment* ("The payment channel where this payment was created"), and a
///   tokenise-only call creates none. The channel is sent on the `/make_payment`
///   that RepeatPayment sends.
/// * `return_minimal_info`: it would strip the `accounts[]` the token is read from.
#[derive(Debug, Serialize)]
pub struct PaynearmeSetupMandateRequest {
    pub site_identifier: Secret<String>,
    pub timestamp: String,
    pub version: String,
    pub signature: Secret<String>,
    /// The standing order a prior CreateOrder created (with
    /// `setup_future_usage = OffSession` and the same `customer.id`, see
    /// [`PaynearmeOrderSettings`]), passed to SetupRecurring as `order_id`.
    pub pnm_order_identifier: String,
    #[serde(flatten)]
    pub card: PaynearmeCardPaymentMethod,
}

type SetupMandateRouterData<T> =
    RouterDataV2<SetupMandate, PaymentFlowData, SetupMandateRequestData<T>, PaymentsResponseData>;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<PaynearmeRouterData<SetupMandateRouterData<T>, T>> for PaynearmeSetupMandateRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: PaynearmeRouterData<SetupMandateRouterData<T>, T>,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let common = &router_data.resource_common_data;
        let request = &router_data.request;

        let card = match &request.payment_method_data {
            PaymentMethodData::Card(card) => card,
            _ => {
                return Err(error_stack::report!(IntegrationError::NotImplemented(
                    "Only card mandates are supported by paynearme".to_string(),
                    context(),
                )))
            }
        };

        // No 3-D Secure surface exists in the API; refused for the same reason
        // Authorize refuses it.
        if common.auth_type == AuthenticationType::ThreeDs || request.authentication_data.is_some()
        {
            return Err(not_supported("Three DS mandate setup"));
        }

        // Tokenise only. Charging a non-zero setup amount would need
        // `send_payment="true"` and would make this a payment, whose outcome this
        // flow does not report; ignoring the amount would leave the merchant
        // believing the card was charged. Refuse instead.
        if request
            .money
            .as_ref()
            .map(|money| money.amount())
            .is_some_and(|amount| amount.get_amount_as_i64() != 0)
        {
            return Err(not_supported("SetupMandate with a non-zero amount"));
        }

        // PayNearMe binds a stored card to the customer of the order it is created
        // on, and the response is checked against this id. Require it before any
        // card data is sent.
        stored_credential_customer_identifier(common)?;

        // `/create_payment_method` attaches the card to an existing order, and the
        // SetupRecurring handler makes a single connector call (no order-create
        // pre-step), so the caller must supply it. Hyperswitch sends no `order_id`
        // on SetupRecurring today.
        let pnm_order_identifier = common.connector_order_id.clone().ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "order_id",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Call PaymentService/CreateOrder with setup_future_usage \
                         OFF_SESSION and this customer.id, and pass its connector_order_id \
                         as order_id"
                            .to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "PayNearMe stores a card against an existing order".to_string(),
                    ),
                },
            })
        })?;

        let auth = PaynearmeAuthType::try_from(&router_data.connector_config)?;
        let card = PaynearmeCardPaymentMethod::try_from((card, common))?;

        let mut built = Self {
            site_identifier: auth.site_identifier,
            timestamp: current_timestamp(),
            version: PAYNEARME_API_VERSION.to_string(),
            signature: Secret::new(String::new()),
            pnm_order_identifier,
            card,
        };
        built.signature = paynearme_signature(&auth.api_secret_key, &built)?;
        Ok(built)
    }
}

// =============================================================================
// RESPONSE PRIMITIVES
// =============================================================================

/// PayNearMe quotes identifiers and amounts inconsistently: `pnm_order_identifier`
/// is `85237034088` in one documented example and `"86383382942"` in another, and
/// `payment_amount` is both `100` and `"504.99"`. Anything typed as a bare
/// `String` or a bare `u64` will fail on real traffic, so every such field goes
/// through this.
fn deserialize_string_or_number<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(serde_json::Value::String(text)) if !text.is_empty() => Some(text),
        Some(serde_json::Value::Number(number)) => Some(number.to_string()),
        Some(serde_json::Value::Bool(flag)) => Some(flag.to_string()),
        _ => None,
    })
}

/// Amount fields, as [`StringMajorUnit`].
///
/// [`StringMajorUnit`] derives a plain `Deserialize` over its inner `String`
/// (`common_utils/src/types.rs:373`), so it rejects a JSON number outright —
/// which PayNearMe does send (`payment_amount` is documented as
/// `number | string` and appears as both `100` and `"504.99"`). This normalises
/// either shape to the major-unit string first. `StringMajorUnit::new` is
/// private, so the value is constructed by deserialising a `Value::String`.
///
/// An absent, null, empty or otherwise unusable value is reported as `None`
/// rather than failing the whole response body: these fields are informational
/// (`net_payment_amount` is a settlement figure, not the captured amount) and
/// none of them gates a status decision.
fn deserialize_optional_string_major_unit<'de, D>(
    deserializer: D,
) -> Result<Option<StringMajorUnit>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    let amount = match value {
        Some(serde_json::Value::String(text)) if !text.is_empty() => text,
        Some(serde_json::Value::Number(number)) => number.to_string(),
        _ => return Ok(None),
    };
    Ok(StringMajorUnit::deserialize(serde_json::Value::String(amount)).ok())
}

/// Response `*_currency` fields, as [`Currency`].
///
/// PayNearMe documents every response currency as `USD`, but an unrecognised or
/// oddly-cased code must not take the whole response down with it — the field is
/// optional and purely informational, whereas failing here would turn a
/// perfectly good refund response into a deserialisation error. Unknown codes
/// therefore degrade to `None`.
fn deserialize_optional_currency<'de, D>(deserializer: D) -> Result<Option<Currency>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(serde_json::Value::String(text)) if !text.is_empty() => {
            Currency::deserialize(serde_json::Value::String(text.to_uppercase())).ok()
        }
        _ => None,
    })
}

/// As [`PaynearmePaymentType`], but a non-string JSON value degrades to `None`
/// instead of failing the body — the field it guards previously went through
/// [`deserialize_string_or_number`] and that tolerance is deliberately kept.
fn deserialize_optional_payment_type<'de, D>(
    deserializer: D,
) -> Result<Option<PaynearmePaymentType>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(payment_type @ serde_json::Value::String(_)) => Some(
            PaynearmePaymentType::deserialize(payment_type)
                .unwrap_or(PaynearmePaymentType::Unknown),
        ),
        _ => None,
    })
}

/// The documented `400` body. Also parsed defensively on the undocumented
/// failure modes (bad signature, expired key, rate limiting, 5xx).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaynearmeErrorResponse {
    pub status: Option<String>,
    #[serde(default)]
    pub errors: Vec<PaynearmeErrorItem>,
    pub response_code: Option<String>,
}

impl PaynearmeErrorResponse {
    /// The generic HTTP-error path (`Paynearme::build_error_response` in
    /// `paynearme.rs`), which every flow reaches through
    /// `get_error_response_v2` for any non-2xx response that is not a 5xx.
    ///
    /// `attempt_status` is deliberately left `None` here — the same choice
    /// `ilixium.rs:190` makes, and the same thing the framework's own
    /// `get_5xx_error_response` default does
    /// (`interfaces/src/connector_integration_v2.rs:232`). This handler sees
    /// clock-skew 400s, signature rejections (§14.5 lists 401/403/404/429 as
    /// undocumented but expected) and rate limits: none of them carries a
    /// verdict on the payment. Forcing a status here would report an already
    /// CHARGED payment as `Failure` the first time a PSync hit a 429, and —
    /// because `ForeignFrom<FlowStatus> for RefundStatus` maps `Payment(_)` to
    /// `RefundFailure` (`domain_types/src/types.rs:7817`) — would mark a live
    /// refund terminally failed. Leaving it `None` keeps whatever status the
    /// payment already had.
    ///
    /// The in-band handlers below, which have read an actual PayNearMe verdict
    /// off a 2xx body, still pass an explicit status. §11.4 scopes
    /// `attempt_status := Some(Failure)` to exactly those ("for declines on
    /// Authorize").
    pub fn to_error_response(&self, status_code: u16) -> ErrorResponse {
        build_error_response(
            status_code,
            None,
            self.response_code.as_deref(),
            &self.errors,
            None,
        )
    }
}

/// Status, resource id and connector metadata of a non-declined Authorize
/// (`/create_payment_method` with `send_payment`). The status itself comes from
/// the one [`PaynearmePaymentStatus::attempt_status`] mapping RepeatPayment uses too.
///
/// * A payment with an identifier: its own status, keyed on
///   `pnm_payment_identifier` (what PSync, Void and Refund use).
/// * A payment without one (absent, or an empty string, which
///   `deserialize_string_or_number` also reports as absent) on a malformed 2xx:
///   pairing a money-moved status with `NoResponseId` would record an
///   unreconcilable charge, so it is reported `Pending` under the order id that
///   CreateOrder created for this payment. PSync cannot resolve that id
///   (`/find_payment` takes only a `pnm_payment_identifier`); it is kept as the
///   reference to reconcile the payment by in PayNearMe. This fallback predates
///   the stored-card flows.
/// * No payment at all: tokenised but not charged, so `Pending` rather than
///   `Charged`, again with the order id.
///
/// RepeatPayment does not use this: its order is the standing order every
/// merchant-initiated charge shares, so it requires the payment identifier (see
/// its response `TryFrom`).
fn payment_outcome(
    payment: Option<&PaynearmePayment>,
    order_identifier: Option<&String>,
) -> (AttemptStatus, ResponseId, Option<serde_json::Value>) {
    let order_resource_id = || {
        order_identifier
            .cloned()
            .map(ResponseId::ConnectorTransactionId)
            .unwrap_or(ResponseId::NoResponseId)
    };
    match payment {
        Some(payment) => match payment.resource_id() {
            Some(resource_id) => (
                payment.attempt_status(),
                resource_id,
                order_connector_metadata(order_identifier),
            ),
            None => (
                AttemptStatus::Pending,
                order_resource_id(),
                order_connector_metadata(order_identifier),
            ),
        },
        None => (AttemptStatus::Pending, order_resource_id(), None),
    }
}

/// `/create_order` response.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PaynearmeCreateOrderResponse(pub PaynearmeOrderEnvelope);

impl TryFrom<ResponseRouterData<PaynearmeCreateOrderResponse, Self>> for CreateOrderRouterData {
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PaynearmeCreateOrderResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response.0;

        let connector_order_id = response
            .is_ok()
            .then(|| {
                // The minimal shape is what `return_minimal_info` asks for; the
                // full `orders` object is the documented shape without it.
                response.pnm_order_identifier.clone().or_else(|| {
                    response
                        .orders
                        .as_ref()
                        .and_then(|order| order.pnm_order_identifier.clone())
                })
            })
            .flatten();

        match connector_order_id {
            Some(connector_order_id) => Ok(Self {
                response: Ok(PaymentCreateOrderResponse {
                    connector_order_id: connector_order_id.clone(),
                    session_data: None,
                }),
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::Pending,
                    reference_id: Some(connector_order_id.clone()),
                    connector_order_id: Some(connector_order_id),
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            }),
            None => Ok(Self {
                response: Err(build_error_response(
                    item.http_code,
                    Some(FlowStatus::Payment(AttemptStatus::Failure)),
                    response.response_code.as_deref(),
                    &response.errors,
                    None,
                )),
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::Failure,
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            }),
        }
    }
}

// =============================================================================
// AUTHORIZE RESPONSE
// =============================================================================

/// `/create_payment_method` response — the created payment is nested inside the
/// order payload.
///
/// The body is read twice. `envelope` is what every Authorize uses, parsed exactly
/// as before. `stored_credential_order` is the same `order` read as a
/// [`PaynearmeStoredCredentialOrder`], which only a customer-initiated Authorize consults.
/// Its parse result is kept rather than propagated, so a stored-account shape that
/// does not parse fails only the payment that needs it, never a one-off Authorize.
#[derive(Debug, Clone, Serialize)]
#[serde(transparent)]
pub struct PaynearmeAuthorizeResponse {
    pub envelope: PaynearmeOrderEnvelope,
    #[serde(skip)]
    pub(super) stored_credential_order: Result<Option<PaynearmeStoredCredentialOrder>, String>,
}

impl<'de> Deserialize<'de> for PaynearmeAuthorizeResponse {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let body = serde_json::Value::deserialize(deserializer)?;
        let stored_credential_order = body
            .get("order")
            .or_else(|| body.get("orders"))
            .cloned()
            .map(serde_json::from_value::<PaynearmeStoredCredentialOrder>)
            .transpose()
            // Only the error category: serde's message can quote the offending
            // value, and these are card accounts.
            .map_err(|error| {
                format!(
                    "the stored accounts in PayNearMe's order did not parse ({:?} error)",
                    error.classify()
                )
            });
        let envelope =
            PaynearmeOrderEnvelope::deserialize(body).map_err(serde::de::Error::custom)?;
        Ok(Self {
            envelope,
            stored_credential_order,
        })
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<PaynearmeAuthorizeResponse, Self>>
    for AuthorizeRouterData<T>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PaynearmeAuthorizeResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let order = response.envelope.orders.as_ref();
        let payment = order.and_then(PaynearmeOrder::last_payment);
        // The order this Authorize charged against: read back off the response
        // when PayNearMe echoed it, otherwise the id we sent as
        // `pnm_order_identifier` (written by the CreateOrder flow). Both are the
        // same value; the fallback only covers a response that omits it.
        let order_identifier = order
            .and_then(|order| order.pnm_order_identifier.clone())
            .or_else(|| {
                item.router_data
                    .resource_common_data
                    .connector_order_id
                    .clone()
            });

        let declined = !response.envelope.is_ok()
            || payment
                .and_then(|payment| payment.payment_status.as_ref())
                .map(|status| *status == PaynearmePaymentStatus::Rejected)
                .unwrap_or(false);

        if declined {
            return Ok(Self {
                response: Err(build_error_response(
                    item.http_code,
                    Some(FlowStatus::Payment(AttemptStatus::Failure)),
                    response.envelope.response_code.as_deref(),
                    &response.envelope.errors,
                    payment.and_then(|payment| payment.pnm_payment_identifier.clone()),
                )),
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::Failure,
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            });
        }

        let (status, resource_id, connector_metadata) =
            payment_outcome(payment, order_identifier.as_ref());

        // A customer-initiated mandate payment (see `stores_card_for_later`): PayNearMe
        // accepted the call, so the card it stored must now be identified.
        //
        // When it cannot be, what the call did to the money decides the outcome:
        // * PayNearMe created a payment in the same call: money may have moved, so
        //   that payment is reported as it is (status, `pnm_payment_identifier`)
        //   with no mandate reference, and the reason is logged. A `Failure` here
        //   would strand the charge: Hyperswitch can neither void nor refund a
        //   failed payment. Hyperswitch core treats a charged CIT without a mandate
        //   the same way (the payment stays charged and the saved payment method
        //   gets no connector mandate), and so does NMI's SetupMandate here
        //   (`nmi/transformers.rs`, `customer_vault_id.map(..)`). A later
        //   merchant-initiated charge then finds no PayNearMe mandate and fails
        //   before any money moves.
        // * No payment: nothing was charged, so the attempt fails with the reason.
        //   No auto-void: this handler makes exactly one connector call.
        let mandate_reference = if stores_card_for_later(&item.router_data.request) {
            match off_session_mandate_reference(
                &response,
                payment,
                order_identifier.as_deref(),
                &item.router_data,
            ) {
                Ok(connector_mandate_id) => Some(Box::new(MandateReference {
                    connector_mandate_id: Some(connector_mandate_id.into()),
                    payment_method_id: None,
                    connector_mandate_request_reference_id: None,
                    mandate_metadata: None,
                })),
                Err(reason) if payment.is_some() => {
                    // `reason` never carries the card token, card data or customer id.
                    tracing::warn!(
                        connector = PAYNEARME,
                        pnm_order_identifier = ?order_identifier,
                        attempt_status = ?status,
                        %reason,
                        "PayNearMe created a payment for a customer-initiated mandate payment, \
                         but the stored card could not be identified; returning the payment \
                         without a mandate reference"
                    );
                    None
                }
                Err(reason) => {
                    return Ok(Self {
                        response: Err(build_error_response(
                            item.http_code,
                            Some(FlowStatus::Payment(AttemptStatus::Failure)),
                            None,
                            &[PaynearmeErrorItem::Message(format!(
                                "The card could not be stored for off-session use: {reason}. \
                                 PayNearMe's response lists no payment for this call, so \
                                 nothing was charged"
                            ))],
                            None,
                        )),
                        resource_common_data: PaymentFlowData {
                            status: AttemptStatus::Failure,
                            ..item.router_data.resource_common_data
                        },
                        ..item.router_data
                    });
                }
            }
        } else {
            None
        };

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id,
                // Never: PayNearMe has no 3DS and no redirect step at all.
                redirection_data: None,
                mandate_reference,
                connector_metadata,
                network_txn_id: None,
                network_txn_link_id: None,
                // `pnm_order_identifier`, per §7.3. PSync and Void report the
                // same value (see below), so one payment has exactly one
                // reference id whichever flow last spoke to PayNearMe.
                connector_response_reference_id: order_identifier,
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

/// [`deserialize_string_or_number`], masked: stored-account fields are card data.
fn deserialize_optional_secret_string<'de, D>(
    deserializer: D,
) -> Result<Option<Secret<String>>, D::Error>
where
    D: Deserializer<'de>,
{
    deserialize_string_or_number(deserializer).map(|value| value.map(Secret::new))
}

/// `true` / `false` as either a JSON boolean or a string: `order_is_standing` is
/// `true` in one documented `/create_payment_method` example and `"true"` in the
/// other. Anything else reads as unknown.
fn deserialize_optional_bool<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(serde_json::Value::Bool(flag)) => Some(flag),
        Some(serde_json::Value::String(text)) => match text.as_str() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        },
        _ => None,
    })
}

/// `/create_payment_method` response for a tokenise-only call.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaynearmeSetupMandateResponse {
    pub status: Option<String>,
    pub response_code: Option<String>,
    #[serde(alias = "orders")]
    pub order: Option<PaynearmeStoredCredentialOrder>,
    #[serde(default)]
    pub errors: Vec<PaynearmeErrorItem>,
}

/// Everything a successful SetupMandate must establish, returned as
/// `(connector_mandate_id, pnm_order_identifier)`, or the reason it could not.
fn stored_credential_reference<T: PaymentMethodDataTypes>(
    response: &PaynearmeSetupMandateResponse,
    router_data: &SetupMandateRouterData<T>,
) -> Result<(String, String), String> {
    let common = &router_data.resource_common_data;

    // The order the card was attached to is the one the request named.
    let pnm_order_identifier = common
        .connector_order_id
        .clone()
        .ok_or_else(|| "the request carried no PayNearMe order id".to_string())?;
    let order = response
        .order
        .as_ref()
        .ok_or_else(|| "PayNearMe returned no order object".to_string())?;

    let connector_mandate_id = stored_card_mandate_id(
        order,
        &pnm_order_identifier,
        common,
        &router_data.request.payment_method_data,
        None,
    )?;

    Ok((connector_mandate_id, pnm_order_identifier))
}

/// The `connector_mandate_id` a customer-initiated Authorize establishes: the card this
/// `/create_payment_method` call stored and charged, on the order it charged.
///
/// The token is identified with the charged payment's own
/// `payment_method_identifier` (see
/// [`PaynearmeStoredCredentialOrder::identify_card_token`]), and the order must be
/// standing and belong to `customer.id` exactly as for SetupMandate.
fn off_session_mandate_reference<T: PaymentMethodDataTypes>(
    response: &PaynearmeAuthorizeResponse,
    payment: Option<&PaynearmePayment>,
    pnm_order_identifier: Option<&str>,
    router_data: &AuthorizeRouterData<T>,
) -> Result<String, String> {
    let pnm_order_identifier = pnm_order_identifier.ok_or_else(|| {
        "neither the request nor PayNearMe's response carried the order id".to_string()
    })?;
    let order = response
        .stored_credential_order
        .as_ref()
        .map_err(String::clone)?
        .as_ref()
        .ok_or_else(|| "PayNearMe returned no order object".to_string())?;
    let charged_token = payment.and_then(|payment| payment.payment_method_identifier.clone());
    stored_card_mandate_id(
        order,
        pnm_order_identifier,
        &router_data.resource_common_data,
        &router_data.request.payment_method_data,
        charged_token.as_ref(),
    )
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<PaynearmeSetupMandateResponse, Self>>
    for SetupMandateRouterData<T>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PaynearmeSetupMandateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let router_data = item.router_data;

        // A declared error, `status: "error"` or a non-zero `response_code` such as
        // 1003 (AVS mismatch) or 1007 (invalid security code), is PayNearMe
        // refusing to store the card. SetupMandate is a write, so that is terminal.
        let outcome = if envelope_is_ok(
            response.status.as_deref(),
            response.response_code.as_deref(),
        ) {
            // An ok envelope still has to yield a usable reference. When it does
            // not, the attempt fails: nothing was charged, and succeeding with
            // `mandate_reference: None` would tell the merchant a card was stored
            // for later use when none can be charged.
            stored_credential_reference(&response, &router_data).map_err(|reason| {
                build_error_response(
                    item.http_code,
                    Some(FlowStatus::Payment(AttemptStatus::Failure)),
                    None,
                    &[PaynearmeErrorItem::Message(reason)],
                    None,
                )
            })
        } else {
            Err(build_error_response(
                item.http_code,
                Some(FlowStatus::Payment(AttemptStatus::Failure)),
                response.response_code.as_deref(),
                &response.errors,
                None,
            ))
        };

        match outcome {
            Ok((connector_mandate_id, pnm_order_identifier)) => Ok(Self {
                response: Ok(PaymentsResponseData::TransactionResponse {
                    // A tokenise-only call creates no payment, so there is no
                    // transaction id. Reporting the token here instead would invite
                    // a PSync to look it up with `/find_payment`, which takes
                    // payment ids only.
                    resource_id: ResponseId::NoResponseId,
                    redirection_data: None,
                    mandate_reference: Some(Box::new(MandateReference {
                        connector_mandate_id: Some(connector_mandate_id.into()),
                        payment_method_id: None,
                        connector_mandate_request_reference_id: None,
                        mandate_metadata: None,
                    })),
                    connector_metadata: None,
                    // PayNearMe returns no scheme transaction id on tokenisation.
                    network_txn_id: None,
                    network_txn_link_id: None,
                    // `pnm_order_identifier`, the reference id every flow reports.
                    connector_response_reference_id: Some(pnm_order_identifier),
                    incremental_authorization_allowed: None,
                    splits: None,
                    status_code: item.http_code,
                    payment_account_reference: None,
                }),
                resource_common_data: PaymentFlowData {
                    // The terminal success status zero-amount SetupMandate flows
                    // report (NMI, Finix): the setup is complete, nothing to poll.
                    status: AttemptStatus::Charged,
                    ..router_data.resource_common_data
                },
                ..router_data
            }),
            Err(error_response) => Ok(Self {
                response: Err(error_response),
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::Failure,
                    ..router_data.resource_common_data
                },
                ..router_data
            }),
        }
    }
}

// =============================================================================
// REPEAT PAYMENT — `POST /make_payment`
// =============================================================================

/// `/make_payment` request: a merchant-initiated charge of a stored card.
///
/// Sent: the "Make a Payment Using the PayNearMe Order ID" option of
/// <https://apidocs.paynearme.com/devdocs/reference/post_make-payment>, whose
/// required set is `payment_amount`, `payment_currency`, `payment_method_identifier`,
/// `pnm_order_identifier`, `signature`, `site_channel`, `site_identifier`,
/// `timestamp` and `version`, plus the optional `recurring` and
/// `site_payment_identifier`.
///
/// Deliberately not sent: `cvv_pii` (optional, and a merchant-initiated charge has
/// no security code); `site_order_identifier` (the PayNearMe order id is used);
/// `notification_contact`, `site_customer_phone`, `agent_identifier`,
/// `ach_sec_code`, `ext_pin4_code_pii` (not applicable to a card charged by the
/// merchant).
#[derive(Debug, Serialize)]
pub struct PaynearmeRepeatPaymentRequest {
    pub site_identifier: Secret<String>,
    pub timestamp: String,
    pub version: String,
    pub signature: Secret<String>,
    /// The standing order the card was stored on, from `connector_mandate_id`.
    pub pnm_order_identifier: String,
    /// The stored card token, from `connector_mandate_id`.
    pub payment_method_identifier: Secret<String>,
    pub payment_amount: StringMajorUnit,
    pub payment_currency: Currency,
    pub site_channel: String,
    pub recurring: String,
    /// The attempt reference (`merchant_charge_id`), stable across retries of the
    /// same charge and echoed back in PayNearMe's callbacks.
    pub site_payment_identifier: String,
}

type RepeatPaymentRouterData<T> =
    RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<PaynearmeRouterData<RepeatPaymentRouterData<T>, T>> for PaynearmeRepeatPaymentRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: PaynearmeRouterData<RepeatPaymentRouterData<T>, T>,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let common = &router_data.resource_common_data;
        let request = &router_data.request;

        // The stored card and the standing order to charge it against. The
        // Charge request carries no connector order id
        // (`PaymentFlowData.connector_order_id` is `None` on this path), so both
        // come from the mandate reference.
        let mandate = PaynearmeMandateReference::try_from(&request.mandate_reference)?;

        // No 3-D Secure surface exists in the API, so authentication results sent
        // with a merchant-initiated charge could not be forwarded and are refused.
        // `auth_type` alone is not: an off-session charge has no cardholder present
        // to authenticate, and Hyperswitch sends the payment's stored
        // `authentication_type` on every Charge (`auth_type:
        // Some(router_data.auth_type)` in its UCS Charge builder), so refusing
        // `ThreeDs` would fail every merchant-initiated charge of a payment first
        // created with `three_ds`.
        if request.authentication_data.is_some() {
            return Err(not_supported(
                "Merchant-initiated payments with 3-D Secure authentication data",
            ));
        }

        // No capture endpoint exists (see `Capture` in `paynearme.rs`); a
        // `/make_payment` is a sale, so a capture method needing a second call is
        // refused exactly as on Authorize.
        if !request.is_auto_capture() {
            return Err(not_supported(match request.capture_method {
                Some(method) => format!("{method} capture"),
                None => "This capture method".to_string(),
            }));
        }

        let auth = PaynearmeAuthType::try_from(&router_data.connector_config)?;
        let payment_currency = require_usd(request.currency)?;
        let payment_amount = item
            .connector
            .amount_converter
            .convert(&request.money)
            .change_context(IntegrationError::InvalidDataFormat {
                field_name: "amount",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "PayNearMe RepeatPayment amount conversion failed.".to_string(),
                    ),
                    ..Default::default()
                },
            })?;

        let mut built = Self {
            site_identifier: auth.site_identifier,
            timestamp: current_timestamp(),
            version: PAYNEARME_API_VERSION.to_string(),
            signature: Secret::new(String::new()),
            pnm_order_identifier: mandate.pnm_order_identifier,
            payment_method_identifier: mandate.payment_method_identifier,
            payment_amount,
            payment_currency,
            site_channel: SITE_CHANNEL_CONSUMER.to_string(),
            recurring: RECURRING_TRUE.to_string(),
            site_payment_identifier: common.connector_request_reference_id.clone(),
        };
        built.signature = paynearme_signature(&auth.api_secret_key, &built)?;
        Ok(built)
    }
}

/// `/make_payment` response — `{"status": "ok", "payment": { … }}`, the same
/// envelope `/find_payment` returns.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PaynearmeRepeatPaymentResponse(pub PaynearmePaymentEnvelope);

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<PaynearmeRepeatPaymentResponse, Self>>
    for RepeatPaymentRouterData<T>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PaynearmeRepeatPaymentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response.0;
        let payment = response.payment.as_ref();

        // The standing order this charge was made against: the reference id every
        // PayNearMe flow reports. The request builder already refused a reference
        // that does not decode, so the `Err` arm is not expected here; it reports
        // no reference id rather than failing a charge PayNearMe accepted.
        let order_identifier = match PaynearmeMandateReference::try_from(
            &item.router_data.request.mandate_reference,
        ) {
            Ok(mandate) => Some(mandate.pnm_order_identifier),
            Err(_) => None,
        };

        let rejected = payment
            .and_then(|payment| payment.payment_status.as_ref())
            .is_some_and(|status| *status == PaynearmePaymentStatus::Rejected);

        // RepeatPayment is a write: a declared error (`status: "error"`, a non-zero
        // `response_code`) or a `rejected` payment is PayNearMe's verdict on this
        // charge, so it is terminal. Transport failures never reach here; they go
        // through `build_error_response`, which forces no status.
        if !response.is_ok() || rejected {
            let errors = if response.errors.is_empty() && rejected {
                vec![PaynearmeErrorItem::Message(
                    "PayNearMe rejected the payment (payment_status: rejected)".to_string(),
                )]
            } else {
                response.errors.clone()
            };
            return Ok(Self {
                response: Err(build_error_response(
                    item.http_code,
                    Some(FlowStatus::Payment(AttemptStatus::Failure)),
                    response.response_code.as_deref(),
                    &errors,
                    response.transaction_id(),
                )),
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::Failure,
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            });
        }

        // The documented response carries the payment this call created, keyed on
        // `pnm_payment_identifier`. Without it the charge cannot be reported: the
        // standing order id is shared by every charge against the mandate, and
        // `/find_payment` cannot look an order id up, so a `Pending` under it would
        // never resolve. Neither is it declared failed: PayNearMe answered ok, and
        // the money may have moved. So it is a response that does not match the
        // documented shape, and no status is claimed.
        let Some((payment, pnm_payment_identifier)) = payment.and_then(|payment| {
            payment
                .pnm_payment_identifier
                .clone()
                .map(|pnm_payment_identifier| (payment, pnm_payment_identifier))
        }) else {
            return Err(error_stack::report!(
                crate::utils::response_deserialization_fail(
                    item.http_code,
                    "paynearme: /make_payment answered status ok without \
                     payment.pnm_payment_identifier, so the charge cannot be identified; \
                     reconcile it in PayNearMe by site_payment_identifier (merchant_charge_id)",
                )
            ));
        };
        let status = payment.attempt_status();
        let resource_id = ResponseId::ConnectorTransactionId(pnm_payment_identifier);
        let connector_metadata = order_connector_metadata(order_identifier.as_ref());

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id,
                redirection_data: None,
                // The reference belongs to the SetupMandate / customer-initiated Authorize
                // that established it; echoing it back on a charge would be read as
                // a new mandate and rotate the stored id.
                mandate_reference: None,
                connector_metadata,
                // PayNearMe returns no scheme transaction id on `/make_payment` (or
                // anywhere else), so there is none to report.
                network_txn_id: None,
                network_txn_link_id: None,
                // `pnm_order_identifier`, the reference id every flow reports.
                connector_response_reference_id: order_identifier,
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
