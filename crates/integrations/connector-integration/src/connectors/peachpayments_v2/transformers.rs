use std::{fmt::Debug, ops::Deref};

use common_enums::{
    AttemptStatus, AuthenticationType, CaptureMethod, Currency,
    PaymentMethod as PaymentMethodCategory, RefundStatus,
};
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    types::MinorUnit,
};
use domain_types::{
    connector_flow::{Authorize, PSync, RSync, Refund},
    connector_types::{
        PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData, PaymentsSyncData,
        RawConnectorStatus, RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData,
        ResponseId,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::{
        BankTransferData, PayLaterData, PaymentMethodData, PaymentMethodDataTypes, RawCardNumber,
        WalletData,
    },
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_request_types::{
        AuthoriseIntegrityObject, BrowserInformation, PaymentSynIntegrityObject,
        RefundIntegrityObject, RefundSyncIntegrityObject,
    },
    router_response_types::RedirectForm,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use crate::{connectors::peachpayments_v2::PeachpaymentsV2RouterData, types::ResponseRouterData};

/// Credentials accepted by the Peach Payments Orchestration API connector.
///
/// Only `api_key` is used for HTTP authentication. The remaining credentials
/// stay available to the flow transformers for their documented body or local
/// verification uses.
#[derive(Debug, Clone)]
pub struct PeachpaymentsV2AuthType {
    pub threeds_profile_id: Secret<String>,
    pub no_threeds_profile_id: Option<Secret<String>>,
    pub publishable_key: Secret<String>,
    pub merchant_id: Secret<String>,
    pub payment_response_hash_key: Secret<String>,
    pub api_key: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for PeachpaymentsV2AuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::PeachpaymentsV2 {
                threeds_profile_id,
                no_threeds_profile_id,
                publishable_key,
                merchant_id,
                payment_response_hash_key,
                api_key,
                ..
            } => Ok(Self {
                threeds_profile_id: threeds_profile_id.clone(),
                no_threeds_profile_id: no_threeds_profile_id.clone(),
                publishable_key: publishable_key.clone(),
                merchant_id: merchant_id.clone(),
                payment_response_hash_key: payment_response_hash_key.clone(),
                api_key: api_key.clone(),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: IntegrationErrorContext::default()
                }
            )),
        }
    }
}

/// Peach Payments `GenericErrorResponseOpenApi` error envelope.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeachpaymentsV2ErrorResponse {
    pub error: PeachpaymentsV2ErrorDetails,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeachpaymentsV2ErrorDetails {
    #[serde(rename = "type")]
    pub error_type: String,
    pub message: String,
    pub code: String,
}

