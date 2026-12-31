use std::fmt::Debug;

use common_enums::{
    AttemptStatus, AuthenticationType, CaptureMethod, CardNetwork, Currency, RefundStatus,
};
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    pii::{Email, IpAddress},
    types::{MinorUnit, Money, StringMajorUnit},
};
use domain_types::{
    connector_flow::{Authorize, PSync, RSync, Refund},
    connector_types::{
        EventType, PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData, PaymentsSyncData,
        RawConnectorStatus, RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData,
        ResponseId,
    },
    errors::{
        ConnectorError, IntegrationError, IntegrationErrorContext,
        ResponseTransformationErrorContext, WebhookError,
    },
    payment_address::AddressDetails,
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes, RawCardNumber},
    router_data::{AsiapaySecureHashAlgorithm, ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_request_types::{
        AuthoriseIntegrityObject, PaymentSynIntegrityObject, RefundSyncIntegrityObject,
    },
    router_response_types::RedirectForm,
    utils::CardIssuer,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use super::{Asiapay, AsiapayAmountConvertor, AsiapayRouterData};
use crate::{
    connectors::macros::{ConvertBridgeResponse, FlowStatusMappingProbe},
    types::ResponseRouterData,
};

mod common;
mod psync;
mod refund;
mod rsync;
mod webhooks;

pub use common::*;
pub use psync::*;
pub use refund::*;
pub use rsync::*;
pub use webhooks::*;

// ============================================================================
// AUTHORIZE REQUEST (DPC, `payComp.jsp`, application/x-www-form-urlencoded)
// ============================================================================

/// AsiaPay `payType`: `N` = normal sale (automatic capture).
#[derive(Debug, Clone, Copy, Serialize)]
pub enum AsiapayPayType {
    N,
}

impl AsiapayPayType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::N => "N",
        }
    }
}

/// AsiaPay `lang`: language of the hosted payment page. The single-letter
/// codes are the gateway's wire values; request locales are mapped to them.
#[derive(Debug, Clone, Copy, Serialize)]
pub enum AsiapayLanguage {
    #[serde(rename = "E")]
    English,
    #[serde(rename = "C")]
    TraditionalChinese,
    #[serde(rename = "X")]
    SimplifiedChinese,
    #[serde(rename = "J")]
    Japanese,
    #[serde(rename = "T")]
    Thai,
    #[serde(rename = "F")]
    French,
    #[serde(rename = "G")]
    German,
    #[serde(rename = "R")]
    Russian,
    #[serde(rename = "S")]
    Spanish,
    #[serde(rename = "V")]
    Vietnamese,
}

impl AsiapayLanguage {
    /// Prefer the explicit request locale, then the browser language. AsiaPay
    /// affects presentation only, so missing or unrecognised locales fall back
    /// to English rather than rejecting the payment.
    fn from_request<T: PaymentMethodDataTypes>(request: &PaymentsAuthorizeData<T>) -> Self {
        let locale = request.locale.as_deref().or_else(|| {
            request
                .browser_info
                .as_ref()
                .and_then(|browser| browser.language.as_deref())
        });
        Self::from_locale(locale)
    }

    /// Accept AsiaPay's codes and common case-insensitive BCP-47-style tags.
    /// An unspecified Chinese script defaults to Simplified Chinese.
    fn from_locale(locale: Option<&str>) -> Self {
        let normalized = locale
            .map(str::trim)
            .unwrap_or_default()
            .replace('_', "-")
            .to_ascii_lowercase();
        let mut parts = normalized.split('-');
        let language = parts.next().unwrap_or_default();
        let region_or_script = parts.next();

        match (language, region_or_script) {
            ("c", _) => Self::TraditionalChinese,
            ("x", _) => Self::SimplifiedChinese,
            ("j" | "ja", _) => Self::Japanese,
            ("t" | "th", _) => Self::Thai,
            ("f" | "fr", _) => Self::French,
            ("g" | "de", _) => Self::German,
            ("r" | "ru", _) => Self::Russian,
            ("s" | "es", _) => Self::Spanish,
            ("v" | "vi", _) => Self::Vietnamese,
            ("zh", Some("hant" | "tw" | "hk" | "mo")) => Self::TraditionalChinese,
            ("zh", _) => Self::SimplifiedChinese,
            _ => Self::English,
        }
    }
}

