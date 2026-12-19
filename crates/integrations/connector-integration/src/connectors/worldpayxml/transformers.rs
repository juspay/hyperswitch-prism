use std::fmt::Debug;

use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD_ENGINE, Engine};
use common_enums::{AttemptStatus, CaptureMethod, RefundStatus};
use common_utils::{
    errors::CustomResult,
    pii::SecretSerdeValue,
    types::{MinorUnit, MinorUnitForConnector, Money, StringMinorUnitForConnector},
};
use domain_types::{
    connector_flow::{
        Authorize, Capture, PSync, PreAuthenticate, RSync, Refund, RepeatPayment, SetupMandate,
        Void, VoidPC,
    },
    connector_types::{
        ContinueRedirectionResponse, CustomerInfo, DisputeWebhookDetailsResponse,
        DisputeWebhookReference, EventContext, EventType, MandateReference, MandateReferenceId,
        PaymentFlowData, PaymentVoidData, PaymentWebhookReference, PaymentsAuthorizeData,
        PaymentsCancelPostCaptureData, PaymentsCaptureData, PaymentsPreAuthenticateData,
        PaymentsResponseData, PaymentsSyncData, PayoutWebhookDetailsResponse,
        PayoutWebhookReference, RawConnectorStatus, RecipientAccount, RecipientBankAccount,
        RecipientDetails, RefundFlowData, RefundSyncData, RefundWebhookDetailsResponse,
        RefundWebhookReference, RefundsData, RefundsResponseData, RepeatPaymentData, ResponseId,
        SenderAddress, SenderDetails, SetupMandateRequestData, WebhookDetailsResponse,
        WebhookResourceReference,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext, WebhookError},
    payment_method_data::{
        Card, GpayTokenizationData, PaymentMethodData, PaymentMethodDataTypes, WalletData,
        WalletProxyData,
    },
    router_data::{
        AdditionalPaymentMethodConnectorResponse, ConnectorResponseData, ConnectorSpecificConfig,
        ErrorResponse, FlowStatus,
    },
    router_data_v2::RouterDataV2,
    router_response_types::{RedirectForm, Response},
};
use error_stack::{Report, ResultExt};
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::Serialize;

use super::{
    requests::{self, WorldpayxmlAction},
    responses::{self, WorldpayxmlLastEvent},
    WorldpayxmlRouterData,
};
use crate::{types::ResponseRouterData, utils};

mod common;
mod psync;
mod refund;
mod rsync;
mod void;

pub use common::*;
use rsync::*;

const WORLDPAYXML_FUNDING_CATEGORY: &str = "PULL_FROM_CARD";
const WORLDPAYXML_ACCOUNT_TYPE_BANK_ROUTING: &str = "01";
const WORLDPAYXML_ACCOUNT_TYPE_IBAN: &str = "02";
const WORLDPAYXML_ACCOUNT_TYPE_CARD: &str = "03";
const WORLDPAYXML_ACCOUNT_TYPE_EMAIL: &str = "04";
const WORLDPAYXML_ACCOUNT_TYPE_PHONE: &str = "05";
const WORLDPAYXML_ACCOUNT_TYPE_BANK_BIC: &str = "06";
const WORLDPAYXML_ACCOUNT_TYPE_WALLET: &str = "07";
const WORLDPAYXML_ACCOUNT_TYPE_SOCIAL: &str = "08";

impl From<&common_enums::TransactionStatus> for requests::WorldpayxmlTransactionStatus {
    fn from(status: &common_enums::TransactionStatus) -> Self {
        match status {
            common_enums::TransactionStatus::Success => Self::Success,
            common_enums::TransactionStatus::Failure => Self::Failure,
            common_enums::TransactionStatus::VerificationNotPerformed => {
                Self::VerificationNotPerformed
            }
            common_enums::TransactionStatus::NotVerified => Self::NotVerified,
            common_enums::TransactionStatus::Rejected => Self::Rejected,
            common_enums::TransactionStatus::ChallengeRequired => Self::ChallengeRequired,
            common_enums::TransactionStatus::ChallengeRequiredDecoupledAuthentication => {
                Self::ChallengeRequiredDecoupledAuthentication
            }
            common_enums::TransactionStatus::InformationOnly => Self::InformationOnly,
            common_enums::TransactionStatus::SecurePaymentConfirmationRequired => {
                Self::SecurePaymentConfirmationRequired
            }
        }
    }
}

impl From<Option<common_enums::MitCategory>> for requests::WorldpayxmlMandateType {
    fn from(mit_category: Option<common_enums::MitCategory>) -> Self {
        match mit_category {
            Some(common_enums::MitCategory::Installment) => Self::Instalment,
            Some(
                common_enums::MitCategory::Recurring | common_enums::MitCategory::Subscription,
            ) => Self::Recurring,
            Some(common_enums::MitCategory::Unscheduled)
            | Some(common_enums::MitCategory::Resubmission)
            | None => Self::Unscheduled,
        }
    }
}

pub(crate) fn parse_worldpayxml_challenge_return(
    redirect_response: Option<&ContinueRedirectionResponse>,
) -> Option<responses::WorldpayxmlRedirectionResponse> {
    redirect_response
        .and_then(|redirect| redirect.payload.as_ref())
        .and_then(|payload| serde_json::from_value(payload.peek().clone()).ok())
}

fn parse_worldpayxml_ddc_return(
    redirect_response: Option<&ContinueRedirectionResponse>,
) -> Option<responses::WorldpayxmlDdcRedirectResponse> {
    redirect_response
        .and_then(|redirect| redirect.payload.as_ref())
        .and_then(|payload| serde_json::from_value(payload.peek().clone()).ok())
}

/// Worldpay pins a 3DS challenge to the machine that issued it; the `machine` cookie captured
/// from the challenge response must be replayed on the completion leg.
pub(crate) fn get_worldpayxml_cookie(
    connector_feature_data: Option<&SecretSerdeValue>,
) -> Result<String, IntegrationError> {
    connector_feature_data
        .and_then(|data| data.peek().get("cookie"))
        .and_then(|value| value.as_str())
        .map(|cookie| cookie.to_string())
        .ok_or(IntegrationError::MissingRequiredField {
            field_name: "connector_feature_data.cookie",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "the machine cookie captured on the challenge leg was not persisted"
                        .to_string(),
                ),
                suggested_action: Some(
                    "replay the connector metadata from the challenge response on the completion call"
                        .to_string(),
                ),
                doc_url: None,
            },
        })
}

impl From<Secret<time::Date>> for requests::WorldpayxmlBirthDate {
    fn from(date_of_birth: Secret<time::Date>) -> Self {
        let date = date_of_birth.expose();
        Self {
            date: requests::WorldpayxmlFundingDate {
                day_of_month: Secret::new(date.day().to_string()),
                month: Secret::new(u8::from(date.month()).to_string()),
                year: Secret::new(date.year().to_string()),
            },
        }
    }
}

impl requests::WorldpayxmlFundingTransactionType {
    pub fn code(&self) -> &'static str {
        match self {
            Self::CreditCardBillRepayment => "CR",
            Self::GiftCardPurchase => "GP",
            Self::GiftCardPurchaseForAnother => "GO",
            Self::NonReloadablePrepaidCard => "PC",
            Self::ReloadablePrepaidCardOrAccount => "TP",
            Self::GamingChipsPurchase => "GC",
            Self::GamingStoredValueWallet => "GS",
            Self::GamingStagedDigitalWallet => "GW",
            Self::LiquidAndCryptoAssetsPurchase => "LC",
            Self::LiquidAndCryptoStoredValueWalletLoad => "LS",
            Self::StoredValueDigitalWalletLoad => "SW",
            Self::StoredValueDigitalWalletLoadNonSecurities => "WV",
            Self::SecuritiesStoredValueDigitalWalletLoad => "WO",
            Self::SecuritiesStagedDigitalWalletLoad => "WH",
            Self::SingleMerchantWalletLoad => "WS",
            Self::DebitCardLoad => "FC",
            Self::TransferToOwnDebitAccount => "TA",
            Self::FundsTransferMeToMe => "FM",
            Self::AccountToAccount => "AA",
            Self::BackToBackP2pWithoutWallet => "PB",
            Self::BackToBackP2pWithWallet => "PN",
            Self::AgentCashOut => "AC",
            Self::StagedDigitalWalletLoad => "WA",
            Self::StagedDigitalWalletPurchase => "WP",
            Self::BackToBackCardPurchase => "BB",
            Self::PayrollDisbursementFunding => "PD",
            Self::BusinessToConsumerDisbursement => "BD",
            Self::BusinessToBusinessInvoicePayment => "BT",
        }
    }
}

impl requests::WorldpayxmlPaymentPurpose {
    pub fn code(&self) -> &'static str {
        match self {
            Self::FamilySupport => "00",
            Self::RegularLabourTransfers => "01",
            Self::TravelAndTourism => "02",
            Self::Education => "03",
            Self::HospitalisationAndMedicalTreatment => "04",
            Self::EmergencyNeed => "05",
            Self::Savings => "06",
            Self::Gifts => "07",
            Self::Other => "08",
            Self::Salary => "09",
            Self::CrowdLending => "10",
            Self::CryptoCurrency => "11",
            Self::HighRiskSecurities => "16",
        }
    }
}

