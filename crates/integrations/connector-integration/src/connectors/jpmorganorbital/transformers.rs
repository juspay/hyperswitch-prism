use common_enums::{AttemptStatus, CaptureMethod, CardNetwork, Currency};
use common_utils::{
    pii::SecretSerdeValue,
    types::{AmountConvertor, StringTwoDecimalUnit, StringTwoDecimalUnitForConnector},
};
use domain_types::{
    connector_flow::{Authorize, PSync},
    connector_types::{
        PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData, PaymentsSyncData, ResponseId,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::{Card, PaymentMethodData, PaymentMethodDataTypes, RawCardNumber},
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_request_types::AuthenticationData,
    utils::{get_card_issuer, CardIssuer},
};
use hyperswitch_masking::{PeekInterface, Secret};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::str::FromStr;

use crate::connectors::jpmorganorbital::{JpmorganOrbital, JpmorganOrbitalRouterData};
use crate::types::ResponseRouterData;

mod common;
mod psync;
mod utils;

pub use common::*;
pub use psync::*;
pub use utils::*;
/// `order.industryType`. Only e-commerce is in scope.
const INDUSTRY_TYPE_ECOMMERCE: &str = "EC";
/// `cardholderVerification.ccCardVerifyPresenceInd` — "value is present".
const CARD_VERIFY_PRESENCE_PRESENT: &str = "1";
/// `additionalAuthInfo.authenticationECIInd` meaning "authentication attempted but not
/// completed". Orbital expects the indicator on its own; there is no cryptogram to send.
const ECI_NOT_AUTHENTICATED: &str = "7";
/// `merchant.bin` selecting the Stratus host. Only Stratus supports
/// `mcProgramProtocol` / `mcDirectoryTransID`.
const BIN_STRATUS: &str = "000001";
/// `additionalAuthInfo.pymtBrandProgramCode` for Discover ProtectBuy.
const BRAND_PROGRAM_DISCOVER_PROTECTBUY: &str = "DPB";
/// `additionalAuthInfo.pymtBrandProgramCode` for American Express SafeKey.
const BRAND_PROGRAM_AMEX_SAFEKEY: &str = "ASK";
/// Max length of `order.amount`.
const MAX_AMOUNT_LEN: usize = 12;

/// Reject a payment whose currency does not match what the MID is provisioned for.
///
/// Orbital derives the currency from the Merchant ID setup and has no request field to
/// receive it, so a EUR request routed to a USD MID would be authorized as USD at the
/// same numeric amount.
///
/// The provisioned currency is read from the request first and from the connector config only
/// as a fallback — the precedence Braintree already uses for the same field. Reading the
/// config copy alone would leave a caller who sets the standard `merchant_config_currency`
/// request field with no guard at all, which is the wrong-currency charge this exists to
/// prevent. Configured in neither place, this stays a no-op, preserving the behaviour of
/// every existing config.
fn validate_currency(
    request_currency: Currency,
    request_config_currency: Option<Currency>,
    connector_config_currency: Option<&str>,
) -> Result<(), error_stack::Report<IntegrationError>> {
    let configured_currency = match request_config_currency {
        Some(currency) => currency,
        None => {
            // A blank string is treated as "not configured", so a config that sets the key to
            // "" behaves like one that omits it rather than failing every payment.
            let Some(configured) = connector_config_currency
                .map(str::trim)
                .filter(|value| !value.is_empty())
            else {
                return Ok(());
            };
            Currency::from_str(configured.to_uppercase().as_str()).map_err(|_| {
                error_stack::report!(IntegrationError::InvalidConnectorConfig {
                    config: "jpmorganorbital.merchant_config_currency",
                    context: IntegrationErrorContext {
                        additional_context: Some(format!(
                            "{configured:?} is not an ISO-4217 alphabetic currency code"
                        )),
                        ..Default::default()
                    },
                })
            })?
        }
    };
    if request_currency != configured_currency {
        return Err(error_stack::report!(IntegrationError::NotSupported {
            message: format!(
                "Currency {request_currency} (this MID is provisioned for \
                 {configured_currency})"
            ),
            connector: "jpmorganorbital",
            context: IntegrationErrorContext::default(),
        }));
    }
    Ok(())
}

/// Encode `order.amount`.
///
/// Orbital's amount field carries two implied decimals for **every** currency, and is an
/// unsigned string of at most [`MAX_AMOUNT_LEN`] characters. The encoding is shared; the
/// unsigned and length rules are Orbital's own field constraints, so they stay here.
///
/// Each of the three ways this can fail carries its own reason all the way to the gRPC
/// `error_message`. Collapsing them into one bare `InvalidDataFormat` leaves the caller
/// unable to tell a negative amount from an over-long one from a currency that cannot be
/// expressed with two decimals at all.
fn build_amount(
    money: &common_utils::types::Money,
) -> Result<StringTwoDecimalUnit, error_stack::Report<IntegrationError>> {
    let minor = money.amount().get_amount_as_i64();
    let currency = money.currency();
    let amount = StringTwoDecimalUnitForConnector
        .convert(money)
        .map_err(|_| {
            invalid_amount(format!(
                "{currency} has more than two decimal places, so {minor} minor units cannot be \
                 expressed in the two decimals order.amount implies"
            ))
        })?;
    let amount = amount.validate_unsigned("order.amount").map_err(|_| {
        invalid_amount(format!(
            "order.amount is unsigned at Orbital, but {minor} minor units of {currency} is \
             negative"
        ))
    })?;
    // `validate_max_len` consumes the amount, so keep the encoded form for the message.
    let encoded = amount.get_amount_as_string().to_string();
    amount
        .validate_max_len(MAX_AMOUNT_LEN, "order.amount")
        .map_err(|_| {
            invalid_amount(format!(
                "order.amount holds at most {MAX_AMOUNT_LEN} characters, but {minor} minor \
                 units of {currency} encodes to `{encoded}` ({} characters)",
                encoded.len()
            ))
        })
}

/// One `order.amount` rejection, carrying `detail` through to `error_message`.
fn invalid_amount(detail: String) -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::InvalidDataFormat {
        field_name: "order.amount",
        context: IntegrationErrorContext {
            additional_context: Some(detail),
            ..Default::default()
        },
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OrbitalBrand {
    Visa,
    Mastercard,
    Discover,
    Amex,
    Other,
}

fn resolve_brand<T: PaymentMethodDataTypes>(card: &Card<T>) -> OrbitalBrand {
    if let Some(network) = card.card_network.as_ref() {
        return match network {
            CardNetwork::Visa => OrbitalBrand::Visa,
            // International Maestro shares Mastercard's AAV field and ECI scale.
            CardNetwork::Mastercard | CardNetwork::Maestro => OrbitalBrand::Mastercard,
            CardNetwork::Discover => OrbitalBrand::Discover,
            CardNetwork::AmericanExpress => OrbitalBrand::Amex,
            _ => OrbitalBrand::Other,
        };
    }

    match get_card_issuer(card.card_number.peek()) {
        Ok(CardIssuer::Visa) => OrbitalBrand::Visa,
        Ok(CardIssuer::Master) | Ok(CardIssuer::Maestro) => OrbitalBrand::Mastercard,
        Ok(CardIssuer::Discover) => OrbitalBrand::Discover,
        Ok(CardIssuer::AmericanExpress) => OrbitalBrand::Amex,
        _ => OrbitalBrand::Other,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct JpmorganOrbitalCard<T: PaymentMethodDataTypes> {
    /// The PAN.
    #[serde(rename = "ccAccountNum")]
    pub cc_account_num: RawCardNumber<T>,
    /// `YYYYMM` — four-digit year first.
    #[serde(rename = "ccExp")]
    pub cc_exp: Secret<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct JpmorganOrbitalPaymentInstrument<T: PaymentMethodDataTypes> {
    pub card: JpmorganOrbitalCard<T>,
}

#[derive(Debug, Clone, Serialize)]
pub struct JpmorganOrbitalOrder {
    #[serde(rename = "orderID")]
    pub order_id: String,
    /// Two implied decimals for every currency. See [`StringTwoDecimalUnit`].
    pub amount: StringTwoDecimalUnit,
    #[serde(rename = "industryType")]
    pub industry_type: String,
    /// Idempotency key **and** the `/inquiry` lookup key. Always sent.
    #[serde(rename = "retryTrace")]
    pub retry_trace: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct JpmorganOrbitalCardholderVerification {
    #[serde(rename = "ccCardVerifyNum")]
    pub cc_card_verify_num: Secret<String>,
    /// `1` = the value is present. Mandatory alongside the CVV for Visa, Discover,
    /// JCB and UnionPay, optional for Mastercard — always sending `1` when a CVV is
    /// present is correct for every brand.
    #[serde(rename = "ccCardVerifyPresenceInd")]
    pub cc_card_verify_presence_ind: String,
}

/// 3DS only. Emitted solely when the external authentication produced a usable
/// CAVV/ECI pair; never emitted empty.
#[derive(Debug, Clone, Default, Serialize)]
pub struct JpmorganOrbitalCryptogram {
    /// Visa (and ChaseNet) CAVV. Already Base64 — passed through verbatim.
    #[serde(rename = "verifyByVisaCAVV", skip_serializing_if = "Option::is_none")]
    pub verify_by_visa_cavv: Option<Secret<String>>,
    /// Visa XID. Base64-only; sent only when the upstream value already is Base64.
    #[serde(rename = "verifyByVisaXID", skip_serializing_if = "Option::is_none")]
    pub verify_by_visa_xid: Option<Secret<String>>,
    /// Mastercard / International Maestro AAV.
    #[serde(rename = "mcSecureCodeAAV", skip_serializing_if = "Option::is_none")]
    pub mc_secure_code_aav: Option<Secret<String>>,
    /// Discover ProtectBuy and Amex SafeKey both carry the CAVV here.
    #[serde(
        rename = "digitalTokenCryptogram",
        skip_serializing_if = "Option::is_none"
    )]
    pub digital_token_cryptogram: Option<Secret<String>>,
}

/// 3DS only. Companion of [`JpmorganOrbitalCryptogram`].
#[derive(Debug, Clone, Default, Serialize)]
pub struct JpmorganOrbitalAdditionalAuthInfo {
    /// `5` authenticated, `6` attempted, `7` not authenticated. Note this is *not*
    /// the raw UCS ECI — see [`map_eci`].
    #[serde(
        rename = "authenticationECIInd",
        skip_serializing_if = "Option::is_none"
    )]
    pub authentication_eci_ind: Option<String>,
    /// `DPB` (Discover ProtectBuy) or `ASK` (Amex SafeKey); omitted for Visa/MC.
    #[serde(
        rename = "pymtBrandProgramCode",
        skip_serializing_if = "Option::is_none"
    )]
    pub pymt_brand_program_code: Option<String>,
    /// Mastercard UCAF Collection Indicator. Passed through only when UCS supplies
    /// one; never derived, because Merchant Services derives every value but `4`.
    #[serde(rename = "ucafInd", skip_serializing_if = "Option::is_none")]
    pub ucaf_ind: Option<String>,
    /// `1` = 3DS 1.0, `2` = 3DS 2.x. Mastercard, Stratus (BIN `000001`) only.
    #[serde(rename = "mcProgramProtocol", skip_serializing_if = "Option::is_none")]
    pub mc_program_protocol: Option<String>,
    /// Mastercard Directory Server Transaction ID. Stratus only.
    #[serde(rename = "mcDirectoryTransID", skip_serializing_if = "Option::is_none")]
    pub mc_directory_trans_id: Option<String>,
}

