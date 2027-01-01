use std::{collections::HashMap, fmt::Debug, ops::Deref, str::FromStr};

use cards::CardNumber;
use common_utils::{
    collect_missing_value_keys, consts, custom_serde,
    errors::CustomResult,
    ext_traits::{ByteSliceExt, Encode, OptionExt},
    pii::{self, Email},
    request::Method,
    types::{AmountConvertor, MinorUnit, StringMinorUnitForConnector},
};
use domain_types::{
    connector_flow::{
        Authorize, Capture, ClientAuthenticationToken, CreateConnectorCustomer,
        IncrementalAuthorization, PaymentMethodToken, RepeatPayment, SetupMandate, SubmitEvidence,
        Void,
    },
    connector_types::{
        AdditionalConnectorDetails, BillingDescriptor, ClientAuthenticationTokenData,
        ClientAuthenticationTokenRequestData, ConnectorCustomerData, ConnectorCustomerResponse,
        ConnectorSpecificClientAuthenticationResponse, CustomerInfo, DisputeAdditionalDetails,
        DisputeFlowData, DisputeNetworkDetails, DisputeResponseData, DisputeWebhookDetailsResponse,
        DisputeWebhookReference, EventType, L2L3Data, MandateReference, MandateReferenceId,
        PaymentFlowData, PaymentMethodTokenResponse, PaymentMethodTokenizationData,
        PaymentVoidData, PaymentWebhookReference, PaymentsAuthorizeData, PaymentsCaptureData,
        PaymentsIncrementalAuthorizationData, PaymentsResponseData, PaymentsSyncData,
        RapidDisputeResolution, RecipientAccount, RecipientBankAccount, RecipientDetails,
        RefundFlowData, RefundSyncData, RefundWebhookDetailsResponse, RefundWebhookReference,
        RefundsData, RefundsResponseData, RepeatPaymentData, ResponseId, SenderDetails,
        SetupMandateRequestData, SplitPaymentsDetails,
        StripeClientAuthenticationResponse as StripeClientAuthenticationResponseDomain,
        SubmitEvidenceData, WebhookDetailsResponse, WebhookResourceReference,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext, WebhookError},
    mandates::{AcceptanceType, CustomerAcceptance, MandateData},
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    payment_address::PhoneDetails,
    payment_method_data::{
        self, AchTransfer, BankRedirectData, BankTransferInstructions, BankTransferNextStepsData,
        Card, CardRedirectData, GiftCardData, GooglePayWalletData, MultibancoTransferInstructions,
        PayLaterData, PaymentMethodData, PaymentMethodDataTypes, RawCardNumber, VoucherData,
        WalletData,
    },
    router_data::{
        AdditionalPaymentMethodConnectorResponse, ConnectorResponseData, ConnectorSpecificConfig,
        ExtendedAuthorizationResponseData,
    },
    router_data_v2::RouterDataV2,
    router_request_types::{
        AuthenticationData, AuthoriseIntegrityObject, BrowserInformation, CaptureIntegrityObject,
        PaymentSynIntegrityObject, RefundIntegrityObject,
    },
    router_response_types::RedirectForm,
    utils::{get_unimplemented_payment_method_error_message, is_payment_failure},
};
use error_stack::{report, ResultExt};
use hyperswitch_masking::{ExposeInterface, Mask, Maskable, PeekInterface, Secret};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use time::PrimitiveDateTime;
use url::Url;

use crate::{
    connectors::stripe::{
        headers::STRIPE_COMPATIBLE_CONNECT_ACCOUNT, StripeAmountConvertor, StripeRouterData,
    },
    types::ResponseRouterData,
    utils::{
        convert_uppercase, deserialize_zero_minor_amount_as_none, is_refund_failure,
        missing_field_err, GetOptionalPaymentMethodType, SplitPaymentData,
    },
};

pub mod auth_headers {
    pub const STRIPE_API_VERSION: &str = "stripe-version";
    pub const STRIPE_VERSION: &str = "2022-11-15";
    /// Preview API version that adds the Account Funding Transaction (AFT) fields.
    pub const STRIPE_AFT_VERSION: &str = "2026-06-24.preview";
}

const OFF_SESSION_MANDATE_PAYMENT_METHODS: &[StripePaymentMethodType] =
    &[StripePaymentMethodType::Klarna];

trait GetRequestIncrementalAuthorization {
    fn get_request_incremental_authorization(&self) -> Option<bool>;
}

impl<T: PaymentMethodDataTypes> GetRequestIncrementalAuthorization for PaymentsAuthorizeData<T> {
    fn get_request_incremental_authorization(&self) -> Option<bool> {
        self.request_incremental_authorization
    }
}

impl GetRequestIncrementalAuthorization for PaymentsCaptureData {
    fn get_request_incremental_authorization(&self) -> Option<bool> {
        None
    }
}

impl GetRequestIncrementalAuthorization for PaymentVoidData {
    fn get_request_incremental_authorization(&self) -> Option<bool> {
        None
    }
}

impl<T: PaymentMethodDataTypes> GetRequestIncrementalAuthorization for RepeatPaymentData<T> {
    fn get_request_incremental_authorization(&self) -> Option<bool> {
        Some(false)
    }
}

fn get_stripe_moto_flag<T: PaymentMethodDataTypes>(
    payment_method_data: &PaymentMethodData<T>,
    payment_method_type: Option<common_enums::PaymentMethodType>,
    payment_channel: &Option<common_enums::PaymentChannel>,
) -> Option<bool> {
    // hyperswitch tests `payment_method_data.is_card_payment()` while still holding the raw card.
    // By the time prism sees a split-payment Authorize the router has swapped the card for a
    // connector token, so matching only `Card` dropped `moto` on every tokenised MOTO payment.
    // `token_payment_method_type: None` is the card arm of that token -- Apple Pay / Google Pay
    // are wallets, which `is_card_payment()` excludes too. Same reading as the Authorize
    // transformer below. An untyped token is a card only when it is not a tokenized pay later
    // PaymentMethod (Klarna), see `is_untyped_card_token`.
    let is_card_payment = match payment_method_data {
        PaymentMethodData::Card(_) | PaymentMethodData::CardWithNoCvc(_) => true,
        PaymentMethodData::PaymentMethodToken(token_data) => {
            is_untyped_card_token(token_data, payment_method_type)
        }
        _ => false,
    };

    if is_card_payment
        && matches!(
            payment_channel,
            Some(
                common_enums::PaymentChannel::MailOrder
                    | common_enums::PaymentChannel::TelephoneOrder
            )
        )
    {
        Some(true)
    } else {
        None
    }
}

fn get_setup_future_usage_for_moto(
    setup_future_usage: Option<common_enums::FutureUsage>,
    is_moto: Option<bool>,
) -> Option<common_enums::FutureUsage> {
    match setup_future_usage {
        Some(common_enums::FutureUsage::OnSession) if is_moto == Some(true) => None,
        usage => usage,
    }
}

/// Split payments with customer acceptance keep the requested `setup_future_usage`, even for
/// payment methods `is_setup_future_usage_supported` drops it for.
fn override_setup_future_usage_for_split_payment<T: PaymentMethodDataTypes>(
    request: &PaymentsAuthorizeData<T>,
    supported_setup_future_usage: Option<common_enums::FutureUsage>,
) -> Option<common_enums::FutureUsage> {
    if request.split_payments.is_some() && request.customer_acceptance.is_some() {
        request.setup_future_usage
    } else {
        supported_setup_future_usage
    }
}

pub struct StripeAuthType {
    pub(super) api_key: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for StripeAuthType {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(item: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match item {
            ConnectorSpecificConfig::Stripe { api_key, .. } => Ok(Self {
                api_key: api_key.to_owned(),
            }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            }
            .into()),
        }
    }
}

#[derive(Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StripeCaptureMethod {
    Manual,
    #[default]
    Automatic,
}

impl From<Option<common_enums::CaptureMethod>> for StripeCaptureMethod {
    fn from(item: Option<common_enums::CaptureMethod>) -> Self {
        match item {
            Some(p) => match p {
                common_enums::CaptureMethod::ManualMultiple => Self::Manual,
                common_enums::CaptureMethod::Manual => Self::Manual,
                common_enums::CaptureMethod::Automatic
                | common_enums::CaptureMethod::SequentialAutomatic => Self::Automatic,
                common_enums::CaptureMethod::Scheduled => Self::Manual,
            },
            None => Self::Automatic,
        }
    }
}

#[derive(Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Auth3ds {
    #[default]
    Automatic,
    Any,
}

impl From<common_enums::AuthenticationType> for Auth3ds {
    fn from(auth_type: common_enums::AuthenticationType) -> Self {
        match auth_type {
            common_enums::AuthenticationType::ThreeDs => Self::Any,
            common_enums::AuthenticationType::NoThreeDs => Self::Automatic,
        }
    }
}

const GOOGLE_PAY_TOKENIZATION_METHOD: &str = "android_pay";
const APPLE_PAY_TOKENIZATION_METHOD: &str = "apple_pay";
const GOOGLE_PAY_DPAN_TOKENIZATION_METHOD: &str = "google_pay_dpan";
const GOOGLE_PAY_ECOMMERCE_TOKENIZATION_METHOD: &str = "google_pay_ecommerce_token";
const GOOGLE_PAY_WALLET_NAME: &str = "Google Pay";
const STRIPE_ECI_LENGTH: usize = 2;

/// Apple Pay / Google Pay tokens may carry a single-digit ECI ("6"); Stripe expects it
/// zero-padded to `STRIPE_ECI_LENGTH`.
fn get_stripe_wallet_eci(eci: Option<&String>) -> Option<String> {
    eci.filter(|eci| !eci.is_empty()).map(|eci| {
        if eci.len() < STRIPE_ECI_LENGTH {
            format!("{eci:0>width$}", width = STRIPE_ECI_LENGTH)
        } else {
            eci.clone()
        }
    })
}

pub fn tokenize_mints_payment_method<T>(request: &PaymentMethodTokenizationData<T>) -> bool
where
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
{
    matches!(
        &request.payment_method_data,
        PaymentMethodData::Card(_)
            | PaymentMethodData::CardWithNoCvc(_)
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
            | PaymentMethodData::PayLater(PayLaterData::KlarnaRedirect { .. })
    )
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StripeCardNetwork {
    CartesBancaires,
    Mastercard,
    Visa,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(
    rename_all = "snake_case",
    tag = "mandate_data[customer_acceptance][type]"
)]
pub enum StripeMandateType {
    Online {
        #[serde(rename = "mandate_data[customer_acceptance][online][ip_address]")]
        ip_address: Secret<String, pii::IpAddress>,
        #[serde(rename = "mandate_data[customer_acceptance][online][user_agent]")]
        user_agent: String,
    },
    Offline,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripeMandateRequest {
    #[serde(flatten)]
    mandate_type: StripeMandateType,
}

fn get_online_mandate_type(customer_acceptance: &CustomerAcceptance) -> Option<StripeMandateType> {
    let online = customer_acceptance.online.as_ref();
    let ip_address = online.and_then(|online| online.ip_address.clone());
    let user_agent = online
        .map(|online| online.user_agent.clone())
        .filter(|user_agent| !user_agent.trim().is_empty());
    ip_address
        .zip(user_agent)
        .map(|(ip_address, user_agent)| StripeMandateType::Online {
            ip_address,
            user_agent,
        })
}

impl StripeMandateRequest {
    /// Mandate request only when the customer acceptance has everything Stripe needs; an
    /// incomplete online acceptance is skipped instead of failing
    fn from_complete_customer_acceptance(customer_acceptance: &CustomerAcceptance) -> Option<Self> {
        let mandate_type = match customer_acceptance.acceptance_type {
            AcceptanceType::Online => get_online_mandate_type(customer_acceptance),
            AcceptanceType::Offline => Some(StripeMandateType::Offline),
        };
        mandate_type.map(|mandate_type| Self { mandate_type })
    }
}

impl TryFrom<&CustomerAcceptance> for StripeMandateRequest {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(customer_acceptance: &CustomerAcceptance) -> Result<Self, Self::Error> {
        let mandate_type = match customer_acceptance.acceptance_type {
            AcceptanceType::Online => {
                let online = customer_acceptance
                    .online
                    .clone()
                    .get_required_value("online")
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "online",
                        context: Default::default(),
                    })?;
                StripeMandateType::Online {
                    ip_address: online
                        .ip_address
                        .get_required_value("ip_address")
                        .change_context(IntegrationError::MissingRequiredField {
                            field_name: "ip_address",
                            context: Default::default(),
                        })?,
                    user_agent: online.user_agent,
                }
            }
            AcceptanceType::Offline => StripeMandateType::Offline,
        };
        Ok(Self { mandate_type })
    }
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExpandableObjects {
    LatestCharge,
    Customer,
    LatestAttempt,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripeBrowserInformation {
    #[serde(rename = "payment_method_data[ip]")]
    pub ip_address: Option<Secret<String, pii::IpAddress>>,
    #[serde(rename = "payment_method_data[user_agent]")]
    pub user_agent: Option<String>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct PaymentIntentRequest<
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
> {
    pub amount: MinorUnit, //amount in cents, hence passed as integer
    pub currency: String,
    pub statement_descriptor_suffix: Option<String>,
    pub statement_descriptor: Option<String>,
    #[serde(flatten)]
    pub meta_data: HashMap<String, String>,
    pub return_url: String,
    pub confirm: bool,
    pub payment_method: Option<Secret<String>>,
    pub customer: Option<Secret<String>>,
    #[serde(flatten)]
    pub setup_mandate_details: Option<StripeMandateRequest>,
    pub description: Option<String>,
    #[serde(flatten)]
    pub shipping: Option<StripeShippingAddress>,
    #[serde(flatten)]
    pub billing: StripeBillingAddress,
    #[serde(flatten)]
    pub payment_data: Option<StripePaymentMethodData<T>>,
    pub capture_method: StripeCaptureMethod,
    #[serde(flatten)]
    pub payment_method_options: Option<StripePaymentMethodOptions>, // For mandate txns using network_txns_id, needs to be validated
    pub setup_future_usage: Option<common_enums::FutureUsage>,
    pub off_session: Option<bool>,
    #[serde(rename = "payment_method_types[0]")]
    pub payment_method_types: Option<StripePaymentMethodType>,
    #[serde(rename = "expand[0]")]
    pub expand: Option<ExpandableObjects>,
    #[serde(flatten)]
    pub browser_info: Option<StripeBrowserInformation>,
    #[serde(flatten)]
    pub charges: Option<IntentCharges>,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub line_items: Option<StripeLineItemsData>,
    #[serde(rename = "payment_method_options[card][moto]")]
    pub moto: Option<bool>,
    /// 3DS request for a card supplied as a token (`payment_method=pm_...` or
    /// `payment_method_data[card][token]=tok_...`). The raw-card arm carries the same
    /// parameter inside `payment_data`; the two are never set together.
    #[serde(
        rename = "payment_method_options[card][request_three_d_secure]",
        skip_serializing_if = "Option::is_none"
    )]
    pub token_request_three_d_secure: Option<Auth3ds>,
    /// The Stripe account ID that these funds are intended for
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_behalf_of: Option<String>,
    /// Only meaningful for MIT (merchant-initiated) payments: no customer is present to
    /// complete additional authentication, so fail outright instead of coming back as
    /// `requires_action`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_on_requires_action: Option<bool>,
    /// Present only on Account Funding Transactions (AFT).
    #[serde(flatten)]
    pub account_funding: Option<StripeAccountFundingData>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StripeMoneyServicesTransactionType {
    AccountFunding,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StripeDigitalAssetCategory {
    Stablecoin,
    BlockchainNative,
    Nft,
    OtherNonFiat,
}

impl From<common_enums::DigitalAssetCategory> for StripeDigitalAssetCategory {
    fn from(category: common_enums::DigitalAssetCategory) -> Self {
        match category {
            common_enums::DigitalAssetCategory::Stablecoin => Self::Stablecoin,
            common_enums::DigitalAssetCategory::BlockchainNative => Self::BlockchainNative,
            common_enums::DigitalAssetCategory::Nft => Self::Nft,
            common_enums::DigitalAssetCategory::OtherNonFiat => Self::OtherNonFiat,
        }
    }
}

/// Account Funding Transaction (AFT) fields, accepted only on
/// [`auth_headers::STRIPE_AFT_VERSION`]. The sender is the cardholder being charged and the
/// beneficiary is whoever owns the funds afterwards.
#[serde_with::skip_serializing_none]
#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripeAccountFundingData {
    #[serde(rename = "payment_details[money_services][transaction_type]")]
    pub transaction_type: StripeMoneyServicesTransactionType,
    #[serde(
        rename = "payment_details[money_services][account_funding][sender_details][given_name]"
    )]
    pub sender_given_name: Secret<String>,
    #[serde(rename = "payment_details[money_services][account_funding][sender_details][surname]")]
    pub sender_surname: Secret<String>,
    #[serde(rename = "payment_details[money_services][account_funding][sender_details][email]")]
    pub sender_email: Option<Email>,
    #[serde(rename = "payment_details[money_services][account_funding][sender_details][phone]")]
    pub sender_phone: Option<Secret<String>>,
    #[serde(
        rename = "payment_details[money_services][account_funding][sender_details][address][line1]"
    )]
    pub sender_address_line1: Option<Secret<String>>,
    #[serde(
        rename = "payment_details[money_services][account_funding][sender_details][address][line2]"
    )]
    pub sender_address_line2: Option<Secret<String>>,
    #[serde(
        rename = "payment_details[money_services][account_funding][sender_details][address][city]"
    )]
    pub sender_address_city: Option<Secret<String>>,
    #[serde(
        rename = "payment_details[money_services][account_funding][sender_details][address][state]"
    )]
    pub sender_address_state: Option<Secret<String>>,
    #[serde(
        rename = "payment_details[money_services][account_funding][sender_details][address][postal_code]"
    )]
    pub sender_address_postal_code: Option<Secret<String>>,
    #[serde(
        rename = "payment_details[money_services][account_funding][sender_details][address][country]"
    )]
    pub sender_address_country: Option<common_enums::CountryAlpha2>,
    #[serde(
        rename = "payment_details[money_services][account_funding][sender_details][date_of_birth][day]"
    )]
    pub sender_date_of_birth_day: Option<Secret<u8>>,
    #[serde(
        rename = "payment_details[money_services][account_funding][sender_details][date_of_birth][month]"
    )]
    pub sender_date_of_birth_month: Option<Secret<u8>>,
    #[serde(
        rename = "payment_details[money_services][account_funding][sender_details][date_of_birth][year]"
    )]
    pub sender_date_of_birth_year: Option<Secret<i32>>,
    #[serde(rename = "payment_details[money_services][beneficiary_details][given_name]")]
    pub beneficiary_given_name: Secret<String>,
    #[serde(rename = "payment_details[money_services][beneficiary_details][surname]")]
    pub beneficiary_surname: Secret<String>,
    #[serde(rename = "payment_details[money_services][beneficiary_details][email]")]
    pub beneficiary_email: Option<Email>,
    #[serde(rename = "payment_details[money_services][beneficiary_details][phone]")]
    pub beneficiary_phone: Option<Secret<String>>,
    #[serde(rename = "payment_details[money_services][beneficiary_details][address][line1]")]
    pub beneficiary_address_line1: Option<Secret<String>>,
    #[serde(rename = "payment_details[money_services][beneficiary_details][address][line2]")]
    pub beneficiary_address_line2: Option<Secret<String>>,
    #[serde(rename = "payment_details[money_services][beneficiary_details][address][city]")]
    pub beneficiary_address_city: Option<Secret<String>>,
    #[serde(rename = "payment_details[money_services][beneficiary_details][address][state]")]
    pub beneficiary_address_state: Option<Secret<String>>,
    #[serde(rename = "payment_details[money_services][beneficiary_details][address][postal_code]")]
    pub beneficiary_address_postal_code: Option<Secret<String>>,
    #[serde(rename = "payment_details[money_services][beneficiary_details][address][country]")]
    pub beneficiary_address_country: Option<common_enums::CountryAlpha2>,
    #[serde(rename = "payment_details[money_services][beneficiary_details][date_of_birth][day]")]
    pub beneficiary_date_of_birth_day: Option<Secret<u8>>,
    #[serde(rename = "payment_details[money_services][beneficiary_details][date_of_birth][month]")]
    pub beneficiary_date_of_birth_month: Option<Secret<u8>>,
    #[serde(rename = "payment_details[money_services][beneficiary_details][date_of_birth][year]")]
    pub beneficiary_date_of_birth_year: Option<Secret<i32>>,
    #[serde(rename = "payment_details[money_services][beneficiary_details][account_reference]")]
    pub beneficiary_account_reference: Option<Secret<String>>,
    /// Sits under the card options, not next to the other AFT fields.
    #[serde(
        rename = "payment_method_options[card][payment_details][money_services][account_funding][digital_asset_category]"
    )]
    pub digital_asset_category: Option<StripeDigitalAssetCategory>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct IntentCharges {
    pub application_fee_amount: Option<MinorUnit>,
    #[serde(
        rename = "transfer_data[destination]",
        skip_serializing_if = "Option::is_none"
    )]
    pub destination_account_id: Option<Secret<String>>,
}

/// Level 2 / Level 3 purchase data, flattened onto the payment intent body.
#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripeLineItemsData {
    #[serde(
        rename = "payment_details[customer_reference]",
        skip_serializing_if = "Option::is_none"
    )]
    pub customer_reference: Option<String>,
    #[serde(
        rename = "payment_details[order_reference]",
        skip_serializing_if = "Option::is_none"
    )]
    pub order_reference: Option<String>,
    #[serde(
        rename = "amount_details[shipping][from_postal_code]",
        skip_serializing_if = "Option::is_none"
    )]
    pub shipping_from_postal_code: Option<Secret<String>>,
    #[serde(
        rename = "amount_details[shipping][to_postal_code]",
        skip_serializing_if = "Option::is_none"
    )]
    pub shipping_to_postal_code: Option<Secret<String>>,
    #[serde(
        rename = "amount_details[shipping][amount]",
        skip_serializing_if = "Option::is_none"
    )]
    pub shipping_amount: Option<MinorUnit>,
    #[serde(
        rename = "amount_details[tax][total_tax_amount]",
        skip_serializing_if = "Option::is_none"
    )]
    pub order_tax_amount: Option<MinorUnit>,
    #[serde(
        rename = "amount_details[discount_amount]",
        skip_serializing_if = "Option::is_none"
    )]
    pub discount_amount: Option<MinorUnit>,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub line_items: Option<HashMap<String, String>>,
}

fn create_stripe_line_items_data(l2_l3_data: Option<&L2L3Data>) -> Option<StripeLineItemsData> {
    l2_l3_data.map(|data| {
        // Stripe takes tax either at order level or at line-item level, never both.
        let (line_items, order_tax_amount) = data.get_order_details().map_or(
            (None, data.get_order_tax_amount()),
            |order_details| {
                if order_details.is_empty() {
                    return (None, data.get_order_tax_amount());
                }
                let mut items_map = HashMap::new();
                let mut has_line_item_tax = false;

                for (index, order_item) in order_details.iter().enumerate() {
                    items_map.insert(
                        format!("amount_details[line_items][{index}][product_name]"),
                        order_item.product_name.clone(),
                    );
                    items_map.insert(
                        format!("amount_details[line_items][{index}][unit_cost]"),
                        order_item.amount.get_amount_as_i64().to_string(),
                    );
                    items_map.insert(
                        format!("amount_details[line_items][{index}][quantity]"),
                        order_item.quantity.to_string(),
                    );
                    if let Some(product_code) = order_item.product_id.as_ref() {
                        items_map.insert(
                            format!("amount_details[line_items][{index}][product_code]"),
                            product_code.clone(),
                        );
                    }
                    if let Some(tax_amount) = order_item.total_tax_amount.as_ref() {
                        has_line_item_tax = true;
                        items_map.insert(
                            format!("amount_details[line_items][{index}][tax][total_tax_amount]"),
                            tax_amount.get_amount_as_i64().to_string(),
                        );
                    }
                    if let Some(unit_of_measure) = order_item.unit_of_measure.as_ref() {
                        items_map.insert(
                            format!("amount_details[line_items][{index}][unit_of_measure]"),
                            unit_of_measure.clone(),
                        );
                    }
                    if let Some(line_discount) = order_item.unit_discount_amount.as_ref() {
                        items_map.insert(
                            format!("amount_details[line_items][{index}][discount_amount]"),
                            line_discount.get_amount_as_i64().to_string(),
                        );
                    }
                    if let Some(commodity_code) = order_item.commodity_code.as_ref() {
                        items_map.insert(
                            format!("amount_details[line_items][{index}][payment_method_options][card][commodity_code]"),
                            commodity_code.clone(),
                        );
                    }
                }

                let order_tax = if has_line_item_tax {
                    None
                } else {
                    data.get_order_tax_amount()
                };
                (Some(items_map), order_tax)
            },
        );

        StripeLineItemsData {
            customer_reference: data
                .get_customer_id()
                .map(|id| id.get_string_repr().to_string()),
            order_reference: data.get_merchant_order_reference_id(),
            shipping_from_postal_code: data.get_shipping_origin_zip(),
            shipping_to_postal_code: data.get_shipping_zip(),
            shipping_amount: data.get_shipping_cost(),
            order_tax_amount,
            discount_amount: data.get_discount_amount(),
            line_items,
        }
    })
}

// Field rename is required only in case of serialization as it is passed in the request to the connector.
// Deserialization is happening only in case of webhooks, where fields name should be used as defined in the struct.
// Whenever adding new fields, Please ensure it doesn't break the webhook flow
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct StripeMetadata {
    // merchant_reference_id
    #[serde(rename(serialize = "metadata[order_id]"))]
    pub order_id: Option<String>,
    // to check whether the order_id is refund_id or payment_id
    // before deployment, order id is set to payment_id in refunds but now it is set as refund_id
    // it is set as string instead of bool because stripe pass it as string even if we set it as bool
    #[serde(rename(serialize = "metadata[is_refund_id_as_reference]"))]
    pub is_refund_id_as_reference: Option<String>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct SetupMandateRequest<
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
> {
    pub confirm: bool,
    pub usage: Option<common_enums::FutureUsage>,
    pub customer: Option<Secret<String>>,
    pub off_session: Option<bool>,
    pub return_url: Option<String>,
    // Reusing a previously tokenized/saved Stripe PaymentMethod (PaymentMethodData::PaymentMethodToken)
    // goes through `payment_method` (Stripe's top-level "use this existing PM" field) instead --
    // mirrors PaymentIntentRequest, which already supports both paths.
    pub payment_method: Option<Secret<String>>,
    #[serde(flatten)]
    pub payment_data: Option<StripePaymentMethodData<T>>,
    pub payment_method_options: Option<StripePaymentMethodOptions>, // For mandate txns using network_txns_id, needs to be validated
    #[serde(flatten)]
    pub meta_data: Option<HashMap<String, String>>,
    #[serde(rename = "payment_method_types[0]")]
    pub payment_method_types: Option<StripePaymentMethodType>,
    #[serde(rename = "expand[0]")]
    pub expand: Option<ExpandableObjects>,
    #[serde(flatten)]
    pub browser_info: Option<StripeBrowserInformation>,
    #[serde(rename = "payment_method_options[card][moto]")]
    pub moto: Option<bool>,
    /// The Stripe account ID that these funds are intended for
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_behalf_of: Option<String>,
    /// Billing details sent inline with the payment method data. Not sent for a tokenized
    /// payment method, which already holds its billing details
    #[serde(flatten)]
    pub billing: Option<StripeBillingAddress>,
    /// Customer acceptance, so Stripe creates the mandate along with the SetupIntent
    #[serde(flatten)]
    pub setup_mandate_details: Option<StripeMandateRequest>,
    /// Currency of the future Klarna payments; Stripe requires it when it cannot be inferred
    /// from the billing country
    #[serde(
        rename = "payment_method_options[klarna][currency]",
        skip_serializing_if = "Option::is_none"
    )]
    pub klarna_currency: Option<common_enums::Currency>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum StripePaymentMethodAuthType {
    External3ds(StripeExternalThreeDsData),
    Request3ds {
        #[serde(rename = "payment_method_options[card][request_three_d_secure]")]
        payment_method_auth_type: Auth3ds,
    },
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripeCardData<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> {
    #[serde(rename = "payment_method_data[type]")]
    pub payment_method_data_type: StripePaymentMethodType,
    #[serde(rename = "payment_method_data[card][number]")]
    pub payment_method_data_card_number: RawCardNumber<T>,
    #[serde(rename = "payment_method_data[card][exp_month]")]
    pub payment_method_data_card_exp_month: Secret<String>,
    #[serde(rename = "payment_method_data[card][exp_year]")]
    pub payment_method_data_card_exp_year: Secret<String>,
    #[serde(rename = "payment_method_data[card][cvc]")]
    pub payment_method_data_card_cvc: Option<Secret<String>>,
    #[serde(flatten)]
    pub payment_method_auth_type: Option<StripePaymentMethodAuthType>,
    #[serde(rename = "payment_method_options[card][network]")]
    pub payment_method_data_card_preferred_network: Option<StripeCardNetwork>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "payment_method_options[card][request_incremental_authorization]")]
    pub request_incremental_authorization: Option<StripeRequestIncrementalAuthorization>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "payment_method_options[card][request_extended_authorization]")]
    request_extended_authorization: Option<StripeRequestExtendedAuthorization>,
    #[serde(rename = "payment_method_options[card][request_overcapture]")]
    pub request_overcapture: Option<StripeRequestOvercaptureBool>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripeCardNetworkTransactionIdData {
    #[serde(rename = "payment_method_data[type]")]
    pub payment_method_data_type: StripePaymentMethodType,
    #[serde(rename = "payment_method_data[card][number]")]
    pub payment_method_data_card_number: CardNumber,
    #[serde(rename = "payment_method_data[card][exp_month]")]
    pub payment_method_data_card_exp_month: Secret<String>,
    #[serde(rename = "payment_method_data[card][exp_year]")]
    pub payment_method_data_card_exp_year: Secret<String>,
    #[serde(rename = "payment_method_data[card][cvc]")]
    pub payment_method_data_card_cvc: Option<Secret<String>>,
    #[serde(rename = "payment_method_options[card][request_three_d_secure]")]
    pub payment_method_auth_type: Option<Auth3ds>,
    #[serde(rename = "payment_method_options[card][network]")]
    pub payment_method_data_card_preferred_network: Option<StripeCardNetwork>,
    #[serde(rename = "payment_method_options[card][request_overcapture]")]
    pub request_overcapture: Option<StripeRequestOvercaptureBool>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StripeRequestIncrementalAuthorization {
    IfAvailable,
    Never,
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize, Clone)]
#[serde(rename_all = "snake_case")]
pub enum StripeRequestExtendedAuthorization {
    IfAvailable,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StripeRequestOvercaptureBool {
    IfAvailable,
}

/// Stripe's fields for a cardholder authentication completed outside Stripe.
/// Reference: https://docs.stripe.com/payments/3d-secure/authentication-flow#external-three-ds
#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripeExternalThreeDsData {
    #[serde(
        skip_serializing_if = "Option::is_none",
        rename = "payment_method_options[card][three_d_secure][version]"
    )]
    pub three_ds_version: Option<String>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        rename = "payment_method_options[card][three_d_secure][electronic_commerce_indicator]"
    )]
    pub electronic_commerce_indicator: Option<String>,
    #[serde(rename = "payment_method_options[card][three_d_secure][cryptogram]")]
    pub cryptogram: Secret<String>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        rename = "payment_method_options[card][three_d_secure][transaction_id]"
    )]
    pub transaction_id: Option<String>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        rename = "payment_method_options[card][three_d_secure][ares_trans_status]"
    )]
    pub ares_trans_status: Option<common_enums::TransactionStatus>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        rename = "payment_method_options[card][three_d_secure][exemption_indicator]"
    )]
    pub exemption_indicator: Option<StripeThreeDsExemptionIndicator>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StripeThreeDsExemptionIndicator {
    LowRisk,
}

