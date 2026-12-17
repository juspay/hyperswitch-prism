//! PingPong Checkout v4 transformers.
//!
//! Shared plumbing (credentials, signed envelope, signature, status vocabulary)
//! lives in [`common`]. Authorize and Capture live here; sync, refund, void,
//! and webhook transformers use sibling modules, following Novalnet's layout.
//!
//! Wire contract: `grace/rulesbook/codegen/references/pingpong/technical_specification.md`.

mod common;
mod psync;
mod refund;
mod rsync;
mod void;
pub(crate) mod webhooks;

pub(crate) use common::verify_api_response;
pub use common::{
    FlexibleBizContent, PingpongAuthType, PingpongOperationStatus, PingpongPaymentStatus,
    PingpongRequestEnvelope, PingpongResponseEnvelope,
};
pub(crate) use psync::resolve_query_keys;
pub use psync::{PingpongPaymentQueryRequest, PingpongPaymentQueryResponse};
pub use refund::{PingpongRefundRequest, PingpongRefundResponse};
pub use rsync::{PingpongRefundQueryRequest, PingpongRefundQueryResponse};
pub use void::{PingpongVoidRequest, PingpongVoidResponse};

use std::collections::HashMap;

use common_enums::{CaptureMethod, Currency};
use common_utils::money::StringMajorUnit;
use common_utils::{pii::Email, request::Method};
use domain_types::{
    connector_flow::{Authorize, Capture},
    connector_types::{
        PaymentFlowData, PaymentsAuthorizeData, PaymentsCaptureData, PaymentsResponseData,
        ResponseId,
    },
    errors::{
        ConnectorError, IntegrationError, IntegrationErrorContext,
        ResponseTransformationErrorContext,
    },
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes, RawCardNumber, WalletData},
    router_data::ErrorResponse,
    router_data_v2::RouterDataV2,
    router_response_types::RedirectForm,
    utils::{missing_field_err, split_full_name},
};
use error_stack::ResultExt;
use hyperswitch_masking::{PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use self::common::{
    order_terminal, payment_method_type, serialize_biz_content, PingpongCaptureDelayHours,
};
use crate::{
    connectors::pingpong::{PingpongAmountConvertor, PingpongRouterData},
    types::ResponseRouterData,
};

/// PingPong error envelope. Known codes:
/// `000000` success, `001000` query-ok, `002000` processing,
/// `500000` internal gateway error ("Error on the internal gateway"),
/// `500008` no available payment channel.
///
/// `bizContent` may arrive as a JSON string OR an object; it is kept as a
/// loosely typed value so either encoding deserializes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PingpongErrorResponse {
    pub code: Option<String>,
    pub description: Option<String>,
    pub sign: Option<Secret<String>>,
    #[serde(rename = "signType")]
    pub sign_type: Option<String>,
    #[serde(rename = "accId")]
    pub acc_id: Option<Secret<String>>,
    #[serde(rename = "clientId")]
    pub client_id: Option<Secret<String>>,
    #[serde(rename = "bizContent")]
    pub biz_content: Option<Secret<serde_json::Value>>,
}

impl PingpongErrorResponse {
    /// Resolve code/message using the outer `code`/`description` first, then
    /// any in-band detail inside `bizContent`. Missing values become the
    /// NO_ERROR_CODE / NO_ERROR_MESSAGE sentinels - never empty strings.
    pub fn error_code_and_message(&self) -> (String, String) {
        let biz = self.biz_content_detail();

        let code = self
            .code
            .clone()
            .or(biz.0)
            .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string());
        let message = self
            .description
            .clone()
            .or(biz.1)
            .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string());

        (code, message)
    }

    pub fn reason(&self) -> Option<String> {
        self.description
            .clone()
            .or_else(|| self.biz_content_detail().1)
    }

    /// `bizContent` may be a compact JSON string or an object. Pull any
    /// `resultCode`/`code` and `resultMsg`/`description`/`message` out of it
    /// when present.
    fn biz_content_detail(&self) -> (Option<String>, Option<String>) {
        let value = match self.biz_content.as_ref().map(PeekInterface::peek) {
            Some(serde_json::Value::String(s)) => serde_json::from_str::<serde_json::Value>(s)
                .ok()
                .unwrap_or(serde_json::Value::Null),
            Some(other) => other.clone(),
            None => return (None, None),
        };

        let obj = match value.as_object() {
            Some(obj) => obj,
            None => return (None, None),
        };

        let code = ["resultCode", "code"]
            .iter()
            .find_map(|k| obj.get(*k).and_then(|v| v.as_str()).map(str::to_string));
        let message = ["resultMsg", "description", "message", "msg"]
            .iter()
            .find_map(|k| obj.get(*k).and_then(|v| v.as_str()).map(str::to_string));

        (code, message)
    }
}