/// `POST /payments` body. Identical for non-3DS and 3DS apart from the two trailing
/// objects — Orbital never redirects, so there is no return/callback URL to carry.
#[derive(Debug, Clone, Serialize)]
pub struct JpmorganOrbitalPaymentsRequest<T: PaymentMethodDataTypes> {
    pub version: String,
    #[serde(rename = "transType")]
    pub trans_type: String,
    pub merchant: JpmorganOrbitalMerchant,
    #[serde(rename = "paymentInstrument")]
    pub payment_instrument: JpmorganOrbitalPaymentInstrument<T>,
    pub order: JpmorganOrbitalOrder,
    #[serde(
        rename = "cardholderVerification",
        skip_serializing_if = "Option::is_none"
    )]
    pub cardholder_verification: Option<JpmorganOrbitalCardholderVerification>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cryptogram: Option<JpmorganOrbitalCryptogram>,
    #[serde(rename = "additionalAuthInfo", skip_serializing_if = "Option::is_none")]
    pub additional_auth_info: Option<JpmorganOrbitalAdditionalAuthInfo>,
}

fn looks_base64(value: &str) -> bool {
    !value.is_empty()
        && value.len().is_multiple_of(4)
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=')
}

fn map_eci(eci: &str, brand: OrbitalBrand) -> Option<&'static str> {
    let trimmed = eci.trim();
    let unpadded = trimmed.trim_start_matches('0');
    let normalized = if unpadded.is_empty() { "0" } else { unpadded };

    match brand {
        // Mastercard's own ECI enum is 00/01/02 on an inverted scale, so those are
        // translated. 05/06/07 are not Mastercard values at all: a 3DS server emitting
        // them on a Mastercard has normalised onto the Visa scale, where the meaning is
        // unambiguous and lands on the same `authenticationECIInd`. Accepting both keeps
        // such a payment 3DS instead of rejecting an authentication that did happen.
        OrbitalBrand::Mastercard => match normalized {
            "2" | "5" => Some("5"), // full authentication
            "1" | "6" => Some("6"), // attempted
            "0" | "7" => Some("7"), // not authenticated
            _ => None,
        },
        OrbitalBrand::Visa | OrbitalBrand::Discover | OrbitalBrand::Amex => match normalized {
            "5" => Some("5"),
            "6" => Some("6"),
            "7" => Some("7"),
            _ => None,
        },
        // No documented ECI mapping for other brands; treat as non-3DS rather than
        // guessing a value the gateway would interpret as something else.
        OrbitalBrand::Other => None,
    }
}

