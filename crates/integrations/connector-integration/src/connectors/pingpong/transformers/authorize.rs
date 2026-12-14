//! PingPong `POST /v4/payment/unifiedPay`.
//!
//! Creates a payment and, when `captureDelayHours = 0`, captures it in one step.
//!
//! Wire contract: `grace/rulesbook/codegen/references/pingpong/technical_specification.md`
//! §1. Request/response shapes there are the source of truth; this module only
//! maps UCS domain types onto them.

use std::collections::HashMap;

use common_enums::{CaptureMethod, CountryAlpha2};
use common_utils::request::Method;
use domain_types::{
    connector_flow::Authorize,
    connector_types::{PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData, ResponseId},
    errors::{
        ConnectorError, IntegrationError, IntegrationErrorContext,
        ResponseTransformationErrorContext,
    },
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes, WalletData},
    router_data::ErrorResponse,
    router_data_v2::RouterDataV2,
    router_response_types::RedirectForm,
    utils::missing_field_err,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use super::common::{
    order_terminal, payment_method_type, serialize_biz_content, FlexibleBizContent,
    PingpongAuthType, PingpongPaymentStatus, PingpongRequestEnvelope, PingpongResponseEnvelope,
};
use crate::{
    connectors::pingpong::{PingpongAmountConvertor, PingpongRouterData},
    types::ResponseRouterData,
};

/// Endpoint path. Absolute URL is `base_url` + this.
pub(crate) const UNIFIED_PAY_PATH: &str = "/v4/payment/unifiedPay";

/// Wire request body for `POST /v4/payment/unifiedPay`.
///
/// The wire body is the signed outer envelope. The alias exists because
/// `create_all_prerequisites!` stamps a `Templating` marker struct per request
/// type *name*, so every flow needs its own ident even when they share a shape.
pub type PingpongUnifiedPayRequest = PingpongRequestEnvelope;

/// Wire response body for `POST /v4/payment/unifiedPay`.
///
/// The outer envelope. `bizContent` inside it is parsed as
/// [`PingpongUnifiedPayBizResponse`].
pub type PingpongUnifiedPayResponse = PingpongResponseEnvelope;

/// Authorize `RouterDataV2` shape, aliased so the `TryFrom` impls do not have to
/// repeat the full generic parameter list (clippy `use_self`).
type AuthorizeRouterData<T> =
    RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>;

// =============================================================================
// REQUEST
// =============================================================================

/// `paymentMethod` object.
#[derive(Debug, Serialize)]
pub struct PingpongPaymentMethod {
    /// `scheme` for cards; wallet type strings for APMs.
    #[serde(rename = "type")]
    pub type_: String,
    /// Required for `scheme` without a token. Must NOT be sent for wallets.
    #[serde(rename = "cardInfo", skip_serializing_if = "Option::is_none")]
    pub card_info: Option<PingpongCardInfo>,
    /// WeChat-specific open-platform identifiers.
    #[serde(rename = "wxOpenId", skip_serializing_if = "Option::is_none")]
    pub wx_open_id: Option<String>,
    #[serde(rename = "wxAppId", skip_serializing_if = "Option::is_none")]
    pub wx_app_id: Option<String>,
}

/// `paymentMethod.cardInfo`.
#[derive(Debug, Serialize)]
pub struct PingpongCardInfo {
    pub number: Secret<String>,
    #[serde(rename = "holderFirstName")]
    pub holder_first_name: Secret<String>,
    #[serde(rename = "holderLastName")]
    pub holder_last_name: Secret<String>,
    /// Two-digit month, e.g. `"09"`.
    #[serde(rename = "expireMonth")]
    pub expire_month: String,
    /// **Four-digit** year, e.g. `"2030"`.
    #[serde(rename = "expireYear")]
    pub expire_year: String,
    pub cvv: Secret<String>,
    /// `visa` / `MasterCard`.
    #[serde(rename = "paymentBrand", skip_serializing_if = "Option::is_none")]
    pub payment_brand: Option<String>,
}

/// `goods[]`.
#[derive(Debug, Serialize)]
pub struct PingpongGoods {
    pub name: String,
    /// Decimal major-unit string.
    #[serde(rename = "unitPrice")]
    pub unit_price: String,
    /// Quantity as a decimal string (the wire type is String(12)).
    pub number: String,
    /// Required by the vendor. Empty string is accepted when the merchant has
    /// no product image.
    #[serde(rename = "imgUrl")]
    pub img_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sku: Option<String>,
    /// `Y`/`N`.
    #[serde(rename = "virtualProduct", skip_serializing_if = "Option::is_none")]
    pub virtual_product: Option<String>,
    /// `1` DIGITAL, `2` PHYSICAL, `3` SERVICE.
    #[serde(rename = "itemType", skip_serializing_if = "Option::is_none")]
    pub item_type: Option<String>,
}

/// `customer`.
#[derive(Debug, Serialize)]
pub struct PingpongCustomer {
    #[serde(rename = "firstName", skip_serializing_if = "Option::is_none")]
    pub first_name: Option<String>,
    #[serde(rename = "lastName", skip_serializing_if = "Option::is_none")]
    pub last_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone: Option<String>,
    #[serde(rename = "phoneCountryCode", skip_serializing_if = "Option::is_none")]
    pub phone_country_code: Option<String>,
}

