use std::{collections::HashMap, ops::RangeInclusive};

use base64::Engine;
use common_enums::{AttemptStatus, CaptureMethod, Currency};
use common_utils::{
    consts::{BASE64_ENGINE, NO_ERROR_CODE, NO_ERROR_MESSAGE},
    pii::Email,
    request::Method,
    types::{MinorUnit, Money},
};
use domain_types::{
    connector_flow::{Authorize, CreateOrder, PSync},
    connector_types::{
        PaymentCreateOrderData, PaymentCreateOrderResponse, PaymentFlowData, PaymentsAuthorizeData,
        PaymentsResponseData, PaymentsSyncData, ResponseId,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::{NetworkTokenData, PaymentMethodData, PaymentMethodDataTypes},
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_request_types::{
        AuthoriseIntegrityObject, CreateOrderIntegrityObject, PaymentSynIntegrityObject,
    },
    router_response_types::RedirectForm,
    utils::{construct_not_supported_error_report, get_unimplemented_payment_method_error_message},
};
use error_stack::{Report, ResultExt};
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Deserializer, Serialize};
use strum::IntoEnumIterator;

use super::{IpayAmountConvertor, IpayRouterData};
use crate::{types::ResponseRouterData, utils};

/// iPay REST endpoint paths, appended to the host-only base URL.
pub mod endpoints {
    pub const REGISTER_ORDER: &str = "/payment/rest/register.do";
    pub const PROCESS_FORM: &str = "/payment/rest/processform.do";
    pub const ORDER_STATUS_EXTENDED: &str = "/payment/rest/getOrderStatusExtended.do";
}

/// `errorCode` value meaning the API call itself succeeded (all endpoints).
pub const IPAY_SUCCESS_ERROR_CODE: &str = "0";

const BASIC_AUTH_SCHEME: &str = "Basic";

/// Connector name used in integration error reports.
pub const IPAY_CONNECTOR_NAME: &str = "Ipay";

/// `orderNumber` is String(32) and must not contain these characters (PDF pp.4, 6).
pub const ORDER_NUMBER_MAX_LENGTH: usize = 32;
const ORDER_NUMBER_FORBIDDEN_CHARS: [char; 4] = ['%', '+', '\r', '\n'];
/// The caller-facing field that becomes `orderNumber`.
const ORDER_NUMBER_SOURCE_FIELD: &str = "merchant_transaction_id";

/// `description` allows printable ASCII 32–125 only (this excludes `~`), max 512.
const DESCRIPTION_ALLOWED_BYTES: RangeInclusive<u8> = 32..=125;
const DESCRIPTION_MAX_LENGTH: usize = 512;
const RETURN_URL_FIELD: &str = "return_url";

#[derive(Debug, Clone)]
pub struct IpayAuthType {
    pub username: Secret<String>,
    pub password: Secret<String>,
}

impl IpayAuthType {
    pub fn basic_auth_header_value(&self) -> String {
        let credentials = format!("{}:{}", self.username.peek(), self.password.peek());
        format!("{BASIC_AUTH_SCHEME} {}", BASE64_ENGINE.encode(credentials))
    }
}

impl TryFrom<&ConnectorSpecificConfig> for IpayAuthType {
    type Error = Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Ipay {
                username, password, ..
            } => Ok(Self {
                username: username.to_owned(),
                password: password.to_owned(),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: IntegrationErrorContext::default()
                }
            )),
        }
    }
}

/// Deserializes a JSON string or number into `Option<String>`.
/// iPay sends `errorCode` as a number on some endpoints and a string on others.
pub fn deserialize_string_or_number<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum StringOrNumber {
        Text(String),
        Number(serde_json::Number),
    }

    Ok(
        Option::<StringOrNumber>::deserialize(deserializer)?.map(|value| match value {
            StringOrNumber::Text(text) => text,
            StringOrNumber::Number(number) => number.to_string(),
        }),
    )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpayApiStatus {
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    #[serde(rename = "error")]
    pub error_text: Option<String>,
}

impl IpayApiStatus {
    /// True when `errorCode` is absent or the documented success code.
    pub fn is_api_success(&self) -> bool {
        self.error_code
            .as_deref()
            .is_none_or(|code| code == IPAY_SUCCESS_ERROR_CODE)
    }

    fn description(&self) -> Option<String> {
        self.error_message
            .clone()
            .or_else(|| self.error_text.clone())
    }