/// Orbital carries the CAVV in a brand-specific cryptogram field, so a brand this
/// connector cannot resolve has nowhere to put it.
fn unsupported_three_ds_brand() -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::NotSupported {
        message: "3DS authentication data for an unrecognised card brand".to_string(),
        connector: "jpmorganorbital",
        context: IntegrationErrorContext {
            additional_context: Some(
                "Orbital carries the CAVV in a brand-specific cryptogram field; the card \
                 network could not be resolved to Visa, Mastercard, Discover or Amex"
                    .to_string(),
            ),
            ..Default::default()
        },
    })
}

/// Build the two 3DS objects from externally produced authentication data.
///
/// Called only when `authentication_data` is `Some`, i.e. 3DS was attempted. If the
/// data cannot be encoded for Orbital this returns an error rather than falling back
/// to a plain non-3DS authorization: a silent downgrade costs the merchant the
/// liability shift it already paid for. Orbital's own rule is that the CAVV and the
/// ECI must always travel together, so a half-populated pair is never emitted.
fn build_three_ds_objects<T: PaymentMethodDataTypes>(
    card: &Card<T>,
    authentication_data: &AuthenticationData,
    bin: &str,
) -> Result<
    (
        Option<JpmorganOrbitalCryptogram>,
        JpmorganOrbitalAdditionalAuthInfo,
    ),
    error_stack::Report<IntegrationError>,