fn parse_worldpayxml_funding_transaction_type(
    raw: &str,
) -> Result<requests::WorldpayxmlFundingTransactionType, Report<IntegrationError>> {
    serde_json::from_value(serde_json::Value::String(raw.to_owned())).change_context(
        IntegrationError::InvalidConnectorConfig {
            config: "additional_connector_details.funding_transaction_type",
            context: IntegrationErrorContext {
                additional_context: Some(format!("unknown funding transaction type {raw}")),
                suggested_action: Some(
                    "send a supported worldpayxml funding transaction type".to_string(),
                ),
                doc_url: None,
            },
        },
    )
}

fn parse_worldpayxml_payment_purpose(
    raw: &str,
) -> Result<requests::WorldpayxmlPaymentPurpose, Report<IntegrationError>> {
    serde_json::from_value(serde_json::Value::String(raw.to_owned())).change_context(
        IntegrationError::InvalidConnectorConfig {
            config: "purpose_of_payment",
            context: IntegrationErrorContext {
                additional_context: Some(format!("unknown payment purpose {raw}")),
                suggested_action: Some("send a supported worldpayxml payment purpose".to_string()),
                doc_url: None,
            },
        },
    )
}

fn get_worldpayxml_account_reference(
    account: &RecipientAccount,
) -> Result<requests::WorldpayxmlAccountReference, Report<IntegrationError>> {
    let (account_type, value) = match account {
        RecipientAccount::BankAccount(bank_account) => match bank_account {
            RecipientBankAccount::Iban { iban } => (WORLDPAYXML_ACCOUNT_TYPE_IBAN, iban.clone()),
            RecipientBankAccount::RoutingNumber {
                account_number,
                routing_number,
            } => (
                WORLDPAYXML_ACCOUNT_TYPE_BANK_ROUTING,
                Secret::new(format!(
                    "{}+{}",
                    account_number.peek(),
                    routing_number.peek()
                )),
            ),
            RecipientBankAccount::Bic {
                account_number,
                bic,
            } => (
                WORLDPAYXML_ACCOUNT_TYPE_BANK_BIC,
                Secret::new(format!("{}+{}", account_number.peek(), bic.peek())),
            ),
            RecipientBankAccount::AccountNumber { account_number } => {
                (WORLDPAYXML_ACCOUNT_TYPE_CARD, account_number.clone())
            }
            RecipientBankAccount::TruncatedPan { .. } => {
                Err(error_stack::report!(IntegrationError::NotSupported {
                    message: "a truncated PAN as a recipient account identifier".to_string(),
                    connector: "Worldpayxml",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "worldpayxml funds transfer needs a full recipient account identifier"
                                .to_string(),
                        ),
                        suggested_action: Some(
                            "send the recipient account as a full PAN, IBAN, or account number"
                                .to_string(),
                        ),
                        doc_url: None,
                    },
                }))?
            }
        },
        RecipientAccount::Card { card_number } => (
            WORLDPAYXML_ACCOUNT_TYPE_CARD,
            Secret::new(card_number.get_card_no()),
        ),
        RecipientAccount::Email { email } => (
            WORLDPAYXML_ACCOUNT_TYPE_EMAIL,
            Secret::new(email.peek().to_string()),
        ),
        RecipientAccount::Phone { phone_number } => {
            (WORLDPAYXML_ACCOUNT_TYPE_PHONE, phone_number.clone())
        }
        RecipientAccount::Wallet { wallet_id } => {
            (WORLDPAYXML_ACCOUNT_TYPE_WALLET, wallet_id.clone())
        }
        RecipientAccount::SocialNetwork { social_network_id } => {
            (WORLDPAYXML_ACCOUNT_TYPE_SOCIAL, social_network_id.clone())
        }
    };

    Ok(requests::WorldpayxmlAccountReference {
        account_type: account_type.to_string(),
        value,
    })
}

fn build_worldpayxml_recipient_party(
    recipient_details: Option<&RecipientDetails>,
    business_country: Option<common_enums::CountryAlpha2>,
) -> Result<requests::WorldpayxmlFundingParty, Report<IntegrationError>> {
    let recipient_details =
        recipient_details.ok_or_else(utils::missing_field_err("recipient_details"))?;

    let address = recipient_details
        .address
        .as_ref()
        .ok_or_else(utils::missing_field_err("recipient_details.address"))?;
    let country = *address.get_country()?;

    let account_reference = recipient_details
        .account
        .as_ref()
        .ok_or_else(utils::missing_field_err("recipient_details.account"))
        .and_then(get_worldpayxml_account_reference)?;

    Ok(requests::WorldpayxmlFundingParty {
        party_type: requests::WorldpayxmlFundingPartyType::Recipient,
        account_reference,
        full_name: requests::WorldpayxmlFullName {
            first: address.get_first_name()?.clone(),
            middle: None,
            last: address.get_last_name()?.clone(),
        },
        funding_address: requests::WorldpayxmlFundingAddress {
            address1: address.get_line1()?.clone(),
            address2: address.get_optional_line2(),
            address3: address.line3.clone(),
            postal_code: address.get_optional_zip(),
            city: address.get_city()?.clone().expose(),
            state: get_worldpayxml_funding_state(
                address.get_optional_state(),
                country,
                "recipient_details.address.state",
            )?,
            country_code: country,
        },
        funding_data: recipient_details
            .phone_number
            .clone()
            .map(|telephone_number| requests::WorldpayxmlFundingData {
                birth_date: None,
                telephone_number: Some(telephone_number),
            }),
        // Worldpay requires the recipient CPF/CNPJ for Brazilian merchants.
        tax_id: match business_country {
            Some(common_enums::CountryAlpha2::BR) => Some(
                recipient_details
                    .tax_id
                    .clone()
                    .ok_or_else(utils::missing_field_err("recipient_details.tax_id"))?,
            ),
            _ => recipient_details.tax_id.clone(),
        },
    })
}

/// Worldpay has no company-name element, so a corporate sender's name is spread over the
/// `fullName` parts: first word, middle words, last word. AFT requires both a first and a last
/// name, so a one-word name is rejected.
fn get_worldpayxml_company_full_name(
    company_name: &Secret<String>,
) -> Result<requests::WorldpayxmlFullName, Report<IntegrationError>> {
    let words: Vec<&str> = company_name.peek().split_whitespace().collect();
    match words.as_slice() {
        [] | [_] => Err(IntegrationError::InvalidDataFormat {
            field_name: "sender_details.company_name",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "For AFT, both a first name and a second name of the company is mandatory"
                        .to_string(),
                ),
                suggested_action: Some(
                    "Pass the full registered company name (for example, \"Acme Ltd\")."
                        .to_string(),
                ),
                ..Default::default()
            },
        }
        .into()),
        [first, middle @ .., last] => Ok(requests::WorldpayxmlFullName {
            first: Secret::new((*first).to_string()),
            middle: (!middle.is_empty()).then(|| Secret::new(middle.join(" "))),
            last: Secret::new((*last).to_string()),
        }),
    }
}

/// Worldpay needs a state only for US and CA addresses, as its 2-letter code; elsewhere it is
/// sent when given.
fn get_worldpayxml_funding_state(
    state: Option<Secret<String>>,
    country: common_enums::CountryAlpha2,
    field_name: &'static str,
) -> Result<Option<Secret<String>>, Report<IntegrationError>> {
    let convert_to_code: fn(&str) -> String = match country {
        common_enums::CountryAlpha2::US => domain_types::utils::convert_us_state_to_code,
        common_enums::CountryAlpha2::CA => domain_types::utils::convert_canada_state_to_code,
        _ => return Ok(state),
    };
    state
        .map(|state| Some(Secret::new(convert_to_code(state.peek()))))
        .ok_or_else(utils::missing_field_err(field_name))
}

fn build_worldpayxml_sender_funding_address(
    address: &SenderAddress,
) -> Result<requests::WorldpayxmlFundingAddress, Report<IntegrationError>> {
    let country_code = address
        .country
        .ok_or_else(utils::missing_field_err("sender_details.address.country"))?;
    Ok(requests::WorldpayxmlFundingAddress {
        address1: address
            .line1
            .clone()
            .ok_or_else(utils::missing_field_err("sender_details.address.line1"))?,
        address2: address.line2.clone(),
        address3: address.line3.clone(),
        postal_code: address.zip.clone(),
        city: address
            .city
            .clone()
            .ok_or_else(utils::missing_field_err("sender_details.address.city"))?
            .expose(),
        state: get_worldpayxml_funding_state(
            address.state.clone(),
            country_code,
            "sender_details.address.state",
        )?,
        country_code,
    })
}

/// Pre-`sender_details` behaviour, kept verbatim for backward compatibility: the sender is the
/// individual on the billing address, with the date of birth taken from the customer.
fn build_worldpayxml_sender_party_from_billing(
    resource_common_data: &PaymentFlowData,
    customer_date_of_birth: Option<Secret<time::Date>>,
    card_number: Secret<String>,
) -> Result<requests::WorldpayxmlFundingParty, Report<IntegrationError>> {
    Ok(requests::WorldpayxmlFundingParty {
        party_type: requests::WorldpayxmlFundingPartyType::Sender,
        account_reference: requests::WorldpayxmlAccountReference {
            account_type: WORLDPAYXML_ACCOUNT_TYPE_CARD.to_string(),
            value: card_number,
        },
        full_name: requests::WorldpayxmlFullName {
            first: resource_common_data.get_billing_first_name()?,
            middle: None,
            last: resource_common_data.get_billing_last_name()?,
        },
        funding_address: requests::WorldpayxmlFundingAddress {
            address1: resource_common_data.get_billing_line1()?,
            address2: resource_common_data.get_optional_billing_line2(),
            address3: resource_common_data.get_optional_billing_line3(),
            postal_code: resource_common_data.get_optional_billing_zip(),
            city: resource_common_data.get_billing_city()?.expose(),
            state: Some(resource_common_data.get_billing_state()?),
            country_code: resource_common_data.get_billing_country()?,
        },
        funding_data: Some(requests::WorldpayxmlFundingData {
            birth_date: customer_date_of_birth.map(requests::WorldpayxmlBirthDate::from),
            telephone_number: resource_common_data.get_optional_billing_phone_number(),
        }),
        tax_id: None,
    })
}

