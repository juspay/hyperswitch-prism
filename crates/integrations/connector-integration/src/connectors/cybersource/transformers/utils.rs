use base64::Engine;
use josekit::jwt;

use common_utils::{
    consts,
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    ext_traits::OptionExt,
    pii,
};

use crate::utils;
use domain_types::{
    connector_types::{MandateReference, PaymentsResponseData, ResponseId},
    errors::{IntegrationError, IntegrationErrorContext},
    payment_address::Address,
    payment_method_data::{
        self, PaymentMethodData, PaymentMethodDataTypes, SamsungPayWalletData, WalletData,
    },
    router_data::{ErrorResponse, FlowStatus},
    router_request_types,
    utils::CardIssuer,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::Serialize;

use super::*;

pub(super) fn card_issuer_to_string(card_issuer: CardIssuer) -> String {
    let card_type = match card_issuer {
        CardIssuer::AmericanExpress => "003",
        CardIssuer::Master => "002",
        //"042" is the type code for Masetro Cards(International). For Maestro Cards(UK-Domestic) the mapping should be "024"
        CardIssuer::Maestro => "042",
        CardIssuer::Visa => "001",
        CardIssuer::Discover => "004",
        CardIssuer::DinersClub => "005",
        CardIssuer::CarteBlanche => "006",
        CardIssuer::JCB => "007",
        CardIssuer::CartesBancaires => "036",
        CardIssuer::UnionPay => "062",
    };
    card_type.to_string()
}

pub const FLUID_DATA_DESCRIPTOR_FOR_SAMSUNG_PAY: &str = "FID=COMMON.SAMSUNG.INAPP.PAYMENT";

pub(super) fn build_bill_to(
    address_details: Option<&Address>,
    email: pii::Email,
) -> Result<BillTo, error_stack::Report<IntegrationError>> {
    let default_address = BillTo {
        first_name: None,
        last_name: None,
        address1: None,
        locality: None,
        administrative_area: None,
        postal_code: None,
        country: None,
        email: email.clone(),
    };
    match address_details.and_then(|addr| addr.address.as_ref()) {
        Some(addr) => {
            let administrative_area = match addr.to_state_code_as_optional() {
                Ok(state) => state,
                Err(_) => addr
                    .get_optional_state()
                    .remove_new_line()
                    .map(|state| {
                        let received_length = state.peek().len();
                        if received_length > CYBERSOURCE_STATE_MAX_LENGTH {
                            Err(error_stack::Report::from(
                                IntegrationError::MaxFieldLengthViolated {
                                    field_name: "billing.address.state".to_string(),
                                    connector: "Cybersource".to_string(),
                                    max_length: CYBERSOURCE_STATE_MAX_LENGTH,
                                    received_length,
                                    context: IntegrationErrorContext {
                                        additional_context: Some(format!(
                                            "Billing state must be at most {CYBERSOURCE_STATE_MAX_LENGTH} characters, got {received_length}."
                                        )),
                                        ..Default::default()
                                    },
                                },
                            ))
                        } else {
                            Ok(state)
                        }
                    })
                    .transpose()?,
            };
            Ok(BillTo {
                first_name: addr.first_name.remove_new_line(),
                last_name: addr.last_name.remove_new_line(),
                address1: addr.line1.remove_new_line(),
                locality: addr.city.remove_new_line(),
                administrative_area,
                postal_code: addr.zip.remove_new_line(),
                country: addr.country,
                email,
            })
        }
        None => Ok(default_address),
    }
}

fn extract_score_id(message_extensions: &[MessageExtensionAttribute]) -> Option<u32> {
    message_extensions.iter().find_map(|attr| {
        attr.id
            .ends_with("CB-SCORE")
            .then(|| {
                attr.id
                    .split('_')
                    .next()
                    .and_then(|p| p.strip_prefix('A'))
                    .and_then(|s| {
                        s.parse::<u32>().map(Some).unwrap_or_else(|err| {
                            tracing::error!("Failed to parse score_id from '{}': {}", s, err);
                            None
                        })
                    })
                    .or_else(|| {
                        tracing::error!("Unexpected prefix format in id: {}", attr.id);
                        None
                    })
            })
            .flatten()
    })
}

/// UCAF collection indicator "2" — Mastercard fully-authenticated transaction
/// (UCAF data collected and populated).
const MASTERCARD_UCAF_COLLECTION_INDICATOR: &str = "2";
/// Verification response enrollment status "Y" — cardholder authenticated. For
/// external authentication this is always "Y" (mirrors Hyperswitch).
const VERES_ENROLLED_AUTHENTICATED: &str = "Y";
/// CAVV algorithm "2" — CVV with Authentication Transaction Number (ATN), the most
/// common algorithm for 3DS 2.0 (Visa, Mastercard). Used as the default because the
/// 3DS Server might not include `cavvAlgorithm` in the challenge response (mirrors
/// Hyperswitch).
const DEFAULT_CAVV_ALGORITHM: &str = "2";
/// Cybersource card type code of Mastercard (`paymentInformation.card.type`).
const CYBERSOURCE_MASTERCARD_CARD_TYPE: &str = "002";

/// Builds the Cybersource `consumerAuthenticationInformation` block from external 3DS
/// authentication data, mirroring Hyperswitch's construction at every call site: the
/// card-network-aware ucaf/cavv split (Mastercard), `authenticationDate` formatted from
/// `created_at`, and the Cartes Bancaires `networkScore` extracted from `message_extension`.
///
/// `card_type` is the resolved Cybersource card type code. Mastercard is recognised
/// from either input, so a request without `card_network` still sends the UCAF pair
/// instead of `cavv`.
///
/// An authentication with no usable outcome is refused here, before any connector call,
/// so every caller is covered: failed (`N`), rejected (`R`), and a challenge that was
/// started but never validated. `ChallengeRequired`,
/// `ChallengeRequiredDecoupledAuthentication` and `SecurePaymentConfirmationRequired` all
/// map to `paresStatus` `C`, which is the value the internal path
/// (`build_consumer_auth_information_from_three_ds_data`) already refuses - the two paths
/// must not disagree on an unfinished challenge.
pub(super) fn build_consumer_auth_information(
    authn_data: &router_request_types::AuthenticationData,
    card_network: Option<&common_enums::CardNetwork>,
    card_type: Option<&str>,
) -> Result<CybersourceConsumerAuthInformation, error_stack::Report<IntegrationError>> {
    if matches!(
        authn_data.trans_status,
        Some(common_enums::TransactionStatus::Failure)
            | Some(common_enums::TransactionStatus::Rejected)
            | Some(common_enums::TransactionStatus::ChallengeRequired)
            | Some(common_enums::TransactionStatus::ChallengeRequiredDecoupledAuthentication)
            | Some(common_enums::TransactionStatus::SecurePaymentConfirmationRequired)
    ) {
        return Err(error_stack::Report::from(
            IntegrationError::InvalidDataFormat {
                field_name: "authentication_data.trans_status",
                context: utils::integration_ctx(
                    "the external 3DS authentication failed, was rejected, or stopped at a challenge that was never validated",
                    "Do not authorize after a failed authentication; complete the challenge before authorizing",
                ),
            },
        ));
    }
    let effective_authentication_type = authn_data.authentication_type.as_ref().map(Into::into);
    let (ucaf_authentication_data, cavv, ucaf_collection_indicator) = if card_network
        == Some(&common_enums::CardNetwork::Mastercard)
        || card_type == Some(CYBERSOURCE_MASTERCARD_CARD_TYPE)
    {
        (
            authn_data.cavv.clone(),
            None,
            Some(MASTERCARD_UCAF_COLLECTION_INDICATOR.to_string()),
        )
    } else {
        (None, authn_data.cavv.clone(), None)
    };
    let network_score = (card_network == Some(&common_enums::CardNetwork::CartesBancaires))
        .then_some(authn_data.message_extension.as_ref())
        .flatten()
        .map(|secret| secret.clone().expose())
        .and_then(|exposed| {
            serde_json::from_value::<Vec<MessageExtensionAttribute>>(exposed)
                .map_err(|err| {
                    tracing::error!("Failed to deserialize message_extension: {:?}", err);
                })
                .ok()
                .and_then(|exts| extract_score_id(&exts))
        });
    Ok(CybersourceConsumerAuthInformation {
        // The result the external authentication produced; omitted when the caller states none.
        pares_status: authn_data
            .trans_status
            .clone()
            .map(CybersourceParesStatus::from),
        ucaf_collection_indicator,
        cavv,
        ucaf_authentication_data,
        xid: None,
        directory_server_transaction_id: authn_data.ds_trans_id.clone().map(Secret::new),
        specification_version: authn_data.message_version.clone(),
        pa_specification_version: authn_data.message_version.clone(),
        veres_enrolled: Some(VERES_ENROLLED_AUTHENTICATED.to_string()),
        eci_raw: authn_data.eci.clone(),
        authentication_date: authn_data.created_at.and_then(|created_at| {
            common_utils::date_time::format_date(
                created_at,
                common_utils::date_time::DateFormat::YYYYMMDDHHmmss,
            )
            .ok()
        }),
        effective_authentication_type,
        challenge_code: authn_data.challenge_code.clone(),
        signed_pares_status_reason: authn_data.challenge_code_reason.clone(),
        challenge_cancel_code: authn_data.challenge_cancel.clone(),
        network_score,
        acs_transaction_id: authn_data.acs_transaction_id.clone(),
        cavv_algorithm: Some(DEFAULT_CAVV_ALGORITHM.to_string()),
    })
}

pub(super) fn get_samsung_pay_payment_information<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    samsung_pay_data: &SamsungPayWalletData,
) -> Result<PaymentInformation<T>, error_stack::Report<IntegrationError>> {
    let samsung_pay_fluid_data_value =
        get_samsung_pay_fluid_data_value(&samsung_pay_data.payment_credential.token_data)?;

    let samsung_pay_fluid_data_str = serde_json::to_string(&samsung_pay_fluid_data_value)
        .change_context(IntegrationError::RequestEncodingFailed {
            context: Default::default(),
        })
        .attach_printable("Failed to serialize samsung pay fluid data")?;

    let payment_information =
        PaymentInformation::SamsungPay(Box::new(SamsungPayPaymentInformation {
            fluid_data: FluidData {
                value: Secret::new(BASE64_ENGINE.encode(samsung_pay_fluid_data_str)),
                descriptor: Some(BASE64_ENGINE.encode(FLUID_DATA_DESCRIPTOR_FOR_SAMSUNG_PAY)),
            },
            tokenized_card: SamsungPayTokenizedCard {
                transaction_type: TransactionType::InApp,
            },
        }));

    Ok(payment_information)
}