    pub fn to_error_response(&self, status_code: u16) -> ErrorResponse {
        let reason = self.description();
        ErrorResponse {
            status_code,
            code: self
                .error_code
                .clone()
                .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
            message: reason
                .clone()
                .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
            reason,
            ..Default::default()
        }
    }
}

/// Error for a body that is not iPay JSON (e.g. an HTML page from the edge).
pub fn unparseable_error_response(status_code: u16, raw_body: String) -> ErrorResponse {
    ErrorResponse {
        status_code,
        code: status_code.to_string(),
        message: NO_ERROR_MESSAGE.to_string(),
        reason: Some(raw_body),
        ..Default::default()
    }
}

fn ipay_error_context(suggested_action: &str, additional_context: &str) -> IntegrationErrorContext {
    IntegrationErrorContext {
        suggested_action: Some(suggested_action.to_string()),
        doc_url: None,
        additional_context: Some(additional_context.to_string()),
    }
}

/// A merchant reference that iPay accepts as `orderNumber`; never truncated.
#[derive(Debug, Clone, Serialize)]
#[serde(transparent)]
pub struct IpayOrderNumber(String);

impl TryFrom<&str> for IpayOrderNumber {
    type Error = Report<IntegrationError>;

    fn try_from(reference: &str) -> Result<Self, Self::Error> {
        if reference.is_empty() {
            return Err(utils::missing_field_err(ORDER_NUMBER_SOURCE_FIELD)());
        }
        if reference.len() > ORDER_NUMBER_MAX_LENGTH {
            return Err(IntegrationError::MaxFieldLengthViolated {
                connector: IPAY_CONNECTOR_NAME.to_string(),
                field_name: ORDER_NUMBER_SOURCE_FIELD.to_string(),
                max_length: ORDER_NUMBER_MAX_LENGTH,
                received_length: reference.len(),
                context: ipay_error_context(
                    "Send a merchant_transaction_id of at most 32 characters",
                    "iPay orderNumber is limited to 32 characters",
                ),
            }
            .into());
        }
        if reference.contains(ORDER_NUMBER_FORBIDDEN_CHARS) {
            return Err(IntegrationError::InvalidDataFormat {
                field_name: ORDER_NUMBER_SOURCE_FIELD,
                context: ipay_error_context(
                    "Remove '%', '+', CR and LF from merchant_transaction_id",
                    "iPay orderNumber must not contain '%', '+', CR or LF",
                ),
            }
            .into());
        }
        Ok(Self(reference.to_string()))
    }
}

/// Rejects `Currency::Unspecified`; iPay itself decides on every other currency.
pub fn ipay_currency(currency: Currency) -> Result<Currency, Report<IntegrationError>> {
    match currency {
        Currency::Unspecified => Err(IntegrationError::CurrencyNotSupported {
            message: currency.to_string(),
            connector: IPAY_CONNECTOR_NAME,
            context: ipay_error_context(
                "Send an ISO 4217 currency",
                "iPay needs a numeric ISO 4217 currency code",
            ),
        }
        .into()),
        supported => Ok(supported),
    }
}

/// Keeps only the characters iPay allows and caps the length; `None` when nothing is left.
fn sanitize_description(description: &str) -> Option<String> {
    let sanitized: String = description
        .chars()
        .filter(|character| {
            u8::try_from(*character).is_ok_and(|byte| DESCRIPTION_ALLOWED_BYTES.contains(&byte))
        })
        .take(DESCRIPTION_MAX_LENGTH)
        .collect();
    (!sanitized.is_empty()).then_some(sanitized)
}

// =============================================================================
// CREATE ORDER — `POST /payment/rest/register.do`
// =============================================================================