/// AsiaPay `pMethod`: the card scheme the payment runs on, derived from the
/// UCS `CardNetwork` (not from raw BIN ranges).
#[derive(Debug, Clone, Copy, Serialize)]
pub enum AsiapayPaymentMethod {
    #[serde(rename = "VISA")]
    Visa,
    #[serde(rename = "Master")]
    Master,
    #[serde(rename = "Diners")]
    Diners,
    #[serde(rename = "JCB")]
    Jcb,
    #[serde(rename = "AMEX")]
    Amex,
    #[serde(rename = "UPOP")]
    UnionPay,
}

/// AsiaPay `threeDSTransType` (3DS 2.0 transaction type). Documented codes:
/// `01` = Goods/Service Purchase, `03` = Check Acceptance, `10` = Account
/// Funding, `11` = Quasi-Cash Transaction, `28` = Prepaid Activation and Load.
/// Only Goods/Service Purchase is used today.
#[derive(Debug, Clone, Copy, Serialize)]
pub enum AsiapayThreeDsTransType {
    #[serde(rename = "01")]
    GoodsServicePurchase,
}

/// DPC payment request posted to `{base}/eng/dPayment/payComp.jsp`.
/// serde renames match the wire parameter names exactly (the body is
/// URL-encoded from this struct).
#[derive(Debug, Serialize)]
pub struct AsiapayCardAuthorizeRequest<
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
> {
    #[serde(rename = "merchantId")]
    pub merchant_id: Secret<String>,
    #[serde(rename = "orderRef")]
    pub order_ref: String,
    pub amount: StringMajorUnit,
    #[serde(rename = "currCode")]
    pub curr_code: String,
    pub lang: AsiapayLanguage,
    #[serde(rename = "payType")]
    pub pay_type: AsiapayPayType,
    #[serde(rename = "pMethod", skip_serializing_if = "Option::is_none")]
    pub p_method: Option<AsiapayPaymentMethod>,
    #[serde(rename = "cardNo")]
    pub card_no: RawCardNumber<T>,
    #[serde(rename = "epMonth")]
    pub ep_month: Secret<String>,
    #[serde(rename = "epYear")]
    pub ep_year: Secret<String>,
    #[serde(rename = "securityCode")]
    pub security_code: Secret<String>,
    #[serde(rename = "cardHolder", skip_serializing_if = "Option::is_none")]
    pub card_holder: Option<Secret<String>>,
    #[serde(rename = "successUrl")]
    pub success_url: String,
    #[serde(rename = "failUrl")]
    pub fail_url: String,
    #[serde(rename = "errorUrl")]
    pub error_url: String,
    #[serde(rename = "secureHash")]
    pub secure_hash: String,
    // ----- optional block: sent only when the value exists -----
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remark: Option<String>,
    #[serde(rename = "cancelUrl", skip_serializing_if = "Option::is_none")]
    pub cancel_url: Option<String>,
    #[serde(rename = "billingFirstName", skip_serializing_if = "Option::is_none")]
    pub billing_first_name: Option<Secret<String>>,
    #[serde(rename = "billingLastName", skip_serializing_if = "Option::is_none")]
    pub billing_last_name: Option<Secret<String>>,
    #[serde(rename = "billingStreet1", skip_serializing_if = "Option::is_none")]
    pub billing_street1: Option<Secret<String>>,
    #[serde(rename = "billingStreet2", skip_serializing_if = "Option::is_none")]
    pub billing_street2: Option<Secret<String>>,
    #[serde(rename = "billingCity", skip_serializing_if = "Option::is_none")]
    pub billing_city: Option<Secret<String>>,
    #[serde(rename = "billingState", skip_serializing_if = "Option::is_none")]
    pub billing_state: Option<Secret<String>>,
    #[serde(rename = "billingPostalCode", skip_serializing_if = "Option::is_none")]
    pub billing_postal_code: Option<Secret<String>>,
    #[serde(rename = "billingCountry", skip_serializing_if = "Option::is_none")]
    pub billing_country: Option<String>,
    #[serde(rename = "billingEmail", skip_serializing_if = "Option::is_none")]
    pub billing_email: Option<Email>,
    #[serde(rename = "custIPAddress", skip_serializing_if = "Option::is_none")]
    pub cust_ip_address: Option<Secret<String, IpAddress>>,
    // ----- 3DS 2.0 block (sent only when resource_common_data.auth_type == ThreeDs) -----
    #[serde(rename = "threeDSTransType", skip_serializing_if = "Option::is_none")]
    pub three_ds_trans_type: Option<AsiapayThreeDsTransType>,
    #[serde(
        rename = "threeDSCustomerEmail",
        skip_serializing_if = "Option::is_none"
    )]
    pub three_ds_customer_email: Option<Email>,
    #[serde(
        rename = "threeDSMobilePhoneCountryCode",
        skip_serializing_if = "Option::is_none"
    )]
    pub three_ds_mobile_phone_country_code: Option<String>,
    #[serde(
        rename = "threeDSMobilePhoneNumber",
        skip_serializing_if = "Option::is_none"
    )]
    pub three_ds_mobile_phone_number: Option<Secret<String>>,
    #[serde(
        rename = "threeDSBillingCountryCode",
        skip_serializing_if = "Option::is_none"
    )]
    pub three_ds_billing_country_code: Option<String>,
    #[serde(
        rename = "threeDSBillingState",
        skip_serializing_if = "Option::is_none"
    )]
    pub three_ds_billing_state: Option<Secret<String>>,
    #[serde(rename = "threeDSBillingCity", skip_serializing_if = "Option::is_none")]
    pub three_ds_billing_city: Option<Secret<String>>,
    #[serde(
        rename = "threeDSBillingLine1",
        skip_serializing_if = "Option::is_none"
    )]
    pub three_ds_billing_line1: Option<Secret<String>>,
    #[serde(
        rename = "threeDSBillingLine2",
        skip_serializing_if = "Option::is_none"
    )]
    pub three_ds_billing_line2: Option<Secret<String>>,
    #[serde(
        rename = "threeDSBillingLine3",
        skip_serializing_if = "Option::is_none"
    )]
    pub three_ds_billing_line3: Option<Secret<String>>,
    #[serde(
        rename = "threeDSBillingPostalCode",
        skip_serializing_if = "Option::is_none"
    )]
    pub three_ds_billing_postal_code: Option<Secret<String>>,
    #[serde(
        rename = "threeDSShippingCountryCode",
        skip_serializing_if = "Option::is_none"
    )]
    pub three_ds_shipping_country_code: Option<String>,
    #[serde(
        rename = "threeDSShippingState",
        skip_serializing_if = "Option::is_none"
    )]
    pub three_ds_shipping_state: Option<Secret<String>>,
    #[serde(
        rename = "threeDSShippingCity",
        skip_serializing_if = "Option::is_none"
    )]
    pub three_ds_shipping_city: Option<Secret<String>>,
    #[serde(
        rename = "threeDSShippingLine1",
        skip_serializing_if = "Option::is_none"
    )]
    pub three_ds_shipping_line1: Option<Secret<String>>,
    #[serde(
        rename = "threeDSShippingLine2",
        skip_serializing_if = "Option::is_none"
    )]
    pub three_ds_shipping_line2: Option<Secret<String>>,
    #[serde(
        rename = "threeDSShippingLine3",
        skip_serializing_if = "Option::is_none"
    )]
    pub three_ds_shipping_line3: Option<Secret<String>>,
    #[serde(
        rename = "threeDSShippingPostalCode",
        skip_serializing_if = "Option::is_none"
    )]
    pub three_ds_shipping_postal_code: Option<Secret<String>>,
}