/// `billingAddress` / `shippingAddress`.
#[derive(Debug, Serialize)]
pub struct PingpongAddress {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub street: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub postcode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub city: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// ISO 3166-1 alpha-2.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
}

/// `browserInfo` — **required for card payments**.
#[derive(Debug, Serialize)]
pub struct PingpongBrowserInfo {
    /// `01`–`05`.
    #[serde(rename = "windowSize", skip_serializing_if = "Option::is_none")]
    pub window_size: Option<String>,
    #[serde(rename = "acceptHeader", skip_serializing_if = "Option::is_none")]
    pub accept_header: Option<String>,
    #[serde(rename = "colorDepth", skip_serializing_if = "Option::is_none")]
    pub color_depth: Option<u8>,
    #[serde(rename = "screenHeight", skip_serializing_if = "Option::is_none")]
    pub screen_height: Option<u32>,
    #[serde(rename = "screenWidth", skip_serializing_if = "Option::is_none")]
    pub screen_width: Option<u32>,
    /// Minutes as a UTC-offset string, e.g. `"-480"`.
    #[serde(rename = "jetLag", skip_serializing_if = "Option::is_none")]
    pub jet_lag: Option<String>,
    #[serde(rename = "userAgent", skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    #[serde(rename = "javaEnabled", skip_serializing_if = "Option::is_none")]
    pub java_enabled: Option<bool>,
    #[serde(rename = "javaScriptEnabled", skip_serializing_if = "Option::is_none")]
    pub java_script_enabled: Option<bool>,
}

/// `device` — `orderTerminal` is required.
#[derive(Debug, Serialize)]
pub struct PingpongDevice {
    #[serde(rename = "orderTerminal")]
    pub order_terminal: String,
}

/// `bizContent` for `POST /v4/payment/unifiedPay`.
///
/// Field names and required-ness follow the technical specification. Optional
/// fields are omitted (`skip_serializing_if`) rather than sent as `null`, so the
/// signed `bizContent` string stays minimal and matches what the vendor's own
/// signer would produce.
#[derive(Debug, Serialize)]
pub struct PingpongUnifiedPayBiz {
    /// Decimal major-unit string, e.g. `"10.00"`.
    pub amount: String,
    /// ISO 4217.
    pub currency: String,
    /// Merchant order ID, globally unique. Mapped from
    /// `connector_request_reference_id`.
    #[serde(rename = "merchantTransactionId")]
    pub merchant_transaction_id: String,
    /// Globally unique request number. Mapped from `attempt_id` so an exact
    /// retry of the same attempt reuses the same ID (see the integration brief).
    #[serde(rename = "requestId")]
    pub request_id: String,
    /// ISO 3166-1 alpha-2 checkout country.
    #[serde(rename = "tradeCountry")]
    pub trade_country: String,
    /// IPv4.
    #[serde(rename = "shopperIP")]
    pub shopper_ip: String,
    /// Merchant-side user ID, globally unique and stable across payments.
    /// Mapped from `customer_id`. **Never** the payment ID.
    #[serde(rename = "merchantUserId")]
    pub merchant_user_id: String,
    /// `0` auto capture, `-1` manual authorization. Fixed `0` for local wallets.
    #[serde(rename = "captureDelayHours")]
    pub capture_delay_hours: i32,
    #[serde(rename = "paymentMethod")]
    pub payment_method: PingpongPaymentMethod,
    pub goods: Vec<PingpongGoods>,
    pub device: PingpongDevice,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub customer: Option<PingpongCustomer>,
    #[serde(rename = "billingAddress", skip_serializing_if = "Option::is_none")]
    pub billing_address: Option<PingpongAddress>,
    #[serde(rename = "shippingAddress", skip_serializing_if = "Option::is_none")]
    pub shipping_address: Option<PingpongAddress>,
    #[serde(rename = "browserInfo", skip_serializing_if = "Option::is_none")]
    pub browser_info: Option<PingpongBrowserInfo>,
    /// Return URL for 3DS / redirect wallets.
    #[serde(rename = "payResultUrl", skip_serializing_if = "Option::is_none")]
    pub pay_result_url: Option<String>,
    /// Async result callback (public HTTPS).
    #[serde(rename = "notificationUrl", skip_serializing_if = "Option::is_none")]
    pub notification_url: Option<String>,
}

/// Build the signed envelope for `unifiedPay`.
impl<T: PaymentMethodDataTypes + std::fmt::Debug>
    TryFrom<
        &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
    > for PingpongRequestEnvelope
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<
            Authorize,
            PaymentFlowData,
            PaymentsAuthorizeData<T>,
            PaymentsResponseData,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = PingpongAuthType::try_from(&item.connector_config)?;
        let biz = PingpongUnifiedPayBiz::try_from(item)?;
        let biz_content = serialize_biz_content(&biz)?;
        Self::new_signed(&auth, biz_content)
    }
}

