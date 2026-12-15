use std::collections::HashMap;

use base64::Engine;
use common_enums::{
    AttemptStatus, AuthorizationStatus, CaptureMethod, Currency, FutureUsage, TransactionStatus,
};
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    types::{SemanticVersion, StringMajorUnit},
};
use domain_types::{
    connector_flow::{
        Authorize, Capture, IncrementalAuthorization, PSync, PostAuthenticate, PreAuthenticate,
        RSync, Refund, RepeatPayment, ServerAuthenticationToken, SetupMandate, Void, VoidPC,
    },
    connector_types::{
        EventType, MandateReference, MandateReferenceId, PaymentFlowData, PaymentVoidData,
        PaymentsAuthorizeData, PaymentsCancelPostCaptureData, PaymentsCaptureData,
        PaymentsIncrementalAuthorizationData, PaymentsPostAuthenticateData,
        PaymentsPreAuthenticateData, PaymentsResponseData, PaymentsSyncData, RefundFlowData,
        RefundSyncData, RefundsData, RefundsResponseData, RepeatPaymentData,
        ResponseId as DomainResponseId, ServerAuthenticationTokenRequestData,
        ServerAuthenticationTokenResponseData, SetupMandateRequestData,
    },
    errors::WebhookError,
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    payment_address::{AddressDetails, PaymentAddress},
    payment_method_data::{
        Card, GpayTokenizationData, PaymentMethodData, PaymentMethodDataTypes, RawCardNumber,
        WalletData,
    },
    router_data::{ConnectorSpecificConfig, ErrorResponse},
    router_data_v2::RouterDataV2,
    router_request_types::AuthenticationData,
    router_response_types::RedirectForm,
};
use error_stack::{report, ResultExt};
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret, WithoutType};
use serde::{de::Deserializer, Deserialize, Serialize};
use serde_with::skip_serializing_none;

use super::ElavonRouterData;
use crate::types::ResponseRouterData;
use domain_types::{
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    router_data::FlowStatus,
};

#[derive(Debug, Clone, Serialize)]
pub struct ElavonAuthType {
    pub(super) ssl_merchant_id: Secret<String>,
    pub(super) ssl_user_id: Secret<String>,
    pub(super) ssl_pin: Secret<String>,
    pub(super) ssl_vendor_id: Option<Secret<String>>,
}

impl TryFrom<&ConnectorSpecificConfig> for ElavonAuthType {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Elavon {
                ssl_merchant_id,
                ssl_user_id,
                ssl_pin,
                ssl_vendor_id,
                ..
            } => Ok(Self {
                ssl_merchant_id: ssl_merchant_id.clone(),
                ssl_user_id: ssl_user_id.clone(),
                ssl_pin: ssl_pin.clone(),
                ssl_vendor_id: ssl_vendor_id.clone(),
            }),
            _ => Err(report!(IntegrationError::FailedToObtainAuthType {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Expected ConnectorSpecificConfig::Elavon containing \
                         ssl_merchant_id, ssl_user_id, and ssl_pin"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })),
        }
    }
}
#[derive(Debug, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TransactionType {
    CcSale,
    CcAuthOnly,
    CcComplete,
    CcReturn,
    CcDelete,
    CcVoid,
    CcGetToken,
    TxnQuery,
}

impl Serialize for TransactionType {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let value = match self {
            Self::CcSale => "ccsale",
            Self::CcAuthOnly => "ccauthonly",
            Self::CcComplete => "cccomplete",
            Self::CcReturn => "ccreturn",
            Self::CcDelete => "ccdelete",
            Self::CcVoid => "ccvoid",
            Self::CcGetToken => "ccgettoken",
            Self::TxnQuery => "txnquery",
        };
        serializer.serialize_str(value)
    }
}

/// `ssl_cit_mit_cof_indicator`. Converge requires it whenever `ssl_token` is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum CofIndicator {
    /// Consumer initiated, credential on file (ad hoc)
    #[serde(rename = "C01")]
    ConsumerAdHoc,
    #[serde(rename = "M01")]
    MerchantUnscheduled,
    #[serde(rename = "M02")]
    MerchantStandingOrder,
    #[serde(rename = "M03")]
    MerchantSubscription,
    #[serde(rename = "M04")]
    MerchantInstallment,
    #[serde(rename = "M08")]
    MerchantResubmission,
}

impl From<Option<common_enums::MitCategory>> for CofIndicator {
    fn from(mit_category: Option<common_enums::MitCategory>) -> Self {
        match mit_category {
            None | Some(common_enums::MitCategory::Unscheduled) => Self::MerchantUnscheduled,
            Some(common_enums::MitCategory::Recurring) => Self::MerchantStandingOrder,
            Some(common_enums::MitCategory::Subscription) => Self::MerchantSubscription,
            Some(common_enums::MitCategory::Installment) => Self::MerchantInstallment,
            Some(common_enums::MitCategory::Resubmission) => Self::MerchantResubmission,
        }
    }
}

/// The Card Manager token, only when Converge reports it was stored (`ssl_token_response`
/// SUCCESS). A token with any other status cannot be charged later.
pub(super) fn get_saved_card_token(response: &PaymentResponse) -> Option<String> {
    (response.ssl_token_response.as_deref() == Some("SUCCESS"))
        .then(|| response.ssl_token.as_ref().map(|t| t.peek().to_string()))
        .flatten()
}

/// Converge's "retain and return" values from the card-saving payment. Its docs require
/// them on every later card-on-file payment; without them Converge links the MIT to some
/// other approval on the same token (one token per card, shared by every customer).
#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct ElavonMandateMetadata {
    pub ssl_ps2000_data: Option<String>,
    pub ssl_oar_data: Option<String>,
    pub ssl_approval_code: Option<String>,
}

pub(super) fn get_saved_card_mandate(response: &PaymentResponse) -> Option<MandateReference> {
    let metadata = ElavonMandateMetadata {
        ssl_ps2000_data: response.ssl_ps2000_data.clone(),
        ssl_oar_data: response.ssl_oar_data.clone(),
        ssl_approval_code: response.ssl_approval_code.clone(),
    };
    get_saved_card_token(response).map(|token| MandateReference {
        connector_mandate_id: Some(token),
        payment_method_id: None,
        connector_mandate_request_reference_id: None,
        mandate_metadata: (metadata.ssl_ps2000_data.is_some() || metadata.ssl_oar_data.is_some())
            .then(|| common_utils::pii::SecretSerdeValue::new(serde_json::json!(metadata))),
    })
}

/// Converge rejects the whole request (`5005 Field Character Limit Exceeded`) when a field is
/// over its documented length. Keep the tail, which holds the unique part of our IDs.
pub(super) fn fit_to_length(value: &str, max_chars: usize) -> String {
    let skip = value.chars().count().saturating_sub(max_chars);
    value.chars().skip(skip).collect()
}

const INVOICE_NUMBER_MAX_LENGTH: usize = 25;
const CUSTOMER_CODE_MAX_LENGTH: usize = 17;

/// Serializes a request as Converge's `<txn>` XML and wraps it in the `xmldata` form field.
fn to_xmldata<R: Serialize>(
    request: &R,
    flow: &str,
) -> Result<HashMap<String, Secret<String, WithoutType>>, error_stack::Report<IntegrationError>> {
    let xml = quick_xml::se::to_string_with_root("txn", request).map_err(|e| {
        report!(IntegrationError::RequestEncodingFailed {
            context: IntegrationErrorContext {
                additional_context: Some(format!(
                    "Failed to serialize Elavon {flow} request to XML: {e}"
                )),
                ..Default::default()
            },
        })
    })?;
    Ok(HashMap::from([(
        "xmldata".to_string(),
        Secret::<_, WithoutType>::new(xml),
    )]))
}

/// External 3DS results. Converge runs 3DS itself only through Elavon's browser SDK, so on
/// the XML API the authentication comes from a separate leg and is sent with the payment.
#[skip_serializing_none]
#[derive(Debug, Serialize)]
pub struct ElavonThreeDsFields {
    pub ssl_eci_ind: u8,
    pub ssl_3dsecure_value: Option<Secret<String>>,
    /// First digit of the 3DS message version.
    pub ssl_program_protocol: Option<u64>,
    pub ssl_dir_server_tran_id: Option<String>,
    pub ssl_3ds_server_trans_id: Option<String>,
    pub ssl_3ds_message_version: Option<String>,
    pub ssl_3ds_trans_status: Option<TransactionStatus>,
}

/// Converge accepts only 5 (authenticated), 6 (attempted) and 7 (not authenticated). Its
/// API reference maps 02/05 to 5 and 01/06 to 6, matching the schemes: Mastercard 02 and
/// Visa 05 are authenticated, Mastercard 01 and Visa 06 are attempted.
pub(super) fn get_converge_eci(
    eci: Option<&str>,
) -> Result<u8, error_stack::Report<IntegrationError>> {
    match eci.map(|eci| eci.trim().trim_start_matches('0')) {
        Some("2" | "5") => Ok(5),
        Some("1" | "6") => Ok(6),
        None | Some("" | "3" | "7") => Ok(7),
        Some(other) => Err(report!(IntegrationError::InvalidDataFormat {
            field_name: "authentication_data.eci",
            context: IntegrationErrorContext {
                additional_context: Some(format!(
                    "Elavon accepts ECI 02/05, 01/06 or 00/03/07 (sent as 5, 6 or 7); got {other}"
                )),
                ..Default::default()
            },
        })),
    }
}

fn get_three_ds_fields(
    authentication_data: Option<&AuthenticationData>,
    is_three_ds: bool,
) -> Result<Option<ElavonThreeDsFields>, error_stack::Report<IntegrationError>> {
    let Some(authentication_data) = authentication_data else {
        // A three_ds payment sent without results would go through unauthenticated.
        return if is_three_ds {
            Err(report!(IntegrationError::MissingRequiredField {
                field_name: "authentication_data",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "auth_type is three_ds but the request carries no 3DS authentication \
                         results. On the XML API, Elavon Converge takes the results of an \
                         authentication run elsewhere (cavv, eci, ds_trans_id, \
                         threeds_server_transaction_id, message_version, trans_status)."
                            .to_string(),
                    ),
                    ..Default::default()
                },
            }))
        } else {
            Ok(None)
        };
    };
    let message_version = authentication_data.message_version.as_ref();
    Ok(Some(ElavonThreeDsFields {
        ssl_eci_ind: get_converge_eci(authentication_data.eci.as_deref())?,
        ssl_3dsecure_value: authentication_data.cavv.clone(),
        ssl_program_protocol: message_version.map(|version| version.get_major()),
        ssl_dir_server_tran_id: authentication_data.ds_trans_id.clone(),
        ssl_3ds_server_trans_id: authentication_data.threeds_server_transaction_id.clone(),
        ssl_3ds_message_version: message_version.map(|version| version.to_string()),
        ssl_3ds_trans_status: authentication_data.trans_status.clone(),
    }))
}

#[skip_serializing_none]
#[derive(Debug, Serialize)]
pub struct CardPaymentRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    pub ssl_transaction_type: TransactionType,
    pub ssl_account_id: Secret<String>,
    pub ssl_user_id: Secret<String>,
    pub ssl_pin: Secret<String>,
    pub ssl_vendor_id: Option<Secret<String>>,
    pub ssl_amount: StringMajorUnit,
    pub ssl_card_number: RawCardNumber<T>,
    pub ssl_exp_date: Secret<String>,
    pub ssl_cvv2cvc2: Option<Secret<String>>,
    pub ssl_cvv2cvc2_indicator: Option<CvvIndicator>,
    pub ssl_first_name: Option<Secret<String>>,
    pub ssl_last_name: Option<Secret<String>>,
    pub ssl_email: Option<common_utils::pii::Email>,
    /// `Y` stores the card in Converge's Card Manager. Any other value is ignored
    /// silently: the payment approves and no token comes back.
    pub ssl_add_token: Option<&'static str>,
    pub ssl_get_token: Option<&'static str>,
    pub ssl_cit_mit_cof_indicator: Option<CofIndicator>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssl_transaction_currency: Option<Currency>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssl_avs_address: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssl_avs_zip: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssl_customer_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssl_invoice_number: Option<String>,
    #[serde(flatten)]
    pub three_ds: Option<ElavonThreeDsFields>,
}

/// `ccsale` or `ccauthonly` carrying an encrypted Google Pay payload, which Converge decrypts
/// itself.
#[skip_serializing_none]
#[derive(Debug, Serialize)]
pub struct WalletPaymentRequest {
    pub ssl_transaction_type: TransactionType,
    pub ssl_account_id: Secret<String>,
    pub ssl_user_id: Secret<String>,
    pub ssl_pin: Secret<String>,
    pub ssl_vendor_id: Option<Secret<String>>,
    pub ssl_amount: StringMajorUnit,
    pub ssl_transaction_source: &'static str,
    /// Google Pay `paymentData` JSON; `tokenizationData.token` stays a JSON string.
    pub ssl_google_pay: Secret<String>,
    pub ssl_email: Option<common_utils::pii::Email>,
    pub ssl_first_name: Option<Secret<String>>,
    pub ssl_last_name: Option<Secret<String>>,
    pub ssl_avs_address: Option<Secret<String>>,
    pub ssl_avs_zip: Option<Secret<String>>,
    pub ssl_customer_code: Option<String>,
    pub ssl_invoice_number: Option<String>,
    pub ssl_add_token: Option<&'static str>,
    pub ssl_get_token: Option<&'static str>,
    pub ssl_cit_mit_cof_indicator: Option<CofIndicator>,
    /// 3DS results run elsewhere, which Elavon recommends for `PAN_ONLY` Google Pay.
    #[serde(flatten)]
    pub three_ds: Option<ElavonThreeDsFields>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum ElavonPaymentsRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    Card(CardPaymentRequest<T>),
    Wallet(WalletPaymentRequest),
}

/// Elavon's wallet samples send `X_HPP`; the Google Pay schema requires a value.
/// `ssl_cvv2cvc2_indicator`: whether a card security code is sent.
/// <https://developer.elavon.com/products/xml-api/v1/supported-transaction-input-fields>
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CvvIndicator {
    Bypassed,
    Present,
}