> {
    let brand = resolve_brand(card);
    // Resolved before the ECI so an unsupported brand reports itself rather than
    // surfacing as an unmappable-ECI error (`map_eci` also rejects `Other`).
    if brand == OrbitalBrand::Other {
        return Err(unsupported_three_ds_brand());
    }
    let raw_eci = authentication_data.eci.as_deref().ok_or_else(|| {
        error_stack::report!(IntegrationError::MissingRequiredField {
            field_name: "authentication_data.eci",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "JP Morgan Orbital requires an ECI to encode a 3DS authorization".to_string(),
                ),
                ..Default::default()
            },
        })
    })?;
    let eci = map_eci(raw_eci, brand).ok_or_else(|| {
        error_stack::report!(IntegrationError::NotSupported {
            message: format!(
                "3DS ECI {raw_eci:?} for card brand {brand:?} (no mapping onto \
                 Orbital's authenticationECIInd scale)"
            ),
            connector: "jpmorganorbital",
            context: IntegrationErrorContext::default(),
        })
    })?;

    // A "not authenticated" outcome carries no CAVV by definition, so the ECI travels
    // alone. Demanding a CAVV here would reject a payment Orbital accepts. For a full
    // (5) or attempted (6) authentication the CAVV is mandatory, and its absence is a
    // genuine error rather than a reason to silently downgrade to non-3DS.
    let cavv = match authentication_data.cavv.as_ref() {
        Some(cavv) => Some(cavv),
        None if eci == ECI_NOT_AUTHENTICATED => None,
        None => {
            return Err(error_stack::report!(
                IntegrationError::MissingRequiredField {
                    field_name: "authentication_data.cavv",
                    context: IntegrationErrorContext {
                        additional_context: Some(format!(
                            "JP Morgan Orbital requires a CAVV to encode a 3DS authorization at \
                         authenticationECIInd {eci}; downgrading to non-3DS would silently \
                         forfeit the liability shift"
                        )),
                        ..Default::default()
                    },
                }
            ))
        }
    };

    let mut cryptogram = JpmorganOrbitalCryptogram::default();
    let mut additional = JpmorganOrbitalAdditionalAuthInfo {
        authentication_eci_ind: Some(eci.to_string()),
        ..Default::default()
    };

    match brand {
        OrbitalBrand::Visa => {
            // Pass the CAVV through verbatim — it is already Base64 as produced by
            // the 3DS server. Re-encoding it is the single most likely bug here and
            // surfaces as a respCode 37/245 decline, not as an error.
            cryptogram.verify_by_visa_cavv = cavv.cloned();
            // `verifyByVisaXID` is Conditional, not Mandatory, and a non-Base64 value
            // is a guaranteed respCode 245 decline. Under 3DS 2.x there is no XID at
            // all and the 3DS server transaction id is a UUID, so omitting it here is
            // the documented behaviour and does not cost the liability shift — the
            // CAVV and ECI still travel. Unlike a missing CAVV/ECI this is not a
            // silent downgrade, so it stays a filter rather than an error.
            cryptogram.verify_by_visa_xid = authentication_data
                .threeds_server_transaction_id
                .as_deref()
                .filter(|xid| looks_base64(xid))
                .map(|xid| Secret::new(xid.to_string()));
        }
        OrbitalBrand::Mastercard => {
            cryptogram.mc_secure_code_aav = cavv.cloned();
            // UCS carries a first-class UCAF collection indicator; pass it through
            // when present, never derive one.
            additional
                .ucaf_ind
                .clone_from(&authentication_data.ucaf_collection_indicator);
            if bin == BIN_STRATUS {
                additional.mc_program_protocol = authentication_data
                    .message_version
                    .as_ref()
                    .and_then(|version| version.to_string().chars().next())
                    .filter(|major| matches!(major, '1' | '2'))
                    .map(|major| major.to_string());
                additional
                    .mc_directory_trans_id
                    .clone_from(&authentication_data.ds_trans_id);
            }
        }
        OrbitalBrand::Discover => {
            cryptogram.digital_token_cryptogram = cavv.cloned();
            additional.pymt_brand_program_code =
                Some(BRAND_PROGRAM_DISCOVER_PROTECTBUY.to_string());
        }
        OrbitalBrand::Amex => {
            cryptogram.digital_token_cryptogram = cavv.cloned();
            additional.pymt_brand_program_code = Some(BRAND_PROGRAM_AMEX_SAFEKEY.to_string());
        }
        OrbitalBrand::Other => return Err(unsupported_three_ds_brand()),
    }

    // With no CAVV there is nothing for the cryptogram object to carry, and Orbital
    // must not receive an empty one.
    Ok((cavv.is_some().then_some(cryptogram), additional))
}