fn get_samsung_pay_fluid_data_value(
    samsung_pay_token_data: &payment_method_data::SamsungPayTokenData,
) -> Result<SamsungPayFluidDataValue, error_stack::Report<IntegrationError>> {
    let samsung_pay_header = jwt::decode_header(samsung_pay_token_data.data.peek())
        .change_context(IntegrationError::RequestEncodingFailed {
            context: Default::default(),
        })
        .attach_printable("Failed to decode samsung pay header")?;

    let samsung_pay_kid_optional = samsung_pay_header.claim("kid").and_then(|kid| kid.as_str());

    let public_key_hash = samsung_pay_kid_optional
        .get_required_value("samsung pay public_key_hash")
        .change_context(IntegrationError::RequestEncodingFailed {
            context: Default::default(),
        })?;

    let samsung_pay_fluid_data_value = SamsungPayFluidDataValue {
        public_key_hash: Secret::new(public_key_hash.to_string()),
        version: samsung_pay_token_data.version.clone(),
        data: Secret::new(consts::BASE64_ENGINE.encode(samsung_pay_token_data.data.peek())),
    };
    Ok(samsung_pay_fluid_data_value)
}

pub fn map_cybersource_attempt_status(
    status: CybersourcePaymentStatus,
    capture: bool,
) -> common_enums::AttemptStatus {
    match status {
        CybersourcePaymentStatus::Authorized => {
            if capture {
                // Because Cybersource will return Payment Status as Authorized even in AutoCapture Payment
                common_enums::AttemptStatus::Charged
            } else {
                common_enums::AttemptStatus::Authorized
            }
        }
        CybersourcePaymentStatus::Succeeded | CybersourcePaymentStatus::Transmitted => {
            common_enums::AttemptStatus::Charged
        }
        CybersourcePaymentStatus::Voided
        | CybersourcePaymentStatus::Reversed
        | CybersourcePaymentStatus::Cancelled => common_enums::AttemptStatus::Voided,
        CybersourcePaymentStatus::Failed
        | CybersourcePaymentStatus::Declined
        | CybersourcePaymentStatus::AuthorizedRiskDeclined
        | CybersourcePaymentStatus::Rejected
        | CybersourcePaymentStatus::InvalidRequest
        | CybersourcePaymentStatus::ServerError => common_enums::AttemptStatus::Failure,
        CybersourcePaymentStatus::PendingAuthentication => {
            common_enums::AttemptStatus::AuthenticationPending
        }
        CybersourcePaymentStatus::PendingReview
        | CybersourcePaymentStatus::StatusNotReceived
        | CybersourcePaymentStatus::Challenge
        | CybersourcePaymentStatus::Accepted
        | CybersourcePaymentStatus::Pending
        | CybersourcePaymentStatus::AuthorizedPendingReview => common_enums::AttemptStatus::Pending,
        // A partial approval is not a completed authorization and an unlisted status
        // proves nothing either way: both stay non-terminal, as Hyperswitch keeps the
        // previous status for them.
        CybersourcePaymentStatus::PartialAuthorized | CybersourcePaymentStatus::Unknown => {
            common_enums::AttemptStatus::Pending
        }
    }
}

