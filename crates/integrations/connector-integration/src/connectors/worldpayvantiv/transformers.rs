use std::{borrow::Cow, collections::HashMap};

use common_enums::{self, CountryAlpha2, Currency};
use common_utils::{id_type::CustomerId, types::MinorUnit, StringMajorUnit};
use domain_types::{
    connector_flow::{
        Authorize, Capture, IncrementalAuthorization, PSync, RSync, Refund, RepeatPayment, Void,
        VoidPC,
    },
    connector_types::{
        MandateReference, MandateReferenceId, PaymentFlowData, PaymentVoidData,
        PaymentsAuthorizeData, PaymentsCancelPostCaptureData, PaymentsCaptureData,
        PaymentsIncrementalAuthorizationData, PaymentsResponseData, PaymentsSyncData,
        RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData, RepeatPaymentData,
        ResponseId,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::{
        AdditionalPaymentData, PaymentMethodData, PaymentMethodDataTypes, RawCardNumber, WalletData,
    },
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    ResponseTransformationErrorContext,
};
use error_stack::{Report, ResultExt};
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use crate::{
    connectors::worldpayvantiv::WorldpayvantivRouterData, types::ResponseRouterData, utils,
};

mod common;
mod psync;
mod refund;
mod rsync;
mod void;

pub use common::*;

pub const BASE64_ENGINE: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

pub type WorldpayvantivAuthorizeRequest<T> = WorldpayvantivXmlRequest<T>;
pub type WorldpayvantivRepeatPaymentRequest<T> = WorldpayvantivXmlRequest<T>;
pub type WorldpayvantivRepeatPaymentResponse = CnpOnlineResponse;

// TryFrom implementations for macro integration
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayvantivRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for WorldpayvantivAuthorizeRequest<T>
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: WorldpayvantivRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let payment_method_data = &item.router_data.request.payment_method_data;
        let order_source = OrderSource::from(payment_method_data.clone());

        // Handle payment info directly without generic constraints
        let payment_info = match payment_method_data {
            PaymentMethodData::Card(card_data) => {
                let card_type = match card_data.card_network.clone() {
                    Some(network) => WorldpayvativCardType::try_from(network)?,
                    None => {
                        // Fallback to BIN-based card issuer detection
                        let card_issuer =
                            domain_types::utils::get_card_issuer(card_data.card_number.peek())?;
                        WorldpayvativCardType::try_from(&card_issuer)?
                    }
                };

                let year_str = card_data.card_exp_year.peek();
                let formatted_year = if year_str.len() == 4 {
                    &year_str[2..]
                } else {
                    year_str
                };
                let exp_date = format!("{}{}", card_data.card_exp_month.peek(), formatted_year);

                let worldpay_card = WorldpayvantivCardData {
                    card_type,
                    number: card_data.card_number.clone(),
                    exp_date: exp_date.into(),
                    card_validation_num: Some(card_data.card_cvc.clone()),
                };

                PaymentInfo::Card(CardData {
                    card: worldpay_card,
                    processing_type: None,
                    network_transaction_id: None,
                })
            }
            _ => {
                return Err(IntegrationError::NotSupported {
                    message: "Payment method".to_string(),
                    connector: "worldpayvantiv",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Worldpay Vantiv authorization supports card payment data only."
                                .to_owned(),
                        ),
                        ..Default::default()
                    },
                }
                .into());
            }
        };

        let request = build_payment_request(
            &item.router_data,
            item.router_data.request.currency,
            item.router_data.request.money.amount(),
            item.router_data.request.is_auto_capture(),
            order_source,
            payment_info,
        )?;
        Self::try_from(request.cnp_request)
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayvantivRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for WorldpayvantivRepeatPaymentRequest<T>
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: WorldpayvantivRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let request = &item.router_data.request;
        let payment_info = get_repeat_payment_info(request)?;
        let order_source = match request.payment_channel.as_ref() {
            Some(common_enums::PaymentChannel::MailOrder) => OrderSource::MailOrder,
            Some(common_enums::PaymentChannel::TelephoneOrder) => OrderSource::Telephone,
            _ => OrderSource::Ecommerce,
        };
        let request = build_payment_request(
            &item.router_data,
            request.currency,
            request.money.amount(),
            request.is_auto_capture(),
            order_source,
            payment_info,
        )?;
        Self::try_from(request.cnp_request)
    }
}

