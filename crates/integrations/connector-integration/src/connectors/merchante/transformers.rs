use std::fmt::Debug;

use common_enums::{AttemptStatus, Currency, MitCategory, RefundStatus};
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    types::StringMajorUnit,
};
use domain_types::{
    connector_flow::{Authorize, Capture, PSync, RSync, Refund, RepeatPayment, SetupMandate, Void},
    connector_types::{
        MandateReference, MandateReferenceId, PaymentFlowData, PaymentVoidData,
        PaymentsAuthorizeData, PaymentsCaptureData, PaymentsResponseData, PaymentsSyncData,
        RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData, RepeatPaymentData,
        ResponseId, SetupMandateRequestData,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes},
    router_data::{ConnectorSpecificConfig, ErrorResponse},
    router_data_v2::RouterDataV2,
};
use error_stack::{Report, ResultExt};
use hyperswitch_masking::{PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use super::MerchanteRouterData;
use crate::{
    types::ResponseRouterData,
    utils::{
        get_unimplemented_payment_method_error_message, serialize_currency_as_iso4217_numeric,
    },
};

mod common;
mod psync;
mod refund;
mod rsync;
mod utils;
mod void;

pub use common::*;
pub use refund::*;
pub use rsync::*;
use utils::*;
pub use void::*;

/// Mastercard `cit_mit_indicator` codes for subsequent CoF (MIT) charges.
#[derive(Debug, Clone, Copy, Serialize)]
pub enum MerchanteCoFMitIndicator {
    /// `M101` — Unscheduled CoF: fixed or variable amount with no regular intervals.
    #[serde(rename = "M101")]
    Unscheduled,
    /// `M102` — Standing Order: variable amount at fixed regular intervals.
    #[serde(rename = "M102")]
    StandingOrder,
    /// `M103` — Subscription: fixed amount and frequency.
    #[serde(rename = "M103")]
    Subscription,
    /// `M104` — Installment: single purchase split into a known number of payments.
    #[serde(rename = "M104")]
    Installment,
}

/// Maps Prism's `MitCategory` to Merchante's Mastercard `cit_mit_indicator`.
///
/// Spec (MIT table): M101 unscheduled, M102 standing order, M103 subscription,
/// M104 installment. Defaults to M101 when the category is absent or a
/// `Resubmission` (retry has no distinct Mastercard indicator).
fn mit_indicator(category: Option<MitCategory>) -> MerchanteCoFMitIndicator {
    match category {
        Some(MitCategory::Recurring | MitCategory::Subscription) => {
            MerchanteCoFMitIndicator::Subscription
        }
        Some(MitCategory::Installment) => MerchanteCoFMitIndicator::Installment,
        Some(MitCategory::Unscheduled) | Some(MitCategory::Resubmission) | None => {
            MerchanteCoFMitIndicator::Unscheduled
        }
    }
}

// ============================================================================
// AUTHORIZE (CIT — transaction_type = D or P)
// ============================================================================

#[derive(Debug, Serialize)]
pub struct MerchantePaymentsRequest<
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
> {
    pub profile_id: Secret<String>,
    pub profile_key: Secret<String>,
    pub transaction_type: MerchanteTransactionType,
    pub transaction_amount: StringMajorUnit,
    #[serde(serialize_with = "serialize_currency_as_iso4217_numeric")]
    pub currency_code: Currency,
    pub card_number: domain_types::payment_method_data::RawCardNumber<T>,
    pub card_exp_date: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cvv2: Option<Secret<String>>,
    pub moto_ecommerce_ind: MerchanteEcomIndicator,
    pub account_data_source: MerchanteAccountDataSource,
    pub client_reference_number: String,
    pub retry_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invoice_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cardholder_street_address: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cardholder_zip: Option<Secret<String>>,
    /// Set to "Y" to have Merchante return a permanent card_id on the response
    /// (used when the caller wants to reuse the card for MIT later on).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_card: Option<String>,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        MerchanteRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for MerchantePaymentsRequest<T>
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: MerchanteRouterData<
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

        let auth = MerchanteAuthType::try_from(&router_data.connector_config)?;

        let amount = connector
            .amount_converter
            .convert(&router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Confirm the currency is supported by StringMajorUnit conversion \
                         and that the minor_amount fits the currency's exponent."
                            .to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "Merchante Authorize: failed to convert PaymentsAuthorizeData.amount.amount \
                         into Merchante's decimal-string amount (StringMajorUnit)."
                            .to_string(),
                    ),
                },
            })?;

        let card = match &router_data.request.payment_method_data {
            PaymentMethodData::Card(card) => card,
            _ => {
                return Err(Report::new(IntegrationError::not_implemented(
                    get_unimplemented_payment_method_error_message("merchante"),
                    IntegrationErrorContext {
                        suggested_action: Some(
                            "Route non-card payment methods to a different connector; \
                             Merchante only accepts card_number + card_exp_date."
                                .to_string(),
                        ),
                        doc_url: None,
                        additional_context: Some(
                            "Merchante Authorize: received PaymentMethodData variant other \
                             than Card. Wallets, bank redirects, and BNPL are not supported."
                                .to_string(),
                        ),
                    },
                )))
            }
        };

        Ok(Self {
            profile_id: auth.profile_id,
            profile_key: auth.profile_key,
            transaction_type: sale_txn_type(router_data.request.is_auto_capture()),
            transaction_amount: amount,
            currency_code: router_data.request.currency,
            card_number: card.card_number.clone(),
            card_exp_date: card.get_card_expiry_month_year_2_digit_with_delimiter(String::new())?,
            cvv2: Some(card.card_cvc.clone()),
            moto_ecommerce_ind: MerchanteEcomIndicator::Default,
            account_data_source: MerchanteAccountDataSource::Keyed,
            client_reference_number: router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            retry_id: truncate_retry_id(
                &router_data
                    .resource_common_data
                    .connector_request_reference_id,
            ),
            invoice_number: Some(
                router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
            cardholder_street_address: None,
            cardholder_zip: None,
            store_card: router_data
                .request
                .is_mandate_payment()
                .then_some("Y".to_string()),
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<MerchantePaymentResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<MerchantePaymentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let status = MerchantePaymentStatus::from(&item.response)
            .to_attempt_status(item.router_data.request.is_auto_capture());

        if item.response.is_approved() {
            let mandate_reference = item.response.card_id.clone().map(|card_id| {
                Box::new(MandateReference {
                    connector_mandate_id: Some(card_id.peek().to_string().into()),
                    payment_method_id: None,
                    mandate_metadata: None,
                    connector_mandate_request_reference_id: None,
                })
            });

            Ok(Self {
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(
                        item.response.transaction_id.clone(),
                    ),
                    redirection_data: None,
                    mandate_reference,
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: Some(item.response.transaction_id.clone()),
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: item.response.payment_account_reference.clone(),
                }),
                resource_common_data: PaymentFlowData {
                    status,
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            })
        } else {
            Ok(Self {
                response: Err(item.response.to_error_response(item.http_code)),
                ..item.router_data
            })
        }
    }
}