pub(super) fn get_error_response_if_failure(
    (info_response, status, http_code): (
        &CybersourcePaymentsResponse,
        common_enums::AttemptStatus,
        u16,
    ),
) -> Option<ErrorResponse> {
    if domain_types::utils::is_payment_failure(status) {
        Some(get_error_response(
            &info_response.error_information,
            &info_response.processor_information,
            &info_response.risk_information,
            Some(status),
            http_code,
            info_response.id.clone(),
        ))
    } else {
        None
    }
}

pub(super) fn get_payment_response(
    (info_response, status, http_code): (
        &CybersourcePaymentsResponse,
        common_enums::AttemptStatus,
        u16,
    ),
) -> Result<PaymentsResponseData, Box<ErrorResponse>> {
    let error_response = get_error_response_if_failure((info_response, status, http_code));
    match error_response {
        Some(error) => Err(Box::new(error)),
        None => {
            let incremental_authorization_allowed =
                Some(status == common_enums::AttemptStatus::Authorized);
            let mandate_reference =
                info_response
                    .token_information
                    .clone()
                    .map(|token_info| MandateReference {
                        connector_mandate_id: token_info
                            .payment_instrument
                            .map(|payment_instrument| payment_instrument.id.expose()),
                        payment_method_id: None,
                        connector_mandate_request_reference_id: None,
                        mandate_metadata: None,
                    });

            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(info_response.id.clone()),
                redirection_data: None,
                mandate_reference: mandate_reference.map(Box::new),
                connector_metadata: None,
                network_txn_id: info_response.processor_information.as_ref().and_then(
                    |processor_information| processor_information.network_transaction_id.clone(),
                ),
                network_txn_link_id: None,
                connector_response_reference_id: Some(
                    info_response
                        .client_reference_information
                        .clone()
                        .and_then(|client_reference_information| client_reference_information.code)
                        .unwrap_or(info_response.id.clone()),
                ),
                incremental_authorization_allowed,
                status_code: http_code,
                splits: None,
                payment_account_reference: None,
            })
        }
    }
}