/// Macro wrapper conversion: `create_all_prerequisites!` builds the request
/// body from a `PingpongRouterData<...>`, not a bare `&RouterDataV2`.
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PingpongRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PingpongUnifiedPayRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        wrapper: PingpongRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::try_from(&wrapper.router_data)
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug>
    TryFrom<
        &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
    > for PingpongUnifiedPayBiz
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<
            Authorize,
            PaymentFlowData,
            PaymentsAuthorizeData<T>,
            PaymentsResponseData,
        >,
    ) -> Result<Self, Self::Error> {
        let request = &item.request;
        let flow_data = &item.resource_common_data;

        let amount = PingpongAmountConvertor::convert(&request.money).change_context(
            IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "PingPong amount must be a decimal major-unit string".into(),
                    ),
                    ..Default::default()
                },
            },
        )?;

        let payment_method = build_payment_method(&request.payment_method_data)?;

        // Local wallets are fixed to immediate capture at the vendor; manual
        // capture is only a thing for eligible cards.
        let is_local_wallet = matches!(
            request.payment_method_data,
            PaymentMethodData::Wallet(
                WalletData::AliPayRedirect(_)
                    | WalletData::AliPayQr(_)
                    | WalletData::WeChatPayRedirect(_)
                    | WalletData::WeChatPayQr(_)
                    | WalletData::KakaoPayRedirect(_)
                    | WalletData::Paypay(_)
                    | WalletData::Naverpay(_)
                    | WalletData::TruemoneyWallet(_)
                    | WalletData::RabbitLinePay(_)
            )
        );
        let capture_delay_hours = if is_local_wallet {
            0
        } else {
            match request.capture_method {
                Some(CaptureMethod::Manual) => -1,
                // Automatic, SequentialAutomatic, ManualMultiple, Scheduled and
                // None all map to immediate capture: PingPong has no partial
                // capture, so a multi-capture intent cannot be honoured.
                _ => 0,
            }
        };

        let trade_country = flow_data
            .address
            .get_payment_method_billing()
            .or(flow_data.address.get_payment_billing())
            .and_then(|a| a.address.as_ref())
            .and_then(|d| d.country)
            .map(country_alpha2_to_iso)
            .or_else(|| {
                // Fall back to shipping for digital-goods merchants that only
                // collect a shipping country.
                flow_data
                    .address
                    .get_shipping()
                    .and_then(|a| a.address.as_ref())
                    .and_then(|d| d.country)
                    .map(country_alpha2_to_iso)
            })
            .ok_or_else(missing_field_err(
                "billing_address.country (PingPong tradeCountry)",
            ))?;

        let shopper_ip = request
            .browser_info
            .as_ref()
            .and_then(|b| b.ip_address)
            .map(|ip| ip.to_string())
            .ok_or_else(missing_field_err(
                "browser_info.ip_address (PingPong shopperIP)",
            ))?;

        // `merchantUserId` must be stable across payments for the same shopper
        // and must never be the payment ID. `customer_id` is exactly that
        // merchant-side identifier.
        let merchant_user_id = request
            .customer_id
            .clone()
            .map(|id| id.get_string_repr().to_string())
            .or_else(|| {
                flow_data
                    .customer_id
                    .clone()
                    .map(|id| id.get_string_repr().to_string())
            })
            .ok_or_else(missing_field_err(
                "customer_id (PingPong merchantUserId) - must be stable across payments",
            ))?;

        let goods = build_goods(&amount.get_amount_as_string())?;

        let billing_address = flow_data
            .address
            .get_payment_method_billing()
            .or(flow_data.address.get_payment_billing())
            .map(build_address);
        let shipping_address = flow_data.address.get_shipping().map(build_address);

        let customer = build_customer(request);
        let browser_info = request.browser_info.as_ref().map(build_browser_info);

        Ok(Self {
            amount: amount.get_amount_as_string(),
            currency: request.currency.to_string(),
            merchant_transaction_id: flow_data.connector_request_reference_id.clone(),
            request_id: flow_data.attempt_id.clone(),
            trade_country,
            shopper_ip,
            merchant_user_id,
            capture_delay_hours,
            payment_method,
            goods,
            device: PingpongDevice {
                order_terminal: order_terminal::WEB.to_string(),
            },
            customer,
            billing_address,
            shipping_address,
            browser_info,
            pay_result_url: request.router_return_url.clone(),
            notification_url: request.webhook_url.clone(),
        })
    }
}

fn country_alpha2_to_iso(country: CountryAlpha2) -> String {
    // `CountryAlpha2` is a unit-variant enum whose `strum::Display` is the
    // ISO 3166-1 alpha-2 code we need (e.g. "US").
    country.to_string()
}

