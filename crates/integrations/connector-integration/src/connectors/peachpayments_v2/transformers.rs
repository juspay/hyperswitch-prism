use std::{fmt::Debug, ops::Deref};

use common_enums::{
    AttemptStatus, AuthenticationType, CaptureMethod, Currency,
    PaymentMethod as PaymentMethodCategory, RefundStatus,
};
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    ext_traits::ByteSliceExt,
    money::{AmountConvertor, MinorUnitForConnector},
    pii::IpAddress,
    types::MinorUnit,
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

mod common;
mod psync;
mod refund;
mod rsync;
mod webhooks;

pub use self::{common::*, refund::*, webhooks::*};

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
    pub ip_address: Option<Secret<String, IpAddress>>,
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
                .map(|ip_address| Secret::new(ip_address.to_string())),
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

/// Non-card Authorize methods always use `three_ds`. Prefer the primary
/// three-DS profile, but fall back to a present, nonblank no-three-DS profile.
/// Never inherit Peach's default profile when neither credential is usable.
pub(crate) fn non_card_profile_id(
    auth: &PeachpaymentsV2AuthType,
) -> Result<String, error_stack::Report<IntegrationError>> {
    let primary = &auth.threeds_profile_id;
    if !primary.peek().trim().is_empty() {
        return required_profile_id(primary, "threeds_profile_id");
    }

    let fallback = auth
        .no_threeds_profile_id
        .as_ref()
        .filter(|profile_id| !profile_id.peek().trim().is_empty())
        .ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "threeds_profile_id or no_threeds_profile_id",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Configure a nonblank threeds_profile_id, or no_threeds_profile_id as a fallback, for a non-card Authorize request"
                            .to_string(),
                    ),
                    additional_context: Some(
                        "PeachpaymentsV2 non-card methods require one explicitly configured profile; neither was usable"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })
        })?;
    required_profile_id(fallback, "no_threeds_profile_id")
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
                IntegrationErrorContext {
                    suggested_action: Some(
                        "Use automatic capture for a PeachpaymentsV2 Authorize request".to_string(),
                    ),
                    additional_context: Some(
                        "PeachpaymentsV2 sends confirm=true and has no Capture flow for a separately authorized payment"
                            .to_string(),
                    ),
                    ..Default::default()
                },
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
                            IntegrationErrorContext {
                                suggested_action: Some(
                                    "Use the peach_eft bank-transfer variant".to_string(),
                                ),
                                additional_context: Some(
                                    "PeachpaymentsV2 Authorize supports only PeachEFT among bank-transfer variants"
                                        .to_string(),
                                ),
                                ..Default::default()
                            },
                        )));
                    }
                }
            }
            _ => {
                return Err(error_stack::report!(IntegrationError::NotImplemented(
                    crate::utils::get_unimplemented_payment_method_error_message(
                        "peachpayments_v2",
                    ),
                    IntegrationErrorContext {
                        suggested_action: Some(
                            "Use raw Card, a supported Pay Later rail, PeachEFT, or Masterpass / Scan to Pay"
                                .to_string(),
                        ),
                        additional_context: Some(
                            "The supplied payment-method variant has no PeachpaymentsV2 Authorize mapping"
                                .to_string(),
                        ),
                        ..Default::default()
                    },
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
        let browser_info = match router_data.resource_common_data.auth_type {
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
                Some(PeachpaymentsV2BrowserInformation::from(browser_info))
            }
            AuthenticationType::NoThreeDs => request
                .browser_info
                .as_ref()
                .map(PeachpaymentsV2BrowserInformation::from),
        };

        // Keep Card profile selection exclusive to its UCS auth mode. Other Authorize
        // methods prefer three_ds, with the no-three-DS profile only as a fallback.
        let (profile_id, authentication_type) = match (
            matches!(&request.payment_method_data, PaymentMethodData::Card(_)),
            router_data.resource_common_data.auth_type,
        ) {
            (true, AuthenticationType::ThreeDs) => (
                required_profile_id(&auth.threeds_profile_id, "threeds_profile_id")?,
                PeachpaymentsV2AuthenticationType::ThreeDs,
            ),
            (true, AuthenticationType::NoThreeDs) => {
                let profile_id = auth
                    .no_threeds_profile_id
                    .as_ref()
                    .ok_or_else(|| missing_profile_id("no_threeds_profile_id"))?;
                (
                    required_profile_id(profile_id, "no_threeds_profile_id")?,
                    PeachpaymentsV2AuthenticationType::NoThreeDs,
                )
            }
            (false, _) => (
                non_card_profile_id(&auth)?,
                PeachpaymentsV2AuthenticationType::ThreeDs,
            ),
        };
        Ok(Self {
            amount,
            currency: request.money.currency(),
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
        let response_snapshot = PeachpaymentsV2PaymentResponseSnapshot::from(&response);
        let payment_id =
            required_payment_response_id(&response_snapshot.payment_id, http_code)?;
        let status = AttemptStatus::from(response.status);
        let framework_integrity = Some(AuthoriseIntegrityObject {
            amount: response_snapshot.amount,
            currency: response_snapshot.currency,
        });
        let mut connector_metadata = serde_json::to_value(&response_snapshot).change_context(
            crate::utils::response_handling_fail(
                http_code,
                "peachpayments_v2: failed to serialize payment response metadata",
            ),
        )?;
        if let Some(metadata_obj) = connector_metadata.as_object_mut() {
            metadata_obj.insert(
                "merchant_transaction_id".to_string(),
                serde_json::Value::String(
                    router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                ),
            );
        }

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
        // Keep the merchant reference distinct from Peach's payment_id.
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
