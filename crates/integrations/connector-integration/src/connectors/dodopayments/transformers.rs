use std::{collections::HashMap, str::FromStr};

use super::{headers, DodopaymentsAmountConvertor, DodopaymentsRouterData};
use crate::{
    types::ResponseRouterData,
    utils::{is_refund_failure, missing_field_err},
};
use common_enums::{AttemptStatus, CountryAlpha2, Currency, RefundStatus};
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    pii::{Email, IpAddress},
    request::Method,
    types::MinorUnit,
};
use domain_types::{
    connector_flow::{Authorize, PSync, RSync, Refund, ServerSessionAuthenticationToken},
    connector_types::{
        EventType, PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData, PaymentsSyncData,
        RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData, ResponseId,
        ServerSessionAuthenticationTokenRequestData, ServerSessionAuthenticationTokenResponseData,
    },
    errors,
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes, RawCardNumber, UpiData},
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_request_types::{
        AuthoriseIntegrityObject, PaymentSynIntegrityObject, RefundIntegrityObject,
        RefundSyncIntegrityObject,
    },
    router_response_types::RedirectForm,
    utils::{get_unimplemented_payment_method_error_message, is_payment_failure},
};
use error_stack::ResultExt;
use hyperswitch_masking::Secret;
use serde::{Deserialize, Serialize};
use url::Url;

// Tech spec "Create confirmed checkout session": `product_cart[].quantity` is
// required; the one pay-what-you-want item carries the whole amount, so one unit.
const PRODUCT_CART_QUANTITY: u32 = 1;
// Tech spec "Create confirmed checkout session": `confirm: true` creates the
// payment now and returns `payment_id`, `client_secret` and `publishable_key`.
const CHECKOUT_CONFIRM: bool = true;
// Tech spec "Create confirmed checkout session": with `minimal_address: true`
// only `country` and `zipcode` are required when `confirm` is true.
const CHECKOUT_MINIMAL_ADDRESS: bool = true;
// Tech spec "Create refund" (`items[].tax_inclusive`): the product is
// tax-inclusive (see `DodopaymentsAuthType::product_id`), so the refund amount
// already includes the tax.
const REFUND_ITEM_TAX_INCLUSIVE: bool = true;

#[derive(Debug, Clone)]
pub struct DodopaymentsAuthType {
    pub api_key: Secret<String>,
    /// The merchant's pay-what-you-want product (`pdt_...`) sent in every `product_cart`.
    ///
    /// It must be a pay-what-you-want product with `tax_inclusive: true`: Dodo
    /// adds tax on top of a tax-exclusive price, so the customer would pay more
    /// than the requested amount. Its price currency is `merchant_config_currency`.
    pub product_id: Secret<String>,
    /// ISO-4217 code of `product_id`'s price currency. See [`validate_currency`].
    pub merchant_config_currency: Option<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for DodopaymentsAuthType {
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Dodopayments {
                api_key,
                product_id,
                merchant_config_currency,
                ..
            } => Ok(Self {
                api_key: api_key.to_owned(),
                product_id: product_id.to_owned(),
                merchant_config_currency: merchant_config_currency.to_owned(),
            }),
            _ => Err(error_stack::report!(
                errors::IntegrationError::FailedToObtainAuthType {
                    context: errors::IntegrationErrorContext::default()
                }
            )),
        }
    }
}

/// Reject a checkout whose currency is not the product's.
///
/// Dodo reads `product_cart[].amount` in the product's own currency and then
/// converts it to the charge currency (confirmed by Dodo). In test mode an
/// INR 500.00 order on a USD product was charged INR 47,813.90. The checkout
/// response carries no amount or currency, so the mismatch has to be caught
/// before the request is sent. With the currencies equal, `billing_currency`
/// is the product's currency, so the merchant does not need adaptive pricing.
///
/// Unlike `jpmorganorbital`, a missing value is an error rather than a no-op:
/// every Dodo product has a price currency, and this connector has no existing
/// configs to preserve.
fn validate_currency(
    request_currency: Currency,
    merchant_config_currency: Option<&str>,
) -> Result<(), error_stack::Report<errors::IntegrationError>> {
    let invalid_config = |reason: String| {
        error_stack::report!(errors::IntegrationError::InvalidConnectorConfig {
            config: "dodopayments.merchant_config_currency",
            context: errors::IntegrationErrorContext {
                additional_context: Some(reason),
                ..Default::default()
            },
        })
    };
    let configured = merchant_config_currency
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            invalid_config("required: the ISO-4217 price currency of product_id".to_string())
        })?;
    let configured_currency = Currency::from_str(configured.to_uppercase().as_str())
        .map_err(|_| invalid_config(format!("{configured:?} is not an ISO-4217 currency code")))?;
    if request_currency != configured_currency {
        return Err(error_stack::report!(
            errors::IntegrationError::NotSupported {
                message: format!(
                    "Currency {request_currency} (the configured product is priced in \
                 {configured_currency})"
                ),
                connector: "dodopayments",
                context: errors::IntegrationErrorContext::default(),
            }
        ));
    }
    Ok(())
}

/// The Dodo Payments API error body, in either of the two shapes the API returns.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DodopaymentsErrorResponse {
    /// Dodo's "Error Codes" reference: "An error response body contains two
    /// fields, `code` and `message`", and only "The `message` can be `null`".
    /// `code` is required so that `{}` is not read as a Dodo error.
    Coded {
        code: String,
        message: Option<String>,
    },
    /// Not in the docs: an invalid or missing API key is rejected before the
    /// documented error handling, with HTTP 401 and `{"error": "Unauthorized"}`
    /// (observed on `test.dodopayments.com` for `POST /checkouts`,
    /// `POST /checkouts/preview`, `GET /payments/{id}` and `GET /refunds/{id}`).
    Unauthenticated { error: String },
}

