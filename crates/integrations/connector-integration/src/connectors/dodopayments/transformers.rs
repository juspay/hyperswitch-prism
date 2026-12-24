use std::{collections::HashMap, str::FromStr};

use super::{headers, DodopaymentsAmountConvertor, DodopaymentsRouterData};
use crate::{
    types::ResponseRouterData,
    utils::{is_refund_failure, missing_field_err, qr_code::QrCodeInformation},
};
use common_enums::{AttemptStatus, CountryAlpha2, Currency, FutureUsage, RefundStatus};
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    ext_traits::Encode,
    pii::{Email, IpAddress},
    request::Method,
    types::{MinorUnit, StringMinorUnit},
};
use domain_types::{
    connector_flow::{
        Authorize, Dsync, MandateRevoke, MandateSync, PSync, RSync, Refund, RepeatPayment,
        ServerSessionAuthenticationToken, SetupMandate,
    },
    connector_types::{
        DisputeFlowData, DisputeSyncData, DisputeSyncResponseData, EventType, MandateReference,
        MandateRevokeRequestData, MandateRevokeResponseData, MandateSyncRequestData,
        MandateSyncResponseData, PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData,
        PaymentsSyncData, RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData,
        RepeatPaymentData, ResponseId, ServerSessionAuthenticationTokenRequestData,
        ServerSessionAuthenticationTokenResponseData, SetupMandateRequestData,
    },
    errors,
    mandates::CustomerAcceptance,
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    payment_method_data::{
        BankDebitData, BankRedirectData, BankTransferData, BankTransferNextStepsData,
        GooglePayPaymentMethodInfo, GooglePayWalletData, GpayTokenizationData, PayLaterData,
        PaymentMethodData, PaymentMethodDataTypes, RawCardNumber, RealTimePaymentData, UpiData,
        WalletData,
    },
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
    pub subscription_product_id: Option<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for DodopaymentsAuthType {
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Dodopayments {
                api_key,
                product_id,
                merchant_config_currency,
                subscription_product_id,
                ..
            } => Ok(Self {
                api_key: api_key.to_owned(),
                product_id: product_id.to_owned(),
                merchant_config_currency: merchant_config_currency.to_owned(),
                subscription_product_id: subscription_product_id.to_owned(),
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subscription_data: Option<DodopaymentsSubscriptionData>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct DodopaymentsProductCartItem {
    pub product_id: Secret<String>,
    pub quantity: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount: Option<MinorUnit>,
}

#[derive(Debug, Default, Deserialize)]
pub struct DodopaymentsFeatureData {
    pub subscription_data: Option<DodopaymentsSubscriptionData>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DodopaymentsSubscriptionData {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trial_period_days: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_demand: Option<DodopaymentsOnDemandSubscription>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DodopaymentsOnDemandSubscription {
    pub mandate_only: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product_price: Option<MinorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product_currency: Option<Currency>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product_description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adaptive_currency_fees_inclusive: Option<bool>,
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

        let subscription_data = router_data
            .resource_common_data
            .connector_feature_data
            .clone()
            .map(|feature_data| {
                crate::utils::to_connector_meta_from_secret::<DodopaymentsFeatureData>(Some(
                    feature_data,
                ))
            })
            .transpose()?
            .and_then(|feature_data| feature_data.subscription_data);
        let product_cart_item = match subscription_data {
            Some(_) => DodopaymentsProductCartItem {
                product_id: Secret::new(auth.subscription_product_id.ok_or_else(|| {
                    error_stack::report!(errors::IntegrationError::InvalidConnectorConfig {
                        config: "dodopayments.subscription_product_id",
                        context: errors::IntegrationErrorContext {
                            additional_context: Some(
                                "dodopayments: a subscription checkout (connector_feature_data.subscription_data) needs the subscription product"
                                    .to_string(),
                            ),
                            ..Default::default()
                        },
                    })
                })?),
                quantity: PRODUCT_CART_QUANTITY,
                amount: None,
            },
            None => DodopaymentsProductCartItem {
                product_id: auth.product_id,
                quantity: PRODUCT_CART_QUANTITY,
                amount: Some(DodopaymentsAmountConvertor::convert(
                    &router_data.request.money,
                )?),
            },
        };

        Ok(Self {
            product_cart: vec![product_cart_item],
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
            subscription_data,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shipping: Option<DodopaymentsShipping>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setup_future_usage: Option<FutureUsage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub customer_acceptance: Option<CustomerAcceptance>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mandate_data: Option<DodopaymentsMandateData>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DodopaymentsPaymentMethod {
    Card,
    Upi,
    Wallet,
    PayLater,
    BankRedirect,
    BankTransfer,
    BankDebit,
    RealTimePayment,
    Crypto,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DodopaymentsPaymentMethodType {
    UpiIntent,
    GooglePay,
    Cashapp,
    WeChatPay,
    AliPayHk,
    Gcash,
    TouchNGo,
    AmazonPay,
    Paypal,
    Satispay,
    KakaoPay,
    NaverPay,
    Klarna,
    AfterpayClearpay,
    Ideal,
    BancontactCard,
    Eps,
    Przelewy24,
    SepaBankTransfer,
    Multibanco,
    Pix,
    Sepa,
    Ach,
    Fps,
    CryptoCurrency,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DodopaymentsPaymentType {
    Normal,
    NewMandate,
    SetupMandate,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DodopaymentsPaymentMethodData<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    Card(DodopaymentsCard<T>),
    Upi(DodopaymentsUpi),
    Wallet(DodopaymentsWallet),
    PayLater(DodopaymentsPayLater),
    BankRedirect(DodopaymentsBankRedirect),
    BankTransfer(DodopaymentsBankTransfer),
    BankDebit(DodopaymentsBankDebit),
    RealTimePayment(DodopaymentsRealTimePayment),
    Crypto(DodopaymentsEmptyObject),
}

#[derive(Debug, Serialize)]
pub struct DodopaymentsEmptyObject {}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DodopaymentsWallet {
    GooglePay(DodopaymentsGooglePay),
    CashappQr(DodopaymentsEmptyObject),
    WeChatPayQr(DodopaymentsEmptyObject),
    AliPayHkRedirect(DodopaymentsEmptyObject),
    GcashRedirect(DodopaymentsEmptyObject),
    TouchNGoRedirect(DodopaymentsEmptyObject),
    AmazonPayRedirect(DodopaymentsEmptyObject),
    PaypalRedirect(DodopaymentsEmptyObject),
    SatispayRedirect(DodopaymentsEmptyObject),
    KakaoPayRedirect(DodopaymentsEmptyObject),
    NaverPayRedirect(DodopaymentsEmptyObject),
}

#[derive(Debug, Serialize)]
pub struct DodopaymentsGooglePay {
    #[serde(rename = "type")]
    pub pm_type: String,
    pub description: String,
    pub info: GooglePayPaymentMethodInfo,
    pub tokenization_data: DodopaymentsGooglePayTokenizationData,
}

#[derive(Debug, Serialize)]
pub struct DodopaymentsGooglePayTokenizationData {
    #[serde(rename = "type")]
    pub token_type: String,
    pub token: Secret<String>,
}

impl TryFrom<GooglePayWalletData> for DodopaymentsGooglePay {
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(google_pay: GooglePayWalletData) -> Result<Self, Self::Error> {
        match google_pay.tokenization_data {
            GpayTokenizationData::Encrypted(encrypted) => Ok(Self {
                pm_type: google_pay.pm_type,
                description: google_pay.description,
                info: google_pay.info,
                tokenization_data: DodopaymentsGooglePayTokenizationData {
                    token_type: encrypted.token_type,
                    token: Secret::new(encrypted.token),
                },
            }),
            GpayTokenizationData::Decrypted(_) => Err(error_stack::report!(
                errors::IntegrationError::NotSupported {
                    message: "Google Pay with a decrypted token".to_string(),
                    connector: "dodopayments",
                    context: errors::IntegrationErrorContext::default(),
                }
            )),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DodopaymentsPayLater {
    KlarnaRedirect(DodopaymentsEmptyObject),
    AfterpayClearpayRedirect(DodopaymentsEmptyObject),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DodopaymentsBankRedirect {
    Ideal(DodopaymentsEmptyObject),
    BancontactCard(DodopaymentsEmptyObject),
    Eps(DodopaymentsEmptyObject),
    Przelewy24(DodopaymentsEmptyObject),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DodopaymentsBankTransfer {
    SepaBankTransfer(DodopaymentsEmptyObject),
    MultibancoBankTransfer(DodopaymentsEmptyObject),
    Pix(DodopaymentsPix),
}

#[derive(Debug, Serialize)]
pub struct DodopaymentsPix {
    pub cpf: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DodopaymentsBankDebit {
    SepaBankDebit {
        iban: Secret<String>,
        bank_account_holder_name: Secret<String>,
    },
    AchBankDebit {
        account_number: Secret<String>,
        routing_number: Secret<String>,
        bank_account_holder_name: Secret<String>,
    },
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DodopaymentsRealTimePayment {
    Fps(DodopaymentsEmptyObject),
}

#[derive(Debug, Serialize)]
pub struct DodopaymentsShipping {
    pub address: DodopaymentsShippingAddress,
}

#[derive(Debug, Serialize)]
pub struct DodopaymentsShippingAddress {
    pub first_name: Secret<String>,
    pub last_name: Secret<String>,
    pub line1: Secret<String>,
    pub city: Secret<String>,
    pub state: Secret<String>,
    pub zip: Secret<String>,
    pub country: CountryAlpha2,
}

#[derive(Debug, Serialize)]
pub struct DodopaymentsMandateData {
    pub customer_acceptance: CustomerAcceptance,
    pub mandate_type: DodopaymentsMandateType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DodopaymentsMandateType {
    SingleUse(DodopaymentsMandateAmount),
}

#[derive(Debug, Serialize)]
pub struct DodopaymentsMandateAmount {
    pub amount: MinorUnit,
    pub currency: Currency,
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

        let mut shipping = None;
        let mut setup_future_usage = None;
        let mut customer_acceptance = None;
        let mut mandate_data = None;

        let (payment_method, payment_method_type, payment_method_data) = match router_data
            .request
            .payment_method_data
        {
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
            PaymentMethodData::Wallet(wallet_data) => {
                let (payment_method_type, wallet) = match wallet_data {
                    WalletData::GooglePay(google_pay) => (
                        DodopaymentsPaymentMethodType::GooglePay,
                        DodopaymentsWallet::GooglePay(DodopaymentsGooglePay::try_from(
                            *google_pay,
                        )?),
                    ),
                    WalletData::CashappQr(_) => (
                        DodopaymentsPaymentMethodType::Cashapp,
                        DodopaymentsWallet::CashappQr(DodopaymentsEmptyObject {}),
                    ),
                    WalletData::WeChatPayQr(_) => (
                        DodopaymentsPaymentMethodType::WeChatPay,
                        DodopaymentsWallet::WeChatPayQr(DodopaymentsEmptyObject {}),
                    ),
                    WalletData::AliPayHkRedirect(_) => (
                        DodopaymentsPaymentMethodType::AliPayHk,
                        DodopaymentsWallet::AliPayHkRedirect(DodopaymentsEmptyObject {}),
                    ),
                    WalletData::GcashRedirect(_) => (
                        DodopaymentsPaymentMethodType::Gcash,
                        DodopaymentsWallet::GcashRedirect(DodopaymentsEmptyObject {}),
                    ),
                    WalletData::TouchNGoRedirect(_) => (
                        DodopaymentsPaymentMethodType::TouchNGo,
                        DodopaymentsWallet::TouchNGoRedirect(DodopaymentsEmptyObject {}),
                    ),
                    WalletData::AmazonPayRedirect(_) => (
                        DodopaymentsPaymentMethodType::AmazonPay,
                        DodopaymentsWallet::AmazonPayRedirect(DodopaymentsEmptyObject {}),
                    ),
                    WalletData::PaypalRedirect(_) => (
                        DodopaymentsPaymentMethodType::Paypal,
                        DodopaymentsWallet::PaypalRedirect(DodopaymentsEmptyObject {}),
                    ),
                    WalletData::Satispay(_) => (
                        DodopaymentsPaymentMethodType::Satispay,
                        DodopaymentsWallet::SatispayRedirect(DodopaymentsEmptyObject {}),
                    ),
                    WalletData::KakaoPayRedirect(_) => (
                        DodopaymentsPaymentMethodType::KakaoPay,
                        DodopaymentsWallet::KakaoPayRedirect(DodopaymentsEmptyObject {}),
                    ),
                    WalletData::NaverpayRedirect(_) => (
                        DodopaymentsPaymentMethodType::NaverPay,
                        DodopaymentsWallet::NaverPayRedirect(DodopaymentsEmptyObject {}),
                    ),
                    WalletData::AliPayQr(_)
                    | WalletData::AliPayRedirect(_)
                    | WalletData::AliPayHkQr(_)
                    | WalletData::BluecodeRedirect { .. }
                    | WalletData::MomoRedirect(_)
                    | WalletData::GoPayRedirect(_)
                    | WalletData::ApplePay(_)
                    | WalletData::ApplePayRedirect(_)
                    | WalletData::ApplePayThirdPartySdk(_)
                    | WalletData::DanaRedirect { .. }
                    | WalletData::LinePayRedirect { .. }
                    | WalletData::GrabpayRedirect { .. }
                    | WalletData::GooglePayRedirect(_)
                    | WalletData::GooglePayThirdPartySdk(_)
                    | WalletData::MbWayRedirect(_)
                    | WalletData::MobilePayRedirect(_)
                    | WalletData::PaypalSdk(_)
                    | WalletData::Paze(_)
                    | WalletData::SamsungPay(_)
                    | WalletData::TwintRedirect { .. }
                    | WalletData::VippsRedirect { .. }
                    | WalletData::WeChatPayRedirect(_)
                    | WalletData::SwishQr(_)
                    | WalletData::Mifinity(_)
                    | WalletData::RevolutPay(_)
                    | WalletData::MbWay(_)
                    | WalletData::SatispayIntent(_)
                    | WalletData::SatispayQr(_)
                    | WalletData::Wero(_)
                    | WalletData::LazyPayRedirect(_)
                    | WalletData::PhonePeRedirect(_)
                    | WalletData::BillDeskRedirect(_)
                    | WalletData::CashfreeRedirect(_)
                    | WalletData::PayURedirect(_)
                    | WalletData::EaseBuzzRedirect(_)
                    | WalletData::PaymayaRedirect(_)
                    | WalletData::PayhereRedirect { .. }
                    | WalletData::BoostRedirect { .. }
                    | WalletData::AliPayPlusRedirect { .. }
                    | WalletData::QwikcilverWalletDirect(_)
                    | WalletData::Skrill(_)
                    | WalletData::Neteller(_)
                    | WalletData::PaypayRedirect(_)
                    | WalletData::TruemoneyWalletRedirect(_)
                    | WalletData::RabbitLinePayRedirect(_)
                    | WalletData::TruemoneyWalletQr(_)
                    | WalletData::RabbitLinePayQr(_) => {
                        return Err(errors::IntegrationError::NotImplemented(
                            get_unimplemented_payment_method_error_message("dodopayments"),
                            Default::default(),
                        )
                        .into());
                    }
                };
                (
                    DodopaymentsPaymentMethod::Wallet,
                    Some(payment_method_type),
                    DodopaymentsPaymentMethodData::Wallet(wallet),
                )
            }
            PaymentMethodData::PayLater(pay_later_data) => {
                let (payment_method_type, pay_later) = match pay_later_data {
                    PayLaterData::KlarnaRedirect { .. } => (
                        DodopaymentsPaymentMethodType::Klarna,
                        DodopaymentsPayLater::KlarnaRedirect(DodopaymentsEmptyObject {}),
                    ),
                    PayLaterData::AfterpayClearpayRedirect { .. } => {
                        let flow_data = &router_data.resource_common_data;
                        let shipping_field = |field: &'static str| missing_field_err(field);
                        shipping = Some(DodopaymentsShipping {
                            address: DodopaymentsShippingAddress {
                                first_name: flow_data
                                    .get_optional_shipping_first_name()
                                    .ok_or_else(shipping_field("shipping.address.first_name"))?,
                                last_name: flow_data
                                    .get_optional_shipping_last_name()
                                    .ok_or_else(shipping_field("shipping.address.last_name"))?,
                                line1: flow_data
                                    .get_optional_shipping_line1()
                                    .ok_or_else(shipping_field("shipping.address.line1"))?,
                                city: flow_data
                                    .get_optional_shipping_city()
                                    .ok_or_else(shipping_field("shipping.address.city"))?,
                                state: flow_data
                                    .get_optional_shipping_state()
                                    .ok_or_else(shipping_field("shipping.address.state"))?,
                                zip: flow_data
                                    .get_optional_shipping_zip()
                                    .ok_or_else(shipping_field("shipping.address.zip"))?,
                                country: flow_data
                                    .get_optional_shipping_country()
                                    .ok_or_else(shipping_field("shipping.address.country"))?,
                            },
                        });
                        (
                            DodopaymentsPaymentMethodType::AfterpayClearpay,
                            DodopaymentsPayLater::AfterpayClearpayRedirect(
                                DodopaymentsEmptyObject {},
                            ),
                        )
                    }
                    PayLaterData::KlarnaSdk { .. }
                    | PayLaterData::AffirmRedirect { .. }
                    | PayLaterData::PayBrightRedirect { .. }
                    | PayLaterData::WalleyRedirect { .. }
                    | PayLaterData::AlmaRedirect { .. }
                    | PayLaterData::TamaraRedirect { .. }
                    | PayLaterData::AtomeRedirect { .. } => {
                        return Err(errors::IntegrationError::NotImplemented(
                            get_unimplemented_payment_method_error_message("dodopayments"),
                            Default::default(),
                        )
                        .into());
                    }
                };
                (
                    DodopaymentsPaymentMethod::PayLater,
                    Some(payment_method_type),
                    DodopaymentsPaymentMethodData::PayLater(pay_later),
                )
            }
            PaymentMethodData::BankRedirect(bank_redirect_data) => {
                let (payment_method_type, bank_redirect) = match bank_redirect_data {
                    BankRedirectData::Ideal { .. } => (
                        DodopaymentsPaymentMethodType::Ideal,
                        DodopaymentsBankRedirect::Ideal(DodopaymentsEmptyObject {}),
                    ),
                    BankRedirectData::BancontactCard { .. } => (
                        DodopaymentsPaymentMethodType::BancontactCard,
                        DodopaymentsBankRedirect::BancontactCard(DodopaymentsEmptyObject {}),
                    ),
                    BankRedirectData::Eps { .. } => (
                        DodopaymentsPaymentMethodType::Eps,
                        DodopaymentsBankRedirect::Eps(DodopaymentsEmptyObject {}),
                    ),
                    BankRedirectData::Przelewy24 { .. } => (
                        DodopaymentsPaymentMethodType::Przelewy24,
                        DodopaymentsBankRedirect::Przelewy24(DodopaymentsEmptyObject {}),
                    ),
                    BankRedirectData::BancontactIntent { .. }
                    | BankRedirectData::BancontactQr { .. }
                    | BankRedirectData::Bizum { .. }
                    | BankRedirectData::Blik { .. }
                    | BankRedirectData::Giropay { .. }
                    | BankRedirectData::Interac { .. }
                    | BankRedirectData::OnlineBankingCzechRepublic { .. }
                    | BankRedirectData::OnlineBankingFinland { .. }
                    | BankRedirectData::OnlineBankingPoland { .. }
                    | BankRedirectData::OnlineBankingSlovakia { .. }
                    | BankRedirectData::OpenBankingUk { .. }
                    | BankRedirectData::Sofort { .. }
                    | BankRedirectData::Trustly { .. }
                    | BankRedirectData::OnlineBankingFpx { .. }
                    | BankRedirectData::OnlineBankingThailand { .. }
                    | BankRedirectData::LocalBankRedirect { .. }
                    | BankRedirectData::Eft { .. }
                    | BankRedirectData::OpenBanking { .. }
                    | BankRedirectData::Netbanking { .. } => {
                        return Err(errors::IntegrationError::NotImplemented(
                            get_unimplemented_payment_method_error_message("dodopayments"),
                            Default::default(),
                        )
                        .into());
                    }
                };
                (
                    DodopaymentsPaymentMethod::BankRedirect,
                    Some(payment_method_type),
                    DodopaymentsPaymentMethodData::BankRedirect(bank_redirect),
                )
            }
            PaymentMethodData::BankTransfer(bank_transfer_data) => {
                let (payment_method_type, bank_transfer) = match *bank_transfer_data {
                    BankTransferData::SepaBankTransfer { .. } => (
                        DodopaymentsPaymentMethodType::SepaBankTransfer,
                        DodopaymentsBankTransfer::SepaBankTransfer(DodopaymentsEmptyObject {}),
                    ),
                    BankTransferData::MultibancoBankTransfer { .. } => (
                        DodopaymentsPaymentMethodType::Multibanco,
                        DodopaymentsBankTransfer::MultibancoBankTransfer(
                            DodopaymentsEmptyObject {},
                        ),
                    ),
                    BankTransferData::Pix { cpf, .. } => (
                        DodopaymentsPaymentMethodType::Pix,
                        DodopaymentsBankTransfer::Pix(DodopaymentsPix {
                            cpf: cpf.ok_or_else(missing_field_err(
                                "payment_method_data.bank_transfer.pix.cpf",
                            ))?,
                        }),
                    ),
                    BankTransferData::AchBankTransfer { .. }
                    | BankTransferData::BacsBankTransfer { .. }
                    | BankTransferData::PermataBankTransfer { .. }
                    | BankTransferData::BcaBankTransfer { .. }
                    | BankTransferData::BniVaBankTransfer { .. }
                    | BankTransferData::BriVaBankTransfer { .. }
                    | BankTransferData::CimbVaBankTransfer { .. }
                    | BankTransferData::DanamonVaBankTransfer { .. }
                    | BankTransferData::MandiriVaBankTransfer { .. }
                    | BankTransferData::Pse { .. }
                    | BankTransferData::LocalBankTransfer { .. }
                    | BankTransferData::InstantBankTransfer { .. }
                    | BankTransferData::InstantBankTransferFinland { .. }
                    | BankTransferData::InstantBankTransferPoland { .. }
                    | BankTransferData::IndonesianBankTransfer { .. } => {
                        return Err(errors::IntegrationError::NotImplemented(
                            get_unimplemented_payment_method_error_message("dodopayments"),
                            Default::default(),
                        )
                        .into());
                    }
                };
                (
                    DodopaymentsPaymentMethod::BankTransfer,
                    Some(payment_method_type),
                    DodopaymentsPaymentMethodData::BankTransfer(bank_transfer),
                )
            }
            PaymentMethodData::BankDebit(bank_debit_data) => {
                let holder_name_field = "payment_method_data.bank_debit.bank_account_holder_name";
                let (payment_method_type, bank_debit) = match bank_debit_data {
                    BankDebitData::SepaBankDebit {
                        iban,
                        bank_account_holder_name,
                    } => (
                        DodopaymentsPaymentMethodType::Sepa,
                        DodopaymentsBankDebit::SepaBankDebit {
                            iban,
                            bank_account_holder_name: bank_account_holder_name
                                .ok_or_else(missing_field_err(holder_name_field))?,
                        },
                    ),
                    BankDebitData::AchBankDebit {
                        account_number,
                        routing_number,
                        bank_account_holder_name,
                        ..
                    } => (
                        DodopaymentsPaymentMethodType::Ach,
                        DodopaymentsBankDebit::AchBankDebit {
                            account_number,
                            routing_number,
                            bank_account_holder_name: bank_account_holder_name
                                .ok_or_else(missing_field_err(holder_name_field))?,
                        },
                    ),
                    BankDebitData::EftBankDebit { .. }
                    | BankDebitData::SepaGuaranteedBankDebit { .. }
                    | BankDebitData::BecsBankDebit { .. }
                    | BankDebitData::BacsBankDebit { .. } => {
                        return Err(errors::IntegrationError::NotImplemented(
                            get_unimplemented_payment_method_error_message("dodopayments"),
                            Default::default(),
                        )
                        .into());
                    }
                };
                let acceptance = router_data
                    .request
                    .customer_acceptance
                    .clone()
                    .ok_or_else(missing_field_err("customer_acceptance"))?;
                setup_future_usage = Some(FutureUsage::OffSession);
                mandate_data = Some(DodopaymentsMandateData {
                    customer_acceptance: acceptance.clone(),
                    mandate_type: DodopaymentsMandateType::SingleUse(DodopaymentsMandateAmount {
                        amount: DodopaymentsAmountConvertor::convert(&router_data.request.money)?,
                        currency,
                    }),
                });
                customer_acceptance = Some(acceptance);
                (
                    DodopaymentsPaymentMethod::BankDebit,
                    Some(payment_method_type),
                    DodopaymentsPaymentMethodData::BankDebit(bank_debit),
                )
            }
            PaymentMethodData::RealTimePayment(real_time_payment_data) => {
                let (payment_method_type, real_time_payment) = match *real_time_payment_data {
                    RealTimePaymentData::Fps { .. } => (
                        DodopaymentsPaymentMethodType::Fps,
                        DodopaymentsRealTimePayment::Fps(DodopaymentsEmptyObject {}),
                    ),
                    RealTimePaymentData::DuitNow { .. }
                    | RealTimePaymentData::PromptPay { .. }
                    | RealTimePaymentData::VietQr { .. } => {
                        return Err(errors::IntegrationError::NotImplemented(
                            get_unimplemented_payment_method_error_message("dodopayments"),
                            Default::default(),
                        )
                        .into());
                    }
                };
                (
                    DodopaymentsPaymentMethod::RealTimePayment,
                    Some(payment_method_type),
                    DodopaymentsPaymentMethodData::RealTimePayment(real_time_payment),
                )
            }
            PaymentMethodData::Crypto(_) => (
                DodopaymentsPaymentMethod::Crypto,
                Some(DodopaymentsPaymentMethodType::CryptoCurrency),
                DodopaymentsPaymentMethodData::Crypto(DodopaymentsEmptyObject {}),
            ),
            PaymentMethodData::Upi(UpiData::UpiCollect(_) | UpiData::UpiQr(_))
            | PaymentMethodData::CardWithNoCvc(_)
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
            | PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::WalletProxy(_)
            | PaymentMethodData::MandatePayment
            | PaymentMethodData::Reward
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

        let payment_type = match (router_data.request.setup_future_usage, &payment_method_data) {
            (_, DodopaymentsPaymentMethodData::BankDebit(_)) => DodopaymentsPaymentType::Normal,
            (Some(FutureUsage::OffSession), _) => {
                customer_acceptance = router_data.request.customer_acceptance.clone();
                DodopaymentsPaymentType::NewMandate
            }
            (Some(FutureUsage::OnSession) | None, _) => DodopaymentsPaymentType::Normal,
        };

        Ok(Self {
            client_secret: session.client_secret,
            payment_method,
            payment_method_type,
            payment_type,
            payment_method_data,
            shipping,
            setup_future_usage,
            customer_acceptance,
            mandate_data,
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

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        DodopaymentsRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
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
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;
        let session = DodopaymentsSessionToken::try_from(&router_data.resource_common_data)?;
        let browser_info = router_data
            .request
            .browser_info
            .ok_or_else(missing_field_err("browser_info"))?;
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
                PaymentMethodData::Wallet(WalletData::GooglePay(google_pay)) => (
                    DodopaymentsPaymentMethod::Wallet,
                    Some(DodopaymentsPaymentMethodType::GooglePay),
                    DodopaymentsPaymentMethodData::Wallet(DodopaymentsWallet::GooglePay(
                        DodopaymentsGooglePay::try_from(*google_pay)?,
                    )),
                ),
                PaymentMethodData::Wallet(WalletData::CashappQr(_)) => (
                    DodopaymentsPaymentMethod::Wallet,
                    Some(DodopaymentsPaymentMethodType::Cashapp),
                    DodopaymentsPaymentMethodData::Wallet(DodopaymentsWallet::CashappQr(
                        DodopaymentsEmptyObject {},
                    )),
                ),
                PaymentMethodData::Wallet(
                    WalletData::AliPayQr(_)
                    | WalletData::AliPayRedirect(_)
                    | WalletData::AliPayHkRedirect(_)
                    | WalletData::AliPayHkQr(_)
                    | WalletData::BluecodeRedirect { .. }
                    | WalletData::AmazonPayRedirect(_)
                    | WalletData::MomoRedirect(_)
                    | WalletData::KakaoPayRedirect(_)
                    | WalletData::GoPayRedirect(_)
                    | WalletData::GcashRedirect(_)
                    | WalletData::ApplePay(_)
                    | WalletData::ApplePayRedirect(_)
                    | WalletData::ApplePayThirdPartySdk(_)
                    | WalletData::DanaRedirect { .. }
                    | WalletData::LinePayRedirect { .. }
                    | WalletData::GrabpayRedirect { .. }
                    | WalletData::GooglePayRedirect(_)
                    | WalletData::GooglePayThirdPartySdk(_)
                    | WalletData::MbWayRedirect(_)
                    | WalletData::MobilePayRedirect(_)
                    | WalletData::PaypalRedirect(_)
                    | WalletData::PaypalSdk(_)
                    | WalletData::Paze(_)
                    | WalletData::SamsungPay(_)
                    | WalletData::TwintRedirect { .. }
                    | WalletData::VippsRedirect { .. }
                    | WalletData::TouchNGoRedirect(_)
                    | WalletData::WeChatPayRedirect(_)
                    | WalletData::WeChatPayQr(_)
                    | WalletData::SwishQr(_)
                    | WalletData::Mifinity(_)
                    | WalletData::RevolutPay(_)
                    | WalletData::MbWay(_)
                    | WalletData::Satispay(_)
                    | WalletData::SatispayIntent(_)
                    | WalletData::SatispayQr(_)
                    | WalletData::Wero(_)
                    | WalletData::LazyPayRedirect(_)
                    | WalletData::PhonePeRedirect(_)
                    | WalletData::BillDeskRedirect(_)
                    | WalletData::CashfreeRedirect(_)
                    | WalletData::PayURedirect(_)
                    | WalletData::EaseBuzzRedirect(_)
                    | WalletData::PaymayaRedirect(_)
                    | WalletData::PayhereRedirect { .. }
                    | WalletData::BoostRedirect { .. }
                    | WalletData::AliPayPlusRedirect { .. }
                    | WalletData::QwikcilverWalletDirect(_)
                    | WalletData::Skrill(_)
                    | WalletData::Neteller(_)
                    | WalletData::PaypayRedirect(_)
                    | WalletData::NaverpayRedirect(_)
                    | WalletData::TruemoneyWalletRedirect(_)
                    | WalletData::RabbitLinePayRedirect(_)
                    | WalletData::TruemoneyWalletQr(_)
                    | WalletData::RabbitLinePayQr(_),
                )
                | PaymentMethodData::Upi(UpiData::UpiCollect(_) | UpiData::UpiQr(_))
                | PaymentMethodData::PayLater(_)
                | PaymentMethodData::BankRedirect(_)
                | PaymentMethodData::BankTransfer(_)
                | PaymentMethodData::BankDebit(_)
                | PaymentMethodData::RealTimePayment(_)
                | PaymentMethodData::Crypto(_) => {
                    return Err(error_stack::report!(
                        errors::IntegrationError::NotSupported {
                            message: "This payment method for a subscription".to_string(),
                            connector: "dodopayments",
                            context: errors::IntegrationErrorContext::default(),
                        }
                    ));
                }
                PaymentMethodData::CardWithNoCvc(_)
                | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
                | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
                | PaymentMethodData::CardRedirect(_)
                | PaymentMethodData::WalletProxy(_)
                | PaymentMethodData::MandatePayment
                | PaymentMethodData::Reward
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
            payment_type: DodopaymentsPaymentType::SetupMandate,
            payment_method_data,
            shipping: None,
            setup_future_usage: None,
            customer_acceptance: router_data.request.customer_acceptance,
            mandate_data: None,
            browser_info: DodopaymentsBrowserInfo {
                user_agent: browser_info.user_agent,
                accept_header: browser_info.accept_header,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DodopaymentsNextAction {
    RedirectToUrl {
        redirect_to_url: String,
    },
    QrCodeInformation {
        image_data_url: Option<Url>,
        qr_code_url: Option<Url>,
        display_to_timestamp: Option<i64>,
    },
    DisplayBankTransferInformation {
        bank_transfer_steps_and_charges_details: BankTransferNextStepsData,
    },
    #[serde(other)]
    Other,
}

/// The spec documents only `status`, `next_action`, `error_code` and
/// `error_message` on the confirm response. The confirmation host is a
/// Hyperswitch-compatible API, so `amount` (minor units) and `currency` follow
/// the Hyperswitch payments response and are optional. The payment id comes
/// from the session token, which already named the payment in the URL.
#[derive(Debug)]
pub struct DodopaymentsNextStep {
    pub redirection_data: Option<Box<RedirectForm>>,
    pub connector_metadata: Option<serde_json::Value>,
}

impl TryFrom<(Option<DodopaymentsNextAction>, u16)> for DodopaymentsNextStep {
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        (next_action, http_code): (Option<DodopaymentsNextAction>, u16),
    ) -> Result<Self, Self::Error> {
        let (redirection_data, connector_metadata) = match next_action {
            Some(DodopaymentsNextAction::RedirectToUrl { redirect_to_url }) => {
                let redirect_url = Url::parse(&redirect_to_url).change_context(
                    crate::utils::response_handling_fail(
                        http_code,
                        "dodopayments: next_action.redirect_to_url is not a valid URL",
                    ),
                )?;
                (
                    Some(Box::new(RedirectForm::from((redirect_url, Method::Get)))),
                    None,
                )
            }
            Some(DodopaymentsNextAction::QrCodeInformation {
                image_data_url,
                qr_code_url,
                display_to_timestamp,
            }) => {
                let display_to_timestamp =
                    display_to_timestamp.map(|seconds| seconds.saturating_mul(1000));
                let redirection_data = qr_code_url.as_ref().map(|url| {
                    Box::new(RedirectForm::Uri {
                        uri: url.to_string(),
                    })
                });
                let qr_code_information = match (image_data_url, qr_code_url) {
                    (Some(image_data_url), Some(qr_code_url)) => {
                        Some(QrCodeInformation::QrCodeUrl {
                            image_data_url,
                            qr_code_url,
                            display_to_timestamp,
                        })
                    }
                    (Some(image_data_url), None) if image_data_url.scheme() == "data" => {
                        Some(QrCodeInformation::QrDataUrl {
                            image_data_url,
                            display_to_timestamp,
                        })
                    }
                    (Some(image_url), None) => Some(QrCodeInformation::QrCodeImageUrl {
                        qr_code_url: image_url,
                        display_to_timestamp,
                    }),
                    (None, Some(qr_code_url)) => Some(QrCodeInformation::QrCodeImageUrl {
                        qr_code_url,
                        display_to_timestamp,
                    }),
                    (None, None) => None,
                };
                let connector_metadata = qr_code_information
                    .map(|info| info.encode_to_value())
                    .transpose()
                    .change_context(crate::utils::response_handling_fail(
                        http_code,
                        "dodopayments: failed to encode qr_code_information",
                    ))?;
                (redirection_data, connector_metadata)
            }
            Some(DodopaymentsNextAction::DisplayBankTransferInformation {
                bank_transfer_steps_and_charges_details,
            }) => (
                None,
                Some(
                    bank_transfer_steps_and_charges_details
                        .encode_to_value()
                        .change_context(crate::utils::response_handling_fail(
                            http_code,
                            "dodopayments: failed to encode bank transfer instructions",
                        ))?,
                ),
            ),
            Some(DodopaymentsNextAction::Other) | None => (None, None),
        };
        Ok(Self {
            redirection_data,
            connector_metadata,
        })
    }
}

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

        let DodopaymentsNextStep {
            redirection_data,
            connector_metadata,
        } = DodopaymentsNextStep::try_from((response.next_action, http_code))?;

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
                connector_metadata,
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
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<DodopaymentsAuthorizeResponse, Self>>
    for RouterDataV2<
        SetupMandate,
        PaymentFlowData,
        SetupMandateRequestData<T>,
        PaymentsResponseData,
    >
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
        let payment_id = DodopaymentsSessionToken::try_from(&router_data.resource_common_data)
            .change_context(crate::utils::response_handling_fail(
                http_code,
                "dodopayments: failed to read payment_id from session_token",
            ))?
            .payment_id;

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

        let DodopaymentsNextStep {
            redirection_data,
            connector_metadata,
        } = DodopaymentsNextStep::try_from((response.next_action, http_code))?;

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(payment_id),
                redirection_data,
                connector_metadata,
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
            ..router_data
        })
    }
}

#[derive(Debug, Serialize)]
pub struct DodopaymentsRepeatPaymentRequest {
    pub product_price: MinorUnit,
    pub product_currency: Currency,
    pub metadata: DodopaymentsCheckoutMetadata,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        DodopaymentsRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for DodopaymentsRepeatPaymentRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: DodopaymentsRouterData<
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
        Ok(Self {
            product_price: DodopaymentsAmountConvertor::convert(&router_data.request.money)?,
            product_currency: router_data.request.money.currency(),
            metadata: DodopaymentsCheckoutMetadata {
                merchant_transaction_id: router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            },
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DodopaymentsRepeatPaymentResponse {
    pub payment_id: String,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<DodopaymentsRepeatPaymentResponse, Self>>
    for RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<DodopaymentsRepeatPaymentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;
        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(response.payment_id),
                redirection_data: None,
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
                status: AttemptStatus::Pending,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DodopaymentsSubscriptionStatus {
    Pending,
    Active,
    OnHold,
    Paused,
    PastDue,
    Cancelled,
    Failed,
    Expired,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Serialize)]
pub struct DodopaymentsMandateRevokeRequest {
    pub status: DodopaymentsSubscriptionStatus,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        DodopaymentsRouterData<
            RouterDataV2<
                MandateRevoke,
                PaymentFlowData,
                MandateRevokeRequestData,
                MandateRevokeResponseData,
            >,
            T,
        >,
    > for DodopaymentsMandateRevokeRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        _item: DodopaymentsRouterData<
            RouterDataV2<
                MandateRevoke,
                PaymentFlowData,
                MandateRevokeRequestData,
                MandateRevokeResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            status: DodopaymentsSubscriptionStatus::Cancelled,
        })
    }
}

impl TryFrom<ResponseRouterData<DodopaymentsMandateRevokeResponse, Self>>
    for RouterDataV2<MandateSync, PaymentFlowData, MandateSyncRequestData, MandateSyncResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<DodopaymentsMandateRevokeResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;
        let mandate_status = match response.status {
            DodopaymentsSubscriptionStatus::Pending => Ok(common_enums::MandateStatus::Pending),
            DodopaymentsSubscriptionStatus::Active => Ok(common_enums::MandateStatus::Active),
            DodopaymentsSubscriptionStatus::OnHold
            | DodopaymentsSubscriptionStatus::Paused
            | DodopaymentsSubscriptionStatus::PastDue
            | DodopaymentsSubscriptionStatus::Failed
            | DodopaymentsSubscriptionStatus::Expired => Ok(common_enums::MandateStatus::Inactive),
            DodopaymentsSubscriptionStatus::Cancelled => Ok(common_enums::MandateStatus::Revoked),
            DodopaymentsSubscriptionStatus::Unknown => Err(ErrorResponse {
                code: NO_ERROR_CODE.to_string(),
                message: format!(
                    "dodopayments: subscription {} has an unknown status",
                    response.subscription_id
                ),
                reason: None,
                status_code: http_code,
                attempt_status: None,
                ..Default::default()
            }),
        };
        Ok(Self {
            response: mandate_status.map(|mandate_status| MandateSyncResponseData {
                mandate_status,
                status_code: http_code,
            }),
            ..router_data
        })
    }
}

impl TryFrom<ResponseRouterData<DodopaymentsWebhookDispute, Self>>
    for RouterDataV2<Dsync, DisputeFlowData, DisputeSyncData, DisputeSyncResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<DodopaymentsWebhookDispute, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;
        let dispute_status = common_enums::DisputeStatus::try_from(response.dispute_status)
            .change_context(crate::utils::response_handling_fail(
                http_code,
                "dodopayments: unknown dispute_status",
            ))?;
        let dispute_stage = common_enums::DisputeStage::try_from(response.dispute_stage)
            .change_context(crate::utils::response_handling_fail(
                http_code,
                "dodopayments: unknown dispute_stage",
            ))?;
        let dispute_amount = domain_types::utils::convert_back_amount_to_money(
            &common_utils::types::StringMinorUnitForConnector,
            response.amount,
            response.currency,
        )
        .change_context(crate::utils::response_handling_fail(
            http_code,
            "dodopayments: dispute amount",
        ))?;
        Ok(Self {
            response: Ok(DisputeSyncResponseData {
                connector_dispute_id: response.dispute_id,
                connector_transaction_id: Some(response.payment_id),
                dispute_status,
                dispute_stage,
                dispute_amount: Some(dispute_amount),
                connector_dispute_status: None,
                dispute_reason: response.network_reason_code,
                dispute_message: response.reason_title,
                status_code: http_code,
            }),
            ..router_data
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DodopaymentsMandateRevokeResponse {
    pub subscription_id: String,
    pub status: DodopaymentsSubscriptionStatus,
}

impl TryFrom<ResponseRouterData<DodopaymentsMandateRevokeResponse, Self>>
    for RouterDataV2<
        MandateRevoke,
        PaymentFlowData,
        MandateRevokeRequestData,
        MandateRevokeResponseData,
    >
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<DodopaymentsMandateRevokeResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;
        let response = match response.status {
            DodopaymentsSubscriptionStatus::Cancelled => Ok(MandateRevokeResponseData {
                mandate_status: common_enums::MandateStatus::Revoked,
                status_code: http_code,
            }),
            DodopaymentsSubscriptionStatus::Pending
            | DodopaymentsSubscriptionStatus::Active
            | DodopaymentsSubscriptionStatus::OnHold
            | DodopaymentsSubscriptionStatus::Paused
            | DodopaymentsSubscriptionStatus::PastDue
            | DodopaymentsSubscriptionStatus::Failed
            | DodopaymentsSubscriptionStatus::Expired
            | DodopaymentsSubscriptionStatus::Unknown => Err(ErrorResponse {
                code: NO_ERROR_CODE.to_string(),
                message: format!(
                    "dodopayments: subscription {} is {:?} after cancellation",
                    response.subscription_id, response.status
                ),
                reason: None,
                status_code: http_code,
                attempt_status: None,
                ..Default::default()
            }),
        };
        Ok(Self {
            response,
            ..router_data
        })
    }
}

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
    pub subscription_id: Option<String>,
    pub payment_method_id: Option<String>,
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
                mandate_reference: response.subscription_id.map(|subscription_id| {
                    Box::new(MandateReference {
                        connector_mandate_id: Some(subscription_id),
                        payment_method_id: response.payment_method_id,
                        connector_mandate_request_reference_id: None,
                        mandate_metadata: None,
                    })
                }),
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
    #[serde(rename = "subscription.active")]
    SubscriptionActive,
    #[serde(rename = "subscription.renewed")]
    SubscriptionRenewed,
    #[serde(rename = "subscription.on_hold")]
    SubscriptionOnHold,
    #[serde(rename = "subscription.cancelled")]
    SubscriptionCancelled,
    #[serde(rename = "dispute.opened")]
    DisputeOpened,
    #[serde(rename = "dispute.expired")]
    DisputeExpired,
    #[serde(rename = "dispute.accepted")]
    DisputeAccepted,
    #[serde(rename = "dispute.cancelled")]
    DisputeCancelled,
    #[serde(rename = "dispute.challenged")]
    DisputeChallenged,
    #[serde(rename = "dispute.won")]
    DisputeWon,
    #[serde(rename = "dispute.lost")]
    DisputeLost,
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
            DodopaymentsWebhookEventType::SubscriptionActive
            | DodopaymentsWebhookEventType::SubscriptionRenewed => Self::MandateActive,
            DodopaymentsWebhookEventType::SubscriptionOnHold => Self::MandateFailed,
            DodopaymentsWebhookEventType::SubscriptionCancelled => Self::MandateRevoked,
            DodopaymentsWebhookEventType::DisputeOpened => Self::DisputeOpened,
            DodopaymentsWebhookEventType::DisputeExpired => Self::DisputeExpired,
            DodopaymentsWebhookEventType::DisputeAccepted => Self::DisputeAccepted,
            DodopaymentsWebhookEventType::DisputeCancelled => Self::DisputeCancelled,
            DodopaymentsWebhookEventType::DisputeChallenged => Self::DisputeChallenged,
            DodopaymentsWebhookEventType::DisputeWon => Self::DisputeWon,
            DodopaymentsWebhookEventType::DisputeLost => Self::DisputeLost,
            DodopaymentsWebhookEventType::Unknown => Self::IncomingWebhookEventUnspecified,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "payload_type")]
pub enum DodopaymentsWebhookData {
    Payment(DodopaymentsWebhookPayment),
    Refund(DodopaymentsWebhookRefund),
    Subscription(DodopaymentsWebhookSubscription),
    Dispute(DodopaymentsWebhookDispute),
    #[serde(other)]
    Other,
}

#[derive(Debug, Deserialize)]
pub struct DodopaymentsWebhookSubscription {
    pub subscription_id: String,
    pub payment_id: Option<String>,
    pub payment_method_id: Option<String>,
    pub metadata: Option<DodopaymentsWebhookPaymentMetadata>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DodopaymentsWebhookDispute {
    pub dispute_id: String,
    pub payment_id: String,
    pub amount: StringMinorUnit,
    pub currency: Currency,
    pub dispute_stage: DodopaymentsDisputeStage,
    pub dispute_status: DodopaymentsDisputeStatus,
    pub reason_title: Option<String>,
    pub network_reason_code: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DodopaymentsDisputeStage {
    PreDispute,
    Dispute,
    PreArbitration,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DodopaymentsDisputeStatus {
    DisputeOpened,
    DisputeExpired,
    DisputeAccepted,
    DisputeCancelled,
    DisputeChallenged,
    DisputeWon,
    DisputeLost,
    #[serde(other)]
    Unknown,
}

impl TryFrom<DodopaymentsDisputeStage> for common_enums::DisputeStage {
    type Error = error_stack::Report<errors::WebhookError>;

    fn try_from(stage: DodopaymentsDisputeStage) -> Result<Self, Self::Error> {
        match stage {
            DodopaymentsDisputeStage::PreDispute => Ok(Self::PreDispute),
            DodopaymentsDisputeStage::Dispute => Ok(Self::Dispute),
            DodopaymentsDisputeStage::PreArbitration => Ok(Self::PreArbitration),
            DodopaymentsDisputeStage::Unknown => Err(error_stack::report!(
                errors::WebhookError::WebhookBodyDecodingFailed
            ))
            .attach_printable("dodopayments: unknown dispute_stage"),
        }
    }
}

impl TryFrom<DodopaymentsDisputeStatus> for common_enums::DisputeStatus {
    type Error = error_stack::Report<errors::WebhookError>;

    fn try_from(status: DodopaymentsDisputeStatus) -> Result<Self, Self::Error> {
        match status {
            DodopaymentsDisputeStatus::DisputeOpened => Ok(Self::DisputeOpened),
            DodopaymentsDisputeStatus::DisputeExpired => Ok(Self::DisputeExpired),
            DodopaymentsDisputeStatus::DisputeAccepted => Ok(Self::DisputeAccepted),
            DodopaymentsDisputeStatus::DisputeCancelled => Ok(Self::DisputeCancelled),
            DodopaymentsDisputeStatus::DisputeChallenged => Ok(Self::DisputeChallenged),
            DodopaymentsDisputeStatus::DisputeWon => Ok(Self::DisputeWon),
            DodopaymentsDisputeStatus::DisputeLost => Ok(Self::DisputeLost),
            DodopaymentsDisputeStatus::Unknown => Err(error_stack::report!(
                errors::WebhookError::WebhookBodyDecodingFailed
            ))
            .attach_printable("dodopayments: unknown dispute_status"),
        }
    }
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

    use common_utils::types::MinorUnit;
    use domain_types::payment_method_data::{
        BankTransferInstructions, BankTransferNextStepsData, GooglePayPaymentMethodInfo,
        GooglePayWalletData, GpayEncryptedTokenizationData, GpayTokenizationData,
    };
    use hyperswitch_masking::Secret;

    use super::{
        validate_currency, DodopaymentsBankDebit, DodopaymentsBankRedirect,
        DodopaymentsBankTransfer, DodopaymentsCheckoutMetadata, DodopaymentsDisputeStage,
        DodopaymentsDisputeStatus, DodopaymentsEmptyObject, DodopaymentsFeatureData,
        DodopaymentsGooglePay, DodopaymentsMandateAmount, DodopaymentsMandateRevokeRequest,
        DodopaymentsMandateRevokeResponse, DodopaymentsMandateType, DodopaymentsNextAction,
        DodopaymentsPSyncResponse, DodopaymentsPayLater, DodopaymentsPaymentMethod,
        DodopaymentsPaymentMethodData, DodopaymentsPaymentMethodType, DodopaymentsPaymentType,
        DodopaymentsPix, DodopaymentsProductCartItem, DodopaymentsRealTimePayment,
        DodopaymentsRepeatPaymentRequest, DodopaymentsRepeatPaymentResponse,
        DodopaymentsSubscriptionStatus, DodopaymentsUpi, DodopaymentsUpiIntent,
        DodopaymentsUpiResponseType, DodopaymentsWallet, DodopaymentsWebhookDispute,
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
            Ok(DodopaymentsNextAction::QrCodeInformation { qr_code_url: Some(ref url), .. })
                if url.as_str() == "upi://pay?pa=merchant@bank&am=500.00&cu=INR"
        ));
        let without_link = serde_json::from_str::<DodopaymentsNextAction>(
            r#"{"type":"qr_code_information","image_data_url":"data:image/png;base64,iVBORw0KGgo","qr_code_url":null}"#,
        );
        assert!(matches!(
            without_link,
            Ok(DodopaymentsNextAction::QrCodeInformation {
                image_data_url: Some(_),
                qr_code_url: None,
                display_to_timestamp: None,
            })
        ));
        let hosted_image = serde_json::from_str::<DodopaymentsNextAction>(
            r#"{"type":"qr_code_information","image_data_url":"https://qr.stripe.com/test_abc","qr_code_url":"https://pm-redirects.stripe.com/authorize/acct_1/pa_nonce_1","display_to_timestamp":1798097335}"#,
        );
        assert!(matches!(
            hosted_image,
            Ok(DodopaymentsNextAction::QrCodeInformation {
                image_data_url: Some(ref image),
                display_to_timestamp: Some(1798097335),
                ..
            }) if image.scheme() == "https"
        ));
    }

    #[test]
    fn bank_transfer_instructions_are_read() {
        let sepa = serde_json::from_value::<DodopaymentsNextAction>(json!({
            "type": "display_bank_transfer_information",
            "bank_transfer_steps_and_charges_details": {
                "sepa_bank_instructions": {
                    "account_holder_name": "holder",
                    "bic": "SOGEDEFFXXX",
                    "country": "DE",
                    "iban": "DE093021033544771827951",
                    "reference": "MZZSTJJ448RB"
                },
                "receiver": {"amount_received": 0, "amount_charged": null, "amount_remaining": 1404}
            }
        }));
        assert!(matches!(
            sepa,
            Ok(DodopaymentsNextAction::DisplayBankTransferInformation {
                bank_transfer_steps_and_charges_details: BankTransferNextStepsData {
                    bank_transfer_instructions: BankTransferInstructions::SepaBankInstructions(_),
                    receiver: Some(_),
                },
            })
        ));
        let multibanco = serde_json::from_value::<DodopaymentsNextAction>(json!({
            "type": "display_bank_transfer_information",
            "bank_transfer_steps_and_charges_details": {
                "multibanco": {"reference": "123456789", "entity": "12345"},
                "receiver": null
            }
        }));
        assert!(matches!(
            multibanco,
            Ok(DodopaymentsNextAction::DisplayBankTransferInformation {
                bank_transfer_steps_and_charges_details: BankTransferNextStepsData {
                    bank_transfer_instructions: BankTransferInstructions::Multibanco(_),
                    receiver: None,
                },
            })
        ));
    }

    #[test]
    fn local_methods_serialize_as_dodo_expects() {
        let cases = [
            (
                DodopaymentsPaymentMethodData::<DefaultPCIHolder>::Wallet(
                    DodopaymentsWallet::CashappQr(DodopaymentsEmptyObject {}),
                ),
                json!({"wallet": {"cashapp_qr": {}}}),
            ),
            (
                DodopaymentsPaymentMethodData::Wallet(DodopaymentsWallet::SatispayRedirect(
                    DodopaymentsEmptyObject {},
                )),
                json!({"wallet": {"satispay_redirect": {}}}),
            ),
            (
                DodopaymentsPaymentMethodData::Wallet(DodopaymentsWallet::AliPayHkRedirect(
                    DodopaymentsEmptyObject {},
                )),
                json!({"wallet": {"ali_pay_hk_redirect": {}}}),
            ),
            (
                DodopaymentsPaymentMethodData::Wallet(DodopaymentsWallet::TouchNGoRedirect(
                    DodopaymentsEmptyObject {},
                )),
                json!({"wallet": {"touch_n_go_redirect": {}}}),
            ),
            (
                DodopaymentsPaymentMethodData::Wallet(DodopaymentsWallet::NaverPayRedirect(
                    DodopaymentsEmptyObject {},
                )),
                json!({"wallet": {"naver_pay_redirect": {}}}),
            ),
            (
                DodopaymentsPaymentMethodData::PayLater(
                    DodopaymentsPayLater::AfterpayClearpayRedirect(DodopaymentsEmptyObject {}),
                ),
                json!({"pay_later": {"afterpay_clearpay_redirect": {}}}),
            ),
            (
                DodopaymentsPaymentMethodData::BankRedirect(
                    DodopaymentsBankRedirect::BancontactCard(DodopaymentsEmptyObject {}),
                ),
                json!({"bank_redirect": {"bancontact_card": {}}}),
            ),
            (
                DodopaymentsPaymentMethodData::BankTransfer(
                    DodopaymentsBankTransfer::MultibancoBankTransfer(DodopaymentsEmptyObject {}),
                ),
                json!({"bank_transfer": {"multibanco_bank_transfer": {}}}),
            ),
            (
                DodopaymentsPaymentMethodData::BankTransfer(DodopaymentsBankTransfer::Pix(
                    DodopaymentsPix {
                        cpf: Secret::new("00000000000".to_string()),
                    },
                )),
                json!({"bank_transfer": {"pix": {"cpf": "00000000000"}}}),
            ),
            (
                DodopaymentsPaymentMethodData::BankDebit(DodopaymentsBankDebit::AchBankDebit {
                    account_number: Secret::new("000123456789".to_string()),
                    routing_number: Secret::new("110000000".to_string()),
                    bank_account_holder_name: Secret::new("Test Customer".to_string()),
                }),
                json!({"bank_debit": {"ach_bank_debit": {
                    "account_number": "000123456789",
                    "routing_number": "110000000",
                    "bank_account_holder_name": "Test Customer"
                }}}),
            ),
            (
                DodopaymentsPaymentMethodData::RealTimePayment(DodopaymentsRealTimePayment::Fps(
                    DodopaymentsEmptyObject {},
                )),
                json!({"real_time_payment": {"fps": {}}}),
            ),
            (
                DodopaymentsPaymentMethodData::Crypto(DodopaymentsEmptyObject {}),
                json!({"crypto": {}}),
            ),
        ];
        for (payment_method_data, expected) in cases {
            assert_eq!(
                serde_json::to_value(&payment_method_data).ok(),
                Some(expected)
            );
        }
        let types = [
            (DodopaymentsPaymentMethodType::WeChatPay, "we_chat_pay"),
            (DodopaymentsPaymentMethodType::AliPayHk, "ali_pay_hk"),
            (DodopaymentsPaymentMethodType::TouchNGo, "touch_n_go"),
            (DodopaymentsPaymentMethodType::KakaoPay, "kakao_pay"),
            (
                DodopaymentsPaymentMethodType::AfterpayClearpay,
                "afterpay_clearpay",
            ),
            (
                DodopaymentsPaymentMethodType::BancontactCard,
                "bancontact_card",
            ),
            (
                DodopaymentsPaymentMethodType::SepaBankTransfer,
                "sepa_bank_transfer",
            ),
            (DodopaymentsPaymentMethodType::Sepa, "sepa"),
            (
                DodopaymentsPaymentMethodType::CryptoCurrency,
                "crypto_currency",
            ),
        ];
        for (payment_method_type, expected) in types {
            assert_eq!(
                serde_json::to_value(payment_method_type).ok(),
                Some(json!(expected))
            );
        }
        assert_eq!(
            serde_json::to_value(DodopaymentsPaymentMethod::RealTimePayment).ok(),
            Some(json!("real_time_payment"))
        );
    }

    #[test]
    fn google_pay_sends_the_encrypted_token() {
        let google_pay = GooglePayWalletData {
            pm_type: "CARD".to_string(),
            description: "Visa 1111".to_string(),
            info: GooglePayPaymentMethodInfo {
                card_network: "VISA".to_string(),
                card_details: "1111".to_string(),
                assurance_details: None,
            },
            tokenization_data: GpayTokenizationData::Encrypted(GpayEncryptedTokenizationData {
                token_type: "PAYMENT_GATEWAY".to_string(),
                token: "{\"id\":\"tok_1\"}".to_string(),
            }),
        };
        let wallet = DodopaymentsGooglePay::try_from(google_pay).map(DodopaymentsWallet::GooglePay);
        assert_eq!(
            wallet
                .ok()
                .and_then(|wallet| serde_json::to_value(wallet).ok()),
            Some(json!({"google_pay": {
                "type": "CARD",
                "description": "Visa 1111",
                "info": {"card_network": "VISA", "card_details": "1111", "assurance_details": null},
                "tokenization_data": {"type": "PAYMENT_GATEWAY", "token": "{\"id\":\"tok_1\"}"}
            }}))
        );
    }

    #[test]
    fn subscription_requests_serialize_as_dodo_expects() {
        let feature_data = serde_json::from_value::<DodopaymentsFeatureData>(json!({
            "subscription_data": {"on_demand": {"mandate_only": true}},
            "other_key": "ignored"
        }));
        let subscription_data = feature_data.ok().and_then(|data| data.subscription_data);
        assert_eq!(
            subscription_data.and_then(|data| serde_json::to_value(data).ok()),
            Some(json!({"on_demand": {"mandate_only": true}}))
        );
        assert_eq!(
            serde_json::to_value(DodopaymentsProductCartItem {
                product_id: Secret::new("pdt_sub".to_string()),
                quantity: 1,
                amount: None,
            })
            .ok(),
            Some(json!({"product_id": "pdt_sub", "quantity": 1}))
        );
        assert_eq!(
            serde_json::to_value([
                DodopaymentsPaymentType::Normal,
                DodopaymentsPaymentType::NewMandate,
                DodopaymentsPaymentType::SetupMandate,
            ])
            .ok(),
            Some(json!(["normal", "new_mandate", "setup_mandate"]))
        );
        assert_eq!(
            serde_json::to_value(DodopaymentsRepeatPaymentRequest {
                product_price: MinorUnit::new(700),
                product_currency: Currency::USD,
                metadata: DodopaymentsCheckoutMetadata {
                    merchant_transaction_id: "mti_1".to_string(),
                },
            })
            .ok(),
            Some(json!({
                "product_price": 700,
                "product_currency": "USD",
                "metadata": {"merchant_transaction_id": "mti_1"}
            }))
        );
        assert_eq!(
            serde_json::to_value(DodopaymentsMandateRevokeRequest {
                status: DodopaymentsSubscriptionStatus::Cancelled,
            })
            .ok(),
            Some(json!({"status": "cancelled"}))
        );
    }

    #[test]
    fn subscription_responses_are_read() {
        let payment = serde_json::from_value::<DodopaymentsPSyncResponse>(json!({
            "payment_id": "pay_1",
            "status": "succeeded",
            "total_amount": 1000,
            "currency": "USD",
            "subscription_id": "sub_1",
            "payment_method_id": "pm_1"
        }));
        assert!(matches!(
            payment,
            Ok(DodopaymentsPSyncResponse { subscription_id: Some(ref id), payment_method_id: Some(_), .. })
                if id == "sub_1"
        ));
        assert!(matches!(
            serde_json::from_value::<DodopaymentsRepeatPaymentResponse>(json!({"payment_id": "pay_2"})),
            Ok(DodopaymentsRepeatPaymentResponse { ref payment_id }) if payment_id == "pay_2"
        ));
        assert!(matches!(
            serde_json::from_value::<DodopaymentsMandateRevokeResponse>(
                json!({"subscription_id": "sub_1", "status": "cancelled", "on_demand": true})
            ),
            Ok(DodopaymentsMandateRevokeResponse {
                status: DodopaymentsSubscriptionStatus::Cancelled,
                ..
            })
        ));
        assert!(matches!(
            serde_json::from_value::<DodopaymentsSubscriptionStatus>(json!("paused")),
            Ok(DodopaymentsSubscriptionStatus::Paused)
        ));
        assert!(matches!(
            serde_json::from_value::<DodopaymentsSubscriptionStatus>(json!("past_due")),
            Ok(DodopaymentsSubscriptionStatus::PastDue)
        ));
        assert!(matches!(
            serde_json::from_value::<DodopaymentsSubscriptionStatus>(json!("trialing")),
            Ok(DodopaymentsSubscriptionStatus::Unknown)
        ));
    }

    #[test]
    fn dispute_response_is_read() {
        let dispute = serde_json::from_value::<DodopaymentsWebhookDispute>(json!({
            "dispute_id": "dp_1",
            "payment_id": "pay_1",
            "amount": "1404",
            "currency": "EUR",
            "dispute_status": "dispute_opened",
            "dispute_stage": "dispute",
            "reason": "customer_initiated",
            "reason_title": "Customer initiated",
            "network_reason_code": null,
            "remarks": null
        }));
        assert!(matches!(
            dispute,
            Ok(DodopaymentsWebhookDispute {
                ref dispute_id,
                dispute_status: DodopaymentsDisputeStatus::DisputeOpened,
                dispute_stage: DodopaymentsDisputeStage::Dispute,
                currency: Currency::EUR,
                ..
            }) if dispute_id == "dp_1"
        ));
    }

    #[test]
    fn bank_debit_mandate_is_single_use() {
        let mandate_type = DodopaymentsMandateType::SingleUse(DodopaymentsMandateAmount {
            amount: MinorUnit::new(21409),
            currency: Currency::EUR,
        });
        assert_eq!(
            serde_json::to_value(&mandate_type).ok(),
            Some(json!({"single_use": {"amount": 21409, "currency": "EUR"}}))
        );
    }
}