pub fn get_error_response(
    error_data: &Option<CybersourceErrorInformation>,
    processor_information: &Option<ClientProcessorInformation>,
    risk_information: &Option<ClientRiskInformation>,
    attempt_status: Option<common_enums::AttemptStatus>,
    status_code: u16,
    transaction_id: String,
) -> ErrorResponse {
    let avs_message = risk_information
        .clone()
        .and_then(|client_risk_information| {
            client_risk_information.rules.and_then(|rules| {
                let message = rules
                    .iter()
                    .filter_map(|risk_info| {
                        risk_info
                            .name
                            .as_ref()
                            .map(|name| format!(" , {}", name.clone().expose()))
                    })
                    .collect::<Vec<String>>()
                    .join("");
                (!message.is_empty()).then_some(message)
            })
        });

    let detailed_error_info = error_data.as_ref().and_then(|error_data| {
        error_data.details.as_ref().map(|details| {
            details
                .iter()
                .map(|detail| format!("{} : {}", detail.field, detail.reason))
                .collect::<Vec<_>>()
                .join(", ")
        })
    });
    let network_decline_code = processor_information
        .as_ref()
        .and_then(|info| info.response_code.clone());
    let network_advice_code = processor_information.as_ref().and_then(|info| {
        info.merchant_advice
            .as_ref()
            .and_then(|merchant_advice| merchant_advice.code_raw.clone())
    });

    let reason = get_error_reason(
        error_data
            .as_ref()
            .and_then(|error_info| error_info.message.clone()),
        detailed_error_info,
        avs_message,
    );

    let error_message = error_data
        .as_ref()
        .and_then(|error_info| error_info.reason.clone());

    ErrorResponse {
        code: error_message
            .clone()
            .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
        message: error_message.unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
        reason,
        status_code,
        attempt_status: attempt_status.map(FlowStatus::Payment),
        connector_transaction_id: Some(transaction_id),
        network_advice_code,
        network_decline_code,
        network_error_message: None,
        typed_connector_response: None,
        raw_connector_response: None,
        raw_connector_request: None,
        typed_connector_request: None,
    }
}