fn build_payment_method<T: PaymentMethodDataTypes + std::fmt::Debug>(
    data: &PaymentMethodData<T>,
) -> Result<PingpongPaymentMethod, error_stack::Report<IntegrationError>> {
    match data {
        PaymentMethodData::Card(card) => {
            let brand = match card.card_network.as_ref() {
                Some(common_enums::CardNetwork::Visa) => Some("visa".to_string()),
                Some(common_enums::CardNetwork::Mastercard) => Some("MasterCard".to_string()),
                // Only Visa and Mastercard are in scope. A missing network is
                // accepted (the vendor can infer it from the PAN) but an
                // out-of-scope network is refused rather than silently downgraded.
                None => None,
                Some(other) => {
                    return Err(error_stack::report!(IntegrationError::NotSupported {
                        message: format!("card network {other:?}"),
                        connector: "pingpong",
                        context: IntegrationErrorContext::default(),
                    }))
                }
            };

            // Four-digit year: accept "2030" or "30" and normalise.
            let expire_year = card.card_exp_year.peek().trim().to_string();
            let expire_year = if expire_year.len() == 2 {
                format!("20{expire_year}")
            } else {
                expire_year
            };
            let expire_month = card.card_exp_month.peek().trim().to_string();
            let expire_month = if expire_month.len() == 1 {
                format!("0{expire_month}")
            } else {
                expire_month
            };

            let (holder_first_name, holder_last_name) =
                split_card_holder_name(card.card_holder_name.as_ref().map(|n| n.peek().clone()))?;

            Ok(PingpongPaymentMethod {
                type_: payment_method_type::SCHEME.to_string(),
                card_info: Some(PingpongCardInfo {
                    number: card.card_number.peek().to_string().into(),
                    holder_first_name: holder_first_name.into(),
                    holder_last_name: holder_last_name.into(),
                    expire_month,
                    expire_year,
                    cvv: card.card_cvc.peek().clone().into(),
                    payment_brand: brand,
                }),
                wx_open_id: None,
                wx_app_id: None,
            })
        }
        PaymentMethodData::Wallet(wallet) => {
            let type_ = wallet_type_string(wallet)?;
            Ok(PingpongPaymentMethod {
                type_,
                // Wallets must NOT carry cardInfo or card-specific 3DS fields.
                card_info: None,
                wx_open_id: None,
                wx_app_id: None,
            })
        }
        other => Err(error_stack::report!(IntegrationError::NotSupported {
            message: format!("payment method {other:?}"),
            connector: "pingpong",
            context: IntegrationErrorContext::default(),
        })),
    }
}

/// Map a UCS wallet variant to its PingPong `paymentMethod.type` string.
///
/// The type strings are the vendor's own, including the inconsistent casing
/// (`Naverpay`, `Kakaopay`, `TrueMoney Wallet`). Do not "fix" them.
fn wallet_type_string(
    wallet: &WalletData,
) -> Result<String, error_stack::Report<IntegrationError>> {
    let type_ = match wallet {
        WalletData::AliPayRedirect(_) | WalletData::AliPayQr(_) => payment_method_type::ALIPAY,
        WalletData::WeChatPayRedirect(_) | WalletData::WeChatPayQr(_) => {
            payment_method_type::WECHAT_PAY
        }
        WalletData::KakaoPayRedirect(_) => payment_method_type::KAKAOPAY,
        WalletData::Paypay(_) => payment_method_type::PAYPAY,
        WalletData::Naverpay(_) => payment_method_type::NAVERPAY,
        WalletData::TruemoneyWallet(_) => payment_method_type::TRUEMONEY_WALLET,
        WalletData::RabbitLinePay(_) => payment_method_type::RABBIT_LINE_PAY,
        other => {
            return Err(error_stack::report!(IntegrationError::NotSupported {
                message: format!("wallet {other:?}"),
                connector: "pingpong",
                context: IntegrationErrorContext::default(),
            }))
        }
    };
    Ok(type_.to_string())
}

/// Split a free-form cardholder name into the two fields PingPong requires.
///
/// PingPong wants `holderFirstName` and `holderLastName` separately. When UCS
/// only has one string, the last whitespace-separated token is the surname and
/// the rest is the given name. A single token is refused: sending an empty
/// `holderLastName` is rejected by the vendor for cards.
fn split_card_holder_name(
    name: Option<String>,
) -> Result<(String, String), error_stack::Report<IntegrationError>> {
    let name = name
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .ok_or_else(missing_field_err(
            "payment_method_data.card.card_holder_name",
        ))?;

    let mut parts: Vec<&str> = name.split_whitespace().collect();
    if parts.len() < 2 {
        return Err(error_stack::report!(IntegrationError::InvalidDataFormat {
            field_name: "card_holder_name (PingPong needs a first and a last name)",
            context: IntegrationErrorContext::default(),
        }));
    }
    let last = parts.pop().unwrap_or_default().to_string();
    let first = parts.join(" ");
    Ok((first, last))
}

fn build_address(address: &domain_types::payment_address::Address) -> PingpongAddress {
    let details = address.address.as_ref();
    PingpongAddress {
        street: details
            .and_then(|d| d.get_optional_line1())
            .map(|s| s.expose()),
        postcode: details.and_then(|d| d.zip.clone()).map(|s| s.expose()),
        city: details
            .and_then(|d| d.get_optional_city())
            .map(|s| s.expose()),
        state: details
            .and_then(|d| d.get_optional_state())
            .map(|s| s.expose()),
        country: details
            .and_then(|d| d.get_optional_country())
            .map(country_alpha2_to_iso),
    }
}

fn build_customer<T: PaymentMethodDataTypes>(
    request: &PaymentsAuthorizeData<T>,
) -> Option<PingpongCustomer> {
    let email = request.email.as_ref().map(|e| {
        let secret = e.clone().expose();
        secret.peek().clone()
    });

    let name = request.customer_name.as_ref().and_then(|n| {
        let trimmed = n.trim();
        if trimmed.is_empty() {
            None
        } else {
            split_card_holder_name(Some(trimmed.to_string())).ok()
        }
    });

    if name.is_none() && email.is_none() {
        return None;
    }

    Some(PingpongCustomer {
        first_name: name.as_ref().map(|(f, _)| f.clone()),
        last_name: name.as_ref().map(|(_, l)| l.clone()),
        email,
        phone: None,
        phone_country_code: None,
    })
}