type CreateOrderRouterData =
    RouterDataV2<CreateOrder, PaymentFlowData, PaymentCreateOrderData, PaymentCreateOrderResponse>;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IpayCreateOrderRequest {
    pub order_number: IpayOrderNumber,
    pub amount: MinorUnit,
    #[serde(serialize_with = "utils::serialize_currency_as_iso4217_numeric")]
    pub currency: Currency,
    pub return_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<Email>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<IpayRouterData<CreateOrderRouterData, T>> for IpayCreateOrderRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(item: IpayRouterData<CreateOrderRouterData, T>) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let common = &router_data.resource_common_data;

        Ok(Self {
            order_number: IpayOrderNumber::try_from(
                common.connector_request_reference_id.as_str(),
            )?,
            amount: IpayAmountConvertor::convert(&router_data.request.money)?,
            currency: ipay_currency(router_data.request.currency)?,
            return_url: common
                .get_return_url()
                .ok_or_else(utils::missing_field_err(RETURN_URL_FIELD))?,
            description: common.description.as_deref().and_then(sanitize_description),
            email: common.get_optional_billing_email(),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpayCreateOrderResponse {
    pub order_id: Option<String>,
    #[serde(flatten)]
    pub api_status: IpayApiStatus,
}

impl IpayCreateOrderResponse {
    /// The mdOrder, only when iPay reports the registration as successful.
    fn registered_order_id(&self) -> Option<&str> {
        self.order_id
            .as_deref()
            .filter(|_| self.api_status.is_api_success())
    }
}

impl TryFrom<ResponseRouterData<IpayCreateOrderResponse, Self>> for CreateOrderRouterData {
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<IpayCreateOrderResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;

        let Some(order_id) = response.registered_order_id() else {
            return Ok(Self {
                response: Err(response.api_status.to_error_response(http_code)),
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::Failure,
                    ..router_data.resource_common_data
                },
                ..router_data
            });
        };

        // register.do echoes no amount or currency (spec §3), so integrity mirrors the request.
        let integrity_object = CreateOrderIntegrityObject {
            amount: router_data.request.money.amount(),
            currency: router_data.request.currency,
        };

        Ok(Self {
            response: Ok(PaymentCreateOrderResponse {
                connector_order_id: order_id.to_string(),
                session_data: None,
            }),
            resource_common_data: PaymentFlowData {
                status: AttemptStatus::Pending,
                connector_order_id: Some(order_id.to_string()),
                ..router_data.resource_common_data
            },
            request: PaymentCreateOrderData {
                integrity_object: Some(integrity_object),
                ..router_data.request
            },
            ..router_data
        })
    }
}

// =============================================================================
// AUTHORIZE — `POST /payment/rest/processform.do`
// =============================================================================

type AuthorizeRouterData<T> =
    RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>;

/// `TEXT` (cardholder name) is String(2–45) on processform (PDF p.13).
const CARDHOLDER_NAME_MAX_LENGTH: usize = 45;
/// `language` is an ISO 639-1 code, taken from the start of the locale.
const LANGUAGE_CODE_LENGTH: usize = 2;
const CONNECTOR_ORDER_ID_FIELD: &str = "connector_order_id";
const TOKEN_CRYPTOGRAM_FIELD: &str = "token_cryptogram";
const TOKEN_EXPIRY_MONTH_FIELD: &str = "payment_method_data.network_token.token_exp_month";
const CARDHOLDER_NAME_FIELD: &str = "payment_method_data.network_token.card_holder_name";

/// processform `errorCode` for an invalid cardholder name, rejected before authorization.
const INVALID_CARDHOLDER_NAME_ERROR_CODE: &str = "1";
/// processform `actionCode` for an approved authorization.
const APPROVED_ACTION_CODE: i64 = 0;
/// Form field the ACS expects the 3DS challenge request under.
pub const THREE_DS_CHALLENGE_REQUEST_FIELD: &str = "creq";

/// Payment channel sent as `paymentWay`; network tokens use `CARD_BINDING` (PDF p.13).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum IpayPaymentWay {
    Card,
    CardBinding,
    ApplePay,
    GooglePay,
    BtPay,
}

/// SCA exemption requested in `jsonParams`; `PSK` means already authenticated by passkey.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum IpayScaExemption {
    Psk,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IpayJsonParams {
    pub tavv_data: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requested_sca_exemption_ind: Option<IpayScaExemption>,
}

impl IpayJsonParams {
    fn for_network_token(
        network_token: &NetworkTokenData,
    ) -> Result<Self, Report<IntegrationError>> {
        Ok(Self {
            tavv_data: network_token
                .get_cryptogram()
                .ok_or_else(utils::missing_field_err(TOKEN_CRYPTOGRAM_FIELD))?,
            requested_sca_exemption_ind: Some(IpayScaExemption::Psk),
        })
    }

    /// iPay takes `jsonParams` as a JSON string inside the form body.
    fn to_form_value(&self) -> Result<Secret<String>, Report<IntegrationError>> {
        serde_json::to_string(self).map(Secret::new).change_context(
            IntegrationError::RequestEncodingFailed {
                context: ipay_error_context(
                    "Check the network token cryptogram",
                    "Failed to serialize iPay jsonParams",
                ),
            },
        )
    }
}