pub fn get_error_reason(
    error_info: Option<String>,
    detailed_error_info: Option<String>,
    avs_error_info: Option<String>,
) -> Option<String> {
    match (error_info, detailed_error_info, avs_error_info) {
        (Some(message), Some(details), Some(avs_message)) => Some(format!(
            "{message}, detailed_error_information: {details}, avs_message: {avs_message}",
        )),
        (Some(message), Some(details), None) => {
            Some(format!("{message}, detailed_error_information: {details}"))
        }
        (Some(message), None, Some(avs_message)) => {
            Some(format!("{message}, avs_message: {avs_message}"))
        }
        (None, Some(details), Some(avs_message)) => {
            Some(format!("{details}, avs_message: {avs_message}"))
        }
        (Some(message), None, None) => Some(message),
        (None, Some(details), None) => Some(details),
        (None, None, Some(avs_message)) => Some(avs_message),
        (None, None, None) => None,
    }
}

pub(super) fn get_cybersource_card_type(
    card_network: common_enums::CardNetwork,
) -> Option<&'static str> {
    match card_network {
        common_enums::CardNetwork::Visa => Some("001"),
        common_enums::CardNetwork::Mastercard => Some("002"),
        common_enums::CardNetwork::AmericanExpress => Some("003"),
        common_enums::CardNetwork::JCB => Some("007"),
        common_enums::CardNetwork::DinersClub => Some("005"),
        common_enums::CardNetwork::Discover => Some("004"),
        common_enums::CardNetwork::CartesBancaires => Some("036"),
        common_enums::CardNetwork::UnionPay => Some("062"),
        //"042" is the type code for Masetro Cards(International). For Maestro Cards(UK-Domestic) the mapping should be "024"
        common_enums::CardNetwork::Maestro => Some("042"),
        common_enums::CardNetwork::Interac
        | common_enums::CardNetwork::RuPay
        | common_enums::CardNetwork::Star
        | common_enums::CardNetwork::Accel
        | common_enums::CardNetwork::Pulse
        | common_enums::CardNetwork::Nyce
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

/// Resolves the Cybersource card type code (`001` Visa, `002` Mastercard, ...) for a
/// card: from the card network when the request carries one that Cybersource has a
/// code for, otherwise from the card number's issuer range.
pub(super) fn resolve_cybersource_card_type(
    card_network: Option<common_enums::CardNetwork>,
    card_number: &str,
) -> Option<String> {
    match card_network.and_then(get_cybersource_card_type) {
        Some(card_type) => Some(card_type.to_string()),
        None => domain_types::utils::get_card_issuer(card_number)
            .ok()
            .map(card_issuer_to_string),
    }
}

/// Normalise a card network to the lowercase names the commerce-indicator mapping
/// matches on. Callers pass either a Cybersource numeric card type (`"001"`) or a
/// network name (`"Visa"`), depending on the flow, so both forms are accepted.
fn normalize_cybersource_card_network(card_network: Option<&str>) -> Option<&'static str> {
    card_network.and_then(|network| match network.to_lowercase().as_str() {
        "001" | "visa" => Some("visa"),
        "002" | "mastercard" => Some("mastercard"),
        "024" | "042" | "maestro" => Some("maestro"),
        "003" | "amex" | "americanexpress" => Some("amex"),
        "004" | "discover" => Some("discover"),
        "005" | "diners" | "dinersclub" => Some("diners"),
        "007" | "jcb" => Some("jcb"),
        "036" | "cartesbancaires" => Some("cartesbancaires"),
        "rupay" => Some("rupay"),
        "062" | "unionpay" | "upi" => Some("unionpay"),
        _ => None,
    })
}