fn get_repeat_payment_info<T: PaymentMethodDataTypes>(
    request: &RepeatPaymentData<T>,
) -> Result<PaymentInfo<T>, Report<IntegrationError>> {
    match &request.mandate_reference {
        MandateReferenceId::ConnectorMandateId(mandate) => {
            let cnp_token = mandate.get_connector_mandate_id().ok_or(
                IntegrationError::MissingConnectorMandateID {
                    context: IntegrationErrorContext {
                        additional_context: Some("Connector mandate payments require the Worldpay Vantiv cnpToken as the connector mandate ID.".to_owned()),
                        ..Default::default()
                    },
                },
            )?;
            let card = match request.additional_payment_data.as_ref() {
                Some(AdditionalPaymentData::Card(card)) => card,
                _ => return Err(utils::missing_field_err("additional_payment_data.card")()),
            };
            let month = card
                .card_exp_month
                .as_ref()
                .ok_or_else(utils::missing_field_err(
                    "additional_payment_data.card.card_exp_month",
                ))?;
            let year = card
                .card_exp_year
                .as_ref()
                .ok_or_else(utils::missing_field_err(
                    "additional_payment_data.card.card_exp_year",
                ))?;
            let exp_date = format_token_expiry(month, year)?;
            let original_network_transaction_id = mandate
                .get_network_transaction_id()
                .map(Secret::new)
                .or_else(|| {
                    mandate.get_mandate_metadata().and_then(|metadata| {
                        serde_json::from_value::<WorldpayvantivMandateMetadata>(metadata.expose())
                            .ok()
                            .and_then(|metadata| metadata.network_transaction_id)
                    })
                });
            Ok(PaymentInfo::Token(TokenData {
                token: TokenizationData {
                    cnp_token: Secret::new(cnp_token),
                    exp_date,
                },
                original_network_transaction_id,
            }))
        }
        MandateReferenceId::NetworkMandateId(mandate) => {
            let (number, month, year, network) = match &request.payment_method_data {
                PaymentMethodData::Card(card) => (
                    &card.card_number,
                    &card.card_exp_month,
                    &card.card_exp_year,
                    &card.card_network,
                ),
                PaymentMethodData::CardDetailsForNetworkTransactionId(card) => (
                    &card.card_number,
                    &card.card_exp_month,
                    &card.card_exp_year,
                    &card.card_network,
                ),
                _ => {
                    return Err(IntegrationError::NotSupported {
                        message: "Network mandate payments require card details".into(),
                        connector: "worldpayvantiv",
                        context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Provide the card number and expiry with the network transaction ID, or use a connector mandate ID with token expiry in additional_payment_data.card."
                            .to_owned(),
                    ),
                    ..Default::default()
                },
                    }
                    .into())
                }
            };
            let card_type = match network.clone() {
                Some(network) => WorldpayvativCardType::try_from(network)?,
                None => WorldpayvativCardType::try_from(&domain_types::utils::get_card_issuer(
                    number.peek(),
                )?)?,
            };
            Ok(PaymentInfo::Card(CardData {
                card: WorldpayvantivCardData {
                    card_type,
                    number: number.clone(),
                    exp_date: format_token_expiry(month, year)?,
                    card_validation_num: None,
                },
                processing_type: Some(VantivProcessingType::MerchantInitiatedCOF),
                network_transaction_id: Some(Secret::new(mandate.network_transaction_id.clone())),
            }))
        }
        MandateReferenceId::NetworkTokenWithNTI(_) => Err(IntegrationError::NotSupported {
            message: "Network token mandate payments".into(),
            connector: "worldpayvantiv",
            context: IntegrationErrorContext {
                additional_context: Some("Worldpay Vantiv repeat payments do not support network tokens with a network transaction ID.".to_owned()),
                ..Default::default()
            },
        }
        .into()),
    }
}