fn get_external_three_ds_error_on_requires_action<
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
>(
    payment_data: Option<&StripePaymentMethodData<T>>,
) -> Option<bool> {
    matches!(
        payment_data,
        Some(StripePaymentMethodData::Card(StripeCardData {
            payment_method_auth_type: Some(StripePaymentMethodAuthType::External3ds(_)),
            ..
        }))
    )
    .then_some(true)
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripePayLaterData {
    #[serde(rename = "payment_method_data[type]")]
    pub payment_method_data_type: StripePaymentMethodType,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct TokenRequest<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> {
    #[serde(flatten)]
    pub token_data: StripePaymentMethodData<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ip: Option<Secret<String, pii::IpAddress>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
}

#[derive(Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct StripeTokenResponse {
    pub id: Secret<String>,
    pub object: String,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct CreateConnectorCustomerRequest {
    pub description: Option<String>,
    pub email: Option<Email>,
    pub phone: Option<Secret<String>>,
    pub name: Option<Secret<String>>,
    pub source: Option<Secret<String>>,
}

#[derive(Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct CreateConnectorCustomerResponse {
    pub id: String,
    pub description: Option<String>,
    pub email: Option<Email>,
    pub phone: Option<Secret<String>>,
    pub name: Option<Secret<String>>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct ChargesRequest {
    pub amount: MinorUnit,
    pub currency: String,
    pub customer: Secret<String>,
    pub source: Secret<String>,
    #[serde(flatten)]
    pub meta_data: Option<HashMap<String, String>>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct ChargesResponse {
    pub id: String,
    pub amount: MinorUnit,
    pub amount_captured: MinorUnit,
    pub currency: String,
    pub status: StripePaymentStatus,
    pub source: StripeSourceResponse,
    pub failure_code: Option<String>,
    pub failure_message: Option<String>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum StripeBankName {
    Eps {
        #[serde(rename = "payment_method_data[eps][bank]")]
        bank_name: Option<StripeBankNames>,
    },
    Ideal {
        #[serde(rename = "payment_method_data[ideal][bank]")]
        ideal_bank_name: Option<StripeBankNames>,
    },
    Przelewy24 {
        #[serde(rename = "payment_method_data[p24][bank]")]
        bank_name: Option<StripeBankNames>,
    },
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum StripeBankRedirectData {
    StripeGiropay(Box<StripeGiropay>),
    StripeIdeal(Box<StripeIdeal>),
    StripeBancontactCard(Box<StripeBancontactCard>),
    StripePrezelewy24(Box<StripePrezelewy24>),
    StripeEps(Box<StripeEps>),
    StripeBlik(Box<StripeBlik>),
    StripeOnlineBankingFpx(Box<StripeOnlineBankingFpx>),
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripeGiropay {
    #[serde(rename = "payment_method_data[type]")]
    pub payment_method_data_type: StripePaymentMethodType,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripeIdeal {
    #[serde(rename = "payment_method_data[type]")]
    pub payment_method_data_type: StripePaymentMethodType,
    #[serde(rename = "payment_method_data[ideal][bank]")]
    ideal_bank_name: Option<StripeBankNames>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripeBancontactCard {
    #[serde(rename = "payment_method_data[type]")]
    pub payment_method_data_type: StripePaymentMethodType,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripePrezelewy24 {
    #[serde(rename = "payment_method_data[type]")]
    pub payment_method_data_type: StripePaymentMethodType,
    #[serde(rename = "payment_method_data[p24][bank]")]
    bank_name: Option<StripeBankNames>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripeEps {
    #[serde(rename = "payment_method_data[type]")]
    pub payment_method_data_type: StripePaymentMethodType,
    #[serde(rename = "payment_method_data[eps][bank]")]
    bank_name: Option<StripeBankNames>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripeBlik {
    #[serde(rename = "payment_method_data[type]")]
    pub payment_method_data_type: StripePaymentMethodType,
    #[serde(rename = "payment_method_options[blik][code]")]
    pub code: Secret<String>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripeOnlineBankingFpx {
    #[serde(rename = "payment_method_data[type]")]
    pub payment_method_data_type: StripePaymentMethodType,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct AchTransferData {
    #[serde(rename = "payment_method_data[type]")]
    pub payment_method_data_type: StripePaymentMethodType,
    #[serde(rename = "payment_method_options[customer_balance][bank_transfer][type]")]
    pub bank_transfer_type: StripeCreditTransferTypes,
    #[serde(rename = "payment_method_types[0]")]
    pub payment_method_type: StripePaymentMethodType,
    #[serde(rename = "payment_method_options[customer_balance][funding_type]")]
    pub balance_funding_type: BankTransferType,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct MultibancoTransferData {
    #[serde(rename = "payment_method_data[type]")]
    pub payment_method_data_type: StripeCreditTransferTypes,
    #[serde(rename = "payment_method_types[0]")]
    pub payment_method_type: StripeCreditTransferTypes,
    #[serde(rename = "payment_method_data[billing_details][email]")]
    pub email: Email,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct BacsBankTransferData {
    #[serde(rename = "payment_method_data[type]")]
    pub payment_method_data_type: StripePaymentMethodType,
    #[serde(rename = "payment_method_options[customer_balance][bank_transfer][type]")]
    pub bank_transfer_type: BankTransferType,
    #[serde(rename = "payment_method_options[customer_balance][funding_type]")]
    pub balance_funding_type: BankTransferType,
    #[serde(rename = "payment_method_types[0]")]
    pub payment_method_type: StripePaymentMethodType,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct SepaBankTransferData {
    #[serde(rename = "payment_method_data[type]")]
    pub payment_method_data_type: StripePaymentMethodType,
    #[serde(rename = "payment_method_options[customer_balance][bank_transfer][type]")]
    pub bank_transfer_type: BankTransferType,
    #[serde(rename = "payment_method_options[customer_balance][funding_type]")]
    pub balance_funding_type: BankTransferType,
    #[serde(rename = "payment_method_types[0]")]
    pub payment_method_type: StripePaymentMethodType,
    #[serde(
        rename = "payment_method_options[customer_balance][bank_transfer][eu_bank_transfer][country]"
    )]
    pub country: common_enums::CountryAlpha2,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum StripeCreditTransferSourceRequest {
    AchBankTransfer(AchCreditTransferSourceRequest),
    MultibancoBankTransfer(MultibancoCreditTransferSourceRequest),
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct AchCreditTransferSourceRequest {
    #[serde(rename = "type")]
    pub transfer_type: StripeCreditTransferTypes,
    #[serde(flatten)]
    pub payment_method_data: AchTransferData,
    pub currency: common_enums::Currency,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct MultibancoCreditTransferSourceRequest {
    #[serde(rename = "type")]
    pub transfer_type: StripeCreditTransferTypes,
    #[serde(flatten)]
    pub payment_method_data: MultibancoTransferData,
    pub currency: common_enums::Currency,
    pub amount: Option<MinorUnit>,
    #[serde(rename = "redirect[return_url]")]
    pub return_url: Option<String>,
}

// Remove untagged when Deserialize is added
#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum StripePaymentMethodData<
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
> {
    CardToken(StripeCardToken<T>),
    KlarnaToken(StripeKlarnaToken),
    CardTokenPayment(StripeCardTokenPayment),
    Card(StripeCardData<T>),
    CardNetworkTransactionId(StripeCardNetworkTransactionIdData),
    PayLater(StripePayLaterData),
    Wallet(StripeWallet),
    BankRedirect(StripeBankRedirectData),
    BankDebit(StripeBankDebitData),
    BankTransfer(StripeBankTransferData),
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, Default, Eq, PartialEq, Serialize)]
pub struct StripeBillingAddressCardToken {
    #[serde(rename = "billing_details[name]")]
    pub name: Option<Secret<String>>,
    #[serde(rename = "billing_details[email]")]
    pub email: Option<Email>,
    #[serde(rename = "billing_details[phone]")]
    pub phone: Option<Secret<String>>,
    #[serde(rename = "billing_details[address][line1]")]
    pub address_line1: Option<Secret<String>>,
    #[serde(rename = "billing_details[address][line2]")]
    pub address_line2: Option<Secret<String>>,
    #[serde(rename = "billing_details[address][state]")]
    pub state: Option<Secret<String>>,
    #[serde(rename = "billing_details[address][city]")]
    pub city: Option<Secret<String>>,
    #[serde(rename = "billing_details[address][postal_code]")]
    pub zip_code: Option<Secret<String>>,
    #[serde(rename = "billing_details[address][country]")]
    pub country: Option<common_enums::CountryAlpha2>,
}

// Struct to call the Stripe tokens API to create a PSP token for the card details provided.
#[serde_with::skip_serializing_none]
#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripeCardToken<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> {
    #[serde(rename = "type")]
    pub payment_method_type: Option<StripePaymentMethodType>,
    #[serde(rename = "card[number]")]
    pub token_card_number: RawCardNumber<T>,
    #[serde(rename = "card[exp_month]")]
    pub token_card_exp_month: Secret<String>,
    #[serde(rename = "card[exp_year]")]
    pub token_card_exp_year: Secret<String>,
    /// `None` for cards with no CVC (`CardWithNoCvc`, network-transaction-id card-on-file):
    /// `card[cvc]` is then left out of the body entirely, which Stripe documents as optional.
    #[serde(rename = "card[cvc]", skip_serializing_if = "Option::is_none")]
    pub token_card_cvc: Option<Secret<String>>,
    #[serde(flatten)]
    pub billing: StripeBillingAddressCardToken,
}

/// Request body that creates a Klarna PaymentMethod (`POST /v1/payment_methods`, returns a
/// `pm_...`): `type=klarna` plus the billing details. `POST /v1/tokens` does not support Klarna,
/// so every Klarna tokenization goes through this body, with or without a split payment.
#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripeKlarnaToken {
    #[serde(rename = "type")]
    pub payment_method_type: StripePaymentMethodType,
    #[serde(flatten)]
    pub billing: StripeBillingAddressCardToken,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripeCardTokenPayment {
    #[serde(rename = "payment_method_data[type]")]
    pub payment_method_data_type: StripePaymentMethodType,
    #[serde(rename = "payment_method_data[card][token]")]
    pub token: Secret<String>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "payment_method_data[type]")]
pub enum BankDebitData {
    #[serde(rename = "us_bank_account")]
    Ach {
        #[serde(rename = "payment_method_data[us_bank_account][account_holder_type]")]
        account_holder_type: String,
        #[serde(rename = "payment_method_data[us_bank_account][account_number]")]
        account_number: Secret<String>,
        #[serde(rename = "payment_method_data[us_bank_account][routing_number]")]
        routing_number: Secret<String>,
    },
    #[serde(rename = "sepa_debit")]
    Sepa {
        #[serde(rename = "payment_method_data[sepa_debit][iban]")]
        iban: Secret<String>,
    },
    #[serde(rename = "au_becs_debit")]
    Becs {
        #[serde(rename = "payment_method_data[au_becs_debit][account_number]")]
        account_number: Secret<String>,
        #[serde(rename = "payment_method_data[au_becs_debit][bsb_number]")]
        bsb_number: Secret<String>,
    },
    #[serde(rename = "bacs_debit")]
    Bacs {
        #[serde(rename = "payment_method_data[bacs_debit][account_number]")]
        account_number: Secret<String>,
        #[serde(rename = "payment_method_data[bacs_debit][sort_code]")]
        sort_code: Secret<String>,
    },
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripeBankDebitData {
    #[serde(flatten)]
    pub bank_specific_data: Option<BankDebitData>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct BankTransferData {
    pub email: Email,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum StripeBankTransferData {
    AchBankTransfer(Box<AchTransferData>),
    SepaBankTransfer(Box<SepaBankTransferData>),
    BacsBankTransfers(Box<BacsBankTransferData>),
    MultibancoBankTransfers(Box<MultibancoTransferData>),
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum StripeWallet {
    ApplepayToken(StripeApplePay),
    GooglepayToken(GooglePayToken),
    ApplepayPayment(ApplepayPayment),
    AmazonpayPayment(AmazonpayPayment),
    WechatpayPayment(WechatpayPayment),
    AlipayPayment(AlipayPayment),
    Cashapp(CashappPayment),
    RevolutPay(RevolutpayPayment),
    ApplePayPredecryptToken(Box<StripeApplePayPredecrypt>),
    GooglePayPredecryptToken(Box<StripeGooglePayPredecrypt>),
    WalletNetworkTokenPayment(Box<StripeWalletNetworkTokenPayment>),
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripeApplePayPredecrypt {
    #[serde(rename = "card[number]")]
    number: CardNumber,
    #[serde(rename = "card[exp_year]")]
    exp_year: Secret<String>,
    #[serde(rename = "card[exp_month]")]
    exp_month: Secret<String>,
    #[serde(rename = "card[cryptogram]")]
    cryptogram: Secret<String>,
    #[serde(rename = "card[eci]")]
    eci: Option<String>,
    #[serde(rename = "card[tokenization_method]")]
    tokenization_method: String,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripeGooglePayPredecrypt {
    #[serde(rename = "card[number]")]
    number: CardNumber,
    #[serde(rename = "card[exp_year]")]
    exp_year: Secret<String>,
    #[serde(rename = "card[exp_month]")]
    exp_month: Secret<String>,
    #[serde(rename = "card[cryptogram]")]
    cryptogram: Secret<String>,
    #[serde(rename = "card[eci]")]
    eci: Option<String>,
    #[serde(rename = "card[tokenization_method]")]
    tokenization_method: String,
}

/// Pre-decrypted wallet (Apple Pay / Google Pay) token sent as a network token directly in the
/// payment intent or setup intent, used when the payment is not made via a single-use token.
#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripeWalletNetworkTokenPayment {
    #[serde(rename = "payment_method_data[type]")]
    payment_method_data_type: StripePaymentMethodType,
    #[serde(rename = "payment_method_data[card][exp_month]")]
    exp_month: Secret<String>,
    #[serde(rename = "payment_method_data[card][exp_year]")]
    exp_year: Secret<String>,
    #[serde(rename = "payment_method_data[card][last4]")]
    last4: String,
    #[serde(rename = "payment_method_data[card][network_token][number]")]
    network_token_number: CardNumber,
    #[serde(rename = "payment_method_data[card][network_token][exp_month]")]
    network_token_exp_month: Secret<String>,
    #[serde(rename = "payment_method_data[card][network_token][exp_year]")]
    network_token_exp_year: Secret<String>,
    #[serde(rename = "payment_method_data[card][network_token][tokenization_method]")]
    tokenization_method: String,
    #[serde(rename = "payment_method_options[card][network_token][cryptogram]")]
    cryptogram: Secret<String>,
    #[serde(rename = "payment_method_options[card][network_token][electronic_commerce_indicator]")]
    eci: Option<String>,
}

impl From<&payment_method_data::ApplePayDecryptedData> for StripeWalletNetworkTokenPayment {
    fn from(decrypt_data: &payment_method_data::ApplePayDecryptedData) -> Self {
        let expiry_year_4_digit = decrypt_data.get_four_digit_expiry_year();
        Self {
            payment_method_data_type: StripePaymentMethodType::Card,
            exp_month: decrypt_data.application_expiration_month.clone(),
            exp_year: expiry_year_4_digit.clone(),
            last4: decrypt_data.application_primary_account_number.get_last4(),
            network_token_number: decrypt_data.application_primary_account_number.clone(),
            network_token_exp_month: decrypt_data.application_expiration_month.clone(),
            network_token_exp_year: expiry_year_4_digit,
            tokenization_method: APPLE_PAY_TOKENIZATION_METHOD.to_string(),
            cryptogram: decrypt_data.payment_data.online_payment_cryptogram.clone(),
            eci: get_stripe_wallet_eci(decrypt_data.payment_data.eci_indicator.as_ref()),
        }
    }
}

impl StripeWalletNetworkTokenPayment {
    /// Returns `None` when the decrypted Google Pay token has no cryptogram (PAN_ONLY); such
    /// tokens are sent as a regular card.
    fn try_from_google_pay_decrypted_data(
        decrypt_data: &payment_method_data::GooglePayDecryptedData,
        tokenization_method: &str,
    ) -> Result<Option<Self>, error_stack::Report<IntegrationError>> {
        let Some(cryptogram) = decrypt_data.cryptogram.clone() else {
            return Ok(None);
        };
        let expiry_year_4_digit = decrypt_data
            .get_four_digit_expiry_year()
            .change_context(IntegrationError::InvalidDataFormat {
            field_name: "google_pay_decrypted_data.card_exp_year",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "the decrypted google pay expiry year could not be normalized to four digits"
                        .to_string(),
                ),
                suggested_action: Some(
                    "send card_exp_year as a two or four digit year".to_string(),
                ),
                doc_url: None,
            },
        })?;
        Ok(Some(Self {
            payment_method_data_type: StripePaymentMethodType::Card,
            exp_month: decrypt_data.card_exp_month.clone(),
            exp_year: expiry_year_4_digit.clone(),
            last4: decrypt_data.application_primary_account_number.get_last4(),
            network_token_number: decrypt_data.application_primary_account_number.clone(),
            network_token_exp_month: decrypt_data.card_exp_month.clone(),
            network_token_exp_year: expiry_year_4_digit,
            tokenization_method: tokenization_method.to_string(),
            cryptogram,
            eci: get_stripe_wallet_eci(decrypt_data.eci_indicator.as_ref()),
        }))
    }
}

/// Returns the pre-decrypted wallet (Apple Pay / Google Pay) data as network token payment
/// method data for a PaymentIntent / SetupIntent, used when the payment is not made via a
/// single-use token. Returns `None` if the payment method is not a decrypted Apple Pay /
/// Google Pay wallet, or if it is a Google Pay token without a cryptogram (sent as a regular
/// card).
///
/// Only an AFT tells Stripe that Google Pay did not authenticate the cardholder; every other
/// payment keeps sending a device token.
fn get_wallet_network_token_payment_data<
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
>(
    payment_method_data: &PaymentMethodData<T>,
    is_account_funding_transaction: bool,
) -> Result<Option<StripePaymentMethodData<T>>, error_stack::Report<IntegrationError>> {
    let network_token_payment = match payment_method_data {
        PaymentMethodData::Wallet(WalletData::ApplePay(applepay_data)) => applepay_data
            .payment_data
            .get_decrypted_apple_pay_payment_data_optional()
            .map(StripeWalletNetworkTokenPayment::from),
        PaymentMethodData::Wallet(WalletData::GooglePay(gpay_data)) => {
            match &gpay_data.tokenization_data {
                payment_method_data::GpayTokenizationData::Decrypted(decrypt_data) => {
                    let is_unauthenticated = gpay_data
                        .info
                        .assurance_details
                        .as_ref()
                        .is_some_and(|details| !details.card_holder_authenticated);
                    StripeWalletNetworkTokenPayment::try_from_google_pay_decrypted_data(
                        decrypt_data,
                        if is_account_funding_transaction && is_unauthenticated {
                            GOOGLE_PAY_ECOMMERCE_TOKENIZATION_METHOD
                        } else {
                            GOOGLE_PAY_DPAN_TOKENIZATION_METHOD
                        },
                    )?
                }
                payment_method_data::GpayTokenizationData::Encrypted(_) => None,
            }
        }
        _ => None,
    };
    Ok(network_token_payment.map(|network_token_payment| {
        StripePaymentMethodData::Wallet(StripeWallet::WalletNetworkTokenPayment(Box::new(
            network_token_payment,
        )))
    }))
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripeApplePay {
    pub pk_token: Secret<String>,
    pub pk_token_instrument_name: String,
    pub pk_token_payment_network: String,
    pub pk_token_transaction_id: Secret<String>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct GooglePayToken {
    #[serde(rename = "payment_method_data[type]")]
    pub payment_type: StripePaymentMethodType,
    #[serde(rename = "payment_method_data[card][token]")]
    pub token: Secret<String>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct ApplepayPayment {
    #[serde(rename = "payment_method_data[card][token]")]
    pub token: Secret<String>,
    #[serde(rename = "payment_method_data[type]")]
    pub payment_method_types: StripePaymentMethodType,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct AmazonpayPayment {
    #[serde(rename = "payment_method_data[type]")]
    pub payment_method_types: StripePaymentMethodType,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct RevolutpayPayment {
    #[serde(rename = "payment_method_data[type]")]
    pub payment_method_types: StripePaymentMethodType,
}
#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct AlipayPayment {
    #[serde(rename = "payment_method_data[type]")]
    pub payment_method_data_type: StripePaymentMethodType,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct CashappPayment {
    #[serde(rename = "payment_method_data[type]")]
    pub payment_method_data_type: StripePaymentMethodType,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct WechatpayPayment {
    #[serde(rename = "payment_method_data[type]")]
    pub payment_method_data_type: StripePaymentMethodType,
    #[serde(rename = "payment_method_options[wechat_pay][client]")]
    pub client: WechatClient,
}

#[derive(Debug, Eq, PartialEq, Serialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum WechatClient {
    Web,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct GooglepayPayment {
    #[serde(rename = "payment_method_data[card][token]")]
    pub token: Secret<String>,
    #[serde(rename = "payment_method_data[type]")]
    pub payment_method_types: StripePaymentMethodType,
}

// All supported payment_method_types in stripe
// This enum goes in payment_method_types[] field in stripe request body
// https://stripe.com/docs/api/payment_intents/create#create_payment_intent-payment_method_types
#[derive(Eq, PartialEq, Serialize, Clone, Debug, Copy)]
#[serde(rename_all = "snake_case")]
pub enum StripePaymentMethodType {
    Affirm,
    AfterpayClearpay,
    Alipay,
    Alma,
    #[serde(rename = "amazon_pay")]
    AmazonPay,
    #[serde(rename = "au_becs_debit")]
    Becs,
    #[serde(rename = "bacs_debit")]
    Bacs,
    Bancontact,
    Blik,
    Card,
    CustomerBalance,
    Eps,
    Giropay,
    Ideal,
    Klarna,
    #[serde(rename = "p24")]
    Przelewy24,
    #[serde(rename = "sepa_debit")]
    Sepa,
    Sofort,
    #[serde(rename = "us_bank_account")]
    Ach,
    #[serde(rename = "wechat_pay")]
    Wechatpay,
    #[serde(rename = "cashapp")]
    Cashapp,
    RevolutPay,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
#[allow(dead_code)]
pub enum StripeCreditTransferTypes {
    #[serde(rename = "us_bank_transfer")]
    AchCreditTransfer,
    Multibanco,
    Blik,
}

impl TryFrom<common_enums::PaymentMethodType> for StripePaymentMethodType {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(value: common_enums::PaymentMethodType) -> Result<Self, Self::Error> {
        match value {
            common_enums::PaymentMethodType::Card => Ok(Self::Card),
            common_enums::PaymentMethodType::Klarna => Ok(Self::Klarna),
            common_enums::PaymentMethodType::Affirm => Ok(Self::Affirm),
            common_enums::PaymentMethodType::AfterpayClearpay => Ok(Self::AfterpayClearpay),
            common_enums::PaymentMethodType::Alma => Ok(Self::Alma),
            common_enums::PaymentMethodType::Eps => Ok(Self::Eps),
            common_enums::PaymentMethodType::Giropay => Ok(Self::Giropay),
            common_enums::PaymentMethodType::Ideal => Ok(Self::Ideal),
            common_enums::PaymentMethodType::Sofort => Ok(Self::Sofort),
            common_enums::PaymentMethodType::AmazonPay => Ok(Self::AmazonPay),
            common_enums::PaymentMethodType::ApplePay => Ok(Self::Card),
            common_enums::PaymentMethodType::Ach => Ok(Self::Ach),
            common_enums::PaymentMethodType::Sepa => Ok(Self::Sepa),
            common_enums::PaymentMethodType::Becs => Ok(Self::Becs),
            common_enums::PaymentMethodType::Bacs => Ok(Self::Bacs),
            common_enums::PaymentMethodType::BancontactCard => Ok(Self::Bancontact),
            common_enums::PaymentMethodType::WeChatPay
            | common_enums::PaymentMethodType::WeChatPayQr => Ok(Self::Wechatpay),
            common_enums::PaymentMethodType::Blik => Ok(Self::Blik),
            common_enums::PaymentMethodType::AliPay => Ok(Self::Alipay),
            common_enums::PaymentMethodType::Przelewy24 => Ok(Self::Przelewy24),
            common_enums::PaymentMethodType::RevolutPay => Ok(Self::RevolutPay),
            // Stripe expects PMT as Card for Recurring Mandates Payments
            common_enums::PaymentMethodType::GooglePay => Ok(Self::Card),
            common_enums::PaymentMethodType::Boleto
            | common_enums::PaymentMethodType::CardRedirect
            | common_enums::PaymentMethodType::CryptoCurrency
            | common_enums::PaymentMethodType::Multibanco
            | common_enums::PaymentMethodType::OnlineBankingFpx
            | common_enums::PaymentMethodType::Paypal
            | common_enums::PaymentMethodType::Pix
            | common_enums::PaymentMethodType::UpiCollect
            | common_enums::PaymentMethodType::UpiIntent
            | common_enums::PaymentMethodType::UpiQr
            | common_enums::PaymentMethodType::Cashapp
            | common_enums::PaymentMethodType::Bluecode
            | common_enums::PaymentMethodType::SepaGuaranteedDebit
            | common_enums::PaymentMethodType::Oxxo => Err(IntegrationError::NotImplemented(
                get_unimplemented_payment_method_error_message("stripe"),
                Default::default(),
            )
            .into()),
            common_enums::PaymentMethodType::AliPayHk
            | common_enums::PaymentMethodType::Atome
            | common_enums::PaymentMethodType::Bizum
            | common_enums::PaymentMethodType::ClassicReward
            | common_enums::PaymentMethodType::Dana
            | common_enums::PaymentMethodType::LinePay
            | common_enums::PaymentMethodType::DirectCarrierBilling
            | common_enums::PaymentMethodType::Efecty
            | common_enums::PaymentMethodType::Eft
            | common_enums::PaymentMethodType::Evoucher
            | common_enums::PaymentMethodType::GoPay
            | common_enums::PaymentMethodType::Gcash
            | common_enums::PaymentMethodType::Interac
            | common_enums::PaymentMethodType::KakaoPay
            | common_enums::PaymentMethodType::LocalBankRedirect
            | common_enums::PaymentMethodType::MbWay
            | common_enums::PaymentMethodType::MobilePay
            | common_enums::PaymentMethodType::Momo
            | common_enums::PaymentMethodType::MomoAtm
            | common_enums::PaymentMethodType::OnlineBankingThailand
            | common_enums::PaymentMethodType::OnlineBankingCzechRepublic
            | common_enums::PaymentMethodType::OnlineBankingFinland
            | common_enums::PaymentMethodType::OnlineBankingPoland
            | common_enums::PaymentMethodType::OnlineBankingSlovakia
            | common_enums::PaymentMethodType::OpenBankingUk
            | common_enums::PaymentMethodType::OpenBanking
            | common_enums::PaymentMethodType::OpenBankingPIS
            | common_enums::PaymentMethodType::PagoEfectivo
            | common_enums::PaymentMethodType::PayBright
            | common_enums::PaymentMethodType::Pse
            | common_enums::PaymentMethodType::PeachEft
            | common_enums::PaymentMethodType::RedCompra
            | common_enums::PaymentMethodType::RedPagos
            | common_enums::PaymentMethodType::SamsungPay
            | common_enums::PaymentMethodType::Swish
            | common_enums::PaymentMethodType::TouchNGo
            | common_enums::PaymentMethodType::Trustly
            | common_enums::PaymentMethodType::Twint
            | common_enums::PaymentMethodType::Vipps
            | common_enums::PaymentMethodType::Venmo
            | common_enums::PaymentMethodType::Alfamart
            | common_enums::PaymentMethodType::BcaBankTransfer
            | common_enums::PaymentMethodType::BniVa
            | common_enums::PaymentMethodType::CimbVa
            | common_enums::PaymentMethodType::BriVa
            | common_enums::PaymentMethodType::DanamonVa
            | common_enums::PaymentMethodType::Indomaret
            | common_enums::PaymentMethodType::MandiriVa
            | common_enums::PaymentMethodType::PermataBankTransfer
            | common_enums::PaymentMethodType::PaySafeCard
            | common_enums::PaymentMethodType::Paze
            | common_enums::PaymentMethodType::Givex
            | common_enums::PaymentMethodType::Benefit
            | common_enums::PaymentMethodType::Knet
            | common_enums::PaymentMethodType::SevenEleven
            | common_enums::PaymentMethodType::Lawson
            | common_enums::PaymentMethodType::MiniStop
            | common_enums::PaymentMethodType::FamilyMart
            | common_enums::PaymentMethodType::Seicomart
            | common_enums::PaymentMethodType::PayEasy
            | common_enums::PaymentMethodType::LocalBankTransfer
            | common_enums::PaymentMethodType::InstantBankTransfer
            | common_enums::PaymentMethodType::InstantBankTransferFinland
            | common_enums::PaymentMethodType::InstantBankTransferPoland
            | common_enums::PaymentMethodType::SepaBankTransfer
            | common_enums::PaymentMethodType::IndonesianBankTransfer
            | common_enums::PaymentMethodType::Walley
            | common_enums::PaymentMethodType::Fps
            | common_enums::PaymentMethodType::DuitNow
            | common_enums::PaymentMethodType::PromptPay
            | common_enums::PaymentMethodType::VietQr
            | common_enums::PaymentMethodType::NetworkToken
            | common_enums::PaymentMethodType::Mifinity
            | common_enums::PaymentMethodType::Satispay
            | common_enums::PaymentMethodType::SatispayIntent
            | common_enums::PaymentMethodType::SatispayQr
            | common_enums::PaymentMethodType::BancontactIntent
            | common_enums::PaymentMethodType::BancontactQr
            | common_enums::PaymentMethodType::Wero
            | common_enums::PaymentMethodType::LazyPay
            | common_enums::PaymentMethodType::Masterpass
            | common_enums::PaymentMethodType::PhonePe
            | common_enums::PaymentMethodType::BillDesk
            | common_enums::PaymentMethodType::Cashfree
            | common_enums::PaymentMethodType::PayU
            | common_enums::PaymentMethodType::EaseBuzz
            | common_enums::PaymentMethodType::Skrill
            | common_enums::PaymentMethodType::Neteller
            | common_enums::PaymentMethodType::Paypay
            | common_enums::PaymentMethodType::Naverpay
            | common_enums::PaymentMethodType::TruemoneyWallet
            | common_enums::PaymentMethodType::RabbitLinePay
            | common_enums::PaymentMethodType::Paysera
            | common_enums::PaymentMethodType::Tamara
            | common_enums::PaymentMethodType::Netbanking
            | common_enums::PaymentMethodType::Grabpay
            | common_enums::PaymentMethodType::Paymaya
            | common_enums::PaymentMethodType::Payhere
            | common_enums::PaymentMethodType::Boost
            | common_enums::PaymentMethodType::AliPayPlus
            | common_enums::PaymentMethodType::Float
            | common_enums::PaymentMethodType::Payflex
            | common_enums::PaymentMethodType::HappyPay
            | common_enums::PaymentMethodType::Payjustnow
            | common_enums::PaymentMethodType::QwikcilverWallet
            | common_enums::PaymentMethodType::Ted
            | common_enums::PaymentMethodType::Tes => Err(IntegrationError::NotImplemented(
                get_unimplemented_payment_method_error_message("stripe"),
                Default::default(),
            )
            .into()),
        }
    }
}

#[derive(Debug, Eq, PartialEq, Serialize, Clone)]
#[serde(rename_all = "snake_case")]
pub enum BankTransferType {
    GbBankTransfer,
    EuBankTransfer,
    #[serde(rename = "bank_transfer")]
    BankTransfers,
}

#[derive(Debug, Eq, PartialEq, Serialize, Clone)]
#[serde(rename_all = "snake_case")]
pub enum StripeBankNames {
    AbnAmro,
    ArzteUndApothekerBank,
    AsnBank,
    AustrianAnadiBankAg,
    BankAustria,
    BankhausCarlSpangler,
    BankhausSchelhammerUndSchatteraAg,
    BawagPskAg,
    BksBankAg,
    BrullKallmusBankAg,
    BtvVierLanderBank,
    Bunq,
    CapitalBankGraweGruppeAg,
    CitiHandlowy,
    Dolomitenbank,
    EasybankAg,
    ErsteBankUndSparkassen,
    Handelsbanken,
    HypoAlpeadriabankInternationalAg,
    HypoNoeLbFurNiederosterreichUWien,
    HypoOberosterreichSalzburgSteiermark,
    HypoTirolBankAg,
    HypoVorarlbergBankAg,
    HypoBankBurgenlandAktiengesellschaft,
    Ing,
    Knab,
    MarchfelderBank,
    OberbankAg,
    RaiffeisenBankengruppeOsterreich,
    SchoellerbankAg,
    SpardaBankWien,
    VolksbankGruppe,
    VolkskreditbankAg,
    VrBankBraunau,
    Moneyou,
    Rabobank,
    Regiobank,
    Revolut,
    SnsBank,
    TriodosBank,
    VanLanschot,
    PlusBank,
    EtransferPocztowy24,
    BankiSpbdzielcze,
    BankNowyBfgSa,
    GetinBank,
    Blik,
    NoblePay,
    #[serde(rename = "ideabank")]
    IdeaBank,
    #[serde(rename = "envelobank")]
    EnveloBank,
    NestPrzelew,
    MbankMtransfer,
    Inteligo,
    PbacZIpko,
    BnpParibas,
    BankPekaoSa,
    VolkswagenBank,
    AliorBank,
    Boz,
}

impl TryFrom<&common_enums::BankNames> for StripeBankNames {
    type Error = IntegrationError;
    fn try_from(bank: &common_enums::BankNames) -> Result<Self, Self::Error> {
        Ok(match bank {
            common_enums::BankNames::AbnAmro => Self::AbnAmro,
            common_enums::BankNames::ArzteUndApothekerBank => Self::ArzteUndApothekerBank,
            common_enums::BankNames::AsnBank => Self::AsnBank,
            common_enums::BankNames::AustrianAnadiBankAg => Self::AustrianAnadiBankAg,
            common_enums::BankNames::BankAustria => Self::BankAustria,
            common_enums::BankNames::BankhausCarlSpangler => Self::BankhausCarlSpangler,
            common_enums::BankNames::BankhausSchelhammerUndSchatteraAg => {
                Self::BankhausSchelhammerUndSchatteraAg
            }
            common_enums::BankNames::BawagPskAg => Self::BawagPskAg,
            common_enums::BankNames::BksBankAg => Self::BksBankAg,
            common_enums::BankNames::BrullKallmusBankAg => Self::BrullKallmusBankAg,
            common_enums::BankNames::BtvVierLanderBank => Self::BtvVierLanderBank,
            common_enums::BankNames::Bunq => Self::Bunq,
            common_enums::BankNames::CapitalBankGraweGruppeAg => Self::CapitalBankGraweGruppeAg,
            common_enums::BankNames::Citi => Self::CitiHandlowy,
            common_enums::BankNames::Dolomitenbank => Self::Dolomitenbank,
            common_enums::BankNames::EasybankAg => Self::EasybankAg,
            common_enums::BankNames::ErsteBankUndSparkassen => Self::ErsteBankUndSparkassen,
            common_enums::BankNames::Handelsbanken => Self::Handelsbanken,
            common_enums::BankNames::HypoAlpeadriabankInternationalAg => {
                Self::HypoAlpeadriabankInternationalAg
            }

            common_enums::BankNames::HypoNoeLbFurNiederosterreichUWien => {
                Self::HypoNoeLbFurNiederosterreichUWien
            }
            common_enums::BankNames::HypoOberosterreichSalzburgSteiermark => {
                Self::HypoOberosterreichSalzburgSteiermark
            }
            common_enums::BankNames::HypoTirolBankAg => Self::HypoTirolBankAg,
            common_enums::BankNames::HypoVorarlbergBankAg => Self::HypoVorarlbergBankAg,
            common_enums::BankNames::HypoBankBurgenlandAktiengesellschaft => {
                Self::HypoBankBurgenlandAktiengesellschaft
            }
            common_enums::BankNames::Ing => Self::Ing,
            common_enums::BankNames::Knab => Self::Knab,
            common_enums::BankNames::MarchfelderBank => Self::MarchfelderBank,
            common_enums::BankNames::OberbankAg => Self::OberbankAg,
            common_enums::BankNames::RaiffeisenBankengruppeOsterreich => {
                Self::RaiffeisenBankengruppeOsterreich
            }
            common_enums::BankNames::Rabobank => Self::Rabobank,
            common_enums::BankNames::Regiobank => Self::Regiobank,
            common_enums::BankNames::Revolut => Self::Revolut,
            common_enums::BankNames::SnsBank => Self::SnsBank,
            common_enums::BankNames::TriodosBank => Self::TriodosBank,
            common_enums::BankNames::VanLanschot => Self::VanLanschot,
            common_enums::BankNames::Moneyou => Self::Moneyou,
            common_enums::BankNames::SchoellerbankAg => Self::SchoellerbankAg,
            common_enums::BankNames::SpardaBankWien => Self::SpardaBankWien,
            common_enums::BankNames::VolksbankGruppe => Self::VolksbankGruppe,
            common_enums::BankNames::VolkskreditbankAg => Self::VolkskreditbankAg,
            common_enums::BankNames::VrBankBraunau => Self::VrBankBraunau,
            common_enums::BankNames::PlusBank => Self::PlusBank,
            common_enums::BankNames::EtransferPocztowy24 => Self::EtransferPocztowy24,
            common_enums::BankNames::BankiSpbdzielcze => Self::BankiSpbdzielcze,
            common_enums::BankNames::BankNowyBfgSa => Self::BankNowyBfgSa,
            common_enums::BankNames::GetinBank => Self::GetinBank,
            common_enums::BankNames::Blik => Self::Blik,
            common_enums::BankNames::NoblePay => Self::NoblePay,
            common_enums::BankNames::IdeaBank => Self::IdeaBank,
            common_enums::BankNames::EnveloBank => Self::EnveloBank,
            common_enums::BankNames::NestPrzelew => Self::NestPrzelew,
            common_enums::BankNames::MbankMtransfer => Self::MbankMtransfer,
            common_enums::BankNames::Inteligo => Self::Inteligo,
            common_enums::BankNames::PbacZIpko => Self::PbacZIpko,
            common_enums::BankNames::BnpParibas => Self::BnpParibas,
            common_enums::BankNames::BankPekaoSa => Self::BankPekaoSa,
            common_enums::BankNames::VolkswagenBank => Self::VolkswagenBank,
            common_enums::BankNames::AliorBank => Self::AliorBank,
            common_enums::BankNames::Boz => Self::Boz,

            _ => Err(IntegrationError::NotImplemented(
                get_unimplemented_payment_method_error_message("stripe"),
                Default::default(),
            ))?,
        })
    }
}

/// Validates the shipping fields a payment method needs, from the request's own shipping address
/// rather than the `StripeShippingAddress` that is sent: that one is dropped entirely when the
/// name or line1 is missing (see `get_payment_intent_shipping_address`), which would hide which
/// field is missing.
fn validate_shipping_address_against_payment_method(
    resource_common_data: &PaymentFlowData,
    payment_method: Option<&StripePaymentMethodType>,
) -> Result<(), error_stack::Report<IntegrationError>> {
    match payment_method {
        // Stripe needs `shipping[name]` and `shipping[address][line1]` for any shipping, and
        // Afterpay / Clearpay also needs the country and postal code
        Some(StripePaymentMethodType::AfterpayClearpay) => {
            let missing_fields = collect_missing_value_keys!(
                (
                    "shipping.address.first_name",
                    resource_common_data.get_optional_shipping_full_name()
                ),
                (
                    "shipping.address.line1",
                    resource_common_data.get_optional_shipping_line1()
                ),
                (
                    "shipping.address.country",
                    resource_common_data.get_optional_shipping_country()
                ),
                (
                    "shipping.address.zip",
                    resource_common_data.get_optional_shipping_zip()
                )
            );

            if !missing_fields.is_empty() {
                return Err(IntegrationError::MissingRequiredFields {
                    field_names: missing_fields,
                    context: Default::default(),
                }
                .into());
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

impl TryFrom<&PayLaterData> for StripePaymentMethodType {
    type Error = IntegrationError;
    fn try_from(pay_later_data: &PayLaterData) -> Result<Self, Self::Error> {
        match pay_later_data {
            PayLaterData::KlarnaRedirect { .. } => Ok(Self::Klarna),
            PayLaterData::AffirmRedirect {} => Ok(Self::Affirm),
            PayLaterData::AfterpayClearpayRedirect { .. } => Ok(Self::AfterpayClearpay),
            PayLaterData::AlmaRedirect {} => Ok(Self::Alma),

            PayLaterData::KlarnaSdk { .. }
            | PayLaterData::PayBrightRedirect {}
            | PayLaterData::WalleyRedirect {}
            | PayLaterData::AtomeRedirect {}
            | PayLaterData::FloatRedirect {}
            | PayLaterData::PayflexRedirect {}
            | PayLaterData::HappyPayRedirect {}
            | PayLaterData::PayjustnowRedirect {}
            | PayLaterData::TamaraRedirect {} => Err(IntegrationError::NotImplemented(
                get_unimplemented_payment_method_error_message("stripe"),
                Default::default(),
            )),
        }
    }
}

impl TryFrom<&BankRedirectData> for StripePaymentMethodType {
    type Error = IntegrationError;
    fn try_from(bank_redirect_data: &BankRedirectData) -> Result<Self, Self::Error> {
        match bank_redirect_data {
            BankRedirectData::Giropay { .. } => Ok(Self::Giropay),
            BankRedirectData::Ideal { .. } => Ok(Self::Ideal),
            BankRedirectData::Sofort { .. } => Ok(Self::Sofort),
            BankRedirectData::BancontactCard { .. } => Ok(Self::Bancontact),
            BankRedirectData::Przelewy24 { .. } => Ok(Self::Przelewy24),
            BankRedirectData::Eps { .. } => Ok(Self::Eps),
            BankRedirectData::Blik { .. } => Ok(Self::Blik),
            BankRedirectData::OnlineBankingFpx { .. } => Err(IntegrationError::NotImplemented(
                get_unimplemented_payment_method_error_message("stripe"),
                Default::default(),
            )),
            BankRedirectData::Bizum {}
            | BankRedirectData::BancontactIntent { .. }
            | BankRedirectData::BancontactQr { .. }
            | BankRedirectData::Interac { .. }
            | BankRedirectData::Eft { .. }
            | BankRedirectData::OnlineBankingCzechRepublic { .. }
            | BankRedirectData::OnlineBankingFinland { .. }
            | BankRedirectData::OnlineBankingPoland { .. }
            | BankRedirectData::OnlineBankingSlovakia { .. }
            | BankRedirectData::OnlineBankingThailand { .. }
            | BankRedirectData::OpenBankingUk { .. }
            | BankRedirectData::Trustly { .. }
            | BankRedirectData::LocalBankRedirect {}
            | BankRedirectData::OpenBanking { .. }
            | BankRedirectData::Netbanking { .. } => Err(IntegrationError::NotImplemented(
                get_unimplemented_payment_method_error_message("stripe"),
                Default::default(),
            )),
        }
    }
}

fn get_stripe_payment_method_type_from_wallet_data(
    wallet_data: &WalletData,
) -> Result<Option<StripePaymentMethodType>, IntegrationError> {
    match wallet_data {
        WalletData::AliPayRedirect(_) => Ok(Some(StripePaymentMethodType::Alipay)),
        WalletData::ApplePay(_) => Ok(None),
        WalletData::GooglePay(_) => Ok(Some(StripePaymentMethodType::Card)),
        WalletData::WeChatPayQr(_) => Ok(Some(StripePaymentMethodType::Wechatpay)),
        WalletData::CashappQr(_) => Ok(Some(StripePaymentMethodType::Cashapp)),
        WalletData::AmazonPayRedirect(_) => Ok(Some(StripePaymentMethodType::AmazonPay)),
        WalletData::RevolutPay(_) => Ok(Some(StripePaymentMethodType::RevolutPay)),
        WalletData::MobilePayRedirect(_) => Err(IntegrationError::NotImplemented(
            get_unimplemented_payment_method_error_message("stripe"),
            Default::default(),
        )),
        WalletData::PaypalRedirect(_)
        | WalletData::AliPayQr(_)
        | WalletData::BluecodeRedirect {}
        | WalletData::AliPayHkRedirect(_)
        | WalletData::AliPayHkQr(_)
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
        | WalletData::PaypalSdk(_)
        | WalletData::Paze(_)
        | WalletData::SamsungPay(_)
        | WalletData::TwintRedirect {}
        | WalletData::VippsRedirect {}
        | WalletData::TouchNGoRedirect(_)
        | WalletData::SwishQr(_)
        | WalletData::WeChatPayRedirect(_)
        | WalletData::Mifinity(_)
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
        | WalletData::PaymayaRedirect(_)
        | WalletData::AliPayPlusRedirect {}
        | WalletData::BoostRedirect {}
        | WalletData::PayhereRedirect {}
        | WalletData::QwikcilverWalletDirect(_)
        | WalletData::Skrill(_)
        | WalletData::Neteller(_)
        | WalletData::PaypayRedirect(_)
        | WalletData::NaverpayRedirect(_)
        | WalletData::TruemoneyWalletRedirect(_)
        | WalletData::TruemoneyWalletQr(_)
        | WalletData::RabbitLinePayRedirect(_)
        | WalletData::RabbitLinePayQr(_) => Err(IntegrationError::NotImplemented(
            get_unimplemented_payment_method_error_message("stripe"),
            Default::default(),
        )),
    }
}

impl TryFrom<&payment_method_data::BankDebitData> for StripePaymentMethodType {
    type Error = IntegrationError;
    fn try_from(bank_debit_data: &payment_method_data::BankDebitData) -> Result<Self, Self::Error> {
        match bank_debit_data {
            payment_method_data::BankDebitData::AchBankDebit { .. } => Ok(Self::Ach),
            payment_method_data::BankDebitData::SepaBankDebit { .. } => Ok(Self::Sepa),
            payment_method_data::BankDebitData::BecsBankDebit { .. } => Ok(Self::Becs),
            payment_method_data::BankDebitData::BacsBankDebit { .. } => Ok(Self::Bacs),
            payment_method_data::BankDebitData::SepaGuaranteedBankDebit { .. }
            | payment_method_data::BankDebitData::EftBankDebit { .. } => {
                Err(IntegrationError::NotImplemented(
                    get_unimplemented_payment_method_error_message("stripe"),
                    Default::default(),
                ))
            }
        }
    }
}

fn get_bank_debit_data(
    bank_debit_data: &payment_method_data::BankDebitData,
) -> Result<(Option<StripePaymentMethodType>, Option<BankDebitData>), IntegrationError> {
    match bank_debit_data {
        payment_method_data::BankDebitData::AchBankDebit {
            account_number,
            routing_number,
            ..
        } => {
            let ach_data = BankDebitData::Ach {
                account_holder_type: "individual".to_string(),
                account_number: account_number.to_owned(),
                routing_number: routing_number.to_owned(),
            };
            Ok((Some(StripePaymentMethodType::Ach), Some(ach_data)))
        }
        payment_method_data::BankDebitData::SepaBankDebit { iban, .. } => {
            let sepa_data: BankDebitData = BankDebitData::Sepa {
                iban: iban.to_owned(),
            };
            Ok((Some(StripePaymentMethodType::Sepa), Some(sepa_data)))
        }
        payment_method_data::BankDebitData::BecsBankDebit {
            account_number,
            bsb_number,
            ..
        } => {
            let becs_data = BankDebitData::Becs {
                account_number: account_number.to_owned(),
                bsb_number: bsb_number.to_owned(),
            };
            Ok((Some(StripePaymentMethodType::Becs), Some(becs_data)))
        }
        payment_method_data::BankDebitData::BacsBankDebit {
            account_number,
            sort_code,
            ..
        } => {
            let bacs_data = BankDebitData::Bacs {
                account_number: account_number.to_owned(),
                sort_code: Secret::new(sort_code.clone().expose().replace('-', "")),
            };
            Ok((Some(StripePaymentMethodType::Bacs), Some(bacs_data)))
        }
        payment_method_data::BankDebitData::SepaGuaranteedBankDebit { .. }
        | payment_method_data::BankDebitData::EftBankDebit { .. } => {
            Err(IntegrationError::NotImplemented(
                get_unimplemented_payment_method_error_message("stripe"),
                Default::default(),
            ))
        }
    }
}

pub struct PaymentRequestDetails {
    pub auth_type: common_enums::AuthenticationType,
    pub is_customer_initiated_mandate_payment: Option<bool>,
    pub billing_address: StripeBillingAddress,
    pub request_incremental_authorization: bool,
    pub request_extended_authorization: Option<bool>,
    pub request_overcapture: Option<StripeRequestOvercaptureBool>,
}

fn create_stripe_card_payment_method<
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
>(
    card_details: StripeCardDetails<T>,
    payment_request_details: PaymentRequestDetails,
    authentication_data: Option<&AuthenticationData>,
) -> Result<
    (
        StripePaymentMethodData<T>,
        Option<StripePaymentMethodType>,
        StripeBillingAddress,
    ),
    error_stack::Report<IntegrationError>,
> {
    let payment_method_auth_type = Auth3ds::from(payment_request_details.auth_type);
    Ok((
        StripePaymentMethodData::try_from((
            card_details,
            payment_method_auth_type,
            authentication_data,
            payment_request_details.request_incremental_authorization,
            payment_request_details.request_extended_authorization,
            payment_request_details.request_overcapture,
        ))?,
        Some(StripePaymentMethodType::Card),
        payment_request_details.billing_address,
    ))
}

fn create_stripe_payment_method<
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
>(
    payment_method_data: &PaymentMethodData<T>,
    payment_request_details: PaymentRequestDetails,
    authentication_data: Option<&AuthenticationData>,
) -> Result<
    (
        StripePaymentMethodData<T>,
        Option<StripePaymentMethodType>,
        StripeBillingAddress,
    ),
    error_stack::Report<IntegrationError>,
> {
    match payment_method_data {
        PaymentMethodData::Card(card) => create_stripe_card_payment_method(
            card.into(),
            payment_request_details,
            authentication_data,
        ),
        // A card collected without a CVC: same PaymentIntent card request, `cvc` omitted.
        PaymentMethodData::CardWithNoCvc(card) => create_stripe_card_payment_method(
            card.into(),
            payment_request_details,
            authentication_data,
        ),
        // Merchant-initiated / off-session card-on-file payment authenticated by network
        // transaction ID rather than CVC -- no cardholder is present, so (matching the existing
        // RepeatPayment handling of the same domain type) no 3DS challenge is requested either.
        PaymentMethodData::CardDetailsForNetworkTransactionId(card_details) => Ok((
            StripePaymentMethodData::CardNetworkTransactionId(StripeCardNetworkTransactionIdData {
                payment_method_data_type: StripePaymentMethodType::Card,
                payment_method_data_card_number: card_details
                    .card_number
                    .try_card_number("Stripe")?,
                payment_method_data_card_exp_month: card_details.card_exp_month.clone(),
                payment_method_data_card_exp_year: card_details.card_exp_year.clone(),
                payment_method_data_card_cvc: None,
                payment_method_auth_type: None,
                payment_method_data_card_preferred_network: card_details
                    .card_network
                    .clone()
                    .and_then(get_stripe_card_network),
                request_overcapture: None,
            }),
            Some(StripePaymentMethodType::Card),
            payment_request_details.billing_address,
        )),
        PaymentMethodData::PayLater(pay_later_data) => {
            let stripe_pm_type = StripePaymentMethodType::try_from(pay_later_data)?;

            Ok((
                StripePaymentMethodData::PayLater(StripePayLaterData {
                    payment_method_data_type: stripe_pm_type,
                }),
                Some(stripe_pm_type),
                payment_request_details.billing_address,
            ))
        }
        PaymentMethodData::BankRedirect(bank_redirect_data) => {
            let billing_address =
                if payment_request_details.is_customer_initiated_mandate_payment == Some(true) {
                    mandatory_parameters_for_sepa_bank_debit_mandates(
                        &Some(payment_request_details.billing_address.to_owned()),
                        payment_request_details.is_customer_initiated_mandate_payment,
                    )?
                } else {
                    payment_request_details.billing_address
                };
            let pm_type = StripePaymentMethodType::try_from(bank_redirect_data)?;
            let bank_redirect_data = StripePaymentMethodData::try_from(bank_redirect_data)?;

            Ok((bank_redirect_data, Some(pm_type), billing_address))
        }
        PaymentMethodData::Wallet(wallet_data) => {
            let pm_type = get_stripe_payment_method_type_from_wallet_data(wallet_data)?;
            let wallet_specific_data = StripePaymentMethodData::try_from((
                wallet_data,
                payment_request_details.auth_type,
            ))?;
            Ok((
                wallet_specific_data,
                pm_type,
                payment_request_details.billing_address,
            ))
        }
        PaymentMethodData::BankDebit(bank_debit_data) => {
            let (pm_type, bank_debit_data) = get_bank_debit_data(bank_debit_data)?;

            let pm_data = StripePaymentMethodData::BankDebit(StripeBankDebitData {
                bank_specific_data: bank_debit_data,
            });

            Ok((pm_data, pm_type, payment_request_details.billing_address))
        }
        PaymentMethodData::BankTransfer(bank_transfer_data) => match bank_transfer_data.deref() {
            payment_method_data::BankTransferData::AchBankTransfer {} => Ok((
                StripePaymentMethodData::BankTransfer(StripeBankTransferData::AchBankTransfer(
                    Box::new(AchTransferData {
                        payment_method_data_type: StripePaymentMethodType::CustomerBalance,
                        bank_transfer_type: StripeCreditTransferTypes::AchCreditTransfer,
                        payment_method_type: StripePaymentMethodType::CustomerBalance,
                        balance_funding_type: BankTransferType::BankTransfers,
                    }),
                )),
                None,
                StripeBillingAddress::default(),
            )),
            payment_method_data::BankTransferData::MultibancoBankTransfer {} => Ok((
                StripePaymentMethodData::BankTransfer(
                    StripeBankTransferData::MultibancoBankTransfers(Box::new(
                        MultibancoTransferData {
                            payment_method_data_type: StripeCreditTransferTypes::Multibanco,
                            payment_method_type: StripeCreditTransferTypes::Multibanco,
                            email: payment_request_details.billing_address.email.ok_or(
                                IntegrationError::MissingRequiredField {
                                    field_name: "billing_address.email",
                                    context: Default::default(),
                                },
                            )?,
                        },
                    )),
                ),
                None,
                StripeBillingAddress::default(),
            )),
            payment_method_data::BankTransferData::SepaBankTransfer {} => Ok((
                StripePaymentMethodData::BankTransfer(StripeBankTransferData::SepaBankTransfer(
                    Box::new(SepaBankTransferData {
                        payment_method_data_type: StripePaymentMethodType::CustomerBalance,
                        bank_transfer_type: BankTransferType::EuBankTransfer,
                        balance_funding_type: BankTransferType::BankTransfers,
                        payment_method_type: StripePaymentMethodType::CustomerBalance,
                        country: payment_request_details.billing_address.country.ok_or(
                            IntegrationError::MissingRequiredField {
                                field_name: "billing_address.country",
                                context: Default::default(),
                            },
                        )?,
                    }),
                )),
                Some(StripePaymentMethodType::CustomerBalance),
                payment_request_details.billing_address,
            )),
            payment_method_data::BankTransferData::BacsBankTransfer {} => Ok((
                StripePaymentMethodData::BankTransfer(StripeBankTransferData::BacsBankTransfers(
                    Box::new(BacsBankTransferData {
                        payment_method_data_type: StripePaymentMethodType::CustomerBalance,
                        bank_transfer_type: BankTransferType::GbBankTransfer,
                        balance_funding_type: BankTransferType::BankTransfers,
                        payment_method_type: StripePaymentMethodType::CustomerBalance,
                    }),
                )),
                Some(StripePaymentMethodType::CustomerBalance),
                payment_request_details.billing_address,
            )),
            payment_method_data::BankTransferData::Pix { .. } => {
                Err(IntegrationError::NotImplemented(
                    get_unimplemented_payment_method_error_message("stripe"),
                    Default::default(),
                )
                .into())
            }
            payment_method_data::BankTransferData::Pse {}
            | payment_method_data::BankTransferData::PeachEft {}
            | payment_method_data::BankTransferData::LocalBankTransfer { .. }
            | payment_method_data::BankTransferData::InstantBankTransfer {}
            | payment_method_data::BankTransferData::InstantBankTransferFinland { .. }
            | payment_method_data::BankTransferData::InstantBankTransferPoland { .. }
            | payment_method_data::BankTransferData::IndonesianBankTransfer { .. }
            | payment_method_data::BankTransferData::PermataBankTransfer { .. }
            | payment_method_data::BankTransferData::BcaBankTransfer { .. }
            | payment_method_data::BankTransferData::BniVaBankTransfer { .. }
            | payment_method_data::BankTransferData::BriVaBankTransfer { .. }
            | payment_method_data::BankTransferData::CimbVaBankTransfer { .. }
            | payment_method_data::BankTransferData::DanamonVaBankTransfer { .. }
            | payment_method_data::BankTransferData::MandiriVaBankTransfer { .. } => {
                Err(IntegrationError::NotImplemented(
                    get_unimplemented_payment_method_error_message("stripe"),
                    Default::default(),
                )
                .into())
            }
        },
        PaymentMethodData::Crypto(_) => Err(IntegrationError::NotImplemented(
            get_unimplemented_payment_method_error_message("stripe"),
            Default::default(),
        )
        .into()),

        PaymentMethodData::GiftCard(giftcard_data) => match giftcard_data.deref() {
            GiftCardData::Givex(_) | GiftCardData::PaySafeCard {} => {
                Err(IntegrationError::NotImplemented(
                    get_unimplemented_payment_method_error_message("stripe"),
                    Default::default(),
                )
                .into())
            }
        },
        PaymentMethodData::CardRedirect(cardredirect_data) => match cardredirect_data {
            CardRedirectData::Knet {}
            | CardRedirectData::Benefit {}
            | CardRedirectData::MomoAtm {}
            | CardRedirectData::CardRedirect {}
            | CardRedirectData::Webpay {} => Err(IntegrationError::NotImplemented(
                get_unimplemented_payment_method_error_message("stripe"),
                Default::default(),
            )
            .into()),
        },
        PaymentMethodData::Reward => Err(IntegrationError::NotImplemented(
            get_unimplemented_payment_method_error_message("stripe"),
            Default::default(),
        )
        .into()),

        PaymentMethodData::Voucher(voucher_data) => match voucher_data {
            VoucherData::Boleto(_) | VoucherData::Oxxo => Err(IntegrationError::NotImplemented(
                get_unimplemented_payment_method_error_message("stripe"),
                Default::default(),
            )
            .into()),
            VoucherData::Alfamart(_)
            | VoucherData::Efecty
            | VoucherData::PagoEfectivo
            | VoucherData::RedCompra
            | VoucherData::RedPagos
            | VoucherData::Indomaret(_)
            | VoucherData::SevenEleven(_)
            | VoucherData::Lawson(_)
            | VoucherData::MiniStop(_)
            | VoucherData::FamilyMart(_)
            | VoucherData::Seicomart(_)
            | VoucherData::PayEasy(_) => Err(IntegrationError::NotImplemented(
                get_unimplemented_payment_method_error_message("stripe"),
                Default::default(),
            )
            .into()),
        },

        PaymentMethodData::Upi(_)
        | PaymentMethodData::RealTimePayment(_)
        | PaymentMethodData::MobilePayment(_)
        | PaymentMethodData::MandatePayment
        | PaymentMethodData::OpenBanking(_)
        | PaymentMethodData::PaymentMethodToken(_)
        | PaymentMethodData::NetworkToken(_)
        | PaymentMethodData::WalletProxy(_)
        | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_) => {
            Err(IntegrationError::NotImplemented(
                get_unimplemented_payment_method_error_message("stripe"),
                Default::default(),
            )
            .into())
        }
    }
}

fn get_stripe_card_network(card_network: common_enums::CardNetwork) -> Option<StripeCardNetwork> {
    match card_network {
        common_enums::CardNetwork::Visa => Some(StripeCardNetwork::Visa),
        common_enums::CardNetwork::Mastercard => Some(StripeCardNetwork::Mastercard),
        common_enums::CardNetwork::CartesBancaires => Some(StripeCardNetwork::CartesBancaires),
        common_enums::CardNetwork::AmericanExpress
        | common_enums::CardNetwork::JCB
        | common_enums::CardNetwork::DinersClub
        | common_enums::CardNetwork::Discover
        | common_enums::CardNetwork::UnionPay
        | common_enums::CardNetwork::Interac
        | common_enums::CardNetwork::RuPay
        | common_enums::CardNetwork::Maestro
        | common_enums::CardNetwork::Star
        | common_enums::CardNetwork::Accel
        | common_enums::CardNetwork::Pulse
        | common_enums::CardNetwork::Nyce
        | common_enums::CardNetwork::Prop
        | common_enums::CardNetwork::PrivateLabel
        | common_enums::CardNetwork::Dinacard
        | common_enums::CardNetwork::MyDebit
        | common_enums::CardNetwork::AirPlus
        | common_enums::CardNetwork::Aurore
        | common_enums::CardNetwork::EftposAustralia
        | common_enums::CardNetwork::GeCapital
        | common_enums::CardNetwork::Elo
        | common_enums::CardNetwork::Uatp => None,
    }
}

/// Error for an externally authenticated (3DS import) card payment that lacks a field Stripe
/// marks required.
fn external_three_ds_missing_field(field_name: &'static str) -> IntegrationError {
    IntegrationError::MissingRequiredField {
        field_name,
        context: IntegrationErrorContext {
            suggested_action: Some(format!(
                "send {field_name} from the external 3DS authentication result, or omit authentication_data to let Stripe authenticate"
            )),
            doc_url: Some(
                "https://docs.stripe.com/payments/payment-intents/three-d-secure-import"
                    .to_string(),
            ),
            additional_context: Some(
                "an external 3DS result is imported only with its outcome (trans_status) and the cryptogram, version and transaction_id Stripe requires"
                    .to_string(),
            ),
        },
    }
}

/// Error for an external 3DS import whose authentication did not complete successfully
/// (G-Authorize-03).
fn external_three_ds_outcome_not_importable() -> IntegrationError {
    IntegrationError::InvalidDataFormat {
        field_name: "authentication_data.trans_status",
        context: IntegrationErrorContext {
            suggested_action: Some(
                "import only a successful (Y), attempted (A) or informational (I) authentication; for any other outcome omit authentication_data and let Stripe authenticate, or do not authorize"
                    .to_string(),
            ),
            doc_url: Some(
                "https://docs.stripe.com/payments/payment-intents/three-d-secure-import"
                    .to_string(),
            ),
            additional_context: Some(
                "the external 3DS authentication did not complete successfully; it is not imported"
                    .to_string(),
            ),
        },
    }
}

/// Error for an attempted (A) external 3DS import whose ECI is not an attempt ECI
/// (G-Authorize-03).
fn external_three_ds_attempt_not_corroborated() -> IntegrationError {
    IntegrationError::InvalidDataFormat {
        field_name: "authentication_data.eci",
        context: IntegrationErrorContext {
            suggested_action: Some(
                "send the ECI and trans_status exactly as the 3DS provider returned them: an attempted (A) authentication carries ECI 06 (01 on Mastercard); a full-authentication ECI requires trans_status Y"
                    .to_string(),
            ),
            doc_url: Some(
                "https://docs.stripe.com/payments/payment-intents/three-d-secure-import"
                    .to_string(),
            ),
            additional_context: Some(
                "an attempted or unstated authentication outcome is not imported with a full-authentication ECI"
                    .to_string(),
            ),
        },
    }
}

/// Error for an informational-only (I) external 3DS import whose ECI claims cardholder
/// authentication (G-Authorize-03).
fn external_three_ds_informational_not_corroborated() -> IntegrationError {
    IntegrationError::InvalidDataFormat {
        field_name: "authentication_data.eci",
        context: IntegrationErrorContext {
            suggested_action: Some(
                "send the ECI and trans_status exactly as the 3DS provider returned them: an informational-only (I) outcome carries ECI 07 (06 on Mastercard); a full-authentication ECI requires trans_status Y"
                    .to_string(),
            ),
            doc_url: Some(
                "https://docs.stripe.com/payments/payment-intents/three-d-secure-import"
                    .to_string(),
            ),
            additional_context: Some(
                "an informational-only authentication outcome is not imported with an ECI that claims cardholder authentication"
                    .to_string(),
            ),
        },
    }
}

/// The card fields the Stripe card request (`payment_method_data[card][...]`) is built from.
///
/// A `CardWithNoCvc` carries no CVC, so `cvc` is `None` and `payment_method_data[card][cvc]`
/// is left out of the body; Stripe documents `cvc` as optional there. Everything else (3DS,
/// preferred network, incremental/extended auth, overcapture) is the same as for a `Card`.
#[derive(Debug)]
struct StripeCardDetails<T: PaymentMethodDataTypes> {
    number: RawCardNumber<T>,
    exp_month: Secret<String>,
    exp_year: Secret<String>,
    cvc: Option<Secret<String>>,
    network: Option<common_enums::CardNetwork>,
}

impl<T: PaymentMethodDataTypes> From<&Card<T>> for StripeCardDetails<T> {
    fn from(card: &Card<T>) -> Self {
        Self {
            number: card.card_number.clone(),
            exp_month: card.card_exp_month.clone(),
            exp_year: card.card_exp_year.clone(),
            cvc: Some(card.card_cvc.clone()),
            network: card.card_network.clone(),
        }
    }
}

impl<T: PaymentMethodDataTypes> From<&payment_method_data::CardWithNoCvc> for StripeCardDetails<T> {
    fn from(card: &payment_method_data::CardWithNoCvc) -> Self {
        Self {
            number: RawCardNumber(T::inner_from_card_number(card.card_number.clone())),
            exp_month: card.card_exp_month.clone(),
            exp_year: card.card_exp_year.clone(),
            cvc: None,
            network: card.card_network.clone(),
        }
    }
}

struct StripeCardTokenDetails<T: PaymentMethodDataTypes> {
    card: StripeCardDetails<T>,
    billing: StripeBillingAddressCardToken,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    From<StripeCardTokenDetails<T>> for StripeCardToken<T>
{
    fn from(StripeCardTokenDetails { card, billing }: StripeCardTokenDetails<T>) -> Self {
        Self {
            payment_method_type: Some(StripePaymentMethodType::Card),
            token_card_number: card.number,
            token_card_exp_month: card.exp_month,
            token_card_exp_year: card.exp_year,
            token_card_cvc: card.cvc,
            billing,
        }
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        StripeCardDetails<T>,
        Auth3ds,
        Option<&AuthenticationData>,
        bool,
        Option<bool>,
        Option<StripeRequestOvercaptureBool>,
    )> for StripePaymentMethodData<T>
{
    type Error = IntegrationError;
    fn try_from(
        (
            card,
            payment_method_auth_type,
            authentication_data,
            request_incremental_authorization,
            request_extended_authorization,
            request_overcapture,
        ): (
            StripeCardDetails<T>,
            Auth3ds,
            Option<&AuthenticationData>,
            bool,
            Option<bool>,
            Option<StripeRequestOvercaptureBool>,
        ),
    ) -> Result<Self, Self::Error> {
        let payment_method_auth_type = match authentication_data {
            Some(data) => {
                // G-Authorize-03: only a completed, non-negative authentication is imported.
                // Stripe accepts every `ares_trans_status` value and its test mode reports
                // `result: authenticated` even for `N`, so the outcome has to be judged here:
                // a failed, rejected, unavailable or still-pending authentication must never
                // be presented to the issuer as a 3DS result, and an import that does not
                // state its outcome is refused rather than assumed successful.
                match data.trans_status.as_ref() {
                    Some(common_enums::TransactionStatus::Success) => {}
                    // Informational only (I): the issuer acknowledged the requestor's
                    // no-challenge preference (acquirer exemption / data share). No cardholder
                    // authentication took place, so it is imported only with an ECI that does
                    // not claim one: `06` (Mastercard: acquirer SCA exemption) or `07`
                    // (non-authenticated on the other networks; on Mastercard `07` means fully
                    // authenticated recurring). Stripe grades the import by the ECI - `I` sent
                    // with `05` / `02` is reported and charged as `authenticated`
                    // (https://docs.stripe.com/payments/payment-intents/three-d-secure-import).
                    Some(common_enums::TransactionStatus::InformationOnly) => {
                        match (data.eci.as_deref(), card.network.as_ref()) {
                            (Some("06"), _) => {}
                            (Some("07"), Some(common_enums::CardNetwork::Mastercard)) => {
                                Err(external_three_ds_informational_not_corroborated())?
                            }
                            (Some("07"), _) => {}
                            (Some(_), _) => {
                                Err(external_three_ds_informational_not_corroborated())?
                            }
                            (None, _) => {
                                Err(external_three_ds_missing_field("authentication_data.eci"))?
                            }
                        }
                    }
                    // An attempted authentication (A) is imported only with an attempt ECI.
                    // Stripe derives `three_d_secure.result` from the ECI, not from
                    // `ares_trans_status`: `A` sent with `02`/`05` is reported and charged as
                    // `authenticated`. `01` (Mastercard) and `06` are the attempt-acknowledged
                    // values (https://docs.stripe.com/payments/payment-intents/three-d-secure-import).
                    // This also covers a proto `TRANSACTION_STATUS_UNSPECIFIED`, which the
                    // shared conversion delivers here as `NotVerified`.
                    Some(common_enums::TransactionStatus::NotVerified) => {
                        match data.eci.as_deref() {
                            Some("01" | "06") => {}
                            Some(_) => Err(external_three_ds_attempt_not_corroborated())?,
                            None => {
                                Err(external_three_ds_missing_field("authentication_data.eci"))?
                            }
                        }
                    }
                    Some(
                        common_enums::TransactionStatus::Failure
                        | common_enums::TransactionStatus::Rejected
                        | common_enums::TransactionStatus::VerificationNotPerformed
                        | common_enums::TransactionStatus::ChallengeRequired
                        | common_enums::TransactionStatus::ChallengeRequiredDecoupledAuthentication
                        | common_enums::TransactionStatus::SecurePaymentConfirmationRequired,
                    ) => Err(external_three_ds_outcome_not_importable())?,
                    None => Err(external_three_ds_missing_field(
                        "authentication_data.trans_status",
                    ))?,
                }
                // G-Authorize-02: Stripe marks `cryptogram`, `version` and `transaction_id`
                // required when importing a 3DS result
                // (https://docs.stripe.com/payments/payment-intents/three-d-secure-import), so a
                // missing one is refused here rather than sent as a guaranteed 400.
                let cryptogram = data
                    .cavv
                    .clone()
                    .ok_or_else(|| external_three_ds_missing_field("authentication_data.cavv"))?;
                let three_ds_version = data
                    .message_version
                    .as_ref()
                    .map(ToString::to_string)
                    .ok_or_else(|| {
                        external_three_ds_missing_field("authentication_data.message_version")
                    })?;
                let transaction_id = data.ds_trans_id.clone().ok_or_else(|| {
                    external_three_ds_missing_field("authentication_data.ds_trans_id")
                })?;
                Some(StripePaymentMethodAuthType::External3ds(
                    StripeExternalThreeDsData {
                        three_ds_version: Some(three_ds_version),
                        electronic_commerce_indicator: data.eci.clone(),
                        cryptogram,
                        transaction_id: Some(transaction_id),
                        ares_trans_status: data.trans_status.clone(),
                        // Stripe's `exemption_indicator` is `low_risk | none`, where `low_risk`
                        // is the transaction-risk-analysis exemption
                        // (https://docs.stripe.com/payments/payment-intents/three-d-secure-import).
                        // A low-value exemption is a different SCA exemption, so it is omitted
                        // rather than reported to the issuer as `low_risk`.
                        exemption_indicator: data.exemption_indicator.as_ref().and_then(|risk| {
                            match risk {
                                common_enums::ExemptionIndicator::LowRiskProgram => {
                                    Some(StripeThreeDsExemptionIndicator::LowRisk)
                                }
                                common_enums::ExemptionIndicator::LowValue
                                | common_enums::ExemptionIndicator::SecureCorporatePayment
                                | common_enums::ExemptionIndicator::TrustedListing
                                | common_enums::ExemptionIndicator::TransactionRiskAssessment
                                | common_enums::ExemptionIndicator::ThreeDsOutage
                                | common_enums::ExemptionIndicator::ScaDelegation
                                | common_enums::ExemptionIndicator::OutOfScaScope
                                | common_enums::ExemptionIndicator::Other
                                | common_enums::ExemptionIndicator::RecurringOperation => None,
                            }
                        }),
                    },
                ))
            }
            None => Some(StripePaymentMethodAuthType::Request3ds {
                payment_method_auth_type,
            }),
        };

        Ok(Self::Card(StripeCardData {
            payment_method_data_type: StripePaymentMethodType::Card,
            payment_method_data_card_number: card.number,
            payment_method_data_card_exp_month: card.exp_month,
            payment_method_data_card_exp_year: card.exp_year,
            payment_method_data_card_cvc: card.cvc,
            payment_method_auth_type,
            payment_method_data_card_preferred_network: card
                .network
                .and_then(get_stripe_card_network),
            request_incremental_authorization: if request_incremental_authorization {
                Some(StripeRequestIncrementalAuthorization::IfAvailable)
            } else {
                None
            },
            request_extended_authorization: if request_extended_authorization.unwrap_or(false) {
                Some(StripeRequestExtendedAuthorization::IfAvailable)
            } else {
                None
            },
            request_overcapture,
        }))
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<(&WalletData, common_enums::AuthenticationType)> for StripePaymentMethodData<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (wallet_data, auth_type): (&WalletData, common_enums::AuthenticationType),
    ) -> Result<Self, Self::Error> {
        match wallet_data {
            WalletData::ApplePay(applepay_data) => match applepay_data
                .payment_data
                .get_decrypted_apple_pay_payment_data_optional()
            {
                Some(decrypt_data) => Ok(Self::Wallet(StripeWallet::ApplePayPredecryptToken(
                    Box::new(StripeApplePayPredecrypt {
                        number: decrypt_data.clone().application_primary_account_number,
                        exp_year: decrypt_data.get_four_digit_expiry_year(),
                        exp_month: decrypt_data.get_expiry_month(),
                        eci: get_stripe_wallet_eci(
                            decrypt_data.payment_data.eci_indicator.as_ref(),
                        ),
                        cryptogram: decrypt_data.payment_data.online_payment_cryptogram.clone(),
                        tokenization_method: "apple_pay".to_string(),
                    }),
                ))),
                None => Ok(Self::Wallet(StripeWallet::ApplepayToken(StripeApplePay {
                    pk_token: applepay_data.get_applepay_decoded_payment_data()?,
                    pk_token_instrument_name: applepay_data.payment_method.pm_type.to_owned(),
                    pk_token_payment_network: applepay_data.payment_method.network.to_owned(),
                    pk_token_transaction_id: Secret::new(
                        applepay_data.transaction_identifier.to_owned(),
                    ),
                }))),
            },
            WalletData::WeChatPayQr(_) => Ok(Self::Wallet(StripeWallet::WechatpayPayment(
                WechatpayPayment {
                    client: WechatClient::Web,
                    payment_method_data_type: StripePaymentMethodType::Wechatpay,
                },
            ))),
            WalletData::AliPayRedirect(_) => {
                Ok(Self::Wallet(StripeWallet::AlipayPayment(AlipayPayment {
                    payment_method_data_type: StripePaymentMethodType::Alipay,
                })))
            }
            WalletData::CashappQr(_) => Ok(Self::Wallet(StripeWallet::Cashapp(CashappPayment {
                payment_method_data_type: StripePaymentMethodType::Cashapp,
            }))),
            WalletData::AmazonPayRedirect(_) => Ok(Self::Wallet(StripeWallet::AmazonpayPayment(
                AmazonpayPayment {
                    payment_method_types: StripePaymentMethodType::AmazonPay,
                },
            ))),
            WalletData::RevolutPay(_) => {
                Ok(Self::Wallet(StripeWallet::RevolutPay(RevolutpayPayment {
                    payment_method_types: StripePaymentMethodType::RevolutPay,
                })))
            }
            WalletData::GooglePay(gpay_data) => {
                Ok(Self::try_from((gpay_data.as_ref(), auth_type))?)
            }
            WalletData::PaypalRedirect(_) | WalletData::MobilePayRedirect(_) => {
                Err(IntegrationError::NotImplemented(
                    get_unimplemented_payment_method_error_message("stripe"),
                    Default::default(),
                )
                .into())
            }
            WalletData::AliPayQr(_)
            | WalletData::BluecodeRedirect {}
            | WalletData::AliPayHkRedirect(_)
            | WalletData::AliPayHkQr(_)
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
            | WalletData::PaypalSdk(_)
            | WalletData::Paze(_)
            | WalletData::SamsungPay(_)
            | WalletData::TwintRedirect {}
            | WalletData::VippsRedirect {}
            | WalletData::TouchNGoRedirect(_)
            | WalletData::SwishQr(_)
            | WalletData::WeChatPayRedirect(_)
            | WalletData::Mifinity(_)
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
            | WalletData::PaymayaRedirect(_)
            | WalletData::AliPayPlusRedirect {}
            | WalletData::BoostRedirect {}
            | WalletData::PayhereRedirect {}
            | WalletData::QwikcilverWalletDirect(_)
            | WalletData::Skrill(_)
            | WalletData::Neteller(_)
            | WalletData::PaypayRedirect(_)
            | WalletData::NaverpayRedirect(_)
            | WalletData::TruemoneyWalletRedirect(_)
            | WalletData::TruemoneyWalletQr(_)
            | WalletData::RabbitLinePayRedirect(_)
            | WalletData::RabbitLinePayQr(_) => Err(IntegrationError::NotImplemented(
                get_unimplemented_payment_method_error_message("stripe"),
                Default::default(),
            )
            .into()),
        }
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<&BankRedirectData> for StripePaymentMethodData<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(bank_redirect_data: &BankRedirectData) -> Result<Self, Self::Error> {
        let payment_method_data_type = StripePaymentMethodType::try_from(bank_redirect_data)?;
        match bank_redirect_data {
            BankRedirectData::BancontactCard { .. } => Ok(Self::BankRedirect(
                StripeBankRedirectData::StripeBancontactCard(Box::new(StripeBancontactCard {
                    payment_method_data_type,
                })),
            )),
            BankRedirectData::Blik { blik_code } => Ok(Self::BankRedirect(
                StripeBankRedirectData::StripeBlik(Box::new(StripeBlik {
                    payment_method_data_type,
                    code: blik_code
                        .clone()
                        .ok_or(IntegrationError::MissingRequiredField {
                            field_name: "blik_code",
                            context: Default::default(),
                        })?,
                })),
            )),
            BankRedirectData::Eps { bank_name, .. } => Ok(Self::BankRedirect(
                StripeBankRedirectData::StripeEps(Box::new(StripeEps {
                    payment_method_data_type,
                    bank_name: bank_name
                        .map(|bank_name| StripeBankNames::try_from(&bank_name))
                        .transpose()?,
                })),
            )),
            BankRedirectData::Giropay { .. } => Ok(Self::BankRedirect(
                StripeBankRedirectData::StripeGiropay(Box::new(StripeGiropay {
                    payment_method_data_type,
                })),
            )),
            BankRedirectData::Ideal { bank_name, .. } => {
                let bank_name = bank_name
                    .map(|bank_name| StripeBankNames::try_from(&bank_name))
                    .transpose()?;
                Ok(Self::BankRedirect(StripeBankRedirectData::StripeIdeal(
                    Box::new(StripeIdeal {
                        payment_method_data_type,
                        ideal_bank_name: bank_name,
                    }),
                )))
            }
            BankRedirectData::Przelewy24 { bank_name, .. } => {
                let bank_name = bank_name
                    .map(|bank_name| StripeBankNames::try_from(&bank_name))
                    .transpose()?;
                Ok(Self::BankRedirect(
                    StripeBankRedirectData::StripePrezelewy24(Box::new(StripePrezelewy24 {
                        payment_method_data_type,
                        bank_name,
                    })),
                ))
            }
            BankRedirectData::OnlineBankingFpx { .. } => Err(IntegrationError::NotImplemented(
                get_unimplemented_payment_method_error_message("stripe"),
                Default::default(),
            )
            .into()),
            BankRedirectData::Bizum {}
            | BankRedirectData::BancontactIntent { .. }
            | BankRedirectData::BancontactQr { .. }
            | BankRedirectData::Eft { .. }
            | BankRedirectData::Interac { .. }
            | BankRedirectData::OnlineBankingCzechRepublic { .. }
            | BankRedirectData::OnlineBankingFinland { .. }
            | BankRedirectData::OnlineBankingPoland { .. }
            | BankRedirectData::OnlineBankingSlovakia { .. }
            | BankRedirectData::OnlineBankingThailand { .. }
            | BankRedirectData::OpenBankingUk { .. }
            | BankRedirectData::Sofort { .. }
            | BankRedirectData::Trustly { .. }
            | BankRedirectData::LocalBankRedirect {}
            | BankRedirectData::OpenBanking { .. }
            | BankRedirectData::Netbanking { .. } => Err(IntegrationError::NotImplemented(
                get_unimplemented_payment_method_error_message("stripe"),
                Default::default(),
            )
            .into()),
        }
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<(&GooglePayWalletData, common_enums::AuthenticationType)>
    for StripePaymentMethodData<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (gpay_data, auth_type): (&GooglePayWalletData, common_enums::AuthenticationType),
    ) -> Result<Self, Self::Error> {
        match &gpay_data.tokenization_data {
            payment_method_data::GpayTokenizationData::Decrypted(google_pay_decrypted_data) => {
                let exp_year = google_pay_decrypted_data
                    .get_four_digit_expiry_year()
                    .change_context(IntegrationError::InvalidDataFormat {
                        field_name: "google_pay_decrypted_data.card_exp_year",
                        context: IntegrationErrorContext {
                            additional_context: Some(
                                "the decrypted google pay expiry year could not be normalized to four digits"
                                    .to_string(),
                            ),
                            suggested_action: Some(
                                "send card_exp_year as a two or four digit year".to_string(),
                            ),
                            doc_url: None,
                        },
                    })?;

                match google_pay_decrypted_data.cryptogram.clone() {
                    Some(cryptogram) => Ok(Self::Wallet(StripeWallet::GooglePayPredecryptToken(
                        Box::new(StripeGooglePayPredecrypt {
                            number: google_pay_decrypted_data
                                .application_primary_account_number
                                .clone(),
                            exp_year,
                            exp_month: google_pay_decrypted_data.card_exp_month.clone(),
                            cryptogram,
                            eci: get_stripe_wallet_eci(google_pay_decrypted_data.eci_indicator.as_ref()),
                            tokenization_method: GOOGLE_PAY_TOKENIZATION_METHOD.to_string(),
                        }),
                    ))),
                    None => Ok(Self::CardNetworkTransactionId(
                        StripeCardNetworkTransactionIdData {
                            payment_method_data_type: StripePaymentMethodType::Card,
                            payment_method_data_card_number: google_pay_decrypted_data
                                .application_primary_account_number
                                .clone(),
                            payment_method_data_card_exp_month: google_pay_decrypted_data
                                .card_exp_month
                                .clone(),
                            payment_method_data_card_exp_year: exp_year,
                            payment_method_data_card_cvc: None,
                            payment_method_auth_type: Some(Auth3ds::from(auth_type)),
                            payment_method_data_card_preferred_network: None,
                            request_overcapture: None,
                        },
                    )),
                }
            }
            payment_method_data::GpayTokenizationData::Encrypted(_) => {
                Ok(Self::Wallet(StripeWallet::GooglepayToken(GooglePayToken {
                    token: Secret::new(
                        gpay_data
                            .tokenization_data
                            .get_encrypted_google_pay_token()
                            .change_context(IntegrationError::MissingRequiredField {
                                field_name: "gpay wallet_token",
                                context: IntegrationErrorContext {
                                    additional_context: Some(
                                        "encrypted google pay data carried no tokenization token"
                                            .to_string(),
                                    ),
                                    suggested_action: Some(
                                        "pass the google pay tokenization_data token from the wallet sdk"
                                            .to_string(),
                                    ),
                                    doc_url: None,
                                },
                            })?
                            .as_bytes()
                            .parse_struct::<StripeGpayToken>("StripeGpayToken")
                            .change_context(IntegrationError::InvalidWalletToken {
                                wallet_name: GOOGLE_PAY_WALLET_NAME.to_string(),
                                context: IntegrationErrorContext {
                                    additional_context: Some(
                                        "the google pay token did not parse as a stripe gateway token"
                                            .to_string(),
                                    ),
                                    suggested_action: Some(
                                        "configure the google pay gateway as stripe so the sdk mints a stripe-shaped token"
                                            .to_string(),
                                    ),
                                    doc_url: None,
                                },
                            })?
                            .id,
                    ),
                    payment_type: StripePaymentMethodType::Card,
                })))
            }
        }
    }
}

fn is_setup_future_usage_supported(
    payment_method_type: Option<common_enums::PaymentMethodType>,
) -> bool {
    !matches!(
        payment_method_type,
        Some(common_enums::PaymentMethodType::Affirm)
    )
}

/// Shipping address of a PaymentIntent, sent only when it has the name and the first address
/// line: Stripe rejects any `shipping[...]` field without `shipping[name]` and
/// `shipping[address][line1]`. Sent for tokenized payment methods too.
fn get_payment_intent_shipping_address(
    resource_common_data: &PaymentFlowData,
) -> Option<StripeShippingAddress> {
    resource_common_data
        .get_optional_shipping_full_name()
        .zip(resource_common_data.get_optional_shipping_line1())
        .map(|(name, line1)| StripeShippingAddress {
            city: resource_common_data.get_optional_shipping_city(),
            country: resource_common_data.get_optional_shipping_country(),
            line1: Some(line1),
            line2: resource_common_data.get_optional_shipping_line2(),
            zip: resource_common_data.get_optional_shipping_zip(),
            state: resource_common_data.get_optional_shipping_state(),
            name: Some(name),
            phone: resource_common_data.get_optional_shipping_phone_number(),
        })
}

/// Stripe `payment_method_types` for a pay later PaymentMethod (`pm_...`) sent by reference: a
/// token, or a saved mandate on a MIT. Stripe defaults `payment_method_types` to `card`, so a Klarna
/// PaymentMethod is rejected unless its type is sent alongside it. The type is read from the
/// requested payment method type (a `TokenPaymentMethod::Klarna` token sets it through the gRPC
/// conversion). `None` for every other payment method, where Stripe's default applies.
fn get_pay_later_payment_method_type(
    payment_method_type: Option<common_enums::PaymentMethodType>,
) -> Option<StripePaymentMethodType> {
    match payment_method_type {
        Some(common_enums::PaymentMethodType::Klarna) => Some(StripePaymentMethodType::Klarna),
        _ => None,
    }
}

/// Whether a connector token is a pay later PaymentMethod (Klarna `pm_...`) rather than a card,
/// read from the requested payment method type (see `get_pay_later_payment_method_type`).
fn is_pay_later_token(payment_method_type: Option<common_enums::PaymentMethodType>) -> bool {
    get_pay_later_payment_method_type(payment_method_type).is_some()
}

/// Whether a connector token is a card: it has no token type (Apple Pay, Google Pay and Klarna
/// tokens are typed) and is not a pay later PaymentMethod by its requested payment method type.
/// Card-only options (`payment_method_options[card][...]`: 3DS request,
/// MOTO) and the 3DS return URL rule apply to a card token only; hyperswitch, which still holds
/// the raw payment method data, never applies them to Klarna either.
fn is_untyped_card_token(
    token_data: &payment_method_data::PaymentMethodToken,
    payment_method_type: Option<common_enums::PaymentMethodType>,
) -> bool {
    token_data.token_payment_method_type.is_none() && !is_pay_later_token(payment_method_type)
}

fn has_usable_return_url(router_return_url: Option<&str>) -> bool {
    router_return_url.is_some_and(|return_url| !return_url.trim().is_empty())
}

/// G-ThreeDS-01: a payment that asks for 3DS can be answered with `requires_action` and
/// `next_action.redirect_to_url`, and Stripe sends the shopper back to `return_url` once the
/// challenge ends (https://docs.stripe.com/payments/3d-secure/authentication-flow). Without a
/// usable caller-supplied URL the builder's fallback would strand the shopper on a page the
/// merchant does not own, so such a request is refused. A completed external 3DS result cannot
/// start another challenge and therefore does not require a return URL.
///
/// Covered: a raw card, and an untyped tokenized card (`pm_...`, `tok_...`), which can be
/// challenged like a raw card. A token typed as a wallet (Apple Pay, Google Pay) is never
/// refused here: such a payment is charged without a return URL today, and a wallet payment
/// that works must keep working. A typed Google Pay token without a return URL is sent as
/// before, with no 3DS request (see `get_token_request_three_d_secure`). A tokenized pay later
/// PaymentMethod (Klarna `pm_...`) is not a card and is never 3DS challenged.
fn validate_three_ds_return_url<T: PaymentMethodDataTypes>(
    payment_method_data: &PaymentMethodData<T>,
    payment_method_type: Option<common_enums::PaymentMethodType>,
    auth_type: common_enums::AuthenticationType,
    router_return_url: Option<&str>,
    has_external_three_ds_result: bool,
) -> Result<(), IntegrationError> {
    let may_be_challenged = match payment_method_data {
        PaymentMethodData::Card(_) | PaymentMethodData::CardWithNoCvc(_) => true,
        PaymentMethodData::PaymentMethodToken(token) => {
            is_untyped_card_token(token, payment_method_type)
        }
        _ => false,
    };
    if may_be_challenged
        && auth_type == common_enums::AuthenticationType::ThreeDs
        && !has_external_three_ds_result
        && !has_usable_return_url(router_return_url)
    {
        return Err(IntegrationError::MissingRequiredField {
            field_name: "return_url",
            context: IntegrationErrorContext {
                suggested_action: Some(
                    "send return_url with a 3DS card or token payment, or use auth_type NO_THREE_DS"
                        .to_string(),
                ),
                doc_url: Some(
                    "https://docs.stripe.com/payments/3d-secure/authentication-flow".to_string(),
                ),
                additional_context: Some(
                    "Stripe redirects the shopper to return_url after the 3DS challenge; a 3DS request without one is refused"
                        .to_string(),
                ),
            },
        });
    }
    Ok(())
}

/// The caller asked for 3DS on a card supplied as a token: ask Stripe for it, as the raw-card
/// arm does inside `payment_data`. Stripe ignores the parameter for a wallet cryptogram token
/// (https://docs.stripe.com/payments/3d-secure/authentication-flow). Without a 3DS request
/// nothing is sent, which leaves Stripe on its default (`automatic`).
///
/// A token typed Google Pay may be a funding PAN (PAN_ONLY), which `any` gets challenged, and
/// the shopper can only come back from that challenge to a caller-supplied return URL. With no
/// return URL the request is therefore not sent for such a token, and the payment goes out
/// exactly as it did before the token arms requested 3DS.
///
/// A tokenized pay later PaymentMethod (Klarna `pm_...`) is not a card, so no
/// `payment_method_options[card][...]` is sent next to its `payment_method_types[0]=klarna`.
fn get_token_request_three_d_secure<T: PaymentMethodDataTypes>(
    payment_method_data: &PaymentMethodData<T>,
    payment_method_type: Option<common_enums::PaymentMethodType>,
    auth_type: common_enums::AuthenticationType,
    router_return_url: Option<&str>,
) -> Option<Auth3ds> {
    let PaymentMethodData::PaymentMethodToken(token) = payment_method_data else {
        return None;
    };
    let google_pay_without_return_url = token.token_payment_method_type
        == Some(payment_method_data::TokenPaymentMethod::GooglePay)
        && !has_usable_return_url(router_return_url);
    (auth_type == common_enums::AuthenticationType::ThreeDs
        && !is_pay_later_token(payment_method_type)
        && !google_pay_without_return_url)
        .then_some(Auth3ds::Any)
}

/// Stripe rejects empty strings in the AFT fields, so a blank value is the same as none.
fn non_blank(value: Option<&Secret<String>>) -> Option<Secret<String>> {
    value
        .filter(|value| !value.peek().trim().is_empty())
        .cloned()
}

/// Stripe runs AFTs on cards only, including the cards behind Apple Pay and Google Pay.
fn validate_account_funding_payment_method<T: PaymentMethodDataTypes>(
    payment_method_data: &PaymentMethodData<T>,
    payment_method_type: Option<common_enums::PaymentMethodType>,
) -> Result<(), error_stack::Report<IntegrationError>> {
    // A stored mandate or an untyped connector token doesn't say what it is. It is a card unless
    // the requested payment method type says otherwise.
    let is_card_type = matches!(
        payment_method_type,
        None | Some(
            common_enums::PaymentMethodType::Card
                | common_enums::PaymentMethodType::ApplePay
                | common_enums::PaymentMethodType::GooglePay
        )
    );
    let is_supported = match payment_method_data {
        PaymentMethodData::Card(_)
        | PaymentMethodData::CardWithNoCvc(_)
        | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
        | PaymentMethodData::Wallet(WalletData::ApplePay(_) | WalletData::GooglePay(_)) => true,
        PaymentMethodData::PaymentMethodToken(token) => match token.token_payment_method_type {
            Some(
                payment_method_data::TokenPaymentMethod::ApplePay
                | payment_method_data::TokenPaymentMethod::GooglePay,
            ) => true,
            Some(payment_method_data::TokenPaymentMethod::Klarna) => false,
            None => is_card_type,
        },
        PaymentMethodData::MandatePayment => is_card_type,
        _ => false,
    };
    if is_supported {
        Ok(())
    } else {
        Err(report!(IntegrationError::NotSupported {
            message: "this payment method for an account funding transaction".to_string(),
            connector: "stripe",
            context: IntegrationErrorContext {
                suggested_action: Some("use a card, Apple Pay or Google Pay".to_string()),
                ..Default::default()
            },
        }))
    }
}

fn get_stripe_account_reference(
    account: &RecipientAccount,
) -> Result<Option<Secret<String>>, error_stack::Report<IntegrationError>> {
    let account_reference = match account {
        RecipientAccount::BankAccount(bank_account) => match bank_account {
            RecipientBankAccount::Iban { iban } => iban.clone(),
            RecipientBankAccount::RoutingNumber { account_number, .. }
            | RecipientBankAccount::Bic { account_number, .. }
            | RecipientBankAccount::AccountNumber { account_number } => account_number.clone(),
            RecipientBankAccount::TruncatedPan { card_isin, last4 } => {
                get_truncated_card_reference(card_isin, last4)?
            }
        },
        // Stripe keeps this as a plain reference, so a full card number must never go in it.
        RecipientAccount::Card { .. } => Err(report!(IntegrationError::NotSupported {
            message: "a card number as a recipient account identifier".to_string(),
            connector: "stripe",
            context: IntegrationErrorContext::default(),
        }))?,
        RecipientAccount::Wallet { wallet_id } => wallet_id.clone(),
        RecipientAccount::Email { email } => Secret::new(email.peek().to_string()),
        RecipientAccount::Phone { phone_number } => phone_number.clone(),
        RecipientAccount::SocialNetwork { social_network_id } => social_network_id.clone(),
    };
    Ok(non_blank(Some(&account_reference)))
}

/// A truncated card number is exactly the first 6 and the last 4 digits. Anything else could
/// put a full card number in `account_reference`, so it is refused, not trimmed.
fn get_truncated_card_reference(
    card_isin: &Secret<String>,
    last4: &Secret<String>,
) -> Result<Secret<String>, error_stack::Report<IntegrationError>> {
    let is_digits = |value: &str, length: usize| {
        value.len() == length && value.bytes().all(|byte| byte.is_ascii_digit())
    };
    let invalid = |field_name| {
        report!(IntegrationError::InvalidDataFormat {
            field_name,
            context: IntegrationErrorContext {
                suggested_action: Some(
                    "Send only the first 6 digits of the card number in card_isin and its last 4 \
                     digits in last4."
                        .to_owned(),
                ),
                ..Default::default()
            },
        })
    };
    if !is_digits(card_isin.peek(), 6) {
        Err(invalid("recipient_details.account.card_isin"))?
    }
    if !is_digits(last4.peek(), 4) {
        Err(invalid("recipient_details.account.last4"))?
    }
    Ok(Secret::new(format!("{}{}", card_isin.peek(), last4.peek())))
}

/// Builds the AFT fields, or `None` when the payment is not an AFT. Only the flag decides:
/// callers fill `sender_details` on ordinary payments too.
fn get_stripe_account_funding_data<T: PaymentMethodDataTypes>(
    is_account_funding_transaction: Option<bool>,
    payment_method_data: &PaymentMethodData<T>,
    payment_method_type: Option<common_enums::PaymentMethodType>,
    sender_details: Option<&SenderDetails>,
    recipient_details: Option<&RecipientDetails>,
    customer: Option<&CustomerInfo>,
    additional_connector_details: Option<&AdditionalConnectorDetails>,
) -> Result<Option<StripeAccountFundingData>, error_stack::Report<IntegrationError>> {
    if is_account_funding_transaction != Some(true) {
        return Ok(None);
    }
    validate_account_funding_payment_method(payment_method_data, payment_method_type)?;

    let sender = match sender_details.ok_or_else(missing_field_err("sender_details"))? {
        SenderDetails::Individual(individual) => individual,
        SenderDetails::Corporate(_) => Err(report!(IntegrationError::NotSupported {
            message: "a company as the sender of an account funding transaction".to_string(),
            connector: "stripe",
            context: IntegrationErrorContext::default(),
        }))?,
    };
    let sender_address = sender.address.as_ref();
    let sender_date_of_birth = sender
        .date_of_birth
        .as_ref()
        .or_else(|| customer.and_then(|customer| customer.date_of_birth.as_ref()))
        .map(PeekInterface::peek);

    let recipient = recipient_details.ok_or_else(missing_field_err("recipient_details"))?;
    let recipient_address = recipient.address.as_ref();
    let recipient_date_of_birth = recipient.date_of_birth.as_ref().map(PeekInterface::peek);

    Ok(Some(StripeAccountFundingData {
        transaction_type: StripeMoneyServicesTransactionType::AccountFunding,
        sender_given_name: non_blank(sender.first_name.as_ref())
            .ok_or_else(missing_field_err("sender_details.individual.first_name"))?,
        sender_surname: non_blank(sender.last_name.as_ref())
            .ok_or_else(missing_field_err("sender_details.individual.last_name"))?,
        sender_email: sender.email.clone(),
        sender_phone: PhoneDetails {
            number: sender.phone_number.clone(),
            country_code: sender.phone_country_code.clone(),
        }
        .get_e123_phone_number(),
        sender_address_line1: non_blank(sender_address.and_then(|a| a.line1.as_ref())),
        sender_address_line2: non_blank(sender_address.and_then(|a| a.line2.as_ref())),
        sender_address_city: non_blank(sender_address.and_then(|a| a.city.as_ref())),
        sender_address_state: non_blank(sender_address.and_then(|a| a.state.as_ref())),
        sender_address_postal_code: non_blank(sender_address.and_then(|a| a.zip.as_ref())),
        sender_address_country: sender_address.and_then(|a| a.country),
        sender_date_of_birth_day: sender_date_of_birth.map(|date| Secret::new(date.day())),
        sender_date_of_birth_month: sender_date_of_birth
            .map(|date| Secret::new(date.month().into())),
        sender_date_of_birth_year: sender_date_of_birth.map(|date| Secret::new(date.year())),
        beneficiary_given_name: non_blank(recipient_address.and_then(|a| a.first_name.as_ref()))
            .ok_or_else(missing_field_err("recipient_details.address.first_name"))?,
        beneficiary_surname: non_blank(recipient_address.and_then(|a| a.last_name.as_ref()))
            .ok_or_else(missing_field_err("recipient_details.address.last_name"))?,
        beneficiary_email: recipient.email.clone(),
        beneficiary_phone: non_blank(recipient.phone_number.as_ref()),
        beneficiary_address_line1: non_blank(recipient_address.and_then(|a| a.line1.as_ref())),
        beneficiary_address_line2: non_blank(recipient_address.and_then(|a| a.line2.as_ref())),
        beneficiary_address_city: non_blank(recipient_address.and_then(|a| a.city.as_ref())),
        beneficiary_address_state: non_blank(
            recipient_address
                .and_then(|a| a.get_optional_state())
                .as_ref(),
        ),
        beneficiary_address_postal_code: non_blank(recipient_address.and_then(|a| a.zip.as_ref())),
        beneficiary_address_country: recipient_address.and_then(|a| a.country),
        beneficiary_date_of_birth_day: recipient_date_of_birth.map(|date| Secret::new(date.day())),
        beneficiary_date_of_birth_month: recipient_date_of_birth
            .map(|date| Secret::new(date.month().into())),
        beneficiary_date_of_birth_year: recipient_date_of_birth
            .map(|date| Secret::new(date.year())),
        beneficiary_account_reference: recipient
            .account
            .as_ref()
            .map(get_stripe_account_reference)
            .transpose()?
            .flatten(),
        digital_asset_category: additional_connector_details
            .and_then(|details| details.digital_asset_category)
            .map(StripeDigitalAssetCategory::from),
    }))
}

/// An AFT always pins the PaymentIntent to cards. Without `payment_method_types`, the AFT API
/// version adds every payment method enabled on the Stripe account.
fn get_payment_intent_payment_method_types(
    payment_method_types: Option<StripePaymentMethodType>,
    account_funding: Option<&StripeAccountFundingData>,
) -> Option<StripePaymentMethodType> {
    match account_funding {
        Some(_) => Some(StripePaymentMethodType::Card),
        None => payment_method_types,
    }
}

/// Whether a connector token is a Stripe card token (`tok_...`, minted by `POST /v1/tokens`)
/// rather than a PaymentMethod id (`pm_...`). A card token is sent as
/// `payment_method_data[card][token]`, never as `payment_method`.
fn is_stripe_card_token(token: &Secret<String>) -> bool {
    token.peek().starts_with("tok_")
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        StripeRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PaymentIntentRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        value: StripeRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let item = value.router_data;

        // G-Authorize-01: Stripe requires a PaymentIntent `amount` to be a positive integer
        // (https://docs.stripe.com/api/payment_intents/create#create_payment_intent-amount).
        if item.request.money.amount() < MinorUnit::zero() {
            return Err(error_stack::report!(IntegrationError::InvalidDataFormat {
                field_name: "amount",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "send a PaymentIntent amount greater than zero".to_string(),
                    ),
                    doc_url: Some(
                        "https://docs.stripe.com/api/payment_intents/create".to_string(),
                    ),
                    additional_context: Some(
                        "Stripe requires a PaymentIntent amount to be a positive integer; a negative amount cannot be authorized"
                            .to_string(),
                    ),
                },
            }));
        }

        // A $0 verification is a SetupIntent. Refused before the payment-method dispatch so it
        // holds for every payment method and no HTTP call is built.
        if item.request.money.amount() == MinorUnit::zero() {
            return Err(error_stack::report!(IntegrationError::NotSupported {
                message: "zero-amount PaymentIntent".to_string(),
                connector: "stripe",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "use PaymentService/SetupRecurring (SetupIntent) for a $0 verification"
                            .to_string(),
                    ),
                    doc_url: Some(
                        "https://docs.stripe.com/api/payment_intents/create".to_string(),
                    ),
                    additional_context: Some(
                        "Stripe requires a PaymentIntent amount to be a positive integer; an amount of 0 cannot be authorized"
                            .to_string(),
                    ),
                },
            }));
        }

        let account_funding = get_stripe_account_funding_data(
            item.request.is_account_funding_transaction,
            &item.request.payment_method_data,
            item.request.payment_method_type,
            item.request.sender_details.as_ref(),
            item.request.recipient_details.as_ref(),
            item.request.customer.as_ref(),
            item.request.additional_connector_details.as_ref(),
        )?;

        let token_request_three_d_secure = get_token_request_three_d_secure(
            &item.request.payment_method_data,
            item.request.get_optional_payment_method_type(),
            item.resource_common_data.auth_type,
            item.request.router_return_url.as_deref(),
        );

        let (transfer_account_id, charge_type, application_fees) = (None, None, None);

        // Stripe reads the wallet off the token itself, so `payment_method_types[0]` follows the
        // wallet rather than the token: Apple Pay sends none, Google Pay sends `card`. Mirrors
        // `get_stripe_payment_method_type_from_wallet_data` on the hyperswitch side.
        let (card_token, payment_method_id, card_token_pm_type) = match &item
            .request
            .payment_method_data
        {
            PaymentMethodData::PaymentMethodToken(pmt) => match pmt.token_payment_method_type {
                Some(payment_method_data::TokenPaymentMethod::ApplePay) => {
                    (Some(pmt.token.clone()), None, None)
                }
                Some(payment_method_data::TokenPaymentMethod::GooglePay) => (
                    Some(pmt.token.clone()),
                    None,
                    Some(StripePaymentMethodType::Card),
                ),
                // An untyped token (PaymentService/TokenAuthorize carries no wallet type) that
                // is a Stripe card token - `tok_...`, minted by `POST /v1/tokens` - is never a
                // PaymentMethod id: Stripe answers "A token may not be passed in as a
                // PaymentMethod. Instead, use payment_method_data with type=card and
                // card[token]". Send it the way Stripe asks.
                None if is_stripe_card_token(&pmt.token) => (Some(pmt.token.clone()), None, None),
                // A Klarna PaymentMethod (`pm_...`) is sent as `payment_method`, like an untyped
                // one; its `payment_method_types[0]=klarna` is set below.
                Some(payment_method_data::TokenPaymentMethod::Klarna) | None => {
                    (None, Some(pmt.token.clone()), None)
                }
            },
            _ => (None, None, None),
        };
        let payment_method_token = card_token.clone().or(payment_method_id.clone());
        // Stripe's split-payment tokenize flow replaces the billing block and browser info with
        // the tokenized payment method (`pm_...`), but only for *card* and *Klarna* PaymentMethods:
        // hyperswitch's `is_payment_method_tokenize_flow_required` requires a card or Klarna
        // payment, and a wallet token (Apple Pay / Google Pay) is neither. `payment_method_id` is
        // the PaymentMethod arm of the match above, so gating on it keeps billing and browser info
        // on wallet tokens the way Direct does. Shipping is sent whenever it is complete (see
        // `get_payment_intent_shipping_address`).
        let is_tokenize_flow = payment_method_id.is_some()
            && matches!(
                item.request.split_payments,
                Some(SplitPaymentsDetails::StripeSplitPayment(_))
            );

        let amount = StripeAmountConvertor::convert(&item.request.money)?;
        let order_id = item
            .resource_common_data
            .connector_request_reference_id
            .clone();

        let shipping_address = get_payment_intent_shipping_address(&item.resource_common_data);

        let billing_address = if is_tokenize_flow {
            None
        } else {
            Some(StripeBillingAddress {
                city: item.resource_common_data.get_optional_billing_city(),
                country: item.resource_common_data.get_optional_billing_country(),
                address_line1: item.resource_common_data.get_optional_billing_line1(),
                address_line2: item.resource_common_data.get_optional_billing_line2(),
                zip_code: item.resource_common_data.get_optional_billing_zip(),
                state: item.resource_common_data.get_optional_billing_state(),
                name: item.resource_common_data.get_optional_billing_full_name(),
                email: item.resource_common_data.get_optional_billing_email(),
                phone: item
                    .resource_common_data
                    .get_optional_billing_phone_number(),
            })
        };

        let payment_method_options = None;

        let (
            payment_data,
            payment_method,
            billing_address,
            payment_method_types,
            setup_future_usage,
        ) = if let Some(card_token) = card_token {
            let setup_future_usage =
                if is_setup_future_usage_supported(item.request.payment_method_type) {
                    item.request.setup_future_usage
                } else {
                    None
                };

            (
                Some(StripePaymentMethodData::CardTokenPayment(
                    StripeCardTokenPayment {
                        payment_method_data_type: StripePaymentMethodType::Card,
                        token: card_token,
                    },
                )),
                None,
                billing_address.clone().unwrap_or_default(),
                card_token_pm_type,
                setup_future_usage,
            )
        } else if payment_method_token.is_some() {
            let setup_future_usage =
                if is_setup_future_usage_supported(item.request.payment_method_type) {
                    item.request.setup_future_usage
                } else {
                    None
                };

            // Stripe defaults payment_method_types to card, so a tokenized pay later payment
            // method needs its type on the PaymentIntent
            let payment_method_types =
                get_pay_later_payment_method_type(item.request.get_optional_payment_method_type());

            (
                None,
                None,
                StripeBillingAddress::default(),
                payment_method_types,
                setup_future_usage,
            )
        } else {
            let (payment_method_data, payment_method_type, billing_address) =
                create_stripe_payment_method(
                    &item.request.payment_method_data,
                    PaymentRequestDetails {
                        auth_type: item.resource_common_data.auth_type,
                        is_customer_initiated_mandate_payment: Some(
                            PaymentsAuthorizeData::is_customer_initiated_mandate_payment(
                                &item.request,
                            ),
                        ),
                        billing_address: billing_address.ok_or(
                            IntegrationError::MissingRequiredField {
                                field_name: "billing_address",
                                context: Default::default(),
                            },
                        )?,
                        request_incremental_authorization: item
                            .request
                            .request_incremental_authorization
                            .unwrap_or(false),
                        request_extended_authorization: item.request.request_extended_authorization,
                        request_overcapture: item
                            .request
                            .enable_overcapture
                            .and_then(get_stripe_overcapture_request),
                    },
                    item.request.authentication_data.as_ref(),
                )?;

            validate_shipping_address_against_payment_method(
                &item.resource_common_data,
                payment_method_type.as_ref(),
            )?;

            let (payment_method_data, payment_method_type) =
                match get_wallet_network_token_payment_data(
                    &item.request.payment_method_data,
                    account_funding.is_some(),
                )? {
                    Some(network_token_payment_data) => (
                        network_token_payment_data,
                        Some(StripePaymentMethodType::Card),
                    ),
                    None => (payment_method_data, payment_method_type),
                };

            let setup_future_usage =
                if is_setup_future_usage_supported(item.request.payment_method_type) {
                    item.request.setup_future_usage
                } else {
                    None
                };

            (
                Some(payment_method_data),
                None,
                billing_address,
                payment_method_type,
                setup_future_usage,
            )
        };

        let is_moto = get_stripe_moto_flag(
            &item.request.payment_method_data,
            item.request.get_optional_payment_method_type(),
            &item.request.payment_channel,
        );

        let setup_future_usage =
            override_setup_future_usage_for_split_payment(&item.request, setup_future_usage);
        let setup_future_usage = get_setup_future_usage_for_moto(setup_future_usage, is_moto);

        let setup_mandate_details = get_stripe_mandate_request(
            payment_method_types.as_ref(),
            setup_future_usage,
            item.request.setup_mandate_details.as_ref(),
            item.request.customer_acceptance.as_ref(),
            payment_method.is_some(),
        )?;

        let meta_data = get_transaction_metadata(item.request.metadata.clone(), order_id);

        // We pass browser_info only when payment_data exists.
        // Hence, we're pass Null during recurring payments as payment_method_data[type] is not passed
        let browser_info = if payment_data.is_some() && !is_tokenize_flow {
            item.request
                .browser_info
                .clone()
                .map(StripeBrowserInformation::from)
        } else {
            None
        };

        let charges = match &item.request.split_payments {
            Some(SplitPaymentsDetails::StripeSplitPayment(stripe_split_payment)) => {
                match &stripe_split_payment.charge_type {
                    common_enums::PaymentChargeType::Stripe(charge_type) => match charge_type {
                        common_enums::StripeChargeType::Direct => Some(IntentCharges {
                            application_fee_amount: stripe_split_payment.application_fees,
                            destination_account_id: None,
                        }),
                        common_enums::StripeChargeType::Destination => Some(IntentCharges {
                            application_fee_amount: stripe_split_payment.application_fees,
                            destination_account_id: Some(Secret::new(
                                stripe_split_payment.transfer_account_id.clone(),
                            )),
                        }),
                    },
                }
            }
            Some(SplitPaymentsDetails::AdyenSplitPayment(_)) | None => None,
        };

        let charges_in = if charges.is_none() {
            match charge_type {
                Some(common_enums::PaymentChargeType::Stripe(
                    common_enums::StripeChargeType::Direct,
                )) => Some(IntentCharges {
                    application_fee_amount: application_fees, // default to 0 if None
                    destination_account_id: None,
                }),
                Some(common_enums::PaymentChargeType::Stripe(
                    common_enums::StripeChargeType::Destination,
                )) => Some(IntentCharges {
                    application_fee_amount: application_fees,
                    destination_account_id: transfer_account_id,
                }),
                _ => None,
            }
        } else {
            charges
        };

        let pm = match (payment_method, payment_method_id) {
            (Some(method), _) => Some(Secret::new(method)),
            (None, Some(token)) => Some(token),
            (None, None) => None,
        };

        validate_off_session_mandate(
            payment_method_types.as_ref(),
            setup_future_usage,
            setup_mandate_details.as_ref(),
            "customer_acceptance",
        )?;

        let error_on_requires_action =
            get_external_three_ds_error_on_requires_action(payment_data.as_ref());

        validate_three_ds_return_url(
            &item.request.payment_method_data,
            item.request.get_optional_payment_method_type(),
            item.resource_common_data.auth_type,
            item.request.router_return_url.as_deref(),
            error_on_requires_action.is_some(),
        )?;

        // on_behalf_of is only supported for destination charges, not direct charges
        let on_behalf_of = match &item.request.split_payments {
            Some(SplitPaymentsDetails::StripeSplitPayment(stripe_split_payment)) => {
                match &stripe_split_payment.charge_type {
                    common_enums::PaymentChargeType::Stripe(
                        common_enums::StripeChargeType::Destination,
                    ) => stripe_split_payment.on_behalf_of.clone(),
                    _ => None,
                }
            }
            _ => None,
        };

        Ok(Self {
            amount,                                      //hopefully we don't loose some cents here
            currency: item.request.currency.to_string(), //we need to copy the value and not transfer ownership
            statement_descriptor_suffix: item
                .request
                .billing_descriptor
                .as_ref()
                .and_then(|descriptor| descriptor.statement_descriptor_suffix.clone()),
            statement_descriptor: item
                .request
                .billing_descriptor
                .as_ref()
                .and_then(|descriptor| descriptor.statement_descriptor.clone()),
            meta_data,
            return_url: item
                .request
                .router_return_url
                .clone()
                .unwrap_or_else(|| "https://juspay.in/".to_string()),
            confirm: true, // Stripe requires confirm to be true if return URL is present
            description: item.resource_common_data.description.clone(),
            shipping: shipping_address,
            billing: billing_address,
            capture_method: StripeCaptureMethod::from(item.request.capture_method),
            payment_data,
            payment_method_options,
            payment_method: pm,
            customer: item
                .resource_common_data
                .connector_customer
                .clone()
                .map(Secret::new),
            setup_mandate_details,
            off_session: item.request.off_session,
            setup_future_usage,

            payment_method_types: get_payment_intent_payment_method_types(
                payment_method_types,
                account_funding.as_ref(),
            ),
            expand: Some(ExpandableObjects::LatestCharge),
            browser_info,
            charges: charges_in,
            line_items: create_stripe_line_items_data(
                item.resource_common_data.l2_l3_data.as_deref(),
            ),
            moto: is_moto,
            on_behalf_of,
            error_on_requires_action,
            token_request_three_d_secure,
            account_funding,
        })
    }
}

fn get_stripe_overcapture_request(
    enable_overcapture: bool,
) -> Option<StripeRequestOvercaptureBool> {
    match enable_overcapture {
        true => Some(StripeRequestOvercaptureBool::IfAvailable),
        false => None,
    }
}

impl From<BrowserInformation> for StripeBrowserInformation {
    fn from(item: BrowserInformation) -> Self {
        Self {
            ip_address: item.ip_address.map(|ip| Secret::new(ip.to_string())),
            user_agent: item.user_agent,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct StripeSplitPaymentRequest {
    pub charge_type: Option<common_enums::PaymentChargeType>,
    pub application_fees: Option<MinorUnit>,
    pub transfer_account_id: Option<Secret<String>>,
    pub on_behalf_of: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct PaymentIncrementalAuthRequest {
    pub amount: MinorUnit,
}

#[derive(Clone, Default, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StripePaymentStatus {
    Succeeded,
    Failed,
    #[default]
    Processing,
    #[serde(rename = "requires_action")]
    RequiresCustomerAction,
    #[serde(rename = "requires_payment_method")]
    RequiresPaymentMethod,
    RequiresConfirmation,
    Canceled,
    RequiresCapture,
    Chargeable,
    Consumed,
    Pending,
    /// A status Stripe has not documented for PaymentIntent / SetupIntent
    /// (https://docs.stripe.com/api/payment_intents/object#payment_intent_object-status).
    /// Kept non-terminal so a later sync settles it instead of failing deserialization.
    #[serde(other)]
    Unknown,
}

impl From<StripePaymentStatus> for common_enums::AttemptStatus {
    fn from(item: StripePaymentStatus) -> Self {
        match item {
            StripePaymentStatus::Succeeded => Self::Charged,
            StripePaymentStatus::Failed => Self::Failure,
            StripePaymentStatus::Processing => Self::Authorizing,
            StripePaymentStatus::RequiresCustomerAction => Self::AuthenticationPending,
            // Make the payment attempt status as failed
            StripePaymentStatus::RequiresPaymentMethod => Self::Failure,
            StripePaymentStatus::RequiresConfirmation => Self::ConfirmationAwaited,
            StripePaymentStatus::Canceled => Self::Voided,
            StripePaymentStatus::RequiresCapture => Self::Authorized,
            StripePaymentStatus::Chargeable => Self::Authorizing,
            StripePaymentStatus::Consumed => Self::Authorizing,
            StripePaymentStatus::Pending => Self::Pending,
            StripePaymentStatus::Unknown => Self::Pending,
        }
    }
}

#[derive(Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct PaymentIntentResponse {
    pub id: String,
    // Stripe's own docs guarantee this, but HS treats it as optional (matching what's actually
    // been observed on the wire) -- kept in parity so a response HS parses successfully doesn't
    // fail here.
    pub object: Option<String>,
    pub amount: MinorUnit,
    #[serde(default, deserialize_with = "deserialize_zero_minor_amount_as_none")]
    // stripe gives amount_captured as 0 for payment intents instead of null
    pub amount_received: Option<MinorUnit>,
    pub amount_capturable: Option<MinorUnit>,
    pub currency: String,
    pub status: StripePaymentStatus,
    pub client_secret: Option<Secret<String>>,
    #[serde(default, with = "common_utils::custom_serde::timestamp::option")]
    pub created: Option<PrimitiveDateTime>,
    pub customer: Option<Secret<String>>,
    pub payment_method: Option<Secret<String>>,
    pub description: Option<String>,
    pub statement_descriptor: Option<String>,
    pub statement_descriptor_suffix: Option<String>,
    pub metadata: Option<StripeMetadata>,
    pub next_action: Option<StripeNextActionResponse>,
    pub payment_method_options: Option<StripePaymentMethodOptions>,
    pub last_payment_error: Option<ErrorDetails>,
    pub latest_attempt: Option<LatestAttempt>, //need a merchant to test this
    pub latest_charge: Option<StripeChargeEnum>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct StripeSourceResponse {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ach_credit_transfer: Option<AchCreditTransferResponse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub multibanco: Option<MultibancoCreditTransferResponse>,
    pub receiver: AchReceiverDetails,
    pub status: StripePaymentStatus,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct AchCreditTransferResponse {
    pub account_number: Secret<String>,
    pub bank_name: Secret<String>,
    pub routing_number: Secret<String>,
    pub swift_code: Secret<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct MultibancoCreditTransferResponse {
    pub reference: Secret<String>,
    pub entity: Secret<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct AchReceiverDetails {
    pub amount_received: MinorUnit,
    pub amount_charged: MinorUnit,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct SepaAndBacsBankTransferInstructions {
    pub bacs_bank_instructions: Option<BacsFinancialDetails>,
    pub sepa_bank_instructions: Option<SepaFinancialDetails>,
    pub receiver: SepaAndBacsReceiver,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Serialize)]
pub struct QrCodeNextInstructions {
    pub image_data_url: Url,
    pub display_to_timestamp: Option<i64>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct SepaAndBacsReceiver {
    pub amount_received: MinorUnit,
    pub amount_remaining: MinorUnit,
}

#[derive(Deserialize, Debug, Serialize)]
pub struct PaymentIntentSyncResponse {
    #[serde(flatten)]
    payment_intent_fields: PaymentIntentResponse,
    pub latest_charge: Option<StripeChargeEnum>,
}

#[derive(Debug, Eq, PartialEq, Deserialize, Clone, Serialize)]
#[serde(untagged)]
pub enum StripeChargeEnum {
    ChargeId(String),
    ChargeObject(Box<StripeCharge>),
}

impl StripeChargeEnum {
    pub fn get_overcapture_status(&self) -> Option<bool> {
        match self {
            Self::ChargeObject(charge_object) => charge_object
                .payment_method_details
                .as_ref()
                .and_then(|payment_method_details| match payment_method_details {
                    StripePaymentMethodDetailsResponse::Card { card } => card
                        .overcapture
                        .as_ref()
                        .and_then(|overcapture| match overcapture.status {
                            Some(StripeOvercaptureStatus::Available) => Some(true),
                            Some(StripeOvercaptureStatus::Unavailable) => Some(false),
                            None => None,
                        }),
                    _ => None,
                }),
            _ => None,
        }
    }

    pub fn get_maximum_capturable_amount(&self) -> Option<MinorUnit> {
        match self {
            Self::ChargeObject(charge_object) => {
                if let Some(payment_method_details) = charge_object.payment_method_details.as_ref()
                {
                    match payment_method_details {
                        StripePaymentMethodDetailsResponse::Card { card } => card
                            .overcapture
                            .clone()
                            .filter(|overcapture| {
                                matches!(
                                    overcapture.status,
                                    Some(StripeOvercaptureStatus::Available)
                                )
                            })
                            .and_then(|overcapture_data| {
                                overcapture_data.maximum_amount_capturable
                            }),
                        _ => None,
                    }
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StripeCharge {
    pub id: String,
    pub payment_method_details: Option<StripePaymentMethodDetailsResponse>,
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StripeBankRedirectDetails {
    #[serde(rename = "generated_sepa_debit")]
    attached_payment_method: Option<Secret<String>>,
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StripeCashappDetails {
    buyer_id: Option<String>,
    cashtag: Option<String>,
}

impl Deref for PaymentIntentSyncResponse {
    type Target = PaymentIntentResponse;

    fn deref(&self) -> &Self::Target {
        &self.payment_intent_fields
    }
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StripeAdditionalCardDetails {
    checks: Option<Value>,
    three_d_secure: Option<Value>,
    network_transaction_id: Option<String>,
    extended_authorization: Option<StripeExtendedAuthorizationResponse>,
    #[serde(default, with = "custom_serde::timestamp::option")]
    capture_before: Option<PrimitiveDateTime>,
    overcapture: Option<StripeOvercaptureResponse>,
    payment_account_reference: Option<String>,
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StripeExtendedAuthorizationResponse {
    status: Option<StripeExtendedAuthorizationStatus>,
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StripeExtendedAuthorizationStatus {
    Disabled,
    Enabled,
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StripeOvercaptureResponse {
    status: Option<StripeOvercaptureStatus>,
    #[serde(default, deserialize_with = "deserialize_zero_minor_amount_as_none")]
    // stripe gives amount_captured as 0 for payment intents instead of null
    maximum_amount_capturable: Option<MinorUnit>,
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StripeOvercaptureStatus {
    Available,
    Unavailable,
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum StripePaymentMethodDetailsResponse {
    //only ideal and bancontact is supported by stripe for recurring payment in bank redirect
    Ideal {
        ideal: StripeBankRedirectDetails,
    },
    Bancontact {
        bancontact: StripeBankRedirectDetails,
    },

    //other payment method types supported by stripe. To avoid deserialization error.
    Blik,
    Eps,
    Fpx,
    Giropay,
    #[serde(rename = "p24")]
    Przelewy24,
    Card {
        card: StripeAdditionalCardDetails,
    },
    Cashapp {
        cashapp: StripeCashappDetails,
    },
    Klarna,
    Affirm,
    AfterpayClearpay,
    Alma,
    AmazonPay,
    ApplePay,
    #[serde(rename = "us_bank_account")]
    Ach,
    #[serde(rename = "sepa_debit")]
    Sepa,
    #[serde(rename = "au_becs_debit")]
    Becs,
    #[serde(rename = "bacs_debit")]
    Bacs,
    #[serde(rename = "wechat_pay")]
    Wechatpay,
    Alipay,
    CustomerBalance,
    RevolutPay,
}

pub struct AdditionalPaymentMethodDetails {
    pub payment_checks: Option<Value>,
    pub authentication_details: Option<Value>,
    pub extended_authorization: Option<StripeExtendedAuthorizationResponse>,
    pub capture_before: Option<PrimitiveDateTime>,
}

impl From<&AdditionalPaymentMethodDetails> for AdditionalPaymentMethodConnectorResponse {
    fn from(item: &AdditionalPaymentMethodDetails) -> Self {
        Self::Card {
            authentication_data: item.authentication_details.clone(),
            payment_checks: item.payment_checks.clone(),
            card_network: None,
            domestic_network: None,
            auth_code: None,
            processor_card_network: None,
            card_subtype: None,
            card_segment_type: None,
            funding_source: None,
            card_type: None,
            issuer_name: None,
            issuer_country: None,
        }
    }
}

impl StripePaymentMethodDetailsResponse {
    pub fn get_additional_payment_method_data(&self) -> Option<AdditionalPaymentMethodDetails> {
        match self {
            Self::Card { card } => Some(AdditionalPaymentMethodDetails {
                payment_checks: card.checks.clone(),
                authentication_details: card.three_d_secure.clone(),
                extended_authorization: card.extended_authorization.clone(),
                capture_before: card.capture_before,
            }),
            Self::Ideal { .. }
            | Self::Bancontact { .. }
            | Self::Blik
            | Self::Eps
            | Self::Fpx
            | Self::Giropay
            | Self::Przelewy24
            | Self::Klarna
            | Self::Affirm
            | Self::AfterpayClearpay
            | Self::Alma
            | Self::AmazonPay
            | Self::ApplePay
            | Self::Ach
            | Self::Sepa
            | Self::Becs
            | Self::Bacs
            | Self::Wechatpay
            | Self::Alipay
            | Self::CustomerBalance
            | Self::RevolutPay
            | Self::Cashapp { .. } => None,
        }
    }
}

#[derive(Deserialize)]
pub struct SetupIntentSyncResponse {
    #[serde(flatten)]
    setup_intent_fields: SetupMandateResponse,
}

impl Deref for SetupIntentSyncResponse {
    type Target = SetupMandateResponse;

    fn deref(&self) -> &Self::Target {
        &self.setup_intent_fields
    }
}

impl From<SetupIntentSyncResponse> for PaymentIntentSyncResponse {
    fn from(value: SetupIntentSyncResponse) -> Self {
        Self {
            payment_intent_fields: value.setup_intent_fields.into(),
            latest_charge: None,
        }
    }
}

impl From<SetupMandateResponse> for PaymentIntentResponse {
    fn from(value: SetupMandateResponse) -> Self {
        Self {
            id: value.id,
            object: value.object,
            status: value.status,
            client_secret: Some(value.client_secret),
            customer: value.customer,
            description: None,
            statement_descriptor: value.statement_descriptor,
            statement_descriptor_suffix: value.statement_descriptor_suffix,
            metadata: value.metadata,
            next_action: value.next_action,
            payment_method_options: value.payment_method_options,
            last_payment_error: value.last_setup_error,
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct SetupMandateResponse {
    pub id: String,
    // See PaymentIntentResponse::object -- optional in parity with HS/observed Stripe behavior.
    pub object: Option<String>,
    pub status: StripePaymentStatus, // Change to SetupStatus
    pub client_secret: Secret<String>,
    pub customer: Option<Secret<String>>,
    pub payment_method: Option<String>,
    pub statement_descriptor: Option<String>,
    pub statement_descriptor_suffix: Option<String>,
    pub metadata: Option<StripeMetadata>,
    pub next_action: Option<StripeNextActionResponse>,
    pub payment_method_options: Option<StripePaymentMethodOptions>,
    pub latest_attempt: Option<LatestAttempt>,
    pub last_setup_error: Option<ErrorDetails>,
}

fn extract_payment_method_connector_response_from_latest_charge(
    stripe_charge_enum: &StripeChargeEnum,
    created_at: Option<PrimitiveDateTime>,
) -> Option<ConnectorResponseData> {
    let is_overcapture_enabled = stripe_charge_enum.get_overcapture_status();
    let additional_payment_method_details =
        if let StripeChargeEnum::ChargeObject(charge_object) = stripe_charge_enum {
            charge_object
                .payment_method_details
                .as_ref()
                .and_then(StripePaymentMethodDetailsResponse::get_additional_payment_method_data)
        } else {
            None
        };

    let additional_payment_method_data = additional_payment_method_details
        .as_ref()
        .map(AdditionalPaymentMethodConnectorResponse::from);
    let extended_authorization_data =
        additional_payment_method_details
            .as_ref()
            .and_then(|additional_payment_methods_details| {
                get_extended_authorization_data(additional_payment_methods_details, created_at)
            });

    if additional_payment_method_data.is_some()
        || extended_authorization_data.is_some()
        || is_overcapture_enabled.is_some()
    {
        Some(ConnectorResponseData::new(
            additional_payment_method_data,
            is_overcapture_enabled,
            extended_authorization_data,
        ))
    } else {
        None
    }
}

fn get_extended_authorization_data(
    item: &AdditionalPaymentMethodDetails,
    created_at: Option<PrimitiveDateTime>,
) -> Option<ExtendedAuthorizationResponseData> {
    match item
        .extended_authorization
        .as_ref()
        .map(|extended_authorization| {
            matches!(
                extended_authorization.status,
                Some(StripeExtendedAuthorizationStatus::Enabled)
            )
        }) {
        Some(true) => Some(ExtendedAuthorizationResponseData {
            extended_authentication_applied: Some(true),
            capture_before: item.capture_before,
            extended_authorization_last_applied_at: created_at,
        }),
        Some(false) => Some(ExtendedAuthorizationResponseData {
            extended_authentication_applied: Some(false),
            capture_before: None,
            extended_authorization_last_applied_at: None,
        }),
        None => None,
    }
}

impl<F, Req, PM> TryFrom<ResponseRouterData<PaymentIntentResponse, StripeRouterData<Self, PM>>>
    for RouterDataV2<F, PaymentFlowData, Req, PaymentsResponseData>
where
    Req: SplitPaymentData + GetRequestIncrementalAuthorization,
    PM: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PaymentIntentResponse, StripeRouterData<Self, PM>>,
    ) -> Result<Self, Self::Error> {
        let connector = item.router_data.connector;
        let item = ResponseRouterData {
            response: item.response,
            router_data: item.router_data.router_data,
            http_code: item.http_code,
        };
        let redirect_data = item.response.next_action.clone();
        let redirection_data = redirect_data
            .and_then(|redirection_data| redirection_data.get_url())
            .map(|redirection_url| RedirectForm::from((redirection_url, Method::Get)));

        let mandate_reference = item.response.payment_method.map(|payment_method_id| {
            // Implemented Save and re-use payment information for recurring charges
            // For more info: https://docs.stripe.com/recurring-payments#accept-recurring-payments
            // For backward compatibility payment_method_id & connector_mandate_id is being populated with the same value
            let connector_mandate_id = Some(payment_method_id.clone().expose());
            let payment_method_id = Some(payment_method_id.expose());

            let mandate_metadata: Option<Secret<Value>> =
                match item.router_data.request.get_split_payment_data() {
                    Some(SplitPaymentsDetails::StripeSplitPayment(stripe_split_data)) => {
                        Some(Secret::new(serde_json::json!({
                            "transfer_account_id": stripe_split_data.transfer_account_id,
                            "charge_type": stripe_split_data.charge_type,
                            "application_fees": stripe_split_data.application_fees,
                            "on_behalf_of": stripe_split_data.on_behalf_of,
                        })))
                    }
                    _ => None,
                };

            MandateReference {
                connector_mandate_id,
                payment_method_id,
                connector_mandate_request_reference_id: None,
                mandate_metadata,
            }
        });

        //Note: we might have to call retrieve_setup_intent to get the network_transaction_id in case its not sent in PaymentIntentResponse
        // Or we identify the mandate txns before hand and always call SetupIntent in case of mandate payment call
        let card_details_from_latest_charge = match item.response.latest_charge.as_ref() {
            Some(StripeChargeEnum::ChargeObject(charge_object)) => charge_object
                .payment_method_details
                .as_ref()
                .and_then(|payment_method_details| match payment_method_details {
                    StripePaymentMethodDetailsResponse::Card { card } => Some(card),
                    _ => None,
                }),
            _ => None,
        };

        let network_txn_id =
            card_details_from_latest_charge.and_then(|card| card.network_transaction_id.clone());
        let payment_account_reference =
            card_details_from_latest_charge.and_then(|card| card.payment_account_reference.clone());

        let connector_metadata = get_connector_metadata(
            item.response.next_action.as_ref(),
            item.response.amount,
            item.http_code,
        )?;

        let status = common_enums::AttemptStatus::from(item.response.status);

        let response = if is_payment_failure(status) {
            *get_stripe_payments_response_data(
                &item.response.last_payment_error,
                item.http_code,
                item.response.id.clone(),
            )
        } else {
            let splits = item
                .response
                .latest_charge
                .as_ref()
                .map(|charge| match charge {
                    StripeChargeEnum::ChargeId(charges) => charges.clone(),
                    StripeChargeEnum::ChargeObject(charge) => charge.id.clone(),
                })
                .and_then(|charge_id| {
                    construct_charge_response(charge_id, &item.router_data.request)
                });
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(item.response.id.clone()),
                redirection_data: redirection_data.map(Box::new),
                mandate_reference: mandate_reference.map(Box::new),
                connector_metadata,
                network_txn_id,
                network_txn_link_id: None,
                connector_response_reference_id: Some(item.response.id),
                incremental_authorization_allowed: item
                    .router_data
                    .request
                    .get_request_incremental_authorization(),
                status_code: item.http_code,
                splits,
                payment_account_reference,
            })
        };

        let connector_response_data =
            item.response
                .latest_charge
                .as_ref()
                .and_then(|latest_charge| {
                    extract_payment_method_connector_response_from_latest_charge(
                        latest_charge,
                        item.response.created,
                    )
                });

        let amount_capturable = item
            .response
            .latest_charge
            .as_ref()
            .and_then(StripeChargeEnum::get_maximum_capturable_amount);
        let response_currency = item
            .router_data
            .resource_common_data
            .money
            .as_ref()
            .map(|money| money.currency())
            .unwrap_or_default();

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                captured_money: item
                    .response
                    .amount_received
                    .map(|amount| {
                        crate::utils::response_amount_to_money(
                            &connector,
                            amount,
                            response_currency,
                            item.http_code,
                            domain_types::connector_types::ConnectorEnum::Stripe,
                        )
                    })
                    .transpose()?,
                connector_response: connector_response_data,
                capturable_money: amount_capturable
                    .map(|amount| {
                        crate::utils::response_amount_to_money(
                            &connector,
                            amount,
                            response_currency,
                            item.http_code,
                            domain_types::connector_types::ConnectorEnum::Stripe,
                        )
                    })
                    .transpose()?,
                ..item.router_data.resource_common_data
            },
            response,
            ..item.router_data
        })
    }
}

impl From<StripePaymentStatus> for common_enums::AuthorizationStatus {
    fn from(item: StripePaymentStatus) -> Self {
        match item {
            StripePaymentStatus::Succeeded
            | StripePaymentStatus::RequiresCapture
            | StripePaymentStatus::Chargeable
            | StripePaymentStatus::RequiresCustomerAction
            | StripePaymentStatus::RequiresConfirmation
            | StripePaymentStatus::Consumed => Self::Success,
            StripePaymentStatus::Processing
            | StripePaymentStatus::Pending
            | StripePaymentStatus::Unknown => Self::Processing,
            StripePaymentStatus::Failed
            | StripePaymentStatus::Canceled
            | StripePaymentStatus::RequiresPaymentMethod => Self::Failure,
        }
    }
}

pub fn get_connector_metadata(
    next_action: Option<&StripeNextActionResponse>,
    amount: MinorUnit,
    http_status: u16,
) -> CustomResult<Option<Value>, ConnectorError> {
    let next_action_response = next_action
        .and_then(|next_action_response| match next_action_response {
            StripeNextActionResponse::DisplayBankTransferInstructions(response) => {
                match response.financial_addresses.clone() {
                    FinancialInformation::StripeFinancialInformation(financial_addresses) => {
                        let bank_instructions = financial_addresses.first();
                        let (sepa_bank_instructions, bacs_bank_instructions) = bank_instructions
                            .map_or((None, None), |financial_address| {
                                (
                                    financial_address.iban.to_owned().map(
                                        |sepa_financial_details| SepaFinancialDetails {
                                            account_holder_name: sepa_financial_details
                                                .account_holder_name,
                                            bic: sepa_financial_details.bic,
                                            country: sepa_financial_details.country,
                                            iban: sepa_financial_details.iban,
                                            reference: response.reference.to_owned(),
                                        },
                                    ),
                                    financial_address.sort_code.to_owned(),
                                )
                            });
                        let bank_transfer_instructions = SepaAndBacsBankTransferInstructions {
                            sepa_bank_instructions,
                            bacs_bank_instructions,
                            receiver: SepaAndBacsReceiver {
                                amount_received: amount - response.amount_remaining,
                                amount_remaining: response.amount_remaining,
                            },
                        };

                        Some(bank_transfer_instructions.encode_to_value())
                    }
                    FinancialInformation::AchFinancialInformation(financial_addresses) => {
                        let mut ach_financial_information = HashMap::new();
                        for address in financial_addresses {
                            match address.financial_details {
                                AchFinancialDetails::Aba(aba_details) => {
                                    ach_financial_information
                                        .insert("account_number", aba_details.account_number);
                                    ach_financial_information
                                        .insert("bank_name", aba_details.bank_name);
                                    ach_financial_information
                                        .insert("routing_number", aba_details.routing_number);
                                }
                                AchFinancialDetails::Swift(swift_details) => {
                                    ach_financial_information
                                        .insert("swift_code", swift_details.swift_code);
                                }
                            }
                        }

                        let ach_financial_information_value =
                            serde_json::to_value(ach_financial_information).ok()?;

                        let ach_transfer_instruction =
                            serde_json::from_value::<AchTransfer>(ach_financial_information_value)
                                .ok()?;

                        let bank_transfer_instructions = BankTransferNextStepsData {
                            bank_transfer_instructions: BankTransferInstructions::AchCreditTransfer(
                                Box::new(ach_transfer_instruction),
                            ),
                            receiver: None,
                        };

                        Some(bank_transfer_instructions.encode_to_value())
                    }
                }
            }
            StripeNextActionResponse::WechatPayDisplayQrCode(response) => {
                let wechat_pay_instructions = QrCodeNextInstructions {
                    image_data_url: response.image_data_url.to_owned(),
                    display_to_timestamp: None,
                };

                Some(wechat_pay_instructions.encode_to_value())
            }
            StripeNextActionResponse::CashappHandleRedirectOrDisplayQrCode(response) => {
                let cashapp_qr_instructions: QrCodeNextInstructions = QrCodeNextInstructions {
                    image_data_url: response.qr_code.image_url_png.to_owned(),
                    display_to_timestamp: response.qr_code.expires_at.to_owned(),
                };
                Some(cashapp_qr_instructions.encode_to_value())
            }
            StripeNextActionResponse::MultibancoDisplayDetails(response) => {
                let multibanco_bank_transfer_instructions = BankTransferNextStepsData {
                    bank_transfer_instructions: BankTransferInstructions::Multibanco(Box::new(
                        MultibancoTransferInstructions {
                            reference: response.clone().reference,
                            entity: response.clone().entity.expose(),
                        },
                    )),
                    receiver: None,
                };
                Some(multibanco_bank_transfer_instructions.encode_to_value())
            }
            _ => None,
        })
        .transpose()
        .change_context(crate::utils::response_handling_fail_for_connector(
            http_status,
            "stripe",
        ))?;
    Ok(next_action_response)
}

pub fn get_payment_method_id(
    latest_charge: Option<StripeChargeEnum>,
    payment_method_id_from_intent_root: Secret<String>,
) -> String {
    match latest_charge {
        Some(StripeChargeEnum::ChargeObject(charge)) => match charge.payment_method_details {
            Some(StripePaymentMethodDetailsResponse::Bancontact { bancontact }) => bancontact
                .attached_payment_method
                .map(|attached_payment_method| attached_payment_method.expose())
                .unwrap_or(payment_method_id_from_intent_root.expose()),
            Some(StripePaymentMethodDetailsResponse::Ideal { ideal }) => ideal
                .attached_payment_method
                .map(|attached_payment_method| attached_payment_method.expose())
                .unwrap_or(payment_method_id_from_intent_root.expose()),
            Some(StripePaymentMethodDetailsResponse::Blik)
            | Some(StripePaymentMethodDetailsResponse::Eps)
            | Some(StripePaymentMethodDetailsResponse::Fpx)
            | Some(StripePaymentMethodDetailsResponse::Giropay)
            | Some(StripePaymentMethodDetailsResponse::Przelewy24)
            | Some(StripePaymentMethodDetailsResponse::Card { .. })
            | Some(StripePaymentMethodDetailsResponse::Klarna)
            | Some(StripePaymentMethodDetailsResponse::Affirm)
            | Some(StripePaymentMethodDetailsResponse::AfterpayClearpay)
            | Some(StripePaymentMethodDetailsResponse::Alma)
            | Some(StripePaymentMethodDetailsResponse::AmazonPay)
            | Some(StripePaymentMethodDetailsResponse::ApplePay)
            | Some(StripePaymentMethodDetailsResponse::Ach)
            | Some(StripePaymentMethodDetailsResponse::Sepa)
            | Some(StripePaymentMethodDetailsResponse::Becs)
            | Some(StripePaymentMethodDetailsResponse::Bacs)
            | Some(StripePaymentMethodDetailsResponse::Wechatpay)
            | Some(StripePaymentMethodDetailsResponse::Alipay)
            | Some(StripePaymentMethodDetailsResponse::CustomerBalance)
            | Some(StripePaymentMethodDetailsResponse::Cashapp { .. })
            | Some(StripePaymentMethodDetailsResponse::RevolutPay)
            | None => payment_method_id_from_intent_root.expose(),
        },
        Some(StripeChargeEnum::ChargeId(_)) | None => payment_method_id_from_intent_root.expose(),
    }
}

impl<F, PM: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<PaymentIntentSyncResponse, StripeRouterData<Self, PM>>>
    for RouterDataV2<F, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PaymentIntentSyncResponse, StripeRouterData<Self, PM>>,
    ) -> Result<Self, Self::Error> {
        let connector = item.router_data.connector;
        let item = ResponseRouterData {
            response: item.response,
            router_data: item.router_data.router_data,
            http_code: item.http_code,
        };
        let redirect_data = item.response.next_action.clone();
        let redirection_data = redirect_data
            .and_then(|redirection_data| redirection_data.get_url())
            .map(|redirection_url| RedirectForm::from((redirection_url, Method::Get)));

        let mandate_reference = item
            .response
            .payment_method
            .clone()
            .map(|payment_method_id| {
                // Implemented Save and re-use payment information for recurring charges
                // For more info: https://docs.stripe.com/recurring-payments#accept-recurring-payments
                // For backward compatibility payment_method_id & connector_mandate_id is being populated with the same value
                let payment_method_id =
                    get_payment_method_id(item.response.latest_charge.clone(), payment_method_id);

                MandateReference {
                    connector_mandate_id: Some(payment_method_id.clone()),
                    payment_method_id: Some(payment_method_id),
                    connector_mandate_request_reference_id: None,
                    mandate_metadata: None,
                }
            });

        let connector_metadata = get_connector_metadata(
            item.response.next_action.as_ref(),
            item.response.amount,
            item.http_code,
        )?;

        let status = common_enums::AttemptStatus::from(item.response.status.to_owned());

        let connector_response_data =
            item.response
                .latest_charge
                .as_ref()
                .and_then(|latest_charge| {
                    extract_payment_method_connector_response_from_latest_charge(
                        latest_charge,
                        item.response.created,
                    )
                });

        let response = if is_payment_failure(status) {
            *get_stripe_payments_response_data(
                &item.response.payment_intent_fields.last_payment_error,
                item.http_code,
                item.response.id.clone(),
            )
        } else {
            let card_details_from_latest_charge = match item.response.latest_charge.clone() {
                Some(StripeChargeEnum::ChargeObject(charge_object)) => charge_object
                    .payment_method_details
                    .and_then(|payment_method_details| match payment_method_details {
                        StripePaymentMethodDetailsResponse::Card { card } => Some(card),
                        _ => None,
                    }),
                _ => None,
            };

            let network_transaction_id = card_details_from_latest_charge
                .as_ref()
                .and_then(|card| card.network_transaction_id.clone());
            let payment_account_reference =
                card_details_from_latest_charge.and_then(|card| card.payment_account_reference);

            let splits = item
                .response
                .latest_charge
                .as_ref()
                .map(|charge| match charge {
                    StripeChargeEnum::ChargeId(charges) => charges.clone(),
                    StripeChargeEnum::ChargeObject(charge) => charge.id.clone(),
                })
                .and_then(|charge_id| {
                    construct_charge_response(charge_id, &item.router_data.request)
                });

            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(item.response.id.clone()),
                redirection_data: redirection_data.map(Box::new),
                mandate_reference: mandate_reference.map(Box::new),
                connector_metadata,
                network_txn_id: network_transaction_id,
                network_txn_link_id: None,
                connector_response_reference_id: Some(item.response.id.clone()),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits,
                payment_account_reference,
            })
        };

        let currency_enum =
            common_enums::Currency::from_str(item.response.currency.to_uppercase().as_str())
                .change_context(
                    crate::utils::response_deserialization_fail(
                        item.http_code,
                    "stripe: response body did not match the expected format; confirm API version and connector documentation."),
                )?;
        let response_money = connector
            .convert_back(item.response.amount, currency_enum)
            .change_context(crate::utils::response_handling_fail_for_connector(
                item.http_code,
                "stripe",
            ))?;

        let response_integrity_object = PaymentSynIntegrityObject {
            amount: response_money.amount(),
            currency: currency_enum,
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status: common_enums::AttemptStatus::from(item.response.status.to_owned()),
                captured_money: item
                    .response
                    .amount_received
                    .map(|amount| {
                        crate::utils::response_amount_to_money(
                            &connector,
                            amount,
                            item.router_data.request.money.currency(),
                            item.http_code,
                            domain_types::connector_types::ConnectorEnum::Stripe,
                        )
                    })
                    .transpose()?,
                connector_response: connector_response_data,
                ..item.router_data.resource_common_data
            },
            request: PaymentsSyncData {
                integrity_object: Some(response_integrity_object),
                ..item.router_data.request
            },
            response,
            ..item.router_data
        })
    }
}

fn extract_payment_method_connector_response_from_latest_attempt(
    stripe_latest_attempt: &LatestAttempt,
) -> Option<ConnectorResponseData> {
    if let LatestAttempt::PaymentIntentAttempt(intent_attempt) = stripe_latest_attempt {
        intent_attempt
            .payment_method_details
            .as_ref()
            .and_then(StripePaymentMethodDetailsResponse::get_additional_payment_method_data)
    } else {
        None
    }
    .as_ref()
    .map(AdditionalPaymentMethodConnectorResponse::from)
    .map(ConnectorResponseData::with_additional_payment_method_data)
}

impl<F, Req> TryFrom<ResponseRouterData<SetupMandateResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, Req, PaymentsResponseData>
where
    Req: SplitPaymentData,
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<SetupMandateResponse, Self>) -> Result<Self, Self::Error> {
        let redirect_data = item.response.next_action.clone();
        let redirection_data = redirect_data
            .and_then(|redirection_data| redirection_data.get_url())
            .map(|redirection_url| RedirectForm::from((redirection_url, Method::Get)));

        let mandate_reference = item.response.payment_method.map(|payment_method_id| {
            // Implemented Save and re-use payment information for recurring charges
            // For more info: https://docs.stripe.com/recurring-payments#accept-recurring-payments
            // For backward compatibility payment_method_id & connector_mandate_id is being populated with the same value
            let connector_mandate_id = Some(payment_method_id.clone());
            let payment_method_id = Some(payment_method_id);
            let mandate_metadata: Option<Secret<Value>> =
                match item.router_data.request.get_split_payment_data() {
                    Some(SplitPaymentsDetails::StripeSplitPayment(stripe_split_data)) => {
                        Some(Secret::new(serde_json::json!({
                            "transfer_account_id": stripe_split_data.transfer_account_id,
                            "charge_type": stripe_split_data.charge_type,
                            "application_fees": stripe_split_data.application_fees,
                            "on_behalf_of": stripe_split_data.on_behalf_of,
                        })))
                    }
                    _ => None,
                };
            MandateReference {
                connector_mandate_id,
                payment_method_id,
                connector_mandate_request_reference_id: None,
                mandate_metadata,
            }
        });
        let status = common_enums::AttemptStatus::from(item.response.status);
        let connector_response_data = item
            .response
            .latest_attempt
            .as_ref()
            .and_then(extract_payment_method_connector_response_from_latest_attempt);

        let response = if is_payment_failure(status) {
            *get_stripe_payments_response_data(
                &item.response.last_setup_error,
                item.http_code,
                item.response.id.clone(),
            )
        } else {
            let card_details_from_latest_attempt = match item.response.latest_attempt {
                Some(LatestAttempt::PaymentIntentAttempt(attempt)) => attempt
                    .payment_method_details
                    .and_then(|payment_method_details| match payment_method_details {
                        StripePaymentMethodDetailsResponse::Card { card } => Some(card),
                        _ => None,
                    }),
                _ => None,
            };
            let network_transaction_id = card_details_from_latest_attempt
                .as_ref()
                .and_then(|card| card.network_transaction_id.clone());
            let payment_account_reference =
                card_details_from_latest_attempt.and_then(|card| card.payment_account_reference);

            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(item.response.id.clone()),
                redirection_data: redirection_data.map(Box::new),
                mandate_reference: mandate_reference.map(Box::new),
                connector_metadata: None,
                network_txn_id: network_transaction_id,
                network_txn_link_id: None,
                connector_response_reference_id: Some(item.response.id),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference,
            })
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                connector_response: connector_response_data,
                ..item.router_data.resource_common_data
            },
            response,
            ..item.router_data
        })
    }
}

pub fn stripe_opt_latest_attempt_to_opt_string(
    latest_attempt: Option<LatestAttempt>,
) -> Option<String> {
    match latest_attempt {
        Some(LatestAttempt::PaymentIntentAttempt(attempt)) => attempt
            .payment_method_options
            .and_then(|payment_method_options| match payment_method_options {
                StripePaymentMethodOptions::Card {
                    network_transaction_id,
                    ..
                } => network_transaction_id.map(|network_id| network_id.expose()),
                _ => None,
            }),
        _ => None,
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", remote = "Self")]
pub enum StripeNextActionResponse {
    CashappHandleRedirectOrDisplayQrCode(StripeCashappQrResponse),
    RedirectToUrl(StripeRedirectToUrlResponse),
    AlipayHandleRedirect(StripeRedirectToUrlResponse),
    VerifyWithMicrodeposits(StripeVerifyWithMicroDepositsResponse),
    WechatPayDisplayQrCode(WechatPayRedirectToQr),
    DisplayBankTransferInstructions(StripeBankTransferDetails),
    MultibancoDisplayDetails(MultibancoCreditTransferResponse),
    NoNextActionBody,
}

impl StripeNextActionResponse {
    fn get_url(&self) -> Option<Url> {
        match self {
            Self::RedirectToUrl(redirect_to_url) | Self::AlipayHandleRedirect(redirect_to_url) => {
                Some(redirect_to_url.url.to_owned())
            }
            Self::WechatPayDisplayQrCode(_) => None,
            Self::VerifyWithMicrodeposits(verify_with_microdeposits) => {
                Some(verify_with_microdeposits.hosted_verification_url.to_owned())
            }
            Self::CashappHandleRedirectOrDisplayQrCode(_) => None,
            Self::DisplayBankTransferInstructions(_) => None,
            Self::MultibancoDisplayDetails(_) => None,
            Self::NoNextActionBody => None,
        }
    }
}

// This impl is required because Stripe's response is of the below format, which is externally
// tagged, but also with an extra 'type' field specifying the enum variant name:
// "next_action": {
//   "redirect_to_url": { "return_url": "...", "url": "..." },
//   "type": "redirect_to_url"
// },
// Reference: https://github.com/serde-rs/serde/issues/1343#issuecomment-409698470
impl<'de> Deserialize<'de> for StripeNextActionResponse {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Wrapper {
            #[serde(rename = "type")]
            _ignore: String,
            #[serde(flatten, with = "StripeNextActionResponse")]
            inner: StripeNextActionResponse,
        }

        // There is some exception in the stripe next action, it usually sends :
        // "next_action": {
        //   "redirect_to_url": { "return_url": "...", "url": "..." },
        //   "type": "redirect_to_url"
        // },
        // But there is a case where it only sends the type and not other field named as it's type
        let stripe_next_action_response =
            Wrapper::deserialize(deserializer).map_or(Self::NoNextActionBody, |w| w.inner);

        Ok(stripe_next_action_response)
    }
}

impl Serialize for StripeNextActionResponse {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match *self {
            Self::CashappHandleRedirectOrDisplayQrCode(ref i) => {
                Serialize::serialize(i, serializer)
            }
            Self::RedirectToUrl(ref i) => Serialize::serialize(i, serializer),
            Self::AlipayHandleRedirect(ref i) => Serialize::serialize(i, serializer),
            Self::VerifyWithMicrodeposits(ref i) => Serialize::serialize(i, serializer),
            Self::WechatPayDisplayQrCode(ref i) => Serialize::serialize(i, serializer),
            Self::DisplayBankTransferInstructions(ref i) => Serialize::serialize(i, serializer),
            Self::MultibancoDisplayDetails(ref i) => Serialize::serialize(i, serializer),
            Self::NoNextActionBody => Serialize::serialize("NoNextActionBody", serializer),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct StripeRedirectToUrlResponse {
    return_url: String,
    url: Url,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct WechatPayRedirectToQr {
    // This data contains url, it should be converted to QR code.
    // Note: The url in this data is not redirection url
    data: Url,
    // This is the image source, this image_data_url can directly be used by sdk to show the QR code
    image_data_url: Url,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct StripeVerifyWithMicroDepositsResponse {
    hosted_verification_url: Url,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum FinancialInformation {
    AchFinancialInformation(Vec<AchFinancialInformation>),
    StripeFinancialInformation(Vec<StripeFinancialInformation>),
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct StripeBankTransferDetails {
    pub amount_remaining: MinorUnit,
    pub currency: String,
    pub financial_addresses: FinancialInformation,
    pub hosted_instructions_url: Option<String>,
    pub reference: Option<String>,
    #[serde(rename = "type")]
    pub bank_transfer_type: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct StripeCashappQrResponse {
    pub mobile_auth_url: Url,
    pub qr_code: QrCodeResponse,
    pub hosted_instructions_url: Url,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct QrCodeResponse {
    pub expires_at: Option<i64>,
    pub image_url_png: Url,
    pub image_url_svg: Url,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct AbaDetails {
    pub account_number: Secret<String>,
    pub bank_name: Secret<String>,
    pub routing_number: Secret<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct SwiftDetails {
    pub account_number: Secret<String>,
    pub bank_name: Secret<String>,
    pub swift_code: Secret<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AchFinancialDetails {
    Aba(AbaDetails),
    Swift(SwiftDetails),
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct StripeFinancialInformation {
    pub iban: Option<SepaFinancialDetails>,
    pub sort_code: Option<BacsFinancialDetails>,
    pub supported_networks: Vec<String>,
    #[serde(rename = "type")]
    pub financial_info_type: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct AchFinancialInformation {
    #[serde(flatten)]
    pub financial_details: AchFinancialDetails,
    pub supported_networks: Vec<String>,
    #[serde(rename = "type")]
    pub financial_info_type: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct SepaFinancialDetails {
    pub account_holder_name: Secret<String>,
    pub bic: Secret<String>,
    pub country: Secret<String>,
    pub iban: Secret<String>,
    pub reference: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct BacsFinancialDetails {
    pub account_holder_name: Secret<String>,
    pub account_number: Secret<String>,
    pub sort_code: Secret<String>,
}

// REFUND :
// Type definition for Stripe RefundRequest

#[derive(Debug, Serialize)]
pub struct RefundRequest {
    pub amount: Option<MinorUnit>, //amount in cents, hence passed as integer
    pub payment_intent: String,
    #[serde(flatten)]
    pub meta_data: StripeMetadata,
}

#[derive(Debug, Serialize)]
pub struct ChargeRefundRequest {
    /// Stripe accepts either identifier. `charge` is used when it is known; otherwise the refund
    /// goes against `payment_intent`, which keeps the split refund options on the request.
    pub charge: Option<String>,
    pub payment_intent: Option<String>,
    pub refund_application_fee: Option<bool>,
    pub reverse_transfer: Option<bool>,
    pub amount: Option<MinorUnit>, //amount in cents, hence passed as integer
    #[serde(flatten)]
    pub meta_data: StripeMetadata,
}
// Type definition for Stripe Refund Response

#[derive(Default, Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "snake_case")]
pub enum RefundStatus {
    Succeeded,
    Failed,
    #[default]
    Pending,
    RequiresAction,
    // Stripe: a refund that needed customer action and was cancelled; documented as a type of
    // refund failure, so it is terminal.
    Canceled,
    // A status Stripe has not documented must not fail deserialization of an otherwise valid
    // refund; it stays non-terminal until a later sync resolves it.
    #[serde(other)]
    Unknown,
}

impl From<RefundStatus> for common_enums::RefundStatus {
    fn from(item: RefundStatus) -> Self {
        match item {
            RefundStatus::Succeeded => Self::Success,
            RefundStatus::Failed | RefundStatus::Canceled => Self::Failure,
            RefundStatus::Pending | RefundStatus::Unknown => Self::Pending,
            RefundStatus::RequiresAction => Self::ManualReview,
        }
    }
}

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub struct RefundResponse {
    pub id: String,
    pub object: String,
    pub amount: MinorUnit,
    pub currency: String,
    pub metadata: StripeMetadata,
    pub payment_intent: String,
    pub status: RefundStatus,
    pub failure_reason: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct ErrorDetails {
    pub code: Option<String>,
    #[serde(rename = "type")]
    pub error_type: Option<String>,
    pub message: Option<String>,
    pub param: Option<String>,
    pub decline_code: Option<String>,
    pub payment_intent: Option<PaymentIntentErrorResponse>,
    /// The SetupIntent a failed `POST /v1/setup_intents` left behind
    /// (https://docs.stripe.com/api/errors#errors-setup_intent).
    #[serde(default)]
    pub setup_intent: Option<PaymentIntentErrorResponse>,
    pub network_advice_code: Option<String>,
    pub network_decline_code: Option<String>,
    pub advice_code: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct PaymentIntentErrorResponse {
    pub id: String,
    /// Status of the PaymentIntent / SetupIntent the failed request left behind
    /// (https://docs.stripe.com/api/errors#errors-payment_intent).
    #[serde(default)]
    pub status: Option<StripePaymentStatus>,
}

#[derive(Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct ErrorResponse {
    pub error: ErrorDetails,
}

#[derive(Debug, Default, Eq, PartialEq, Serialize)]
pub struct StripeShippingAddress {
    #[serde(rename = "shipping[address][city]")]
    pub city: Option<Secret<String>>,
    #[serde(rename = "shipping[address][country]")]
    pub country: Option<common_enums::CountryAlpha2>,
    #[serde(rename = "shipping[address][line1]")]
    pub line1: Option<Secret<String>>,
    #[serde(rename = "shipping[address][line2]")]
    pub line2: Option<Secret<String>>,
    #[serde(rename = "shipping[address][postal_code]")]
    pub zip: Option<Secret<String>>,
    #[serde(rename = "shipping[address][state]")]
    pub state: Option<Secret<String>>,
    #[serde(rename = "shipping[name]")]
    pub name: Option<Secret<String>>,
    #[serde(rename = "shipping[phone]")]
    pub phone: Option<Secret<String>>,
}

#[derive(Debug, Clone, Default, Eq, PartialEq, Serialize)]
pub struct StripeBillingAddress {
    #[serde(rename = "payment_method_data[billing_details][email]")]
    pub email: Option<Email>,
    #[serde(rename = "payment_method_data[billing_details][address][country]")]
    pub country: Option<common_enums::CountryAlpha2>,
    #[serde(rename = "payment_method_data[billing_details][name]")]
    pub name: Option<Secret<String>>,
    #[serde(rename = "payment_method_data[billing_details][address][city]")]
    pub city: Option<Secret<String>>,
    #[serde(rename = "payment_method_data[billing_details][address][line1]")]
    pub address_line1: Option<Secret<String>>,
    #[serde(rename = "payment_method_data[billing_details][address][line2]")]
    pub address_line2: Option<Secret<String>>,
    #[serde(rename = "payment_method_data[billing_details][address][postal_code]")]
    pub zip_code: Option<Secret<String>>,
    #[serde(rename = "payment_method_data[billing_details][address][state]")]
    pub state: Option<Secret<String>>,
    #[serde(rename = "payment_method_data[billing_details][phone]")]
    pub phone: Option<Secret<String>>,
}

#[derive(Debug, Clone, serde::Deserialize, Eq, PartialEq)]
pub struct StripeRedirectResponse {
    pub payment_intent: Option<String>,
    pub payment_intent_client_secret: Option<Secret<String>>,
    pub source_redirect_slug: Option<String>,
    pub redirect_status: Option<StripePaymentStatus>,
    pub source_type: Option<Secret<String>>,
}

/// The only values Stripe accepts for `cancellation_reason` when cancelling a
/// PaymentIntent: "Possible values are: `duplicate`, `fraudulent`,
/// `requested_by_customer`, or `abandoned`".
/// https://docs.stripe.com/api/payment_intents/cancel
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StripeCancellationReason {
    Duplicate,
    Fraudulent,
    RequestedByCustomer,
    Abandoned,
}

impl StripeCancellationReason {
    /// Maps the caller's free-text reason onto Stripe's closed set (trimmed,
    /// ASCII case-insensitive). Any other text yields `None`: the parameter is
    /// optional, and Stripe rejects an undocumented value with HTTP 400, which
    /// would fail a void that is otherwise valid. The field is therefore omitted
    /// and the cancel still proceeds.
    fn from_free_text(reason: &str) -> Option<Self> {
        let reason = reason.trim();
        [
            (Self::Duplicate, "duplicate"),
            (Self::Fraudulent, "fraudulent"),
            (Self::RequestedByCustomer, "requested_by_customer"),
            (Self::Abandoned, "abandoned"),
        ]
        .into_iter()
        .find(|(_, wire)| reason.eq_ignore_ascii_case(wire))
        .map(|(variant, _)| variant)
    }
}

#[derive(Debug, Serialize)]
pub struct CancelRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    cancellation_reason: Option<StripeCancellationReason>,
}

#[derive(Debug, Serialize)]
pub struct UpdateMetadataRequest {
    #[serde(flatten)]
    pub metadata: HashMap<String, String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Eq, PartialEq)]
#[non_exhaustive]
#[serde(rename_all = "snake_case")]
#[serde(untagged)]
pub enum StripePaymentMethodOptions {
    Card {
        mandate_options: Option<StripeMandateOptions>,
        #[serde(rename = "payment_method_options[card][network_transaction_id]")]
        network_transaction_id: Option<Secret<String>>,
        #[serde(flatten)]
        mit_exemption: Option<MitExemption>, // To be used for MIT mandate txns
    },
    Klarna {},
    Affirm {},
    AfterpayClearpay {},
    Alma {},
    AmazonPay {},
    Eps {},
    Giropay {},
    Ideal {},
    Sofort {},
    #[serde(rename = "us_bank_account")]
    Ach {},
    #[serde(rename = "sepa_debit")]
    Sepa {},
    #[serde(rename = "au_becs_debit")]
    Becs {},
    #[serde(rename = "bacs_debit")]
    Bacs {},
    Bancontact {},
    WechatPay {},
    Alipay {},
    #[serde(rename = "p24")]
    Przelewy24 {},
    CustomerBalance {},
    Multibanco {},
    Blik {},
    Cashapp {},
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct MitExemption {
    #[serde(rename = "payment_method_options[card][mit_exemption][network_transaction_id]")]
    pub network_transaction_id: Secret<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum LatestAttempt {
    PaymentIntentAttempt(Box<LatestPaymentAttempt>),
    SetupAttempt(String),
}
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct LatestPaymentAttempt {
    pub payment_method_options: Option<StripePaymentMethodOptions>,
    pub payment_method_details: Option<StripePaymentMethodDetailsResponse>,
}

// #[derive(Deserialize, Debug, Clone, Eq, PartialEq)]
// pub struct Card
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, Eq, PartialEq)]
pub struct StripeMandateOptions {
    reference: Secret<String>, // Extendable, But only important field to be captured
}
/// Represents the capture request body for stripe connector.
#[derive(Debug, Serialize, Clone, Copy)]
pub struct CaptureRequest {
    /// If amount_to_capture is None stripe captures the amount in the payment intent.
    amount_to_capture: Option<MinorUnit>,
}

impl TryFrom<MinorUnit> for CaptureRequest {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(capture_amount: MinorUnit) -> Result<Self, Self::Error> {
        Ok(Self {
            amount_to_capture: Some(capture_amount),
        })
    }
}

#[derive(Debug, Deserialize)]
pub struct WebhookEventDataResource {
    pub object: Value,
}

#[derive(Debug, Deserialize)]
pub struct WebhookEventObjectResource {
    pub data: WebhookEventDataResource,
}

#[derive(Debug, Deserialize)]
pub struct WebhookEvent {
    #[serde(rename = "type")]
    pub event_type: WebhookEventType,
    #[serde(rename = "data")]
    pub event_data: WebhookEventData,
}

#[derive(Debug, Deserialize)]
pub struct WebhookEventTypeBody {
    #[serde(rename = "type")]
    pub event_type: WebhookEventType,
    #[serde(rename = "data")]
    pub event_data: WebhookStatusData,
}

#[derive(Debug, Deserialize)]
pub struct WebhookEventData {
    #[serde(rename = "object")]
    pub event_object: WebhookEventObjectData,
}

#[derive(Debug, Deserialize)]
pub struct WebhookStatusData {
    #[serde(rename = "object")]
    pub event_object: WebhookStatusObjectData,
}

#[derive(Debug, Deserialize)]
pub struct WebhookStatusObjectData {
    pub status: Option<WebhookEventStatus>,
    pub payment_method_details: Option<WebhookPaymentMethodDetails>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebhookPaymentMethodType {
    AchCreditTransfer,
    MultibancoBankTransfers,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Deserialize)]
pub struct WebhookPaymentMethodDetails {
    #[serde(rename = "type")]
    pub payment_method: WebhookPaymentMethodType,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookEventObjectData {
    pub id: String,
    pub object: WebhookEventObjectType,
    pub amount: Option<MinorUnit>,
    #[serde(default, deserialize_with = "convert_uppercase")]
    pub currency: common_enums::Currency,
    pub payment_intent: Option<String>,
    pub client_secret: Option<Secret<String>>,
    pub reason: Option<String>,
    #[serde(with = "common_utils::custom_serde::timestamp")]
    pub created: PrimitiveDateTime,
    pub evidence_details: Option<EvidenceDetails>,
    pub status: Option<WebhookEventStatus>,
    pub metadata: Option<StripeMetadata>,
    pub last_payment_error: Option<ErrorDetails>,
    pub network_details: Option<StripeDisputeNetworkDetails>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StripeDisputeNetworkDetails {
    Visa {
        visa: Option<StripeVisaDisputeNetworkDetails>,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StripeVisaDisputeNetworkDetails {
    pub rapid_dispute_resolution: Option<bool>,
}

impl From<StripeDisputeNetworkDetails> for Option<DisputeAdditionalDetails> {
    fn from(network_details: StripeDisputeNetworkDetails) -> Self {
        match network_details {
            StripeDisputeNetworkDetails::Visa { visa } => visa
                .and_then(|visa| visa.rapid_dispute_resolution)
                .map(|applied| DisputeAdditionalDetails {
                    network_details: Some(DisputeNetworkDetails::Visa {
                        rapid_dispute_resolution: Some(RapidDisputeResolution { applied }),
                    }),
                }),
            StripeDisputeNetworkDetails::Unknown => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, strum::Display)]
#[serde(rename_all = "snake_case")]
pub enum WebhookEventObjectType {
    PaymentIntent,
    Dispute,
    Charge,
    Source,
    Refund,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub enum WebhookEventType {
    #[serde(rename = "payment_intent.payment_failed")]
    PaymentIntentFailed,
    #[serde(rename = "payment_intent.succeeded")]
    PaymentIntentSucceed,
    #[serde(rename = "charge.dispute.created")]
    DisputeCreated,
    #[serde(rename = "charge.dispute.closed")]
    DisputeClosed,
    #[serde(rename = "charge.dispute.updated")]
    DisputeUpdated,
    #[serde(rename = "charge.dispute.funds_reinstated")]
    ChargeDisputeFundsReinstated,
    #[serde(rename = "charge.dispute.funds_withdrawn")]
    ChargeDisputeFundsWithdrawn,
    #[serde(rename = "charge.expired")]
    ChargeExpired,
    #[serde(rename = "charge.failed")]
    ChargeFailed,
    #[serde(rename = "charge.pending")]
    ChargePending,
    #[serde(rename = "charge.captured")]
    ChargeCaptured,
    #[serde(rename = "charge.refund.updated")]
    ChargeRefundUpdated,
    #[serde(rename = "charge.succeeded")]
    ChargeSucceeded,
    #[serde(rename = "charge.updated")]
    ChargeUpdated,
    #[serde(rename = "charge.refunded")]
    ChargeRefunded,
    // `refund.*` are the current refund events; `charge.refund.updated` is deprecated
    // (https://docs.stripe.com/refunds, https://docs.stripe.com/api/events/types).
    #[serde(rename = "refund.created")]
    RefundCreated,
    #[serde(rename = "refund.updated")]
    RefundUpdated,
    #[serde(rename = "refund.failed")]
    RefundFailed,
    #[serde(rename = "payment_intent.canceled")]
    PaymentIntentCanceled,
    #[serde(rename = "payment_intent.created")]
    PaymentIntentCreated,
    #[serde(rename = "payment_intent.processing")]
    PaymentIntentProcessing,
    #[serde(rename = "payment_intent.requires_action")]
    PaymentIntentRequiresAction,
    #[serde(rename = "payment_intent.amount_capturable_updated")]
    PaymentIntentAmountCapturableUpdated,
    #[serde(rename = "source.chargeable")]
    SourceChargeable,
    #[serde(rename = "source.transaction.created")]
    SourceTransactionCreated,
    #[serde(rename = "payment_intent.partially_funded")]
    PaymentIntentPartiallyFunded,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Serialize, strum::Display, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum WebhookEventStatus {
    WarningNeedsResponse,
    WarningClosed,
    WarningUnderReview,
    Won,
    Lost,
    NeedsResponse,
    UnderReview,
    ChargeRefunded,
    Succeeded,
    RequiresPaymentMethod,
    RequiresConfirmation,
    RequiresAction,
    Processing,
    RequiresCapture,
    Canceled,
    Chargeable,
    Failed,
    /// Dispute status listed by https://docs.stripe.com/api/disputes/object without a
    /// lifecycle meaning; it is never reported as an opened chargeback.
    Prevented,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EvidenceDetails {
    #[serde(with = "common_utils::custom_serde::timestamp")]
    pub due_by: PrimitiveDateTime,
}

// =============================================================================
// INCOMING WEBHOOKS
// =============================================================================
// Free functions that back the `IncomingWebhook` trait methods in `stripe.rs`.
// The trait methods are thin wrappers: decode the body then delegate here. All
// mapping / status / content / reference logic lives here so it can be diffed
// against the canonical connector convention (see `hyperswitch::transformers`
// and `adyen::transformers`). The logic below is a verbatim relocation of the
// pre-refactor `stripe.rs` implementation; semantics are unchanged.

/// The elements of a `Stripe-Signature` header that take part in verification.
#[derive(Debug)]
pub(crate) struct StripeSignatureHeader {
    /// Value of the `t` element, exactly as received (it is part of the signed message).
    pub timestamp: String,
    /// Every `v1` value, in header order, still hex-encoded.
    pub v1_signatures: Vec<String>,
}

/// Parse the `Stripe-Signature` header into its timestamp and its `v1` signatures.
///
/// Stripe sends `t=<unix>,v1=<hex_hmac>[,v1=<hex_hmac>][,v0=<hex>]` on a single line
/// (https://docs.stripe.com/webhooks). Per that document:
/// - "ignore all schemes that aren't `v1`" (downgrade protection), so `v0` and any other
///   element is discarded;
/// - while an endpoint secret is being rolled the previous secret stays active for up to 24
///   hours and "Stripe generates one signature for each secret", so the header can carry
///   several `v1` values and all of them are kept as candidates.
///
/// A missing header, a missing `t`, or no `v1` at all is `WebhookSignatureNotFound`; an element
/// without `=` is `WebhookSourceVerificationFailed`. The header lookup is case-insensitive
/// because a gateway may normalise header casing.
pub(crate) fn get_signature_elements_from_header(
    headers: &HashMap<String, String>,
) -> Result<StripeSignatureHeader, error_stack::Report<WebhookError>> {
    let security_header = headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("Stripe-Signature"))
        .map(|(_, value)| value.as_str())
        .ok_or_else(|| report!(WebhookError::WebhookSignatureNotFound))?;

    let mut timestamp: Option<&str> = None;
    let mut v1_signatures: Vec<String> = Vec::new();

    for element in security_header.split(',') {
        let (scheme, value) = element
            .split_once('=')
            .ok_or_else(|| report!(WebhookError::WebhookSourceVerificationFailed))?;

        match scheme.trim() {
            // The first `t` wins: a duplicate must not be able to replace the value that is
            // fed into the signed message.
            "t" => {
                if timestamp.is_none() {
                    timestamp = Some(value.trim());
                }
            }
            "v1" => v1_signatures.push(value.trim().to_string()),
            // Every other scheme (including the test-only `v0`) is ignored.
            _ => {}
        }
    }

    let timestamp = timestamp
        .filter(|timestamp| !timestamp.is_empty())
        .ok_or_else(|| report!(WebhookError::WebhookSignatureNotFound))?
        .to_string();

    if v1_signatures.is_empty() {
        return Err(report!(WebhookError::WebhookSignatureNotFound));
    }

    Ok(StripeSignatureHeader {
        timestamp,
        v1_signatures,
    })
}

/// Decode the Stripe webhook envelope (`WebhookEvent`) from the raw request body.
///
/// Returns the raw parse result so each `IncomingWebhook` method can attach its own
/// `WebhookError` context variant via `change_context`, preserving the pre-refactor
/// per-method error mapping (reference -> `WebhookReferenceIdNotFound`, payment/refund/
/// dispute -> `WebhookBodyDecodingFailed`, resource object -> `WebhookResourceObjectNotFound`).
pub(crate) fn get_webhook_object_from_body(
    body: &[u8],
) -> CustomResult<WebhookEvent, common_utils::errors::ParsingError> {
    body.parse_struct("WebhookEvent")
}

/// Map a decoded Stripe webhook event (type + object status) to the prism `EventType`.
///
/// Ports `get_event_type` verbatim. Operates on the lighter `WebhookEventTypeBody`, which
/// carries `payment_method_details` (required for the `charge.succeeded` ACH/Multibanco
/// sub-mapping); the full `WebhookEvent` object does not expose that field.
pub(crate) fn map_webhook_event_type(details: &WebhookEventTypeBody) -> EventType {
    let WebhookStatusObjectData {
        status,
        payment_method_details,
    } = &details.event_data.event_object;

    match details.event_type {
        WebhookEventType::PaymentIntentFailed => EventType::PaymentIntentFailure,
        WebhookEventType::PaymentIntentSucceed => EventType::PaymentIntentSuccess,
        WebhookEventType::PaymentIntentCanceled => EventType::PaymentIntentCancelled,
        WebhookEventType::PaymentIntentAmountCapturableUpdated => {
            EventType::PaymentIntentAuthorizationSuccess
        }
        WebhookEventType::ChargeSucceeded => match payment_method_details {
            Some(WebhookPaymentMethodDetails {
                payment_method:
                    WebhookPaymentMethodType::AchCreditTransfer
                    | WebhookPaymentMethodType::MultibancoBankTransfers,
            }) => EventType::PaymentIntentSuccess,
            _ => EventType::IncomingWebhookEventUnspecified,
        },
        // `refund.created`, `refund.updated` (current), and `charge.refund.updated` (deprecated)
        // carry a Refund object; its `status` decides the event
        // (https://docs.stripe.com/refunds, https://docs.stripe.com/api/refunds/object).
        WebhookEventType::RefundCreated
        | WebhookEventType::RefundUpdated
        | WebhookEventType::ChargeRefundUpdated => {
            match status.as_ref() {
                Some(WebhookEventStatus::Succeeded) => EventType::RefundSuccess,
                Some(WebhookEventStatus::Failed | WebhookEventStatus::Canceled) => {
                    EventType::RefundFailure
                }
                // `pending` / `requires_action` (decoded as `Unknown` / `RequiresAction`), any
                // status that is not a refund status, or no status: nothing terminal to report.
                Some(
                    WebhookEventStatus::WarningNeedsResponse
                    | WebhookEventStatus::WarningClosed
                    | WebhookEventStatus::WarningUnderReview
                    | WebhookEventStatus::Won
                    | WebhookEventStatus::Lost
                    | WebhookEventStatus::NeedsResponse
                    | WebhookEventStatus::UnderReview
                    | WebhookEventStatus::ChargeRefunded
                    | WebhookEventStatus::RequiresPaymentMethod
                    | WebhookEventStatus::RequiresConfirmation
                    | WebhookEventStatus::RequiresAction
                    | WebhookEventStatus::Processing
                    | WebhookEventStatus::RequiresCapture
                    | WebhookEventStatus::Chargeable
                    | WebhookEventStatus::Prevented
                    | WebhookEventStatus::Unknown,
                )
                | None => EventType::IncomingWebhookEventUnspecified,
            }
        }
        // "Sent when a refund has failed."
        WebhookEventType::RefundFailed => EventType::RefundFailure,
        WebhookEventType::SourceChargeable => EventType::SourceChargeable,
        // Dispute events: map the dispute object's `status` directly to the event; when the
        // status is absent, fall back to a per-event-code default.
        code @ (WebhookEventType::DisputeCreated
        | WebhookEventType::DisputeUpdated
        | WebhookEventType::DisputeClosed
        | WebhookEventType::ChargeDisputeFundsWithdrawn
        | WebhookEventType::ChargeDisputeFundsReinstated) => match status.as_ref() {
            Some(WebhookEventStatus::WarningNeedsResponse | WebhookEventStatus::NeedsResponse) => {
                EventType::DisputeOpened
            }
            Some(WebhookEventStatus::WarningClosed) => EventType::DisputeCancelled,
            Some(WebhookEventStatus::WarningUnderReview | WebhookEventStatus::UnderReview) => {
                EventType::DisputeChallenged
            }
            Some(WebhookEventStatus::Won) => EventType::DisputeWon,
            Some(WebhookEventStatus::Lost) => EventType::DisputeLost,
            // `prevented` is a documented dispute status with no lifecycle meaning and no
            // `DisputeStatus` equivalent: report it as unspecified, never as an opened dispute.
            Some(WebhookEventStatus::Prevented) => EventType::IncomingWebhookEventUnspecified,
            // A non-dispute or unrecognised status on a dispute event is not actionable.
            Some(
                WebhookEventStatus::ChargeRefunded
                | WebhookEventStatus::Succeeded
                | WebhookEventStatus::RequiresPaymentMethod
                | WebhookEventStatus::RequiresConfirmation
                | WebhookEventStatus::RequiresAction
                | WebhookEventStatus::Processing
                | WebhookEventStatus::RequiresCapture
                | WebhookEventStatus::Canceled
                | WebhookEventStatus::Chargeable
                | WebhookEventStatus::Failed
                | WebhookEventStatus::Unknown,
            ) => EventType::IncomingWebhookEventUnspecified,
            None => match code {
                WebhookEventType::DisputeClosed => EventType::DisputeCancelled,
                WebhookEventType::ChargeDisputeFundsWithdrawn => EventType::DisputeLost,
                WebhookEventType::ChargeDisputeFundsReinstated => EventType::DisputeWon,
                WebhookEventType::DisputeUpdated => EventType::IncomingWebhookEventUnspecified,
                _ => EventType::DisputeOpened,
            },
        },
        WebhookEventType::PaymentIntentPartiallyFunded => EventType::PaymentIntentPartiallyFunded,
        WebhookEventType::PaymentIntentRequiresAction => EventType::PaymentActionRequired,
        WebhookEventType::Unknown
        | WebhookEventType::ChargeCaptured
        | WebhookEventType::ChargeExpired
        | WebhookEventType::ChargeFailed
        | WebhookEventType::ChargePending
        | WebhookEventType::ChargeUpdated
        // `charge.refunded` carries a Charge, not a Refund.
        | WebhookEventType::ChargeRefunded
        | WebhookEventType::PaymentIntentCreated
        | WebhookEventType::PaymentIntentProcessing
        | WebhookEventType::SourceTransactionCreated => EventType::IncomingWebhookEventUnspecified,
    }
}

/// Build the typed resource reference for a decoded Stripe webhook event.
///
/// Preserves the exact either/or selection that was fixed for HS shadow parity.
pub(crate) fn get_webhook_reference(
    event: &WebhookEvent,
) -> Result<Option<WebhookResourceReference>, error_stack::Report<WebhookError>> {
    let event_object = &event.event_data.event_object;
    let order_id = event_object
        .metadata
        .as_ref()
        .and_then(|meta_data| meta_data.order_id.clone());

    let reference = match event_object.object {
        WebhookEventObjectType::PaymentIntent => {
            // Expose every identifier present in the payload; HS owns lookup precedence.
            WebhookResourceReference::Payment(PaymentWebhookReference {
                connector_transaction_id: Some(event_object.id.clone()),
                merchant_transaction_id: order_id,
                connector_preprocessing_id: None,
            })
        }
        WebhookEventObjectType::Charge => {
            // Expose the linked PaymentIntent and any echoed merchant reference.
            WebhookResourceReference::Payment(PaymentWebhookReference {
                connector_transaction_id: event_object.payment_intent.clone(),
                merchant_transaction_id: order_id,
                connector_preprocessing_id: None,
            })
        }
        WebhookEventObjectType::Dispute => {
            // HS maps a dispute to its PARENT payment:
            // PaymentId(ConnectorTransactionId(payment_intent)). The shadow normaliser prefers
            // connector_dispute_id, so leave it None and surface the parent payment_intent as
            // connector_transaction_id to match HS byte-for-byte.
            WebhookResourceReference::Dispute(DisputeWebhookReference {
                connector_dispute_id: None,
                connector_transaction_id: event_object.payment_intent.clone(),
            })
        }
        WebhookEventObjectType::Source => {
            // Source IDs are preprocessing references, not payment transaction IDs.
            WebhookResourceReference::Payment(PaymentWebhookReference {
                connector_transaction_id: None,
                merchant_transaction_id: None,
                connector_preprocessing_id: Some(event_object.id.clone()),
            })
        }
        WebhookEventObjectType::Refund => {
            let is_refund_id_as_reference = event_object
                .metadata
                .as_ref()
                .and_then(|meta_data| meta_data.is_refund_id_as_reference.clone());
            // Ports HS issue-2076 logic: a refund-id reference becomes the merchant refund
            // id, otherwise the object id is the connector refund id.
            let (merchant_refund_id, connector_refund_id) =
                match (order_id, is_refund_id_as_reference) {
                    (Some(order_id), Some(_)) => (Some(order_id), None),
                    _ => (None, Some(event_object.id.clone())),
                };
            WebhookResourceReference::Refund(RefundWebhookReference {
                connector_refund_id,
                merchant_refund_id,
                connector_transaction_id: event_object.payment_intent.clone(),
                merchant_transaction_id: None,
            })
        }
    };

    Ok(Some(reference))
}

/// Map a Stripe payment-intent webhook `status` to a prism `AttemptStatus`.
///
/// Only the terminal / actionable payment-intent statuses are mapped explicitly. Every other
/// value — `processing` (still in-flight), the source-only `chargeable`, and the refund/dispute
/// statuses carried by the shared `WebhookEventStatus` enum — is treated as `Pending`.
fn payment_status_to_attempt_status(status: &WebhookEventStatus) -> common_enums::AttemptStatus {
    use self::WebhookEventStatus as S;
    match status {
        S::Succeeded => common_enums::AttemptStatus::Charged,
        // Stripe sets `requires_payment_method` after a declined attempt -> treat as failure.
        S::Failed | S::RequiresPaymentMethod => common_enums::AttemptStatus::Failure,
        S::RequiresConfirmation => common_enums::AttemptStatus::ConfirmationAwaited,
        S::RequiresAction => common_enums::AttemptStatus::AuthenticationPending,
        S::RequiresCapture => common_enums::AttemptStatus::Authorized,
        S::Canceled => common_enums::AttemptStatus::Voided,
        _ => common_enums::AttemptStatus::Pending,
    }
}

/// Map a Stripe webhook object `status` to a prism `DisputeStatus`.
///
/// Dispute statuses per https://docs.stripe.com/api/disputes/object. A status that is not one of
/// the mapped dispute states (`prevented`, a payment/refund status, or a value this connector
/// does not know) is an error: defaulting it to `DisputeOpened` would raise a chargeback on the
/// merchant's dashboard for an event that never said so.
fn dispute_status_to_dispute_status(
    status: &WebhookEventStatus,
) -> Result<common_enums::DisputeStatus, error_stack::Report<WebhookError>> {
    use self::WebhookEventStatus as S;
    match status {
        S::WarningNeedsResponse | S::NeedsResponse => {
            Ok(common_enums::DisputeStatus::DisputeOpened)
        }
        S::WarningClosed => Ok(common_enums::DisputeStatus::DisputeCancelled),
        S::WarningUnderReview | S::UnderReview => {
            Ok(common_enums::DisputeStatus::DisputeChallenged)
        }
        S::Won => Ok(common_enums::DisputeStatus::DisputeWon),
        S::Lost => Ok(common_enums::DisputeStatus::DisputeLost),
        S::Prevented
        | S::ChargeRefunded
        | S::Succeeded
        | S::RequiresPaymentMethod
        | S::RequiresConfirmation
        | S::RequiresAction
        | S::Processing
        | S::RequiresCapture
        | S::Canceled
        | S::Chargeable
        | S::Failed
        | S::Unknown => Err(report!(WebhookError::WebhookProcessingFailed)).attach_printable(
            format!("stripe dispute status `{status}` is not a dispute state"),
        ),
    }
}

/// Build the payment webhook response from a decoded Stripe webhook event.
pub(crate) fn build_webhook_payment_response(
    event: &WebhookEvent,
    raw_body: &[u8],
) -> Result<WebhookDetailsResponse, error_stack::Report<WebhookError>> {
    let event_object = &event.event_data.event_object;

    let status = match event.event_type {
        WebhookEventType::PaymentIntentPartiallyFunded => {
            common_enums::AttemptStatus::PartialCharged
        }
        WebhookEventType::PaymentIntentSucceed | WebhookEventType::ChargeSucceeded => {
            common_enums::AttemptStatus::Charged
        }
        WebhookEventType::PaymentIntentFailed => common_enums::AttemptStatus::Failure,
        WebhookEventType::PaymentIntentCanceled => common_enums::AttemptStatus::Voided,
        WebhookEventType::PaymentIntentAmountCapturableUpdated => {
            common_enums::AttemptStatus::Authorized
        }
        WebhookEventType::PaymentIntentRequiresAction => {
            common_enums::AttemptStatus::AuthenticationPending
        }
        WebhookEventType::PaymentIntentProcessing => common_enums::AttemptStatus::Pending,
        // Fall back to the live payment-intent status carried on the object.
        _ => event_object
            .status
            .as_ref()
            .map(payment_status_to_attempt_status)
            .unwrap_or(common_enums::AttemptStatus::Pending),
    };

    let (error_code, error_message, error_reason) =
        if status == common_enums::AttemptStatus::Failure {
            let error = event_object.last_payment_error.as_ref();
            (
                error.and_then(|error| error.code.clone()),
                error.and_then(|error| error.message.clone()),
                error.and_then(|error| error.message.clone()),
            )
        } else {
            (None, None, None)
        };

    // For a Charge object the connector transaction id is the linked payment_intent.
    let connector_transaction_id = match event_object.object {
        WebhookEventObjectType::Charge => event_object.payment_intent.clone(),
        _ => Some(event_object.id.clone()),
    };

    let connector_response_reference_id = event_object
        .metadata
        .as_ref()
        .and_then(|meta_data| meta_data.order_id.clone())
        .or_else(|| connector_transaction_id.clone());

    Ok(WebhookDetailsResponse {
        raw_connector_status: None,
        amount: None,
        connector_returned_payment_method_details: None,
        resource_id: connector_transaction_id.map(ResponseId::ConnectorTransactionId),
        status,
        connector_response_reference_id: connector_response_reference_id.clone(),
        connector_request_reference_id: connector_response_reference_id,
        mandate_reference: None,
        error_code,
        error_message,
        error_reason,
        raw_connector_response: Some(String::from_utf8_lossy(raw_body).to_string()),
        status_code: 200,
        response_headers: None,
        captured_money: None,
        network_txn_id: None,
        payment_method_update: None,
        sender_payment_instrument_id: None,
    })
}

/// Build the refund webhook response from a decoded Stripe webhook event.
pub(crate) fn build_webhook_refund_response(
    event: &WebhookEvent,
    raw_body: &[u8],
) -> Result<RefundWebhookDetailsResponse, error_stack::Report<WebhookError>> {
    let event_object = &event.event_data.event_object;

    // Refund statuses per https://docs.stripe.com/api/refunds/object: `pending`,
    // `requires_action`, `succeeded`, `failed`, `canceled`.
    let status = match event_object.status.as_ref() {
        Some(WebhookEventStatus::Succeeded) => common_enums::RefundStatus::Success,
        Some(WebhookEventStatus::Failed | WebhookEventStatus::Canceled) => {
            common_enums::RefundStatus::Failure
        }
        // `pending` (decoded as `Unknown`), `requires_action`, a status that is not a refund
        // status, or none at all: not terminal.
        Some(
            WebhookEventStatus::WarningNeedsResponse
            | WebhookEventStatus::WarningClosed
            | WebhookEventStatus::WarningUnderReview
            | WebhookEventStatus::Won
            | WebhookEventStatus::Lost
            | WebhookEventStatus::NeedsResponse
            | WebhookEventStatus::UnderReview
            | WebhookEventStatus::ChargeRefunded
            | WebhookEventStatus::RequiresPaymentMethod
            | WebhookEventStatus::RequiresConfirmation
            | WebhookEventStatus::RequiresAction
            | WebhookEventStatus::Processing
            | WebhookEventStatus::RequiresCapture
            | WebhookEventStatus::Chargeable
            | WebhookEventStatus::Prevented
            | WebhookEventStatus::Unknown,
        )
        | None => common_enums::RefundStatus::Pending,
    };

    let (error_code, error_message) = if status == common_enums::RefundStatus::Failure {
        let error = event_object.last_payment_error.as_ref();
        (
            error.and_then(|error| error.code.clone()),
            error.and_then(|error| error.message.clone()),
        )
    } else {
        (None, None)
    };

    Ok(RefundWebhookDetailsResponse {
        raw_connector_status: None,
        connector_refund_id: Some(event_object.id.clone()),
        merchant_transaction_id: None,
        status,
        connector_response_reference_id: Some(event_object.id.clone()),
        error_code,
        error_message,
        raw_connector_response: Some(String::from_utf8_lossy(raw_body).to_string()),
        status_code: 200,
        response_headers: None,
    })
}

/// Build the dispute webhook response from a decoded Stripe webhook event.
pub(crate) fn build_webhook_dispute_response(
    event: &WebhookEvent,
    raw_body: &[u8],
) -> Result<DisputeWebhookDetailsResponse, error_stack::Report<WebhookError>> {
    let event_object = &event.event_data.event_object;

    let amount = event_object
        .amount
        .ok_or_else(|| report!(WebhookError::WebhookMissingRequiredField { field: "amount" }))?;

    let amount = domain_types::utils::convert_amount_for_webhook(
        &StringMinorUnitForConnector,
        &domain_types::utils::convert_back_amount_to_money_for_webhook(
            &common_utils::types::MinorUnitForConnector,
            amount,
            event_object.currency,
        )?,
    )?;

    // A Dispute object always carries `status`; a missing or foreign one is an error rather
    // than a silently opened dispute.
    let status = event_object
        .status
        .as_ref()
        .ok_or_else(|| report!(WebhookError::WebhookMissingRequiredField { field: "status" }))
        .and_then(dispute_status_to_dispute_status)?;

    Ok(DisputeWebhookDetailsResponse {
        amount,
        currency: event_object.currency,
        dispute_id: event_object.id.clone(),
        status,
        stage: common_enums::DisputeStage::Dispute,
        connector_response_reference_id: Some(event_object.id.clone()),
        dispute_message: event_object.reason.clone(),
        raw_connector_response: Some(String::from_utf8_lossy(raw_body).to_string()),
        status_code: 200,
        response_headers: None,
        connector_reason_code: None,
        additional_details: event_object.network_details.clone().and_then(Into::into),
    })
}

#[derive(Debug, Deserialize)]
pub struct StripeGpayToken {
    pub id: String,
}

#[derive(Debug, Serialize)]
pub struct StripeFileRequest {
    pub purpose: &'static str,
    #[serde(skip)]
    pub file: Vec<u8>,
    #[serde(skip)]
    pub file_key: String,
    #[serde(skip)]
    pub file_type: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct FileUploadResponse {
    #[serde(rename = "id")]
    pub file_id: String,
}

#[derive(Debug, Serialize)]
pub struct Evidence {
    #[serde(rename = "evidence[access_activity_log]")]
    pub access_activity_log: Option<String>,
    #[serde(rename = "evidence[billing_address]")]
    pub billing_address: Option<Secret<String>>,
    #[serde(rename = "evidence[cancellation_policy]")]
    pub cancellation_policy: Option<String>,
    #[serde(rename = "evidence[cancellation_policy_disclosure]")]
    pub cancellation_policy_disclosure: Option<String>,
    #[serde(rename = "evidence[cancellation_rebuttal]")]
    pub cancellation_rebuttal: Option<String>,
    #[serde(rename = "evidence[customer_communication]")]
    pub customer_communication: Option<String>,
    #[serde(rename = "evidence[customer_email_address]")]
    pub customer_email_address: Option<Secret<String, pii::EmailStrategy>>,
    #[serde(rename = "evidence[customer_name]")]
    pub customer_name: Option<Secret<String>>,
    #[serde(rename = "evidence[customer_purchase_ip]")]
    pub customer_purchase_ip: Option<Secret<String, pii::IpAddress>>,
    #[serde(rename = "evidence[customer_signature]")]
    pub customer_signature: Option<Secret<String>>,
    #[serde(rename = "evidence[product_description]")]
    pub product_description: Option<String>,
    #[serde(rename = "evidence[receipt]")]
    pub receipt: Option<Secret<String>>,
    #[serde(rename = "evidence[refund_policy]")]
    pub refund_policy: Option<String>,
    #[serde(rename = "evidence[refund_policy_disclosure]")]
    pub refund_policy_disclosure: Option<String>,
    #[serde(rename = "evidence[refund_refusal_explanation]")]
    pub refund_refusal_explanation: Option<String>,
    #[serde(rename = "evidence[service_date]")]
    pub service_date: Option<String>,
    #[serde(rename = "evidence[service_documentation]")]
    pub service_documentation: Option<String>,
    #[serde(rename = "evidence[shipping_address]")]
    pub shipping_address: Option<Secret<String>>,
    #[serde(rename = "evidence[shipping_carrier]")]
    pub shipping_carrier: Option<String>,
    #[serde(rename = "evidence[shipping_date]")]
    pub shipping_date: Option<String>,
    #[serde(rename = "evidence[shipping_documentation]")]
    pub shipping_documentation: Option<Secret<String>>,
    #[serde(rename = "evidence[shipping_tracking_number]")]
    pub shipping_tracking_number: Option<Secret<String>>,
    #[serde(rename = "evidence[uncategorized_file]")]
    pub uncategorized_file: Option<String>,
    #[serde(rename = "evidence[uncategorized_text]")]
    pub uncategorized_text: Option<String>,
    pub submit: bool,
}

// Mandates for bank redirects - ideal happens through sepa direct debit in stripe
fn mandatory_parameters_for_sepa_bank_debit_mandates(
    billing_details: &Option<StripeBillingAddress>,
    is_customer_initiated_mandate_payment: Option<bool>,
) -> Result<StripeBillingAddress, IntegrationError> {
    let billing_name = billing_details
        .clone()
        .and_then(|billing_data| billing_data.name.clone());

    let billing_email = billing_details
        .clone()
        .and_then(|billing_data| billing_data.email.clone());
    match is_customer_initiated_mandate_payment {
        Some(true) => Ok(StripeBillingAddress {
            name: Some(billing_name.ok_or(IntegrationError::MissingRequiredField {
                field_name: "billing_name",
                context: Default::default(),
            })?),

            email: Some(billing_email.ok_or(IntegrationError::MissingRequiredField {
                field_name: "billing_email",
                context: Default::default(),
            })?),
            ..StripeBillingAddress::default()
        }),
        Some(false) | None => Ok(StripeBillingAddress {
            name: billing_name,
            email: billing_email,
            ..StripeBillingAddress::default()
        }),
    }
}

/// The Dispute object, returned by both dispute mutations.
///
/// `status` is the certified `WebhookEventStatus`, not a bare `String`: it is the same
/// `status` field of the same Stripe Dispute object the webhook path already decodes, so a
/// second spelling of those eight values would be a second thing to keep in sync.
#[derive(Debug, Deserialize, Serialize)]
pub struct DisputeObj {
    #[serde(rename = "id")]
    pub dispute_id: String,
    pub status: WebhookEventStatus,
}

fn get_transaction_metadata(
    merchant_metadata: Option<Secret<Value>>,
    order_id: String,
) -> HashMap<String, String> {
    let mut meta_data = HashMap::from([("metadata[order_id]".to_string(), order_id)]);
    if let Some(metadata) = merchant_metadata {
        let hashmap: HashMap<String, Value> =
            serde_json::from_str(&metadata.peek().to_string()).unwrap_or(HashMap::new());

        for (key, value) in hashmap {
            let metadata_value = match value {
                Value::String(string_value) => string_value,
                value_data => value_data.to_string(),
            };
            meta_data.insert(format!("metadata[{key}]"), metadata_value);
        }
    };
    meta_data
}

fn get_stripe_payments_response_data(
    response: &Option<ErrorDetails>,
    http_code: u16,
    response_id: String,
) -> Box<Result<PaymentsResponseData, domain_types::router_data::ErrorResponse>> {
    let (code, error_message) = match response {
        Some(error_details) => (
            error_details
                .code
                .to_owned()
                .unwrap_or_else(|| consts::NO_ERROR_CODE.to_string()),
            error_details
                .message
                .to_owned()
                .unwrap_or_else(|| consts::NO_ERROR_MESSAGE.to_string()),
        ),
        None => (
            consts::NO_ERROR_CODE.to_string(),
            consts::NO_ERROR_MESSAGE.to_string(),
        ),
    };

    Box::new(Err(domain_types::router_data::ErrorResponse {
        code,
        message: error_message.clone(),
        reason: response.clone().and_then(|res| {
            res.decline_code
                .clone()
                .map(|decline_code| {
                    format!("message - {error_message}, decline_code - {decline_code}")
                })
                .or(Some(error_message.clone()))
        }),
        status_code: http_code,
        attempt_status: None,
        connector_transaction_id: Some(response_id),
        network_advice_code: response
            .as_ref()
            .and_then(|res| res.network_advice_code.clone()),
        network_decline_code: response
            .as_ref()
            .and_then(|res| res.network_decline_code.clone()),
        network_error_message: response
            .as_ref()
            .and_then(|res| res.decline_code.clone().or(res.advice_code.clone())),
        typed_connector_response: None,
        raw_connector_response: None,
        raw_connector_request: None,
        typed_connector_request: None,
    }))
}

pub fn construct_charge_response<T>(
    charge_id: String,
    request: &T,
) -> Option<domain_types::connector_types::ConnectorSplitResponseData>
where
    T: SplitPaymentData,
{
    let charge_request = request.get_split_payment_data();
    if let Some(SplitPaymentsDetails::StripeSplitPayment(stripe_split_payment)) = charge_request {
        let stripe_charge_response = domain_types::connector_types::StripeSplitResponseData {
            charge_id: Some(charge_id),
            charge_type: stripe_split_payment.charge_type,
            application_fees: stripe_split_payment.application_fees,
            transfer_account_id: stripe_split_payment.transfer_account_id,
            on_behalf_of: stripe_split_payment.on_behalf_of,
        };
        Some(
            domain_types::connector_types::ConnectorSplitResponseData::StripeSplitPayment(
                stripe_charge_response,
            ),
        )
    } else {
        None
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
    > for StripeSplitPaymentRequest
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
        let split_payment_request = match item.request.split_payments.as_ref() {
            Some(SplitPaymentsDetails::StripeSplitPayment(stripe_split_payment)) => Self {
                charge_type: Some(stripe_split_payment.charge_type.clone()),
                transfer_account_id: Some(Secret::new(
                    stripe_split_payment.transfer_account_id.clone(),
                )),
                application_fees: stripe_split_payment.application_fees,
                on_behalf_of: stripe_split_payment.on_behalf_of.clone(),
            },
            Some(SplitPaymentsDetails::AdyenSplitPayment(_)) | None => Self::default(),
        };

        Ok(split_payment_request)
    }
}

pub(super) fn transform_headers_for_connect_platform(
    charge_type: common_enums::PaymentChargeType,
    transfer_account_id: Secret<String>,
    header: &mut Vec<(String, Maskable<String>)>,
) {
    if let common_enums::PaymentChargeType::Stripe(common_enums::StripeChargeType::Direct) =
        charge_type
    {
        let mut customer_account_header = vec![(
            STRIPE_COMPATIBLE_CONNECT_ACCOUNT.to_string(),
            transfer_account_id.into_masked(),
        )];
        header.append(&mut customer_account_header);
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum PaymentSyncResponse {
    PaymentIntentSyncResponse(PaymentIntentSyncResponse),
    SetupMandateResponse(SetupMandateResponse),
}

impl<F, PM: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<PaymentSyncResponse, StripeRouterData<Self, PM>>>
    for RouterDataV2<F, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PaymentSyncResponse, StripeRouterData<Self, PM>>,
    ) -> Result<Self, Self::Error> {
        // Untagged serde already disambiguates PI vs setup intent; prev code of routing on connector_transaction_id could fail sync when the txn id is missing or not a ConnectorTransactionId.
        match item.response {
            PaymentSyncResponse::SetupMandateResponse(setup_intent_response) => {
                Self::try_from(ResponseRouterData {
                    response: setup_intent_response,
                    router_data: item.router_data.router_data,
                    http_code: item.http_code,
                })
            }
            PaymentSyncResponse::PaymentIntentSyncResponse(payment_intent_sync_response) => {
                Self::try_from(ResponseRouterData {
                    response: payment_intent_sync_response,
                    router_data: item.router_data,
                    http_code: item.http_code,
                })
            }
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PaymentsAuthorizeResponse(PaymentIntentResponse);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<PaymentsAuthorizeResponse, StripeRouterData<Self, T>>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PaymentsAuthorizeResponse, StripeRouterData<Self, T>>,
    ) -> Result<Self, Self::Error> {
        let currency_enum =
            common_enums::Currency::from_str(item.response.0.currency.to_uppercase().as_str())
                .change_context(
                    crate::utils::response_deserialization_fail(
                        item.http_code,
                    "stripe: response body did not match the expected format; confirm API version and connector documentation."),
                )?;

        let response_money = item
            .router_data
            .connector
            .convert_back(item.response.0.amount, currency_enum)
            .change_context(crate::utils::response_handling_fail_for_connector(
                item.http_code,
                "stripe",
            ))?;

        let response_integrity_object = AuthoriseIntegrityObject {
            amount: response_money.amount(),
            currency: currency_enum,
        };

        let new_router_data = Self::try_from(ResponseRouterData {
            response: item.response.0,
            router_data: item.router_data,
            http_code: item.http_code,
        })
        .change_context(crate::utils::response_handling_fail_for_connector(
            item.http_code,
            "stripe",
        ));

        new_router_data.map(|mut router_data| {
            router_data.request.integrity_object = Some(response_integrity_object);
            router_data
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PaymentsCaptureResponse(PaymentIntentResponse);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<PaymentsCaptureResponse, StripeRouterData<Self, T>>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PaymentsCaptureResponse, StripeRouterData<Self, T>>,
    ) -> Result<Self, Self::Error> {
        let currency_enum =
            common_enums::Currency::from_str(item.response.0.currency.to_uppercase().as_str())
                .change_context(
                    crate::utils::response_deserialization_fail(
                        item.http_code,
                    "stripe: response body did not match the expected format; confirm API version and connector documentation."),
                )?;

        let capture_money = item
            .response
            .0
            .amount_received
            .map(|amount| {
                item.router_data
                    .connector
                    .convert_back(amount, currency_enum)
            })
            .transpose()
            .change_context(crate::utils::response_handling_fail_for_connector(
                item.http_code,
                "stripe",
            ))?;

        let response_integrity_object =
            capture_money.map(|amount_to_capture| CaptureIntegrityObject {
                amount_to_capture: amount_to_capture.amount(),
                currency: currency_enum,
            });

        let new_router_data = Self::try_from(ResponseRouterData {
            response: item.response.0,
            router_data: item.router_data,
            http_code: item.http_code,
        })
        .change_context(crate::utils::response_handling_fail_for_connector(
            item.http_code,
            "stripe",
        ));

        new_router_data.map(|mut router_data| {
            router_data.request.integrity_object = response_integrity_object;
            router_data
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PaymentsVoidResponse(PaymentIntentResponse);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<PaymentsVoidResponse, StripeRouterData<Self, T>>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PaymentsVoidResponse, StripeRouterData<Self, T>>,
    ) -> Result<Self, Self::Error> {
        Self::try_from(ResponseRouterData {
            response: item.response.0,
            router_data: item.router_data,
            http_code: item.http_code,
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        StripeRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for CancelRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: StripeRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            cancellation_reason: item
                .router_data
                .request
                .cancellation_reason
                .as_deref()
                .and_then(StripeCancellationReason::from_free_text),
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        StripeRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for CaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: StripeRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let amount_to_capture =
            StripeAmountConvertor::convert(&item.router_data.request.capture_money)?;
        Ok(Self {
            amount_to_capture: Some(amount_to_capture),
        })
    }
}

impl<F> TryFrom<ResponseRouterData<PaymentIntentResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsIncrementalAuthorizationData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PaymentIntentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let status = common_enums::AuthorizationStatus::from(item.response.status);
        Ok(Self {
            response: Ok(PaymentsResponseData::IncrementalAuthorizationResponse {
                status,
                connector_authorization_id: Some(item.response.id),
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum StripeRefundRequest {
    RefundRequest(RefundRequest),
    ChargeRefundRequest(ChargeRefundRequest),
}

impl<F, T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<StripeRouterData<RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>, T>>
    for StripeRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: StripeRouterData<
            RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let refund_amount = StripeAmountConvertor::convert(&item.router_data.request.refund_money)?;
        match item.router_data.request.split_refunds.as_ref() {
            Some(domain_types::connector_types::SplitRefundsDetails::StripeSplitRefund(_)) => Ok(
                Self::ChargeRefundRequest(ChargeRefundRequest::try_from(&item.router_data)?),
            ),
            _ => Ok(Self::RefundRequest(RefundRequest::try_from((
                &item.router_data,
                refund_amount,
            ))?)),
        }
    }
}

impl<F>
    TryFrom<(
        &RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>,
        MinorUnit,
    )> for RefundRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, refund_amount): (
            &RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>,
            MinorUnit,
        ),
    ) -> Result<Self, Self::Error> {
        let payment_intent = item.request.connector_transaction_id.clone();
        Ok(Self {
            amount: Some(refund_amount),
            payment_intent,
            meta_data: StripeMetadata {
                order_id: Some(item.request.refund_id.clone()),
                is_refund_id_as_reference: Some("true".to_string()),
            },
        })
    }
}

impl<F> TryFrom<&RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>>
    for ChargeRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: &RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>,
    ) -> Result<Self, Self::Error> {
        let amount = item.request.refund_money.amount();
        match item.request.split_refunds.as_ref() {
            None => Err(IntegrationError::MissingRequiredField {
                field_name: "split_refunds",
                context: IntegrationErrorContext {
                    additional_context: Some("split_refunds is required for Stripe refund transactions".to_string()),
                    ..Default::default()
                },
            }
            .into()),

            Some(split_refunds) => match split_refunds {
                domain_types::connector_types::SplitRefundsDetails::StripeSplitRefund(
                    stripe_refund,
                ) => {
                    let (refund_application_fee, reverse_transfer) = match &stripe_refund.options {
                        domain_types::connector_types::ChargeRefundsOptions::Direct(
                            domain_types::connector_types::DirectChargeRefund {
                                revert_platform_fee,
                            },
                        ) => (Some(*revert_platform_fee), None),
                        domain_types::connector_types::ChargeRefundsOptions::Destination(
                            domain_types::connector_types::DestinationChargeRefund {
                                revert_platform_fee,
                                revert_transfer,
                            },
                        ) => (Some(*revert_platform_fee), Some(*revert_transfer)),
                    };

                    let charge = stripe_refund.charge_id.clone();
                    let payment_intent = charge
                        .is_none()
                        .then(|| item.request.connector_transaction_id.clone());

                    Ok(Self {
                        charge,
                        payment_intent,
                        refund_application_fee,
                        reverse_transfer,
                        amount: Some(amount),
                        meta_data: StripeMetadata {
                            order_id: Some(item.request.refund_id.clone()),
                            is_refund_id_as_reference: Some("true".to_string()),
                        },
                    })
                }
                _ => Err(IntegrationError::MissingRequiredField {
                    field_name: "stripe_split_refund",
                    context: IntegrationErrorContext {
                        additional_context: Some("Expected StripeSplitRefund but received a different split refund type for Stripe connector".to_string()),
                        ..Default::default()
                    },
                })?,
            },
        }
    }
}

impl<F, T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<RefundResponse, StripeRouterData<Self, T>>>
    for RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<RefundResponse, StripeRouterData<Self, T>>,
    ) -> Result<Self, Self::Error> {
        let connector = item.router_data.connector;
        let item = ResponseRouterData {
            response: item.response,
            router_data: item.router_data.router_data,
            http_code: item.http_code,
        };
        let refund_status = common_enums::RefundStatus::from(item.response.status);
        let response = if is_refund_failure(refund_status) {
            Err(domain_types::router_data::ErrorResponse {
                code: consts::NO_ERROR_CODE.to_string(),
                message: item
                    .response
                    .failure_reason
                    .clone()
                    .unwrap_or_else(|| consts::NO_ERROR_MESSAGE.to_string()),
                reason: item.response.failure_reason,
                status_code: item.http_code,
                attempt_status: None,
                connector_transaction_id: Some(item.response.id),
                network_advice_code: None,
                network_decline_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        } else {
            Ok(RefundsResponseData {
                connector_refund_id: item.response.id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            })
        };

        let currency_enum =
            common_enums::Currency::from_str(item.response.currency.to_uppercase().as_str())
                .change_context(
                    crate::utils::response_deserialization_fail(
                        item.http_code,
                    "stripe: response body did not match the expected format; confirm API version and connector documentation."),
                )?;

        let refund_money = connector
            .convert_back(item.response.amount, currency_enum)
            .change_context(crate::utils::response_handling_fail_for_connector(
                item.http_code,
                "stripe",
            ))?;

        let response_integrity_object = RefundIntegrityObject {
            currency: currency_enum,
            refund_amount: refund_money.amount(),
        };

        Ok(Self {
            response,
            request: RefundsData {
                integrity_object: Some(response_integrity_object),
                ..item.router_data.request
            },
            ..item.router_data
        })
    }
}

impl<F> TryFrom<ResponseRouterData<RefundResponse, Self>>
    for RouterDataV2<F, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<RefundResponse, Self>) -> Result<Self, Self::Error> {
        let refund_status = common_enums::RefundStatus::from(item.response.status);
        let response = if is_refund_failure(refund_status) {
            Err(domain_types::router_data::ErrorResponse {
                code: consts::NO_ERROR_CODE.to_string(),
                message: item
                    .response
                    .failure_reason
                    .clone()
                    .unwrap_or_else(|| consts::NO_ERROR_MESSAGE.to_string()),
                reason: item.response.failure_reason,
                status_code: item.http_code,
                attempt_status: None,
                connector_transaction_id: Some(item.response.id),
                network_advice_code: None,
                network_decline_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        } else {
            Ok(RefundsResponseData {
                connector_refund_id: item.response.id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            })
        };

        Ok(Self {
            response,
            ..item.router_data
        })
    }
}

fn get_setup_intent_payment_method_type<T: PaymentMethodDataTypes>(
    payment_method_data: &PaymentMethodData<T>,
) -> Result<StripePaymentMethodType, error_stack::Report<IntegrationError>> {
    match payment_method_data {
        PaymentMethodData::PayLater(pay_later_data) => {
            Ok(StripePaymentMethodType::try_from(pay_later_data)?)
        }
        // Before Klarna mandates, every SetupIntent was sent with `payment_method_types[0]=card`.
        // Cards, network-transaction-id cards and wallets (Apple Pay / Google Pay, which Stripe
        // stores as card PaymentMethods) are set up as `card`, so every payment method other
        // than pay later keeps that type and its SetupIntent request is unchanged.
        _ => Ok(StripePaymentMethodType::Card),
    }
}

fn uses_off_session_mandate(payment_method_type: Option<&StripePaymentMethodType>) -> bool {
    payment_method_type.is_some_and(|method| OFF_SESSION_MANDATE_PAYMENT_METHODS.contains(method))
}

fn get_stripe_mandate_request(
    payment_method_type: Option<&StripePaymentMethodType>,
    future_usage: Option<common_enums::FutureUsage>,
    setup_mandate_details: Option<&MandateData>,
    customer_acceptance: Option<&CustomerAcceptance>,
    is_saved_payment_method: bool,
) -> Result<Option<StripeMandateRequest>, error_stack::Report<IntegrationError>> {
    let mandate_acceptance = setup_mandate_details
        .and_then(|details| details.customer_acceptance.as_ref())
        .map(StripeMandateRequest::try_from)
        .transpose()?;
    Ok(mandate_acceptance
        .or_else(|| {
            get_off_session_customer_acceptance_mandate(
                payment_method_type,
                future_usage,
                customer_acceptance,
            )
        })
        .or_else(|| get_saved_bank_debit_mandate(payment_method_type, is_saved_payment_method)))
}

/// Mandate from the request-level `customer_acceptance`, for a payment method in
/// `OFF_SESSION_MANDATE_PAYMENT_METHODS` saved for off-session use. An incomplete online
/// acceptance gives no mandate here; `validate_off_session_mandate` reports it.
fn get_off_session_customer_acceptance_mandate(
    payment_method_type: Option<&StripePaymentMethodType>,
    future_usage: Option<common_enums::FutureUsage>,
    customer_acceptance: Option<&CustomerAcceptance>,
) -> Option<StripeMandateRequest> {
    let saves_for_off_session_use = uses_off_session_mandate(payment_method_type)
        && future_usage == Some(common_enums::FutureUsage::OffSession);
    customer_acceptance
        .filter(|_| saves_for_off_session_use)
        .and_then(StripeMandateRequest::from_complete_customer_acceptance)
}

/// Stripe requires `mandate_data` on a recurring payment through a saved bank debit
/// PaymentMethod.
fn get_saved_bank_debit_mandate(
    payment_method_type: Option<&StripePaymentMethodType>,
    is_saved_payment_method: bool,
) -> Option<StripeMandateRequest> {
    match payment_method_type {
        Some(
            StripePaymentMethodType::Ach
            | StripePaymentMethodType::Sepa
            | StripePaymentMethodType::Becs
            | StripePaymentMethodType::Bacs,
        ) if is_saved_payment_method => Some(StripeMandateRequest {
            mandate_type: StripeMandateType::Offline,
        }),
        _ => None,
    }
}

fn validate_off_session_mandate(
    payment_method_type: Option<&StripePaymentMethodType>,
    future_usage: Option<common_enums::FutureUsage>,
    mandate: Option<&StripeMandateRequest>,
    acceptance_field: &'static str,
) -> Result<(), error_stack::Report<IntegrationError>> {
    let saves_for_off_session_use = uses_off_session_mandate(payment_method_type)
        && future_usage == Some(common_enums::FutureUsage::OffSession);
    if saves_for_off_session_use && mandate.is_none() {
        Err(IntegrationError::MissingRequiredField {
            field_name: acceptance_field,
            context: IntegrationErrorContext {
                suggested_action: Some(
                    "send setup_mandate_details with customer_acceptance; online acceptance needs ip_address and user_agent"
                        .to_string(),
                ),
                doc_url: Some(
                    "https://docs.stripe.com/api/setup_intents/create#create_setup_intent-mandate_data"
                        .to_string(),
                ),
                additional_context: Some(
                    "Stripe needs a mandate to charge this saved payment method off-session"
                        .to_string(),
                ),
            },
        }
        .into())
    } else {
        Ok(())
    }
}

/// Klarna SetupIntents redirect the customer to Klarna, so Stripe rejects them without a
/// return_url; refused here before any HTTP call is built
fn validate_setup_mandate_return_url(
    payment_method_type: Option<&StripePaymentMethodType>,
    router_return_url: Option<&str>,
) -> Result<(), error_stack::Report<IntegrationError>> {
    match payment_method_type {
        Some(StripePaymentMethodType::Klarna) if !has_usable_return_url(router_return_url) => {
            Err(IntegrationError::MissingRequiredField {
                field_name: "return_url",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "send return_url with a Klarna SetupRecurring request".to_string(),
                    ),
                    doc_url: Some(
                        "https://docs.stripe.com/api/setup_intents/create#create_setup_intent-return_url"
                            .to_string(),
                    ),
                    additional_context: Some(
                        "Stripe redirects the customer to Klarna to set up the payment method and back to return_url"
                            .to_string(),
                    ),
                },
            }
            .into())
        }
        _ => Ok(()),
    }
}

/// Billing details sent inline with the payment method data of a SetupIntent
fn get_setup_intent_billing_address<
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
>(
    resource_common_data: &PaymentFlowData,
    payment_data: Option<&StripePaymentMethodData<T>>,
) -> Option<StripeBillingAddress> {
    match payment_data {
        // A tokenized payment method already holds its billing details
        None => None,
        // Multibanco already carries `payment_method_data[billing_details][email]`
        Some(StripePaymentMethodData::BankTransfer(
            StripeBankTransferData::MultibancoBankTransfers(_),
        )) => None,
        Some(_) => Some(StripeBillingAddress {
            city: resource_common_data.get_optional_billing_city(),
            country: resource_common_data.get_optional_billing_country(),
            address_line1: resource_common_data.get_optional_billing_line1(),
            address_line2: resource_common_data.get_optional_billing_line2(),
            zip_code: resource_common_data.get_optional_billing_zip(),
            state: resource_common_data.get_optional_billing_state(),
            name: resource_common_data.get_optional_billing_full_name(),
            email: resource_common_data.get_optional_billing_email(),
            phone: resource_common_data.get_optional_billing_phone_number(),
        }),
    }
}

/// Browser info is sent as `payment_method_data[ip]` and `payment_method_data[user_agent]`, so it
/// goes only with inline payment method data. Next to a tokenized `payment_method` Stripe rejects
/// it for the missing `payment_method_data[type]`; the payment method already carries the ip and
/// user agent from the tokenization call
fn get_setup_intent_browser_info<
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
>(
    request: &SetupMandateRequestData<T>,
    payment_data: Option<&StripePaymentMethodData<T>>,
) -> Option<StripeBrowserInformation> {
    payment_data
        .and(request.browser_info.clone())
        .map(StripeBrowserInformation::from)
}

/// Currency of the future payments, required by Stripe for Klarna SetupIntents
fn get_setup_intent_klarna_currency<T: PaymentMethodDataTypes>(
    request: &SetupMandateRequestData<T>,
    payment_method_type: Option<&StripePaymentMethodType>,
) -> Option<common_enums::Currency> {
    match payment_method_type {
        Some(StripePaymentMethodType::Klarna) => Some(request.currency),
        _ => None,
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        StripeRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for SetupMandateRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: StripeRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        // A previously tokenized/saved Stripe PaymentMethod (PaymentMethodData::PaymentMethodToken,
        // e.g. one created via a prior PaymentMethodToken call) is reused differently depending
        // on what was tokenized -- matching Authorize's own card_token/payment_method_id split:
        // an Apple Pay / Google Pay decrypted-token payload was exchanged for a Stripe *token*
        // (via the Tokens API) and must be sent nested as payment_method_data[card][token]; a
        // plain saved PaymentMethod id is reused directly through the top-level `payment_method`
        // field instead (Stripe rejects a PaymentMethod id nested under payment_method_data[...]).
        // A tokenized Klarna PaymentMethod (`pm_...`, minted by `POST /v1/payment_methods` for a
        // Stripe Connect split payment) also goes through `payment_method`, with
        // `payment_method_types[0]=klarna`. Every other payment method goes through the
        // payment_data builder, typed by `get_setup_intent_payment_method_type` (Klarna for
        // Klarna, card for cards and wallets).
        let (payment_method, payment_data, payment_method_types) =
            match &item.router_data.request.payment_method_data {
                PaymentMethodData::PaymentMethodToken(token_data) => {
                    match token_data.token_payment_method_type {
                        Some(
                            payment_method_data::TokenPaymentMethod::ApplePay
                            | payment_method_data::TokenPaymentMethod::GooglePay,
                        ) => (
                            None,
                            Some(StripePaymentMethodData::CardTokenPayment(
                                StripeCardTokenPayment {
                                    payment_method_data_type: StripePaymentMethodType::Card,
                                    token: token_data.token.clone(),
                                },
                            )),
                            Some(StripePaymentMethodType::Card),
                        ),
                        // Same rule as Authorize: an untyped token (PaymentService/
                        // TokenSetupRecurring carries no wallet type) that is a Stripe card
                        // token - `tok_...`, minted by `POST /v1/tokens` - is never a
                        // PaymentMethod id, so it goes nested as payment_method_data[card][token].
                        None if is_stripe_card_token(&token_data.token) => (
                            None,
                            Some(StripePaymentMethodData::CardTokenPayment(
                                StripeCardTokenPayment {
                                    payment_method_data_type: StripePaymentMethodType::Card,
                                    token: token_data.token.clone(),
                                },
                            )),
                            Some(StripePaymentMethodType::Card),
                        ),
                        Some(payment_method_data::TokenPaymentMethod::Klarna) | None => (
                            Some(token_data.token.clone()),
                            None,
                            get_pay_later_payment_method_type(
                                item.router_data.request.get_optional_payment_method_type(),
                            ),
                        ),
                    }
                }
                _ => {
                    let pm_type = get_setup_intent_payment_method_type(
                        &item.router_data.request.payment_method_data,
                    )?;
                    // Setup mandate is not made via a single-use token: send a decrypted
                    // Apple Pay / Google Pay wallet directly as a network token.
                    let payment_data = match get_wallet_network_token_payment_data(
                        &item.router_data.request.payment_method_data,
                        false,
                    )? {
                        Some(network_token_payment_data) => network_token_payment_data,
                        None => StripePaymentMethodData::try_from((
                            &item,
                            item.router_data.resource_common_data.auth_type,
                            pm_type,
                        ))?,
                    };
                    (None, Some(payment_data), Some(pm_type))
                }
            };

        let meta_data = Some(get_transaction_metadata(
            item.router_data.request.metadata.clone(),
            item.router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
        ));

        validate_setup_mandate_return_url(
            payment_method_types.as_ref(),
            item.router_data.request.router_return_url.as_deref(),
        )?;

        let browser_info =
            get_setup_intent_browser_info(&item.router_data.request, payment_data.as_ref());

        let is_moto = get_stripe_moto_flag(
            &item.router_data.request.payment_method_data,
            item.router_data.request.get_optional_payment_method_type(),
            &item.router_data.request.payment_channel,
        );

        let setup_future_usage =
            get_setup_future_usage_for_moto(item.router_data.request.setup_future_usage, is_moto);

        let billing = get_setup_intent_billing_address(
            &item.router_data.resource_common_data,
            payment_data.as_ref(),
        );
        let setup_mandate_details = if uses_off_session_mandate(payment_method_types.as_ref()) {
            get_stripe_mandate_request(
                payment_method_types.as_ref(),
                setup_future_usage,
                item.router_data.request.setup_mandate_details.as_ref(),
                item.router_data.request.customer_acceptance.as_ref(),
                payment_method.is_some(),
            )?
        } else {
            None
        };
        validate_off_session_mandate(
            payment_method_types.as_ref(),
            setup_future_usage,
            setup_mandate_details.as_ref(),
            "customer_acceptance",
        )?;
        let klarna_currency = get_setup_intent_klarna_currency(
            &item.router_data.request,
            payment_method_types.as_ref(),
        );

        let on_behalf_of = match &item.router_data.request.split_payments {
            Some(SplitPaymentsDetails::StripeSplitPayment(stripe_split_payment)) => {
                match &stripe_split_payment.charge_type {
                    common_enums::PaymentChargeType::Stripe(
                        common_enums::StripeChargeType::Destination,
                    ) => stripe_split_payment.on_behalf_of.clone(),
                    _ => None,
                }
            }
            _ => None,
        };

        Ok(Self {
            confirm: true,
            payment_method,
            payment_data,
            return_url: item.router_data.request.router_return_url.clone(),
            off_session: item.router_data.request.off_session,
            usage: setup_future_usage,
            payment_method_options: None,
            customer: item
                .router_data
                .resource_common_data
                .connector_customer
                .to_owned()
                .map(Secret::new),
            meta_data,
            payment_method_types,
            expand: Some(ExpandableObjects::LatestAttempt),
            browser_info,
            moto: is_moto,
            on_behalf_of,
            billing,
            setup_mandate_details,
            klarna_currency,
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &StripeRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        common_enums::AuthenticationType,
        StripePaymentMethodType,
    )> for StripePaymentMethodData<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, auth_type, pm_type): (
            &StripeRouterData<
                RouterDataV2<
                    SetupMandate,
                    PaymentFlowData,
                    SetupMandateRequestData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            common_enums::AuthenticationType,
            StripePaymentMethodType,
        ),
    ) -> Result<Self, Self::Error> {
        let pm_data = &item.router_data.request.payment_method_data;
        let payment_method_auth_type = Auth3ds::from(auth_type);
        match pm_data {
            PaymentMethodData::Card(card) => Ok(Self::try_from((
                StripeCardDetails::from(card),
                payment_method_auth_type,
                None,
                item.router_data.request.request_incremental_authorization,
                None,
                None,
            ))?),
            // A card collected without a CVC: same SetupIntent card request, `cvc` omitted.
            PaymentMethodData::CardWithNoCvc(card) => Ok(Self::try_from((
                StripeCardDetails::from(card),
                payment_method_auth_type,
                None,
                item.router_data.request.request_incremental_authorization,
                None,
                None,
            ))?),
            // Merchant-initiated / off-session card-on-file mandate setup authenticated by
            // network transaction ID rather than CVC -- no cardholder is present, so (matching
            // the existing RepeatPayment handling of the same domain type) no 3DS challenge is
            // requested either.
            PaymentMethodData::CardDetailsForNetworkTransactionId(card_details) => Ok(
                Self::CardNetworkTransactionId(StripeCardNetworkTransactionIdData {
                    payment_method_data_type: StripePaymentMethodType::Card,
                    payment_method_data_card_number: card_details
                        .card_number
                        .try_card_number("Stripe")?,
                    payment_method_data_card_exp_month: card_details.card_exp_month.clone(),
                    payment_method_data_card_exp_year: card_details.card_exp_year.clone(),
                    payment_method_data_card_cvc: None,
                    payment_method_auth_type: None,
                    payment_method_data_card_preferred_network: card_details
                        .card_network
                        .clone()
                        .and_then(get_stripe_card_network),
                    request_overcapture: None,
                }),
            ),
            PaymentMethodData::PayLater(_) => Ok(Self::PayLater(StripePayLaterData {
                payment_method_data_type: pm_type,
            })),
            PaymentMethodData::BankRedirect(ref bank_redirect_data) => {
                Ok(Self::try_from(bank_redirect_data)?)
            }
            PaymentMethodData::Wallet(ref wallet_data) => {
                Ok(Self::try_from((wallet_data, auth_type))?)
            }
            PaymentMethodData::BankDebit(bank_debit_data) => {
                let (_pm_type, bank_data) = get_bank_debit_data(bank_debit_data)?;

                Ok(Self::BankDebit(StripeBankDebitData {
                    bank_specific_data: bank_data,
                }))
            }
            PaymentMethodData::BankTransfer(bank_transfer_data) => match bank_transfer_data.deref()
            {
                payment_method_data::BankTransferData::AchBankTransfer {} => {
                    Ok(Self::BankTransfer(StripeBankTransferData::AchBankTransfer(
                        Box::new(AchTransferData {
                            payment_method_data_type: StripePaymentMethodType::CustomerBalance,
                            bank_transfer_type: StripeCreditTransferTypes::AchCreditTransfer,
                            payment_method_type: StripePaymentMethodType::CustomerBalance,
                            balance_funding_type: BankTransferType::BankTransfers,
                        }),
                    )))
                }
                payment_method_data::BankTransferData::MultibancoBankTransfer {} => Ok(
                    Self::BankTransfer(StripeBankTransferData::MultibancoBankTransfers(Box::new(
                        MultibancoTransferData {
                            payment_method_data_type: StripeCreditTransferTypes::Multibanco,
                            payment_method_type: StripeCreditTransferTypes::Multibanco,
                            email: item.router_data.resource_common_data.get_billing_email()?,
                        },
                    ))),
                ),
                payment_method_data::BankTransferData::SepaBankTransfer {} => {
                    Ok(Self::BankTransfer(
                        StripeBankTransferData::SepaBankTransfer(Box::new(SepaBankTransferData {
                            payment_method_data_type: StripePaymentMethodType::CustomerBalance,
                            bank_transfer_type: BankTransferType::EuBankTransfer,
                            balance_funding_type: BankTransferType::BankTransfers,
                            payment_method_type: StripePaymentMethodType::CustomerBalance,
                            country: item
                                .router_data
                                .resource_common_data
                                .get_billing_country()?,
                        })),
                    ))
                }
                payment_method_data::BankTransferData::BacsBankTransfer { .. } => {
                    Ok(Self::BankTransfer(
                        StripeBankTransferData::BacsBankTransfers(Box::new(BacsBankTransferData {
                            payment_method_data_type: StripePaymentMethodType::CustomerBalance,
                            bank_transfer_type: BankTransferType::GbBankTransfer,
                            balance_funding_type: BankTransferType::BankTransfers,
                            payment_method_type: StripePaymentMethodType::CustomerBalance,
                        })),
                    ))
                }
                payment_method_data::BankTransferData::Pix { .. }
                | payment_method_data::BankTransferData::Pse {}
                | payment_method_data::BankTransferData::PeachEft {}
                | payment_method_data::BankTransferData::PermataBankTransfer { .. }
                | payment_method_data::BankTransferData::BcaBankTransfer { .. }
                | payment_method_data::BankTransferData::BniVaBankTransfer { .. }
                | payment_method_data::BankTransferData::BriVaBankTransfer { .. }
                | payment_method_data::BankTransferData::CimbVaBankTransfer { .. }
                | payment_method_data::BankTransferData::DanamonVaBankTransfer { .. }
                | payment_method_data::BankTransferData::LocalBankTransfer { .. }
                | payment_method_data::BankTransferData::InstantBankTransfer {}
                | payment_method_data::BankTransferData::InstantBankTransferFinland {}
                | payment_method_data::BankTransferData::InstantBankTransferPoland {}
                | payment_method_data::BankTransferData::IndonesianBankTransfer { .. }
                | payment_method_data::BankTransferData::MandiriVaBankTransfer { .. } => {
                    Err(IntegrationError::NotImplemented(
                        get_unimplemented_payment_method_error_message("stripe"),
                        Default::default(),
                    )
                    .into())
                }
            },
            PaymentMethodData::MandatePayment
            | PaymentMethodData::Crypto(_)
            | PaymentMethodData::Reward
            | PaymentMethodData::RealTimePayment(_)
            | PaymentMethodData::MobilePayment(_)
            | PaymentMethodData::GiftCard(_)
            | PaymentMethodData::Upi(_)
            | PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::Voucher(_)
            | PaymentMethodData::OpenBanking(_)
            | PaymentMethodData::PaymentMethodToken(_)
            | PaymentMethodData::NetworkToken(_)
            | PaymentMethodData::WalletProxy(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_) => {
                Err(IntegrationError::NotImplemented(
                    get_unimplemented_payment_method_error_message("stripe"),
                    Default::default(),
                ))?
            }
        }
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        StripeRouterData<
            RouterDataV2<
                CreateConnectorCustomer,
                PaymentFlowData,
                ConnectorCustomerData,
                ConnectorCustomerResponse,
            >,
            T,
        >,
    > for CreateConnectorCustomerRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: StripeRouterData<
            RouterDataV2<
                CreateConnectorCustomer,
                PaymentFlowData,
                ConnectorCustomerData,
                ConnectorCustomerResponse,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            description: item.router_data.request.description.to_owned(),
            email: item
                .router_data
                .request
                .email
                .map(|email| email.peek().to_owned()),
            phone: item.router_data.request.phone.to_owned(),
            name: item.router_data.request.name.to_owned(),
            source: item
                .router_data
                .request
                .preprocessing_id
                .to_owned()
                .map(Secret::new),
        })
    }
}

impl<F, T> TryFrom<ResponseRouterData<CreateConnectorCustomerResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, T, ConnectorCustomerResponse>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<CreateConnectorCustomerResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            response: Ok(ConnectorCustomerResponse {
                connector_customer_id: item.response.id,
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        StripeRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PaymentIncrementalAuthRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: StripeRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let amount = StripeAmountConvertor::convert(&item.router_data.request.money)?;

        Ok(Self { amount })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize + Serialize>
    TryFrom<
        &RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>,
    > for StripeSplitPaymentRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<
            RepeatPayment,
            PaymentFlowData,
            RepeatPaymentData<T>,
            PaymentsResponseData,
        >,
    ) -> Result<Self, Self::Error> {
        //extracting mandate metadata from CIT call if CIT call was a Split Payment
        let from_metadata = match &item
            .request
            .mandate_reference {
                MandateReferenceId::ConnectorMandateId(mandate_data) => {
                    mandate_data.get_mandate_metadata()
                }
                _ => None
}
            .and_then(|secret_value| {
                let json_value = secret_value.clone().expose();
                match serde_json::from_value::<Self>(json_value.clone()) {
                    Ok(val) => Some(val),
                    Err(err) => {
                        tracing::info!(
                            "STRIPE: Picking merchant_account_id and merchant_config_currency from payments request: {:?}", err
                        );
                        None
                    }
                }
            });

        // If the Split Payment Request in MIT mismatches with the metadata from CIT, throw an error.
        // `application_fees` is intentionally NOT compared: it can legitimately vary per
        // transaction (Stripe allows the platform to set a different application fee on each
        // charge), while charge_type / transfer_account_id / on_behalf_of must remain consistent
        // with the ones used at mandate creation.
        if from_metadata.is_some() && item.request.split_payments.is_some() {
            let mut mit_charge_type = None;
            let mut mit_transfer_account_id = None;
            let mut mit_on_behalf_of = None;
            if let Some(SplitPaymentsDetails::StripeSplitPayment(stripe_split_payment)) =
                item.request.split_payments.as_ref()
            {
                mit_charge_type = Some(stripe_split_payment.charge_type.clone());
                mit_transfer_account_id = Some(stripe_split_payment.transfer_account_id.clone());
                mit_on_behalf_of = stripe_split_payment.on_behalf_of.clone();
            }

            if mit_charge_type != from_metadata.as_ref().and_then(|m| m.charge_type.clone())
                || mit_transfer_account_id
                    != from_metadata
                        .as_ref()
                        .and_then(|m| m.transfer_account_id.clone().map(|s| s.expose()))
                || mit_on_behalf_of != from_metadata.as_ref().and_then(|m| m.on_behalf_of.clone())
            {
                let mismatched_fields = ["transfer_account_id", "charge_type", "on_behalf_of"];

                let field_str = mismatched_fields.join(", ");
                Err(IntegrationError::MandatePaymentDataMismatch {
                    fields: field_str,
                    context: Default::default(),
                })?
            }
        }

        // If Mandate Metadata from CIT call has something, populate it
        let (charge_type, mut transfer_account_id, application_fees, on_behalf_of) =
            if let Some(ref metadata) = from_metadata {
                (
                    metadata.charge_type.clone(),
                    metadata.transfer_account_id.clone(),
                    metadata.application_fees,
                    metadata.on_behalf_of.clone(),
                )
            } else {
                (None, None, None, None)
            };

        // If Charge Type is Destination, transfer_account_id need not be appended in headers
        if charge_type
            == Some(common_enums::PaymentChargeType::Stripe(
                common_enums::StripeChargeType::Destination,
            ))
        {
            transfer_account_id = None;
        }
        Ok(Self {
            charge_type,
            transfer_account_id,
            application_fees,
            on_behalf_of,
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize + Serialize>
    TryFrom<ResponseRouterData<PaymentsAuthorizeResponse, StripeRouterData<Self, T>>>
    for RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PaymentsAuthorizeResponse, StripeRouterData<Self, T>>,
    ) -> Result<Self, Self::Error> {
        Self::try_from(ResponseRouterData {
            response: item.response.0,
            router_data: item.router_data,
            http_code: item.http_code,
        })
    }
}

/// The caller's dynamic statement descriptor for a merchant-initiated PaymentIntent, as
/// `(statement_descriptor_suffix, statement_descriptor)`. Both values are forwarded exactly as
/// sent, which is what the Authorize builder does for the customer-initiated payment, and both
/// are `None` when the caller sends no billing descriptor. On a card payment the suffix is the
/// dynamic part: Stripe appends it to the account's descriptor prefix
/// (https://docs.stripe.com/get-started/account/statement-descriptors).
fn get_repeat_payment_statement_descriptors(
    billing_descriptor: Option<&BillingDescriptor>,
) -> (Option<String>, Option<String>) {
    (
        billing_descriptor.and_then(|descriptor| descriptor.statement_descriptor_suffix.clone()),
        billing_descriptor.and_then(|descriptor| descriptor.statement_descriptor.clone()),
    )
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        StripeRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PaymentIntentRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        value: StripeRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let item = value.router_data;

        let account_funding = get_stripe_account_funding_data(
            item.request.is_account_funding_transaction,
            &item.request.payment_method_data,
            item.request.payment_method_type,
            item.request.sender_details.as_ref(),
            item.request.recipient_details.as_ref(),
            item.request.customer.as_ref(),
            item.request.additional_connector_details.as_ref(),
        )?;

        let mandate_metadata = match &item.request.mandate_reference {
            MandateReferenceId::ConnectorMandateId(mandate_data) => {
                Some(mandate_data.get_mandate_metadata())
            }
            _ => None,
        };

        let (transfer_account_id, charge_type, application_fees, mandate_on_behalf_of) =
            match mandate_metadata.as_ref().and_then(|s| s.as_ref()) {
                Some(secret_value) => {
                    let json_value = secret_value.clone().expose();

                    let parsed: Result<StripeSplitPaymentRequest, _> =
                        serde_json::from_value(json_value);

                    match parsed {
                        Ok(data) => (
                            data.transfer_account_id,
                            data.charge_type,
                            data.application_fees,
                            data.on_behalf_of,
                        ),
                        Err(_) => (None, None, None, None),
                    }
                }
                None => (None, None, None, None),
            };

        let payment_method_token = match &item.request.payment_method_data {
            PaymentMethodData::PaymentMethodToken(t) => Some(t.token.clone()),
            _ => None,
        };

        let amount = StripeAmountConvertor::convert(&item.request.money)?;
        let order_id = item
            .resource_common_data
            .connector_request_reference_id
            .clone();

        let shipping_address = match payment_method_token {
            Some(_) => None,
            None => Some(StripeShippingAddress {
                city: item.resource_common_data.get_optional_shipping_city(),
                country: item.resource_common_data.get_optional_shipping_country(),
                line1: item.resource_common_data.get_optional_shipping_line1(),
                line2: item.resource_common_data.get_optional_shipping_line2(),
                zip: item.resource_common_data.get_optional_shipping_zip(),
                state: item.resource_common_data.get_optional_shipping_state(),
                name: item.resource_common_data.get_optional_shipping_full_name(),
                phone: item
                    .resource_common_data
                    .get_optional_shipping_phone_number(),
            }),
        };

        let billing_address = match payment_method_token {
            Some(_) => None,
            None => Some(StripeBillingAddress {
                city: item.resource_common_data.get_optional_billing_city(),
                country: item.resource_common_data.get_optional_billing_country(),
                address_line1: item.resource_common_data.get_optional_billing_line1(),
                address_line2: item.resource_common_data.get_optional_billing_line2(),
                zip_code: item.resource_common_data.get_optional_billing_zip(),
                state: item.resource_common_data.get_optional_billing_state(),
                name: item.resource_common_data.get_optional_billing_full_name(),
                email: item.resource_common_data.get_optional_billing_email(),
                phone: item
                    .resource_common_data
                    .get_optional_billing_phone_number(),
            }),
        };

        let mut payment_method_options = None;

        // A Charge (MIT) always arrives as category `Card`, so the pay later type requested on the
        // Charge (Klarna) sets `payment_method_types` for both a saved token and a saved mandate.
        let pay_later_payment_method_type =
            get_pay_later_payment_method_type(item.request.get_optional_payment_method_type());

        let (
            payment_data,
            payment_method,
            billing_address,
            payment_method_types,
            setup_future_usage,
        ) = if payment_method_token.is_some() {
            // Parity with hyperswitch direct (`is_tokenized_ntid_flow`): a tokenised MIT on a
            // Stripe split payment still carries the MIT exemption. `payment_method_options` was
            // only ever assigned inside the `NetworkMandateId` arm below, so this short-circuit
            // dropped `payment_method_options[card][mit_exemption][network_transaction_id]` for
            // every saved-token repeat.
            let tokenised_ntid = match (
                &item.request.split_payments,
                &item.request.mandate_reference,
            ) {
                (
                    Some(SplitPaymentsDetails::StripeSplitPayment(_)),
                    MandateReferenceId::NetworkMandateId(network_mandate_id),
                ) => Some(network_mandate_id.network_transaction_id.clone()),
                _ => None,
            };
            if let Some(network_transaction_id) = tokenised_ntid {
                payment_method_options = Some(StripePaymentMethodOptions::Card {
                    mandate_options: None,
                    network_transaction_id: None,
                    mit_exemption: Some(MitExemption {
                        network_transaction_id: Secret::new(network_transaction_id),
                    }),
                });
            }
            (
                None,
                None,
                StripeBillingAddress::default(),
                pay_later_payment_method_type,
                None,
            )
        } else {
            match &item.request.mandate_reference {
                MandateReferenceId::ConnectorMandateId(connector_mandate_ids) => (
                    None,
                    connector_mandate_ids.get_connector_mandate_id(),
                    StripeBillingAddress::default(),
                    match pay_later_payment_method_type {
                        Some(pay_later_type) => Some(pay_later_type),
                        None => get_payment_method_type_for_saved_payment_method_payment(&item)?,
                    },
                    None,
                ),
                MandateReferenceId::NetworkMandateId(network_transaction_id) => {
                    payment_method_options = Some(StripePaymentMethodOptions::Card {
                        mandate_options: None,
                        network_transaction_id: None,
                        mit_exemption: Some(MitExemption {
                            network_transaction_id: Secret::new(
                                network_transaction_id.network_transaction_id.clone(),
                            ),
                        }),
                    });

                    let payment_data = match item.request.payment_method_data {
                        PaymentMethodData::CardDetailsForNetworkTransactionId(
                            ref card_details_for_network_transaction_id,
                        ) => StripePaymentMethodData::CardNetworkTransactionId(
                            StripeCardNetworkTransactionIdData {
                                payment_method_data_type: StripePaymentMethodType::Card,
                                payment_method_data_card_number:
                                    card_details_for_network_transaction_id
                                        .card_number
                                        .try_card_number("Stripe")?,
                                payment_method_data_card_exp_month:
                                    card_details_for_network_transaction_id
                                        .card_exp_month
                                        .clone(),
                                payment_method_data_card_exp_year:
                                    card_details_for_network_transaction_id
                                        .card_exp_year
                                        .clone(),
                                payment_method_data_card_cvc: None,
                                payment_method_auth_type: None,
                                payment_method_data_card_preferred_network:
                                    card_details_for_network_transaction_id
                                        .card_network
                                        .clone()
                                        .and_then(get_stripe_card_network),
                                request_overcapture: None,
                            },
                        ),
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
                        | PaymentMethodData::CardWithNoCvc(_)
                        | PaymentMethodData::MobilePayment(_)
                        | PaymentMethodData::Upi(_)
                        | PaymentMethodData::Voucher(_)
                        | PaymentMethodData::GiftCard(_)
                        | PaymentMethodData::OpenBanking(_)
                        | PaymentMethodData::PaymentMethodToken(_)
                        | PaymentMethodData::NetworkToken(_)
                        | PaymentMethodData::WalletProxy(_)
                        | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(
                            _,
                        )
                        | PaymentMethodData::Card(_) => Err(IntegrationError::NotImplemented(
                            "Network tokenization for payment method".to_string(),
                            Default::default(),
                        ))?,
                    };

                    (
                        Some(payment_data),
                        None,
                        StripeBillingAddress::default(),
                        None,
                        None,
                    )
                }
                MandateReferenceId::NetworkTokenWithNTI(_) => {
                    let (payment_method_data, payment_method_type, billing_address) =
                        create_stripe_payment_method(
                            &item.request.payment_method_data,
                            PaymentRequestDetails {
                                auth_type: item.resource_common_data.auth_type,
                                is_customer_initiated_mandate_payment: Some(false),
                                billing_address: billing_address.ok_or(
                                    IntegrationError::MissingRequiredField {
                                        field_name: "billing_address",
                                        context: Default::default(),
                                    },
                                )?,
                                request_incremental_authorization: false,
                                request_extended_authorization: None,
                                request_overcapture: None,
                            },
                            None,
                        )?;

                    validate_shipping_address_against_payment_method(
                        &item.resource_common_data,
                        payment_method_type.as_ref(),
                    )?;

                    (
                        Some(payment_method_data),
                        None,
                        billing_address,
                        payment_method_type,
                        None,
                    )
                }
            }
        };

        let meta_data = get_transaction_metadata(item.request.metadata.clone(), order_id);

        // We pass browser_info only when payment_data exists.
        // Hence, we're pass Null during recurring payments as payment_method_data[type] is not passed
        let browser_info = if payment_data.is_some() && payment_method_token.is_none() {
            item.request
                .browser_info
                .clone()
                .map(StripeBrowserInformation::from)
        } else {
            None
        };

        let charges = match &item.request.split_payments {
            Some(SplitPaymentsDetails::StripeSplitPayment(stripe_split_payment)) => {
                match &stripe_split_payment.charge_type {
                    common_enums::PaymentChargeType::Stripe(charge_type) => match charge_type {
                        common_enums::StripeChargeType::Direct => Some(IntentCharges {
                            application_fee_amount: stripe_split_payment.application_fees,
                            destination_account_id: None,
                        }),
                        common_enums::StripeChargeType::Destination => Some(IntentCharges {
                            application_fee_amount: stripe_split_payment.application_fees,
                            destination_account_id: Some(Secret::new(
                                stripe_split_payment.transfer_account_id.clone(),
                            )),
                        }),
                    },
                }
            }
            Some(SplitPaymentsDetails::AdyenSplitPayment(_)) | None => None,
        };

        let charges_in = if charges.is_none() {
            match charge_type {
                Some(common_enums::PaymentChargeType::Stripe(
                    common_enums::StripeChargeType::Direct,
                )) => Some(IntentCharges {
                    application_fee_amount: application_fees, // default to 0 if None
                    destination_account_id: None,
                }),
                Some(common_enums::PaymentChargeType::Stripe(
                    common_enums::StripeChargeType::Destination,
                )) => Some(IntentCharges {
                    application_fee_amount: application_fees,
                    destination_account_id: transfer_account_id,
                }),
                _ => None,
            }
        } else {
            charges
        };

        let pm = match (payment_method, payment_method_token.clone()) {
            (Some(method), _) => Some(Secret::new(method)),
            (None, Some(token)) => Some(token),
            (None, None) => None,
        };

        let is_moto = get_stripe_moto_flag(
            &item.request.payment_method_data,
            item.request.get_optional_payment_method_type(),
            &item.request.payment_channel,
        );

        // on_behalf_of is only supported for destination charges, not direct charges
        let on_behalf_of = match &item.request.split_payments {
            Some(SplitPaymentsDetails::StripeSplitPayment(stripe_split_payment)) => {
                match &stripe_split_payment.charge_type {
                    common_enums::PaymentChargeType::Stripe(
                        common_enums::StripeChargeType::Destination,
                    ) => stripe_split_payment.on_behalf_of.clone(),
                    _ => None,
                }
            }
            _ => match charge_type {
                Some(common_enums::PaymentChargeType::Stripe(
                    common_enums::StripeChargeType::Destination,
                )) => mandate_on_behalf_of,
                _ => None,
            },
        };

        let (statement_descriptor_suffix, statement_descriptor) =
            get_repeat_payment_statement_descriptors(item.request.billing_descriptor.as_ref());

        Ok(Self {
            amount,                                      //hopefully we don't loose some cents here
            currency: item.request.currency.to_string(), //we need to copy the value and not transfer ownership
            statement_descriptor_suffix,
            statement_descriptor,
            meta_data,
            return_url: item
                .request
                .router_return_url
                .clone()
                .unwrap_or_else(|| "https://juspay.in/".to_string()),
            confirm: true, // Stripe requires confirm to be true if return URL is present
            description: item.resource_common_data.description.clone(),
            shipping: shipping_address,
            billing: billing_address,
            capture_method: StripeCaptureMethod::from(item.request.capture_method),
            payment_data,
            payment_method_options,
            payment_method: pm,
            customer: item
                .resource_common_data
                .connector_customer
                .clone()
                .map(Secret::new),
            setup_mandate_details: None,
            off_session: item.request.off_session,
            setup_future_usage,
            payment_method_types: get_payment_intent_payment_method_types(
                payment_method_types,
                account_funding.as_ref(),
            ),
            expand: Some(ExpandableObjects::LatestCharge),
            browser_info,
            charges: charges_in,
            line_items: create_stripe_line_items_data(
                item.resource_common_data.l2_l3_data.as_deref(),
            ),
            moto: is_moto,
            on_behalf_of,
            error_on_requires_action: item.request.additional_connector_details.as_ref().and_then(
                |details| {
                    details.error_on_requires_action.or_else(|| {
                        details
                            .stripe
                            .as_ref()
                            .and_then(|stripe| stripe.error_on_requires_action)
                    })
                },
            ),
            token_request_three_d_secure: None,
            account_funding,
        })
    }
}

fn get_payment_method_type_for_saved_payment_method_payment<
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize + Serialize,
>(
    item: &RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>,
) -> Result<Option<StripePaymentMethodType>, error_stack::Report<IntegrationError>> {
    if item.resource_common_data.payment_method == common_enums::PaymentMethod::Card {
        Ok(Some(StripePaymentMethodType::Card)) //stripe takes ["Card"] as default
    } else {
        let stripe_payment_method_type = match item
            .resource_common_data
            .recurring_mandate_payment_data
            .clone()
        {
            Some(recurring_payment_method_data) => {
                match recurring_payment_method_data.payment_method_type {
                    Some(payment_method_type) => {
                        StripePaymentMethodType::try_from(payment_method_type)
                    }
                    None => Err(IntegrationError::MissingRequiredField {
                        field_name: "payment_method_type",
                        context: Default::default(),
                    }
                    .into()),
                }
            }
            None => Err(IntegrationError::MissingRequiredField {
                field_name: "recurring_mandate_payment_data",
                context: Default::default(),
            }
            .into()),
        }?;
        match stripe_payment_method_type {
            //Stripe converts Ideal, Bancontact & Sofort Bank redirect methods to Sepa direct debit and attaches to the customer for future usage
            StripePaymentMethodType::Ideal
            | StripePaymentMethodType::Bancontact
            | StripePaymentMethodType::Sofort => Ok(Some(StripePaymentMethodType::Sepa)),
            _ => Ok(Some(stripe_payment_method_type)),
        }
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        StripeRouterData<
            RouterDataV2<
                PaymentMethodToken,
                PaymentFlowData,
                PaymentMethodTokenizationData<T>,
                PaymentMethodTokenResponse,
            >,
            T,
        >,
    > for TokenRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: StripeRouterData<
            RouterDataV2<
                PaymentMethodToken,
                PaymentFlowData,
                PaymentMethodTokenizationData<T>,
                PaymentMethodTokenResponse,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let billing_address = StripeBillingAddressCardToken {
            name: item
                .router_data
                .resource_common_data
                .get_optional_billing_full_name(),
            email: item
                .router_data
                .resource_common_data
                .get_optional_billing_email(),
            phone: item
                .router_data
                .resource_common_data
                .get_optional_billing_phone_number(),
            address_line1: item
                .router_data
                .resource_common_data
                .get_optional_billing_line1(),
            address_line2: item
                .router_data
                .resource_common_data
                .get_optional_billing_line2(),
            city: item
                .router_data
                .resource_common_data
                .get_optional_billing_city(),
            state: item
                .router_data
                .resource_common_data
                .get_optional_billing_state(),
            zip_code: item
                .router_data
                .resource_common_data
                .get_optional_billing_zip(),
            country: item
                .router_data
                .resource_common_data
                .get_optional_billing_country(),
        };

        // Card flow for tokenization is handled separately because of API contract difference
        let request_payment_data = match &item.router_data.request.payment_method_data {
            PaymentMethodData::Card(card_details) => {
                StripePaymentMethodData::CardToken(StripeCardToken::from(StripeCardTokenDetails {
                    card: StripeCardDetails::from(card_details),
                    billing: billing_address,
                }))
            }
            // A card collected without a CVC: same POST /v1/payment_methods body, no card[cvc].
            PaymentMethodData::CardWithNoCvc(card_details) => {
                StripePaymentMethodData::CardToken(StripeCardToken::from(StripeCardTokenDetails {
                    card: StripeCardDetails::from(card_details),
                    billing: billing_address,
                }))
            }
            // Tokenizing a network-transaction-id card-on-file for later merchant-initiated
            // reuse -- no CVC is available (or needed) for this domain type.
            PaymentMethodData::CardDetailsForNetworkTransactionId(card_details) => {
                StripePaymentMethodData::CardToken(StripeCardToken {
                    payment_method_type: Some(StripePaymentMethodType::Card),
                    token_card_number: RawCardNumber(T::inner_from_card_number(
                        card_details.card_number.try_card_number("Stripe")?,
                    )),
                    token_card_exp_month: card_details.card_exp_month.clone(),
                    token_card_exp_year: card_details.card_exp_year.clone(),
                    token_card_cvc: None,
                    billing: billing_address,
                })
            }
            // Klarna is minted as a PaymentMethod (POST /v1/payment_methods, see
            // `tokenize_mints_payment_method`): `type=klarna` plus the billing details.
            PaymentMethodData::PayLater(PayLaterData::KlarnaRedirect { .. }) => {
                StripePaymentMethodData::KlarnaToken(StripeKlarnaToken {
                    payment_method_type: StripePaymentMethodType::Klarna,
                    billing: billing_address,
                })
            }
            _ => {
                let payment_method_data = create_stripe_payment_method(
                    &item.router_data.request.payment_method_data,
                    PaymentRequestDetails {
                        auth_type: item.router_data.resource_common_data.auth_type,
                        is_customer_initiated_mandate_payment: None,
                        billing_address: StripeBillingAddress::default(),
                        request_incremental_authorization: false,
                        request_extended_authorization: None,
                        request_overcapture: None,
                    },
                    None,
                )?
                .0;
                match payment_method_data {
                    // A decrypted Google Pay payload without a cryptogram is a funding PAN.
                    // The shared wallet conversion returns it as the PaymentIntent card shape
                    // (`payment_method_data[card][...]`), which POST /v1/tokens rejects with
                    // 400 parameter_missing. A token is created from `card[number]`,
                    // `card[exp_month]` and `card[exp_year]`; Stripe refuses
                    // `card[tokenization_method]=android_pay` without a cryptogram, so the
                    // token is a plain card token (https://docs.stripe.com/api/tokens/create_card).
                    // `type` and `billing_details[...]` are POST /v1/payment_methods parameters
                    // (the Card and CardDetailsForNetworkTransactionId arms above post there);
                    // POST /v1/tokens answers 400 parameter_unknown for them, so neither is sent,
                    // exactly as for the Apple Pay and Google Pay token bodies.
                    StripePaymentMethodData::CardNetworkTransactionId(card) => {
                        StripePaymentMethodData::CardToken(StripeCardToken {
                            payment_method_type: None,
                            token_card_number: RawCardNumber(T::inner_from_card_number(
                                card.payment_method_data_card_number,
                            )),
                            token_card_exp_month: card.payment_method_data_card_exp_month,
                            token_card_exp_year: card.payment_method_data_card_exp_year,
                            token_card_cvc: None,
                            billing: StripeBillingAddressCardToken::default(),
                        })
                    }
                    other => other,
                }
            }
        };

        let (ip, user_agent) = item
            .router_data
            .request
            .browser_info
            .as_ref()
            .map(|browser_info| {
                (
                    browser_info
                        .ip_address
                        .map(|ip_address| Secret::new(ip_address.to_string())),
                    browser_info.user_agent.clone(),
                )
            })
            .unwrap_or((None, None));

        Ok(Self {
            token_data: request_payment_data,
            ip,
            user_agent,
        })
    }
}

impl<F, T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<StripeTokenResponse, Self>>
    for RouterDataV2<
        F,
        PaymentFlowData,
        PaymentMethodTokenizationData<T>,
        PaymentMethodTokenResponse,
    >
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<StripeTokenResponse, Self>) -> Result<Self, Self::Error> {
        let token = item.response.id.clone().expose();
        Ok(Self {
            response: Ok(PaymentMethodTokenResponse {
                token,
                connector_payment_method_id: None,
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}

// ---- ClientAuthenticationToken flow types ----

/// Creates an unconfirmed PaymentIntent. `confirm` is intentionally omitted —
/// confirmation happens browser-side via `stripe.confirmPayment()` using the
/// returned `client_secret`.
#[serde_with::skip_serializing_none]
#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct StripeClientAuthRequest {
    pub amount: MinorUnit,
    pub currency: String,
    #[serde(rename = "automatic_payment_methods[enabled]")]
    pub automatic_payment_methods_enabled: Option<bool>,
    #[serde(flatten)]
    pub meta_data: HashMap<String, String>,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        StripeRouterData<
            RouterDataV2<
                ClientAuthenticationToken,
                MerchantAuthenticationFlowData,
                ClientAuthenticationTokenRequestData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for StripeClientAuthRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: StripeRouterData<
            RouterDataV2<
                ClientAuthenticationToken,
                MerchantAuthenticationFlowData,
                ClientAuthenticationTokenRequestData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;

        let amount = StripeAmountConvertor::convert(&router_data.request.money)?;

        let currency = router_data.request.currency.to_string().to_lowercase();

        let order_id = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        let meta_data = get_transaction_metadata(None, order_id);

        Ok(Self {
            amount,
            currency,
            automatic_payment_methods_enabled: Some(true),
            meta_data,
        })
    }
}

/// Wraps PaymentIntentResponse for the ClientAuthenticationToken flow.
#[derive(Debug, Deserialize, Serialize)]
pub struct StripeClientAuthResponse(PaymentIntentResponse);

impl TryFrom<ResponseRouterData<StripeClientAuthResponse, Self>>
    for RouterDataV2<
        ClientAuthenticationToken,
        MerchantAuthenticationFlowData,
        ClientAuthenticationTokenRequestData,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<StripeClientAuthResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response.0;

        let client_secret =
            response
                .client_secret
                .ok_or(ConnectorError::ResponseDeserializationFailed {
                    context: Default::default(),
                })?;

        let session_data = ClientAuthenticationTokenData::ConnectorSpecific(Box::new(
            ConnectorSpecificClientAuthenticationResponse::Stripe(
                StripeClientAuthenticationResponseDomain { client_secret },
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

// =============================================================================
// DISPUTES
// =============================================================================
// Stripe exposes exactly two dispute mutations (https://docs.stripe.com/api/disputes):
//
//   POST /v1/disputes/{id}        submit evidence  -> SubmitEvidence
//   POST /v1/disputes/{id}/close  concede          -> Accept
//
// There is no defend endpoint and no reason-code input anywhere in the API, which is why
// `DefendDispute` is declared `not_supported` rather than `not_implemented`: the flow's
// `DisputeDefendData.defense_reason_code` has nowhere to go.
//
// `Evidence`, `DisputeObj` and `FileUploadResponse` above were ported in #2526 and left
// unreferenced; the two flows below are what put them to use.

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        StripeRouterData<
            RouterDataV2<SubmitEvidence, DisputeFlowData, SubmitEvidenceData, DisputeResponseData>,
            T,
        >,
    > for Evidence
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: StripeRouterData<
            RouterDataV2<SubmitEvidence, DisputeFlowData, SubmitEvidenceData, DisputeResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self::from(item.router_data.request))
    }
}

/// Split out of the `TryFrom` so the field mapping can be exercised without building a
/// whole `RouterDataV2` (the shape adyen uses for `get_defence_documents`).
///
/// The eight file keys take the ID of a file uploaded with `purpose=dispute_evidence`,
/// never bytes, so each maps from its `*_provider_file_id`. The raw `Option<Vec<u8>>`
/// members of `SubmitEvidenceData` are deliberately unused: UCS declares no `UploadFile`
/// flow to mint an ID with, so a caller uploads out of band and passes the ID.
///
/// `invoice_showing_distinct_transactions` and `recurring_transaction_agreement` have no
/// Stripe equivalent and stay unmapped, as they are in hyperswitch. Stripe's three
/// `duplicate_charge_*` keys have no `SubmitEvidenceData` slot to map from.
///
/// Reference: <https://docs.stripe.com/api/disputes/update>
impl From<SubmitEvidenceData> for Evidence {
    fn from(request: SubmitEvidenceData) -> Self {
        Self {
            access_activity_log: request.access_activity_log,
            billing_address: request.billing_address.map(Secret::new),
            cancellation_policy: request.cancellation_policy_provider_file_id,
            cancellation_policy_disclosure: request.cancellation_policy_disclosure,
            cancellation_rebuttal: request.cancellation_rebuttal,
            customer_communication: request.customer_communication_provider_file_id,
            customer_email_address: request.customer_email_address,
            customer_name: request.customer_name.map(Secret::new),
            customer_purchase_ip: request.customer_purchase_ip.map(Secret::new),
            customer_signature: request.customer_signature_provider_file_id.map(Secret::new),
            product_description: request.product_description,
            receipt: request.receipt_provider_file_id.map(Secret::new),
            refund_policy: request.refund_policy_provider_file_id,
            refund_policy_disclosure: request.refund_policy_disclosure,
            refund_refusal_explanation: request.refund_refusal_explanation,
            service_date: request.service_date,
            service_documentation: request.service_documentation_provider_file_id,
            shipping_address: request.shipping_address.map(Secret::new),
            shipping_carrier: request.shipping_carrier,
            shipping_date: request.shipping_date,
            shipping_documentation: request
                .shipping_documentation_provider_file_id
                .map(Secret::new),
            shipping_tracking_number: request.shipping_tracking_number.map(Secret::new),
            uncategorized_file: request.uncategorized_file_provider_file_id,
            uncategorized_text: request.uncategorized_text,
            // Stripe defaults `submit` to true and `SubmitEvidenceData` carries no staging
            // flag, so the flow always submits. Stripe documents that evidence may
            // typically be submitted only once, so staging it silently would lose the
            // dispute on its due date.
            submit: true,
        }
    }
}

impl<F, Req> TryFrom<ResponseRouterData<DisputeObj, Self>>
    for RouterDataV2<F, DisputeFlowData, Req, DisputeResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(value: ResponseRouterData<DisputeObj, Self>) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = value;

        // Derived from the status Stripe actually returned rather than hardcoded per flow
        // (hyperswitch hardcodes `DisputeChallenged` / `DisputeAccepted`): submitting moves
        // the dispute to `under_review` and closing it to `lost`, and a status this
        // connector cannot map is an error rather than a guess — the rule the webhook path
        // already applies, for the same reason.
        let dispute_status = dispute_status_to_dispute_status(&response.status).change_context(
            ConnectorError::UnexpectedResponseError {
                context: Default::default(),
            },
        )?;

        Ok(Self {
            response: Ok(DisputeResponseData {
                connector_dispute_id: response.dispute_id,
                dispute_status,
                connector_dispute_status: Some(response.status.to_string()),
                status_code: http_code,
            }),
            ..router_data
        })
    }
}

#[cfg(test)]
mod error_on_requires_action_tests {
    use common_utils::types::MinorUnit;
    use domain_types::payment_method_data::DefaultPCIHolder;

    use super::{PaymentIntentRequest, StripeBillingAddress, StripeCaptureMethod};

    /// Minimal request carrying only the field under test; everything else is the
    /// empty/default value, so the assertions below cannot pass by accident.
    fn request(error_on_requires_action: Option<bool>) -> PaymentIntentRequest<DefaultPCIHolder> {
        PaymentIntentRequest {
            amount: MinorUnit::new(1000),
            currency: "USD".to_string(),
            statement_descriptor_suffix: None,
            statement_descriptor: None,
            meta_data: std::collections::HashMap::new(),
            return_url: String::new(),
            confirm: true,
            payment_method: None,
            customer: None,
            setup_mandate_details: None,
            description: None,
            shipping: None,
            billing: StripeBillingAddress::default(),
            payment_data: None,
            capture_method: StripeCaptureMethod::Automatic,
            payment_method_options: None,
            setup_future_usage: None,
            off_session: None,
            payment_method_types: None,
            expand: None,
            browser_info: None,
            charges: None,
            line_items: None,
            moto: None,
            on_behalf_of: None,
            error_on_requires_action,
            token_request_three_d_secure: None,
            account_funding: None,
        }
    }

    /// Stripe bodies go out as form-urlencoded (`RequestContent::FormUrlEncoded` ->
    /// `serde_urlencoded::to_string`), so assert on that encoding rather than JSON.
    fn encoded(error_on_requires_action: Option<bool>) -> String {
        serde_urlencoded::to_string(request(error_on_requires_action)).unwrap_or_default()
    }

    #[test]
    fn mit_flag_reaches_the_stripe_body() {
        let body = encoded(Some(true));
        assert!(
            body.contains("error_on_requires_action=true"),
            "expected the MIT flag in the body, got: {body}"
        );
    }

    /// Without `skip_serializing_if` this would emit `error_on_requires_action=`
    /// on every CIT authorize, which is not what hyperswitch sends on the Direct
    /// path and not what Stripe should receive. The `amount` assertion proves the
    /// body encoded at all, so an encoding failure cannot masquerade as success.
    #[test]
    fn unset_flag_is_omitted_entirely_rather_than_sent_empty() {
        let body = encoded(None);
        assert!(body.contains("amount=1000"), "body did not encode: {body}");
        assert!(
            !body.contains("error_on_requires_action"),
            "the key must be absent, not empty, got: {body}"
        );
    }
}

#[cfg(test)]
mod dispute_network_details_tests {
    use super::{
        DisputeAdditionalDetails, DisputeNetworkDetails, StripeDisputeNetworkDetails,
        WebhookEventObjectData,
    };

    /// `network_details` sits on the Stripe Dispute object (`data.object`) and is
    /// internally tagged by `type`. Parse it off a realistic payload rather than
    /// constructing the enum, so a rename of either key is caught here.
    fn dispute_object(network_details: &str) -> Option<WebhookEventObjectData> {
        serde_json::from_str(&format!(
            r#"{{"id":"dp_1","object":"dispute","amount":100,"currency":"usd",
                 "created":1758000000,"reason":"fraudulent"{network_details}}}"#
        ))
        .ok()
    }

    /// `Some(_)` only if the payload parsed AND the tagged enum was recognised,
    /// which keeps a parse failure distinguishable from a missing RDR flag.
    fn parsed_network(network_details: &str) -> Option<StripeDisputeNetworkDetails> {
        dispute_object(network_details)?.network_details
    }

    fn rdr_applied(network_details: Option<StripeDisputeNetworkDetails>) -> Option<bool> {
        let additional: Option<DisputeAdditionalDetails> = network_details?.into();
        match additional?.network_details? {
            DisputeNetworkDetails::Visa {
                rapid_dispute_resolution,
            } => Some(rapid_dispute_resolution?.applied),
        }
    }

    #[test]
    fn visa_rapid_dispute_resolution_is_carried_through() {
        let network = parsed_network(
            r#","network_details":{"type":"visa","visa":{"rapid_dispute_resolution":true}}"#,
        );
        assert!(network.is_some(), "visa network_details should parse");
        assert_eq!(rdr_applied(network), Some(true));
    }

    /// Visa without the RDR flag, and a network we do not model, must both parse
    /// (an unmodelled network must not fail the whole dispute object) yet leave
    /// `additional_details` empty rather than inventing an `applied: false`.
    #[test]
    fn known_shapes_without_rdr_yield_nothing() {
        let visa_without_rdr = parsed_network(r#","network_details":{"type":"visa","visa":{}}"#);
        assert!(visa_without_rdr.is_some(), "visa should parse");
        assert_eq!(rdr_applied(visa_without_rdr), None);

        let mastercard = parsed_network(
            r#","network_details":{"type":"mastercard","mastercard":{"some_field":true}}"#,
        );
        assert!(mastercard.is_some(), "unknown network should parse");
        assert_eq!(rdr_applied(mastercard), None);
    }

    #[test]
    fn a_dispute_without_network_details_is_still_accepted() {
        let object = dispute_object("");
        assert!(
            object.is_some(),
            "a dispute with no network_details must parse"
        );
        assert!(object.and_then(|o| o.network_details).is_none());
    }
}
