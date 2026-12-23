use std::collections::HashMap;

use crate::types::ResponseRouterData;
use base64::{engine::general_purpose::STANDARD, Engine};
use common_enums::{AttemptStatus, Currency, PostCaptureVoidStatus, RefundStatus};
use common_utils::{pii::Email, request::Method, types::Money, MinorUnit};
use domain_types::errors::{
    ConnectorError, IntegrationError, IntegrationErrorContext, ResponseTransformationErrorContext,
};
use domain_types::{
    connector_flow::{
        Authorize, Capture, ClientAuthenticationToken, PSync, PaymentMethodToken, RSync, Refund,
        RepeatPayment, SetupMandate, Void, VoidPC,
    },
    connector_types::{
        ClientAuthenticationTokenData, ClientAuthenticationTokenRequestData,
        ConnectorSpecificClientAuthenticationResponse, CurrencyConversionData,
        CurrencyConversionType, CustomerInfo,
        DatatransClientAuthenticationResponse as DatatransClientAuthenticationResponseDomain,
        EventType, MandateReference, MandateReferenceId, PaymentFlowData,
        PaymentMethodTokenResponse, PaymentMethodTokenizationData, PaymentVoidData,
        PaymentsAuthorizeData, PaymentsCancelPostCaptureData, PaymentsCaptureData,
        PaymentsResponseData, PaymentsSyncData, RefundFlowData, RefundSyncData, RefundsData,
        RefundsResponseData, RepeatPaymentData, ResponseId, SetupMandateRequestData,
    },
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    payment_method_data::{
        ApplePayWalletData, GooglePayWalletData, PaymentMethodData, PaymentMethodDataTypes,
        RawCardNumber, WalletData,
    },
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_request_types::{AuthenticationData, BrowserInformation},
    router_response_types::RedirectForm,
    types::{AdditionalCardInfo, AdditionalPaymentData},
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};

// Error message constants
const DEFAULT_ERROR_CODE: &str = "UNKNOWN_ERROR";
const DEFAULT_ERROR_MESSAGE: &str = "Unknown error occurred";
/// Code used when Datatrans returns a non-JSON error body (e.g. an HTML gateway error page)
/// that carries no structured error code. Mirrors HS Direct's HTML fallback.
const NO_ERROR_CODE: &str = "NO_ERROR_CODE";
const UNSUPPORTED_PAYMENT_METHOD_ERROR: &str =
    "Only card, Google Pay and Apple Pay payments are supported for Datatrans";

/// Datatrans hosted redirect/challenge host — sandbox environment
/// (paired with the `api.sandbox.datatrans.com` API base_url).
const REDIRECTION_SBX_URL: &str = "https://pay.sandbox.datatrans.com";
/// Datatrans hosted redirect/challenge host — production environment.
const REDIRECTION_PROD_URL: &str = "https://pay.datatrans.com";

/// Selects the Datatrans hosted challenge host that mirrors the API `base_url`
/// environment: the sandbox API base (`api.sandbox.datatrans.com`) pairs with
/// `pay.sandbox.datatrans.com`, and production with `pay.datatrans.com`.
///
/// Derived from `base_url` (not `test_mode`) because HS does not forward
/// `test_mode` in the SetupRecurring gRPC request; relying on `test_mode` would
/// otherwise route sandbox challenges to the production host.
fn datatrans_redirection_host(base_url: &str) -> &'static str {
    if base_url.contains("sandbox") {
        REDIRECTION_SBX_URL
    } else {
        REDIRECTION_PROD_URL
    }
}
/// Error surfaced when a Datatrans MIT/RepeatPayment carries a mandate reference type
/// this connector cannot charge via an alias (only connector-stored alias mandates work).
const UNSUPPORTED_MANDATE_REFERENCE_ERROR: &str =
    "Only connector-stored alias mandates are supported for Datatrans repeat payments";
/// Datatrans `authenticationResponse` value flagging a completed external 3DS
/// authentication (`Y` = authenticated) when forwarding passthrough cavv/eci/xid.
const THREE_DS_AUTHENTICATION_RESPONSE_Y: &str = "Y";

/// Builds an `IntegrationErrorContext` carrying Datatrans-specific remediation detail,
/// so error sites never fall back to a context-free `Default::default()`.
fn datatrans_context(additional_context: &str) -> IntegrationErrorContext {
    IntegrationErrorContext {
        additional_context: Some(additional_context.to_string()),
        ..Default::default()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DatatransGooglePayRoute {
    Tokenize,
    DirectWallet,
}

impl DatatransGooglePayRoute {
    fn from_assurance(cardholder_authenticated: bool, account_verified: bool) -> Self {
        if cardholder_authenticated && account_verified {
            Self::DirectWallet
        } else {
            Self::Tokenize
        }
    }

    pub fn datatrans_google_pay_route_for_wallet(wallet: &GooglePayWalletData) -> Self {
        let assurance = wallet.info.assurance_details.as_ref();
        Self::from_assurance(
            assurance.is_some_and(|details| details.card_holder_authenticated),
            assurance.is_some_and(|details| details.account_verified),
        )
    }

    pub fn ensure_datatrans_direct_google_pay_is_allowed(
        wallet: &GooglePayWalletData,
    ) -> Result<(), error_stack::Report<IntegrationError>> {
        if Self::datatrans_google_pay_route_for_wallet(wallet) == Self::DirectWallet {
            Ok(())
        } else {
            Err(error_stack::report!(IntegrationError::NotSupported {
                message: "Datatrans Google Pay requires alias tokenization before charging / registering"
                    .to_string(),
                connector: "datatrans",
                context: datatrans_context(
                    "This raw Google Pay token has incomplete assurance details. Tokenize it through POST /v1/aliases/tokenize before retrying; do not fall back to a direct PAY request",
                ),
            }))
        }
    }
}

/// Parses the encrypted Google Pay gateway token (`tokenization_data.token`) into
/// the Datatrans `PAY` object, preserving `signedMessage`, `signedKey`, the
/// intermediate signing key and its signatures verbatim.
pub fn parse_datatrans_google_pay(
    wallet: &GooglePayWalletData,
) -> Result<DatatransGooglePayRequest, error_stack::Report<IntegrationError>> {
    let token = wallet
        .tokenization_data
        .get_encrypted_google_pay_token()
        .change_context(IntegrationError::MissingRequiredField {
            field_name: "google_pay.tokenization_data.token",
            context: datatrans_context(
                "Datatrans Google Pay requires the encrypted Google Pay tokenization_data.token",
            ),
        })?;
    serde_json::from_str::<DatatransGooglePayRequest>(&token).change_context(
        IntegrationError::InvalidWalletToken {
            wallet_name: "Google Pay".to_string(),
            context: datatrans_context(
                "Datatrans Google Pay requires tokenization_data.token to be a JSON string containing signature, protocolVersion, signedMessage, and intermediateSigningKey",
            ),
        },
    )
}

/// Parses the Apple Pay network-token envelope into the Datatrans `APL` object.
pub fn parse_datatrans_apple_pay(
    wallet: &ApplePayWalletData,
) -> Result<DatatransApplePayRequest, error_stack::Report<IntegrationError>> {
    let token = wallet.get_applepay_decoded_payment_data()?;
    serde_json::from_str::<DatatransApplePayRequest>(&token.expose()).change_context(
        IntegrationError::InvalidWalletToken {
            wallet_name: "Apple Pay".to_string(),
            context: datatrans_context(
                "Datatrans Apple Pay requires tokenization_data.token to be a JSON string containing data, header, signature, and version",
            ),
        },
    )
}

/// Whether a SetupMandate request must use the wallet-validation HTTP shape
/// (`POST /v1/transactions/validate` with `APL` / `PAY`) instead of the card /
/// alias registration shape (`POST /v1/transactions`).
///
/// Apple Pay always goes through wallet validation. Google Pay qualifies only
/// when the payload carries complete consumer-authentication evidence (both
/// `card_holder_authenticated` and `account_verified` are true): anything else
/// (FPAN, missing or partial assurance, unclassified tokens) must go through the
/// alias path and is rejected by the direct-route guard instead of being
/// validated as a raw `PAY` request.
pub fn uses_wallet_validate<T: PaymentMethodDataTypes>(data: &PaymentMethodData<T>) -> bool {
    match data {
        PaymentMethodData::Wallet(WalletData::ApplePay(_)) => true,
        PaymentMethodData::Wallet(WalletData::GooglePay(wallet)) => wallet
            .info
            .assurance_details
            .as_ref()
            .is_some_and(|details| details.card_holder_authenticated && details.account_verified),
        _ => false,
    }
}

#[derive(Debug, Clone)]
pub struct DatatransAuthType {
    pub merchant_id: Secret<String>,
    pub password: Secret<String>,
}

impl DatatransAuthType {
    pub fn generate_basic_auth(&self) -> String {
        let credentials = format!("{}:{}", self.merchant_id.peek(), self.password.peek());
        let encoded = STANDARD.encode(credentials);
        format!("Basic {encoded}")
    }
}

impl TryFrom<&ConnectorSpecificConfig> for DatatransAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Datatrans {
                merchant_id,
                password,
                ..
            } => Ok(Self {
                merchant_id: merchant_id.to_owned(),
                password: password.to_owned(),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: Default::default()
                }
            )),
        }
    }
}

// Error response structure - Datatrans API uses nested format
// Format: {"error": {"code": "...", "message": "..."}}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatatransErrorResponse {
    pub error: DatatransErrorDetail,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatatransErrorDetail {
    pub code: String,
    pub message: String,
}

impl DatatransErrorResponse {
    pub fn code(&self) -> String {
        self.error.code.clone()
    }

    pub fn message(&self) -> String {
        self.error.message.clone()
    }

    /// Builds an error from a non-JSON body (e.g. an HTML gateway error page) so the raw page
    /// text is surfaced instead of a deserialization failure. Mirrors HS Direct's HTML fallback
    /// (decoded lossily as UTF-8 rather than pulling in an ISO-8859-10 codec).
    pub fn from_non_json_body(body: &[u8]) -> Self {
        Self {
            error: DatatransErrorDetail {
                code: NO_ERROR_CODE.to_string(),
                message: String::from_utf8_lossy(body).trim().to_string(),
            },
        }
    }
}

impl Default for DatatransErrorResponse {
    fn default() -> Self {
        Self {
            error: DatatransErrorDetail {
                code: DEFAULT_ERROR_CODE.to_string(),
                message: DEFAULT_ERROR_MESSAGE.to_string(),
            },
        }
    }
}

/// The `card` object of a Datatrans transaction request (`/v1/transactions/authorize`).
///
/// Datatrans models `card` as a `oneOf` whose shape *is* the card type, with `type` merely
/// restating it. Encoding that as an enum makes the two shapes this connector sends mutually
/// exclusive by construction — a PAN can never be sent alongside an alias, and neither
/// variant can be built with the fields its shape does not allow. Serialization is internally
/// tagged, so each variant still emits the `type` discriminator Datatrans expects.
#[derive(Debug, Serialize)]
#[serde(tag = "type")]
pub enum DatatransCard<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    /// Raw PAN charge: the full card details are sent on this request.
    #[serde(rename = "PLAIN")]
    Plain(DatatransPlainCard<T>),
    /// Stored-alias charge: the alias created by SetupMandate (or minted for a wallet by
    /// `POST /v1/aliases/tokenize`) is reused in place of a PAN.
    #[serde(rename = "ALIAS")]
    Alias(DatatransAliasCard),
}

