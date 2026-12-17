use std::fmt::Debug;

use super::{
    common::{self, context, invalid, missing, unsupported},
    EronPayoutsRouterData,
};
use crate::{types::ResponseRouterData, utils::validation::parse_positive_u64};
use common_enums::{BankType, CountryAlpha2, Currency, PaymentMethodType, PayoutStatus};
use common_utils::types::{Money, StringMajorUnitWithTwoDecimals};
use domain_types::{
    connector_flow::{PayoutGet, PayoutTransfer},
    errors::{ConnectorError, IntegrationError},
    payment_method_data::PaymentMethodDataTypes,
    payouts::{
        payout_method_data::{Bank, PayoutMethodData, TesBankTransfer},
        payouts_types::{
            PayoutFlowData, PayoutGetRequest, PayoutGetResponse, PayoutTransferRequest,
            PayoutTransferResponse,
        },
    },
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
};
use error_stack::{Report, ResultExt};
use hyperswitch_masking::{PeekInterface, Secret};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone)]
pub(super) struct EronAuth {
    pub login: Secret<String>,
    pub pass: Secret<String>,
    pub secret: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for EronAuth {
    type Error = Report<IntegrationError>;

    fn try_from(config: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match config {
            ConnectorSpecificConfig::Eron {
                api_key,
                key1,
                api_secret,
                ..
            } => {
                for (value, field) in [
                    (api_key, "eron.api_key"),
                    (key1, "eron.key1"),
                    (api_secret, "eron.api_secret"),
                ] {
                    if value.peek().trim().is_empty() {
                        return Err(missing(field));
                    }
                }
                Ok(Self {
                    login: api_key.clone(),
                    pass: key1.clone(),
                    secret: api_secret.clone(),
                })
            }
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: context("Eron Cashouts requires API key, passphrase and signature secret"),
            }
            .into()),
        }
    }
}

// Keep the provider's JSON number exact, preserving integers for zero-decimal currencies.
// The shared converter uses integer arithmetic, including above f64's exact range.
#[derive(Debug, Serialize)]
#[serde(transparent)]
pub(super) struct EronAmount(Box<serde_json::value::RawValue>);

impl TryFrom<(&Money, StringMajorUnitWithTwoDecimals)> for EronAmount {
    type Error = Report<IntegrationError>;

    fn try_from(
        (money, major): (&Money, StringMajorUnitWithTwoDecimals),
    ) -> Result<Self, Self::Error> {
        if money.amount().get_amount_as_i64() <= 0 {
            return Err(invalid("amount", "Cashout amount must be positive"));
        }
        let number = if money.currency().is_zero_decimal_currency() {
            money.amount().get_amount_as_i64().to_string()
        } else {
            major.as_str().to_owned()
        };
        serde_json::value::RawValue::from_string(number)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: crate::utils::integration_ctx(
                    "Could not serialize the Eron cashout amount as a JSON number",
                    "Supply an amount representable in at most two decimal places",
                ),
            })
            .map(Self)
    }
}

#[derive(Debug, Serialize)]
pub(super) enum EronAccountType {
    #[serde(rename = "C")]
    Checking,
    #[serde(rename = "S")]
    Savings,
    #[serde(rename = "V")]
    Salary,
}

impl TryFrom<BankType> for EronAccountType {
    type Error = Report<IntegrationError>;

    fn try_from(value: BankType) -> Result<Self, Self::Error> {
        match value {
            BankType::Checking | BankType::Current => Ok(Self::Checking),
            BankType::Savings => Ok(Self::Savings),
            BankType::Salary => Ok(Self::Salary),
            _ => Err(unsupported(
                "Chile TES supports checking/current, savings and salary accounts",
            )),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "lowercase")]
enum EronResponseType {
    Json,
}

#[derive(Debug)]
pub(super) struct EronBeneficiary {
    pub account: Secret<String>,
    pub bank_code: String,
    pub account_type: EronAccountType,
    pub document: Secret<String>,
    pub name: Secret<String>,
}

impl TryFrom<&TesBankTransfer> for EronBeneficiary {
    type Error = Report<IntegrationError>;