/// The Payment Confirmation API error body. That host is Hyperswitch-compatible,
/// so its errors are `{"error": {"type", "message", "code"}}` (same shape as
/// `HyperswitchErrorResponse` in `connectors/hyperswitch/transformers.rs`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DodopaymentsConfirmErrorResponse {
    pub error: DodopaymentsConfirmErrorDetail,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DodopaymentsConfirmErrorDetail {
    #[serde(rename = "type")]
    pub error_type: Option<String>,
    pub message: Option<String>,
    // The error envelope always carries a `code`; keeping it required stops this
    // struct from matching arbitrary JSON objects.
    pub code: String,
}

// ===== SERVER SESSION AUTHENTICATION TOKEN (POST /checkouts) =====

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct DodopaymentsServerSessionAuthenticationTokenRequest {
    pub product_cart: Vec<DodopaymentsProductCartItem>,
    pub billing_address: DodopaymentsBillingAddress,
    pub customer: DodopaymentsCustomer,
    pub confirm: bool,
    pub minimal_address: bool,
    pub billing_currency: Currency,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub return_url: Option<String>,
    pub metadata: DodopaymentsCheckoutMetadata,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct DodopaymentsProductCartItem {
    pub product_id: Secret<String>,
    pub quantity: u32,
    /// Pay-what-you-want amount, integer minor units.
    pub amount: MinorUnit,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct DodopaymentsBillingAddress {
    pub country: CountryAlpha2,
    pub zipcode: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct DodopaymentsCustomer {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<Secret<String>>,
    pub email: Email,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct DodopaymentsCheckoutMetadata {
    pub merchant_transaction_id: String,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        DodopaymentsRouterData<
            RouterDataV2<
                ServerSessionAuthenticationToken,
                MerchantAuthenticationFlowData,
                ServerSessionAuthenticationTokenRequestData,
                ServerSessionAuthenticationTokenResponseData,
            >,
            T,
        >,
    > for DodopaymentsServerSessionAuthenticationTokenRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: DodopaymentsRouterData<
            RouterDataV2<
                ServerSessionAuthenticationToken,
                MerchantAuthenticationFlowData,
                ServerSessionAuthenticationTokenRequestData,
                ServerSessionAuthenticationTokenResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = DodopaymentsAuthType::try_from(&router_data.connector_config)?;
        validate_currency(
            router_data.request.currency,
            auth.merchant_config_currency.as_deref(),
        )?;
        let billing = router_data
            .request
            .get_optional_billing()
            .ok_or_else(missing_field_err("billing"))?;
        let billing_details = billing
            .address
            .as_ref()
            .ok_or_else(missing_field_err("billing.address"))?;

        Ok(Self {
            product_cart: vec![DodopaymentsProductCartItem {
                product_id: auth.product_id,
                quantity: PRODUCT_CART_QUANTITY,
                amount: DodopaymentsAmountConvertor::convert(&router_data.request.money)?,
            }],
            billing_address: DodopaymentsBillingAddress {
                country: *billing_details.get_country()?,
                zipcode: billing_details.get_zip()?.clone(),
            },
            customer: DodopaymentsCustomer {
                name: billing_details.get_optional_full_name(),
                email: billing.get_email()?,
            },
            confirm: CHECKOUT_CONFIRM,
            minimal_address: CHECKOUT_MINIMAL_ADDRESS,
            billing_currency: router_data.request.currency,
            return_url: router_data.resource_common_data.get_return_url(),
            metadata: DodopaymentsCheckoutMetadata {
                merchant_transaction_id: router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            },
        })
    }
}

/// `payment_id`, `client_secret` and `publishable_key` are nullable in Dodo's
/// schema ("returned when `confirm: true` was passed and a PaymentIntent was
/// created"), so a missing one is reported explicitly instead of as a generic
/// deserialization failure.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DodopaymentsServerSessionAuthenticationTokenResponse {
    pub session_id: String,
    pub payment_id: Option<String>,
    pub client_secret: Option<Secret<String>>,
    pub publishable_key: Option<Secret<String>>,
}

/// Session token passed from ServerSessionAuthenticationToken to Authorize.
///
/// Composite carries a single `session_token: String` into Authorize, but
/// Dodo's confirm call (`POST {secondary_base_url}/payments/{payment_id}/confirm`)
/// needs three values from the checkout session: `payment_id` (URL path),
/// `client_secret` (request body) and `publishable_key` (`api-key` header).
/// They are packed here and serialized to JSON as the session token; the
/// Authorize flow must parse it back into this struct.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DodopaymentsSessionToken {
    pub payment_id: String,
    pub client_secret: Secret<String>,
    pub publishable_key: Secret<String>,
}

impl TryFrom<ResponseRouterData<DodopaymentsServerSessionAuthenticationTokenResponse, Self>>
    for RouterDataV2<
        ServerSessionAuthenticationToken,
        MerchantAuthenticationFlowData,
        ServerSessionAuthenticationTokenRequestData,
        ServerSessionAuthenticationTokenResponseData,
    >
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<DodopaymentsServerSessionAuthenticationTokenResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let http_code = item.http_code;
        let missing = |field: &str| {
            errors::ConnectorError::unexpected_response_error_with_context(
                http_code,
                Some(format!(
                    "dodopayments: POST /checkouts returned no {field}; confirm: true must create the payment"
                )),
            )
        };
        let token = DodopaymentsSessionToken {
            payment_id: item
                .response
                .payment_id
                .ok_or_else(|| missing("payment_id"))?,
            client_secret: item
                .response
                .client_secret
                .ok_or_else(|| missing("client_secret"))?,
            publishable_key: item
                .response
                .publishable_key
                .ok_or_else(|| missing("publishable_key"))?,
        };
        let session_token = serde_json::to_string(&token).change_context(
            crate::utils::response_handling_fail(
                http_code,
                "dodopayments: failed to serialize the session token (payment_id, client_secret, publishable_key)",
            ),
        )?;

        Ok(Self {
            response: Ok(ServerSessionAuthenticationTokenResponseData { session_token }),
            ..item.router_data
        })
    }
}