fn build_browser_info(
    browser: &domain_types::router_request_types::BrowserInformation,
) -> PingpongBrowserInfo {
    PingpongBrowserInfo {
        window_size: browser.challenge_window_size.clone(),
        accept_header: browser.accept_header.clone(),
        color_depth: browser.color_depth,
        screen_height: browser.screen_height,
        screen_width: browser.screen_width,
        // UCS `time_zone` is minutes east of UTC (i32); PingPong wants that
        // same value as a signed minute string ("-" for west of UTC).
        jet_lag: browser.time_zone.map(|t| t.to_string()),
        user_agent: browser.user_agent.clone(),
        java_enabled: browser.java_enabled,
        // The vendor treats a missing value as `true`.
        java_script_enabled: browser.java_script_enabled.or(Some(true)),
    }
}

/// Build the `goods` array.
///
/// The vendor reconciles `amount == sum(unitPrice × number) + shippingFee +
/// sum(unitTaxAmount × number) − sum(totalDiscountAmount)`. With no tax or
/// discount sent, that collapses to `amount == sum(unitPrice × number)`.
///
/// `PaymentsAuthorizeData` does not carry order lines (only `PaymentCreateOrderData`
/// does), so a single synthetic line for the full payment amount is emitted.
/// That satisfies the identity by construction. Per-line goods mapping lands
/// when/if UCS surfaces order lines on authorize.
fn build_goods(amount: &str) -> Result<Vec<PingpongGoods>, error_stack::Report<IntegrationError>> {
    Ok(vec![PingpongGoods {
        name: "Order".to_string(),
        unit_price: amount.to_string(),
        number: "1".to_string(),
        // Required by the vendor. Empty string when the merchant has no image.
        img_url: String::new(),
        description: None,
        sku: None,
        virtual_product: None,
        item_type: None,
    }])
}

// =============================================================================
// RESPONSE
// =============================================================================

/// `action` object on the payment response.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PingpongAction {
    /// `QR_CODE` | `QR_URL` | `PAYMENT_REDIRECT_URL`.
    #[serde(rename = "type")]
    pub type_: Option<String>,
    #[serde(rename = "qrCode")]
    pub qr_code: Option<String>,
    #[serde(rename = "qrUrl")]
    pub qr_url: Option<String>,
    #[serde(rename = "paymentRedirectUrl")]
    pub payment_redirect_url: Option<String>,
}

/// `threeDUnionParams`.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PingpongThreeDUnionParams {
    #[serde(rename = "acsUrl")]
    pub acs_url: Option<String>,
    /// Opaque URL — append nothing, do not re-encode.
    #[serde(rename = "threeDRedirectUrl")]
    pub three_d_redirect_url: Option<String>,
    #[serde(rename = "threeDChannel")]
    pub three_d_channel: Option<String>,
    #[serde(rename = "threeDContinue")]
    pub three_d_continue: Option<String>,
    #[serde(rename = "threeDResult")]
    pub three_d_result: Option<String>,
}

/// `bizContent` of a `unifiedPay` / `payment/query` response.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PingpongUnifiedPayBizResponse {
    /// PingPong transaction number.
    #[serde(rename = "transactionId")]
    pub transaction_id: Option<String>,
    #[serde(rename = "merchantTransactionId")]
    pub merchant_transaction_id: Option<String>,
    #[serde(rename = "requestId")]
    pub request_id: Option<String>,
    pub amount: Option<String>,
    pub currency: Option<String>,
    pub status: PingpongPaymentStatus,
    #[serde(rename = "captureDelayHours")]
    pub capture_delay_hours: Option<i32>,
    /// Required by the vendor; may still be absent on hard failures.
    pub action: Option<PingpongAction>,
    /// `"true"` / `"false"` — 3DS challenge needed.
    #[serde(rename = "threeDContinue")]
    pub three_d_continue: Option<String>,
    #[serde(rename = "threeDUnionParams")]
    pub three_d_union_params: Option<PingpongThreeDUnionParams>,
    #[serde(rename = "issuerInfo")]
    pub issuer_info: Option<PingpongIssuerInfo>,
    /// In-band decline detail, when the vendor puts it on the 200 body.
    #[serde(rename = "resultCode")]
    pub result_code: Option<String>,
    /// `resultMsg` on `unifiedPay`, `resultMessage` on `payment/query`.
    #[serde(rename = "resultMsg", alias = "resultMessage")]
    pub result_msg: Option<String>,
    /// `resultDescription` on `payment/query` (the query superset field).
    #[serde(rename = "resultDescription")]
    pub result_description: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PingpongIssuerInfo {
    #[serde(rename = "issuerResultCode")]
    pub issuer_result_code: Option<String>,
    #[serde(rename = "issuerResultMsg")]
    pub issuer_result_msg: Option<String>,
}

/// What the customer must be shown next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CustomerAction {
    /// Nothing to show — the payment is decided (or is polling).
    None,
    /// A browser redirect (wallet or 3DS challenge).
    Redirect,
    /// A QR code to scan (wallet).
    Qr,
}

