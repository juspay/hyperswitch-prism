use std::fmt::Debug;

use crate::types::ResponseRouterData;
use common_enums::{BankNames, PayoutStatus};
use common_utils::types::StringMajorUnit;
use domain_types::{
    connector_flow::{PayoutGet, PayoutTransfer},
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::PaymentMethodDataTypes,
    payouts::{
        payout_method_data::{Bank, PayoutMethodData},
        payouts_types::{
            PayoutFlowData, PayoutGetRequest, PayoutGetResponse, PayoutTransferRequest,
            PayoutTransferResponse,
        },
    },
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    utils::{convert_amount, get_unimplemented_payment_method_error_message},
};
use hyperswitch_masking::Secret;
use serde::{Deserialize, Serialize};

use super::GotymeSanlamPayoutsRouterData;

#[derive(Debug, Clone)]
pub struct GotymeSanlamAuthType {
    pub api_key: Secret<String>,
    pub profile_id: String,
    pub merchant_id: String,
    pub connector_id: String,
}

impl TryFrom<&ConnectorSpecificConfig> for GotymeSanlamAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::GotymeSanlam {
                api_key,
                profile_id,
                merchant_id,
                connector_id,
                ..
            } => Ok(Self {
                api_key: api_key.clone(),
                profile_id: profile_id.clone(),
                merchant_id: merchant_id.clone(),
                connector_id: connector_id.clone(),
            }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Ensure the GotymeSanlam connector config contains the API key, profile ID, merchant ID, and merchant connector ID.".to_string(),
                    ),
                    additional_context: Some(
                        "ConnectorSpecificConfig did not match the GotymeSanlam variant; received an unexpected config variant.".to_string(),
                    ),
                    doc_url: None,
                },
            }
            .into()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GotymeSanlamErrorResponse {
    pub error_code: Option<String>,
    pub error_title: Option<String>,
    pub error_message: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GotymeSanlamPayoutTransferPayload {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sa_id: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_number: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bank_name: Option<GotymeSanlamBankNames>,
    pub amount: StringMajorUnit,
    pub idempotency_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GotymeSanlamBankNames {
    Absa,
    AccessBank,
    Albaraka,
    ChinaConstructionBank,
    Discovery,
    EnlBank,
    FirstNationalBank,
    GotymeBank,
    HabibOverseas,
    HbzBank,
    Investec,
    JpMorganChase,
    MtnBanking,
    Olympus,
    OldMutual,
    PermanentBank,
    SocieteGenerale,
    StandardBank,
    StateBankOfIndia,
    Ubank,
    VbsMutualBank,
    BankZero,
    BidvestBank,
    BidvestBankAlliances,
    FbcFidelityBank,
    FinbondEpe,
    FinbondMutualBank,
    Ithala,
    PeoplesBankPepBank,
    PeoplesBank,
    PostBank,
    Nedbank,
    Capitec,
    CapitecBusiness,
    AfricanBank,
    AfricanBankBusiness,
    IciciBank,
    StandardCharteredBank,
    BankOfChina,
    BnpParibas,
    Citi,
    RoyalBankOfScotland,
    HsbcBank,
}

impl TryFrom<BankNames> for GotymeSanlamBankNames {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(bank: BankNames) -> Result<Self, Self::Error> {
        match bank {
            BankNames::Absa => Ok(Self::Absa),
            BankNames::AccessBank => Ok(Self::AccessBank),
            BankNames::Albaraka => Ok(Self::Albaraka),
            BankNames::ChinaConstructionBank => Ok(Self::ChinaConstructionBank),
            BankNames::Discovery => Ok(Self::Discovery),
            BankNames::EnlBank => Ok(Self::EnlBank),
            BankNames::FirstNationalBank => Ok(Self::FirstNationalBank),
            BankNames::GotymeBank => Ok(Self::GotymeBank),
            BankNames::HabibOverseas => Ok(Self::HabibOverseas),
            BankNames::HbzBank => Ok(Self::HbzBank),
            BankNames::Investec => Ok(Self::Investec),
            BankNames::JpMorganChase => Ok(Self::JpMorganChase),
            BankNames::MtnBanking => Ok(Self::MtnBanking),
            BankNames::Olympus => Ok(Self::Olympus),
            BankNames::OldMutual => Ok(Self::OldMutual),
            BankNames::PermanentBank => Ok(Self::PermanentBank),
            BankNames::SocieteGenerale => Ok(Self::SocieteGenerale),
            BankNames::StandardBank => Ok(Self::StandardBank),
            BankNames::StateBankOfIndia => Ok(Self::StateBankOfIndia),
            BankNames::Ubank => Ok(Self::Ubank),
            BankNames::VbsMutualBank => Ok(Self::VbsMutualBank),
            BankNames::BankZero => Ok(Self::BankZero),
            BankNames::BidvestBank => Ok(Self::BidvestBank),
            BankNames::BidvestBankAlliances => Ok(Self::BidvestBankAlliances),
            BankNames::FbcFidelityBank => Ok(Self::FbcFidelityBank),
            BankNames::FinbondEpe => Ok(Self::FinbondEpe),
            BankNames::FinbondMutualBank => Ok(Self::FinbondMutualBank),
            BankNames::Ithala => Ok(Self::Ithala),
            BankNames::PeoplesBankPepBank => Ok(Self::PeoplesBankPepBank),
            BankNames::PeoplesBank => Ok(Self::PeoplesBank),
            BankNames::PostBank => Ok(Self::PostBank),
            BankNames::Nedbank => Ok(Self::Nedbank),
            BankNames::Capitec => Ok(Self::Capitec),
            BankNames::CapitecBusiness => Ok(Self::CapitecBusiness),
            BankNames::AfricanBank => Ok(Self::AfricanBank),
            BankNames::AfricanBankBusiness => Ok(Self::AfricanBankBusiness),
            BankNames::IciciBank => Ok(Self::IciciBank),
            BankNames::StandardCharteredBank => Ok(Self::StandardCharteredBank),
            BankNames::BankOfChina => Ok(Self::BankOfChina),
            BankNames::BnpParibas => Ok(Self::BnpParibas),
            BankNames::Citi => Ok(Self::Citi),
            BankNames::RoyalBankOfScotland => Ok(Self::RoyalBankOfScotland),
            BankNames::HsbcBank => Ok(Self::HsbcBank),
            bank => Err(IntegrationError::NotSupported {
                message: format!("Invalid BankName for GotymeSanlam payout: {bank:?}"),
                connector: "GotymeSanlam",
                context: Default::default(),
            })?,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GotymeSanlamPayoutTransferRequest {
    pub profile_id: String,
    pub connector_id: String,
    pub connector_type: GotymeSanlamConnectorType,
    pub flow: GotymeSanlamPayoutFlow,
    pub payload: GotymeSanlamPayoutTransferPayload,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GotymeSanlamPayoutGetPayload {
    pub idempotency_key: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GotymeSanlamPayoutGetRequest {
    pub profile_id: String,
    pub connector_id: String,
    pub connector_type: GotymeSanlamConnectorType,
    pub flow: GotymeSanlamPayoutFlow,
    pub payload: GotymeSanlamPayoutGetPayload,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum GotymeSanlamConnectorType {
    Payout,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GotymeSanlamPayoutFlow {
    PayoutCreate,
    PayoutSync,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        GotymeSanlamPayoutsRouterData<
            RouterDataV2<
                PayoutTransfer,
                PayoutFlowData,
                PayoutTransferRequest<T>,
                PayoutTransferResponse,
            >,
            T,
        >,
    > for GotymeSanlamPayoutTransferRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: GotymeSanlamPayoutsRouterData<
            RouterDataV2<
                PayoutTransfer,
                PayoutFlowData,
                PayoutTransferRequest<T>,
                PayoutTransferResponse,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let amount = convert_amount(item.connector.amount_converter, &{
            #[expect(
                clippy::disallowed_methods,
                reason = "Temporary payout currency contract: gotyme-sanlam-transfer; see PR #2642"
            )]
            let legacy_money = common_utils::types::Money::from_minor_unit(
                item.router_data.request.money.amount(),
                item.router_data.request.destination_currency,
            );
            legacy_money
        })?;
        let payload = GotymeSanlamPayoutTransferPayload::try_from((&item.router_data, amount))?;
        let identifiers = GotymeSanlamAuthType::try_from(&item.router_data.connector_config)?;

        Ok(Self {
            profile_id: identifiers.profile_id.to_owned(),
            connector_id: identifiers.connector_id.to_owned(),
            connector_type: GotymeSanlamConnectorType::Payout,
            flow: GotymeSanlamPayoutFlow::PayoutCreate,
            payload,
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Send + Sync + 'static + Serialize>
    TryFrom<(
        &RouterDataV2<
            PayoutTransfer,
            PayoutFlowData,
            PayoutTransferRequest<T>,
            PayoutTransferResponse,
        >,
        StringMajorUnit,
    )> for GotymeSanlamPayoutTransferPayload
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        (req, amount): (
            &RouterDataV2<
                PayoutTransfer,
                PayoutFlowData,
                PayoutTransferRequest<T>,
                PayoutTransferResponse,
            >,
            StringMajorUnit,
        ),
    ) -> Result<Self, Self::Error> {
        let idempotency_key = req
            .resource_common_data
            .merchant_request_id
            .clone()
            .ok_or(IntegrationError::MissingRequiredField {
            field_name: "merchant_request_id",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "GotymeSanlam payout transfer requires a valid idempotency key to be sent in payout transfer call"
                        .to_string(),
                ),
                suggested_action: Some(
                    "Pass a valid idempotency key as merchant_request_id".to_string(),
                ),
                doc_url: None,
            },
        })?;

        match req.request.payout_method_data.as_ref() {
            Some(PayoutMethodData::Bank(Bank::Payshap(payshap))) => {
                let bank_name = payshap
                    .bank_name
                    .map(GotymeSanlamBankNames::try_from)
                    .transpose()?;

                Ok(Self {
                    account_name: payshap.account_holder_name.clone(),
                    sa_id: None,
                    account_number: Some(payshap.bank_account_number.clone()),
                    bank_name,
                    amount,
                    idempotency_key: idempotency_key.clone(),
                    description: req.resource_common_data.description.clone(),
                })
            }
            Some(PayoutMethodData::Bank(Bank::PayshapProxy(payshap_proxy))) => {
                let sa_id = payshap_proxy
                    .shap_id
                    .as_ref()
                    .ok_or(IntegrationError::MissingRequiredField {
                        field_name: "shap_id",
                        context: IntegrationErrorContext {
                            additional_context: Some(
                                "GotymeSanlam payout transfer with payshap_proxy requires a valid shap_id to be sent in payout transfer call"
                                    .to_string(),
                            ),
                            suggested_action: Some(
                                "Pass a valid shap_id as part of the payshap_proxy payout method data"
                                    .to_string(),
                            ),
                            doc_url: None,
                        },
                    })?
                    .to_owned();

                Ok(Self {
                    account_name: None,
                    sa_id: Some(sa_id),
                    account_number: None,
                    bank_name: None,
                    amount,
                    idempotency_key,
                    description: req.resource_common_data.description.clone(),
                })
            }
            Some(
                PayoutMethodData::Card(_)
                | PayoutMethodData::Bank(_)
                | PayoutMethodData::Wallet(_)
                | PayoutMethodData::BankRedirect(_)
                | PayoutMethodData::Passthrough(_)
                | PayoutMethodData::GiftCard(_)
                | PayoutMethodData::LocalBankTransfer(_)
            ) => Err(IntegrationError::NotSupported {
                message: get_unimplemented_payment_method_error_message("GotymeSanlam"),
                connector: "GotymeSanlam",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "GotymeSanlam payout transfer does not support the provided payout method data variant"
                            .to_string(),
                    ),
                    suggested_action: Some(
                        "Provide either `payshap` or `payshap_proxy` as payout method data"
                            .to_string(),
                    ),
                    doc_url: None,
                },
            })?,
            None => Err(IntegrationError::MissingRequiredField {
                field_name: "payout_method_data",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "GotymeSanlam payout transfer requires PayShap payout method data"
                            .to_string(),
                    ),
                    suggested_action: Some(
                        "Provide either `payshap` or `payshap_proxy` as payout method data"
                            .to_string(),
                    ),
                    doc_url: None,
                },
            })?,
        }
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        GotymeSanlamPayoutsRouterData<
            RouterDataV2<PayoutGet, PayoutFlowData, PayoutGetRequest, PayoutGetResponse>,
            T,
        >,
    > for GotymeSanlamPayoutGetRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: GotymeSanlamPayoutsRouterData<
            RouterDataV2<PayoutGet, PayoutFlowData, PayoutGetRequest, PayoutGetResponse>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let req = &item.router_data;
        let identifiers = GotymeSanlamAuthType::try_from(&req.connector_config)?;
        let idempotency_key = req
            .resource_common_data
            .merchant_request_id
            .clone()
            .ok_or(IntegrationError::MissingRequiredField {
            field_name: "merchant_request_id",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "GotymeSanlam payout get requires the idempotency key sent in payout transfer call"
                        .to_string(),
                ),
                suggested_action: Some(
                    "Pass the transfer idempotency key as merchant_request_id".to_string(),
                ),
                doc_url: None,
            },
        })?;

        Ok(Self {
            profile_id: identifiers.profile_id,
            connector_id: identifiers.connector_id,
            connector_type: GotymeSanlamConnectorType::Payout,
            flow: GotymeSanlamPayoutFlow::PayoutSync,
            payload: GotymeSanlamPayoutGetPayload { idempotency_key },
        })
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum GotymeSanlamPayoutStatus {
    Pending,
    Successful,
    Failed,
    Reversed,
}

impl From<GotymeSanlamPayoutStatus> for PayoutStatus {
    fn from(status: GotymeSanlamPayoutStatus) -> Self {
        match status {
            GotymeSanlamPayoutStatus::Pending => Self::Initiated,
            GotymeSanlamPayoutStatus::Successful => Self::Success,
            GotymeSanlamPayoutStatus::Failed => Self::Failure,
            GotymeSanlamPayoutStatus::Reversed => Self::Reversed,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GotymeSanlamPayoutResponse {
    pub id: Option<String>,
    pub idempotency_key: String,
    pub status: GotymeSanlamPayoutStatus,
    pub created_at: Option<String>,
    pub payment_processor_txn_id: Option<String>,
    pub reason: Option<GotymeSanlamPayoutReason>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GotymeSanlamPayoutReason {
    pub error_code: Option<String>,
    pub error_title: Option<String>,
    pub error_message: Option<String>,
}

fn get_error_response_from_reason(
    reason: GotymeSanlamPayoutReason,
    status_code: u16,
    payout_status: PayoutStatus,
    connector_transaction_id: Option<String>,
) -> ErrorResponse {
    ErrorResponse {
        status_code,
        code: reason
            .error_code
            .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string()),
        message: reason
            .error_message
            .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string()),
        reason: None,
        attempt_status: Some(FlowStatus::Payout(payout_status)),
        connector_transaction_id,
        network_decline_code: None,
        network_advice_code: None,
        network_error_message: None,
        typed_connector_response: None,
        raw_connector_response: None,
        raw_connector_request: None,
        typed_connector_request: None,
    }
}

impl<T: PaymentMethodDataTypes + Debug + Send + Sync + 'static + Serialize>
    TryFrom<ResponseRouterData<GotymeSanlamPayoutResponse, Self>>
    for RouterDataV2<
        PayoutTransfer,
        PayoutFlowData,
        PayoutTransferRequest<T>,
        PayoutTransferResponse,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<GotymeSanlamPayoutResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let payout_status = PayoutStatus::from(item.response.status);
        let connector_payout_id = item.response.payment_processor_txn_id.clone();
        let response = match item.response.reason {
            Some(reason) => Err(get_error_response_from_reason(
                reason,
                item.http_code,
                payout_status,
                connector_payout_id.clone(),
            )),
            None => Ok(PayoutTransferResponse {
                merchant_payout_id: item.router_data.request.merchant_payout_id.clone(),
                payout_status,
                connector_payout_id,
                status_code: item.http_code,
            }),
        };

        Ok(Self {
            response,
            ..item.router_data
        })
    }
}

impl TryFrom<ResponseRouterData<GotymeSanlamPayoutResponse, Self>>
    for RouterDataV2<PayoutGet, PayoutFlowData, PayoutGetRequest, PayoutGetResponse>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<GotymeSanlamPayoutResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let payout_status = PayoutStatus::from(item.response.status);
        let connector_payout_id = item.response.payment_processor_txn_id.clone();
        let response = match item.response.reason {
            Some(reason) => Err(get_error_response_from_reason(
                reason,
                item.http_code,
                payout_status,
                connector_payout_id.clone(),
            )),
            None => Ok(PayoutGetResponse {
                merchant_payout_id: item.router_data.request.merchant_payout_id.clone(),
                payout_status,
                connector_payout_id,
                status_code: item.http_code,
            }),
        };

        Ok(Self {
            response,
            ..item.router_data
        })
    }
}