impl TryFrom<&PaymentFlowData> for DodopaymentsSessionToken {
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(flow_data: &PaymentFlowData) -> Result<Self, Self::Error> {
        serde_json::from_str(&flow_data.get_session_token()?).change_context(
            errors::IntegrationError::InvalidDataFormat {
                field_name: "session_token",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "dodopayments: session_token must be the JSON {payment_id, client_secret, publishable_key} returned by ServerSessionAuthenticationToken"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            },
        )
    }
}

// ===== AUTHORIZE (POST {secondary_base_url}/payments/{payment_id}/confirm) =====

#[derive(Debug, Serialize)]
pub struct DodopaymentsAuthorizeRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    pub client_secret: Secret<String>,
    pub payment_method: DodopaymentsPaymentMethod,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payment_method_type: Option<DodopaymentsPaymentMethodType>,
    pub payment_type: DodopaymentsPaymentType,
    pub payment_method_data: DodopaymentsPaymentMethodData<T>,
    pub browser_info: DodopaymentsBrowserInfo,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DodopaymentsPaymentMethod {
    Card,
    Upi,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DodopaymentsPaymentMethodType {
    UpiIntent,
}

/// `normal` is a one-time payment; `new_mandate` / `setup_mandate` belong to
/// subscriptions, which are out of scope for this connector.
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DodopaymentsPaymentType {
    Normal,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DodopaymentsPaymentMethodData<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    Card(DodopaymentsCard<T>),
    Upi(DodopaymentsUpi),
}

#[derive(Debug, Serialize)]
pub struct DodopaymentsUpi {
    pub upi_intent: DodopaymentsUpiIntent,
}

#[derive(Debug, Serialize)]
pub struct DodopaymentsUpiIntent {
    pub response_type: DodopaymentsUpiResponseType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DodopaymentsUpiResponseType {
    Link,
}

#[derive(Debug, Serialize)]
pub struct DodopaymentsCard<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    pub card_number: RawCardNumber<T>,
    pub card_exp_month: Secret<String>,
    pub card_exp_year: Secret<String>,
    pub card_cvc: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_holder_name: Option<Secret<String>>,
}

/// Required by Dodo on every confirm; a field the caller did not collect is
/// left out. `time_zone` is the offset from UTC in minutes; `ip_address` is the
/// customer's IP.
#[derive(Debug, Serialize)]
pub struct DodopaymentsBrowserInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accept_header: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_depth: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen_height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen_width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub java_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub java_script_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ip_address: Option<Secret<String, IpAddress>>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        DodopaymentsRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for DodopaymentsAuthorizeRequest<T>
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: DodopaymentsRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;

        // Dodo captures automatically; there is no separate capture call.
        if !router_data.request.is_auto_capture() {
            return Err(error_stack::report!(
                errors::IntegrationError::CaptureMethodNotSupported {
                    context: errors::IntegrationErrorContext {
                        suggested_action: Some("Use capture_method AUTOMATIC".to_string()),
                        additional_context: Some(
                            "dodopayments: payments are captured automatically; manual and scheduled capture are not supported"
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                }
            ));
        }

        let session = DodopaymentsSessionToken::try_from(&router_data.resource_common_data)?;
        let browser_info = router_data.request.get_browser_info()?;
        let currency = router_data.request.currency;

        let (payment_method, payment_method_type, payment_method_data) =
            match router_data.request.payment_method_data {
                PaymentMethodData::Card(card) => {
                    let card_exp_month = card.get_card_expiry_month_2_digit()?;
                    let card_exp_year = card.get_card_expiry_year_2_digit()?;
                    (
                        DodopaymentsPaymentMethod::Card,
                        None,
                        DodopaymentsPaymentMethodData::Card(DodopaymentsCard {
                            card_number: card.card_number,
                            card_exp_month,
                            card_exp_year,
                            card_cvc: card.card_cvc,
                            card_holder_name: card.card_holder_name,
                        }),
                    )
                }
                PaymentMethodData::Upi(UpiData::UpiIntent(_)) => {
                    if currency != Currency::INR {
                        return Err(error_stack::report!(
                            errors::IntegrationError::NotSupported {
                                message: format!("UPI Intent in {currency}"),
                                connector: "dodopayments",
                                context: errors::IntegrationErrorContext::default(),
                            }
                        ));
                    }
                    (
                        DodopaymentsPaymentMethod::Upi,
                        Some(DodopaymentsPaymentMethodType::UpiIntent),
                        DodopaymentsPaymentMethodData::Upi(DodopaymentsUpi {
                            upi_intent: DodopaymentsUpiIntent {
                                response_type: DodopaymentsUpiResponseType::Link,
                            },
                        }),
                    )
                }
                PaymentMethodData::Upi(UpiData::UpiCollect(_) | UpiData::UpiQr(_))
                | PaymentMethodData::CardWithNoCvc(_)
                | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
                | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
                | PaymentMethodData::CardRedirect(_)
                | PaymentMethodData::Wallet(_)
                | PaymentMethodData::WalletProxy(_)
                | PaymentMethodData::PayLater(_)
                | PaymentMethodData::BankRedirect(_)
                | PaymentMethodData::BankDebit(_)
                | PaymentMethodData::BankTransfer(_)
                | PaymentMethodData::Crypto(_)
                | PaymentMethodData::MandatePayment
                | PaymentMethodData::Reward
                | PaymentMethodData::RealTimePayment(_)
                | PaymentMethodData::Voucher(_)
                | PaymentMethodData::GiftCard(_)
                | PaymentMethodData::PaymentMethodToken(_)
                | PaymentMethodData::OpenBanking(_)
                | PaymentMethodData::NetworkToken(_)
                | PaymentMethodData::MobilePayment(_) => {
                    return Err(errors::IntegrationError::NotImplemented(
                        get_unimplemented_payment_method_error_message("dodopayments"),
                        Default::default(),
                    )
                    .into());
                }
            };

        Ok(Self {
            client_secret: session.client_secret,
            payment_method,
            payment_method_type,
            payment_type: DodopaymentsPaymentType::Normal,
            payment_method_data,
            browser_info: DodopaymentsBrowserInfo {
                user_agent: browser_info.user_agent,
                accept_header: browser_info.accept_header,
                // `language` and `accept_language` both carry the browser's
                // Accept-Language value, so either one fills Dodo's `language`.
                language: browser_info.language.or(browser_info.accept_language),
                color_depth: browser_info.color_depth,
                screen_height: browser_info.screen_height,
                screen_width: browser_info.screen_width,
                time_zone: browser_info.time_zone,
                java_enabled: browser_info.java_enabled,
                java_script_enabled: browser_info.java_script_enabled,
                ip_address: browser_info
                    .ip_address
                    .map(|ip_address| Secret::new(ip_address.to_string())),
            },
        })
    }
}

// ===== DESERIALIZATION LAYER =====
// Dodo's `IntentStatus`. `#[serde(other)] Unknown` keeps a status string added
// later from failing the whole response parse.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DodopaymentsPaymentStatus {
    Succeeded,
    Failed,
    Cancelled,
    Processing,
    RequiresCustomerAction,
    RequiresMerchantAction,
    RequiresPaymentMethod,
    RequiresConfirmation,
    RequiresCapture,
    PartiallyCaptured,
    PartiallyCapturedAndCapturable,
    #[serde(other)]
    Unknown,
}