fn format_token_expiry(
    month: &Secret<String>,
    year: &Secret<String>,
) -> Result<Secret<String>, Report<IntegrationError>> {
    let year = utils::get_expiry_year_2_digit(year.peek(), "card_exp_year")?;
    Ok(Secret::new(format!("{:0>2}{year}", month.peek())))
}

pub(super) mod worldpayvantiv_constants {
    pub const WORLDPAYVANTIV_VERSION: &str = "12.30";
    #[allow(dead_code)]
    pub const XML_VERSION: &str = "1.0";
    #[allow(dead_code)]
    pub const XML_ENCODING: &str = "UTF-8";
    #[allow(dead_code)]
    pub const XML_STANDALONE: &str = "yes";
    pub const XMLNS: &str = "http://www.vantivcnp.com/schema";
    pub const MAX_PAYMENT_REFERENCE_ID_LENGTH: usize = 28;
    #[allow(dead_code)]
    pub const XML_CHARGEBACK: &str = "http://www.vantivcnp.com/chargebacks";
    #[allow(dead_code)]
    pub const MAC_FIELD_NUMBER: &str = "39";
    #[allow(dead_code)]
    pub const CUSTOMER_ID_MAX_LENGTH: usize = 50;
    #[allow(dead_code)]
    pub const CUSTOMER_REFERENCE_MAX_LENGTH: usize = 17;
}

// Sync error response
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VantivSyncErrorResponse {
    pub error_messages: Vec<String>,
}

// Dispute structures
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename = "chargebackRetrievalResponse", rename_all = "camelCase")]
pub struct ChargebackRetrievalResponse {
    #[serde(rename = "@xmlns")]
    pub xmlns: String,
    pub transaction_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chargeback_case: Option<Vec<ChargebackCase>>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ChargebackCase {
    pub case_id: String,
    pub merchant_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub day_issued_by_bank: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date_received_by_vantiv_cnp: Option<String>,
    pub vantiv_cnp_txn_id: String,
    pub cycle: String,
    pub order_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_number_last4: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_type: Option<String>,
    pub chargeback_amount: MinorUnit,
    pub chargeback_currency_type: Currency,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_txn_day: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chargeback_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason_code_description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_queue: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acquirer_reference_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chargeback_reference_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payment_amount: Option<MinorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_by_day: Option<String>,
    pub activity: Vec<Activity>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub activity_date: String,
    pub activity_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_queue: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_queue: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settlement_amount: Option<MinorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename = "chargebackUpdateRequest", rename_all = "camelCase")]