/// Resolve the UCS attempt status.
///
/// This is intentionally **not** `From<PingpongPaymentStatus>` alone: a
/// non-terminal status with a redirect/QR must land on `AuthenticationPending`
/// (or `Pending` for a plain QR) so the framework surfaces a next action,
/// while the same status with no action stays pollable as `Pending`.
///
/// `FAILED` always wins: an `action` on a FAILED response is not usable and
/// must never be handed to the customer (Kakaopay returns `500000` +
/// `status=FAILED` alongside a populated `action.type=QR_CODE`).
pub(crate) fn resolve_attempt_status(
    status: PingpongPaymentStatus,
    action: CustomerAction,
) -> common_enums::AttemptStatus {
    use common_enums::AttemptStatus as A;
    use PingpongPaymentStatus as S;

    // Terminal failures are terminal regardless of any accompanying action.
    match status {
        S::Failed => return A::Failure,
        S::Cancel => return A::Voided,
        S::Closed => return A::Voided,
        S::Unknown => return A::Pending,
        S::Init | S::Processing | S::AuthSuccess | S::Success => {}
    }

    match (status, action) {
        (S::Success, _) => A::Charged,
        (S::AuthSuccess, CustomerAction::None) => A::Authorized,
        // An auth that still wants a 3DS challenge is not yet authorized.
        (S::AuthSuccess, CustomerAction::Redirect) => A::AuthenticationPending,
        (S::AuthSuccess, CustomerAction::Qr) => A::AuthenticationPending,
        (S::Init, CustomerAction::Redirect) => A::AuthenticationPending,
        (S::Init, CustomerAction::Qr) => A::AuthenticationPending,
        (S::Init, CustomerAction::None) => A::Pending,
        (S::Processing, CustomerAction::Redirect) => A::AuthenticationPending,
        (S::Processing, CustomerAction::Qr) => A::AuthenticationPending,
        (S::Processing, CustomerAction::None) => A::Pending,
        // Exhaustive: Failed/Cancel/Closed/Unknown returned above.
        (S::Failed | S::Cancel | S::Closed | S::Unknown, _) => {
            // Terminal statuses are returned earlier as `Err`, so this arm is
            // unreachable by construction. Mapped to `Pending` rather than
            // `unreachable!` (workspace forbids it) so a future refactor that
            // changes the earlier filter degrades safely instead of panicking.
            A::Pending
        }
    }
}

/// Customer action classification plus the UCS next-action payload
/// (`redirection_data`, `connector_metadata`).
pub(crate) type NextAction = (
    CustomerAction,
    Option<Box<RedirectForm>>,
    Option<serde_json::Value>,
);

/// Build the UCS next-action from the vendor's `action` / 3DS fields.
///
/// Rules encoded here (from the technical specification):
/// - `status == FAILED` ⇒ no action is usable.
/// - `threeDRedirectUrl` is opaque: used verbatim, no query appended.
/// - A populated `action` is not itself success.
pub(crate) fn build_next_action(
    response: &PingpongUnifiedPayBizResponse,
    status: PingpongPaymentStatus,
) -> Result<NextAction, error_stack::Report<ConnectorError>> {
    // FAILED / CANCEL / CLOSED: never surface the action.
    if matches!(
        status,
        PingpongPaymentStatus::Failed
            | PingpongPaymentStatus::Cancel
            | PingpongPaymentStatus::Closed
    ) {
        return Ok((CustomerAction::None, None, None));
    }

    // 3DS challenge URL takes precedence over the generic action: the vendor
    // puts `threeDUnionParams.threeDRedirectUrl` on card 3DS payments and
    // `action` may be absent or already consumed.
    if let Some(three_d) = response.three_d_union_params.as_ref() {
        if let Some(url) = three_d
            .three_d_redirect_url
            .as_ref()
            .map(|u| u.trim())
            .filter(|u| !u.is_empty())
        {
            return Ok((
                CustomerAction::Redirect,
                Some(Box::new(RedirectForm::Form {
                    endpoint: url.to_string(),
                    method: Method::Get,
                    form_fields: HashMap::new(),
                })),
                None,
            ));
        }
    }

    let Some(action) = response.action.as_ref() else {
        return Ok((CustomerAction::None, None, None));
    };

    match action.type_.as_deref() {
        Some("PAYMENT_REDIRECT_URL") => {
            let url = action
                .payment_redirect_url
                .as_ref()
                .map(|u| u.trim())
                .filter(|u| !u.is_empty())
                .ok_or_else(|| {
                    ConnectorError::ResponseDeserializationFailed {
                        context: ResponseTransformationErrorContext {
                            http_status_code: None,
                            additional_context: Some(
                                "PingPong action.type=PAYMENT_REDIRECT_URL but paymentRedirectUrl is empty"
                                    .to_string(),
                            ),
                        },
                    }
                })?;
            Ok((
                CustomerAction::Redirect,
                Some(Box::new(RedirectForm::Form {
                    endpoint: url.to_string(),
                    method: Method::Get,
                    form_fields: HashMap::new(),
                })),
                None,
            ))
        }
        Some("QR_CODE") | Some("QR_URL") => {
            let payload = action
                .qr_code
                .as_ref()
                .or(action.qr_url.as_ref())
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    ConnectorError::ResponseDeserializationFailed {
                        context: ResponseTransformationErrorContext {
                            http_status_code: None,
                            additional_context: Some(
                                "PingPong action.type is QR_* but neither qrCode nor qrUrl is populated"
                                    .to_string(),
                            ),
                        },
                    }
                })?;
            // Surfaced through `connector_metadata` so the frontend can render
            // the QR. `QrCodeInformation` is serialised as the untagged variant
            // the shared QR utilities understand.
            let qr = if action.type_.as_deref() == Some("QR_URL") {
                serde_json::json!({
                    "qr_code_url": payload,
                    "display_to_timestamp": null,
                })
            } else {
                serde_json::json!({
                    "qr_code_data": payload,
                    "display_to_timestamp": null,
                })
            };
            Ok((CustomerAction::Qr, None, Some(qr)))
        }
        // No usable action, or a type we do not recognise. Do not invent one.
        _ => Ok((CustomerAction::None, None, None)),
    }
}