// ============================================================================
// CAPTURE (Settle, transaction_type = S)
// ============================================================================

#[derive(Debug, Serialize)]
pub struct MerchanteCaptureRequest {
    pub profile_id: Secret<String>,
    pub profile_key: Secret<String>,
    pub transaction_type: MerchanteTransactionType,
    pub transaction_amount: StringMajorUnit,
    pub transaction_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invoice_number: Option<String>,
    pub retry_id: String,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        MerchanteRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for MerchanteCaptureRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: MerchanteRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;
        let connector = item.connector;

        let auth = MerchanteAuthType::try_from(&router_data.connector_config)?;
        let amount = connector
            .amount_converter
            .convert(&router_data.request.capture_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Confirm the capture currency is supported by StringMajorUnit \
                         conversion and that minor_amount_to_capture fits the currency's exponent."
                            .to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "Merchante Capture (transaction_type=S): failed to convert \
                         PaymentsCaptureData.amount_to_capture.amount into Merchante's \
                         decimal-string amount (StringMajorUnit)."
                            .to_string(),
                    ),
                },
            })?;

        let transaction_id = router_data.request.get_connector_transaction_id()?;

        Ok(Self {
            profile_id: auth.profile_id,
            profile_key: auth.profile_key,
            transaction_type: MerchanteTransactionType::Settle,
            transaction_amount: amount,
            transaction_id,
            invoice_number: Some(
                router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
            retry_id: truncate_retry_id(
                &router_data
                    .resource_common_data
                    .connector_request_reference_id,
            ),
        })
    }
}

