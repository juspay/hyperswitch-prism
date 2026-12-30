use super::PaysafePayoutsRouterData;
use crate::connectors::paysafe::transformers::PaysafeAuthType;
use crate::types::ResponseRouterData;
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    pii::Email,
    MinorUnit,
};
use domain_types::{
    connector_flow::{PayoutCreateRecipient, PayoutGet, PayoutTransfer},
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::PaymentMethodDataTypes,
    payouts::{
        payout_method_data::{GiftCardPayout, PayoutMethodData, Wallet},
        payouts_types::{
            PayoutCreateRecipientRequest, PayoutCreateRecipientResponse, PayoutFlowData,
            PayoutGetRequest, PayoutGetResponse, PayoutTransferRequest, PayoutTransferResponse,
        },
    },
    router_data::{ErrorResponse, FlowStatus, PaysafeAccountKind},
    router_data_v2::RouterDataV2,
};
use error_stack::Report;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};
use std::{fmt::Debug, str::FromStr};

fn unsupported_payout_method_error(flow: &str, supported: &str) -> Report<IntegrationError> {
    IntegrationError::NotSupported {
        message: "Payout method is not supported".to_string(),
        connector: "Paysafe",
        context: IntegrationErrorContext {
            additional_context: Some(format!(
                "Paysafe {flow} - only the {supported} payout method is supported"
            )),
            suggested_action: Some(format!("Use a {supported} payout method")),
            doc_url: None,
        },
    }
    .into()
}

fn missing_field(field_name: &'static str, flow: &str) -> Report<IntegrationError> {
    IntegrationError::MissingRequiredField {
        field_name,
        context: IntegrationErrorContext {
            additional_context: Some(format!("Paysafe {flow} - missing required field")),
            suggested_action: None,
            doc_url: None,
        },
    }
    .into()
}

fn build_status_failure_response(
    status_code: u16,
    code: Option<String>,
    message: Option<String>,
    connector_transaction_id: String,
) -> ErrorResponse {
    let code = code
        .filter(|code| !code.is_empty())
        .unwrap_or_else(|| NO_ERROR_CODE.to_owned());
    let message = message
        .filter(|message| !message.is_empty())
        .unwrap_or_else(|| NO_ERROR_MESSAGE.to_owned());
    ErrorResponse {
        status_code,
        code,
        message: message.clone(),
        reason: Some(message),
        attempt_status: Some(FlowStatus::Payout(common_enums::PayoutStatus::Failure)),
        connector_transaction_id: Some(connector_transaction_id),
        ..Default::default()
    }
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
struct PaysafePaymentHandleMeta {
    payment_handle_token: Secret<String>,
}

fn to_payment_handle_meta(
    connector_meta: Option<serde_json::Value>,
) -> Result<PaysafePaymentHandleMeta, Report<IntegrationError>> {
    let json = connector_meta
        .ok_or_else(|| missing_field("payout_connector_metadata", "Payout Transfer"))?;
    serde_json::from_value(json).map_err(|_| {
        IntegrationError::InvalidDataFormat {
            field_name: "payout_connector_metadata",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "Paysafe Payout Transfer - failed to parse payout_connector_metadata"
                        .to_string(),
                ),
                suggested_action: None,
                doc_url: None,
            },
        }
        .into()
    })
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PaysafePaymentHandleRequest {
    merchant_ref_num: String,
    transaction_type: PaysafeTransactionType,
    #[serde(skip_serializing_if = "Option::is_none")]
    account_id: Option<Secret<String>>,
    payment_type: PaysafePaymentType,
    amount: MinorUnit,
    currency_code: common_enums::Currency,
    #[serde(flatten)]
    payout_method: PaysafePayoutMethod,
    #[serde(skip_serializing_if = "Option::is_none")]
    profile: Option<PaysafeCustomerProfileDetails>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum PaysafeTransactionType {
    StandaloneCredit,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "UPPERCASE")]
