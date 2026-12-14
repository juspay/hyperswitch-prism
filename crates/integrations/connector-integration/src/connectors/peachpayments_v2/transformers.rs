use std::{fmt::Debug, ops::Deref};

use common_enums::{
    AttemptStatus, AuthenticationType, CaptureMethod, Currency,
    PaymentMethod as PaymentMethodCategory, RefundStatus,
};
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    ext_traits::ByteSliceExt,
    types::{MinorUnit, Money},
};
use domain_types::{
    connector_flow::{Authorize, PSync, RSync, Refund},
    connector_types::{
        EventType, PaymentFlowData, PaymentWebhookReference, PaymentsAuthorizeData,
        PaymentsResponseData, PaymentsSyncData, RawConnectorStatus, RefundFlowData, RefundSyncData,
        RefundWebhookDetailsResponse, RefundWebhookReference, RefundsData, RefundsResponseData,
        ResponseId, WebhookDetailsResponse, WebhookResourceReference,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext, WebhookError},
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
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Expected ConnectorSpecificConfig::PeachpaymentsV2 with the required \
                             merchant, profile, and authentication fields; received another \
                             connector variant"
                                .to_string(),
                        ),
                        ..Default::default()
                    }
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merchant_order_reference_id: Option<String>,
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
            // The existing UCS merchant_transaction_id is the sole source for this
            // Authorize field; preserve it as provided rather than substituting IDs.
            merchant_order_reference_id: Some(
                router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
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
        context: IntegrationErrorContext {
            additional_context: Some(
                "Refund support depends on the original payment rail and whether the refund is \
                 full or partial; bank transfers are unsupported and Masterpass / Scan to Pay \
                 allows full refunds only"
                    .to_string(),
            ),
            ..Default::default()
        },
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
    pub merchant_order_reference_id: Option<String>,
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
    pub merchant_order_reference_id: Option<String>,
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
            merchant_order_reference_id: response.merchant_order_reference_id.clone(),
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

// =============================================================================
// INCOMING WEBHOOKS
// =============================================================================

const PEACHPAYMENTS_V2_PAYMENT_CONTENT_TYPE: &str = "payment_details";
const PEACHPAYMENTS_V2_REFUND_CONTENT_TYPE: &str = "refund_details";

/// The OpenAPI `OutgoingWebhook` envelope. `content.object` remains untyped so
/// an unknown or out-of-scope event can be classified without decoding its payload
/// as a payment or refund. Serde ignores additional envelope/content properties.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PeachpaymentsV2WebhookBody {
    pub merchant_id: String,
    pub event_id: String,
    pub event_type: String,
    #[serde(default)]
    pub timestamp: Option<String>,
    /// Documented processing-account metadata; retained for resource inspection only,
    /// never for connector credential or profile selection.
    #[serde(default)]
    pub processor_merchant_id: Option<String>,
    pub content: PeachpaymentsV2WebhookContent,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PeachpaymentsV2WebhookContent {
    #[serde(rename = "type")]
    pub content_type: String,
    pub object: serde_json::Value,
}

/// Reference-only DTOs deliberately avoid requiring unrelated full-response fields
/// during the stateless ParseEvent phase.
#[derive(Debug, Deserialize)]
struct PeachpaymentsV2PaymentWebhookReference {
    payment_id: String,
    /// Optional caller reference echoed by Peach on the nested PaymentsResponse.
    #[serde(default)]
    merchant_order_reference_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PeachpaymentsV2RefundWebhookReference {
    refund_id: String,
    payment_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PeachpaymentsV2WebhookResourceClass {
    Payment,
    Refund,
}

/// Decode only the tolerant envelope, preserving raw resource data for the
/// selected reference or response parser.
pub fn get_webhook_object_from_body(
    body: &[u8],
) -> Result<PeachpaymentsV2WebhookBody, error_stack::Report<WebhookError>> {
    body.parse_struct("PeachpaymentsV2WebhookBody")
        .change_context(WebhookError::WebhookBodyDecodingFailed)
        .attach_printable("Failed to decode the PeachpaymentsV2 OutgoingWebhook envelope")
}

/// Map only the OpenAPI event names in connector scope. The event classifies the
/// notification; it never supplies or overrides the nested object's status.
pub fn map_webhook_event_type(event_type: &str) -> EventType {
    match event_type {
        "payment_succeeded" => EventType::PaymentIntentSuccess,
        "payment_failed" => EventType::PaymentIntentFailure,
        "payment_processing" => EventType::PaymentIntentProcessing,
        "payment_cancelled" | "payment_cancelled_post_capture" => {
            EventType::PaymentIntentCancelled
        }
        "payment_authorized" => EventType::PaymentIntentAuthorizationSuccess,
        "payment_partially_authorized" => EventType::PaymentIntentPartiallyFunded,
        "payment_captured" => EventType::PaymentIntentCaptureSuccess,
        "payment_expired" => EventType::PaymentIntentExpired,
        "action_required" => EventType::PaymentActionRequired,
        "refund_succeeded" => EventType::RefundSuccess,
        "refund_failed" => EventType::RefundFailure,
        _ => EventType::IncomingWebhookEventUnspecified,
    }
}

/// Classify only supported resource envelopes; a known event name on another
/// content class remains out of scope.
pub fn map_webhook_envelope_event_type(body: &PeachpaymentsV2WebhookBody) -> EventType {
    if body.content.content_type != PEACHPAYMENTS_V2_PAYMENT_CONTENT_TYPE
        && body.content.content_type != PEACHPAYMENTS_V2_REFUND_CONTENT_TYPE
    {
        return EventType::IncomingWebhookEventUnspecified;
    }
    map_webhook_event_type(&body.event_type)
}

fn webhook_resource_class(event_type: &str) -> Option<PeachpaymentsV2WebhookResourceClass> {
    match map_webhook_event_type(event_type) {
        EventType::PaymentIntentSuccess
        | EventType::PaymentIntentFailure
        | EventType::PaymentIntentProcessing
        | EventType::PaymentIntentCancelled
        | EventType::PaymentIntentAuthorizationSuccess
        | EventType::PaymentIntentPartiallyFunded
        | EventType::PaymentIntentCaptureSuccess
        | EventType::PaymentIntentExpired
        | EventType::PaymentActionRequired => Some(PeachpaymentsV2WebhookResourceClass::Payment),
        EventType::RefundSuccess | EventType::RefundFailure => {
            Some(PeachpaymentsV2WebhookResourceClass::Refund)
        }
        _ => None,
    }
}

fn required_webhook_id(
    field_name: &'static str,
    value: &str,
) -> Result<String, error_stack::Report<WebhookError>> {
    if value.trim().is_empty() {
        Err(error_stack::report!(WebhookError::WebhookReferenceIdNotFound).attach_printable(
            format!("PeachpaymentsV2 webhook contains a blank required {field_name}"),
        ))
    } else {
        Ok(value.to_string())
    }
}

/// Extract only the provider resource IDs needed by stateless ParseEvent routing.
/// Unknown and out-of-scope events return no reference without inspecting their object.
pub fn get_webhook_reference(
    body: &PeachpaymentsV2WebhookBody,
) -> Result<Option<WebhookResourceReference>, error_stack::Report<WebhookError>> {
    if map_webhook_envelope_event_type(body) == EventType::IncomingWebhookEventUnspecified {
        return Ok(None);
    }
    match webhook_resource_class(&body.event_type) {
        None => Ok(None),
        Some(PeachpaymentsV2WebhookResourceClass::Payment) => {
            if body.content.content_type != PEACHPAYMENTS_V2_PAYMENT_CONTENT_TYPE {
                return Err(error_stack::report!(WebhookError::WebhookReferenceIdNotFound)
                    .attach_printable(
                        "PeachpaymentsV2 payment event must carry content.type payment_details",
                    ));
            }
            let payment: PeachpaymentsV2PaymentWebhookReference =
                serde_json::from_value(body.content.object.clone())
                    .change_context(WebhookError::WebhookReferenceIdNotFound)
                    .attach_printable(
                        "Failed to extract payment_id and optional merchant_order_reference_id from the PeachpaymentsV2 payment webhook object",
                    )?;
            Ok(Some(WebhookResourceReference::Payment(
                PaymentWebhookReference {
                    connector_transaction_id: Some(required_webhook_id(
                        "content.object.payment_id",
                        &payment.payment_id,
                    )?),
                    // Missing/null stays None; a returned string remains verbatim.
                    merchant_transaction_id: payment.merchant_order_reference_id,
                    connector_preprocessing_id: None,
                },
            )))
        }
        Some(PeachpaymentsV2WebhookResourceClass::Refund) => {
            if body.content.content_type != PEACHPAYMENTS_V2_REFUND_CONTENT_TYPE {
                return Err(error_stack::report!(WebhookError::WebhookReferenceIdNotFound)
                    .attach_printable(
                        "PeachpaymentsV2 refund event must carry content.type refund_details",
                    ));
            }
            let refund: PeachpaymentsV2RefundWebhookReference =
                serde_json::from_value(body.content.object.clone())
                    .change_context(WebhookError::WebhookReferenceIdNotFound)
                    .attach_printable(
                        "Failed to extract refund_id and payment_id from the PeachpaymentsV2 refund webhook object",
                    )?;
            Ok(Some(WebhookResourceReference::Refund(
                RefundWebhookReference {
                    connector_refund_id: Some(required_webhook_id(
                        "content.object.refund_id",
                        &refund.refund_id,
                    )?),
                    merchant_refund_id: None,
                    connector_transaction_id: Some(required_webhook_id(
                        "content.object.payment_id",
                        &refund.payment_id,
                    )?),
                    merchant_transaction_id: None,
                },
            )))
        }
    }
}

fn parse_webhook_payment_response(
    body: &PeachpaymentsV2WebhookBody,
) -> Result<PeachpaymentsV2PaymentsResponse, error_stack::Report<WebhookError>> {
    if webhook_resource_class(&body.event_type) != Some(PeachpaymentsV2WebhookResourceClass::Payment)
    {
        return Err(error_stack::report!(WebhookError::WebhookEventTypeNotFound)
            .attach_printable("PeachpaymentsV2 event is not an in-scope payment event"));
    }
    if body.content.content_type != PEACHPAYMENTS_V2_PAYMENT_CONTENT_TYPE {
        return Err(error_stack::report!(WebhookError::WebhookResourceObjectNotFound)
            .attach_printable(
                "PeachpaymentsV2 payment event must carry content.type payment_details",
            ));
    }
    serde_json::from_value(body.content.object.clone())
        .change_context(WebhookError::WebhookBodyDecodingFailed)
        .attach_printable("Failed to decode the PeachpaymentsV2 PaymentsResponse webhook object")
}

fn parse_webhook_refund_response(
    body: &PeachpaymentsV2WebhookBody,
) -> Result<PeachpaymentsV2RefundResponse, error_stack::Report<WebhookError>> {
    if webhook_resource_class(&body.event_type) != Some(PeachpaymentsV2WebhookResourceClass::Refund)
    {
        return Err(error_stack::report!(WebhookError::WebhookEventTypeNotFound)
            .attach_printable("PeachpaymentsV2 event is not an in-scope refund event"));
    }
    if body.content.content_type != PEACHPAYMENTS_V2_REFUND_CONTENT_TYPE {
        return Err(error_stack::report!(WebhookError::WebhookResourceObjectNotFound)
            .attach_printable(
                "PeachpaymentsV2 refund event must carry content.type refund_details",
            ));
    }
    serde_json::from_value(body.content.object.clone())
        .change_context(WebhookError::WebhookBodyDecodingFailed)
        .attach_printable("Failed to decode the PeachpaymentsV2 RefundResponse webhook object")
}

fn payment_webhook_error_details(
    response: &PeachpaymentsV2PaymentsResponse,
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

/// Preserve the original wire status rather than reserializing a typed enum,
/// whose forward-compatible unknown variant would erase the source token.
fn raw_webhook_status_code(
    body: &PeachpaymentsV2WebhookBody,
) -> Result<String, error_stack::Report<WebhookError>> {
    body.content.object["status"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| {
            error_stack::report!(WebhookError::WebhookBodyDecodingFailed).attach_printable(
                "PeachpaymentsV2 webhook content.object.status must be a JSON string",
            )
        })
}

/// Build a payment HandleEvent response exclusively from the matching full
/// `PaymentsResponse` object. Event names never force a payment outcome.
pub fn build_webhook_payment_response(
    body: &PeachpaymentsV2WebhookBody,
    raw_body: &[u8],
) -> Result<WebhookDetailsResponse, error_stack::Report<WebhookError>> {
    let payment = parse_webhook_payment_response(body)?;
    let payment_id = required_webhook_id("content.object.payment_id", &payment.payment_id)?;
    let status: AttemptStatus = payment.status.into();
    let raw_status = raw_webhook_status_code(body)?;
    let amount = Money::from_minor_unit(payment.amount, payment.currency);
    let captured_money = payment
        .amount_received
        .map(|amount| Money::from_minor_unit(amount, payment.currency));
    let (error_code, error_message) = payment_webhook_error_details(&payment);

    Ok(WebhookDetailsResponse {
        raw_connector_status: Some(RawConnectorStatus {
            code: Some(raw_status),
            message: error_message.clone(),
            reason: None,
        }),
        amount: Some(amount),
        resource_id: Some(ResponseId::ConnectorTransactionId(payment_id)),
        status,
        connector_response_reference_id: None,
        connector_request_reference_id: None,
        mandate_reference: None,
        error_code,
        error_message: error_message.clone(),
        error_reason: error_message,
        // Diagnostics use lossy text only after verification consumed the exact raw bytes.
        raw_connector_response: Some(String::from_utf8_lossy(raw_body).into_owned()),
        status_code: 200,
        response_headers: None,
        captured_money,
        network_txn_id: payment.connector_transaction_id,
        payment_method_update: None,
        sender_payment_instrument_id: None,
        connector_returned_payment_method_details: None,
    })
}

/// Build a refund HandleEvent response exclusively from the matching full
/// `RefundResponse` object. Parent payment correlation is exposed by
/// `get_webhook_reference`; it is not repurposed as a merchant reference here.
pub fn build_webhook_refund_response(
    body: &PeachpaymentsV2WebhookBody,
    raw_body: &[u8],
) -> Result<RefundWebhookDetailsResponse, error_stack::Report<WebhookError>> {
    let refund = parse_webhook_refund_response(body)?;
    let refund_id = required_webhook_id("content.object.refund_id", &refund.refund_id)?;
    required_webhook_id("content.object.payment_id", &refund.payment_id)?;
    let status: RefundStatus = refund.status.into();
    let raw_status = raw_webhook_status_code(body)?;
    let (error_code, error_message) = refund_error_details(&refund);

    Ok(RefundWebhookDetailsResponse {
        raw_connector_status: Some(RawConnectorStatus {
            code: Some(raw_status),
            message: error_message.clone(),
            reason: None,
        }),
        connector_refund_id: Some(refund_id),
        merchant_transaction_id: None,
        status,
        connector_response_reference_id: None,
        error_code,
        error_message,
        raw_connector_response: Some(String::from_utf8_lossy(raw_body).into_owned()),
        status_code: 200,
        response_headers: None,
    })
}

/// Structurally valid synthetic probe payload for the V2 payment webhook path.
/// Authentication travels in headers; this body intentionally has no signature field.
pub const PEACHPAYMENTS_V2_SAMPLE_PAYMENT_WEBHOOK: &[u8] = br#"{
  "merchant_id": "probe_merchant",
  "event_id": "evt_peachpayments_v2_probe_001",
  "event_type": "payment_succeeded",
  "timestamp": "2026-01-01T00:00:00Z",
  "processor_merchant_id": "processor_probe_merchant",
  "content": {
    "type": "payment_details",
    "object": {
      "payment_id": "pay_peachpayments_v2_probe_001",
      "merchant_order_reference_id": "probe_txn_001",
      "merchant_id": "probe_merchant",
      "status": "succeeded",
      "amount": 6000,
      "net_amount": 6000,
      "amount_capturable": 0,
      "amount_received": 6000,
      "processor_merchant_id": "processor_probe_merchant",
      "currency": "ZAR",
      "payment_method": "card",
      "attempt_count": 1
    }
  }
}"#;