impl TryFrom<ResponseRouterData<MerchantePaymentResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<MerchantePaymentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let status = if item.response.is_approved() {
            AttemptStatus::Charged
        } else {
            AttemptStatus::Failure
        };

        if item.response.is_approved() {
            Ok(Self {
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(
                        item.response.transaction_id.clone(),
                    ),
                    redirection_data: None,
                    mandate_reference: None,
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: Some(item.response.transaction_id.clone()),
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: item.response.payment_account_reference.clone(),
                }),
                resource_common_data: PaymentFlowData {
                    status,
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            })
        } else {
            Ok(Self {
                response: Err(item.response.to_error_response(item.http_code)),
                ..item.router_data
            })
        }
    }
}

// ============================================================================
// REPEAT PAYMENT (MIT — stored card_id + cit_mit_indicator)
// ============================================================================

#[derive(Debug, Serialize)]
pub struct MerchanteRepeatPaymentRequest {
    pub profile_id: Secret<String>,
    pub profile_key: Secret<String>,
    pub transaction_type: MerchanteTransactionType,
    pub transaction_amount: StringMajorUnit,
    #[serde(serialize_with = "serialize_currency_as_iso4217_numeric")]
    pub currency_code: Currency,
    /// Stored card token returned from a prior Authorize with `store_card=Y`.
    pub card_id: Secret<String>,
    pub moto_ecommerce_ind: MerchanteEcomIndicator,
    pub account_data_source: MerchanteAccountDataSource,
    pub card_on_file: String,
    pub merchant_initiated: String,
    pub cit_mit_indicator: MerchanteCoFMitIndicator,
    pub client_reference_number: String,
    pub retry_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invoice_number: Option<String>,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        MerchanteRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for MerchanteRepeatPaymentRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: MerchanteRouterData<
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

        let auth = MerchanteAuthType::try_from(&router_data.connector_config)?;
        let amount = connector
            .amount_converter
            .convert(&router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Confirm the MIT charge currency is supported by StringMajorUnit \
                         conversion and that minor_amount fits the currency's exponent."
                            .to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "Merchante RepeatPayment (MIT): failed to convert \
                         RepeatPaymentData.amount.amount into Merchante's decimal-string amount."
                            .to_string(),
                    ),
                },
            })?;

        let card_id = match &router_data.request.mandate_reference {
            MandateReferenceId::ConnectorMandateId(mandate_data) => {
                mandate_data.get_connector_mandate_id().ok_or_else(|| {
                    Report::new(IntegrationError::NotSupported {
                        message: "Merchante MIT requires a connector_mandate_id".to_string(),
                        connector: "merchante",
                        context: IntegrationErrorContext {
                            suggested_action: Some(
                                "Populate MandateReference.connector_mandate_id with the card_id \
                                 returned from a prior Merchante SetupMandate / off-session \
                                 Authorize (store_card=Y)."
                                    .to_string(),
                            ),
                            doc_url: None,
                            additional_context: Some(
                                "Merchante RepeatPayment: MandateReferenceId::ConnectorMandateId \
                                 was present but its inner connector_mandate_id was None."
                                    .to_string(),
                            ),
                        },
                    })
                })?
            }
            _ => {
                return Err(Report::new(IntegrationError::NotSupported {
                    message:
                        "Merchante MIT only supports ConnectorMandateId — network mandates not \
                         supported"
                            .to_string(),
                    connector: "merchante",
                    context: IntegrationErrorContext {
                        suggested_action: Some(
                            "Generate a Merchante card_id via SetupMandate or an off-session \
                             Authorize before charging; network-scheme mandate IDs \
                             (NetworkMandateId / NetworkTokenWithNTI) aren't accepted by \
                             Merchante."
                                .to_string(),
                        ),
                        doc_url: None,
                        additional_context: Some(
                            "Merchante RepeatPayment: received MandateReferenceId variant \
                             other than ConnectorMandateId (NetworkMandateId / \
                             NetworkTokenWithNTI). Merchante's cit_mit_indicator flow needs \
                             its own stored card_id token."
                                .to_string(),
                        ),
                    },
                }))
            }
        };

        Ok(Self {
            profile_id: auth.profile_id,
            profile_key: auth.profile_key,
            transaction_type: sale_txn_type(router_data.request.is_auto_capture()),
            transaction_amount: amount,
            currency_code: router_data.request.currency,
            card_id: Secret::new(card_id),
            moto_ecommerce_ind: MerchanteEcomIndicator::RecurringMoto,
            account_data_source: MerchanteAccountDataSource::CardOnFile,
            card_on_file: "Y".to_string(),
            merchant_initiated: "Y".to_string(),
            cit_mit_indicator: mit_indicator(router_data.request.mit_category),
            client_reference_number: router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            retry_id: truncate_retry_id(
                &router_data
                    .resource_common_data
                    .connector_request_reference_id,
            ),
            invoice_number: Some(
                router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<MerchantePaymentResponse, Self>>
    for RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<MerchantePaymentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let status = MerchantePaymentStatus::from(&item.response)
            .to_attempt_status(item.router_data.request.is_auto_capture());

        if item.response.is_approved() {
            Ok(Self {
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(
                        item.response.transaction_id.clone(),
                    ),
                    redirection_data: None,
                    mandate_reference: None,
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: Some(item.response.transaction_id.clone()),
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: item.response.payment_account_reference.clone(),
                }),
                resource_common_data: PaymentFlowData {
                    status,
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            })
        } else {
            Ok(Self {
                response: Err(item.response.to_error_response(item.http_code)),
                ..item.router_data
            })
        }
    }
}

