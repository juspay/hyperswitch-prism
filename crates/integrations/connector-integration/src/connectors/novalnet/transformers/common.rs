use super::*;

/// Default locale
pub(super) const DEFAULT_LOCALE: &str = "en";

/// Novalnet API parameter reference, cited in request-validation errors
pub(super) const NOVALNET_API_DOC_URL: &str =
    "https://developer.novalnet.de/onlinepayments/apiparameterreference";

pub(super) const MINIMAL_CUSTOMER_DATA_PASSED: i64 = 1;
pub(super) const CREATE_TOKEN_REQUIRED: i8 = 1;

const TEST_MODE_ENABLED: i8 = 1;
const TEST_MODE_DISABLED: i8 = 0;

pub(super) fn get_test_mode(item: Option<bool>) -> i8 {
    match item {
        Some(true) => TEST_MODE_ENABLED,
        Some(false) | None => TEST_MODE_DISABLED,
    }
}

#[derive(Debug, Copy, Serialize, Deserialize, Clone)]
pub enum NovalNetPaymentTypes {
    CREDITCARD,
    PAYPAL,
    GOOGLEPAY,
    APPLEPAY,
    #[serde(rename = "DIRECT_DEBIT_SEPA")]
    DirectDebitSepa,
    #[serde(rename = "DIRECT_DEBIT_ACH")]
    DirectDebitAch,
}

#[derive(Default, Debug, Serialize, Clone)]
pub struct NovalnetPaymentsRequestMerchant {
    pub(super) signature: Secret<String>,
    pub(super) tariff: Secret<String>,
}

#[derive(Default, Debug, Serialize, Clone)]
pub struct NovalnetPaymentsRequestBilling {
    pub(super) house_no: Option<Secret<String>>,
    pub(super) street: Option<Secret<String>>,
    pub(super) city: Option<Secret<String>>,
    pub(super) zip: Option<Secret<String>>,
    pub(super) country_code: Option<common_enums::CountryAlpha2>,
}

#[derive(Default, Debug, Serialize, Clone)]
pub struct NovalnetPaymentsRequestCustomer {
    pub(super) first_name: Option<Secret<String>>,
    pub(super) last_name: Option<Secret<String>>,
    pub(super) email: pii::Email,
    pub(super) mobile: Option<Secret<String>>,
    pub(super) billing: Option<NovalnetPaymentsRequestBilling>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) shipping: Option<NovalnetPaymentsRequestShipping>,
    pub(super) no_nc: i64,
    pub(super) birth_date: Option<String>, // Mandatory for SEPA Guarantee Payment
}

#[derive(Default, Debug, Serialize, Clone)]
pub struct NovalnetPaymentsRequestShipping {
    first_name: Option<Secret<String>>,
    last_name: Option<Secret<String>>,
    email: Option<pii::Email>,
    tel: Option<Secret<String>>,
    street: Option<Secret<String>>,
    city: Option<Secret<String>>,
    zip: Option<Secret<String>>,
    state: Option<Secret<String>>,
    country_code: Option<common_enums::CountryAlpha2>,
}

/// Builds `customer.shipping` from the shipping address; `None` when no shipping address exists
/// or when none of its fields is populated (an all-null object is never sent).
pub(super) fn get_novalnet_shipping(
    resource_common_data: &PaymentFlowData,
) -> Option<NovalnetPaymentsRequestShipping> {
    resource_common_data
        .get_optional_shipping()
        .map(|_| NovalnetPaymentsRequestShipping {
            first_name: resource_common_data.get_optional_shipping_first_name(),
            last_name: resource_common_data.get_optional_shipping_last_name(),
            email: resource_common_data.get_optional_shipping_email(),
            tel: resource_common_data.get_optional_shipping_phone_number(),
            street: resource_common_data.get_optional_shipping_line1(),
            city: resource_common_data.get_optional_shipping_city(),
            zip: resource_common_data.get_optional_shipping_zip(),
            state: resource_common_data.get_optional_shipping_state(),
            country_code: resource_common_data.get_optional_shipping_country(),
        })
        .filter(|shipping| {
            shipping.first_name.is_some()
                || shipping.last_name.is_some()
                || shipping.email.is_some()
                || shipping.tel.is_some()
                || shipping.street.is_some()
                || shipping.city.is_some()
                || shipping.zip.is_some()
                || shipping.state.is_some()
                || shipping.country_code.is_some()
        })
}