// ===== STATUS-MAPPING LAYER =====
// Exhaustive on purpose (no `_ =>`): a new variant must be classified here.
// Mapping per the tech spec's "Status Mappings" table.
impl From<DodopaymentsPaymentStatus> for AttemptStatus {
    fn from(status: DodopaymentsPaymentStatus) -> Self {
        match status {
            DodopaymentsPaymentStatus::Succeeded => Self::Charged,
            DodopaymentsPaymentStatus::Failed => Self::Failure,
            DodopaymentsPaymentStatus::Cancelled => Self::Voided,
            DodopaymentsPaymentStatus::Processing
            | DodopaymentsPaymentStatus::RequiresMerchantAction => Self::Pending,
            DodopaymentsPaymentStatus::RequiresCustomerAction => Self::AuthenticationPending,
            // Non-terminal: the payment waits for a payment method or for
            // confirmation. Same mapping as the Hyperswitch connector's
            // `map_intent_status` (`connectors/hyperswitch/transformers.rs`),
            // whose intent statuses the confirmation host shares.
            DodopaymentsPaymentStatus::RequiresPaymentMethod => Self::PaymentMethodAwaited,
            DodopaymentsPaymentStatus::RequiresConfirmation => Self::ConfirmationAwaited,
            DodopaymentsPaymentStatus::RequiresCapture => Self::Authorized,
            DodopaymentsPaymentStatus::PartiallyCaptured => Self::PartialCharged,
            DodopaymentsPaymentStatus::PartiallyCapturedAndCapturable => {
                Self::PartialChargedAndChargeable
            }
            // Not terminal: keep an unclassified status pollable via PSync
            // instead of declaring the payment failed or charged.
            DodopaymentsPaymentStatus::Unknown => Self::Pending,
        }
    }
}

/// `next_action`, tagged by `type`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DodopaymentsNextAction {
    /// 3DS on every card payment.
    RedirectToUrl {
        redirect_to_url: String,
    },
    QrCodeInformation {
        qr_code_url: Option<String>,
    },
    #[serde(other)]
    Other,
}

