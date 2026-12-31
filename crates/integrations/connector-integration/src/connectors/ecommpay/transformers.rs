//! Ecommpay Gate API v2 — request/response types, request signing and response verification.
//!
//! Every Gate request is a JSON `POST` whose body carries `general.project_id` and
//! `general.signature`. There is no authentication header: the signature *is* the
//! authentication, so it is computed here, over the typed request, before the body leaves
//! the connector (see [`sign_request`]).
//!
//! Payment-processing calls (`sale`, `auth`, `3ds_result`, …) are asynchronous: HTTP 200 with
//! `status: "success"` only means the request was **accepted**. The payment result is read
//! later from `POST /v2/payment/status` (PSync) or from a callback, so the Authorize response
//! never reports a terminal status.
//!
//! Reference: `grace/rulesbook/codegen/references/ecommpay/technical_specification.md`

use std::{cmp::Ordering, collections::HashMap, fmt, iter::Peekable, str::Bytes};

use base64::Engine;
use common_enums::{
    AttemptStatus, CaptureMethod, CountryAlpha2, Currency, FutureUsage, MitCategory, RefundStatus,
    TransactionStatus,
};
use common_utils::{
    consts::{BASE64_ENGINE, NO_ERROR_CODE, NO_ERROR_MESSAGE},
    crypto::{HmacSha512, SignMessage, VerifySignature},
    id_type::CustomerId,
    pii::{Email, IpAddress, SecretSerdeValue},
    request::Method,
    types::MinorUnit,
};
use domain_types::{
    connector_flow::{Authorize, Capture, PSync, RSync, Refund, RepeatPayment, SetupMandate, Void},
    connector_types::{
        EventType, MandateReference, MandateReferenceId, NetworkMandateIdRef, PaymentFlowData,
        PaymentVoidData, PaymentWebhookReference, PaymentsAuthorizeData, PaymentsCaptureData,
        PaymentsResponseData, PaymentsSyncData, RefundFlowData, RefundSyncData,
        RefundWebhookDetailsResponse, RefundWebhookReference, RefundsData, RefundsResponseData,
        RepeatPaymentData, ResponseId, SetupMandateRequestData, WebhookDetailsResponse,
        WebhookResourceReference,
    },
    errors::{self, IntegrationError, IntegrationErrorContext},
    payment_method_data::{
        ApplePayDecryptedData, ApplePayPaymentData, ApplePayWalletData, Card,
        GooglePayDecryptedData, GpayEncryptedTokenizationData, GpayTokenizationData,
        PaymentMethodData, PaymentMethodDataTypes, RawCardNumber, WalletData,
    },
    router_data::{
        AdditionalPaymentMethodConnectorResponse, ConnectorResponseData, ConnectorSpecificConfig,
        ErrorResponse, FlowStatus,
    },
    router_data_v2::RouterDataV2,
    router_request_types::{AuthenticationData, BrowserInformation},
    router_response_types::RedirectForm,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::EcommpayRouterData;
use crate::{types::ResponseRouterData, utils};

mod common;
mod psync;
mod refund;
mod rsync;
mod void;
mod webhooks;

pub use common::*;
pub use psync::*;
pub use refund::*;
pub use rsync::*;
pub use void::*;
pub use webhooks::*;
const THREE_DS_DOC_URL: &str = "https://developers.ecommpay.com/en/en_gate_payment_3ds.html";
const CAPTURE_DOC_URL: &str = "https://developers.ecommpay.com/en/en_gate_payment_capture.html";
const ACCOUNT_VERIFICATION_DOC_URL: &str =
    "https://developers.ecommpay.com/en/en_gate_account_verification.html";
/// `receipt_data.positions` holds 1–300 items.
const MAX_RECEIPT_POSITIONS: usize = 300;
/// Characters `merchant.descriptor` must not contain.
const FORBIDDEN_DESCRIPTOR_CHARS: [char; 12] =
    ['!', '@', '&', '~', '№', '{', '}', '|', '<', '>', '[', ']'];

/// `connector_metadata` written by Authorize.
pub fn route_to_feature_data(route: EcommpayRoute) -> Option<Value> {
    serde_json::to_value(EcommpayRouteMetadata {
        ecommpay_route: route,
    })
    .ok()
}

/// `connector_metadata` written by the Authorize acceptance: the route plus `payment_handle_token`
/// (the Gate payment_id).
///
/// # Cross-repo contract
///
/// `payment_handle_token` is read by Hyperswitch, not by this connector, and the key name is the
/// contract. On the post-3DS settle leg the card is not persisted through the redirect (ecommpay
/// has no temp locker), so HS builds the gRPC `payment_method` from a named lookup in
/// `connector_meta`:
///
/// ```text
/// router_data.request.connector_meta["payment_handle_token"] -> PaymentMethod::Token
/// // hyperswitch crates/router/src/core/unified_connector_service/transformers.rs
/// ```
///
/// That lookup has no `connector_transaction_id` fallback, and the generic
/// `reconstruct_payment_method_data_for_redirect_completion` ahead of it does not cover cards.
/// So if this key stops being written, `payment_method` is `None` on the settle leg and UCS
/// rejects the Authorize with `MissingRequiredField: payment_method` -- every 3DS card payment
/// fails to settle. Renaming it here requires the matching change in Hyperswitch.
///
/// The value is the Gate `payment_id`, not a credential. Ecommpay itself ignores it on the
/// `3ds_result` re-entry; only HS consumes it.
pub fn authorize_feature_data(route: EcommpayRoute, payment_id: &str) -> Option<Value> {
    let mut value = route_to_feature_data(route)?;
    value.as_object_mut()?.insert(
        "payment_handle_token".to_string(),
        Value::String(payment_id.to_string()),
    );
    Some(value)
}

/// `POST /v2/payment/card/3ds_result` body: completes the suspended `sale`/`auth` identified
/// by the same `general.payment_id`. It creates no new operation and moves no money itself.
#[derive(Debug, Clone, Serialize)]
pub struct EcommpayThreeDsResultRequest {
    pub general: EcommpayGeneral,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cres: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pares: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub md: Option<Secret<String>>,
}

/// Authorize body: the initial payment, or the 3-D Secure completion on the Authorize
/// re-entry. The leg is chosen by [`is_three_ds_completion`], which `get_url` also uses, so the
/// URL and the body cannot disagree.
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum EcommpayAuthorizeRequest<T: PaymentMethodDataTypes> {
    Payment(Box<EcommpayPaymentRequest<T>>),
    ThreeDsResult(Box<EcommpayThreeDsResultRequest>),
}

/// Whether this Authorize invocation is the 3DS completion leg (the ACS post-back arrived).
pub fn is_three_ds_completion<T: PaymentMethodDataTypes>(
    request: &PaymentsAuthorizeData<T>,
) -> bool {
    request.redirect_response.is_some()
}

/// Guards shared by both Authorize legs (capture method and merchant-initiated), plus the
/// payment-leg-only amount guard (the 3ds_result completion carries no amount and also completes a
/// zero-amount account verification).
fn check_common_guards<T: PaymentMethodDataTypes>(
    request: &PaymentsAuthorizeData<T>,
) -> Result<(), error_stack::Report<IntegrationError>> {
    // Multiple partial captures and scheduled capture are not offered.
    if let Some(method @ (CaptureMethod::ManualMultiple | CaptureMethod::Scheduled)) =
        request.capture_method
    {
        return Err(error_stack::report!(
            IntegrationError::CaptureMethodNotSupported {
                context: context(
                    Some("Use capture_method AUTOMATIC or MANUAL."),
                    "https://developers.ecommpay.com/en/en_gate_payment_capture.html",
                    format!(
                        "Ecommpay Gate supports one-step (sale) and two-step (auth + capture) \
                     payments only; capture_method {method} is not supported"
                    ),
                ),
            }
        ));
    }
    // payment.amount is 1..10^13 minor units; zero and negative are refused on
    // the payment leg only.
    let minor_amount = request.money.amount().get_amount_as_i64();
    if !is_three_ds_completion(request) && minor_amount <= 0 {
        return Err(invalid_format(
            "amount",
            format!("payment.amount must be a positive integer in minor units, got {minor_amount}"),
        ));
    }
    // A merchant-initiated payment goes through RepeatPayment.
    if request.mandate_id.is_some() {
        return Err(error_stack::report!(IntegrationError::NotSupported {
            message: "Merchant-initiated payments through Authorize (mandate_id)".to_string(),
            connector: CONNECTOR_NAME,
            context: context(
                Some("Charge a stored credential through RecurringPaymentService/Charge."),
                "https://developers.ecommpay.com/en/en_Gate__cof_purchase.html",
                "Ecommpay COF debits use /v2/payment/card/recurring (RepeatPayment)".to_string(),
            ),
        }));
    }
    Ok(())
}

impl<T: PaymentMethodDataTypes + fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EcommpayRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for EcommpayAuthorizeRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: EcommpayRouterData<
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
        let common = &router_data.resource_common_data;

        check_common_guards(request)?;
        let payment_id = payment_id(common)?;
        let auth = EcommpayAuthType::try_from(&router_data.connector_config)?;

        if is_three_ds_completion(request) {
            let mut body = build_three_ds_result(request, &auth, payment_id)?;
            body.general.signature = Some(sign_request(&body, &auth.secret_key)?);
            return Ok(Self::ThreeDsResult(Box::new(body)));
        }

        // The payment instrument, every arm matched explicitly.
        let source = payment_source(request)?;

        // Customer id and IP are required on every Gate payment, card or wallet.
        let customer_id = required_customer_id(
            common.customer_id.as_ref().or(request.customer_id.as_ref()),
            "Ecommpay requires customer.id on every payment (CustomerInfoCard)",
        )?;
        let browser_info = request.browser_info.as_ref();
        let ip_address = browser_info
            .and_then(|info| info.ip_address)
            .map(|ip| Secret::<String, IpAddress>::new(ip.to_string()))
            .ok_or_else(|| {
                missing_field(
                    "browser_info.ip_address",
                    "Ecommpay requires customer.ip_address on every payment",
                )
            })?;

        // A card without an external 3DS result, and a wallet token the issuer may still
        // challenge,
        // (PSP-decrypted Google Pay): Ecommpay may interpose 3-D Secure. The Gate echoes
        // return_url.success as the hosted acs page's TermUrl, which receives the PaRes+MD
        // post-back, so it is the complete-authorize URL (the orchestrator then re-enters
        // Authorize -> 3ds_result); router_return_url only syncs and stays the decline URL.
        let router_return_url = non_empty(request.router_return_url.clone());
        let complete_authorize_url = non_empty(request.complete_authorize_url.clone());
        let may_redirect = match &source {
            EcommpayPaymentSource::Card(_) => request.authentication_data.is_none(),
            EcommpayPaymentSource::GooglePayToken(etoken) => etoken.may_require_three_ds(),
            EcommpayPaymentSource::ApplePayToken(_) => false,
        };
        if may_redirect {
            if router_return_url.is_none() {
                return Err(missing_field(
                    "return_url",
                    "Ecommpay may require 3-D Secure on this payment; return_url.success / \
                     decline are needed to bring the customer back",
                ));
            }
            // Wallet arm only: the card arm needs return_url alone.
            if matches!(source, EcommpayPaymentSource::GooglePayToken(_))
                && non_empty(request.complete_authorize_url.clone()).is_none()
            {
                return Err(missing_field(
                    "complete_authorize_url",
                    "Ecommpay may require 3-D Secure on this Google Pay payment; the \
                     complete-authorize URL is needed to finish it",
                ));
            }
        }

        // External 3DS result, a card-payment input only. A decrypted wallet
        // carries its own cryptogram and ECI in its etoken.
        let authentication_data = match &source {
            EcommpayPaymentSource::Card(_) => request
                .authentication_data
                .as_ref()
                .map(build_authentication_data)
                .transpose()?,
            EcommpayPaymentSource::ApplePayToken(_) | EcommpayPaymentSource::GooglePayToken(_) => {
                None
            }
        };
        // Dynamic descriptor.
        let merchant = build_merchant(request)?;
        // Receipt data (L2/L3 line items).
        let receipt_data = build_receipt_data(request, common)?;

        let amount = item
            .connector
            .amount_converter
            .convert(&request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: context(
                    None,
                    SALE_DOC_URL,
                    "Failed to convert the amount into Ecommpay minor units".to_string(),
                ),
            })?;

        let customer = build_customer(
            request.browser_info.as_ref(),
            request.email.clone(),
            common,
            customer_id,
            ip_address,
        )?;

        // A PAYMENT_GATEWAY Google Pay token needs customer.email.
        if matches!(source, EcommpayPaymentSource::GooglePayToken(_)) && customer.email.is_none() {
            return Err(missing_field(
                "email",
                "Ecommpay requires customer.email for a Google Pay PAYMENT_GATEWAY token",
            ));
        }

        let (card, etoken) = match source {
            EcommpayPaymentSource::Card(card) => (Some(EcommpayPaymentCard::Raw(card)), None),
            EcommpayPaymentSource::ApplePayToken(etoken)
            | EcommpayPaymentSource::GooglePayToken(etoken) => (None, Some(etoken)),
        };

        let mut body = EcommpayPaymentRequest {
            general: EcommpayGeneral {
                project_id: auth.project_id.clone(),
                payment_id,
                signature: None,
                merchant_callback_url: non_empty(request.webhook_url.clone()),
            },
            customer,
            payment: EcommpayPaymentInfo {
                amount,
                currency: request.money.currency(),
                description: description(common),
            },
            return_url: router_return_url.map(|decline| EcommpayReturnUrl {
                success: complete_authorize_url
                    .clone()
                    .unwrap_or_else(|| decline.clone()),
                decline,
            }),
            // Never sent: with acs_return_url present the Gate keeps 3DS data out of the
            // status response, so the hosted acs page could not be reached via PSync.
            acs_return_url: None,
            card,
            etoken,
            avs_data: build_avs_data(common),
            merchant,
            receipt_data,
            authentication_data,
            recurring: build_recurring(request),
        };
        body.general.signature = Some(sign_request(&body, &auth.secret_key)?);
        Ok(Self::Payment(Box::new(body)))
    }
}