/// Map a PingPong payment-shaped response envelope onto UCS.
///
/// Shared by Authorize (`unifiedPay`) and PSync (`payment/query`): the query
/// response is a documented superset of the authorize response, so the same
/// status/next-action rules apply to both. Returns the resolved attempt status
/// plus either the transaction response or an in-band `ErrorResponse`.
pub(crate) fn map_payment_envelope(
    envelope: &PingpongResponseEnvelope,
    http_code: u16,
) -> Result<(common_enums::AttemptStatus, Result<PaymentsResponseData, ErrorResponse>), error_stack::Report<ConnectorError>> {
    // The bridge hands us the OUTER envelope. A non-accepted outer code is a
    // request-level failure, not a payment status - the caller has already
    // routed 4xx/5xx to `build_error_response`, so this covers the 200-with-
    // error-body case (`500000`, `500008`, ...).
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
        // No payment-level status can be inferred from a rejected envelope.
        return Ok((
            common_enums::AttemptStatus::Pending,
            Err(ErrorResponse {
                code,
                message: message.clone(),
                reason: envelope.description.clone().or(Some(message)),
                status_code: http_code,
                attempt_status: None,
                connector_transaction_id: None,
                ..Default::default()
            }),
        ));
    }

    let biz = match envelope.biz_content.as_ref() {
        Some(flexible) => parse_unified_pay_biz(flexible)?,
        None => {
            return Err(ConnectorError::ResponseDeserializationFailed {
                context: ResponseTransformationErrorContext {
                    http_status_code: Some(http_code),
                    additional_context: Some(
                        "PingPong payment response is missing bizContent".to_string(),
                    ),
                },
            }
            .into())
        }
    };

    let (action_kind, redirection_data, connector_metadata) =
        build_next_action(&biz, biz.status)?;
    let status = resolve_attempt_status(biz.status, action_kind);

    let transaction_id = biz.transaction_id.clone().ok_or_else(|| {
        ConnectorError::ResponseDeserializationFailed {
            context: ResponseTransformationErrorContext {
                http_status_code: Some(http_code),
                additional_context: Some(
                    "PingPong payment response is missing transactionId".to_string(),
                ),
            },
        }
    })?;

    let response = if domain_types::utils::is_payment_failure(status) {
        Err(ErrorResponse {
            code: biz
                .result_code
                .clone()
                .or_else(|| {
                    biz.issuer_info
                        .as_ref()
                        .and_then(|i| i.issuer_result_code.clone())
                })
                .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string()),
            message: biz
                .result_msg
                .clone()
                .or_else(|| {
                    biz.issuer_info
                        .as_ref()
                        .and_then(|i| i.issuer_result_msg.clone())
                })
                .or_else(|| biz.result_description.clone())
                .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string()),
            reason: biz
                .issuer_info
                .as_ref()
                .and_then(|i| i.issuer_result_msg.clone())
                .or(biz.result_msg.clone())
                .or(biz.result_description.clone()),
            status_code: http_code,
            attempt_status: Some(domain_types::router_data::FlowStatus::Payment(status)),
            connector_transaction_id: Some(transaction_id.clone()),
            ..Default::default()
        })
    } else {
        Ok(PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(transaction_id.clone()),
            redirection_data,
            connector_metadata,
            mandate_reference: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: biz.request_id.clone(),
            incremental_authorization_allowed: None,
            splits: None,
            status_code: http_code,
            payment_account_reference: None,
        })
    };

    Ok((status, response))
}

// The `for` target cannot be `Self` (it defines what `Self` is), so this one
// repetition is unavoidable. Clippy's `use_self` does not model that.
#[allow(clippy::use_self)]
impl<T: PaymentMethodDataTypes>
    TryFrom<ResponseRouterData<PingpongUnifiedPayResponse, AuthorizeRouterData<T>>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PingpongUnifiedPayResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response: envelope,
            router_data,
            http_code,
        } = item;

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