/// Novalnet offers automatic (/v2/payment) and a single manual (/v2/authorize) capture only, so
/// multiple partial captures and scheduled captures are refused. `context_suffix` is appended to
/// the error's additional context (e.g. `" for recurring payments"`).
pub(super) fn validate_novalnet_capture_method(
    capture_method: Option<common_enums::CaptureMethod>,
    context_suffix: &str,
) -> Result<(), error_stack::Report<IntegrationError>> {
    match capture_method {
        Some(common_enums::CaptureMethod::ManualMultiple)
        | Some(common_enums::CaptureMethod::Scheduled) => {
            Err(IntegrationError::CaptureMethodNotSupported {
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Use capture_method AUTOMATIC, SEQUENTIAL_AUTOMATIC or MANUAL; Novalnet \
                         supports a single capture of an authorization only"
                            .to_string(),
                    ),
                    doc_url: Some(NOVALNET_API_DOC_URL.to_string()),
                    additional_context: Some(format!(
                        "capture_method {capture_method:?} is not supported by Novalnet{context_suffix}"
                    )),
                },
            }
            .into())
        }
        Some(common_enums::CaptureMethod::Automatic)
        | Some(common_enums::CaptureMethod::Manual)
        | Some(common_enums::CaptureMethod::SequentialAutomatic)
        | None => Ok(()),
    }
}

/// Novalnet documents no transaction.payment_data field for a decrypted Google Pay
/// DPAN/cryptogram, so decrypted data is refused before any call; returns the encrypted token.
pub(super) fn get_novalnet_gpay_encrypted_token(
    tokenization_data: &GpayTokenizationData,
    flow: &str,
) -> Result<String, error_stack::Report<IntegrationError>> {
    match tokenization_data {
        GpayTokenizationData::Decrypted(_) => Err(IntegrationError::NotSupported {
            message: "Decrypted Google Pay payment data".to_string(),
            connector: "novalnet",
            context: IntegrationErrorContext {
                suggested_action: Some(
                    "Send the encrypted Google Pay token (PSP decryption); \
                     Novalnet does not accept decrypted Google Pay data"
                        .to_string(),
                ),
                doc_url: Some(NOVALNET_API_DOC_URL.to_string()),
                additional_context: Some(format!(
                    "{flow}: Google Pay tokenization_data is Decrypted"
                )),
            },
        }
        .into()),
        GpayTokenizationData::Encrypted(encrypted) => Ok(encrypted.token.clone()),
    }
}

