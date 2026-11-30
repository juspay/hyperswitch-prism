use common_enums::{self, AttemptStatus};
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    errors::CustomResult,
    ext_traits::Encode,
    request::Method,
    SecretSerdeValue,
};
use domain_types::{
    connector_flow::Authorize,
    connector_types::{
        self, AdyenSplitItem, ConnectorSplitResponseData, MandateReference, PaymentFlowData,
        PaymentsAuthorizeData, PaymentsResponseData, ResponseId,
    },
    payment_method_data::{
        GpayTokenizationData, PaymentMethodData, PaymentMethodDataTypes, VoucherNextStepData,
        WalletData,
    },
    router_data::{ConnectorResponseData, ErrorResponse, ExtendedAuthorizationResponseData},
    router_data_v2::RouterDataV2,
    router_response_types::RedirectForm,
    utils::get_timestamp_in_milliseconds,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::Serialize;
use time::Duration;
use url::Url;

use crate::utils::{
    self,
    qr_code::{QrCodeInformation, QrImage},
};
use domain_types::errors::ConnectorError;
use domain_types::errors::{IntegrationError, IntegrationErrorContext};

use super::*;

const ADYEN_CONNECTOR_NAME: &str = "Adyen";
const CHECKOUT_V72_RETURN_URL_FIELD: &str = "returnUrl";
const CHECKOUT_V72_RETURN_URL_MAX_LENGTH: usize = 1024;
const CHECKOUT_V72_METADATA_KEY_FIELD: &str = "metadata key";
const CHECKOUT_V72_METADATA_KEY_MAX_LENGTH: usize = 20;
const CHECKOUT_V72_METADATA_VALUE_FIELD: &str = "metadata value";
const CHECKOUT_V72_METADATA_VALUE_MAX_LENGTH: usize = 80;
const CHECKOUT_V72_SHOPPER_EMAIL_FIELD: &str = "shopperEmail";
const CHECKOUT_V72_SHOPPER_EMAIL_MAX_LENGTH: usize = 256;

pub(super) fn shopper_interaction(
    off_session: Option<bool>,
    payment_channel: &Option<common_enums::PaymentChannel>,
) -> AdyenShopperInteraction {
    match off_session {
        Some(true) => AdyenShopperInteraction::ContinuedAuthentication,
        _ => match payment_channel {
            Some(
                common_enums::PaymentChannel::MailOrder
                | common_enums::PaymentChannel::TelephoneOrder,
            ) => AdyenShopperInteraction::Moto,
            Some(common_enums::PaymentChannel::Ecommerce) | None => {
                AdyenShopperInteraction::Ecommerce
            }
        },
    }
}

pub(super) fn to_adyen_exemption(
    data: &common_enums::ExemptionIndicator,
) -> Option<AdyenExemptionValues> {
    match data {
        common_enums::ExemptionIndicator::LowValue => Some(AdyenExemptionValues::LowValue),
        common_enums::ExemptionIndicator::SecureCorporatePayment => {
            Some(AdyenExemptionValues::SecureCorporate)
        }
        common_enums::ExemptionIndicator::TrustedListing => {
            Some(AdyenExemptionValues::TrustedBeneficiary)
        }
        common_enums::ExemptionIndicator::TransactionRiskAssessment => {
            Some(AdyenExemptionValues::TransactionRiskAnalysis)
        }
        _ => None,
    }
}

pub(super) fn validate_checkout_v72_field_length(
    value: &str,
    field_name: &str,
    max_length: usize,
) -> Result<(), Error> {
    let received_length = value.chars().count();
    if received_length > max_length {
        return Err(IntegrationError::MaxFieldLengthViolated {
            connector: ADYEN_CONNECTOR_NAME.to_string(),
            field_name: field_name.to_string(),
            max_length,
            received_length,
            context: Default::default(),
        }
        .into());
    }
    Ok(())
}

// Adyen requires a state for US and CA addresses. For every country, a state
// that is sent must be a two-letter code; other unmappable states are optional.
pub(super) fn normalize_checkout_v72_state(
    country: common_enums::CountryAlpha2,
    provided_state: Option<Secret<String>>,
    mapped_state: Option<Secret<String>>,
    field_name: &'static str,
) -> Result<Option<Secret<String>>, Error> {
    let is_required = matches!(
        country,
        common_enums::CountryAlpha2::US | common_enums::CountryAlpha2::CA
    );
    match mapped_state.or(provided_state) {
        Some(state) => {
            let code = state.peek().to_ascii_uppercase();
            if is_two_letter_state_code(&code) {
                Ok(Some(Secret::new(code)))
            } else if is_required {
                Err(IntegrationError::InvalidDataFormat {
                    field_name,
                    context: Default::default(),
                }
                .into())
            } else {
                Ok(None)
            }
        }
        None if is_required => Err(IntegrationError::MissingRequiredField {
            field_name,
            context: Default::default(),
        }
        .into()),
        None => Ok(None),
    }
}

fn is_two_letter_state_code(value: &str) -> bool {
    value.len() == 2
        && value
            .bytes()
            .all(|character| character.is_ascii_uppercase())
}

pub(super) fn validate_checkout_v72_metadata(metadata: &serde_json::Value) -> Result<(), Error> {
    let entries = metadata
        .as_object()
        .ok_or(IntegrationError::InvalidDataFormat {
            field_name: "metadata",
            context: Default::default(),
        })?;
    if entries.len() > 20 {
        return Err(IntegrationError::InvalidDataFormat {
            field_name: "metadata",
            context: Default::default(),
        }
        .into());
    }
    for (key, value) in entries {
        validate_checkout_v72_field_length(
            key,
            CHECKOUT_V72_METADATA_KEY_FIELD,
            CHECKOUT_V72_METADATA_KEY_MAX_LENGTH,
        )?;
        let value = value.as_str().ok_or(IntegrationError::InvalidDataFormat {
            field_name: CHECKOUT_V72_METADATA_VALUE_FIELD,
            context: Default::default(),
        })?;
        validate_checkout_v72_field_length(
            value,
            CHECKOUT_V72_METADATA_VALUE_FIELD,
            CHECKOUT_V72_METADATA_VALUE_MAX_LENGTH,
        )?;
    }
    Ok(())
}

pub(super) fn validate_checkout_v72_return_url(return_url: &str) -> Result<(), Error> {
    validate_checkout_v72_field_length(
        return_url,
        CHECKOUT_V72_RETURN_URL_FIELD,
        CHECKOUT_V72_RETURN_URL_MAX_LENGTH,
    )?;
    if return_url
        .chars()
        .any(|character| !character.is_ascii() || character.is_whitespace())
        || Url::parse(return_url).is_err()
    {
        return Err(IntegrationError::InvalidDataFormat {
            field_name: CHECKOUT_V72_RETURN_URL_FIELD,
            context: Default::default(),
        }
        .into());
    }
    Ok(())
}

pub(super) fn validate_checkout_v72_email(email: &str) -> Result<(), Error> {
    validate_checkout_v72_field_length(
        email,
        CHECKOUT_V72_SHOPPER_EMAIL_FIELD,
        CHECKOUT_V72_SHOPPER_EMAIL_MAX_LENGTH,
    )?;
    let valid_parts = email.split_once('@').is_some_and(|(name, domain)| {
        !name.is_empty()
            && !domain.is_empty()
            && !domain.starts_with('.')
            && !domain.contains('@')
            && (!name.contains('"') || (name.starts_with('"') && name.ends_with('"')))
    });
    if email.chars().any(char::is_whitespace) || !valid_parts {
        return Err(IntegrationError::InvalidDataFormat {
            field_name: CHECKOUT_V72_SHOPPER_EMAIL_FIELD,
            context: Default::default(),
        }
        .into());
    }
    Ok(())
}

pub(super) fn checkout_v72_state_codes(
    flow_data: &PaymentFlowData,
) -> Result<CheckoutV72StateCodes, Error> {
    let billing_state_code = flow_data
        .get_optional_billing()
        .and_then(|billing| billing.address.as_ref())
        .map(|address| {
            address.to_state_code_as_optional().change_context(
                IntegrationError::InvalidDataFormat {
                    field_name: "billingAddress.stateOrProvince",
                    context: Default::default(),
                },
            )
        })
        .transpose()?
        .flatten();
    let delivery_state_code = flow_data
        .get_optional_shipping()
        .and_then(|shipping| shipping.address.as_ref())
        .map(|address| {
            address.to_state_code_as_optional().change_context(
                IntegrationError::InvalidDataFormat {
                    field_name: "deliveryAddress.stateOrProvince",
                    context: Default::default(),
                },
            )
        })
        .transpose()?
        .flatten();
    Ok((billing_state_code, delivery_state_code))
}

pub(super) fn get_adyen_card_network(card_network: common_enums::CardNetwork) -> Option<CardBrand> {
    match card_network {
        common_enums::CardNetwork::Visa => Some(CardBrand::Visa),
        common_enums::CardNetwork::Mastercard => Some(CardBrand::MC),
        common_enums::CardNetwork::AmericanExpress => Some(CardBrand::Amex),
        common_enums::CardNetwork::JCB => Some(CardBrand::Jcb),
        common_enums::CardNetwork::DinersClub => Some(CardBrand::Diners),
        common_enums::CardNetwork::Discover => Some(CardBrand::Discover),
        common_enums::CardNetwork::CartesBancaires => Some(CardBrand::Cartebancaire),
        common_enums::CardNetwork::UnionPay => Some(CardBrand::Cup),
        common_enums::CardNetwork::Maestro => Some(CardBrand::Maestro),
        common_enums::CardNetwork::RuPay => Some(CardBrand::Rupay),
        common_enums::CardNetwork::Star => Some(CardBrand::Star),
        common_enums::CardNetwork::Accel => Some(CardBrand::Accel),
        common_enums::CardNetwork::Pulse => Some(CardBrand::Pulse),
        common_enums::CardNetwork::Nyce => Some(CardBrand::Nyce),
        common_enums::CardNetwork::Interac
        | common_enums::CardNetwork::Prop
        | common_enums::CardNetwork::PrivateLabel
        | common_enums::CardNetwork::Dinacard
        | common_enums::CardNetwork::MyDebit
        | common_enums::CardNetwork::AirPlus
        | common_enums::CardNetwork::Aurore
        | common_enums::CardNetwork::EftposAustralia
        | common_enums::CardNetwork::GeCapital
        | common_enums::CardNetwork::Uatp => None,
    }
}

const ADYEN_FRAUD_CANCELLED_CODE: &str = "22";
const ADYEN_FRAUD_CANCELLED_REASON: &str = "FRAUD-CANCELLED";

fn get_adyen_payment_status(
    is_manual_capture: bool,
    adyen_status: AdyenStatus,
    pmt: Option<common_enums::PaymentMethodType>,
    refusal_reason_code: Option<&str>,
    refusal_reason: Option<&str>,
) -> AttemptStatus {
    match adyen_status {
        AdyenStatus::AuthenticationFinished => AttemptStatus::AuthenticationSuccessful,
        AdyenStatus::AuthenticationNotRequired | AdyenStatus::Received => AttemptStatus::Pending,
        AdyenStatus::Authorised => match is_manual_capture {
            true => AttemptStatus::Authorized,
            // In case of Automatic capture Authorized is the final status of the payment
            false => AttemptStatus::Charged,
        },
        AdyenStatus::Cancelled => match (refusal_reason_code, refusal_reason) {
            (Some(ADYEN_FRAUD_CANCELLED_CODE), _) | (_, Some(ADYEN_FRAUD_CANCELLED_REASON)) => {
                AttemptStatus::Failure
            }
            _ => AttemptStatus::Voided,
        },
        AdyenStatus::ChallengeShopper
        | AdyenStatus::RedirectShopper
        | AdyenStatus::PresentToShopper => AttemptStatus::AuthenticationPending,
        AdyenStatus::Error | AdyenStatus::Refused => AttemptStatus::Failure,
        // Pix returns Pending status but requires customer action (QR code)
        // so we map it to AuthenticationPending like Hyperswitch does
        AdyenStatus::Pending => match pmt {
            Some(common_enums::PaymentMethodType::Pix) => AttemptStatus::AuthenticationPending,
            _ => AttemptStatus::Pending,
        },
        // Unknown means Adyen returned a status value not in our enum; signal hyperswitch core
        // to retain the previous attempt status rather than corrupting DB state.
        AdyenStatus::Unknown => AttemptStatus::Unspecified,
    }
}

pub fn get_adyen_response(
    response: AdyenResponse,
    is_capture_manual: bool,
    status_code: u16,
    pmt: Option<common_enums::PaymentMethodType>,
) -> CustomResult<AdyenPaymentsResponseData, ConnectorError> {
    let status = get_adyen_payment_status(
        is_capture_manual,
        response.result_code,
        pmt,
        response.refusal_reason_code.as_deref(),
        response.refusal_reason.as_deref(),
    );
    let error = if response.refusal_reason.is_some()
        || response.refusal_reason_code.is_some()
        || status == AttemptStatus::Failure
    {
        let (network_decline_code, network_error_message) = response
            .additional_data
            .as_ref()
            .map(|data| {
                match (
                    data.refusal_code_raw.clone(),
                    data.refusal_reason_raw
                        .clone()
                        .or(data.merchant_advice_code.clone()),
                ) {
                    (None, Some(reason_raw)) => match reason_raw.split_once(':') {
                        Some((code, msg)) => {
                            (Some(code.trim().to_string()), Some(msg.trim().to_string()))
                        }
                        None => (None, Some(reason_raw.trim().to_string())),
                    },
                    (code, reason) => (code, reason),
                }
            })
            .unwrap_or((None, None));

        Some(ErrorResponse {
            code: response
                .refusal_reason_code
                .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
            message: response
                .refusal_reason
                .clone()
                .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
            reason: response.refusal_reason,
            status_code,
            attempt_status: None,
            connector_transaction_id: Some(response.psp_reference.clone()),
            network_advice_code: response
                .additional_data
                .as_ref()
                .and_then(|data| data.extract_network_advice_code()),
            network_decline_code,
            network_error_message,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        })
    } else {
        None
    };
    let mandate_reference = response
        .additional_data
        .as_ref()
        .and_then(|data| data.recurring_detail_reference.to_owned())
        .map(|mandate_id| MandateReference {
            connector_mandate_id: Some(mandate_id.expose()),
            payment_method_id: None,
            connector_mandate_request_reference_id: None,
            mandate_metadata: None,
        });
    let network_txn_id = response
        .additional_data
        .as_ref()
        .and_then(|additional_data| {
            additional_data
                .network_tx_reference
                .as_ref()
                .map(|network_tx_id| network_tx_id.clone().expose())
        });

    let network_txn_link_id = response
        .additional_data
        .as_ref()
        .and_then(|additional_data| additional_data.transaction_link_id.clone());

    let splits = match &response.splits {
        Some(split_items) => Some(construct_charge_response(response.store, split_items)),
        None => None,
    };

    let payments_response_data = PaymentsResponseData::TransactionResponse {
        resource_id: ResponseId::ConnectorTransactionId(response.psp_reference),
        redirection_data: None,
        connector_metadata: None,
        network_txn_id,
        network_txn_link_id,
        connector_response_reference_id: Some(response.merchant_reference),
        incremental_authorization_allowed: None,
        mandate_reference: mandate_reference.map(Box::new),
        status_code,
        splits,
        payment_account_reference: None,
    };

    let txn_amount = response.amount.map(|amount| amount.value);
    let connector_response = pmt.and_then(|pmt| {
        response
            .additional_data
            .as_ref()
            .and_then(|additional_data| additional_data.auth_code.clone())
            .map(|auth_code| ConnectorResponseData::with_auth_code(auth_code, pmt))
    });

    Ok(AdyenPaymentsResponseData {
        status,
        error,
        payments_response_data,
        txn_amount,
        connector_response,
    })
}

pub fn get_present_to_shopper_response(
    response: PresentToShopperResponse,
    is_manual_capture: bool,
    status_code: u16,
    pmt: Option<common_enums::PaymentMethodType>,
) -> CustomResult<AdyenPaymentsResponseData, ConnectorError> {
    let status = get_adyen_payment_status(
        is_manual_capture,
        response.result_code.clone(),
        pmt,
        response.refusal_reason_code.as_deref(),
        response.refusal_reason.as_deref(),
    );
    let error = if response.refusal_reason.is_some()
        || response.refusal_reason_code.is_some()
        || status == AttemptStatus::Failure
    {
        Some(ErrorResponse {
            code: response
                .refusal_reason_code
                .clone()
                .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
            message: response
                .refusal_reason
                .clone()
                .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
            reason: response.refusal_reason.to_owned(),
            status_code,
            attempt_status: None,
            connector_transaction_id: response.psp_reference.clone(),
            network_advice_code: None,
            network_decline_code: None,
            network_error_message: None,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        })
    } else {
        None
    };

    let connector_metadata = get_present_to_shopper_metadata(&response)?;

    let splits = match &response.splits {
        Some(split_items) => Some(construct_charge_response(
            response.store.clone(),
            split_items,
        )),
        None => None,
    };

    // We don't get connector transaction id for redirections in Adyen.
    let payments_response_data = PaymentsResponseData::TransactionResponse {
        resource_id: match response.psp_reference.as_ref() {
            Some(psp) => ResponseId::ConnectorTransactionId(psp.to_string()),
            None => ResponseId::NoResponseId,
        },
        redirection_data: None,
        connector_metadata,
        network_txn_id: None,
        network_txn_link_id: None,
        connector_response_reference_id: response
            .merchant_reference
            .clone()
            .or(response.psp_reference),
        incremental_authorization_allowed: None,
        mandate_reference: None,
        status_code,
        splits,
        payment_account_reference: None,
    };

    let txn_amount = response.amount.map(|amount| amount.value);

    Ok(AdyenPaymentsResponseData {
        status,
        error,
        payments_response_data,
        txn_amount,
        connector_response: None,
    })
}

pub fn get_redirection_error_response(
    response: RedirectionErrorResponse,
    is_manual_capture: bool,
    status_code: u16,
    pmt: Option<common_enums::PaymentMethodType>,
) -> CustomResult<AdyenPaymentsResponseData, ConnectorError> {
    let status = get_adyen_payment_status(
        is_manual_capture,
        response.result_code,
        pmt,
        response.refusal_reason_code.as_deref(),
        response.refusal_reason.as_deref(),
    );
    let error = if status == AttemptStatus::Failure
        || response.refusal_reason.is_some()
        || response.refusal_reason_code.is_some()
    {
        let (network_decline_code, network_error_message) = response
            .additional_data
            .as_ref()
            .map(|data| {
                match (
                    data.refusal_code_raw.clone(),
                    data.refusal_reason_raw.clone(),
                ) {
                    (None, Some(reason_raw)) => match reason_raw.split_once(':') {
                        Some((code, msg)) => {
                            (Some(code.trim().to_string()), Some(msg.trim().to_string()))
                        }
                        None => (None, Some(reason_raw.trim().to_string())),
                    },
                    (code, reason) => (code, reason),
                }
            })
            .unwrap_or((None, None));

        let network_advice_code = response
            .additional_data
            .as_ref()
            .and_then(|data| data.extract_network_advice_code());

        Some(ErrorResponse {
            code: status.to_string(),
            message: response
                .refusal_reason
                .clone()
                .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
            reason: response.refusal_reason,
            status_code,
            attempt_status: None,
            connector_transaction_id: response.psp_reference.clone(),
            network_advice_code,
            network_decline_code,
            network_error_message,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        })
    } else {
        None
    };
    let payments_response_data = PaymentsResponseData::TransactionResponse {
        resource_id: response
            .psp_reference
            .clone()
            .map(ResponseId::ConnectorTransactionId)
            .unwrap_or(ResponseId::NoResponseId),
        redirection_data: None,
        mandate_reference: None,
        connector_metadata: None,
        network_txn_id: None,
        network_txn_link_id: None,
        connector_response_reference_id: response
            .merchant_reference
            .clone()
            .or(response.psp_reference),
        incremental_authorization_allowed: None,
        status_code,
        splits: None,
        payment_account_reference: None,
    };

    Ok(AdyenPaymentsResponseData {
        status,
        error,
        payments_response_data,
        txn_amount: None,
        connector_response: None,
    })
}

pub fn get_qr_code_response(
    response: QrCodeResponseResponse,
    is_manual_capture: bool,
    status_code: u16,
    pmt: Option<common_enums::PaymentMethodType>,
) -> CustomResult<AdyenPaymentsResponseData, ConnectorError> {
    let status = get_adyen_payment_status(
        is_manual_capture,
        response.result_code.clone(),
        pmt,
        response.refusal_reason_code.as_deref(),
        response.refusal_reason.as_deref(),
    );
    let error = if response.refusal_reason.is_some()
        || response.refusal_reason_code.is_some()
        || status == AttemptStatus::Failure
    {
        Some(ErrorResponse {
            code: response
                .refusal_reason_code
                .clone()
                .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
            message: response
                .refusal_reason
                .clone()
                .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
            reason: response.refusal_reason.to_owned(),
            status_code,
            attempt_status: None,
            connector_transaction_id: response.psp_reference.clone(),
            network_decline_code: None,
            network_advice_code: None,
            network_error_message: None,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        })
    } else {
        None
    };

    // Generate QR metadata matching Hyperswitch implementation
    let connector_metadata = get_qr_metadata(&response)?;

    let splits = match &response.splits {
        Some(split_items) => Some(construct_charge_response(
            response.store.clone(),
            split_items,
        )),
        None => None,
    };

    let payments_response_data = PaymentsResponseData::TransactionResponse {
        resource_id: match response.psp_reference.as_ref() {
            Some(psp) => ResponseId::ConnectorTransactionId(psp.to_string()),
            None => ResponseId::NoResponseId,
        },
        redirection_data: None,
        connector_metadata,
        network_txn_id: None,
        network_txn_link_id: None,
        connector_response_reference_id: response
            .merchant_reference
            .clone()
            .or(response.psp_reference),
        incremental_authorization_allowed: None,
        mandate_reference: None,
        status_code,
        splits,
        payment_account_reference: None,
    };

    Ok(AdyenPaymentsResponseData {
        status,
        error,
        payments_response_data,
        txn_amount: response.amount.map(|amount| amount.value),
        connector_response: None,
    })
}

/// Get QR code metadata for Pix and other QR-based payment methods
/// Matches Hyperswitch's get_qr_metadata implementation
fn get_qr_metadata(
    response: &QrCodeResponseResponse,
) -> CustomResult<Option<serde_json::Value>, ConnectorError> {
    // Generate QR code image from qr_code_data
    let image_data = QrImage::new_from_data(response.action.qr_code_data.clone())
        .change_context(ConnectorError::response_handling_failed_http_status_unknown())?;

    let image_data_url = Url::parse(image_data.data.as_str()).ok();
    let qr_code_url = response.action.qr_code_url.clone();

    // Extract pix expiration date and convert to timestamp in milliseconds
    let display_to_timestamp = response
        .additional_data
        .as_ref()
        .and_then(|additional_data| additional_data.pix_expiration_date)
        .map(|time| {
            // Convert PrimitiveDateTime to Unix timestamp in milliseconds
            time.assume_utc().unix_timestamp() * 1000
        });

    let qr_code_info = match (image_data_url, qr_code_url) {
        (Some(image_data_url), Some(qr_code_url)) => Some(QrCodeInformation::QrCodeUrl {
            image_data_url,
            qr_code_url,
            display_to_timestamp,
        }),
        (None, Some(qr_code_url)) => Some(QrCodeInformation::QrCodeImageUrl {
            qr_code_url,
            display_to_timestamp,
        }),
        (Some(image_data_url), None) => Some(QrCodeInformation::QrDataUrl {
            image_data_url,
            display_to_timestamp,
        }),
        (None, None) => None,
    };

    qr_code_info
        .map(|info| info.encode_to_value())
        .transpose()
        .change_context(ConnectorError::response_handling_failed_http_status_unknown())
}

pub fn get_webhook_response(
    response: AdyenWebhookResponse,
    is_manual_capture: bool,
    is_multiple_capture_psync_flow: bool,
    status_code: u16,
) -> CustomResult<AdyenPaymentsResponseData, ConnectorError> {
    let status = AttemptStatus::foreign_try_from((is_manual_capture, response.status.clone()))?;
    let error = if response.refusal_reason.is_some()
        || response.refusal_reason_code.is_some()
        || status == AttemptStatus::Failure
    {
        let (network_decline_code, network_error_message) = match (
            response.refusal_code_raw.clone(),
            response.refusal_reason_raw.clone(),
        ) {
            (None, Some(reason_raw)) => match reason_raw.split_once(':') {
                Some((code, msg)) => (Some(code.trim().to_string()), Some(msg.trim().to_string())),
                None => (None, Some(reason_raw.trim().to_string())),
            },
            (code, reason) => (code, reason),
        };

        Some(ErrorResponse {
            code: response
                .refusal_reason_code
                .clone()
                .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
            message: response
                .refusal_reason
                .clone()
                .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
            reason: response.refusal_reason.clone(),
            status_code,
            attempt_status: None,
            connector_transaction_id: Some(response.transaction_id.clone()),
            network_advice_code: None,
            network_decline_code,
            network_error_message,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        })
    } else {
        None
    };

    let txn_amount = response.amount.as_ref().map(|amount| amount.value);
    let connector_response = build_connector_response(&response);

    if is_multiple_capture_psync_flow {
        let capture_sync_response_list =
            utils::construct_captures_response_hashmap(vec![response.clone()]).change_context(
                utils::response_handling_fail_for_connector(status_code, "adyen"),
            )?;
        Ok(AdyenPaymentsResponseData {
            status,
            error,
            payments_response_data: PaymentsResponseData::MultipleCaptureResponse {
                capture_sync_response_list,
                status_code,
            },
            txn_amount,
            connector_response,
        })
    } else {
        let mandate_reference = response
            .recurring_detail_reference
            .as_ref()
            .map(|mandate_id| MandateReference {
                connector_mandate_id: Some(mandate_id.clone().expose()),
                payment_method_id: response.recurring_shopper_reference.clone(),
                connector_mandate_request_reference_id: None,
                mandate_metadata: None,
            });
        let payments_response_data = PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(
                response
                    .payment_reference
                    .unwrap_or(response.transaction_id),
            ),
            redirection_data: None,
            mandate_reference: mandate_reference.map(Box::new),
            connector_metadata: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: Some(response.merchant_reference_id),
            incremental_authorization_allowed: None,
            status_code,
            splits: None,
            payment_account_reference: None,
        };

        Ok(AdyenPaymentsResponseData {
            status,
            error,
            payments_response_data,
            txn_amount,
            connector_response,
        })
    }
}