/// `card` payload for a raw PAN charge (`type = PLAIN`).
///
/// No `cardOnFile`: a raw-card CIT enrolls the credential through `option.createAlias`, and
/// Datatrans owns the COF state on that path (see `should_create_alias`).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransPlainCard<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    pub number: RawCardNumber<T>,
    pub expiry_month: Secret<String>,
    pub expiry_year: Secret<String>,
    pub cvv: Secret<String>,
    /// The `3D` object driving card 3DS: either merchant-supplied external
    /// authentication artifacts (`Authentication`) or cardholder details that ask
    /// Datatrans to run native 3DS (`Cardholder`). Omitted for non-3DS card payments.
    #[serde(skip_serializing_if = "Option::is_none", rename = "3D")]
    pub three_ds: Option<ThreeDSecureData>,
}

/// `card` payload for a stored-alias charge (`type = ALIAS`).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransAliasCard {
    pub alias: Secret<String>,
    /// Expiry of the aliased card, required by Datatrans when charging an alias minted from
    /// a raw card. A wallet alias from `POST /v1/aliases/tokenize` carries no expiry of its
    /// own, so both fields are omitted there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expiry_month: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expiry_year: Option<Secret<String>>,
    /// The `3D` object driving a native 3DS challenge on the alias. Omitted for non-3DS
    /// charges and for MITs, which charge an already-authenticated alias.
    #[serde(skip_serializing_if = "Option::is_none", rename = "3D")]
    pub three_ds: Option<ThreeDSecureData>,
}

/// Datatrans top-level `customer` object.
///
/// Datatrans (and the issuer, on a card-on-file authorization) ties a shopper's
/// stored-credential transactions together by `customer.id`; the remaining fields are the
/// shopper details Datatrans accepts, sourced from the billing address.
#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DatatransCustomer {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<Email>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub city: Option<Secret<String>>,
    /// 2-letter ISO 3166-1 alpha-2 country code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<common_enums::CountryAlpha2>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zip_code: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone: Option<Secret<String>>,
}

/// The merchant's customer identifier for `customer.id`, taken from the request's explicit
/// `customer_id` and falling back to the id nested in the full customer details.
///
/// Datatrans (and the issuer, on a card-on-file authorization) ties a shopper's
/// stored-credential transactions together by `customer.id`, so dropping it on the
/// enrolling CIT breaks the linkage to the MIT that later charges the alias. The two
/// sources are populated independently by the caller, hence the fallback.
fn resolve_customer_id(
    customer_id: Option<&common_utils::id_type::CustomerId>,
    customer: Option<&CustomerInfo>,
) -> Option<String> {
    customer_id
        .or_else(|| customer.and_then(|customer| customer.customer_id.as_ref()))
        .map(|customer_id| customer_id.get_string_repr().to_string())
}

impl DatatransCustomer {
    /// `email` is the request-level email, falling back to the billing email.
    fn new(
        id: Option<String>,
        email: Option<Email>,
        resource_common_data: &PaymentFlowData,
    ) -> Option<Self> {
        let customer = Self {
            id,
            email: email.or_else(|| resource_common_data.get_optional_billing_email()),
            first_name: resource_common_data.get_optional_billing_first_name(),
            last_name: resource_common_data.get_optional_billing_last_name(),
            city: resource_common_data.get_optional_billing_city(),
            country: resource_common_data.get_optional_billing_country(),
            zip_code: resource_common_data.get_optional_billing_zip(),
            phone: resource_common_data.get_optional_billing_phone_number(),
        };
        let is_empty = customer.id.is_none()
            && customer.email.is_none()
            && customer.first_name.is_none()
            && customer.last_name.is_none()
            && customer.city.is_none()
            && customer.country.is_none()
            && customer.zip_code.is_none()
            && customer.phone.is_none();
        (!is_empty).then_some(customer)
    }
}

/// The `3D` object attached to a Datatrans card in an Authorize request.
#[derive(Debug, Serialize, Clone)]
#[serde(untagged)]
pub enum ThreeDSecureData {
    /// Native 3DS: Datatrans drives the ACS challenge using these cardholder details.
    Cardholder(ThreedsInfo),
    /// Passthrough external 3DS: the merchant already authenticated and forwards
    /// the resulting cavv/eci/xid to Datatrans.
    Authentication(ThreeDSData),
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ThreedsInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    pub cardholder: CardHolder,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser_information: Option<DatatransBrowserInformation>,
}

/// Required EMV 3DS cardholder details accepted by Datatrans native 3DS.
#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CardHolder {
    pub cardholder_name: Secret<String>,
    pub email: Email,
    pub bill_addr_country: Option<String>,
}

/// Browser risk signals accepted under `card.3D.browserInformation`.
#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DatatransBrowserInformation {
    #[serde(rename = "browserIP")]
    pub browser_ip: Option<Secret<String, common_utils::pii::IpAddress>>,
    pub browser_screen_height: Option<u32>,
    pub browser_screen_width: Option<u32>,
    pub browser_language: Option<String>,
    #[serde(rename = "browserTZ")]
    pub browser_tz: Option<i32>,
}

impl From<&BrowserInformation> for DatatransBrowserInformation {
    fn from(browser: &BrowserInformation) -> Self {
        Self {
            browser_ip: browser
                .ip_address
                .map(|ip_address| Secret::new(ip_address.to_string())),
            browser_screen_height: browser.screen_height,
            browser_screen_width: browser.screen_width,
            browser_language: browser.language.clone(),
            browser_tz: browser.time_zone,
        }
    }
}

/// Data available on both Authorize and SetupMandate requests, but not on
/// `PaymentFlowData`, needed to build the native 3DS object.
struct NativeThreeDSInput<'a> {
    cardholder_name: Option<Secret<String>>,
    email: Option<Email>,
    browser_info: Option<&'a BrowserInformation>,
}

/// External (passthrough) 3DS authentication data forwarded to Datatrans.
#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ThreeDSData {
    #[serde(rename = "threeDSTransactionId")]
    pub three_ds_transaction_id: Option<Secret<String>>,
    pub cavv: Secret<String>,
    pub eci: Option<String>,
    pub xid: Option<Secret<String>>,
    #[serde(rename = "threeDSVersion")]
    pub three_ds_version: Option<String>,
    #[serde(rename = "authenticationResponse")]
    pub authentication_response: String,
}

/// Redirect return URLs supplied to Datatrans for the native 3DS challenge (`/v1/transactions`).
#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct RedirectUrls {
    pub success_url: Option<String>,
    pub cancel_url: Option<String>,
    pub error_url: Option<String>,
}

// Authorize request structure based on tech spec
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransPaymentsRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
    Mcp = DatatransMcp,
> {
    #[serde(flatten)]
    pub money: DatatransMoney<Mcp>,
    pub refno: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<DatatransCard<T>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_settle: Option<bool>,
    /// Present only for native 3DS: the cardholder is redirected here after the
    /// ACS challenge. Omitted for passthrough external 3DS and no-3DS payments.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub redirect: Option<RedirectUrls>,
    /// The merchant's customer identifier and email (`customer.id` / `customer.email`).
    /// Datatrans expects these on stored-credential (alias / card-on-file) transactions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub customer: Option<DatatransCustomer>,
    // Don't skip serializing - we want "option": null to appear in JSON
    pub option: Option<DatatransPaymentOptions>,
    #[serde(rename = "PAY", skip_serializing_if = "Option::is_none")]
    pub pay: Option<DatatransGooglePayRequest>,
    #[serde(rename = "APL", skip_serializing_if = "Option::is_none")]
    pub apl: Option<DatatransApplePayRequest>,
}

/// Keeps Datatrans's top-level settlement leg and customer-facing MCP leg together.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransMoney<Mcp> {
    pub currency: Currency,
    /// Omitted for zero-auth alias creation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount: Option<MinorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mcp: Option<Mcp>,
}

/// Datatrans multi-currency processing (MCP) object.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransMcp {
    pub currency: Currency,
    pub amount: MinorUnit,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversion_rate: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transaction_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retrieval_reference_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason_indicator: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransMcpAmount {
    pub currency: Currency,
    pub amount: MinorUnit,
}

/// Builds the flow-specific MCP payload after the common money mapping selects a quote.
pub trait DatatransMcpPayload: Sized {
    fn from_quote(
        quote: &domain_types::connector_types::CurrencyConversionQuote,
        hyperswitch_customer_money: &Money,
    ) -> Result<Self, error_stack::Report<IntegrationError>>;
}

impl DatatransMcpPayload for DatatransMcpAmount {
    fn from_quote(
        _quote: &domain_types::connector_types::CurrencyConversionQuote,
        hyperswitch_customer_money: &Money,
    ) -> Result<Self, error_stack::Report<IntegrationError>> {
        Ok(Self {
            currency: hyperswitch_customer_money.currency(),
            amount: hyperswitch_customer_money.amount(),
        })
    }
}

/// Resolves both legs from one quote: merchant settlement fields at the top level,
/// customer-facing fields in `mcp`. Without MCP, keeps the original payment fields.
impl<Mcp: DatatransMcpPayload> DatatransMoney<Mcp> {
    fn new(
        hyperswitch_customer_money: &Money,
        mcp_request: Option<&CurrencyConversionData>,
    ) -> Result<Self, error_stack::Report<IntegrationError>> {
        match mcp_request
            .and_then(|data| data.quote.as_ref())
            .filter(|quote| quote.currency_conversion_type == Some(CurrencyConversionType::Mcp))
        {
            None => Ok(Self {
                amount: Some(hyperswitch_customer_money.amount()),
                currency: hyperswitch_customer_money.currency(),
                mcp: None,
            }),
            Some(quote) => {
                let settlement = quote.merchant_order_money.as_ref().ok_or_else(|| {
                    error_stack::report!(IntegrationError::MissingRequiredField {
                        field_name: "currency_conversion_data.quote.merchant_order_amount",
                        context: datatrans_context(
                            "Datatrans MCP requires the merchant settlement currency and amount for the transaction",
                        ),
                    })
                })?;
                Ok(Self {
                    amount: Some(settlement.amount()),
                    currency: settlement.currency(),
                    mcp: Some(Mcp::from_quote(quote, hyperswitch_customer_money)?),
                })
            }
        }
    }
}