// =============================================================================
// Wallets
// =============================================================================

const APPLE_PAY_DOC_URL: &str = "https://developers.ecommpay.com/en/pm_applepay.html";
const GOOGLE_PAY_DOC_URL: &str = "https://developers.ecommpay.com/en/pm_googlepay.html";
/// `GpayEncryptedTokenizationData.token_type` of a token Ecommpay can decrypt on its own.
const GOOGLE_PAY_PAYMENT_GATEWAY: &str = "PAYMENT_GATEWAY";

/// The payment instrument of an Authorize request.
enum EcommpayPaymentSource<T: PaymentMethodDataTypes> {
    Card(EcommpayCard<T>),
    /// Apple Pay (`/v2/payment/applepay/…`), PSP- or Hyperswitch-decrypted.
    ApplePayToken(EcommpayEtoken),
    /// Google Pay (`/v2/payment/googlepay/…`), PSP- or Hyperswitch-decrypted.
    GooglePayToken(EcommpayEtoken),
}

/// The Gate path family an Authorize request is sent on. `get_url` and the `ecommpay_route`
/// written into `connector_metadata` both read it, so the two cannot disagree.
pub fn authorize_route<T: PaymentMethodDataTypes>(
    payment_method_data: &PaymentMethodData<T>,
) -> EcommpayRoute {
    match payment_method_data {
        PaymentMethodData::Wallet(WalletData::ApplePay(_)) => EcommpayRoute::Applepay,
        PaymentMethodData::Wallet(WalletData::GooglePay(_)) => EcommpayRoute::Googlepay,
        // Cards, and every refused payment method (never sent).
        _ => EcommpayRoute::Card,
    }
}

/// Selects and builds the payment instrument; every unsupported arm is refused here, before
/// any request is built.
fn payment_source<T: PaymentMethodDataTypes>(
    request: &PaymentsAuthorizeData<T>,
) -> Result<EcommpayPaymentSource<T>, error_stack::Report<IntegrationError>> {
    match &request.payment_method_data {
        PaymentMethodData::Card(card) => Ok(EcommpayPaymentSource::Card(build_card(card)?)),
        PaymentMethodData::Wallet(wallet) => {
            wallet_source(wallet, request.money.currency(), request.money.amount())
        }
        PaymentMethodData::CardWithNoCvc(_)
        | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
        | PaymentMethodData::WalletProxy(_)
        | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
        | PaymentMethodData::CardRedirect(_)
        | PaymentMethodData::PayLater(_)
        | PaymentMethodData::BankRedirect(_)
        | PaymentMethodData::BankDebit(_)
        | PaymentMethodData::BankTransfer(_)
        | PaymentMethodData::Crypto(_)
        | PaymentMethodData::MandatePayment
        | PaymentMethodData::Reward
        | PaymentMethodData::RealTimePayment(_)
        | PaymentMethodData::Upi(_)
        | PaymentMethodData::Voucher(_)
        | PaymentMethodData::GiftCard(_)
        | PaymentMethodData::PaymentMethodToken(_)
        | PaymentMethodData::OpenBanking(_)
        | PaymentMethodData::NetworkToken(_)
        | PaymentMethodData::MobilePayment(_) => Err(unimplemented_payment_method(
            SALE_DOC_URL,
            "Only card, Apple Pay and Google Pay payments are implemented for Ecommpay",
        )),
    }
}

