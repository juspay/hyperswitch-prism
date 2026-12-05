//! Shared D24 payout wire models and conversions.

use std::collections::BTreeMap;
use std::fmt::Debug;

use common_enums::{CountryAlpha2, Currency, PayoutStatus};
use common_utils::types::{FloatMajorUnit, FloatMajorUnitForConnector};
use domain_types::{
    connector_flow::{PayoutEligibility, PayoutGet, PayoutTransfer, PayoutVoid},
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_address::PhoneDetails,
    payment_method_data::PaymentMethodDataTypes,
    payouts::{
        payout_method_data::{Bank, LocalBankTransferPayout, PayoutMethodData},
        payouts_types::{
            PayoutCustomer, PayoutEligibilityRequest, PayoutEligibilityResponse, PayoutFlowData,
            PayoutGetRequest, PayoutGetResponse, PayoutTransferRequest, PayoutTransferResponse,
            PayoutVoidRequest, PayoutVoidResponse,
        },
    },
    router_data::ConnectorSpecificConfig,
    router_data_v2::RouterDataV2,
    utils,
};
use error_stack::Report;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::D24PayoutsRouterData;
use crate::types::ResponseRouterData;

/// D24 uses flat and nested error envelopes across payout endpoints.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum D24PayoutErrorResponse {
    Nested { error: D24PayoutErrorBody },
    Flat(D24PayoutErrorBody),
}

impl D24PayoutErrorResponse {
    pub fn body(&self) -> &D24PayoutErrorBody {
        match self {
            Self::Nested { error } => error,
            Self::Flat(body) => body,
        }
    }
}

/// Common D24 payout error fields.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct D24PayoutErrorBody {
    pub code: Option<Value>,
    pub message: Option<String>,
    pub description: Option<String>,
    pub reason: Option<String>,
    pub reason_code: Option<Value>,
    pub details: Option<Value>,
    #[serde(flatten)]
    pub additional: BTreeMap<String, Value>,
}

pub fn json_value_to_string(value: &Value) -> Option<String> {
    match value {
        Value::String(value) if !value.is_empty() => Some(value.clone()),
        Value::String(_) => None,
        Value::Number(value) => Some(value.to_string()),
        Value::Bool(value) => Some(value.to_string()),
        Value::Null => None,
        Value::Array(_) | Value::Object(_) => serde_json::to_string(value).ok(),
    }
}

pub(crate) fn validator_signature_message(date: &str, login: &str, payload: &str) -> String {
    format!("{date}{login}{payload}")
}

pub struct D24PayoutAuthType {
    pub login: Secret<String>,
    pub pass: Secret<String>,
    pub signature: Secret<String>,
}

pub struct D24ValidatorAuthType {
    pub login: Secret<String>,
    pub signature: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for D24ValidatorAuthType {
    type Error = Report<IntegrationError>;

    fn try_from(config: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match config {
            ConnectorSpecificConfig::D24 {
                validator_login: Some(login),
                validator_signature: Some(signature),
                ..
            } => Ok(Self { login: login.clone(), signature: signature.clone() }),
            ConnectorSpecificConfig::D24 { .. } => Err(IntegrationError::MissingRequiredFields {
                field_names: vec!["validator_login", "validator_signature"],
                context: IntegrationErrorContext {
                    additional_context: Some("D24 v5 account-validator credentials are configured separately from cashout credentials".to_owned()),
                    suggested_action: Some("Configure validator_login and validator_signature".to_owned()),
                    doc_url: Some("https://docs.d24.com/api-reference/cashouts-api/validate-bank-accounts/security-aspects".to_owned()),
                },
            }.into()),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: IntegrationErrorContext { additional_context: Some("D24 eligibility received credentials for a different connector".to_owned()), ..Default::default() },
            }.into()),
        }
    }
}

impl TryFrom<&ConnectorSpecificConfig> for D24PayoutAuthType {
    type Error = Report<IntegrationError>;