/// Novalnet documents no transaction.payment_data field for a decrypted Apple Pay
/// DPAN/cryptogram, so decrypted data is refused before any call.
pub(super) fn reject_novalnet_decrypted_apple_pay(
    payment_data: &ApplePayPaymentData,
    flow: &str,
) -> Result<(), error_stack::Report<IntegrationError>> {
    match payment_data {
        ApplePayPaymentData::Decrypted(_) => Err(IntegrationError::NotSupported {
            message: "Decrypted Apple Pay payment data".to_string(),
            connector: "novalnet",
            context: IntegrationErrorContext {
                suggested_action: Some(
                    "Send the encrypted Apple Pay payment data (PSP decryption); \
                     Novalnet does not accept decrypted Apple Pay data"
                        .to_string(),
                ),
                doc_url: Some(NOVALNET_API_DOC_URL.to_string()),
                additional_context: Some(format!("{flow}: Apple Pay payment_data is Decrypted")),
            },
        }
        .into()),
        ApplePayPaymentData::Encrypted(_) => Ok(()),
    }
}
#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub struct NovalnetCard<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    pub(super) card_number: RawCardNumber<T>,
    pub(super) card_expiry_month: Secret<String>,
    pub(super) card_expiry_year: Secret<String>,
    pub(super) card_cvc: Secret<String>,
    pub(super) card_holder: Secret<String>,
}

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub struct NovalnetRawCardDetails {
    pub(super) card_number: CardNumber,
    pub(super) card_expiry_month: Secret<String>,
    pub(super) card_expiry_year: Secret<String>,
    pub(super) scheme_tid: Secret<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct NovalnetMandate {
    pub(super) token: Secret<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct NovalnetSepaDebit {
    pub(super) account_holder: Secret<String>,
    pub(super) iban: Secret<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct NovalnetAchDebit {
    pub(super) account_holder: Secret<String>,
    pub(super) account_number: Secret<String>,
    pub(super) routing_number: Secret<String>,
}

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub struct NovalnetGooglePay {
    pub(super) wallet_data: Secret<String>,
}

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub struct NovalnetApplePay {
    pub(super) wallet_data: Secret<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(untagged)]
pub enum NovalNetPaymentData<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    Card(NovalnetCard<T>),
    RawCardForNTI(NovalnetRawCardDetails),
    GooglePay(NovalnetGooglePay),
    ApplePay(NovalnetApplePay),
    MandatePayment(NovalnetMandate),
    Sepa(NovalnetSepaDebit),
    Ach(NovalnetAchDebit),
}

#[derive(Default, Debug, Serialize, Clone)]
pub struct NovalnetCustom {
    pub(super) lang: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(untagged)]
pub enum NovalNetAmount {
    StringMinor(StringMinorUnit),
    Int(i64),
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct NovalnetPaymentsRequestTransaction<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    pub(super) test_mode: i8,
    pub(super) payment_type: NovalNetPaymentTypes,
    pub(super) amount: NovalNetAmount,
    pub(super) currency: common_enums::Currency,
    pub(super) order_no: String,
    pub(super) payment_data: Option<NovalNetPaymentData<T>>,
    pub(super) hook_url: Option<String>,
    pub(super) return_url: Option<String>,
    pub(super) error_return_url: Option<String>,
    pub(super) enforce_3d: Option<i8>, //NOTE: Needed for CREDITCARD, GOOGLEPAY
    pub(super) create_token: Option<i8>,
}

#[derive(Debug, Serialize, Clone)]
pub struct NovalnetPaymentsRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    pub(super) merchant: NovalnetPaymentsRequestMerchant,
    pub(super) customer: NovalnetPaymentsRequestCustomer,
    pub(super) transaction: NovalnetPaymentsRequestTransaction<T>,
    pub(super) custom: NovalnetCustom,
}

impl TryFrom<&common_enums::PaymentMethodType> for NovalNetPaymentTypes {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(item: &common_enums::PaymentMethodType) -> Result<Self, Self::Error> {
        match item {
            common_enums::PaymentMethodType::ApplePay => Ok(Self::APPLEPAY),
            common_enums::PaymentMethodType::Card => Ok(Self::CREDITCARD),
            common_enums::PaymentMethodType::GooglePay => Ok(Self::GOOGLEPAY),
            common_enums::PaymentMethodType::Paypal => Ok(Self::PAYPAL),
            common_enums::PaymentMethodType::Sepa => Ok(Self::DirectDebitSepa),
            common_enums::PaymentMethodType::Ach => Ok(Self::DirectDebitAch),
            _ => Err(error_stack::report!(IntegrationError::NotSupported {
                message: utils::get_unimplemented_payment_method_error_message("Novalnet"),
                connector: "Novalnet",
                context: Default::default(),
            }))?,
        }
    }
}

// Auth Struct
pub struct NovalnetAuthType {
    pub(in crate::connectors::novalnet) product_activation_key: Secret<String>,
    pub(in crate::connectors::novalnet) payment_access_key: Secret<String>,
    pub(in crate::connectors::novalnet) tariff_id: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for NovalnetAuthType {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Novalnet {
                product_activation_key,
                payment_access_key,
                tariff_id,
                ..
            } => Ok(Self {
                product_activation_key: product_activation_key.to_owned(),
                payment_access_key: payment_access_key.to_owned(),
                tariff_id: tariff_id.to_owned(),
            }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            }
            .into()),
        }
    }
}