/// AsiaPay expects the 3DS state/city/lines/postal-code buckets split out of
/// an `AddressDetails`; `country` goes as the ISO 3166-1 numeric code (3-digit,
/// left-padded), NOT the alpha-2 code used by the plain billing block.
struct ThreeDsAddressParams {
    country_code: Option<String>,
    state: Option<Secret<String>>,
    city: Option<Secret<String>>,
    line1: Option<Secret<String>>,
    line2: Option<Secret<String>>,
    line3: Option<Secret<String>>,
    postal_code: Option<Secret<String>>,
}

impl ThreeDsAddressParams {
    fn from_address_details(details: &AddressDetails) -> Self {
        Self {
            country_code: details
                .country
                .map(|country| format!("{:03}", common_enums::CountryAlpha2::to_numeric(country))),
            state: details
                .state
                .as_ref()
                .and_then(|state| state.code_or_name().cloned()),
            city: details.city.clone(),
            line1: details.line1.clone(),
            line2: details.line2.clone(),
            line3: details.line3.clone(),
            postal_code: details.zip.clone(),
        }
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        AsiapayRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for AsiapayCardAuthorizeRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: AsiapayRouterData<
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

        let auth = AsiapayAuthType::try_from(&router_data.connector_config)?;

        let card =
            match &request.payment_method_data {
                PaymentMethodData::Card(card) => card,
                _ => return Err(IntegrationError::NotSupported {
                    message: "Only card payments are supported by asiapay".to_string(),
                    connector: "asiapay",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "The AsiaPay Card authorize request requires card payment data; \
                             LINE Pay uses a separate authorize request."
                                .to_string(),
                        ),
                        suggested_action: Some(
                            "Provide PaymentMethodData::Card for this request, or use LINE Pay \
                             through its supported flow. Other payment methods are not supported."
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                }
                .into()),
            };

        // pMethod: prefer the caller-provided card network. Callers that do
        // not send a network (Euler's raw-card path) fall back to PAN
        // inference via the shared `get_card_issuer` BIN table — stayed
        // consistent with the other connectors' use of that util. When the
        // issuer cannot be resolved (or isn't an AsiaPay-supported brand),
        // pMethod is OMITTED (it is optional per the DPC contract).
        let p_method = match &card.card_network {
            Some(CardNetwork::Visa) => Some(AsiapayPaymentMethod::Visa),
            Some(CardNetwork::Mastercard) => Some(AsiapayPaymentMethod::Master),
            Some(CardNetwork::DinersClub) => Some(AsiapayPaymentMethod::Diners),
            Some(CardNetwork::JCB) => Some(AsiapayPaymentMethod::Jcb),
            Some(CardNetwork::AmericanExpress) => Some(AsiapayPaymentMethod::Amex),
            Some(CardNetwork::UnionPay) => Some(AsiapayPaymentMethod::UnionPay),
            Some(other) => {
                return Err(IntegrationError::NotSupported {
                    message: format!(
                        "Card network {other:?} cannot be mapped to an asiapay pMethod \
                         (supported: VISA, Master, Diners, JCB, AMEX, UPOP)"
                    ),
                    connector: "asiapay",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "AsiaPay accepts Visa, Mastercard, Diners Club, JCB, American \
                             Express, and UnionPay. An explicitly supplied unsupported network \
                             is rejected rather than silently replaced; card-number inference \
                             is used only when the network is omitted."
                                .to_string(),
                        ),
                        suggested_action: Some(
                            "Use a supported card network, or verify the card details before \
                             retrying."
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                }
                .into())
            }
            None => match domain_types::utils::get_card_issuer(card.card_number.peek()) {
                Ok(CardIssuer::Visa) => Some(AsiapayPaymentMethod::Visa),
                Ok(CardIssuer::Master) => Some(AsiapayPaymentMethod::Master),
                Ok(CardIssuer::DinersClub) => Some(AsiapayPaymentMethod::Diners),
                Ok(CardIssuer::JCB) => Some(AsiapayPaymentMethod::Jcb),
                Ok(CardIssuer::AmericanExpress) => Some(AsiapayPaymentMethod::Amex),
                Ok(CardIssuer::UnionPay) => Some(AsiapayPaymentMethod::UnionPay),
                Ok(_) | Err(_) => None,
            },
        };

        // successUrl / failUrl / errorUrl (and cancelUrl) are all the UCS
        // connector return URL: AsiaPay drives the outcome through
        // successcode/prc/src on the redirect, not through different URLs.
        // The params are required by the DPC API, so the return URL is
        // required here.
        let return_url = request.get_router_return_url()?;

        let amount = AsiapayAmountConvertor::convert(&request.money)?;
        let curr_code = request.money.currency().iso_4217();
        let pay_type = AsiapayPayType::N;
        let order_ref = common.connector_request_reference_id.clone();

        // The amount signed into secureHash must be the exact wire string.
        let secure_hash = sign_payment_request(
            auth.merchant_id.peek(),
            &order_ref,
            curr_code,
            &amount.get_amount_as_string(),
            pay_type.as_str(),
            auth.secure_hash_secret.peek(),
            auth.secure_hash_algorithm,
        )?;

        let billing = common.get_optional_billing();
        let billing_details = billing.and_then(|address| address.address.as_ref());
        // Billing email: the billing address' own email wins, then the
        // payment-level customer email.
        let billing_email = billing
            .and_then(|address| address.email.clone())
            .or_else(|| request.email.clone());

        let is_three_ds = common.auth_type == AuthenticationType::ThreeDs;

        let (
            three_ds_trans_type,
            three_ds_customer_email,
            three_ds_mobile_phone_country_code,
            three_ds_mobile_phone_number,
            three_ds_billing,
            three_ds_shipping,
        ) = if is_three_ds {
            // Paired phone fields: either both keys or neither.
            let (mobile_cc, mobile_no) = request
                .customer
                .as_ref()
                .and_then(|customer| {
                    customer
                        .customer_phone_country_code
                        .clone()
                        .zip(customer.customer_phone_number.clone())
                })
                .map_or((None, None), |(cc, no)| {
                    (Some(cc.trim_start_matches('+').to_string()), Some(no))
                });

            let three_ds_billing = billing_details.map(ThreeDsAddressParams::from_address_details);
            let shipping_details = common
                .get_optional_shipping()
                .and_then(|address| address.address.as_ref());
            let three_ds_shipping =
                shipping_details.map(ThreeDsAddressParams::from_address_details);

            (
                Some(AsiapayThreeDsTransType::GoodsServicePurchase),
                request.get_optional_email(),
                mobile_cc,
                mobile_no,
                three_ds_billing,
                three_ds_shipping,
            )
        } else {
            (None, None, None, None, None, None)
        };

        Ok(Self {
            merchant_id: auth.merchant_id,
            order_ref,
            amount,
            curr_code: curr_code.to_string(),
            lang: AsiapayLanguage::from_request(request),
            pay_type,
            p_method,
            card_no: card.card_number.clone(),
            ep_month: card.get_card_expiry_month_2_digit()?,
            ep_year: card.get_expiry_year_4_digit(),
            security_code: card.card_cvc.clone(),
            card_holder: card
                .card_holder_name
                .clone()
                .or_else(|| request.get_optional_customer_name())
                .or_else(|| billing.and_then(|address| address.get_optional_full_name())),
            success_url: return_url.clone(),
            fail_url: return_url.clone(),
            error_url: return_url.clone(),
            secure_hash,
            remark: common.description.clone(),
            cancel_url: Some(return_url),
            billing_first_name: billing_details.and_then(|details| details.first_name.clone()),
            billing_last_name: billing_details.and_then(|details| details.last_name.clone()),
            billing_street1: billing_details.and_then(|details| details.line1.clone()),
            billing_street2: billing_details.and_then(|details| details.line2.clone()),
            billing_city: billing_details.and_then(|details| details.city.clone()),
            billing_state: billing_details.and_then(|details| {
                details
                    .state
                    .as_ref()
                    .and_then(|state| state.code_or_name().cloned())
            }),
            billing_postal_code: billing_details.and_then(|details| details.zip.clone()),
            billing_country: billing_details
                .and_then(|details| details.country)
                .map(|country| country.to_string()),
            billing_email,
            cust_ip_address: request.get_ip_address_as_optional(),
            three_ds_trans_type,
            three_ds_customer_email,
            three_ds_mobile_phone_country_code,
            three_ds_mobile_phone_number,
            three_ds_billing_country_code: three_ds_billing
                .as_ref()
                .and_then(|params| params.country_code.clone()),
            three_ds_billing_state: three_ds_billing
                .as_ref()
                .and_then(|params| params.state.clone()),
            three_ds_billing_city: three_ds_billing
                .as_ref()
                .and_then(|params| params.city.clone()),
            three_ds_billing_line1: three_ds_billing
                .as_ref()
                .and_then(|params| params.line1.clone()),
            three_ds_billing_line2: three_ds_billing
                .as_ref()
                .and_then(|params| params.line2.clone()),
            three_ds_billing_line3: three_ds_billing
                .as_ref()
                .and_then(|params| params.line3.clone()),
            three_ds_billing_postal_code: three_ds_billing
                .as_ref()
                .and_then(|params| params.postal_code.clone()),
            three_ds_shipping_country_code: three_ds_shipping
                .as_ref()
                .and_then(|params| params.country_code.clone()),
            three_ds_shipping_state: three_ds_shipping
                .as_ref()
                .and_then(|params| params.state.clone()),
            three_ds_shipping_city: three_ds_shipping
                .as_ref()
                .and_then(|params| params.city.clone()),
            three_ds_shipping_line1: three_ds_shipping
                .as_ref()
                .and_then(|params| params.line1.clone()),
            three_ds_shipping_line2: three_ds_shipping
                .as_ref()
                .and_then(|params| params.line2.clone()),
            three_ds_shipping_line3: three_ds_shipping
                .as_ref()
                .and_then(|params| params.line3.clone()),
            three_ds_shipping_postal_code: three_ds_shipping
                .as_ref()
                .and_then(|params| params.postal_code.clone()),
        })
    }
}