impl CvvIndicator {
    fn from_card<T: PaymentMethodDataTypes>(card: &Card<T>) -> Self {
        if card.card_cvc.peek().is_empty() {
            Self::Bypassed
        } else {
            Self::Present
        }
    }
}

impl Serialize for CvvIndicator {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u8(match self {
            Self::Bypassed => 0,
            Self::Present => 1,
        })
    }
}

const WALLET_TRANSACTION_SOURCE: &str = "X_HPP";

fn elavon_wallet_not_supported(
    message: &str,
    reason: &str,
) -> error_stack::Report<IntegrationError> {
    report!(IntegrationError::NotSupported {
        message: message.to_string(),
        connector: "Elavon",
        context: IntegrationErrorContext {
            additional_context: Some(reason.to_string()),
            ..Default::default()
        },
    })
}

/// The Google Pay `PaymentData` object Converge reads from `ssl_google_pay`.
/// <https://developer.elavon.com/products/xml-api/v1/wallets>
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ElavonGooglePayPaymentData<'a> {
    api_version_minor: u8,
    api_version: u8,
    payment_method_data: ElavonGooglePayPaymentMethodData<'a>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ElavonGooglePayPaymentMethodData<'a> {
    description: &'a str,
    #[serde(rename = "type")]
    pm_type: &'a str,
    info: ElavonGooglePayCardInfo<'a>,
    tokenization_data: ElavonGooglePayTokenizationData<'a>,
}

#[skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ElavonGooglePayCardInfo<'a> {
    card_network: &'a str,
    card_details: &'a str,
    billing_address: Option<ElavonGooglePayBillingAddress>,
}

#[derive(Debug, Serialize)]
struct ElavonGooglePayTokenizationData<'a> {
    #[serde(rename = "type")]
    token_type: &'static str,
    token: &'a str,
}

/// Google Pay's `Address` object. Converge reads a Google Pay payment's address only from
/// here, not from `ssl_avs_address`/`ssl_avs_zip`: without `countryCode` it rejects the payment
/// with a bare `GooglePay` error, and AVS terminals also need `address1` and `postalCode`.
/// Hyperswitch moves Google's billing address into the payment's billing address, so it is
/// rebuilt from that. `sortingCode` is left out: Converge approves without it.
#[skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ElavonGooglePayBillingAddress {
    name: Option<Secret<String>>,
    address1: Option<Secret<String>>,
    address2: Option<Secret<String>>,
    address3: Option<Secret<String>>,
    locality: Option<Secret<String>>,
    administrative_area: Option<Secret<String>>,
    country_code: Option<common_enums::CountryAlpha2>,
    postal_code: Option<Secret<String>>,
}

impl From<&AddressDetails> for ElavonGooglePayBillingAddress {
    fn from(billing: &AddressDetails) -> Self {
        Self {
            name: billing.get_optional_full_name(),
            address1: billing.get_optional_line1(),
            address2: billing.get_optional_line2(),
            address3: billing.line3.clone(),
            locality: billing.get_optional_city(),
            administrative_area: billing.get_optional_state(),
            country_code: billing.get_optional_country(),
            postal_code: billing.get_optional_zip(),
        }
    }
}

/// Returns the `ssl_google_pay` payload. Converge decrypts Google Pay itself and has no field
/// for a pre-decrypted DPAN and cryptogram, so only the encrypted token passes.
pub(super) fn get_google_pay_payload(
    wallet: &WalletData,
    billing: Option<&AddressDetails>,
) -> Result<Secret<String>, error_stack::Report<IntegrationError>> {
    match wallet {
        WalletData::GooglePay(google_pay) => match &google_pay.tokenization_data {
            GpayTokenizationData::Encrypted(encrypted) => {
                let payment_data = ElavonGooglePayPaymentData {
                    api_version_minor: 0,
                    api_version: 2,
                    payment_method_data: ElavonGooglePayPaymentMethodData {
                        description: &google_pay.description,
                        pm_type: &google_pay.pm_type,
                        info: ElavonGooglePayCardInfo {
                            card_network: &google_pay.info.card_network,
                            card_details: &google_pay.info.card_details,
                            billing_address: billing.map(ElavonGooglePayBillingAddress::from),
                        },
                        tokenization_data: ElavonGooglePayTokenizationData {
                            token_type: "PAYMENT_GATEWAY",
                            token: &encrypted.token,
                        },
                    },
                };
                serde_json::to_string(&payment_data)
                    .map(Secret::new)
                    .change_context(IntegrationError::RequestEncodingFailed {
                        context: Default::default(),
                    })
            }
            GpayTokenizationData::Decrypted(_) => Err(elavon_wallet_not_supported(
                "Pre-decrypted Google Pay",
                "Converge decrypts Google Pay itself from `ssl_google_pay` and has no field \
                 for a pre-decrypted DPAN and cryptogram. Send the encrypted \
                 PAYMENT_GATEWAY token.",
            )),
        },
        _ => Err(report!(IntegrationError::NotImplemented(
            crate::utils::get_unimplemented_payment_method_error_message("Elavon"),
            Default::default()
        ))),
    }
}

fn get_avs_details_from_payment_address(
    payment_address: Option<&PaymentAddress>,
) -> (Option<Secret<String>>, Option<Secret<String>>) {
    payment_address
        .and_then(|addr| {
            addr.get_payment_billing()
                .as_ref()
                .and_then(|billing_api_address| {
                    billing_api_address
                        .address
                        .as_ref()
                        .map(|detailed_address| {
                            (detailed_address.line1.clone(), detailed_address.zip.clone())
                        })
                })
        })
        .unwrap_or((None, None))
}

/// `ssl_exp_date` in Converge's MMYY format.
fn get_card_exp_date<T: PaymentMethodDataTypes>(card: &Card<T>) -> Secret<String> {
    let exp_month = card.card_exp_month.peek().to_string();
    let formatted_exp_month = format!("{exp_month:0>2}");

    let exp_year = card.card_exp_year.peek().to_string();
    let formatted_exp_year = if exp_year.len() == 4 {
        &exp_year[2..]
    } else {
        &exp_year
    };
    Secret::new(format!("{formatted_exp_month}{formatted_exp_year}"))
}

/// Billing first/last name, falling back to a split of the card holder name.
fn get_first_and_last_name<T: PaymentMethodDataTypes>(
    common: &PaymentFlowData,
    card: &Card<T>,
) -> (Option<Secret<String>>, Option<Secret<String>>) {
    let (holder_first, holder_last) =
        domain_types::utils::split_full_name(card.card_holder_name.clone());
    (
        common.get_optional_billing_first_name().or(holder_first),
        common.get_optional_billing_last_name().or(holder_last),
    )
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for ElavonPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: ElavonRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        match item.router_data.request.payment_method_data.clone() {
            PaymentMethodData::Card(ref card) => {
                let router_data = item.router_data.clone();
                let request_data = &router_data.request;
                let auth_type = ElavonAuthType::try_from(&router_data.connector_config)?;

                let transaction_type = match request_data.capture_method {
                    Some(CaptureMethod::Manual) => TransactionType::CcAuthOnly,
                    Some(CaptureMethod::Automatic) => TransactionType::CcSale,
                    None => TransactionType::CcSale,
                    Some(other_capture_method) => {
                        Err(report!(IntegrationError::FlowNotSupported {
                            flow: format!("Capture method: {other_capture_method:?}"),
                            connector: "Elavon".to_string(),
                            context: IntegrationErrorContext {
                                additional_context: Some(
                                    "Elavon Authorize supports Automatic (ccsale) and \
                                     Manual (ccauthonly) capture methods only"
                                        .to_string(),
                                ),
                                ..Default::default()
                            },
                        }))?
                    }
                };

                let (avs_address, avs_zip) = get_avs_details_from_payment_address(Some(
                    &router_data.resource_common_data.address,
                ));

                let cvv_indicator = Some(CvvIndicator::from_card(card));

                let customer_id_str = request_data
                    .customer_id
                    .as_ref()
                    .map(|c| fit_to_length(c.get_string_repr(), CUSTOMER_CODE_MAX_LENGTH));

                let save_card = matches!(
                    request_data.setup_future_usage,
                    Some(FutureUsage::OnSession | FutureUsage::OffSession)
                );
                let save_flag = save_card.then_some("Y");
                // Saving the card, or paying with one saved earlier, is a consumer-initiated
                // credential-on-file payment.
                let cof_indicator = (save_card || request_data.is_stored_credential == Some(true))
                    .then_some(CofIndicator::ConsumerAdHoc);

                let common = &router_data.resource_common_data;
                let (first_name, last_name) = get_first_and_last_name(common, card);

                let amount = item
                    .connector
                    .amount_converter
                    .convert(&request_data.money)
                    .change_context(IntegrationError::AmountConversionFailed {
                        context: IntegrationErrorContext {
                            additional_context: Some(format!(
                                "Failed to convert minor amount {} {} to major unit \
                                 for Elavon Authorize request",
                                request_data.money.amount(),
                                request_data.currency
                            )),
                            ..Default::default()
                        },
                    })?;
                let card_req = CardPaymentRequest {
                    ssl_transaction_type: transaction_type,
                    ssl_account_id: auth_type.ssl_merchant_id.clone(),
                    ssl_user_id: auth_type.ssl_user_id.clone(),
                    ssl_pin: auth_type.ssl_pin.clone(),
                    ssl_vendor_id: auth_type.ssl_vendor_id.clone(),
                    ssl_amount: amount,
                    ssl_card_number: card.card_number.clone(),
                    ssl_exp_date: get_card_exp_date(card),
                    ssl_cvv2cvc2: Some(card.card_cvc.clone()),
                    ssl_cvv2cvc2_indicator: cvv_indicator,
                    ssl_first_name: first_name,
                    ssl_last_name: last_name,
                    ssl_email: request_data.email.clone(),
                    ssl_add_token: save_flag,
                    ssl_get_token: save_flag,
                    ssl_cit_mit_cof_indicator: cof_indicator,
                    ssl_transaction_currency: request_data
                        .connector_feature_data
                        .as_ref()
                        .and_then(|d| d.peek().get("multi_currency_enabled"))
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false)
                        .then_some(request_data.currency),
                    ssl_avs_address: avs_address,
                    ssl_avs_zip: avs_zip,
                    ssl_customer_code: customer_id_str,
                    ssl_invoice_number: Some(fit_to_length(
                        &common.connector_request_reference_id,
                        INVOICE_NUMBER_MAX_LENGTH,
                    )),
                    three_ds: get_three_ds_fields(
                        request_data.authentication_data.as_ref(),
                        common.is_three_ds(),
                    )?,
                };
                tracing::debug!(?card_req, "Elavon Card Payment Request");
                Ok(Self::Card(card_req))
            }
            PaymentMethodData::Wallet(ref wallet) => {
                let router_data = &item.router_data;
                let request_data = &router_data.request;
                let billing = router_data
                    .resource_common_data
                    .address
                    .get_payment_billing()
                    .as_ref()
                    .and_then(|billing| billing.address.as_ref());
                let google_pay = get_google_pay_payload(wallet, billing)?;

                let transaction_type = match request_data.capture_method {
                    Some(CaptureMethod::Automatic) | None => TransactionType::CcSale,
                    Some(CaptureMethod::Manual) => TransactionType::CcAuthOnly,
                    Some(other_capture_method) => {
                        Err(report!(IntegrationError::FlowNotSupported {
                            flow: format!("Capture method: {other_capture_method:?}"),
                            connector: "Elavon".to_string(),
                            context: IntegrationErrorContext {
                                additional_context: Some(
                                    "Elavon Google Pay payments support Automatic (ccsale) \
                                     and Manual (ccauthonly) capture"
                                        .to_string(),
                                ),
                                ..Default::default()
                            },
                        }))?
                    }
                };
                let save_card = matches!(
                    request_data.setup_future_usage,
                    Some(FutureUsage::OnSession | FutureUsage::OffSession)
                );
                let save_flag = save_card.then_some("Y");

                let auth_type = ElavonAuthType::try_from(&router_data.connector_config)?;
                let common = &router_data.resource_common_data;
                let (avs_address, avs_zip) =
                    get_avs_details_from_payment_address(Some(&common.address));
                let amount = item
                    .connector
                    .amount_converter
                    .convert(&request_data.money)
                    .change_context(IntegrationError::AmountConversionFailed {
                        context: IntegrationErrorContext {
                            additional_context: Some(format!(
                                "Failed to convert minor amount {} {} to major unit \
                                 for Elavon Authorize request",
                                request_data.money.amount(),
                                request_data.currency
                            )),
                            ..Default::default()
                        },
                    })?;

                // Never log this request: it carries the wallet payload.
                Ok(Self::Wallet(WalletPaymentRequest {
                    ssl_transaction_type: transaction_type,
                    ssl_account_id: auth_type.ssl_merchant_id,
                    ssl_user_id: auth_type.ssl_user_id,
                    ssl_pin: auth_type.ssl_pin,
                    ssl_vendor_id: auth_type.ssl_vendor_id,
                    ssl_amount: amount,
                    ssl_transaction_source: WALLET_TRANSACTION_SOURCE,
                    ssl_google_pay: google_pay,
                    ssl_email: request_data.email.clone(),
                    ssl_first_name: common.get_optional_billing_first_name(),
                    ssl_last_name: common.get_optional_billing_last_name(),
                    ssl_avs_address: avs_address,
                    ssl_avs_zip: avs_zip,
                    ssl_customer_code: request_data
                        .customer_id
                        .as_ref()
                        .map(|c| fit_to_length(c.get_string_repr(), CUSTOMER_CODE_MAX_LENGTH)),
                    ssl_invoice_number: Some(fit_to_length(
                        &common.connector_request_reference_id,
                        INVOICE_NUMBER_MAX_LENGTH,
                    )),
                    ssl_add_token: save_flag,
                    ssl_get_token: save_flag,
                    ssl_cit_mit_cof_indicator: save_card.then_some(CofIndicator::ConsumerAdHoc),
                    // Sent when the caller supplies results; not required for three_ds, because
                    // Converge decrypts the token and the PAN never reaches a 3DS leg here.
                    three_ds: get_three_ds_fields(
                        request_data.authentication_data.as_ref(),
                        false,
                    )?,
                }))
            }
            _ => Err(report!(IntegrationError::NotImplemented(
                "Only card payments are supported for Elavon".to_string(),
                Default::default()
            ))),
        }
    }
}