/// The spec documents only `status`, `next_action`, `error_code` and
/// `error_message` on the confirm response. The confirmation host is a
/// Hyperswitch-compatible API, so `amount` (minor units) and `currency` follow
/// the Hyperswitch payments response and are optional. The payment id comes
/// from the session token, which already named the payment in the URL.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DodopaymentsAuthorizeResponse {
    pub status: DodopaymentsPaymentStatus,
    pub amount: Option<MinorUnit>,
    pub currency: Option<Currency>,
    pub next_action: Option<DodopaymentsNextAction>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<DodopaymentsAuthorizeResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<DodopaymentsAuthorizeResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;
        let status = AttemptStatus::from(response.status);
        // The payment confirmed is the one the session token named in the URL.
        let payment_id = DodopaymentsSessionToken::try_from(&router_data.resource_common_data)
            .change_context(crate::utils::response_handling_fail(
                http_code,
                "dodopayments: failed to read payment_id from session_token",
            ))?
            .payment_id;

        // In-band decline: HTTP 2xx with `status: failed` carries `error_code` /
        // `error_message`.
        if is_payment_failure(status) {
            return Ok(Self {
                response: Err(ErrorResponse {
                    code: response
                        .error_code
                        .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                    message: response
                        .error_message
                        .clone()
                        .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                    reason: response.error_message,
                    status_code: http_code,
                    attempt_status: Some(FlowStatus::Payment(status)),
                    connector_transaction_id: Some(payment_id),
                    ..Default::default()
                }),
                resource_common_data: PaymentFlowData {
                    status,
                    ..router_data.resource_common_data
                },
                ..router_data
            });
        }

        let redirection_data = match response.next_action {
            Some(DodopaymentsNextAction::RedirectToUrl { redirect_to_url }) => {
                let redirect_url = Url::parse(&redirect_to_url).change_context(
                    crate::utils::response_handling_fail(
                        http_code,
                        "dodopayments: next_action.redirect_to_url is not a valid URL",
                    ),
                )?;
                Some(Box::new(RedirectForm::from((redirect_url, Method::Get))))
            }
            Some(DodopaymentsNextAction::QrCodeInformation {
                qr_code_url: Some(uri),
            }) => Some(Box::new(RedirectForm::Uri { uri })),
            Some(DodopaymentsNextAction::QrCodeInformation { qr_code_url: None })
            | Some(DodopaymentsNextAction::Other)
            | None => None,
        };

        // The spec does not document `amount` / `currency` on the confirm
        // response; use them when echoed and fall back to the request otherwise.
        let currency = response
            .currency
            .unwrap_or(router_data.request.money.currency());
        let amount = match response.amount {
            Some(amount) => DodopaymentsAmountConvertor::convert_back(amount, currency)
                .change_context(crate::utils::response_handling_fail(
                    http_code,
                    "dodopayments: failed to convert the confirm response amount",
                ))?
                .amount(),
            None => router_data.request.money.amount(),
        };

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(payment_id),
                redirection_data,
                connector_metadata: None,
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: None,
                incremental_authorization_allowed: None,
                splits: None,
                status_code: http_code,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data
            },
            request: PaymentsAuthorizeData {
                integrity_object: Some(AuthoriseIntegrityObject { amount, currency }),
                ..router_data.request
            },
            ..router_data
        })
    }
}

// ===== PSYNC (GET {base_url}/payments/{payment_id}) =====

/// Dodo's `Payment` object (API reference `PaymentResponse`); only the fields
/// PSync reads are declared.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DodopaymentsPSyncResponse {
    pub payment_id: String,
    /// Nullable in Dodo's schema (`oneOf: [null, IntentStatus]`).
    pub status: Option<DodopaymentsPaymentStatus>,
    /// Total charged to the customer including tax, in minor units.
    pub total_amount: MinorUnit,
    pub currency: Currency,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub metadata: Option<DodopaymentsWebhookPaymentMetadata>,
}

impl TryFrom<ResponseRouterData<DodopaymentsPSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<DodopaymentsPSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;
        // `status` is nullable on Dodo's Payment object. A payment without a
        // status is not decided yet, so it stays pollable instead of being
        // declared failed or charged.
        let status = response
            .status
            .map_or(AttemptStatus::Pending, AttemptStatus::from);

        // In-band decline: HTTP 200 with `status: failed` carries `error_code` /
        // `error_message`.
        if is_payment_failure(status) {
            return Ok(Self {
                response: Err(ErrorResponse {
                    code: response
                        .error_code
                        .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                    message: response
                        .error_message
                        .clone()
                        .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                    reason: response.error_message,
                    status_code: http_code,
                    attempt_status: Some(FlowStatus::Payment(status)),
                    connector_transaction_id: Some(response.payment_id),
                    ..Default::default()
                }),
                resource_common_data: PaymentFlowData {
                    status,
                    ..router_data.resource_common_data
                },
                ..router_data
            });
        }

        let amount =
            DodopaymentsAmountConvertor::convert_back(response.total_amount, response.currency)
                .change_context(crate::utils::response_handling_fail(
                    http_code,
                    "dodopayments: failed to convert the payment total_amount",
                ))?
                .amount();

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(response.payment_id),
                redirection_data: None,
                connector_metadata: None,
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: response
                    .metadata
                    .and_then(|metadata| metadata.merchant_transaction_id),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: http_code,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data
            },
            request: PaymentsSyncData {
                integrity_object: Some(PaymentSynIntegrityObject {
                    amount,
                    currency: response.currency,
                }),
                ..router_data.request
            },
            ..router_data
        })
    }
}

// ===== REFUND (POST {base_url}/refunds) =====

#[derive(Debug, Serialize)]
pub struct DodopaymentsRefundRequest {
    pub payment_id: String,
    /// Omitted for a full refund: Dodo then refunds the whole payment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<Vec<DodopaymentsRefundItem>>,
    /// The currency of every `items[].amount`. Without it Dodo reads the
    /// amounts in the settlement currency; set to the currency the customer
    /// paid in, they are in that currency.
    pub currency: Currency,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub metadata: DodopaymentsRefundMetadata,
}

#[derive(Debug, Serialize)]
pub struct DodopaymentsRefundItem {
    /// The product the payment was charged against (`product_cart[].product_id`).
    pub item_id: Secret<String>,
    pub amount: MinorUnit,
    pub tax_inclusive: bool,
}

#[derive(Debug, Serialize)]
pub struct DodopaymentsRefundMetadata {
    pub merchant_refund_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merchant_transaction_id: Option<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        DodopaymentsRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for DodopaymentsRefundRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: DodopaymentsRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;
        let request = router_data.request;
        if request.connector_transaction_id.is_empty() {
            return Err(missing_field_err("connector_transaction_id")());
        }