fn wallet_source<T: PaymentMethodDataTypes>(
    wallet: &WalletData,
    currency: Currency,
    minor_amount: MinorUnit,
) -> Result<EcommpayPaymentSource<T>, error_stack::Report<IntegrationError>> {
    match wallet {
        WalletData::ApplePay(apple_pay) => match &apple_pay.payment_data {
            ApplePayPaymentData::Encrypted(payment_data) => Ok(
                EcommpayPaymentSource::ApplePayToken(apple_pay_etoken(apple_pay, payment_data)?),
            ),
            ApplePayPaymentData::Decrypted(decrypted) => Ok(EcommpayPaymentSource::ApplePayToken(
                apple_pay_decrypted_etoken(decrypted, currency, minor_amount)?,
            )),
        },
        WalletData::GooglePay(google_pay) => match &google_pay.tokenization_data {
            GpayTokenizationData::Encrypted(encrypted) => Ok(
                EcommpayPaymentSource::GooglePayToken(google_pay_etoken(encrypted)?),
            ),
            GpayTokenizationData::Decrypted(decrypted) => Ok(
                EcommpayPaymentSource::GooglePayToken(google_pay_decrypted_etoken(decrypted)?),
            ),
        },
        WalletData::AliPayQr(_)
        | WalletData::AliPayRedirect(_)
        | WalletData::AliPayHkRedirect(_)
        | WalletData::AliPayHkQr(_)
        | WalletData::AliPayPlusRedirect {}
        | WalletData::BluecodeRedirect {}
        | WalletData::BoostRedirect {}
        | WalletData::AmazonPayRedirect(_)
        | WalletData::MomoRedirect(_)
        | WalletData::KakaoPayRedirect(_)
        | WalletData::GoPayRedirect(_)
        | WalletData::GcashRedirect(_)
        | WalletData::ApplePayRedirect(_)
        | WalletData::ApplePayThirdPartySdk(_)
        | WalletData::DanaRedirect {}
        | WalletData::LinePayRedirect {}
        | WalletData::GrabpayRedirect {}
        | WalletData::GooglePayRedirect(_)
        | WalletData::GooglePayThirdPartySdk(_)
        | WalletData::MbWayRedirect(_)
        | WalletData::MobilePayRedirect(_)
        | WalletData::PaypalRedirect(_)
        | WalletData::PaypalSdk(_)
        | WalletData::Paze(_)
        | WalletData::SamsungPay(_)
        | WalletData::TwintRedirect {}
        | WalletData::VippsRedirect {}
        | WalletData::TouchNGoRedirect(_)
        | WalletData::WeChatPayRedirect(_)
        | WalletData::WeChatPayQr(_)
        | WalletData::CashappQr(_)
        | WalletData::SwishQr(_)
        | WalletData::Mifinity(_)
        | WalletData::RevolutPay(_)
        | WalletData::MbWay(_)
        | WalletData::Satispay(_)
        | WalletData::Wero(_)
        | WalletData::LazyPayRedirect(_)
        | WalletData::Masterpass {}
        | WalletData::PhonePeRedirect(_)
        | WalletData::BillDeskRedirect(_)
        | WalletData::CashfreeRedirect(_)
        | WalletData::PayURedirect(_)
        | WalletData::EaseBuzzRedirect(_)
        | WalletData::PaymayaRedirect(_)
        | WalletData::PayhereRedirect {}
        | WalletData::QwikcilverWalletDirect(_)
        | WalletData::SatispayIntent(_)
        | WalletData::SatispayQr(_)
        | WalletData::Skrill(_)
        | WalletData::Neteller(_)
        | WalletData::PaypayRedirect(_)
        | WalletData::NaverpayRedirect(_)
        | WalletData::TruemoneyWalletRedirect(_)
        | WalletData::TruemoneyWalletQr(_)
        | WalletData::RabbitLinePayRedirect(_)
        | WalletData::RabbitLinePayQr(_) => Err(unimplemented_payment_method(
            SALE_DOC_URL,
            "Ecommpay Gate wallets are implemented for Apple Pay and Google Pay only",
        )),
    }
}

/// Apple Pay PSP decryption (spec "1. Apple Pay — gateway (PSP) decryption"). Hyperswitch
/// carries `paymentData` Base64-encoded; Ecommpay wants the whole Apple Pay token
/// (`paymentData`, `paymentMethod`, `transactionIdentifier`) as a JSON string, not Base64.
/// anything that is not Base64 JSON is refused.
fn apple_pay_etoken(
    apple_pay: &ApplePayWalletData,
    encrypted_payment_data: &str,
) -> Result<EcommpayEtoken, error_stack::Report<IntegrationError>> {
    let invalid_token = |detail: &str| {
        error_stack::report!(IntegrationError::InvalidWalletToken {
            wallet_name: "Apple Pay".to_string(),
            context: context(
                Some("Pass the Apple Pay paymentData exactly as received, Base64-encoded."),
                APPLE_PAY_DOC_URL,
                detail.to_string(),
            ),
        })
    };
    let decoded = BASE64_ENGINE
        .decode(encrypted_payment_data.trim())
        .map_err(|_| invalid_token("Apple Pay payment_data is not valid Base64"))?;
    let payment_data = serde_json::from_slice::<Value>(&decoded)
        .map_err(|_| invalid_token("Apple Pay payment_data does not decode to JSON"))?;
    if !payment_data.is_object() {
        return Err(invalid_token(
            "Apple Pay payment_data does not decode to a JSON object",
        ));
    }
    let token = serde_json::json!({
        "paymentData": payment_data,
        "paymentMethod": {
            "displayName": apple_pay.payment_method.display_name,
            "network": apple_pay.payment_method.network,
            "type": apple_pay.payment_method.pm_type,
        },
        "transactionIdentifier": apple_pay.transaction_identifier,
    });
    let token = serde_json::to_string(&token)
        .map_err(|_| invalid_token("the Apple Pay token could not be serialised"))?;
    Ok(EcommpayEtoken::Encrypted(EcommpayEncryptedEtoken {
        token: Secret::new(token),
        google_tokenization_type: None,
    }))
}

/// Google Pay PSP decryption (spec "2. Google Pay — gateway (PSP) decryption").
/// only a `PAYMENT_GATEWAY` token is accepted; `DIRECT` needs
/// `etoken.google_merchant_id`, which the payment request does not carry.
fn google_pay_etoken(
    encrypted: &GpayEncryptedTokenizationData,
) -> Result<EcommpayEtoken, error_stack::Report<IntegrationError>> {
    if encrypted.token_type != GOOGLE_PAY_PAYMENT_GATEWAY {
        return Err(error_stack::report!(IntegrationError::NotSupported {
            message: "google_tokenization_type DIRECT needs google_merchant_id".to_string(),
            connector: CONNECTOR_NAME,
            context: context(
                Some("Use Google Pay PAYMENT_GATEWAY tokenization with gateway `ecommpay`."),
                GOOGLE_PAY_DOC_URL,
                "Only Google Pay tokens of type PAYMENT_GATEWAY can be sent to Ecommpay; the \
                 payment request has no google_merchant_id for DIRECT tokenization"
                    .to_string(),
            ),
        }));
    }
    if encrypted.token.trim().is_empty() {
        return Err(error_stack::report!(IntegrationError::InvalidWalletToken {
            wallet_name: "Google Pay".to_string(),
            context: context(
                Some("Pass the Google Pay tokenizationData.token exactly as received."),
                GOOGLE_PAY_DOC_URL,
                "Google Pay tokenization_data.token is empty".to_string(),
            ),
        }));
    }
    Ok(EcommpayEtoken::Encrypted(EcommpayEncryptedEtoken {
        // Sent unchanged: Ecommpay decrypts the token as Google Pay issued it.
        token: Secret::new(encrypted.token.clone()),
        google_tokenization_type: Some(EcommpayGoogleTokenizationType::PaymentGateway),
    }))
}