enum PaysafePaymentType {
    Paysafecard,
    Skrill,
    #[serde(rename = "SKRILL1TAP")]
    SkrillOneTap,
    Neteller,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(untagged)]
enum PaysafePayoutMethod {
    Paysafecard {
        paysafecard: PaysafePaysafecardPayout,
    },
    Skrill {
        skrill: PaysafeSkrillPayout,
    },
    SkrillOneTap {
        #[serde(rename = "skrill1tap")]
        skrill_one_tap: PaysafeSkrillOneTapPayout,
    },
    Neteller {
        neteller: PaysafeWalletPayout,
    },
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct PaysafeWalletPayout {
    consumer_id: Email,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct PaysafeSkrillOneTapPayout {
    consumer_id: Secret<String>,
    email_subject: String,
    email_message: String,
}

// Paysafe rejects Skrill standalone-credit handles without both notification fields (5068).
const SKRILL_PAYOUT_EMAIL_SUBJECT: &str = "Payout";
const SKRILL_PAYOUT_EMAIL_MESSAGE: &str = "You have received a payout.";

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct PaysafeSkrillPayout {
    consumer_id: Email,
    email_subject: String,
    email_message: String,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PaysafePaysafecardPayout {
    consumer_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    psc_id: Option<Secret<String>>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PaysafeCustomerProfileDetails {
    first_name: Secret<String>,
    last_name: Secret<String>,
    email: Email,
    date_of_birth: CustomerDateOfBirth,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct CustomerDateOfBirth {
    day: Secret<u8>,
    month: Secret<u8>,
    year: Secret<i32>,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaysafePayoutsRouterData<
            RouterDataV2<
                PayoutCreateRecipient,
                PayoutFlowData,
                PayoutCreateRecipientRequest<T>,
                PayoutCreateRecipientResponse,
            >,
            T,
        >,
    > for PaysafePaymentHandleRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: PaysafePayoutsRouterData<
            RouterDataV2<
                PayoutCreateRecipient,
                PayoutFlowData,
                PayoutCreateRecipientRequest<T>,
                PayoutCreateRecipientResponse,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let item = &item.router_data;

        let merchant_ref_num = item
            .resource_common_data
            .connector_request_reference_id
            .clone();

        let email_subject = SKRILL_PAYOUT_EMAIL_SUBJECT.to_string();
        let email_message = item
            .resource_common_data
            .description
            .clone()
            .filter(|description| !description.trim().is_empty())
            .unwrap_or_else(|| SKRILL_PAYOUT_EMAIL_MESSAGE.to_string());

        let (account_kind, wallet_method) = match item.request.payout_method_data.as_ref() {
            Some(PayoutMethodData::GiftCard(GiftCardPayout::PaySafeCard(_))) => {
                (PaysafeAccountKind::PaysafeGiftCard, None)
            }
            Some(PayoutMethodData::Wallet(Wallet::Skrill(skrill))) => (
                PaysafeAccountKind::Skrill,
                Some((
                    PaysafePaymentType::Skrill,
                    PaysafePayoutMethod::Skrill {
                        skrill: PaysafeSkrillPayout {
                            consumer_id: skrill.email.clone(),
                            email_subject,
                            email_message,
                        },
                    },
                )),
            ),
            Some(PayoutMethodData::Wallet(Wallet::SkrillOneTap(one_tap))) => (
                PaysafeAccountKind::SkrillOneTap,
                Some((
                    PaysafePaymentType::SkrillOneTap,
                    PaysafePayoutMethod::SkrillOneTap {
                        skrill_one_tap: PaysafeSkrillOneTapPayout {
                            consumer_id: one_tap.consumer_id.clone(),
                            email_subject,
                            email_message,
                        },
                    },
                )),
            ),
            Some(PayoutMethodData::Wallet(Wallet::Neteller(neteller))) => (
                PaysafeAccountKind::Neteller,
                Some((
                    PaysafePaymentType::Neteller,
                    PaysafePayoutMethod::Neteller {
                        neteller: PaysafeWalletPayout {
                            consumer_id: neteller.email.clone(),
                        },
                    },
                )),
            ),
            // Closed-loop payout: psp_token is the wallet account returned as
            // sender_payment_instrument_id on the pay-in.
            Some(PayoutMethodData::Passthrough(passthrough)) => {
                let consumer_id =
                    Email::from_str(passthrough.psp_token.peek()).map_err(|_| {
                        IntegrationError::InvalidDataFormat {
                            field_name: "payout_method_data.passthrough.psp_token",
                            context: IntegrationErrorContext {
                                additional_context: Some(
                                    "Paysafe Payout Create Recipient - psp_token must be the wallet account email returned as sender_payment_instrument_id"
                                        .to_string(),
                                ),
                                suggested_action: None,
                                doc_url: None,
                            },
                        }
                    })?;
                match passthrough.token_type {
                    common_enums::PaymentMethodType::Skrill => (
                        PaysafeAccountKind::Skrill,
                        Some((
                            PaysafePaymentType::Skrill,
                            PaysafePayoutMethod::Skrill {
                                skrill: PaysafeSkrillPayout {
                                    consumer_id,
                                    email_subject,
                                    email_message,
                                },
                            },
                        )),
                    ),
                    common_enums::PaymentMethodType::Neteller => (
                        PaysafeAccountKind::Neteller,
                        Some((
                            PaysafePaymentType::Neteller,
                            PaysafePayoutMethod::Neteller {
                                neteller: PaysafeWalletPayout { consumer_id },
                            },
                        )),
                    ),
                    _ => {
                        return Err(unsupported_payout_method_error(
                            "Payout Create Recipient",
                            "Skrill or Neteller passthrough",
                        ));
                    }
                }
            }
            Some(_) | None => {
                return Err(unsupported_payout_method_error(
                    "Payout Create Recipient",
                    "paysafecard, Skrill, Skrill 1-Tap, Neteller, or passthrough",
                ));
            }
        };

        let account_id = match PaysafeAuthType::try_from(&item.connector_config)?.account_id {
            Some(account_map) if wallet_method.is_some() => {
                // Proto maps serialize an omitted slot as {}, so empty maps are also absent.
                let method_configured = match account_kind {
                    PaysafeAccountKind::Skrill => account_map
                        .skrill
                        .as_ref()
                        .is_some_and(|accounts| !accounts.is_empty()),
                    PaysafeAccountKind::SkrillOneTap => account_map
                        .skrill_one_tap
                        .as_ref()
                        .is_some_and(|accounts| !accounts.is_empty()),
                    PaysafeAccountKind::Neteller => account_map
                        .neteller
                        .as_ref()
                        .is_some_and(|accounts| !accounts.is_empty()),
                    PaysafeAccountKind::CardNoThreeDs
                    | PaysafeAccountKind::CardThreeDs
                    | PaysafeAccountKind::Ach
                    | PaysafeAccountKind::Interac
                    | PaysafeAccountKind::ApplePay(_)
                    | PaysafeAccountKind::PaysafeGiftCard => false,
                };
                if method_configured {
                    // An explicitly configured wallet slot must resolve in the payout currency.
                    // Never hide an invalid slot and let Paysafe select a different account.
                    Some(account_map.get_account_id(account_kind, item.request.source_currency)?)
                } else {
                    None
                }
            }
            Some(account_map) => account_map
                .get_account_id(account_kind, item.request.source_currency)
                .ok(), // Preserve the existing optional paysafecard account behavior.
            None => None,
        };

        if let Some((payment_type, payout_method)) = wallet_method {
            // Browser return links are not required for standalone credits.
            return Ok(Self {
                merchant_ref_num,
                transaction_type: PaysafeTransactionType::StandaloneCredit,
                account_id,
                payment_type,
                amount: item.request.amount,
                currency_code: item.request.source_currency,
                payout_method,
                profile: None,
            });
        }

        let customer_details = item.request.customer.as_ref();

        let billing_address = item
            .request
            .address
            .as_ref()
            .and_then(|address| address.billing_address.as_ref());

        let email = billing_address
            .and_then(|billing| billing.email.clone())
            .or_else(|| customer_details.and_then(|customer| customer.email.clone()))
            .ok_or_else(|| {
                missing_field(
                    "request.customer.email or request.billing_address.email",
                    "Payout Create Recipient",
                )
            })?;

        let consumer_id = customer_details
            .and_then(|customer_details| customer_details.merchant_customer_id.clone())
            .ok_or_else(|| {
                missing_field(
                    "request.customer.merchant_customer_id",
                    "Payout Create Recipient",
                )
            })?;

        let gift_card = match item.request.payout_method_data.as_ref() {
            Some(PayoutMethodData::GiftCard(GiftCardPayout::PaySafeCard(card))) => card,
            _ => {
                return Err(unsupported_payout_method_error(
                    "Payout Create Recipient",
                    "gift card (paysafecard account)",
                ))
            }
        };

        let psc_id = gift_card.paysafecard_account_id.clone();

        let paysafecard = PaysafePaysafecardPayout {
            consumer_id,
            psc_id,
        };

        let date_of_birth = item
            .request
            .get_sender_date_of_birth()
            .ok_or_else(|| {
                missing_field(
                    "request.sender_details.individual.date_of_birth",
                    "Payout Create Recipient",
                )
            })?
            .peek();

        let profile = PaysafeCustomerProfileDetails {
            first_name: billing_address
                .and_then(|address| address.address.as_ref())
                .and_then(|address| address.first_name.clone())
                .ok_or_else(|| {
                    missing_field(
                        "request.billing_address.first_name",
                        "Payout Create Recipient",
                    )
                })?,
            last_name: billing_address
                .and_then(|address| address.address.as_ref())
                .and_then(|address| address.last_name.clone())
                .ok_or_else(|| {
                    missing_field(
                        "request.billing_address.last_name",
                        "Payout Create Recipient",
                    )
                })?,
            email,
            date_of_birth: CustomerDateOfBirth {
                day: Secret::new(date_of_birth.day()),
                month: Secret::new(u8::from(date_of_birth.month())),
                year: Secret::new(date_of_birth.year()),
            },
        };

        Ok(Self {
            merchant_ref_num,
            transaction_type: PaysafeTransactionType::StandaloneCredit,
            account_id,
            payment_type: PaysafePaymentType::Paysafecard,
            amount: item.request.amount,
            currency_code: item.request.source_currency,
            payout_method: PaysafePayoutMethod::Paysafecard { paysafecard },
            profile: Some(profile),
        })
    }
}

#[derive(Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PaysafePaymentHandleResponse {
    pub id: String,
    pub payment_handle_token: Secret<String>,
    pub status: PaysafeHandleStatus,
    pub gateway_reconciliation_id: Option<String>,
    pub gateway_response: Option<PaysafeGatewayResponse>,
}

#[derive(Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "UPPERCASE")]
pub enum PaysafeHandleStatus {
    Initiated,
    Payable,
    Processing,
    Failed,
    Expired,
    Completed,
}

#[derive(Debug, Deserialize, Serialize, PartialEq)]
pub struct PaysafeGatewayResponse {
    pub code: Option<String>,
    pub description: Option<String>,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<PaysafePaymentHandleResponse, Self>>
    for RouterDataV2<
        PayoutCreateRecipient,
        PayoutFlowData,
        PayoutCreateRecipientRequest<T>,
        PayoutCreateRecipientResponse,
    >
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PaysafePaymentHandleResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let payout_status = match item.response.status {
            PaysafeHandleStatus::Failed | PaysafeHandleStatus::Expired => {
                common_enums::PayoutStatus::Failure
            }
            PaysafeHandleStatus::Initiated | PaysafeHandleStatus::Processing => {
                common_enums::PayoutStatus::Initiated
            }
            PaysafeHandleStatus::Payable | PaysafeHandleStatus::Completed => {
                common_enums::PayoutStatus::RequiresFulfillment
            }
        };

        let response = if payout_status == common_enums::PayoutStatus::Failure {
            let gateway_response = item.response.gateway_response.as_ref();
            Err(build_status_failure_response(
                item.http_code,
                gateway_response.and_then(|response| response.code.clone()),
                gateway_response.and_then(|response| response.description.clone()),
                item.response.id.clone(),
            ))
        } else {
            let payout_connector_metadata = Some(Secret::new(serde_json::json!({
                "payment_handle_token": item.response.payment_handle_token,
            })));
            Ok(PayoutCreateRecipientResponse {
                merchant_payout_id: item.router_data.request.merchant_payout_id.clone(),
                payout_status,
                connector_payout_id: Some(item.response.id),
                status_code: item.http_code,
                payout_connector_metadata,
            })
        };

        Ok(Self {
            response,
            ..item.router_data
        })
    }
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PaysafeStandaloneCreditRequest {
    merchant_ref_num: String,
    payment_handle_token: Secret<String>,
    amount: MinorUnit,
    currency_code: common_enums::Currency,
    description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    merchant_descriptor: Option<PaysafeMerchantDescriptor>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct PaysafeMerchantDescriptor {
    dynamic_descriptor: String,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaysafePayoutsRouterData<
            RouterDataV2<
                PayoutTransfer,
                PayoutFlowData,
                PayoutTransferRequest<T>,
                PayoutTransferResponse,
            >,
            T,
        >,
    > for PaysafeStandaloneCreditRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: PaysafePayoutsRouterData<
            RouterDataV2<
                PayoutTransfer,
                PayoutFlowData,
                PayoutTransferRequest<T>,
                PayoutTransferResponse,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let item = &item.router_data;
        match item.request.payout_method_data.as_ref() {
            Some(PayoutMethodData::GiftCard(GiftCardPayout::PaySafeCard(_)))
            | Some(PayoutMethodData::Wallet(Wallet::Skrill(_)))
            | Some(PayoutMethodData::Wallet(Wallet::SkrillOneTap(_)))
            | Some(PayoutMethodData::Wallet(Wallet::Neteller(_)))
            | Some(PayoutMethodData::Passthrough(_)) => {}
            _ => {
                return Err(unsupported_payout_method_error(
                    "Payout Transfer",
                    "paysafecard, Skrill, Skrill 1-Tap, or Neteller",
                ))
            }
        }

        let handle_meta = to_payment_handle_meta(
            item.request
                .payout_connector_metadata
                .clone()
                .map(|secret| secret.expose()),
        )?;

        let merchant_ref_num = item
            .resource_common_data
            .connector_request_reference_id
            .clone();

        let merchant_descriptor = item
            .request
            .billing_descriptor
            .as_ref()
            .and_then(|descriptor| descriptor.statement_descriptor.as_ref())
            // A blank descriptor carries nothing, so it is not sent.
            .filter(|descriptor| !descriptor.trim().is_empty())
            .map(|descriptor| {
                if descriptor.chars().count() > 20 {
                    return Err(IntegrationError::InvalidDataFormat {
                        field_name: "billing_descriptor.statement_descriptor",
                        context: IntegrationErrorContext {
                            additional_context: Some(
                                "Paysafe payout merchant descriptor must not exceed 20 characters"
                                    .to_string(),
                            ),
                            ..Default::default()
                        },
                    });
                }
                Ok(PaysafeMerchantDescriptor {
                    dynamic_descriptor: descriptor.clone(),
                })
            })
            .transpose()?;

        Ok(Self {
            merchant_ref_num,
            amount: item.request.money.amount(),
            // Same currency as the amount; the credit must match its payment handle.
            currency_code: item.request.money.currency(),
            payment_handle_token: handle_meta.payment_handle_token,
            description: item.resource_common_data.description.clone(),
            merchant_descriptor,
        })
    }
}

#[derive(Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PaysafeStandaloneCreditResponse {
    pub id: String,
    pub status: PaysafeTransactionRequestStatus,
    pub gateway_reconciliation_id: Option<String>,
    pub error: Option<PaysafeStandaloneCreditError>,
}

#[derive(Debug, Deserialize, Serialize, PartialEq)]
pub struct PaysafeStandaloneCreditError {
    pub code: Option<String>,
    pub message: Option<String>,
}

impl PaysafeStandaloneCreditResponse {
    /// Error to return for a credit that Paysafe reports as failed.
    fn failure_response(&self, status_code: u16) -> Option<ErrorResponse> {
        matches!(
            self.status,
            PaysafeTransactionRequestStatus::Failed | PaysafeTransactionRequestStatus::Error
        )
        .then(|| {
            build_status_failure_response(
                status_code,
                self.error.as_ref().and_then(|error| error.code.clone()),
                self.error.as_ref().and_then(|error| error.message.clone()),
                self.id.clone(),
            )
        })
    }
}

// Separate name keeps the macro-generated Get response template distinct from Transfer.
pub type PaysafePayoutGetResponse = PaysafeStandaloneCreditResponse;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "UPPERCASE")]
pub enum PaysafeTransactionRequestStatus {
    Received,
    Initiated,
    Pending,
    Processing,
    Held,
    Failed,
    Error,
    Cancelled,
    Expired,
    Completed,
}