        // Without `items` Dodo refunds the whole payment. A partial refund
        // names the one product the payment was charged against.
        let items = if request.refund_money.amount() == request.payment_money.amount() {
            None
        } else {
            Some(vec![DodopaymentsRefundItem {
                item_id: DodopaymentsAuthType::try_from(&router_data.connector_config)?.product_id,
                amount: DodopaymentsAmountConvertor::convert(&request.refund_money)?,
                tax_inclusive: REFUND_ITEM_TAX_INCLUSIVE,
            }])
        };

        Ok(Self {
            payment_id: request.connector_transaction_id,
            items,
            currency: request.refund_money.currency(),
            reason: request.reason,
            metadata: DodopaymentsRefundMetadata {
                merchant_refund_id: request.refund_id,
                merchant_transaction_id: request.connector_order_id,
            },
        })
    }
}

// Dodo's `RefundStatus`. `#[serde(other)] Unknown` keeps a status string added
// later from failing the whole response parse.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DodopaymentsRefundStatus {
    Succeeded,
    Failed,
    Pending,
    Review,
    #[serde(other)]
    Unknown,
}

// Exhaustive on purpose (no `_ =>`). Mapping per the tech spec's "Status
// Mappings" table.
impl From<DodopaymentsRefundStatus> for RefundStatus {
    fn from(status: DodopaymentsRefundStatus) -> Self {
        match status {
            DodopaymentsRefundStatus::Succeeded => Self::Success,
            DodopaymentsRefundStatus::Failed => Self::Failure,
            // `review`: Dodo holds the refund for review; it later becomes
            // `succeeded` or `failed`.
            DodopaymentsRefundStatus::Pending | DodopaymentsRefundStatus::Review => Self::Pending,
            // Not terminal: keep an unclassified status pollable via RSync
            // instead of declaring the refund failed or succeeded.
            DodopaymentsRefundStatus::Unknown => Self::Pending,
        }
    }
}

/// Dodo's `RefundNetworkReferenceType`: the kind of `network_reference` on a
/// refund. `#[serde(other)] Unknown` keeps a value added later from failing the
/// whole response parse.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DodopaymentsRefundNetworkReferenceType {
    AcquirerReferenceNumber,
    SystemTraceAuditNumber,
    RetrievalReferenceNumber,
    Other,
    #[serde(other)]
    Unknown,
}

/// Dodo's `Refund` object (API reference `RefundResponse`), returned by both
/// `POST /refunds` and `GET /refunds/{refund_id}`; only the fields the refund
/// flows read are declared.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DodopaymentsRefundResponse {
    pub refund_id: String,
    pub payment_id: String,
    pub status: DodopaymentsRefundStatus,
    /// Nullable in Dodo's schema.
    pub amount: Option<MinorUnit>,
    /// Nullable in Dodo's schema.
    pub currency: Option<Currency>,
    /// The network's or bank's reference for the refund; null until available.
    pub network_reference: Option<String>,
    /// Nullable in Dodo's schema.
    pub network_reference_type: Option<DodopaymentsRefundNetworkReferenceType>,
}

impl TryFrom<ResponseRouterData<DodopaymentsRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<DodopaymentsRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;
        let refund_status = RefundStatus::from(response.status);

        // In-band failure: HTTP 200 with `status: failed`. The Refund object
        // carries no error code or message.
        if is_refund_failure(refund_status) {
            return Ok(Self {
                response: Err(ErrorResponse {
                    code: NO_ERROR_CODE.to_string(),
                    message: NO_ERROR_MESSAGE.to_string(),
                    status_code: http_code,
                    attempt_status: Some(FlowStatus::Refund(refund_status)),
                    connector_transaction_id: Some(response.payment_id),
                    ..Default::default()
                }),
                ..router_data
            });
        }

        // `amount` and `currency` are nullable on Dodo's Refund object; the
        // request value stands in only for a field Dodo leaves null.
        let currency = response
            .currency
            .unwrap_or(router_data.request.refund_money.currency());
        let refund_amount = match response.amount {
            Some(amount) => DodopaymentsAmountConvertor::convert_back(amount, currency)
                .change_context(crate::utils::response_handling_fail(
                    http_code,
                    "dodopayments: failed to convert the refund amount",
                ))?
                .amount(),
            None => router_data.request.refund_money.amount(),
        };
        // `network_reference` is an ARN only when `network_reference_type` says so.
        let acquirer_reference_number = match response.network_reference_type {
            Some(DodopaymentsRefundNetworkReferenceType::AcquirerReferenceNumber) => {
                response.network_reference
            }
            Some(
                DodopaymentsRefundNetworkReferenceType::SystemTraceAuditNumber
                | DodopaymentsRefundNetworkReferenceType::RetrievalReferenceNumber
                | DodopaymentsRefundNetworkReferenceType::Other
                | DodopaymentsRefundNetworkReferenceType::Unknown,
            )
            | None => None,
        };

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: response.refund_id,
                refund_status,
                status_code: http_code,
                acquirer_reference_number,
            }),
            request: RefundsData {
                integrity_object: Some(RefundIntegrityObject {
                    refund_amount,
                    currency,
                }),
                ..router_data.request
            },
            ..router_data
        })
    }
}

// ===== RSYNC (GET {base_url}/refunds/{refund_id}) =====

/// `GET /refunds/{refund_id}` returns the same `Refund` object as `POST /refunds`.
pub type DodopaymentsRSyncResponse = DodopaymentsRefundResponse;