/// Placeholder epoch-millis expiry for a Hyperswitch-decrypted Google Pay token. Ecommpay
/// requires `messageExpiration` to be in the future, but Hyperswitch parses Google's own value
/// and drops it before forwarding to UCS (`GooglePayDecryptedData` has no such field), so it
/// cannot be passed through -- tracked in juspay/hyperswitch#11684. A fixed far-future value is
/// sent, as paypal and paysafe already do, rather than a clock-derived one: nothing here knows
/// the token's real validity, and a constant keeps the transformer deterministic.
const GOOGLE_PAY_MESSAGE_EXPIRATION_MS: i64 = 9_999_999_999_999;

fn decrypted_wallet_field(
    field_name: &'static str,
    detail: &str,
) -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::MissingRequiredField {
        field_name,
        context: context(
            Some("Supply the decrypted wallet token data and retry."),
            GOOGLE_PAY_DOC_URL,
            detail.to_string(),
        ),
    })
}

/// Hyperswitch-decrypted Google Pay (`etoken.decrypted_token`, spec "3. Apple Pay / Google Pay
/// — Hyperswitch decryption"). A token with a device cryptogram is `CRYPTOGRAM_3DS`; one
/// without is `PAN_ONLY`, which Ecommpay may route through 3-D Secure.
fn google_pay_decrypted_etoken(
    decrypted: &GooglePayDecryptedData,
) -> Result<EcommpayEtoken, error_stack::Report<IntegrationError>> {
    if decrypted
        .application_primary_account_number
        .peek()
        .trim()
        .is_empty()
    {
        return Err(decrypted_wallet_field(
            "application_primary_account_number",
            "Ecommpay requires paymentMethodDetails.pan (the decrypted Google Pay card number)",
        ));
    }
    let year = decrypted.get_four_digit_expiry_year().map_err(|_| {
        invalid_format(
            "card_exp_year",
            "Google Pay card_exp_year must be a two- or four-digit year".to_string(),
        )
    })?;
    let expiration_year = utils::parse_expiry_year_four_digit(year.peek(), "card_exp_year")?;
    let expiration_month =
        utils::parse_expiry_month(decrypted.card_exp_month.peek(), "card_exp_month")?;
    let cryptogram = non_empty_secret(decrypted.cryptogram.clone());
    let auth_method = if cryptogram.is_some() {
        EcommpayGoogleAuthMethod::Cryptogram3ds
    } else {
        EcommpayGoogleAuthMethod::PanOnly
    };
    Ok(EcommpayEtoken::GoogleDecrypted(
        EcommpayGoogleDecryptedEtoken {
            google_gateway_type: "gateway",
            google_gateway_id: "ecommpay",
            google_tokenization_type: EcommpayGoogleTokenizationType::PaymentGateway,
            decrypted_token: EcommpayGoogleDecryptedToken {
                message_expiration: GOOGLE_PAY_MESSAGE_EXPIRATION_MS,
                payment_method_details: EcommpayGooglePaymentMethodDetails {
                    pan: decrypted.application_primary_account_number.clone(),
                    expiration_month: Secret::new(expiration_month),
                    expiration_year: Secret::new(expiration_year),
                    eci_indicator: non_empty(decrypted.eci_indicator.clone()),
                    cryptogram,
                    auth_method,
                },
            },
        },
    ))
}