    fn try_from(tes: &TesBankTransfer) -> Result<Self, Self::Error> {
        let code = tes
            .bank_code
            .as_deref()
            .ok_or_else(|| missing("payout_method_data.tes.bank_code"))?;
        common::validate_bank_code(code)?;
        common::validate_bank_account(&tes.bank_account_number)?;
        let account_type = EronAccountType::try_from(
            tes.bank_account_type
                .ok_or_else(|| missing("payout_method_data.tes.bank_account_type"))?,
        )?;
        let document = tes
            .tax_id
            .as_ref()
            .ok_or_else(|| missing("payout_method_data.tes.tax_id"))?;
        let name = tes
            .account_holder_name
            .as_ref()
            .ok_or_else(|| missing("payout_method_data.tes.account_holder_name"))?;
        common::validate_beneficiary_name(name)?;
        Ok(Self {
            account: tes.bank_account_number.clone(),
            bank_code: code.into(),
            account_type,
            document: document.clone(),
            name: name.clone(),
        })
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<&PayoutMethodData<T>> for EronBeneficiary {
    type Error = Report<IntegrationError>;

    fn try_from(method: &PayoutMethodData<T>) -> Result<Self, Self::Error> {
        let PayoutMethodData::Bank(Bank::Tes(tes)) = method else {
            return Err(unsupported(
                "Eron currently accepts only Chile Bank::Tes account data",
            ));
        };
        Self::try_from(tes)
    }
}

#[derive(Debug, Serialize)]
pub struct EronTransferRequest {
    login: Secret<String>,
    pass: Secret<String>,
    external_id: String,
    country: CountryAlpha2,
    currency: Currency,
    amount: EronAmount,
    document_id: Secret<String>,
    beneficiary_name: Secret<String>,
    bank_code: String,
    bank_account: Secret<String>,
    account_type: EronAccountType,
    notification_url: Secret<String>,
    #[serde(rename = "type")]
    response_type: EronResponseType,
}

impl<T: PaymentMethodDataTypes>
    TryFrom<(
        &PayoutTransferRequest<T>,
        &EronAuth,
        &PayoutFlowData,
        EronAmount,
    )> for EronTransferRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        (request, auth, flow_data, amount): (
            &PayoutTransferRequest<T>,
            &EronAuth,
            &PayoutFlowData,
            EronAmount,
        ),
    ) -> Result<Self, Self::Error> {
        common::validate_transfer_request(request)?;
        let country = *request.get_billing_address()?.get_country()?;
        // Hyperswitch sends the stable attempt reference as merchant_request_id.
        let external_id = flow_data
            .merchant_request_id
            .as_deref()
            .ok_or_else(|| missing("merchant_request_id"))?;
        common::validate_external_id(external_id, "merchant_request_id")?;
        let webhook = request.get_webhook_url()?;
        let beneficiary = EronBeneficiary::try_from(request.get_payout_method_data()?)?;
        Ok(Self {
            login: auth.login.clone(),
            pass: auth.pass.clone(),
            external_id: external_id.to_owned(),
            country,
            currency: request.money.currency(),
            amount,
            document_id: beneficiary.document,
            beneficiary_name: beneficiary.name,
            bank_code: beneficiary.bank_code,
            bank_account: beneficiary.account,
            account_type: beneficiary.account_type,
            notification_url: Secret::new(webhook.to_owned()),
            response_type: EronResponseType::Json,
        })
    }
}

#[derive(Debug, Serialize)]
pub struct EronGetRequest {
    login: Secret<String>,
    pass: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cashout_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    external_id: Option<String>,
}

impl TryFrom<(&PayoutGetRequest, &EronAuth, &PayoutFlowData)> for EronGetRequest {
    type Error = Report<IntegrationError>;

