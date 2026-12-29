use super::*;

// These needs to be accepted from SDK, need to be done after 1.0.0 stability as API contract will change
const GOOGLEPAY_API_VERSION_MINOR: u8 = 0;
const GOOGLEPAY_API_VERSION: u8 = 2;

#[derive(Debug, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum NoonChannels {
    Web,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum NoonSubscriptionType {
    Unscheduled,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonSubscriptionData {
    #[serde(rename = "type")]
    pub(super) subscription_type: NoonSubscriptionType,
    //Short description about the subscription.
    pub(super) name: String,
    /// Noon rejects a subscription without it (5105 "subscription.maxAmount is missing");
    /// Authorize always sets it from the mandate amount.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) max_amount: Option<StringMajorUnit>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonBillingAddress {
    pub(super) street: Option<Secret<String>>,
    pub(super) street2: Option<Secret<String>>,
    pub(super) city: Option<Secret<String>>,
    pub(super) state_province: Option<Secret<String>>,
    pub(super) country: Option<CountryAlpha2>,
    pub(super) postal_code: Option<Secret<String>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonBilling {
    pub(super) address: NoonBillingAddress,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonOrder {
    pub(super) amount: StringMajorUnit,
    pub(super) currency: Option<enums::Currency>,
    pub(super) channel: NoonChannels,
    pub(super) category: Option<String>,
    pub(super) reference: String,
    //Short description of the order.
    pub(super) name: String,
    pub(super) nvp: Option<NoonOrderNvp>,
    pub(super) ip_address: Option<Secret<String, pii::IpAddress>>,
}

#[derive(Debug, Serialize)]
pub struct NoonOrderNvp {
    #[serde(flatten)]
    inner: std::collections::BTreeMap<String, Secret<String>>,
}

fn get_value_as_string(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(string) => string.to_owned(),
        serde_json::Value::Null
        | serde_json::Value::Bool(_)
        | serde_json::Value::Number(_)
        | serde_json::Value::Array(_)
        | serde_json::Value::Object(_) => value.to_string(),
    }
}

impl NoonOrderNvp {
    pub fn new(metadata: &serde_json::Value) -> Self {
        let metadata_as_string = metadata.to_string();
        let hash_map: std::collections::BTreeMap<String, serde_json::Value> =
            serde_json::from_str(&metadata_as_string).unwrap_or(std::collections::BTreeMap::new());
        let inner = hash_map
            .into_iter()
            .enumerate()
            .map(|(index, (hs_key, hs_value))| {
                let noon_key = format!("{}", index + 1);
                // to_string() function on serde_json::Value returns a string with "" quotes. Noon doesn't allow this. Hence get_value_as_string function
                let noon_value = format!("{hs_key}={}", get_value_as_string(&hs_value));
                (noon_key, Secret::new(noon_value))
            })
            .collect();
        Self { inner }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum NoonPaymentActions {
    Authorize,
    Sale,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonConfiguration {
    pub(super) tokenize_c_c: Option<bool>,
    pub(super) payment_action: NoonPaymentActions,
    pub(super) return_url: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonSubscription {
    pub(super) subscription_identifier: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonCard<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
{
    name_on_card: Option<Secret<String>>,
    number_plain: RawCardNumber<T>,
    expiry_month: Secret<String>,
    expiry_year: Secret<String>,
    cvv: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonApplePayPaymentMethod {
    pub display_name: String,
    pub network: String,
    #[serde(rename = "type")]
    pub pm_type: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonApplePayHeader {
    ephemeral_public_key: Secret<String>,
    public_key_hash: Secret<String>,
    transaction_id: Secret<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct NoonApplePaymentData {
    version: Secret<String>,
    data: Secret<String>,
    signature: Secret<String>,
    header: NoonApplePayHeader,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonApplePayData {
    payment_data: NoonApplePaymentData,
    payment_method: NoonApplePayPaymentMethod,
    transaction_identifier: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonApplePayTokenData {
    token: NoonApplePayData,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonApplePay {
    payment_info: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonGooglePay {
    api_version_minor: u8,
    api_version: u8,
    payment_method_data: NoonGooglePayPaymentMethodData,
}

/// Google Pay `paymentMethodData` as Noon reads it: Google's camelCase keys
/// (`tokenizationData`), not the snake_case of the shared domain type.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonGooglePayPaymentMethodData {
    #[serde(rename = "type")]
    pm_type: String,
    description: String,
    info: GooglePayPaymentMethodInfo,
    tokenization_data: GpayEncryptedTokenizationData,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonPayPal {
    return_url: String,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", content = "data", rename_all = "UPPERCASE")]
pub enum NoonPaymentData<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    Card(NoonCard<T>),
    Subscription(NoonSubscription),
    ApplePay(NoonApplePay),
    GooglePay(NoonGooglePay),
    PayPal(NoonPayPal),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NoonApiOperations {
    Initiate,
    Capture,
    Reverse,
    Refund,
    CancelSubscription,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonPaymentsRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    pub(super) api_operation: NoonApiOperations,
    pub(super) order: NoonOrder,
    pub(super) configuration: NoonConfiguration,
    pub(super) payment_data: NoonPaymentData<T>,
    pub(super) subscription: Option<NoonSubscriptionData>,
    pub(super) billing: Option<NoonBilling>,
}

/// The billing address Noon should receive, or `None` when it carries no address
/// fields at all.
///
/// Direct (hyperswitch) reaches `None` naturally: an Apple Pay token's billing
/// contact holds only email/phone, so the unified address is
/// `Address { address: None, .. }` and `.and_then(|b| b.address.as_ref())`
/// short-circuits. Prism's grpc -> domain conversion always yields
/// `Some(AddressDetails)`, so that chain can never short-circuit and Noon was
/// sent an all-null `billing` object where Direct sends `null`.
///
/// Only an entirely-empty address is treated as absent; present-but-empty
/// strings are preserved.
pub(super) fn get_optional_billing_address(flow_data: &PaymentFlowData) -> Option<&AddressDetails> {
    flow_data
        .get_optional_billing()
        .and_then(|billing_address| billing_address.address.as_ref())
        .filter(|address| **address != AddressDetails::default())
}

pub(super) const NOON_DOCS_URL: &str = "https://docs.noonpayments.com/";

/// `IntegrationError::NotSupported` for a payment method Noon's order API does not accept.
pub(super) fn noon_payment_method_not_supported(
    payment_method: impl std::fmt::Display,
) -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::NotSupported {
        message: utils::get_unimplemented_payment_method_error_message("Noon"),
        connector: "Noon",
        context: IntegrationErrorContext {
            suggested_action: Some(
                "Pay with a card, an encrypted Apple Pay or Google Pay token, or PayPal; \
                 Noon's order API accepts no other payment data"
                    .to_string(),
            ),
            doc_url: Some(NOON_DOCS_URL.to_string()),
            additional_context: Some(format!("{payment_method} is not supported by Noon")),
        },
    })
}

/// Noon `configuration.paymentAction` for a capture method.
///
/// Noon only knows AUTHORIZE and SALE, so multiple / scheduled capture is refused before
/// any request is built. A zero amount is never sent as a SALE.
pub(crate) fn get_noon_payment_action(
    capture_method: Option<enums::CaptureMethod>,
    is_zero_amount: bool,
) -> Result<NoonPaymentActions, error_stack::Report<IntegrationError>> {
    let payment_action = match capture_method {
        Some(enums::CaptureMethod::Automatic)
        | Some(enums::CaptureMethod::SequentialAutomatic)
        | None => NoonPaymentActions::Sale,
        Some(enums::CaptureMethod::Manual) => NoonPaymentActions::Authorize,
        Some(capture_method @ enums::CaptureMethod::ManualMultiple)
        | Some(capture_method @ enums::CaptureMethod::Scheduled) => {
            return Err(error_stack::report!(IntegrationError::NotSupported {
                message: format!("capture_method {capture_method}"),
                connector: "Noon",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Use capture_method AUTOMATIC (Noon SALE) or MANUAL (Noon AUTHORIZE \
                         followed by a capture)"
                            .to_string(),
                    ),
                    doc_url: Some(NOON_DOCS_URL.to_string()),
                    additional_context: Some(
                        "Noon's paymentAction supports only AUTHORIZE and SALE".to_string(),
                    ),
                },
            }));
        }
    };
    Ok(if is_zero_amount {
        NoonPaymentActions::Authorize
    } else {
        payment_action
    })
}

/// Noon `paymentData` for the payment methods its order API accepts: CARD, APPLEPAY and
/// GOOGLEPAY (encrypted tokens only; Noon decrypts them itself) and PAYPAL.
pub(crate) fn build_noon_payment_data<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    payment_method_data: &PaymentMethodData<T>,
    flow_data: &PaymentFlowData,
    router_return_url: Option<String>,
) -> Result<NoonPaymentData<T>, error_stack::Report<IntegrationError>> {
    match payment_method_data {
        PaymentMethodData::Card(card) => Ok(NoonPaymentData::Card(NoonCard {
            name_on_card: flow_data.get_optional_billing_full_name(),
            number_plain: card.card_number.clone(),
            expiry_month: card.card_exp_month.clone(),
            expiry_year: card.get_expiry_year_4_digit(),
            cvv: card.card_cvc.clone(),
        })),
        PaymentMethodData::Wallet(wallet_data) => match wallet_data {
            WalletData::GooglePay(google_pay_data) => match &google_pay_data.tokenization_data {
                GpayTokenizationData::Encrypted(encrypted_data) => {
                    Ok(NoonPaymentData::GooglePay(NoonGooglePay {
                        api_version_minor: GOOGLEPAY_API_VERSION_MINOR,
                        api_version: GOOGLEPAY_API_VERSION,
                        payment_method_data: NoonGooglePayPaymentMethodData {
                            pm_type: google_pay_data.pm_type.clone(),
                            description: google_pay_data.description.clone(),
                            info: google_pay_data.info.clone(),
                            tokenization_data: encrypted_data.clone(),
                        },
                    }))
                }
                GpayTokenizationData::Decrypted(_) => Err(noon_payment_method_not_supported(
                    "Google Pay with a pre-decrypted token",
                )),
            },
            WalletData::ApplePay(apple_pay_data) => match &apple_pay_data.payment_data {
                ApplePayPaymentData::Encrypted(_) => {
                    let payment_token_data = NoonApplePayTokenData {
                        token: NoonApplePayData {
                            payment_data: wallet_data
                                .get_wallet_token_as_json("Apple Pay".to_string())?,
                            payment_method: NoonApplePayPaymentMethod {
                                display_name: apple_pay_data.payment_method.display_name.clone(),
                                network: apple_pay_data.payment_method.network.clone(),
                                pm_type: apple_pay_data.payment_method.pm_type.clone(),
                            },
                            transaction_identifier: Secret::new(
                                apple_pay_data.transaction_identifier.clone(),
                            ),
                        },
                    };
                    let payment_token = payment_token_data
                        .encode_to_string_of_json()
                        .change_context(IntegrationError::RequestEncodingFailed {
                            context: IntegrationErrorContext {
                                suggested_action: Some(
                                    "Check that the Apple Pay payment token is complete"
                                        .to_string(),
                                ),
                                doc_url: Some(NOON_DOCS_URL.to_string()),
                                additional_context: Some(
                                    "failed to encode Noon APPLEPAY paymentInfo".to_string(),
                                ),
                            },
                        })?;
                    Ok(NoonPaymentData::ApplePay(NoonApplePay {
                        payment_info: Secret::new(payment_token),
                    }))
                }
                ApplePayPaymentData::Decrypted(_) => Err(noon_payment_method_not_supported(
                    "Apple Pay with a pre-decrypted token",
                )),
            },
            WalletData::PaypalRedirect(_) => Ok(NoonPaymentData::PayPal(NoonPayPal {
                return_url: router_return_url.ok_or_else(|| {
                    error_stack::report!(IntegrationError::MissingRequiredField {
                        field_name: "router_return_url",
                        context: IntegrationErrorContext {
                            suggested_action: Some(
                                "Pass return_url: Noon redirects the payer back to it after PayPal"
                                    .to_string(),
                            ),
                            doc_url: Some(NOON_DOCS_URL.to_string()),
                            additional_context: None,
                        },
                    })
                })?,
            })),
            WalletData::AliPayQr(_)
            | WalletData::AliPayRedirect(_)
            | WalletData::AliPayHkRedirect(_)
            | WalletData::AliPayHkQr(_)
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
            | WalletData::BluecodeRedirect { .. }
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
            | WalletData::RabbitLinePayQr(_) => Err(noon_payment_method_not_supported(
                PaymentMethodDataType::from(payment_method_data.clone()),
            )),
        },
        PaymentMethodData::CardRedirect(_)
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
        | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
        | PaymentMethodData::WalletProxy(_)
        | PaymentMethodData::CardDetailsForNetworkTransactionId(_) => {
            Err(noon_payment_method_not_supported(
                PaymentMethodDataType::from(payment_method_data.clone()),
            ))
        }
    }
}

/// A text Noon accepts as `order.name` / `subscription.name`: whitespace runs collapsed
/// to a single space, no leading/trailing whitespace, at most 50 characters (Noon's
/// limit). `None` when nothing is left, so a blank description counts as absent.
pub(crate) fn normalize_noon_order_name(raw: &str) -> Option<String> {
    let collapsed = raw.split_whitespace().fold(String::new(), |mut acc, word| {
        if !acc.is_empty() {
            acc.push(' ');
        }
        acc.push_str(word);
        acc
    });
    let name: String = collapsed.chars().take(50).collect();
    let name = name.trim_end().to_string();
    (!name.is_empty()).then_some(name)
}

/// Noon `order.name` from the payment description; absent or blank is refused.
pub(super) fn get_noon_order_name(
    flow_data: &PaymentFlowData,
) -> Result<String, error_stack::Report<IntegrationError>> {
    flow_data
        .description
        .as_deref()
        .and_then(normalize_noon_order_name)
        .ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "description",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Pass a description: Noon requires order.name on every order".to_string(),
                    ),
                    doc_url: Some(NOON_DOCS_URL.to_string()),
                    additional_context: None,
                },
            })
        })
}
#[derive(Default, Debug, Deserialize, Serialize, strum::Display)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[strum(serialize_all = "UPPERCASE")]
pub enum NoonPaymentStatus {
    Initiated,
    Authorized,
    Captured,
    PartiallyCaptured,
    PartiallyRefunded,
    PaymentInfoAdded,
    #[serde(rename = "3DS_ENROLL_INITIATED")]
    ThreeDsEnrollInitiated,
    #[serde(rename = "3DS_ENROLL_CHECKED")]
    ThreeDsEnrollChecked,
    #[serde(rename = "3DS_RESULT_VERIFIED")]
    ThreeDsResultVerified,
    MarkedForReview,
    Authenticated,
    PartiallyReversed,
    #[default]
    Pending,
    Cancelled,
    Failed,
    Refunded,
    Expired,
    Reversed,
    Rejected,
    Locked,
    /// Any order status Noon adds later (or `TOKENIZED`, which only the tokenization API
    /// returns). Never terminal: the attempt keeps the status it already had.
    #[serde(other)]
    Unknown,
}

/// Maps Noon's `order.status` to an `AttemptStatus` (spec ## Status Mappings).
///
/// `LOCKED` and any unrecognised status leave the attempt's `current_status` unchanged,
/// so neither can move a payment into a terminal state.
pub(crate) fn get_payment_status(
    item: NoonPaymentStatus,
    current_status: AttemptStatus,
) -> AttemptStatus {
    match item {
        NoonPaymentStatus::Authorized => AttemptStatus::Authorized,
        // A partial capture is `PartialCharged`, not `Charged`, so neither PSync nor the
        // webhook implies the full authorised amount was taken; PSync additionally reports the
        // captured total. Refunds are tracked on the refund, not the attempt, so a refunded
        // order stays `Charged`.
        NoonPaymentStatus::PartiallyCaptured => AttemptStatus::PartialCharged,
        NoonPaymentStatus::Captured
        | NoonPaymentStatus::PartiallyRefunded
        | NoonPaymentStatus::Refunded => AttemptStatus::Charged,
        NoonPaymentStatus::Reversed | NoonPaymentStatus::PartiallyReversed => AttemptStatus::Voided,
        NoonPaymentStatus::Cancelled | NoonPaymentStatus::Expired => {
            AttemptStatus::AuthenticationFailed
        }
        NoonPaymentStatus::ThreeDsEnrollInitiated | NoonPaymentStatus::ThreeDsEnrollChecked => {
            AttemptStatus::AuthenticationPending
        }
        NoonPaymentStatus::ThreeDsResultVerified => AttemptStatus::AuthenticationSuccessful,
        NoonPaymentStatus::Failed | NoonPaymentStatus::Rejected => AttemptStatus::Failure,
        NoonPaymentStatus::Pending | NoonPaymentStatus::MarkedForReview => AttemptStatus::Pending,
        NoonPaymentStatus::Initiated
        | NoonPaymentStatus::PaymentInfoAdded
        | NoonPaymentStatus::Authenticated => AttemptStatus::Started,
        NoonPaymentStatus::Locked | NoonPaymentStatus::Unknown => current_status,
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct NoonSubscriptionObject {
    pub(super) identifier: Secret<String>,
}

#[derive(Default, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonPaymentsOrderResponse {
    pub(super) status: NoonPaymentStatus,
    pub(super) id: u64,
    pub(super) error_code: u64,
    pub(super) error_message: Option<String>,
    reference: Option<String>,
    /// Major-unit total Noon has captured on the order (absent on some responses).
    total_captured_amount: Option<f64>,
    currency: Option<enums::Currency>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonCheckoutData {
    post_url: url::Url,
}

/// Noon transaction type (`result.transaction.type`).
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NoonTransactionType {
    Authorize,
    Sale,
    Capture,
    Reverse,
    Refund,
    #[serde(other)]
    Unknown,
}

/// The transaction Noon created for this operation (`result.transaction`). Every field is
/// optional: an absent value is simply not reported.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonTransactionResponse {
    id: Option<String>,
    #[serde(rename = "type")]
    transaction_type: Option<NoonTransactionType>,
    /// Informational only: the attempt status is always derived from `order.status`.
    status: Option<String>,
    authorization_code: Option<String>,
    pub(super) advice_code: Option<String>,
    pub(super) raw_external_message: Option<String>,
}

/// Address verification result (`result.avs`). Noon documents no closed set of values,
/// so the status is passed through as received.
#[derive(Debug, Serialize, Deserialize)]
pub struct NoonAvsResult {
    status: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonPaymentsResponseResult {
    pub(super) order: NoonPaymentsOrderResponse,
    checkout_data: Option<NoonCheckoutData>,
    subscription: Option<NoonSubscriptionObject>,
    pub(super) transaction: Option<NoonTransactionResponse>,
    avs: Option<NoonAvsResult>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct NoonPaymentsResponse {
    pub(super) result: NoonPaymentsResponseResult,
}

/// Issuer / AVS data for `PaymentFlowData.connector_response`.
///
/// Apple Pay and Google Pay report the authorization code only; cards also report the
/// AVS result as `payment_checks.avs_result`. Nothing is reported when Noon sent neither.
fn build_noon_connector_response(
    result: &NoonPaymentsResponseResult,
    flow_data: &PaymentFlowData,
) -> Option<ConnectorResponseData> {
    let auth_code = result
        .transaction
        .as_ref()
        .and_then(|transaction| transaction.authorization_code.clone());

    if flow_data.payment_method == enums::PaymentMethod::Wallet {
        return match flow_data.payment_method_type {
            Some(wallet_type @ enums::PaymentMethodType::ApplePay)
            | Some(wallet_type @ enums::PaymentMethodType::GooglePay) => auth_code
                .map(|auth_code| ConnectorResponseData::with_auth_code(auth_code, wallet_type)),
            Some(_) | None => None,
        };
    }
    if flow_data.payment_method != enums::PaymentMethod::Card {
        return None;
    }

    let avs_result = result.avs.as_ref().and_then(|avs| avs.status.clone());
    if avs_result.is_none() && auth_code.is_none() {
        return None;
    }
    Some(ConnectorResponseData::with_additional_payment_method_data(
        AdditionalPaymentMethodConnectorResponse::Card {
            authentication_data: None,
            payment_checks: avs_result
                .map(|avs_result| serde_json::json!({ "avs_result": avs_result })),
            card_network: None,
            domestic_network: None,
            auth_code,
            // Noon's order response carries only the AVS result and the auth code; it
            // returns no card metadata.
            processor_card_network: None,
            card_subtype: None,
            card_segment_type: None,
            funding_source: None,
            card_type: None,
            issuer_name: None,
            issuer_country: None,
        },
    ))
}

/// The attempt status, flow response and connector response for one Noon order response.
pub(crate) struct NoonPaymentsResponseOutcome {
    pub(crate) status: AttemptStatus,
    pub(crate) response: Result<PaymentsResponseData, ErrorResponse>,
    pub(crate) connector_response: Option<ConnectorResponseData>,
    /// What Noon reports as captured so far, when it reports a positive total.
    pub(crate) amount_captured: Option<Money>,
}

/// Shared mapper for every Noon response that carries `result.order`.
///
/// A 2xx is a failure only when the mapped order status is `Failure` or
/// `AuthenticationFailed` (FAILED, REJECTED, CANCELLED, EXPIRED). Noon keeps the
/// `errorMessage` of a later failed operation on the order (e.g. a CAPTURED order after a
/// rejected refund), so an error message on any other status is not a payment failure.
pub(crate) fn map_noon_payments_response(
    result: NoonPaymentsResponseResult,
    flow_data: &PaymentFlowData,
    http_code: u16,
) -> NoonPaymentsResponseOutcome {
    map_noon_payments_response_for_flow(result, flow_data, http_code, false)
}

fn map_noon_payments_response_for_flow(
    result: NoonPaymentsResponseResult,
    flow_data: &PaymentFlowData,
    http_code: u16,
    is_capture: bool,
) -> NoonPaymentsResponseOutcome {
    let connector_response = build_noon_connector_response(&result, flow_data);
    let amount_captured = noon_amount_captured(&result.order, flow_data, http_code);
    let NoonPaymentsResponseResult {
        order,
        checkout_data,
        subscription,
        transaction,
        avs: _,
    } = result;
    let is_capture_reversal = is_capture
        && matches!(
            order.status,
            NoonPaymentStatus::Reversed | NoonPaymentStatus::PartiallyReversed
        );
    let status = if is_capture_reversal {
        AttemptStatus::CaptureFailed
    } else {
        get_payment_status(order.status, flow_data.status)
    };
    let connector_transaction_id = order.id.to_string();

    let response = match status {
        _ if is_capture_reversal
            || matches!(
                status,
                AttemptStatus::Failure | AttemptStatus::AuthenticationFailed
            ) =>
        {
            let (network_advice_code, network_error_message) = transaction
                .map(|transaction| (transaction.advice_code, transaction.raw_external_message))
                .unwrap_or((None, None));
            Err(ErrorResponse {
                code: if order.error_code == 0 {
                    NO_ERROR_CODE.to_string()
                } else {
                    order.error_code.to_string()
                },
                message: order
                    .error_message
                    .clone()
                    .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                reason: order.error_message,
                status_code: http_code,
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: Some(connector_transaction_id),
                network_advice_code,
                network_decline_code: None,
                network_error_message,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        }
        _ => {
            let redirection_data = checkout_data.map(|checkout_data| {
                Box::new(RedirectForm::Form {
                    endpoint: checkout_data.post_url.to_string(),
                    method: Method::Post,
                    form_fields: std::collections::HashMap::new(),
                })
            });
            let mandate_reference = subscription.map(|subscription_data| {
                Box::new(MandateReference {
                    connector_mandate_id: Some(subscription_data.identifier.expose()),
                    payment_method_id: None,
                    connector_mandate_request_reference_id: None,
                    mandate_metadata: None,
                })
            });
            // The merchant reference is what RSync's getbyreference lookup needs; callers
            // carry it back through connector_feature_data.
            let connector_metadata = order.reference.as_ref().and_then(|order_reference| {
                serde_json::to_value(NoonConnectorMetadata {
                    order_reference: order_reference.clone(),
                })
                .ok()
            });
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(connector_transaction_id.clone()),
                redirection_data,
                mandate_reference,
                connector_metadata,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: order.reference.or(Some(connector_transaction_id)),
                incremental_authorization_allowed: None,
                status_code: http_code,
                splits: None,
                payment_account_reference: None,
            })
        }
    };

    NoonPaymentsResponseOutcome {
        status,
        response,
        connector_response,
        amount_captured,
    }
}

/// The captured total as `Money`, so a partial capture is not recorded as the full authorized
/// amount. Currency is the order's own, else the payment's. `None` when Noon reports no
/// positive total or the amount cannot be converted (the amount is then simply not reported).
fn noon_amount_captured(
    order: &NoonPaymentsOrderResponse,
    flow_data: &PaymentFlowData,
    http_code: u16,
) -> Option<Money> {
    let total = order.total_captured_amount.filter(|total| *total > 0.0)?;
    let currency = order
        .currency
        .or_else(|| flow_data.money.as_ref().map(Money::currency))?;
    utils::response_amount_to_money(
        &FloatMajorUnitForConnector,
        FloatMajorUnit(total),
        currency,
        http_code,
        ConnectorEnum::Noon,
    )
    .ok()
}

impl<F, T> TryFrom<ResponseRouterData<NoonPaymentsResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, T, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<NoonPaymentsResponse, Self>) -> Result<Self, Self::Error> {
        Ok(convert_noon_payments_response(
            item.response,
            item.router_data,
            item.http_code,
            false,
        ))
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(transparent)]
pub struct NoonPaymentsCaptureResponse(NoonPaymentsResponse);

impl TryFrom<ResponseRouterData<NoonPaymentsCaptureResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<NoonPaymentsCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Ok(convert_noon_payments_response(
            item.response.0,
            item.router_data,
            item.http_code,
            true,
        ))
    }
}

fn convert_noon_payments_response<F, T>(
    response: NoonPaymentsResponse,
    router_data: RouterDataV2<F, PaymentFlowData, T, PaymentsResponseData>,
    http_code: u16,
    is_capture: bool,
) -> RouterDataV2<F, PaymentFlowData, T, PaymentsResponseData> {
    let NoonPaymentsResponseOutcome {
        status,
        response,
        connector_response,
        amount_captured,
    } = map_noon_payments_response_for_flow(
        response.result,
        &router_data.resource_common_data,
        http_code,
        is_capture,
    );
    let resource_common_data = router_data.resource_common_data;
    RouterDataV2 {
        resource_common_data: PaymentFlowData {
            status,
            connector_response: connector_response
                .or(resource_common_data.connector_response.clone()),
            captured_money: amount_captured.or(resource_common_data.captured_money.clone()),
            ..resource_common_data
        },
        response,
        ..router_data
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonActionTransaction {
    pub(super) amount: StringMajorUnit,
    pub(super) currency: enums::Currency,
    pub(super) transaction_reference: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonActionOrder {
    pub(super) id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonPaymentsActionRequest {
    pub(super) api_operation: NoonApiOperations,
    pub(super) order: NoonActionOrder,
    pub(super) transaction: NoonActionTransaction,
}

#[derive(Debug, Default, Deserialize, Clone, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum RefundStatus {
    Success,
    Failed,
    /// Spelling the live sandbox uses for a failed REFUND transaction.
    Failure,
    #[default]
    Pending,
    /// Any status Noon adds later; kept non-terminal.
    #[serde(other)]
    Unknown,
}

impl From<RefundStatus> for enums::RefundStatus {
    fn from(item: RefundStatus) -> Self {
        match item {
            RefundStatus::Success => Self::Success,
            RefundStatus::Failed | RefundStatus::Failure => Self::Failure,
            RefundStatus::Pending | RefundStatus::Unknown => Self::Pending,
        }
    }
}

/// `connector_metadata` Authorize hands back and RSync reads from `connector_feature_data`.
#[derive(Debug, Serialize, Deserialize)]
pub struct NoonConnectorMetadata {
    pub order_reference: String,
}

/// Noon webhook `eventType` (spec ## Webhook Events). Noon documents the PascalCase spelling;
/// the UPPERCASE aliases accept the casing seen in older samples.
#[derive(Debug, Deserialize, strum::Display)]
pub enum NoonWebhookEventTypes {
    #[serde(rename = "3DS")]
    #[strum(serialize = "3DS")]
    ThreeDs,
    #[serde(alias = "AUTHENTICATE")]
    Authenticate,
    #[serde(alias = "AUTHORIZE")]
    Authorize,
    #[serde(alias = "CANCEL")]
    Cancel,
    #[serde(alias = "CAPTURE")]
    Capture,
    #[serde(alias = "FAIL")]
    Fail,
    #[serde(alias = "LOCK")]
    Lock,
    #[serde(alias = "REFUND")]
    Refund,
    #[serde(alias = "REJECT")]
    Reject,
    #[serde(alias = "REVERSE")]
    Reverse,
    #[serde(alias = "REVIEW")]
    Review,
    #[serde(alias = "SALE")]
    Sale,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonWebhookObject {
    pub order_status: NoonPaymentStatus,
    pub order_id: u64,
    pub event_type: NoonWebhookEventTypes,
    /// Merchant reference sent as `transaction.transactionReference` on REFUND / REVERSE;
    /// Noon echoes it on the matching event.
    pub merchant_txn_ref: Option<String>,
    /// The merchant's order reference (`order.reference` sent on INITIATE), echoed by Noon.
    pub merchant_order_ref: Option<String>,
}

/// This from will ensure that webhook body would be properly parsed into PSync response
impl From<NoonWebhookObject> for NoonPaymentsResponse {
    fn from(value: NoonWebhookObject) -> Self {
        Self {
            result: NoonPaymentsResponseResult {
                order: NoonPaymentsOrderResponse {
                    status: value.order_status,
                    id: value.order_id,
                    //For successful payments Noon Always populates error_code as 0.
                    error_code: 0,
                    error_message: None,
                    reference: None,
                    total_captured_amount: None,
                    currency: None,
                },
                checkout_data: None,
                subscription: None,
                transaction: None,
                avs: None,
            },
        }
    }
}