/// The last day of a month, for Apple Pay's `YYMMDD` expiry (the token carries only the month).
fn last_day_of_month(year: u16, month: u8) -> u8 {
    match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Hyperswitch-decrypted Apple Pay (`etoken.decrypted_token`, spec "3. Apple Pay / Google Pay —
/// Hyperswitch decryption").
fn apple_pay_decrypted_etoken(
    decrypted: &ApplePayDecryptedData,
    currency: Currency,
    minor_amount: MinorUnit,
) -> Result<EcommpayEtoken, error_stack::Report<IntegrationError>> {
    if decrypted
        .application_primary_account_number
        .peek()
        .trim()
        .is_empty()
    {
        return Err(decrypted_wallet_field(
            "application_primary_account_number",
            "Ecommpay requires applicationPrimaryAccountNumber (the decrypted Apple Pay card number)",
        ));
    }
    let year = utils::parse_expiry_year_four_digit(
        decrypted.get_four_digit_expiry_year().peek(),
        "application_expiration_year",
    )?;
    let month = utils::parse_expiry_month(
        decrypted.application_expiration_month.peek(),
        "application_expiration_month",
    )?;
    let application_expiration_date = format!(
        "{:02}{month:02}{:02}",
        year % 100,
        last_day_of_month(year, month)
    );
    let online_payment_cryptogram = non_empty_secret(Some(
        decrypted.payment_data.online_payment_cryptogram.clone(),
    ))
    .ok_or_else(|| {
        decrypted_wallet_field(
            "online_payment_cryptogram",
            "Ecommpay requires paymentData.onlinePaymentCryptogram",
        )
    })?;
    // Without it Ecommpay accepts the call but never registers the sale (checked on the
    // sandbox), so a missing value is refused up front.
    let device_manufacturer_identifier =
        non_empty_secret(decrypted.device_manufacturer_identifier.clone()).ok_or_else(|| {
            decrypted_wallet_field(
                "device_manufacturer_identifier",
                "Ecommpay requires deviceManufacturerIdentifier on a decrypted Apple Pay token",
            )
        })?;
    Ok(EcommpayEtoken::AppleDecrypted(
        EcommpayAppleDecryptedEtoken {
            token_type: "apple",
            decrypted_token: EcommpayAppleDecryptedToken {
                application_primary_account_number: decrypted
                    .application_primary_account_number
                    .clone(),
                application_expiration_date: Secret::new(application_expiration_date),
                currency_code: currency.iso_4217().to_string(),
                transaction_amount: minor_amount,
                payment_data_type: "3DSecure",
                device_manufacturer_identifier,
                payment_data: EcommpayApplePaymentData {
                    online_payment_cryptogram,
                    eci_indicator: non_empty(decrypted.payment_data.eci_indicator.clone()),
                },
            },
        },
    ))
}

/// Request half of AVS (requirement row 20): sent only when both inputs are present.
fn build_avs_data(common: &PaymentFlowData) -> Option<EcommpayAvsData> {
    Some(EcommpayAvsData {
        avs_post_code: non_empty_secret(common.get_optional_billing_zip())?,
        avs_street_address: non_empty_secret(common.get_optional_billing_line1())?,
    })
}

/// `merchant.descriptor` (requirement row 28).
fn build_merchant<T: PaymentMethodDataTypes>(
    request: &PaymentsAuthorizeData<T>,
) -> Result<Option<EcommpayMerchant>, error_stack::Report<IntegrationError>> {
    let Some(descriptor) = non_empty(
        request
            .billing_descriptor
            .as_ref()
            .and_then(|descriptor| descriptor.statement_descriptor.clone()),
    ) else {
        return Ok(None);
    };
    let length = descriptor.chars().count();
    if length > MAX_ID_LENGTH {
        return Err(invalid_format(
            "billing_descriptor.statement_descriptor",
            format!("merchant.descriptor is limited to 255 characters, got {length}"),
        ));
    }
    if descriptor
        .chars()
        .any(|c| FORBIDDEN_DESCRIPTOR_CHARS.contains(&c))
    {
        return Err(invalid_format(
            "billing_descriptor.statement_descriptor",
            "merchant.descriptor must not contain any of ! @ & ~ № { } | < > [ ]".to_string(),
        ));
    }
    Ok(Some(EcommpayMerchant { descriptor }))
}

/// `receipt_data` (requirement row 27). Each position's `amount` is the line
/// total, unit amount × quantity, computed with checked arithmetic.
fn build_receipt_data<T: PaymentMethodDataTypes>(
    request: &PaymentsAuthorizeData<T>,
    common: &PaymentFlowData,
) -> Result<Option<EcommpayReceiptData>, error_stack::Report<IntegrationError>> {
    let l2_l3 = common.l2_l3_data.as_deref();
    let order_details = common.order_details.as_ref().or_else(|| {
        l2_l3
            .and_then(|data| data.order_info.as_ref())
            .and_then(|info| info.order_details.as_ref())
    });
    let lines: &[_] = order_details.map_or(&[], Vec::as_slice);
    if lines.len() > MAX_RECEIPT_POSITIONS {
        return Err(invalid_format(
            "order_details",
            format!(
                "receipt_data.positions holds at most 300 lines, got {}; lines are never dropped \
                 silently",
                lines.len()
            ),
        ));
    }
    let positions = lines
        .iter()
        .map(|line| {
            let line_total = line
                .amount
                .get_amount_as_i64()
                .checked_mul(i64::from(line.quantity))
                .ok_or_else(|| {
                    invalid_format(
                        "order_details",
                        "order_details amount x quantity overflows".to_string(),
                    )
                })?;
            let description = non_empty(Some(line.product_name.clone()));
            let description_length = description
                .as_deref()
                .map_or(0, |text| text.chars().count());
            if description_length > MAX_ID_LENGTH {
                return Err(too_long(
                    "order_details.product_name",
                    MAX_ID_LENGTH,
                    description_length,
                ));
            }
            Ok(EcommpayReceiptPosition {
                amount: MinorUnit::new(line_total),
                quantity: line.quantity,
                description,
                tax_amount: line.total_tax_amount,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    // A zero tax is the gRPC default for "no tax" and is not sent.
    let total_tax_amount = l2_l3
        .and_then(|data| data.tax_info.as_ref())
        .and_then(|tax| tax.order_tax_amount)
        .or(request.order_tax_amount)
        .filter(|amount| amount.get_amount_as_i64() > 0);
    if positions.is_empty() && total_tax_amount.is_none() {
        return Ok(None);
    }
    Ok(Some(EcommpayReceiptData {
        positions,
        total_tax_amount,
    }))
}

/// External 3DS result (requirement row 10).
fn build_authentication_data(
    data: &AuthenticationData,
) -> Result<EcommpayAuthenticationData, error_stack::Report<IntegrationError>> {
    let authentication_status = match &data.trans_status {
        Some(TransactionStatus::Success) => "Y",
        Some(TransactionStatus::NotVerified) => "A",
        Some(TransactionStatus::VerificationNotPerformed) => "U",
        Some(
            status @ (TransactionStatus::Failure
            | TransactionStatus::Rejected
            | TransactionStatus::ChallengeRequired
            | TransactionStatus::ChallengeRequiredDecoupledAuthentication
            | TransactionStatus::InformationOnly
            | TransactionStatus::SecurePaymentConfirmationRequired),
        ) => {
            return Err(invalid_format(
                "authentication_data.trans_status",
                format!(
                    "Ecommpay accepts an external 3DS result only with authentication_status Y, \
                     A or U; got {status:?}"
                ),
            ));
        }
        None => {
            return Err(missing_field(
                "authentication_data.trans_status",
                "authentication_data.authentication_status is required for an external 3DS \
                 result",
            ));
        }
    };
    let cavv = non_empty_secret(data.cavv.clone());
    let eci = non_empty(data.eci.clone());
    if matches!(authentication_status, "Y" | "A") {
        if cavv.is_none() {
            return Err(missing_field(
                "authentication_data.cavv",
                "authentication_data.cavv is required when authentication_status is Y or A",
            ));
        }
        if eci.is_none() {
            return Err(missing_field(
                "authentication_data.eci",
                "authentication_data.eci is required when authentication_status is Y or A",
            ));
        }
    }
    let xid = non_empty(data.transaction_id.clone())
        .or_else(|| non_empty(data.threeds_server_transaction_id.clone()))
        .ok_or_else(|| {
            missing_field(
                "authentication_data.transaction_id",
                "authentication_data.xid is required by Ecommpay; supply transaction_id or \
                 threeds_server_transaction_id",
            )
        })?;
    let threeds_version = data.message_version.as_ref().map(|version| {
        if version.get_major() == 2 {
            "3ds_2".to_string()
        } else {
            "3ds_1".to_string()
        }
    });
    Ok(EcommpayAuthenticationData {
        cavv,
        eci,
        ds_operation_id: non_empty(data.ds_trans_id.clone()),
        threeds_version,
        threeds_full_version: data.message_version.as_ref().map(ToString::to_string),
        xid,
        authentication_status: authentication_status.to_string(),
    })
}

/// COF registration on a customer-initiated purchase (requirement row 1, platform storage).
fn build_recurring<T: PaymentMethodDataTypes>(
    request: &PaymentsAuthorizeData<T>,
) -> Option<EcommpayRecurring> {
    (request.setup_future_usage == Some(FutureUsage::OffSession)).then(|| {
        let recurring_type = match request.mit_category {
            Some(MitCategory::Recurring | MitCategory::Subscription | MitCategory::Installment) => {
                "R"
            }
            Some(MitCategory::Unscheduled | MitCategory::Resubmission) | None => "U",
        };
        EcommpayRecurring {
            register: true,
            recurring_type: recurring_type.to_string(),
        }
    })
}

/// The 3DS completion body. `cres` (3DS 2) wins; otherwise
/// `PaRes` (+ `MD`) for 3DS 1. Keys are matched case-insensitively; values are never logged.
fn build_three_ds_result<T: PaymentMethodDataTypes>(
    request: &PaymentsAuthorizeData<T>,
    auth: &EcommpayAuthType,
    payment_id: String,
) -> Result<EcommpayThreeDsResultRequest, error_stack::Report<IntegrationError>> {
    let payload = request
        .redirect_response
        .as_ref()
        .and_then(|response| response.payload.clone())
        .map(ExposeInterface::expose);
    let pick = |name: &str| {
        payload
            .as_ref()
            .and_then(Value::as_object)
            .and_then(|fields| {
                fields
                    .iter()
                    .find(|(key, _)| key.eq_ignore_ascii_case(name))
                    .and_then(|(_, value)| value.as_str())
            })
            .and_then(|value| non_empty(Some(value.to_string())))
            .map(Secret::new)
    };
    let (cres, pares, md) = match (pick("cres"), pick("pares")) {
        (Some(cres), _) => (Some(cres), None, None),
        (None, Some(pares)) => (None, Some(pares), pick("md")),
        (None, None) => {
            return Err(error_stack::report!(
                IntegrationError::MissingRequiredField {
                    field_name: "redirect_response.payload.cres",
                    context: context(
                        Some("Forward the ACS post-back (cres, or PaRes and MD) unchanged."),
                        THREE_DS_DOC_URL,
                        "empty ACS post-back (abandoned challenge?)".to_string(),
                    ),
                }
            ));
        }
    };
    Ok(EcommpayThreeDsResultRequest {
        general: EcommpayGeneral {
            project_id: auth.project_id.clone(),
            payment_id,
            signature: None,
            merchant_callback_url: None,
        },
        cres,
        pares,
        md,
    })
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<EcommpayAcceptanceResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<EcommpayAcceptanceResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        // Identifier integrity: the acceptance echoes general.payment_id; a different value
        // would bind this attempt to someone else's payment.
        let sent = &item
            .router_data
            .resource_common_data
            .connector_request_reference_id;
        if &response.payment_id != sent {
            return Err(error_stack::report!(utils::response_deserialization_fail(
                item.http_code,
                "Ecommpay acceptance payment_id does not match the general.payment_id sent",
            )));
        }
        let status = acceptance_status(response.status);
        // The path family the payment was created on, for Capture / Void / Refund. The same
        // function picks the Authorize URL.
        //
        // Only the initial sale/auth leg may write this. On the 3DS completion leg Hyperswitch
        // re-enters Authorize with a Token payment method (the wallet is gone), so
        // `authorize_route` would fall to its `Card` arm and overwrite the stored
        // `applepay`/`googlepay` route -- sending a later capture/void/refund of a 3DS'd wallet
        // payment to `/v2/payment/card/*`. Leaving it unset keeps what the first leg stored.
        let route = authorize_route(&item.router_data.request.payment_method_data);
        let connector_metadata = (!is_three_ds_completion(&item.router_data.request))
            .then(|| authorize_feature_data(route, &response.payment_id))
            .flatten();
        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(response.payment_id.clone()),
                redirection_data: None,
                connector_metadata,
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(response.payment_id),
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

// =============================================================================
// SetupMandate
// =============================================================================

/// `POST /v2/payment/card/account_verification` body: a zero-amount card verification that
/// registers the card for COF purchases on the platform (`recurring.register`).
#[derive(Debug, Clone, Serialize)]
pub struct EcommpayAccountVerificationRequest<T: PaymentMethodDataTypes> {
    pub general: EcommpayGeneral,
    pub customer: EcommpayCustomer,
    pub payment: EcommpayPaymentInfo,
    pub return_url: EcommpayReturnUrl,
    /// Never sent: with acs_return_url the Gate keeps 3DS data out of the status response.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acs_return_url: Option<EcommpayAcsReturnUrl>,
    pub card: EcommpayCard<T>,
    pub recurring: EcommpayRecurring,
}

/// The verification acceptance is the same `GateSuccessResponse` as every payment-processing
/// call; the alias gives the SetupMandate flow its own name in the connector macros.
pub type EcommpaySetupMandateResponse = EcommpayAcceptanceResponse;

fn setup_mandate_unimplemented_payment_method() -> error_stack::Report<IntegrationError> {
    unimplemented_payment_method(
        ACCOUNT_VERIFICATION_DOC_URL,
        "Only card account verification is implemented for Ecommpay SetupMandate",
    )
}

impl<T: PaymentMethodDataTypes + fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EcommpayRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for EcommpayAccountVerificationRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: EcommpayRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        let common = &router_data.resource_common_data;

        // Payment-method arms: card only; every other arm is refused before any request is
        // built (the wallet account_verification routes exist but are not in scope).
        let card = match &request.payment_method_data {
            PaymentMethodData::Card(card) => build_card(card)?,
            PaymentMethodData::Wallet(_)
            | PaymentMethodData::CardWithNoCvc(_)
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
            | PaymentMethodData::WalletProxy(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
            | PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::PayLater(_)
            | PaymentMethodData::BankRedirect(_)
            | PaymentMethodData::BankDebit(_)
            | PaymentMethodData::BankTransfer(_)
            | PaymentMethodData::Crypto(_)
            | PaymentMethodData::MandatePayment
            | PaymentMethodData::Reward
            | PaymentMethodData::RealTimePayment(_)
            | PaymentMethodData::Upi(_)
            | PaymentMethodData::Voucher(_)
            | PaymentMethodData::GiftCard(_)
            | PaymentMethodData::PaymentMethodToken(_)
            | PaymentMethodData::OpenBanking(_)
            | PaymentMethodData::NetworkToken(_)
            | PaymentMethodData::MobilePayment(_) => {
                return Err(setup_mandate_unimplemented_payment_method())
            }
        };

        // customer.id is required, and every later COF debit must reuse it.
        let customer_id = required_customer_id(
            common.customer_id.as_ref().or(request.customer_id.as_ref()),
            "Ecommpay requires customer.id on account verification; the same id must be \
                 sent on every later COF purchase",
        )?;

        // customer.ip_address is required.
        let ip_address = request
            .browser_info
            .as_ref()
            .and_then(|info| info.ip_address)
            .map(|ip| Secret::<String, IpAddress>::new(ip.to_string()))
            .ok_or_else(|| {
                missing_field(
                    "browser_info.ip_address",
                    "Ecommpay requires customer.ip_address on account verification",
                )
            })?;

        // 3-D Secure may interpose on the verification (the sandbox forces
        // it). The hosted acs page posts PaRes+MD to term_url = return_url.success, which is
        // the complete-authorize URL (Authorize re-entry -> 3ds_result at amount 0) when given;
        // router_return_url is required for return_url.decline.
        let complete_authorize_url = non_empty(request.complete_authorize_url.clone());
        let router_return_url = non_empty(request.router_return_url.clone()).ok_or_else(|| {
            missing_field(
                "return_url",
                "Ecommpay may require 3-D Secure on account verification; return_url.success / \
                 decline are needed to bring the customer back",
            )
        })?;

        // general.payment_id is 1-255 characters.
        let payment_id = payment_id(common)?;
        let auth = EcommpayAuthType::try_from(&router_data.connector_config)?;

        // payment.amount must be 0 on account verification (AccountVerificationPaymentInfo:
        // min 0, max 0). A requested non-zero amount cannot be charged on this route, so it is
        // refused rather than quietly replaced with 0 and reported as a success.
        if let Some(requested) = request
            .money
            .as_ref()
            .map(|money| money.amount().get_amount_as_i64())
            .filter(|minor_amount| *minor_amount != 0)
        {
            return Err(error_stack::report!(IntegrationError::NotSupported {
                message: "A non-zero amount on SetupMandate".to_string(),
                connector: CONNECTOR_NAME,
                context: context(
                    Some(
                        "Use SetupMandate with a zero amount to verify the account, then charge \
                         the mandate with RepeatPayment.",
                    ),
                    ACCOUNT_VERIFICATION_DOC_URL,
                    format!(
                        "Ecommpay account verification is always zero-amount \
                         (AccountVerificationPaymentInfo.amount: min 0, max 0); the requested \
                         {requested} minor units cannot be charged on this route"
                    ),
                ),
            }));
        }

        let customer = build_customer(
            request.browser_info.as_ref(),
            request.email.clone(),
            common,
            customer_id,
            ip_address,
        )?;

        // COF type from the intended MIT category (same mapping as a COF-registering purchase).
        let recurring_type = match request.mit_category {
            Some(MitCategory::Recurring | MitCategory::Subscription | MitCategory::Installment) => {
                "R"
            }
            Some(MitCategory::Unscheduled | MitCategory::Resubmission) | None => "U",
        };

        let mut body = Self {
            general: EcommpayGeneral {
                project_id: auth.project_id.clone(),
                payment_id,
                signature: None,
                merchant_callback_url: non_empty(request.webhook_url.clone()),
            },
            customer,
            payment: EcommpayPaymentInfo {
                amount: MinorUnit::zero(),
                currency: request.currency,
                description: description(common),
            },
            return_url: EcommpayReturnUrl {
                success: complete_authorize_url.unwrap_or_else(|| router_return_url.clone()),
                decline: router_return_url,
            },
            acs_return_url: None,
            card,
            recurring: EcommpayRecurring {
                register: true,
                recurring_type: recurring_type.to_string(),
            },
        };
        body.general.signature = Some(sign_request(&body, &auth.secret_key)?);
        Ok(body)
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<EcommpaySetupMandateResponse, Self>>
    for RouterDataV2<
        SetupMandate,
        PaymentFlowData,
        SetupMandateRequestData<T>,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<EcommpaySetupMandateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        // Identifier integrity: the acceptance echoes general.payment_id.
        let sent = &item
            .router_data
            .resource_common_data
            .connector_request_reference_id;
        if &response.payment_id != sent {
            return Err(error_stack::report!(utils::response_deserialization_fail(
                item.http_code,
                "Ecommpay acceptance payment_id does not match the general.payment_id sent",
            )));
        }
        // An acceptance is never the verification result: the status is Pending, and the
        // mandate id (`recurring.id`) is only returned by the status request / callback, which
        // PSync and the webhook surface. Never Charged here.
        let status = acceptance_status(response.status);
        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(response.payment_id.clone()),
                redirection_data: None,
                connector_metadata: None,
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(response.payment_id),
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

// =============================================================================
// RepeatPayment
// =============================================================================

const COF_PURCHASE_DOC_URL: &str = "https://developers.ecommpay.com/en/en_Gate__cof_purchase.html";
/// `card.scheme_id` matches `^[a-zA-Z0-9 ]{1,15}$`.
const MAX_SCHEME_ID_LENGTH: usize = 15;
/// `card.transaction_link_id` (Mastercard TLID) is exactly 22 characters.
const TRANSACTION_LINK_ID_LENGTH: usize = 22;

/// The Gate call a RepeatPayment is sent as. `get_url` and the body builder both derive it
/// from [`repeat_payment_operation`], so the endpoint and the body cannot disagree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EcommpayRepeatPaymentOperation {
    /// Platform-stored COF debit by `recurring.id`.
    Recurring,
    /// Merchant-stored COF debit (NTID-based MIT), one-step.
    StoredCardSale,
    /// Merchant-stored COF debit (NTID-based MIT), two-step (hold, then Capture).
    StoredCardAuth,
}

impl EcommpayRepeatPaymentOperation {
    pub fn path(self) -> &'static str {
        match self {
            Self::Recurring => "/v2/payment/card/recurring",
            Self::StoredCardSale => "/v2/payment/card/sale",
            Self::StoredCardAuth => "/v2/payment/card/auth",
        }
    }
}

fn repeat_capture_not_supported(detail: String) -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::CaptureMethodNotSupported {
        context: context(
            Some("Use capture_method AUTOMATIC for a COF debit by recurring.id."),
            COF_PURCHASE_DOC_URL,
            detail,
        ),
    })
}

fn network_token_mit_not_supported() -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::NotSupported {
        message: "Network-token merchant-initiated payments (NetworkTokenWithNTI)".to_string(),
        connector: CONNECTOR_NAME,
        context: context(
            Some("Charge the mandate by connector_mandate_id (recurring.id) or by card + NTID."),
            COF_PURCHASE_DOC_URL,
            "Ecommpay RepeatPayment is implemented for platform-stored COF (recurring.id) and \
             merchant-stored card COF (scheme_id) only"
                .to_string(),
        ),
    })
}

/// Selects the Gate call, refusing what Ecommpay cannot do before any request is built:
/// multiple / scheduled capture, manual capture of a `recurring.id` debit
/// (`/v2/payment/card/recurring` has no hold variant) and the network-token MIT arm.
pub fn repeat_payment_operation<T: PaymentMethodDataTypes>(
    request: &RepeatPaymentData<T>,
) -> Result<EcommpayRepeatPaymentOperation, error_stack::Report<IntegrationError>> {
    let manual = match request.capture_method {
        Some(CaptureMethod::Manual) => true,
        Some(CaptureMethod::Automatic | CaptureMethod::SequentialAutomatic) | None => false,
        Some(method @ (CaptureMethod::ManualMultiple | CaptureMethod::Scheduled)) => {
            return Err(repeat_capture_not_supported(format!(
                "Ecommpay COF debits are one-step (sale/recurring) or auth + capture only; \
                 capture_method {method} is not supported"
            )));
        }
    };
    match &request.mandate_reference {
        MandateReferenceId::ConnectorMandateId(_) => {
            if manual {
                return Err(repeat_capture_not_supported(
                    "POST /v2/payment/card/recurring always debits; Ecommpay documents no \
                     authorisation-only variant of a platform-stored COF debit"
                        .to_string(),
                ));
            }
            Ok(EcommpayRepeatPaymentOperation::Recurring)
        }
        MandateReferenceId::NetworkMandateId(_) => Ok(if manual {
            EcommpayRepeatPaymentOperation::StoredCardAuth
        } else {
            EcommpayRepeatPaymentOperation::StoredCardSale
        }),
        MandateReferenceId::NetworkTokenWithNTI(_) => Err(network_token_mit_not_supported()),
    }
}

/// `recurring` object of a platform-stored COF debit.
#[derive(Debug, Clone, Serialize)]
pub struct EcommpayRecurringId {
    /// The debiting-series id returned for the COF registration (an integer on the wire).
    pub id: u64,
}

/// `POST /v2/payment/card/recurring` body (platform-stored COF debit).
#[derive(Debug, Clone, Serialize)]
pub struct EcommpayRecurringRequest {
    pub general: EcommpayGeneral,
    pub customer: EcommpayCustomer,
    pub payment: EcommpayPaymentInfo,
    pub recurring: EcommpayRecurringId,
}

/// RepeatPayment body: a `recurring.id` debit, or a merchant-stored card debit on
/// `sale`/`auth` (`card.stored_card_type` + `card.scheme_id`).
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum EcommpayRepeatPaymentRequest<T: PaymentMethodDataTypes> {
    Recurring(Box<EcommpayRecurringRequest>),
    StoredCard(Box<EcommpayPaymentRequest<T>>),
}

/// The COF debit acceptance is the same `GateSuccessResponse` as every payment-processing
/// call; the alias gives the RepeatPayment flow its own name in the connector macros.
pub type EcommpayRepeatPaymentResponse = EcommpayAcceptanceResponse;

/// `recurring.id` is the connector mandate id, an integer.
fn recurring_id(
    connector_mandate_id: Option<String>,
) -> Result<u64, error_stack::Report<IntegrationError>> {
    let id = non_empty(connector_mandate_id).ok_or_else(|| {
        error_stack::report!(IntegrationError::MissingConnectorMandateID {
            context: context(
                Some(
                    "Pass the recurring.id of the COF registration (SetupMandate status or \
                     callback) as connector_mandate_id.",
                ),
                COF_PURCHASE_DOC_URL,
                "Ecommpay requires recurring.id on a platform-stored COF debit".to_string(),
            ),
        })
    })?;
    id.parse::<u64>().map_err(|_| {
        invalid_format(
            "connector_mandate_id",
            "recurring.id is an integer; connector_mandate_id is not a non-negative integer"
                .to_string(),
        )
    })
}

/// `card` of a merchant-stored COF debit.
fn stored_card<T: PaymentMethodDataTypes>(
    request: &RepeatPaymentData<T>,
    reference: &NetworkMandateIdRef,
    operation: EcommpayRepeatPaymentOperation,
) -> Result<EcommpayStoredCard<T>, error_stack::Report<IntegrationError>> {
    // The merchant stores the card, so the debit carries it.
    let (pan, exp_month, exp_year, card_holder) = match &request.payment_method_data {
        PaymentMethodData::CardDetailsForNetworkTransactionId(card) => (
            card.card_number.clone(),
            card.card_exp_month.clone(),
            card.get_expiry_year_4_digit(),
            card.card_holder_name.clone(),
        ),
        PaymentMethodData::Card(card) => (
            card.card_number.clone(),
            card.card_exp_month.clone(),
            card.get_expiry_year_4_digit(),
            card.card_holder_name.clone(),
        ),
        PaymentMethodData::Wallet(_)
        | PaymentMethodData::CardWithNoCvc(_)
        | PaymentMethodData::WalletProxy(_)
        | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
        | PaymentMethodData::CardRedirect(_)
        | PaymentMethodData::PayLater(_)
        | PaymentMethodData::BankRedirect(_)
        | PaymentMethodData::BankDebit(_)
        | PaymentMethodData::BankTransfer(_)
        | PaymentMethodData::Crypto(_)
        | PaymentMethodData::MandatePayment
        | PaymentMethodData::Reward
        | PaymentMethodData::RealTimePayment(_)
        | PaymentMethodData::Upi(_)
        | PaymentMethodData::Voucher(_)
        | PaymentMethodData::GiftCard(_)
        | PaymentMethodData::PaymentMethodToken(_)
        | PaymentMethodData::OpenBanking(_)
        | PaymentMethodData::NetworkToken(_)
        | PaymentMethodData::MobilePayment(_) => {
            return Err(missing_field(
                "payment_method_data.card",
                "A merchant-stored COF debit (network transaction id) needs the stored card: \
                 card.pan, card.year and card.month",
            ));
        }
    };

    // An absent NTID is refused, never dropped; values are never logged.
    let scheme_id = reference.network_transaction_id.as_str();
    if scheme_id.trim().is_empty() {
        return Err(missing_field(
            "network_transaction_id",
            "Ecommpay requires card.scheme_id (the network transaction id of the COF \
             registration) on a merchant-stored COF debit",
        ));
    }
    if scheme_id.chars().count() > MAX_SCHEME_ID_LENGTH
        || !scheme_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == ' ')
    {
        return Err(invalid_format(
            "network_transaction_id",
            "card.scheme_id must match ^[a-zA-Z0-9 ]{1,15}$".to_string(),
        ));
    }
    let transaction_link_id = non_empty(reference.transaction_link_id.clone());
    if let Some(link_id) = &transaction_link_id {
        let length = link_id.chars().count();
        if length != TRANSACTION_LINK_ID_LENGTH {
            return Err(invalid_format(
                "network_transaction_id",
                format!(
                    "card.transaction_link_id (Mastercard TLID) must be exactly 22 characters, \
                     got {length}"
                ),
            ));
        }
    }

    let year = utils::parse_expiry_year_four_digit(exp_year.peek(), "card_exp_year")?;
    let month = utils::parse_expiry_month(exp_month.peek(), "card_exp_month")?;
    let card_holder = within_limit(
        non_empty_secret(card_holder),
        "card.card_holder",
        MAX_ID_LENGTH,
    )?;

    // `/v2/payment/card/auth` accepts on-demand (4) only; a one-step debit is regular (6) for
    // a scheduled series and on-demand (4) otherwise.
    let stored_card_type = match operation {
        EcommpayRepeatPaymentOperation::StoredCardAuth => EcommpayStoredCardType::OnDemand,
        EcommpayRepeatPaymentOperation::StoredCardSale
        | EcommpayRepeatPaymentOperation::Recurring => match request.mit_category {
            Some(MitCategory::Recurring | MitCategory::Subscription | MitCategory::Installment) => {
                EcommpayStoredCardType::Regular
            }
            Some(MitCategory::Unscheduled | MitCategory::Resubmission) | None => {
                EcommpayStoredCardType::OnDemand
            }
        },
    };

    Ok(EcommpayStoredCard {
        pan,
        year: Secret::new(year),
        month: Secret::new(month),
        card_holder,
        stored_card_type,
        scheme_id: Secret::new(scheme_id.to_string()),
        transaction_link_id: transaction_link_id.map(Secret::new),
    })
}

impl<T: PaymentMethodDataTypes + fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EcommpayRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for EcommpayRepeatPaymentRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: EcommpayRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        let common = &router_data.resource_common_data;

        // Refuses what Ecommpay cannot do: multiple / scheduled capture, manual capture of
        // a recurring.id debit, and the network-token MIT arm.
        let operation = repeat_payment_operation(request)?;

        // PaymentInfoRecurring amount >= 1 minor unit.
        let minor_amount = request.money.amount().get_amount_as_i64();
        if minor_amount <= 0 {
            return Err(invalid_format(
                "amount",
                format!(
                    "payment.amount must be a positive integer in minor units, got {minor_amount}"
                ),
            ));
        }

        // customer.id must be the id the card was registered under.
        let customer_id = required_customer_id(
            common.customer_id.as_ref().or(request
                .customer
                .as_ref()
                .and_then(|customer| customer.customer_id.as_ref())),
            "Ecommpay requires customer.id on a COF debit, equal to the customer id of the \
                 COF registration",
        )?;

        // customer.ip_address is required.
        let ip_address = request
            .browser_info
            .as_ref()
            .and_then(|info| info.ip_address)
            .map(|ip| Secret::<String, IpAddress>::new(ip.to_string()))
            .ok_or_else(|| {
                missing_field(
                    "browser_info.ip_address",
                    "Ecommpay requires customer.ip_address on a COF debit",
                )
            })?;

        // Arm-specific guards, still before any request is built.
        enum Instrument<T: PaymentMethodDataTypes> {
            Recurring(u64),
            StoredCard(EcommpayStoredCard<T>),
        }
        let instrument = match &request.mandate_reference {
            MandateReferenceId::ConnectorMandateId(reference) => {
                Instrument::Recurring(recurring_id(reference.get_connector_mandate_id())?)
            }
            MandateReferenceId::NetworkMandateId(reference) => {
                Instrument::StoredCard(stored_card(request, reference, operation)?)
            }
            MandateReferenceId::NetworkTokenWithNTI(_) => {
                return Err(network_token_mit_not_supported())
            }
        };

        // A new general.payment_id per debit; recurring.id is the series, not the payment.
        let payment_id = payment_id(common)?;
        let auth = EcommpayAuthType::try_from(&router_data.connector_config)?;
        let amount = item
            .connector
            .amount_converter
            .convert(&request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: context(
                    None,
                    COF_PURCHASE_DOC_URL,
                    "Failed to convert the amount into Ecommpay minor units".to_string(),
                ),
            })?;

        let general = EcommpayGeneral {
            project_id: auth.project_id.clone(),
            payment_id,
            signature: None,
            merchant_callback_url: non_empty(request.webhook_url.clone()),
        };
        // RepeatPayment is merchant-initiated: no browser, address or contact data is sent.
        let customer = EcommpayCustomer {
            id: customer_id,
            ip_address,
            ..Default::default()
        };
        let payment = EcommpayPaymentInfo {
            amount,
            currency: request.money.currency(),
            description: description(common),
        };

        match instrument {
            Instrument::Recurring(id) => {
                let mut body = EcommpayRecurringRequest {
                    general,
                    customer,
                    payment,
                    recurring: EcommpayRecurringId { id },
                };
                body.general.signature = Some(sign_request(&body, &auth.secret_key)?);
                Ok(Self::Recurring(Box::new(body)))
            }
            Instrument::StoredCard(card) => {
                let mut body = EcommpayPaymentRequest {
                    general,
                    customer,
                    payment,
                    return_url: None,
                    acs_return_url: None,
                    card: Some(EcommpayPaymentCard::StoredCard(card)),
                    etoken: None,
                    avs_data: None,
                    merchant: None,
                    receipt_data: None,
                    authentication_data: None,
                    recurring: None,
                };
                body.general.signature = Some(sign_request(&body, &auth.secret_key)?);
                Ok(Self::StoredCard(Box::new(body)))
            }
        }
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<EcommpayRepeatPaymentResponse, Self>>
    for RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<EcommpayRepeatPaymentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        // Identifier integrity: the acceptance echoes the new general.payment_id of this debit.
        let sent = &item
            .router_data
            .resource_common_data
            .connector_request_reference_id;
        if &response.payment_id != sent {
            return Err(error_stack::report!(utils::response_deserialization_fail(
                item.http_code,
                "Ecommpay acceptance payment_id does not match the general.payment_id sent",
            )));
        }
        // An acceptance is never the debit result: Pending until PSync or the callback reports
        // the operation outcome.
        let status = acceptance_status(response.status);
        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(response.payment_id.clone()),
                redirection_data: None,
                connector_metadata: None,
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(response.payment_id),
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