/// Builds the full `mcp` object for an Authorize request.
///
/// The `mcp` object carries the customer-facing leg — the original payment
/// `amount`/`currency` that the shopper saw at checkout and is charged. The quote only
/// supplies the conversion echo fields (`conversionRate`, `transactionDate`,
/// `retrievalReferenceNumber`) and the merchant's MCP configuration (`provider`,
/// `userId`, `reasonIndicator`); the merchant settlement leg goes on the request's
/// top-level `amount`/`currency` (see [`DatatransMoney::new`]).
impl DatatransMcpPayload for DatatransMcp {
    fn from_quote(
        quote: &domain_types::connector_types::CurrencyConversionQuote,
        hyperswitch_customer_money: &Money,
    ) -> Result<Self, error_stack::Report<IntegrationError>> {
        let conversion_rate = quote
            .exchange_rate
            .as_ref()
            .map(|exchange_rate| {
                exchange_rate
                    .parse::<f64>()
                    .change_context(IntegrationError::InvalidDataFormat {
                        field_name: "currency_conversion_data.quote.exchange_rate",
                        context: datatrans_context(
                            "Datatrans MCP requires the conversion rate as a decimal number",
                        ),
                    })
            })
            .transpose()?;

        let transaction_date = quote
            .quoted_at
            .map(|quoted_at| {
                time::OffsetDateTime::from_unix_timestamp(quoted_at)
                    .change_context(IntegrationError::InvalidDataFormat {
                        field_name: "currency_conversion_data.quote.quoted_at",
                        context: datatrans_context(
                            "Datatrans MCP requires a valid Unix timestamp for the quote time",
                        ),
                    })?
                    .format(&time::format_description::well_known::Rfc3339)
                    .change_context(IntegrationError::InvalidDataFormat {
                        field_name: "currency_conversion_data.quote.quoted_at",
                        context: datatrans_context(
                            "Datatrans MCP requires the quote time as an RFC 3339 timestamp",
                        ),
                    })
            })
            .transpose()?;

        Ok(Self {
            currency: hyperswitch_customer_money.currency(),
            amount: hyperswitch_customer_money.amount(),
            conversion_rate,
            transaction_date,
            retrieval_reference_number: quote.exchange_rate_id.clone(),
            provider: quote.provider.clone(),
            user_id: quote.user_id.clone(),
            reason_indicator: quote.conversion_reason_code.clone(),
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransGooglePayRequest {
    signature: Secret<String>,
    protocol_version: Secret<String>,
    signed_message: Secret<String>,
    intermediate_signing_key: DatatransGooglePayIntermediateSigningKey,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransGooglePayIntermediateSigningKey {
    signed_key: Secret<String>,
    signatures: Vec<Secret<String>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransApplePayRequest {
    data: Secret<String>,
    header: DatatransApplePayHeader,
    signature: Secret<String>,
    version: Secret<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransApplePayHeader {
    public_key_hash: Secret<String>,
    ephemeral_public_key: Secret<String>,
    transaction_id: Secret<String>,
}

/// SetupMandate (zero-auth CIT) request:
/// - `CardRegistration`: raw-card / alias registration reuses the Authorize
///   request shape (`POST /v1/transactions`, no amount, native 3DS + createAlias
///   semantics).
/// - `WalletValidation`: a raw Apple Pay / eligible Google Pay DPAN wallet is
///   validated via `POST /v1/transactions/validate`, which carries only
///   `currency`, `refno` and exactly one of `APL` / `PAY`.
///
/// The untagged serialization keeps either variant as a single flat JSON object,
/// so the connector-service Bridge macro can stay keyed on this type name.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum DatatransSetupMandateRequest<T>
where
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
{
    CardRegistration(Box<DatatransPaymentsRequest<T>>),
    WalletValidation(DatatransWalletValidateRequest),
}

/// `POST /v1/transactions/validate` request for a raw wallet. No amount,
/// `autoSettle`, `option`, `card`, MCP or redirect fields are sent.
#[derive(Debug, Serialize)]
pub struct DatatransWalletValidateRequest {
    pub currency: Currency,
    pub refno: String,
    #[serde(flatten)]
    pub wallet: DatatransWalletValidateData,
}

/// Exactly one of `APL` (encrypted Apple Pay envelope) and `PAY` (encrypted
/// Google Pay envelope), flattened into the validate request object.
#[derive(Debug, Serialize)]
pub enum DatatransWalletValidateData {
    #[serde(rename = "APL")]
    ApplePay(DatatransApplePayRequest),
    #[serde(rename = "PAY")]
    GooglePay(DatatransGooglePayRequest),
}

/// SetupMandate reuses the Authorize response shape; this alias keeps a distinct
/// templating type name per flow without duplicating the struct.
pub type DatatransSetupMandateResponse = DatatransPaymentsResponse;

/// MIT / RepeatPayment reuses the Authorize request and response shapes: the stored alias
/// is charged via the same `/v1/transactions/authorize` endpoint. These aliases give the
/// Bridge macro distinct per-flow templating type names without duplicating the structs.
/// Repeat payments use the full MCP object, exactly like Authorize: Datatrans validates
/// `mcp.userId` on every `/v1/transactions/authorize` call, so the slim amount/currency-only
/// shape used by capture and refund is rejected here.
pub type DatatransRepeatPaymentRequest<T> = DatatransPaymentsRequest<T>;
pub type DatatransRepeatPaymentResponse = DatatransPaymentsResponse;

// Payment options for Datatrans API
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransPaymentOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub create_alias: Option<bool>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::DatatransRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for DatatransPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::DatatransRouterData<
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
        // Native 3DS = merchant asks Datatrans to run the challenge (auth_type is ThreeDs and no
        // external authentication artifacts were supplied). This is the only case that needs the
        // redirect return URLs; passthrough external 3DS and no-3DS payments do not redirect.
        let is_native_three_ds = router_data.resource_common_data.is_three_ds()
            && router_data.request.authentication_data.is_none();
        // CIT ("purchase + save card"): a customer-initiated Authorize that also registers a
        // reusable Datatrans alias for later MIT/RepeatPayment. Mirrors the HS Direct Authorize
        // path, which sets `createAlias` and redirect URLs for `is_mandate_payment()`.
        let is_mandate_payment = router_data.request.is_mandate_payment();

        // Extract card data or token
        let (card, redirect, pay, apl) = match &router_data.request.payment_method_data {
            PaymentMethodData::Card(card_data) => {
                // Direct card flow - use raw card details
                let card = DatatransCard::Plain(DatatransPlainCard {
                    number: card_data.card_number.clone(),
                    expiry_month: card_data.card_exp_month.clone(),
                    expiry_year: card_data.get_card_expiry_year_2_digit()?,
                    cvv: card_data.card_cvc.clone(),
                    three_ds: build_three_ds_data(
                        router_data.request.authentication_data.as_ref(),
                        &router_data.resource_common_data,
                        NativeThreeDSInput {
                            cardholder_name: card_data.card_holder_name.clone(),
                            email: router_data.request.email.clone(),
                            browser_info: router_data.request.browser_info.as_ref(),
                        },
                        false,
                    )?,
                });
                // Return URLs are required for a native-3DS challenge OR a CIT alias
                // registration (which Datatrans runs through the redirect-capable endpoint).
                let redirect = (is_native_three_ds || is_mandate_payment).then(|| RedirectUrls {
                    success_url: router_data.request.router_return_url.clone(),
                    cancel_url: router_data.request.router_return_url.clone(),
                    error_url: router_data.request.router_return_url.clone(),
                });
                (Some(card), redirect, None, None)
            }
            // Google Pay alias charge: the PaymentMethodToken flow tokenized the Google
            // Pay payload via POST /v1/aliases/tokenize, and this token carries the
            // resulting alias. The alias is charged as an `ALIAS` card — the Datatrans
            // path that supports a native 3DS challenge for Google Pay.
            PaymentMethodData::PaymentMethodToken(token_data) => {
                let token = token_data.token.clone();

                let card = DatatransCard::Alias(DatatransAliasCard {
                    alias: token,
                    // A tokenize-sourced alias carries no expiry of its own.
                    expiry_month: None,
                    expiry_year: None,
                    three_ds: build_three_ds_data(
                        router_data.request.authentication_data.as_ref(),
                        &router_data.resource_common_data,
                        NativeThreeDSInput {
                            cardholder_name: router_data
                                .resource_common_data
                                .get_optional_billing_full_name(),
                            email: router_data.request.email.clone(),
                            browser_info: router_data.request.browser_info.as_ref(),
                        },
                        false,
                    )?,
                });
                // Native 3DS on the alias follows the same redirect contract as a
                // raw-card 3DS charge (the alias itself carries no expiry/CVV, so the
                // CIT-mandate `createAlias` branch is not applicable here).
                let redirect = is_native_three_ds.then(|| RedirectUrls {
                    success_url: router_data.request.router_return_url.clone(),
                    cancel_url: router_data.request.router_return_url.clone(),
                    error_url: router_data.request.router_return_url.clone(),
                });
                (Some(card), redirect, None, None)
            }
            PaymentMethodData::Wallet(wallet_data) => match wallet_data {
                // Raw encrypted Google Pay wallet submitted directly under `PAY`.
                // A raw wallet only reaches this builder when no upstream entry
                // point aliased it; the guard enforces the direct-route eligibility
                // instead of silently direct-charging an unclassified token.
                WalletData::GooglePay(wallet) => {
                    DatatransGooglePayRoute::ensure_datatrans_direct_google_pay_is_allowed(wallet)?;
                    (None, None, Some(parse_datatrans_google_pay(wallet)?), None)
                }
                WalletData::ApplePay(wallet) => {
                    (None, None, None, Some(parse_datatrans_apple_pay(wallet)?))
                }
                WalletData::AliPayQr(_)
                | WalletData::AliPayRedirect(_)
                | WalletData::AliPayHkRedirect(_)
            | WalletData::AliPayHkQr(_)
                | WalletData::BluecodeRedirect {}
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
                | WalletData::SatispayIntent(_)
                | WalletData::SatispayQr(_)
                | WalletData::Wero(_)
                | WalletData::LazyPayRedirect(_)
                | WalletData::Masterpass {}
                | WalletData::PhonePeRedirect(_)
                | WalletData::BillDeskRedirect(_)
                | WalletData::CashfreeRedirect(_)
                | WalletData::PayURedirect(_)
                | WalletData::EaseBuzzRedirect(_)
                | WalletData::QwikcilverWalletDirect(_)
                | WalletData::Skrill(_)
                | WalletData::Neteller(_)
                | WalletData::PaypayRedirect(_)
                | WalletData::NaverpayRedirect(_)
                | WalletData::TruemoneyWalletRedirect(_) | WalletData::TruemoneyWalletQr(_)
                | WalletData::RabbitLinePayRedirect(_) | WalletData::RabbitLinePayQr(_)
                | WalletData::PaymayaRedirect(_)
                | WalletData::AliPayPlusRedirect {}
                | WalletData::BoostRedirect {}
                | WalletData::PayhereRedirect {} => Err(IntegrationError::NotImplemented(
                    domain_types::utils::get_unimplemented_payment_method_error_message(
                        "Datatrans",
                    ),
                    datatrans_context("Datatrans Authorize supports Google Pay and Apple Pay only"),
                ))?,
            }
            _ => Err(IntegrationError::NotImplemented(
                UNSUPPORTED_PAYMENT_METHOD_ERROR.to_string(),
                datatrans_context(
                    "Datatrans Authorize supports raw card, Secure Fields token, Google Pay and Apple Pay payment methods only",
                ),
            ))?,
        };

        // auto_settle mirrors is_auto_capture(): Automatic/SequentialAutomatic/None -> true,
        // Manual/ManualMultiple/Scheduled -> false. (SequentialAutomatic previously fell through
        // to None and let the connector default it — now correctly maps to true.)
        let auto_settle = Some(router_data.request.is_auto_capture());

        let money = DatatransMoney::new(
            &router_data.request.money,
            router_data.request.currency_conversion_data.as_ref(),
        )?;

        Ok(Self {
            money,
            refno: router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            card,
            auto_settle,
            redirect,
            customer: DatatransCustomer::new(
                resolve_customer_id(
                    router_data.request.customer_id.as_ref(),
                    router_data.request.customer.as_ref(),
                ),
                router_data.request.email.clone(),
                &router_data.resource_common_data,
            ),
            // CIT mandate registration asks Datatrans to persist a reusable alias
            // (surfaced later via PSync as `connector_mandate_id`); non-mandate Authorize
            // sends `option: null`.
            option: should_create_alias(
                &router_data.request.payment_method_data,
                is_mandate_payment,
            )
            .then_some(DatatransPaymentOptions {
                create_alias: Some(true),
            }),
            pay,
            apl,
        })
    }
}

/// Decides whether a `DatatransPaymentsRequest` should ask Datatrans to persist a
/// reusable alias (`option.createAlias = true`). Reused by every flow that builds
/// this request type (Authorize / SetupMandate).
///
/// Required iff both:
/// - the merchant declared mandate intent (`customer_acceptance` +
///   `setup_future_usage = off_session`, i.e. `is_mandate_payment()`), and
/// - the charged instrument is not itself already a Datatrans alias, i.e. a raw
///   card (`PLAIN`) charge. Wallet payload (`PAY` / `APL`) charges never set
///   `createAlias` — unchanged from the pre-refactor `is_card()` gating.
///
/// Never required for an `ALIAS` card charge or registration (Secure Fields token /
/// Google Pay `/v1/aliases/tokenize` alias): the alias was already created up front,
/// so `createAlias` is omitted there. MIT charges (`RepeatPayment`) reuse an existing
/// alias and likewise never set it.
fn should_create_alias<T: PaymentMethodDataTypes>(
    payment_method_data: &PaymentMethodData<T>,
    is_mandate_payment: bool,
) -> bool {
    is_mandate_payment && matches!(payment_method_data, PaymentMethodData::Card(_))
}

/// Builds the optional `3D` object for a card request (Authorize / SetupMandate).
/// - external/passthrough 3DS (merchant supplied `authentication_data`) -> `Authentication`
/// - Datatrans-native 3DS (`auth_type == ThreeDs` with no external data, or a flow that
///   always drives a native challenge such as SetupMandate zero-auth alias registration,
///   signaled via `native_challenge`) -> `Cardholder`
/// - no 3DS -> `None`
fn build_three_ds_data(
    authentication_data: Option<&AuthenticationData>,
    resource_common_data: &PaymentFlowData,
    native_input: NativeThreeDSInput<'_>,
    native_challenge: bool,
) -> Result<Option<ThreeDSecureData>, error_stack::Report<IntegrationError>> {
    if let Some(auth_data) = authentication_data {
        let cavv = auth_data.cavv.clone().ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "authentication_data.cavv",
                context: datatrans_context(
                    "Datatrans passthrough external 3DS requires the cavv authentication value"
                ),
            })
        })?;
        Ok(Some(ThreeDSecureData::Authentication(ThreeDSData {
            three_ds_transaction_id: auth_data
                .threeds_server_transaction_id
                .clone()
                .map(Secret::new),
            cavv,
            eci: auth_data.eci.clone(),
            xid: auth_data.ds_trans_id.clone().map(Secret::new),
            three_ds_version: auth_data.message_version.as_ref().map(|v| v.to_string()),
            authentication_response: THREE_DS_AUTHENTICATION_RESPONSE_Y.to_string(),
        })))
    } else if native_challenge || resource_common_data.is_three_ds() {
        let cardholder_name = native_input
            .cardholder_name
            .or_else(|| resource_common_data.get_optional_billing_full_name())
            .ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingRequiredField {
                    field_name: "card.card_holder_name or payment_method_data.billing.address.first_name",
                    context: datatrans_context(
                        "Datatrans native 3DS requires the cardholder name; provide it on the card or billing address",
                    ),
                })
            })?;
        let email = native_input
            .email
            .or_else(|| resource_common_data.get_optional_billing_email())
            .ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingRequiredField {
                    field_name: "email or payment_method_data.billing.email",
                    context: datatrans_context(
                        "Datatrans native 3DS requires the cardholder email",
                    ),
                })
            })?;

        Ok(Some(ThreeDSecureData::Cardholder(ThreedsInfo {
            device_id: native_input
                .browser_info
                .and_then(|browser| browser.device_model.clone()),
            cardholder: CardHolder {
                cardholder_name,
                email,
                bill_addr_country: resource_common_data.get_optional_billing_country().map(
                    |country| format!("{:03}", common_enums::CountryAlpha2::to_numeric(country)),
                ),
            },
            browser_information: native_input
                .browser_info
                .map(DatatransBrowserInformation::from),
        })))
    } else {
        Ok(None)
    }
}