// ============================================================================
// SETUP MANDATE (Verify $0 with store_card=Y, transaction_type = A)
// ============================================================================

#[derive(Debug, Serialize)]
pub struct MerchanteSetupMandateRequest<
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
> {
    pub profile_id: Secret<String>,
    pub profile_key: Secret<String>,
    pub transaction_type: MerchanteTransactionType,
    pub transaction_amount: StringMajorUnit,
    #[serde(serialize_with = "serialize_currency_as_iso4217_numeric")]
    pub currency_code: Currency,
    pub card_number: domain_types::payment_method_data::RawCardNumber<T>,
    pub card_exp_date: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cvv2: Option<Secret<String>>,
    pub moto_ecommerce_ind: MerchanteEcomIndicator,
    pub account_data_source: MerchanteAccountDataSource,
    pub store_card: String,
    pub client_reference_number: String,
    pub retry_id: String,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        MerchanteRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for MerchanteSetupMandateRequest<T>
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: MerchanteRouterData<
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
        let auth = MerchanteAuthType::try_from(&router_data.connector_config)?;

        let card = match &router_data.request.payment_method_data {
            PaymentMethodData::Card(card) => card,
            _ => {
                return Err(Report::new(IntegrationError::not_implemented(
                    get_unimplemented_payment_method_error_message("merchante"),
                    IntegrationErrorContext {
                        suggested_action: Some(
                            "Route non-card payment methods to a different connector; \
                             Merchante's tokenization endpoint accepts card_number + \
                             card_exp_date only."
                                .to_string(),
                        ),
                        doc_url: None,
                        additional_context: Some(
                            "Merchante SetupMandate (transaction_type=A with store_card=Y): \
                             received PaymentMethodData variant other than Card."
                                .to_string(),
                        ),
                    },
                )))
            }
        };

        Ok(Self {
            profile_id: auth.profile_id,
            profile_key: auth.profile_key,
            // Verify (A) validates the card without settling it; combined with
            // store_card=Y this returns a permanent card_id for later MIT calls.
            transaction_type: MerchanteTransactionType::Verify,
            transaction_amount: StringMajorUnit::zero(),
            currency_code: router_data.request.currency,
            card_number: card.card_number.clone(),
            card_exp_date: card.get_card_expiry_month_year_2_digit_with_delimiter(String::new())?,
            cvv2: Some(card.card_cvc.clone()),
            moto_ecommerce_ind: MerchanteEcomIndicator::Default,
            account_data_source: MerchanteAccountDataSource::Keyed,
            store_card: "Y".to_string(),
            client_reference_number: router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            retry_id: truncate_retry_id(
                &router_data
                    .resource_common_data
                    .connector_request_reference_id,
            ),
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<MerchantePaymentResponse, Self>>
    for RouterDataV2<
        SetupMandate,
        PaymentFlowData,
        SetupMandateRequestData<T>,
        PaymentsResponseData,
    >
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<MerchantePaymentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        if item.response.is_approved() {
            let mandate_reference = item.response.card_id.clone().map(|card_id| {
                Box::new(MandateReference {
                    connector_mandate_id: Some(card_id.peek().to_string().into()),
                    payment_method_id: None,
                    mandate_metadata: None,
                    connector_mandate_request_reference_id: None,
                })
            });

            Ok(Self {
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(
                        item.response.transaction_id.clone(),
                    ),
                    redirection_data: None,
                    mandate_reference,
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: Some(item.response.transaction_id.clone()),
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: item.response.payment_account_reference.clone(),
                }),
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::Charged,
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            })
        } else {
            Ok(Self {
                response: Err(item.response.to_error_response(item.http_code)),
                ..item.router_data
            })
        }
    }
}