    fn try_from(
        (request, auth, flow_data): (&PayoutGetRequest, &EronAuth, &PayoutFlowData),
    ) -> Result<Self, Self::Error> {
        if request
            .payout_method_type
            .is_some_and(|method| method != PaymentMethodType::Tes)
        {
            return Err(unsupported("Eron payout sync currently supports TES only"));
        }
        let (cashout_id, external_id) = match &request.connector_payout_id {
            Some(id) => {
                let id = parse_positive_u64(id).ok_or_else(|| {
                    invalid(
                        "connector_payout_id",
                        "Eron cashout_id must be a positive integer",
                    )
                })?;
                (Some(id), None)
            }
            None => {
                let id = flow_data
                    .merchant_request_id
                    .as_deref()
                    .ok_or_else(|| missing("merchant_request_id"))?;
                common::validate_external_id(id, "merchant_request_id")?;
                (None, Some(id.to_owned()))
            }
        };
        Ok(Self {
            login: auth.login.clone(),
            pass: auth.pass.clone(),
            cashout_id,
            external_id,
        })
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub(super) enum EronCode {
    Text(String),
    Number(u64),
}

impl std::fmt::Display for EronCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text(value) => std::fmt::Display::fmt(value, f),
            Self::Number(value) => std::fmt::Display::fmt(value, f),
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct EronTransferResponse {
    cashout_id: Option<EronCode>,
    #[serde(flatten)]
    error: EronError,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct EronGetResponse {
    pub cashout_status: Option<u8>,
    #[serde(flatten)]
    error: EronError,
    rejection_code: Option<EronCode>,
    pub rejection_reason: Option<String>,
    pub provider_external_reference: Option<Secret<String>>,
    // Bank details are retained only in the explicitly masked typed response.
    pub bank: Option<Secret<EronBank>>,
    cashout_id: Option<EronCode>,
}

impl TryFrom<&ResponseRouterData<EronGetResponse, EronGetRouterData>> for PayoutStatus {
    type Error = Report<ConnectorError>;

    fn try_from(
        value: &ResponseRouterData<EronGetResponse, EronGetRouterData>,
    ) -> Result<Self, Self::Error> {
        let response = &value.response;
        let http_code = value.http_code;
        let reversed = response
            .rejection_code
            .as_ref()
            .is_some_and(|code| code.to_string() == "826");
        match (response.cashout_status, reversed) {
            (Some(0 | 4 | 5), false) => Ok(Self::Pending),
            (Some(1), false) => Ok(Self::Success),
            (Some(2), false) => Ok(Self::Cancelled),
            (Some(3), true) => Ok(Self::Reversed),
            (Some(3), false) => Ok(Self::Failure),
            _ => Err(Report::new(crate::utils::response_handling_fail(
                http_code,
                "Eron returned an unknown or inconsistent cashout status; reconcile without overwriting stored state",
            ))),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub(super) struct EronError {
    pub code: Option<EronCode>,
    pub message: Option<String>,
    pub description: Option<String>,
    pub reason: Option<String>,
    pub reason_code: Option<EronCode>,
    pub details: Option<Secret<EronErrorDetails>>,
    pub error: Option<Box<Self>>,
}

/// Beneficiary bank information returned by cashout status retrieval.
/// The enclosing Secret masks this entire object in logs and typed responses.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct EronBank {
    code: Option<String>,
    name: Option<String>,
    branch: Option<String>,
    account: Option<String>,
    beneficiary_name: Option<String>,
}

impl hyperswitch_masking::SerializableSecret for EronBank {}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub(super) enum EronErrorDetails {
    // The documented error schema returns a nullable string.
    Text(String),
    // Retain compatibility with structured details without exposing their contents.
    Structured(serde_json::Value),
}

impl hyperswitch_masking::SerializableSecret for EronErrorDetails {}

/// Submission errors can be terminal only when Eron explicitly declined to
/// create the cashout. The same code during Get must not change payout state.
pub(super) struct EronSubmissionError(pub ErrorResponse);

impl From<EronSubmissionError> for ErrorResponse {
    fn from(value: EronSubmissionError) -> Self {
        let mut error = value.0;
        if error.status_code < 500
            && matches!(
                error.code.as_str(),
                "300"
                    | "302"
                    | "303"
                    | "401"
                    | "402"
                    | "502"
                    | "503"
                    | "504"
                    | "508"
                    | "514"
                    | "515"
                    | "518"
                    | "519"
                    | "524"
                    | "525"
                    | "526"
                    | "533"
                    | "538"
                    | "539"
                    | "540"
                    | "541"
                    | "542"
                    | "543"
                    | "566"
            )
        {
            error.attempt_status = Some(FlowStatus::Payout(PayoutStatus::Failure));
        } else {
            error.attempt_status = Some(FlowStatus::Payout(PayoutStatus::Pending));
        }
        // Duplicate 511, unknown codes and processing errors 537/703 remain
        // inconclusive. Never generate a fresh external_id to bypass a duplicate.
        error
    }
}

impl EronError {
    pub fn has_error(&self) -> bool {
        self.code.is_some() || self.error.is_some()
    }
}

pub(super) struct EronErrorResponse {
    pub error: EronError,
    pub status_code: u16,
}

impl From<EronErrorResponse> for ErrorResponse {
    fn from(value: EronErrorResponse) -> Self {
        let EronErrorResponse {
            error: response,
            status_code,
        } = value;
        let typed_connector_response = crate::connectors::macros::serialize_typed_connector_payload(
            &response,
            "typed_connector_response",
        );
        let error = response.error.as_deref().unwrap_or(&response);
        let message = error
            .message
            .as_ref()
            .or(error.description.as_ref())
            .cloned()
            .unwrap_or_else(|| "Eron returned an error".into());
        let reason = error.reason.clone();
        Self {
            status_code,
            code: error
                .code
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_else(|| "NO_ERROR_CODE".into()),
            message,
            reason: match (&error.reason_code, reason) {
                (Some(code), Some(reason)) => Some(format!("{code}: {reason}")),
                (_, reason) => reason,
            },
            // A transport/business error is not proof of failed funds movement.
            // In particular 511 is a duplicate that must be reconciled with Get.
            attempt_status: None,
            typed_connector_response,
            ..Default::default()
        }
    }
}

type EronTransferRouterData<T> =
    RouterDataV2<PayoutTransfer, PayoutFlowData, PayoutTransferRequest<T>, PayoutTransferResponse>;
type EronGetRouterData =
    RouterDataV2<PayoutGet, PayoutFlowData, PayoutGetRequest, PayoutGetResponse>;

impl<T: PaymentMethodDataTypes + Debug + Send + Sync + 'static + Serialize>
    TryFrom<EronPayoutsRouterData<EronTransferRouterData<T>, T>> for EronTransferRequest
{
    type Error = Report<IntegrationError>;
    fn try_from(
        value: EronPayoutsRouterData<EronTransferRouterData<T>, T>,
    ) -> Result<Self, Self::Error> {
        let auth = EronAuth::try_from(&value.router_data.connector_config)?;
        let money = &value.router_data.request.money;
        let major = domain_types::utils::convert_amount(value.connector.amount_converter, money)
            .attach_printable("Eron cashout amount must be an exact major-unit number")?;
        let amount = EronAmount::try_from((money, major))?;
        Self::try_from((
            &value.router_data.request,
            &auth,
            &value.router_data.resource_common_data,
            amount,
        ))
    }
}

impl<T: PaymentMethodDataTypes + Debug + Send + Sync + 'static + Serialize>
    TryFrom<EronPayoutsRouterData<EronGetRouterData, T>> for EronGetRequest
{
    type Error = Report<IntegrationError>;
    fn try_from(value: EronPayoutsRouterData<EronGetRouterData, T>) -> Result<Self, Self::Error> {
        let auth = EronAuth::try_from(&value.router_data.connector_config)?;
        Self::try_from((
            &value.router_data.request,
            &auth,
            &value.router_data.resource_common_data,
        ))
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<EronTransferResponse, Self>>
    for EronTransferRouterData<T>
{
    type Error = Report<ConnectorError>;
    fn try_from(
        value: ResponseRouterData<EronTransferResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            mut router_data,
            http_code,
        } = value;
        if response.error.has_error() {
            router_data.response =
                Err(EronSubmissionError(ErrorResponse::from(EronErrorResponse {
                    error: response.error,
                    status_code: http_code,
                }))
                .into());
            return Ok(router_data);
        }
        let id = response
            .cashout_id
            .as_ref()
            .map(ToString::to_string)
            .filter(|id| parse_positive_u64(id).is_some())
            .ok_or_else(|| {
                Report::new(crate::utils::response_handling_fail(
                    http_code,
                    "Eron accepted cashout response has no valid cashout_id",
                ))
            })?;
        router_data.response = Ok(PayoutTransferResponse {
            merchant_payout_id: router_data.request.merchant_payout_id.clone(),
            // Creation only acknowledges submission with a cashout_id; Get resolves its status.
            payout_status: PayoutStatus::Pending,
            connector_payout_id: Some(id),
            status_code: http_code,
        });
        Ok(router_data)
    }
}

impl TryFrom<ResponseRouterData<EronGetResponse, Self>> for EronGetRouterData {
    type Error = Report<ConnectorError>;
    fn try_from(value: ResponseRouterData<EronGetResponse, Self>) -> Result<Self, Self::Error> {
        if value.response.error.has_error() {
            let mut router_data = value.router_data;
            let mut error = ErrorResponse::from(EronErrorResponse {
                error: value.response.error,
                status_code: value.http_code,
            });
            error.connector_transaction_id = router_data.request.connector_payout_id.clone();
            router_data.response = Err(error);
            return Ok(router_data);
        }
        let status = PayoutStatus::try_from(&value)?;
        let connector_payout_id = match value.response.cashout_id.as_ref() {
            Some(id) => {
                let id = id.to_string();
                if parse_positive_u64(&id).is_none() {
                    return Err(Report::new(crate::utils::response_handling_fail(
                        value.http_code,
                        "Eron cashout status response contains an invalid cashout_id",
                    )));
                }
                Some(id)
            }
            None => value.router_data.request.connector_payout_id.clone(),
        };
        let ResponseRouterData {
            response,
            mut router_data,
            http_code,
        } = value;
        router_data.response = if matches!(status, PayoutStatus::Failure | PayoutStatus::Reversed) {
            Err(ErrorResponse {
                status_code: http_code,
                code: response
                    .rejection_code
                    .as_ref()
                    .map(ToString::to_string)
                    .unwrap_or_else(|| "NO_ERROR_CODE".into()),
                message: response
                    .rejection_reason
                    .as_ref()
                    .or(response.error.description.as_ref())
                    .cloned()
                    .unwrap_or_else(|| "Eron cashout rejected".into()),
                attempt_status: Some(FlowStatus::Payout(status)),
                connector_transaction_id: connector_payout_id,
                typed_connector_response:
                    crate::connectors::macros::serialize_typed_connector_payload(
                        &response,
                        "typed_connector_response",
                    ),
                ..Default::default()
            })
        } else {
            Ok(PayoutGetResponse {
                merchant_payout_id: router_data.request.merchant_payout_id.clone(),
                payout_status: status,
                connector_payout_id,
                status_code: http_code,
            })
        };
        Ok(router_data)
    }
}