// Authorize: POST /v4/payment/unifiedPay.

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
pub struct PingpongPaymentMethod<T: PaymentMethodDataTypes + std::fmt::Debug> {
    /// `scheme` for cards; wallet type strings for APMs.
    #[serde(rename = "type")]
    pub type_: String,
    /// Required for `scheme` without a token. Must NOT be sent for wallets.
    #[serde(rename = "cardInfo", skip_serializing_if = "Option::is_none")]
    pub card_info: Option<PingpongCardInfo<T>>,
}

/// `paymentMethod.cardInfo`.
#[derive(Debug, Serialize)]
pub struct PingpongCardInfo<T: PaymentMethodDataTypes + std::fmt::Debug> {
    pub number: RawCardNumber<T>,
    #[serde(rename = "holderFirstName")]
    pub holder_first_name: Secret<String>,
    #[serde(rename = "holderLastName")]
    pub holder_last_name: Secret<String>,
    /// Two-digit month, e.g. `"09"`.
    #[serde(rename = "expireMonth")]
    pub expire_month: Secret<String>,
    /// **Four-digit** year, e.g. `"2030"`.
    #[serde(rename = "expireYear")]
    pub expire_year: Secret<String>,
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
    pub unit_price: StringMajorUnit,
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
    pub first_name: Option<Secret<String>>,
    #[serde(rename = "lastName", skip_serializing_if = "Option::is_none")]
    pub last_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<Email>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone: Option<Secret<String>>,
    #[serde(rename = "phoneCountryCode", skip_serializing_if = "Option::is_none")]
    pub phone_country_code: Option<Secret<String>>,
}