/// AsiaPay `payMethod` value for LINE Pay payments.
#[derive(Debug, Clone, Copy, Serialize)]
pub enum AsiapayLinePayMethod {
    #[serde(rename = "LINEPAY")]
    LinePay,
}

/// CPTB (Client Post Through Browser) payment request posted to
/// `{base}/eng/payment/payForm.jsp` for LINE Pay payments.
#[derive(Debug, Serialize)]
pub struct AsiapayLinePayAuthorizeRequest {
    #[serde(rename = "merchantId")]
    pub merchant_id: Secret<String>,
    #[serde(rename = "orderRef")]
    pub order_ref: String,
    pub amount: StringMajorUnit,
    #[serde(rename = "currCode")]
    pub curr_code: String,
    pub lang: AsiapayLanguage,
    #[serde(rename = "payType")]
    pub pay_type: AsiapayPayType,
    #[serde(rename = "payMethod")]
    pub pay_method: AsiapayLinePayMethod,
    #[serde(rename = "successUrl")]
    pub success_url: String,
    #[serde(rename = "failUrl")]
    pub fail_url: String,
    #[serde(rename = "errorUrl")]
    pub error_url: String,
    #[serde(rename = "cancelUrl")]
    pub cancel_url: String,
    #[serde(rename = "secureHash")]
    pub secure_hash: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remark: Option<String>,
}