// Response card structure from tech spec
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransCardResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub masked: Option<String>,
    /// Stored card token created when `option.createAlias=true` (SetupMandate/CIT).
    /// Surfaced from PSync as the `connector_mandate_id` that MIT/RepeatPayment reuses.
    /// Masked in logs; the domain `connector_mandate_id` boundary requires the plain value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alias: Option<Secret<String>>,
    /// Card-on-File details returned by Datatrans.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_on_file: Option<DatatransCardOnFileResponse>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransCardOnFileResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Secret<String>>,
}

// Authorize response — Datatrans returns either a settled/authorized transaction or,
// for native 3DS, a 3DS-enrolled response carrying the redirect transactionId.
// Variant order matters for `#[serde(untagged)]`: `ThreeDSResponse` requires the `3D`
// object and is tried first, so a plain transaction response (no `3D`) falls through
// to `TransactionResponse`. Connector errors (non-2xx) are handled by `build_error_response`.
#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum DatatransPaymentsResponse {
    ThreeDSResponse(Datatrans3DSResponse),
    TransactionResponse(DatatransSuccessResponse),
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransSuccessResponse {
    pub transaction_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acquirer_authorization_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<DatatransCardResponse>,
}

/// Native 3DS enrollment response. The `3D` object's presence discriminates this
/// variant from a plain transaction response; the cardholder must be redirected to
/// the Datatrans challenge page identified by `transaction_id`.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Datatrans3DSResponse {
    pub transaction_id: String,
    #[serde(rename = "3D")]
    pub three_ds: ThreeDSEnrolled,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreeDSEnrolled {
    /// Whether the card is enrolled in 3DS; drives untagged variant discrimination
    /// (a plain transaction response has no `3D`/`enrolled` field).
    pub enrolled: bool,
}

/// Derives the attempt status for a Datatrans Authorize response.
/// Native 3DS responses need a cardholder challenge -> `AuthenticationPending`;
/// a completed transaction is `Charged` when auto-captured, else `Authorized`.
fn get_authorize_status(
    response: &DatatransPaymentsResponse,
    is_auto_capture: bool,
) -> AttemptStatus {
    match response {
        DatatransPaymentsResponse::ThreeDSResponse(_) => AttemptStatus::AuthenticationPending,
        DatatransPaymentsResponse::TransactionResponse(_) => {
            if is_auto_capture {
                AttemptStatus::Charged
            } else {
                AttemptStatus::Authorized
            }
        }
    }
}