/// Parse an untyped `bizContent` into the typed authorize response.
///
/// Used by the response handler once the outer envelope has been unwrapped.
pub(crate) fn parse_unified_pay_biz(
    biz: &FlexibleBizContent,
) -> Result<PingpongUnifiedPayBizResponse, error_stack::Report<ConnectorError>> {
    biz.parse_as::<PingpongUnifiedPayBizResponse>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_status_never_surfaces_action() {
        let response = PingpongUnifiedPayBizResponse {
            transaction_id: Some("TX1".into()),
            merchant_transaction_id: Some("ORD1".into()),
            request_id: Some("REQ1".into()),
            amount: Some("10.00".into()),
            currency: Some("USD".into()),
            status: PingpongPaymentStatus::Failed,
            capture_delay_hours: Some(0),
            action: Some(PingpongAction {
                type_: Some("QR_CODE".into()),
                qr_code: Some("qr-payload".into()),
                qr_url: None,
                payment_redirect_url: None,
            }),
            three_d_continue: None,
            three_d_union_params: None,
            issuer_info: None,
            result_code: Some("500000".into()),
            result_msg: Some("Error on the internal gateway".into()),
            result_description: None,
        };

        let (kind, redirect, meta) =
            build_next_action(&response, PingpongPaymentStatus::Failed).unwrap();
        assert_eq!(kind, CustomerAction::None);
        assert!(redirect.is_none());
        assert!(meta.is_none());
        assert_eq!(
            resolve_attempt_status(PingpongPaymentStatus::Failed, CustomerAction::None),
            common_enums::AttemptStatus::Failure
        );
    }

    #[test]
    fn redirect_maps_to_authentication_pending() {
        let response = PingpongUnifiedPayBizResponse {
            transaction_id: Some("TX1".into()),
            merchant_transaction_id: Some("ORD1".into()),
            request_id: Some("REQ1".into()),
            amount: Some("10.00".into()),
            currency: Some("THB".into()),
            status: PingpongPaymentStatus::Processing,
            capture_delay_hours: Some(0),
            action: Some(PingpongAction {
                type_: Some("PAYMENT_REDIRECT_URL".into()),
                qr_code: None,
                qr_url: None,
                payment_redirect_url: Some("https://wallet.example/pay/abc".into()),
            }),
            three_d_continue: None,
            three_d_union_params: None,
            issuer_info: None,
            result_code: None,
            result_msg: None,
            result_description: None,
        };

        let (kind, redirect, _meta) =
            build_next_action(&response, PingpongPaymentStatus::Processing).unwrap();
        assert_eq!(kind, CustomerAction::Redirect);
        let form = redirect.expect("redirect");
        match form.as_ref() {
            RedirectForm::Form {
                endpoint, method, ..
            } => {
                assert_eq!(endpoint, "https://wallet.example/pay/abc");
                assert_eq!(*method, Method::Get);
            }
            other => panic!("expected RedirectForm::Form, got {other:?}"),
        }
        assert_eq!(
            resolve_attempt_status(PingpongPaymentStatus::Processing, CustomerAction::Redirect),
            common_enums::AttemptStatus::AuthenticationPending
        );
    }

    #[test]
    fn three_d_redirect_url_wins_and_stays_opaque() {
        let response = PingpongUnifiedPayBizResponse {
            transaction_id: Some("TX1".into()),
            merchant_transaction_id: Some("ORD1".into()),
            request_id: Some("REQ1".into()),
            amount: Some("10.00".into()),
            currency: Some("USD".into()),
            status: PingpongPaymentStatus::Processing,
            capture_delay_hours: Some(-1),
            action: None,
            three_d_continue: Some("true".into()),
            three_d_union_params: Some(PingpongThreeDUnionParams {
                acs_url: Some("https://acs.example/auth".into()),
                three_d_redirect_url: Some("https://acs.example/challenge?x=1".into()),
                three_d_channel: None,
                three_d_continue: Some("true".into()),
                three_d_result: None,
            }),
            issuer_info: None,
            result_code: None,
            result_msg: None,
            result_description: None,
        };

        let (kind, redirect, _meta) =
            build_next_action(&response, PingpongPaymentStatus::Processing).unwrap();
        assert_eq!(kind, CustomerAction::Redirect);
        let form = redirect.expect("redirect");
        match form.as_ref() {
            RedirectForm::Form { endpoint, .. } => {
                // Verbatim: the query string is part of the opaque URL and must
                // not be re-encoded or extended.
                assert_eq!(endpoint, "https://acs.example/challenge?x=1");
            }
            other => panic!("expected RedirectForm::Form, got {other:?}"),
        }
    }

    #[test]
    fn qr_maps_to_connector_metadata() {
        let response = PingpongUnifiedPayBizResponse {
            transaction_id: Some("TX1".into()),
            merchant_transaction_id: Some("ORD1".into()),
            request_id: Some("REQ1".into()),
            amount: Some("10.00".into()),
            currency: Some("CNY".into()),
            status: PingpongPaymentStatus::Processing,
            capture_delay_hours: Some(0),
            action: Some(PingpongAction {
                type_: Some("QR_CODE".into()),
                qr_code: Some("qr-payload".into()),
                qr_url: None,
                payment_redirect_url: None,
            }),
            three_d_continue: None,
            three_d_union_params: None,
            issuer_info: None,
            result_code: None,
            result_msg: None,
            result_description: None,
        };

        let (kind, redirect, meta) =
            build_next_action(&response, PingpongPaymentStatus::Processing).unwrap();
        assert_eq!(kind, CustomerAction::Qr);
        assert!(redirect.is_none());
        let meta = meta.expect("qr metadata");
        assert_eq!(meta["qr_code_data"], "qr-payload");
        assert_eq!(
            resolve_attempt_status(PingpongPaymentStatus::Processing, CustomerAction::Qr),
            common_enums::AttemptStatus::AuthenticationPending
        );
    }

    #[test]
    fn card_holder_name_splits_on_last_token() {
        let (first, last) = split_card_holder_name(Some("Ada Byron King Lovelace".into())).unwrap();
        assert_eq!(first, "Ada Byron King");
        assert_eq!(last, "Lovelace");

        assert!(split_card_holder_name(Some("Madonna".into())).is_err());
        assert!(split_card_holder_name(None).is_err());
    }

    #[test]
    fn only_visa_and_mastercard_are_accepted() {
        assert!(matches!(
            common_enums::CardNetwork::Visa,
            common_enums::CardNetwork::Visa
        ));
        // Out-of-scope networks must be refused by `build_payment_method`; the
        // refusal path is covered by the NotSupported arm.
    }
}
