use std::fmt::Debug;
use std::marker::{Send, Sync};

use common_enums::{AttemptStatus, RefundStatus};
use common_utils::{
    date_time::{format_date, now, now_unix_millis, DateFormat},
    errors::CustomResult,
    types::MinorUnit,
};
use domain_types::payment_method_data::RawCardNumber;
use domain_types::{
    connector_flow::*,
    connector_types::*,
    errors::{
        ConnectorError, IntegrationError, IntegrationErrorContext,
        ResponseTransformationErrorContext,
    },
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes},
    router_data::ConnectorSpecificConfig,
    router_data_v2::RouterDataV2,
};
use error_stack::{Report, ResultExt};
use hyperswitch_masking::{ExposeOptionInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use crate::types::ResponseRouterData;
use crate::utils;

use super::PayboxRouterData;
use domain_types::router_data::ErrorResponse;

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

// ============================================================================
// RESPONSE TYPE ALIASES
// ============================================================================
pub type PayboxAuthorizeResponse = PayboxPaymentResponse;
pub type PayboxCaptureResponse = PayboxPaymentResponse;
const AUTH_REQUEST: &str = "00001";
const CAPTURE_REQUEST: &str = "00002";
const AUTH_AND_CAPTURE_REQUEST: &str = "00003";
const PAY_ORIGIN_RECURRING: &str = "027";
const SUBSCRIBER_AUTH_REQUEST: &str = "00051";
const SUBSCRIBER_AUTH_AND_CAPTURE_REQUEST: &str = "00053";
const REGISTER_SUBSCRIBER_REQUEST: &str = "00056";

// ============================================================================
// HELPER FUNCTIONS
// ============================================================================

fn get_transaction_type(
    capture_method: Option<common_enums::CaptureMethod>,
) -> Result<&'static str, Report<IntegrationError>> {
    match capture_method {
        Some(common_enums::CaptureMethod::Automatic) => Ok(AUTH_AND_CAPTURE_REQUEST),
        Some(common_enums::CaptureMethod::Manual) | None => Ok(AUTH_REQUEST),
        _ => Err(IntegrationError::CaptureMethodNotSupported {
            context: Default::default(),
        })?,
    }
}

// ============================================================================
// AUTHORIZE FLOW
// ============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub struct PayboxPaymentRequest<T: PaymentMethodDataTypes> {
    pub version: String,
    #[serde(rename = "TYPE")]
    pub transaction_type: String,
    pub site: Secret<String>,
    #[serde(rename = "RANG")]
    pub rank: Secret<String>,
    #[serde(rename = "CLE")]
    pub key: Secret<String>,
    #[serde(rename = "NUMQUESTION")]
    pub paybox_request_number: String,
    #[serde(rename = "MONTANT")]
    pub amount: MinorUnit,
    #[serde(rename = "DEVISE")]
    pub currency: String,
    pub reference: String,
    #[serde(rename = "DATEQ")]
    pub date: String,
    #[serde(rename = "PORTEUR")]
    pub card_number: RawCardNumber<T>,
    #[serde(rename = "DATEVAL")]
    pub expiration_date: Secret<String>,
    pub cvv: Secret<String>,
    #[serde(rename = "ACTIVITE")]
    pub activity: String,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PayboxRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PayboxPaymentRequest<T>
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: PayboxRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;
        let connector = item.connector;

        let auth = PayboxAuthType::try_from(&router_data.connector_config).change_context(
            IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            },
        )?;

        let amount = connector
            .amount_converter
            .convert(&router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;

        let card_data = match &router_data.request.payment_method_data {
            PaymentMethodData::Card(req_card) => req_card,
            _ => {
                return Err(IntegrationError::NotSupported {
                    message: "Only card payments are supported".to_string(),
                    connector: "Paybox",
                    context: Default::default(),
                }
                .into())
            }
        };

        let expiration_date = Secret::new(
            card_data
                .get_card_expiry_month_year_2_digit_with_delimiter("".to_owned())?
                .peek()
                .to_string(),
        );
        let transaction_type = get_transaction_type(router_data.request.capture_method)?;

        Ok(Self {
            version: VERSION_PAYBOX.to_string(),
            transaction_type: transaction_type.to_string(),
            site: auth.site,
            rank: auth.rank,
            key: auth.key,
            paybox_request_number: generate_request_id()?,
            amount,
            currency: router_data.request.currency.iso_4217().to_string(),
            reference: router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            date: generate_date_time()?,
            card_number: card_data.card_number.clone(),
            expiration_date,
            cvv: card_data.card_cvc.clone(),
            activity: PAY_ORIGIN_INTERNET.to_string(),
        })
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<PayboxAuthorizeResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PayboxAuthorizeResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let is_auto_capture = matches!(
            item.router_data.request.capture_method,
            Some(common_enums::CaptureMethod::Automatic)
        );

        if item.response.response_code == SUCCESS_CODE {
            let status = if is_auto_capture {
                AttemptStatus::Charged
            } else {
                AttemptStatus::Authorized
            };

            // Create connector_metadata with NUMTRANS
            let connector_metadata = serde_json::json!(PayboxMeta {
                connector_request_id: item.response.transaction_number.clone()
            });

            Ok(Self {
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(
                        item.response.paybox_order_id.clone(),
                    ),
                    redirection_data: None,
                    mandate_reference: None,
                    connector_metadata: Some(connector_metadata),
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: None,
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: None,
                }),
                resource_common_data: PaymentFlowData {
                    status,
                    reference_id: Some(item.response.transaction_number.clone()), // Store NUMTRANS in reference_id
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            })
        } else {
            Ok(Self {
                response: Err(ErrorResponse {
                    code: item.response.response_code.clone(),
                    message: item.response.response_message.clone(),
                    reason: Some(item.response.response_message.clone()),
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: Some(item.response.transaction_number.clone()),
                    network_advice_code: None,
                    network_decline_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..item.router_data
            })
        }
    }
}