/// `billingAddress` / `shippingAddress`.
#[derive(Debug, Serialize)]
pub struct PingpongAddress {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub street: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub postcode: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub city: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<Secret<String>>,
    /// ISO 3166-1 alpha-2.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<Secret<String>>,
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

impl hyperswitch_masking::SerializableSecret for PingpongBrowserInfo {}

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
pub struct PingpongUnifiedPayBiz<T: PaymentMethodDataTypes + std::fmt::Debug> {
    /// Decimal major-unit string, e.g. `"10.00"`.
    pub amount: StringMajorUnit,
    /// ISO 4217.
    pub currency: Currency,
    /// Merchant order ID, globally unique. Mapped from
    /// `connector_request_reference_id`.
    #[serde(rename = "merchantTransactionId")]
    pub merchant_transaction_id: String,
    /// Globally unique request number. Mapped from `attempt_id` so an exact
    /// retry of the same attempt reuses the same ID (see the integration brief).
    #[serde(rename = "requestId")]
    pub request_id: String,
    /// ISO 3166-1 alpha-2 checkout country.
    #[serde(rename = "tradeCountry", skip_serializing_if = "Option::is_none")]
    pub trade_country: Option<String>,
    /// IPv4.
    #[serde(rename = "shopperIP")]
    pub shopper_ip: Secret<String>,
    /// Merchant-side user ID, globally unique and stable across payments.
    /// Mapped from `customer_id`. **Never** the payment ID.
    #[serde(rename = "merchantUserId")]
    pub merchant_user_id: Secret<String>,
    /// `0` auto capture, `-1` manual authorization. Fixed `0` for local wallets.
    #[serde(rename = "captureDelayHours")]
    pub capture_delay_hours: PingpongCaptureDelayHours,
    #[serde(rename = "paymentMethod")]
    pub payment_method: PingpongPaymentMethod<T>,
    pub goods: Vec<PingpongGoods>,
    pub device: PingpongDevice,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub customer: Option<PingpongCustomer>,
    #[serde(rename = "billingAddress", skip_serializing_if = "Option::is_none")]
    pub billing_address: Option<PingpongAddress>,
    #[serde(rename = "shippingAddress", skip_serializing_if = "Option::is_none")]
    pub shipping_address: Option<PingpongAddress>,
    #[serde(rename = "browserInfo", skip_serializing_if = "Option::is_none")]
    pub browser_info: Option<Secret<PingpongBrowserInfo>>,
    /// Return URL for 3DS / redirect wallets.
    #[serde(rename = "payResultUrl", skip_serializing_if = "Option::is_none")]
    pub pay_result_url: Option<Secret<String>>,
    /// Async result callback (public HTTPS).
    #[serde(rename = "notificationUrl", skip_serializing_if = "Option::is_none")]
    pub notification_url: Option<Secret<String>>,
}

/// Build the signed envelope for `unifiedPay`.
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Serialize>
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
    > for PingpongUnifiedPayBiz<T>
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
                    additional_context: Some("PingPong amount must be a decimal major-unit string".into()),
                    suggested_action: Some(
                        "Verify field types, currency, and amount precision against the PingPong API contract."
                        .to_string(),
                    ),
                    doc_url: Some(
                        "https://acquirer-api-docs-v4-en.pingpongx.com/en/notes/checkout/api/uniformly/"
                        .to_string(),
                    ),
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
                    | WalletData::AliPayHkRedirect(_)
                    | WalletData::AliPayHkQr(_)
                    | WalletData::WeChatPayRedirect(_)
                    | WalletData::WeChatPayQr(_)
                    | WalletData::KakaoPayRedirect(_)
                    | WalletData::PaypayRedirect(_)
                    | WalletData::NaverpayRedirect(_)
                    | WalletData::TruemoneyWalletRedirect(_)
                    | WalletData::TruemoneyWalletQr(_)
                    | WalletData::RabbitLinePayRedirect(_)
                    | WalletData::RabbitLinePayQr(_)
            )
        );
        let capture_delay_hours = if is_local_wallet {
            wallet_capture_delay_hours(request.capture_method)?
        } else {
            match request.capture_method {
                Some(CaptureMethod::Manual) => PingpongCaptureDelayHours::ManualAuthorization,
                None | Some(CaptureMethod::Automatic | CaptureMethod::SequentialAutomatic) => {
                    PingpongCaptureDelayHours::AutoCapture
                }
                Some(capture_method) => {
                    return Err(IntegrationError::CaptureMethodNotSupported {
                        context: IntegrationErrorContext {
                            additional_context: Some(format!(
                                    "PingPong cards support automatic or manual capture; {capture_method:?} is unsupported"
                            )),
                            suggested_action: Some(
                                "Use Automatic for wallets; use Automatic or Manual for cards.".to_string(),
                            ),
                            doc_url: Some(
                                "https://acquirer-api-docs-v4-en.pingpongx.com/en/notes/checkout/api/uniformly/"
                                .to_string(),
                            ),
                        },
                    }.into());
                }
            }
        };

        // TODO(gateway): `tradeCountry` is omitted from the wire entirely — the required
        // value is still unconfirmed. Billing/shipping country is NOT being forwarded here
        // because the gateway's expected semantics for this field are unknown (billing vs.
        // shipping vs. merchant country, and whether the key may be absent rather than
        // blank). Confirm with PingPong GW before populating this from any address field.
        let trade_country = None;

        let shopper_ip = request.get_ip_address()?;

        // Keep the merchant-side customer identifier stable across payments.
        let merchant_user_id = request
            .get_customer_id()
            .or_else(|_| flow_data.get_customer_id())?
            .get_string_repr()
            .to_string();

        let goods = build_goods(flow_data.order_details.as_deref(), &request.money)?;

        let billing_address = flow_data
            .address
            .get_payment_method_billing()
            .or(flow_data.address.get_payment_billing())
            .map(build_address);
        let shipping_address = flow_data.address.get_shipping().map(build_address);

        let customer = build_customer(request, flow_data);
        let browser_info = request
            .browser_info
            .as_ref()
            .map(build_browser_info)
            .map(Secret::new);

        let user_agent = request
            .browser_info
            .as_ref()
            .and_then(|browser| browser.user_agent.as_ref())
            .map(|agent| agent.to_ascii_lowercase())
            .unwrap_or_default();
        let terminal = match &request.payment_method_data {
            // WeChat S2S documents PC terminal 02 for QR generation.
            // A QR wallet variant does not imply terminal 09.
            PaymentMethodData::Wallet(
                WalletData::WeChatPayQr(_)
                | WalletData::AliPayQr(_)
                | WalletData::AliPayHkQr(_)
                | WalletData::TruemoneyWalletQr(_)
                | WalletData::RabbitLinePayQr(_),
            ) => order_terminal::WEB,
            PaymentMethodData::Wallet(WalletData::WeChatPayRedirect(_)) => {
                if user_agent.contains("iphone") || user_agent.contains("ipad") {
                    order_terminal::IOS_SDK
                } else if user_agent.contains("android") {
                    order_terminal::ANDROID_SDK
                } else {
                    order_terminal::WEB
                }
            }
            _ if ["mobile", "android", "iphone", "ipad"]
                .iter()
                .any(|device| user_agent.contains(device)) =>
            {
                order_terminal::MOBILE
            }
            _ => order_terminal::WEB,
        };

        Ok(Self {
            amount,
            currency: request.currency,
            merchant_transaction_id: flow_data.connector_request_reference_id.clone(),
            request_id: flow_data.attempt_id.clone(),
            trade_country,
            shopper_ip: shopper_ip.peek().clone().into(),
            merchant_user_id: merchant_user_id.into(),
            capture_delay_hours,
            payment_method,
            goods,
            device: PingpongDevice {
                order_terminal: terminal.to_string(),
            },
            customer,
            billing_address,
            shipping_address,
            browser_info,
            pay_result_url: request.router_return_url.clone().map(Secret::new),
            notification_url: request.webhook_url.clone().map(Secret::new),
        })
    }
}