// Define structs to hold the XML request and response formats
#[derive(Debug, Serialize)]
pub struct XMLElavonRequest(pub HashMap<String, Secret<String, WithoutType>>);

// Define a dedicated type for PSync XML requests
#[derive(Debug, Serialize)]
pub struct XMLPSyncRequest(pub HashMap<String, Secret<String, WithoutType>>);

// Define dedicated types for Capture, Refund, and RSync XML requests
#[derive(Debug, Serialize)]
pub struct XMLCaptureRequest(pub HashMap<String, Secret<String, WithoutType>>);

#[derive(Debug, Serialize)]
pub struct XMLVoidRequest(pub HashMap<String, Secret<String, WithoutType>>);

#[derive(Debug, Serialize)]
pub struct XMLVoidPCRequest(pub HashMap<String, Secret<String, WithoutType>>);

#[derive(Debug, Serialize)]
pub struct XMLRefundRequest(pub HashMap<String, Secret<String, WithoutType>>);

#[derive(Debug, Serialize)]
pub struct XMLRSyncRequest(pub HashMap<String, Secret<String, WithoutType>>);

// TryFrom implementation to convert from the router data to XMLElavonRequest
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for XMLElavonRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        data: ElavonRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        // Instead of using request_body which could cause a recursive call,
        // directly create the ElavonPaymentsRequest from data directly
        let request = ElavonPaymentsRequest::try_from(data)
            .attach_printable("Failed to create ElavonPaymentsRequest from ElavonRouterData")?;
        to_xmldata(&request, "Authorize (ccsale/ccauthonly)").map(Self)
    }
}

// TryFrom implementation for PSync flow using XMLPSyncRequest
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for XMLPSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        data: ElavonRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        // Direct implementation to avoid recursive calls
        let request = SyncRequest::try_from(&data.router_data)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Failed to build SyncRequest (txnquery) for Elavon PSync flow".to_string(),
                    ),
                    ..Default::default()
                },
            })
            .attach_printable("Failed to create SyncRequest from RouterData")?;
        to_xmldata(&request, "PSync (txnquery)").map(Self)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum SslResult {
    #[serde(rename = "0")]
    Approved,
    #[serde(rename = "1")]
    Declined,
    Other(String),
}

impl TryFrom<String> for SslResult {
    type Error = ConnectorError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        match value.as_str() {
            "0" => Ok(Self::Approved),
            "1" => Ok(Self::Declined),
            _ => Ok(Self::Other(value)),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaymentResponse {
    pub ssl_result: SslResult,
    pub ssl_txn_id: String,
    pub ssl_result_message: String,
    pub ssl_token: Option<Secret<String>>,
    pub ssl_approval_code: Option<String>,
    pub ssl_transaction_type: Option<String>,
    pub ssl_cvv2_response: Option<Secret<String>>,
    pub ssl_avs_response: Option<String>,
    pub ssl_token_response: Option<String>,
    pub ssl_ps2000_data: Option<String>,
    pub ssl_oar_data: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElavonErrorResponse {
    pub error_code: Option<String>,
    pub error_message: String,
    pub error_name: Option<String>,
    pub ssl_txn_id: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ElavonResult {
    Success(PaymentResponse),
    Error(ElavonErrorResponse),
}

#[derive(Debug, Clone, Serialize)]
pub struct ElavonPaymentsResponse {
    pub result: ElavonResult,
}

// ---------------------------------------------------------------------------
// Shared XML response shape — used by every payment/capture/refund deserialization.
// All fields are optional: `#[serde(default)]` at struct level fills any missing
// field with `None` via the derived `Default`.
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
#[serde(rename = "txn", default)]
pub struct ElavonXmlResponse {
    #[serde(rename = "errorCode")]
    pub error_code: Option<String>,
    #[serde(rename = "errorMessage")]
    pub error_message: Option<String>,
    #[serde(rename = "errorName")]
    pub error_name: Option<String>,
    pub ssl_result: Option<String>,
    pub ssl_txn_id: Option<String>,
    pub ssl_result_message: Option<String>,
    pub ssl_token: Option<Secret<String>>,
    pub ssl_token_response: Option<Secret<String>>,
    pub ssl_approval_code: Option<String>,
    pub ssl_transaction_type: Option<String>,
    pub ssl_cvv2_response: Option<Secret<String>>,
    pub ssl_avs_response: Option<String>,
    pub ssl_ps2000_data: Option<String>,
    pub ssl_oar_data: Option<String>,
}

/// Convert a flat XML response into a typed `ElavonResult`.
///
/// Three recognised shapes:
/// - `ssl_result == "0"` → success; `ssl_txn_id` and `ssl_result_message` are required.
/// - `error_message` present (any `ssl_result`) → gateway-level error.
/// - `ssl_result` present but not `"0"`, no `error_message` → processor decline.
pub fn xml_response_into_elavon_result<E: serde::de::Error>(
    flat: ElavonXmlResponse,
) -> Result<ElavonResult, E> {
    let ElavonXmlResponse {
        error_code,
        error_message,
        error_name,
        ssl_result,
        ssl_txn_id,
        ssl_result_message,
        ssl_token,
        ssl_token_response,
        ssl_approval_code,
        ssl_transaction_type,
        ssl_cvv2_response,
        ssl_avs_response,
        ssl_ps2000_data,
        ssl_oar_data,
    } = flat;

    match (ssl_result.as_deref(), error_message) {
        (Some("0"), _) => Ok(ElavonResult::Success(PaymentResponse {
            ssl_result: SslResult::Approved,
            ssl_txn_id: ssl_txn_id.ok_or_else(|| E::missing_field("ssl_txn_id"))?,
            ssl_result_message: ssl_result_message
                .ok_or_else(|| E::missing_field("ssl_result_message"))?,
            ssl_token,
            ssl_approval_code,
            ssl_transaction_type,
            ssl_cvv2_response,
            ssl_avs_response,
            ssl_token_response: ssl_token_response.map(|s| s.expose()),
            ssl_ps2000_data,
            ssl_oar_data,
        })),
        (_, Some(error_message)) => Ok(ElavonResult::Error(ElavonErrorResponse {
            error_code: error_code.or(ssl_result),
            error_message,
            error_name,
            ssl_txn_id,
        })),
        (Some(_), None) => Ok(ElavonResult::Error(ElavonErrorResponse {
            error_code: ssl_result,
            error_message: ssl_result_message
                .unwrap_or_else(|| "Transaction resulted in an error".to_string()),
            error_name: None,
            ssl_txn_id,
        })),
        (None, None) => Err(E::custom(
            "Invalid response from Elavon: cannot determine success or error state, \
             missing both ssl_result and error_message",
        )),
    }
}

// Create distinct response types for Capture and Refund to avoid templating conflicts
#[derive(Debug, Clone, Serialize)]
pub struct ElavonCaptureResponse {
    pub result: ElavonResult,
}

#[derive(Debug, Clone, Serialize)]
pub struct ElavonVoidResponse {
    pub result: ElavonResult,
}

#[derive(Debug, Clone, Serialize)]
pub struct ElavonRefundResponse {
    pub result: ElavonResult,
}

// Implement deserialization for all response types via the shared helper.
impl<'de> Deserialize<'de> for ElavonPaymentsResponse {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        xml_response_into_elavon_result(ElavonXmlResponse::deserialize(deserializer)?)
            .map(|result| Self { result })
    }
}

impl<'de> Deserialize<'de> for ElavonCaptureResponse {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        xml_response_into_elavon_result(ElavonXmlResponse::deserialize(deserializer)?)
            .map(|result| Self { result })
    }
}

impl<'de> Deserialize<'de> for ElavonVoidResponse {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        xml_response_into_elavon_result(ElavonXmlResponse::deserialize(deserializer)?)
            .map(|result| Self { result })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ElavonVoidPCResponse {
    pub result: ElavonResult,
}

impl<'de> Deserialize<'de> for ElavonVoidPCResponse {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        xml_response_into_elavon_result(ElavonXmlResponse::deserialize(deserializer)?)
            .map(|result| Self { result })
    }
}

impl<'de> Deserialize<'de> for ElavonRefundResponse {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        xml_response_into_elavon_result(ElavonXmlResponse::deserialize(deserializer)?)
            .map(|result| Self { result })
    }
}

pub fn get_elavon_attempt_status(
    elavon_result: &ElavonResult,
    http_code: u16,
) -> (AttemptStatus, Option<ErrorResponse>) {
    match elavon_result {
        ElavonResult::Success(payment_response) => {
            let status = match payment_response.ssl_transaction_type.as_deref() {
                Some("ccauthonly") | Some("AUTHONLY") => AttemptStatus::Authorized,
                Some("ccsale") | Some("cccomplete") | Some("SALE") | Some("COMPLETE") => {
                    AttemptStatus::Charged
                }
                _ => match payment_response.ssl_result {
                    SslResult::Approved => AttemptStatus::Charged,
                    _ => AttemptStatus::Failure,
                },
            };
            (status, None)
        }
        ElavonResult::Error(error_resp) => (
            AttemptStatus::Failure,
            Some(ErrorResponse {
                status_code: http_code,
                code: error_resp
                    .error_code
                    .clone()
                    .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                message: error_resp.error_message.clone(),
                reason: error_resp.error_name.clone(),
                attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                connector_transaction_id: error_resp.ssl_txn_id.clone(),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            }),
        ),
    }
}

impl<
        F,
        T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize + Serialize,
    > TryFrom<ResponseRouterData<ElavonPaymentsResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        value: ResponseRouterData<ElavonPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = value;

        // Log the response for debugging
        tracing::info!(response=?response, "Processing Elavon response");

        let (attempt_status, error_response) =
            get_elavon_attempt_status(&response.result, http_code);

        let payments_response_data = match (&response.result, error_response) {
            (ElavonResult::Success(payment_resp_struct), None) => {
                let mandate_reference = get_saved_card_mandate(payment_resp_struct).map(Box::new);
                if mandate_reference.is_none()
                    && matches!(
                        router_data.request.setup_future_usage,
                        Some(FutureUsage::OnSession | FutureUsage::OffSession)
                    )
                {
                    tracing::warn!(
                        ssl_token_response = ?payment_resp_struct.ssl_token_response,
                        "Elavon approved the payment but did not save the card; it cannot be used for MIT"
                    );
                }
                Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: DomainResponseId::ConnectorTransactionId(
                        payment_resp_struct.ssl_txn_id.clone(),
                    ),
                    redirection_data: None,
                    connector_metadata: None,
                    // `ssl_approval_code` is the issuer's approval code, not a network
                    // transaction ID; reporting it as one lets it be replayed as an NTID.
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: payment_resp_struct.ssl_approval_code.clone(),
                    // A ccauthonly can be extended by a later ccauthonly on its ssl_txn_id.
                    incremental_authorization_allowed: (attempt_status
                        == AttemptStatus::Authorized)
                        .then_some(true),
                    mandate_reference,
                    status_code: http_code,
                    splits: None,
                    payment_account_reference: None,
                })
            }
            (_, Some(err_resp)) => Err(err_resp),
            (ElavonResult::Error(error_payload), None) => Err(ErrorResponse {
                status_code: http_code,
                code: error_payload
                    .error_code
                    .clone()
                    .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                message: error_payload.error_message.clone(),
                reason: error_payload.error_name.clone(),
                attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                connector_transaction_id: error_payload.ssl_txn_id.clone(),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            }),
        };

        Ok(Self {
            response: payments_response_data,
            resource_common_data: PaymentFlowData {
                status: attempt_status,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename = "txn")]
pub struct SyncRequest {
    pub ssl_transaction_type: TransactionType,
    pub ssl_account_id: Secret<String>,
    pub ssl_user_id: Secret<String>,
    pub ssl_pin: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssl_vendor_id: Option<Secret<String>>,
    pub ssl_txn_id: String,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for SyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: ElavonRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::try_from(&item.router_data)
    }
}

impl TryFrom<&RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>>
    for SyncRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        router_data: &RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
    ) -> Result<Self, Self::Error> {
        let request_data = &router_data.request;
        let auth_type = ElavonAuthType::try_from(&router_data.connector_config)?;

        let connector_txn_id = match &request_data.connector_transaction_id {
            DomainResponseId::ConnectorTransactionId(id) => id.clone(),

            _ => {
                return Err(report!(IntegrationError::MissingConnectorTransactionID {
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Elavon PSync (txnquery) requires a ConnectorTransactionId; \
                             NoConnectorTransactionId and ForeignTransactionId are not supported"
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                }))
                .attach_printable("Missing connector_transaction_id for Elavon PSync")
            }
        };

        Ok(Self {
            ssl_transaction_type: TransactionType::TxnQuery,
            ssl_account_id: auth_type.ssl_merchant_id,
            ssl_user_id: auth_type.ssl_user_id,
            ssl_pin: auth_type.ssl_pin,
            ssl_vendor_id: auth_type.ssl_vendor_id,
            ssl_txn_id: connector_txn_id,
        })
    }
}

#[skip_serializing_none]
#[derive(Debug, Serialize)]
pub struct ElavonCaptureRequest {
    pub ssl_transaction_type: TransactionType,
    pub ssl_account_id: Secret<String>,
    pub ssl_user_id: Secret<String>,
    pub ssl_pin: Secret<String>,
    pub ssl_vendor_id: Option<Secret<String>>,
    pub ssl_amount: StringMajorUnit,
    pub ssl_txn_id: String,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for ElavonCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: ElavonRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;
        let auth_type = ElavonAuthType::try_from(&router_data.connector_config)?;

        let previous_connector_txn_id = match &router_data.request.connector_transaction_id {
            DomainResponseId::ConnectorTransactionId(id) => id.clone(),
            _ => {
                return Err(report!(IntegrationError::MissingConnectorTransactionID {
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Elavon Capture (cccomplete) requires the ssl_txn_id from the \
                             preceding Authorize response stored as connector_transaction_id"
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                }))
            }
        };