fn build_connector_response(
    adyen_webhook_response: &AdyenWebhookResponse,
) -> Option<ConnectorResponseData> {
    let extended_authentication_applied = match adyen_webhook_response.status {
        AdyenWebhookStatus::AdjustedAuthorization => Some(true),
        AdyenWebhookStatus::AdjustAuthorizationFailed => Some(false),
        _ => None,
    };

    let extended_authorization_last_applied_at = extended_authentication_applied
        .filter(|val| *val)
        .and(adyen_webhook_response.event_date);

    let extend_authorization_response = ExtendedAuthorizationResponseData {
        extended_authentication_applied,
        capture_before: None,
        extended_authorization_last_applied_at,
    };

    Some(ConnectorResponseData::new(
        None,
        None,
        Some(extend_authorization_response),
    ))
}

pub fn get_redirection_response(
    response: RedirectionResponse,
    is_manual_capture: bool,
    status_code: u16,
    pmt: Option<common_enums::PaymentMethodType>,
) -> CustomResult<AdyenPaymentsResponseData, ConnectorError> {
    let status = get_adyen_payment_status(
        is_manual_capture,
        response.result_code.clone(),
        pmt,
        response.refusal_reason_code.as_deref(),
        response.refusal_reason.as_deref(),
    );
    let error = if response.refusal_reason.is_some()
        || response.refusal_reason_code.is_some()
        || status == AttemptStatus::Failure
    {
        let (network_decline_code, network_error_message) = response
            .additional_data
            .as_ref()
            .map(|data| {
                match (
                    data.refusal_code_raw.clone(),
                    data.refusal_reason_raw.clone(),
                ) {
                    (None, Some(reason_raw)) => match reason_raw.split_once(':') {
                        Some((code, msg)) => {
                            (Some(code.trim().to_string()), Some(msg.trim().to_string()))
                        }
                        None => (None, Some(reason_raw.trim().to_string())),
                    },
                    (code, reason) => (code, reason),
                }
            })
            .unwrap_or((None, None));

        Some(ErrorResponse {
            code: response
                .refusal_reason_code
                .clone()
                .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
            message: response
                .refusal_reason
                .clone()
                .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
            reason: response.refusal_reason.to_owned(),
            status_code,
            attempt_status: None,
            connector_transaction_id: response.psp_reference.clone(),
            network_advice_code: None,
            network_decline_code,
            network_error_message,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        })
    } else {
        None
    };

    let redirection_data = response.action.url.clone().map(|url| {
        let form_fields = response.action.data.clone().unwrap_or_else(|| {
            std::collections::HashMap::from_iter(
                url.query_pairs()
                    .map(|(key, value)| (key.to_string(), value.to_string())),
            )
        });
        RedirectForm::Form {
            endpoint: url.to_string(),
            method: response.action.method.unwrap_or(Method::Get),
            form_fields,
        }
    });

    let connector_metadata = get_wait_screen_metadata(&response)?;

    let splits = match &response.splits {
        Some(split_items) => Some(construct_charge_response(response.store, split_items)),
        None => None,
    };

    let payments_response_data = PaymentsResponseData::TransactionResponse {
        resource_id: match response.psp_reference.as_ref() {
            Some(psp) => ResponseId::ConnectorTransactionId(psp.to_string()),
            None => ResponseId::NoResponseId,
        },
        redirection_data: redirection_data.map(Box::new),
        mandate_reference: None,
        connector_metadata,
        network_txn_id: None,
        network_txn_link_id: None,
        connector_response_reference_id: response
            .merchant_reference
            .clone()
            .or(response.psp_reference),
        incremental_authorization_allowed: None,
        status_code,
        splits,
        payment_account_reference: None,
    };

    let txn_amount = response.amount.map(|amount| amount.value);

    Ok(AdyenPaymentsResponseData {
        status,
        error,
        payments_response_data,
        txn_amount,
        connector_response: None,
    })
}