/// Builds the sender `fundingParty` from `sender_details` when present. Without
/// `sender_details`, falls back to the pre-existing billing-address path, unchanged.
pub(super) fn build_worldpayxml_sender_party(
    resource_common_data: &PaymentFlowData,
    sender_details: Option<&SenderDetails>,
    customer: Option<&CustomerInfo>,
    card_number: Secret<String>,
) -> Result<requests::WorldpayxmlFundingParty, Report<IntegrationError>> {
    let customer_date_of_birth = customer.and_then(|customer| customer.date_of_birth.clone());

    match sender_details {
        // for backwards compatibility, if sender_details is not provided, we will use the billing address to build the sender party
        None => build_worldpayxml_sender_party_from_billing(
            resource_common_data,
            customer_date_of_birth,
            card_number,
        ),
        Some(sender_details) => build_worldpayxml_sender_party_from_sender_details(
            resource_common_data,
            sender_details,
            customer_date_of_birth,
            card_number,
        ),
    }
}

fn build_worldpayxml_sender_party_from_sender_details(
    resource_common_data: &PaymentFlowData,
    sender_details: &SenderDetails,
    customer_date_of_birth: Option<Secret<time::Date>>,
    card_number: Secret<String>,
) -> Result<requests::WorldpayxmlFundingParty, Report<IntegrationError>> {
    let (full_name, funding_address, funding_data) = match sender_details {
        SenderDetails::Individual(individual) => (
            requests::WorldpayxmlFullName {
                first: individual
                    .first_name
                    .clone()
                    .ok_or_else(utils::missing_field_err(
                        "sender_details.individual.first_name",
                    ))?,
                middle: None,
                last: individual
                    .last_name
                    .clone()
                    .ok_or_else(utils::missing_field_err("sender_details.last_name"))?,
            },
            individual
                .address
                .as_ref()
                .ok_or_else(utils::missing_field_err("sender_details.address"))
                .and_then(build_worldpayxml_sender_funding_address)?,
            Some(requests::WorldpayxmlFundingData {
                // For backward compatibility, fall back to the customer's date of birth, which was
                // the only source of the sender's date of birth before sender details were added.
                birth_date: individual
                    .date_of_birth
                    .clone()
                    .or(customer_date_of_birth)
                    .map(requests::WorldpayxmlBirthDate::from),
                telephone_number: individual
                    .phone_number
                    .clone()
                    .or_else(|| resource_common_data.get_optional_billing_phone_number()),
            }),
        ),
        SenderDetails::Corporate(corporate) => (
            get_worldpayxml_company_full_name(corporate.company_name.as_ref().ok_or_else(
                utils::missing_field_err("sender_details.corporate.company_name"),
            )?)?,
            corporate
                .address
                .as_ref()
                .ok_or_else(utils::missing_field_err("sender_details.address"))
                .and_then(build_worldpayxml_sender_funding_address)?,
            corporate.phone_number.clone().map(|telephone_number| {
                requests::WorldpayxmlFundingData {
                    birth_date: None,
                    telephone_number: Some(telephone_number),
                }
            }),
        ),
    };

    Ok(requests::WorldpayxmlFundingParty {
        party_type: requests::WorldpayxmlFundingPartyType::Sender,
        account_reference: requests::WorldpayxmlAccountReference {
            account_type: WORLDPAYXML_ACCOUNT_TYPE_CARD.to_string(),
            value: card_number,
        },
        full_name,
        funding_address,
        funding_data,
        tax_id: None,
    })
}

fn build_worldpayxml_funding_transfer<
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
>(
    router_data: &RouterDataV2<
        Authorize,
        PaymentFlowData,
        PaymentsAuthorizeData<T>,
        PaymentsResponseData,
    >,
) -> Result<Option<requests::WorldpayxmlFundingTransfer>, Report<IntegrationError>> {
    router_data
        .request
        .is_account_funding_transaction
        .unwrap_or(false)
        .then(|| {
            let card_number = match &router_data.request.payment_method_data {
                PaymentMethodData::Card(card) => {
                    Ok(Secret::new(card.card_number.peek().to_string()))
                }
                _ => Err(error_stack::report!(IntegrationError::NotSupported {
                    message: "account funded transactions for non-card payment methods".to_string(),
                    connector: "Worldpayxml",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "worldpayxml derives the funds transfer sender from the card"
                                .to_string(),
                        ),
                        suggested_action: Some(
                            "authorize the account funding transaction with a card".to_string(),
                        ),
                        doc_url: None,
                    },
                })),
            }?;

            let additional_details = router_data
                .request
                .additional_connector_details
                .as_ref()
                .ok_or_else(utils::missing_field_err("additional_connector_details"))?;

            let transfer_type = additional_details
                .funding_transaction_type
                .as_deref()
                .map(parse_worldpayxml_funding_transaction_type)
                .transpose()?
                .ok_or_else(utils::missing_field_err(
                    "additional_connector_details.funding_transaction_type",
                ))?
                .code();

            let payment_purpose = router_data
                .request
                .purpose_of_payment
                .as_deref()
                .or_else(|| {
                    additional_details
                        .worldpayxml
                        .as_ref()
                        .and_then(|worldpayxml| worldpayxml.payment_purpose.as_deref())
                })
                .map(parse_worldpayxml_payment_purpose)
                .transpose()?
                .ok_or_else(utils::missing_field_err("purpose_of_payment"))?
                .code();

            Ok(requests::WorldpayxmlFundingTransfer {
                transfer_type: transfer_type.to_string(),
                category: WORLDPAYXML_FUNDING_CATEGORY.to_string(),
                payment_purpose: payment_purpose.to_string(),
                funding_party: vec![
                    build_worldpayxml_sender_party(
                        &router_data.resource_common_data,
                        router_data.request.sender_details.as_ref(),
                        router_data.request.customer.as_ref(),
                        card_number,
                    )?,
                    build_worldpayxml_recipient_party(
                        router_data.request.recipient_details.as_ref(),
                        router_data.request.business_country,
                    )?,
                ],
            })
        })
        .transpose()
}