// ============================================================================
// CAPTURE FLOW
// ============================================================================

#[derive(Debug, Serialize)]
pub struct PayboxCaptureRequest {
    #[serde(rename = "VERSION")]
    pub version: String,
    #[serde(rename = "TYPE")]
    pub transaction_type: String,
    #[serde(rename = "SITE")]
    pub site: Secret<String>,
    #[serde(rename = "RANG")]
    pub rank: Secret<String>,
    #[serde(rename = "CLE")]
    pub key: Secret<String>,
    #[serde(rename = "NUMQUESTION")]
    pub paybox_request_number: String,
    #[serde(rename = "MONTANT")]
    pub amount: MinorUnit,
    #[serde(rename = "DEVISE")]
    pub currency: String,
    #[serde(rename = "REFERENCE")]
    pub reference: String,
    #[serde(rename = "DATEQ")]
    pub date: String,
    #[serde(rename = "NUMTRANS")]
    pub transaction_number: String,
    #[serde(rename = "NUMAPPEL")]
    pub paybox_order_id: String,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PayboxRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for PayboxCaptureRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: PayboxRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;
        let connector = item.connector;
        let auth = PayboxAuthType::try_from(&router_data.connector_config).change_context(
            IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            },
        )?;

        let numappel = match &router_data.request.connector_transaction_id {
            ResponseId::ConnectorTransactionId(id) => id.clone(),
            _ => {
                return Err(IntegrationError::MissingConnectorTransactionID {
                    context: Default::default(),
                }
                .into())
            }
        };

        // Try reading from multiple sources in order of preference
        let numtrans = router_data
            .request
            .connector_feature_data
            .as_ref()
            .and_then(|meta| serde_json::from_value::<PayboxMeta>(meta.peek().clone()).ok())
            .map(|meta| meta.connector_request_id)
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "connector_request_id (NUMTRANS)",
                context: Default::default(),
            })?;

        let amount = connector
            .amount_converter
            .convert(&router_data.request.capture_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;

        let capture_request = Self {
            version: VERSION_PAYBOX.to_string(),
            transaction_type: CAPTURE_REQUEST.to_string(),
            site: auth.site,
            rank: auth.rank,
            key: auth.key,
            paybox_request_number: generate_request_id()?,
            amount,
            currency: router_data.request.currency.iso_4217().to_string(),
            reference: router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            date: generate_date_time()?,
            transaction_number: numtrans,
            paybox_order_id: numappel,
        };

        Ok(capture_request)
    }
}

impl TryFrom<ResponseRouterData<PayboxCaptureResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PayboxCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        if item.response.response_code == SUCCESS_CODE {
            Ok(Self {
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(
                        item.response.paybox_order_id.clone(),
                    ),
                    redirection_data: None,
                    mandate_reference: None,
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: None,
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: None,
                }),
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::Charged,
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            })
        } else {
            Ok(Self {
                response: Err(ErrorResponse {
                    code: item.response.response_code.clone(),
                    message: item.response.response_message.clone(),
                    reason: Some(item.response.response_message.clone()),
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: Some(item.response.transaction_number.clone()),
                    network_advice_code: None,
                    network_decline_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..item.router_data
            })
        }
    }
}