pub fn get_wait_screen_metadata(
    next_action: &RedirectionResponse,
) -> CustomResult<Option<serde_json::Value>, ConnectorError> {
    match next_action.action.payment_method_type {
        PaymentType::Blik => {
            let current_time = common_utils::date_time::now()
                .assume_utc()
                .unix_timestamp_nanos();
            Ok(Some(serde_json::json!(WaitScreenData {
                display_from_timestamp: current_time,
                display_to_timestamp: Some(current_time + Duration::minutes(1).whole_nanoseconds())
            })))
        }
        PaymentType::Mbway => {
            let current_time = common_utils::date_time::now()
                .assume_utc()
                .unix_timestamp_nanos();
            Ok(Some(serde_json::json!(WaitScreenData {
                display_from_timestamp: current_time,
                display_to_timestamp: None
            })))
        }
        PaymentType::Affirm
        | PaymentType::Oxxo
        | PaymentType::Afterpaytouch
        | PaymentType::Alipay
        | PaymentType::AlipayHk
        | PaymentType::Alfamart
        | PaymentType::Alma
        | PaymentType::Applepay
        | PaymentType::Bizum
        | PaymentType::Atome
        | PaymentType::BoletoBancario
        | PaymentType::ClearPay
        | PaymentType::Dana
        | PaymentType::Eps
        | PaymentType::Gcash
        | PaymentType::Googlepay
        | PaymentType::GoPay
        | PaymentType::Ideal
        | PaymentType::Indomaret
        | PaymentType::Klarna
        | PaymentType::Kakaopay
        | PaymentType::MobilePay
        | PaymentType::Momo
        | PaymentType::MomoAtm
        | PaymentType::OnlineBankingCzechRepublic
        | PaymentType::OnlineBankingFinland
        | PaymentType::OnlineBankingPoland
        | PaymentType::OnlineBankingSlovakia
        | PaymentType::OnlineBankingFpx
        | PaymentType::OnlineBankingThailand
        | PaymentType::OpenBankingUK
        | PaymentType::PayBright
        | PaymentType::Paypal
        | PaymentType::Scheme
        | PaymentType::NetworkToken
        | PaymentType::Trustly
        | PaymentType::TouchNGo
        | PaymentType::Walley
        | PaymentType::WeChatPayWeb
        | PaymentType::AchDirectDebit
        | PaymentType::SepaDirectDebit
        | PaymentType::BacsDirectDebit
        | PaymentType::Samsungpay
        | PaymentType::Twint
        | PaymentType::Vipps
        | PaymentType::Swish
        | PaymentType::Knet
        | PaymentType::Benefit
        | PaymentType::PermataBankTransfer
        | PaymentType::BcaBankTransfer
        | PaymentType::BniVa
        | PaymentType::BriVa
        | PaymentType::CimbVa
        | PaymentType::DanamonVa
        | PaymentType::Giftcard
        | PaymentType::MandiriVa
        | PaymentType::PaySafeCard
        | PaymentType::SevenEleven
        | PaymentType::Lawson
        | PaymentType::Pix => Ok(None),
    }
}