/// Authorize request body — dispatches to the card DPC request or the LINE Pay
/// CPTB request based on the payment method data.
// Both variants are flat URL-encoded form bodies consumed immediately by
// serde_urlencoded. Boxing keeps the enum compact; Box is transparent to
// Serde, so no field names or wire values change.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum AsiapayAuthorizeRequest<
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
> {
    Card(Box<AsiapayCardAuthorizeRequest<T>>),
    LinePay(Box<AsiapayLinePayAuthorizeRequest>),
}

fn validate_authorize_sale_capture_method(
    capture_method: Option<CaptureMethod>,
) -> Result<(), error_stack::Report<IntegrationError>> {
    match capture_method {
        // An omitted method follows the framework default of automatic sale.
        None | Some(CaptureMethod::Automatic | CaptureMethod::SequentialAutomatic) => Ok(()),
        Some(method @ CaptureMethod::Manual)
        | Some(method @ CaptureMethod::ManualMultiple)
        | Some(method @ CaptureMethod::Scheduled) => Err(IntegrationError::NotSupported {
            message: format!(
                "asiapay Authorize is sale-only (payType=N); capture method {method:?} is not supported"
            ),
            connector: "asiapay",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "asiapay Card and LINE Pay native Authorize support only sale. Manual, \
                     ManualMultiple, and Scheduled require a separate authorization/capture \
                     flow, which this connector deliberately does not provide."
                        .to_string(),
                ),
                suggested_action: Some(
                    "Omit capture_method for framework-default automatic sale, or use Automatic \
                     or SequentialAutomatic."
                        .to_string(),
                ),
                doc_url: None,
            },
        }
        .into()),
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        AsiapayRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for AsiapayLinePayAuthorizeRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: AsiapayRouterData<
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
        let auth = AsiapayAuthType::try_from(&router_data.connector_config)?;

        let amount = AsiapayAmountConvertor::convert(&request.money)?;
        let curr_code = request.money.currency().iso_4217();
        let pay_type = AsiapayPayType::N;
        let order_ref = common.connector_request_reference_id.clone();
        let return_url = request.get_router_return_url()?;

        let secure_hash = sign_payment_request(
            auth.merchant_id.peek(),
            &order_ref,
            curr_code,
            &amount.get_amount_as_string(),
            pay_type.as_str(),
            auth.secure_hash_secret.peek(),
            auth.secure_hash_algorithm,
        )?;

        Ok(Self {
            merchant_id: auth.merchant_id,
            order_ref,
            amount,
            curr_code: curr_code.to_string(),
            lang: AsiapayLanguage::from_request(request),
            pay_type,
            pay_method: AsiapayLinePayMethod::LinePay,
            success_url: return_url.clone(),
            fail_url: return_url.clone(),
            error_url: return_url.clone(),
            cancel_url: return_url,
            secure_hash,
            remark: common.description.clone(),
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        AsiapayRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for AsiapayAuthorizeRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: AsiapayRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        validate_authorize_sale_capture_method(item.router_data.request.capture_method)?;

        match &item.router_data.request.payment_method_data {
            PaymentMethodData::Card(_) => {
                let card_req = AsiapayCardAuthorizeRequest::try_from(item)?;
                Ok(Self::Card(Box::new(card_req)))
            }
            PaymentMethodData::Wallet(wallet_data) => match wallet_data {
                domain_types::payment_method_data::WalletData::LinePayRedirect {} => Ok(
                    Self::LinePay(Box::new(AsiapayLinePayAuthorizeRequest::try_from(item)?)),
                ),
                _ => Err(IntegrationError::NotSupported {
                    message: "Wallet is not supported by asiapay".to_string(),
                    connector: "asiapay",
                    context: Default::default(),
                }
                .into()),
            },
            _ => Err(IntegrationError::NotSupported {
                message: "Only card and LINE Pay payments are supported by asiapay".to_string(),
                connector: "asiapay",
                context: Default::default(),
            }
            .into()),
        }
    }
}