type AuthorizeRouterData<T> =
    RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<JpmorganOrbitalRouterData<AuthorizeRouterData<T>, T>>
    for JpmorganOrbitalPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: JpmorganOrbitalRouterData<AuthorizeRouterData<T>, T>,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;

        let card = match &request.payment_method_data {
            PaymentMethodData::Card(card) => card,
            _ => {
                return Err(error_stack::report!(IntegrationError::NotSupported {
                    message: "This payment method".to_string(),
                    connector: "jpmorganorbital",
                    context: IntegrationErrorContext {
                        suggested_action: Some(
                            "JP Morgan Orbital is integrated for card payments only.".to_string(),
                        ),
                        ..Default::default()
                    },
                }))
            }
        };

        // Mandates / MIT / stored credentials are explicitly out of scope: the
        // gateway models them with `merchantInitiatedTransaction` / `profile` fields
        // this connector does not send, so accepting the request would quietly drop
        // the credential-on-file signalling the networks require.
        if request.mandate_id.is_some() || request.setup_mandate_details.is_some() {
            return Err(error_stack::report!(IntegrationError::NotSupported {
                message: "Mandates / merchant-initiated transactions".to_string(),
                connector: "jpmorganorbital",
                context: IntegrationErrorContext::default(),
            }));
        }

        let auth = JpmorganOrbitalAuthType::try_from(&router_data.connector_config)?;
        validate_currency(
            request.currency,
            request.merchant_config_currency,
            auth.merchant_config_currency.as_deref(),
        )?;
        let common = &router_data.resource_common_data;

        // `ccExp` is a fixed 6-char YYYYMM field. `get_expiry_date_as_yyyymm` interpolates
        // the raw month, so a single-digit month would yield 5 chars ("20257"). Build it
        // from the zero-padding helpers instead.
        let cc_exp = Secret::new(format!(
            "{}{}",
            card.get_expiry_year_4_digit().peek(),
            card.get_card_expiry_month_2_digit()?.peek()
        ));

        let cvc = card.card_cvc.peek().trim().to_string();
        let cardholder_verification =
            (!cvc.is_empty()).then(|| JpmorganOrbitalCardholderVerification {
                cc_card_verify_num: Secret::new(cvc),
                cc_card_verify_presence_ind: CARD_VERIFY_PRESENCE_PRESENT.to_string(),
            });

        // Orbital 3DS is a passthrough: the challenge (if any) already happened in the
        // merchant's own MPI / the UCS external-authentication flow. There is no
        // second call and no redirect to build here.
        // No authentication data at all is a plain non-3DS payment and stays valid.
        // Authentication data that cannot be encoded is an error, never a downgrade.
        let (cryptogram, additional_auth_info) = match request.authentication_data.as_ref() {
            Some(authentication_data) => {
                let (cryptogram, additional) =
                    build_three_ds_objects(card, authentication_data, &auth.bin)?;
                (cryptogram, Some(additional))
            }
            None => (None, None),
        };

        Ok(Self {
            version: ORBITAL_VERSION.to_string(),
            trans_type: trans_type_for(request.capture_method)?.to_string(),
            merchant: JpmorganOrbitalMerchant {
                bin: auth.bin.clone(),
                merchant_id: auth.merchant_id.clone(),
                terminal_id: auth.terminal_id.clone(),
            },
            payment_instrument: JpmorganOrbitalPaymentInstrument {
                card: JpmorganOrbitalCard {
                    cc_account_num: card.card_number.clone(),
                    cc_exp,
                },
            },
            order: JpmorganOrbitalOrder {
                order_id: build_order_id(&common.connector_request_reference_id)?,
                // Currency is deliberately absent: Orbital derives it from the
                // Merchant ID setup and has no field to receive it.
                amount: build_amount(&request.money)?,
                industry_type: INDUSTRY_TYPE_ECOMMERCE.to_string(),
                retry_trace: build_retry_trace(&common.connector_request_reference_id),
            },
            cardholder_verification,
            cryptogram,
            additional_auth_info,
        })
    }
}