// Authorize flow transformers
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayxmlRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for requests::WorldpayxmlPaymentsRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: WorldpayxmlRouterData<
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
        let auth = WorldpayxmlAuthType::try_from(&router_data.connector_config)?;

        // A challenge return completes the pending order: only the order code, the session
        // reference and an empty completedAuthentication element are resubmitted.
        if parse_worldpayxml_challenge_return(router_data.request.redirect_response.as_ref())
            .is_some()
        {
            let order_code = router_data
                .resource_common_data
                .connector_request_reference_id
                .clone();
            return Ok(Self {
                version: API_VERSION.to_string(),
                merchant_code: auth.merchant_code,
                submit: requests::WorldpayxmlSubmit {
                    order: requests::WorldpayxmlOrder {
                        info_threed_secure: Some(requests::WorldpayxmlInfo3DSecure {
                            completed_authentication:
                                requests::WorldpayxmlCompletedAuthentication {},
                        }),
                        session: Some(requests::WorldpayxmlCompleteAuthSession {
                            id: Secret::new(order_code.clone()),
                        }),
                        additional_threeds_data: None,
                        order_code,
                        capture_delay: None,
                        description: None,
                        amount: None,
                        payment_details: None,
                        shopper: None,
                        billing_address: None,
                        create_token: None,
                        funding_transfer: None,
                    },
                },
            });
        }

        // A device-data-collection return submits the full order plus the collected
        // dfReferenceId so Worldpay can run 3DS authentication. Any redirect return that is
        // not a challenge completion is treated as the DDC return: when the DDC payload did
        // not parse (collection failed or timed out), the order still carries
        // additional3DSData so Worldpay cannot silently skip 3DS.
        let (additional_threeds_data, session) =
            match router_data.request.redirect_response.as_ref() {
                Some(_) => {
                    let browser_info = router_data.request.get_browser_info()?;
                    browser_info.get_accept_header()?;
                    browser_info.get_user_agent()?;
                    let shopper_ip_address = browser_info.get_ip_address()?;
                    let ddc_return = parse_worldpayxml_ddc_return(
                        router_data.request.redirect_response.as_ref(),
                    );
                    (
                        Some(requests::WorldpayxmlAdditionalThreeDSData {
                            df_reference_id: ddc_return.and_then(|ddc| ddc.session_id),
                            javascript_enabled: true,
                            device_channel: "Browser".to_string(),
                            challenge_preference:
                                requests::WorldpayxmlChallengePreference::ChallengeMandated,
                        }),
                        Some(requests::WorldpayxmlSession {
                            id: router_data
                                .resource_common_data
                                .connector_request_reference_id
                                .clone(),
                            shopper_ip_address,
                        }),
                    )
                }
                None => (None, None),
            };

        // Determine if manual capture
        let is_manual_capture = !router_data.request.is_auto_capture();

        // Extract billing address
        let billing_address = get_worldpayxml_billing_address(&router_data.resource_common_data);

        // Get payment method
        let payment_method = match &router_data.request.payment_method_data {
            PaymentMethodData::Card(card) => get_worldpayxml_payment_method(
                &router_data.request.payment_method_data,
                card,
                &router_data.resource_common_data,
            )?,
            PaymentMethodData::Wallet(wallet_data) => {
                let customer_name = router_data
                    .request
                    .customer_name
                    .clone()
                    .map(Secret::new)
                    .or_else(|| {
                        router_data
                            .resource_common_data
                            .get_optional_billing_full_name()
                    })
                    .map(utils::normalize_cardholder_name);

                get_worldpayxml_wallet_payment_method(wallet_data, customer_name)?
            }
            PaymentMethodData::WalletProxy(wallet_proxy) => {
                get_worldpayxml_wallet_proxy_payment_method(wallet_proxy)
            }
            _ => {
                return Err(IntegrationError::NotSupported {
                    message: "Selected payment method".to_string(),
                    connector: "worldpayxml",
                    context: Default::default(),
                }
                .into())
            }
        };

        let is_cit_mandate_payment = router_data.request.is_customer_initiated_mandate_payment();

        let stored_credentials =
            is_cit_mandate_payment.then(|| requests::WorldpayxmlStoredCredentials {
                usage: requests::WorldpayxmlUsageType::First,
                customer_initiated_reason: Some(requests::WorldpayxmlMandateType::from(
                    router_data.request.mit_category.clone(),
                )),
                merchant_initiated_reason: None,
                scheme_transaction_identifier: None,
            });

        let create_token = is_cit_mandate_payment.then(|| requests::WorldpayxmlCreateToken {
            token_scope: requests::WorldpayxmlTokenScope::Shopper,
            token_event_reference: router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
        });

        let info_3d_secure =
            get_worldpayxml_info_3d_secure(router_data.request.authentication_data.as_ref())?;

        let authenticated_shopper_id = get_worldpayxml_authenticated_shopper_id(
            &router_data.resource_common_data,
            is_cit_mandate_payment,
        )?;

        // Convert amount using the connector's amount converter
        let converted_amount =
            super::WorldpayxmlAmountConvertor::convert(&router_data.request.money)?;

        Ok(Self {
            version: API_VERSION.to_string(),
            merchant_code: auth.merchant_code,
            submit: requests::WorldpayxmlSubmit {
                order: requests::WorldpayxmlOrder {
                    info_threed_secure: None,
                    session: None,
                    additional_threeds_data,
                    order_code: router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                    capture_delay: Some(if is_manual_capture {
                        CAPTURE_DELAY_MANUAL.to_string()
                    } else {
                        CAPTURE_DELAY_AUTOMATIC.to_string()
                    }),
                    description: Some(
                        router_data
                            .resource_common_data
                            .description
                            .clone()
                            .unwrap_or_else(|| DEFAULT_PAYMENT_DESCRIPTION.to_string()),
                    ),
                    amount: Some(requests::WorldpayxmlAmount {
                        value: converted_amount,
                        currency_code: router_data.request.currency,
                        exponent: get_worldpayxml_exponent(router_data.request.currency)?,
                    }),
                    payment_details: Some(requests::WorldpayxmlPaymentDetails {
                        action: Some(if is_manual_capture {
                            WorldpayxmlAction::Authorise
                        } else {
                            WorldpayxmlAction::Sale
                        }),
                        payment_method,
                        stored_credentials,
                        session,
                        info_3d_secure,
                    }),
                    shopper: Some(requests::WorldpayxmlShopper {
                        // The sender's email only fills in for a missing shopper email.
                        shopper_email_address: router_data.request.email.clone().or_else(|| {
                            router_data
                                .request
                                .sender_details
                                .as_ref()
                                .and_then(SenderDetails::get_email)
                                .cloned()
                        }),
                        authenticated_shopper_id,
                        browser: router_data
                            .request
                            .browser_info
                            .as_ref()
                            .map(|browser_info| requests::WorldpayxmlBrowser {
                                accept_header: browser_info.accept_header.clone(),
                                user_agent_header: browser_info.user_agent.clone(),
                                http_accept_language: browser_info.accept_language.clone(),
                                http_referer: browser_info.referer.clone(),
                                time_zone: browser_info.time_zone,
                                browser_language: browser_info.language.clone(),
                                browser_java_enabled: browser_info.java_enabled,
                                browser_java_script_enabled: browser_info.java_script_enabled,
                                browser_colour_depth: browser_info.color_depth.map(u32::from),
                                browser_screen_height: browser_info.screen_height,
                                browser_screen_width: browser_info.screen_width,
                            }),
                    }),
                    billing_address,
                    create_token,
                    funding_transfer: build_worldpayxml_funding_transfer(router_data)?,
                },
            },
        })
    }
}

