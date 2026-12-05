use super::PaypalRouterData;
use crate::{
    types::ResponseRouterData,
    utils::{to_connector_meta, ErrorCodeAndMessage},
};
use base64::Engine;
use cards;
use common_enums;
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    pii::Email,
    types::{MinorUnit, StringMajorUnit},
    CustomResult, Method,
};
use domain_types::{
    connector_flow::{
        Authorize, Capture, ClientAuthenticationToken, CreateOrder, IncrementalAuthorization,
        PSync, PostAuthenticate, RepeatPayment, VerifyWebhookSource,
    },
    connector_types::{
        ClientAuthenticationTokenData, ClientAuthenticationTokenRequestData, MandateReference,
        MandateReferenceId, PaymentCreateOrderData, PaymentCreateOrderResponse, PaymentFlowData,
        PaymentsAuthorizeData, PaymentsCaptureData, PaymentsIncrementalAuthorizationData,
        PaymentsPostAuthenticateData, PaymentsResponseData, PaymentsSyncData,
        PaypalClientAuthenticationResponse as PaypalClientAuthenticationResponseDomain,
        PaypalFlow as PaypalFlowDomain, PaypalTransactionInfo as PaypalTransactionInfoDomain,
        RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData, RepeatPaymentData,
        ResponseId, SdkNextAction, ServerAuthenticationTokenResponseData, SetupMandateRequestData,
        VerifyWebhookSourceFlowData,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    payment_method_data::{
        BankDebitData, BankRedirectData, BankTransferData, CardRedirectData, GiftCardData,
        GpayTokenizationData, PayLaterData, PaymentMethodData, PaymentMethodDataTypes,
        RawCardNumber, VoucherData, WalletData,
    },
    router_data::{ConnectorSpecificConfig, FlowStatus},
    router_data_v2::RouterDataV2,
    router_request_types::VerifyWebhookSourceRequestData,
    router_response_types::{RedirectForm, VerifyWebhookSourceResponseData, VerifyWebhookStatus},
    utils,
};
use error_stack::{Report, ResultExt};
use hyperswitch_masking::{ExposeInterface, Secret};
use serde::{Deserialize, Serialize};

use url::Url;
pub const BASE64_ENGINE: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;
trait GetRequestIncrementalAuthorization {
    fn get_request_incremental_authorization(&self) -> Option<bool>;
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    GetRequestIncrementalAuthorization for PaymentsAuthorizeData<T>
{
    fn get_request_incremental_authorization(&self) -> Option<bool> {
        self.request_incremental_authorization
    }
}

impl GetRequestIncrementalAuthorization for PaymentsSyncData {
    fn get_request_incremental_authorization(&self) -> Option<bool> {
        None
    }
}

impl<
        T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize + Serialize,
    > GetRequestIncrementalAuthorization for RepeatPaymentData<T>
{
    fn get_request_incremental_authorization(&self) -> Option<bool> {
        Some(false)
    }
}

pub mod auth_headers {
    pub const PAYPAL_PARTNER_ATTRIBUTION_ID: &str = "PayPal-Partner-Attribution-Id";
    pub const PREFER: &str = "Prefer";
    pub const PAYPAL_REQUEST_ID: &str = "PayPal-Request-Id";
    pub const PAYPAL_AUTH_ASSERTION: &str = "PayPal-Auth-Assertion";
}

/// Constants for PayPal connector.
pub mod constants {
    pub const DEFAULT_NOTIFICATION_LANGUAGE: &str = "en-US";
    pub const DEFAULT_PARTNER_ATTRIBUTION_ID: &str = "HyperSwitchPPCP_SP";
    pub const DEFAULT_LEGACY_PARTNER_ATTRIBUTION_ID: &str = "HyperSwitchlegacy_Ecom";
}

const ORDER_QUANTITY: u16 = 1;

/// `google_pay.decrypted_token.message_expiration` sent for merchant-decrypted Google Pay tokens.
/// HS does not forward the decrypted payload's messageExpiration through the gRPC interface
/// (https://github.com/juspay/hyperswitch/issues/11684), so a far-future epoch-millis value is sent.
const GOOGLE_PAY_DECRYPTED_MESSAGE_EXPIRATION: &str = "9999999999999";

#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "UPPERCASE")]
pub enum PaypalPaymentIntent {
    Capture,
    Authorize,
    Authenticate,
}

#[derive(Default, Debug, Clone, Serialize, Eq, PartialEq, Deserialize)]
pub struct OrderAmount {
    pub currency_code: common_enums::Currency,
    pub value: StringMajorUnit,
}

#[derive(Default, Debug, Serialize, Deserialize, Eq, PartialEq)]
pub struct OrderRequestAmount {
    pub currency_code: common_enums::Currency,
    pub value: StringMajorUnit,
    pub breakdown: AmountBreakdown,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        &PaypalRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for OrderRequestAmount
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: &PaypalRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let value = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;
        // Hyperswitch treats `shipping_cost` as optional for the Authorize flow,
        // defaulting to zero when absent (req.request.shipping_cost.as_ref().map(|money| money.amount).unwrap_or(MinorUnit::zero())).
        // Mirror that here instead of hard-failing with MissingRequiredField, otherwise UCS
        // returns gRPC InvalidArgument for card payments that carry no shipping_cost.
        let shipping_value = item
            .connector
            .amount_converter
            .convert(
                &item
                    .router_data
                    .request
                    .get_shipping_money()
                    .clone()
                    .unwrap_or_else(|| {
                        common_utils::types::Money::zero(item.router_data.request.currency)
                    }),
            )
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;
        Ok(Self {
            currency_code: item.router_data.request.currency,
            value: value.clone(),
            breakdown: AmountBreakdown {
                item_total: OrderAmount {
                    currency_code: item.router_data.request.currency,
                    value,
                },
                tax_total: None,
                shipping: Some(OrderAmount {
                    currency_code: item.router_data.request.currency,
                    value: shipping_value,
                }),
            },
        })
    }
}

// OrderRequestAmount for RepeatPayment - RepeatPaymentData doesn't have shipping_cost
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        &PaypalRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for OrderRequestAmount
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: &PaypalRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let value = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;
        let shipping_value = item
            .connector
            .amount_converter
            .convert(
                &item
                    .router_data
                    .request
                    .get_shipping_money()
                    .clone()
                    .unwrap_or_else(|| {
                        common_utils::types::Money::zero(item.router_data.request.currency)
                    }),
            )
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;
        Ok(Self {
            currency_code: item.router_data.request.currency,
            value: value.clone(),
            breakdown: AmountBreakdown {
                item_total: OrderAmount {
                    currency_code: item.router_data.request.currency,
                    value,
                },
                tax_total: None,
                shipping: Some(OrderAmount {
                    currency_code: item.router_data.request.currency,
                    value: shipping_value,
                }),
            },
        })
    }
}

#[derive(Default, Debug, Serialize, Deserialize, Eq, PartialEq)]
pub struct AmountBreakdown {
    item_total: OrderAmount,
    tax_total: Option<OrderAmount>,
    shipping: Option<OrderAmount>,
}

#[derive(Default, Debug, Serialize, Eq, PartialEq)]
pub struct PurchaseUnitRequest {
    reference_id: Option<String>, //reference for an item in purchase_units
    invoice_id: Option<String>, //The API caller-provided external invoice number for this order. Appears in both the payer's transaction history and the emails that the payer receives.
    custom_id: Option<String>,  //Used to reconcile client transactions with PayPal transactions.
    amount: OrderRequestAmount,
    #[serde(skip_serializing_if = "Option::is_none")]
    payee: Option<Payee>,
    shipping: Option<ShippingAddress>,
    items: Vec<ItemDetails>,
}

#[derive(Default, Debug, Deserialize, Serialize, Eq, PartialEq)]
pub struct Payee {
    merchant_id: Secret<String>,
}

#[derive(Default, Debug, Serialize, Eq, PartialEq)]
pub struct ItemDetails {
    name: String,
    quantity: u16,
    unit_amount: OrderAmount,
    tax: Option<OrderAmount>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        &PaypalRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for ItemDetails
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: &PaypalRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let value = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;
        Ok(Self {
            name: format!(
                "Payment for invoice {}",
                item.router_data
                    .resource_common_data
                    .connector_request_reference_id
            ),
            quantity: ORDER_QUANTITY,
            unit_amount: OrderAmount {
                currency_code: item.router_data.request.currency,
                value,
            },
            tax: None,
        })
    }
}

// ItemDetails for RepeatPayment
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        &PaypalRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for ItemDetails
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: &PaypalRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let value = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;
        Ok(Self {
            name: format!(
                "Payment for invoice {}",
                item.router_data
                    .resource_common_data
                    .connector_request_reference_id
            ),
            quantity: ORDER_QUANTITY,
            unit_amount: OrderAmount {
                currency_code: item.router_data.request.currency,
                value,
            },
            tax: None,
        })
    }
}

#[derive(Default, Debug, Serialize, Eq, PartialEq, Deserialize)]
pub struct Address {
    address_line_1: Option<Secret<String>>,
    postal_code: Option<Secret<String>>,
    country_code: common_enums::CountryAlpha2,
    admin_area_2: Option<Secret<String>>,
}