// ============================================================================
// SETUP MANDATE FLOW (Subscriber Registration - TYPE 00056)
// ============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub struct PayboxSetupMandateRequest<T: PaymentMethodDataTypes> {
    pub version: String,
    #[serde(rename = "TYPE")]
    pub transaction_type: String,
    pub site: Secret<String>,
    #[serde(rename = "RANG")]
    pub rank: Secret<String>,
    #[serde(rename = "CLE")]
    pub key: Secret<String>,
    #[serde(rename = "NUMQUESTION")]
    pub paybox_request_number: String,
    #[serde(rename = "MONTANT")]
    pub amount: MinorUnit,
    #[serde(rename = "DEVISE")]
    pub currency: String,
    pub reference: String,
    #[serde(rename = "DATEQ")]
    pub date: String,
    #[serde(rename = "PORTEUR")]
    pub card_number: RawCardNumber<T>,
    #[serde(rename = "DATEVAL")]
    pub expiration_date: Secret<String>,
    pub cvv: Secret<String>,
    #[serde(rename = "REFABONNE")]
    pub subscriber_ref: String,
    #[serde(rename = "ACTIVITE")]
    pub activity: String,
}

pub type PayboxSetupMandateResponse = PayboxPaymentResponse;

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PayboxRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PayboxSetupMandateRequest<T>
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: PayboxRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;
        let connector = item.connector;

        let auth = PayboxAuthType::try_from(&router_data.connector_config).change_context(
            IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            },
        )?;

        let card_data = match &router_data.request.payment_method_data {
            PaymentMethodData::Card(req_card) => req_card,
            _ => {
                return Err(IntegrationError::NotSupported {
                    message: "Only card payments are supported for SetupMandate".to_string(),
                    connector: "Paybox",
                    context: Default::default(),
                }
                .into())
            }
        };

        let expiration_date = card_data.get_expiry_date_as_mmyy()?;

        // Use minor_amount if available, otherwise default to zero for zero-dollar auth
        let amount = match router_data.request.money.as_ref() {
            Some(money) => connector.amount_converter.convert(money).change_context(
                IntegrationError::AmountConversionFailed {
                    context: Default::default(),
                },
            )?,
            None => connector
                .amount_converter
                .convert(&common_utils::types::Money::zero(
                    router_data.request.currency,
                ))
                .change_context(IntegrationError::AmountConversionFailed {
                    context: Default::default(),
                })?,
        };

        // Generate a unique subscriber reference from the connector_request_reference_id
        let subscriber_ref = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        Ok(Self {
            version: VERSION_PAYBOX.to_string(),
            transaction_type: REGISTER_SUBSCRIBER_REQUEST.to_string(),
            site: auth.site,
            rank: auth.rank,
            key: auth.key,
            paybox_request_number: generate_request_id()?,
            amount,
            currency: router_data.request.currency.iso_4217().to_string(),
            reference: subscriber_ref.clone(),
            date: generate_date_time()?,
            card_number: card_data.card_number.clone(),
            expiration_date,
            cvv: card_data.card_cvc.clone(),
            subscriber_ref,
            activity: PAY_ORIGIN_INTERNET.to_string(),
        })
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<PayboxSetupMandateResponse, Self>>
    for RouterDataV2<
        SetupMandate,
        PaymentFlowData,
        SetupMandateRequestData<T>,
        PaymentsResponseData,
    >
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PayboxSetupMandateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        if item.response.response_code == SUCCESS_CODE {
            // Build connector metadata with NUMTRANS for future operations
            let connector_metadata = serde_json::json!(PayboxMeta {
                connector_request_id: item.response.transaction_number.clone()
            });

            // Pack PORTEUR (stored card token) and card expiry into connector_mandate_id
            // using "::" delimiter so MIT (RepeatPayment) can extract both PORTEUR and DATEVAL.
            // Paybox requires a valid DATEVAL for subscriber auth (TYPE=00051/00053), so if
            // we cannot extract expiry from the card data, surface the error rather than
            // storing a mandate that will fail on first use.
            let carrier_with_expiry = match item.response.carrier_id.as_ref() {
                Some(carrier) => {
                    let expiry = match &item.router_data.request.payment_method_data {
                        PaymentMethodData::Card(card) => {
                            card.get_expiry_date_as_mmyy().map_err(|_| {
                                ConnectorError::ResponseHandlingFailed {
                                    context: ResponseTransformationErrorContext {
                                        http_status_code: Some(item.http_code),
                                        additional_context: Some(
                                            "Failed to extract card expiry for mandate storage"
                                                .to_string(),
                                        ),
                                    },
                                }
                            })?
                        }
                        _ => {
                            return Err(ConnectorError::ResponseHandlingFailed {
                                context: ResponseTransformationErrorContext {
                                    http_status_code: Some(item.http_code),
                                    additional_context: Some(
                                        "SetupMandate requires card payment data to pack expiry into mandate id"
                                            .to_string(),
                                    ),
                                },
                            }
                            .into());
                        }
                    };
                    Some(format!("{}::{}", carrier.peek(), expiry.peek()))
                }
                None => None,
            };
            let mandate_reference = Some(Box::new(MandateReference {
                connector_mandate_id: carrier_with_expiry.map(Into::into),
                payment_method_id: None,
                connector_mandate_request_reference_id: item
                    .response
                    .customer_id
                    .as_ref()
                    .map(|id| id.peek().to_string())
                    .map(Into::into),
                mandate_metadata: None,
            }));

            Ok(Self {
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(
                        item.response.paybox_order_id.clone(),
                    ),
                    redirection_data: None,
                    mandate_reference,
                    connector_metadata: Some(connector_metadata),
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: None,
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: None,
                }),
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::Charged,
                    reference_id: Some(item.response.transaction_number.clone()),
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            })
        } else {
            Ok(Self {
                response: Err(ErrorResponse {
                    code: item.response.response_code.clone(),
                    message: item.response.response_message.clone(),
                    reason: Some(item.response.response_message.clone()),
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: Some(item.response.transaction_number.clone()),
                    network_advice_code: None,
                    network_decline_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..item.router_data
            })
        }
    }
}