// SetupMandate flow transformers
//
// A mandate setup is submitted as an ordinary order that additionally asks Worldpay to create a
// payment token, and flags the transaction to the scheme as the first of a stored-credential
// agreement. The order must be zero-amount: setting up an agreement should not move money.
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayxmlRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for requests::WorldpayxmlSetupMandateRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: WorldpayxmlRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        // Worldpay registers the agreement on a zero-amount verification order. A non-zero setup
        // would authorise funds that nothing subsequently captures.
        if router_data
            .request
            .money
            .as_ref()
            .map(|money| money.amount())
            .is_some_and(|amount| amount.get_amount_as_i64() > 0)
        {
            return Err(IntegrationError::FlowNotSupported {
                flow: "SetupMandate with a non-zero amount".to_string(),
                connector: "worldpayxml".to_string(),
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Send a zero amount to register the mandate, then charge with a separate \
                         payment."
                            .to_string(),
                    ),
                    ..Default::default()
                },
            }
            .into());
        }

        let auth = WorldpayxmlAuthType::try_from(&router_data.connector_config)?;

        let is_manual_capture = !router_data.request.is_auto_capture();

        let billing_address = get_worldpayxml_billing_address(&router_data.resource_common_data);

        let payment_method = match &router_data.request.payment_method_data {
            PaymentMethodData::Card(card) => get_worldpayxml_payment_method(
                &router_data.request.payment_method_data,
                card,
                &router_data.resource_common_data,
            )?,
            PaymentMethodData::Wallet(wallet_data) => {
                let customer_name = router_data
                    .request
                    .customer_name
                    .clone()
                    .map(Secret::new)
                    .or_else(|| {
                        router_data
                            .resource_common_data
                            .get_optional_billing_full_name()
                    })
                    .map(utils::normalize_cardholder_name);

                get_worldpayxml_wallet_payment_method(wallet_data, customer_name)?
            }
            _ => {
                return Err(IntegrationError::NotSupported {
                    message: "Selected payment method".to_string(),
                    connector: "worldpayxml",
                    context: Default::default(),
                }
                .into())
            }
        };

        let authenticated_shopper_id =
            get_worldpayxml_authenticated_shopper_id(&router_data.resource_common_data, true)?;

        let info_3d_secure =
            get_worldpayxml_info_3d_secure(router_data.request.authentication_data.as_ref())?;

        let converted_amount = super::WorldpayxmlAmountConvertor::convert(
            &router_data
                .request
                .money
                .clone()
                .unwrap_or_else(|| Money::zero(router_data.request.currency)),
        )?;

        Ok(Self {
            version: API_VERSION.to_string(),
            merchant_code: auth.merchant_code,
            submit: requests::WorldpayxmlSubmit {
                order: requests::WorldpayxmlOrder {
                    info_threed_secure: None,
                    session: None,
                    additional_threeds_data: None,
                    order_code: router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                    capture_delay: Some(if is_manual_capture {
                        CAPTURE_DELAY_MANUAL.to_string()
                    } else {
                        CAPTURE_DELAY_AUTOMATIC.to_string()
                    }),
                    description: Some(
                        router_data
                            .resource_common_data
                            .description
                            .clone()
                            .unwrap_or_else(|| DEFAULT_PAYMENT_DESCRIPTION.to_string()),
                    ),
                    amount: Some(requests::WorldpayxmlAmount {
                        value: converted_amount,
                        currency_code: router_data.request.currency,
                        exponent: get_worldpayxml_exponent(router_data.request.currency)?,
                    }),
                    payment_details: Some(requests::WorldpayxmlPaymentDetails {
                        action: Some(if is_manual_capture {
                            WorldpayxmlAction::Authorise
                        } else {
                            WorldpayxmlAction::Sale
                        }),
                        payment_method,
                        stored_credentials: Some(requests::WorldpayxmlStoredCredentials {
                            usage: requests::WorldpayxmlUsageType::First,
                            customer_initiated_reason: Some(
                                requests::WorldpayxmlMandateType::from(
                                    router_data.request.mit_category.clone(),
                                ),
                            ),
                            merchant_initiated_reason: None,
                            scheme_transaction_identifier: None,
                        }),
                        session: None,
                        info_3d_secure,
                    }),
                    shopper: Some(requests::WorldpayxmlShopper {
                        shopper_email_address: router_data.request.email.clone(),
                        authenticated_shopper_id,
                        browser: router_data
                            .request
                            .browser_info
                            .as_ref()
                            .map(|browser_info| requests::WorldpayxmlBrowser {
                                accept_header: browser_info.accept_header.clone(),
                                user_agent_header: browser_info.user_agent.clone(),
                                http_accept_language: browser_info.accept_language.clone(),
                                http_referer: browser_info.referer.clone(),
                                time_zone: browser_info.time_zone,
                                browser_language: browser_info.language.clone(),
                                browser_java_enabled: browser_info.java_enabled,
                                browser_java_script_enabled: browser_info.java_script_enabled,
                                browser_colour_depth: browser_info.color_depth.map(u32::from),
                                browser_screen_height: browser_info.screen_height,
                                browser_screen_width: browser_info.screen_width,
                            }),
                    }),
                    billing_address,
                    create_token: Some(requests::WorldpayxmlCreateToken {
                        token_scope: requests::WorldpayxmlTokenScope::Shopper,
                        token_event_reference: router_data
                            .resource_common_data
                            .connector_request_reference_id
                            .clone(),
                    }),
                    funding_transfer: None,
                },
            },
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayxmlRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for requests::WorldpayxmlRepeatPaymentRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: WorldpayxmlRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = WorldpayxmlAuthType::try_from(&router_data.connector_config)?;

        let connector_mandate = match &router_data.request.mandate_reference {
            MandateReferenceId::ConnectorMandateId(connector_mandate) => connector_mandate,
            MandateReferenceId::NetworkMandateId(_)
            | MandateReferenceId::NetworkTokenWithNTI(_) => {
                return Err(IntegrationError::NotSupported {
                    message: "Merchant initiated payment without a connector mandate id"
                        .to_string(),
                    connector: "worldpayxml",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Worldpay charges a merchant-initiated payment against the payment \
                             token it issued on the customer-initiated transaction, submitted \
                             over TOKEN-SSL. A network transaction id or network token alone \
                             cannot identify the stored credential."
                                .to_string(),
                        ),
                        suggested_action: Some(
                            "Set up the mandate against this connector first so a connector \
                             mandate id is stored, then charge against that."
                                .to_string(),
                        ),
                        doc_url: None,
                    },
                }
                .into())
            }
        };

        let payment_token_id = connector_mandate.get_connector_mandate_id().ok_or(
            IntegrationError::MissingRequiredField {
                field_name: "connector_mandate_id",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "The stored mandate carries no Worldpay paymentTokenID, so there is \
                         nothing to submit over TOKEN-SSL for this merchant-initiated payment."
                            .to_string(),
                    ),
                    suggested_action: Some(
                        "Re-run the mandate setup so Worldpay issues a payment token.".to_string(),
                    ),
                    doc_url: None,
                },
            },
        )?;

        let is_manual_capture = router_data.request.capture_method == Some(CaptureMethod::Manual)
            || router_data.request.capture_method == Some(CaptureMethod::ManualMultiple);

        let authenticated_shopper_id =
            get_worldpayxml_authenticated_shopper_id(&router_data.resource_common_data, true)?;

        let converted_amount =
            super::WorldpayxmlAmountConvertor::convert(&router_data.request.money)?;

        Ok(Self {
            version: API_VERSION.to_string(),
            merchant_code: auth.merchant_code,
            submit: requests::WorldpayxmlSubmit {
                order: requests::WorldpayxmlOrder {
                    info_threed_secure: None,
                    session: None,
                    additional_threeds_data: None,
                    order_code: router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                    capture_delay: Some(if is_manual_capture {
                        CAPTURE_DELAY_MANUAL.to_string()
                    } else {
                        CAPTURE_DELAY_AUTOMATIC.to_string()
                    }),
                    description: Some(
                        router_data
                            .resource_common_data
                            .description
                            .clone()
                            .unwrap_or_else(|| DEFAULT_PAYMENT_DESCRIPTION.to_string()),
                    ),
                    amount: Some(requests::WorldpayxmlAmount {
                        value: converted_amount,
                        currency_code: router_data.request.currency,
                        exponent: get_worldpayxml_exponent(router_data.request.currency)?,
                    }),
                    payment_details: Some(requests::WorldpayxmlPaymentDetails {
                        action: None,
                        payment_method: requests::WorldpayxmlPaymentMethod::TokenSsl(
                            requests::WorldpayxmlTokenData {
                                token_scope: requests::WorldpayxmlTokenScope::Shopper,
                                payment_token_id: Secret::new(payment_token_id),
                            },
                        ),
                        stored_credentials: Some(requests::WorldpayxmlStoredCredentials {
                            usage: requests::WorldpayxmlUsageType::Used,
                            customer_initiated_reason: None,
                            merchant_initiated_reason: Some(
                                requests::WorldpayxmlMandateType::from(
                                    router_data.request.mit_category.clone(),
                                ),
                            ),
                            // Only sent when the customer-initiated transaction reported one;
                            // Worldpay accepts the merchant-initiated payment without it.
                            scheme_transaction_identifier: connector_mandate
                                .get_connector_mandate_request_reference_id()
                                .map(Secret::new),
                        }),
                        session: None,
                        info_3d_secure: None,
                    }),
                    shopper: Some(requests::WorldpayxmlShopper {
                        shopper_email_address: router_data.request.email.clone(),
                        authenticated_shopper_id,
                        browser: None,
                    }),
                    billing_address: get_worldpayxml_billing_address(
                        &router_data.resource_common_data,
                    ),
                    create_token: None,
                    funding_transfer: None,
                },
            },
        })
    }
}

// Capture flow transformers
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayxmlRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for requests::WorldpayxmlCaptureRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: WorldpayxmlRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = WorldpayxmlAuthType::try_from(&router_data.connector_config)?;

        let connector_transaction_id = router_data
            .request
            .connector_transaction_id
            .get_connector_transaction_id()
            .change_context(IntegrationError::MissingConnectorTransactionID {
                context: Default::default(),
            })?;

        // Convert amount using the connector's amount converter
        let converted_amount =
            super::WorldpayxmlAmountConvertor::convert(&router_data.request.capture_money)?;

        Ok(Self {
            version: API_VERSION.to_string(),
            merchant_code: auth.merchant_code,
            modify: requests::WorldpayxmlModify {
                order_modification: requests::WorldpayxmlOrderModification {
                    order_code: connector_transaction_id.clone(),
                    capture: requests::WorldpayxmlCapture {
                        amount: requests::WorldpayxmlAmount {
                            value: converted_amount,
                            currency_code: router_data.request.currency,
                            exponent: get_worldpayxml_exponent(router_data.request.currency)?,
                        },
                    },
                },
            },
        })
    }
}

/// Maps `lastEvent` for a mandate setup, where an authorisation already completes the flow —
/// there is no capture to wait for on a (usually zero-amount) verification order.
///
/// Events outside that journey are rejected for the same reason as
/// [`map_worldpayxml_authorize_status`].
fn map_worldpayxml_setup_mandate_status(
    last_event: &WorldpayxmlLastEvent,
    previous_status: Option<&AttemptStatus>,
    http_code: u16,
) -> Result<AttemptStatus, ConnectorError> {
    match last_event {
        WorldpayxmlLastEvent::Refused => Ok(AttemptStatus::Failure),
        // See [`map_worldpayxml_authorize_status`]: an expired authorisation is terminal.
        WorldpayxmlLastEvent::Expired => Ok(AttemptStatus::Failure),
        WorldpayxmlLastEvent::Cancelled => Ok(AttemptStatus::Voided),
        WorldpayxmlLastEvent::Authorised
        | WorldpayxmlLastEvent::Captured
        | WorldpayxmlLastEvent::Settled
        | WorldpayxmlLastEvent::SettledByMerchant => Ok(AttemptStatus::Charged),
        WorldpayxmlLastEvent::SentForAuthorisation => Ok(AttemptStatus::Authorizing),
        WorldpayxmlLastEvent::Unknown => Ok(retain_previous_attempt_status(previous_status)),
        _ => Err(utils::unexpected_response_fail(
            http_code,
            "worldpayxml: lastEvent is not part of a mandate setup lifecycle.",
        )),
    }
}

impl responses::WorldpayxmlWebhookBody {
    pub fn event_type(&self) -> EventType {
        match self.notify.order_status_event.payment.last_event {
            WorldpayxmlLastEvent::Authorised | WorldpayxmlLastEvent::SentForAuthorisation => {
                EventType::PaymentIntentProcessing
            }
            WorldpayxmlLastEvent::Captured | WorldpayxmlLastEvent::Settled => {
                EventType::PaymentIntentSuccess
            }
            WorldpayxmlLastEvent::Cancelled => EventType::PaymentIntentCancelled,
            WorldpayxmlLastEvent::Refused => EventType::PaymentIntentFailure,
            WorldpayxmlLastEvent::Refunded | WorldpayxmlLastEvent::RefundedByMerchant => {
                EventType::RefundSuccess
            }
            WorldpayxmlLastEvent::RefundFailed => EventType::RefundFailure,
            WorldpayxmlLastEvent::RefundRequested
            | WorldpayxmlLastEvent::SentForRefund
            | WorldpayxmlLastEvent::SentForFastRefund => EventType::RefundProcessing,
            WorldpayxmlLastEvent::ChargedBack => EventType::DisputeOpened,
            WorldpayxmlLastEvent::ChargebackReversed => EventType::DisputeWon,
            WorldpayxmlLastEvent::PushRequested | WorldpayxmlLastEvent::PushPending => {
                EventType::PayoutProcessing
            }
            WorldpayxmlLastEvent::PushApproved | WorldpayxmlLastEvent::SettledByMerchant => {
                EventType::PayoutSuccess
            }
            WorldpayxmlLastEvent::PushRefused => EventType::PayoutFailure,
            WorldpayxmlLastEvent::Expired
            | WorldpayxmlLastEvent::Error
            | WorldpayxmlLastEvent::QueryRequired
            | WorldpayxmlLastEvent::CancelReceived
            | WorldpayxmlLastEvent::RefundReceived
            | WorldpayxmlLastEvent::Unknown => EventType::IncomingWebhookEventUnspecified,
        }
    }