pub struct ChargebackUpdateRequest {
    #[serde(rename = "@xmlns")]
    pub xmlns: String,
    pub activity_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChargebackDocumentUploadResponse {
    pub response_message: String,
    pub response_code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document_id: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VantivDisputeErrorResponse {
    pub errors: Vec<ErrorInfo>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorInfo {
    pub error: String,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<CnpOnlineResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<CnpOnlineResponse, Self>) -> Result<Self, Self::Error> {
        let is_auto_capture = item.router_data.request.is_auto_capture();
        handle_payment_response(item, is_auto_capture)
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<CnpOnlineResponse, Self>>
    for RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<CnpOnlineResponse, Self>) -> Result<Self, Self::Error> {
        let is_auto_capture = item.router_data.request.is_auto_capture();
        handle_payment_response(item, is_auto_capture)
    }
}

// Helper functions for creating RawCardNumber from different sources
#[allow(dead_code)]
fn create_raw_card_number_from_string<T: PaymentMethodDataTypes>(
    card_string: String,
) -> Result<RawCardNumber<T>, Report<IntegrationError>>
where
    T::Inner: From<String>,
{
    Ok(RawCardNumber(T::Inner::from(card_string)))
}

#[allow(dead_code)]
fn get_payment_info<T: PaymentMethodDataTypes>(
    payment_method_data: &PaymentMethodData<T>,
) -> Result<PaymentInfo<T>, Report<IntegrationError>>
where
    T::Inner: From<String> + Clone,
{
    match payment_method_data {
        PaymentMethodData::Card(card_data) => {
            let card_type = match card_data.card_network.clone() {
                Some(network) => WorldpayvativCardType::try_from(network)?,
                None => {
                    // Fallback to BIN-based card issuer detection
                    let card_issuer =
                        domain_types::utils::get_card_issuer(card_data.card_number.peek())?;
                    WorldpayvativCardType::try_from(&card_issuer)?
                }
            };

            let year_str = card_data.card_exp_year.peek();
            let formatted_year = if year_str.len() == 4 {
                &year_str[2..]
            } else {
                year_str
            };
            let exp_date = format!("{}{}", card_data.card_exp_month.peek(), formatted_year);

            let worldpay_card = WorldpayvantivCardData {
                card_type,
                number: card_data.card_number.clone(),
                exp_date: exp_date.into(),
                card_validation_num: Some(card_data.card_cvc.clone()),
            };

            Ok(PaymentInfo::Card(CardData {
                card: worldpay_card,
                processing_type: None,
                network_transaction_id: None,
            }))
        }
        PaymentMethodData::Wallet(wallet_data) => {
            match wallet_data {
                WalletData::ApplePay(apple_pay_data) => {
                    match apple_pay_data
                        .payment_data
                        .get_decrypted_apple_pay_payment_data_optional()
                    {
                        Some(apple_pay_decrypted_data) => {
                            let card_type = determine_apple_pay_card_type(
                                &apple_pay_data.payment_method.network,
                            )?;
                            let expiry_month = apple_pay_decrypted_data.get_expiry_month();
                            let expiry_year = apple_pay_decrypted_data.get_four_digit_expiry_year();
                            let formatted_year = &expiry_year.expose()[2..];
                            let exp_date = format!("{}{}", expiry_month.expose(), formatted_year);

                            let card_number_string = apple_pay_decrypted_data
                                .application_primary_account_number
                                .get_card_no();
                            let raw_card_number =
                                create_raw_card_number_from_string::<T>(card_number_string)?;

                            let worldpay_card = WorldpayvantivCardData {
                                card_type,
                                number: raw_card_number,
                                exp_date: exp_date.into(),
                                card_validation_num: None,
                            };

                            Ok(PaymentInfo::Card(CardData {
                                card: worldpay_card,
                                processing_type: None,
                                network_transaction_id: None,
                            }))
                        }
                        None => Err(IntegrationError::MissingRequiredField {
                            field_name: "apple_pay_decrypted_data",
                            context: IntegrationErrorContext {
                                additional_context: Some("Apple Pay card conversion requires decrypted payment data containing the account number and expiry.".to_owned()),
                                ..Default::default()
                            },
                        }
                        .into()),
                    }
                }
                WalletData::GooglePay(google_pay_data) => {
                    match &google_pay_data.tokenization_data {
                        domain_types::payment_method_data::GpayTokenizationData::Decrypted(
                            google_pay_decrypted_data,
                        ) => {
                            let card_type =
                                determine_google_pay_card_type(&google_pay_data.info.card_network)?;
                            let expiry_month = google_pay_decrypted_data
                                .get_expiry_month()
                                .change_context(IntegrationError::InvalidDataFormat {
                                    field_name: "google_pay_decrypted_data.card_exp_month",
                                    context: IntegrationErrorContext {
                                        additional_context: Some("The expiry month in the decrypted Google Pay payment data could not be formatted.".to_owned()),
                                        ..Default::default()
                                    },
                                })?;
                            let expiry_year = google_pay_decrypted_data
                                .get_four_digit_expiry_year()
                                .change_context(IntegrationError::InvalidDataFormat {
                                    field_name: "google_pay_decrypted_data.card_exp_year",
                                    context: IntegrationErrorContext {
                                        additional_context: Some("The expiry year in the decrypted Google Pay payment data could not be formatted as a four-digit year.".to_owned()),
                                        ..Default::default()
                                    },
                                })?;
                            let formatted_year = &expiry_year.expose()[2..];
                            let exp_date = format!("{}{}", expiry_month.expose(), formatted_year);

                            let card_number_string = google_pay_decrypted_data
                                .application_primary_account_number
                                .get_card_no();
                            let raw_card_number =
                                create_raw_card_number_from_string::<T>(card_number_string)?;

                            let worldpay_card = WorldpayvantivCardData {
                                card_type,
                                number: raw_card_number,
                                exp_date: exp_date.into(),
                                card_validation_num: None, // Google Pay doesn't provide CVV
                            };

                            Ok(PaymentInfo::Card(CardData {
                                card: worldpay_card,
                                processing_type: None,
                                network_transaction_id: None,
                            }))
                        }
                        domain_types::payment_method_data::GpayTokenizationData::Encrypted(_) => {
                            Err(IntegrationError::MissingRequiredField {
                                field_name: "google_pay_decrypted_data",
                                context: IntegrationErrorContext {
                                    additional_context: Some("Google Pay card conversion requires decrypted payment data; an encrypted token cannot be converted to card details.".to_owned()),
                                    ..Default::default()
                                },
                            }
                            .into())
                        }
                    }
                }
                _ => Err(IntegrationError::NotSupported {
                    message: "Wallet type".to_string(),
                    connector: "worldpayvantiv",
                    context: IntegrationErrorContext {
                        additional_context: Some("Wallet card conversion supports Apple Pay and Google Pay with decrypted payment data only.".to_owned()),
                        ..Default::default()
                    },
                }
                .into()),
            }
        }
        _ => Err(IntegrationError::NotSupported {
            message: "Payment method".to_string(),
            connector: "worldpayvantiv",
            context: IntegrationErrorContext {
                additional_context: Some("Payment data conversion supports cards and decrypted Apple Pay or Google Pay data only.".to_owned()),
                ..Default::default()
            },
        }
        .into()),
    }
}

#[allow(dead_code)]
fn determine_apple_pay_card_type(
    network: &str,
) -> Result<WorldpayvativCardType, Report<IntegrationError>> {
    match network.to_lowercase().as_str() {
        "visa" => Ok(WorldpayvativCardType::Visa),
        "mastercard" => Ok(WorldpayvativCardType::MasterCard),
        "amex" => Ok(WorldpayvativCardType::AmericanExpress),
        "discover" => Ok(WorldpayvativCardType::Discover),
        _ => Err(IntegrationError::NotSupported {
            message: format!("Apple Pay network: {network}"),
            connector: "worldpayvantiv",
            context: IntegrationErrorContext {
                additional_context: Some("Supported Apple Pay networks are Visa, Mastercard, American Express, and Discover.".to_owned()),
                ..Default::default()
            },
        }
        .into()),
    }
}

#[allow(dead_code)]
fn determine_google_pay_card_type(
    network: &str,
) -> Result<WorldpayvativCardType, Report<IntegrationError>> {
    match network.to_lowercase().as_str() {
        "visa" => Ok(WorldpayvativCardType::Visa),
        "mastercard" => Ok(WorldpayvativCardType::MasterCard),
        "amex" => Ok(WorldpayvativCardType::AmericanExpress),
        "discover" => Ok(WorldpayvativCardType::Discover),
        _ => Err(IntegrationError::NotSupported {
            message: format!("Google Pay network: {network}"),
            connector: "worldpayvantiv",
            context: IntegrationErrorContext {
                additional_context: Some("Supported Google Pay networks are Visa, Mastercard, American Express, and Discover.".to_owned()),
                ..Default::default()
            },
        }
        .into()),
    }
}

// TryFrom for Capture request
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayvantivRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for WorldpayvantivPaymentsRequest<T>
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: WorldpayvantivRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = WorldpayvantivAuthType::try_from(&item.router_data.connector_config)?;
        let merchant_id = auth.merchant_id_for_currency(Some(item.router_data.request.currency))?;

        let authentication = Authentication {
            user: auth.user,
            password: auth.password,
        };

        let cnp_txn_id = item
            .router_data
            .request
            .get_connector_transaction_id()
            .change_context(IntegrationError::MissingConnectorTransactionID {
                context: IntegrationErrorContext {
                    additional_context: Some("Capture requires the cnpTxnId returned by Worldpay Vantiv for the original authorization.".to_owned()),
                    ..Default::default()
                },
            })?;
        let merchant_txn_id = item
            .router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        // Extract report_group from connector_feature_data
        let report_group = extract_report_group(&item.router_data.connector_config)
            .unwrap_or_else(|| "rtpGrp".to_string());

        let capture = CaptureRequest {
            id: format!("{}_{}", OperationId::Capture, merchant_txn_id),
            report_group,
            cnp_txn_id,
            amount: item.router_data.request.capture_money.amount(),
            enhanced_data: None,
        };

        let cnp_request = CnpOnlineRequest {
            version: worldpayvantiv_constants::WORLDPAYVANTIV_VERSION.to_string(),
            xmlns: worldpayvantiv_constants::XMLNS.to_string(),
            merchant_id,
            authentication,
            authorization: None,
            sale: None,
            capture: Some(capture),
            auth_reversal: None,
            void: None,
            credit: None,
        };

        Ok(Self { cnp_request })
    }
}

