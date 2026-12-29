use super::ForteRouterData;
use common_enums::enums;
use common_enums::BankType;
use common_utils::types::FloatMajorUnit;
use domain_types::{
    connector_flow::{Authorize, Capture, Refund, Void},
    connector_types::{
        PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData, PaymentsCaptureData,
        PaymentsResponseData, PaymentsSyncData, RefundFlowData, RefundSyncData, RefundsData,
        RefundsResponseData, ResponseId,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::{
        BankDebitData, PaymentMethodData, PaymentMethodDataTypes, RawCardNumber,
    },
    router_data::ConnectorSpecificConfig,
    router_data_v2::RouterDataV2,
    utils,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeOptionInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use crate::types::ResponseRouterData;

mod common;
mod psync;
mod refund;
mod rsync;
mod void;

pub use common::*;
pub use psync::*;
pub use refund::*;
pub use rsync::*;
pub use void::*;

const CAPTURE: &str = "capture";

impl TryFrom<&Option<serde_json::Value>> for ForteMeta {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(connector_metadata: &Option<serde_json::Value>) -> Result<Self, Self::Error> {
        let config_data = crate::utils::to_connector_meta(connector_metadata.clone())?;
        Ok(config_data)
    }
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum FortePaymentMethod<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    Card(Card<T>),
    Echeck(ForteEcheckWrapper),
}

#[derive(Debug, Serialize)]
pub struct ForteEcheckWrapper {
    echeck: ForteEcheck,
}

#[derive(Debug, Serialize)]
pub struct FortePaymentsRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    action: ForteAction,
    authorization_amount: FloatMajorUnit,
    billing_address: BillingAddress,
    #[serde(flatten)]
    payment_method: FortePaymentMethod<T>,
}

#[derive(Debug, Serialize)]
pub struct Card<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize> {
    card_type: ForteCardType,
    name_on_card: Secret<String>,
    account_number: RawCardNumber<T>,
    expire_month: Secret<String>,
    expire_year: Secret<String>,
    card_verification_value: Secret<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForteCardType {
    Visa,
    MasterCard,
    Amex,
    Discover,
    DinersClub,
    Jcb,
}

#[derive(Debug, Serialize)]
pub struct ForteEcheck {
    sec_code: ForteSecCode,
    account_type: ForteBankType,
    routing_number: Secret<String>,
    account_number: Secret<String>,
    account_holder: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub enum ForteBankType {
    Checking,
    Savings,
}

impl TryFrom<BankType> for ForteBankType {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(bank: BankType) -> Result<Self, Self::Error> {
        match bank {
            BankType::Checking => Ok(Self::Checking),
            BankType::Savings => Ok(Self::Savings),
            BankType::Bond
            | BankType::Transmission
            | BankType::Current
            | BankType::SubscriptionShare
            | BankType::Salary
            | BankType::Payment => Err(IntegrationError::NotSupported {
                message: format!("Bank type {bank:?} is not supported by Forte"),
                connector: "forte",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Use `BankType::Checking` or `BankType::Savings`".to_owned(),
                    ),
                    doc_url: None,
                    additional_context: Some(format!(
                        "Received BankType::{bank:?}, which does not map to any supported ACH payments account type. Only `Checking` and `Savings` are accepted for Forte ACH payments."
                    ),),
                },
            })?
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum ForteSecCode {
    WEB,
    PPD,
    TEL,
    CCD,
}

impl TryFrom<utils::CardIssuer> for ForteCardType {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(issuer: utils::CardIssuer) -> Result<Self, Self::Error> {
        match issuer {
            utils::CardIssuer::AmericanExpress => Ok(Self::Amex),
            utils::CardIssuer::Master => Ok(Self::MasterCard),
            utils::CardIssuer::Discover => Ok(Self::Discover),
            utils::CardIssuer::Visa => Ok(Self::Visa),
            utils::CardIssuer::DinersClub => Ok(Self::DinersClub),
            utils::CardIssuer::JCB => Ok(Self::Jcb),
            _ => Err(error_stack::report!(IntegrationError::NotSupported {
                message: utils::get_unimplemented_payment_method_error_message("Forte"),
                connector: "forte",
                context: Default::default(),
            })),
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ForteRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for FortePaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: ForteRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        if item.router_data.request.currency != enums::Currency::USD {
            return Err(IntegrationError::NotSupported {
                message: "Only USD currency is supported by Forte".to_string(),
                connector: "Forte",
                context: Default::default(),
            }
            .into());
        }
        match item.router_data.request.payment_method_data {
            PaymentMethodData::Card(ref ccard) => {
                let action = match item.router_data.request.is_auto_capture() {
                    true => ForteAction::Sale,
                    false => ForteAction::Authorize
};
                let card_number = ccard.card_number.peek();
                let card_issuer = utils::get_card_issuer(card_number)?;
                let card_type = ForteCardType::try_from(card_issuer)?;
                let address = item
                    .router_data
                    .resource_common_data
                    .get_billing_address()?;
                let card = Card {
                    card_type,
                    name_on_card: item
                        .router_data
                        .resource_common_data
                        .get_billing_full_name()?,
                    account_number: ccard.card_number.clone(),
                    expire_month: ccard.card_exp_month.clone(),
                    expire_year: ccard.card_exp_year.clone(),
                    card_verification_value: ccard.card_cvc.clone()
};
                let first_name = address.get_first_name()?;
                let billing_address = BillingAddress {
                    first_name: first_name.clone(),
                    last_name: address.get_last_name().unwrap_or(first_name).clone()
};
                let authorization_amount = item
                    .connector
                    .amount_converter
                    .convert(&item.router_data.request.money)
                    .change_context(IntegrationError::RequestEncodingFailed { context: Default::default() })?;
                Ok(Self {
                    action,
                    authorization_amount,
                    billing_address,
                    payment_method: FortePaymentMethod::Card(card)
})
            }
            PaymentMethodData::BankDebit(ref bank_debit_data) => match bank_debit_data {
                BankDebitData::AchBankDebit {
                    account_number,
                    routing_number,
                    bank_account_holder_name,
                    bank_type,
                    ..
                } => {
                    let action = match item.router_data.request.is_auto_capture() {
                        true => ForteAction::Sale,
                        false => ForteAction::Authorize
};

                    let account_holder = bank_account_holder_name
                        .clone()
                        .or(item
                            .router_data
                            .resource_common_data
                            .get_billing_full_name()
                            .ok())
                        .ok_or(IntegrationError::MissingRequiredField {
                            field_name: "bank_account_holder_name",
                context: Default::default()
                        })?;

                    let account_type = ForteBankType::try_from(bank_type.unwrap_or(BankType::Checking))?;

                    let echeck = ForteEcheck {
                        sec_code: ForteSecCode::WEB,
                        account_type,
                        routing_number: routing_number.clone(),
                        account_number: account_number.clone(),
                        account_holder
};

                    let address = item
                        .router_data
                        .resource_common_data
                        .get_billing_address()?;
                    let first_name = address.get_first_name()?;
                    let billing_address = BillingAddress {
                        first_name: first_name.clone(),
                        last_name: address.get_last_name().unwrap_or(first_name).clone()
};

                    let authorization_amount = item
                        .connector
                        .amount_converter
                        .convert(&item.router_data.request.money)
                        .change_context(IntegrationError::RequestEncodingFailed { context: Default::default() })?;

                    Ok(Self {
                        action,
                        authorization_amount,
                        billing_address,
                        payment_method: FortePaymentMethod::Echeck(ForteEcheckWrapper { echeck })
})
                }
                BankDebitData::SepaBankDebit { .. } => {
                    Err(error_stack::report!(IntegrationError::NotSupported {
                        message: "SEPA bank debit is not supported by Forte. Only ACH (US) bank debits are supported.".to_string(),
                        connector: "forte",
                        context: Default::default(),
                    }))?
                }
                BankDebitData::BecsBankDebit { .. } => {
                    Err(error_stack::report!(IntegrationError::NotSupported {
                        message: "BECS bank debit is not supported by Forte. Only ACH (US) bank debits are supported.".to_string(),
                        connector: "forte",
                        context: Default::default(),
                    }))?
                }
                BankDebitData::BacsBankDebit { .. } => {
                    Err(error_stack::report!(IntegrationError::NotSupported {
                        message: "BACS bank debit is not supported by Forte. Only ACH (US) bank debits are supported.".to_string(),
                        connector: "forte",
                        context: Default::default(),
                    }))?
                }
                BankDebitData::EftBankDebit { .. } => {
                    Err(error_stack::report!(IntegrationError::NotSupported {
                        message: "EFT bank debit is not supported by Forte. Only ACH (US) bank debits are supported.".to_string(),
                        connector: "forte",
                        context: Default::default(),
                    }))?
                }
                BankDebitData::SepaGuaranteedBankDebit { .. } => {
                    Err(error_stack::report!(IntegrationError::NotSupported {
                        message: "SEPA Guaranteed bank debit is not supported by Forte. Only ACH (US) bank debits are supported.".to_string(),
                        connector: "forte",
                        context: Default::default(),
                    }))?
                }
            },
            PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::Wallet(_)
            | PaymentMethodData::PayLater(_)
            | PaymentMethodData::BankRedirect(_)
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
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_) => {
                Err(IntegrationError::NotImplemented(utils::get_unimplemented_payment_method_error_message("Forte") , Default::default()))?
            }
        }
    }
}

fn get_status(response_code: ForteResponseCode, action: ForteAction) -> enums::AttemptStatus {
    match response_code {
        ForteResponseCode::A01 => match action {
            ForteAction::Authorize => enums::AttemptStatus::Authorized,
            ForteAction::Sale => enums::AttemptStatus::Pending,
            ForteAction::Verify | ForteAction::Capture => enums::AttemptStatus::Charged,
        },
        ForteResponseCode::A05 | ForteResponseCode::A06 => enums::AttemptStatus::Pending,
        _ => enums::AttemptStatus::Failure,
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct FortePaymentsResponse {
    pub transaction_id: String,
    pub location_id: Secret<String>,
    pub action: ForteAction,
    pub authorization_amount: Option<FloatMajorUnit>,
    pub authorization_code: String,
    pub entered_by: String,
    pub billing_address: Option<BillingAddress>,
    pub card: Option<CardResponse>,
    pub echeck: Option<EcheckResponse>,
    pub response: ResponseStatus,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ForteMeta {
    pub auth_id: String,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<FortePaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<FortePaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response_code = item.response.response.response_code;
        let action = item.response.action;
        let transaction_id = &item.response.transaction_id;
        Ok(Self {
            resource_common_data: PaymentFlowData {
                status: get_status(response_code, action),
                ..item.router_data.resource_common_data
            },
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(transaction_id.to_string()),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: Some(serde_json::json!(ForteMeta {
                    auth_id: item.response.authorization_code
                })),
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(transaction_id.to_string()),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            ..item.router_data
        })
    }
}

// Capture

#[derive(Debug, Serialize)]
pub struct ForteCaptureRequest {
    action: String,
    transaction_id: String,
    authorization_code: String,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ForteRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for ForteCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: ForteRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let amount_authorized = item
            .router_data
            .resource_common_data
            .capturable_money
            .map(|amount| amount.amount())
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "amount",
                context: Default::default(),
            })?;

        if item.router_data.request.capture_money.amount() != amount_authorized {
            return Err(IntegrationError::NotSupported {
                message: "Forte only supports full captures.".to_string(),
                connector: "Forte",
                context: Default::default(),
            }
            .into());
        }

        let trn_id = item
            .router_data
            .request
            .connector_transaction_id
            .clone()
            .get_connector_transaction_id()
            .change_context(
                HsInterfacesConnectorRequestError::MissingConnectorTransactionID {
                    context: Default::default(),
                },
            )?;
        let connector_auth_id: ForteMeta = ForteMeta::try_from(
            &item
                .router_data
                .resource_common_data
                .connector_feature_data
                .as_ref()
                .map(|s| s.peek().clone()),
        )?;
        let auth_code = connector_auth_id.auth_id;
        Ok(Self {
            action: CAPTURE.to_string(),
            transaction_id: trn_id,
            authorization_code: auth_code,
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CaptureResponseStatus {
    pub environment: String,
    pub response_type: String,
    pub response_code: ForteResponseCode,
    pub response_desc: String,
    pub authorization_code: String,
}
// Capture Response
#[derive(Debug, Deserialize, Serialize)]
pub struct ForteCaptureResponse {
    pub transaction_id: String,
    pub original_transaction_id: String,
    pub entered_by: String,
    pub authorization_code: String,
    pub response: CaptureResponseStatus,
}

impl<F, T> TryFrom<ResponseRouterData<ForteCaptureResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, T, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<ForteCaptureResponse, Self>) -> Result<Self, Self::Error> {
        let transaction_id = &item.response.transaction_id;
        Ok(Self {
            resource_common_data: PaymentFlowData {
                status: enums::AttemptStatus::from(item.response.response.response_code),
                ..item.router_data.resource_common_data
            },
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(transaction_id.clone()),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: Some(serde_json::json!(ForteMeta {
                    auth_id: item.response.authorization_code
                })),
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(item.response.transaction_id.to_string()),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            ..item.router_data
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ErrorResponseStatus {
    pub environment: String,
    pub response_type: Option<String>,
    pub response_code: Option<String>,
    pub response_desc: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ForteErrorResponse {
    pub response: Option<ErrorResponseStatus>,
}