        let amount = item
            .connector
            .amount_converter
            .convert(&router_data.request.capture_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(format!(
                        "Failed to convert capture amount {} {} to major unit for \
                         Elavon Capture (cccomplete) request",
                        router_data.request.capture_money.amount(),
                        router_data.request.currency
                    )),
                    ..Default::default()
                },
            })?;

        Ok(Self {
            ssl_transaction_type: TransactionType::CcComplete,
            ssl_account_id: auth_type.ssl_merchant_id,
            ssl_user_id: auth_type.ssl_user_id,
            ssl_pin: auth_type.ssl_pin,
            ssl_vendor_id: auth_type.ssl_vendor_id,
            ssl_amount: amount,
            ssl_txn_id: previous_connector_txn_id,
        })
    }
}

// Implementation for XMLCaptureRequest
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for XMLCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        data: ElavonRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        // Create the ElavonCaptureRequest
        let request = ElavonCaptureRequest::try_from(data)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Failed to build ElavonCaptureRequest (cccomplete) for Elavon Capture flow"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })
            .attach_printable("Failed to create ElavonCaptureRequest")?;
        to_xmldata(&request, "Capture (cccomplete)").map(Self)
    }
}

// Response handling for Capture flow
impl<F> TryFrom<ResponseRouterData<ElavonCaptureResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        value: ResponseRouterData<ElavonCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = value;

        let (attempt_status, error_response) =
            get_elavon_attempt_status(&response.result, http_code);

        // Determine final status based on the transaction type
        let final_status = match &response.result {
            ElavonResult::Success(success_payload) => {
                match success_payload.ssl_transaction_type.as_deref() {
                    Some("cccomplete") | Some("ccsale") => match success_payload.ssl_result {
                        SslResult::Approved => AttemptStatus::Charged,
                        _ => AttemptStatus::Failure,
                    },
                    _ => attempt_status,
                }
            }
            _ => attempt_status,
        };

        // Build the response data
        let response_data = match (&response.result, error_response) {
            (ElavonResult::Success(payment_resp_struct), None) => {
                Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: DomainResponseId::ConnectorTransactionId(
                        payment_resp_struct.ssl_txn_id.clone(),
                    ),
                    redirection_data: None,
                    connector_metadata: Some(
                        serde_json::to_value(payment_resp_struct.clone())
                            .unwrap_or(serde_json::Value::Null),
                    ),
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: payment_resp_struct.ssl_approval_code.clone(),
                    incremental_authorization_allowed: None,
                    mandate_reference: None,
                    status_code: http_code,
                    splits: None,
                    payment_account_reference: None,
                })
            }
            (_, Some(err_resp)) => Err(err_resp),
            (ElavonResult::Error(error_payload), None) => Err(ErrorResponse {
                status_code: http_code,
                code: error_payload
                    .error_code
                    .clone()
                    .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                message: error_payload.error_message.clone(),
                reason: error_payload.error_name.clone(),
                attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                connector_transaction_id: error_payload.ssl_txn_id.clone(),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            }),
        };

        Ok(Self {
            response: response_data,
            resource_common_data: PaymentFlowData {
                status: final_status,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}

// Void uses ccdelete: ccvoid rejects an auth-only transaction (error 5040)
#[skip_serializing_none]
#[derive(Debug, Serialize)]
pub struct ElavonVoidRequest {
    pub ssl_transaction_type: TransactionType,
    pub ssl_account_id: Secret<String>,
    pub ssl_user_id: Secret<String>,
    pub ssl_pin: Secret<String>,
    pub ssl_vendor_id: Option<Secret<String>>,
    pub ssl_txn_id: String,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for ElavonVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: ElavonRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;
        let auth_type = ElavonAuthType::try_from(&router_data.connector_config)?;

        Ok(Self {
            ssl_transaction_type: TransactionType::CcDelete,
            ssl_account_id: auth_type.ssl_merchant_id,
            ssl_user_id: auth_type.ssl_user_id,
            ssl_pin: auth_type.ssl_pin,
            ssl_vendor_id: auth_type.ssl_vendor_id,
            ssl_txn_id: router_data.request.connector_transaction_id.clone(),
        })
    }
}

// Implementation for XMLVoidRequest
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for XMLVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        data: ElavonRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let request = ElavonVoidRequest::try_from(data)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Failed to build ElavonVoidRequest (ccdelete) for Elavon Void flow"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })
            .attach_printable("Failed to create ElavonVoidRequest")?;
        to_xmldata(&request, "Void (ccdelete)").map(Self)
    }
}

// Response handling for Void flow. get_elavon_attempt_status is not used here:
// it maps an approved response of unknown type to Charged.
impl<F> TryFrom<ResponseRouterData<ElavonVoidResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(value: ResponseRouterData<ElavonVoidResponse, Self>) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = value;

        let (status, response_data) = match response.result {
            ElavonResult::Success(payment_response) => (
                AttemptStatus::Voided,
                Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: DomainResponseId::ConnectorTransactionId(
                        payment_response.ssl_txn_id,
                    ),
                    redirection_data: None,
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: payment_response.ssl_approval_code,
                    incremental_authorization_allowed: None,
                    mandate_reference: None,
                    status_code: http_code,
                    splits: None,
                    payment_account_reference: None,
                }),
            ),
            ElavonResult::Error(error_payload) => {
                // Only a processor decline (ssl_result=1, no errorMessage) is a failed void.
                // Gateway errors (4- or 5-digit errorCode) leave the payment as it was.
                let declined = error_payload.error_code.as_deref() == Some("1");
                let status = if declined {
                    AttemptStatus::VoidFailed
                } else {
                    router_data.resource_common_data.status
                };
                (
                    status,
                    Err(ErrorResponse {
                        status_code: http_code,
                        code: error_payload
                            .error_code
                            .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                        message: error_payload.error_message,
                        reason: error_payload.error_name,
                        attempt_status: declined
                            .then_some(FlowStatus::Payment(AttemptStatus::VoidFailed)),
                        connector_transaction_id: error_payload.ssl_txn_id,
                        ..Default::default()
                    }),
                )
            }
        };

        Ok(Self {
            response: response_data,
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}

// VoidPC uses ccvoid: removes a captured sale from the open batch before settlement
#[skip_serializing_none]
#[derive(Debug, Serialize)]
pub struct ElavonVoidPCRequest {
    pub ssl_transaction_type: TransactionType,
    pub ssl_account_id: Secret<String>,
    pub ssl_user_id: Secret<String>,
    pub ssl_pin: Secret<String>,
    pub ssl_vendor_id: Option<Secret<String>>,
    pub ssl_txn_id: String,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for ElavonVoidPCRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: ElavonRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;
        let auth_type = ElavonAuthType::try_from(&router_data.connector_config)?;

        Ok(Self {
            ssl_transaction_type: TransactionType::CcVoid,
            ssl_account_id: auth_type.ssl_merchant_id,
            ssl_user_id: auth_type.ssl_user_id,
            ssl_pin: auth_type.ssl_pin,
            ssl_vendor_id: auth_type.ssl_vendor_id,
            ssl_txn_id: router_data.request.connector_transaction_id.clone(),
        })
    }
}

// Implementation for XMLVoidPCRequest
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for XMLVoidPCRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        data: ElavonRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let request = ElavonVoidPCRequest::try_from(data)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Failed to build ElavonVoidPCRequest (ccvoid) for Elavon VoidPC flow"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })
            .attach_printable("Failed to create ElavonVoidPCRequest")?;
        to_xmldata(&request, "VoidPC (ccvoid)").map(Self)
    }
}

// Response handling for VoidPC flow. On approval ssl_txn_id is a new id for the
// void record. A declined ccvoid (e.g. 5040 after settlement) leaves the payment as it was.
impl<F> TryFrom<ResponseRouterData<ElavonVoidPCResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        value: ResponseRouterData<ElavonVoidPCResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = value;

        let (status, response_data) = match response.result {
            ElavonResult::Success(payment_response) => (
                AttemptStatus::VoidedPostCapture,
                Ok(PaymentsResponseData::PostCaptureVoidResponse {
                    post_capture_void_status: common_enums::PostCaptureVoidStatus::Succeeded,
                    connector_reference_id: Some(payment_response.ssl_txn_id),
                    status_code: http_code,
                }),
            ),
            ElavonResult::Error(error_payload) => (
                router_data.resource_common_data.status,
                Err(ErrorResponse {
                    status_code: http_code,
                    code: error_payload
                        .error_code
                        .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                    message: error_payload.error_message,
                    reason: error_payload.error_name,
                    attempt_status: None,
                    connector_transaction_id: error_payload.ssl_txn_id,
                    ..Default::default()
                }),
            ),
        };

        Ok(Self {
            response: response_data,
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}

// Implementation for Refund
#[skip_serializing_none]
#[derive(Debug, Serialize)]
pub struct ElavonRefundRequest {
    pub ssl_transaction_type: TransactionType,
    pub ssl_account_id: Secret<String>,
    pub ssl_user_id: Secret<String>,
    pub ssl_pin: Secret<String>,
    pub ssl_vendor_id: Option<Secret<String>>,
    pub ssl_amount: StringMajorUnit,
    pub ssl_txn_id: String,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>, T>,
    > for ElavonRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: ElavonRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;
        let request_data = &router_data.request;
        let auth_type = ElavonAuthType::try_from(&router_data.connector_config)?;

        let amount = item
            .connector
            .amount_converter
            .convert(&request_data.refund_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(format!(
                        "Failed to convert refund amount {} {} to major unit for \
                         Elavon Refund (ccreturn) request",
                        request_data.refund_money.amount(),
                        request_data.currency
                    )),
                    ..Default::default()
                },
            })?;

        Ok(Self {
            ssl_transaction_type: TransactionType::CcReturn,
            ssl_account_id: auth_type.ssl_merchant_id,
            ssl_user_id: auth_type.ssl_user_id,
            ssl_pin: auth_type.ssl_pin,
            ssl_vendor_id: auth_type.ssl_vendor_id,
            ssl_amount: amount,
            ssl_txn_id: request_data.connector_transaction_id.clone(),
        })
    }
}

// Implementation for XMLRefundRequest
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>, T>,
    > for XMLRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        data: ElavonRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        // Create the ElavonRefundRequest
        let request = ElavonRefundRequest::try_from(data)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Failed to build ElavonRefundRequest (ccreturn) for Elavon Refund flow"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })
            .attach_printable("Failed to create ElavonRefundRequest")?;
        to_xmldata(&request, "Refund (ccreturn)").map(Self)
    }
}

// Response handling for Refund flow
impl<F> TryFrom<ResponseRouterData<ElavonRefundResponse, Self>>
    for RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        value: ResponseRouterData<ElavonRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = value;

        let (attempt_status, error_response) =
            get_elavon_attempt_status(&response.result, http_code);

        // Determine refund status
        let refund_status = match &response.result {
            ElavonResult::Success(success_payload) => {
                match success_payload.ssl_transaction_type.as_deref() {
                    Some("RETURN") => match success_payload.ssl_result {
                        SslResult::Approved => common_enums::RefundStatus::Success,
                        SslResult::Declined => common_enums::RefundStatus::Failure,
                        SslResult::Other(_) => common_enums::RefundStatus::Pending,
                    },
                    _ => common_enums::RefundStatus::Pending,
                }
            }
            _ => common_enums::RefundStatus::Failure,
        };

        // Build the response data
        let response_data = match (&response.result, error_response) {
            (ElavonResult::Success(payment_resp_struct), None) => Ok(RefundsResponseData {
                connector_refund_id: payment_resp_struct.ssl_txn_id.clone(),
                refund_status,
                status_code: http_code,
                acquirer_reference_number: None,
            }),
            (_, Some(err_resp)) => Err(err_resp),
            (ElavonResult::Error(error_payload), None) => Err(ErrorResponse {
                status_code: http_code,
                code: error_payload
                    .error_code
                    .clone()
                    .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                message: error_payload.error_message.clone(),
                reason: error_payload.error_name.clone(),
                attempt_status: Some(FlowStatus::Payment(attempt_status)),
                connector_transaction_id: error_payload.ssl_txn_id.clone(),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            }),
        };

        Ok(Self {
            response: response_data,
            resource_common_data: RefundFlowData {
                status: refund_status,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}

// Implementation for Refund Sync
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for SyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: ElavonRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::try_from(&item.router_data)
    }
}

impl TryFrom<&RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>>
    for SyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        router_data: &RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
    ) -> Result<Self, Self::Error> {
        let auth_type = ElavonAuthType::try_from(&router_data.connector_config)?;
        let connector_refund_id = router_data.request.connector_refund_id.clone();

        Ok(Self {
            ssl_transaction_type: TransactionType::TxnQuery,
            ssl_account_id: auth_type.ssl_merchant_id,
            ssl_user_id: auth_type.ssl_user_id,
            ssl_pin: auth_type.ssl_pin,
            ssl_vendor_id: auth_type.ssl_vendor_id,
            ssl_txn_id: connector_refund_id,
        })
    }
}

// Implementation for XMLRSyncRequest
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for XMLRSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        data: ElavonRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        // Create the SyncRequest
        let request = SyncRequest::try_from(data)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Failed to build SyncRequest (txnquery) for Elavon RSync flow".to_string(),
                    ),
                    ..Default::default()
                },
            })
            .attach_printable("Failed to create SyncRequest for RSync")?;
        to_xmldata(&request, "RSync (txnquery)").map(Self)
    }
}

// Define RSync response type
#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct ElavonRSyncResponse {
    pub ssl_trans_status: TransactionSyncStatus,
    pub ssl_transaction_type: SyncTransactionType,
    pub ssl_txn_id: String,
}