// TryFrom for RSync request

// TryFrom for VoidPC (VoidPostCapture) request
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayvantivRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for WorldpayvantivPaymentsRequest<T>
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: WorldpayvantivRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = WorldpayvantivAuthType::try_from(&item.router_data.connector_config)?;
        let merchant_id = auth.merchant_id_for_currency(
            item.router_data
                .request
                .money
                .as_ref()
                .map(|money| money.currency()),
        )?;

        let authentication = Authentication {
            user: auth.user,
            password: auth.password,
        };

        let cnp_txn_id = item.router_data.request.connector_transaction_id.clone();
        let merchant_txn_id = item
            .router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        // Extract report group from metadata or use default
        let report_group = extract_report_group(&item.router_data.connector_config)
            .unwrap_or_else(|| "rtpGrp".to_string());

        let void = VoidRequest {
            id: format!("{}_{}", OperationId::VoidPC, merchant_txn_id),
            report_group,
            cnp_txn_id,
        };

        let cnp_request = CnpOnlineRequest {
            version: worldpayvantiv_constants::WORLDPAYVANTIV_VERSION.to_string(),
            xmlns: worldpayvantiv_constants::XMLNS.to_string(),
            merchant_id,
            authentication,
            authorization: None,
            sale: None,
            capture: None,
            auth_reversal: None,
            void: Some(void),
            credit: None,
        };

        Ok(Self { cnp_request })
    }
}