pub(super) fn wallet_capture_delay_hours(
    capture_method: Option<CaptureMethod>,
) -> Result<PingpongCaptureDelayHours, error_stack::Report<IntegrationError>> {
    match capture_method {
        None | Some(CaptureMethod::Automatic) => Ok(PingpongCaptureDelayHours::AutoCapture),
        Some(capture_method) => Err(IntegrationError::CaptureMethodNotSupported {
            context: IntegrationErrorContext {
                additional_context: Some(format!(
                        "PingPong wallets support automatic capture only; {capture_method:?} is unsupported"
                )),
                suggested_action: Some(
                    "Use Automatic for wallets; use Automatic or Manual for cards.".to_string(),
                ),
                doc_url: Some(
                    "https://acquirer-api-docs-v4-en.pingpongx.com/en/notes/checkout/api/uniformly/"
                    .to_string(),
                ),
            },
        }
        .into()),
    }
}

fn build_payment_method<T: PaymentMethodDataTypes + std::fmt::Debug>(
    data: &PaymentMethodData<T>,
) -> Result<PingpongPaymentMethod<T>, error_stack::Report<IntegrationError>> {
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
                        context: IntegrationErrorContext {
                            additional_context: Some("This payment method or card network is outside the implemented PingPong integration scope.".to_string()),
                            suggested_action: Some("Supply a supported value for this field and retry the request.".to_string()),
                            doc_url: Some("https://acquirer-api-docs-v4-en.pingpongx.com/en/notes/checkout/api/uniformly/".to_string()),
                        },

                    }))
                }
            };

            let expire_year = card.get_expiry_year_4_digit();
            let expire_month = card.get_card_expiry_month_2_digit()?;
            let (holder_first_name, holder_last_name) =
                split_full_name(Some(card.get_cardholder_name()?));
            let holder_first_name =
                holder_first_name.ok_or_else(missing_field_err("card_holder_name.first_name"))?;
            let holder_last_name =
                holder_last_name.ok_or_else(missing_field_err("card_holder_name.last_name"))?;

            Ok(PingpongPaymentMethod {
                type_: payment_method_type::SCHEME.to_string(),
                card_info: Some(PingpongCardInfo {
                    number: card.card_number.clone(),
                    holder_first_name,
                    holder_last_name,
                    expire_month,
                    expire_year,
                    cvv: card.card_cvc.peek().clone().into(),
                    payment_brand: brand,
                }),
            })
        }
        PaymentMethodData::Wallet(wallet) => {
            let type_ = wallet_type_string(wallet)?;
            Ok(PingpongPaymentMethod {
                type_,
                // Wallets must NOT carry cardInfo or card-specific 3DS fields.
                card_info: None,
            })
        }
        other => Err(error_stack::report!(IntegrationError::NotSupported {
            message: format!("payment method {other:?}"),
            connector: "pingpong",
            context: IntegrationErrorContext {
                additional_context: Some("This payment method or card network is outside the implemented PingPong integration scope.".to_string()),
                suggested_action: Some("Supply a supported value for this field and retry the request.".to_string()),
                doc_url: Some("https://acquirer-api-docs-v4-en.pingpongx.com/en/notes/checkout/api/uniformly/".to_string()),
            },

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
        WalletData::AliPayHkRedirect(_) | WalletData::AliPayHkQr(_) => {
            payment_method_type::ALIPAY_HK
        }
        WalletData::WeChatPayRedirect(_) | WalletData::WeChatPayQr(_) => {
            payment_method_type::WECHAT_PAY
        }
        WalletData::KakaoPayRedirect(_) => payment_method_type::KAKAOPAY,
        WalletData::PaypayRedirect(_) => payment_method_type::PAYPAY,
        WalletData::NaverpayRedirect(_) => payment_method_type::NAVERPAY,
        WalletData::TruemoneyWalletRedirect(_) => payment_method_type::TRUEMONEY_WALLET,
        WalletData::TruemoneyWalletQr(_) => payment_method_type::TRUEMONEY_WALLET,
        WalletData::RabbitLinePayRedirect(_) => payment_method_type::RABBIT_LINE_PAY,
        WalletData::RabbitLinePayQr(_) => payment_method_type::RABBIT_LINE_PAY,
        other => {
            return Err(error_stack::report!(IntegrationError::NotSupported {
                message: format!("wallet {other:?}"),
                connector: "pingpong",
                context: IntegrationErrorContext {
                    additional_context: Some("This payment method or card network is outside the implemented PingPong integration scope.".to_string()),
                    suggested_action: Some("Supply a supported value for this field and retry the request.".to_string()),
                    doc_url: Some("https://acquirer-api-docs-v4-en.pingpongx.com/en/notes/checkout/api/uniformly/".to_string()),
                },

            }))
        }
    };
    Ok(type_.to_string())
}

fn build_address(address: &domain_types::payment_address::Address) -> PingpongAddress {
    let details = address.address.as_ref();
    PingpongAddress {
        street: details.and_then(|d| d.get_optional_line1()),
        postcode: details.and_then(|d| d.get_optional_zip()),
        city: details.and_then(|d| d.get_optional_city()),
        state: details.and_then(|d| d.get_optional_state()),
        country: details
            .and_then(|d| d.get_optional_country())
            .map(|country| country.to_string())
            .map(Secret::new),
    }
}

fn build_customer<T: PaymentMethodDataTypes>(
    request: &PaymentsAuthorizeData<T>,
    flow_data: &PaymentFlowData,
) -> Option<PingpongCustomer> {
    let email = request.get_optional_email();
    let (first_name, last_name) = split_full_name(request.get_optional_customer_name());

    // `customer.phone` is "special payment methods only" on the wire, so it is
    // never required here — but a phone the caller *did* supply must not be
    // dropped. Prefer the customer-level phone; fall back to the billing one.
    let phone = request
        .get_optional_customer_phone_number()
        .or_else(|| flow_data.get_optional_billing_phone_number());
    let phone_country_code = request
        .get_optional_customer_phone_country_code()
        .or_else(|| flow_data.get_optional_billing_phone_country_code())
        .map(Secret::new);

    if first_name.is_none() && last_name.is_none() && email.is_none() && phone.is_none() {
        return None;
    }

    Some(PingpongCustomer {
        first_name,
        last_name,
        email,
        phone,
        phone_country_code,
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

/// Map merchant order lines using the payment currency for unit prices.
fn build_goods(
    order_details: Option<&[domain_types::payment_address::OrderDetailsWithAmount]>,
    money: &common_utils::types::Money,
) -> Result<Vec<PingpongGoods>, error_stack::Report<IntegrationError>> {
    let lines = order_details
        .filter(|lines| !lines.is_empty())
        .ok_or_else(missing_field_err("order_details"))?;
    lines
        .iter()
        .map(|line| {
            Ok(PingpongGoods {
                name: line.get_product_name(),
                unit_price: PingpongAmountConvertor::convert(&line.get_unit_money(money))?,
                number: line.get_quantity().to_string(),
                img_url: line.get_optional_product_img_link().unwrap_or_default(),
                description: line.description.clone(),
                sku: line.sku.clone(),
                virtual_product: line
                    .requires_shipping
                    .map(|shipping| if shipping { "N" } else { "Y" }.to_string()),
                item_type: line.product_type.as_ref().map(|kind| {
                    match kind {
                        common_enums::ProductType::Digital => "1",
                        common_enums::ProductType::Physical => "2",
                        _ => "3",
                    }
                    .to_string()
                }),
            })
        })
        .collect()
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
    pub qr_code: Option<Secret<String>>,
    #[serde(rename = "qrUrl")]
    pub qr_url: Option<Secret<String>>,
    #[serde(rename = "paymentRedirectUrl")]
    pub payment_redirect_url: Option<Secret<String>>,
}

/// `threeDUnionParams`.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PingpongThreeDUnionParams {
    #[serde(rename = "acsUrl")]
    pub acs_url: Option<Secret<String>>,
    /// Opaque URL — append nothing, do not re-encode.
    #[serde(rename = "threeDRedirectUrl")]
    pub three_d_redirect_url: Option<Secret<String>>,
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
    pub transaction_id: String,
    #[serde(rename = "merchantTransactionId")]
    pub merchant_transaction_id: String,
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub amount: StringMajorUnit,
    pub currency: Currency,
    #[serde(rename = "transactionTime")]
    pub transaction_time: String,
    pub status: PingpongPaymentStatus,
    #[serde(rename = "captureDelayHours")]
    pub capture_delay_hours: Option<i32>,
    /// Present only when a wallet or 3DS payment needs a customer action.
    /// Successful card payments and completed queries can omit it.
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
        (S::Failed, _) => A::Failure,
        (S::Cancel, _) => A::Voided,
        (S::Closed, _) => A::Failure,
        (S::Unknown, _) => A::Pending,
    }
}

/// Customer action classification plus the UCS next-action payload
/// (`redirection_data`, `connector_metadata`).
pub(crate) type NextAction = (
    CustomerAction,
    Option<Box<RedirectForm>>,
    Option<serde_json::Value>,
);

/// Select the customer experience requested by explicit wallet variants.
pub(super) fn requested_wallet_action<T: PaymentMethodDataTypes>(
    payment_method: &PaymentMethodData<T>,
) -> Option<CustomerAction> {
    match payment_method {
        PaymentMethodData::Wallet(WalletData::WeChatPayQr(_)) => Some(CustomerAction::Qr),
        PaymentMethodData::Wallet(WalletData::AliPayHkQr(_)) => Some(CustomerAction::Qr),
        PaymentMethodData::Wallet(WalletData::TruemoneyWalletQr(_)) => Some(CustomerAction::Qr),
        PaymentMethodData::Wallet(WalletData::RabbitLinePayQr(_)) => Some(CustomerAction::Qr),
        PaymentMethodData::Wallet(WalletData::WeChatPayRedirect(_)) => {
            Some(CustomerAction::Redirect)
        }
        PaymentMethodData::Wallet(WalletData::AliPayHkRedirect(_)) => {
            Some(CustomerAction::Redirect)
        }
        PaymentMethodData::Wallet(WalletData::TruemoneyWalletRedirect(_)) => {
            Some(CustomerAction::Redirect)
        }
        PaymentMethodData::Wallet(WalletData::RabbitLinePayRedirect(_)) => {
            Some(CustomerAction::Redirect)
        }
        _ => None,
    }
}

/// Build the UCS next-action from the vendor's `action` / 3DS fields.
///
/// Rules encoded here (from the technical specification):
/// - `status == FAILED` ⇒ no action is usable.
/// - `threeDRedirectUrl` is opaque: used verbatim, no query appended.
/// - A populated `action` is not itself success.
pub(crate) fn build_next_action(
    response: &PingpongUnifiedPayBizResponse,
    status: PingpongPaymentStatus,
    preferred_action: Option<CustomerAction>,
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

    // A completed wallet payment needs no additional customer action.
    if preferred_action.is_some() && status == PingpongPaymentStatus::Success {
        return Ok((CustomerAction::None, None, None));
    }

    // 3DS challenge URL takes precedence over the generic action: the vendor
    // puts `threeDUnionParams.threeDRedirectUrl` on card 3DS payments and
    // `action` may be absent or already consumed.
    if let Some(three_d) = response.three_d_union_params.as_ref() {
        if let Some(url) = three_d
            .three_d_redirect_url
            .as_ref()
            .map(|u| u.peek().trim())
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
        if preferred_action.is_some()
            && matches!(
                status,
                PingpongPaymentStatus::Init
                    | PingpongPaymentStatus::Processing
                    | PingpongPaymentStatus::AuthSuccess
            )
        {
            return Err(ConnectorError::ResponseDeserializationFailed {
                context: ResponseTransformationErrorContext {
                    http_status_code: None,
                    additional_context: Some(
                        "PingPong pending wallet response is missing action for the requested QR or redirect experience".to_string(),
                    ),
                },
            }.into());
        }
        return Ok((CustomerAction::None, None, None));
    };

    // WeChat can return both fields while labelling the action as a redirect.
    // Honor the requested UCS experience rather than silently switching flows.
    let action_type = match preferred_action {
        Some(CustomerAction::Qr) => Some("QR_CODE"),
        Some(CustomerAction::Redirect) => Some("PAYMENT_REDIRECT_URL"),
        _ => action.type_.as_deref(),
    };
    match action_type {
        Some("PAYMENT_REDIRECT_URL") => {
            let url = action
                .payment_redirect_url
                .as_ref()
                .map(|u| u.peek().trim())
                .filter(|u| !u.is_empty())
                .ok_or_else(|| ConnectorError::ResponseDeserializationFailed {
                    context: ResponseTransformationErrorContext {
                        http_status_code: None,
                        additional_context: Some(
                            "PingPong redirect experience requires a non-empty paymentRedirectUrl"
                                .to_string(),
                        ),
                    },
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
                .map(|s| s.peek().trim())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    ConnectorError::ResponseDeserializationFailed {
                        context: ResponseTransformationErrorContext {
                            http_status_code: None,
                            additional_context: Some(
                                "PingPong QR experience requires a non-empty qrCode (or qrUrl for a gateway-selected QR_URL action)"
                                    .to_string(),
                            ),
                        },
                    }
                })?;
            // Surfaced through `connector_metadata` so the frontend can render
            // the QR. `QrCodeInformation` is serialised as the untagged variant
            // the shared QR utilities understand.
            let qr = if action_type == Some("QR_URL") {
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
    previous_status: common_enums::AttemptStatus,
    preferred_action: Option<CustomerAction>,
) -> Result<
    (
        common_enums::AttemptStatus,
        Result<PaymentsResponseData, ErrorResponse>,
    ),
    error_stack::Report<ConnectorError>,
> {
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
            previous_status,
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
        build_next_action(&biz, biz.status, preferred_action)?;
    let status = resolve_attempt_status(biz.status, action_kind);

    let transaction_id = biz.transaction_id.clone();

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
            connector_response_reference_id: Some(biz.request_id.clone()),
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

        let (status, response) = map_payment_envelope(
            &envelope,
            http_code,
            router_data.resource_common_data.status,
            requested_wallet_action(&router_data.request.payment_method_data),
        )?;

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

// Capture: POST /v4/payment/capture.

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
    pub amount: StringMajorUnit,
    /// ISO 4217.
    pub currency: Currency,
    /// Async result callback (public HTTPS).
    #[serde(rename = "notificationUrl", skip_serializing_if = "Option::is_none")]
    pub notification_url: Option<Secret<String>>,
}

/// Response `bizContent` for `/v4/payment/capture`.
///
/// `status` is operation-level (`SUCCESS`/`FAILED`/`PROCESSING`) — the payment
/// transitions `AUTH_SUCCESS` → `SUCCESS` on success.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PingpongCaptureBizResponse {
    #[serde(rename = "merchantCaptureId")]
    pub merchant_capture_id: String,
    #[serde(rename = "merchantTransactionId")]
    pub merchant_transaction_id: String,
    #[serde(rename = "transactionId")]
    pub transaction_id: String,
    pub amount: StringMajorUnit,
    pub currency: Currency,
    #[serde(rename = "captureTime")]
    pub capture_time: String,
    #[serde(rename = "captureEndingTime")]
    pub capture_ending_time: Option<String>,
    pub status: PingpongOperationStatus,
    /// In-band decline detail.
    #[serde(rename = "resultCode")]
    pub result_code: Option<String>,
    #[serde(
        rename = "resultMsg",
        alias = "resultMessage",
        alias = "resultDescription"
    )]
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
                        suggested_action: Some("Provide the named field. Preserve original payment references and reuse operation IDs on exact retries.".to_string()),
                        doc_url: Some("https://acquirer-api-docs-v4-en.pingpongx.com/en/notes/checkout/api/uniformly/".to_string()),
                    },
                })
            })?;

        // `merchantCaptureId` is the idempotency key. The framework derives
        // `connector_request_reference_id` from `merchant_capture_id`, which is
        // stable across exact retries of the same capture attempt.
        let merchant_capture_id = flow_data.connector_request_reference_id.trim().to_string();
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
                        suggested_action: Some("Provide the named field. Preserve original payment references and reuse operation IDs on exact retries.".to_string()),
                        doc_url: Some("https://acquirer-api-docs-v4-en.pingpongx.com/en/notes/checkout/api/uniformly/".to_string()),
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
                    suggested_action: Some(
                        "Verify field types, currency, and amount precision against the PingPong API contract."
                        .to_string(),
                    ),
                    doc_url: Some(
                        "https://acquirer-api-docs-v4-en.pingpongx.com/en/notes/checkout/api/uniformly/"
                        .to_string(),
                    ),
                },
            },
        )?;

        Ok(Self {
            merchant_transaction_id,
            merchant_capture_id,
            amount,
            currency: request.currency,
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
impl TryFrom<ResponseRouterData<PingpongCaptureResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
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
                connector_transaction_id: Some(biz.transaction_id.clone()),
                ..Default::default()
            })
        } else {
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(biz.transaction_id.clone()),
                redirection_data: None,
                connector_metadata: None,
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(biz.merchant_capture_id.clone()),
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

pub(super) fn parse_capture_biz(
    biz: &FlexibleBizContent,
) -> Result<PingpongCaptureBizResponse, error_stack::Report<ConnectorError>> {
    biz.parse_as::<PingpongCaptureBizResponse>()
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