pub fn get_address_info(
    address: Option<&domain_types::payment_address::Address>,
) -> Option<Result<Address, error_stack::Report<IntegrationError>>> {
    address.and_then(|add| {
        add.address.as_ref().map(
            |a| -> Result<Address, error_stack::Report<IntegrationError>> {
                Ok(Address {
                    city: a.get_city()?.to_owned(),
                    country: a.get_country()?.to_owned(),
                    house_number_or_name: a.get_line1()?.to_owned(),
                    postal_code: a.get_zip()?.to_owned(),
                    state_or_province: a.get_optional_state(),
                    street: a.line2.clone(),
                })
            },
        )
    })
}

/// Mirror hyperswitch: map request.partner_merchant_identifier_details to Adyen `applicationInfo`.
/// Shared by Authorize and repeat/MIT flows (hyperswitch reuses the Authorize builder for MIT).
pub(super) fn get_application_info(
    partner_merchant_identifier_details: Option<&connector_types::PartnerMerchantIdentifierDetails>,
) -> Option<ApplicationInfo> {
    partner_merchant_identifier_details.map(|details| ApplicationInfo {
        merchant_application: details.merchant_details.as_ref().map(|merchant_details| {
            MerchantApplication {
                name: merchant_details.name.clone(),
                version: merchant_details.version.clone(),
            }
        }),
        external_platform: details.partner_details.as_ref().map(|platform_details| {
            ExternalPlatform {
                name: platform_details.name.clone(),
                version: platform_details.version.clone(),
                integrator: platform_details.integrator.clone(),
            }
        }),
    })
}