// ============================================================================
// NATIVE AUTHORIZE RESPONSE (local auto-submit POST form)
// ============================================================================

type AsiapayAuthorizeRouterData<T> =
    RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>;

/// Build the existing typed and signed request through its established TryFrom
/// conversion path. The local flow invokes this once for request validation
/// and once for rendering; no outbound body is constructed.
fn build_authorize_request<
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
>(
    router_data: &AsiapayAuthorizeRouterData<T>,
) -> Result<AsiapayAuthorizeRequest<T>, error_stack::Report<IntegrationError>> {
    AsiapayAuthorizeRequest::try_from(AsiapayRouterData {
        connector: (*Asiapay::<T>::new()).clone(),
        router_data: router_data.clone(),
    })
}

/// The local macro calls this from build_request_v2. Keeping all payment
/// method, capture-method, credential, amount and return-url validation here
/// preserves IntegrationError as the request-side error category.
pub(crate) fn validate_authorize_request<
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
>(
    router_data: &AsiapayAuthorizeRouterData<T>,
) -> common_utils::errors::CustomResult<(), IntegrationError> {
    build_authorize_request(router_data).map(|_| ())
}

fn native_form_error(message: &'static str) -> error_stack::Report<ConnectorError> {
    error_stack::report!(ConnectorError::ResponseHandlingFailed {
        context: ResponseTransformationErrorContext {
            http_status_code: None,
            // Deliberately static: serialization/request errors and form values
            // can carry card, billing or credential material and must not be
            // copied into diagnostics.
            additional_context: Some(message.to_string()),
        },
    })
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    AsiapayAuthorizeRequest<T>
{
    fn order_ref(&self) -> &str {
        match self {
            Self::Card(request) => &request.order_ref,
            Self::LinePay(request) => &request.order_ref,
        }
    }

    fn endpoint_path(&self) -> &'static str {
        match self {
            Self::Card(_) => "/eng/dPayment/payComp.jsp",
            Self::LinePay(_) => "/eng/payment/payForm.jsp",
        }
    }

    /// Serialize exactly the fields the former URL-encoded outbound request
    /// contained, then turn those ordered pairs into hidden form inputs. This
    /// preserves Secret and StringMajorUnit wire representations without a
    /// second secret-specific serializer. No intermediate/request HTML is
    /// logged or attached to connector events.
    fn to_native_html(
        &self,
        configured_base_url: &str,
    ) -> Result<String, error_stack::Report<ConnectorError>> {
        let base_url = configured_base_url.trim().trim_end_matches('/');
        if base_url.is_empty() {
            return Err(native_form_error(
                "asiapay: connector base_url is empty; cannot render the native Authorize form",
            ));
        }

        let encoded_fields = serde_urlencoded::to_string(self).map_err(|_| {
            native_form_error("asiapay: failed to serialize the typed native Authorize form fields")
        })?;
        let form_fields = url::form_urlencoded::parse(encoded_fields.as_bytes())
            .into_owned()
            .collect::<Vec<_>>();
        let action = format!("{base_url}{}", self.endpoint_path());
        Ok(render_native_post_form(&action, &form_fields))
    }
}