#[derive(Debug, Serialize)]
pub struct IpayAuthorizeRequest {
    #[serde(rename = "MDORDER")]
    pub md_order: String,
    #[serde(rename = "$PAN")]
    pub pan: cards::NetworkToken,
    #[serde(rename = "YYYY")]
    pub expiry_year: Secret<String>,
    #[serde(rename = "MM")]
    pub expiry_month: Secret<String>,
    #[serde(rename = "TEXT")]
    pub cardholder_name: Secret<String>,
    #[serde(rename = "paymentWay")]
    pub payment_way: IpayPaymentWay,
    #[serde(rename = "jsonParams")]
    pub json_params: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<Email>,
}

/// iPay settles in one step, so only automatic capture is accepted.
fn validate_capture_method(
    capture_method: Option<CaptureMethod>,
) -> Result<(), Report<IntegrationError>> {
    match capture_method {
        None | Some(CaptureMethod::Automatic) => Ok(()),
        Some(unsupported) => Err(construct_not_supported_error_report(
            unsupported,
            IPAY_CONNECTOR_NAME,
        )),
    }
}

fn network_token_data<T: PaymentMethodDataTypes>(
    payment_method_data: &PaymentMethodData<T>,
) -> Result<&NetworkTokenData, Report<IntegrationError>> {
    match payment_method_data {
        PaymentMethodData::NetworkToken(network_token) => Ok(network_token),
        PaymentMethodData::Card(_)
        | PaymentMethodData::CardWithNoCvc(_)
        | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
        | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
        | PaymentMethodData::CardRedirect(_)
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
        | PaymentMethodData::PaymentMethodToken(_)
        | PaymentMethodData::OpenBanking(_)
        | PaymentMethodData::MobilePayment(_) => Err(IntegrationError::NotSupported {
            message: get_unimplemented_payment_method_error_message(IPAY_CONNECTOR_NAME),
            connector: IPAY_CONNECTOR_NAME,
            context: ipay_error_context(
                "Pay with a network token",
                "iPay supports only network token payments",
            ),
        }
        .into()),
    }
}

fn two_digit_expiry_month(
    month: &Secret<String>,
) -> Result<Secret<String>, Report<IntegrationError>> {
    let month = utils::parse_expiry_month(month.peek(), TOKEN_EXPIRY_MONTH_FIELD)?;
    Ok(Secret::new(format!("{month:02}")))
}

/// Name on the network token, falling back to the billing name; capped at 45 chars.
fn cardholder_name(
    network_token: &NetworkTokenData,
    common: &PaymentFlowData,
) -> Result<Secret<String>, Report<IntegrationError>> {
    network_token
        .card_holder_name
        .clone()
        .filter(|name| !name.peek().trim().is_empty())
        .or_else(|| common.get_optional_billing_full_name())
        .map(|name| utils::truncate_secret_string(&name, CARDHOLDER_NAME_MAX_LENGTH))
        .ok_or_else(utils::missing_field_err(CARDHOLDER_NAME_FIELD))
}