/// A decrypted Google Pay token reaches Adyen as `paymentMethod.type = scheme` with
/// `brand = googlepay` whether it carries a raw PAN or a network token, so Adyen can only tell
/// the two apart from `additionalData.paymentdatasource.*`. Send the pair when there is no
/// cryptogram (FPAN / PAN_ONLY); tokens that do carry one send `mpiData` instead, which is what
/// Adyen documents for DPAN and what the Hyperswitch Adyen connector branches on.
pub(super) fn get_google_pay_payment_data_source<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    payment_method_data: &PaymentMethodData<T>,
) -> Option<AdyenPaymentDataSource> {
    match payment_method_data {
        PaymentMethodData::Wallet(WalletData::GooglePay(google_pay_data)) => match &google_pay_data
            .tokenization_data
        {
            GpayTokenizationData::Decrypted(decrypt_data) if decrypt_data.cryptogram.is_none() => {
                Some(AdyenPaymentDataSource {
                    data_type: GOOGLE_PAY_BRAND.to_string(),
                    tokenized: "false".to_string(),
                })
            }
            _ => None,
        },
        _ => None,
    }
}

pub fn get_risk_data(metadata: serde_json::Value) -> Option<RiskData> {
    let item_i_d = get_str("riskdata.basket.item1.itemID", &metadata);
    let product_title = get_str("riskdata.basket.item1.productTitle", &metadata);
    let amount_per_item = get_str("riskdata.basket.item1.amountPerItem", &metadata);
    let currency = get_str("riskdata.basket.item1.currency", &metadata);
    let upc = get_str("riskdata.basket.item1.upc", &metadata);
    let brand = get_str("riskdata.basket.item1.brand", &metadata);
    let manufacturer = get_str("riskdata.basket.item1.manufacturer", &metadata);
    let category = get_str("riskdata.basket.item1.category", &metadata);
    let quantity = get_str("riskdata.basket.item1.quantity", &metadata);
    let color = get_str("riskdata.basket.item1.color", &metadata);
    let size = get_str("riskdata.basket.item1.size", &metadata);

    let device_country = get_str("riskdata.deviceCountry", &metadata);
    let house_numberor_name = get_str("riskdata.houseNumberorName", &metadata);
    let account_creation_date = get_str("riskdata.accountCreationDate", &metadata);
    let affiliate_channel = get_str("riskdata.affiliateChannel", &metadata);
    let avg_order_value = get_str("riskdata.avgOrderValue", &metadata);
    let delivery_method = get_str("riskdata.deliveryMethod", &metadata);
    let email_name = get_str("riskdata.emailName", &metadata);
    let email_domain = get_str("riskdata.emailDomain", &metadata);
    let last_order_date = get_str("riskdata.lastOrderDate", &metadata);
    let merchant_reference = get_str("riskdata.merchantReference", &metadata);
    let payment_method = get_str("riskdata.paymentMethod", &metadata);
    let promotion_name = get_str("riskdata.promotionName", &metadata);
    let secondary_phone_number = get_str("riskdata.secondaryPhoneNumber", &metadata);
    let timefrom_loginto_order = get_str("riskdata.timefromLogintoOrder", &metadata);
    let total_session_time = get_str("riskdata.totalSessionTime", &metadata);
    let total_authorized_amount_in_last30_days =
        get_str("riskdata.totalAuthorizedAmountInLast30Days", &metadata);
    let total_order_quantity = get_str("riskdata.totalOrderQuantity", &metadata);
    let total_lifetime_value = get_str("riskdata.totalLifetimeValue", &metadata);
    let visits_month = get_str("riskdata.visitsMonth", &metadata);
    let visits_week = get_str("riskdata.visitsWeek", &metadata);
    let visits_year = get_str("riskdata.visitsYear", &metadata);
    let ship_to_name = get_str("riskdata.shipToName", &metadata);
    let first8charactersof_address_line1_zip =
        get_str("riskdata.first8charactersofAddressLine1Zip", &metadata);
    let affiliate_order = get_bool("riskdata.affiliateOrder", &metadata);

    Some(RiskData {
        item_i_d,
        product_title,
        amount_per_item,
        currency,
        upc,
        brand,
        manufacturer,
        category,
        quantity,
        color,
        size,
        device_country,
        house_numberor_name,
        account_creation_date,
        affiliate_channel,
        avg_order_value,
        delivery_method,
        email_name: email_name.map(Secret::new),
        email_domain: email_domain.map(Secret::new),
        last_order_date,
        merchant_reference,
        payment_method,
        promotion_name,
        secondary_phone_number: secondary_phone_number.map(Secret::new),
        timefrom_loginto_order,
        total_session_time,
        total_authorized_amount_in_last30_days,
        total_order_quantity,
        total_lifetime_value,
        visits_month,
        visits_week,
        visits_year,
        ship_to_name,
        first8charactersof_address_line1_zip,
        affiliate_order,
    })
}