#[derive(Clone, Copy, Debug)]
enum JpmorganOrbitalAuthorizeOutcome {
    Approved,
    Failed,
    Unresolved,
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: JpmorganOrbital<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::JpmorganOrbital),
    flow: Authorize,
    source: JpmorganOrbitalAuthorizeOutcome,
    mapping: |status| {
        JpmorganOrbitalAuthorizeOutcome::Approved => success(Charged),
        JpmorganOrbitalAuthorizeOutcome::Failed => failure(Failure),
        JpmorganOrbitalAuthorizeOutcome::Unresolved => non_terminal(Unresolved),
    },
    runtime: {
        request: PaymentsAuthorizeData<T>,
        response: JpmorganOrbitalPaymentsResponse,
        source: |_common_data, _request, response, _http_status_code| {
            // All supported capture methods send AC. The transformer still validates
            // the capture method before returning an approved response.
            Ok(if response.is_success() {
                JpmorganOrbitalAuthorizeOutcome::Approved
            } else if response.failure_status() == AttemptStatus::Unresolved {
                JpmorganOrbitalAuthorizeOutcome::Unresolved
            } else {
                JpmorganOrbitalAuthorizeOutcome::Failed
            })
        },
    },
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<JpmorganOrbitalPaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<JpmorganOrbitalPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let retry_trace = build_retry_trace(
            &item
                .router_data
                .resource_common_data
                .connector_request_reference_id,
        );

        if !response.is_success() {
            return Ok(Self {
                response: Err(response.to_error_response(item.http_code)),
                resource_common_data: PaymentFlowData {
                    status: response.failure_status(),
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            });
        }

        // Derived from the request, never from the response — see `success_status`.
        let sent_trans_type =
            trans_type_for(item.router_data.request.capture_method).map_err(|_| {
                error_stack::report!(crate::utils::unexpected_response_fail(
                    item.http_code,
                    "jpmorganorbital: capture_method is not supported by this connector, so the \
                     transType that produced this response cannot be reconstructed",
                ))
            })?;

        let resource_id = match response.connector_transaction_id() {
            Some(tx_ref_num) => ResponseId::ConnectorTransactionId(tx_ref_num),
            None => ResponseId::NoResponseId,
        };

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id,
                // Orbital never redirects: 3DS is external passthrough and
                // `paymentsResponse` has no URL field of any kind.
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: response.connector_metadata(&retry_trace),
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: response.order_id(),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status: JpmorganOrbitalPaymentsResponse::success_status(sent_trans_type),
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