pub(super) fn get_commerce_indicator_for_wallet_payment<T: PaymentMethodDataTypes>(
    payment_solution: Option<&PaymentSolution>,
    payment_method_data: &PaymentMethodData<T>,
    authentication_type: common_enums::AuthenticationType,
    card_network: Option<&str>,
) -> Option<String> {
    match payment_solution {
        Some(PaymentSolution::GooglePay) => {
            let is_pan_only = matches!(
                payment_method_data,
                PaymentMethodData::Wallet(WalletData::GooglePay(data))
                    if data
                        .info
                        .assurance_details
                        .as_ref()
                        .is_some_and(|details| !details.card_holder_authenticated)
            );

            if is_pan_only {
                Some(
                    if authentication_type == common_enums::AuthenticationType::ThreeDs {
                        match normalize_cybersource_card_network(card_network) {
                            Some("diners") => "pb",
                            Some("mastercard") | Some("maestro") => "spa",
                            Some("visa") => "vbv",
                            Some("amex") => "aesk",
                            Some("discover") => "dipb",
                            Some("jcb") => "js",
                            _ => "internet",
                        }
                    } else {
                        "internet"
                    }
                    .to_string(),
                )
            } else {
                // CRYPTOGRAM_3DS tokens already carry their cryptogram and ECI,
                // so direct Hyperswitch omits commerceIndicator.
                None
            }
        }
        Some(PaymentSolution::ApplePay) | Some(PaymentSolution::SamsungPay) => Some(
            card_network
                .map(|network| match network.to_lowercase().as_str() {
                    "mastercard" => "spa",
                    _ => "internet",
                })
                .unwrap_or("internet")
                .to_string(),
        ),
        None => Some(String::from("internet")),
    }
}