    pub fn event_reference(&self) -> CustomResult<Option<WebhookResourceReference>, WebhookError> {
        let event = &self.notify.order_status_event;
        let order_code = Some(event.order_code.clone());
        let reference = match event.payment.last_event {
            WorldpayxmlLastEvent::Authorised
            | WorldpayxmlLastEvent::Settled
            | WorldpayxmlLastEvent::Captured
            | WorldpayxmlLastEvent::SentForAuthorisation
            | WorldpayxmlLastEvent::Cancelled
            | WorldpayxmlLastEvent::Refused => {
                WebhookResourceReference::Payment(PaymentWebhookReference {
                    connector_transaction_id: order_code,
                    merchant_transaction_id: None,
                    connector_preprocessing_id: None,
                })
            }
            WorldpayxmlLastEvent::SentForRefund
            | WorldpayxmlLastEvent::SentForFastRefund
            | WorldpayxmlLastEvent::RefundedByMerchant
            | WorldpayxmlLastEvent::RefundRequested
            | WorldpayxmlLastEvent::Refunded
            | WorldpayxmlLastEvent::RefundFailed => {
                WebhookResourceReference::Refund(RefundWebhookReference {
                    connector_refund_id: order_code,
                    merchant_refund_id: None,
                    connector_transaction_id: None,
                    merchant_transaction_id: None,
                })
            }
            WorldpayxmlLastEvent::ChargedBack | WorldpayxmlLastEvent::ChargebackReversed => {
                WebhookResourceReference::Dispute(DisputeWebhookReference {
                    connector_dispute_id: None,
                    connector_transaction_id: order_code,
                })
            }
            WorldpayxmlLastEvent::PushApproved
            | WorldpayxmlLastEvent::PushPending
            | WorldpayxmlLastEvent::PushRequested
            | WorldpayxmlLastEvent::SettledByMerchant
            | WorldpayxmlLastEvent::PushRefused => {
                WebhookResourceReference::Payout(PayoutWebhookReference {
                    connector_payout_id: order_code,
                    merchant_payout_id: None,
                })
            }
            WorldpayxmlLastEvent::Expired
            | WorldpayxmlLastEvent::Error
            | WorldpayxmlLastEvent::QueryRequired
            | WorldpayxmlLastEvent::CancelReceived
            | WorldpayxmlLastEvent::RefundReceived
            | WorldpayxmlLastEvent::Unknown => {
                return Err(WebhookError::WebhookReferenceIdNotFound.into());
            }
        };
        Ok(Some(reference))
    }

    pub fn payment_details(
        self,
        event_context: Option<EventContext>,
    ) -> CustomResult<WebhookDetailsResponse, WebhookError> {
        let event = self.notify.order_status_event;
        let payment = event.payment;
        // A notification can arrive before the router stores the payment attempt, so the capture
        // method may be unknown. Report the authorisation and let the router resolve the final
        // status instead of rejecting the event.
        let is_auto_capture = event_context
            .and_then(|context| context.capture_method)
            .is_some_and(|capture_method| {
                !matches!(
                    capture_method,
                    CaptureMethod::Manual | CaptureMethod::ManualMultiple
                )
            });
        let status =
            map_worldpayxml_authorize_status(&payment.last_event, is_auto_capture, None, 200)
                .change_context(WebhookError::WebhookProcessingFailed)?;
        let amount = payment.amount.as_ref().map(Money::try_from).transpose()?;
        let (error_code, error_message) =
            payment.webhook_error_details(domain_types::utils::is_payment_failure(status));

        Ok(WebhookDetailsResponse {
            raw_connector_status: Some(RawConnectorStatus {
                code: Some(payment.last_event.as_ref().to_string()),
                ..Default::default()
            }),
            amount: amount.clone(),
            resource_id: Some(ResponseId::ConnectorTransactionId(event.order_code.clone())),
            status,
            connector_response_reference_id: Some(event.order_code),
            connector_request_reference_id: None,
            mandate_reference: None,
            error_reason: error_message.clone(),
            error_code,
            error_message,
            raw_connector_response: None,
            status_code: 200,
            response_headers: None,
            captured_money: if status == AttemptStatus::Charged {
                amount
            } else {
                None
            },
            network_txn_id: payment
                .scheme_response
                .map(|scheme| scheme.transaction_identifier),
            payment_method_update: None,
            sender_payment_instrument_id: None,
            connector_returned_payment_method_details: None,
        })
    }
}

impl responses::WorldpayxmlPayment {
    fn webhook_error_details(&self, failed: bool) -> (Option<String>, Option<String>) {
        if !failed {
            return (None, None);
        }
        let return_code = self.iso8583_return_code.as_ref();
        (
            Some(
                return_code
                    .and_then(|code| code.code.clone())
                    .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string()),
            ),
            Some(
                return_code
                    .and_then(|code| code.description.clone())
                    .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string()),
            ),
        )
    }
}

impl TryFrom<&responses::WorldpayxmlAmountResponse> for Money {
    type Error = Report<WebhookError>;

    fn try_from(amount: &responses::WorldpayxmlAmountResponse) -> Result<Self, Self::Error> {
        let minor_amount = MinorUnit::new(amount.value.parse::<i64>().change_context(
            WebhookError::WebhookAmountConversionFailed {
                reason: "Invalid Worldpay XML minor-unit amount".to_string(),
            },
        )?);
        let currency = amount
            .currency_code
            .parse::<common_enums::Currency>()
            .change_context(WebhookError::WebhookBodyDecodingFailed)?;
        domain_types::utils::convert_back_amount_to_money_for_webhook(
            &MinorUnitForConnector,
            minor_amount,
            currency,
        )
    }
}

impl TryFrom<responses::WorldpayxmlWebhookBody> for RefundWebhookDetailsResponse {
    type Error = Report<WebhookError>;

    fn try_from(body: responses::WorldpayxmlWebhookBody) -> Result<Self, Self::Error> {
        let event = body.notify.order_status_event;
        let status =
            map_worldpayxml_refund_status(&event.payment.last_event, RefundStatus::Pending, 200)
                .change_context(WebhookError::WebhookProcessingFailed)?;
        let (error_code, error_message) = event
            .payment
            .webhook_error_details(status == RefundStatus::Failure);
        Ok(Self {
            raw_connector_status: Some(RawConnectorStatus {
                code: Some(event.payment.last_event.as_ref().to_string()),
                ..Default::default()
            }),
            connector_refund_id: Some(event.order_code.clone()),
            merchant_transaction_id: None,
            status,
            connector_response_reference_id: Some(event.order_code),
            error_code,
            error_message,
            raw_connector_response: None,
            status_code: 200,
            response_headers: None,
        })
    }
}

impl TryFrom<responses::WorldpayxmlWebhookBody> for DisputeWebhookDetailsResponse {
    type Error = Report<WebhookError>;

    fn try_from(body: responses::WorldpayxmlWebhookBody) -> Result<Self, Self::Error> {
        let event = body.notify.order_status_event;
        let status = match event.payment.last_event {
            WorldpayxmlLastEvent::ChargedBack => common_enums::DisputeStatus::DisputeOpened,
            WorldpayxmlLastEvent::ChargebackReversed => common_enums::DisputeStatus::DisputeWon,
            _ => return Err(WebhookError::WebhookEventTypeNotFound.into()),
        };
        let money = Money::try_from(event.payment.amount.as_ref().ok_or(
            WebhookError::WebhookMissingRequiredField {
                field: "notify.orderStatusEvent.payment.amount",
            },
        )?)?;
        Ok(Self {
            amount: domain_types::utils::convert_amount_for_webhook(
                &StringMinorUnitForConnector,
                &money,
            )?,
            currency: money.currency(),
            dispute_id: event.order_code,
            status,
            stage: common_enums::DisputeStage::Dispute,
            connector_response_reference_id: None,
            dispute_message: None,
            raw_connector_response: None,
            status_code: 200,
            response_headers: None,
            connector_reason_code: None,
            additional_details: None,
        })
    }
}

impl TryFrom<responses::WorldpayxmlWebhookBody> for PayoutWebhookDetailsResponse {
    type Error = Report<WebhookError>;

    fn try_from(body: responses::WorldpayxmlWebhookBody) -> Result<Self, Self::Error> {
        let event = body.notify.order_status_event;
        let status = common_enums::PayoutStatus::try_from(&event.payment.last_event)
            .change_context(WebhookError::WebhookProcessingFailed)?;
        let (error_code, error_message) = event
            .payment
            .webhook_error_details(status == common_enums::PayoutStatus::Failure);
        Ok(Self {
            connector_payout_id: Some(event.order_code),
            merchant_payout_id: None,
            status,
            error_code,
            error_message,
            status_code: 200,
        })
    }
}