// ============================================================================
// REPEAT PAYMENT FLOW (Subscriber Authorization - TYPE 00051/00053)
// ============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub struct PayboxRepeatPaymentRequest {
    pub version: String,
    #[serde(rename = "TYPE")]
    pub transaction_type: String,
    pub site: Secret<String>,
    #[serde(rename = "RANG")]
    pub rank: Secret<String>,
    #[serde(rename = "CLE")]
    pub key: Secret<String>,
    #[serde(rename = "NUMQUESTION")]
    pub paybox_request_number: String,
    #[serde(rename = "MONTANT")]
    pub amount: MinorUnit,
    #[serde(rename = "DEVISE")]
    pub currency: String,
    pub reference: String,
    #[serde(rename = "DATEQ")]
    pub date: String,
    #[serde(rename = "PORTEUR")]
    pub subscriber_number: String,
    #[serde(rename = "DATEVAL")]
    pub expiration_date: Secret<String>,
    #[serde(rename = "REFABONNE")]
    pub subscriber_ref: String,
    #[serde(rename = "ACTIVITE")]
    pub activity: String,
}

pub type PayboxRepeatPaymentResponse = PayboxPaymentResponse;

/// Get the transaction type for repeat/recurring subscriber payments
fn get_subscriber_transaction_type(
    capture_method: Option<common_enums::CaptureMethod>,
) -> &'static str {
    match capture_method {
        Some(common_enums::CaptureMethod::Automatic) | None => SUBSCRIBER_AUTH_AND_CAPTURE_REQUEST,
        _ => SUBSCRIBER_AUTH_REQUEST,
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PayboxRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PayboxRepeatPaymentRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: PayboxRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;
        let connector = item.connector;

        let auth = PayboxAuthType::try_from(&router_data.connector_config).change_context(
            IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            },
        )?;

        let amount = connector
            .amount_converter
            .convert(&router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;

        // connector_mandate_id is packed as "PORTEUR::DATEVAL" by the SetupMandate response
        // (e.g. "CMDLpSqLLDS::1228"). Both parts are required by Paybox for TYPE=00051/00053.
        let packed_mandate_id = router_data.request.connector_mandate_id().ok_or(
            IntegrationError::MissingRequiredField {
                field_name: "connector_mandate_id",
                context: Default::default(),
            },
        )?;

        // Split on "::" into PORTEUR (stored card token) and DATEVAL (card expiry MMYY).
        // A missing delimiter means the mandate id was not produced by our SetupMandate flow;
        // falling back to a placeholder expiry would cause the MIT to be rejected by Paybox.
        let (porteur, expiry_str) =
            packed_mandate_id
                .split_once("::")
                .ok_or(IntegrationError::InvalidDataFormat {
                    field_name: "connector_mandate_id",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Expected format 'PORTEUR::DATEVAL' from Paybox SetupMandate"
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                })?;
        let porteur = porteur.to_string();
        let expiry_str = expiry_str.to_string();

        // REFABONNE = connector_mandate_request_reference_id (subscriber reference).
        // PORTEUR (card token) and REFABONNE (subscriber ref) are distinct Paybox fields,
        // so we cannot silently fall back from one to the other - require REFABONNE explicitly.
        let refabonne = match &router_data.request.mandate_reference {
            MandateReferenceId::ConnectorMandateId(connector_mandate_ids) => connector_mandate_ids
                .get_connector_mandate_request_reference_id()
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: "connector_mandate_request_reference_id",
                    context: Default::default(),
                })?,
            _ => {
                return Err(IntegrationError::NotSupported {
                    message: "Only ConnectorMandateId is supported for Paybox RepeatPayment"
                        .to_string(),
                    connector: "Paybox",
                    context: Default::default(),
                }
                .into());
            }
        };

        let expiration_date = Secret::new(expiry_str);

        let transaction_type = get_subscriber_transaction_type(router_data.request.capture_method);

        // Paybox requires REFERENCE to be non-empty. connector_request_reference_id comes from
        // merchant_charge_id which is proto-optional - fall back to REFABONNE to guarantee
        // a non-empty value rather than risking a connector-side rejection.
        let connector_ref = &router_data
            .resource_common_data
            .connector_request_reference_id;
        let reference = if connector_ref.is_empty() {
            refabonne.clone()
        } else {
            connector_ref.clone()
        };

        Ok(Self {
            version: VERSION_PAYBOX.to_string(),
            transaction_type: transaction_type.to_string(),
            site: auth.site,
            rank: auth.rank,
            key: auth.key,
            paybox_request_number: generate_request_id()?,
            amount,
            currency: router_data.request.currency.iso_4217().to_string(),
            reference,
            date: generate_date_time()?,
            subscriber_number: porteur,
            expiration_date,
            subscriber_ref: refabonne,
            activity: PAY_ORIGIN_RECURRING.to_string(),
        })
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<PayboxRepeatPaymentResponse, Self>>
    for RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PayboxRepeatPaymentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        if item.response.response_code == SUCCESS_CODE {
            let is_auto_capture = item.router_data.request.is_auto_capture();

            let status = if is_auto_capture {
                AttemptStatus::Charged
            } else {
                AttemptStatus::Authorized
            };

            let connector_metadata = serde_json::json!(PayboxMeta {
                connector_request_id: item.response.transaction_number.clone()
            });

            // Preserve the "PORTEUR::DATEVAL" format so chained RepeatPayments can re-split it.
            // The request's connector_mandate_id is already in this format (it's what we just
            // used to build the MIT), so reuse it verbatim. REFABONNE (response.customer_id)
            // maps to connector_mandate_request_reference_id - distinct from PORTEUR.
            let mandate_reference =
                item.router_data
                    .request
                    .connector_mandate_id()
                    .map(|packed_mandate_id| {
                        Box::new(MandateReference {
                            connector_mandate_id: Some(packed_mandate_id.into()),
                            payment_method_id: None,
                            connector_mandate_request_reference_id: item
                                .response
                                .customer_id
                                .as_ref()
                                .map(|id| id.peek().to_string())
                                .map(Into::into),
                            mandate_metadata: None,
                        })
                    });

            Ok(Self {
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(
                        item.response.paybox_order_id.clone(),
                    ),
                    redirection_data: None,
                    mandate_reference,
                    connector_metadata: Some(connector_metadata),
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: None,
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: None,
                }),
                resource_common_data: PaymentFlowData {
                    status,
                    reference_id: Some(item.response.transaction_number.clone()),
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            })
        } else {
            Ok(Self {
                response: Err(ErrorResponse {
                    code: item.response.response_code.clone(),
                    message: item.response.response_message.clone(),
                    reason: Some(item.response.response_message.clone()),
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: Some(item.response.transaction_number.clone()),
                    network_advice_code: None,
                    network_decline_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..item.router_data
            })
        }
    }
}

// ============================================================================
// ERROR RESPONSE
// ============================================================================

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct PayboxErrorResponse {
    pub status_code: u16,
    pub code: String,
    pub message: String,
    pub reason: Option<String>,
}