// =============================================================================
// Capture
// =============================================================================

/// `payment` object of a capture: the amount to debit from the hold and its currency.
#[derive(Debug, Clone, Serialize)]
pub struct EcommpayCapturePayment {
    pub amount: MinorUnit,
    pub currency: Currency,
}

/// The capture acceptance is the same `GateSuccessResponse` as every payment-processing call;
/// the alias gives the Capture flow its own name in the connector macros.
pub type EcommpayCaptureResponse = EcommpayAcceptanceResponse;

/// `POST /v2/payment/{card|applepay|googlepay}/capture` body.
///
/// `payment.amount` is always sent: the Gate treats an amount equal to the hold as a
/// full capture and a smaller one as a partial capture, so one body shape covers both and no
/// full-vs-partial routing decision is made here.
#[derive(Debug, Clone, Serialize)]
pub struct EcommpayCaptureRequest {
    pub general: EcommpayGeneral,
    pub payment: EcommpayCapturePayment,
}

/// The `general.payment_id` of the authorised payment, which Authorize returned as the
/// connector transaction id. A capture is addressed by the original payment, never by an
/// operation or request id.
fn capture_payment_id(
    connector_transaction_id: &ResponseId,
) -> Result<String, error_stack::Report<IntegrationError>> {
    match connector_transaction_id {
        ResponseId::ConnectorTransactionId(id) => non_empty(Some(id.clone())),
        ResponseId::EncodedData(_) | ResponseId::NoResponseId => None,
    }
    .ok_or_else(|| {
        error_stack::report!(IntegrationError::MissingConnectorTransactionID {
            context: context(
                Some(
                    "Pass the connector_transaction_id returned by Authorize (the Ecommpay \
                     general.payment_id).",
                ),
                CAPTURE_DOC_URL,
                "Ecommpay capture addresses the authorised payment by general.payment_id; no \
                 connector transaction id was supplied"
                    .to_string(),
            ),
        })
    })
}