/// Same mapping, additionally reading the 3DS transaction status: a Mastercard /
/// Maestro Identity Check that failed or was rejected is `spa_failure` whatever the
/// ECI says (mirrors Hyperswitch).
pub(super) fn get_commerce_indicator_for_authentication_result(
    card_network: Option<String>,
    eci: String,
    trans_status: Option<&common_enums::TransactionStatus>,
) -> String {
    let card_network = normalize_cybersource_card_network(card_network.as_deref());
    let mastercard_identity_check_failed =
        matches!(card_network, Some("mastercard") | Some("maestro"))
            && matches!(
                trans_status,
                Some(common_enums::TransactionStatus::Failure)
                    | Some(common_enums::TransactionStatus::Rejected)
            );
    if mastercard_identity_check_failed {
        return "spa_failure".to_string();
    }
    match eci.as_str() {
        // Mastercard/Maestro only: 00 = not authenticated, 01 = attempted,
        // 02 = authenticated. Cybersource expects `spa` for all three.
        "00" | "01" | "02" => match card_network {
            Some("mastercard") | Some("maestro") => "spa",
            _ => "internet",
        },
        // 05 = successful 3DS authentication.
        "05" => match card_network {
            Some("amex") => "aesk",
            Some("discover") => "dipb",
            Some("diners") => "pb",
            Some("unionpay") => "up3ds",
            Some("visa") => "vbv",
            Some("jcb") => "js",
            Some("rupay") => "oci",
            _ => "internet",
        },
        // 06 = attempted authentication. Cybersource documents ECI 06 for
        // Mastercard/Maestro as an exemption or a network token without 3DS,
        // which maps to `spa`.
        "06" => match card_network {
            Some("amex") => "aesk_attempted",
            Some("discover") => "dipb_attempted",
            Some("diners") => "pb_attempted",
            Some("unionpay") => "up3ds_attempted",
            Some("visa") => "vbv_attempted",
            Some("jcb") => "js_attempted",
            Some("rupay") => "oci_attempted",
            Some("mastercard") | Some("maestro") => "spa",
            _ => "internet",
        },
        // 07 = failed / not authenticated for most networks. Cybersource maps
        // ECI 07 for Mastercard/Maestro to an authenticated MIT (`spa`).
        "07" => match card_network {
            Some("unionpay") => "up3ds_failure",
            Some("visa") => "vbv_failure",
            Some("jcb") => "js_failure",
            Some("rupay") => "oci_failure",
            Some("mastercard") | Some("maestro") => "spa",
            _ => "internet",
        },
        _ => "internet",
    }
    .to_string()
}

pub(super) fn convert_metadata_to_merchant_defined_info(
    metadata: Option<serde_json::Value>,
    merchant_order_id: Option<String>,
) -> Option<Vec<utils::MerchantDefinedInformation>> {
    let mut iter = 1;

    // Sort metadata keys to match the Direct (hyperswitch) gateway, which deserializes
    // metadata into a `BTreeMap` (alphabetical key order). Without this the UCS leg preserves
    // the raw JSON insertion order (serde_json `preserve_order` is enabled in this crate),
    // producing a merchantDefinedInformation array whose element ordering diverges from Direct.
    let mut result: Vec<utils::MerchantDefinedInformation> = metadata
        .and_then(|value| {
            serde_json::from_value::<std::collections::BTreeMap<String, serde_json::Value>>(value)
                .map_err(|error| {
                    tracing::warn!(
                        ?error,
                        "Failed to deserialize cybersource metadata into a BTreeMap; \
                         skipping merchantDefinedInformation for this payment"
                    );
                })
                .ok()
        })
        .map(|map| {
            map.into_iter()
                .map(|(key, value)| {
                    let mdi = utils::MerchantDefinedInformation {
                        key: iter,
                        value: format!("{key}={value}"),
                    };
                    iter += 1;
                    mdi
                })
                .collect()
        })
        .unwrap_or_default();

    if let Some(merchant_ref_id) = merchant_order_id {
        result.push(utils::MerchantDefinedInformation {
            key: iter,
            value: format!("merchant_order_reference_id={merchant_ref_id}"),
        });
    }

    (!result.is_empty()).then_some(result)
}