// Function to determine refund status from RSync response
pub fn get_refund_status_from_elavon_sync_response(
    elavon_response: &ElavonRSyncResponse,
) -> common_enums::RefundStatus {
    match elavon_response.ssl_transaction_type {
        SyncTransactionType::Return => match elavon_response.ssl_trans_status {
            TransactionSyncStatus::STL => common_enums::RefundStatus::Success,
            TransactionSyncStatus::PEN => common_enums::RefundStatus::Pending,
            TransactionSyncStatus::OPN => common_enums::RefundStatus::Pending,
            TransactionSyncStatus::REV => common_enums::RefundStatus::ManualReview,
            TransactionSyncStatus::PST
            | TransactionSyncStatus::FPR
            | TransactionSyncStatus::PRE => common_enums::RefundStatus::Failure,
        },
        _ => common_enums::RefundStatus::Pending,
    }
}

// Response handling for RSync flow
impl<F> TryFrom<ResponseRouterData<ElavonRSyncResponse, Self>>
    for RouterDataV2<F, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(value: ResponseRouterData<ElavonRSyncResponse, Self>) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code: _,
        } = value;

        let refund_status = get_refund_status_from_elavon_sync_response(&response);

        let response_data = RefundsResponseData {
            connector_refund_id: response.ssl_txn_id.clone(),
            refund_status,
            status_code: value.http_code,
            acquirer_reference_number: None,
        };

        Ok(Self {
            response: Ok(response_data),
            resource_common_data: RefundFlowData {
                status: refund_status,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct ElavonPSyncResponse {
    pub ssl_trans_status: TransactionSyncStatus,
    pub ssl_transaction_type: SyncTransactionType,
    pub ssl_txn_id: String,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub enum TransactionSyncStatus {
    PEN,
    OPN,
    REV,
    STL,
    PST,
    FPR,
    PRE,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "UPPERCASE")]
pub enum SyncTransactionType {
    Sale,
    AuthOnly,
    Return,
}

impl<F> TryFrom<ResponseRouterData<ElavonPSyncResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(value: ResponseRouterData<ElavonPSyncResponse, Self>) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code: _,
        } = value;

        let final_status = match response.ssl_trans_status {
            TransactionSyncStatus::STL => match response.ssl_transaction_type {
                SyncTransactionType::Sale => AttemptStatus::Charged,
                SyncTransactionType::AuthOnly => AttemptStatus::Charged,
                SyncTransactionType::Return => AttemptStatus::Pending,
            },
            TransactionSyncStatus::OPN => match response.ssl_transaction_type {
                SyncTransactionType::AuthOnly => AttemptStatus::Authorized,
                SyncTransactionType::Sale => AttemptStatus::Pending,
                SyncTransactionType::Return => AttemptStatus::Pending,
            },
            TransactionSyncStatus::PEN | TransactionSyncStatus::REV => AttemptStatus::Pending,
            TransactionSyncStatus::PST
            | TransactionSyncStatus::FPR
            | TransactionSyncStatus::PRE => {
                if response.ssl_transaction_type == SyncTransactionType::AuthOnly
                    && response.ssl_trans_status == TransactionSyncStatus::PRE
                {
                    AttemptStatus::AuthenticationFailed
                } else {
                    AttemptStatus::Failure
                }
            }
        };

        let payments_response_data = PaymentsResponseData::TransactionResponse {
            resource_id: DomainResponseId::ConnectorTransactionId(response.ssl_txn_id.clone()),
            redirection_data: None,
            connector_metadata: Some(serde_json::json!(response)),
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: None,
            incremental_authorization_allowed: None,
            mandate_reference: None,
            status_code: value.http_code,
            splits: None,
            payment_account_reference: None,
        };

        Ok(Self {
            response: Ok(payments_response_data),
            resource_common_data: PaymentFlowData {
                status: final_status,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}

// ============================================================================
// RepeatPayment Flow (Merchant-Initiated / Token-Based)
// ============================================================================
//
// Elavon uses `ssl_token` (returned during the initial card payment when
// `ssl_add_token=Y` and `ssl_get_token=Y` are sent) as the mandate reference.
// Subsequent MIT payments skip the card fields entirely and pass `ssl_token`
// instead. The `connector_mandate_id` in the authorize response carries that
// token; the RepeatPayment request reads it back via `request.connector_mandate_id()`.

/// Wire request for a token-based (mandate) payment.
#[skip_serializing_none]
#[derive(Debug, Serialize)]
pub struct MandatePaymentRequest {
    pub ssl_transaction_type: TransactionType,
    pub ssl_account_id: Secret<String>,
    pub ssl_user_id: Secret<String>,
    pub ssl_pin: Secret<String>,
    pub ssl_vendor_id: Option<Secret<String>>,
    pub ssl_amount: StringMajorUnit,
    pub ssl_email: Option<common_utils::pii::Email>,
    pub ssl_token: Secret<String>,
    pub ssl_cit_mit_cof_indicator: CofIndicator,
    /// `1` marks a recurring payment. The installment value `2` also needs
    /// `ssl_payment_number` and `ssl_payment_count`, which no MIT carries, so it is never sent.
    pub ssl_recurring_flag: Option<u8>,
    pub ssl_invoice_number: Option<String>,
    pub ssl_ps2000_data: Option<String>,
    pub ssl_oar_data: Option<String>,
    /// The card-saving payment's approval code, not this payment's.
    pub ssl_approval_code: Option<String>,
}

/// Form-encoded XML wrapper for the repeat payment request.
#[derive(Debug, Serialize)]
pub struct XMLRepeatPaymentRequest(pub HashMap<String, Secret<String, WithoutType>>);

/// Response type for RepeatPayment — same XML shape as other payment flows.
#[derive(Debug, Clone, Serialize)]
pub struct ElavonRepeatPaymentResponse {
    pub result: ElavonResult,
}

impl<'de> Deserialize<'de> for ElavonRepeatPaymentResponse {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        xml_response_into_elavon_result(ElavonXmlResponse::deserialize(deserializer)?)
            .map(|result| Self { result })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for MandatePaymentRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: ElavonRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;
        let request = &router_data.request;
        let auth_type = ElavonAuthType::try_from(&router_data.connector_config)?;

        let (ssl_token, cit_data) = match &request.mandate_reference {
            MandateReferenceId::ConnectorMandateId(mandate_data) => (
                mandate_data.get_connector_mandate_id().ok_or_else(|| {
                    report!(IntegrationError::MissingRequiredField {
                        field_name: "connector_mandate_id",
                        context: IntegrationErrorContext {
                            additional_context: Some(
                                "Elavon RepeatPayment requires ssl_token from the initial \
                                 Authorize response stored as connector_mandate_id; \
                                 the field was present but empty"
                                    .to_string(),
                            ),
                            ..Default::default()
                        },
                    })
                })?,
                // Mandates saved before this data was stored have none; Converge still
                // approves those MITs, so they go without it.
                mandate_data
                    .get_mandate_metadata()
                    .and_then(|metadata| {
                        serde_json::from_value::<ElavonMandateMetadata>(metadata.expose()).ok()
                    })
                    .unwrap_or_default(),
            ),
            MandateReferenceId::NetworkMandateId(_)
            | MandateReferenceId::NetworkTokenWithNTI(_) => {
                return Err(report!(IntegrationError::MissingRequiredField {
                    field_name: "connector_mandate_id",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Elavon RepeatPayment only supports ConnectorMandateId (ssl_token); \
                             NetworkMandateId and NetworkTokenWithNTI are not accepted"
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                }))
                .attach_printable(
                    "Elavon RepeatPayment requires a ConnectorMandateId (ssl_token); \
                     NetworkMandateId and NetworkTokenWithNTI are not supported",
                )
            }
        };

        let transaction_type = match request.capture_method {
            Some(CaptureMethod::Manual) => TransactionType::CcAuthOnly,
            Some(CaptureMethod::Automatic) | None => TransactionType::CcSale,
            Some(other_capture_method) => {
                return Err(report!(IntegrationError::FlowNotSupported {
                    flow: format!("Capture method: {other_capture_method:?}"),
                    connector: "Elavon".to_string(),
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Elavon RepeatPayment supports Automatic (ccsale) and \
                             Manual (ccauthonly) capture methods only"
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                }))
            }
        };

        let amount = item
            .connector
            .amount_converter
            .convert(&request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(format!(
                        "Failed to convert repeat payment amount {} {} to major unit for \
                         Elavon RepeatPayment request",
                        request.money.amount(),
                        request.currency
                    )),
                    ..Default::default()
                },
            })?;

        let cof_indicator = CofIndicator::from(request.mit_category.clone());
        Ok(Self {
            ssl_transaction_type: transaction_type,
            ssl_account_id: auth_type.ssl_merchant_id,
            ssl_user_id: auth_type.ssl_user_id,
            ssl_pin: auth_type.ssl_pin,
            ssl_vendor_id: auth_type.ssl_vendor_id,
            ssl_amount: amount,
            ssl_email: request.email.clone(),
            ssl_token: Secret::new(ssl_token),
            ssl_cit_mit_cof_indicator: cof_indicator,
            ssl_recurring_flag: (cof_indicator == CofIndicator::MerchantStandingOrder).then_some(1),
            ssl_invoice_number: Some(fit_to_length(
                &router_data
                    .resource_common_data
                    .connector_request_reference_id,
                INVOICE_NUMBER_MAX_LENGTH,
            )),
            ssl_ps2000_data: cit_data.ssl_ps2000_data,
            ssl_oar_data: cit_data.ssl_oar_data,
            ssl_approval_code: cit_data.ssl_approval_code,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for XMLRepeatPaymentRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        data: ElavonRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let request =
            MandatePaymentRequest::try_from(data)
                .change_context(IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Failed to build MandatePaymentRequest (ccsale/ccauthonly with ssl_token) \
                         for Elavon RepeatPayment flow"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })?;
        to_xmldata(&request, "RepeatPayment").map(Self)
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<ElavonRepeatPaymentResponse, Self>>
    for RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        value: ResponseRouterData<ElavonRepeatPaymentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = value;

        let (attempt_status, error_response) =
            get_elavon_attempt_status(&response.result, http_code);

        let payments_response_data = match (&response.result, error_response) {
            (ElavonResult::Success(payment_resp_struct), None) => {
                Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: DomainResponseId::ConnectorTransactionId(
                        payment_resp_struct.ssl_txn_id.clone(),
                    ),
                    redirection_data: None,
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: payment_resp_struct.ssl_approval_code.clone(),
                    incremental_authorization_allowed: None,
                    // Token-based repeat payments do not issue a new ssl_token;
                    // the original mandate remains valid.
                    mandate_reference: None,
                    status_code: http_code,
                    splits: None,
                    payment_account_reference: None,
                })
            }
            (_, Some(err_resp)) => Err(err_resp),
            (ElavonResult::Error(error_payload), None) => Err(ErrorResponse {
                status_code: http_code,
                code: error_payload
                    .error_code
                    .clone()
                    .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                message: error_payload.error_message.clone(),
                reason: error_payload.error_name.clone(),
                attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                connector_transaction_id: error_payload.ssl_txn_id.clone(),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            }),
        };

        Ok(Self {
            response: payments_response_data,
            resource_common_data: PaymentFlowData {
                status: attempt_status,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}

// SetupMandate uses ccgettoken with ssl_verify=Y: a $0 account verification that stores
// the card in Card Manager and returns its token. It never charges the card.
#[skip_serializing_none]
#[derive(Debug, Serialize)]
pub struct ElavonSetupMandateRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    pub ssl_transaction_type: TransactionType,
    pub ssl_account_id: Secret<String>,
    pub ssl_user_id: Secret<String>,
    pub ssl_pin: Secret<String>,
    pub ssl_vendor_id: Option<Secret<String>>,
    pub ssl_card_number: Option<RawCardNumber<T>>,
    pub ssl_exp_date: Option<Secret<String>>,
    pub ssl_cvv2cvc2: Option<Secret<String>>,
    pub ssl_cvv2cvc2_indicator: Option<CvvIndicator>,
    pub ssl_transaction_source: Option<&'static str>,
    pub ssl_google_pay: Option<Secret<String>>,
    pub ssl_avs_address: Option<Secret<String>>,
    pub ssl_avs_zip: Option<Secret<String>>,
    pub ssl_first_name: Option<Secret<String>>,
    pub ssl_last_name: Option<Secret<String>>,
    pub ssl_email: Option<common_utils::pii::Email>,
    pub ssl_verify: &'static str,
    pub ssl_add_token: &'static str,
    pub ssl_customer_code: Option<String>,
    pub ssl_invoice_number: String,
    #[serde(flatten)]
    pub three_ds: Option<ElavonThreeDsFields>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for ElavonSetupMandateRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: ElavonRouterData<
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
        let request_data = &router_data.request;

        // ccgettoken takes no amount, so a non-zero setup would report a charge that never happened.
        if request_data
            .money
            .as_ref()
            .is_some_and(|money| money.amount() > common_utils::types::MinorUnit::zero())
        {
            return Err(report!(IntegrationError::FlowNotSupported {
                flow: "SetupMandate with a non-zero amount".to_string(),
                connector: "Elavon".to_string(),
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Elavon SetupMandate (ccgettoken) is a $0 card verification and \
                         cannot charge an amount"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            }));
        }

        let auth_type = ElavonAuthType::try_from(&router_data.connector_config)?;
        let common = &router_data.resource_common_data;
        let (avs_address, avs_zip) = get_avs_details_from_payment_address(Some(&common.address));

        // ccgettoken verifies and saves a raw card or a Google Pay card (Converge decrypts it).
        let (card, google_pay) = match &request_data.payment_method_data {
            PaymentMethodData::Card(card) => (Some(card), None),
            PaymentMethodData::Wallet(wallet @ WalletData::GooglePay(_)) => {
                let billing = common
                    .address
                    .get_payment_billing()
                    .as_ref()
                    .and_then(|billing| billing.address.as_ref());
                (None, Some(get_google_pay_payload(wallet, billing)?))
            }
            _ => {
                return Err(report!(IntegrationError::NotImplemented(
                    "Only cards and Google Pay are supported for Elavon SetupMandate".to_string(),
                    IntegrationErrorContext {
                        additional_context: Some(
                            "Elavon SetupMandate (ccgettoken) verifies and saves a raw card or \
                             a Google Pay card; other payment methods cannot be saved this way"
                                .to_string(),
                        ),
                        ..Default::default()
                    }
                )))
            }
        };
        let (first_name, last_name) = match card {
            Some(card) => get_first_and_last_name(common, card),
            None => (
                common.get_optional_billing_first_name(),
                common.get_optional_billing_last_name(),
            ),
        };

        Ok(Self {
            ssl_transaction_type: TransactionType::CcGetToken,
            ssl_account_id: auth_type.ssl_merchant_id,
            ssl_user_id: auth_type.ssl_user_id,
            ssl_pin: auth_type.ssl_pin,
            ssl_vendor_id: auth_type.ssl_vendor_id,
            ssl_card_number: card.map(|card| card.card_number.clone()),
            ssl_exp_date: card.map(get_card_exp_date),
            ssl_cvv2cvc2: card.map(|card| card.card_cvc.clone()),
            ssl_cvv2cvc2_indicator: card.map(CvvIndicator::from_card),
            ssl_transaction_source: google_pay.is_some().then_some(WALLET_TRANSACTION_SOURCE),
            ssl_google_pay: google_pay,
            ssl_avs_address: avs_address,
            ssl_avs_zip: avs_zip,
            ssl_first_name: first_name,
            ssl_last_name: last_name,
            ssl_email: request_data.email.clone(),
            ssl_verify: "Y",
            ssl_add_token: "Y",
            ssl_customer_code: request_data
                .customer_id
                .as_ref()
                .map(|c| fit_to_length(c.get_string_repr(), CUSTOMER_CODE_MAX_LENGTH)),
            ssl_invoice_number: fit_to_length(
                &common.connector_request_reference_id,
                INVOICE_NUMBER_MAX_LENGTH,
            ),
            three_ds: get_three_ds_fields(
                request_data.authentication_data.as_ref(),
                common.is_three_ds(),
            )?,
        })
    }
}

#[derive(Debug, Serialize)]
pub struct XMLSetupMandateRequest(pub HashMap<String, Secret<String, WithoutType>>);

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for XMLSetupMandateRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        data: ElavonRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let request = ElavonSetupMandateRequest::try_from(data)
            .attach_printable("Failed to create ElavonSetupMandateRequest")?;
        to_xmldata(&request, "SetupMandate (ccgettoken)").map(Self)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ElavonSetupMandateResponse {
    pub result: ElavonResult,
}

impl<'de> Deserialize<'de> for ElavonSetupMandateResponse {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        xml_response_into_elavon_result(ElavonXmlResponse::deserialize(deserializer)?)
            .map(|result| Self { result })
    }
}

// Response handling for SetupMandate flow. A declined verification arrives as ssl_result=1
// ("Acct Verification Failed"), which xml_response_into_elavon_result turns into Error.
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<ElavonSetupMandateResponse, Self>>
    for RouterDataV2<
        SetupMandate,
        PaymentFlowData,
        SetupMandateRequestData<T>,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        value: ResponseRouterData<ElavonSetupMandateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = value;

        let (status, response_data) = match response.result {
            ElavonResult::Success(payment_response) => {
                match get_saved_card_mandate(&payment_response) {
                    Some(mandate_reference) => (
                        AttemptStatus::Charged,
                        Ok(PaymentsResponseData::TransactionResponse {
                            resource_id: DomainResponseId::ConnectorTransactionId(
                                payment_response.ssl_txn_id,
                            ),
                            redirection_data: None,
                            connector_metadata: None,
                            network_txn_id: None,
                            network_txn_link_id: None,
                            connector_response_reference_id: payment_response.ssl_approval_code,
                            incremental_authorization_allowed: None,
                            mandate_reference: Some(Box::new(mandate_reference)),
                            status_code: http_code,
                            splits: None,
                            payment_account_reference: None,
                        }),
                    ),
                    // Never report a saved card without its token.
                    None => (
                        AttemptStatus::Failure,
                        Err(ErrorResponse {
                            status_code: http_code,
                            code: NO_ERROR_CODE.to_string(),
                            message: format!(
                                "Converge approved the card verification but returned no card \
                                 token (ssl_token_response: {})",
                                payment_response
                                    .ssl_token_response
                                    .as_deref()
                                    .unwrap_or("absent")
                            ),
                            reason: None,
                            attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                            connector_transaction_id: Some(payment_response.ssl_txn_id),
                            ..Default::default()
                        }),
                    ),
                }
            }
            ElavonResult::Error(error_payload) => (
                AttemptStatus::Failure,
                Err(ErrorResponse {
                    status_code: http_code,
                    code: error_payload
                        .error_code
                        .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                    message: error_payload.error_message,
                    reason: error_payload.error_name,
                    attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                    connector_transaction_id: error_payload.ssl_txn_id,
                    ..Default::default()
                }),
            ),
        };

        Ok(Self {
            response: response_data,
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}

// IncrementalAuthorization reuses ccauthonly with the original auth's ssl_txn_id; ssl_amount
// is the increase (delta), not the new total. Capture and void keep using the original ID.
#[skip_serializing_none]
#[derive(Debug, Serialize)]
pub struct ElavonIncrementalAuthorizationRequest {
    pub ssl_transaction_type: TransactionType,
    pub ssl_account_id: Secret<String>,
    pub ssl_user_id: Secret<String>,
    pub ssl_pin: Secret<String>,
    pub ssl_vendor_id: Option<Secret<String>>,
    pub ssl_txn_id: String,
    pub ssl_amount: StringMajorUnit,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for ElavonIncrementalAuthorizationRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: ElavonRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;
        let auth_type = ElavonAuthType::try_from(&router_data.connector_config)?;

        let original_connector_txn_id = match &router_data.request.connector_transaction_id {
            DomainResponseId::ConnectorTransactionId(id) => id.clone(),
            _ => {
                return Err(report!(IntegrationError::MissingConnectorTransactionID {
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Elavon IncrementalAuthorization (ccauthonly) requires the ssl_txn_id \
                             of the original auth-only transaction as connector_transaction_id"
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                }))
            }
        };

        // `amount` is the new total; Converge wants only the increase.
        let additional_amount = router_data
            .request
            .additional_money
            .clone()
            .ok_or_else(|| {
                report!(IntegrationError::MissingRequiredField {
                    field_name: "additional_amount",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Elavon IncrementalAuthorization (ccauthonly) sends the increase as \
                         ssl_amount, not the new total"
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                })
            })?;

        let amount = item
            .connector
            .amount_converter
            .convert(&additional_amount)
            .change_context(IntegrationError::AmountConversionFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(format!(
                        "Failed to convert additional amount {} {} to major unit for \
                         Elavon IncrementalAuthorization (ccauthonly) request",
                        additional_amount.amount(),
                        additional_amount.currency()
                    )),
                    ..Default::default()
                },
            })?;

        Ok(Self {
            ssl_transaction_type: TransactionType::CcAuthOnly,
            ssl_account_id: auth_type.ssl_merchant_id,
            ssl_user_id: auth_type.ssl_user_id,
            ssl_pin: auth_type.ssl_pin,
            ssl_vendor_id: auth_type.ssl_vendor_id,
            ssl_txn_id: original_connector_txn_id,
            ssl_amount: amount,
        })
    }
}

#[derive(Debug, Serialize)]
pub struct XMLIncrementalAuthorizationRequest(pub HashMap<String, Secret<String, WithoutType>>);

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for XMLIncrementalAuthorizationRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        data: ElavonRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let request = ElavonIncrementalAuthorizationRequest::try_from(data)
            .attach_printable("Failed to create ElavonIncrementalAuthorizationRequest")?;
        to_xmldata(&request, "IncrementalAuthorization (ccauthonly)").map(Self)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ElavonIncrementalAuthorizationResponse {
    pub result: ElavonResult,
}

impl<'de> Deserialize<'de> for ElavonIncrementalAuthorizationResponse {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        xml_response_into_elavon_result(ElavonXmlResponse::deserialize(deserializer)?)
            .map(|result| Self { result })
    }
}

// Response handling for IncrementalAuthorization flow. A refused increment leaves the
// original authorization intact, so the error carries no attempt_status and the payment
// status is left untouched.
impl TryFrom<ResponseRouterData<ElavonIncrementalAuthorizationResponse, Self>>
    for RouterDataV2<
        IncrementalAuthorization,
        PaymentFlowData,
        PaymentsIncrementalAuthorizationData,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        value: ResponseRouterData<ElavonIncrementalAuthorizationResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = value;

        match response.result {
            // ssl_txn_id here is a new ID for the increment; txnquery cannot read it.
            ElavonResult::Success(payment_response) => Ok(Self {
                response: Ok(PaymentsResponseData::IncrementalAuthorizationResponse {
                    status: AuthorizationStatus::Success,
                    connector_authorization_id: Some(payment_response.ssl_txn_id),
                    status_code: http_code,
                }),
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::Authorized,
                    ..router_data.resource_common_data
                },
                ..router_data
            }),
            ElavonResult::Error(error_payload) => Ok(Self {
                response: Err(ErrorResponse {
                    status_code: http_code,
                    code: error_payload
                        .error_code
                        .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                    message: error_payload.error_message,
                    reason: error_payload.error_name,
                    attempt_status: None,
                    connector_transaction_id: error_payload.ssl_txn_id,
                    ..Default::default()
                }),
                ..router_data
            }),
        }
    }
}