fn get_str(key: &str, riskdata: &serde_json::Value) -> Option<String> {
    riskdata
        .get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

fn get_bool(key: &str, riskdata: &serde_json::Value) -> Option<bool> {
    riskdata.get(key).and_then(|v| v.as_bool())
}

pub(super) fn get_adyen_metadata(metadata: Option<serde_json::Value>) -> AdyenMetadata {
    metadata
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default()
}

pub(super) fn filter_adyen_metadata(metadata: serde_json::Value) -> serde_json::Value {
    if let serde_json::Value::Object(mut map) = metadata.clone() {
        // Remove the fields that are specific to Adyen and should not be passed in metadata
        // riskdata.* is mapped into additionalData; its keys exceed the v72 metadata limit.
        map.retain(|key, _| !key.starts_with("riskdata."));
        map.remove("device_fingerprint");
        map.remove("deviceFingerprint");
        map.remove("platform_chargeback_logic");
        map.remove("platformChargebackLogic");
        map.remove("store");
        // hyperswitch strips capture_delay_hours from the request-body metadata
        // (it is mapped to additionalData.captureDelayHours instead); mirror that.
        map.remove("capture_delay_hours");
        map.remove("captureDelayHours");

        serde_json::Value::Object(map)
    } else {
        metadata.clone()
    }
}

pub fn get_device_fingerprint(metadata: serde_json::Value) -> Option<Secret<String>> {
    metadata
        .get("device_fingerprint")
        .and_then(|v| v.as_str())
        .map(|fingerprint| Secret::new(fingerprint.to_string()))
}

pub(super) fn get_browser_info<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    router_data: &RouterDataV2<
        Authorize,
        PaymentFlowData,
        PaymentsAuthorizeData<T>,
        PaymentsResponseData,
    >,
) -> Result<Option<AdyenBrowserInfo>, Error> {
    if router_data.request.payment_method_type == Some(common_enums::PaymentMethodType::ApplePay) {
        return Ok(None);
    }

    if router_data.resource_common_data.auth_type == common_enums::AuthenticationType::ThreeDs
        || router_data.resource_common_data.payment_method == common_enums::PaymentMethod::Card
        || router_data.resource_common_data.payment_method
            == common_enums::PaymentMethod::BankRedirect
        || router_data.request.payment_method_type == Some(common_enums::PaymentMethodType::GoPay)
        || router_data.request.payment_method_type
            == Some(common_enums::PaymentMethodType::GooglePay)
    {
        let info = router_data.request.get_browser_info()?;
        Ok(Some(AdyenBrowserInfo {
            accept_header: info.get_accept_header()?,
            language: info.get_language()?,
            screen_height: info.get_screen_height()?,
            screen_width: info.get_screen_width()?,
            color_depth: info.get_color_depth()?,
            user_agent: info.get_user_agent()?,
            time_zone_offset: info.get_time_zone()?,
            java_enabled: info.get_java_enabled()?,
        }))
    } else {
        Ok(None)
    }
}