impl<T: PaymentMethodDataTypes + fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EcommpayRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for EcommpayCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: EcommpayRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let request = &item.router_data.request;
        // The hold being captured.
        let payment_id = capture_payment_id(&request.connector_transaction_id)?;
        // The Gate accepts 1..=10^13 minor units; a zero or negative capture is
        // refused here instead of being sent.
        let amount_to_capture = request.capture_money.amount();
        if amount_to_capture <= MinorUnit::zero() {
            return Err(error_stack::report!(IntegrationError::InvalidDataFormat {
                field_name: "amount_to_capture",
                context: context(
                    Some("Send a positive amount_to_capture in minor units."),
                    CAPTURE_DOC_URL,
                    format!(
                        "Ecommpay payment.amount must be a positive integer in minor units; \
                         received {}",
                        amount_to_capture.get_amount_as_i64()
                    ),
                ),
            }));
        }
        let currency = request.capture_money.currency();
        let amount = item
            .connector
            .amount_converter
            .convert(&request.capture_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: context(
                    None,
                    CAPTURE_DOC_URL,
                    "Failed to convert the capture amount into Ecommpay minor units".to_string(),
                ),
            })?;
        let auth = EcommpayAuthType::try_from(&item.router_data.connector_config)?;
        let mut body = Self {
            general: EcommpayGeneral {
                project_id: auth.project_id.clone(),
                payment_id,
                signature: None,
                merchant_callback_url: None,
            },
            payment: EcommpayCapturePayment { amount, currency },
        };
        body.general.signature = Some(sign_request(&body, &auth.secret_key)?);
        Ok(body)
    }
}

impl TryFrom<ResponseRouterData<EcommpayCaptureResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<EcommpayCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        // Identifier integrity: the acceptance echoes the general.payment_id the capture was
        // sent for; a different value would bind this capture to another payment.
        let sent = match &item.router_data.request.connector_transaction_id {
            ResponseId::ConnectorTransactionId(id) => Some(id.as_str()),
            ResponseId::EncodedData(_) | ResponseId::NoResponseId => None,
        };
        if sent != Some(response.payment_id.as_str()) {
            return Err(error_stack::report!(utils::response_deserialization_fail(
                item.http_code,
                "Ecommpay capture acceptance payment_id does not match the general.payment_id sent",
            )));
        }
        // An acceptance only: the capture result (operation capture success/decline) is read by
        // PSync or delivered by callback, so the attempt stays Pending here.
        let status = acceptance_status(response.status);
        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(response.payment_id.clone()),
                redirection_data: None,
                connector_metadata: None,
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(response.payment_id),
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