// Elavon 3D Secure 2 through Elavon's own 3DS Server, server to server.
//
// Converge's XML API cannot authenticate a card itself: it takes the results of a 3DS run on
// the payment (`ssl_eci_ind`, `ssl_3dsecure_value`, ...). Elavon runs that 3DS on its 3DS
// Server (`secondary_base_url`), reached with the bearer token Converge issues for the
// terminal through `EFSTOKEN`:
//
// 1. `ServerAuthenticationToken`: `EFSTOKEN` on `processxml.do` returns `ssl_3ds2_token`.
// 2. `PreAuthenticate`: `POST /3ds2/authenticate`. `transStatus` Y or A is a frictionless
//    result; C returns the ACS challenge (`acsURL` + `creq`) to post from the browser.
// 3. `PostAuthenticate`: after the ACS posts `cres` back, `GET
//    /3ds2/challenge_result/{threeDSServerTransID}` returns the challenge result.
// 4. `Authorize` sends the result on `ccsale`/`ccauthonly`.
//
// <https://developer.elavon.com/products/xml-api/v1/3d-secure-2>
// <https://developer.elavon.com/products/3dsecure2/v1/server-to-server-steps>

/// Converge's 3DS2 server protocol range. `messageVersion` must not exceed the end version.
const CLIENT_START_PROTOCOL_VERSION: &str = "2.1.0";
const CLIENT_END_PROTOCOL_VERSION: &str = "2.2.0";
/// Browser-based payment authentication.
const DEVICE_CHANNEL_BROWSER: &str = "02";
const MESSAGE_CATEGORY_PAYMENT: &str = "01";
const TRANS_TYPE_GOODS_AND_SERVICES: &str = "01";
const AUTHENTICATION_IND_PAYMENT: &str = "01";
const CHALLENGE_IND_NO_PREFERENCE: &str = "01";
/// The 3DS Method (device fingerprint) was not run.
const THREE_DS_COMP_IND_UNAVAILABLE: &str = "U";
/// Used when Converge returns no expiry with the EFS token. The token lives about 10 minutes.
const DEFAULT_EFS_TOKEN_EXPIRY_SECONDS: i64 = 590;

// ---- ServerAuthenticationToken: EFSTOKEN ----

#[derive(Debug, Serialize)]
pub struct ElavonEfsTokenRequest {
    ssl_transaction_type: &'static str,
    ssl_account_id: Secret<String>,
    ssl_user_id: Secret<String>,
    ssl_pin: Secret<String>,
    ssl_vendor_id: Option<Secret<String>>,
}

#[derive(Debug, Serialize)]
pub struct XMLEfsTokenRequest(pub HashMap<String, Secret<String, WithoutType>>);

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<
            RouterDataV2<
                ServerAuthenticationToken,
                MerchantAuthenticationFlowData,
                ServerAuthenticationTokenRequestData,
                ServerAuthenticationTokenResponseData,
            >,
            T,
        >,
    > for XMLEfsTokenRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: ElavonRouterData<
            RouterDataV2<
                ServerAuthenticationToken,
                MerchantAuthenticationFlowData,
                ServerAuthenticationTokenRequestData,
                ServerAuthenticationTokenResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = ElavonAuthType::try_from(&item.router_data.connector_config)?;
        let request = ElavonEfsTokenRequest {
            ssl_transaction_type: "EFSTOKEN",
            ssl_account_id: auth.ssl_merchant_id,
            ssl_user_id: auth.ssl_user_id,
            ssl_pin: auth.ssl_pin,
            ssl_vendor_id: auth.ssl_vendor_id,
        };
        to_xmldata(&request, "EFSTOKEN").map(Self)
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ElavonEfsTokenResponse {
    #[serde(default)]
    pub ssl_3ds2_token: Option<Secret<String>>,
    #[serde(default)]
    pub ssl_3ds2_exp: Option<String>,
    #[serde(default)]
    pub ssl_3ds2_error: Option<String>,
    #[serde(default, rename = "errorCode")]
    pub error_code: Option<String>,
    #[serde(default, rename = "errorName")]
    pub error_name: Option<String>,
    #[serde(default, rename = "errorMessage")]
    pub error_message: Option<String>,
}

impl TryFrom<ResponseRouterData<ElavonEfsTokenResponse, Self>>
    for RouterDataV2<
        ServerAuthenticationToken,
        MerchantAuthenticationFlowData,
        ServerAuthenticationTokenRequestData,
        ServerAuthenticationTokenResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<ElavonEfsTokenResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        // Every Elavon card payment fetches this token, because the caller decides per payment
        // method rather than per 3DS payment. On a terminal without 3DS2, Converge answers with
        // `ssl_3ds2_error` and no token: that must not fail a payment that does not use 3DS, so
        // an empty token is cached instead. The 3DS legs refuse an empty token with a clear error.
        // Gateway errors (bad credentials, bad PIN) also come back as HTTP 200, with `errorCode`
        // and no `ssl_3ds2_*` field; those fail the token call.
        let token = response
            .ssl_3ds2_token
            .filter(|token| !token.peek().trim().is_empty());
        if token.is_none() && response.ssl_3ds2_error.is_none() {
            return Ok(Self {
                response: Err(ErrorResponse {
                    status_code: item.http_code,
                    code: response
                        .error_code
                        .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                    message: response
                        .error_message
                        .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                    reason: response.error_name,
                    ..Default::default()
                }),
                ..item.router_data
            });
        }
        let expires_in = response
            .ssl_3ds2_exp
            .as_deref()
            .and_then(|exp| exp.trim().parse::<i64>().ok())
            .filter(|exp| *exp > 0)
            .unwrap_or(DEFAULT_EFS_TOKEN_EXPIRY_SECONDS);
        Ok(Self {
            response: Ok(ServerAuthenticationTokenResponseData {
                access_token: token.unwrap_or_else(|| Secret::new(String::new())),
                token_type: Some("Bearer".to_string()),
                expires_in: Some(expires_in),
            }),
            ..item.router_data
        })
    }
}