/// Resolves the connector `MandateReference` for an Authorize/SetupMandate response.
///
/// The reusable Datatrans alias (the `connector_mandate_id` that MIT/RepeatPayment
/// later charges) comes from whichever is available, in order:
/// - the response echo (`card.alias`) — returned once the alias exists (a completed
///   `createAlias` CIT, or an echo of the charged alias), or
/// - the request's `payment_method_token`: a tokenize-sourced alias
///   (`POST /v1/aliases/tokenize`, e.g. Google Pay) is created upstream of the
///   Authorize / SetupMandate call, so the sent token is itself the mandate
///   reference. This is the only source on a 3DS-enrolled response, which carries no
///   `card` object.
///
/// The token fallback is NOT gated on mandate intent. Datatrans echoes `card.alias` only
/// on a `card_check` sync / createAlias response — never on a settled `payment` or on a
/// 3DS-enrolled response — so gating the fallback left the wallet-alias flow with no
/// connector mandate id at all, and the MIT then charged a locally generated identifier
/// (`"alias": "OcaHDvEgpPf08pnl9T"`) instead of the real alias. A tokenize-sourced alias is
/// a genuinely reusable credential that we know we just charged, so it is always the
/// correct value to surface; whether a mandate is stored from it stays the caller's call.
fn connector_mandate_reference<T: PaymentMethodDataTypes>(
    response_card: Option<&DatatransCardResponse>,
    payment_method_data: &PaymentMethodData<T>,
) -> Option<Box<MandateReference>> {
    response_card
        .and_then(|card| card.alias.as_ref())
        .map(|alias| alias.peek().clone())
        .or_else(|| match payment_method_data {
            PaymentMethodData::PaymentMethodToken(token_data) => {
                Some(token_data.token.peek().clone())
            }
            _ => None,
        })
        .map(|alias| {
            Box::new(MandateReference {
                connector_mandate_id: Some(alias),
                payment_method_id: None,
                connector_mandate_request_reference_id: None,
                mandate_metadata: None,
            })
        })
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<DatatransPaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<DatatransPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let is_auto_capture = item.router_data.request.is_auto_capture();
        let status = get_authorize_status(&item.response, is_auto_capture);

        let payments_response_data = match &item.response {
            DatatransPaymentsResponse::TransactionResponse(response) => {
                let mandate_reference = connector_mandate_reference(
                    response.card.as_ref(),
                    &item.router_data.request.payment_method_data,
                );

                // Non-3DS / passthrough external 3DS: no redirect. For raw-card mandate
                // CITs (createAlias), the alias may only be surfaced later via PSync,
                // not on this response.
                PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(
                        response.transaction_id.clone(),
                    ),
                    redirection_data: None,
                    mandate_reference,
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: response.acquirer_authorization_code.clone(),
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: None,
                }
            }
            DatatransPaymentsResponse::ThreeDSResponse(response) => {
                // Native 3DS: redirect the cardholder to the Datatrans challenge page.
                // The enrolled response carries no `card` object, but a tokenize-sourced
                // alias mandate survives the challenge: the alias already exists (created
                // by `/v1/aliases/tokenize`), so surface the mandate reference now rather
                // than relying on PSync to echo `card.alias` (Datatrans only echoes it on
                // `card_check`/createAlias syncs, not on a settled `payment`).
                let mandate_reference = connector_mandate_reference(
                    None,
                    &item.router_data.request.payment_method_data,
                );
                // Host is derived from the connector's configured API base_url so the
                // sandbox challenge stays on the sandbox host (see
                // `datatrans_redirection_host`).
                let redirection_host = datatrans_redirection_host(
                    &item
                        .router_data
                        .resource_common_data
                        .connectors
                        .datatrans
                        .base_url,
                );
                let redirection_data = RedirectForm::Form {
                    endpoint: format!("{}/v1/start/{}", redirection_host, response.transaction_id),
                    method: Method::Get,
                    form_fields: HashMap::new(),
                };
                PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(
                        response.transaction_id.clone(),
                    ),
                    redirection_data: Some(Box::new(redirection_data)),
                    mandate_reference,
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: None,
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: None,
                }
            }
        };

        Ok(Self {
            response: Ok(payments_response_data),
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

// ===== SETUP MANDATE (ZERO-AUTH CIT) FLOW =====

/// Raw-card / tokenized-alias SetupMandate registration: preserves the existing
/// `/v1/transactions` request shape (no amount, cardholder 3DS object, redirect
/// URLs and `option.createAlias` for raw cards).
fn build_card_registration<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    item: &super::DatatransRouterData<
        RouterDataV2<
            SetupMandate,
            PaymentFlowData,
            SetupMandateRequestData<T>,
            PaymentsResponseData,
        >,
        T,
    >,
) -> Result<DatatransPaymentsRequest<T>, error_stack::Report<IntegrationError>> {
    let router_data = &item.router_data;

    // Zero-auth alias registration always runs Datatrans-native 3DS (`native_challenge:
    // true`): send the cardholder details so Datatrans can drive the ACS challenge.
    // Shared by the raw-card (`PLAIN`) and the Google Pay alias (`ALIAS`) registration,
    // since SetupMandate never carries passthrough external authentication artifacts.
    // The call sits inside the match arms so an unsupported payment method still
    // reports `NotImplemented` rather than a missing-billing-field error.
    let card = match &router_data.request.payment_method_data {
            // The raw-card registration enrolls via `option.createAlias`; Datatrans owns
            // the COF state for that path (see `should_create_alias`).
            PaymentMethodData::Card(card_data) => DatatransCard::Plain(DatatransPlainCard {
                number: card_data.card_number.clone(),
                expiry_month: card_data.card_exp_month.clone(),
                expiry_year: card_data.get_card_expiry_year_2_digit()?,
                cvv: card_data.card_cvc.clone(),
                // zero auth always runs native 3DS, so Datatrans can drive the ACS challenge with the cardholder details
                three_ds: build_three_ds_data(
                    None,
                    &router_data.resource_common_data,
                    NativeThreeDSInput {
                        cardholder_name: card_data.card_holder_name.clone(),
                        email: router_data.request.email.clone(),
                        browser_info: router_data.request.browser_info.as_ref(),
                    },
                    true,
                )?,
            }),
            // Google Pay zero-auth registration: the PaymentMethodToken flow already
            // tokenized the Google Pay payload into a Datatrans alias
            // (`POST /v1/aliases/tokenize`), and this token carries it. The alias is
            // registered as an `ALIAS` card — the Datatrans path that supports a native
            // 3DS challenge for Google Pay — and is itself the reusable mandate
            // reference, so no `createAlias` is requested (see `should_create_alias`).
            PaymentMethodData::PaymentMethodToken(token_data) => {
                DatatransCard::Alias(DatatransAliasCard {
                    alias: token_data.token.clone(),
                    // A tokenize-sourced alias carries no expiry of its own.
                    expiry_month: None,
                    expiry_year: None,
                    three_ds: build_three_ds_data(
                        None,
                        &router_data.resource_common_data,
                        NativeThreeDSInput {
                            cardholder_name: router_data
                                .resource_common_data
                                .get_optional_billing_full_name(),
                            email: router_data.request.email.clone(),
                            browser_info: router_data.request.browser_info.as_ref(),
                        },
                        true,
                    )?,
                })
            }
            PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::Wallet(_)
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
            | PaymentMethodData::OpenBanking(_)
            | PaymentMethodData::NetworkToken(_)
            | PaymentMethodData::CardWithNoCvc(_)
            | PaymentMethodData::MobilePayment(_)
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
            | PaymentMethodData::WalletProxy(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_) => {
                Err(IntegrationError::NotImplemented(
                    UNSUPPORTED_PAYMENT_METHOD_ERROR.to_string(),
                    datatrans_context(
                        "Datatrans SetupMandate (zero-auth alias registration) supports raw card and Google Pay (tokenized alias) payment methods only",
                    ),
                ))?
            }
        };

    Ok(DatatransPaymentsRequest {
        money: DatatransMoney {
            currency: router_data.request.currency,
            amount: None,
            mcp: None,
        },
        refno: router_data
            .resource_common_data
            .connector_request_reference_id
            .clone(),
        card: Some(card),
        customer: DatatransCustomer::new(
            resolve_customer_id(
                router_data.request.customer_id.as_ref(),
                router_data.request.customer.as_ref(),
            ),
            router_data.request.email.clone(),
            &router_data.resource_common_data,
        ),
        // Zero-auth alias creation cannot be manually captured.
        auto_settle: Some(true),
        redirect: Some(RedirectUrls {
            success_url: router_data.request.router_return_url.clone(),
            cancel_url: router_data.request.router_return_url.clone(),
            error_url: router_data.request.router_return_url.clone(),
        }),
        // Ask Datatrans to persist a reusable alias for later MIT/RepeatPayment.
        // SetupMandate is by construction the zero-auth mandate-registration
        // CIT, so the mandate intent holds trivially true here; the Google Pay
        // alias registration still opts out (its alias already exists).
        option: should_create_alias(&router_data.request.payment_method_data, true).then_some(
            DatatransPaymentOptions {
                create_alias: Some(true),
            },
        ),
        pay: None,
        apl: None,
    })
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::DatatransRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for DatatransSetupMandateRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::DatatransRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        // Wallet-specific SetupMandate: validate the raw wallet to obtain a reusable
        // Datatrans alias (`card.alias` on the response) instead of registering an
        // alias through the redirect-capable `/v1/transactions` endpoint. Card and
        // already-tokenized (alias) instruments keep the old registration shape.
        let router_data = &item.router_data;
        let wallet = match &router_data.request.payment_method_data {
            PaymentMethodData::Wallet(WalletData::ApplePay(wallet)) => Some(
                DatatransWalletValidateData::ApplePay(parse_datatrans_apple_pay(wallet)?),
            ),
            // Only an assurance-complete raw Google Pay wallet qualifies for direct
            // validation (`uses_wallet_validate`); anything else must have been
            // tokenized upstream and is rejected by the direct-route guard.
            PaymentMethodData::Wallet(WalletData::GooglePay(wallet))
                if uses_wallet_validate(&router_data.request.payment_method_data) =>
            {
                DatatransGooglePayRoute::ensure_datatrans_direct_google_pay_is_allowed(wallet)?;
                Some(DatatransWalletValidateData::GooglePay(
                    parse_datatrans_google_pay(wallet)?,
                ))
            }
            _ => None,
        };

        Ok(match wallet {
            None => Self::CardRegistration(Box::new(build_card_registration(&item)?)),
            Some(wallet) => Self::WalletValidation(DatatransWalletValidateRequest {
                currency: router_data.request.currency,
                refno: router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
                wallet,
            }),
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<DatatransPaymentsResponse, Self>>
    for RouterDataV2<
        SetupMandate,
        PaymentFlowData,
        SetupMandateRequestData<T>,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<DatatransPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // Zero-auth alias creation cannot be manually captured, so status is derived
        // with auto-capture semantics (`Charged` on a completed transaction). A
        // successful wallet validation is therefore also `Charged`.
        let status = get_authorize_status(&item.response, true);

        let payment_method = &item.router_data.request.payment_method_data;
        // Raw wallet (`APL` / `PAY`) validation: the response is a completed
        // zero-auth check that must return the reusable Datatrans alias directly
        // (there is no tokenize-sourced alias to fall back to).
        let wallet_validate = uses_wallet_validate(payment_method);

        let payments_response_data = match &item.response {
            DatatransPaymentsResponse::TransactionResponse(response) => {
                // Surface the alias immediately when Datatrans echoes `card.alias` on the
                // zero-auth response; otherwise it is recovered later via PSync
                // (`card.alias`). A Google Pay registration needs no echo at all: its
                // alias was minted up front by `/v1/aliases/tokenize`, so the request
                // token itself is the mandate reference. SetupMandate is the
                // mandate-registration CIT by construction, hence `is_mandate_payment`
                // is passed as `true`.
                // A wallet validation, however, must never succeed without a reusable
                // reference: its mandate would otherwise be unusable for later MITs.
                if wallet_validate
                    && response
                        .card
                        .as_ref()
                        .and_then(|card| card.alias.as_ref())
                        .is_none_or(|alias| alias.peek().trim().is_empty())
                {
                    return Err(error_stack::report!(ConnectorError::UnexpectedResponseError {
                        context: ResponseTransformationErrorContext {
                            http_status_code: Some(item.http_code),
                            additional_context: Some(
                                "Datatrans wallet validation requires a reusable alias in card.alias"
                                    .to_string(),
                            ),
                        },
                    }));
                }
                let mandate_reference =
                    connector_mandate_reference(response.card.as_ref(), payment_method);
                PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(
                        response.transaction_id.clone(),
                    ),
                    redirection_data: None,
                    mandate_reference,
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: response.acquirer_authorization_code.clone(),
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: None,
                }
            }
            DatatransPaymentsResponse::ThreeDSResponse(response) => {
                // A raw-wallet validation (`/v1/transactions/validate`) is a completed
                // zero-auth check; an enrolled 3DS challenge response there is
                // unexpected and must not be treated as a successful mandate setup.
                if wallet_validate {
                    return Err(error_stack::report!(ConnectorError::UnexpectedResponseError {
                        context: ResponseTransformationErrorContext {
                            http_status_code: Some(item.http_code),
                            additional_context: Some(
                                "Datatrans wallet validation must not return a native 3DS challenge response"
                                    .to_string(),
                            ),
                        },
                    }));
                }
                // A raw-card registration has no alias yet — a zero-auth `createAlias`
                // only materializes once the transaction completes after the challenge,
                // so the alias is recovered later via PSync (`card.alias`). A Google Pay
                // registration is different: the enrolled response carries no `card`
                // object, but its alias already exists (minted by
                // `/v1/aliases/tokenize`), so surface it now rather than relying on a
                // PSync echo — mirroring the Authorize GPay-alias path.
                let mandate_reference = connector_mandate_reference(
                    None,
                    &item.router_data.request.payment_method_data,
                );
                // Native 3DS: redirect the cardholder to the Datatrans challenge page.
                // Host is derived from the connector's configured API base_url (not
                // `test_mode`, which HS omits from the SetupRecurring request) so the
                // sandbox challenge stays on the sandbox host.
                let redirection_host = datatrans_redirection_host(
                    &item
                        .router_data
                        .resource_common_data
                        .connectors
                        .datatrans
                        .base_url,
                );
                let redirection_data = RedirectForm::Form {
                    endpoint: format!("{}/v1/start/{}", redirection_host, response.transaction_id),
                    method: Method::Get,
                    form_fields: HashMap::new(),
                };
                PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(
                        response.transaction_id.clone(),
                    ),
                    redirection_data: Some(Box::new(redirection_data)),
                    mandate_reference,
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: None,
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: None,
                }
            }
        };

        Ok(Self {
            response: Ok(payments_response_data),
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

// ===== REPEAT PAYMENT (MIT) FLOW =====

/// Datatrans expects a 2-digit `expiryYear`. The stored-card `card_exp_year` supplied in the
/// MIT request's additional card data may arrive as `YY` or `YYYY`; take the last two digits.
/// Vault template tokens (`{{...}}`) pass through unchanged for injector substitution.
fn additional_card_expiry_year_2_digit(
    additional_card: &AdditionalCardInfo,
) -> Result<Secret<String>, error_stack::Report<IntegrationError>> {
    let year = additional_card.card_exp_year.clone().ok_or_else(|| {
        error_stack::report!(IntegrationError::MissingRequiredField {
            field_name: "additional_payment_data.card.card_exp_year",
            context: datatrans_context(
                "Datatrans MIT requires the stored card expiry year for the alias charge",
            ),
        })
    })?;
    let year_value = year.peek();
    let two_digit = if year_value.contains("{{") {
        year_value.to_string()
    } else {
        year_value
            .get(year_value.len().saturating_sub(2)..)
            .ok_or_else(|| {
                error_stack::report!(IntegrationError::InvalidDataFormat {
                    field_name: "additional_payment_data.card.card_exp_year",
                    context: datatrans_context("Expected expiry year format: YY or YYYY"),
                })
            })?
            .to_string()
    };
    Ok(Secret::new(two_digit))
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::DatatransRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for DatatransRepeatPaymentRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::DatatransRouterData<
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

        // MIT reuses the Datatrans alias persisted by SetupMandate (createAlias=true), surfaced
        // to HS as the `connector_mandate_id`. Only the connector-stored alias path is chargeable
        // here; network-transaction-id / network-token MIT is not supported by this connector.
        let alias = match &router_data.request.mandate_reference {
            MandateReferenceId::ConnectorMandateId(connector_mandate_id) => connector_mandate_id
                .get_connector_mandate_id()
                .ok_or_else(|| {
                    error_stack::report!(IntegrationError::MissingRequiredField {
                        field_name: "mandate_reference.connector_mandate_id",
                        context: datatrans_context(
                            "Datatrans MIT requires the stored alias/connector_mandate_id created by SetupMandate",
                        ),
                    })
                })?,
            MandateReferenceId::NetworkMandateId(_)
            | MandateReferenceId::NetworkTokenWithNTI(_) => {
                // Datatrans MIT can only charge a connector-stored alias; scheme-level
                // network-transaction-id / network-token mandates are not a Datatrans
                // capability (NotSupported, not merely not-yet-built).
                Err(IntegrationError::NotSupported {
                    message: UNSUPPORTED_MANDATE_REFERENCE_ERROR.to_string(),
                    connector: "datatrans",
                    context: datatrans_context(
                        "Datatrans MIT charges the stored connector alias only; network-transaction-id / network-token mandates are unsupported",
                    ),
                })?
            }
        };

        // Card expiry for the alias charge comes from the stored card's additional data
        // (there is no PAN in a MIT request). MIT requests may carry
        // `PaymentMethodData::MandatePayment`, so use the retained payment_method_type to
        // identify Google Pay wallet aliases.
        let (expiry_month, expiry_year) = match router_data.request.payment_method_type {
            Some(common_enums::PaymentMethodType::GooglePay)
            | Some(common_enums::PaymentMethodType::ApplePay) => (None, None),
            _ => {
                let additional_card = match &router_data.request.additional_payment_data {
                    Some(AdditionalPaymentData::Card(card)) => card,
                    Some(AdditionalPaymentData::Wallet(_)) | None => {
                        Err(error_stack::report!(
                            IntegrationError::MissingRequiredField {
                                field_name: "additional_payment_data.card",
                                context: datatrans_context(
                                    "Datatrans MIT requires the stored card details (additional_payment_data.card) for the alias charge",
                                ),
                            }
                        ))?
                    }
                };

                let expiry_month = additional_card.card_exp_month.clone().ok_or_else(|| {
                    error_stack::report!(IntegrationError::MissingRequiredField {
                        field_name: "additional_payment_data.card.card_exp_month",
                        context: datatrans_context(
                            "Datatrans MIT requires the stored card expiry month for the alias charge",
                        ),
                    })
                })?;
                let expiry_year = additional_card_expiry_year_2_digit(additional_card)?;
                (Some(expiry_month), Some(expiry_year))
            }
        };
        let card = DatatransCard::Alias(DatatransAliasCard {
            alias: Secret::new(alias),
            expiry_month,
            expiry_year,
            // MIT charges an already-3DS-authenticated alias; no cardholder challenge / redirect.
            three_ds: None,
        });

        let money = DatatransMoney::new(
            &router_data.request.money,
            router_data.request.currency_conversion_data.as_ref(),
        )?;

        Ok(Self {
            money,
            refno: router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            card: Some(card),
            customer: DatatransCustomer::new(
                resolve_customer_id(None, router_data.request.customer.as_ref()),
                router_data.request.email.clone(),
                &router_data.resource_common_data,
            ),
            // auto_settle mirrors is_auto_capture(): Automatic/SequentialAutomatic/None -> true,
            // Manual/ManualMultiple/Scheduled -> false.
            auto_settle: Some(router_data.request.is_auto_capture()),
            // MIT never redirects and never re-creates an alias: the charged instrument is
            // the stored alias itself, so `should_create_alias` trivially holds false here.
            redirect: None,
            option: None,
            pay: None,
            apl: None,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<DatatransPaymentsResponse, Self>>
    for RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<DatatransPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let is_auto_capture = item.router_data.request.is_auto_capture();
        let status = get_authorize_status(&item.response, is_auto_capture);

        let payments_response_data = match &item.response {
            DatatransPaymentsResponse::TransactionResponse(response) => {
                // Charged (auto-capture) or Authorized: the alias charge settles immediately;
                // no redirect, and the mandate_reference is not re-surfaced on a MIT charge.
                PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(
                        response.transaction_id.clone(),
                    ),
                    redirection_data: None,
                    mandate_reference: None,
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: response.acquirer_authorization_code.clone(),
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: None,
                }
            }
            DatatransPaymentsResponse::ThreeDSResponse(response) => {
                // Not expected for MIT (the alias is already 3DS-authenticated), but the untagged
                // response can technically carry it; surface the challenge redirect defensively
                // rather than treating it as a settled transaction.
                let redirection_host = datatrans_redirection_host(
                    &item
                        .router_data
                        .resource_common_data
                        .connectors
                        .datatrans
                        .base_url,
                );
                let redirection_data = RedirectForm::Form {
                    endpoint: format!("{}/v1/start/{}", redirection_host, response.transaction_id),
                    method: Method::Get,
                    form_fields: HashMap::new(),
                };
                PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(
                        response.transaction_id.clone(),
                    ),
                    redirection_data: Some(Box::new(redirection_data)),
                    mandate_reference: None,
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: None,
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: None,
                }
            }
        };

        Ok(Self {
            response: Ok(payments_response_data),
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

// ===== PSYNC FLOW STRUCTURES =====

// PSync Request - Empty for GET-based endpoint
#[derive(Debug, Serialize)]
pub struct DatatransSyncRequest;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::DatatransRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for DatatransSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        _item: super::DatatransRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        // Empty request body for GET-based sync endpoint
        Ok(Self)
    }
}

// Payment Status Enumeration from Datatrans API.
// Datatrans emits snake_case statuses (e.g. `challenge_ongoing`).
#[derive(Debug, Deserialize, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DatatransPaymentStatus {
    Initialized,
    Authenticated,
    Authorized,
    Settled,
    Transmitted,
    Canceled,
    Failed,
    /// 3DS challenge is in progress — the cardholder has not finished the ACS challenge.
    ChallengeOngoing,
    /// 3DS challenge is required before the transaction can proceed.
    ChallengeRequired,
}

/// Datatrans transaction `type` reported on a sync response. Datatrans emits
/// snake_case values. The type is required to interpret `status` correctly, because
/// the same status means different things across transaction kinds (see
/// [`sync_attempt_status`]).
#[derive(Debug, Deserialize, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DatatransTransactionType {
    /// Standard Authorize/Capture payment transaction.
    Payment,
    /// Refund/credit transaction. Not an attempt-status carrier — refunds are tracked
    /// via `RefundStatus`/RSync, so for `AttemptStatus` this maps to `Failure`
    /// (mirrors the HS Direct reference).
    Credit,
    /// Zero-auth mandate alias creation (`option.createAlias=true`). A completed
    /// `card_check` has no capture step, so `authorized`/`settled`/`transmitted` all
    /// mean the alias was successfully created (→ `Charged`).
    CardCheck,
}

/// Derives the PSync `AttemptStatus` from BOTH the Datatrans transaction `type` and its
/// `status`, mirroring the HS Direct reference (`impl From<SyncResponse> for AttemptStatus`).
///
/// The mapping is type-aware because a status alone is ambiguous:
/// - `Payment`: `Authorized` stays `Authorized` (a manual-capture auth must not read as
///   captured until Capture settles it — capture-method-aware); `Settled`/`Transmitted` →
///   `Charged`.
/// - `CardCheck` (zero-auth mandate): `Authorized`/`Settled`/`Transmitted` all → `Charged`,
///   because a completed alias creation is a success with no separate capture step. This is
///   what makes a finished zero-auth mandate read as succeeded.
/// - `Credit` (refund): `Failure` for `AttemptStatus` (refunds handled via RSync).
///
/// Each per-type `status` match is exhaustive (no wildcard) so a new `DatatransPaymentStatus`
/// variant fails to compile rather than silently defaulting.
pub fn sync_attempt_status(
    transaction_type: &DatatransTransactionType,
    status: DatatransPaymentStatus,
) -> AttemptStatus {
    match transaction_type {
        DatatransTransactionType::Payment => match status {
            DatatransPaymentStatus::Authorized => AttemptStatus::Authorized,
            DatatransPaymentStatus::Settled | DatatransPaymentStatus::Transmitted => {
                AttemptStatus::Charged
            }
            DatatransPaymentStatus::ChallengeOngoing
            | DatatransPaymentStatus::ChallengeRequired => AttemptStatus::AuthenticationPending,
            DatatransPaymentStatus::Canceled => AttemptStatus::Voided,
            DatatransPaymentStatus::Failed => AttemptStatus::Failure,
            DatatransPaymentStatus::Initialized | DatatransPaymentStatus::Authenticated => {
                AttemptStatus::Pending
            }
        },
        DatatransTransactionType::CardCheck => match status {
            DatatransPaymentStatus::Settled
            | DatatransPaymentStatus::Transmitted
            | DatatransPaymentStatus::Authorized => AttemptStatus::Charged,
            DatatransPaymentStatus::ChallengeOngoing
            | DatatransPaymentStatus::ChallengeRequired => AttemptStatus::AuthenticationPending,
            DatatransPaymentStatus::Canceled => AttemptStatus::Voided,
            DatatransPaymentStatus::Failed => AttemptStatus::Failure,
            DatatransPaymentStatus::Initialized | DatatransPaymentStatus::Authenticated => {
                AttemptStatus::Pending
            }
        },
        DatatransTransactionType::Credit => AttemptStatus::Failure,
    }
}

// History entry structure from tech spec
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransHistoryEntry {
    pub action: String,
    pub amount: Option<MinorUnit>,
    pub success: bool,
    pub date: String,
}

// PSync Response structure based on tech spec GET /v1/transactions/{transactionId}
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransSyncResponse {
    pub transaction_id: String,
    #[serde(rename = "type")]
    pub transaction_type: DatatransTransactionType,
    pub status: DatatransPaymentStatus,
    // Optional: the reference does not require these and a minimal Datatrans sync body may
    // omit them; keeping them optional avoids a deserialization failure on such responses.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<Currency>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refno: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refno2: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payment_method: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<DatatransTransactionDetail>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<DatatransCardResponse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history: Option<Vec<DatatransHistoryEntry>>,
}

// Transaction detail structure
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransTransactionDetail {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authorize: Option<DatatransActionDetail>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settle: Option<DatatransActionDetail>,
    /// Failure detail present on a failed transaction; surfaced as the connector error
    /// code/message so a failed sync reports the reason (mirrors HS Direct).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fail: Option<DatatransFailDetail>,
}

// Failure detail block from a failed Datatrans transaction sync.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransFailDetail {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

// Action detail structure
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransActionDetail {
    /// Amount for this action, in minor units. Optional: a `card_check` (zero-auth
    /// mandate) transaction's `detail.authorize` carries only the
    /// `acquirerAuthorizationCode` and no `amount`, whereas a `payment`/`settle`
    /// action does include it. `Option` accepts both shapes so PSync deserialization
    /// no longer fails on a card_check sync response.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount: Option<MinorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acquirer_authorization_code: Option<String>,
}

impl TryFrom<ResponseRouterData<DatatransSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<DatatransSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;

        // Map Datatrans status to UCS status, type-aware: a `card_check` (zero-auth
        // mandate) `authorized` means the alias was created successfully (→ Charged),
        // whereas a `payment` `authorized` is only an authorization (→ Authorized).
        let status = sync_attempt_status(&response.transaction_type, response.status.clone());

        // On a failed sync, surface the connector failure detail (code/message/reason) instead
        // of a silent Failure with no error — mirrors HS Direct.
        let response = if status == AttemptStatus::Failure {
            let (code, message) = match response.detail.as_ref().and_then(|d| d.fail.as_ref()) {
                Some(fail) => (
                    fail.reason
                        .clone()
                        .unwrap_or_else(|| DEFAULT_ERROR_CODE.to_string()),
                    fail.message
                        .clone()
                        .unwrap_or_else(|| DEFAULT_ERROR_MESSAGE.to_string()),
                ),
                None => (
                    DEFAULT_ERROR_CODE.to_string(),
                    DEFAULT_ERROR_MESSAGE.to_string(),
                ),
            };
            Err(ErrorResponse {
                code,
                message: message.clone(),
                reason: Some(message),
                status_code: item.http_code,
                attempt_status: None,
                connector_transaction_id: Some(response.transaction_id.clone()),
                network_advice_code: None,
                network_decline_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        } else {
            // Extract acquirer authorization code from detail
            let connector_response_reference_id = response.detail.as_ref().and_then(|d| {
                d.authorize
                    .as_ref()
                    .and_then(|a| a.acquirer_authorization_code.clone())
                    .or_else(|| {
                        d.settle
                            .as_ref()
                            .and_then(|s| s.acquirer_authorization_code.clone())
                    })
            });

            // Datatrans returns the stored-card `alias` on sync once `createAlias` succeeded
            // (SetupMandate/CIT). Surface it as the `connector_mandate_id` that MIT reuses.
            // `.peek()` exposes the value only at the domain `connector_mandate_id` boundary.
            // Only surfaced on a non-failure sync (a failed transaction has no usable alias).
            //
            // Preserve the tokenize-sourced alias registered by Authorize when sync does
            // not echo it. Prefer the response alias when one is returned.
            let request_mandate = item.router_data.request.mandate_reference.as_ref();

            let connector_mandate_id = response
                .card
                .as_ref()
                .and_then(|card| card.alias.as_ref())
                .map(|alias| alias.peek().clone())
                .or_else(|| {
                    request_mandate.and_then(|mandate| mandate.connector_mandate_id.clone())
                });

            // Emitted only when the alias is known. The caller replaces the stored mandate
            // detail wholesale with whatever this sync returns rather than merging it, so a
            // reference carrying `connector_mandate_id: None` would wipe the alias registered
            // by Authorize and leave the MIT with nothing to charge.
            let mandate_reference = connector_mandate_id.map(|alias| MandateReference {
                connector_mandate_id: Some(alias),
                payment_method_id: None,
                connector_mandate_request_reference_id: None,
                mandate_metadata: None,
            });

            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(response.transaction_id.clone()),
                redirection_data: None,
                mandate_reference: mandate_reference.map(Box::new),
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id,
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            })
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data.clone()
            },
            response,
            ..item.router_data.clone()
        })
    }
}