/// The ISO 639-1 prefix of a locale such as `ro-RO`; `None` when the locale is empty.
fn language_code(locale: &str) -> Option<String> {
    let language: String = locale.chars().take(LANGUAGE_CODE_LENGTH).collect();
    (!language.is_empty()).then_some(language)
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<IpayRouterData<AuthorizeRouterData<T>, T>> for IpayAuthorizeRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(item: IpayRouterData<AuthorizeRouterData<T>, T>) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        let common = &router_data.resource_common_data;

        validate_capture_method(request.capture_method)?;
        ipay_currency(request.currency)?;
        let network_token = network_token_data(&request.payment_method_data)?;

        Ok(Self {
            md_order: common
                .connector_order_id
                .clone()
                .ok_or_else(utils::missing_field_err(CONNECTOR_ORDER_ID_FIELD))?,
            pan: network_token.get_network_token(),
            expiry_year: network_token.get_expiry_year_4_digit(),
            expiry_month: two_digit_expiry_month(&network_token.token_exp_month)?,
            cardholder_name: cardholder_name(network_token, common)?,
            payment_way: IpayPaymentWay::CardBinding,
            json_params: IpayJsonParams::for_network_token(network_token)?.to_form_value()?,
            language: request.locale.as_deref().and_then(language_code),
            email: common.get_optional_billing_email(),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpayAuthorizeResponse {
    #[serde(flatten)]
    pub api_status: IpayApiStatus,
    pub info: Option<String>,
    pub acs_url: Option<String>,
    pub c_req: Option<Secret<String>>,
    pub action_code: Option<i64>,
    pub action_code_description: Option<String>,
    pub ref_num: Option<String>,
    pub approval_code: Option<String>,
    pub md_order: Option<String>,
}

/// processform result, classified in the order of spec §4's status table.
#[derive(Debug, Clone, Copy)]
enum IpayAuthorizeOutcome<'a> {
    InvalidCardholderName,
    ChallengeRequired {
        acs_url: &'a str,
        challenge_request: &'a Secret<String>,
    },
    Approved,
    Declined {
        action_code: i64,
    },
    /// Ambiguous result (non-zero errorCode or no actionCode); PSync resolves it.
    Unresolved,
}

impl IpayAuthorizeOutcome<'_> {
    fn attempt_status(&self) -> AttemptStatus {
        match self {
            Self::InvalidCardholderName | Self::Declined { .. } => AttemptStatus::Failure,
            Self::ChallengeRequired { .. } => AttemptStatus::AuthenticationPending,
            Self::Approved => AttemptStatus::Charged,
            Self::Unresolved => AttemptStatus::Pending,
        }
    }

    fn redirection_data(&self) -> Option<Box<RedirectForm>> {
        match self {
            Self::ChallengeRequired {
                acs_url,
                challenge_request,
            } => Some(Box::new(three_ds_challenge_form(
                acs_url,
                challenge_request,
            ))),
            Self::InvalidCardholderName
            | Self::Declined { .. }
            | Self::Approved
            | Self::Unresolved => None,
        }
    }
}

impl IpayAuthorizeResponse {
    fn outcome(&self) -> IpayAuthorizeOutcome<'_> {
        // errorCode is mandatory for processform (PDF p.14), so a missing one is unresolved.
        match self.api_status.error_code.as_deref() {
            Some(IPAY_SUCCESS_ERROR_CODE) => self.classify_processed_payment(),
            Some(INVALID_CARDHOLDER_NAME_ERROR_CODE) => IpayAuthorizeOutcome::InvalidCardholderName,
            Some(_) | None => IpayAuthorizeOutcome::Unresolved,
        }
    }

    fn classify_processed_payment(&self) -> IpayAuthorizeOutcome<'_> {
        match (
            self.acs_url.as_deref(),
            self.c_req.as_ref(),
            self.action_code,
        ) {
            (Some(acs_url), Some(challenge_request), _) => {
                IpayAuthorizeOutcome::ChallengeRequired {
                    acs_url,
                    challenge_request,
                }
            }
            (_, _, Some(APPROVED_ACTION_CODE)) => IpayAuthorizeOutcome::Approved,
            (_, _, Some(action_code)) => IpayAuthorizeOutcome::Declined { action_code },
            (_, _, None) => IpayAuthorizeOutcome::Unresolved,
        }
    }
}

/// Terminal decline built from iPay's `actionCode` and its description.
fn decline_error_response(
    action_code: Option<i64>,
    action_code_description: Option<String>,
    status_code: u16,
    connector_transaction_id: Option<String>,
) -> ErrorResponse {
    ErrorResponse {
        code: action_code
            .map(|code| code.to_string())
            .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
        message: action_code_description
            .clone()
            .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
        reason: action_code_description,
        status_code,
        attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
        connector_transaction_id,
        ..Default::default()
    }
}

/// Authorization references iPay returns, kept in connector metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpayConnectorMetadata {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ref_num: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval_code: Option<String>,
}

impl IpayConnectorMetadata {
    /// `None` when iPay returned neither reference.
    pub fn into_value(
        self,
        status_code: u16,
    ) -> Result<Option<serde_json::Value>, Report<ConnectorError>> {
        if self.ref_num.is_none() && self.approval_code.is_none() {
            return Ok(None);
        }
        serde_json::to_value(self)
            .map(Some)
            .change_context(ConnectorError::response_handling_failed(status_code))
    }
}