// Step 114-123: TryFrom for Capture request and response
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayvantivRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for CnpOnlineRequest<T>
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: WorldpayvantivRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = WorldpayvantivAuthType::try_from(&item.router_data.connector_config)?;
        let merchant_id = auth.merchant_id_for_currency(Some(item.router_data.request.currency))?;

        let authentication = Authentication {
            user: auth.user,
            password: auth.password,
        };

        let cnp_txn_id = item
            .router_data
            .request
            .get_connector_transaction_id()
            .change_context(IntegrationError::MissingConnectorTransactionID {
                context: IntegrationErrorContext {
                    additional_context: Some("Capture requires the cnpTxnId returned by Worldpay Vantiv for the original authorization.".to_owned()),
                    ..Default::default()
                },
            })?;
        let merchant_txn_id = item
            .router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        // Extract report_group from connector_feature_data
        let report_group = extract_report_group(&item.router_data.connector_config)
            .unwrap_or_else(|| "rtpGrp".to_string());

        let capture = CaptureRequest {
            id: format!("{}_{}", OperationId::Capture, merchant_txn_id),
            report_group,
            cnp_txn_id,
            amount: item.router_data.request.capture_money.amount(),
            enhanced_data: None,
        };

        Ok(Self {
            version: worldpayvantiv_constants::WORLDPAYVANTIV_VERSION.to_string(),
            xmlns: worldpayvantiv_constants::XMLNS.to_string(),
            merchant_id,
            authentication,
            authorization: None,
            sale: None,
            capture: Some(capture),
            auth_reversal: None,
            void: None,
            credit: None,
        })
    }
}