// PaymentsResponse
#[derive(Debug, Display, Copy, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NovalnetTransactionStatus {
    Success,
    Failure,
    Confirmed,
    OnHold,
    Pending,
    Deactivated,
    Progress,
    Error,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Copy, Display, Clone, Serialize, Deserialize, PartialEq)]
#[strum(serialize_all = "UPPERCASE")]
#[serde(rename_all = "UPPERCASE")]
pub enum NovalnetAPIStatus {
    Success,
    Failure,
    #[serde(other)]
    Unknown,
}

/// Maps a Novalnet `transaction.status` to the payment attempt status.
/// An undocumented status retains `current` (non-terminal), as Hyperswitch does.
pub fn get_novalnet_attempt_status(
    status: NovalnetTransactionStatus,
    current: common_enums::AttemptStatus,
) -> common_enums::AttemptStatus {
    match status {
        // spec: ## Status Mappings (CONFIRMED / SUCCESS -> Charged)
        NovalnetTransactionStatus::Confirmed | NovalnetTransactionStatus::Success => {
            common_enums::AttemptStatus::Charged
        }
        // spec: ## Status Mappings (ON_HOLD -> Authorized)
        NovalnetTransactionStatus::OnHold => common_enums::AttemptStatus::Authorized,
        // spec: ## Status Mappings (PENDING -> Pending)
        NovalnetTransactionStatus::Pending => common_enums::AttemptStatus::Pending,
        // spec: ## Status Mappings (PROGRESS -> AuthenticationPending)
        NovalnetTransactionStatus::Progress => common_enums::AttemptStatus::AuthenticationPending,
        // spec: ## Status Mappings (DEACTIVATED -> Voided)
        NovalnetTransactionStatus::Deactivated => common_enums::AttemptStatus::Voided,
        // spec: ## Status Mappings (FAILURE / ERROR -> Failure)
        NovalnetTransactionStatus::Failure | NovalnetTransactionStatus::Error => {
            common_enums::AttemptStatus::Failure
        }
        // spec: ## Status Mappings ((unknown) -> previous status retained)
        NovalnetTransactionStatus::Unknown => current,
    }
}