fn three_ds_challenge_form(acs_url: &str, challenge_request: &Secret<String>) -> RedirectForm {
    RedirectForm::Form {
        endpoint: acs_url.to_string(),
        method: Method::Post,
        form_fields: HashMap::from([(
            THREE_DS_CHALLENGE_REQUEST_FIELD.to_string(),
            challenge_request.clone().expose(),
        )]),
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<IpayAuthorizeResponse, Self>> for AuthorizeRouterData<T>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<IpayAuthorizeResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;

        let outcome = response.outcome();
        let md_order = response
            .md_order
            .clone()
            .or_else(|| router_data.resource_common_data.connector_order_id.clone());

        let payments_response = match outcome {
            IpayAuthorizeOutcome::InvalidCardholderName => Err(ErrorResponse {
                attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                connector_transaction_id: md_order,
                ..response.api_status.to_error_response(http_code)
            }),
            IpayAuthorizeOutcome::Declined { action_code } => Err(decline_error_response(
                Some(action_code),
                response.action_code_description.clone(),
                http_code,
                md_order,
            )),
            IpayAuthorizeOutcome::ChallengeRequired { .. }
            | IpayAuthorizeOutcome::Approved
            | IpayAuthorizeOutcome::Unresolved => Ok(PaymentsResponseData::TransactionResponse {
                resource_id: md_order
                    .map(ResponseId::ConnectorTransactionId)
                    .unwrap_or(ResponseId::NoResponseId),
                redirection_data: outcome.redirection_data(),
                connector_metadata: IpayConnectorMetadata {
                    ref_num: response.ref_num.clone(),
                    approval_code: response.approval_code.clone(),
                }
                .into_value(http_code)?,
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(
                    router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                ),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: http_code,
                payment_account_reference: None,
            }),
        };

        // processform echoes no amount or currency (spec §4, PDF p.14), so integrity mirrors the request.
        let integrity_object = AuthoriseIntegrityObject {
            amount: router_data.request.money.amount(),
            currency: router_data.request.currency,
        };

        Ok(Self {
            response: payments_response,
            resource_common_data: PaymentFlowData {
                status: outcome.attempt_status(),
                ..router_data.resource_common_data
            },
            request: PaymentsAuthorizeData {
                integrity_object: Some(integrity_object),
                ..router_data.request
            },
            ..router_data
        })
    }
}

// =============================================================================
// PSYNC — `POST /payment/rest/getOrderStatusExtended.do`
// =============================================================================

type PSyncRouterData = RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>;

/// getOrderStatusExtended `errorCode` for an order declined over a payment credentials error.
const CREDENTIALS_DECLINED_ERROR_CODE: &str = "2";