impl TryFrom<ResponseRouterData<CnpOnlineResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<CnpOnlineResponse, Self>) -> Result<Self, Self::Error> {
        if let Some(capture_response) = item.response.capture_response {
            let status = get_attempt_status(
                WorldpayvantivPaymentFlow::Capture,
                capture_response.response,
            )?;

            if is_payment_failure(status) {
                let error_response = ErrorResponse {
                    code: capture_response.response.to_string(),
                    message: capture_response.message.clone(),
                    reason: Some(capture_response.message.clone()),
                    status_code: item.http_code,
                    attempt_status: Some(FlowStatus::Payment(status)),
                    connector_transaction_id: Some(capture_response.cnp_txn_id.clone()),
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                };

                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status,
                        ..item.router_data.resource_common_data
                    },
                    response: Err(error_response),
                    ..item.router_data
                })
            } else {
                let payments_response = PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(
                        capture_response.cnp_txn_id.clone(),
                    ),
                    redirection_data: None,
                    mandate_reference: None,
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: Some(capture_response.id.clone()),
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: None,
                };

                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status,
                        ..item.router_data.resource_common_data
                    },
                    response: Ok(payments_response),
                    ..item.router_data
                })
            }
        } else {
            let error_response = ErrorResponse {
                code: item.response.response_code,
                message: item.response.message.clone(),
                reason: Some(item.response.message.clone()),
                status_code: item.http_code,
                attempt_status: Some(FlowStatus::Payment(
                    common_enums::AttemptStatus::CaptureFailed,
                )),
                connector_transaction_id: None,
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            };

            Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: common_enums::AttemptStatus::CaptureFailed,
                    ..item.router_data.resource_common_data
                },
                response: Err(error_response),
                ..item.router_data
            })
        }
    }
}

// TryFrom for VoidPC (VoidPostCapture) response
impl TryFrom<ResponseRouterData<CnpOnlineResponse, Self>>
    for RouterDataV2<VoidPC, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<CnpOnlineResponse, Self>) -> Result<Self, Self::Error> {
        if let Some(void_response) = item.response.void_response {
            let post_capture_void_status = get_post_capture_void_status(void_response.response);

            if post_capture_void_status.is_post_capture_void_failure() {
                let error_response = ErrorResponse {
                    code: void_response.response.to_string(),
                    message: void_response.message.clone(),
                    reason: Some(void_response.message.clone()),
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: Some(void_response.cnp_txn_id.clone()),
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                };

                Ok(Self {
                    response: Err(error_response),
                    ..item.router_data
                })
            } else {
                let payments_response = PaymentsResponseData::PostCaptureVoidResponse {
                    post_capture_void_status,
                    connector_reference_id: Some(void_response.cnp_txn_id.clone()),
                    status_code: item.http_code,
                };

                Ok(Self {
                    response: Ok(payments_response),
                    ..item.router_data
                })
            }
        } else {
            let error_response = ErrorResponse {
                code: item.response.response_code,
                message: item.response.message.clone(),
                reason: Some(item.response.message.clone()),
                status_code: item.http_code,
                attempt_status: Some(FlowStatus::Payment(common_enums::AttemptStatus::VoidFailed)),
                connector_transaction_id: None,
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            };

            Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: common_enums::AttemptStatus::VoidFailed,
                    ..item.router_data.resource_common_data
                },
                response: Err(error_response),
                ..item.router_data
            })
        }
    }
}