/// Maps a Novalnet `transaction.status` to the refund status.
/// An undocumented status retains `current` (non-terminal), as Hyperswitch does.
pub fn get_novalnet_refund_status(
    status: NovalnetTransactionStatus,
    current: common_enums::RefundStatus,
) -> common_enums::RefundStatus {
    match status {
        // spec: ## Status Mappings (CONFIRMED / SUCCESS -> Success)
        NovalnetTransactionStatus::Confirmed | NovalnetTransactionStatus::Success => {
            common_enums::RefundStatus::Success
        }
        // spec: ## Status Mappings (PENDING -> Pending)
        NovalnetTransactionStatus::Pending => common_enums::RefundStatus::Pending,
        // spec: ## Status Mappings (ON_HOLD / PROGRESS / DEACTIVATED / FAILURE / ERROR -> Failure)
        NovalnetTransactionStatus::OnHold
        | NovalnetTransactionStatus::Progress
        | NovalnetTransactionStatus::Deactivated
        | NovalnetTransactionStatus::Failure
        | NovalnetTransactionStatus::Error => common_enums::RefundStatus::Failure,
        // spec: ## Status Mappings ((unknown) -> previous status retained)
        NovalnetTransactionStatus::Unknown => current,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResultData {
    pub redirect_url: Option<Secret<url::Url>>,
    pub status: NovalnetAPIStatus,
    pub status_code: Option<u64>,
    pub status_text: String,
    pub additional_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NovalnetPaymentsResponseTransactionData {
    pub amount: Option<MinorUnit>,
    pub currency: Option<common_enums::Currency>,
    pub date: Option<String>,
    pub order_no: Option<String>,
    pub payment_data: Option<NovalnetResponsePaymentData>,
    pub payment_type: Option<String>,
    pub status_code: Option<u64>,
    pub txn_secret: Option<Secret<String>>,
    pub tid: Option<i64>,
    pub test_mode: Option<i8>,
    pub status: Option<NovalnetTransactionStatus>,
    pub authorization: Option<NovalnetAuthorizationResponse>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NovalnetPaymentsResponse {
    result: ResultData,
    transaction: Option<NovalnetPaymentsResponseTransactionData>,
}

pub fn get_error_response(
    result: ResultData,
    status_code: u16,
    transaction_id: Option<String>,
    attempt_status: Option<FlowStatus>,
) -> ErrorResponse {
    let error_code = result.status;
    let error_reason = result.status_text.clone();
    // Novalnet's only issuer signal is `result.additional_message`, e.g. "33 Expired Card":
    // the leading token is the issuer decline code only when it is purely numeric.
    let network_decline_code = result.additional_message.as_deref().and_then(|message| {
        message
            .split_whitespace()
            .next()
            .filter(|token| token.chars().all(|c| c.is_ascii_digit()))
            .map(str::to_string)
    });

    ErrorResponse {
        code: error_code.to_string(),
        message: error_reason.clone(),
        reason: Some(error_reason),
        status_code,
        attempt_status,
        connector_transaction_id: transaction_id,
        network_advice_code: None,
        network_decline_code,
        network_error_message: result.additional_message,
        typed_connector_response: None,
        raw_connector_response: None,
        raw_connector_request: None,
        typed_connector_request: None,
    }
}

/// Error response for a SUCCESS envelope whose transaction failed (an in-band decline). The code
/// comes from the transaction (`transaction.status_code`, else its wire status), never from the
/// envelope's `result.status`, which would read "SUCCESS".
pub(super) fn get_transaction_decline_error_response(
    result: ResultData,
    transaction_status_code: Option<u64>,
    transaction_status: NovalnetTransactionStatus,
    status_code: u16,
    transaction_id: Option<String>,
    attempt_status: Option<FlowStatus>,
) -> ErrorResponse {
    let code = transaction_status_code
        .map(|code| code.to_string())
        .unwrap_or_else(|| {
            match transaction_status {
                NovalnetTransactionStatus::Error => "ERROR",
                NovalnetTransactionStatus::Failure
                | NovalnetTransactionStatus::Success
                | NovalnetTransactionStatus::Confirmed
                | NovalnetTransactionStatus::OnHold
                | NovalnetTransactionStatus::Pending
                | NovalnetTransactionStatus::Deactivated
                | NovalnetTransactionStatus::Progress
                | NovalnetTransactionStatus::Unknown => "FAILURE",
            }
            .to_string()
        });
    ErrorResponse {
        code,
        ..get_error_response(result, status_code, transaction_id, attempt_status)
    }
}

impl NovalnetPaymentsResponseTransactionData {
    pub fn get_token(transaction_data: Option<&Self>) -> Option<String> {
        if let Some(data) = transaction_data {
            match &data.payment_data {
                Some(NovalnetResponsePaymentData::Card(card_data)) => {
                    card_data.token.clone().map(|token| token.expose())
                }
                Some(NovalnetResponsePaymentData::Paypal(paypal_data)) => {
                    paypal_data.token.clone().map(|token| token.expose())
                }
                None => None,
            }
        } else {
            None
        }
    }
}

/// Shared response mapping for the `/v2/payment` and `/v2/authorize` bodies returned to
/// Authorize, SetupMandate and RepeatPayment. Returns the attempt status to store and the
/// flow response.
pub(super) fn build_novalnet_payments_response(
    response: NovalnetPaymentsResponse,
    http_code: u16,
    current_status: common_enums::AttemptStatus,
) -> (
    common_enums::AttemptStatus,
    Result<PaymentsResponseData, ErrorResponse>,
) {
    let transaction_id = response
        .transaction
        .as_ref()
        .and_then(|data| data.tid.map(|tid| tid.to_string()));

    match response.result.status {
        NovalnetAPIStatus::Success => {
            let redirection_data: Option<RedirectForm> =
                response
                    .result
                    .redirect_url
                    .clone()
                    .map(|url| RedirectForm::Form {
                        endpoint: url.expose().to_string(),
                        method: Method::Get,
                        form_fields: HashMap::new(),
                    });

            let transaction_status = response
                .transaction
                .as_ref()
                .and_then(|transaction_data| transaction_data.status)
                .unwrap_or(if redirection_data.is_some() {
                    // NOTE: Novalnet does not send the transaction.status for the redirection
                    // flow, so the status is mapped to Progress if the flow has redirection data
                    NovalnetTransactionStatus::Progress
                } else {
                    NovalnetTransactionStatus::Pending
                });

            match transaction_status {
                // A SUCCESS envelope can still carry a failed transaction: that is a decline.
                // Its error code comes from the transaction (status_code, else its wire status),
                // never from the envelope's literal "SUCCESS".
                NovalnetTransactionStatus::Failure | NovalnetTransactionStatus::Error => {
                    let transaction_status_code = response
                        .transaction
                        .as_ref()
                        .and_then(|transaction_data| transaction_data.status_code);
                    (
                        common_enums::AttemptStatus::Failure,
                        Err(get_transaction_decline_error_response(
                            response.result,
                            transaction_status_code,
                            transaction_status,
                            http_code,
                            transaction_id,
                            Some(FlowStatus::Payment(common_enums::AttemptStatus::Failure)),
                        )),
                    )
                }
                NovalnetTransactionStatus::Success
                | NovalnetTransactionStatus::Confirmed
                | NovalnetTransactionStatus::OnHold
                | NovalnetTransactionStatus::Pending
                | NovalnetTransactionStatus::Deactivated
                | NovalnetTransactionStatus::Progress
                | NovalnetTransactionStatus::Unknown => {
                    let mandate_reference_id = NovalnetPaymentsResponseTransactionData::get_token(
                        response.transaction.as_ref(),
                    );
                    let network_txn_id = response.transaction.and_then(|data| {
                        data.payment_data
                            .and_then(|payment_data| match payment_data {
                                NovalnetResponsePaymentData::Card(card) => {
                                    card.scheme_tid.map(|tid| tid.expose())
                                }
                                NovalnetResponsePaymentData::Paypal(_) => None,
                            })
                    });
                    (
                        get_novalnet_attempt_status(transaction_status, current_status),
                        Ok(PaymentsResponseData::TransactionResponse {
                            resource_id: transaction_id
                                .clone()
                                .map(ResponseId::ConnectorTransactionId)
                                .unwrap_or(ResponseId::NoResponseId),
                            redirection_data: redirection_data.map(Box::new),
                            mandate_reference: mandate_reference_id
                                .map(|id| MandateReference {
                                    connector_mandate_id: Some(id.into()),
                                    payment_method_id: None,
                                    connector_mandate_request_reference_id: None,
                                    mandate_metadata: None,
                                })
                                .map(Box::new),
                            connector_metadata: None,
                            network_txn_id,
                            network_txn_link_id: None,
                            connector_response_reference_id: transaction_id,
                            incremental_authorization_allowed: None,
                            status_code: http_code,
                            splits: None,
                            payment_account_reference: None,
                        }),
                    )
                }
            }
        }
        NovalnetAPIStatus::Failure => (
            common_enums::AttemptStatus::Failure,
            Err(get_error_response(
                response.result,
                http_code,
                transaction_id,
                Some(FlowStatus::Payment(common_enums::AttemptStatus::Failure)),
            )),
        ),
        // An undocumented API status is not a decline: surface the error, keep the status.
        NovalnetAPIStatus::Unknown => (
            current_status,
            Err(get_error_response(
                response.result,
                http_code,
                transaction_id,
                None,
            )),
        ),
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct NovalnetResponseCustomer {
    pub billing: Option<NovalnetResponseBilling>,
    pub customer_ip: Option<Secret<String>>,
    pub email: Option<pii::Email>,
    pub first_name: Option<Secret<String>>,
    pub gender: Option<Secret<String>>,
    pub last_name: Option<Secret<String>>,
    pub mobile: Option<Secret<String>>,
    pub tel: Option<Secret<String>>,
    pub fax: Option<Secret<String>>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct NovalnetResponseBilling {
    pub city: Option<Secret<String>>,
    pub country_code: Option<Secret<String>>,
    pub house_no: Option<Secret<String>>,
    pub street: Option<Secret<String>>,
    pub zip: Option<Secret<String>>,
    pub state: Option<Secret<String>>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct NovalnetResponseMerchant {
    pub project: Option<Secret<i64>>,
    pub project_name: Option<Secret<String>>,
    pub project_url: Option<url::Url>,
    pub vendor: Option<Secret<i64>>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct NovalnetAuthorizationResponse {
    expiry_date: Option<String>,
    auto_action: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct NovalnetSyncResponseTransactionData {
    pub amount: Option<MinorUnit>,
    pub currency: Option<common_enums::Currency>,
    pub date: Option<String>,
    pub order_no: Option<String>,
    pub payment_data: Option<NovalnetResponsePaymentData>,
    pub payment_type: Option<String>,
    pub status: NovalnetTransactionStatus,
    pub status_code: Option<u64>,
    pub test_mode: Option<u8>,
    pub tid: Option<i64>,
    pub txn_secret: Option<Secret<String>>,
    pub authorization: Option<NovalnetAuthorizationResponse>,
    pub reason: Option<String>,
    pub reason_code: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(untagged)]
pub enum NovalnetResponsePaymentData {
    Card(NovalnetResponseCard),
    Paypal(NovalnetResponsePaypal),
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct NovalnetResponseCard {
    pub card_brand: Option<Secret<String>>,
    // Wallet (apple_pay / google_pay) responses carry no full card number, so these required
    // fields made the untagged `Card` variant fail to deserialize and silently fall through to
    // `Paypal`, whose arm drops `scheme_tid` — losing `network_txn_id` on every wallet payment.
    // Mirrors hyperswitch's novalnet deserialization resilience (#13214).
    pub card_expiry_month: Option<Secret<u8>>,
    pub card_expiry_year: Option<Secret<u16>>,
    pub card_holder: Option<Secret<String>>,
    pub card_number: Option<Secret<String>>,
    pub cc_3d: Option<Secret<u8>>,
    pub last_four: Option<Secret<String>>,
    pub token: Option<Secret<String>>,
    pub scheme_tid: Option<Secret<String>>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct NovalnetResponsePaypal {
    pub paypal_account: Option<pii::Email>,
    pub paypal_transaction_id: Option<Secret<String>>,
    pub token: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NovalnetRefundsTransactionData {
    pub amount: Option<MinorUnit>,
    pub date: Option<String>,
    pub currency: Option<common_enums::Currency>,
    pub order_no: Option<String>,
    pub payment_type: String,
    // Absent on a FAILURE body: keeping it optional lets a declined refund reach the error path.
    pub refund: Option<RefundData>,
    pub refunded_amount: Option<u64>,
    pub status: NovalnetTransactionStatus,
    pub status_code: u64,
    pub test_mode: u8,
    pub tid: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RefundData {
    amount: Option<u64>,
    currency: Option<common_enums::Currency>,
    payment_type: Option<String>,
    pub(super) tid: Option<i64>,
}

impl NovalnetSyncResponseTransactionData {
    pub fn get_token(transaction_data: Option<&Self>) -> Option<String> {
        if let Some(data) = transaction_data {
            match &data.payment_data {
                Some(NovalnetResponsePaymentData::Card(card_data)) => {
                    card_data.token.clone().map(|token| token.expose())
                }
                Some(NovalnetResponsePaymentData::Paypal(paypal_data)) => {
                    paypal_data.token.clone().map(|token| token.expose())
                }
                None => None,
            }
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NovalnetCaptureTransactionData {
    pub amount: Option<MinorUnit>,
    // spec: ## Complete Endpoint Inventory — `transaction.capture` is returned for card and
    // PayPal only, so a capture of any other payment type omits it.
    pub capture: Option<CaptureData>,
    pub currency: Option<common_enums::Currency>,
    pub order_no: Option<String>,
    pub payment_type: Option<String>,
    // spec/HS: `status` is returned for CreditCard/ApplePay/GooglePay/PayPal captures only.
    pub status: Option<NovalnetTransactionStatus>,
    pub status_code: Option<u64>,
    pub test_mode: Option<u8>,
    // HS: documented as mandatory but absent from the SEPA capture response.
    pub tid: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaptureData {
    amount: Option<u64>,
    payment_type: Option<String>,
    status: Option<String>,
    status_code: Option<u64>,
    tid: Option<i64>,
}

#[derive(Default, Debug, Serialize)]
pub struct NovalnetSyncTransaction {
    pub(super) tid: String,
}

#[derive(Default, Debug, Serialize)]
pub struct NovalnetSyncRequest {
    pub transaction: NovalnetSyncTransaction,
    pub custom: NovalnetCustom,
}

#[derive(Display, Debug, Serialize, Deserialize)]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WebhookEventType {
    Payment,
    TransactionCapture,
    TransactionCancel,
    TransactionRefund,
    Chargeback,
    // spec: ## Webhook Events (RETURN_DEBIT: SEPA return debit, handled with chargebacks)
    ReturnDebit,
    // spec: ## Webhook Events (REVERSAL: chargeback-like)
    Reversal,
    Credit,
    // spec: ## Webhook Events (TRANSACTION_UPDATE, INSTALMENT, PAYMENT_REMINDER_*, ... ->
    // not supported). Catch-all so an undocumented `event.type` still decodes; it is never
    // part of a valid checksum preimage, so verification of such a body fails closed.
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct NovalnetWebhookEvent {
    pub checksum: String,
    pub tid: i64,
    pub parent_tid: Option<i64>,
    #[serde(rename = "type")]
    pub event_type: WebhookEventType,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(untagged)]
pub enum NovalnetWebhookTransactionData {
    SyncTransactionData(NovalnetSyncResponseTransactionData),
    CaptureTransactionData(NovalnetCaptureTransactionData),
    CancelTransactionData(NovalnetPaymentsResponseTransactionData),
    RefundsTransactionData(NovalnetRefundsTransactionData),
}
impl NovalnetWebhookTransactionData {
    /// The unsigned `transaction.status`, whichever variant the body decoded as. It is outside
    /// the checksum preimage, so it may only lower an outcome, never raise one.
    pub fn transaction_status(&self) -> Option<NovalnetTransactionStatus> {
        match self {
            Self::SyncTransactionData(data) => Some(data.status),
            Self::CaptureTransactionData(data) => data.status,
            Self::CancelTransactionData(data) => data.status,
            Self::RefundsTransactionData(_) => None,
        }
    }
}

#[derive(Serialize, Deserialize, Debug)]
pub struct NovalnetWebhookNotificationResponse {
    pub event: NovalnetWebhookEvent,
    pub result: ResultData,
    pub transaction: NovalnetWebhookTransactionData,
}