/// `Authorization: Bearer <EFS token>` for the 3DS Server.
pub(super) fn get_bearer_token(
    access_token: Option<&ServerAuthenticationTokenResponseData>,
) -> Result<String, error_stack::Report<IntegrationError>> {
    access_token
        .map(|token| token.access_token.peek().trim().to_string())
        .filter(|token| !token.is_empty())
        .map(|token| format!("Bearer {token}"))
        .ok_or_else(|| {
            report!(IntegrationError::FailedToObtainAuthType {
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Ask Elavon to enable 3D Secure 2 (Fraud Services) on the Converge \
                         terminal; until then EFSTOKEN returns no token."
                            .to_string(),
                    ),
                    additional_context: Some(
                        "Elavon 3DS needs the EFSTOKEN bearer token from the \
                         ServerAuthenticationToken flow, and none is available."
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })
        })
}

/// The 3DS Server's base URL (`secondary_base_url`).
pub(super) fn get_three_ds_base_url(
    connectors: &domain_types::types::Connectors,
) -> Result<String, error_stack::Report<IntegrationError>> {
    connectors
        .elavon
        .secondary_base_url
        .as_ref()
        .filter(|url| !url.is_empty())
        .map(|url| url.trim_end_matches('/').to_string())
        .ok_or_else(|| {
            report!(IntegrationError::FailedToObtainIntegrationUrl {
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Set connectors.elavon.secondary_base_url to Elavon's 3DS Server \
                         (https://uat.gw.fraud.eu.elavonaws.com for test, \
                         https://gw.fraud.elavon.com for production)."
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })
        })
}

// ---- PreAuthenticate: /3ds2/authenticate ----

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElavonThreeDsAuthenticateRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    message_id: String,
    client_start_protocol_version: &'static str,
    client_end_protocol_version: &'static str,
    #[serde(rename = "aReq")]
    a_req: ElavonAReq<T>,
}

#[skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElavonAReq<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    message_version: &'static str,
    device_channel: &'static str,
    message_category: &'static str,
    trans_type: &'static str,
    #[serde(rename = "threeDSRequestorAuthenticationInd")]
    three_ds_requestor_authentication_ind: &'static str,
    #[serde(rename = "threeDSRequestorChallengeInd")]
    three_ds_requestor_challenge_ind: &'static str,
    #[serde(rename = "threeDSCompInd")]
    three_ds_comp_ind: &'static str,
    acct_number: RawCardNumber<T>,
    card_expiry_date: Secret<String>,
    cardholder_name: Secret<String>,
    purchase_amount: String,
    purchase_currency: String,
    purchase_exponent: String,
    purchase_date: String,
    email: Option<common_utils::pii::Email>,
    bill_addr_line1: Option<Secret<String>>,
    bill_addr_line2: Option<Secret<String>>,
    bill_addr_city: Option<Secret<String>>,
    bill_addr_post_code: Option<Secret<String>>,
    bill_addr_state: Option<Secret<String>>,
    bill_addr_country: Option<String>,
    #[serde(rename = "notificationURL")]
    notification_url: String,
    browser_accept_header: String,
    #[serde(rename = "browserIP")]
    browser_ip: Secret<String, common_utils::pii::IpAddress>,
    browser_java_enabled: bool,
    browser_javascript_enabled: bool,
    browser_language: String,
    browser_color_depth: String,
    browser_screen_height: String,
    browser_screen_width: String,
    #[serde(rename = "browserTZ")]
    browser_tz: String,
    browser_user_agent: String,
}

fn missing_field(field_name: &'static str, action: &str) -> error_stack::Report<IntegrationError> {
    report!(IntegrationError::MissingRequiredField {
        field_name,
        context: IntegrationErrorContext {
            suggested_action: Some(action.to_string()),
            ..Default::default()
        },
    })
}

/// EMV 3DS `purchaseDate`: UTC, `YYYYMMDDHHMMSS`.
fn get_purchase_date() -> Result<String, error_stack::Report<IntegrationError>> {
    common_utils::date_time::format_date(
        common_utils::date_time::now(),
        common_utils::date_time::DateFormat::YYYYMMDDHHmmss,
    )
    .change_context(IntegrationError::RequestEncodingFailed {
        context: IntegrationErrorContext {
            additional_context: Some(
                "Could not format the EMV 3DS purchaseDate (YYYYMMDDHHMMSS)".to_string(),
            ),
            ..Default::default()
        },
    })
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<
            RouterDataV2<
                PreAuthenticate,
                PaymentFlowData,
                PaymentsPreAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for ElavonThreeDsAuthenticateRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: ElavonRouterData<
            RouterDataV2<
                PreAuthenticate,
                PaymentFlowData,
                PaymentsPreAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let request = &item.router_data.request;
        let common = &item.router_data.resource_common_data;

        let card = match request.payment_method_data.as_ref() {
            Some(PaymentMethodData::Card(card)) => card,
            _ => {
                return Err(report!(IntegrationError::NotImplemented(
                    "Elavon 3DS authenticates card payments only".to_string(),
                    IntegrationErrorContext {
                        additional_context: Some(format!(
                            "PreAuthenticate received payment method {:?} ({:?})",
                            common.payment_method,
                            request.payment_method_type.or(common.payment_method_type)
                        )),
                        ..Default::default()
                    }
                )))
            }
        };

        // Visa's ACS rejects an AReq without a cardholder name.
        let cardholder_name = card
            .card_holder_name
            .clone()
            .or_else(|| common.get_optional_billing_full_name())
            .ok_or_else(|| {
                missing_field(
                    "card.card_holder_name",
                    "Elavon 3DS needs the cardholder name: send card_holder_name or a \
                     billing first name.",
                )
            })?;

        let exp_year = card.get_card_expiry_year_2_digit()?;
        let card_expiry_date = Secret::new(format!(
            "{}{:0>2}",
            exp_year.peek(),
            card.card_exp_month.peek()
        ));

        let browser_info = request.browser_info.as_ref().ok_or_else(|| {
            missing_field(
                "browser_info",
                "Elavon 3DS is a browser flow: send the shopper's browser_info.",
            )
        })?;

        let notification_url = request
            .continue_redirection_url
            .as_ref()
            .map(|url| url.to_string())
            .ok_or_else(|| {
                missing_field(
                    "continue_redirection_url",
                    "Elavon 3DS posts the challenge result (cres) to this URL.",
                )
            })?;

        let currency = request.money.currency();
        let billing = common
            .address
            .get_payment_billing()
            .as_ref()
            .and_then(|billing| billing.address.as_ref());

        Ok(Self {
            // Optional, 1-50 characters; the payment's reference ties retries together.
            message_id: fit_to_length(&common.connector_request_reference_id, 50),
            client_start_protocol_version: CLIENT_START_PROTOCOL_VERSION,
            client_end_protocol_version: CLIENT_END_PROTOCOL_VERSION,
            a_req: ElavonAReq {
                message_version: CLIENT_END_PROTOCOL_VERSION,
                device_channel: DEVICE_CHANNEL_BROWSER,
                message_category: MESSAGE_CATEGORY_PAYMENT,
                trans_type: TRANS_TYPE_GOODS_AND_SERVICES,
                three_ds_requestor_authentication_ind: AUTHENTICATION_IND_PAYMENT,
                three_ds_requestor_challenge_ind: CHALLENGE_IND_NO_PREFERENCE,
                three_ds_comp_ind: THREE_DS_COMP_IND_UNAVAILABLE,
                acct_number: card.card_number.clone(),
                card_expiry_date,
                cardholder_name,
                purchase_amount: request.money.amount().get_amount_as_i64().to_string(),
                purchase_currency: currency.iso_4217().to_string(),
                purchase_exponent: currency
                    .number_of_digits_after_decimal_point()
                    .change_context(IntegrationError::InvalidDataFormat {
                        field_name: "currency",
                        context: IntegrationErrorContext {
                            additional_context: Some(format!(
                                "{currency} has no minor-unit exponent for purchaseExponent"
                            )),
                            ..Default::default()
                        },
                    })?
                    .to_string(),
                purchase_date: get_purchase_date()?,
                email: request
                    .email
                    .clone()
                    .or_else(|| common.get_optional_billing_email()),
                bill_addr_line1: billing.and_then(|b| b.line1.clone()),
                bill_addr_line2: billing.and_then(|b| b.line2.clone()),
                bill_addr_city: billing.and_then(|b| b.city.clone()),
                bill_addr_post_code: billing.and_then(|b| b.zip.clone()),
                // EMV: the ISO 3166-2 subdivision code, at most 3 characters. A state that does
                // not reduce to one is left out rather than failing the authentication.
                bill_addr_state: billing
                    .and_then(|b| b.to_state_code_as_optional().ok().flatten())
                    .filter(|code| (1..=3).contains(&code.peek().len())),
                bill_addr_country: billing.and_then(|b| b.country).map(|country| {
                    format!("{:03}", common_enums::CountryAlpha2::to_numeric(country))
                }),
                notification_url,
                browser_accept_header: browser_info.get_accept_header()?,
                browser_ip: browser_info.get_ip_address()?,
                browser_java_enabled: browser_info.get_java_enabled()?,
                browser_javascript_enabled: browser_info.get_java_script_enabled()?,
                browser_language: browser_info.get_language()?,
                browser_color_depth: browser_info.get_color_depth()?.to_string(),
                browser_screen_height: browser_info.get_screen_height()?.to_string(),
                browser_screen_width: browser_info.get_screen_width()?.to_string(),
                browser_tz: browser_info.get_time_zone()?.to_string(),
                browser_user_agent: browser_info.get_user_agent()?,
            },
        })
    }
}

/// An EMV 3DS error message, which the 3DS Server returns with HTTP 200.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElavonThreeDsError {
    pub error_code: Option<String>,
    pub error_component: Option<String>,
    pub error_description: Option<String>,
    pub error_detail: Option<String>,
    #[serde(rename = "threeDSServerTransID")]
    pub three_ds_server_trans_id: Option<String>,
}

impl ElavonThreeDsError {
    fn into_error_response(self, status_code: u16) -> ErrorResponse {
        ErrorResponse {
            status_code,
            code: self.error_code.unwrap_or_else(|| NO_ERROR_CODE.to_string()),
            message: self
                .error_description
                .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
            reason: self.error_detail,
            // An EMV error message is an integration problem, not an issuer decision.
            attempt_status: None,
            connector_transaction_id: self.three_ds_server_trans_id,
            network_decline_code: None,
            network_advice_code: None,
            network_error_message: None,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        }
    }
}

/// The authentication result fields shared by the ARes and the RReq.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElavonThreeDsResult {
    pub message_version: Option<String>,
    #[serde(rename = "threeDSServerTransID")]
    pub three_ds_server_trans_id: String,
    #[serde(rename = "dsTransID")]
    pub ds_trans_id: Option<String>,
    #[serde(rename = "acsTransID")]
    pub acs_trans_id: Option<String>,
    pub trans_status: TransactionStatus,
    pub trans_status_reason: Option<String>,
    pub authentication_value: Option<Secret<String>>,
    pub eci: Option<String>,
    #[serde(rename = "acsURL")]
    pub acs_url: Option<String>,
    pub acs_reference_number: Option<String>,
}

impl ElavonThreeDsResult {
    pub(super) fn authentication_data(&self) -> AuthenticationData {
        let authentication_stage = match self.trans_status {
            TransactionStatus::ChallengeRequired => {
                common_enums::AuthenticationStage::ChallengePending
            }
            _ if self.is_authenticated() => common_enums::AuthenticationStage::ReadyToAuthorize,
            _ => common_enums::AuthenticationStage::Failed,
        };
        AuthenticationData {
            authentication_stage: Some(authentication_stage),
            acs_signed_content: None,
            acs_reference_number: self.acs_reference_number.clone(),
            directory_server_id: None,
            scheme_id: None,
            trans_status: Some(self.trans_status.clone()),
            eci: self.eci.clone(),
            cavv: self.authentication_value.clone(),
            threeds_server_transaction_id: Some(self.three_ds_server_trans_id.clone()),
            message_version: self
                .message_version
                .as_deref()
                .and_then(|version| version.parse::<SemanticVersion>().ok()),
            ds_trans_id: self.ds_trans_id.clone(),
            acs_transaction_id: self.acs_trans_id.clone(),
            ucaf_collection_indicator: None,
            transaction_id: None,
            network_params: None,
            exemption_indicator: None,
            created_at: None,
            challenge_code: None,
            challenge_cancel: None,
            challenge_code_reason: None,
            message_extension: None,
            authentication_type: None,
        }
    }

    /// Y and A carry a CAVV the payment can use; N, R, U and the rest do not.
    fn is_authenticated(&self) -> bool {
        matches!(
            self.trans_status,
            TransactionStatus::Success | TransactionStatus::NotVerified
        )
    }