impl TryFrom<ResponseRouterData<DodopaymentsRSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<DodopaymentsRSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;
        let refund_status = RefundStatus::from(response.status);

        // In-band failure: HTTP 200 with `status: failed`. The Refund object
        // carries no error code or message.
        if is_refund_failure(refund_status) {
            return Ok(Self {
                response: Err(ErrorResponse {
                    code: NO_ERROR_CODE.to_string(),
                    message: NO_ERROR_MESSAGE.to_string(),
                    status_code: http_code,
                    attempt_status: Some(FlowStatus::Refund(refund_status)),
                    connector_transaction_id: Some(response.payment_id),
                    ..Default::default()
                }),
                ..router_data
            });
        }

        // `network_reference` is an ARN only when `network_reference_type` says so.
        let acquirer_reference_number = match response.network_reference_type {
            Some(DodopaymentsRefundNetworkReferenceType::AcquirerReferenceNumber) => {
                response.network_reference
            }
            Some(
                DodopaymentsRefundNetworkReferenceType::SystemTraceAuditNumber
                | DodopaymentsRefundNetworkReferenceType::RetrievalReferenceNumber
                | DodopaymentsRefundNetworkReferenceType::Other
                | DodopaymentsRefundNetworkReferenceType::Unknown,
            )
            | None => None,
        };

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: response.refund_id.clone(),
                refund_status,
                status_code: http_code,
                acquirer_reference_number,
            }),
            // Both ids are echoed on the Refund object, so they are compared
            // against the payment and refund the sync asked for.
            request: RefundSyncData {
                integrity_object: Some(RefundSyncIntegrityObject {
                    connector_transaction_id: response.payment_id,
                    connector_refund_id: response.refund_id,
                }),
                ..router_data.request
            },
            ..router_data
        })
    }
}

// ===== INCOMING WEBHOOKS (Standard Webhooks) =====

/// The Standard Webhooks headers on every Dodo delivery.
#[derive(Debug)]
pub struct DodopaymentsWebhookHeaders<'a> {
    pub webhook_id: &'a str,
    /// Unix seconds, as sent; part of the signed content.
    pub webhook_timestamp: &'a str,
    /// The base64 part of every `v1,<base64>` entry of `webhook-signature`.
    pub v1_signatures: Vec<&'a str>,
}

impl<'a> TryFrom<&'a HashMap<String, String>> for DodopaymentsWebhookHeaders<'a> {
    type Error = error_stack::Report<errors::WebhookError>;

    fn try_from(request_headers: &'a HashMap<String, String>) -> Result<Self, Self::Error> {
        // Headers reach the connector as the caller received them, so the
        // names are matched ignoring case.
        let header = |name: &str| {
            request_headers
                .iter()
                .find_map(|(key, value)| key.eq_ignore_ascii_case(name).then_some(value.as_str()))
        };
        let missing = |field: &'static str| {
            error_stack::report!(errors::WebhookError::WebhookMissingRequiredField { field })
        };

        // Space-separated `{version},{signature}` entries; `v1` is the only
        // version Standard Webhooks defines for HMAC-SHA256.
        let v1_signatures: Vec<&str> = header(headers::WEBHOOK_SIGNATURE)
            .ok_or_else(|| error_stack::report!(errors::WebhookError::WebhookSignatureNotFound))?
            .split_whitespace()
            .filter_map(|entry| entry.strip_prefix("v1,"))
            .collect();
        if v1_signatures.is_empty() {
            return Err(error_stack::report!(
                errors::WebhookError::WebhookSignatureNotFound
            ));
        }

        Ok(Self {
            webhook_id: header(headers::WEBHOOK_ID).ok_or_else(|| missing(headers::WEBHOOK_ID))?,
            webhook_timestamp: header(headers::WEBHOOK_TIMESTAMP)
                .ok_or_else(|| missing(headers::WEBHOOK_TIMESTAMP))?,
            v1_signatures,
        })
    }
}

/// A webhook delivery: `{ business_id, type, timestamp, data }`; only the
/// fields the webhook handling reads are declared.
#[derive(Debug, Deserialize)]
pub struct DodopaymentsWebhookBody {
    #[serde(rename = "type")]
    pub event_type: DodopaymentsWebhookEventType,
    pub data: DodopaymentsWebhookData,
}

/// The webhook `type`. `#[serde(other)] Unknown` takes every event this
/// connector does not handle (`subscription.*`, `dispute.*`, `license_key.*`, ...).
#[derive(Debug, Clone, Copy, Deserialize)]
pub enum DodopaymentsWebhookEventType {
    #[serde(rename = "payment.succeeded")]
    PaymentSucceeded,
    #[serde(rename = "payment.failed")]
    PaymentFailed,
    #[serde(rename = "payment.processing")]
    PaymentProcessing,
    #[serde(rename = "payment.cancelled")]
    PaymentCancelled,
    #[serde(rename = "refund.succeeded")]
    RefundSucceeded,
    #[serde(rename = "refund.failed")]
    RefundFailed,
    #[serde(other)]
    Unknown,
}

// Exhaustive on purpose (no `_ =>`): a new variant must be classified here.
impl From<DodopaymentsWebhookEventType> for EventType {
    fn from(event_type: DodopaymentsWebhookEventType) -> Self {
        match event_type {
            DodopaymentsWebhookEventType::PaymentSucceeded => Self::PaymentIntentSuccess,
            DodopaymentsWebhookEventType::PaymentFailed => Self::PaymentIntentFailure,
            DodopaymentsWebhookEventType::PaymentProcessing => Self::PaymentIntentProcessing,
            DodopaymentsWebhookEventType::PaymentCancelled => Self::PaymentIntentCancelled,
            DodopaymentsWebhookEventType::RefundSucceeded => Self::RefundSuccess,
            DodopaymentsWebhookEventType::RefundFailed => Self::RefundFailure,
            DodopaymentsWebhookEventType::Unknown => Self::IncomingWebhookEventUnspecified,
        }
    }
}