pub(super) fn get_shopper_name(
    address: Option<&domain_types::payment_address::Address>,
) -> Option<ShopperName> {
    let billing = address.and_then(|billing| billing.address.as_ref());
    Some(ShopperName {
        first_name: billing.and_then(|a| a.first_name.clone()),
        last_name: billing.and_then(|a| a.last_name.clone()),
    })
}

pub(super) fn get_country_code(
    address: Option<&domain_types::payment_address::Address>,
) -> Option<common_enums::CountryAlpha2> {
    address.and_then(|billing| billing.address.as_ref().and_then(|address| address.country))
}

pub fn get_present_to_shopper_metadata(
    response: &PresentToShopperResponse,
) -> CustomResult<Option<serde_json::Value>, ConnectorError> {
    let reference = response.action.reference.clone();
    let expires_at = response
        .action
        .expires_at
        .map(|time| get_timestamp_in_milliseconds(&time));
    match response.action.payment_method_type {
        // Supported voucher payment methods
        PaymentType::Alfamart
        | PaymentType::Indomaret
        | PaymentType::BoletoBancario
        | PaymentType::Oxxo => {
            let voucher_data = VoucherNextStepData {
                expires_at,
                reference,
                download_url: response.action.download_url.clone().map(|u| u.to_string()),
                instructions_url: response
                    .action
                    .instructions_url
                    .clone()
                    .map(|u| u.to_string()),
                entry_date: None,
                digitable_line: None,
                qr_code_url: None,
                barcode: None,
                expiry_date: None,
            };

            Some(voucher_data.encode_to_value())
                .transpose()
                .change_context(ConnectorError::response_handling_failed_http_status_unknown())
        }
        // NOTE: Support for other payment methods will be added in future iterations
        // - Bank transfer methods (PermataBankTransfer, BcaBankTransfer, BniVa, BriVa, CimbVa, DanamonVa, MandiriVa)
        // - Pay later methods (Affirm, Afterpaytouch, ClearPay, Klarna, Atome, Alma, PayBright, Walley)
        // - Wallet methods (Alipay, AlipayHk, Applepay, Bizum, Gcash, Googlepay, GoPay, KakaoPay, Mbway, MobilePay, Momo, MomoAtm, PayPal, Samsungpay, TouchNGo, Twint, Vipps, Swish, WeChatPayWeb)
        // - Other methods (Blik, Dana, Eps, Ideal, Knet, Benefit, Pix, Trustly, SepaDirectDebit, BacsDirectDebit, AchDirectDebit, etc.)
        // - voucher or bank transfer methods would require special metadata, so return None for all cases
        // - for vouchers metadata support is added as it needs download url
        PaymentType::PermataBankTransfer
        | PaymentType::BcaBankTransfer
        | PaymentType::BniVa
        | PaymentType::BriVa
        | PaymentType::CimbVa
        | PaymentType::DanamonVa
        | PaymentType::Giftcard
        | PaymentType::MandiriVa
        | PaymentType::Affirm
        | PaymentType::Afterpaytouch
        | PaymentType::Alipay
        | PaymentType::AlipayHk
        | PaymentType::Alma
        | PaymentType::Applepay
        | PaymentType::Bizum
        | PaymentType::Atome
        | PaymentType::Blik
        | PaymentType::ClearPay
        | PaymentType::Dana
        | PaymentType::Eps
        | PaymentType::Gcash
        | PaymentType::Googlepay
        | PaymentType::GoPay
        | PaymentType::Ideal
        | PaymentType::Klarna
        | PaymentType::Kakaopay
        | PaymentType::Mbway
        | PaymentType::Knet
        | PaymentType::Benefit
        | PaymentType::MobilePay
        | PaymentType::Momo
        | PaymentType::MomoAtm
        | PaymentType::OnlineBankingCzechRepublic
        | PaymentType::OnlineBankingFinland
        | PaymentType::OnlineBankingPoland
        | PaymentType::OnlineBankingSlovakia
        | PaymentType::OnlineBankingFpx
        | PaymentType::OnlineBankingThailand
        | PaymentType::OpenBankingUK
        | PaymentType::PayBright
        | PaymentType::Paypal
        | PaymentType::Scheme
        | PaymentType::NetworkToken
        | PaymentType::Trustly
        | PaymentType::TouchNGo
        | PaymentType::Walley
        | PaymentType::WeChatPayWeb
        | PaymentType::AchDirectDebit
        | PaymentType::SepaDirectDebit
        | PaymentType::BacsDirectDebit
        | PaymentType::Samsungpay
        | PaymentType::Twint
        | PaymentType::Vipps
        | PaymentType::Swish
        | PaymentType::PaySafeCard
        | PaymentType::SevenEleven
        | PaymentType::Lawson
        | PaymentType::Pix => Ok(None),
    }
}