// Response transformers - Authorize
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<responses::WorldpayxmlAuthorizeResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<responses::WorldpayxmlAuthorizeResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        let router_data = &item.router_data;

        // Check for top-level error first
        if let Some(error) = &response.reply.error {
            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: router_data.resource_common_data.status,
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    code: error.code.clone(),
                    message: error.message.clone(),
                    reason: Some(error.message.clone()),
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: Some(
                        router_data
                            .resource_common_data
                            .connector_request_reference_id
                            .clone(),
                    ),
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..router_data.clone()
            });
        }

        // Extract order status
        let order_status = response.reply.order_status.as_ref().ok_or(
            utils::response_deserialization_fail(item.http_code, "worldpayxml: response body did not match the expected format; confirm API version and connector documentation."),
        )?;

        // Check for error in order status
        if let Some(error) = &order_status.error {
            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::Failure,
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    code: error.code.clone(),
                    message: error.message.clone(),
                    reason: Some(error.message.clone()),
                    status_code: item.http_code,
                    attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                    connector_transaction_id: Some(order_status.order_code.clone()),
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..router_data.clone()
            });
        }

        // A challengeRequired reply means 3DS authentication demands shopper interaction:
        // redirect the shopper to Cardinal StepUp with a signed JWT and stash the machine
        // cookie for the completion leg.
        if let Some(challenge_required) = order_status.challenge_required.as_ref() {
            let details = challenge_required
                .three_ds_challenge_details
                .as_ref()
                .ok_or_else(|| {
                    utils::unexpected_response_fail(
                        item.http_code,
                        "worldpayxml: challengeRequired is missing threeDSChallengeDetails.",
                    )
                })?;
            let acs_url = details.acs_url.clone().ok_or_else(|| {
                utils::unexpected_response_fail(
                    item.http_code,
                    "worldpayxml: challengeRequired is missing acsURL.",
                )
            })?;
            let payload = details.payload.clone().ok_or_else(|| {
                utils::unexpected_response_fail(
                    item.http_code,
                    "worldpayxml: challengeRequired is missing payload.",
                )
            })?;
            let transaction_id = details.transaction_id_3ds.clone().ok_or_else(|| {
                utils::unexpected_response_fail(
                    item.http_code,
                    "worldpayxml: challengeRequired is missing transactionId3DS.",
                )
            })?;
            let return_url = router_data
                .request
                .complete_authorize_url
                .clone()
                .ok_or_else(|| {
                    utils::response_handling_fail(
                        item.http_code,
                        "worldpayxml: complete_authorize_url is required for a 3ds challenge.",
                    )
                })?;
            let (iss, org_unit_id, jwt_mac_key) = match &router_data.connector_config {
                ConnectorSpecificConfig::Worldpayxml {
                    issuer_id: Some(issuer_id),
                    organizational_unit_id: Some(organizational_unit_id),
                    jwt_mac_key: Some(jwt_mac_key),
                    ..
                } => (
                    issuer_id.clone(),
                    organizational_unit_id.clone(),
                    jwt_mac_key.clone(),
                ),
                _ => {
                    return Err(utils::response_handling_fail(
                        item.http_code,
                        "worldpayxml: issuer_id, organizational_unit_id and jwt_mac_key must be configured in the connector metadata for 3ds.",
                    )
                    .into())
                }
            };
            let iat =
                u64::try_from(common_utils::date_time::now_unix_timestamp()).map_err(|_| {
                    utils::response_handling_fail(
                        item.http_code,
                        "worldpayxml: system time is before the unix epoch.",
                    )
                })?;
            let jwt = sign_worldpayxml_jwt(
                &requests::WorldpayxmlChallengeJwt {
                    jti: common_utils::fp_utils::generate_uuid_v4(),
                    iat,
                    iss,
                    org_unit_id,
                    return_url,
                    payload: requests::WorldpayxmlChallengeJwtPayload {
                        acs_url,
                        payload,
                        transaction_id,
                    },
                    objectify_payload: true,
                },
                &jwt_mac_key,
                item.http_code,
            )?;
            let redirection_data = RedirectForm::WorldpayxmlRedirectForm {
                jwt: Secret::new(jwt),
            };
            let cookie = router_data
                .resource_common_data
                .connector_response_headers
                .as_ref()
                .and_then(|headers| {
                    headers
                        .get_all("set-cookie")
                        .iter()
                        .filter_map(|value| value.to_str().ok())
                        .find(|cookie| cookie.trim_start().starts_with("machine="))
                        .map(|cookie| {
                            cookie
                                .split(';')
                                .next()
                                .unwrap_or(cookie)
                                .trim()
                                .to_string()
                        })
                });

            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::AuthenticationPending,
                    ..router_data.resource_common_data.clone()
                },
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(
                        order_status.order_code.clone(),
                    ),
                    redirection_data: Some(Box::new(redirection_data)),
                    connector_metadata: cookie.map(|value| serde_json::json!({ "cookie": value })),
                    payment_account_reference: None,
                    mandate_reference: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: Some(order_status.order_code.clone()),
                    incremental_authorization_allowed: None,
                    splits: None,
                    status_code: item.http_code,
                }),
                ..router_data.clone()
            });
        }

        // Extract payment details
        let payment = order_status.payment.as_ref().ok_or(
            utils::response_deserialization_fail(item.http_code, "worldpayxml: response body did not match the expected format; confirm API version and connector documentation."),
        )?;

        // Map status from lastEvent
        let status = map_worldpayxml_authorize_status(
            &payment.last_event,
            router_data.request.capture_method != Some(CaptureMethod::Manual)
                && router_data.request.capture_method != Some(CaptureMethod::ManualMultiple),
            Some(&router_data.resource_common_data.status),
            item.http_code,
        )?;

        let connector_response = get_worldpayxml_connector_response(
            payment,
            order_status.token.as_ref(),
            router_data.resource_common_data.payment_method_type,
        );

        // A refused authorization is the most common decline path, so surface the ISO 8583 return
        // code the same way the SetupMandate and RepeatPayment transformers do instead of handing
        // the merchant a bare Failure with no code or reason.
        if domain_types::utils::is_payment_failure(status) {
            let return_code = payment.iso8583_return_code.as_ref();
            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    connector_response,
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    code: return_code
                        .and_then(|code| code.code.clone())
                        .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string()),
                    message: return_code
                        .and_then(|code| code.description.clone())
                        .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string()),
                    reason: return_code.and_then(|code| code.description.clone()),
                    status_code: item.http_code,
                    attempt_status: Some(FlowStatus::Payment(status)),
                    connector_transaction_id: Some(order_status.order_code.clone()),
                    network_decline_code: payment
                        .issuer_response_code
                        .as_ref()
                        .and_then(|code| code.code.clone()),
                    network_advice_code: None,
                    network_error_message: payment
                        .issuer_response_code
                        .as_ref()
                        .and_then(|code| code.description.clone()),
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..router_data.clone()
            });
        }

        // Build success response
        let payments_response_data = PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(order_status.order_code.clone()),
            redirection_data: None,
            mandate_reference: get_worldpayxml_mandate_reference(order_status, payment),
            connector_metadata: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: Some(order_status.order_code.clone()),
            incremental_authorization_allowed: None,
            status_code: item.http_code,
            splits: None,
            payment_account_reference: payment.card_p_a_r.clone(),
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                connector_response,
                ..router_data.resource_common_data.clone()
            },
            response: Ok(payments_response_data),
            ..router_data.clone()
        })
    }
}

// Response transformers - SetupMandate
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<responses::WorldpayxmlSetupMandateResponse, Self>>
    for RouterDataV2<
        SetupMandate,
        PaymentFlowData,
        SetupMandateRequestData<T>,
        PaymentsResponseData,
    >
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<responses::WorldpayxmlSetupMandateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        let router_data = &item.router_data;

        if let Some(error) = &response.reply.error {
            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: router_data.resource_common_data.status,
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    code: error.code.clone(),
                    message: error.message.clone(),
                    reason: Some(error.message.clone()),
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: Some(
                        router_data
                            .resource_common_data
                            .connector_request_reference_id
                            .clone(),
                    ),
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..router_data.clone()
            });
        }

        let order_status = response.reply.order_status.as_ref().ok_or(
            utils::response_deserialization_fail(item.http_code, "worldpayxml: response body did not match the expected format; confirm API version and connector documentation."),
        )?;

        if let Some(error) = &order_status.error {
            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::Failure,
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    code: error.code.clone(),
                    message: error.message.clone(),
                    reason: Some(error.message.clone()),
                    status_code: item.http_code,
                    attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                    connector_transaction_id: Some(order_status.order_code.clone()),
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..router_data.clone()
            });
        }

        let payment = order_status.payment.as_ref().ok_or(
            utils::response_deserialization_fail(item.http_code, "worldpayxml: response body did not match the expected format; confirm API version and connector documentation."),
        )?;

        let status = map_worldpayxml_setup_mandate_status(
            &payment.last_event,
            Some(&router_data.resource_common_data.status),
            item.http_code,
        )?;

        if domain_types::utils::is_payment_failure(status) {
            let return_code = payment.iso8583_return_code.as_ref();
            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    code: return_code
                        .and_then(|code| code.code.clone())
                        .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string()),
                    message: return_code
                        .and_then(|code| code.description.clone())
                        .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string()),
                    reason: return_code.and_then(|code| code.description.clone()),
                    status_code: item.http_code,
                    attempt_status: Some(FlowStatus::Payment(status)),
                    connector_transaction_id: Some(order_status.order_code.clone()),
                    network_decline_code: payment
                        .issuer_response_code
                        .as_ref()
                        .and_then(|code| code.code.clone()),
                    network_advice_code: None,
                    network_error_message: payment
                        .issuer_response_code
                        .as_ref()
                        .and_then(|code| code.description.clone()),
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..router_data.clone()
            });
        }

        // A token-less AUTHORISED reply (tokenisation not enabled on the merchant profile, or a
        // token event conflict) still maps to success with an absent mandate reference. Failing
        // it here was considered and reverted: the reference connector implementation is lenient,
        // and behavioural parity with it takes precedence.
        let payments_response_data = PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(order_status.order_code.clone()),
            redirection_data: None,
            mandate_reference: get_worldpayxml_mandate_reference(order_status, payment),
            connector_metadata: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: Some(order_status.order_code.clone()),
            incremental_authorization_allowed: None,
            status_code: item.http_code,
            splits: None,
            payment_account_reference: payment.card_p_a_r.clone(),
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                connector_response: get_worldpayxml_connector_response(
                    payment,
                    order_status.token.as_ref(),
                    router_data.resource_common_data.payment_method_type,
                ),
                ..router_data.resource_common_data.clone()
            },
            response: Ok(payments_response_data),
            ..router_data.clone()
        })
    }
}