    fn try_from(config: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match config {
            ConnectorSpecificConfig::D24 {
                api_key,
                key1,
                api_secret,
                ..
            } => Ok(Self {
                login: api_key.clone(),
                pass: key1.clone(),
                signature: api_secret.clone(),
            }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "D24 payout received credentials for a different connector".to_owned(),
                    ),
                    ..Default::default()
                },
            }
            .into()),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct D24PayoutRequest {
    pub login: Secret<String>,
    pub pass: Secret<String>,
    pub external_id: String,
    pub country: CountryAlpha2,
    pub amount: FloatMajorUnit,
    pub currency: Currency,
    pub document_id: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document_type: Option<String>,
    pub beneficiary_name: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub beneficiary_lastname: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bank_code: Option<String>,
    pub bank_account: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bank_branch: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_type: Option<String>,
    pub notification_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comments: Option<String>,
    #[serde(rename = "type")]
    pub response_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct D24PayoutResponse {
    pub cashout_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct D24PayoutStatusRequest {
    pub login: Secret<String>,
    pub pass: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cashout_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct D24PayoutVoidRequest {
    pub login: Secret<String>,
    pub pass: Secret<String>,
    pub cashout_id: u64,
    pub external_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct D24PayoutVoidResponse {
    pub cashout_status: Option<Value>,
    pub cashout_status_description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct D24PayoutGetResponse {
    pub cashout_status: Option<Value>,
    pub cashout_status_description: Option<String>,
    pub rejection_code: Option<Value>,
    pub rejection_reason: Option<String>,
    pub provider_external_reference: Option<String>,
    pub bank: Option<Value>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum D24EligibilityRequest {
    BankAccount(D24BankAccountEligibilityRequest),
    PixKey(Vec<D24PixKeyEligibilityRequest>),
}

#[derive(Debug, Clone, Serialize)]
pub struct D24BankAccountEligibilityRequest {
    pub country: CountryAlpha2,
    pub document: Secret<String>,
    pub document_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_name: Option<Secret<String>>,
    pub bank_account: D24EligibilityBankAccount,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount: Option<FloatMajorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<Currency>,
}

#[derive(Debug, Clone, Serialize)]
pub struct D24PixKeyEligibilityRequest {
    pub pix: Secret<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct D24EligibilityBankAccount {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bank_code: Option<u32>,
    pub account: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum D24EligibilityResponse {
    BankAccount(D24EmptyEligibilityResponse),
    PixKey(Vec<D24PixKeyEligibilityResponse>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct D24EmptyEligibilityResponse {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct D24PixKeyEligibilityResponse {
    pub pix: Option<String>,
    pub valid: Option<bool>,
}

type D24PayoutRouterData<T> =
    RouterDataV2<PayoutTransfer, PayoutFlowData, PayoutTransferRequest<T>, PayoutTransferResponse>;
type D24PayoutGetRouterData =
    RouterDataV2<PayoutGet, PayoutFlowData, PayoutGetRequest, PayoutGetResponse>;
type D24PayoutVoidRouterData =
    RouterDataV2<PayoutVoid, PayoutFlowData, PayoutVoidRequest, PayoutVoidResponse>;
type D24PayoutEligibilityRouterData<T> = RouterDataV2<
    PayoutEligibility,
    PayoutFlowData,
    PayoutEligibilityRequest<T>,
    PayoutEligibilityResponse,
>;

fn missing(field_name: &'static str) -> Report<IntegrationError> {
    IntegrationError::MissingRequiredField {
        field_name,
        context: IntegrationErrorContext {
            additional_context: Some(format!("D24 cashout request is missing `{field_name}`")),
            suggested_action: Some(format!(
                "Provide `{field_name}` for the local bank transfer"
            )),
            doc_url: None,
        },
    }
    .into()
}

fn validate_external_id(external_id: &str) -> Result<(), Report<IntegrationError>> {
    if external_id.len() > 100 {
        return Err(IntegrationError::InvalidDataFormat {
            field_name: "merchant_request_id",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "D24 external_id must be at most 100 characters".to_owned(),
                ),
                ..Default::default()
            },
        }
        .into());
    }

    Ok(())
}

fn optional_external_id(
    merchant_request_id: Option<String>,
) -> Result<Option<String>, Report<IntegrationError>> {
    let external_id = merchant_request_id.filter(|id| !id.trim().is_empty());
    if let Some(external_id) = external_id.as_deref() {
        validate_external_id(external_id)?;
    }
    Ok(external_id)
}

fn required_external_id(
    merchant_request_id: Option<String>,
) -> Result<String, Report<IntegrationError>> {
    optional_external_id(merchant_request_id)?.ok_or_else(|| missing("merchant_request_id"))
}

fn json_value_to_i64(value: &Value) -> Option<i64> {
    match value {
        Value::Number(value) => value.as_i64(),
        Value::String(value) => value.trim().parse().ok(),
        _ => None,
    }
}

pub(crate) fn validate_cancel_status(
    response: &D24PayoutVoidResponse,
    http_code: u16,
) -> Result<(), Report<ConnectorError>> {
    if let Some(value) = response.cashout_status.as_ref() {
        let status = json_value_to_i64(value).ok_or_else(|| {
            ConnectorError::response_handling_failed_with_context(
                http_code,
                Some("D24 cancellation returned a non-numeric cashout_status".to_owned()),
            )
        })?;
        if status != 2 {
            return Err(Report::new(
                ConnectorError::response_handling_failed_with_context(
                    http_code,
                    Some(format!(
                        "D24 cancellation returned cashout_status `{status}` instead of CANCELLED"
                    )),
                ),
            ));
        }
    }

    Ok(())
}

pub(crate) fn map_cashout_status(
    response: &D24PayoutGetResponse,
    http_code: u16,
) -> Result<PayoutStatus, Report<ConnectorError>> {
    let status = response
        .cashout_status
        .as_ref()
        .and_then(json_value_to_i64)
        .ok_or_else(|| {
            Report::new(ConnectorError::response_handling_failed_with_context(
                http_code,
                Some(
                    "D24 cashout status response did not contain a numeric cashout_status"
                        .to_owned(),
                ),
            ))
        })?;

    match status {
        0 => Ok(PayoutStatus::Pending),
        1 => Ok(PayoutStatus::Success),
        2 => Ok(PayoutStatus::Cancelled),
        3 => {
            if response.rejection_code.as_ref().and_then(json_value_to_i64) == Some(826) {
                Ok(PayoutStatus::Reversed)
            } else {
                Ok(PayoutStatus::Failure)
            }
        }
        4 => Ok(PayoutStatus::Initiated),
        // D24 has no release endpoint in this integration, so an on-hold cashout
        // must remain non-actionable until the connector changes it to another state.
        5 => Ok(PayoutStatus::Pending),
        _ => Err(Report::new(
            ConnectorError::response_handling_failed_with_context(
                http_code,
                Some(format!(
                    "D24 returned unsupported cashout_status `{status}`"
                )),
            ),
        )),
    }
}

fn unsupported_country(country: CountryAlpha2) -> Report<IntegrationError> {
    IntegrationError::NotSupported {
        message: format!("local bank cashouts in {country}"),
        connector: "d24",
        context: IntegrationErrorContext {
            additional_context: Some(
                "D24 cashout country requirements are not implemented for this country".to_owned(),
            ),
            ..Default::default()
        },
    }
    .into()
}

pub(crate) fn validate_cashout_country(
    country: CountryAlpha2,
) -> Result<(), Report<IntegrationError>> {
    matches!(
        country,
        CountryAlpha2::CL
            | CountryAlpha2::MX
            | CountryAlpha2::BR
            | CountryAlpha2::AR
            | CountryAlpha2::BO
            | CountryAlpha2::GT
            | CountryAlpha2::CA
            | CountryAlpha2::CO
            | CountryAlpha2::EC
            | CountryAlpha2::PY
            | CountryAlpha2::PE
            | CountryAlpha2::CR
    )
    .then_some(())
    .ok_or_else(|| unsupported_country(country))
}

pub(crate) fn cashout_phone(
    country: CountryAlpha2,
    customer: Option<&PayoutCustomer>,
) -> Option<Secret<String>> {
    customer.and_then(|customer| {
        if matches!(
            country,
            CountryAlpha2::GT | CountryAlpha2::CO | CountryAlpha2::PE
        ) {
            PhoneDetails {
                number: customer.phone_number.clone(),
                country_code: customer.phone_country_code.clone(),
            }
            .get_e123_phone_number()
        } else {
            customer.phone_number.clone()
        }
    })
}

fn cashout_address<T: PaymentMethodDataTypes>(
    country: CountryAlpha2,
    request: &PayoutTransferRequest<T>,
) -> Option<Secret<String>> {
    (country == CountryAlpha2::CO)
        .then(|| {
            request
                .address
                .as_ref()
                .and_then(|address| address.billing_address.as_ref())
                .and_then(|address| address.address.as_ref())
                .and_then(|details| details.line1.clone())
        })
        .flatten()
}

pub(crate) fn account_type_code(
    country: CountryAlpha2,
    account_type: Option<common_enums::BankType>,
) -> Result<Option<String>, Report<IntegrationError>> {
    account_type
        .map(|account_type| {
            let code = match account_type {
                common_enums::BankType::Checking | common_enums::BankType::Current => "C",
                common_enums::BankType::Savings => "S",
                common_enums::BankType::Salary if country == CountryAlpha2::CL => "V",
                common_enums::BankType::Transmission
                | common_enums::BankType::Bond
                | common_enums::BankType::SubscriptionShare
                | common_enums::BankType::Payment
                | common_enums::BankType::Salary => {
                    return Err(IntegrationError::NotSupported {
                        message: format!("bank account type {account_type}"),
                        connector: "d24",
                        context: IntegrationErrorContext {
                            additional_context: Some(format!(
                                "D24 does not support this account type for {country}"
                            )),
                            ..Default::default()
                        },
                    }
                    .into())
                }
            };
            Ok(code.to_owned())
        })
        .transpose()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum D24KeyType {
    Phone,
    Email,
    Document,
    Random,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum D24Rail {
    Bank,
    Pix(D24KeyType),
    Breb(D24KeyType),
    Etransfer,
    Efecty,
    PuntoRed,
    Nequi,
    Daviplata,
    Yape,
    Plin,
    Kiosko,
    PayPhone,
}

impl D24Rail {
    fn from_bank_code(country: CountryAlpha2, code: Option<&str>) -> Self {
        let code = code.and_then(|code| code.parse::<u32>().ok());
        match (country, code) {
            (CountryAlpha2::BR, Some(10000)) => Self::Pix(D24KeyType::Phone),
            (CountryAlpha2::BR, Some(10001)) => Self::Pix(D24KeyType::Email),
            (CountryAlpha2::BR, Some(10002)) => Self::Pix(D24KeyType::Document),
            (CountryAlpha2::BR, Some(10003)) => Self::Pix(D24KeyType::Random),
            (CountryAlpha2::CO, Some(20000)) => Self::Breb(D24KeyType::Phone),
            (CountryAlpha2::CO, Some(20001)) => Self::Breb(D24KeyType::Email),
            (CountryAlpha2::CO, Some(20002)) => Self::Breb(D24KeyType::Document),
            (CountryAlpha2::CO, Some(20003)) => Self::Breb(D24KeyType::Random),
            (CountryAlpha2::CA, Some(10000)) => Self::Etransfer,
            (CountryAlpha2::CO, Some(10003)) => Self::Efecty,
            (CountryAlpha2::CO, Some(10006)) => Self::PuntoRed,
            (CountryAlpha2::CO, Some(1507)) => Self::Nequi,
            (CountryAlpha2::CO, Some(1551)) => Self::Daviplata,
            (CountryAlpha2::PE, Some(901)) => Self::Yape,
            (CountryAlpha2::PE, Some(902)) => Self::Plin,
            (CountryAlpha2::MX, Some(10008)) => Self::Kiosko,
            (CountryAlpha2::EC, Some(10007)) => Self::PayPhone,
            _ => Self::Bank,
        }
    }

    fn requires_empty_account(self) -> bool {
        matches!(
            self,
            Self::Pix(D24KeyType::Phone | D24KeyType::Email | D24KeyType::Document)
                | Self::Breb(D24KeyType::Phone | D24KeyType::Email | D24KeyType::Document)
                | Self::Etransfer
                | Self::Efecty
                | Self::Yape
                | Self::Plin
                | Self::Kiosko
        )
    }

    fn requires_empty_branch(self) -> bool {
        matches!(self, Self::Pix(_) | Self::Breb(_) | Self::Etransfer)
    }

    fn has_special_account_format(self) -> bool {
        matches!(
            self,
            Self::Etransfer
                | Self::Efecty
                | Self::PuntoRed
                | Self::Nequi
                | Self::Daviplata
                | Self::Breb(_)
                | Self::Yape
                | Self::Plin
        )
    }
}

pub(crate) fn pix_key_type(country: CountryAlpha2, bank_code: Option<&str>) -> Option<D24KeyType> {
    match D24Rail::from_bank_code(country, bank_code) {
        D24Rail::Pix(key) => Some(key),
        _ => None,
    }
}

type D24AccountFields = (Secret<String>, Option<Secret<String>>);

pub(crate) fn build_cashout_account_fields(
    country: CountryAlpha2,
    bank: &LocalBankTransferPayout,
    phone: Option<&Secret<String>>,
    email: Option<&Secret<String>>,
) -> Result<D24AccountFields, Report<IntegrationError>> {
    let rail = D24Rail::from_bank_code(country, bank.bank_code.as_deref());
    let required_key = match rail {
        D24Rail::Pix(D24KeyType::Phone)
        | D24Rail::Breb(D24KeyType::Phone)
        | D24Rail::Yape
        | D24Rail::Plin => Some((phone, "customer.phone")),
        D24Rail::Pix(D24KeyType::Email)
        | D24Rail::Breb(D24KeyType::Email)
        | D24Rail::Etransfer
        | D24Rail::PuntoRed => Some((email, "customer.email")),
        D24Rail::Pix(D24KeyType::Document) | D24Rail::Breb(D24KeyType::Document) => Some((
            bank.document_id.as_ref(),
            "payout_method_data.local_bank_transfer.document_id",
        )),
        _ => None,
    };
    if let Some((value, field)) = required_key {
        value
            .filter(|value| !value.peek().trim().is_empty())
            .ok_or_else(|| missing(field))?;
    }
    let account = if rail.requires_empty_account() {
        if bank
            .bank_account_number
            .as_ref()
            .is_some_and(|value| !value.peek().trim().is_empty())
        {
            return Err(IntegrationError::InvalidDataFormat {
                field_name: "payout_method_data.local_bank_transfer.bank_account_number",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "D24 requires an empty bank account for this payout rail".to_owned(),
                    ),
                    ..Default::default()
                },
            }
            .into());
        }
        Secret::new(String::new())
    } else {
        let account = bank
            .bank_account_number
            .clone()
            .filter(|value| !value.peek().trim().is_empty())
            .ok_or_else(|| missing("payout_method_data.local_bank_transfer.bank_account_number"))?;
        if country == CountryAlpha2::CR {
            Secret::new(
                account
                    .peek()
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .collect::<String>()
                    .to_ascii_uppercase(),
            )
        } else {
            account
        }
    };
    let branch = if rail.requires_empty_branch() {
        Some(Secret::new(String::new()))
    } else {
        bank.bank_branch.clone()
    };
    Ok((account, branch))
}

pub(crate) struct CashoutValidationData<'a> {
    pub country: CountryAlpha2,
    pub currency: Currency,
    pub bank: &'a LocalBankTransferPayout,
    pub account: &'a Secret<String>,
    pub branch: Option<&'a Secret<String>>,
    pub phone: Option<&'a Secret<String>>,
    pub address: Option<&'a Secret<String>>,
}

pub(crate) fn validate_cashout_requirements(
    data: CashoutValidationData<'_>,
) -> Result<(), Report<IntegrationError>> {
    validate_cashout_currency(data.country, data.currency)?;
    validate_cashout_beneficiary(&data)?;
    validate_cashout_account(&data)
}

fn validate_cashout_currency(
    country: CountryAlpha2,
    currency: Currency,
) -> Result<(), Report<IntegrationError>> {
    let valid_currency = match country {
        CountryAlpha2::AR => matches!(currency, Currency::ARS | Currency::USD),
        CountryAlpha2::BO => matches!(currency, Currency::BOB | Currency::USD),
        CountryAlpha2::GT => currency == Currency::GTQ,
        CountryAlpha2::CA => matches!(currency, Currency::CAD | Currency::USD),
        CountryAlpha2::CO => matches!(currency, Currency::COP | Currency::USD),
        CountryAlpha2::EC => currency == Currency::USD,
        CountryAlpha2::PY => matches!(currency, Currency::PYG | Currency::USD),
        CountryAlpha2::PE => matches!(currency, Currency::PEN | Currency::USD),
        CountryAlpha2::CR => currency == Currency::CRC,
        _ => true,
    };
    if !valid_currency {
        return Err(IntegrationError::NotSupported {
            message: format!("currency {currency} for D24 cashouts in {country}"),
            connector: "d24",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "The currency is not documented for this D24 destination".to_owned(),
                ),
                ..Default::default()
            },
        }
        .into());
    }
    Ok(())
}

fn validate_cashout_beneficiary(
    data: &CashoutValidationData<'_>,
) -> Result<(), Report<IntegrationError>> {
    let CashoutValidationData {
        country,
        bank,
        phone,
        address,
        ..
    } = *data;
    let require_bank_code = matches!(
        country,
        CountryAlpha2::BO
            | CountryAlpha2::GT
            | CountryAlpha2::CA
            | CountryAlpha2::CO
            | CountryAlpha2::EC
            | CountryAlpha2::PY
    );
    if require_bank_code
        && bank
            .bank_code
            .as_ref()
            .is_none_or(|value| value.trim().is_empty())
    {
        return Err(missing("payout_method_data.local_bank_transfer.bank_code"));
    }
    if matches!(
        country,
        CountryAlpha2::BO
            | CountryAlpha2::GT
            | CountryAlpha2::CO
            | CountryAlpha2::PY
            | CountryAlpha2::PE
    ) && bank
        .document_type
        .as_ref()
        .is_none_or(|value| value.trim().is_empty())
    {
        return Err(missing(
            "payout_method_data.local_bank_transfer.document_type",
        ));
    }
    if matches!(
        country,
        CountryAlpha2::AR
            | CountryAlpha2::GT
            | CountryAlpha2::CA
            | CountryAlpha2::CO
            | CountryAlpha2::EC
            | CountryAlpha2::PE
            | CountryAlpha2::CR
    ) && bank
        .beneficiary_lastname
        .as_ref()
        .is_none_or(|value| value.peek().trim().is_empty())
    {
        return Err(missing(
            "payout_method_data.local_bank_transfer.beneficiary_lastname",
        ));
    }
    if matches!(
        country,
        CountryAlpha2::BO
            | CountryAlpha2::GT
            | CountryAlpha2::CO
            | CountryAlpha2::EC
            | CountryAlpha2::PE
    ) && bank.bank_account_type.is_none()
    {
        return Err(missing(
            "payout_method_data.local_bank_transfer.bank_account_type",
        ));
    }
    if (country == CountryAlpha2::GT
        || (country == CountryAlpha2::CO
            && matches!(
                D24Rail::from_bank_code(country, bank.bank_code.as_deref()),
                D24Rail::Efecty | D24Rail::PuntoRed
            )))
        && phone.is_none_or(|value| value.peek().trim().is_empty())
    {
        return Err(missing("customer.phone"));
    }
    if country == CountryAlpha2::GT
        && !phone.is_some_and(|value| {
            value.peek().strip_prefix("+502").is_some_and(|number| {
                number.len() == 8 && number.bytes().all(|byte| byte.is_ascii_digit())
            })
        })
    {
        return Err(IntegrationError::InvalidDataFormat {
            field_name: "customer.phone",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "D24 Guatemala requires +502 followed by eight digits".to_owned(),
                ),
                ..Default::default()
            },
        }
        .into());
    }
    if country == CountryAlpha2::CO && address.is_none_or(|value| value.peek().trim().is_empty()) {
        return Err(missing("billing.address.line1"));
    }
    Ok(())
}

fn validate_cashout_account(
    data: &CashoutValidationData<'_>,
) -> Result<(), Report<IntegrationError>> {
    let CashoutValidationData {
        country,
        bank,
        account,
        branch,
        ..
    } = *data;
    let value = account.peek();
    let rail = D24Rail::from_bank_code(country, bank.bank_code.as_deref());
    let digits = value.bytes().all(|byte| byte.is_ascii_digit());
    let valid_account = if rail.has_special_account_format() {
        true
    } else {
        match country {
            CountryAlpha2::AR => digits && value.len() == 22,
            CountryAlpha2::BO => digits && (4..=30).contains(&value.len()),
            CountryAlpha2::GT => digits && (5..=30).contains(&value.len()),
            CountryAlpha2::CA => digits && (3..=16).contains(&value.len()),
            CountryAlpha2::CO => digits && (8..=19).contains(&value.len()),
            CountryAlpha2::EC if rail == D24Rail::PayPhone => {
                digits && value.len() == 12 && value.starts_with("593")
            }
            CountryAlpha2::EC => digits && (5..=20).contains(&value.len()),
            CountryAlpha2::PY => digits && (3..=20).contains(&value.len()),
            CountryAlpha2::PE => {
                digits && (value.len() == 20 || (value.len() == 18 && value.ends_with("00")))
            }
            CountryAlpha2::CR => {
                value.len() == 22
                    && value.starts_with("CR")
                    && value[2..].bytes().all(|byte| byte.is_ascii_digit())
            }
            _ => true,
        }
    };
    if !valid_account {
        return Err(IntegrationError::InvalidDataFormat {
            field_name: "payout_method_data.local_bank_transfer.bank_account_number",
            context: IntegrationErrorContext {
                additional_context: Some(format!("Invalid D24 bank account format for {country}")),
                ..Default::default()
            },
        }
        .into());
    }
    if country == CountryAlpha2::CA
        && rail != D24Rail::Etransfer
        && branch.is_none_or(|value| value.peek().chars().count() != 5)
    {
        return Err(IntegrationError::InvalidDataFormat {
            field_name: "payout_method_data.local_bank_transfer.bank_branch",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "D24 Canadian bank branches must contain five characters".to_owned(),
                ),
                ..Default::default()
            },
        }
        .into());
    }
    Ok(())
}

fn local_bank_data<T: PaymentMethodDataTypes>(
    request: &PayoutTransferRequest<T>,
) -> Result<&LocalBankTransferPayout, Report<IntegrationError>> {
    match request.payout_method_data.as_ref() {
        Some(PayoutMethodData::Bank(Bank::LocalBankTransfer(data))) => Ok(data),
        Some(_) => Err(IntegrationError::NotSupported {
            message: "the selected payout method".to_owned(),
            connector: "d24",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "D24 payout transfer currently supports only LocalBankTransferPayout"
                        .to_owned(),
                ),
                suggested_action: Some(
                    "Provide local_bank_transfer payout method data with the beneficiary bank details"
                        .to_owned(),
                ),
                doc_url: None,
            },
        }
        .into()),
        None => Err(missing("payout_method_data")),
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<D24PayoutsRouterData<D24PayoutEligibilityRouterData<T>, T>> for D24EligibilityRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: D24PayoutsRouterData<D24PayoutEligibilityRouterData<T>, T>,
    ) -> Result<Self, Self::Error> {
        let request = &item.router_data.request;
        if request.destination_currency != request.money.currency() {
            return Err(IntegrationError::NotSupported {
                message: "cross-currency D24 account validation".to_owned(),
                connector: "d24",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "D24's account validator checks a single withdrawal currency and this integration does not have an FX quote"
                            .to_owned(),
                    ),
                    suggested_action: Some(
                        "Use the same source and destination currency for this payout".to_owned(),
                    ),
                    doc_url: None,
                },
            }
            .into());
        }
        let bank = match request.payout_method_data.as_ref() {
            Some(PayoutMethodData::Bank(Bank::LocalBankTransfer(bank))) => bank,
            _ => {
                return Err(IntegrationError::NotSupported {
                    message: "the selected payout method".to_owned(),
                    connector: "d24",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "D24 eligibility supports local bank account data".to_owned(),
                        ),
                        ..Default::default()
                    },
                }
                .into())
            }
        };
        let country = bank
            .bank_country_code
            .ok_or_else(|| missing("payout_method_data.local_bank_transfer.bank_country_code"))?;
        if !matches!(
            country,
            CountryAlpha2::CL | CountryAlpha2::MX | CountryAlpha2::BR
        ) {
            return Err(unsupported_country(country));
        }
        let bank_code = bank
            .bank_code
            .as_deref()
            .map(|code| {
                code.parse::<u32>()
                    .map_err(|_| IntegrationError::InvalidDataFormat {
                        field_name: "payout_method_data.local_bank_transfer.bank_code",
                        context: IntegrationErrorContext {
                            additional_context: Some(
                                "D24 account validation requires a numeric bank code".to_owned(),
                            ),
                            ..Default::default()
                        },
                    })
            })
            .transpose()?;
        if let Some(pix_type) = pix_key_type(country, bank.bank_code.as_deref()) {
            let pix = match pix_type {
                D24KeyType::Phone => request
                    .customer
                    .as_ref()
                    .and_then(|customer| customer.phone_number.clone()),
                D24KeyType::Email => request.customer.as_ref().and_then(|customer| {
                    customer
                        .email
                        .as_ref()
                        .map(|email| Secret::new(email.clone().expose().expose()))
                }),
                D24KeyType::Document => bank.document_id.clone(),
                D24KeyType::Random => bank.bank_account_number.clone(),
            }
            .filter(|value| !value.peek().trim().is_empty())
            .ok_or_else(|| missing("payout_method_data.local_bank_transfer.selected_pix_key"))?;

            return Ok(Self::PixKey(vec![D24PixKeyEligibilityRequest { pix }]));
        }
        let document = bank
            .document_id
            .clone()
            .filter(|value| !value.peek().trim().is_empty())
            .ok_or_else(|| missing("payout_method_data.local_bank_transfer.document_id"))?;
        let document_type = bank
            .document_type
            .clone()
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| missing("payout_method_data.local_bank_transfer.document_type"))?;
        let account = bank
            .bank_account_number
            .clone()
            .filter(|value| !value.peek().trim().is_empty())
            .ok_or_else(|| missing("payout_method_data.local_bank_transfer.bank_account_number"))?;
        let first_name = bank
            .account_holder_name
            .clone()
            .filter(|value| !value.peek().trim().is_empty());
        let account_type = account_type_code(country, bank.bank_account_type)?;
        Ok(Self::BankAccount(D24BankAccountEligibilityRequest {
            country,
            document,
            document_type,
            first_name,
            last_name: bank.beneficiary_lastname.clone(),
            bank_account: D24EligibilityBankAccount {
                bank_code,
                account,
                branch: bank.bank_branch.clone(),
                account_type,
            },
            amount: Some(utils::convert_amount(
                &FloatMajorUnitForConnector,
                &request.money,
            )?),
            currency: Some(request.destination_currency),
        }))
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<D24EligibilityResponse, Self>>
    for D24PayoutEligibilityRouterData<T>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<D24EligibilityResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let (payout_eligible, payout_status, connector_metadata) = match &item.response {
            D24EligibilityResponse::BankAccount(_) if item.http_code == 204 => {
                (true, PayoutStatus::RequiresFulfillment, None)
            }
            D24EligibilityResponse::PixKey(results) if item.http_code == 200 => {
                let is_valid =
                    results
                        .first()
                        .and_then(|result| result.valid)
                        .ok_or_else(|| {
                            ConnectorError::response_handling_failed_with_context(
                                item.http_code,
                                Some(
                                    "D24 Pix validator response did not contain a validity result"
                                        .to_owned(),
                                ),
                            )
                        })?;
                let metadata = Some(Secret::new(serde_json::json!({
                    "validation_scope": "pix_key_exists_only"
                })));
                if is_valid {
                    (true, PayoutStatus::RequiresFulfillment, metadata)
                } else {
                    (false, PayoutStatus::Ineligible, metadata)
                }
            }
            D24EligibilityResponse::BankAccount(_) => {
                return Err(ConnectorError::response_handling_failed_with_context(
                    item.http_code,
                    Some(format!(
                        "D24 account validator returned HTTP {}, expected 204 No Content",
                        item.http_code
                    )),
                )
                .into());
            }
            D24EligibilityResponse::PixKey(_) => {
                return Err(ConnectorError::response_handling_failed_with_context(
                    item.http_code,
                    Some(format!(
                        "D24 Pix validator returned HTTP {}, expected 200 OK",
                        item.http_code
                    )),
                )
                .into());
            }
        };

        Ok(Self {
            response: Ok(PayoutEligibilityResponse {
                merchant_payout_id: item.router_data.request.merchant_payout_id.clone(),
                payout_status,
                connector_payout_id: None,
                payout_eligible: Some(payout_eligible),
                status_code: item.http_code,
                connector_metadata,
                connector_eligibility_reference_id: None,
            }),
            ..item.router_data
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<D24PayoutsRouterData<D24PayoutRouterData<T>, T>> for D24PayoutRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: D24PayoutsRouterData<D24PayoutRouterData<T>, T>,
    ) -> Result<Self, Self::Error> {
        let data = &item.router_data;
        let request = &data.request;
        let auth = D24PayoutAuthType::try_from(&data.connector_config)?;
        let external_id =
            required_external_id(data.resource_common_data.merchant_request_id.clone())?;

        let bank = local_bank_data(request)?;
        let country = bank
            .bank_country_code
            .ok_or_else(|| missing("payout_method_data.local_bank_transfer.bank_country_code"))?;
        validate_cashout_country(country)?;
        let document_id = bank
            .document_id
            .clone()
            .filter(|document| !document.peek().trim().is_empty())
            .ok_or_else(|| missing("payout_method_data.local_bank_transfer.document_id"))?;
        let beneficiary_name = bank
            .account_holder_name
            .clone()
            .filter(|name| !name.peek().trim().is_empty())
            .or_else(|| {
                request
                    .customer
                    .as_ref()
                    .and_then(|customer| customer.name.clone())
                    .filter(|name| !name.trim().is_empty())
                    .map(Secret::new)
            })
            .ok_or_else(|| missing("payout_method_data.local_bank_transfer.account_holder_name"))?;
        let notification_url = request
            .webhook_url
            .clone()
            .filter(|url| !url.trim().is_empty())
            .ok_or_else(|| missing("webhook_url"))?;
        if request.destination_currency != request.money.currency() {
            return Err(IntegrationError::NotSupported {
                message: "cross-currency D24 cashout".to_owned(),
                connector: "d24",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "D24 cashouts accept one amount/currency and do not expose an FX quote"
                            .to_owned(),
                    ),
                    suggested_action: Some(
                        "Use the same source and destination currency for this payout".to_owned(),
                    ),
                    doc_url: None,
                },
            }
            .into());
        }

        let email = request.customer.as_ref().and_then(|customer| {
            customer
                .email
                .as_ref()
                .map(|email| Secret::new(email.clone().expose().expose()))
        });
        let phone = cashout_phone(country, request.customer.as_ref());
        let address = cashout_address(country, request);
        let (account, branch) =
            build_cashout_account_fields(country, bank, phone.as_ref(), email.as_ref())?;
        validate_cashout_requirements(CashoutValidationData {
            country,
            currency: request.money.currency(),
            bank,
            account: &account,
            branch: branch.as_ref(),
            phone: phone.as_ref(),
            address: address.as_ref(),
        })?;
        let amount = utils::convert_amount(&FloatMajorUnitForConnector, &request.money)?;
        let account_type = account_type_code(country, bank.bank_account_type)?;

        Ok(Self {
            login: auth.login,
            pass: auth.pass,
            external_id,
            country,
            amount,
            currency: request.money.currency(),
            document_id,
            document_type: bank.document_type.clone(),
            beneficiary_name,
            beneficiary_lastname: bank.beneficiary_lastname.clone(),
            email,
            phone,
            address,
            bank_code: bank.bank_code.clone(),
            bank_account: account,
            bank_branch: branch,
            account_type,
            notification_url,
            comments: data.resource_common_data.description.clone(),
            response_type: "json".to_owned(),
        })
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<D24PayoutResponse, Self>>
    for D24PayoutRouterData<T>
{
    type Error = Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<D24PayoutResponse, Self>) -> Result<Self, Self::Error> {
        let connector_payout_id = item
            .response
            .cashout_id
            .clone()
            .filter(|id| !id.trim().is_empty())
            .ok_or_else(|| {
                Report::new(ConnectorError::response_handling_failed_with_context(
                    item.http_code,
                    Some("D24 cashout response did not contain cashout_id".to_owned()),
                ))
            })?;

        Ok(Self {
            response: Ok(PayoutTransferResponse {
                merchant_payout_id: item.router_data.request.merchant_payout_id.clone(),
                // Create returns an accepted cashout id; final state comes from status/webhook.
                payout_status: PayoutStatus::Pending,
                connector_payout_id: Some(connector_payout_id),
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<D24PayoutsRouterData<D24PayoutGetRouterData, T>> for D24PayoutStatusRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: D24PayoutsRouterData<D24PayoutGetRouterData, T>,
    ) -> Result<Self, Self::Error> {
        let data = &item.router_data;
        let auth = D24PayoutAuthType::try_from(&data.connector_config)?;
        let external_id =
            optional_external_id(data.resource_common_data.merchant_request_id.clone())?;
        let connector_id = data
            .request
            .connector_payout_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty());
        let cashout_id = connector_id.and_then(|id| id.parse::<u64>().ok());

        if cashout_id.is_none() && external_id.is_none() {
            return Err(IntegrationError::MissingRequiredFields {
                field_names: vec!["connector_payout_id", "merchant_request_id"],
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "D24 cashout status requires a numeric cashout_id or the original external_id"
                            .to_owned(),
                    ),
                    suggested_action: Some(
                        "Provide the connector payout id returned by D24 or preserve merchant_request_id"
                            .to_owned(),
                    ),
                    doc_url: Some(
                        "https://docs.d24.com/api-reference/cashouts-api/manage-cashouts/get-a-cashout-status"
                            .to_owned(),
                    ),
                },
            }
            .into());
        }

        Ok(Self {
            login: auth.login,
            pass: auth.pass,
            cashout_id,
            external_id,
        })
    }
}