/// Wire values of getOrderStatusExtended `orderStatus` (PDF p.22).
mod order_status_code {
    pub const REGISTERED_NOT_PAID: i64 = 0;
    pub const PRE_AUTHORIZED: i64 = 1;
    pub const DEPOSITED: i64 = 2;
    pub const REVERSED: i64 = 3;
    pub const REFUNDED: i64 = 4;
    pub const ACS_AUTHENTICATION_INITIATED: i64 = 5;
    pub const DECLINED: i64 = 6;
    pub const PARTIALLY_REFUNDED: i64 = 7;
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IpayPsyncRequest {
    pub order_id: String,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<IpayRouterData<PSyncRouterData, T>> for IpayPsyncRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(item: IpayRouterData<PSyncRouterData, T>) -> Result<Self, Self::Error> {
        Ok(Self {
            order_id: item.router_data.request.get_connector_transaction_id()?,
        })
    }
}

/// Order state reported by getOrderStatusExtended; unexpected codes land in `Unknown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "i64", into = "i64")]
pub enum IpayOrderStatus {
    RegisteredNotPaid,
    PreAuthorized,
    Deposited,
    Reversed,
    Refunded,
    AcsAuthenticationInitiated,
    Declined,
    PartiallyRefunded,
    Unknown(i64),
}

impl From<i64> for IpayOrderStatus {
    fn from(code: i64) -> Self {
        match code {
            order_status_code::REGISTERED_NOT_PAID => Self::RegisteredNotPaid,
            order_status_code::PRE_AUTHORIZED => Self::PreAuthorized,
            order_status_code::DEPOSITED => Self::Deposited,
            order_status_code::REVERSED => Self::Reversed,
            order_status_code::REFUNDED => Self::Refunded,
            order_status_code::ACS_AUTHENTICATION_INITIATED => Self::AcsAuthenticationInitiated,
            order_status_code::DECLINED => Self::Declined,
            order_status_code::PARTIALLY_REFUNDED => Self::PartiallyRefunded,
            unknown => Self::Unknown(unknown),
        }
    }
}

impl From<IpayOrderStatus> for i64 {
    fn from(status: IpayOrderStatus) -> Self {
        match status {
            IpayOrderStatus::RegisteredNotPaid => order_status_code::REGISTERED_NOT_PAID,
            IpayOrderStatus::PreAuthorized => order_status_code::PRE_AUTHORIZED,
            IpayOrderStatus::Deposited => order_status_code::DEPOSITED,
            IpayOrderStatus::Reversed => order_status_code::REVERSED,
            IpayOrderStatus::Refunded => order_status_code::REFUNDED,
            IpayOrderStatus::AcsAuthenticationInitiated => {
                order_status_code::ACS_AUTHENTICATION_INITIATED
            }
            IpayOrderStatus::Declined => order_status_code::DECLINED,
            IpayOrderStatus::PartiallyRefunded => order_status_code::PARTIALLY_REFUNDED,
            IpayOrderStatus::Unknown(code) => code,
        }
    }
}

impl From<IpayOrderStatus> for AttemptStatus {
    fn from(status: IpayOrderStatus) -> Self {
        match status {
            IpayOrderStatus::RegisteredNotPaid | IpayOrderStatus::Unknown(_) => Self::Pending,
            IpayOrderStatus::PreAuthorized => Self::Authorized,
            IpayOrderStatus::Deposited
            | IpayOrderStatus::Refunded
            | IpayOrderStatus::PartiallyRefunded => Self::Charged,
            IpayOrderStatus::Reversed => Self::Voided,
            IpayOrderStatus::AcsAuthenticationInitiated => Self::AuthenticationPending,
            IpayOrderStatus::Declined => Self::Failure,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpayCardAuthInfo {
    pub approval_code: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpayPaymentAmountInfo {
    pub deposited_amount: Option<MinorUnit>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpayPsyncResponse {
    #[serde(flatten)]
    pub api_status: IpayApiStatus,
    pub order_number: Option<String>,
    pub order_status: Option<IpayOrderStatus>,
    pub action_code: Option<i64>,
    pub action_code_description: Option<String>,
    pub amount: Option<MinorUnit>,
    /// ISO 4217 numeric code, e.g. `946` for RON.
    pub currency: Option<String>,
    pub card_auth_info: Option<IpayCardAuthInfo>,
    pub auth_ref_num: Option<String>,
    pub payment_amount_info: Option<IpayPaymentAmountInfo>,
}

/// getOrderStatusExtended result, classified by `errorCode` (spec §5).
#[derive(Debug, Clone, Copy)]
enum IpayPsyncOutcome {
    OrderFound(Option<IpayOrderStatus>),
    CredentialsDeclined,
    /// iPay could not report the order; the payment status stays unchanged.
    QueryFailed,
}

fn currency_from_iso_4217_numeric(code: &str) -> Option<Currency> {
    Currency::iter().find(|currency| currency.iso_4217() == code)
}

fn minor_amount_to_money(
    amount: MinorUnit,
    currency: Currency,
    status_code: u16,
) -> Result<Money, Report<ConnectorError>> {
    IpayAmountConvertor::convert_back(amount, currency).change_context(
        utils::response_handling_fail_for_connector(status_code, IPAY_CONNECTOR_NAME),
    )
}

impl IpayPsyncResponse {
    fn outcome(&self) -> IpayPsyncOutcome {
        match self.api_status.error_code.as_deref() {
            None | Some(IPAY_SUCCESS_ERROR_CODE) => IpayPsyncOutcome::OrderFound(self.order_status),
            Some(CREDENTIALS_DECLINED_ERROR_CODE) => IpayPsyncOutcome::CredentialsDeclined,
            Some(_) => IpayPsyncOutcome::QueryFailed,
        }
    }

    /// The echoed currency, or the request currency when iPay omits it.
    fn order_currency(
        &self,
        request: &PaymentsSyncData,
        status_code: u16,
    ) -> Result<Currency, Report<ConnectorError>> {
        match self.currency.as_deref() {
            Some(code) => currency_from_iso_4217_numeric(code).ok_or_else(|| {
                Report::new(ConnectorError::response_handling_failed(status_code))
                    .attach_printable(format!("ipay: unknown ISO 4217 numeric currency {code}"))
            }),
            None => Ok(request.money.currency()),
        }
    }

    fn integrity_object(
        &self,
        request: &PaymentsSyncData,
        currency: Currency,
        status_code: u16,
    ) -> Result<PaymentSynIntegrityObject, Report<ConnectorError>> {
        // A successful reply always echoes `amount`; the request amount only covers its absence.
        let amount = match self.amount {
            Some(amount) => minor_amount_to_money(amount, currency, status_code)?.amount(),
            None => request.money.amount(),
        };
        Ok(PaymentSynIntegrityObject { amount, currency })
    }

    fn captured_money(
        &self,
        currency: Currency,
        status_code: u16,
    ) -> Result<Option<Money>, Report<ConnectorError>> {
        self.payment_amount_info
            .as_ref()
            .and_then(|amount_info| amount_info.deposited_amount)
            .map(|deposited| minor_amount_to_money(deposited, currency, status_code))
            .transpose()
    }

    /// Rebuilt from this reply; falls back to the metadata Authorize already published.
    fn connector_metadata(
        &self,
        request: &PaymentsSyncData,
        status_code: u16,
    ) -> Result<Option<serde_json::Value>, Report<ConnectorError>> {
        let metadata = IpayConnectorMetadata {
            ref_num: self.auth_ref_num.clone(),
            approval_code: self
                .card_auth_info
                .as_ref()
                .and_then(|card_auth_info| card_auth_info.approval_code.clone()),
        }
        .into_value(status_code)?;
        Ok(metadata.or_else(|| {
            request
                .connector_feature_data
                .clone()
                .map(ExposeInterface::expose)
        }))
    }

    fn transaction_response(
        &self,
        router_data: &PSyncRouterData,
        status_code: u16,
    ) -> Result<PaymentsResponseData, Report<ConnectorError>> {
        Ok(PaymentsResponseData::TransactionResponse {
            resource_id: router_data.request.connector_transaction_id.clone(),
            redirection_data: None,
            connector_metadata: self.connector_metadata(&router_data.request, status_code)?,
            mandate_reference: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: self.order_number.clone().or_else(|| {
                Some(
                    router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                )
            }),
            incremental_authorization_allowed: None,
            splits: None,
            status_code,
            payment_account_reference: None,
        })
    }
}

/// The mdOrder this sync queried, reported back on error responses.
fn queried_order_id(request: &PaymentsSyncData) -> Option<String> {
    match &request.connector_transaction_id {
        ResponseId::ConnectorTransactionId(order_id) => Some(order_id.clone()),
        ResponseId::EncodedData(_) | ResponseId::NoResponseId => None,
    }
}

impl TryFrom<ResponseRouterData<IpayPsyncResponse, Self>> for PSyncRouterData {
    type Error = Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<IpayPsyncResponse, Self>) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;
        let queried_order_id = queried_order_id(&router_data.request);

        match response.outcome() {
            IpayPsyncOutcome::OrderFound(Some(IpayOrderStatus::Declined)) => {
                let decline = decline_error_response(
                    response.action_code,
                    response.action_code_description.clone(),
                    http_code,
                    queried_order_id,
                );
                Ok(sync_error_router_data(
                    router_data,
                    AttemptStatus::Failure,
                    decline,
                ))
            }
            IpayPsyncOutcome::OrderFound(order_status) => {
                order_found_router_data(&response, router_data, order_status, http_code)
            }
            IpayPsyncOutcome::CredentialsDeclined => {
                let error = ErrorResponse {
                    attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                    connector_transaction_id: queried_order_id,
                    ..response.api_status.to_error_response(http_code)
                };
                Ok(sync_error_router_data(
                    router_data,
                    AttemptStatus::Failure,
                    error,
                ))
            }
            IpayPsyncOutcome::QueryFailed => {
                let error = ErrorResponse {
                    connector_transaction_id: queried_order_id,
                    ..response.api_status.to_error_response(http_code)
                };
                let unchanged_status = router_data.resource_common_data.status;
                Ok(sync_error_router_data(router_data, unchanged_status, error))
            }
        }
    }
}

fn sync_error_router_data(
    router_data: PSyncRouterData,
    status: AttemptStatus,
    error: ErrorResponse,
) -> PSyncRouterData {
    PSyncRouterData {
        response: Err(error),
        resource_common_data: PaymentFlowData {
            status,
            ..router_data.resource_common_data
        },
        ..router_data
    }
}

/// Router data for a found, non-declined order; an absent `orderStatus` stays `Pending`.
fn order_found_router_data(
    response: &IpayPsyncResponse,
    router_data: PSyncRouterData,
    order_status: Option<IpayOrderStatus>,
    http_code: u16,
) -> Result<PSyncRouterData, Report<ConnectorError>> {
    let currency = response.order_currency(&router_data.request, http_code)?;
    let integrity_object = response.integrity_object(&router_data.request, currency, http_code)?;
    let captured_money = response.captured_money(currency, http_code)?;
    let payments_response = response.transaction_response(&router_data, http_code)?;

    Ok(PSyncRouterData {
        response: Ok(payments_response),
        resource_common_data: PaymentFlowData {
            status: order_status.map_or(AttemptStatus::Pending, AttemptStatus::from),
            captured_money,
            ..router_data.resource_common_data
        },
        request: PaymentsSyncData {
            integrity_object: Some(integrity_object),
            ..router_data.request
        },
        ..router_data
    })
}