#[derive(Default, Debug, Serialize, Eq, PartialEq)]
pub struct ShippingAddress {
    address: Option<Address>,
    name: Option<ShippingName>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    From<
        &PaypalRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for ShippingAddress
{
    fn from(
        item: &PaypalRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Self {
        Self {
            address: get_address_info(
                item.router_data
                    .resource_common_data
                    .get_optional_shipping(),
            ),
            name: Some(ShippingName {
                full_name: item
                    .router_data
                    .resource_common_data
                    .get_optional_shipping()
                    .and_then(|inner_data| inner_data.address.as_ref())
                    .and_then(|inner_data| inner_data.first_name.clone()),
            }),
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    From<
        &PaypalRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for ShippingAddress
{
    fn from(
        item: &PaypalRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Self {
        Self {
            address: get_address_info(
                item.router_data
                    .resource_common_data
                    .get_optional_shipping(),
            ),
            name: Some(ShippingName {
                full_name: item
                    .router_data
                    .resource_common_data
                    .get_optional_shipping()
                    .and_then(|inner_data| inner_data.address.as_ref())
                    .and_then(|inner_data| inner_data.first_name.clone()),
            }),
        }
    }
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct PaypalUpdateOrderRequest(Vec<Operation>);

impl PaypalUpdateOrderRequest {
    pub fn get_inner_value(self) -> Vec<Operation> {
        self.0
    }
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Operation {
    pub op: PaypalOperationType,
    pub path: String,
    pub value: Value,
}

#[derive(Debug, Serialize, PartialEq, Eq, Clone)]
#[serde(rename_all = "lowercase")]
pub enum PaypalOperationType {
    Add,
    Remove,
    Replace,
    Move,
    Copy,
    Test,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum Value {
    Amount(OrderRequestAmount),
    Items(Vec<ItemDetails>),
}

#[derive(Default, Debug, Serialize, Eq, PartialEq)]
pub struct ShippingName {
    full_name: Option<Secret<String>>,
}

#[derive(Debug, Serialize)]
pub struct CardRequestStruct<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    billing_address: Option<Address>,
    expiry: Option<Secret<String>>,
    name: Option<Secret<String>>,
    number: Option<RawCardNumber<T>>,
    security_code: Option<Secret<String>>,
    attributes: Option<CardRequestAttributes>,
    #[serde(skip_serializing_if = "Option::is_none")]
    network_token: Option<PaypalNetworkTokenRequest>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stored_credential: Option<PaypalCardStoredCredential>,
}

/// Orders v2 `card_stored_credential`. PayPal rejects ONE_TIME / FIRST with a MERCHANT
/// initiator, and `previous_network_transaction_reference` with a CUSTOMER initiator.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaypalCardStoredCredential {
    payment_initiator: PaypalPaymentInitiator,
    payment_type: PaypalStoredPaymentType,
    usage: PaypalStoredCredentialUsage,
    #[serde(skip_serializing_if = "Option::is_none")]
    previous_network_transaction_reference: Option<PaypalPreviousNetworkTransactionReference>,
}

impl PaypalCardStoredCredential {
    /// Customer-present charge on a card that was saved earlier.
    fn customer_initiated_repeat() -> Self {
        Self {
            payment_initiator: PaypalPaymentInitiator::Customer,
            payment_type: PaypalStoredPaymentType::OneTime,
            usage: PaypalStoredCredentialUsage::Subsequent,
            previous_network_transaction_reference: None,
        }
    }

    /// Customer-present sign-up that stores the credential for later merchant-initiated
    /// charges. PayPal accepts usage FIRST only with a CUSTOMER initiator.
    fn customer_initiated_first(mit_category: Option<common_enums::MitCategory>) -> Self {
        Self {
            payment_initiator: PaypalPaymentInitiator::Customer,
            payment_type: stored_payment_type(mit_category),
            usage: PaypalStoredCredentialUsage::First,
            previous_network_transaction_reference: None,
        }
    }

    fn merchant_initiated(
        mit_category: Option<common_enums::MitCategory>,
        previous_network_transaction_reference: Option<PaypalPreviousNetworkTransactionReference>,
    ) -> Self {
        Self {
            payment_initiator: PaypalPaymentInitiator::Merchant,
            payment_type: stored_payment_type(mit_category),
            usage: PaypalStoredCredentialUsage::Subsequent,
            previous_network_transaction_reference,
        }
    }
}

fn stored_payment_type(mit_category: Option<common_enums::MitCategory>) -> PaypalStoredPaymentType {
    match mit_category {
        Some(
            common_enums::MitCategory::Recurring
            | common_enums::MitCategory::Subscription
            | common_enums::MitCategory::Installment,
        ) => PaypalStoredPaymentType::Recurring,
        Some(common_enums::MitCategory::Unscheduled | common_enums::MitCategory::Resubmission)
        | None => PaypalStoredPaymentType::Unscheduled,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PaypalPaymentInitiator {
    Customer,
    Merchant,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PaypalStoredPaymentType {
    OneTime,
    Recurring,
    Unscheduled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PaypalStoredCredentialUsage {
    First,
    Subsequent,
}

/// PayPal requires `date` here for Mastercard (and documents it for Discover).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaypalPreviousNetworkTransactionReference {
    id: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    network: Option<PaypalCardBrand>,
}

/// Length of the Banknet reference that starts a Mastercard trace id. The trace id is the
/// Banknet reference followed by the MMDD settlement date.
const MASTERCARD_BANKNET_REFERENCE_LEN: usize = 9;

impl PaypalPreviousNetworkTransactionReference {
    /// Splits a Mastercard trace id back into PayPal's `id` and `date`. Other NTIs are sent as is.
    fn new(network_transaction_id: &str, network: Option<PaypalCardBrand>) -> Self {
        let trace_id = network_transaction_id.trim();
        let (id, date) = match trace_id.split_at_checked(MASTERCARD_BANKNET_REFERENCE_LEN) {
            Some((reference, date))
                if matches!(network, Some(PaypalCardBrand::Mastercard))
                    && date.len() == 4
                    && date.bytes().all(|byte| byte.is_ascii_digit()) =>
            {
                (reference, Some(date.to_owned()))
            }
            _ => (network_transaction_id, None),
        };
        Self {
            id: Secret::new(id.to_owned()),
            date,
            network,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PaypalCardBrand {
    Visa,
    Mastercard,
    Discover,
    Amex,
    Jcb,
    Diners,
    Maestro,
    ChinaUnionPay,
    Rupay,
    CarteBancaire,
}

impl PaypalCardBrand {
    /// Prefer the network Hyperswitch sent; fall back to the BIN-derived issuer.
    fn resolve(
        network: Option<&common_enums::CardNetwork>,
        issuer: Option<utils::CardIssuer>,
    ) -> Option<Self> {
        match network {
            Some(common_enums::CardNetwork::Visa) => Some(Self::Visa),
            Some(common_enums::CardNetwork::Mastercard) => Some(Self::Mastercard),
            Some(common_enums::CardNetwork::Discover) => Some(Self::Discover),
            Some(common_enums::CardNetwork::AmericanExpress) => Some(Self::Amex),
            Some(common_enums::CardNetwork::JCB) => Some(Self::Jcb),
            Some(common_enums::CardNetwork::DinersClub) => Some(Self::Diners),
            Some(common_enums::CardNetwork::Maestro) => Some(Self::Maestro),
            Some(common_enums::CardNetwork::UnionPay) => Some(Self::ChinaUnionPay),
            Some(common_enums::CardNetwork::RuPay) => Some(Self::Rupay),
            Some(common_enums::CardNetwork::CartesBancaires) => Some(Self::CarteBancaire),
            Some(_) => None,
            None => match issuer? {
                utils::CardIssuer::Visa => Some(Self::Visa),
                utils::CardIssuer::Master => Some(Self::Mastercard),
                utils::CardIssuer::Discover => Some(Self::Discover),
                utils::CardIssuer::AmericanExpress => Some(Self::Amex),
                utils::CardIssuer::JCB => Some(Self::Jcb),
                utils::CardIssuer::DinersClub | utils::CardIssuer::CarteBlanche => {
                    Some(Self::Diners)
                }
                utils::CardIssuer::Maestro => Some(Self::Maestro),
                utils::CardIssuer::UnionPay => Some(Self::ChinaUnionPay),
                utils::CardIssuer::CartesBancaires => Some(Self::CarteBancaire),
            },
        }
    }
}

/// Orders v2 `network_token_request`. The cryptogram is optional for recurring charges.
#[derive(Debug, Serialize)]
pub struct PaypalNetworkTokenRequest {
    number: cards::NetworkToken,
    expiry: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cryptogram: Option<Secret<String>>,
}

/// Orders v2 `paypal_wallet_stored_credential`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaypalWalletStoredCredential {
    payment_initiator: PaypalPaymentInitiator,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CardVaultStruct {
    vault_id: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    attributes: Option<VaultRequestAttributes>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stored_credential: Option<PaypalCardStoredCredential>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultRequestAttributes {
    customer: Option<CustomerRequestData>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomerRequestData {
    merchant_customer_id: Option<common_utils::id_type::CustomerId>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaypalVaultStruct {
    vault_id: Secret<String>,
    // Buyer-return context for a vaulted PayPal (wallet) charge that requires
    // re-approval. Only valid on `payment_source.paypal`.
    #[serde(skip_serializing_if = "Option::is_none")]
    experience_context: Option<ContextStruct>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stored_credential: Option<PaypalWalletStoredCredential>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum CardRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    CardRequestStruct(Box<CardRequestStruct<T>>),
    CardVaultStruct(CardVaultStruct),
}
#[derive(Debug, Serialize)]
pub struct CardRequestAttributes {
    vault: Option<PaypalVault>,
    verification: Option<ThreeDsMethod>,
    #[serde(skip_serializing_if = "Option::is_none")]
    customer: Option<CustomerRequestData>,
}

#[derive(Debug, Serialize)]
pub struct ThreeDsMethod {
    method: ThreeDsType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ThreeDsType {
    ScaAlways,
    ScaWhenRequired,
}

#[derive(Debug, Serialize)]
pub struct RedirectRequest {
    name: Secret<String>,
    country_code: common_enums::CountryAlpha2,
    experience_context: ContextStruct,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextStruct {
    return_url: Option<String>,
    cancel_url: Option<String>,
    user_action: Option<UserAction>,
    shipping_preference: ShippingPreference,
}

#[derive(Debug, Serialize)]
pub struct GooglePayRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email_address: Option<Email>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone_number: Option<GooglePayPhoneNumber>,
    pub decrypted_token: GooglePayDecryptedToken,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assurance_details: Option<GooglePayAssuranceDetailsRequest>,
    pub attributes: GooglePayAttributes,
}

/// Google Pay token that PayPal decrypts server-side (`payment_source.google_pay.token`).
/// Exactly one of `token` / `decrypted_token` may be sent.
#[derive(Debug, Serialize)]
pub struct GooglePayEncryptedRequest {
    pub token: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attributes: Option<GooglePayAttributes>,
}

#[derive(Debug, Serialize)]
pub struct GooglePayPhoneNumber {
    pub country_code: String,
    pub national_number: Secret<String>,
}

#[derive(Debug, Serialize)]
pub struct GooglePayAssuranceDetailsRequest {
    pub account_verified: bool,
    pub card_holder_authenticated: bool,
}

#[derive(Debug, Serialize)]
pub struct GooglePayAttributes {
    pub verification: ThreeDsMethod,
}

#[derive(Debug, Serialize)]
pub struct ApplePayRequest {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<Secret<String>>,
    pub decrypted_token: ApplePayDecryptedToken,
}

#[derive(Debug, Serialize)]
pub struct ApplePayDecryptedToken {
    pub tokenized_card: ApplePayTokenizedCard,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payment_data_type: Option<String>,
    pub payment_data: ApplePayPaymentDataRequest,
    pub transaction_amount: OrderAmount,
    // Required by PayPal for customer-initiated payments.
    // This is the deviceManufacturerIdentifier from Apple's decrypted token.
    // UCS domain_types does not currently carry this field through the gRPC layer,
    // so we use the well-known Apple Pay identifier. A future improvement would
    // thread the real value from ApplePayDecryptedData.
    pub device_manufacturer_id: String,
}

#[derive(Debug, Serialize)]
pub struct ApplePayTokenizedCard {
    pub number: Secret<String>,
    pub expiry: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<Secret<String>>,
}

#[derive(Debug, Serialize)]
pub struct ApplePayPaymentDataRequest {
    pub cryptogram: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eci_indicator: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum GooglePayPaymentMethod {
    Card,
}

#[derive(Debug, Serialize)]
pub struct GooglePayDecryptedToken {
    pub message_id: String,
    pub message_expiration: String,
    pub payment_method: GooglePayPaymentMethod,
    pub authentication_method: common_enums::GooglePayAuthMethod,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cryptogram: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eci_indicator: Option<String>,
    pub card: GooglePayDecryptedCard,
}

#[derive(Debug, Serialize)]
pub struct GooglePayDecryptedCard {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<Secret<String>>,
    pub number: Secret<String>,
    pub expiry: Secret<String>,
    /// Required (with billing_address) on a stored_credential CIT sign-up: PayPal returns
    /// 422 without billing_address and 500 without brand (S45 sample carries both).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brand: Option<PaypalCardBrand>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub billing_address: Option<Address>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum UserAction {
    #[serde(rename = "PAY_NOW")]
    PayNow,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ShippingPreference {
    #[serde(rename = "SET_PROVIDED_ADDRESS")]
    SetProvidedAddress,
    #[serde(rename = "GET_FROM_FILE")]
    GetFromFile,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum PaypalRedirectionRequest {
    PaypalRedirectionStruct(PaypalRedirectionStruct),
    PaypalVaultStruct(PaypalVaultStruct),
}

#[derive(Debug, Serialize)]
pub struct PaypalRedirectionStruct {
    experience_context: ContextStruct,
    attributes: Option<Attributes>,
}
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Attributes {
    vault: PaypalVault,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PaypalRedirectionResponse {
    attributes: Option<AttributeResponse>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct EpsRedirectionResponse {
    name: Option<Secret<String>>,
    country_code: Option<common_enums::CountryAlpha2>,
    bic: Option<Secret<String>>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct IdealRedirectionResponse {
    name: Option<Secret<String>>,
    country_code: Option<common_enums::CountryAlpha2>,
    bic: Option<Secret<String>>,
    iban_last_chars: Option<Secret<String>>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AttributeResponse {
    vault: PaypalVaultResponse,
}
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PaypalVault {
    store_in_vault: StoreInVault,
    usage_type: UsageType,
    // required for vaulting multiple payment tokens for a customer, as per Paypal's documentation. If false or not provided, only one payment token can be vaulted for a customer. If true, multiple payment tokens can be vaulted for a customer. and this will be required for returning customer flow.
    permit_multiple_payment_tokens: Option<bool>,
}
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PaypalVaultResponse {
    id: Option<String>,
    status: String,
    customer: Option<CustomerId>,
}
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct CustomerId {
    id: String,
}
#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum StoreInVault {
    OnSuccess,
}
#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum UsageType {
    Merchant,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PaymentSourceItem<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    Card(CardRequest<T>),
    Paypal(PaypalRedirectionRequest),
    #[serde(rename = "google_pay")]
    GooglePay(GooglePayRequest),
    #[serde(rename = "apple_pay")]
    ApplePay(ApplePayRequest),
    IDeal(RedirectRequest),
    Eps(RedirectRequest),
    Giropay(RedirectRequest),
    Sofort(RedirectRequest),
    #[serde(rename = "google_pay")]
    GooglePayEncrypted(GooglePayEncryptedRequest),
}
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct CardVaultResponse {
    attributes: Option<AttributeResponse>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct GooglePaySourceResponse {
    card: Option<serde_json::Value>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ApplePaySourceResponse {
    pub name: Option<Secret<String>>,
    pub card: Option<serde_json::Value>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "snake_case")]
pub enum PaymentSourceItemResponse {
    Card(CardVaultResponse),
    Paypal(PaypalRedirectionResponse),
    Eps(EpsRedirectionResponse),
    Ideal(IdealRedirectionResponse),
    GooglePay(GooglePaySourceResponse),
    ApplePay(ApplePaySourceResponse),
}

// ============================================================================
// CreateOrder Request/Response Types
// ============================================================================

/// CreateOrder request — creates a PayPal order without payment source.
/// The order_id returned is then used in the Authorize step.
#[derive(Debug, Serialize)]
pub struct PaypalOrderCreateRequest {
    intent: PaypalPaymentIntent,
    purchase_units: Vec<PaypalOrderCreatePurchaseUnit>,
}

/// Simplified purchase unit for CreateOrder (no payment-method-specific fields).
#[derive(Debug, Serialize)]
pub struct PaypalOrderCreatePurchaseUnit {
    reference_id: Option<String>,
    invoice_id: Option<String>,
    amount: PaypalOrderCreateAmount,
}

/// Amount block for CreateOrder (no breakdown required).
#[derive(Debug, Serialize)]
pub struct PaypalOrderCreateAmount {
    currency_code: common_enums::Currency,
    value: StringMajorUnit,
}

/// CreateOrder response — we only need the order id and status.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaypalOrderCreateResponse {
    pub id: String,
    pub status: PaypalOrderStatus,
}

// --- TryFrom: RouterDataV2 -> PaypalOrderCreateRequest (via macro wrapper) ---

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaypalRouterData<
            RouterDataV2<
                CreateOrder,
                PaymentFlowData,
                PaymentCreateOrderData,
                PaymentCreateOrderResponse,
            >,
            T,
        >,
    > for PaypalOrderCreateRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: PaypalRouterData<
            RouterDataV2<
                CreateOrder,
                PaymentFlowData,
                PaymentCreateOrderData,
                PaymentCreateOrderResponse,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        let value = item
            .connector
            .amount_converter
            .convert(&router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;

        let connector_request_reference_id = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        let purchase_units = vec![PaypalOrderCreatePurchaseUnit {
            reference_id: Some(connector_request_reference_id.clone()),
            invoice_id: Some(connector_request_reference_id),
            amount: PaypalOrderCreateAmount {
                currency_code: router_data.request.currency,
                value,
            },
        }];

        // Default to Authorize intent so we can capture later
        let intent = PaypalPaymentIntent::Authorize;

        Ok(Self {
            intent,
            purchase_units,
        })
    }
}

// --- TryFrom: PaypalOrderCreateResponse -> PaymentCreateOrderResponse ---

impl TryFrom<PaypalOrderCreateResponse> for PaymentCreateOrderResponse {
    type Error = Report<ConnectorError>;

    fn try_from(response: PaypalOrderCreateResponse) -> Result<Self, Self::Error> {
        Ok(Self {
            connector_order_id: response.id,
            session_data: None,
        })
    }
}

// --- TryFrom: ResponseRouterData -> RouterDataV2 (CreateOrder response handler) ---

impl TryFrom<ResponseRouterData<PaypalOrderCreateResponse, Self>>
    for RouterDataV2<
        CreateOrder,
        PaymentFlowData,
        PaymentCreateOrderData,
        PaymentCreateOrderResponse,
    >
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PaypalOrderCreateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let order_response = PaymentCreateOrderResponse::try_from(response.clone())?;

        // Extract order_id before moving
        let order_id = order_response.connector_order_id.clone();

        Ok(Self {
            response: Ok(order_response),
            resource_common_data: PaymentFlowData {
                status: common_enums::AttemptStatus::Pending,
                // KEY: Store order ID so Authorize flow can use it via connector_order_id
                connector_order_id: Some(order_id),
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

// ============================================================================

#[derive(Debug, Serialize)]
pub struct PaypalPaymentsRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    intent: PaypalPaymentIntent,
    purchase_units: Vec<PurchaseUnitRequest>,
    payment_source: Option<PaymentSourceItem<T>>,
}

/// SetupMandate request. Card / PayPal / setup-token sources go to Vault v3 and leave `intent`
/// and `purchase_units` unset; Google Pay / Apple Pay go to Orders v2 (`v2/checkout/orders`),
/// which needs both.
#[derive(Debug, Serialize)]
pub struct PaypalZeroMandateRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    intent: Option<PaypalPaymentIntent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    purchase_units: Option<Vec<PurchaseUnitRequest>>,
    payment_source: ZeroMandateSourceItem,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ZeroMandateSourceItem {
    Card(CardMandateRequest),
    Paypal(PaypalMandateStruct),
    Token(SetupTokenSource),
    #[serde(rename = "google_pay")]
    GooglePay(PaypalGooglePayMandateSource),
    #[serde(rename = "apple_pay")]
    ApplePay(PaypalApplePayMandateSource),
}

/// `payment_source.google_pay` of a wallet CIT sign-up: the decrypted token plus the
/// stored credential (https://developer.paypal.com/limited-release/google-pay/).
#[derive(Debug, Serialize)]
pub struct PaypalGooglePayMandateSource {
    #[serde(flatten)]
    source: GooglePayRequest,
    stored_credential: PaypalCardStoredCredential,
}

/// `payment_source.apple_pay` of a wallet CIT sign-up: the decrypted token plus the
/// stored credential (https://developer.paypal.com/api/orders/v2/definitions/apple_pay_request).
#[derive(Debug, Serialize)]
pub struct PaypalApplePayMandateSource {
    #[serde(flatten)]
    source: ApplePayRequest,
    stored_credential: PaypalCardStoredCredential,
}

/// Exchanges a buyer-approved Vault v3 setup token for a payment token.
#[derive(Debug, Deserialize, Serialize)]
pub struct SetupTokenSource {
    id: Secret<String>,
    #[serde(rename = "type")]
    token_type: SetupTokenType,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SetupTokenType {
    SetupToken,
}

/// Stored as connector metadata while a PayPal wallet setup token waits for buyer approval.
/// The return from approval (CompleteAuthorize -> Authorize) exchanges it for a payment token.
/// It also parses as `PaypalMeta`, so other flows that read the metadata keep working.
#[derive(Debug, Serialize, Deserialize)]
pub struct PaypalSetupTokenMeta {
    pub psync_flow: PaypalPaymentIntent,
    pub setup_token_id: String,
}

pub fn get_setup_token_id(
    connector_feature_data: Option<&common_utils::pii::SecretSerdeValue>,
) -> Option<String> {
    connector_feature_data
        .and_then(|data| serde_json::from_value::<PaypalSetupTokenMeta>(data.clone().expose()).ok())
        .map(|meta| meta.setup_token_id)
}

impl PaypalZeroMandateRequest {
    pub fn from_setup_token(setup_token_id: String) -> Self {
        Self {
            intent: None,
            purchase_units: None,
            payment_source: ZeroMandateSourceItem::Token(SetupTokenSource {
                id: Secret::new(setup_token_id),
                token_type: SetupTokenType::SetupToken,
            }),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PaypalMandateStruct {
    experience_context: Option<ContextStruct>,
    usage_type: UsageType,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CardMandateRequest {
    billing_address: Option<Address>,
    expiry: Option<Secret<String>>,
    name: Option<Secret<String>>,
    number: Option<cards::CardNumber>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PaypalSetupMandatesResponse {
    id: String,
    customer: Option<Customer>,
    // Set on setup tokens only; a payment token has no status.
    status: Option<PaypalVaultTokenStatus>,
    links: Vec<PaypalLinks>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PaypalVaultTokenStatus {
    PayerActionRequired,
    #[serde(other)]
    Other,
}

// RepeatPayment - reuses Authorize request/response types
pub type PaypalRepeatPaymentRequest<T> = PaypalPaymentsRequest<T>;
pub type PaypalRepeatPaymentResponse = PaypalAuthResponse;

// Response handling for RepeatPayment - delegates to PaypalOrdersResponse
impl<
        T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize + Serialize,
    > TryFrom<ResponseRouterData<PaypalAuthResponse, Self>>
    for RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<PaypalAuthResponse, Self>) -> Result<Self, Self::Error> {
        // RepeatPayment returns PaypalOrdersResponse variant (direct capture)
        match item.response {
            PaypalAuthResponse::PaypalOrdersResponse(orders_response) => {
                Self::try_from(ResponseRouterData {
                    response: orders_response,
                    router_data: item.router_data,
                    http_code: item.http_code,
                })
            }
            // A PayPal wallet MIT (payment_source.paypal.vault_id) may require buyer
            // re-approval, in which case PayPal returns a redirect response instead of a
            // direct capture. Mirror the Authorize redirect handler so we surface an
            // AuthenticationPending redirect instead of hard-failing (parity with the
            // reference, where MIT flows through the Authorize response handler).
            PaypalAuthResponse::PaypalRedirectResponse(redirect_response) => {
                let status = get_order_status(
                    redirect_response.status.clone(),
                    redirect_response.intent.clone(),
                );
                let link = get_redirect_url(redirect_response.links.clone())?;
                let connector_meta = serde_json::json!(PaypalMeta {
                    authorize_id: None,
                    capture_id: None,
                    incremental_authorization_id: None,
                    psync_flow: redirect_response.intent.clone(),
                    next_action: None,
                    order_id: None
                });
                let purchase_units = redirect_response.purchase_units.first();
                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status,
                        ..item.router_data.resource_common_data
                    },
                    response: Ok(PaymentsResponseData::TransactionResponse {
                        resource_id: ResponseId::ConnectorTransactionId(
                            redirect_response.id.clone(),
                        ),
                        redirection_data: link
                            .map(|url| Box::new(RedirectForm::from((url, Method::Get)))),
                        mandate_reference: None,
                        connector_metadata: Some(connector_meta),
                        network_txn_id: None,
                        network_txn_link_id: None,
                        connector_response_reference_id: Some(
                            purchase_units
                                .map_or(redirect_response.id, |item| item.invoice_id.clone()),
                        ),
                        incremental_authorization_allowed: None,
                        status_code: item.http_code,
                        splits: None,
                        payment_account_reference: None,
                    }),
                    ..item.router_data
                })
            }
            // A card MIT can surface a 3DS challenge; mirror the Authorize 3DS handler so the
            // buyer can complete authentication instead of hard-failing. RepeatPaymentData has
            // no `complete_authorize_url`, so the merchant `router_return_url` is used as the
            // post-challenge return target.
            PaypalAuthResponse::PaypalThreeDsResponse(threeds_response) => {
                let connector_meta = serde_json::json!(PaypalMeta {
                    authorize_id: None,
                    capture_id: None,
                    incremental_authorization_id: None,
                    psync_flow: PaypalPaymentIntent::Authenticate,
                    next_action: None,
                    order_id: None
                });
                let status = get_order_status(
                    threeds_response.status.clone(),
                    PaypalPaymentIntent::Authenticate,
                );
                let link = get_redirect_url(threeds_response.links.clone())?;
                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status,
                        ..item.router_data.resource_common_data
                    },
                    response: Ok(PaymentsResponseData::TransactionResponse {
                        resource_id: ResponseId::ConnectorTransactionId(threeds_response.id),
                        redirection_data: Some(Box::new(paypal_threeds_link(
                            (link, item.router_data.request.router_return_url.clone()),
                            item.http_code,
                        )?)),
                        mandate_reference: None,
                        connector_metadata: Some(connector_meta),
                        network_txn_id: None,
                        network_txn_link_id: None,
                        connector_response_reference_id: None,
                        incremental_authorization_allowed: None,
                        status_code: item.http_code,
                        splits: None,
                        payment_account_reference: None,
                    }),
                    ..item.router_data
                })
            }
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Customer {
    id: String,
}

// Apple Pay (decrypted) for PayPal.
//
// Uses PayPal's dedicated `payment_source.apple_pay.decrypted_token` structure
// (https://developer.paypal.com/docs/api/orders/v2/#definition-apple_pay_decrypted_token_data)
// which carries the DPAN, expiry, cryptogram, and ECI indicator — preserving
// the 3DS liability shift and correct interchange treatment.
// Encrypted-only Apple Pay tokens are not supported: PayPal's `apple_pay_request` has no
// encrypted-token field (https://developer.paypal.com/api/orders/v2/definitions/apple_pay_request),
// so they are refused with NotSupported before any connector call.
// Shared by Authorize and the SetupMandate wallet sign-up.
fn build_paypal_apple_pay_request(
    apple_pay_data: &domain_types::payment_method_data::ApplePayWalletData,
    flow_data: &PaymentFlowData,
    amount_value: StringMajorUnit,
    currency: common_enums::Currency,
) -> Result<ApplePayRequest, Report<IntegrationError>> {
    let apple_pay_decrypted_data = apple_pay_data
        .payment_data
        .get_decrypted_apple_pay_payment_data_optional()
        .ok_or_else(|| {
            error_stack::report!(IntegrationError::NotSupported {
                message: "Apple Pay encrypted token is not supported by PayPal Orders v2 \
                          (only decrypted_token is accepted)"
                    .to_string(),
                connector: "Paypal",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Decrypt the Apple Pay token before calling (send apple_pay decrypted_data)"
                            .to_string(),
                    ),
                    doc_url: Some(
                        "https://developer.paypal.com/api/orders/v2/definitions/apple_pay_request"
                            .to_string(),
                    ),
                    additional_context: None,
                },
            })
        })?;

    // PayPal decrypted_token expiry format is YYYY-MM.
    let expiry = apple_pay_decrypted_data.get_expiry_date_as_yyyymm("-");

    let card_number = Secret::new(
        apple_pay_decrypted_data
            .application_primary_account_number
            .get_card_no(),
    );

    let cardholder_name = flow_data.get_optional_payment_billing_full_name();

    let cryptogram = apple_pay_decrypted_data
        .payment_data
        .online_payment_cryptogram
        .clone();
    let eci_indicator = apple_pay_decrypted_data.payment_data.eci_indicator.clone();

    Ok(ApplePayRequest {
        id: apple_pay_data.transaction_identifier.clone(),
        name: cardholder_name.clone(),
        decrypted_token: ApplePayDecryptedToken {
            tokenized_card: ApplePayTokenizedCard {
                number: card_number,
                expiry,
                name: cardholder_name,
            },
            // PayPal supports two payment_data_type values: "3DSECURE" (cryptogram + ECI,
            // standard outside China) and "EMV" (emv_data + pin, China only).
            // UCS exclusively receives pre-decrypted Apple Pay tokens over gRPC, which
            // always carry online_payment_cryptogram + eci_indicator — the 3DS Secure
            // path. The EMV/China path is not supported by UCS.
            payment_data_type: Some("3DSECURE".to_string()),
            payment_data: ApplePayPaymentDataRequest {
                cryptogram,
                eci_indicator,
            },
            transaction_amount: OrderAmount {
                currency_code: currency,
                value: amount_value,
            },
            // TODO(#1149): Hardcoded fallback — `deviceManufacturerIdentifier` from Apple's
            // decrypted token is not currently propagated through the UCS proto / domain_types.
            // This works in sandbox but will cause failures in production where PayPal validates
            // the field. Fix requires adding the field to `ApplePayDecryptedData` in
            // payment_methods.proto, domain_types, and the HS decryption path.
            // See: https://github.com/juspay/hyperswitch-prism/issues/1149
            device_manufacturer_id: "040010030273".to_string(),
        },
    })
}

/// Builds `payment_source.google_pay` from a merchant-decrypted Google Pay token for the
/// SetupMandate wallet sign-up. Same mapping as the Authorize decrypted arm
/// (https://developer.paypal.com/limited-release/google-pay/).
fn build_paypal_google_pay_decrypted_request(
    gpay_data: &domain_types::payment_method_data::GooglePayWalletData,
    decrypted_data: &domain_types::payment_method_data::GooglePayDecryptedData,
    flow_data: &PaymentFlowData,
    email: Option<Email>,
) -> Result<GooglePayRequest, Report<IntegrationError>> {
    let expiry = decrypted_data
        .get_expiry_date_as_yyyymm("-")
        .change_context(IntegrationError::InvalidWalletToken {
            wallet_name: "Google Pay".to_string(),
            context: IntegrationErrorContext {
                suggested_action: Some(
                    "Send card_exp_month / card_exp_year of the decrypted Google Pay token"
                        .to_string(),
                ),
                doc_url: Some(
                    "https://developer.paypal.com/limited-release/google-pay/".to_string(),
                ),
                additional_context: None,
            },
        })?;
    let authentication_method = if decrypted_data.cryptogram.is_some() {
        common_enums::GooglePayAuthMethod::Cryptogram
    } else {
        common_enums::GooglePayAuthMethod::PanOnly
    };
    let name = flow_data.get_optional_payment_billing_full_name();
    // ThreeDs is refused by refuse_three_ds_wallet_sign_up before this builder runs.
    let method = ThreeDsType::ScaWhenRequired;
    // PayPal rejects a Google Pay stored_credential CIT without decrypted_token.card.billing_address
    // (422 INVALID_REQUEST) and without card.brand (500); S45 recurring CIT sample carries both.
    let billing_address = get_address_info(flow_data.get_optional_payment_billing()).ok_or(
        IntegrationError::MissingRequiredField {
            field_name: "address.billing_address.country_alpha2_code",
            context: IntegrationErrorContext {
                suggested_action: Some(
                    "Send the payer billing address (country required) for a Google Pay mandate sign-up"
                        .to_string(),
                ),
                doc_url: Some(
                    "https://developer.paypal.com/limited-release/alternative-payment-methods/googlepayapi/recurring-payments/"
                        .to_string(),
                ),
                additional_context: None,
            },
        },
    )?;
    let card_number = decrypted_data
        .application_primary_account_number
        .get_card_no();
    let brand = google_pay_card_brand(&gpay_data.info.card_network)
        .or_else(|| PaypalCardBrand::resolve(None, utils::get_card_issuer(&card_number).ok()));
    Ok(GooglePayRequest {
        name: name.clone(),
        email_address: flow_data.get_optional_billing_email().or(email),
        // PayPal rejects a phone_number without country_code.
        phone_number: flow_data
            .get_optional_billing()
            .and_then(|billing| billing.phone.as_ref())
            .and_then(|phone| {
                Some(GooglePayPhoneNumber {
                    country_code: phone
                        .country_code
                        .as_deref()?
                        .trim_start_matches('+')
                        .to_owned(),
                    national_number: phone.number.clone()?,
                })
            }),
        assurance_details: gpay_data.info.assurance_details.as_ref().map(|details| {
            GooglePayAssuranceDetailsRequest {
                account_verified: details.account_verified,
                card_holder_authenticated: details.card_holder_authenticated,
            }
        }),
        attributes: GooglePayAttributes {
            verification: ThreeDsMethod { method },
        },
        decrypted_token: GooglePayDecryptedToken {
            message_id: common_utils::fp_utils::generate_uuid_v4(),
            message_expiration: GOOGLE_PAY_DECRYPTED_MESSAGE_EXPIRATION.to_string(),
            payment_method: GooglePayPaymentMethod::Card,
            authentication_method,
            cryptogram: decrypted_data.cryptogram.clone(),
            eci_indicator: decrypted_data.eci_indicator.clone(),
            card: GooglePayDecryptedCard {
                name,
                number: Secret::new(card_number),
                expiry,
                brand,
                billing_address: Some(billing_address),
            },
        },
    })
}

/// Google Pay `info.card_network` -> PayPal `card_brand`.
fn google_pay_card_brand(network: &str) -> Option<PaypalCardBrand> {
    match network.to_ascii_uppercase().as_str() {
        "VISA" | "ELECTRON" => Some(PaypalCardBrand::Visa),
        "MASTERCARD" => Some(PaypalCardBrand::Mastercard),
        "AMEX" => Some(PaypalCardBrand::Amex),
        "DISCOVER" => Some(PaypalCardBrand::Discover),
        "JCB" => Some(PaypalCardBrand::Jcb),
        "MAESTRO" => Some(PaypalCardBrand::Maestro),
        _ => None,
    }
}

fn get_address_info(
    payment_address: Option<&domain_types::payment_address::Address>,
) -> Option<Address> {
    let address = payment_address.and_then(|payment_address| payment_address.address.as_ref());
    match address {
        Some(address) => address.get_optional_country().map(|country| Address {
            country_code: country.to_owned(),
            address_line_1: address.line1.clone(),
            postal_code: address.zip.clone(),
            admin_area_2: address.city.clone(),
        }),
        None => None,
    }
}
fn get_payment_source<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    item: RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
    bank_redirection_data: &BankRedirectData,
) -> Result<PaymentSourceItem<T>, Report<IntegrationError>> {
    match bank_redirection_data {
        BankRedirectData::Eps { .. } => Ok(PaymentSourceItem::Eps(RedirectRequest {
            name: item.resource_common_data.get_billing_full_name()?,
            country_code: item.resource_common_data.get_billing_country()?,
            experience_context: ContextStruct {
                return_url: item.request.complete_authorize_url.clone(),
                cancel_url: item.request.complete_authorize_url.clone(),
                shipping_preference: if item
                    .resource_common_data
                    .get_optional_shipping_country()
                    .is_some()
                {
                    ShippingPreference::SetProvidedAddress
                } else {
                    ShippingPreference::GetFromFile
                },
                user_action: Some(UserAction::PayNow),
            },
        })),
        BankRedirectData::Giropay { .. } => Ok(PaymentSourceItem::Giropay(RedirectRequest {
            name: item.resource_common_data.get_billing_full_name()?,
            country_code: item.resource_common_data.get_billing_country()?,
            experience_context: ContextStruct {
                return_url: item.request.complete_authorize_url.clone(),
                cancel_url: item.request.complete_authorize_url.clone(),
                shipping_preference: if item
                    .resource_common_data
                    .get_optional_shipping_country()
                    .is_some()
                {
                    ShippingPreference::SetProvidedAddress
                } else {
                    ShippingPreference::GetFromFile
                },
                user_action: Some(UserAction::PayNow),
            },
        })),
        BankRedirectData::Ideal { .. } => Ok(PaymentSourceItem::IDeal(RedirectRequest {
            name: item.resource_common_data.get_billing_full_name()?,
            country_code: item.resource_common_data.get_billing_country()?,
            experience_context: ContextStruct {
                return_url: item.request.complete_authorize_url.clone(),
                cancel_url: item.request.complete_authorize_url.clone(),
                shipping_preference: if item
                    .resource_common_data
                    .get_optional_shipping_country()
                    .is_some()
                {
                    ShippingPreference::SetProvidedAddress
                } else {
                    ShippingPreference::GetFromFile
                },
                user_action: Some(UserAction::PayNow),
            },
        })),
        BankRedirectData::Sofort { .. } => Ok(PaymentSourceItem::Sofort(RedirectRequest {
            name: item.resource_common_data.get_billing_full_name()?,
            country_code: item.resource_common_data.get_billing_country()?,
            experience_context: ContextStruct {
                return_url: item.request.complete_authorize_url.clone(),
                cancel_url: item.request.complete_authorize_url.clone(),
                shipping_preference: if item
                    .resource_common_data
                    .get_optional_shipping_country()
                    .is_some()
                {
                    ShippingPreference::SetProvidedAddress
                } else {
                    ShippingPreference::GetFromFile
                },
                user_action: Some(UserAction::PayNow),
            },
        })),
        BankRedirectData::BancontactCard { .. }
        | BankRedirectData::BancontactIntent { .. }
        | BankRedirectData::BancontactQr { .. }
        | BankRedirectData::Blik { .. }
        | BankRedirectData::Przelewy24 { .. } => Err(IntegrationError::NotImplemented(
            utils::get_unimplemented_payment_method_error_message("Paypal"),
            Default::default(),
        )
        .into()),
        BankRedirectData::Bizum {}
        | BankRedirectData::Eft { .. }
        | BankRedirectData::Interac { .. }
        | BankRedirectData::OnlineBankingCzechRepublic { .. }
        | BankRedirectData::OnlineBankingFinland { .. }
        | BankRedirectData::OnlineBankingPoland { .. }
        | BankRedirectData::OnlineBankingSlovakia { .. }
        | BankRedirectData::OpenBankingUk { .. }
        | BankRedirectData::Trustly { .. }
        | BankRedirectData::OnlineBankingFpx { .. }
        | BankRedirectData::OnlineBankingThailand { .. }
        | BankRedirectData::LocalBankRedirect {}
        | BankRedirectData::OpenBanking { .. }
        | BankRedirectData::Netbanking { .. } => Err(IntegrationError::NotImplemented(
            utils::get_unimplemented_payment_method_error_message("Paypal"),
            Default::default(),
        ))?,
    }
}

fn get_payee(auth_type: &PaypalAuthType) -> Option<Payee> {
    auth_type
        .get_credentials()
        .ok()
        .and_then(|credentials| credentials.get_payer_id())
        .map(|payer_id| Payee {
            merchant_id: payer_id,
        })
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaypalRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PaypalPaymentsRequest<T>
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: PaypalRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let paypal_auth: PaypalAuthType =
            PaypalAuthType::try_from(&item.router_data.connector_config)?;
        let payee = get_payee(&paypal_auth);

        let amount = OrderRequestAmount::try_from(&item)?;

        let intent = if item.router_data.request.is_auto_capture() {
            PaypalPaymentIntent::Capture
        } else {
            PaypalPaymentIntent::Authorize
        };

        let connector_request_reference_id = item
            .router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        let shipping_address = ShippingAddress::from(&item);
        let item_details = vec![ItemDetails::try_from(&item)?];

        let purchase_units = vec![PurchaseUnitRequest {
            reference_id: Some(connector_request_reference_id.clone()),
            custom_id: item.router_data.request.merchant_order_id.clone(),
            invoice_id: Some(connector_request_reference_id),
            amount,
            payee,
            shipping: Some(shipping_address),
            items: item_details,
        }];

        match item.router_data.request.payment_method_data {
            PaymentMethodData::Card(ref ccard) => {
                let card = item.router_data.request.get_card()?;
                let expiry = Some(card.get_expiry_date_as_yyyymm("-"));

                let verification = match item.router_data.resource_common_data.auth_type {
                    common_enums::AuthenticationType::ThreeDs => Some(ThreeDsMethod {
                        method: ThreeDsType::ScaAlways,
                    }),
                    common_enums::AuthenticationType::NoThreeDs => None,
                };

                let payment_source = Some(PaymentSourceItem::Card(CardRequest::CardRequestStruct(
                    Box::new(CardRequestStruct {
                        billing_address: get_address_info(
                            item.router_data
                                .resource_common_data
                                .get_optional_payment_billing(),
                        ),
                        expiry,
                        name: item
                            .router_data
                            .resource_common_data
                            .get_optional_payment_billing_full_name(),
                        number: Some(ccard.card_number.clone()),
                        security_code: Some(ccard.card_cvc.clone()),
                        attributes: Some(CardRequestAttributes {
                            vault: match item.router_data.request.setup_future_usage {
                                Some(setup_future_usage) => match setup_future_usage {
                                    common_enums::FutureUsage::OffSession => Some(PaypalVault {
                                        store_in_vault: StoreInVault::OnSuccess,
                                        usage_type: UsageType::Merchant,
                                        // only required for paypal
                                        permit_multiple_payment_tokens: Some(false),
                                    }),

                                    common_enums::FutureUsage::OnSession => None,
                                },
                                None => None,
                            },
                            verification,
                            customer: item
                                .router_data
                                .resource_common_data
                                .customer_id
                                .clone()
                                .map(|customer_id| CustomerRequestData {
                                    merchant_customer_id: Some(customer_id),
                                }),
                        }),
                        network_token: None,
                        // A saved card charged with the customer present (Hyperswitch sends
                        // the vaulted card through Authorize): CUSTOMER / ONE_TIME / SUBSEQUENT
                        // ("use a previously saved card", PayPal SCA payment indicators). A card
                        // being saved now is not a repeat, and an off-session charge is merchant
                        // initiated, so neither may claim a CUSTOMER initiator. PayPal rejects
                        // previous_network_transaction_reference with CUSTOMER, so none is sent.
                        stored_credential: (item.router_data.request.is_stored_credential
                            == Some(true)
                            && item.router_data.request.off_session != Some(true)
                            && item.router_data.request.setup_future_usage
                                != Some(common_enums::FutureUsage::OffSession))
                        .then(PaypalCardStoredCredential::customer_initiated_repeat),
                    }),
                )));

                Ok(Self {
                    intent,
                    purchase_units,
                    payment_source,
                })
            }
            PaymentMethodData::Wallet(ref wallet_data) => match wallet_data {
                WalletData::PaypalRedirect(_) => {
                    let payment_source = Some(PaymentSourceItem::Paypal(
                        PaypalRedirectionRequest::PaypalRedirectionStruct(
                            PaypalRedirectionStruct {
                                experience_context: ContextStruct {
                                    return_url: item
                                        .router_data
                                        .request
                                        .complete_authorize_url
                                        .clone(),
                                    cancel_url: item
                                        .router_data
                                        .request
                                        .complete_authorize_url
                                        .clone(),
                                    shipping_preference: if item
                                        .router_data
                                        .resource_common_data
                                        .get_optional_shipping()
                                        .is_some()
                                    {
                                        ShippingPreference::SetProvidedAddress
                                    } else {
                                        ShippingPreference::GetFromFile
                                    },
                                    user_action: Some(UserAction::PayNow),
                                },
                                attributes: match item.router_data.request.setup_future_usage {
                                    Some(setup_future_usage) => match setup_future_usage {
                                        common_enums::FutureUsage::OffSession => Some(Attributes {
                                            vault: PaypalVault {
                                                store_in_vault: StoreInVault::OnSuccess,
                                                usage_type: UsageType::Merchant,
                                                permit_multiple_payment_tokens: Some(true),
                                            },
                                        }),
                                        common_enums::FutureUsage::OnSession => None,
                                    },
                                    None => None,
                                },
                            },
                        ),
                    ));

                    Ok(Self {
                        intent,
                        purchase_units,
                        payment_source,
                    })
                }
                WalletData::PaypalSdk(_) => {
                    let payment_source = Some(PaymentSourceItem::Paypal(
                        PaypalRedirectionRequest::PaypalRedirectionStruct(
                            PaypalRedirectionStruct {
                                experience_context: ContextStruct {
                                    return_url: None,
                                    cancel_url: None,
                                    shipping_preference: ShippingPreference::GetFromFile,
                                    user_action: Some(UserAction::PayNow),
                                },
                                attributes: match item.router_data.request.setup_future_usage {
                                    Some(setup_future_usage) => match setup_future_usage {
                                        common_enums::FutureUsage::OffSession => Some(Attributes {
                                            vault: PaypalVault {
                                                store_in_vault: StoreInVault::OnSuccess,
                                                usage_type: UsageType::Merchant,
                                                permit_multiple_payment_tokens: Some(true),
                                            },
                                        }),
                                        common_enums::FutureUsage::OnSession => None,
                                    },
                                    None => None,
                                },
                            },
                        ),
                    ));

                    Ok(Self {
                        intent,
                        purchase_units,
                        payment_source,
                    })
                }
                WalletData::GooglePay(gpay_data) => match &gpay_data.tokenization_data {
                    GpayTokenizationData::Decrypted(decrypted_data) => {
                        let expiry = decrypted_data
                            .get_expiry_date_as_yyyymm("-")
                            .change_context(IntegrationError::InvalidWalletToken {
                                wallet_name: "Google Pay".to_string(),
                                context: Default::default(),
                            })?;
                        let authentication_method = if decrypted_data.cryptogram.is_some() {
                            common_enums::GooglePayAuthMethod::Cryptogram
                        } else {
                            common_enums::GooglePayAuthMethod::PanOnly
                        };
                        let flow_data = &item.router_data.resource_common_data;
                        let name = flow_data.get_optional_payment_billing_full_name();
                        let method = match flow_data.auth_type {
                            common_enums::AuthenticationType::ThreeDs => ThreeDsType::ScaAlways,
                            common_enums::AuthenticationType::NoThreeDs => {
                                ThreeDsType::ScaWhenRequired
                            }
                        };
                        let payment_source = Some(PaymentSourceItem::GooglePay(GooglePayRequest {
                            name: name.clone(),
                            email_address: flow_data
                                .get_optional_billing_email()
                                .or_else(|| item.router_data.request.email.clone()),
                            // PayPal rejects a phone_number without country_code.
                            phone_number: flow_data
                                .get_optional_billing()
                                .and_then(|billing| billing.phone.as_ref())
                                .and_then(|phone| {
                                    Some(GooglePayPhoneNumber {
                                        country_code: phone
                                            .country_code
                                            .as_deref()?
                                            .trim_start_matches('+')
                                            .to_owned(),
                                        national_number: phone.number.clone()?,
                                    })
                                }),
                            assurance_details: gpay_data.info.assurance_details.as_ref().map(
                                |details| GooglePayAssuranceDetailsRequest {
                                    account_verified: details.account_verified,
                                    card_holder_authenticated: details.card_holder_authenticated,
                                },
                            ),
                            attributes: GooglePayAttributes {
                                verification: ThreeDsMethod { method },
                            },
                            decrypted_token: GooglePayDecryptedToken {
                                message_id: common_utils::fp_utils::generate_uuid_v4(),
                                // TODO(https://github.com/juspay/hyperswitch/issues/11684): forward the real value.
                                message_expiration: GOOGLE_PAY_DECRYPTED_MESSAGE_EXPIRATION
                                    .to_string(),
                                payment_method: GooglePayPaymentMethod::Card,
                                authentication_method,
                                cryptogram: decrypted_data.cryptogram.clone(),
                                eci_indicator: decrypted_data.eci_indicator.clone(),
                                card: GooglePayDecryptedCard {
                                    name,
                                    number: Secret::new(
                                        decrypted_data
                                            .application_primary_account_number
                                            .get_card_no(),
                                    ),
                                    expiry,
                                    brand: None,
                                    billing_address: None,
                                },
                            },
                        }));
                        Ok(Self {
                            intent,
                            purchase_units,
                            payment_source,
                        })
                    }
                    GpayTokenizationData::Encrypted(encrypted_data) => {
                        // PayPal returns 400 INVALID_PARAMETER_VALUE on an empty token; refuse
                        // before the call.
                        if encrypted_data.token.trim().is_empty() {
                            return Err(IntegrationError::MissingRequiredField {
                                field_name: "payment_method_data.wallet.google_pay.tokenization_data.token",
                                context: IntegrationErrorContext {
                                    suggested_action: Some(
                                        "Pass the Google Pay paymentMethodData.tokenizationData.token received from the Google Pay API".to_string(),
                                    ),
                                    doc_url: Some(
                                        "https://developer.paypal.com/docs/checkout/advanced/google-pay/".to_string(),
                                    ),
                                    additional_context: None,
                                },
                            }
                            .into());
                        }
                        // PayPal decrypts the Google Pay token server-side: `google_pay.token`
                        // is the base64 of the raw `credential.token` JSON string, not
                        // re-stringified (https://developer.paypal.com/docs/checkout/advanced/google-pay/).
                        let attributes = match item.router_data.resource_common_data.auth_type {
                            common_enums::AuthenticationType::ThreeDs => {
                                Some(GooglePayAttributes {
                                    verification: ThreeDsMethod {
                                        method: ThreeDsType::ScaAlways,
                                    },
                                })
                            }
                            common_enums::AuthenticationType::NoThreeDs => None,
                        };
                        let payment_source = Some(PaymentSourceItem::GooglePayEncrypted(
                            GooglePayEncryptedRequest {
                                token: Secret::new(
                                    BASE64_ENGINE.encode(encrypted_data.token.as_bytes()),
                                ),
                                attributes,
                            },
                        ));
                        Ok(Self {
                            intent,
                            purchase_units,
                            payment_source,
                        })
                    }
                },
                WalletData::ApplePay(apple_pay_data) => {
                    let amount_value = item
                        .connector
                        .amount_converter
                        .convert(&item.router_data.request.money)
                        .change_context(IntegrationError::AmountConversionFailed {
                            context: Default::default(),
                        })?;
                    let payment_source = Some(
                        build_paypal_apple_pay_request(
                            apple_pay_data,
                            &item.router_data.resource_common_data,
                            amount_value,
                            item.router_data.request.currency,
                        )
                        .map(PaymentSourceItem::ApplePay)?,
                    );
                    Ok(Self {
                        intent,
                        purchase_units,
                        payment_source,
                    })
                }
                WalletData::AliPayQr(_)
                | WalletData::AliPayRedirect(_)
                | WalletData::AliPayHkRedirect(_)
                | WalletData::AmazonPayRedirect(_)
                | WalletData::MomoRedirect(_)
                | WalletData::KakaoPayRedirect(_)
                | WalletData::GoPayRedirect(_)
                | WalletData::GcashRedirect(_)
                | WalletData::ApplePayRedirect(_)
                | WalletData::ApplePayThirdPartySdk(_)
                | WalletData::DanaRedirect {}
                | WalletData::GrabpayRedirect {}
                | WalletData::BluecodeRedirect {}
                | WalletData::GooglePayRedirect(_)
                | WalletData::GooglePayThirdPartySdk(_)
                | WalletData::MbWayRedirect(_)
                | WalletData::MobilePayRedirect(_)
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
                | WalletData::Paze(_)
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
                | WalletData::AliPayPlusRedirect {}
                | WalletData::BoostRedirect {}
                | WalletData::PayhereRedirect {}
                | WalletData::QwikcilverWalletDirect(_)
                | WalletData::Skrill(_)
                | WalletData::Neteller(_) => {
                    Err(error_stack::report!(IntegrationError::NotSupported {
                        message: utils::get_unimplemented_payment_method_error_message("Paypal"),
                        connector: "Paypal",
                        context: Default::default(),
                    }))?
                }
            },
            PaymentMethodData::BankRedirect(ref bank_redirection_data) => {
                let payment_source = Some(get_payment_source(
                    item.router_data.clone(),
                    bank_redirection_data,
                )?);

                let bank_redirect_intent = if item.router_data.request.is_auto_capture() {
                    PaypalPaymentIntent::Capture
                } else {
                    Err(IntegrationError::FlowNotSupported {
                        flow: "Manual capture method for Bank Redirect".to_string(),
                        connector: "Paypal".to_string(),
                        context: Default::default(),
                    })?
                };

                Ok(Self {
                    intent: bank_redirect_intent,
                    purchase_units,
                    payment_source,
                })
            }
            PaymentMethodData::CardRedirect(ref card_redirect_data) => {
                Self::try_from(card_redirect_data)
            }
            PaymentMethodData::PayLater(ref paylater_data) => Self::try_from(paylater_data),
            PaymentMethodData::BankDebit(ref bank_debit_data) => Self::try_from(bank_debit_data),
            PaymentMethodData::BankTransfer(ref bank_transfer_data) => {
                Self::try_from(bank_transfer_data.as_ref())
            }
            PaymentMethodData::Voucher(ref voucher_data) => Self::try_from(voucher_data),
            PaymentMethodData::GiftCard(ref giftcard_data) => {
                Self::try_from(giftcard_data.as_ref())
            }
            PaymentMethodData::MandatePayment
            | PaymentMethodData::Reward
            | PaymentMethodData::RealTimePayment(_)
            | PaymentMethodData::CardWithNoCvc(_)
            | PaymentMethodData::MobilePayment(_)
            | PaymentMethodData::Crypto(_)
            | PaymentMethodData::Upi(_)
            | PaymentMethodData::OpenBanking(_)
            | PaymentMethodData::PaymentMethodToken(_)
            | PaymentMethodData::NetworkToken(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_) => {
                Err(error_stack::report!(IntegrationError::NotSupported {
                    message: utils::get_unimplemented_payment_method_error_message("Paypal"),
                    connector: "Paypal",
                    context: Default::default(),
                }))
            }
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<&CardRedirectData> for PaypalPaymentsRequest<T>
{
    type Error = Report<IntegrationError>;
    fn try_from(value: &CardRedirectData) -> Result<Self, Self::Error> {
        match value {
            CardRedirectData::Knet {}
            | CardRedirectData::Benefit {}
            | CardRedirectData::MomoAtm {}
            | CardRedirectData::CardRedirect {}
            | CardRedirectData::Webpay {} => {
                Err(error_stack::report!(IntegrationError::NotSupported {
                    message: utils::get_unimplemented_payment_method_error_message("Paypal"),
                    connector: "Paypal",
                    context: Default::default(),
                }))
            }
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<&PayLaterData> for PaypalPaymentsRequest<T>
{
    type Error = Report<IntegrationError>;
    fn try_from(value: &PayLaterData) -> Result<Self, Self::Error> {
        match value {
            PayLaterData::KlarnaRedirect { .. }
            | PayLaterData::KlarnaSdk { .. }
            | PayLaterData::AffirmRedirect {}
            | PayLaterData::AfterpayClearpayRedirect { .. }
            | PayLaterData::PayBrightRedirect {}
            | PayLaterData::WalleyRedirect {}
            | PayLaterData::AlmaRedirect {}
            | PayLaterData::TamaraRedirect {}
            | PayLaterData::AtomeRedirect {} => {
                Err(error_stack::report!(IntegrationError::NotSupported {
                    message: utils::get_unimplemented_payment_method_error_message("Paypal"),
                    connector: "Paypal",
                    context: Default::default(),
                }))
            }
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<&BankDebitData> for PaypalPaymentsRequest<T>
{
    type Error = Report<IntegrationError>;
    fn try_from(value: &BankDebitData) -> Result<Self, Self::Error> {
        match value {
            BankDebitData::AchBankDebit { .. }
            | BankDebitData::SepaBankDebit { .. }
            | BankDebitData::EftBankDebit { .. }
            | BankDebitData::SepaGuaranteedBankDebit { .. }
            | BankDebitData::BecsBankDebit { .. }
            | BankDebitData::BacsBankDebit { .. } => {
                Err(error_stack::report!(IntegrationError::NotSupported {
                    message: utils::get_unimplemented_payment_method_error_message("Paypal"),
                    connector: "Paypal",
                    context: Default::default(),
                }))
            }
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<&BankTransferData> for PaypalPaymentsRequest<T>
{
    type Error = Report<IntegrationError>;
    fn try_from(value: &BankTransferData) -> Result<Self, Self::Error> {
        match value {
            BankTransferData::AchBankTransfer { .. }
            | BankTransferData::SepaBankTransfer { .. }
            | BankTransferData::BacsBankTransfer { .. }
            | BankTransferData::MultibancoBankTransfer { .. }
            | BankTransferData::PermataBankTransfer { .. }
            | BankTransferData::BcaBankTransfer { .. }
            | BankTransferData::BniVaBankTransfer { .. }
            | BankTransferData::BriVaBankTransfer { .. }
            | BankTransferData::CimbVaBankTransfer { .. }
            | BankTransferData::DanamonVaBankTransfer { .. }
            | BankTransferData::MandiriVaBankTransfer { .. }
            | BankTransferData::Pix { .. }
            | BankTransferData::Pse {}
            | BankTransferData::InstantBankTransfer {}
            | BankTransferData::InstantBankTransferFinland {}
            | BankTransferData::InstantBankTransferPoland {}
            | BankTransferData::IndonesianBankTransfer { .. }
            | BankTransferData::LocalBankTransfer { .. } => Err(IntegrationError::NotImplemented(
                utils::get_unimplemented_payment_method_error_message("Paypal"),
                Default::default(),
            )
            .into()),
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<&VoucherData> for PaypalPaymentsRequest<T>
{
    type Error = Report<IntegrationError>;
    fn try_from(value: &VoucherData) -> Result<Self, Self::Error> {
        match value {
            VoucherData::Boleto(_)
            | VoucherData::Efecty
            | VoucherData::PagoEfectivo
            | VoucherData::RedCompra
            | VoucherData::RedPagos
            | VoucherData::Alfamart(_)
            | VoucherData::Indomaret(_)
            | VoucherData::Oxxo
            | VoucherData::SevenEleven(_)
            | VoucherData::Lawson(_)
            | VoucherData::MiniStop(_)
            | VoucherData::FamilyMart(_)
            | VoucherData::Seicomart(_)
            | VoucherData::PayEasy(_) => Err(IntegrationError::NotImplemented(
                utils::get_unimplemented_payment_method_error_message("Paypal"),
                Default::default(),
            )
            .into()),
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<&GiftCardData> for PaypalPaymentsRequest<T>
{
    type Error = Report<IntegrationError>;
    fn try_from(value: &GiftCardData) -> Result<Self, Self::Error> {
        match value {
            GiftCardData::Givex(_) | GiftCardData::PaySafeCard {} => {
                Err(error_stack::report!(IntegrationError::NotSupported {
                    message: utils::get_unimplemented_payment_method_error_message("Paypal"),
                    connector: "Paypal",
                    context: Default::default(),
                }))
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PaypalAuthUpdateRequest {
    grant_type: String,
    client_id: Secret<String>,
    client_secret: Secret<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaypalRouterData<
            RouterDataV2<
                domain_types::connector_flow::ServerAuthenticationToken,
                MerchantAuthenticationFlowData,
                domain_types::connector_types::ServerAuthenticationTokenRequestData,
                ServerAuthenticationTokenResponseData,
            >,
            T,
        >,
    > for PaypalAuthUpdateRequest
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: PaypalRouterData<
            RouterDataV2<
                domain_types::connector_flow::ServerAuthenticationToken,
                MerchantAuthenticationFlowData,
                domain_types::connector_types::ServerAuthenticationTokenRequestData,
                ServerAuthenticationTokenResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = PaypalAuthType::try_from(&item.router_data.connector_config)?;
        let credentials = auth.get_credentials()?;
        Ok(Self {
            grant_type: item.router_data.request.grant_type,
            client_id: credentials.get_client_id(),
            client_secret: credentials.get_client_secret(),
        })
    }
}

#[derive(Default, Debug, Clone, Deserialize, PartialEq, Serialize)]
pub struct PaypalAuthUpdateResponse {
    pub access_token: Secret<String>,
    pub token_type: String,
    pub expires_in: i64,
}

impl<F, T> TryFrom<ResponseRouterData<PaypalAuthUpdateResponse, Self>>
    for RouterDataV2<F, MerchantAuthenticationFlowData, T, ServerAuthenticationTokenResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PaypalAuthUpdateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            response: Ok(ServerAuthenticationTokenResponseData {
                access_token: item.response.access_token,
                expires_in: Some(item.response.expires_in),
                token_type: None,
            }),
            ..item.router_data
        })
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PaypalIncrementalStatus {
    Created,
    Captured,
    Denied,
    PartiallyCaptured,
    Voided,
    Pending,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PaypalNetworkTransactionReference {
    id: Option<String>,
    date: Option<String>,
    network: Option<String>,
}

impl PaypalNetworkTransactionReference {
    /// PayPal returns a Mastercard reference as separate `id` and MMDD `date`; join them into
    /// the standard trace id so the NTI carries the date a later MIT needs.
    fn network_transaction_id(&self) -> Option<String> {
        let id = self.id.as_ref()?;
        Some(match (self.network.as_deref(), &self.date) {
            (Some("MASTERCARD"), Some(date)) if id.len() == MASTERCARD_BANKNET_REFERENCE_LEN => {
                format!("{id}{date}")
            }
            _ => id.clone(),
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PaypalIncrementalAuthStatusDetails {
    reason: Option<PaypalStatusPendingReason>,
}

#[derive(Debug, Deserialize, Serialize, strum::Display)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PaypalStatusPendingReason {
    PENDINGREVIEW,
    DECLINEDBYRISKFRAUDFILTERS,
}

impl From<PaypalIncrementalStatus> for common_enums::AuthorizationStatus {
    fn from(item: PaypalIncrementalStatus) -> Self {
        match item {
            PaypalIncrementalStatus::Created
            | PaypalIncrementalStatus::Captured
            | PaypalIncrementalStatus::PartiallyCaptured => Self::Success,
            PaypalIncrementalStatus::Pending => Self::Processing,
            PaypalIncrementalStatus::Denied | PaypalIncrementalStatus::Voided => Self::Failure,
        }
    }
}

impl From<PaypalIncrementalStatus> for common_enums::AttemptStatus {
    fn from(item: PaypalIncrementalStatus) -> Self {
        match item {
            PaypalIncrementalStatus::Created
            | PaypalIncrementalStatus::Captured
            | PaypalIncrementalStatus::PartiallyCaptured => Self::Authorized,
            PaypalIncrementalStatus::Pending => Self::Pending,
            PaypalIncrementalStatus::Denied | PaypalIncrementalStatus::Voided => Self::Failure,
        }
    }
}

#[derive(Debug)]
pub enum PaypalAuthType {
    TemporaryAuth,
    AuthWithDetails(PaypalConnectorCredentials),
}

#[derive(Debug)]
pub enum PaypalConnectorCredentials {
    StandardIntegration(StandardFlowCredentials),
    PartnerIntegration(PartnerFlowCredentials),
}

impl PaypalConnectorCredentials {
    pub fn get_client_id(&self) -> Secret<String> {
        match self {
            Self::StandardIntegration(item) => item.client_id.clone(),
            Self::PartnerIntegration(item) => item.client_id.clone(),
        }
    }

    pub fn get_client_secret(&self) -> Secret<String> {
        match self {
            Self::StandardIntegration(item) => item.client_secret.clone(),
            Self::PartnerIntegration(item) => item.client_secret.clone(),
        }
    }

    pub fn get_payer_id(&self) -> Option<Secret<String>> {
        match self {
            Self::StandardIntegration(_) => None,
            Self::PartnerIntegration(item) => Some(item.payer_id.clone()),
        }
    }

    pub fn generate_authorization_value(&self) -> String {
        let auth_id = format!(
            "{}:{}",
            self.get_client_id().expose(),
            self.get_client_secret().expose(),
        );
        format!("Basic {}", BASE64_ENGINE.encode(auth_id))
    }
}

#[derive(Debug)]
pub struct StandardFlowCredentials {
    pub(super) client_id: Secret<String>,
    pub(super) client_secret: Secret<String>,
}

#[derive(Debug)]
pub struct PartnerFlowCredentials {
    pub(super) client_id: Secret<String>,
    pub(super) client_secret: Secret<String>,
    pub(super) payer_id: Secret<String>,
}

impl PaypalAuthType {
    pub fn get_credentials(&self) -> CustomResult<&PaypalConnectorCredentials, IntegrationError> {
        match self {
            Self::TemporaryAuth => Err(IntegrationError::InvalidConnectorConfig {
                config: "TemporaryAuth found in connector_account_details",
                context: Default::default(),
            }
            .into()),
            Self::AuthWithDetails(credentials) => Ok(credentials),
        }
    }
}

impl TryFrom<&ConnectorSpecificConfig> for PaypalAuthType {
    type Error = Report<IntegrationError>;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Paypal {
                client_id,
                client_secret,
                payer_id,
                ..
            } => match payer_id {
                None => Ok(Self::AuthWithDetails(
                    PaypalConnectorCredentials::StandardIntegration(StandardFlowCredentials {
                        client_id: client_id.to_owned(),
                        client_secret: client_secret.to_owned(),
                    }),
                )),
                Some(payer_id) => Ok(Self::AuthWithDetails(
                    PaypalConnectorCredentials::PartnerIntegration(PartnerFlowCredentials {
                        client_id: client_id.to_owned(),
                        client_secret: client_secret.to_owned(),
                        payer_id: payer_id.to_owned(),
                    }),
                )),
            },
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            })?,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PaypalOrderStatus {
    Pending,
    Completed,
    Voided,
    Created,
    Saved,
    PayerActionRequired,
    Approved,
}

pub(crate) fn get_order_status(
    item: PaypalOrderStatus,
    intent: PaypalPaymentIntent,
) -> common_enums::AttemptStatus {
    match item {
        PaypalOrderStatus::Completed => {
            if intent == PaypalPaymentIntent::Authorize {
                common_enums::AttemptStatus::Authorized
            } else {
                common_enums::AttemptStatus::Charged
            }
        }
        PaypalOrderStatus::Voided => common_enums::AttemptStatus::Voided,
        PaypalOrderStatus::Created | PaypalOrderStatus::Saved | PaypalOrderStatus::Pending => {
            common_enums::AttemptStatus::Pending
        }
        PaypalOrderStatus::Approved => common_enums::AttemptStatus::AuthenticationSuccessful,
        PaypalOrderStatus::PayerActionRequired => {
            common_enums::AttemptStatus::AuthenticationPending
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaymentsCollectionItem {
    amount: OrderAmount,
    expiration_time: Option<String>,
    id: String,
    final_capture: Option<bool>,
    status: PaypalPaymentStatus,
    processor_response: Option<ProcessorResponse>,
    network_transaction_reference: Option<PaypalNetworkTransactionReference>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessorResponse {
    avs_code: Option<String>,
    cvv_code: Option<String>,
    response_code: Option<String>,
}

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub struct PaymentsCollection {
    authorizations: Option<Vec<PaymentsCollectionItem>>,
    captures: Option<Vec<PaymentsCollectionItem>>,
}

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub struct PurchaseUnitItem {
    pub reference_id: Option<String>,
    pub invoice_id: Option<String>,
    pub payments: PaymentsCollection,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaypalThreeDsResponse {
    id: String,
    status: PaypalOrderStatus,
    links: Vec<PaypalLinks>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PaypalPostAuthenticateResponse {
    PaypalLiabilityResponse(PaypalLiabilityResponse),
    PaypalNonLiabilityResponse(PaypalNonLiabilityResponse),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaypalLiabilityResponse {
    pub payment_source: PostAuthenticatePaymentSource<CardParams>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaypalNonLiabilityResponse {
    payment_source: PostAuthenticatePaymentSource<CardsData>,
}

/// PayPal nests the 3DS result under `payment_source.card` for cards and under
/// `payment_source.google_pay.card` for decrypted Google Pay.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PostAuthenticatePaymentSource<T> {
    Card(T),
    GooglePay { google_pay: T },
}

impl<T> PostAuthenticatePaymentSource<T> {
    fn source(&self) -> &T {
        match self {
            Self::Card(source) | Self::GooglePay { google_pay: source } => source,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CardParams {
    pub card: AuthResult,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthResult {
    pub authentication_result: PaypalThreeDsParams,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaypalThreeDsParams {
    pub liability_shift: LiabilityShift,
    pub three_d_secure: ThreeDsCheck,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThreeDsCheck {
    pub enrollment_status: Option<EnrollmentStatus>,
    pub authentication_status: Option<AuthenticationStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum LiabilityShift {
    Possible,
    No,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum EnrollmentStatus {
    Null,
    #[serde(rename = "Y")]
    Ready,
    #[serde(rename = "N")]
    NotReady,
    #[serde(rename = "U")]
    Unavailable,
    #[serde(rename = "B")]
    Bypassed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum AuthenticationStatus {
    Null,
    #[serde(rename = "Y")]
    Success,
    #[serde(rename = "N")]
    Failed,
    #[serde(rename = "R")]
    Rejected,
    #[serde(rename = "A")]
    Attempted,
    #[serde(rename = "U")]
    Unable,
    #[serde(rename = "C")]
    ChallengeRequired,
    #[serde(rename = "I")]
    InfoOnly,
    #[serde(rename = "D")]
    Decoupled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaypalOrdersResponse {
    id: String,
    intent: PaypalPaymentIntent,
    // PayPal can omit the top-level order `status` in some Orders v2 responses (observed in PSync
    // for an order whose only capture was `DECLINED`). This field is kept optional so the response
    // still deserializes when it is absent. The attempt status is not derived from this field
    // anyway: for orders it is taken from the capture/authorization status inside `purchase_units`
    // (see `TryFrom<ResponseRouterData<PaypalOrdersResponse, ..>>`).
    status: Option<PaypalOrderStatus>,
    purchase_units: Vec<PurchaseUnitItem>,
    payment_source: Option<PaymentSourceItemResponse>,
    payer: Option<Payer>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Payer {
    payer_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaypalLinks {
    href: Option<Url>,
    rel: String,
}

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub struct RedirectPurchaseUnitItem {
    pub invoice_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaypalRedirectResponse {
    id: String,
    intent: PaypalPaymentIntent,
    status: PaypalOrderStatus,
    purchase_units: Vec<RedirectPurchaseUnitItem>,
    links: Vec<PaypalLinks>,
    payment_source: Option<PaymentSourceItemResponse>,
    payer: Option<Payer>,
}

// Note: Don't change order of deserialization of variant, priority is in descending order
#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum PaypalAuthResponse {
    PaypalOrdersResponse(PaypalOrdersResponse),
    PaypalRedirectResponse(PaypalRedirectResponse),
    PaypalThreeDsResponse(PaypalThreeDsResponse),
}

// Note: Don't change order of deserialization of variant, priority is in descending order
#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum PaypalSyncResponse {
    PaypalOrdersSyncResponse(PaypalOrdersResponse),
    PaypalThreeDsSyncResponse(PaypalThreeDsSyncResponse),
    PaypalRedirectSyncResponse(PaypalRedirectResponse),
    PaypalPaymentsSyncResponse(PaypalPaymentsSyncResponse),
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NextActionCall {
    CompleteAuthorize,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PaypalPaymentsSyncResponse {
    id: String,
    status: PaypalPaymentStatus,
    amount: OrderAmount,
    invoice_id: Option<String>,
    supplementary_data: PaypalSupplementaryData,
    payer: Option<Payer>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaypalThreeDsSyncResponse {
    id: String,
    status: PaypalOrderStatus,
    // provided to separated response of card's 3DS from other
    payment_source: CardsData,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CardsData {
    card: CardDetails,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CardDetails {
    last_digits: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PaypalMeta {
    pub authorize_id: Option<String>,
    pub capture_id: Option<String>,
    pub incremental_authorization_id: Option<String>,
    pub psync_flow: PaypalPaymentIntent,
    pub next_action: Option<NextActionCall>,
    pub order_id: Option<String>,
}

fn get_id_based_on_intent(
    intent: &PaypalPaymentIntent,
    purchase_unit: &PurchaseUnitItem,
    http_status: u16,
) -> Result<String, Report<ConnectorError>> {
    let id = || -> Option<String> {
        match intent {
            PaypalPaymentIntent::Capture => Some(
                purchase_unit
                    .payments
                    .captures
                    .clone()?
                    .into_iter()
                    .next()?
                    .id,
            ),
            PaypalPaymentIntent::Authorize => Some(
                purchase_unit
                    .payments
                    .authorizations
                    .clone()?
                    .into_iter()
                    .next()?
                    .id,
            ),
            PaypalPaymentIntent::Authenticate => None,
        }
    }();
    id.ok_or_else(|| {
        Report::new(ConnectorError::response_handling_failed_with_context(
            http_status,
            Some("missing capture or authorization id for PayPal order intent".to_string()),
        ))
    })
}

fn extract_incremental_authorization_id(response: &PaypalOrdersResponse) -> Option<String> {
    for unit in &response.purchase_units {
        if let Some(authorizations) = &unit.payments.authorizations {
            if let Some(first_auth) = authorizations.first() {
                return Some(first_auth.id.clone());
            }
        }
    }
    None
}

impl<F, Req> TryFrom<ResponseRouterData<PaypalOrdersResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, Req, PaymentsResponseData>
where
    Req: GetRequestIncrementalAuthorization,
{
    type Error = Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<PaypalOrdersResponse, Self>) -> Result<Self, Self::Error> {
        let purchase_units = item.response.purchase_units.first().ok_or_else(|| {
            Report::new(ConnectorError::response_handling_failed_with_context(
                item.http_code,
                Some("missing purchase_units in PayPal order response".to_string()),
            ))
        })?;

        let id = get_id_based_on_intent(&item.response.intent, purchase_units, item.http_code)?;
        let (connector_meta, order_id) = match item.response.intent.clone() {
            PaypalPaymentIntent::Capture => (
                serde_json::json!(PaypalMeta {
                    authorize_id: None,
                    capture_id: Some(id),
                    incremental_authorization_id: None,
                    psync_flow: item.response.intent.clone(),
                    next_action: None,
                    order_id: None
                }),
                ResponseId::ConnectorTransactionId(item.response.id.clone()),
            ),

            PaypalPaymentIntent::Authorize => (
                serde_json::json!(PaypalMeta {
                    authorize_id: Some(id),
                    capture_id: None,
                    incremental_authorization_id: extract_incremental_authorization_id(
                        &item.response
                    ),
                    psync_flow: item.response.intent.clone(),
                    next_action: None,
                    order_id: None
                }),
                ResponseId::ConnectorTransactionId(item.response.id.clone()),
            ),

            PaypalPaymentIntent::Authenticate => Err(
                crate::utils::response_handling_fail_for_connector(item.http_code, "paypal"),
            )?,
        };
        //payment collection will always have only one element as we only make one transaction per order.
        let payment_collection = &item
            .response
            .purchase_units
            .first()
            .ok_or(crate::utils::response_handling_fail_for_connector(
                item.http_code,
                "paypal",
            ))?
            .payments;
        //payment collection item will either have "authorizations" field or "capture" field, not both at a time.
        let payment_collection_item = match (
            &payment_collection.authorizations,
            &payment_collection.captures,
        ) {
            (Some(authorizations), None) => authorizations.first(),
            (None, Some(captures)) => captures.first(),
            (Some(_), Some(captures)) => captures.first(),
            _ => None,
        }
        .ok_or(crate::utils::response_handling_fail_for_connector(
            item.http_code,
            "paypal",
        ))?;
        // Derive the attempt status from the capture/authorization status rather than the
        // top-level order `status`, which PayPal may omit (e.g. a declined capture). For example a
        // `DECLINED` capture maps to `AttemptStatus::Failure` and is handled by the branch below.
        let status = payment_collection_item.status.clone();
        let status = common_enums::AttemptStatus::from(status);
        let network_txn_id = payment_collection_item
            .network_transaction_reference
            .as_ref()
            .and_then(PaypalNetworkTransactionReference::network_transaction_id);

        match utils::is_payment_failure(status) {
            true => {
                let error_code = payment_collection_item
                    .processor_response
                    .as_ref()
                    .and_then(|response| response.response_code.clone());

                let error_message = error_code
                    .as_deref()
                    .and_then(get_paypal_error_message)
                    .map(|message| message.to_string());

                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status,
                        ..item.router_data.resource_common_data
                    },
                    response: Err(domain_types::router_data::ErrorResponse {
                        code: error_code.unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                        message: error_message
                            .clone()
                            .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                        reason: error_message,
                        status_code: item.http_code,
                        attempt_status: None,
                        connector_transaction_id: Some(item.response.id.clone()),
                        network_decline_code: None,
                        network_advice_code: None,
                        network_error_message: None,
                        typed_connector_response: None,
                        raw_connector_response: None,
                        raw_connector_request: None,
                        typed_connector_request: None,
                    }),
                    ..item.router_data
                })
            }
            false => Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    sender_payment_instrument_id: item
                        .response
                        .payer
                        .as_ref()
                        .and_then(|payer| payer.payer_id.clone()),
                    ..item.router_data.resource_common_data
                },
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: order_id,
                    redirection_data: None,
                    mandate_reference: Some(Box::new(MandateReference {
                        connector_mandate_id: match item.response.payment_source.clone() {
                            Some(paypal_source) => match paypal_source {
                                PaymentSourceItemResponse::Paypal(paypal_source) => {
                                    paypal_source.attributes.and_then(|attr| attr.vault.id)
                                }
                                PaymentSourceItemResponse::Card(card) => {
                                    card.attributes.and_then(|attr| attr.vault.id)
                                }
                                PaymentSourceItemResponse::Eps(_)
                                | PaymentSourceItemResponse::Ideal(_)
                                | PaymentSourceItemResponse::GooglePay(_)
                                | PaymentSourceItemResponse::ApplePay(_) => None,
                            },
                            None => None,
                        },
                        payment_method_id: None,
                        // Surface the PayPal vault customer id (returning-customer flow),
                        // mirroring the reference. Only PayPal sources carry a vault customer;
                        // card/eps/ideal/wallet sources have none here.
                        connector_mandate_request_reference_id: match item
                            .response
                            .payment_source
                            .clone()
                        {
                            Some(PaymentSourceItemResponse::Paypal(paypal_source)) => paypal_source
                                .attributes
                                .and_then(|attr| attr.vault.customer.map(|cus| cus.id)),
                            Some(PaymentSourceItemResponse::Card(_))
                            | Some(PaymentSourceItemResponse::Eps(_))
                            | Some(PaymentSourceItemResponse::Ideal(_))
                            | Some(PaymentSourceItemResponse::GooglePay(_))
                            | Some(PaymentSourceItemResponse::ApplePay(_))
                            | None => None,
                        },
                        mandate_metadata: None,
                    })),
                    status_code: item.http_code,
                    connector_metadata: Some(connector_meta),
                    network_txn_id,
                    network_txn_link_id: None,
                    connector_response_reference_id: purchase_units
                        .invoice_id
                        .clone()
                        .or(Some(item.response.id)),
                    incremental_authorization_allowed: item
                        .router_data
                        .request
                        .get_request_incremental_authorization(),
                    splits: None,
                    payment_account_reference: None,
                }),
                ..item.router_data
            }),
        }
    }
}

fn get_redirect_url(link_vec: Vec<PaypalLinks>) -> Result<Option<Url>, Report<ConnectorError>> {
    let mut link: Option<Url> = None;
    for item2 in link_vec.iter() {
        if item2.rel == "payer-action" {
            link.clone_from(&item2.href)
        }
    }
    Ok(link)
}

impl TryFrom<ResponseRouterData<PaypalSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<PaypalSyncResponse, Self>) -> Result<Self, Self::Error> {
        match item.response {
            PaypalSyncResponse::PaypalOrdersSyncResponse(response) => {
                Self::try_from(ResponseRouterData {
                    response,
                    router_data: item.router_data,
                    http_code: item.http_code,
                })
            }
            PaypalSyncResponse::PaypalRedirectSyncResponse(response) => {
                Self::try_from(ResponseRouterData {
                    response,
                    router_data: item.router_data,
                    http_code: item.http_code,
                })
            }
            PaypalSyncResponse::PaypalPaymentsSyncResponse(response) => {
                Self::try_from(ResponseRouterData {
                    response,
                    router_data: item.router_data,
                    http_code: item.http_code,
                })
            }
            PaypalSyncResponse::PaypalThreeDsSyncResponse(response) => {
                Self::try_from(ResponseRouterData {
                    response,
                    router_data: item.router_data,
                    http_code: item.http_code,
                })
            }
        }
    }
}

impl TryFrom<ResponseRouterData<PaypalRedirectResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PaypalRedirectResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let payment_experience = item.router_data.request.payment_experience;
        let status = get_order_status(item.response.clone().status, item.response.intent.clone());
        let link = get_redirect_url(item.response.links.clone())?;

        // For Paypal SDK flow, we need to trigger SDK client and then complete authorize
        let next_action =
            if let Some(common_enums::PaymentExperience::InvokeSdkClient) = payment_experience {
                Some(NextActionCall::CompleteAuthorize)
            } else {
                None
            };
        let connector_meta = serde_json::json!(PaypalMeta {
            authorize_id: None,
            capture_id: None,
            incremental_authorization_id: None,
            psync_flow: item.response.intent,
            next_action,
            order_id: None
        });
        let purchase_units = item.response.purchase_units.first();
        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                sender_payment_instrument_id: item
                    .response
                    .payer
                    .as_ref()
                    .and_then(|payer| payer.payer_id.clone()),
                ..item.router_data.resource_common_data
            },
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(item.response.id.clone()),
                redirection_data: Some(Box::new(RedirectForm::from((
                    link.ok_or(crate::utils::response_handling_fail_for_connector(
                        item.http_code,
                        "paypal",
                    ))?,
                    Method::Get,
                )))),
                mandate_reference: None,
                connector_metadata: Some(connector_meta),
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(
                    purchase_units.map_or(item.response.id, |item| item.invoice_id.clone()),
                ),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            ..item.router_data
        })
    }
}

impl<F, T> TryFrom<ResponseRouterData<PaypalThreeDsSyncResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, T, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PaypalThreeDsSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            // status is hardcoded because this try_from will only be reached in card 3ds before the completion of complete authorize flow.
            // also force sync won't be hit in terminal status thus leaving us with only one status to get here.
            resource_common_data: PaymentFlowData {
                status: common_enums::AttemptStatus::AuthenticationPending,
                ..item.router_data.resource_common_data
            },
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(item.response.id),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: None,
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            ..item.router_data
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<PaypalAuthResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<PaypalAuthResponse, Self>) -> Result<Self, Self::Error> {
        match item.response {
            PaypalAuthResponse::PaypalOrdersResponse(orders_response) => {
                Self::try_from(ResponseRouterData {
                    response: orders_response,
                    router_data: item.router_data,
                    http_code: item.http_code,
                })
            }
            PaypalAuthResponse::PaypalRedirectResponse(redirect_response) => {
                Self::try_from(ResponseRouterData {
                    response: redirect_response,
                    router_data: item.router_data,
                    http_code: item.http_code,
                })
            }
            PaypalAuthResponse::PaypalThreeDsResponse(threeds_response) => {
                Self::try_from(ResponseRouterData {
                    response: threeds_response,
                    router_data: item.router_data,
                    http_code: item.http_code,
                })
            }
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<PaypalThreeDsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PaypalThreeDsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let connector_meta = serde_json::json!(PaypalMeta {
            authorize_id: None,
            capture_id: None,
            incremental_authorization_id: None,
            psync_flow: PaypalPaymentIntent::Authenticate, // when there is no capture or auth id present
            next_action: None,
            order_id: None
        });

        let status = get_order_status(
            item.response.clone().status,
            PaypalPaymentIntent::Authenticate,
        );
        let link = get_redirect_url(item.response.links.clone())?;

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(item.response.id),
                redirection_data: Some(Box::new(paypal_threeds_link(
                    (
                        link,
                        item.router_data.request.complete_authorize_url.clone(),
                    ),
                    item.http_code,
                )?)),
                mandate_reference: None,
                connector_metadata: Some(connector_meta),
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: None,
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            ..item.router_data
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<PaypalRedirectResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PaypalRedirectResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let status = get_order_status(item.response.clone().status, item.response.intent.clone());
        let link = get_redirect_url(item.response.links.clone())?;

        let connector_meta = serde_json::json!(PaypalMeta {
            authorize_id: None,
            capture_id: None,
            incremental_authorization_id: None,
            psync_flow: item.response.intent,
            next_action: None,
            order_id: None
        });
        let purchase_units = item.response.purchase_units.first();
        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                sender_payment_instrument_id: item
                    .response
                    .payer
                    .as_ref()
                    .and_then(|payer| payer.payer_id.clone()),
                ..item.router_data.resource_common_data
            },
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(item.response.id.clone()),
                redirection_data: link.map(|url| Box::new(RedirectForm::from((url, Method::Get)))),
                mandate_reference: None,
                connector_metadata: Some(connector_meta),
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(
                    purchase_units.map_or(item.response.id, |item| item.invoice_id.clone()),
                ),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            ..item.router_data
        })
    }
}

fn paypal_threeds_link(
    (redirect_url, complete_auth_url): (Option<Url>, Option<String>),
    http_status: u16,
) -> Result<RedirectForm, Report<ConnectorError>> {
    let mut redirect_url = redirect_url.ok_or_else(|| {
        Report::new(ConnectorError::response_handling_failed_with_context(
            http_status,
            Some("missing redirect URL for PayPal 3DS".to_string()),
        ))
    })?;
    let complete_auth_url = complete_auth_url.ok_or_else(|| {
        Report::new(ConnectorError::response_handling_failed_with_context(
            http_status,
            Some("complete_authorize_url missing for PayPal 3DS".to_string()),
        ))
    })?;
    let mut form_fields = std::collections::HashMap::from_iter(
        redirect_url
            .query_pairs()
            .map(|(key, value)| (key.to_string(), value.to_string())),
    );

    // paypal requires return url to be passed as a field along with payer_action_url
    form_fields.insert(String::from("redirect_uri"), complete_auth_url);

    // Do not include query params in the endpoint
    redirect_url.set_query(None);

    Ok(RedirectForm::Form {
        endpoint: redirect_url.to_string(),
        method: Method::Get,
        form_fields,
    })
}

impl<F, T> TryFrom<ResponseRouterData<PaypalPaymentsSyncResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, T, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PaypalPaymentsSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            resource_common_data: PaymentFlowData {
                status: common_enums::AttemptStatus::from(item.response.status),
                sender_payment_instrument_id: item
                    .response
                    .payer
                    .as_ref()
                    .and_then(|payer| payer.payer_id.clone()),
                ..item.router_data.resource_common_data
            },
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(
                    item.response
                        .supplementary_data
                        .related_ids
                        .order_id
                        .clone(),
                ),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: item
                    .response
                    .invoice_id
                    .clone()
                    .or(Some(item.response.supplementary_data.related_ids.order_id)),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            ..item.router_data
        })
    }
}

#[derive(Debug, Serialize)]
pub struct PaypalPaymentsCaptureRequest {
    amount: OrderAmount,
    final_capture: bool,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaypalRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for PaypalPaymentsCaptureRequest
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: PaypalRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let value = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.capture_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;
        let amount = OrderAmount {
            currency_code: item.router_data.request.currency,
            value,
        };
        Ok(Self {
            amount,
            // Non-final when Hyperswitch is doing multiple partial captures, so PayPal keeps
            // the remaining authorization open for the next one.
            final_capture: item.router_data.request.multiple_capture_data.is_none(),
        })
    }
}

/// Body of `POST v2/payments/authorizations/{id}/reauthorize`. PayPal only allows it after the
/// 3-day honor period (day 4 to 29), capped at 115% of the original (US: at most +$75).
#[derive(Debug, Serialize)]
pub struct PaypalIncrementalAuthRequest {
    amount: OrderAmount,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaypalRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PaypalIncrementalAuthRequest
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: PaypalRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        // `money` is the new authorized total, which is what PayPal's reauthorize takes.
        let value = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;
        Ok(Self {
            amount: OrderAmount {
                currency_code: item.router_data.request.money.currency(),
                value,
            },
        })
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PaypalIncrementalAuthResponse {
    id: String,
    status: PaypalIncrementalStatus,
}

impl TryFrom<ResponseRouterData<PaypalIncrementalAuthResponse, Self>>
    for RouterDataV2<
        IncrementalAuthorization,
        PaymentFlowData,
        PaymentsIncrementalAuthorizationData,
        PaymentsResponseData,
    >
{
    type Error = Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PaypalIncrementalAuthResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            response: Ok(PaymentsResponseData::IncrementalAuthorizationResponse {
                status: item.response.status.into(),
                // Reauthorize returns a new authorization id; capture accepts either id.
                connector_authorization_id: Some(item.response.id),
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PaypalPaymentStatus {
    Created,
    Captured,
    Completed,
    Declined,
    Voided,
    Failed,
    Pending,
    Denied,
    Expired,
    PartiallyCaptured,
    Refunded,
    PartiallyRefunded,
    /// Any capture/authorization status PayPal adds later; kept non-terminal so the
    /// response still parses and a later sync can settle it.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PaypalCaptureResponse {
    id: String,
    status: PaypalPaymentStatus,
    amount: Option<OrderAmount>,
    invoice_id: Option<String>,
    final_capture: bool,
    payment_source: Option<PaymentSourceItemResponse>,
}

impl From<PaypalPaymentStatus> for common_enums::AttemptStatus {
    fn from(item: PaypalPaymentStatus) -> Self {
        match item {
            PaypalPaymentStatus::Created => Self::Authorized,
            // https://developer.paypal.com/docs/api/payments/v2/#captures_get (capture status)
            PaypalPaymentStatus::Completed
            | PaypalPaymentStatus::Captured
            | PaypalPaymentStatus::Refunded
            | PaypalPaymentStatus::PartiallyRefunded => Self::Charged,
            PaypalPaymentStatus::Declined => Self::Failure,
            PaypalPaymentStatus::Failed => Self::CaptureFailed,
            PaypalPaymentStatus::Pending => Self::Pending,
            PaypalPaymentStatus::Denied | PaypalPaymentStatus::Expired => Self::Failure,
            PaypalPaymentStatus::PartiallyCaptured => Self::PartialCharged,
            PaypalPaymentStatus::Voided => Self::Voided,
            PaypalPaymentStatus::Unknown => Self::Pending,
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<PaypalCaptureResponse, PaypalRouterData<Self, T>>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PaypalCaptureResponse, PaypalRouterData<Self, T>>,
    ) -> Result<Self, Self::Error> {
        let item = ResponseRouterData {
            response: item.response,
            router_data: item.router_data.router_data,
            http_code: item.http_code,
        };
        let status = common_enums::AttemptStatus::from(item.response.status);
        let amount_captured = match status {
            common_enums::AttemptStatus::Pending
            | common_enums::AttemptStatus::Authorized
            | common_enums::AttemptStatus::Failure
            | common_enums::AttemptStatus::RouterDeclined
            | common_enums::AttemptStatus::AuthenticationFailed
            | common_enums::AttemptStatus::CaptureFailed
            | common_enums::AttemptStatus::Started
            | common_enums::AttemptStatus::AuthenticationPending
            | common_enums::AttemptStatus::AuthenticationSuccessful
            | common_enums::AttemptStatus::AuthorizationFailed
            | common_enums::AttemptStatus::Authorizing
            | common_enums::AttemptStatus::VoidInitiated
            | common_enums::AttemptStatus::CodInitiated
            | common_enums::AttemptStatus::CaptureInitiated
            | common_enums::AttemptStatus::VoidFailed
            | common_enums::AttemptStatus::AutoRefunded
            | common_enums::AttemptStatus::Unresolved
            | common_enums::AttemptStatus::Unspecified
            | common_enums::AttemptStatus::PaymentMethodAwaited
            | common_enums::AttemptStatus::ConfirmationAwaited
            | common_enums::AttemptStatus::DeviceDataCollectionPending
            | common_enums::AttemptStatus::Voided
            | common_enums::AttemptStatus::VoidedPostCapture
            | common_enums::AttemptStatus::VoidPostCaptureInitiated
            | common_enums::AttemptStatus::Expired
            | common_enums::AttemptStatus::Unknown
            | common_enums::AttemptStatus::PartiallyAuthorized => Some(
                utils::convert_back_amount_to_money(
                    &common_utils::types::MinorUnitForConnector,
                    MinorUnit::zero(),
                    item.router_data.request.currency,
                )
                .map_err(|_| {
                    crate::utils::response_deserialization_fail(
                        item.http_code,
                        "paypal: failed to convert captured amount",
                    )
                })?,
            ),
            common_enums::AttemptStatus::Charged
            | common_enums::AttemptStatus::PartialCharged
            | common_enums::AttemptStatus::PartialChargedAndChargeable
            | common_enums::AttemptStatus::IntegrityFailure => {
                Some(item.router_data.request.capture_money.clone())
            }
        };
        let connector_payment_id: PaypalMeta = match to_connector_meta(
            item.router_data
                .request
                .connector_feature_data
                .clone()
                .map(|m| m.expose()),
        ) {
            Ok(v) => v,
            Err(_) => {
                return Err(Report::new(
                    ConnectorError::response_handling_failed_with_context(
                        item.http_code,
                        Some(
                            "invalid or missing connector_meta_data on capture response"
                                .to_string(),
                        ),
                    ),
                ));
            }
        };

        // Simplified capture_id logic to use response.id directly
        let capture_id = item.response.id.clone();
        let invoice_id = item.response.invoice_id.clone();

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                captured_money: amount_captured,
                ..item.router_data.resource_common_data
            },
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: item.router_data.request.connector_transaction_id.clone(),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: Some(serde_json::json!(PaypalMeta {
                    authorize_id: connector_payment_id.authorize_id,
                    capture_id: Some(capture_id.clone()),
                    incremental_authorization_id: None,
                    psync_flow: PaypalPaymentIntent::Capture,
                    next_action: None,
                    order_id: None
                })),
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: invoice_id.or(Some(capture_id)),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            ..item.router_data
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PaypalCancelStatus {
    Voided,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct PaypalPaymentsCancelResponse {
    id: String,
    status: PaypalCancelStatus,
    amount: Option<OrderAmount>,
    invoice_id: Option<String>,
}

impl<F, T> TryFrom<ResponseRouterData<PaypalPaymentsCancelResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, T, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PaypalPaymentsCancelResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let status = match item.response.status {
            PaypalCancelStatus::Voided => common_enums::AttemptStatus::Voided,
        };
        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(item.response.id.clone()),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: item
                    .response
                    .invoice_id
                    .or(Some(item.response.id)),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            ..item.router_data
        })
    }
}

/// SetupMandate response: an Orders v2 order (Google Pay / Apple Pay sign-up) or a Vault v3
/// token (card / PayPal). Variant order is load-bearing: an order also parses as a vault token
/// (`status` has `#[serde(other)]`), while a vault token lacks the order's `intent` and
/// `purchase_units`, so Order must be tried first.
#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum PaypalSetupMandateResponse {
    Order(PaypalOrdersResponse),
    Vault(PaypalSetupMandatesResponse),
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<PaypalSetupMandateResponse, Self>>
    for RouterDataV2<
        domain_types::connector_flow::SetupMandate,
        PaymentFlowData,
        SetupMandateRequestData<T>,
        PaymentsResponseData,
    >
{
    type Error = Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PaypalSetupMandateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;
        let order = match response {
            // A wallet sign-up always creates an Orders v2 order. A body that parses only as a
            // vault token is an order without purchase_units[].payments (e.g. the minimal
            // PAYER_ACTION_REQUIRED answer): no authorization exists, so it is never a mandate.
            PaypalSetupMandateResponse::Vault(vault_response)
                if matches!(
                    router_data.request.payment_method_data,
                    PaymentMethodData::Wallet(WalletData::GooglePay(_) | WalletData::ApplePay(_))
                ) =>
            {
                let code = match vault_response.status {
                    Some(PaypalVaultTokenStatus::PayerActionRequired) => {
                        "PAYER_ACTION_REQUIRED".to_string()
                    }
                    Some(PaypalVaultTokenStatus::Other) | None => NO_ERROR_CODE.to_string(),
                };
                let reason = format!(
                    "PayPal wallet sign-up order returned status {code} without an authorization"
                );
                return Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status: common_enums::AttemptStatus::Failure,
                        ..router_data.resource_common_data
                    },
                    response: Err(domain_types::router_data::ErrorResponse {
                        code,
                        message: NO_ERROR_MESSAGE.to_string(),
                        reason: Some(reason),
                        status_code: http_code,
                        attempt_status: Some(FlowStatus::Payment(
                            common_enums::AttemptStatus::Failure,
                        )),
                        connector_transaction_id: Some(vault_response.id),
                        network_decline_code: None,
                        network_advice_code: None,
                        network_error_message: None,
                        typed_connector_response: None,
                        raw_connector_response: None,
                        raw_connector_request: None,
                        typed_connector_request: None,
                    }),
                    ..router_data
                });
            }
            PaypalSetupMandateResponse::Vault(vault_response) => {
                return Self::try_from(ResponseRouterData {
                    response: vault_response,
                    router_data,
                    http_code,
                });
            }
            PaypalSetupMandateResponse::Order(order) => order,
        };

        let reference_id = &router_data
            .resource_common_data
            .connector_request_reference_id;
        let purchase_unit = order
            .purchase_units
            .iter()
            .find(|unit| unit.reference_id.as_deref() == Some(reference_id.as_str()))
            .ok_or_else(|| {
                Report::new(ConnectorError::response_handling_failed_with_context(
                    http_code,
                    Some(
                        "PayPal SetupMandate order has no purchase unit for this reference_id"
                            .to_string(),
                    ),
                ))
            })?;
        // The sign-up order carries exactly one authorization (intent AUTHORIZE, one unit).
        let authorization = match purchase_unit.payments.authorizations.as_deref() {
            Some([authorization]) => authorization,
            _ => Err(Report::new(
                ConnectorError::response_handling_failed_with_context(
                    http_code,
                    Some(
                        "PayPal SetupMandate order must carry exactly one authorization"
                            .to_string(),
                    ),
                ),
            ))?,
        };

        // https://developer.paypal.com/docs/api/payments/v2/#authorizations_get (authorization
        // status). A created (uncaptured) authorization establishes the mandate.
        let status = match authorization.status {
            PaypalPaymentStatus::Created
            | PaypalPaymentStatus::Captured
            | PaypalPaymentStatus::Completed
            | PaypalPaymentStatus::PartiallyCaptured
            | PaypalPaymentStatus::Refunded
            | PaypalPaymentStatus::PartiallyRefunded => common_enums::AttemptStatus::Charged,
            PaypalPaymentStatus::Pending | PaypalPaymentStatus::Unknown => {
                common_enums::AttemptStatus::Pending
            }
            PaypalPaymentStatus::Denied
            | PaypalPaymentStatus::Declined
            | PaypalPaymentStatus::Expired
            | PaypalPaymentStatus::Failed => common_enums::AttemptStatus::Failure,
            PaypalPaymentStatus::Voided => common_enums::AttemptStatus::Voided,
        };

        // Only an approved or pending authorization establishes the mandate; a declined,
        // expired, failed or voided one is a 2xx failure.
        if matches!(
            status,
            common_enums::AttemptStatus::Charged | common_enums::AttemptStatus::Pending
        ) {
            let connector_meta = serde_json::json!(PaypalMeta {
                authorize_id: Some(authorization.id.clone()),
                capture_id: None,
                incremental_authorization_id: None,
                psync_flow: PaypalPaymentIntent::Authorize,
                next_action: None,
                order_id: None,
            });
            let network_txn_id = authorization
                .network_transaction_reference
                .as_ref()
                .and_then(PaypalNetworkTransactionReference::network_transaction_id);
            let connector_response_reference_id = purchase_unit
                .invoice_id
                .clone()
                .unwrap_or_else(|| order.id.clone());
            Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    ..router_data.resource_common_data
                },
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(order.id.clone()),
                    redirection_data: None,
                    mandate_reference: Some(Box::new(MandateReference {
                        connector_mandate_id: Some(authorization.id.clone()),
                        payment_method_id: None,
                        connector_mandate_request_reference_id: None,
                        mandate_metadata: None,
                    })),
                    connector_metadata: Some(connector_meta),
                    network_txn_id,
                    network_txn_link_id: None,
                    connector_response_reference_id: Some(connector_response_reference_id),
                    incremental_authorization_allowed: None,
                    status_code: http_code,
                    splits: None,
                    payment_account_reference: None,
                }),
                ..router_data
            })
        } else {
            let error_code = authorization
                .processor_response
                .as_ref()
                .and_then(|response| response.response_code.clone());
            let error_message = error_code
                .as_deref()
                .and_then(get_paypal_error_message)
                .map(|message| message.to_string());
            Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    ..router_data.resource_common_data
                },
                response: Err(domain_types::router_data::ErrorResponse {
                    code: error_code.unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                    message: error_message
                        .clone()
                        .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                    reason: error_message,
                    status_code: http_code,
                    attempt_status: Some(FlowStatus::Payment(status)),
                    connector_transaction_id: Some(order.id.clone()),
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..router_data
            })
        }
    }
}

impl<F, T> TryFrom<ResponseRouterData<PaypalSetupMandatesResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, T, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PaypalSetupMandatesResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let info_response = item.response;

        // PayPal wallet setup token: the buyer must approve it before it can be exchanged.
        if let Some(PaypalVaultTokenStatus::PayerActionRequired) = info_response.status {
            let approve_link = info_response
                .links
                .iter()
                .find(|link| link.rel == "approve")
                .and_then(|link| link.href.clone())
                .ok_or_else(|| {
                    Report::new(ConnectorError::response_handling_failed_with_context(
                        item.http_code,
                        Some("PayPal setup token response has no approve link".to_string()),
                    ))
                })?;
            let connector_meta = serde_json::json!(PaypalSetupTokenMeta {
                psync_flow: PaypalPaymentIntent::Authenticate,
                setup_token_id: info_response.id.clone(),
            });
            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: common_enums::AttemptStatus::AuthenticationPending,
                    ..item.router_data.resource_common_data
                },
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(info_response.id.clone()),
                    redirection_data: Some(Box::new(RedirectForm::from((
                        approve_link,
                        Method::Get,
                    )))),
                    mandate_reference: None,
                    connector_metadata: Some(connector_meta),
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: Some(info_response.id),
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: None,
                }),
                ..item.router_data
            });
        }

        let mandate_reference = Some(Box::new(MandateReference {
            connector_mandate_id: Some(info_response.id.clone()),
            payment_method_id: None,
            connector_mandate_request_reference_id: None,
            mandate_metadata: None,
        }));
        // https://developer.paypal.com/docs/api/payment-tokens/v3/#payment-tokens_create
        // If 201 status code, then order is captured, other status codes are handled by the error handler
        let status = if item.http_code == 201 {
            common_enums::AttemptStatus::Charged
        } else {
            common_enums::AttemptStatus::Failure
        };
        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(info_response.id.clone()),
                redirection_data: None,
                mandate_reference,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(info_response.id.clone()),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            ..item.router_data
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaypalRouterData<
            RouterDataV2<
                domain_types::connector_flow::SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PaypalZeroMandateRequest
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: PaypalRouterData<
            RouterDataV2<
                domain_types::connector_flow::SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let payment_source = match item.router_data.request.payment_method_data.clone() {
            PaymentMethodData::Card(ccard) => ZeroMandateSourceItem::Card(CardMandateRequest {
                billing_address: get_address_info(
                    item.router_data.resource_common_data.get_optional_billing(),
                ),
                expiry: Some(ccard.get_expiry_date_as_yyyymm("-")),
                name: item
                    .router_data
                    .resource_common_data
                    .get_optional_billing_full_name(),
                number: Some(
                    ccard
                        .card_number
                        .peek()
                        .parse::<cards::CardNumber>()
                        .map_err(|_| {
                            error_stack::report!(IntegrationError::InvalidDataFormat {
                                field_name: "payment_method_data.card.card_number",
                                context: Default::default(),
                            })
                        })?,
                ),
            }),

            // Zero-amount PayPal wallet setup: create a Vault v3 setup token for the buyer to
            // approve; the return (CompleteAuthorize) exchanges it for a payment token.
            PaymentMethodData::Wallet(WalletData::PaypalRedirect(_)) => {
                let return_url = item
                    .router_data
                    .request
                    .complete_authorize_url
                    .clone()
                    .or_else(|| item.router_data.request.router_return_url.clone())
                    .ok_or(IntegrationError::MissingRequiredField {
                        field_name: "complete_authorize_url",
                        context: Default::default(),
                    })?;
                ZeroMandateSourceItem::Paypal(PaypalMandateStruct {
                    experience_context: Some(ContextStruct {
                        return_url: Some(return_url.clone()),
                        cancel_url: Some(return_url),
                        user_action: None,
                        shipping_preference: ShippingPreference::GetFromFile,
                    }),
                    usage_type: UsageType::Merchant,
                })
            }

            // Zero-amount Google Pay CIT sign-up: PayPal cannot vault a Google Pay token
            // (Vault v3 has no google_pay source), so the mandate is an Orders AUTHORIZE with
            // stored_credential CUSTOMER/FIRST (https://developer.paypal.com/limited-release/google-pay/).
            PaymentMethodData::Wallet(WalletData::GooglePay(gpay_data)) => {
                refuse_three_ds_wallet_sign_up(&item.router_data.resource_common_data)?;
                let decrypted_data = match &gpay_data.tokenization_data {
                    GpayTokenizationData::Decrypted(decrypted_data) => decrypted_data,
                    GpayTokenizationData::Encrypted(_) => {
                        return Err(error_stack::report!(IntegrationError::NotSupported {
                            message: "Google Pay encrypted token is not supported for PayPal \
                                      SetupMandate (no stored-credential path for google_pay.token)"
                                .to_string(),
                            connector: "Paypal",
                            context: IntegrationErrorContext {
                                suggested_action: Some(
                                    "Send the decrypted Google Pay token (google_pay decrypted_data)"
                                        .to_string(),
                                ),
                                doc_url: Some(
                                    "https://developer.paypal.com/limited-release/google-pay/"
                                        .to_string(),
                                ),
                                additional_context: None,
                            },
                        }));
                    }
                };
                let (_, purchase_units) = build_setup_mandate_verification_order(&item)?;
                let source = build_paypal_google_pay_decrypted_request(
                    &gpay_data,
                    decrypted_data,
                    &item.router_data.resource_common_data,
                    item.router_data.request.email.clone(),
                )?;
                return Ok(Self {
                    intent: Some(PaypalPaymentIntent::Authorize),
                    purchase_units: Some(purchase_units),
                    payment_source: ZeroMandateSourceItem::GooglePay(
                        PaypalGooglePayMandateSource {
                            source,
                            stored_credential: PaypalCardStoredCredential::customer_initiated_first(
                                item.router_data.request.mit_category.clone(),
                            ),
                        },
                    ),
                });
            }

            // Zero-amount Apple Pay CIT sign-up: Vault v3 takes only an encrypted Apple Pay
            // token, so a decrypted token is signed up through an Orders AUTHORIZE with
            // stored_credential CUSTOMER/FIRST. Encrypted tokens are refused by the builder.
            PaymentMethodData::Wallet(WalletData::ApplePay(apple_pay_data)) => {
                refuse_three_ds_wallet_sign_up(&item.router_data.resource_common_data)?;
                let (amount_value, purchase_units) = build_setup_mandate_verification_order(&item)?;
                let source = build_paypal_apple_pay_request(
                    &apple_pay_data,
                    &item.router_data.resource_common_data,
                    amount_value,
                    item.router_data.request.currency,
                )?;
                return Ok(Self {
                    intent: Some(PaypalPaymentIntent::Authorize),
                    purchase_units: Some(purchase_units),
                    payment_source: ZeroMandateSourceItem::ApplePay(PaypalApplePayMandateSource {
                        source,
                        stored_credential: PaypalCardStoredCredential::customer_initiated_first(
                            item.router_data.request.mit_category.clone(),
                        ),
                    }),
                });
            }

            PaymentMethodData::Wallet(_)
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
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
            | PaymentMethodData::NetworkToken(_)
            | PaymentMethodData::OpenBanking(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
            | PaymentMethodData::CardWithNoCvc(_)
            | PaymentMethodData::MobilePayment(_) => {
                Err(error_stack::report!(IntegrationError::NotSupported {
                    message: utils::get_unimplemented_payment_method_error_message("Paypal"),
                    connector: "Paypal",
                    context: Default::default(),
                }))?
            }
        };

        Ok(Self {
            intent: None,
            purchase_units: None,
            payment_source,
        })
    }
}

/// PayPal answers an SCA_ALWAYS wallet order with PAYER_ACTION_REQUIRED (payer-action link);
/// the SetupMandate sign-up has no completion leg, so 3DS is refused before any call.
fn refuse_three_ds_wallet_sign_up(
    flow_data: &PaymentFlowData,
) -> Result<(), Report<IntegrationError>> {
    match flow_data.auth_type {
        common_enums::AuthenticationType::NoThreeDs => Ok(()),
        common_enums::AuthenticationType::ThreeDs => {
            Err(error_stack::report!(IntegrationError::NotSupported {
                message:
                    "3DS is not supported for the PayPal Google Pay / Apple Pay mandate sign-up"
                        .to_string(),
                connector: "Paypal",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Send auth_type NO_THREE_DS for a wallet SetupRecurring".to_string(),
                    ),
                    doc_url: Some(
                        "https://developer.paypal.com/limited-release/google-pay/".to_string(),
                    ),
                    additional_context: None,
                },
            }))
        }
    }
}

/// Order body of the SetupMandate wallet sign-up. Orders v2 rejects a zero amount
/// (CANNOT_BE_ZERO_OR_NEGATIVE), so a zero-amount mandate authorizes one minor unit of the
/// request currency instead. The authorization is never captured.
fn build_setup_mandate_verification_order<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    item: &PaypalRouterData<
        RouterDataV2<
            domain_types::connector_flow::SetupMandate,
            PaymentFlowData,
            SetupMandateRequestData<T>,
            PaymentsResponseData,
        >,
        T,
    >,
) -> Result<(StringMajorUnit, Vec<PurchaseUnitRequest>), Report<IntegrationError>> {
    let request = &item.router_data.request;
    let money = request
        .money
        .clone()
        .filter(|money| money.amount() > MinorUnit::zero())
        .unwrap_or_else(|| common_utils::types::Money::one_minor_unit(request.currency));
    let value = item
        .connector
        .amount_converter
        .convert(&money)
        .change_context(IntegrationError::AmountConversionFailed {
            context: IntegrationErrorContext {
                suggested_action: None,
                doc_url: None,
                additional_context: Some(
                    "PayPal SetupMandate wallet verification amount".to_string(),
                ),
            },
        })?;
    let currency = money.currency();
    let paypal_auth = PaypalAuthType::try_from(&item.router_data.connector_config)?;
    let connector_request_reference_id = item
        .router_data
        .resource_common_data
        .connector_request_reference_id
        .clone();
    let purchase_units = vec![PurchaseUnitRequest {
        reference_id: Some(connector_request_reference_id.clone()),
        invoice_id: Some(connector_request_reference_id.clone()),
        custom_id: request.merchant_order_id.clone(),
        amount: OrderRequestAmount {
            currency_code: currency,
            value: value.clone(),
            breakdown: AmountBreakdown {
                item_total: OrderAmount {
                    currency_code: currency,
                    value: value.clone(),
                },
                tax_total: None,
                shipping: None,
            },
        },
        payee: get_payee(&paypal_auth),
        shipping: None,
        items: vec![ItemDetails {
            name: format!("Payment for invoice {connector_request_reference_id}"),
            quantity: ORDER_QUANTITY,
            unit_amount: OrderAmount {
                currency_code: currency,
                value: value.clone(),
            },
            tax: None,
        }],
    }];
    Ok((value, purchase_units))
}

// TryFrom implementation for PostAuthenticate response
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<PaypalPostAuthenticateResponse, Self>>
    for RouterDataV2<
        PostAuthenticate,
        PaymentFlowData,
        PaymentsPostAuthenticateData<T>,
        PaymentsResponseData,
    >
{
    type Error = Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PaypalPostAuthenticateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        match item.response {
            // if card supports 3DS check for liability
            PaypalPostAuthenticateResponse::PaypalLiabilityResponse(liability_response) => {
                // permutation for status to continue payment
                match (
                    liability_response
                        .payment_source
                        .source()
                        .card
                        .authentication_result
                        .three_d_secure
                        .enrollment_status
                        .as_ref(),
                    liability_response
                        .payment_source
                        .source()
                        .card
                        .authentication_result
                        .three_d_secure
                        .authentication_status
                        .as_ref(),
                    &liability_response
                        .payment_source
                        .source()
                        .card
                        .authentication_result
                        .liability_shift,
                ) {
                    (
                        Some(EnrollmentStatus::Ready),
                        Some(AuthenticationStatus::Success),
                        LiabilityShift::Possible,
                    )
                    | (
                        Some(EnrollmentStatus::Ready),
                        Some(AuthenticationStatus::Attempted),
                        LiabilityShift::Possible,
                    )
                    | (Some(EnrollmentStatus::NotReady), None, LiabilityShift::No)
                    | (Some(EnrollmentStatus::Unavailable), None, LiabilityShift::No)
                    | (Some(EnrollmentStatus::Bypassed), None, LiabilityShift::No) => {
                        // Success: Authentication checks passed
                        Ok(Self {
                            flow: item.router_data.flow,
                            resource_common_data: PaymentFlowData {
                                status: common_enums::AttemptStatus::AuthenticationSuccessful,
                                ..item.router_data.resource_common_data
                            },
                            response: Ok(PaymentsResponseData::PostAuthenticateResponse {
                                authentication_data: None,
                                connector_response_reference_id: None,
                                status_code: item.http_code,
                            }),
                            connector_config: item.router_data.connector_config,
                            request: item.router_data.request,
                        })
                    }
                    _ => {
                        // Failed: Authentication checks failed
                        let error_message = format!(
                            "Cannot continue with Authorization due to failed Liability Shift. Connector Responded with LiabilityShift: {:?}, EnrollmentStatus: {:?}, and AuthenticationStatus: {:?}",
                            liability_response.payment_source.source().card.authentication_result.liability_shift,
                            liability_response
                                .payment_source
                                .source()
                                .card
                                .authentication_result
                                .three_d_secure
                                .enrollment_status
                                .clone()
                                .unwrap_or(EnrollmentStatus::Null),
                            liability_response
                                .payment_source
                                .source()
                                .card
                                .authentication_result
                                .three_d_secure
                                .authentication_status
                                .clone()
                                .unwrap_or(AuthenticationStatus::Null),
                        );

                        Ok(Self {
                            flow: item.router_data.flow,
                            resource_common_data: PaymentFlowData {
                                status: common_enums::AttemptStatus::Failure,
                                ..item.router_data.resource_common_data
                            },
                            response: Err(domain_types::router_data::ErrorResponse {
                                attempt_status: Some(FlowStatus::Payment(
                                    common_enums::AttemptStatus::Failure,
                                )),
                                code: NO_ERROR_CODE.to_string(),
                                message: NO_ERROR_MESSAGE.to_string(),
                                connector_transaction_id: None,
                                reason: Some(error_message),
                                status_code: item.http_code,
                                network_advice_code: None,
                                network_decline_code: None,
                                network_error_message: None,
                                typed_connector_response: None,
                                raw_connector_response: None,
                                raw_connector_request: None,
                                typed_connector_request: None,
                            }),
                            connector_config: item.router_data.connector_config,
                            request: item.router_data.request,
                        })
                    }
                }
            }
            // if card does not support 3DS
            PaypalPostAuthenticateResponse::PaypalNonLiabilityResponse(_) => Ok(Self {
                flow: item.router_data.flow,
                resource_common_data: PaymentFlowData {
                    status: common_enums::AttemptStatus::AuthenticationSuccessful,
                    ..item.router_data.resource_common_data
                },
                response: Ok(PaymentsResponseData::PostAuthenticateResponse {
                    authentication_data: None,
                    connector_response_reference_id: None,
                    status_code: item.http_code,
                }),
                connector_config: item.router_data.connector_config,
                request: item.router_data.request,
            }),
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "UPPERCASE")]
pub enum RefundStatus {
    Completed,
    Failed,
    Cancelled,
    Pending,
}

impl From<RefundStatus> for common_enums::RefundStatus {
    fn from(item: RefundStatus) -> Self {
        match item {
            RefundStatus::Completed => Self::Success,
            RefundStatus::Failed | RefundStatus::Cancelled => Self::Failure,
            RefundStatus::Pending => Self::Pending,
        }
    }
}

#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct OrderErrorDetails {
    pub issue: String,
    pub description: String,
    pub value: Option<String>,
    pub field: Option<String>,
}

#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ErrorDetails {
    pub issue: String,
    pub description: Option<String>,
}

#[derive(Deserialize, Debug, Serialize)]
pub struct PaypalSupplementaryData {
    pub related_ids: PaypalRelatedIds,
}
#[derive(Deserialize, Debug, Serialize)]
pub struct PaypalRelatedIds {
    pub order_id: String,
}

#[derive(Default, Debug, Serialize)]
pub struct PaypalRefundRequest {
    pub amount: OrderAmount,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaypalRouterData<
            RouterDataV2<
                domain_types::connector_flow::Refund,
                RefundFlowData,
                RefundsData,
                RefundsResponseData,
            >,
            T,
        >,
    > for PaypalRefundRequest
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: PaypalRouterData<
            RouterDataV2<
                domain_types::connector_flow::Refund,
                RefundFlowData,
                RefundsData,
                RefundsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let value = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.refund_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;
        Ok(Self {
            amount: OrderAmount {
                currency_code: item.router_data.request.currency,
                value,
            },
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RefundResponse {
    id: String,
    status: RefundStatus,
    amount: Option<OrderAmount>,
}

impl TryFrom<ResponseRouterData<RefundResponse, Self>>
    for RouterDataV2<
        domain_types::connector_flow::Refund,
        RefundFlowData,
        RefundsData,
        RefundsResponseData,
    >
{
    type Error = Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<RefundResponse, Self>) -> Result<Self, Self::Error> {
        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: item.response.id,
                refund_status: common_enums::RefundStatus::from(item.response.status),
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RefundSyncResponse {
    id: String,
    status: RefundStatus,
}

impl TryFrom<ResponseRouterData<RefundSyncResponse, Self>>
    for RouterDataV2<
        domain_types::connector_flow::RSync,
        RefundFlowData,
        RefundSyncData,
        RefundsResponseData,
    >
{
    type Error = Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<RefundSyncResponse, Self>) -> Result<Self, Self::Error> {
        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: item.response.id,
                refund_status: common_enums::RefundStatus::from(item.response.status),
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
}

// RepeatPayment - TryFrom implementation for MIT payments
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaypalRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PaypalPaymentsRequest<T>
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: PaypalRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        // Determine intent based on capture_method
        let intent = if item.router_data.request.is_auto_capture() {
            PaypalPaymentIntent::Capture
        } else {
            PaypalPaymentIntent::Authorize
        };
        let paypal_auth: PaypalAuthType =
            PaypalAuthType::try_from(&item.router_data.connector_config)?;
        let payee = get_payee(&paypal_auth);

        let amount = OrderRequestAmount::try_from(&item)?;
        let connector_request_reference_id = item
            .router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        let shipping_address = ShippingAddress::from(&item);
        let item_details = vec![ItemDetails::try_from(&item)?];

        let purchase_units = vec![PurchaseUnitRequest {
            reference_id: Some(connector_request_reference_id.clone()),
            custom_id: item.router_data.request.merchant_order_id.clone(),
            invoice_id: Some(connector_request_reference_id),
            amount,
            payee,
            shipping: Some(shipping_address),
            items: item_details,
        }];

        let request = &item.router_data.request;
        let payment_source = match &request.mandate_reference {
            MandateReferenceId::ConnectorMandateId(data) => {
                let vault_id = Secret::new(data.get_connector_mandate_id().ok_or(
                    IntegrationError::MissingRequiredField {
                        field_name: "connector_mandate_id",
                        context: Default::default(),
                    },
                )?);
                // Hyperswitch marks a customer-present charge on a saved method with
                // off_session = false; everything else is merchant-initiated.
                let is_customer_initiated = request.off_session == Some(false);
                let payment_method_type =
                    request
                        .payment_method_type
                        .ok_or(IntegrationError::MissingRequiredField {
                            field_name: "payment_method_type",
                            context: Default::default(),
                        })?;
                match payment_method_type {
                    common_enums::PaymentMethodType::Card => {
                        PaymentSourceItem::Card(CardRequest::CardVaultStruct(CardVaultStruct {
                            vault_id,
                            attributes: item
                                .router_data
                                .resource_common_data
                                .customer_id
                                .clone()
                                .map(|customer_id| VaultRequestAttributes {
                                    customer: Some(CustomerRequestData {
                                        merchant_customer_id: Some(customer_id),
                                    }),
                                }),
                            stored_credential: Some(if is_customer_initiated {
                                PaypalCardStoredCredential::customer_initiated_repeat()
                            } else {
                                PaypalCardStoredCredential::merchant_initiated(
                                    request.mit_category.clone(),
                                    None,
                                )
                            }),
                        }))
                    }
                    common_enums::PaymentMethodType::Paypal => PaymentSourceItem::Paypal(
                        PaypalRedirectionRequest::PaypalVaultStruct(PaypalVaultStruct {
                            vault_id,
                            // If PayPal requires buyer re-approval for this wallet MIT, return the
                            // buyer to Hyperswitch's complete-authorize endpoint so the order can be
                            // captured on return. Falls back to router_return_url when unset.
                            experience_context: request
                                .complete_authorize_url
                                .clone()
                                .or_else(|| request.router_return_url.clone())
                                .map(|url| ContextStruct {
                                    return_url: Some(url.clone()),
                                    cancel_url: Some(url),
                                    user_action: Some(UserAction::PayNow),
                                    shipping_preference: ShippingPreference::GetFromFile,
                                }),
                            // Only the customer-present case is marked; a wallet MIT keeps
                            // PayPal's default, which existing recurring flows rely on.
                            stored_credential: is_customer_initiated.then_some(
                                PaypalWalletStoredCredential {
                                    payment_initiator: PaypalPaymentInitiator::Customer,
                                },
                            ),
                        }),
                    ),
                    _ => {
                        return Err(error_stack::report!(IntegrationError::NotSupported {
                            message: format!(
                                "Payment method type {payment_method_type:?} not supported for PayPal repeat payments"
                            ),
                            connector: "paypal",
                            context: Default::default()
                        }));
                    }
                }
            }
            MandateReferenceId::NetworkMandateId(nti) => match &request.payment_method_data {
                PaymentMethodData::CardDetailsForNetworkTransactionId(card) => {
                    let previous_reference = PaypalPreviousNetworkTransactionReference::new(
                        &nti.network_transaction_id,
                        PaypalCardBrand::resolve(
                            card.card_network.as_ref(),
                            card.get_card_issuer().ok(),
                        ),
                    );
                    PaymentSourceItem::Card(CardRequest::CardRequestStruct(Box::new(
                        CardRequestStruct {
                            billing_address: get_address_info(
                                item.router_data
                                    .resource_common_data
                                    .get_optional_payment_billing(),
                            ),
                            expiry: Some(card.get_expiry_date_as_yyyymm("-")),
                            name: card.card_holder_name.clone().or_else(|| {
                                item.router_data
                                    .resource_common_data
                                    .get_optional_payment_billing_full_name()
                            }),
                            number: Some(card.card_number.clone()),
                            security_code: None,
                            attributes: None,
                            network_token: None,
                            stored_credential: Some(
                                PaypalCardStoredCredential::merchant_initiated(
                                    request.mit_category.clone(),
                                    Some(previous_reference),
                                ),
                            ),
                        },
                    )))
                }
                // Google Pay / Apple Pay DPAN merchant-initiated charge: the decrypted wallet
                // token is sent as payment_source.card.network_token (no cryptogram for an MIT),
                // with stored_credential MERCHANT/SUBSEQUENT and the CIT's network reference
                // (https://developer.paypal.com/docs/checkout/advanced/customize/network-tokens/).
                PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(wallet) => {
                    // PayPal rejects a network-token MIT without a previous reference
                    // (MISSING_PREVIOUS_REFERENCE), so refuse it before the call.
                    if nti.network_transaction_id.trim().is_empty() {
                        return Err(error_stack::report!(
                            IntegrationError::MissingRequiredField {
                                field_name: "connector_recurring_payment_id.network_mandate_id.network_transaction_id",
                                context: IntegrationErrorContext {
                                    suggested_action: Some(
                                        "Send the network transaction id returned by the customer-initiated wallet payment"
                                            .to_string(),
                                    ),
                                    doc_url: Some(
                                        "https://developer.paypal.com/docs/checkout/advanced/customize/network-tokens/"
                                            .to_string(),
                                    ),
                                    additional_context: Some(
                                        "PayPal requires stored_credential.previous_network_transaction_reference for a merchant-initiated network-token charge"
                                            .to_string(),
                                    ),
                                },
                            }
                        ));
                    }
                    let previous_reference = PaypalPreviousNetworkTransactionReference::new(
                        &nti.network_transaction_id,
                        PaypalCardBrand::resolve(
                            wallet.card_network.as_ref(),
                            wallet.get_card_issuer().ok(),
                        ),
                    );
                    PaymentSourceItem::Card(CardRequest::CardRequestStruct(Box::new(
                        CardRequestStruct {
                            billing_address: get_address_info(
                                item.router_data
                                    .resource_common_data
                                    .get_optional_payment_billing(),
                            ),
                            expiry: None,
                            name: wallet.card_holder_name.clone().or_else(|| {
                                item.router_data
                                    .resource_common_data
                                    .get_optional_payment_billing_full_name()
                            }),
                            number: None,
                            security_code: None,
                            attributes: None,
                            network_token: Some(PaypalNetworkTokenRequest {
                                number: wallet.decrypted_token.clone(),
                                expiry: wallet.get_expiry_date_as_yyyymm("-"),
                                cryptogram: None,
                            }),
                            stored_credential: Some(
                                PaypalCardStoredCredential::merchant_initiated(
                                    request.mit_category.clone(),
                                    Some(previous_reference),
                                ),
                            ),
                        },
                    )))
                }
                _ => {
                    return Err(error_stack::report!(
                        IntegrationError::MissingRequiredField {
                            field_name:
                                "payment_method_data.card_details_for_network_transaction_id",
                            context: Default::default(),
                        }
                    ));
                }
            },
            MandateReferenceId::NetworkTokenWithNTI(nti) => match &request.payment_method_data {
                PaymentMethodData::NetworkToken(token) => {
                    let previous_reference = PaypalPreviousNetworkTransactionReference::new(
                        &nti.network_transaction_id,
                        PaypalCardBrand::resolve(
                            token.card_network.as_ref(),
                            token.get_card_issuer().ok(),
                        ),
                    );
                    PaymentSourceItem::Card(CardRequest::CardRequestStruct(Box::new(
                        CardRequestStruct {
                            billing_address: get_address_info(
                                item.router_data
                                    .resource_common_data
                                    .get_optional_payment_billing(),
                            ),
                            expiry: None,
                            name: item
                                .router_data
                                .resource_common_data
                                .get_optional_payment_billing_full_name(),
                            number: None,
                            security_code: None,
                            attributes: None,
                            network_token: Some(PaypalNetworkTokenRequest {
                                number: token.get_network_token(),
                                expiry: Secret::new(format!(
                                    "{}-{}",
                                    token.get_expiry_year_4_digit().expose(),
                                    token.get_network_token_expiry_month().expose()
                                )),
                                cryptogram: token.get_cryptogram(),
                            }),
                            stored_credential: Some(
                                PaypalCardStoredCredential::merchant_initiated(
                                    request.mit_category.clone(),
                                    Some(previous_reference),
                                ),
                            ),
                        },
                    )))
                }
                _ => {
                    return Err(error_stack::report!(
                        IntegrationError::MissingRequiredField {
                            field_name: "payment_method_data.network_token",
                            context: Default::default(),
                        }
                    ));
                }
            },
        };

        Ok(Self {
            intent,
            purchase_units,
            payment_source: Some(payment_source),
        })
    }
}

#[derive(Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct PaypalPaymentErrorResponse {
    pub name: Option<String>,
    pub message: String,
    pub debug_id: Option<String>,
    pub details: Option<Vec<ErrorDetails>>,
}

// ----------------------------------------------------------------------------
// Webhooks (Payments / Refunds / Disputes)
// ----------------------------------------------------------------------------

pub mod webhook_headers {
    // PayPal transmission headers used for signature verification
    pub const PAYPAL_TRANSMISSION_ID: &str = "paypal-transmission-id";
    pub const PAYPAL_TRANSMISSION_TIME: &str = "paypal-transmission-time";
    pub const PAYPAL_CERT_URL: &str = "paypal-cert-url";
    pub const PAYPAL_TRANSMISSION_SIG: &str = "paypal-transmission-sig";
    pub const PAYPAL_AUTH_ALGO: &str = "paypal-auth-algo";
}

#[derive(Deserialize, Debug, Serialize)]
pub struct PaypalWebhooksBody {
    pub event_type: PaypalWebhookEventType,
    pub resource: PaypalResource,
}

#[derive(Deserialize, Debug, Serialize)]
pub struct PaypalWebooksEventType {
    pub event_type: PaypalWebhookEventType,
}

#[derive(Clone, Deserialize, Debug, strum::Display, Serialize)]
pub enum PaypalWebhookEventType {
    #[serde(rename = "PAYMENT.CAPTURE.COMPLETED")]
    PaymentCaptureCompleted,
    #[serde(rename = "PAYMENT.CAPTURE.PENDING")]
    PaymentCapturePending,
    #[serde(rename = "PAYMENT.CAPTURE.DECLINED")]
    PaymentCaptureDeclined,
    #[serde(rename = "PAYMENT.CAPTURE.REFUNDED")]
    PaymentCaptureRefunded,

    #[serde(rename = "CHECKOUT.ORDER.COMPLETED")]
    CheckoutOrderCompleted,
    #[serde(rename = "CHECKOUT.ORDER.PROCESSED")]
    CheckoutOrderProcessed,
    #[serde(rename = "CHECKOUT.ORDER.APPROVED")]
    CheckoutOrderApproved,

    #[serde(rename = "CUSTOMER.DISPUTE.CREATED")]
    CustomerDisputeCreated,
    #[serde(rename = "CUSTOMER.DISPUTE.RESOLVED")]
    CustomerDisputeResolved,
    #[serde(rename = "CUSTOMER.DISPUTE.UPDATED")]
    CustomerDisputedUpdated,
    #[serde(rename = "RISK.DISPUTE.CREATED")]
    RiskDisputeCreated,

    #[serde(other)]
    Unknown,
}

#[derive(Deserialize, Debug, Serialize)]
#[serde(untagged)]
pub enum PaypalResource {
    PaypalCardWebhooks(Box<PaypalCardWebhooks>),
    PaypalRedirectsWebhooks(Box<PaypalRedirectsWebhooks>),
    PaypalRefundWebhooks(Box<PaypalRefundWebhooks>),
    PaypalDisputeWebhooks(Box<PaypalDisputeWebhooks>),
}

#[derive(Deserialize, Debug, Serialize)]
pub struct PaypalRefundWebhooks {
    pub id: String,
}

#[derive(Deserialize, Debug, Serialize)]
pub struct PaypalCardWebhooks {
    pub supplementary_data: PaypalSupplementaryData,
    pub amount: OrderAmount,
    pub invoice_id: Option<String>,
}

#[derive(Deserialize, Debug, Serialize)]
pub struct PaypalRedirectsWebhooks {
    pub purchase_units: Vec<PurchaseUnitItem>,
    pub id: String,
}

#[derive(Deserialize, Debug, Serialize)]
pub struct PaypalDisputeWebhooks {
    pub dispute_id: String,
    pub disputed_transactions: Vec<DisputeTransaction>,
    pub dispute_amount: OrderAmount,
    pub dispute_outcome: Option<DisputeOutcome>,
    pub dispute_life_cycle_stage: DisputeLifeCycleStage,
    pub status: DisputeStatus,
    pub reason: Option<String>,
}

#[derive(Deserialize, Debug, Serialize)]
pub struct DisputeTransaction {
    pub seller_transaction_id: String,
}

#[derive(Clone, Deserialize, Debug, strum::Display, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DisputeLifeCycleStage {
    Inquiry,
    Chargeback,
    PreArbitration,
    Arbitration,
}

#[derive(Deserialize, Debug, strum::Display, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DisputeStatus {
    Open,
    WaitingForBuyerResponse,
    WaitingForSellerResponse,
    UnderReview,
    Resolved,
    Other,
}

#[derive(Deserialize, Debug, Serialize)]
pub struct DisputeOutcome {
    pub outcome_code: OutcomeCode,
}

#[derive(Deserialize, Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum OutcomeCode {
    ResolvedBuyerFavour,
    ResolvedSellerFavour,
    ResolvedWithPayout,
    CanceledByBuyer,
    ACCEPTED,
    DENIED,
    NONE,
}

// ----------------------------------------------------------------------------
// Webhook Source Verification
// ----------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct PaypalSourceVerificationRequest {
    pub transmission_id: String,
    pub transmission_time: String,
    pub cert_url: String,
    pub transmission_sig: String,
    pub auth_algo: String,
    pub webhook_id: String,
    pub webhook_event: serde_json::Value,
}

#[derive(Deserialize, Serialize, Debug)]
pub struct PaypalSourceVerificationResponse {
    pub verification_status: PaypalSourceVerificationStatus,
}

#[derive(Deserialize, Serialize, Debug)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PaypalSourceVerificationStatus {
    Success,
    Failure,
}

#[derive(Deserialize, Debug)]
pub struct PaypalAccessTokenResponse {
    pub access_token: String,
    pub token_type: String,
    pub expires_in: u64,
}

// Normalize headers to lowercase keys (HTTP header names are case-insensitive per RFC 7230).
fn webhook_headers_lowercase(
    headers: &std::collections::HashMap<String, String>,
) -> std::collections::HashMap<String, String> {
    headers
        .iter()
        .map(|(k, v)| (k.to_lowercase(), v.clone()))
        .collect()
}

// Transformers for VerifyWebhookSource flow
impl TryFrom<&VerifyWebhookSourceRequestData> for PaypalSourceVerificationRequest {
    type Error = Report<IntegrationError>;
    fn try_from(req: &VerifyWebhookSourceRequestData) -> Result<Self, Self::Error> {
        // PayPal requires the configured webhook ID, not a shared signing key.
        // Validate it before constructing or sending a verification request.
        let secrets =
            req.merchant_secret
                .as_ref()
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: "webhook_secrets.secret",
                    context: Default::default(),
                })?;
        let webhook_id = std::str::from_utf8(&secrets.secret).change_context(
            IntegrationError::InvalidDataFormat {
                field_name: "webhook_secrets.secret",
                context: Default::default(),
            },
        )?;
        if webhook_id.trim().is_empty() {
            return Err(IntegrationError::MissingRequiredField {
                field_name: "webhook_secrets.secret",
                context: Default::default(),
            }
            .into());
        }

        // Parse the webhook body into serde_json::Value
        // With preserve_order feature enabled, this preserves field order (uses IndexMap, not BTreeMap)
        let webhook_event = serde_json::from_slice(&req.webhook_body)
            .change_context(IntegrationError::NotImplemented(
                "webhook body decoding failed".to_string(),
                Default::default(),
            ))
            .attach_printable("Webhook body is not valid JSON")?;

        let headers = webhook_headers_lowercase(&req.webhook_headers);

        Ok(Self {
            transmission_id: headers
                .get(webhook_headers::PAYPAL_TRANSMISSION_ID)
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: webhook_headers::PAYPAL_TRANSMISSION_ID,
                    context: Default::default(),
                })?
                .clone(),
            transmission_time: headers
                .get(webhook_headers::PAYPAL_TRANSMISSION_TIME)
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: webhook_headers::PAYPAL_TRANSMISSION_TIME,
                    context: Default::default(),
                })?
                .clone(),
            cert_url: headers
                .get(webhook_headers::PAYPAL_CERT_URL)
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: webhook_headers::PAYPAL_CERT_URL,
                    context: Default::default(),
                })?
                .clone(),
            transmission_sig: headers
                .get(webhook_headers::PAYPAL_TRANSMISSION_SIG)
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: webhook_headers::PAYPAL_TRANSMISSION_SIG,
                    context: Default::default(),
                })?
                .clone(),
            auth_algo: headers
                .get(webhook_headers::PAYPAL_AUTH_ALGO)
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: webhook_headers::PAYPAL_AUTH_ALGO,
                    context: Default::default(),
                })?
                .clone(),
            webhook_id: webhook_id.to_string(),
            webhook_event,
        })
    }
}

impl From<PaypalSourceVerificationStatus> for VerifyWebhookStatus {
    fn from(item: PaypalSourceVerificationStatus) -> Self {
        match item {
            PaypalSourceVerificationStatus::Success => Self::SourceVerified,
            PaypalSourceVerificationStatus::Failure => Self::SourceNotVerified,
        }
    }
}

impl TryFrom<ResponseRouterData<PaypalSourceVerificationResponse, Self>>
    for RouterDataV2<
        VerifyWebhookSource,
        VerifyWebhookSourceFlowData,
        VerifyWebhookSourceRequestData,
        VerifyWebhookSourceResponseData,
    >
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PaypalSourceVerificationResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            response: Ok(VerifyWebhookSourceResponseData {
                verify_webhook_status: VerifyWebhookStatus::from(item.response.verification_status),
            }),
            ..item.router_data
        })
    }
}

#[derive(Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct PaypalOrderErrorResponse {
    pub name: Option<String>,
    pub message: String,
    pub debug_id: Option<String>,
    pub details: Option<Vec<OrderErrorDetails>>,
}

impl From<OrderErrorDetails> for ErrorCodeAndMessage {
    fn from(error: OrderErrorDetails) -> Self {
        Self {
            error_code: error.issue.to_string(),
            error_message: error.issue,
        }
    }
}

impl From<ErrorDetails> for ErrorCodeAndMessage {
    fn from(error: ErrorDetails) -> Self {
        Self {
            error_code: error.issue.to_string(),
            error_message: error.issue.to_string(),
        }
    }
}

fn get_paypal_error_message(error_code: &str) -> Option<&str> {
    match error_code {
        "00N7" | "RESPONSE_00N7" => Some("CVV2_FAILURE_POSSIBLE_RETRY_WITH_CVV."),
        "0390" | "RESPONSE_0390" => Some("ACCOUNT_NOT_FOUND."),
        "0500" | "RESPONSE_0500" => Some("DO_NOT_HONOR."),
        "0580" | "RESPONSE_0580" => Some("UNAUTHORIZED_TRANSACTION."),
        "0800" | "RESPONSE_0800" => Some("BAD_RESPONSE_REVERSAL_REQUIRED."),
        "0880" | "RESPONSE_0880" => Some("CRYPTOGRAPHIC_FAILURE."),
        "0890" | "RESPONSE_0890" => Some("UNACCEPTABLE_PIN."),
        "0960" | "RESPONSE_0960" => Some("SYSTEM_MALFUNCTION."),
        "0R00" | "RESPONSE_0R00" => Some("CANCELLED_PAYMENT."),
        "1000" | "RESPONSE_1000" => Some("PARTIAL_AUTHORIZATION."),
        "10BR" | "RESPONSE_10BR" => Some("ISSUER_REJECTED."),
        "1300" | "RESPONSE_1300" => Some("INVALID_DATA_FORMAT."),
        "1310" | "RESPONSE_1310" => Some("INVALID_AMOUNT."),
        "1312" | "RESPONSE_1312" => Some("INVALID_TRANSACTION_CARD_ISSUER_ACQUIRER."),
        "1317" | "RESPONSE_1317" => Some("INVALID_CAPTURE_DATE."),
        "1320" | "RESPONSE_1320" => Some("INVALID_CURRENCY_CODE."),
        "1330" | "RESPONSE_1330" => Some("INVALID_ACCOUNT."),
        "1335" | "RESPONSE_1335" => Some("INVALID_ACCOUNT_RECURRING."),
        "1340" | "RESPONSE_1340" => Some("INVALID_TERMINAL."),
        "1350" | "RESPONSE_1350" => Some("INVALID_MERCHANT."),
        "1352" | "RESPONSE_1352" => Some("RESTRICTED_OR_INACTIVE_ACCOUNT."),
        "1360" | "RESPONSE_1360" => Some("BAD_PROCESSING_CODE."),
        "1370" | "RESPONSE_1370" => Some("INVALID_MCC."),
        "1380" | "RESPONSE_1380" => Some("INVALID_EXPIRATION."),
        "1382" | "RESPONSE_1382" => Some("INVALID_CARD_VERIFICATION_VALUE."),
        "1384" | "RESPONSE_1384" => Some("INVALID_LIFE_CYCLE_OF_TRANSACTION."),
        "1390" | "RESPONSE_1390" => Some("INVALID_ORDER."),
        "1393" | "RESPONSE_1393" => Some("TRANSACTION_CANNOT_BE_COMPLETED."),
        "5100" | "RESPONSE_5100" => Some("GENERIC_DECLINE."),
        "5110" | "RESPONSE_5110" => Some("CVV2_FAILURE."),
        "5120" | "RESPONSE_5120" => Some("INSUFFICIENT_FUNDS."),
        "5130" | "RESPONSE_5130" => Some("INVALID_PIN."),
        "5135" | "RESPONSE_5135" => Some("DECLINED_PIN_TRY_EXCEEDED."),
        "5140" | "RESPONSE_5140" => Some("CARD_CLOSED."),
        "5150" | "RESPONSE_5150" => Some(
            "PICKUP_CARD_SPECIAL_CONDITIONS. Try using another card. Do not retry the same card.",
        ),
        "5160" | "RESPONSE_5160" => Some("UNAUTHORIZED_USER."),
        "5170" | "RESPONSE_5170" => Some("AVS_FAILURE."),
        "5180" | "RESPONSE_5180" => {
            Some("INVALID_OR_RESTRICTED_CARD. Try using another card. Do not retry the same card.")
        }
        "5190" | "RESPONSE_5190" => Some("SOFT_AVS."),
        "5200" | "RESPONSE_5200" => Some("DUPLICATE_TRANSACTION."),
        "5210" | "RESPONSE_5210" => Some("INVALID_TRANSACTION."),
        "5400" | "RESPONSE_5400" => Some("EXPIRED_CARD."),
        "5500" | "RESPONSE_5500" => Some("INCORRECT_PIN_REENTER."),
        "5650" | "RESPONSE_5650" => Some("DECLINED_SCA_REQUIRED."),
        "5700" | "RESPONSE_5700" => {
            Some("TRANSACTION_NOT_PERMITTED. Outside of scope of accepted business.")
        }
        "5710" | "RESPONSE_5710" => Some("TX_ATTEMPTS_EXCEED_LIMIT."),
        "5800" | "RESPONSE_5800" => Some("REVERSAL_REJECTED."),
        "5900" | "RESPONSE_5900" => Some("INVALID_ISSUE."),
        "5910" | "RESPONSE_5910" => Some("ISSUER_NOT_AVAILABLE_NOT_RETRIABLE."),
        "5920" | "RESPONSE_5920" => Some("ISSUER_NOT_AVAILABLE_RETRIABLE."),
        "5930" | "RESPONSE_5930" => Some("CARD_NOT_ACTIVATED."),
        "5950" | "RESPONSE_5950" => Some(
            "DECLINED_DUE_TO_UPDATED_ACCOUNT. External decline as an updated card has been issued.",
        ),
        "6300" | "RESPONSE_6300" => Some("ACCOUNT_NOT_ON_FILE."),
        "7700" | "RESPONSE_7700" => Some("ERROR_3DS."),
        "7710" | "RESPONSE_7710" => Some("AUTHENTICATION_FAILED."),
        "7800" | "RESPONSE_7800" => Some("BIN_ERROR."),
        "7900" | "RESPONSE_7900" => Some("PIN_ERROR."),
        "8000" | "RESPONSE_8000" => Some("PROCESSOR_SYSTEM_ERROR."),
        "8010" | "RESPONSE_8010" => Some("HOST_KEY_ERROR."),
        "8020" | "RESPONSE_8020" => Some("CONFIGURATION_ERROR."),
        "8030" | "RESPONSE_8030" => Some("UNSUPPORTED_OPERATION."),
        "8100" | "RESPONSE_8100" => Some("FATAL_COMMUNICATION_ERROR."),
        "8110" | "RESPONSE_8110" => Some("RETRIABLE_COMMUNICATION_ERROR."),
        "8220" | "RESPONSE_8220" => Some("SYSTEM_UNAVAILABLE."),
        "9100" | "RESPONSE_9100" => Some("DECLINED_PLEASE_RETRY. Retry."),
        "9500" | "RESPONSE_9500" => {
            Some("SUSPECTED_FRAUD. Try using another card. Do not retry the same card.")
        }
        "9510" | "RESPONSE_9510" => Some("SECURITY_VIOLATION."),
        "9520" | "RESPONSE_9520" => {
            Some("LOST_OR_STOLEN. Try using another card. Do not retry the same card.")
        }
        "9540" | "RESPONSE_9540" => Some("REFUSED_CARD."),
        "9600" | "RESPONSE_9600" => Some("UNRECOGNIZED_RESPONSE_CODE."),
        "PCNR" | "RESPONSE_PCNR" => Some("CONTINGENCIES_NOT_RESOLVED."),
        "PCVV" | "RESPONSE_PCVV" => Some("CVV_FAILURE."),
        "PP06" | "RESPONSE_PP06" => Some("ACCOUNT_CLOSED. A previously open account is now closed"),
        "PPRN" | "RESPONSE_PPRN" => Some("REATTEMPT_NOT_PERMITTED."),
        "PPAD" | "RESPONSE_PPAD" => Some("BILLING_ADDRESS."),
        "PPAB" | "RESPONSE_PPAB" => Some("ACCOUNT_BLOCKED_BY_ISSUER."),
        "PPAE" | "RESPONSE_PPAE" => Some("AMEX_DISABLED."),
        "PPAG" | "RESPONSE_PPAG" => Some("ADULT_GAMING_UNSUPPORTED."),
        "PPAI" | "RESPONSE_PPAI" => Some("AMOUNT_INCOMPATIBLE."),
        "PPAR" | "RESPONSE_PPAR" => Some("AUTH_RESULT."),
        "PPAU" | "RESPONSE_PPAU" => Some("MCC_CODE."),
        "PPAV" | "RESPONSE_PPAV" => Some("ARC_AVS."),
        "PPAX" | "RESPONSE_PPAX" => Some("AMOUNT_EXCEEDED."),
        "PPBG" | "RESPONSE_PPBG" => Some("BAD_GAMING."),
        "PPC2" | "RESPONSE_PPC2" => Some("ARC_CVV."),
        "PPCE" | "RESPONSE_PPCE" => Some("CE_REGISTRATION_INCOMPLETE."),
        "PPCO" | "RESPONSE_PPCO" => Some("COUNTRY."),
        "PPCR" | "RESPONSE_PPCR" => Some("CREDIT_ERROR."),
        "PPCT" | "RESPONSE_PPCT" => Some("CARD_TYPE_UNSUPPORTED."),
        "PPCU" | "RESPONSE_PPCU" => Some("CURRENCY_USED_INVALID."),
        "PPD3" | "RESPONSE_PPD3" => Some("SECURE_ERROR_3DS."),
        "PPDC" | "RESPONSE_PPDC" => Some("DCC_UNSUPPORTED."),
        "PPDI" | "RESPONSE_PPDI" => Some("DINERS_REJECT."),
        "PPDV" | "RESPONSE_PPDV" => Some("AUTH_MESSAGE."),
        "PPDT" | "RESPONSE_PPDT" => Some("DECLINE_THRESHOLD_BREACH."),
        "PPEF" | "RESPONSE_PPEF" => Some("EXPIRED_FUNDING_INSTRUMENT."),
        "PPEL" | "RESPONSE_PPEL" => Some("EXCEEDS_FREQUENCY_LIMIT."),
        "PPER" | "RESPONSE_PPER" => Some("INTERNAL_SYSTEM_ERROR."),
        "PPEX" | "RESPONSE_PPEX" => Some("EXPIRY_DATE."),
        "PPFE" | "RESPONSE_PPFE" => Some("FUNDING_SOURCE_ALREADY_EXISTS."),
        "PPFI" | "RESPONSE_PPFI" => Some("INVALID_FUNDING_INSTRUMENT."),
        "PPFR" | "RESPONSE_PPFR" => Some("RESTRICTED_FUNDING_INSTRUMENT."),
        "PPFV" | "RESPONSE_PPFV" => Some("FIELD_VALIDATION_FAILED."),
        "PPGR" | "RESPONSE_PPGR" => Some("GAMING_REFUND_ERROR."),
        "PPH1" | "RESPONSE_PPH1" => Some("H1_ERROR."),
        "PPIF" | "RESPONSE_PPIF" => Some("IDEMPOTENCY_FAILURE."),
        "PPII" | "RESPONSE_PPII" => Some("INVALID_INPUT_FAILURE."),
        "PPIM" | "RESPONSE_PPIM" => Some("ID_MISMATCH."),
        "PPIT" | "RESPONSE_PPIT" => Some("INVALID_TRACE_ID."),
        "PPLR" | "RESPONSE_PPLR" => Some("LATE_REVERSAL."),
        "PPLS" | "RESPONSE_PPLS" => Some("LARGE_STATUS_CODE."),
        "PPMB" | "RESPONSE_PPMB" => Some("MISSING_BUSINESS_RULE_OR_DATA."),
        "PPMC" | "RESPONSE_PPMC" => Some("BLOCKED_Mastercard."),
        "PPMD" | "RESPONSE_PPMD" => Some("DEPRECATED The PPMD value has been deprecated."),
        "PPNC" | "RESPONSE_PPNC" => Some("NOT_SUPPORTED_NRC."),
        "PPNL" | "RESPONSE_PPNL" => Some("EXCEEDS_NETWORK_FREQUENCY_LIMIT."),
        "PPNM" | "RESPONSE_PPNM" => Some("NO_MID_FOUND."),
        "PPNT" | "RESPONSE_PPNT" => Some("NETWORK_ERROR."),
        "PPPH" | "RESPONSE_PPPH" => Some("NO_PHONE_FOR_DCC_TRANSACTION."),
        "PPPI" | "RESPONSE_PPPI" => Some("INVALID_PRODUCT."),
        "PPPM" | "RESPONSE_PPPM" => Some("INVALID_PAYMENT_METHOD."),
        "PPQC" | "RESPONSE_PPQC" => Some("QUASI_CASH_UNSUPPORTED."),
        "PPRE" | "RESPONSE_PPRE" => Some("UNSUPPORT_REFUND_ON_PENDING_BC."),
        "PPRF" | "RESPONSE_PPRF" => Some("INVALID_PARENT_TRANSACTION_STATUS."),
        "PPRR" | "RESPONSE_PPRR" => Some("MERCHANT_NOT_REGISTERED."),
        "PPS0" | "RESPONSE_PPS0" => Some("BANKAUTH_ROW_MISMATCH."),
        "PPS1" | "RESPONSE_PPS1" => Some("BANKAUTH_ROW_SETTLED."),
        "PPS2" | "RESPONSE_PPS2" => Some("BANKAUTH_ROW_VOIDED."),
        "PPS3" | "RESPONSE_PPS3" => Some("BANKAUTH_EXPIRED."),
        "PPS4" | "RESPONSE_PPS4" => Some("CURRENCY_MISMATCH."),
        "PPS5" | "RESPONSE_PPS5" => Some("CREDITCARD_MISMATCH."),
        "PPS6" | "RESPONSE_PPS6" => Some("AMOUNT_MISMATCH."),
        "PPSC" | "RESPONSE_PPSC" => Some("ARC_SCORE."),
        "PPSD" | "RESPONSE_PPSD" => Some("STATUS_DESCRIPTION."),
        "PPSE" | "RESPONSE_PPSE" => Some("AMEX_DENIED."),
        "PPTE" | "RESPONSE_PPTE" => Some("VERIFICATION_TOKEN_EXPIRED."),
        "PPTF" | "RESPONSE_PPTF" => Some("INVALID_TRACE_REFERENCE."),
        "PPTI" | "RESPONSE_PPTI" => Some("INVALID_TRANSACTION_ID."),
        "PPTR" | "RESPONSE_PPTR" => Some("VERIFICATION_TOKEN_REVOKED."),
        "PPTT" | "RESPONSE_PPTT" => Some("TRANSACTION_TYPE_UNSUPPORTED."),
        "PPTV" | "RESPONSE_PPTV" => Some("INVALID_VERIFICATION_TOKEN."),
        "PPUA" | "RESPONSE_PPUA" => Some("USER_NOT_AUTHORIZED."),
        "PPUC" | "RESPONSE_PPUC" => Some("CURRENCY_CODE_UNSUPPORTED."),
        "PPUE" | "RESPONSE_PPUE" => Some("UNSUPPORT_ENTITY."),
        "PPUI" | "RESPONSE_PPUI" => Some("UNSUPPORT_INSTALLMENT."),
        "PPUP" | "RESPONSE_PPUP" => Some("UNSUPPORT_POS_FLAG."),
        "PPUR" | "RESPONSE_PPUR" => Some("UNSUPPORTED_REVERSAL."),
        "PPVC" | "RESPONSE_PPVC" => Some("VALIDATE_CURRENCY."),
        "PPVE" | "RESPONSE_PPVE" => Some("VALIDATION_ERROR."),
        "PPVT" | "RESPONSE_PPVT" => Some("VIRTUAL_TERMINAL_UNSUPPORTED."),
        _ => None,
    }
}

#[derive(Deserialize, Debug, Serialize)]
pub struct PaypalAccessTokenErrorResponse {
    pub error: String,
    pub error_description: String,
}

// ---- ClientAuthenticationToken flow types ----

/// PayPal client token request for SDK initialization.
/// PayPal's v1/identity/generate-token endpoint accepts an optional customer_id
/// and returns a client_token for the JS SDK. Passing customer_id scopes the
/// token to the customer and enables vault-related features.
#[derive(Debug, Serialize)]
pub struct PaypalClientAuthTokenRequest {
    /// Optional customer ID to scope the client token to a specific customer.
    /// When provided, enables vault-related features in the PayPal JS SDK.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub customer_id: Option<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaypalRouterData<
            RouterDataV2<
                ClientAuthenticationToken,
                MerchantAuthenticationFlowData,
                ClientAuthenticationTokenRequestData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PaypalClientAuthTokenRequest
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: PaypalRouterData<
            RouterDataV2<
                ClientAuthenticationToken,
                MerchantAuthenticationFlowData,
                ClientAuthenticationTokenRequestData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let customer_id = item
            .router_data
            .request
            .customer
            .as_ref()
            .and_then(|c| c.customer_id.as_ref())
            .map(|id| id.get_string_repr().to_string());

        Ok(Self { customer_id })
    }
}

/// PayPal client token response from v1/identity/generate-token.
#[derive(Debug, Deserialize, Serialize)]
pub struct PaypalClientAuthTokenResponse {
    pub client_token: String,
}

impl TryFrom<ResponseRouterData<PaypalClientAuthTokenResponse, Self>>
    for RouterDataV2<
        ClientAuthenticationToken,
        MerchantAuthenticationFlowData,
        ClientAuthenticationTokenRequestData,
        PaymentsResponseData,
    >
{
    type Error = Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PaypalClientAuthTokenResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;

        let session_data = ClientAuthenticationTokenData::Paypal(Box::new(
            PaypalClientAuthenticationResponseDomain {
                connector: "paypal".to_string(),
                session_token: response.client_token.clone(),
                sdk_next_action: SdkNextAction {
                    next_action: domain_types::connector_types::NextActionCall::Confirm,
                },
                client_token: Some(response.client_token),
                transaction_info: Some(PaypalTransactionInfoDomain {
                    flow: PaypalFlowDomain::Checkout,
                    currency_code: item.router_data.request.currency,
                    total_price: item.router_data.request.money.amount(),
                }),
            },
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