// ===== CAPTURE FLOW STRUCTURES =====

// Capture Request structure based on tech spec POST /v1/transactions/{transactionId}/settle
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransCaptureRequest {
    #[serde(flatten)]
    pub money: DatatransMoney<DatatransMcpAmount>,
    pub refno: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refno2: Option<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::DatatransRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for DatatransCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::DatatransRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let money = DatatransMoney::new(
            &router_data.request.capture_money,
            router_data.request.currency_conversion_data.as_ref(),
        )?;

        Ok(Self {
            money,
            refno: router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            refno2: None,
        })
    }
}

// Capture Response
// Note: API spec says 204 No Content, but Datatrans actually returns 200 with a JSON body
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransCaptureResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transaction_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acquirer_authorization_code: Option<String>,
}

impl TryFrom<ResponseRouterData<DatatransCaptureResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<DatatransCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // Datatrans returns 200 with JSON body for successful capture
        // Use transaction_id from response if available, otherwise fall back to request
        let transaction_id = item.response.transaction_id.clone().unwrap_or_else(|| {
            item.router_data
                .request
                .connector_transaction_id
                .get_connector_transaction_id()
                .unwrap_or_default()
        });

        let payments_response_data = PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(transaction_id),
            redirection_data: None,
            mandate_reference: None,
            connector_metadata: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: item.response.acquirer_authorization_code.clone(),
            incremental_authorization_allowed: None,
            status_code: item.http_code,
            splits: None,
            payment_account_reference: None,
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status: AttemptStatus::Charged, // Successful capture means payment is charged
                ..item.router_data.resource_common_data.clone()
            },
            response: Ok(payments_response_data),
            ..item.router_data.clone()
        })
    }
}