/// Render a complete, compact POST document. Dynamic attributes all pass
/// through html_escape's double-quoted-attribute encoder, including the
/// action and field names; values are never inserted as raw markup.
fn render_native_post_form(action: &str, fields: &[(String, String)]) -> String {
    let mut inputs = String::new();
    for (name, value) in fields {
        inputs.push_str("<input type=\"hidden\" name=\"");
        inputs.push_str(html_escape::encode_double_quoted_attribute(name).as_ref());
        inputs.push_str("\" value=\"");
        inputs.push_str(html_escape::encode_double_quoted_attribute(value).as_ref());
        inputs.push_str("\">");
    }

    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>AsiaPay payment</title></head><body><form id=\"asiapay-payment-form\" action=\"{}\" method=\"post\">{}<noscript><button type=\"submit\">Continue to AsiaPay</button></noscript></form><script>document.getElementById(\"asiapay-payment-form\").submit();</script></body></html>",
        html_escape::encode_double_quoted_attribute(action),
        inputs
    )
}

/// All locally produced state in one value makes it difficult to update the
/// response while forgetting AuthenticationPending or request integrity.
pub(super) struct NativeAuthorizeResponse {
    status: AttemptStatus,
    integrity_object: AuthoriseIntegrityObject,
    pub(super) response: PaymentsResponseData,
}