/// `data`: the resource the event is about, selected by `data.payload_type`.
#[derive(Debug, Deserialize)]
#[serde(tag = "payload_type")]
pub enum DodopaymentsWebhookData {
    Payment(DodopaymentsWebhookPayment),
    Refund(DodopaymentsWebhookRefund),
    /// `Subscription`, `Dispute`, `LicenseKey`, ... payloads.
    #[serde(other)]
    Other,
}

/// The `Payment` object of a `payment.*` event (the object `GET /payments/{id}`
/// returns); only the fields the webhook reads are declared.
#[derive(Debug, Deserialize)]
pub struct DodopaymentsWebhookPayment {
    pub payment_id: String,
    /// Nullable in Dodo's schema (`oneOf: [null, IntentStatus]`).
    pub status: Option<DodopaymentsPaymentStatus>,
    /// Total charged to the customer including tax, in minor units.
    pub total_amount: MinorUnit,
    pub currency: Currency,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub metadata: Option<DodopaymentsWebhookPaymentMetadata>,
}

/// The payment `metadata` the checkout step set (`DodopaymentsCheckoutMetadata`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DodopaymentsWebhookPaymentMetadata {
    /// Absent on a payment this connector did not create.
    pub merchant_transaction_id: Option<String>,
}

/// The `Refund` object of a `refund.*` event (the object `GET /refunds/{id}`
/// returns); only the fields the webhook reads are declared.
#[derive(Debug, Deserialize)]
pub struct DodopaymentsWebhookRefund {
    pub refund_id: String,
    pub payment_id: String,
    pub status: DodopaymentsRefundStatus,
    pub metadata: Option<DodopaymentsWebhookRefundMetadata>,
}

/// The refund `metadata` the Refund flow set (`DodopaymentsRefundMetadata`).
#[derive(Debug, Deserialize)]
pub struct DodopaymentsWebhookRefundMetadata {
    /// Absent on a refund this connector did not create.
    pub merchant_refund_id: Option<String>,
    pub merchant_transaction_id: Option<String>,
}

#[cfg(test)]
mod tests {
    use common_enums::Currency;
    use domain_types::errors::IntegrationError;

    use domain_types::payment_method_data::DefaultPCIHolder;
    use serde_json::json;

    use super::{
        validate_currency, DodopaymentsNextAction, DodopaymentsPaymentMethod,
        DodopaymentsPaymentMethodData, DodopaymentsPaymentMethodType, DodopaymentsUpi,
        DodopaymentsUpiIntent, DodopaymentsUpiResponseType,
    };

    #[test]
    fn currency_must_match_the_product() {
        assert!(validate_currency(Currency::USD, Some("USD")).is_ok());
        // Case and surrounding spaces in the config are tolerated.
        assert!(validate_currency(Currency::INR, Some(" inr ")).is_ok());
        // The INR order on a USD product that was overcharged in test mode.
        assert!(matches!(
            validate_currency(Currency::INR, Some("USD")),
            Err(ref error) if matches!(error.current_context(), IntegrationError::NotSupported { .. })
        ));
        // Missing, blank or invalid config is a config error, never a no-op.
        for config in [None, Some(""), Some("  "), Some("DOLLARS")] {
            assert!(matches!(
                validate_currency(Currency::USD, config),
                Err(ref error)
                    if matches!(error.current_context(), IntegrationError::InvalidConnectorConfig { .. })
            ));
        }
    }

    #[test]
    fn upi_intent_request_asks_for_a_link() {
        let payment_method_data =
            DodopaymentsPaymentMethodData::<DefaultPCIHolder>::Upi(DodopaymentsUpi {
                upi_intent: DodopaymentsUpiIntent {
                    response_type: DodopaymentsUpiResponseType::Link,
                },
            });
        assert_eq!(
            serde_json::to_value(&payment_method_data).ok(),
            Some(json!({"upi": {"upi_intent": {"response_type": "link"}}}))
        );
        assert_eq!(
            serde_json::to_value(DodopaymentsPaymentMethod::Upi).ok(),
            Some(json!("upi"))
        );
        assert_eq!(
            serde_json::to_value(DodopaymentsPaymentMethodType::UpiIntent).ok(),
            Some(json!("upi_intent"))
        );
    }

    #[test]
    fn qr_code_information_carries_the_link() {
        let next_action = serde_json::from_str::<DodopaymentsNextAction>(
            r#"{"type":"qr_code_information","image_data_url":"data:image/png;base64,iVBORw0KGgo","qr_code_url":"upi://pay?pa=merchant@bank&am=500.00&cu=INR","display_to_timestamp":null,"display_text":null,"border_color":null}"#,
        );
        assert!(matches!(
            next_action,
            Ok(DodopaymentsNextAction::QrCodeInformation { qr_code_url: Some(ref url) })
                if url == "upi://pay?pa=merchant@bank&am=500.00&cu=INR"
        ));
        let without_link = serde_json::from_str::<DodopaymentsNextAction>(
            r#"{"type":"qr_code_information","image_data_url":"data:image/png;base64,iVBORw0KGgo","qr_code_url":null}"#,
        );
        assert!(matches!(
            without_link,
            Ok(DodopaymentsNextAction::QrCodeInformation { qr_code_url: None })
        ));
    }
}