impl TryFrom<ResponseRouterData<D24PayoutGetResponse, Self>> for D24PayoutGetRouterData {
    type Error = Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<D24PayoutGetResponse, Self>) -> Result<Self, Self::Error> {
        let payout_status = map_cashout_status(&item.response, item.http_code)?;

        Ok(Self {
            response: Ok(PayoutGetResponse {
                merchant_payout_id: item.router_data.request.merchant_payout_id.clone(),
                payout_status,
                connector_payout_id: item.router_data.request.connector_payout_id.clone(),
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<D24PayoutsRouterData<D24PayoutVoidRouterData, T>> for D24PayoutVoidRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: D24PayoutsRouterData<D24PayoutVoidRouterData, T>,
    ) -> Result<Self, Self::Error> {
        let data = &item.router_data;
        let auth = D24PayoutAuthType::try_from(&data.connector_config)?;
        let connector_id = data
            .request
            .connector_payout_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| missing("connector_payout_id"))?;
        let cashout_id = connector_id.parse::<u64>().map_err(|_| {
            IntegrationError::InvalidDataFormat {
                field_name: "connector_payout_id",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "D24 cancellation requires the numeric cashout_id returned by D24"
                            .to_owned(),
                    ),
                    suggested_action: Some(
                        "Use the numeric cashout_id from the D24 create response".to_owned(),
                    ),
                    doc_url: Some(
                        "https://docs.d24.com/api-reference/cashouts-api/manage-cashouts/cancel-a-cashout"
                            .to_owned(),
                    ),
                },
            }
        })?;
        let external_id =
            required_external_id(data.resource_common_data.merchant_request_id.clone())?;

        Ok(Self {
            login: auth.login,
            pass: auth.pass,
            cashout_id,
            external_id,
        })
    }
}

impl TryFrom<ResponseRouterData<D24PayoutVoidResponse, Self>> for D24PayoutVoidRouterData {
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<D24PayoutVoidResponse, Self>,
    ) -> Result<Self, Self::Error> {
        validate_cancel_status(&item.response, item.http_code)?;

        Ok(Self {
            response: Ok(PayoutVoidResponse {
                merchant_payout_id: item.router_data.request.merchant_payout_id.clone(),
                // A successful D24 cancel call means the payout is cancelled.
                payout_status: PayoutStatus::Cancelled,
                connector_payout_id: item.router_data.request.connector_payout_id.clone(),
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}