// =============================================================================
// AUTHORIZE REQUEST — POST {base}/payments
// =============================================================================

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PeachpaymentsV2AuthenticationType {
    ThreeDs,
    NoThreeDs,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PeachpaymentsV2PaymentMethod {
    Card,
    PayLater,
    BankTransfer,
    Wallet,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PeachpaymentsV2PaymentMethodType {
    Credit,
    Debit,
    Float,
    Payflex,
    HappyPay,
    Payjustnow,
    PeachEft,
    ScanToPay,
}

#[derive(Debug, Clone, Serialize)]
pub struct PeachpaymentsV2Card<T: PaymentMethodDataTypes> {
    pub card_number: RawCardNumber<T>,
    pub card_exp_month: Secret<String>,
    pub card_exp_year: Secret<String>,
    pub card_cvc: Secret<String>,
    pub card_holder_name: Secret<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PeachpaymentsV2PayLaterData {
    FloatRedirect(PeachpaymentsV2EmptyObject),
    PayflexRedirect(PeachpaymentsV2EmptyObject),
    HappyPayRedirect(PeachpaymentsV2EmptyObject),
    PayjustnowRedirect(PeachpaymentsV2EmptyObject),
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PeachpaymentsV2BankTransferData {
    PeachEft(PeachpaymentsV2EmptyObject),
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PeachpaymentsV2WalletData {
    ScanToPayRedirect(PeachpaymentsV2EmptyObject),
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PeachpaymentsV2PaymentMethodData<T: PaymentMethodDataTypes> {
    Card(PeachpaymentsV2Card<T>),
    PayLater(PeachpaymentsV2PayLaterData),
    BankTransfer(PeachpaymentsV2BankTransferData),
    Wallet(PeachpaymentsV2WalletData),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeachpaymentsV2EmptyObject {}

#[derive(Debug, Clone, Serialize)]
pub struct PeachpaymentsV2BrowserInformation {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_depth: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub java_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub java_script_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen_height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen_width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ip_address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accept_header: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accept_language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub referer: Option<String>,
}

impl From<&BrowserInformation> for PeachpaymentsV2BrowserInformation {
    fn from(browser_info: &BrowserInformation) -> Self {
        Self {
            color_depth: browser_info.color_depth,
            java_enabled: browser_info.java_enabled,
            java_script_enabled: browser_info.java_script_enabled,
            language: browser_info.language.clone(),
            screen_height: browser_info.screen_height,
            screen_width: browser_info.screen_width,
            time_zone: browser_info.time_zone,
            ip_address: browser_info
                .ip_address
                .map(|ip_address| ip_address.to_string()),
            accept_header: browser_info.accept_header.clone(),
            user_agent: browser_info.user_agent.clone(),
            os_type: browser_info.os_type.clone(),
            os_version: browser_info.os_version.clone(),
            device_model: browser_info.device_model.clone(),
            accept_language: browser_info.accept_language.clone(),
            referer: browser_info.referer.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PeachpaymentsV2PaymentsRequest<T: PaymentMethodDataTypes> {
    pub amount: MinorUnit,
    pub currency: Currency,
    pub confirm: bool,
    pub return_url: String,
    pub profile_id: String,
    pub authentication_type: PeachpaymentsV2AuthenticationType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser_info: Option<PeachpaymentsV2BrowserInformation>,
    pub payment_method: PeachpaymentsV2PaymentMethod,
    pub payment_method_type: PeachpaymentsV2PaymentMethodType,
    pub payment_method_data: PeachpaymentsV2PaymentMethodData<T>,
    /// Peach's Authorize methods are sale-only, so this value is consumed
    /// locally and must never reach the wire.
    #[serde(skip_serializing)]
    pub capture_method: Option<CaptureMethod>,
}

fn missing_profile_id(field_name: &'static str) -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::MissingRequiredField {
        field_name,
        context: IntegrationErrorContext {
            suggested_action: Some(format!(
                "Configure a nonblank {field_name} for the requested Peach authentication type"
            )),
            additional_context: Some(
                "PeachpaymentsV2 never falls back to the other configured profile".to_string(),
            ),
            ..Default::default()
        },
    })
}

fn required_profile_id(
    profile_id: &Secret<String>,
    field_name: &'static str,
) -> Result<String, error_stack::Report<IntegrationError>> {
    let profile_id = profile_id.peek();
    if profile_id.trim().is_empty() {
        Err(missing_profile_id(field_name))
    } else {
        Ok(profile_id.to_string())
    }
}

impl<T: PaymentMethodDataTypes> PeachpaymentsV2PaymentsRequest<T> {
    fn from_router_data(
        router_data: &RouterDataV2<
            Authorize,
            PaymentFlowData,
            PaymentsAuthorizeData<T>,
            PaymentsResponseData,
        >,
        converter: &'static (dyn common_utils::types::AmountConvertor<Output = MinorUnit> + Sync),
    ) -> Result<Self, error_stack::Report<IntegrationError>> {
        let request = &router_data.request;
        if !request.is_auto_capture() {
            return Err(error_stack::report!(IntegrationError::NotImplemented(
                "PeachpaymentsV2 supports automatic capture only; manual capture is not implemented"
                    .to_string(),
                IntegrationErrorContext::default(),
            )));
        }

        let (payment_method, payment_method_type, payment_method_data) = match &request
            .payment_method_data
        {
            PaymentMethodData::Card(card) => {
                card.card_number.try_card_number("peachpayments_v2")?;
                let payment_method_type = match card
                    .card_type
                    .as_deref()
                    .map(str::to_ascii_lowercase)
                {
                    // This is the documented raw-PAN fallback only. No funding
                    // type is inferred from PAN, network, token, or metadata.
                    None => PeachpaymentsV2PaymentMethodType::Credit,
                    Some(card_type) if card_type == "credit" => {
                        PeachpaymentsV2PaymentMethodType::Credit
                    }
                    Some(card_type) if card_type == "debit" => {
                        PeachpaymentsV2PaymentMethodType::Debit
                    }
                    Some(_) => {
                        return Err(error_stack::report!(
                            IntegrationError::InvalidDataFormat {
                                field_name: "card.card_type",
                                context: IntegrationErrorContext {
                                    suggested_action: Some(
                                        "Supply card_type as credit or debit, or omit it to use the raw-PAN credit fallback"
                                            .to_string(),
                                    ),
                                    additional_context: Some(
                                        "PeachpaymentsV2 rejects blank and unsupported card funding types instead of relabeling them"
                                            .to_string(),
                                    ),
                                    ..Default::default()
                                },
                            }
                        ))
                    }
                };
                let card_holder_name = card
                    .card_holder_name
                    .clone()
                    .or_else(|| router_data.resource_common_data.get_optional_billing_full_name())
                    .ok_or_else(|| {
                        error_stack::report!(IntegrationError::MissingRequiredField {
                            field_name: "card.card_holder_name",
                            context: IntegrationErrorContext {
                                suggested_action: Some(
                                    "Provide card.card_holder_name or billing first and last name"
                                        .to_string(),
                                ),
                                additional_context: Some(
                                    "Peach requires a cardholder name; PeachpaymentsV2 does not fabricate one"
                                        .to_string(),
                                ),
                                ..Default::default()
                            },
                        })
                    })?;
                (
                    PeachpaymentsV2PaymentMethod::Card,
                    payment_method_type,
                    PeachpaymentsV2PaymentMethodData::Card(PeachpaymentsV2Card {
                        card_number: card.card_number.clone(),
                        card_exp_month: card.get_card_expiry_month_2_digit()?,
                        card_exp_year: card.get_card_expiry_year_2_digit()?,
                        card_cvc: card.card_cvc.clone(),
                        card_holder_name,
                    }),
                )
            }
            PaymentMethodData::Wallet(WalletData::Masterpass {}) => (
                PeachpaymentsV2PaymentMethod::Wallet,
                PeachpaymentsV2PaymentMethodType::ScanToPay,
                PeachpaymentsV2PaymentMethodData::Wallet(
                    PeachpaymentsV2WalletData::ScanToPayRedirect(PeachpaymentsV2EmptyObject {}),
                ),
            ),
            PaymentMethodData::PayLater(PayLaterData::FloatRedirect {}) => (
                PeachpaymentsV2PaymentMethod::PayLater,
                PeachpaymentsV2PaymentMethodType::Float,
                PeachpaymentsV2PaymentMethodData::PayLater(
                    PeachpaymentsV2PayLaterData::FloatRedirect(PeachpaymentsV2EmptyObject {}),
                ),
            ),
            PaymentMethodData::PayLater(PayLaterData::PayflexRedirect {}) => (
                PeachpaymentsV2PaymentMethod::PayLater,
                PeachpaymentsV2PaymentMethodType::Payflex,
                PeachpaymentsV2PaymentMethodData::PayLater(
                    PeachpaymentsV2PayLaterData::PayflexRedirect(PeachpaymentsV2EmptyObject {}),
                ),
            ),
            PaymentMethodData::PayLater(PayLaterData::HappyPayRedirect {}) => (
                PeachpaymentsV2PaymentMethod::PayLater,
                PeachpaymentsV2PaymentMethodType::HappyPay,
                PeachpaymentsV2PaymentMethodData::PayLater(
                    PeachpaymentsV2PayLaterData::HappyPayRedirect(PeachpaymentsV2EmptyObject {}),
                ),
            ),
            PaymentMethodData::PayLater(PayLaterData::PayjustnowRedirect {}) => (
                PeachpaymentsV2PaymentMethod::PayLater,
                PeachpaymentsV2PaymentMethodType::Payjustnow,
                PeachpaymentsV2PaymentMethodData::PayLater(
                    PeachpaymentsV2PayLaterData::PayjustnowRedirect(PeachpaymentsV2EmptyObject {}),
                ),
            ),
            PaymentMethodData::BankTransfer(bank_transfer_data) => {
                match bank_transfer_data.deref() {
                    BankTransferData::PeachEft {} => (
                        PeachpaymentsV2PaymentMethod::BankTransfer,
                        PeachpaymentsV2PaymentMethodType::PeachEft,
                        PeachpaymentsV2PaymentMethodData::BankTransfer(
                            PeachpaymentsV2BankTransferData::PeachEft(
                                PeachpaymentsV2EmptyObject {},
                            ),
                        ),
                    ),
                    _ => {
                        return Err(error_stack::report!(IntegrationError::NotImplemented(
                            crate::utils::get_unimplemented_payment_method_error_message(
                                "peachpayments_v2",
                            ),
                            IntegrationErrorContext::default(),
                        )));
                    }
                }
            }
            _ => {
                return Err(error_stack::report!(IntegrationError::NotImplemented(
                    crate::utils::get_unimplemented_payment_method_error_message(
                        "peachpayments_v2",
                    ),
                    IntegrationErrorContext::default(),
                )));
            }
        };

        let amount = domain_types::utils::convert_amount(converter, &request.money)?;
        if !amount.is_greater_than(0) {
            return Err(error_stack::report!(IntegrationError::InvalidDataFormat {
                field_name: "amount",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Provide a positive integer amount in the currency's minor unit"
                            .to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "Peach Payments rejects zero-amount payment creation requests".to_string(),
                    ),
                },
            }));
        }

        let auth = PeachpaymentsV2AuthType::try_from(&router_data.connector_config)?;
        // Select the profile and wire authentication type atomically for every
        // Authorize method. Browser presence follows the same UCS auth mode;
        // no-3DS still forwards a supplied object without imposing 3DS rules.
        let (profile_id, authentication_type, browser_info) = match router_data
            .resource_common_data
            .auth_type
        {
            AuthenticationType::ThreeDs => {
                let browser_info = request.browser_info.as_ref().ok_or_else(|| {
                    error_stack::report!(IntegrationError::MissingRequiredField {
                        field_name: "browser_info",
                        context: IntegrationErrorContext {
                            suggested_action: Some(
                                "Provide browser_info for a Peach THREE_DS Authorize request"
                                    .to_string(),
                            ),
                            additional_context: Some(
                                "The browser_info object is required for THREE_DS even when its individual attributes are absent"
                                    .to_string(),
                            ),
                            ..Default::default()
                        },
                    })
                })?;
                (
                    required_profile_id(&auth.threeds_profile_id, "threeds_profile_id")?,
                    PeachpaymentsV2AuthenticationType::ThreeDs,
                    Some(PeachpaymentsV2BrowserInformation::from(browser_info)),
                )
            }
            AuthenticationType::NoThreeDs => {
                let profile_id = auth
                    .no_threeds_profile_id
                    .as_ref()
                    .ok_or_else(|| missing_profile_id("no_threeds_profile_id"))?;
                (
                    required_profile_id(profile_id, "no_threeds_profile_id")?,
                    PeachpaymentsV2AuthenticationType::NoThreeDs,
                    request
                        .browser_info
                        .as_ref()
                        .map(PeachpaymentsV2BrowserInformation::from),
                )
            }
        };
        Ok(Self {
            amount,
            currency: request.currency,
            confirm: true,
            return_url: request.get_router_return_url()?,
            profile_id,
            authentication_type,
            browser_info,
            payment_method,
            payment_method_type,
            payment_method_data,
            capture_method: request.capture_method,
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PeachpaymentsV2RouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PeachpaymentsV2PaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: PeachpaymentsV2RouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::from_router_data(&item.router_data, item.connector.amount_converter)
    }
}

// =============================================================================
// REFUND — POST {base}/refunds
// =============================================================================

#[derive(Debug, Clone, Serialize)]
pub struct PeachpaymentsV2RefundRequest {
    pub payment_id: String,
    pub merchant_id: String,
    pub amount: MinorUnit,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

fn unsupported_refund(message: impl Into<String>) -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::NotSupported {
        message: message.into(),
        connector: "peachpayments_v2",
        context: IntegrationErrorContext::default(),
    })
}

fn validate_refund_payment_method(
    router_data: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
) -> Result<(), error_stack::Report<IntegrationError>> {
    let request = &router_data.request;
    let is_partial = request.refund_money.amount() < request.payment_money.amount();

    // With no full payload, broad metadata is the only rail information left:
    // retain the metadata-less Card/PayLater/full-wallet paths. Explicit payload
    // variants are checked independently below so unsupported carriers stay rejected.
    match router_data.resource_common_data.payment_method {
        None | Some(PaymentMethodCategory::PayLater) | Some(PaymentMethodCategory::Card) => {}
        Some(PaymentMethodCategory::Wallet) if !is_partial => {}
        Some(PaymentMethodCategory::Wallet) => {
            return Err(unsupported_refund(
                "Masterpass / Scan to Pay supports full refunds only",
            ));
        }
        Some(PaymentMethodCategory::BankTransfer) => {
            return Err(unsupported_refund(
                "PeachEFT and other bank-transfer refunds are not supported by PeachpaymentsV2",
            ));
        }
        Some(_) => {
            return Err(unsupported_refund(
                "The selected payment method is not supported for PeachpaymentsV2 refunds",
            ));
        }
    }

    match &request.payment_method_data {
        Some(PaymentMethodData::Card(_)) => Ok(()),
        Some(PaymentMethodData::BankTransfer(_)) => Err(unsupported_refund(
            "PeachEFT and other bank-transfer refunds are not supported by PeachpaymentsV2",
        )),
        Some(PaymentMethodData::Wallet(WalletData::Masterpass {})) if is_partial => Err(
            unsupported_refund("Masterpass / Scan to Pay supports full refunds only"),
        ),
        Some(PaymentMethodData::Wallet(WalletData::Masterpass {})) => Ok(()),
        Some(PaymentMethodData::Wallet(_)) => Err(unsupported_refund(
            "Only the Masterpass / Scan to Pay wallet rail is supported for refunds",
        )),
        Some(PaymentMethodData::PayLater(
            PayLaterData::FloatRedirect {}
            | PayLaterData::PayflexRedirect {}
            | PayLaterData::HappyPayRedirect {}
            | PayLaterData::PayjustnowRedirect {},
        ))
        | None => Ok(()),
        Some(_) => Err(unsupported_refund(
            "The selected payment method is not supported for PeachpaymentsV2 refunds",
        )),
    }
}

impl PeachpaymentsV2RefundRequest {
    fn from_router_data(
        router_data: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        converter: &'static (dyn common_utils::types::AmountConvertor<Output = MinorUnit> + Sync),
    ) -> Result<Self, error_stack::Report<IntegrationError>> {
        let request = &router_data.request;
        let payment_id = &request.connector_transaction_id;
        if payment_id.trim().is_empty() {
            return Err(error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "connector_transaction_id",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Pass the original Peach payment_id returned by Authorize as connector_transaction_id"
                            .to_string(),
                    ),
                    additional_context: Some(
                        "PeachpaymentsV2 Refund cannot use a merchant reference or downstream processor ID in place of payment_id"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            }));
        }
        validate_refund_payment_method(router_data)?;

        let amount = domain_types::utils::convert_amount(converter, &request.refund_money)?;
        let payment_amount =
            domain_types::utils::convert_amount(converter, &request.payment_money)?;
        if amount.get_amount_as_i64() < 100 {
            return Err(error_stack::report!(IntegrationError::InvalidDataFormat {
                field_name: "refund_amount",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Supply at least 100 in the currency's minor unit".to_string(),
                    ),
                    additional_context: Some(
                        "Peach Payments sets minimum 100 when RefundRequest.amount is supplied"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            }));
        }
        if amount > payment_amount {
            return Err(error_stack::report!(IntegrationError::InvalidDataFormat {
                field_name: "refund_amount",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Use refund_amount no greater than payment_amount".to_string(),
                    ),
                    additional_context: Some(
                        "A Peach refund cannot exceed the original payment amount".to_string(),
                    ),
                    ..Default::default()
                },
            }));
        }

        if request
            .reason
            .as_ref()
            .is_some_and(|reason| reason.chars().count() > 255)
        {
            return Err(error_stack::report!(IntegrationError::InvalidDataFormat {
                field_name: "reason",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Provide a refund reason of at most 255 characters".to_string(),
                    ),
                    additional_context: Some(
                        "PeachpaymentsV2 rejects over-length reasons instead of truncating them"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            }));
        }

        let auth = PeachpaymentsV2AuthType::try_from(&router_data.connector_config)?;
        let merchant_id = auth.merchant_id.expose();
        if merchant_id.trim().is_empty() {
            return Err(error_stack::report!(
                IntegrationError::MissingRequiredField {
                    field_name: "merchant_id",
                    context: IntegrationErrorContext::default(),
                }
            ));
        }

        // `refund_id` and `profile_id` deliberately do not exist on this DTO.
        // `refund_type` is also omitted: current UCS refund requests carry no
        // typed instant/scheduled field, so a positional metadata convention
        // would be unsafe to invent.
        Ok(Self {
            payment_id: payment_id.clone(),
            merchant_id,
            amount,
            reason: request.reason.clone(),
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PeachpaymentsV2RouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for PeachpaymentsV2RefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: PeachpaymentsV2RouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::from_router_data(&item.router_data, item.connector.amount_converter)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeachpaymentsV2RefundStatus {
    Succeeded,
    Failed,
    Pending,
    Review,
    #[serde(other)]
    Unknown,
}

impl From<PeachpaymentsV2RefundStatus> for RefundStatus {
    fn from(status: PeachpaymentsV2RefundStatus) -> Self {
        match status {
            PeachpaymentsV2RefundStatus::Succeeded => Self::Success,
            PeachpaymentsV2RefundStatus::Failed => Self::Failure,
            PeachpaymentsV2RefundStatus::Pending => Self::Pending,
            PeachpaymentsV2RefundStatus::Review => Self::ManualReview,
            PeachpaymentsV2RefundStatus::Unknown => Self::Unknown,
        }
    }
}

/// Complete documented Peach `RefundResponse` DTO. Required fields are plain
/// values; nullable OpenAPI fields remain optional. Additional response keys
/// stay forward-compatible through Serde's default ignore-unknown behavior.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeachpaymentsV2RefundResponse {
    pub refund_id: String,
    pub payment_id: String,
    pub amount: MinorUnit,
    pub currency: Currency,
    pub status: PeachpaymentsV2RefundStatus,
    pub connector: String,
    pub reason: Option<String>,
    pub metadata: Option<serde_json::Value>,
    pub error_message: Option<String>,
    pub error_code: Option<String>,
    pub unified_code: Option<String>,
    pub unified_message: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub profile_id: Option<String>,
    pub merchant_connector_id: Option<String>,
    pub split_refunds: Option<serde_json::Value>,
    pub issuer_error_code: Option<String>,
    pub issuer_error_message: Option<String>,
    pub raw_connector_response: Option<String>,
}

/// Reconciliation snapshot sourced exclusively from the current refund response.
/// Besides feeding the framework's flow-specific integrity objects, this retains
/// every documented field in refund connector metadata for Refund and RSync.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RefundResponseIntegrityObject {
    pub refund_id: String,
    pub payment_id: String,
    pub amount: MinorUnit,
    pub currency: Currency,
    pub status: PeachpaymentsV2RefundStatus,
    pub connector: String,
    pub reason: Option<String>,
    pub metadata: Option<serde_json::Value>,
    pub error_message: Option<String>,
    pub error_code: Option<String>,
    pub unified_code: Option<String>,
    pub unified_message: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub profile_id: Option<String>,
    pub merchant_connector_id: Option<String>,
    pub split_refunds: Option<serde_json::Value>,
    pub issuer_error_code: Option<String>,
    pub issuer_error_message: Option<String>,
    pub raw_connector_response: Option<String>,
}

impl From<&PeachpaymentsV2RefundResponse> for RefundResponseIntegrityObject {
    fn from(response: &PeachpaymentsV2RefundResponse) -> Self {
        Self {
            refund_id: response.refund_id.clone(),
            payment_id: response.payment_id.clone(),
            amount: response.amount,
            currency: response.currency,
            status: response.status,
            connector: response.connector.clone(),
            reason: response.reason.clone(),
            metadata: response.metadata.clone(),
            error_message: response.error_message.clone(),
            error_code: response.error_code.clone(),
            unified_code: response.unified_code.clone(),
            unified_message: response.unified_message.clone(),
            created_at: response.created_at.clone(),
            updated_at: response.updated_at.clone(),
            profile_id: response.profile_id.clone(),
            merchant_connector_id: response.merchant_connector_id.clone(),
            split_refunds: response.split_refunds.clone(),
            issuer_error_code: response.issuer_error_code.clone(),
            issuer_error_message: response.issuer_error_message.clone(),
            raw_connector_response: response.raw_connector_response.clone(),
        }
    }
}

fn required_refund_response_id(
    field_name: &'static str,
    value: &str,
    http_code: u16,
) -> Result<String, error_stack::Report<ConnectorError>> {
    if value.trim().is_empty() {
        Err(crate::utils::unexpected_response_fail(
            http_code,
            format!("peachpayments_v2: refund response has a blank required {field_name}"),
        )
        .into())
    } else {
        Ok(value.to_string())
    }
}

fn refund_error_details(
    response: &PeachpaymentsV2RefundResponse,
) -> (Option<String>, Option<String>) {
    let code = response
        .error_code
        .clone()
        .or_else(|| response.unified_code.clone())
        .or_else(|| response.issuer_error_code.clone());
    let message = response
        .error_message
        .clone()
        .or_else(|| response.unified_message.clone())
        .or_else(|| response.issuer_error_message.clone());
    (code, message)
}

impl TryFrom<ResponseRouterData<PeachpaymentsV2RefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PeachpaymentsV2RefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let response_integrity_object = RefundResponseIntegrityObject::from(&response);
        let refund_id = required_refund_response_id(
            "refund_id",
            &response_integrity_object.refund_id,
            item.http_code,
        )?;
        let payment_id = required_refund_response_id(
            "payment_id",
            &response_integrity_object.payment_id,
            item.http_code,
        )?;
        let refund_status = RefundStatus::from(response_integrity_object.status);
        let (error_code, error_message) = refund_error_details(&response);
        let connector_metadata = serde_json::to_value(&response_integrity_object).change_context(
            crate::utils::response_handling_fail(
                item.http_code,
                "peachpayments_v2: failed to serialize refund response metadata",
            ),
        )?;
        let typed_connector_response = crate::connectors::macros::serialize_typed_connector_payload(
            &response,
            "typed_connector_response",
        );
        let integrity_object = Some(RefundIntegrityObject {
            refund_amount: response_integrity_object.amount,
            currency: response_integrity_object.currency,
        });
        let raw_connector_status = Some(RawConnectorStatus {
            code: error_code.clone(),
            message: error_message.clone(),
            reason: None,
        });
        let router_data = item.router_data;

        let response_data = if refund_status == RefundStatus::Failure {
            Err(ErrorResponse {
                status_code: item.http_code,
                code: error_code.unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                message: error_message
                    .clone()
                    .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                reason: error_message,
                attempt_status: Some(FlowStatus::Refund(RefundStatus::Failure)),
                connector_transaction_id: Some(payment_id),
                typed_connector_response,
                ..Default::default()
            })
        } else {
            Ok(RefundsResponseData {
                connector_refund_id: refund_id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            })
        };

        Ok(Self {
            response: response_data,
            request: RefundsData {
                integrity_object,
                refund_connector_metadata: Some(Secret::new(connector_metadata)),
                ..router_data.request
            },
            resource_common_data: RefundFlowData {
                status: refund_status,
                raw_connector_status,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}

impl TryFrom<ResponseRouterData<PeachpaymentsV2RefundResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PeachpaymentsV2RefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let response_integrity_object = RefundResponseIntegrityObject::from(&response);
        let refund_id = required_refund_response_id(
            "refund_id",
            &response_integrity_object.refund_id,
            item.http_code,
        )?;
        let payment_id = required_refund_response_id(
            "payment_id",
            &response_integrity_object.payment_id,
            item.http_code,
        )?;
        let refund_status = RefundStatus::from(response_integrity_object.status);
        let (error_code, error_message) = refund_error_details(&response);
        let connector_metadata = serde_json::to_value(&response_integrity_object).change_context(
            crate::utils::response_handling_fail(
                item.http_code,
                "peachpayments_v2: failed to serialize RSync refund response metadata",
            ),
        )?;
        let typed_connector_response = crate::connectors::macros::serialize_typed_connector_payload(
            &response,
            "typed_connector_response",
        );

        // RSync compares the lookup IDs to the current response. Peach returns
        // both IDs, so never substitute stale source-request values here.
        let integrity_object = Some(RefundSyncIntegrityObject {
            connector_transaction_id: payment_id.clone(),
            connector_refund_id: refund_id.clone(),
        });
        let raw_connector_status = Some(RawConnectorStatus {
            code: error_code.clone(),
            message: error_message.clone(),
            reason: None,
        });
        let router_data = item.router_data;

        let response_data = if refund_status == RefundStatus::Failure {
            Err(ErrorResponse {
                status_code: item.http_code,
                code: error_code.unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                message: error_message
                    .clone()
                    .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                reason: error_message,
                attempt_status: Some(FlowStatus::Refund(RefundStatus::Failure)),
                connector_transaction_id: Some(payment_id),
                typed_connector_response,
                ..Default::default()
            })
        } else {
            Ok(RefundsResponseData {
                connector_refund_id: refund_id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            })
        };

        Ok(Self {
            response: response_data,
            request: RefundSyncData {
                integrity_object,
                refund_connector_metadata: Some(Secret::new(connector_metadata)),
                ..router_data.request
            },
            resource_common_data: RefundFlowData {
                status: refund_status,
                raw_connector_status,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}

// =============================================================================
// SHARED PAYMENT/PSYNC RESPONSE
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeachpaymentsV2IntentStatus {
    Succeeded,
    Failed,
    Cancelled,
    CancelledPostCapture,
    Processing,
    RequiresCustomerAction,
    RequiresMerchantAction,
    RequiresPaymentMethod,
    RequiresConfirmation,
    RequiresCapture,
    PartiallyCaptured,
    PartiallyCapturedAndCapturable,
    PartiallyAuthorizedAndRequiresCapture,
    PartiallyCapturedAndProcessing,
    Conflicted,
    Expired,
    #[serde(other)]
    Unknown,
}

impl From<PeachpaymentsV2IntentStatus> for AttemptStatus {
    fn from(status: PeachpaymentsV2IntentStatus) -> Self {
        match status {
            PeachpaymentsV2IntentStatus::Succeeded => Self::Charged,
            PeachpaymentsV2IntentStatus::Failed => Self::Failure,
            PeachpaymentsV2IntentStatus::Cancelled => Self::Voided,
            PeachpaymentsV2IntentStatus::CancelledPostCapture => Self::VoidedPostCapture,
            PeachpaymentsV2IntentStatus::Processing => Self::Pending,
            PeachpaymentsV2IntentStatus::RequiresCustomerAction => Self::AuthenticationPending,
            PeachpaymentsV2IntentStatus::RequiresMerchantAction => Self::Pending,
            PeachpaymentsV2IntentStatus::RequiresPaymentMethod => Self::PaymentMethodAwaited,
            PeachpaymentsV2IntentStatus::RequiresConfirmation => Self::ConfirmationAwaited,
            PeachpaymentsV2IntentStatus::RequiresCapture => Self::Authorized,
            PeachpaymentsV2IntentStatus::PartiallyCaptured => Self::PartialCharged,
            PeachpaymentsV2IntentStatus::PartiallyCapturedAndCapturable => {
                Self::PartialChargedAndChargeable
            }
            PeachpaymentsV2IntentStatus::PartiallyAuthorizedAndRequiresCapture => {
                Self::PartiallyAuthorized
            }
            PeachpaymentsV2IntentStatus::PartiallyCapturedAndProcessing => Self::CaptureInitiated,
            PeachpaymentsV2IntentStatus::Conflicted => Self::Unresolved,
            PeachpaymentsV2IntentStatus::Expired => Self::Expired,
            PeachpaymentsV2IntentStatus::Unknown => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeachpaymentsV2NextActionType {
    RedirectToUrl,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeachpaymentsV2NextAction {
    #[serde(rename = "type")]
    pub next_action_type: PeachpaymentsV2NextActionType,
    pub redirect_to_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeachpaymentsV2PaymentsResponse {
    pub payment_id: String,
    pub merchant_id: String,
    pub status: PeachpaymentsV2IntentStatus,
    pub amount: MinorUnit,
    pub net_amount: MinorUnit,
    pub amount_capturable: MinorUnit,
    pub amount_received: Option<MinorUnit>,
    pub processor_merchant_id: String,
    pub currency: Currency,
    pub payment_method: String,
    pub payment_method_type: Option<String>,
    pub attempt_count: i32,
    pub connector: Option<String>,
    pub merchant_connector_id: Option<String>,
    pub profile_id: Option<Secret<String>>,
    pub client_secret: Option<Secret<String>>,
    pub created: Option<String>,
    pub updated: Option<String>,
    pub next_action: Option<PeachpaymentsV2NextAction>,
    pub connector_transaction_id: Option<String>,
    pub reference_id: Option<String>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub unified_code: Option<String>,
    pub unified_message: Option<String>,
    pub issuer_error_code: Option<String>,
    pub issuer_error_message: Option<String>,
    pub manual_retry_allowed: Option<bool>,
}

/// Reconciliation data retained from the source-of-truth payment response.
/// The framework's integrity check consumes `amount` and `currency`; the full
/// snapshot is additionally retained in connector metadata for later sync and
/// reconciliation work. Secret credential/client material is deliberately not
/// copied into this metadata object.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PaymentResponseIntegrityObject {
    pub payment_id: String,
    pub merchant_id: String,
    pub status: PeachpaymentsV2IntentStatus,
    pub amount: MinorUnit,
    pub net_amount: MinorUnit,
    pub amount_capturable: MinorUnit,
    pub amount_received: Option<MinorUnit>,
    pub processor_merchant_id: String,
    pub currency: Currency,
    pub payment_method: String,
    pub payment_method_type: Option<String>,
    pub attempt_count: i32,
    pub connector: Option<String>,
    pub merchant_connector_id: Option<String>,
    pub created: Option<String>,
    pub updated: Option<String>,
    pub connector_transaction_id: Option<String>,
    pub reference_id: Option<String>,
}

impl From<&PeachpaymentsV2PaymentsResponse> for PaymentResponseIntegrityObject {
    fn from(response: &PeachpaymentsV2PaymentsResponse) -> Self {
        Self {
            payment_id: response.payment_id.clone(),
            merchant_id: response.merchant_id.clone(),
            status: response.status,
            amount: response.amount,
            net_amount: response.net_amount,
            amount_capturable: response.amount_capturable,
            amount_received: response.amount_received,
            processor_merchant_id: response.processor_merchant_id.clone(),
            currency: response.currency,
            payment_method: response.payment_method.clone(),
            payment_method_type: response.payment_method_type.clone(),
            attempt_count: response.attempt_count,
            connector: response.connector.clone(),
            merchant_connector_id: response.merchant_connector_id.clone(),
            created: response.created.clone(),
            updated: response.updated.clone(),
            connector_transaction_id: response.connector_transaction_id.clone(),
            reference_id: response.reference_id.clone(),
        }
    }
}

fn redirection_data(
    response: &PeachpaymentsV2PaymentsResponse,
    http_code: u16,
) -> Result<Option<Box<RedirectForm>>, error_stack::Report<ConnectorError>> {
    match response.next_action.as_ref() {
        Some(action) => match action.next_action_type {
            PeachpaymentsV2NextActionType::RedirectToUrl => action
                .redirect_to_url
                .as_ref()
                .filter(|url| !url.trim().is_empty())
                .map(|url| Some(Box::new(RedirectForm::Uri { uri: url.clone() })))
                .ok_or_else(|| {
                    crate::utils::unexpected_response_fail(
                        http_code,
                        "peachpayments_v2: redirect_to_url next action is missing its URL",
                    )
                    .into()
                }),
            PeachpaymentsV2NextActionType::Unknown => Err(crate::utils::unexpected_response_fail(
                http_code,
                "peachpayments_v2: unsupported next_action.type; only redirect_to_url is supported",
            )
            .into()),
        },
        None if response.status == PeachpaymentsV2IntentStatus::RequiresCustomerAction => {
            Err(crate::utils::unexpected_response_fail(
                http_code,
                "peachpayments_v2: requires_customer_action response is missing next_action",
            )
            .into())
        }
        None => Ok(None),
    }
}

fn required_payment_response_id(
    value: &str,
    http_code: u16,
) -> Result<String, error_stack::Report<ConnectorError>> {
    if value.trim().is_empty() {
        Err(crate::utils::unexpected_response_fail(
            http_code,
            "peachpayments_v2: payment response has a blank required payment_id",
        )
        .into())
    } else {
        Ok(value.to_string())
    }
}

fn in_band_failure(
    response: &PeachpaymentsV2PaymentsResponse,
    http_code: u16,
    payment_id: String,
) -> ErrorResponse {
    let code = response
        .error_code
        .clone()
        .or_else(|| response.unified_code.clone())
        .or_else(|| response.issuer_error_code.clone())
        .unwrap_or_else(|| NO_ERROR_CODE.to_string());
    let message = response
        .error_message
        .clone()
        .or_else(|| response.unified_message.clone())
        .or_else(|| response.issuer_error_message.clone())
        .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string());

    ErrorResponse {
        status_code: http_code,
        code,
        message: message.clone(),
        reason: Some(message),
        attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
        connector_transaction_id: Some(payment_id),
        typed_connector_response: crate::connectors::macros::serialize_typed_connector_payload(
            response,
            "typed_connector_response",
        ),
        ..Default::default()
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<PeachpaymentsV2PaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PeachpaymentsV2PaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let router_data = item.router_data;
        let http_code = item.http_code;
        let response_integrity_object = PaymentResponseIntegrityObject::from(&response);
        let payment_id =
            required_payment_response_id(&response_integrity_object.payment_id, http_code)?;
        let status = AttemptStatus::from(response.status);
        let framework_integrity = Some(AuthoriseIntegrityObject {
            amount: response_integrity_object.amount,
            currency: response_integrity_object.currency,
        });
        let connector_metadata = serde_json::to_value(&response_integrity_object).change_context(
            crate::utils::response_handling_fail(
                http_code,
                "peachpayments_v2: failed to serialize payment integrity metadata",
            ),
        )?;

        // An in-band decline remains a decline even if Peach also includes a
        // malformed or unsupported next action. Never let redirect validation
        // replace the connector's actual failed status. The response snapshot
        // stays available to reconciliation through connector_feature_data.
        if response.status == PeachpaymentsV2IntentStatus::Failed {
            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    connector_feature_data: Some(Secret::new(connector_metadata)),
                    ..router_data.resource_common_data.clone()
                },
                request: PaymentsAuthorizeData {
                    integrity_object: framework_integrity,
                    ..router_data.request.clone()
                },
                response: Err(in_band_failure(&response, http_code, payment_id)),
                ..router_data
            });
        }

        let redirection_data = redirection_data(&response, http_code)?;
        // Both public reference fields alias this value in the shared converter, so
        // retain Peach's provider reference separately in integrity/feature metadata.
        let reference_id = Some(
            router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
        );

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                connector_feature_data: Some(Secret::new(connector_metadata.clone())),
                ..router_data.resource_common_data.clone()
            },
            request: PaymentsAuthorizeData {
                integrity_object: framework_integrity,
                ..router_data.request.clone()
            },
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(payment_id),
                redirection_data,
                connector_metadata: Some(connector_metadata),
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: reference_id,
                incremental_authorization_allowed: None,
                splits: None,
                status_code: http_code,
                payment_account_reference: None,
            }),
            ..router_data
        })
    }
}

impl TryFrom<ResponseRouterData<PeachpaymentsV2PaymentsResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PeachpaymentsV2PaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let router_data = item.router_data;
        let http_code = item.http_code;

        // PSync is authoritative for the current payment. Build every integrity
        // value from this response rather than carrying forward Authorize data.
        let response_integrity_object = PaymentResponseIntegrityObject::from(&response);
        let payment_id =
            required_payment_response_id(&response_integrity_object.payment_id, http_code)?;
        let status = AttemptStatus::from(response.status);
        let framework_integrity = Some(PaymentSynIntegrityObject {
            amount: response_integrity_object.amount,
            currency: response_integrity_object.currency,
        });
        let connector_metadata = serde_json::to_value(&response_integrity_object).change_context(
            crate::utils::response_handling_fail(
                http_code,
                "peachpayments_v2: failed to serialize PSync payment integrity metadata",
            ),
        )?;

        if response.status == PeachpaymentsV2IntentStatus::Failed {
            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    connector_feature_data: Some(Secret::new(connector_metadata)),
                    ..router_data.resource_common_data.clone()
                },
                request: PaymentsSyncData {
                    integrity_object: framework_integrity,
                    ..router_data.request.clone()
                },
                response: Err(in_band_failure(&response, http_code, payment_id)),
                ..router_data
            });
        }

        let redirection_data = redirection_data(&response, http_code)?;
        // Both public reference fields alias this value in the shared converter, so
        // retain Peach's provider reference separately in integrity/feature metadata.
        let reference_id = Some(
            router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
        );

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                connector_feature_data: Some(Secret::new(connector_metadata.clone())),
                ..router_data.resource_common_data.clone()
            },
            request: PaymentsSyncData {
                integrity_object: framework_integrity,
                ..router_data.request.clone()
            },
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(payment_id),
                redirection_data,
                connector_metadata: Some(connector_metadata),
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: reference_id,
                incremental_authorization_allowed: None,
                splits: None,
                status_code: http_code,
                payment_account_reference: None,
            }),
            ..router_data
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

    use super::*;
    use common_utils::{
        metadata::MaskedMetadata,
        request::{Request, RequestContent},
        types::MinorUnitForConnector,
    };
    use domain_types::{
        payment_method_data::DefaultPCIHolder,
        types::{
            generate_payment_authorize_response, generate_payment_sync_response,
            AuthorizationRequest, Connectors,
        },
        utils::ForeignTryFrom,
    };
    use grpc_api_types::payments as proto;
    use interfaces::connector_integration_v2::ConnectorIntegrationV2;
    use serde_json::json;

    use crate::connectors::peachpayments_v2::{headers, PeachpaymentsV2};

    type AuthorizeRouter = RouterDataV2<
        Authorize,
        PaymentFlowData,
        PaymentsAuthorizeData<DefaultPCIHolder>,
        PaymentsResponseData,
    >;
    type PSyncRouter = RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>;

    fn assert_failed_payment_snapshot(flow_data: &PaymentFlowData, expected_payment_id: &str) {
        let metadata = flow_data
            .connector_feature_data
            .as_ref()
            .expect("failed payment metadata must survive response conversion")
            .clone()
            .expose();
        assert_failed_payment_metadata_snapshot(&metadata, expected_payment_id);
    }

    fn assert_failed_public_payment_snapshot(
        connector_feature_data: Option<Secret<String>>,
        expected_payment_id: &str,
    ) {
        let metadata = connector_feature_data
            .expect("failed payment metadata must survive public response generation");
        let metadata: serde_json::Value = serde_json::from_str(&metadata.expose())
            .expect("public connector feature data must contain the integrity JSON snapshot");
        assert_failed_payment_metadata_snapshot(&metadata, expected_payment_id);
    }

    fn assert_failed_payment_metadata_snapshot(
        metadata: &serde_json::Value,
        expected_payment_id: &str,
    ) {
        assert_eq!(metadata["payment_id"], expected_payment_id);
        assert_eq!(metadata["amount"], 6000);
        assert_eq!(metadata["currency"], "ZAR");
        assert_eq!(metadata["net_amount"], 5900);
        assert_eq!(metadata["amount_capturable"], 0);
        assert_eq!(metadata["amount_received"], 6000);
    }

    fn connector_config() -> ConnectorSpecificConfig {
        ConnectorSpecificConfig::PeachpaymentsV2 {
            threeds_profile_id: Secret::new("configured-profile-id".to_string()),
            no_threeds_profile_id: Some(Secret::new(
                "configured-no-threeds-profile-id".to_string(),
            )),
            publishable_key: Secret::new("unused-publishable-key".to_string()),
            merchant_id: Secret::new("configured-merchant-id".to_string()),
            payment_response_hash_key: Secret::new("unused-hash-key".to_string()),
            api_key: Secret::new("secret-api-key".to_string()),
            base_url: None,
        }
    }

    fn authorize_router_for(payment_method_variant: &str) -> AuthorizeRouter {
        let payment_method: proto::PaymentMethod = serde_json::from_value(json!({
            "payment_method": {(payment_method_variant): {}}
        }))
        .expect("public proto payment method");
        let payment_method_data = match payment_method.payment_method.as_ref() {
            Some(proto::payment_method::PaymentMethod::Card(_)) => {
                PaymentMethodData::Card(Default::default())
            }
            _ => PaymentMethodData::<DefaultPCIHolder>::foreign_try_from(payment_method.clone())
                .expect("domain payment method"),
        };
        let authorization = AuthorizationRequest::from(proto::PaymentServiceAuthorizeRequest {
            merchant_transaction_id: Some("merchant-reference".to_string()),
            amount: Some(proto::Money {
                minor_amount: 6000,
                currency: i32::from(proto::Currency::Zar),
            }),
            payment_method: Some(payment_method),
            address: Some(Default::default()),
            return_url: Some("https://merchant.example/return".to_string()),
            ..Default::default()
        });
        let resource_common_data = PaymentFlowData::foreign_try_from((
            authorization.clone(),
            Connectors::default(),
            &MaskedMetadata::default(),
        ))
        .expect("payment flow data");
        let request = PaymentsAuthorizeData::foreign_try_from((authorization, payment_method_data))
            .expect("authorize request data");
        AuthorizeRouter {
            flow: std::marker::PhantomData,
            resource_common_data,
            connector_config: connector_config(),
            request,
            response: Err(ErrorResponse::default()),
        }
    }

    fn authorize_router() -> AuthorizeRouter {
        authorize_router_for("float_redirect")
    }

    fn transform_authorize_response(
        response: PeachpaymentsV2PaymentsResponse,
    ) -> Result<AuthorizeRouter, error_stack::Report<ConnectorError>> {
        AuthorizeRouter::try_from(ResponseRouterData {
            response,
            router_data: authorize_router(),
            http_code: 200,
        })
    }

    fn payment_response(status_value: &str) -> PeachpaymentsV2PaymentsResponse {
        serde_json::from_value(serde_json::json!({
            "payment_id": "peach_payment_123",
            "merchant_id": "merchant_123",
            "status": status_value,
            "amount": 6000,
            "net_amount": 5900,
            "amount_capturable": 0,
            "amount_received": 6000,
            "processor_merchant_id": "processor_merchant_123",
            "currency": "ZAR",
            "payment_method": "pay_later",
            "payment_method_type": "float",
            "attempt_count": 1,
            "connector": "float",
            "merchant_connector_id": "processor_connection_123",
            "connector_transaction_id": "downstream_processor_123",
            "reference_id": "reconciliation_123"
        }))
        .expect("test payment response must deserialize")
    }

    fn test_money(minor_amount: i64) -> common_utils::types::Money {
        serde_json::from_value(json!({
            "amount": minor_amount,
            "currency": "ZAR"
        }))
        .expect("test Money must deserialize")
    }

    fn psync_router(connector_transaction_id: ResponseId) -> PSyncRouter {
        let authorize = authorize_router();
        let mut connectors = Connectors::default();
        connectors.peachpayments_v2.base_url =
            "https://app.sandbox-next.peachpayments.com/api/".to_string();
        let mut resource_common_data = authorize.resource_common_data;
        resource_common_data.connectors = std::sync::Arc::new(connectors);
        PSyncRouter {
            flow: std::marker::PhantomData,
            resource_common_data,
            connector_config: connector_config(),
            request: PaymentsSyncData {
                connector_transaction_id,
                money: test_money(6000),
                ..Default::default()
            },
            response: Err(ErrorResponse::default()),
        }
    }

    fn build_psync_request(
        router: &PSyncRouter,
    ) -> Result<Option<Request>, error_stack::Report<IntegrationError>> {
        <PeachpaymentsV2<DefaultPCIHolder> as ConnectorIntegrationV2<
            PSync,
            PaymentFlowData,
            PaymentsSyncData,
            PaymentsResponseData,
        >>::build_request_v2(PeachpaymentsV2::new(), router)
    }

    fn sync_payment_response(
        response: PeachpaymentsV2PaymentsResponse,
    ) -> Result<PSyncRouter, error_stack::Report<ConnectorError>> {
        PSyncRouter::try_from(ResponseRouterData {
            response,
            router_data: psync_router(ResponseId::ConnectorTransactionId(
                "peach_payment_123".to_string(),
            )),
            http_code: 200,
        })
    }

    #[test]
    fn psync_builds_exact_bodyless_authenticated_get_request() {
        let router = psync_router(ResponseId::ConnectorTransactionId(
            "peach_payment_123".to_string(),
        ));
        let request = build_psync_request(&router)
            .expect("PSync request must build")
            .expect("PSync must make an HTTP request");

        assert_eq!(request.method, common_utils::request::Method::Get);
        assert_eq!(
            request.url,
            "https://app.sandbox-next.peachpayments.com/api/payments/peach_payment_123?force_sync=true"
        );
        assert!(request.body.is_none());
        assert!(request
            .headers
            .iter()
            .any(|(name, _)| name == headers::API_KEY));
        assert!(request
            .headers
            .iter()
            .any(|(name, _)| name == headers::ACCEPT));
        assert!(!request
            .headers
            .iter()
            .any(|(name, _)| name == headers::CONTENT_TYPE));
    }

    #[test]
    fn psync_missing_or_empty_peach_id_fails_before_request_construction() {
        for connector_transaction_id in [
            ResponseId::NoResponseId,
            ResponseId::ConnectorTransactionId(String::new()),
            ResponseId::ConnectorTransactionId(" \t ".to_string()),
        ] {
            let router = psync_router(connector_transaction_id);
            assert!(build_psync_request(&router).is_err());
        }
    }

    #[test]
    fn float_request_serializes_exact_payload_without_internal_fields() {
        let request = PeachpaymentsV2PaymentsRequest::<DefaultPCIHolder> {
            amount: MinorUnit::new(6000),
            currency: Currency::ZAR,
            confirm: true,
            return_url: "https://merchant.example/return".to_string(),
            profile_id: "configured-no-threeds-profile-id".to_string(),
            authentication_type: PeachpaymentsV2AuthenticationType::NoThreeDs,
            browser_info: None,
            payment_method: PeachpaymentsV2PaymentMethod::PayLater,
            payment_method_type: PeachpaymentsV2PaymentMethodType::Float,
            payment_method_data: PeachpaymentsV2PaymentMethodData::PayLater(
                PeachpaymentsV2PayLaterData::FloatRedirect(PeachpaymentsV2EmptyObject {}),
            ),
            capture_method: Some(CaptureMethod::Automatic),
        };

        let actual = serde_json::to_value(&request).expect("request must serialize");
        let expected = serde_json::json!({
            "amount": 6000,
            "currency": "ZAR",
            "confirm": true,
            "return_url": "https://merchant.example/return",
            "profile_id": "configured-no-threeds-profile-id",
            "authentication_type": "no_three_ds",
            "payment_method": "pay_later",
            "payment_method_type": "float",
            "payment_method_data": {"pay_later": {"float_redirect": {}}}
        });
        assert_eq!(actual, expected);
        assert!(actual.get("capture_method").is_none());
        assert!(actual.get("payment_id").is_none());
        assert!(actual.get("payment_experience").is_none());
    }

    #[test]
    fn public_float_payment_method_builds_exact_authorize_request() {
        let router = authorize_router();
        assert!(matches!(
            router.request.payment_method_data,
            PaymentMethodData::PayLater(PayLaterData::FloatRedirect {})
        ));
        assert_eq!(
            router.resource_common_data.payment_method_type,
            Some(common_enums::PaymentMethodType::Float)
        );

        let request =
            PeachpaymentsV2PaymentsRequest::from_router_data(&router, &MinorUnitForConnector)
                .expect("Float request");
        assert_eq!(
            serde_json::to_value(request).expect("wire request"),
            json!({
                "amount": 6000,
                "currency": "ZAR",
                "confirm": true,
                "return_url": "https://merchant.example/return",
                "profile_id": "configured-no-threeds-profile-id",
                "authentication_type": "no_three_ds",
                "payment_method": "pay_later",
                "payment_method_type": "float",
                "payment_method_data": {"pay_later": {"float_redirect": {}}}
            })
        );
    }

    #[test]
    fn public_peach_eft_payment_method_builds_exact_authorize_request() {
        let router = authorize_router_for("peach_eft");
        assert_eq!(
            router.request.payment_method_data,
            PaymentMethodData::BankTransfer(Box::new(BankTransferData::PeachEft {}))
        );
        assert_eq!(
            router.resource_common_data.payment_method_type,
            Some(common_enums::PaymentMethodType::PeachEft)
        );
        assert_eq!(
            common_enums::PaymentMethodType::foreign_try_from(proto::PaymentMethodType::PeachEft)
                .expect("PeachEFT proto payment method type"),
            common_enums::PaymentMethodType::PeachEft
        );
        assert_eq!(
            common_enums::PaymentMethodType::PeachEft.to_string(),
            "peach_eft"
        );
        assert_eq!(
            "peach_eft"
                .parse::<common_enums::PaymentMethodType>()
                .expect("public payment method type must parse"),
            common_enums::PaymentMethodType::PeachEft
        );

        let request =
            PeachpaymentsV2PaymentsRequest::from_router_data(&router, &MinorUnitForConnector)
                .expect("PeachEFT request");
        let actual = serde_json::to_value(request).expect("wire request");
        assert_eq!(
            actual,
            json!({
                "amount": 6000,
                "currency": "ZAR",
                "confirm": true,
                "return_url": "https://merchant.example/return",
                "profile_id": "configured-no-threeds-profile-id",
                "authentication_type": "no_three_ds",
                "payment_method": "bank_transfer",
                "payment_method_type": "peach_eft",
                "payment_method_data": {"bank_transfer": {"peach_eft": {}}}
            })
        );
        for field in [
            "payment_id",
            "payment_experience",
            "capture_method",
            "capture_now",
            "display_qr_code",
            "qr_code",
            "qr_code_information",
        ] {
            assert!(actual.get(field).is_none(), "{field} must not be sent");
        }
    }

    #[test]
    fn public_masterpass_payment_method_builds_exact_redirect_only_request() {
        let mut router = authorize_router_for("masterpass");
        router.request.capture_method = Some(CaptureMethod::Automatic);
        let public_domain = router.request.payment_method_data.clone();
        assert_eq!(
            public_domain,
            PaymentMethodData::Wallet(WalletData::Masterpass {})
        );
        assert_eq!(
            router.resource_common_data.payment_method_type,
            Some(common_enums::PaymentMethodType::Masterpass)
        );
        assert_eq!(
            common_enums::PaymentMethodType::foreign_try_from(proto::PaymentMethodType::Masterpass)
                .expect("Masterpass proto payment method type"),
            common_enums::PaymentMethodType::Masterpass
        );
        assert_eq!(
            common_enums::PaymentMethod::foreign_try_from(proto::PaymentMethodType::Masterpass)
                .expect("Masterpass high-level payment method"),
            common_enums::PaymentMethod::Wallet
        );
        assert_eq!(
            common_enums::PaymentMethodType::Masterpass.to_string(),
            "masterpass"
        );
        assert_eq!(
            common_enums::PaymentMethodType::Masterpass.to_display_name(),
            "Masterpass"
        );
        assert_eq!(
            "masterpass"
                .parse::<common_enums::PaymentMethodType>()
                .expect("public payment method type must parse"),
            common_enums::PaymentMethodType::Masterpass
        );

        let public_proto = proto::PaymentMethod::foreign_try_from(public_domain.clone())
            .expect("Masterpass domain data must convert back to proto");
        assert!(matches!(
            public_proto.payment_method,
            Some(proto::payment_method::PaymentMethod::Masterpass(_))
        ));
        assert_eq!(
            PaymentMethodData::foreign_try_from(public_proto)
                .expect("Masterpass proto data must round trip"),
            public_domain
        );

        let request =
            PeachpaymentsV2PaymentsRequest::from_router_data(&router, &MinorUnitForConnector)
                .expect("Masterpass request");
        assert_eq!(request.capture_method, Some(CaptureMethod::Automatic));
        let actual = serde_json::to_value(request).expect("wire request");
        assert_eq!(
            actual,
            json!({
                "amount": 6000,
                "currency": "ZAR",
                "confirm": true,
                "return_url": "https://merchant.example/return",
                "profile_id": "configured-no-threeds-profile-id",
                "authentication_type": "no_three_ds",
                "payment_method": "wallet",
                "payment_method_type": "scan_to_pay",
                "payment_method_data": {"wallet": {"scan_to_pay_redirect": {}}}
            })
        );
        for field in [
            "payment_id",
            "payment_experience",
            "capture_method",
            "capture_now",
            "display_qr_code",
            "qr_code",
            "qr_code_data",
            "qr_code_information",
        ] {
            assert!(actual.get(field).is_none(), "{field} must not be sent");
        }
    }

    fn assert_pay_later_authorize_request(
        proto_variant: &str,
        expected_data: PayLaterData,
        expected_type: common_enums::PaymentMethodType,
        wire_type: &str,
        wire_data_variant: &str,
    ) {
        let router = authorize_router_for(proto_variant);
        assert_eq!(
            router.request.payment_method_data,
            PaymentMethodData::PayLater(expected_data)
        );
        assert_eq!(
            router.resource_common_data.payment_method_type,
            Some(expected_type)
        );
        assert_eq!(expected_type.to_string(), wire_type);
        assert_eq!(
            wire_type
                .parse::<common_enums::PaymentMethodType>()
                .expect("public payment method type must parse"),
            expected_type
        );

        let request =
            PeachpaymentsV2PaymentsRequest::from_router_data(&router, &MinorUnitForConnector)
                .expect("PayLater request");
        let actual = serde_json::to_value(request).expect("wire request");
        assert_eq!(
            actual,
            json!({
                "amount": 6000,
                "currency": "ZAR",
                "confirm": true,
                "return_url": "https://merchant.example/return",
                "profile_id": "configured-no-threeds-profile-id",
                "authentication_type": "no_three_ds",
                "payment_method": "pay_later",
                "payment_method_type": wire_type,
                "payment_method_data": {"pay_later": {(wire_data_variant): {}}}
            })
        );
        for field in [
            "payment_id",
            "payment_experience",
            "capture_method",
            "capture_now",
            "display_qr_code",
            "qr_code",
            "qr_code_information",
        ] {
            assert!(actual.get(field).is_none(), "{field} must not be sent");
        }
    }

    #[test]
    fn public_payflex_payment_method_builds_exact_authorize_request() {
        assert_pay_later_authorize_request(
            "payflex_redirect",
            PayLaterData::PayflexRedirect {},
            common_enums::PaymentMethodType::Payflex,
            "payflex",
            "payflex_redirect",
        );
    }

    #[test]
    fn public_happy_pay_payment_method_builds_exact_authorize_request() {
        assert_pay_later_authorize_request(
            "happy_pay_redirect",
            PayLaterData::HappyPayRedirect {},
            common_enums::PaymentMethodType::HappyPay,
            "happy_pay",
            "happy_pay_redirect",
        );
    }

    #[test]
    fn public_payjustnow_payment_method_builds_exact_authorize_request() {
        assert_pay_later_authorize_request(
            "payjustnow_redirect",
            PayLaterData::PayjustnowRedirect {},
            common_enums::PaymentMethodType::Payjustnow,
            "payjustnow",
            "payjustnow_redirect",
        );
    }

    #[test]
    fn manual_capture_is_rejected_before_request_serialization() {
        let mut router = authorize_router();
        router.request.capture_method = Some(CaptureMethod::Manual);
        assert!(
            PeachpaymentsV2PaymentsRequest::from_router_data(&router, &MinorUnitForConnector,)
                .is_err()
        );
    }

    #[test]
    fn complete_psync_response_uses_current_ids_amounts_and_integrity_metadata() {
        let mut response = payment_response("succeeded");
        response.payment_id = "peach_payment_current_999".to_string();
        response.amount = MinorUnit::new(7200);
        response.net_amount = MinorUnit::new(7100);
        response.amount_capturable = MinorUnit::new(321);
        response.amount_received = Some(MinorUnit::new(7000));
        response.connector_transaction_id = Some("downstream_current_999".to_string());
        response.reference_id = Some("current_reconciliation_999".to_string());

        let result = sync_payment_response(response).expect("PSync success response");
        assert_eq!(result.resource_common_data.status, AttemptStatus::Charged);
        assert_eq!(
            result
                .resource_common_data
                .connector_request_reference_id
                .as_str(),
            "merchant-reference"
        );
        let integrity = result
            .request
            .integrity_object
            .as_ref()
            .expect("current PSync integrity");
        assert_eq!(integrity.amount, MinorUnit::new(7200));
        assert_eq!(integrity.currency, Currency::ZAR);
        let psync_response =
            generate_payment_sync_response(result.clone()).expect("public PSync response");
        assert_eq!(
            psync_response.merchant_transaction_id.as_deref(),
            Some("merchant-reference")
        );
        assert_eq!(
            psync_response.connector_reference_id.as_deref(),
            Some("merchant-reference")
        );

        match result.response.expect("successful PSync response") {
            PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(payment_id),
                connector_metadata: Some(metadata),
                connector_response_reference_id,
                network_txn_id,
                ..
            } => {
                assert_eq!(payment_id, "peach_payment_current_999");
                assert_eq!(
                    connector_response_reference_id.as_deref(),
                    Some("merchant-reference")
                );
                assert!(network_txn_id.is_none());
                assert_eq!(metadata["payment_id"], "peach_payment_current_999");
                assert_eq!(metadata["status"], "succeeded");
                assert_eq!(metadata["amount"], 7200);
                assert_eq!(metadata["currency"], "ZAR");
                assert_eq!(metadata["net_amount"], 7100);
                assert_eq!(metadata["amount_capturable"], 321);
                assert_eq!(metadata["amount_received"], 7000);
                assert_eq!(metadata["reference_id"], "current_reconciliation_999");
                assert_eq!(
                    metadata["connector_transaction_id"],
                    "downstream_current_999"
                );
            }
            other => panic!("expected PSync transaction response, got {other:?}"),
        }
    }

    #[test]
    fn pending_psync_response_uses_current_response_status_and_amount() {
        let mut response = payment_response("processing");
        response.amount = MinorUnit::new(6500);
        let result = sync_payment_response(response).expect("pending PSync response");

        assert_eq!(result.resource_common_data.status, AttemptStatus::Pending);
        assert_eq!(
            result
                .request
                .integrity_object
                .as_ref()
                .expect("pending PSync integrity")
                .amount,
            MinorUnit::new(6500)
        );
        assert!(result.response.is_ok());
    }

    #[test]
    fn failed_psync_response_retains_actual_peach_failure_identity() {
        let mut response = payment_response("failed");
        response.payment_id = "peach_failed_456".to_string();
        response.error_code = Some("100.396.101".to_string());
        response.error_message = Some("shopper cancelled".to_string());

        let result = sync_payment_response(response).expect("in-band PSync failure");
        assert_eq!(result.resource_common_data.status, AttemptStatus::Failure);
        assert_failed_payment_snapshot(&result.resource_common_data, "peach_failed_456");
        let failure = result.response.as_ref().expect_err("failed payment error");
        assert_eq!(failure.code, "100.396.101");
        assert_eq!(failure.message, "shopper cancelled");
        assert_eq!(
            failure.connector_transaction_id.as_deref(),
            Some("peach_failed_456")
        );
        assert_eq!(
            failure.attempt_status,
            Some(FlowStatus::Payment(AttemptStatus::Failure))
        );

        let public_response =
            generate_payment_sync_response(result).expect("public PSync failure response");
        assert!(public_response.error.is_some());
        assert_failed_public_payment_snapshot(
            public_response.connector_feature_data,
            "peach_failed_456",
        );
    }

    #[test]
    fn complete_authorize_response_preserves_redirect_id_metadata_and_integrity() {
        let mut response = payment_response("requires_customer_action");
        response.payment_method_type = Some("payflex".to_string());
        response.next_action = Some(PeachpaymentsV2NextAction {
            next_action_type: PeachpaymentsV2NextActionType::RedirectToUrl,
            redirect_to_url: Some(
                "https://app.sandbox-next.peachpayments.com/api/payments/redirect/abc?x=1"
                    .to_string(),
            ),
        });
        let result = AuthorizeRouter::try_from(ResponseRouterData {
            response,
            router_data: authorize_router_for("payflex_redirect"),
            http_code: 200,
        })
        .expect("valid redirect response");

        assert_eq!(
            result.resource_common_data.status,
            AttemptStatus::AuthenticationPending
        );
        let integrity = result
            .request
            .integrity_object
            .as_ref()
            .expect("response integrity");
        assert_eq!(integrity.amount, MinorUnit::new(6000));
        assert_eq!(integrity.currency, Currency::ZAR);
        let authorize_response =
            generate_payment_authorize_response(result.clone()).expect("public Payflex response");
        assert_eq!(
            authorize_response.merchant_transaction_id.as_deref(),
            Some("merchant-reference")
        );
        assert_eq!(
            authorize_response.connector_reference_id.as_deref(),
            Some("merchant-reference")
        );
        match result.response.expect("successful response envelope") {
            PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(payment_id),
                redirection_data: Some(redirect),
                connector_metadata: Some(metadata),
                connector_response_reference_id,
                ..
            } => {
                assert_eq!(payment_id, "peach_payment_123");
                assert!(matches!(
                    *redirect,
                    RedirectForm::Uri { ref uri }
                        if uri == "https://app.sandbox-next.peachpayments.com/api/payments/redirect/abc?x=1"
                ));
                assert_eq!(
                    metadata["connector_transaction_id"],
                    "downstream_processor_123"
                );
                assert_eq!(metadata["net_amount"], 5900);
                assert_eq!(metadata["reference_id"], "reconciliation_123");
                assert_eq!(
                    connector_response_reference_id.as_deref(),
                    Some("merchant-reference")
                );
            }
            other => panic!("expected payment transaction response, got {other:?}"),
        }

        let card_router = authorize_router_for("card");
        assert!(matches!(
            &card_router.request.payment_method_data,
            PaymentMethodData::Card(_)
        ));
        let mut card_response = payment_response("succeeded");
        card_response.payment_method = "card".to_string();
        card_response.payment_method_type = Some("credit".to_string());
        let card_result = AuthorizeRouter::try_from(ResponseRouterData {
            response: card_response,
            router_data: card_router,
            http_code: 200,
        })
        .expect("valid raw Card response");
        let authorize_response =
            generate_payment_authorize_response(card_result).expect("public raw Card response");

        assert_eq!(
            authorize_response.connector_transaction_id.as_deref(),
            Some("peach_payment_123")
        );
        assert_eq!(
            authorize_response.merchant_transaction_id.as_deref(),
            Some("merchant-reference")
        );
        assert_eq!(
            authorize_response.connector_reference_id.as_deref(),
            Some("merchant-reference")
        );
        let metadata = authorize_response
            .connector_feature_data
            .expect("raw Card response metadata")
            .expose();
        let metadata: serde_json::Value =
            serde_json::from_str(&metadata).expect("raw Card response integrity metadata");
        assert_eq!(metadata["reference_id"], "reconciliation_123");
    }

    #[test]
    fn complete_failed_response_is_not_masked_by_unsupported_next_action() {
        let mut response = payment_response("failed");
        response.error_code = Some("100.396.101".to_string());
        response.error_message = Some("declined".to_string());
        response.next_action = Some(PeachpaymentsV2NextAction {
            next_action_type: PeachpaymentsV2NextActionType::Unknown,
            redirect_to_url: None,
        });
        let result = AuthorizeRouter::try_from(ResponseRouterData {
            response,
            router_data: authorize_router(),
            http_code: 200,
        })
        .expect("in-band failure must not fail response handling");

        assert_eq!(result.resource_common_data.status, AttemptStatus::Failure);
        assert_failed_payment_snapshot(&result.resource_common_data, "peach_payment_123");
        let failure = result.response.as_ref().expect_err("in-band failure");
        assert_eq!(failure.code, "100.396.101".to_string());
        assert_eq!(failure.message, "declined");
        assert_eq!(
            failure.connector_transaction_id.as_deref(),
            Some("peach_payment_123")
        );
        assert_eq!(
            failure.attempt_status,
            Some(FlowStatus::Payment(AttemptStatus::Failure))
        );

        let public_response =
            generate_payment_authorize_response(result).expect("public Authorize failure response");
        assert!(public_response.error.is_some());
        assert_failed_public_payment_snapshot(
            public_response.connector_feature_data,
            "peach_payment_123",
        );
    }

    #[test]
    fn failed_public_payment_responses_without_feature_metadata_return_none() {
        let mut authorize =
            transform_authorize_response(payment_response("failed")).expect("Authorize failure");
        authorize.resource_common_data.connector_feature_data = None;
        let authorize_response = generate_payment_authorize_response(authorize)
            .expect("public Authorize failure response without metadata");
        assert!(authorize_response.connector_feature_data.is_none());

        let mut psync = sync_payment_response(payment_response("failed")).expect("PSync failure");
        psync.resource_common_data.connector_feature_data = None;
        let psync_response = generate_payment_sync_response(psync)
            .expect("public PSync failure response without metadata");
        assert!(psync_response.connector_feature_data.is_none());
    }

    #[test]
    fn authorize_blank_response_payment_id_is_rejected_for_success_and_failure() {
        for status_value in ["succeeded", "failed"] {
            for blank_id in ["", " \t\n"] {
                let mut response = payment_response(status_value);
                response.payment_id = blank_id.to_string();
                assert!(
                    transform_authorize_response(response).is_err(),
                    "Authorize must reject a blank response payment_id for {status_value}"
                );
            }
        }
    }

    #[test]
    fn psync_blank_response_payment_id_never_falls_back_to_lookup_or_processor_ids() {
        for status_value in ["succeeded", "failed"] {
            for blank_id in ["", " \t\n"] {
                let mut response = payment_response(status_value);
                response.payment_id = blank_id.to_string();
                assert!(
                    sync_payment_response(response).is_err(),
                    "PSync must reject a blank response payment_id for {status_value}"
                );
            }
        }
    }

    #[test]
    fn nonblank_response_payment_ids_are_preserved_verbatim() {
        let mut authorize_response = payment_response("succeeded");
        authorize_response.payment_id = " peach_success_edges ".to_string();
        let authorize_result = transform_authorize_response(authorize_response)
            .expect("nonblank Authorize payment_id must be accepted");
        match authorize_result
            .response
            .expect("successful Authorize envelope")
        {
            PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(payment_id),
                ..
            } => assert_eq!(payment_id, " peach_success_edges "),
            other => panic!("expected Authorize transaction response, got {other:?}"),
        }

        let mut psync_response = payment_response("failed");
        psync_response.payment_id = " peach_failure_edges ".to_string();
        let psync_result = sync_payment_response(psync_response).expect("controlled PSync failure");
        assert_failed_payment_snapshot(&psync_result.resource_common_data, " peach_failure_edges ");
        let failure = psync_result.response.expect_err("failed PSync envelope");
        assert_eq!(
            failure.connector_transaction_id.as_deref(),
            Some(" peach_failure_edges ")
        );
    }

    #[test]
    fn redirect_response_uses_verbatim_url_and_source_amounts() {
        let mut response = payment_response("requires_customer_action");
        response.next_action = Some(PeachpaymentsV2NextAction {
            next_action_type: PeachpaymentsV2NextActionType::RedirectToUrl,
            redirect_to_url: Some(
                "https://app.sandbox-next.peachpayments.com/api/payments/redirect/abc?x=1"
                    .to_string(),
            ),
        });

        assert_eq!(
            AttemptStatus::from(response.status),
            AttemptStatus::AuthenticationPending
        );
        let redirect = redirection_data(&response, 200)
            .expect("direct redirect must be supported")
            .expect("redirect must be present");
        assert!(matches!(
            *redirect,
            RedirectForm::Uri { ref uri }
                if uri == "https://app.sandbox-next.peachpayments.com/api/payments/redirect/abc?x=1"
        ));

        let integrity = PaymentResponseIntegrityObject::from(&response);
        assert_eq!(integrity.payment_id, "peach_payment_123");
        assert_eq!(integrity.amount, MinorUnit::new(6000));
        assert_eq!(integrity.net_amount, MinorUnit::new(5900));
        assert_eq!(integrity.currency, Currency::ZAR);
        assert_eq!(
            integrity.connector_transaction_id.as_deref(),
            Some("downstream_processor_123")
        );
    }

    #[test]
    fn failed_response_retains_peach_failure_details() {
        let mut response = payment_response("failed");
        response.error_code = Some("100.396.101".to_string());
        response.error_message = Some("shopper cancelled".to_string());
        response.next_action = Some(PeachpaymentsV2NextAction {
            next_action_type: PeachpaymentsV2NextActionType::Unknown,
            redirect_to_url: None,
        });

        let failure = in_band_failure(&response, 200, response.payment_id.clone());
        assert_eq!(failure.code, "100.396.101");
        assert_eq!(failure.message, "shopper cancelled");
        assert_eq!(
            failure.connector_transaction_id.as_deref(),
            Some("peach_payment_123")
        );
        assert_eq!(
            failure.attempt_status,
            Some(FlowStatus::Payment(AttemptStatus::Failure))
        );
    }

    #[test]
    fn unsupported_or_missing_customer_action_is_rejected() {
        let mut response = payment_response("requires_customer_action");
        assert!(redirection_data(&response, 200).is_err());

        response.next_action = Some(PeachpaymentsV2NextAction {
            next_action_type: PeachpaymentsV2NextActionType::RedirectToUrl,
            redirect_to_url: None,
        });
        assert!(redirection_data(&response, 200).is_err());

        response.next_action = serde_json::from_value(serde_json::json!({
            "type": "qr_code_information",
            "payload": "not-a-redirect"
        }))
        .expect("unknown next action must deserialize");
        assert!(redirection_data(&response, 200).is_err());
    }

    #[test]
    fn every_documented_status_maps_explicitly_and_unknown_is_not_success() {
        let cases = [
            (
                PeachpaymentsV2IntentStatus::Succeeded,
                AttemptStatus::Charged,
            ),
            (PeachpaymentsV2IntentStatus::Failed, AttemptStatus::Failure),
            (
                PeachpaymentsV2IntentStatus::Cancelled,
                AttemptStatus::Voided,
            ),
            (
                PeachpaymentsV2IntentStatus::CancelledPostCapture,
                AttemptStatus::VoidedPostCapture,
            ),
            (
                PeachpaymentsV2IntentStatus::Processing,
                AttemptStatus::Pending,
            ),
            (
                PeachpaymentsV2IntentStatus::RequiresCustomerAction,
                AttemptStatus::AuthenticationPending,
            ),
            (
                PeachpaymentsV2IntentStatus::RequiresMerchantAction,
                AttemptStatus::Pending,
            ),
            (
                PeachpaymentsV2IntentStatus::RequiresPaymentMethod,
                AttemptStatus::PaymentMethodAwaited,
            ),
            (
                PeachpaymentsV2IntentStatus::RequiresConfirmation,
                AttemptStatus::ConfirmationAwaited,
            ),
            (
                PeachpaymentsV2IntentStatus::RequiresCapture,
                AttemptStatus::Authorized,
            ),
            (
                PeachpaymentsV2IntentStatus::PartiallyCaptured,
                AttemptStatus::PartialCharged,
            ),
            (
                PeachpaymentsV2IntentStatus::PartiallyCapturedAndCapturable,
                AttemptStatus::PartialChargedAndChargeable,
            ),
            (
                PeachpaymentsV2IntentStatus::PartiallyAuthorizedAndRequiresCapture,
                AttemptStatus::PartiallyAuthorized,
            ),
            (
                PeachpaymentsV2IntentStatus::PartiallyCapturedAndProcessing,
                AttemptStatus::CaptureInitiated,
            ),
            (
                PeachpaymentsV2IntentStatus::Conflicted,
                AttemptStatus::Unresolved,
            ),
            (PeachpaymentsV2IntentStatus::Expired, AttemptStatus::Expired),
            (PeachpaymentsV2IntentStatus::Unknown, AttemptStatus::Unknown),
        ];

        for (peach_status, expected) in cases {
            assert_eq!(AttemptStatus::from(peach_status), expected);
        }
        assert_eq!(
            serde_json::from_value::<PeachpaymentsV2IntentStatus>(serde_json::json!(
                "future_status"
            ))
            .expect("future statuses must deserialize"),
            PeachpaymentsV2IntentStatus::Unknown
        );
    }

    type RefundRouter = RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>;
    type RSyncRouter = RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>;

    fn refund_router(refund_amount: i64) -> RefundRouter {
        let mut connectors = Connectors::default();
        connectors.peachpayments_v2.base_url =
            "https://app.sandbox-next.peachpayments.com/api/".to_string();
        RefundRouter {
            flow: std::marker::PhantomData,
            resource_common_data: RefundFlowData {
                merchant_id: Default::default(),
                status: RefundStatus::Pending,
                refund_id: Some("merchant-refund-reference".to_string()),
                connectors: std::sync::Arc::new(connectors),
                connector_request_reference_id: "merchant-refund-reference".to_string(),
                raw_connector_response: None,
                typed_connector_response: None,
                connector_response_headers: None,
                raw_connector_request: None,
                typed_connector_request: None,
                access_token: None,
                connector_feature_data: None,
                test_mode: Some(true),
                payment_method: None,
                merchant_request_id: None,
                raw_connector_status: None,
            },
            connector_config: connector_config(),
            request: RefundsData {
                refund_id: "merchant-refund-reference".to_string(),
                connector_transaction_id: "peach_payment_123".to_string(),
                currency: Currency::ZAR,
                payment_money: test_money(6000),
                refund_money: test_money(refund_amount),
                payment_method_data: None,
                ..Default::default()
            },
            response: Err(ErrorResponse::default()),
        }
    }

    fn build_refund_request(
        router: &RefundRouter,
    ) -> Result<Option<Request>, error_stack::Report<IntegrationError>> {
        <PeachpaymentsV2<DefaultPCIHolder> as ConnectorIntegrationV2<
            Refund,
            RefundFlowData,
            RefundsData,
            RefundsResponseData,
        >>::build_request_v2(PeachpaymentsV2::new(), router)
    }

    fn request_json(request: Request) -> serde_json::Value {
        match request.body.expect("refund must have a JSON body") {
            RequestContent::Json(payload) => {
                serde_json::to_value(payload).expect("refund body must serialize to JSON")
            }
            RequestContent::RawBytes(bytes) => {
                serde_json::from_slice(&bytes).expect("refund body must be valid JSON")
            }
            other => panic!("expected JSON request content, got {other:?}"),
        }
    }

    fn refund_response(status_value: &str) -> PeachpaymentsV2RefundResponse {
        serde_json::from_value(json!({
            "refund_id": "peach_refund_456",
            "payment_id": "peach_payment_123",
            "amount": 6000,
            "currency": "ZAR",
            "status": status_value,
            "connector": "scan_to_pay_processor",
            "reason": "requested_by_customer",
            "metadata": {"merchant_key": "merchant_value"},
            "created_at": "2026-11-27T10:00:00Z",
            "updated_at": "2026-11-27T10:01:00Z",
            "profile_id": "response-profile-id",
            "merchant_connector_id": "processor_connection_456",
            "split_refunds": {"charges": []},
            "raw_connector_response": "{\"processor_refund_id\":\"processor_refund_789\"}"
        }))
        .expect("test refund response must deserialize")
    }

    fn transform_refund_response(
        response: PeachpaymentsV2RefundResponse,
    ) -> Result<RefundRouter, error_stack::Report<ConnectorError>> {
        RefundRouter::try_from(ResponseRouterData {
            response,
            router_data: refund_router(6000),
            http_code: 200,
        })
    }

    fn rsync_router(connector_refund_id: &str) -> RSyncRouter {
        let refund = refund_router(6000);
        RSyncRouter {
            flow: std::marker::PhantomData,
            resource_common_data: refund.resource_common_data,
            connector_config: refund.connector_config,
            request: RefundSyncData {
                connector_transaction_id: refund.request.connector_transaction_id,
                connector_refund_id: connector_refund_id.to_string(),
                refund_connector_metadata: Some(Secret::new(json!({
                    "refund_id": "stale-refund-id",
                    "processor_refund_id": "must-never-be-a-path-fallback"
                }))),
                ..Default::default()
            },
            response: Err(ErrorResponse::default()),
        }
    }

    fn build_rsync_request(
        router: &RSyncRouter,
    ) -> Result<Option<Request>, error_stack::Report<IntegrationError>> {
        <PeachpaymentsV2<DefaultPCIHolder> as ConnectorIntegrationV2<
            RSync,
            RefundFlowData,
            RefundSyncData,
            RefundsResponseData,
        >>::build_request_v2(PeachpaymentsV2::new(), router)
    }

    fn transform_rsync_response(
        response: PeachpaymentsV2RefundResponse,
        connector_refund_id: &str,
    ) -> Result<RSyncRouter, error_stack::Report<ConnectorError>> {
        RSyncRouter::try_from(ResponseRouterData {
            response,
            router_data: rsync_router(connector_refund_id),
            http_code: 200,
        })
    }

    #[test]
    fn refund_full_and_partial_requests_have_exact_json_and_authenticated_post() {
        let full = build_refund_request(&refund_router(6000))
            .expect("full refund request must build")
            .expect("full refund must make an HTTP request");
        assert_eq!(full.method, common_utils::request::Method::Post);
        assert_eq!(
            full.url,
            "https://app.sandbox-next.peachpayments.com/api/refunds"
        );
        assert!(full
            .headers
            .iter()
            .any(|(name, _)| name == headers::API_KEY));
        assert!(full
            .headers
            .iter()
            .any(|(name, _)| name == headers::CONTENT_TYPE));
        let full_json = request_json(full);
        assert_eq!(
            full_json,
            json!({
                "payment_id": "peach_payment_123",
                "merchant_id": "configured-merchant-id",
                "amount": 6000
            })
        );

        let mut partial_router = refund_router(2500);
        partial_router.request.reason = Some("requested_by_customer".to_string());
        let partial = build_refund_request(&partial_router)
            .expect("partial PayLater-compatible refund request must build")
            .expect("partial refund must make an HTTP request");
        let partial_json = request_json(partial);
        assert_eq!(
            partial_json,
            json!({
                "payment_id": "peach_payment_123",
                "merchant_id": "configured-merchant-id",
                "amount": 2500,
                "reason": "requested_by_customer"
            })
        );

        for body in [&full_json, &partial_json] {
            for forbidden in [
                "refund_id",
                "profile_id",
                "refund_type",
                "capture_method",
                "payment_method",
                "payment_method_data",
                "currency",
            ] {
                assert!(
                    body.get(forbidden).is_none(),
                    "{forbidden} must not be sent"
                );
            }
        }
    }

    #[test]
    fn refund_response_uses_returned_ids_status_integrity_and_complete_metadata() {
        let result = transform_refund_response(refund_response("pending"))
            .expect("pending refund response must transform");
        assert_eq!(result.resource_common_data.status, RefundStatus::Pending);
        let integrity = result
            .request
            .integrity_object
            .as_ref()
            .expect("refund response integrity");
        assert_eq!(integrity.refund_amount, MinorUnit::new(6000));
        assert_eq!(integrity.currency, Currency::ZAR);

        let metadata = result
            .request
            .refund_connector_metadata
            .as_ref()
            .expect("refund response metadata")
            .clone()
            .expose();
        assert_eq!(metadata["refund_id"], "peach_refund_456");
        assert_eq!(metadata["payment_id"], "peach_payment_123");
        assert_eq!(metadata["status"], "pending");
        assert_eq!(metadata["amount"], 6000);
        assert_eq!(metadata["currency"], "ZAR");
        assert_eq!(metadata["connector"], "scan_to_pay_processor");
        assert_eq!(
            metadata["merchant_connector_id"],
            "processor_connection_456"
        );
        assert_eq!(metadata["created_at"], "2026-11-27T10:00:00Z");
        assert_eq!(metadata["updated_at"], "2026-11-27T10:01:00Z");
        assert_eq!(metadata["metadata"]["merchant_key"], "merchant_value");
        assert_eq!(metadata["split_refunds"]["charges"], json!([]));
        assert_eq!(
            metadata["raw_connector_response"],
            "{\"processor_refund_id\":\"processor_refund_789\"}"
        );

        let response = result.response.expect("pending refund response envelope");
        assert_eq!(response.connector_refund_id, "peach_refund_456");
        assert_eq!(response.refund_status, RefundStatus::Pending);
        assert_eq!(response.status_code, 200);
        assert!(response.acquirer_reference_number.is_none());
    }

    #[test]
    fn refund_missing_or_blank_original_payment_id_fails_before_http() {
        for payment_id in ["", " \t "] {
            let mut router = refund_router(6000);
            router.request.connector_transaction_id = payment_id.to_string();
            assert!(build_refund_request(&router).is_err());
        }
    }

    #[test]
    fn peach_eft_bank_transfer_guards_reject_before_body_construction() {
        let mut broad = refund_router(6000);
        broad.resource_common_data.payment_method = Some(PaymentMethodCategory::BankTransfer);
        assert!(build_refund_request(&broad).is_err());

        for method_data in [BankTransferData::PeachEft {}, BankTransferData::Pse {}] {
            let mut full_data = refund_router(6000);
            full_data.request.payment_method_data =
                Some(PaymentMethodData::BankTransfer(Box::new(method_data)));
            assert!(build_refund_request(&full_data).is_err());
        }
    }

    #[test]
    fn wallet_refunds_reject_known_partials_allow_full_and_reject_other_rails() {
        let mut broad_partial = refund_router(2500);
        broad_partial.resource_common_data.payment_method = Some(PaymentMethodCategory::Wallet);
        assert!(build_refund_request(&broad_partial).is_err());

        let mut broad_full = refund_router(6000);
        broad_full.resource_common_data.payment_method = Some(PaymentMethodCategory::Wallet);
        assert!(build_refund_request(&broad_full).is_ok());

        let mut masterpass_partial = refund_router(2500);
        masterpass_partial.request.payment_method_data =
            Some(PaymentMethodData::Wallet(WalletData::Masterpass {}));
        assert!(build_refund_request(&masterpass_partial).is_err());

        let mut masterpass_full = refund_router(6000);
        masterpass_full.request.payment_method_data =
            Some(PaymentMethodData::Wallet(WalletData::Masterpass {}));
        assert!(build_refund_request(&masterpass_full).is_ok());

        let mut other_wallet = refund_router(6000);
        other_wallet.request.payment_method_data =
            Some(PaymentMethodData::Wallet(WalletData::DanaRedirect {}));
        assert!(build_refund_request(&other_wallet).is_err());
    }

    #[test]
    fn card_category_without_payment_payload_allows_full_and_partial_refunds() {
        for refund_amount in [6000, 2500] {
            let mut card = refund_router(refund_amount);
            card.resource_common_data.payment_method = Some(PaymentMethodCategory::Card);
            assert!(card.request.payment_method_data.is_none());
            assert!(
                build_refund_request(&card).is_ok(),
                "credit/debit Card metadata without an original payment payload must be accepted"
            );
        }
    }

    #[test]
    fn absent_method_metadata_does_not_invent_a_masterpass_partial_guard() {
        let result = build_refund_request(&refund_router(2500));
        assert!(
            result.is_ok(),
            "with no method metadata the provider must decide eligibility"
        );
    }

    #[test]
    fn in_band_failed_refund_is_not_success_and_preserves_failure_metadata() {
        let mut response = refund_response("failed");
        response.error_code = Some("REFUND_DECLINED".to_string());
        response.error_message = Some("refund declined by processor".to_string());
        response.unified_code = Some("unified_refund_failure".to_string());
        response.unified_message = Some("unified failure".to_string());

        let result = transform_refund_response(response)
            .expect("in-band failure must still produce a controlled response");
        assert_eq!(result.resource_common_data.status, RefundStatus::Failure);
        let metadata = result
            .request
            .refund_connector_metadata
            .as_ref()
            .expect("failed refund metadata")
            .clone()
            .expose();
        assert_eq!(metadata["refund_id"], "peach_refund_456");
        assert_eq!(metadata["payment_id"], "peach_payment_123");
        assert_eq!(metadata["error_code"], "REFUND_DECLINED");
        assert_eq!(metadata["unified_code"], "unified_refund_failure");
        assert_eq!(
            result
                .request
                .integrity_object
                .as_ref()
                .expect("failed refund integrity")
                .refund_amount,
            MinorUnit::new(6000)
        );

        let failure = result.response.expect_err("failed refund must be an error");
        assert_eq!(failure.code, "REFUND_DECLINED");
        assert_eq!(failure.message, "refund declined by processor");
        assert_eq!(failure.status_code, 200);
        assert_eq!(
            failure.attempt_status,
            Some(FlowStatus::Refund(RefundStatus::Failure))
        );
        assert_eq!(
            failure.connector_transaction_id.as_deref(),
            Some("peach_payment_123")
        );
        assert!(failure
            .typed_connector_response
            .as_deref()
            .is_some_and(|body| body.contains("peach_refund_456")));
    }

    #[test]
    fn blank_refund_id_fails_instead_of_falling_back_to_merchant_reference() {
        let mut response = refund_response("pending");
        response.refund_id = " \t ".to_string();
        assert!(transform_refund_response(response).is_err());
    }

    #[test]
    fn refund_reason_and_amount_validation_fail_before_http() {
        let mut overlong_reason = refund_router(6000);
        overlong_reason.request.reason = Some("r".repeat(256));
        assert!(build_refund_request(&overlong_reason).is_err());

        let mut maximum_reason = refund_router(6000);
        maximum_reason.request.reason = Some("r".repeat(255));
        assert!(build_refund_request(&maximum_reason).is_ok());

        assert!(build_refund_request(&refund_router(99)).is_err());
        assert!(build_refund_request(&refund_router(6001)).is_err());
    }

    #[test]
    fn every_refund_status_maps_explicitly_and_deserialization_unknown_is_unknown() {
        let cases = [
            (
                PeachpaymentsV2RefundStatus::Succeeded,
                RefundStatus::Success,
            ),
            (PeachpaymentsV2RefundStatus::Failed, RefundStatus::Failure),
            (PeachpaymentsV2RefundStatus::Pending, RefundStatus::Pending),
            (
                PeachpaymentsV2RefundStatus::Review,
                RefundStatus::ManualReview,
            ),
            (PeachpaymentsV2RefundStatus::Unknown, RefundStatus::Unknown),
        ];
        for (peach_status, expected) in cases {
            assert_eq!(RefundStatus::from(peach_status), expected);
        }
        assert_eq!(
            serde_json::from_value::<PeachpaymentsV2RefundStatus>(json!("future_status"))
                .expect("future refund statuses must deserialize"),
            PeachpaymentsV2RefundStatus::Unknown
        );
    }

    #[test]
    fn rsync_builds_exact_bodyless_authenticated_get_without_query() {
        let request = build_rsync_request(&rsync_router("peach_refund_456"))
            .expect("RSync request must build")
            .expect("RSync must make an HTTP request");

        assert_eq!(request.method, common_utils::request::Method::Get);
        assert_eq!(
            request.url,
            "https://app.sandbox-next.peachpayments.com/api/refunds/peach_refund_456"
        );
        assert!(!request.url.contains('?'));
        assert!(request.body.is_none());
        let mut header_names = request
            .headers
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>();
        header_names.sort_unstable();
        // The macro runtime appends its transport-level `via` marker; Peach's
        // connector-supplied headers remain exactly Accept and api-key.
        assert_eq!(header_names, vec![headers::ACCEPT, headers::API_KEY, "via"]);
    }

    #[test]
    fn rsync_missing_or_blank_refund_id_fails_before_request_construction() {
        // RefundSyncData stores a String: an absent proto ID arrives as its empty
        // default. Whitespace and empty values must not fall back to either the
        // merchant reference or processor ID planted in stale metadata.
        for connector_refund_id in ["", " \t ", "\n"] {
            assert!(build_rsync_request(&rsync_router(connector_refund_id)).is_err());
        }
    }

    #[test]
    fn succeeded_rsync_uses_current_response_ids_integrity_and_complete_metadata() {
        let mut response = refund_response("succeeded");
        response.amount = MinorUnit::new(7200);
        response.error_code = Some("preserved_diagnostic_code".to_string());
        let result = transform_rsync_response(response, "peach_refund_456")
            .expect("succeeded RSync response must transform");

        assert_eq!(result.resource_common_data.status, RefundStatus::Success);
        let integrity = result
            .request
            .integrity_object
            .as_ref()
            .expect("RSync response integrity");
        assert_eq!(integrity.connector_refund_id, "peach_refund_456");
        assert_eq!(integrity.connector_transaction_id, "peach_payment_123");

        let metadata = result
            .request
            .refund_connector_metadata
            .as_ref()
            .expect("RSync response metadata")
            .clone()
            .expose();
        for field in [
            "refund_id",
            "payment_id",
            "amount",
            "currency",
            "status",
            "connector",
            "reason",
            "metadata",
            "error_message",
            "error_code",
            "unified_code",
            "unified_message",
            "created_at",
            "updated_at",
            "profile_id",
            "merchant_connector_id",
            "split_refunds",
            "issuer_error_code",
            "issuer_error_message",
            "raw_connector_response",
        ] {
            assert!(
                metadata.get(field).is_some(),
                "{field} must be retained in RSync metadata"
            );
        }
        assert_eq!(metadata["refund_id"], "peach_refund_456");
        assert_eq!(metadata["payment_id"], "peach_payment_123");
        assert_eq!(metadata["amount"], 7200);
        assert_eq!(metadata["currency"], "ZAR");
        assert_eq!(metadata["metadata"]["merchant_key"], "merchant_value");
        assert_eq!(metadata["split_refunds"]["charges"], json!([]));
        assert_eq!(
            metadata["raw_connector_response"],
            "{\"processor_refund_id\":\"processor_refund_789\"}"
        );

        let response = result.response.expect("succeeded RSync response envelope");
        assert_eq!(response.connector_refund_id, "peach_refund_456");
        assert_eq!(response.refund_status, RefundStatus::Success);
        assert_eq!(response.status_code, 200);
        assert!(response.acquirer_reference_number.is_none());
    }

    #[test]
    fn pending_rsync_preserves_current_amount_ids_and_raw_response() {
        let mut response = refund_response("pending");
        response.amount = MinorUnit::new(2500);
        let result = transform_rsync_response(response, "peach_refund_456")
            .expect("pending RSync response must transform");

        assert_eq!(result.resource_common_data.status, RefundStatus::Pending);
        let integrity = result
            .request
            .integrity_object
            .as_ref()
            .expect("pending RSync integrity");
        assert_eq!(integrity.connector_refund_id, "peach_refund_456");
        assert_eq!(integrity.connector_transaction_id, "peach_payment_123");
        let metadata = result
            .request
            .refund_connector_metadata
            .as_ref()
            .expect("pending RSync metadata")
            .clone()
            .expose();
        assert_eq!(metadata["amount"], 2500);
        assert_eq!(
            metadata["raw_connector_response"],
            "{\"processor_refund_id\":\"processor_refund_789\"}"
        );
        let response = result.response.expect("pending RSync response envelope");
        assert_eq!(response.connector_refund_id, "peach_refund_456");
        assert_eq!(response.refund_status, RefundStatus::Pending);
    }

    #[test]
    fn http_200_failed_rsync_is_terminal_refund_failure_with_error_details() {
        let mut response = refund_response("failed");
        response.error_code = Some("REFUND_SYNC_DECLINED".to_string());
        response.error_message = Some("refund failed during synchronization".to_string());
        let result = transform_rsync_response(response, "peach_refund_456")
            .expect("in-band failed RSync response must remain controlled");

        assert_eq!(result.resource_common_data.status, RefundStatus::Failure);
        let metadata = result
            .request
            .refund_connector_metadata
            .as_ref()
            .expect("failed RSync metadata")
            .clone()
            .expose();
        assert_eq!(metadata["refund_id"], "peach_refund_456");
        assert_eq!(metadata["status"], "failed");
        assert_eq!(
            metadata["raw_connector_response"],
            "{\"processor_refund_id\":\"processor_refund_789\"}"
        );
        let failure = result.response.expect_err("failed RSync must be an error");
        assert_eq!(failure.status_code, 200);
        assert_eq!(failure.code, "REFUND_SYNC_DECLINED");
        assert_eq!(failure.message, "refund failed during synchronization");
        assert_eq!(
            failure.attempt_status,
            Some(FlowStatus::Refund(RefundStatus::Failure))
        );
        assert_eq!(
            failure.connector_transaction_id.as_deref(),
            Some("peach_payment_123")
        );
    }
}