pub(super) fn build_native_authorize_response(
    order_ref: String,
    html_data: String,
    amount: MinorUnit,
    currency: Currency,
) -> NativeAuthorizeResponse {
    NativeAuthorizeResponse {
        // UCS only created browser instructions. AsiaPay has not authoritatively
        // accepted or rejected anything yet; PSync/Data Feed reconciles it.
        status: AttemptStatus::AuthenticationPending,
        integrity_object: AuthoriseIntegrityObject { amount, currency },
        response: PaymentsResponseData::TransactionResponse {
            // PayRef does not exist until the browser completes payment. Do
            // not masquerade the merchant orderRef as a connector ID. PSync
            // falls back to connector_request_reference_id and supplies PayRef
            // once the gateway provides it.
            resource_id: ResponseId::NoResponseId,
            redirection_data: Some(Box::new(RedirectForm::Html { html_data })),
            connector_response_reference_id: Some(order_ref),
            connector_metadata: None,
            mandate_reference: None,
            network_txn_id: None,
            network_txn_link_id: None,
            incremental_authorization_allowed: None,
            splits: None,
            status_code: 200,
            payment_account_reference: None,
        },
    }
}

#[derive(Clone, Copy)]
enum NativeAuthorizeStatus {
    BrowserHandoff,
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    connector: Asiapay<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Asiapay),
    flow: Authorize,
    source: NativeAuthorizeStatus,
    mapping: |status| {
        NativeAuthorizeStatus::BrowserHandoff => non_terminal(AuthenticationPending),
    },
    runtime: {
        request: PaymentsAuthorizeData<T>,
        response: NativeAuthorizeResponse,
        source: |_common_data, _request, _response, _http_status_code| {
            Ok(NativeAuthorizeStatus::BrowserHandoff)
        },
    },
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<NativeAuthorizeResponse, Self>>
    for AsiapayAuthorizeRouterData<T>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<NativeAuthorizeResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let mut router_data = item.router_data;
        let native = item.response;
        router_data.resource_common_data.status = native.status;
        router_data.request.integrity_object = Some(native.integrity_object);
        router_data.response = Ok(native.response);
        Ok(router_data)
    }
}

pub(crate) fn handle_authorize_response<
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
>(
    data: &AsiapayAuthorizeRouterData<T>,
    // Never attach the generated HTML (which includes card/billing data for
    // DPC) to raw request/response diagnostics or event values.
    _event_builder: Option<&mut common_utils::events::Event>,
    _res: domain_types::router_response_types::Response,
) -> common_utils::errors::CustomResult<AsiapayAuthorizeRouterData<T>, ConnectorError> {
    let request = build_authorize_request(data).map_err(|_| {
        native_form_error(
            "asiapay: the validated Authorize request could not be reconstructed for native rendering",
        )
    })?;
    let order_ref = request.order_ref().to_string();
    let html_data =
        request.to_native_html(&data.resource_common_data.connectors.asiapay.base_url)?;
    let native = build_native_authorize_response(
        order_ref,
        html_data,
        data.request.money.amount(),
        data.request.money.currency(),
    );

    let probe = FlowStatusMappingProbe::<
        Asiapay<T>,
        Authorize,
        PaymentsAuthorizeData<T>,
        NativeAuthorizeResponse,
    >::new("Asiapay");
    (&probe).convert_bridge_response(
        ResponseRouterData {
            response: native,
            router_data: data.clone(),
            http_code: 200,
        },
        200,
    )
}