// ===== REFUND FLOW STRUCTURES =====

// Refund Request structure based on tech spec POST /v1/transactions/{transactionId}/credit
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransRefundRequest {
    #[serde(flatten)]
    pub money: DatatransMoney<DatatransMcpAmount>,
    pub refno: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refno2: Option<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::DatatransRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for DatatransRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::DatatransRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let money = DatatransMoney::new(
            &router_data.request.refund_money,
            router_data.request.currency_conversion_data.as_ref(),
        )?;

        Ok(Self {
            money,
            // Send the refund's own id as the Datatrans `refno` (mirrors HS Direct, which uses
            // `refund_id`), so the credit is reconciled against the refund rather than the payment.
            refno: router_data.request.refund_id.clone(),
            refno2: None,
        })
    }
}

// Refund Response structure based on tech spec
// The credit endpoint returns 200 with transaction details on success
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransRefundResponse {
    pub transaction_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acquirer_authorization_code: Option<String>,
}

impl TryFrom<ResponseRouterData<DatatransRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<DatatransRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // Datatrans credit endpoint returns 200 on success with transaction details
        // The refund is successful when we get a 200 response with transactionId
        let refunds_response_data = RefundsResponseData {
            connector_refund_id: item.response.transaction_id.clone(),
            refund_status: RefundStatus::Success, // 200 response indicates successful refund
            status_code: item.http_code,
            acquirer_reference_number: None,
        };

        Ok(Self {
            response: Ok(refunds_response_data),
            ..item.router_data
        })
    }
}

// ===== REFUND SYNC (RSync) FLOW STRUCTURES =====

// RSync Request - Empty for GET-based endpoint
#[derive(Debug, Serialize)]
pub struct DatatransRefundSyncRequest;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::DatatransRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for DatatransRefundSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        _item: super::DatatransRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        // Empty request body for GET-based sync endpoint
        Ok(Self)
    }
}

// Refund Status Enumeration from Datatrans API
/// Type-aware refund-sync status mapping, mirroring HS Direct `From<SyncResponse> for RefundStatus`.
/// A refund settles under the `credit` transaction type; a `payment`/`card_check` transaction
/// synced on the refund endpoint is not a refund and maps to `Failure`. The full
/// `DatatransPaymentStatus` enum is used so credit transactions in challenge/authorized/canceled
/// states map correctly instead of failing to deserialize.
pub fn sync_refund_status(
    transaction_type: &DatatransTransactionType,
    status: DatatransPaymentStatus,
) -> RefundStatus {
    match transaction_type {
        DatatransTransactionType::Credit => match status {
            DatatransPaymentStatus::Settled | DatatransPaymentStatus::Transmitted => {
                RefundStatus::Success
            }
            DatatransPaymentStatus::ChallengeOngoing
            | DatatransPaymentStatus::ChallengeRequired => RefundStatus::Pending,
            DatatransPaymentStatus::Initialized
            | DatatransPaymentStatus::Authenticated
            | DatatransPaymentStatus::Authorized
            | DatatransPaymentStatus::Canceled
            | DatatransPaymentStatus::Failed => RefundStatus::Failure,
        },
        DatatransTransactionType::Payment | DatatransTransactionType::CardCheck => {
            RefundStatus::Failure
        }
    }
}

// RSync Response structure - uses the same shape as payment sync but for a refund (credit)
// transaction. `currency`/`refno` are optional (a minimal credit body may omit them).
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransRefundSyncResponse {
    pub transaction_id: String,
    #[serde(rename = "type")]
    pub transaction_type: DatatransTransactionType,
    pub status: DatatransPaymentStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<Currency>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refno: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refno2: Option<String>,
}

impl TryFrom<ResponseRouterData<DatatransRefundSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<DatatransRefundSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;

        // Map Datatrans refund status to UCS RefundStatus, type-aware (credit vs payment/card_check).
        let refund_status = sync_refund_status(&response.transaction_type, response.status.clone());

        let refunds_response_data = RefundsResponseData {
            connector_refund_id: response.transaction_id.clone(),
            refund_status,
            status_code: item.http_code,
            acquirer_reference_number: None,
        };

        Ok(Self {
            response: Ok(refunds_response_data),
            ..item.router_data
        })
    }
}

// ===== VOID FLOW STRUCTURES =====

// Void Request structure based on tech spec POST /v1/transactions/{transactionId}/cancel
// The tech spec shows "object (CancelRequest)" as request body which appears to be empty/optional
// Using an empty struct to serialize as {} instead of null
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransVoidRequest {
    // Empty struct - will serialize as {} instead of null
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::DatatransRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for DatatransVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        _item: super::DatatransRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        // Empty request body for cancel endpoint based on tech spec
        // The CancelRequest object appears to be empty - serializes as {}
        Ok(Self {})
    }
}

// Void Response
// Note: API spec says 204 No Content, but Datatrans actually returns 200 with a JSON body
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransVoidResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transaction_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acquirer_authorization_code: Option<String>,
}