impl From<PaysafeTransactionRequestStatus> for common_enums::PayoutStatus {
    fn from(item: PaysafeTransactionRequestStatus) -> Self {
        match item {
            PaysafeTransactionRequestStatus::Received
            | PaysafeTransactionRequestStatus::Initiated => Self::Initiated,
            PaysafeTransactionRequestStatus::Pending
            | PaysafeTransactionRequestStatus::Processing
            | PaysafeTransactionRequestStatus::Held => Self::Pending,
            PaysafeTransactionRequestStatus::Completed => Self::Success,
            PaysafeTransactionRequestStatus::Failed | PaysafeTransactionRequestStatus::Error => {
                Self::Failure
            }
            PaysafeTransactionRequestStatus::Cancelled => Self::Cancelled,
            PaysafeTransactionRequestStatus::Expired => Self::Expired,
        }
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<PaysafeStandaloneCreditResponse, Self>>
    for RouterDataV2<
        PayoutTransfer,
        PayoutFlowData,
        PayoutTransferRequest<T>,
        PayoutTransferResponse,
    >
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PaysafeStandaloneCreditResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = match item.response.failure_response(item.http_code) {
            Some(error_response) => Err(error_response),
            None => Ok(PayoutTransferResponse {
                merchant_payout_id: item.router_data.request.merchant_payout_id.clone(),
                payout_status: common_enums::PayoutStatus::from(item.response.status),
                connector_payout_id: Some(item.response.id),
                status_code: item.http_code,
            }),
        };

        Ok(Self {
            response,
            ..item.router_data
        })
    }
}

impl TryFrom<ResponseRouterData<PaysafeStandaloneCreditResponse, Self>>
    for RouterDataV2<PayoutGet, PayoutFlowData, PayoutGetRequest, PayoutGetResponse>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PaysafeStandaloneCreditResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = match item.response.failure_response(item.http_code) {
            Some(error_response) => Err(error_response),
            None => Ok(PayoutGetResponse {
                merchant_payout_id: item.router_data.request.merchant_payout_id.clone(),
                payout_status: common_enums::PayoutStatus::from(item.response.status),
                connector_payout_id: Some(item.response.id),
                status_code: item.http_code,
            }),
        };

        Ok(Self {
            response,
            ..item.router_data
        })
    }
}