// TryFrom for IncrementalAuthorization request
// Worldpay Vantiv incremental auth sends a new authorization referencing the
// original transaction via originalNetworkTransactionId with the updated total amount.
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayvantivRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for WorldpayvantivPaymentsRequest<T>
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: WorldpayvantivRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = WorldpayvantivAuthType::try_from(&item.router_data.connector_config)?;
        let merchant_id = auth.merchant_id_for_currency(Some(item.router_data.request.currency))?;

        let authentication = Authentication {
            user: auth.user,
            password: auth.password,
        };

        let connector_transaction_id = item
            .router_data
            .request
            .connector_transaction_id
            .get_connector_transaction_id()
            .change_context(IntegrationError::MissingConnectorTransactionID {
                context: IntegrationErrorContext {
                    additional_context: Some("Incremental authorization requires the cnpTxnId returned by Worldpay Vantiv for the original authorization.".to_owned()),
                    ..Default::default()
                },
            })?;

        let merchant_txn_id = item
            .router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        let report_group = extract_report_group(&item.router_data.connector_config)
            .unwrap_or_else(|| "rtpGrp".to_string());

        // Vantiv CNP schema requires id attribute to be <= 36 characters.
        // Prefer a short prefix + merchant_txn_id (truncate as needed).
        let id_prefix = "IA_";
        let max_txn_id_len = 36usize.saturating_sub(id_prefix.len());
        let truncated_txn = if merchant_txn_id.len() > max_txn_id_len {
            merchant_txn_id[..max_txn_id_len].to_string()
        } else {
            merchant_txn_id.clone()
        };
        // Worldpay Vantiv Incremental Auth schema (12.30+):
        // Requires only cnpTxnId, amount, and authIndicator=Incremental.
        // The `amount` is the INCREMENT (delta) to add, not the new total.
        let incremental_auth = Authorization {
            id: format!("{}{}", id_prefix, truncated_txn),
            report_group,
            customer_id: None,
            cnp_txn_id: Some(connector_transaction_id),
            order_id: None,
            amount: item.router_data.request.money.amount(),
            order_source: None,
            bill_to_address: None,
            ship_to_address: None,
            payment_info: None,
            enhanced_data: None,
            processing_instructions: None,
            cardholder_authentication: None,
            auth_indicator: Some(VantivAuthIndicator::Incremental),
        };

        let cnp_request = CnpOnlineRequest {
            version: worldpayvantiv_constants::WORLDPAYVANTIV_VERSION.to_string(),
            xmlns: worldpayvantiv_constants::XMLNS.to_string(),
            merchant_id,
            authentication,
            authorization: Some(incremental_auth),
            sale: None,
            capture: None,
            auth_reversal: None,
            void: None,
            credit: None,
        };

        Ok(Self { cnp_request })
    }
}

// TryFrom for IncrementalAuthorization response
// Re-uses the CnpOnlineResponse which contains an authorization_response field.
// Unlike regular Authorize, this returns PaymentsResponseData::IncrementalAuthorizationResponse.
impl TryFrom<ResponseRouterData<CnpOnlineResponse, Self>>
    for RouterDataV2<
        IncrementalAuthorization,
        PaymentFlowData,
        PaymentsIncrementalAuthorizationData,
        PaymentsResponseData,
    >
{
    type Error = Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<CnpOnlineResponse, Self>) -> Result<Self, Self::Error> {
        if let Some(auth_response) = item.response.authorization_response {
            let attempt_status =
                get_attempt_status(WorldpayvantivPaymentFlow::Auth, auth_response.response)?;

            if is_payment_failure(attempt_status) {
                let error_response = ErrorResponse {
                    code: auth_response.response.to_string(),
                    message: auth_response.message.clone(),
                    reason: Some(auth_response.message.clone()),
                    status_code: item.http_code,
                    attempt_status: Some(FlowStatus::Payment(attempt_status)),
                    connector_transaction_id: Some(auth_response.cnp_txn_id.clone()),
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                };

                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status: attempt_status,
                        ..item.router_data.resource_common_data
                    },
                    response: Err(error_response),
                    ..item.router_data
                })
            } else {
                let payments_response = PaymentsResponseData::IncrementalAuthorizationResponse {
                    status: common_enums::AuthorizationStatus::Success,
                    connector_authorization_id: Some(auth_response.cnp_txn_id.clone()),
                    status_code: item.http_code,
                };

                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status: attempt_status,
                        ..item.router_data.resource_common_data
                    },
                    response: Ok(payments_response),
                    ..item.router_data
                })
            }
        } else {
            let error_response = ErrorResponse {
                code: item.response.response_code,
                message: item.response.message.clone(),
                reason: Some(item.response.message.clone()),
                status_code: item.http_code,
                attempt_status: Some(FlowStatus::Payment(
                    common_enums::AttemptStatus::AuthorizationFailed,
                )),
                connector_transaction_id: None,
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            };

            Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: common_enums::AttemptStatus::AuthorizationFailed,
                    ..item.router_data.resource_common_data
                },
                response: Err(error_response),
                ..item.router_data
            })
        }
    }
}

fn get_post_capture_void_status(
    response: WorldpayvantivResponseCode,
) -> common_enums::PostCaptureVoidStatus {
    if response.is_approved() {
        common_enums::PostCaptureVoidStatus::Succeeded
    } else {
        common_enums::PostCaptureVoidStatus::Failed
    }
}