impl TryFrom<ResponseRouterData<DatatransVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<DatatransVoidResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // Datatrans returns 200 with JSON body for successful void
        // Use transaction_id from response if available, otherwise fall back to request
        let transaction_id = item
            .response
            .transaction_id
            .clone()
            .unwrap_or_else(|| item.router_data.request.connector_transaction_id.clone());

        let payments_response_data = PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(transaction_id),
            redirection_data: None,
            mandate_reference: None,
            connector_metadata: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: item.response.acquirer_authorization_code.clone(),
            incremental_authorization_allowed: None,
            status_code: item.http_code,
            splits: None,
            payment_account_reference: None,
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status: AttemptStatus::Voided, // Successful void/cancel means payment is voided
                ..item.router_data.resource_common_data.clone()
            },
            response: Ok(payments_response_data),
            ..item.router_data.clone()
        })
    }
}

// ===== VOID POST CAPTURE (REVERSE) FLOW STRUCTURES =====

// VoidPC Request structure based on tech spec POST /v1/transactions/{transactionId}/cancel
// Datatrans cancel endpoint works on both authorized and settled (captured) transactions.
// The request body is empty — same as the regular Void flow.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransVoidPCRequest {
    // Empty struct - serializes as {}
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::DatatransRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for DatatransVoidPCRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        _item: super::DatatransRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        // Empty request body for cancel endpoint — same as regular Void
        Ok(Self {})
    }
}

// VoidPC Response
// Datatrans cancel endpoint returns 204 No Content with an empty body on success;
// it does not echo a transactionId, acquirerAuthorizationCode, or status field.
// Error responses (4xx/5xx) are handled separately by `build_error_response`.
// The framework parses an empty body as `{}`, which deserializes to this empty struct.
#[derive(Debug, Default, Deserialize, Serialize)]
pub struct DatatransVoidPCResponse {}

impl TryFrom<ResponseRouterData<DatatransVoidPCResponse, Self>>
    for RouterDataV2<VoidPC, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<DatatransVoidPCResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let payments_response_data = PaymentsResponseData::PostCaptureVoidResponse {
            post_capture_void_status: PostCaptureVoidStatus::Succeeded,
            connector_reference_id: Some(item.router_data.request.connector_transaction_id.clone()),
            status_code: item.http_code,
        };

        Ok(Self {
            response: Ok(payments_response_data),
            ..item.router_data
        })
    }
}

// ===== CLIENT AUTHENTICATION TOKEN FLOW STRUCTURES =====

/// Request to initialize a Datatrans Secure Fields transaction.
/// Returns a transactionId that serves as a client authentication token.
#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransClientAuthRequest {
    pub amount: MinorUnit,
    pub currency: Currency,
    pub return_url: String,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::DatatransRouterData<
            RouterDataV2<
                ClientAuthenticationToken,
                MerchantAuthenticationFlowData,
                ClientAuthenticationTokenRequestData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for DatatransClientAuthRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: super::DatatransRouterData<
            RouterDataV2<
                ClientAuthenticationToken,
                MerchantAuthenticationFlowData,
                ClientAuthenticationTokenRequestData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        Ok(Self {
            amount: router_data.request.money.amount(),
            currency: router_data.request.currency,
            return_url: router_data
                .resource_common_data
                .return_url
                .clone()
                .unwrap_or_else(|| "https://example.com/return".to_string()),
        })
    }
}

/// Datatrans Secure Fields init response — contains the transactionId
/// used as a client authentication token (valid for 30 minutes).
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransClientAuthResponse {
    pub transaction_id: String,
}

impl TryFrom<ResponseRouterData<DatatransClientAuthResponse, Self>>
    for RouterDataV2<
        ClientAuthenticationToken,
        MerchantAuthenticationFlowData,
        ClientAuthenticationTokenRequestData,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<DatatransClientAuthResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;

        let session_data = ClientAuthenticationTokenData::ConnectorSpecific(Box::new(
            ConnectorSpecificClientAuthenticationResponse::Datatrans(
                DatatransClientAuthenticationResponseDomain {
                    transaction_id: Secret::new(response.transaction_id),
                },
            ),
        ));

        Ok(Self {
            response: Ok(PaymentsResponseData::ClientAuthenticationTokenResponse {
                session_data,
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}

// ===== PAYMENT METHOD TOKEN (GOOGLE PAY ALIAS TOKENIZATION) FLOW STRUCTURES =====
// POST /v1/aliases/tokenize converts the Google Pay payload into a Datatrans alias.
// The alias is then charged as an `ALIAS` card in Authorize — the Datatrans path
// that supports a native 3DS challenge for Google Pay.

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransTokenizeRequest {
    pub requests: Vec<DatatransTokenizeRequestItem>,
}

/// A single tokenization request item. The `type` discriminator is always
/// `"GOOGLE_PAY"` for this connector (Datatrans also supports CARD/CVV/CUSTOM items,
/// which this connector does not tokenize).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransTokenizeRequestItem {
    #[serde(rename = "type")]
    pub item_type: String,
    /// The full Google Pay payment-data token, forwarded verbatim as a JSON string.
    pub token: String,
}

/// `type` value of a Google Pay item in a `/v1/aliases/tokenize` request.
const TOKENIZE_ITEM_TYPE_GOOGLE_PAY: &str = "GOOGLE_PAY";

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::DatatransRouterData<
            RouterDataV2<
                PaymentMethodToken,
                PaymentFlowData,
                PaymentMethodTokenizationData<T>,
                PaymentMethodTokenResponse,
            >,
            T,
        >,
    > for DatatransTokenizeRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::DatatransRouterData<
            RouterDataV2<
                PaymentMethodToken,
                PaymentFlowData,
                PaymentMethodTokenizationData<T>,
                PaymentMethodTokenResponse,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        match &item.router_data.request.payment_method_data {
            PaymentMethodData::Wallet(WalletData::GooglePay(google_pay_data)) => {
                let token = google_pay_data
                    .tokenization_data
                    .get_encrypted_google_pay_token()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "google_pay.tokenization_data.token",
                        context: datatrans_context(
                            "Datatrans Google Pay tokenization requires the encrypted Google Pay tokenization_data.token",
                        ),
                    })?;
                Ok(Self {
                    requests: vec![DatatransTokenizeRequestItem {
                        item_type: TOKENIZE_ITEM_TYPE_GOOGLE_PAY.to_string(),
                        token,
                    }],
                })
            }
            _ => Err(IntegrationError::NotImplemented(
                UNSUPPORTED_PAYMENT_METHOD_ERROR.to_string(),
                datatrans_context(
                    "Datatrans alias tokenization (/v1/aliases/tokenize) supports Google Pay wallets only",
                ),
            ))?,
        }
    }
}

/// Response of POST /v1/aliases/tokenize. Datatrans replies with the bulk container
/// even for a single request; per-item success or failure is carried on each entry
/// (an HTTP 200 response can still contain per-item errors).
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransTokenizeResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overview: Option<DatatransTokenizeOverview>,
    pub responses: Vec<DatatransTokenizeResponseItem>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransTokenizeOverview {
    pub total: u32,
    pub successful: u32,
    pub failed: u32,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatatransTokenizeResponseItem {
    /// The tokenized alias, charged later as `card.alias`. Masked in logs; the
    /// domain token boundary requires the plain value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alias: Option<Secret<String>>,
    /// Per-item failure detail (e.g. an invalid Google Pay payload) when the item
    /// could not be tokenized.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<DatatransErrorDetail>,
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<DatatransTokenizeResponse, Self>>
    for RouterDataV2<
        PaymentMethodToken,
        PaymentFlowData,
        PaymentMethodTokenizationData<T>,
        PaymentMethodTokenResponse,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<DatatransTokenizeResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // We always send exactly one item, so its echo entry decides the outcome.
        match item.response.responses.first() {
            Some(DatatransTokenizeResponseItem {
                alias: Some(alias), ..
            }) => Ok(Self {
                response: Ok(PaymentMethodTokenResponse {
                    token: alias.peek().to_owned(),
                    connector_payment_method_id: None,
                    status_code: item.http_code,
                }),
                ..item.router_data
            }),
            Some(DatatransTokenizeResponseItem {
                error: Some(error), ..
            }) => Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::Failure,
                    ..item.router_data.resource_common_data
                },
                response: Err(ErrorResponse {
                    code: error.code.clone(),
                    message: error.message.clone(),
                    reason: Some(error.message.clone()),
                    status_code: item.http_code,
                    attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                    connector_transaction_id: None,
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..item.router_data
            }),
            // Neither alias nor error on the echoed item — contract violation.
            _ => Err(error_stack::report!(ConnectorError::ResponseDeserializationFailed {
                context: ResponseTransformationErrorContext {
                    http_status_code: Some(item.http_code),
                    additional_context: Some(
                        "Datatrans /v1/aliases/tokenize response item carries neither an alias nor an error"
                            .to_string(),
                    ),
                },
            })),
        }
    }
}

pub fn get_datatrans_event_type(
    transaction_type: DatatransTransactionType,
    status: DatatransPaymentStatus,
) -> EventType {
    match (transaction_type, status) {
        (
            DatatransTransactionType::Payment | DatatransTransactionType::CardCheck,
            DatatransPaymentStatus::Initialized | DatatransPaymentStatus::Authenticated,
        ) => EventType::PaymentIntentProcessing,

        (
            DatatransTransactionType::Payment | DatatransTransactionType::CardCheck,
            DatatransPaymentStatus::ChallengeOngoing | DatatransPaymentStatus::ChallengeRequired,
        ) => EventType::PaymentActionRequired,

        (DatatransTransactionType::Payment, DatatransPaymentStatus::Authorized) => {
            EventType::PaymentIntentAuthorizationSuccess
        }

        (
            DatatransTransactionType::Payment | DatatransTransactionType::CardCheck,
            DatatransPaymentStatus::Settled | DatatransPaymentStatus::Transmitted,
        ) => EventType::PaymentIntentCaptureSuccess,

        (DatatransTransactionType::Payment, DatatransPaymentStatus::Failed) => {
            EventType::PaymentIntentAuthorizationFailure
        }

        (
            DatatransTransactionType::Payment | DatatransTransactionType::CardCheck,
            DatatransPaymentStatus::Canceled,
        ) => EventType::PaymentIntentCancelled,

        (DatatransTransactionType::CardCheck, DatatransPaymentStatus::Authorized) => {
            EventType::PaymentIntentCaptureSuccess
        }

        (DatatransTransactionType::CardCheck, DatatransPaymentStatus::Failed) => {
            EventType::PaymentIntentFailure
        }

        // Credit (Refund)
        (
            DatatransTransactionType::Credit,
            DatatransPaymentStatus::Initialized
            | DatatransPaymentStatus::Authenticated
            | DatatransPaymentStatus::Authorized
            | DatatransPaymentStatus::ChallengeOngoing
            | DatatransPaymentStatus::ChallengeRequired,
        ) => EventType::RefundProcessing,

        (
            DatatransTransactionType::Credit,
            DatatransPaymentStatus::Settled | DatatransPaymentStatus::Transmitted,
        ) => EventType::RefundSuccess,

        (
            DatatransTransactionType::Credit,
            DatatransPaymentStatus::Failed | DatatransPaymentStatus::Canceled,
        ) => EventType::RefundFailure,
    }
}