    fn failure(&self, status_code: u16) -> ErrorResponse {
        ErrorResponse {
            status_code,
            code: match self.trans_status {
                TransactionStatus::Success => "Y",
                TransactionStatus::Failure => "N",
                TransactionStatus::VerificationNotPerformed => "U",
                TransactionStatus::NotVerified => "A",
                TransactionStatus::Rejected => "R",
                TransactionStatus::ChallengeRequired => "C",
                TransactionStatus::ChallengeRequiredDecoupledAuthentication => "D",
                TransactionStatus::InformationOnly => "I",
                TransactionStatus::SecurePaymentConfirmationRequired => "S",
            }
            .to_string(),
            message: "3DS authentication failed".to_string(),
            reason: self
                .trans_status_reason
                .as_ref()
                .map(|reason| format!("transStatusReason {reason}")),
            attempt_status: Some(FlowStatus::Payment(AttemptStatus::AuthenticationFailed)),
            connector_transaction_id: Some(self.three_ds_server_trans_id.clone()),
            network_decline_code: None,
            network_advice_code: None,
            network_error_message: None,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum ElavonThreeDsAuthenticateResponse {
    Result {
        #[serde(rename = "aRes")]
        a_res: ElavonThreeDsResult,
        creq: Option<String>,
    },
    Error {
        error: ElavonThreeDsError,
    },
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<ElavonThreeDsAuthenticateResponse, Self>>
    for RouterDataV2<
        PreAuthenticate,
        PaymentFlowData,
        PaymentsPreAuthenticateData<T>,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<ElavonThreeDsAuthenticateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let http_code = item.http_code;
        let (status, response) = match item.response {
            ElavonThreeDsAuthenticateResponse::Error { error } => (
                item.router_data.resource_common_data.status,
                Err(error.into_error_response(http_code)),
            ),
            ElavonThreeDsAuthenticateResponse::Result { a_res, creq } => {
                let resource_id = Some(DomainResponseId::ConnectorTransactionId(
                    a_res.three_ds_server_trans_id.clone(),
                ));
                let reference_id = Some(a_res.three_ds_server_trans_id.clone());
                match (&a_res.trans_status, a_res.acs_url.clone(), creq) {
                    (TransactionStatus::ChallengeRequired, Some(acs_url), Some(creq)) => (
                        AttemptStatus::AuthenticationPending,
                        Ok(PaymentsResponseData::PreAuthenticateResponse {
                            resource_id,
                            authentication_data: Some(a_res.authentication_data()),
                            redirection_data: Some(Box::new(RedirectForm::Form {
                                endpoint: acs_url,
                                method: common_utils::request::Method::Post,
                                form_fields: HashMap::from([("creq".to_string(), creq)]),
                            })),
                            connector_response_reference_id: reference_id,
                            status_code: http_code,
                        }),
                    ),
                    (TransactionStatus::ChallengeRequired, _, _) => {
                        return Err(report!(ConnectorError::ResponseDeserializationFailed {
                            context: domain_types::errors::ResponseTransformationErrorContext {
                                http_status_code: Some(http_code),
                                additional_context: Some(
                                    "Elavon returned transStatus C without acsURL and creq"
                                        .to_string(),
                                ),
                            },
                        }))
                    }
                    _ if a_res.is_authenticated() => (
                        AttemptStatus::AuthenticationSuccessful,
                        Ok(PaymentsResponseData::PreAuthenticateResponse {
                            resource_id,
                            authentication_data: Some(a_res.authentication_data()),
                            redirection_data: None,
                            connector_response_reference_id: reference_id,
                            status_code: http_code,
                        }),
                    ),
                    _ => (
                        AttemptStatus::AuthenticationFailed,
                        Err(a_res.failure(http_code)),
                    ),
                }
            }
        };
        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            response,
            ..item.router_data
        })
    }
}

// ---- PostAuthenticate: /3ds2/challenge_result/{threeDSServerTransID} ----

#[derive(Debug, Deserialize)]
struct ElavonCRes {
    #[serde(rename = "threeDSServerTransID")]
    three_ds_server_trans_id: String,
}

/// Reads `threeDSServerTransID` from the `cres` the ACS posted back: a base64url JSON CRes.
pub(super) fn get_three_ds_server_trans_id<T: PaymentMethodDataTypes>(
    request: &PaymentsPostAuthenticateData<T>,
) -> Result<String, error_stack::Report<IntegrationError>> {
    let missing_cres = || {
        missing_field(
            "redirect_response",
            "Send the cres the ACS posted back in redirect_response.payload.",
        )
    };
    let payload = request
        .get_redirect_response_payload()
        .map_err(|_| missing_cres())?;
    let payload = payload.expose();
    let cres = payload
        .as_str()
        .or_else(|| payload.get("cres").and_then(|value| value.as_str()))
        .ok_or_else(missing_cres)?;
    let cres_id = get_three_ds_server_trans_id_from_cres(cres)?;
    check_cres_belongs_to_authentication(
        &cres_id,
        request
            .authentication_data
            .as_ref()
            .and_then(|data| data.threeds_server_transaction_id.as_deref()),
    )?;
    Ok(cres_id)
}

/// A `cres` replayed from another challenge on the same terminal would pull that result's
/// CAVV/ECI onto this payment, so its ID must match the one PreAuthenticate started.
pub(super) fn check_cres_belongs_to_authentication(
    cres_id: &str,
    started_id: Option<&str>,
) -> Result<(), error_stack::Report<IntegrationError>> {
    match started_id {
        Some(started_id) if started_id != cres_id => {
            Err(report!(IntegrationError::InvalidDataFormat {
                field_name: "redirect_response.payload.cres",
                context: IntegrationErrorContext {
                    additional_context: Some(format!(
                        "cres threeDSServerTransID {cres_id} does not match the \
                         authentication started for this payment ({started_id})"
                    )),
                    ..Default::default()
                },
            }))
        }
        _ => Ok(()),
    }
}

pub(super) fn get_three_ds_server_trans_id_from_cres(
    cres: &str,
) -> Result<String, error_stack::Report<IntegrationError>> {
    let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(cres.trim().trim_end_matches('='))
        .change_context(IntegrationError::InvalidDataFormat {
            field_name: "redirect_response.payload.cres",
            context: IntegrationErrorContext {
                additional_context: Some("cres is not base64url".to_string()),
                ..Default::default()
            },
        })?;
    serde_json::from_slice::<ElavonCRes>(&decoded)
        .map(|cres| cres.three_ds_server_trans_id)
        .change_context(IntegrationError::InvalidDataFormat {
            field_name: "redirect_response.payload.cres",
            context: IntegrationErrorContext {
                additional_context: Some("cres carries no threeDSServerTransID".to_string()),
                ..Default::default()
            },
        })
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum ElavonThreeDsChallengeResultResponse {
    Result(ElavonThreeDsResult),
    Error { error: ElavonThreeDsError },
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<ElavonThreeDsChallengeResultResponse, Self>>
    for RouterDataV2<
        PostAuthenticate,
        PaymentFlowData,
        PaymentsPostAuthenticateData<T>,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<ElavonThreeDsChallengeResultResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let http_code = item.http_code;
        let (status, response) = match item.response {
            ElavonThreeDsChallengeResultResponse::Error { error } => (
                item.router_data.resource_common_data.status,
                Err(error.into_error_response(http_code)),
            ),
            ElavonThreeDsChallengeResultResponse::Result(result) if result.is_authenticated() => (
                AttemptStatus::AuthenticationSuccessful,
                Ok(PaymentsResponseData::PostAuthenticateResponse {
                    authentication_data: Some(result.authentication_data()),
                    connector_response_reference_id: Some(result.three_ds_server_trans_id),
                    status_code: http_code,
                }),
            ),
            ElavonThreeDsChallengeResultResponse::Result(result) => (
                AttemptStatus::AuthenticationFailed,
                Err(result.failure(http_code)),
            ),
        };
        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            response,
            ..item.router_data
        })
    }
}

const THREE_DS_ERROR_BODY_MAX_CHARS: usize = 512;

/// Error body for a non-2xx answer from the 3DS Server (bad or expired token, bad request).
pub(super) fn build_three_ds_error_response(
    res: &domain_types::router_response_types::Response,
) -> ErrorResponse {
    #[derive(Deserialize)]
    struct Body {
        error: ElavonThreeDsError,
    }
    match serde_json::from_slice::<Body>(&res.response) {
        Ok(body) => body.error.into_error_response(res.status_code),
        Err(_) => ErrorResponse {
            status_code: res.status_code,
            code: NO_ERROR_CODE.to_string(),
            message: "Elavon 3DS Server error".to_string(),
            // A gateway error page can be large HTML; keep the start.
            reason: Some(
                String::from_utf8_lossy(&res.response)
                    .chars()
                    .take(THREE_DS_ERROR_BODY_MAX_CHARS)
                    .collect(),
            ),
            // An expired token (401) or a 5xx is not an issuer decision.
            attempt_status: None,
            connector_transaction_id: None,
            network_decline_code: None,
            network_advice_code: None,
            network_error_message: None,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        },
    }
}

// ---- Incoming webhooks: Converge Export Script ----

/// A Converge Export Script post: the transaction's result fields, form-encoded (ISO-8859-1),
/// sent after every transaction on the terminal. Fields not read here are ignored.
#[derive(Debug, Serialize, Deserialize)]
pub struct ElavonExportWebhook {
    // Absent on error exports (`errorCode`/`errorMessage` only).
    pub ssl_txn_id: Option<String>,
    pub ssl_transaction_type: Option<ElavonExportTransactionType>,
    pub ssl_result: Option<String>,
    pub ssl_result_message: Option<String>,
}

/// `ssl_transaction_type` as Converge reports it: the bare name (`SALE`) or the request name
/// (`ccsale`, either case).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ElavonExportTransactionType {
    #[serde(rename = "SALE", alias = "ccsale", alias = "CCSALE")]
    Sale,
    #[serde(rename = "AUTHONLY", alias = "ccauthonly", alias = "CCAUTHONLY")]
    AuthOnly,
    #[serde(
        rename = "COMPLETE",
        alias = "cccomplete",
        alias = "CCCOMPLETE",
        alias = "FORCE",
        alias = "ccforce",
        alias = "CCFORCE"
    )]
    Complete,
    #[serde(rename = "RETURN", alias = "ccreturn", alias = "CCRETURN")]
    Return,
    #[serde(rename = "DELETE", alias = "ccdelete", alias = "CCDELETE")]
    Delete,
    // A VOID (`ccvoid` of an unsettled sale) carries its own `ssl_txn_id`, which is not the
    // payment's connector transaction id, so it cannot be matched to a payment.
    #[serde(other)]
    Other,
}

impl ElavonExportWebhook {
    /// Converge reports `ssl_result` 0 for an approval and a non-zero value for a decline.
    /// Gateway errors carry `errorCode` and no `ssl_result`; they leave the payment as it was.
    fn is_approved(&self) -> bool {
        self.ssl_result.as_deref().map(str::trim) == Some("0")
    }

    fn has_result(&self) -> bool {
        self.ssl_result
            .as_deref()
            .is_some_and(|result| !result.trim().is_empty())
    }

    pub fn transaction_type(&self) -> ElavonExportTransactionType {
        self.ssl_transaction_type
            .unwrap_or(ElavonExportTransactionType::Other)
    }

    pub fn transaction_id(&self) -> Result<String, error_stack::Report<WebhookError>> {
        self.ssl_txn_id
            .clone()
            .filter(|id| !id.trim().is_empty())
            .ok_or_else(|| report!(WebhookError::WebhookReferenceIdNotFound))
            .attach_printable("elavon webhook: the export has no ssl_txn_id")
    }

    pub fn event_type(&self) -> EventType {
        if self.ssl_txn_id.is_none() || !self.has_result() {
            return EventType::IncomingWebhookEventUnspecified;
        }
        match (self.transaction_type(), self.is_approved()) {
            (ElavonExportTransactionType::Sale, true) => EventType::PaymentIntentSuccess,
            (ElavonExportTransactionType::Sale, false) => EventType::PaymentIntentFailure,
            (ElavonExportTransactionType::AuthOnly, true) => {
                EventType::PaymentIntentAuthorizationSuccess
            }
            (ElavonExportTransactionType::AuthOnly, false) => {
                EventType::PaymentIntentAuthorizationFailure
            }
            (ElavonExportTransactionType::Complete, true) => EventType::PaymentIntentCaptureSuccess,
            (ElavonExportTransactionType::Complete, false) => {
                EventType::PaymentIntentCaptureFailure
            }
            (ElavonExportTransactionType::Return, true) => EventType::RefundSuccess,
            (ElavonExportTransactionType::Return, false) => EventType::RefundFailure,
            (ElavonExportTransactionType::Delete, true) => EventType::PaymentIntentCancelled,
            (ElavonExportTransactionType::Delete, false) => EventType::PaymentIntentCancelFailure,
            (ElavonExportTransactionType::Other, _) => EventType::IncomingWebhookEventUnspecified,
        }
    }

    pub fn payment_status(&self) -> Result<AttemptStatus, error_stack::Report<WebhookError>> {
        Ok(match (self.transaction_type(), self.is_approved()) {
            (ElavonExportTransactionType::Sale | ElavonExportTransactionType::Complete, true) => {
                AttemptStatus::Charged
            }
            (ElavonExportTransactionType::Sale, false) => AttemptStatus::Failure,
            (ElavonExportTransactionType::AuthOnly, true) => AttemptStatus::Authorized,
            (ElavonExportTransactionType::AuthOnly, false) => AttemptStatus::AuthorizationFailed,
            (ElavonExportTransactionType::Complete, false) => AttemptStatus::CaptureFailed,
            (ElavonExportTransactionType::Delete, true) => AttemptStatus::Voided,
            (ElavonExportTransactionType::Delete, false) => AttemptStatus::VoidFailed,
            (ElavonExportTransactionType::Return | ElavonExportTransactionType::Other, _) => {
                return Err(report!(WebhookError::WebhookEventTypeNotFound))
                    .attach_printable("elavon webhook: the export is not a payment transaction");
            }
        })
    }

    pub fn refund_status(
        &self,
    ) -> Result<common_enums::RefundStatus, error_stack::Report<WebhookError>> {
        match self.transaction_type() {
            ElavonExportTransactionType::Return if self.is_approved() => {
                Ok(common_enums::RefundStatus::Success)
            }
            ElavonExportTransactionType::Return => Ok(common_enums::RefundStatus::Failure),
            _ => Err(report!(WebhookError::WebhookEventTypeNotFound))
                .attach_printable("elavon webhook: the export is not a refund"),
        }
    }
}