// Response transformers - RepeatPayment
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<responses::WorldpayxmlRepeatPaymentResponse, Self>>
    for RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<responses::WorldpayxmlRepeatPaymentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        let router_data = &item.router_data;

        if let Some(error) = &response.reply.error {
            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: router_data.resource_common_data.status,
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    code: error.code.clone(),
                    message: error.message.clone(),
                    reason: Some(error.message.clone()),
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: Some(
                        router_data
                            .resource_common_data
                            .connector_request_reference_id
                            .clone(),
                    ),
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..router_data.clone()
            });
        }

        let order_status = response.reply.order_status.as_ref().ok_or(
            utils::response_deserialization_fail(item.http_code, "worldpayxml: response body did not match the expected format; confirm API version and connector documentation."),
        )?;

        if let Some(error) = &order_status.error {
            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::Failure,
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    code: error.code.clone(),
                    message: error.message.clone(),
                    reason: Some(error.message.clone()),
                    status_code: item.http_code,
                    attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                    connector_transaction_id: Some(order_status.order_code.clone()),
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..router_data.clone()
            });
        }

        let payment = order_status.payment.as_ref().ok_or(
            utils::response_deserialization_fail(item.http_code, "worldpayxml: response body did not match the expected format; confirm API version and connector documentation."),
        )?;

        let status = map_worldpayxml_authorize_status(
            &payment.last_event,
            router_data.request.capture_method != Some(CaptureMethod::Manual)
                && router_data.request.capture_method != Some(CaptureMethod::ManualMultiple),
            Some(&router_data.resource_common_data.status),
            item.http_code,
        )?;

        // A refused merchant-initiated payment is the case that most needs its decline detail
        // (retry and dunning logic key off it), so surface the ISO 8583 return code the same
        // way the SetupMandate transformer does instead of a bare Failure status.
        if domain_types::utils::is_payment_failure(status) {
            let return_code = payment.iso8583_return_code.as_ref();
            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    code: return_code
                        .and_then(|code| code.code.clone())
                        .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string()),
                    message: return_code
                        .and_then(|code| code.description.clone())
                        .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string()),
                    reason: return_code.and_then(|code| code.description.clone()),
                    status_code: item.http_code,
                    attempt_status: Some(FlowStatus::Payment(status)),
                    connector_transaction_id: Some(order_status.order_code.clone()),
                    network_decline_code: payment
                        .issuer_response_code
                        .as_ref()
                        .and_then(|code| code.code.clone()),
                    network_advice_code: None,
                    network_error_message: payment
                        .issuer_response_code
                        .as_ref()
                        .and_then(|code| code.description.clone()),
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..router_data.clone()
            });
        }

        let payments_response_data = PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(order_status.order_code.clone()),
            redirection_data: None,
            mandate_reference: get_worldpayxml_mandate_reference(order_status, payment),
            connector_metadata: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: Some(order_status.order_code.clone()),
            incremental_authorization_allowed: None,
            status_code: item.http_code,
            splits: None,
            payment_account_reference: payment.card_p_a_r.clone(),
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                connector_response: get_worldpayxml_connector_response(
                    payment,
                    order_status.token.as_ref(),
                    router_data.resource_common_data.payment_method_type,
                ),
                ..router_data.resource_common_data.clone()
            },
            response: Ok(payments_response_data),
            ..router_data.clone()
        })
    }
}

// Response transformers - Capture
impl TryFrom<ResponseRouterData<responses::WorldpayxmlCaptureResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<responses::WorldpayxmlCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        let router_data = &item.router_data;

        // Check for top-level error first
        if let Some(error) = &response.reply.error {
            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::CaptureFailed,
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    code: error.code.clone(),
                    message: error.message.clone(),
                    reason: Some(error.message.clone()),
                    status_code: item.http_code,
                    attempt_status: Some(FlowStatus::Payment(AttemptStatus::CaptureFailed)),
                    connector_transaction_id: None,
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..router_data.clone()
            });
        }

        // Extract ok response
        let ok_response = response.reply.ok.as_ref().ok_or(
            utils::response_deserialization_fail(item.http_code, "worldpayxml: response body did not match the expected format; confirm API version and connector documentation."),
        )?;

        // Extract captureReceived
        let capture_received = &ok_response.capture_received;

        // Build success response
        // Status is CaptureInitiated (capture confirmed but not yet processed)
        // Actual completion must be verified via PSync
        let payments_response_data = PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(capture_received.order_code.clone()),
            redirection_data: None,
            mandate_reference: None,
            connector_metadata: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: Some(capture_received.order_code.clone()),
            incremental_authorization_allowed: None,
            status_code: item.http_code,
            splits: None,
            payment_account_reference: None,
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status: AttemptStatus::CaptureInitiated,
                ..router_data.resource_common_data.clone()
            },
            response: Ok(payments_response_data),
            ..router_data.clone()
        })
    }
}

// ===== VOID POST CAPTURE TRANSFORMERS =====
// Uses <cancelOrRefund/> element which acts as cancel if pre-settlement, refund if post-settlement
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayxmlRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for requests::WorldpayxmlVoidPCRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: WorldpayxmlRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = WorldpayxmlAuthType::try_from(&router_data.connector_config)?;

        // connector_transaction_id is a String directly in PaymentsCancelPostCaptureData
        let order_code = router_data.request.connector_transaction_id.clone();
        let amount = router_data
            .request
            .money
            .as_ref()
            .map(|amount| {
                Ok::<_, Self::Error>(requests::WorldpayxmlAmount {
                    value: super::WorldpayxmlAmountConvertor::convert(amount)?,
                    currency_code: amount.currency(),
                    exponent: get_worldpayxml_exponent(amount.currency())?,
                })
            })
            .transpose()?;

        Ok(Self {
            version: API_VERSION.to_string(),
            merchant_code: auth.merchant_code,
            modify: requests::WorldpayxmlVoidPCModify {
                order_modification: requests::WorldpayxmlVoidPCOrderModification {
                    order_code,
                    cancel_or_refund: requests::WorldpayxmlCancelOrRefund { amount },
                },
            },
        })
    }
}

// Response transformer - VoidPostCapture
impl TryFrom<ResponseRouterData<responses::WorldpayxmlVoidPCResponse, Self>>
    for RouterDataV2<VoidPC, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<responses::WorldpayxmlVoidPCResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        let router_data = &item.router_data;

        // A top-level <error> reply is a declined void; return it as an ErrorResponse.
        if let Some(error) = &response.reply.error {
            let error_response = ErrorResponse {
                code: error.code.clone(),
                message: error.message.clone(),
                reason: Some(error.message.clone()),
                status_code: item.http_code,
                attempt_status: None,
                connector_transaction_id: None,
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            };
            return Ok(Self {
                response: Err(error_response),
                ..router_data.clone()
            });
        }

        // Extract ok response
        let ok_response = response.reply.ok.as_ref().ok_or(
            utils::response_deserialization_fail(item.http_code, "worldpayxml: response body did not match the expected format; confirm API version and connector documentation."),
        )?;

        // Extract order_code from ok element — WorldpayXML may return it as:
        // 1. An attribute on <ok> itself: <ok orderCode="..."/>
        // 2. Inside <cancelOrRefundReceived orderCode="..."/>
        // 3. Inside <cancelReceived orderCode="..."/>
        // 4. Or <ok/> with no orderCode (use connector_transaction_id as fallback)
        let order_code = ok_response
            .order_code
            .clone()
            .or_else(|| {
                ok_response
                    .cancel_or_refund_received
                    .as_ref()
                    .map(|r| r.order_code.clone())
            })
            .or_else(|| {
                ok_response
                    .cancel_received
                    .as_ref()
                    .map(|r| r.order_code.clone())
            })
            .unwrap_or_else(|| router_data.request.connector_transaction_id.clone());

        // Build success response
        // Receipt acknowledges the modification; its final outcome arrives later.
        let payments_response_data = PaymentsResponseData::PostCaptureVoidResponse {
            post_capture_void_status: common_enums::PostCaptureVoidStatus::Pending,
            connector_reference_id: Some(order_code.clone()),
            status_code: item.http_code,
        };

        Ok(Self {
            response: Ok(payments_response_data),
            ..router_data.clone()
        })
    }
}