pub(super) fn get_adyen_split_request(
    split_request: &connector_types::AdyenSplitData,
    currency: common_enums::enums::Currency,
) -> (Option<String>, Option<Vec<AdyenSplitData>>) {
    let splits = split_request
        .split_items
        .iter()
        .map(|split_item| {
            let amount = split_item.amount.map(|value| Amount { currency, value });
            AdyenSplitData {
                amount,
                reference: split_item.reference.clone(),
                split_type: split_item.split_type.clone(),
                account: split_item.account.clone(),
                description: split_item.description.clone(),
            }
        })
        .collect();
    (split_request.store.clone(), Some(splits))
}

pub(super) fn construct_charge_response(
    store: Option<String>,
    split_item: &[AdyenSplitData],
) -> ConnectorSplitResponseData {
    let splits: Vec<AdyenSplitItem> = split_item
        .iter()
        .map(|split_item| AdyenSplitItem {
            amount: split_item.amount.as_ref().map(|amount| amount.value),
            reference: split_item.reference.clone(),
            split_type: split_item.split_type.clone(),
            account: split_item.account.clone(),
            description: split_item.description.clone(),
        })
        .collect();

    ConnectorSplitResponseData::AdyenSplitPayment(connector_types::AdyenSplitData {
        store,
        split_items: splits,
    })
}

pub(super) fn get_capture_delay_hours(
    metadata: &Option<SecretSerdeValue>,
    capture_method: Option<common_enums::CaptureMethod>,
) -> Result<Option<u64>, Error> {
    let metadata_capture_delay =
        get_adyen_metadata(metadata.clone().map(|m| m.expose())).capture_delay_hours;

    // Mirror hyperswitch: metadata.capture_delay_hours -> additionalData.captureDelayHours.
    let capture_method = capture_method.unwrap_or_default();
    match capture_method {
        common_enums::CaptureMethod::Manual | common_enums::CaptureMethod::ManualMultiple => {
            // For manual capture, capture_delay_hours should be None.
            if let Some(hours) = metadata_capture_delay {
                return Err(IntegrationError::InvalidDataFormat {
                    field_name: "metadata.capture_delay_hours",
                    context: IntegrationErrorContext {
                        additional_context: Some(format!(
                            "Adyen does not accept capture_delay_hours for manual capture \
                             (capture_method = {capture_method:?}), but metadata supplied {hours}"
                        )),
                        suggested_action: Some(
                            "Remove capture_delay_hours from metadata when capture_method is \
                             Manual/ManualMultiple, or switch to automatic capture"
                                .to_string(),
                        ),
                        doc_url: Some(
                            "https://docs.adyen.com/online-payments/capture/".to_string(),
                        ),
                    },
                }
                .into());
            }
            Ok(None)
        }
        // For automatic capture, only 0 (or None) is valid.
        common_enums::CaptureMethod::Automatic
        | common_enums::CaptureMethod::Scheduled
        | common_enums::CaptureMethod::SequentialAutomatic => match metadata_capture_delay {
            None => Ok(None),
            Some(0) => Ok(Some(0)),
            Some(hours) => Err(IntegrationError::InvalidDataFormat {
                field_name: "metadata.capture_delay_hours",
                context: IntegrationErrorContext {
                    additional_context: Some(format!(
                        "Adyen only accepts capture_delay_hours of 0 (or unset) for \
                         automatic capture (capture_method = {capture_method:?}), but \
                         metadata supplied {hours}"
                    )),
                    suggested_action: Some(
                        "Set metadata.capture_delay_hours to 0 (or omit it) for automatic capture"
                            .to_string(),
                    ),
                    doc_url: Some("https://docs.adyen.com/online-payments/capture/".to_string()),
                },
            }
            .into()),
        },
    }
}
