//! gRPC ↔ domain type conversions for the gRPC server layer.

use domain_types::{
    errors::{IntegrationError, IntegrationErrorContext},
    utils::ForeignTryFrom,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};

/// The CVC-free counterpart of [`ProxyCardTokenData`], for an MIT against a card held in an
/// external vault.
///
/// A merchant initiated transaction has no cardholder present, so no CVC is collected and none
/// is templated into the connector request; the transaction authorizes on the network
/// transaction ID instead. Including a `card_cvc` key here would leave a `{{$card_cvc}}`
/// placeholder with nothing to substitute.
#[derive(Debug, serde::Serialize)]
struct ProxyCardNtiTokenData {
    card_number: Secret<String>,
    card_exp_month: Secret<String>,
    card_exp_year: Secret<String>,
}

/// Structured card payload serialized into the injector [`injector::TokenData`].
///
/// This mirrors the `CardTokenData` helper used by the payment Authorize flow so the
/// 3DS auth flows (pre/auth/post authenticate) build identical token data when the
/// request carries a vault-aliased card proxy.
#[derive(Debug, serde::Serialize)]
struct ProxyCardTokenData {
    card_number: Secret<String>,
    card_cvc: Secret<String>,
    card_exp_month: Secret<String>,
    card_exp_year: Secret<String>,
}

/// Newtype over the injector's (foreign) [`injector::TokenData`] so the local
/// [`ForeignTryFrom`] trait can be implemented for it (orphan rule). Used by the 3DS
/// auth flows to build injector token data from a gRPC card proxy, mirroring the
/// Authorize flow's private `ToTokenData` conversion. The resulting token data carries
/// the vault token values (card number alias, cvc, expiry) that the external-services
/// injector substitutes into the connector request template when `token_data` is `Some`.
pub struct InjectorTokenData(pub injector::TokenData);

#[derive(serde::Serialize)]
struct PayoutProxyCardTokenData {
    card_number: Secret<String>,
    card_exp_month: Secret<String>,
    card_exp_year: Secret<String>,
}

impl ForeignTryFrom<&grpc_api_types::payouts::CardProxyPayout> for InjectorTokenData {
    type Error = IntegrationError;

    fn foreign_try_from(
        card: &grpc_api_types::payouts::CardProxyPayout,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        use domain_types::payouts::types::required_proxy_card_field;

        let card_data = PayoutProxyCardTokenData {
            card_number: required_proxy_card_field(
                card.card_number.clone(),
                "payout_method_data.card_proxy.card_number",
            )?,
            card_exp_month: required_proxy_card_field(
                card.card_exp_month.clone(),
                "payout_method_data.card_proxy.card_exp_month",
            )?,
            card_exp_year: required_proxy_card_field(
                card.card_exp_year.clone(),
                "payout_method_data.card_proxy.card_exp_year",
            )?,
        };
        let card_json = serde_json::to_value(card_data).change_context(
            IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Failed to serialize CardProxy aliases for vault injection".to_owned(),
                    ),
                    suggested_action: Some(
                        "Verify that all CardProxy alias fields contain valid strings".to_owned(),
                    ),
                    doc_url: None,
                },
            },
        )?;
        Ok(Self(injector::TokenData {
            specific_token_data: common_utils::SecretSerdeValue::new(card_json),
        }))
    }
}

impl ForeignTryFrom<&grpc_api_types::payments::ProxyCardDetails> for InjectorTokenData {
    type Error = IntegrationError;

    fn foreign_try_from(
        proxy_card_details: &grpc_api_types::payments::ProxyCardDetails,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let card_data = ProxyCardTokenData {
            card_number: Secret::new(
                proxy_card_details
                    .card_number
                    .as_ref()
                    .map(|cn| cn.peek().to_owned())
                    .filter(|cn| !cn.is_empty())
                    .ok_or_else(|| {
                        error_stack::report!(IntegrationError::MissingRequiredField {
                            field_name: "card_number",
                            context: Default::default(),
                        })
                    })?,
            ),
            card_cvc: Secret::new(
                proxy_card_details
                    .card_cvc
                    .as_ref()
                    .map(|cvc| cvc.clone().expose().to_string())
                    .filter(|cvc| !cvc.is_empty())
                    .ok_or_else(|| {
                        error_stack::report!(IntegrationError::MissingRequiredField {
                            field_name: "card_cvc",
                            context: Default::default(),
                        })
                    })?,
            ),
            card_exp_month: Secret::new(
                proxy_card_details
                    .card_exp_month
                    .as_ref()
                    .map(|em| em.clone().expose().to_string())
                    .filter(|em| !em.is_empty())
                    .ok_or_else(|| {
                        error_stack::report!(IntegrationError::MissingRequiredField {
                            field_name: "card_exp_month",
                            context: Default::default(),
                        })
                    })?,
            ),
            card_exp_year: Secret::new(
                proxy_card_details
                    .card_exp_year
                    .as_ref()
                    .map(|ey| ey.clone().expose().to_string())
                    .filter(|ey| !ey.is_empty())
                    .ok_or_else(|| {
                        error_stack::report!(IntegrationError::MissingRequiredField {
                            field_name: "card_exp_year",
                            context: Default::default(),
                        })
                    })?,
            ),
        };

        let card_json = serde_json::to_value(card_data).change_context(
            IntegrationError::RequestEncodingFailed {
                context: Default::default(),
            },
        )?;

        Ok(Self(injector::TokenData {
            specific_token_data: common_utils::SecretSerdeValue::new(card_json),
        }))
    }
}

impl ForeignTryFrom<&grpc_api_types::payments::ProxyCardDetailsForNetworkTransactionId>
    for InjectorTokenData
{
    type Error = IntegrationError;

    fn foreign_try_from(
        proxy_card_details: &grpc_api_types::payments::ProxyCardDetailsForNetworkTransactionId,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let required = |value: Option<String>, field_name: &'static str| {
            value
                .filter(|value| !value.is_empty())
                .map(Secret::new)
                .ok_or_else(|| {
                    error_stack::report!(IntegrationError::MissingRequiredField {
                        field_name,
                        context: IntegrationErrorContext {
                            suggested_action: Some(format!(
                                "{field_name} is required for a vault-aliased card MIT with a network transaction id"
                            )),
                            ..Default::default()
                        },
                    })
                })
        };

        let card_data = ProxyCardNtiTokenData {
            card_number: required(
                proxy_card_details
                    .card_number
                    .as_ref()
                    .map(|card_number| card_number.peek().to_owned()),
                "payment_method.proxy_card_details_for_network_transaction_id.card_number",
            )?,
            card_exp_month: required(
                proxy_card_details
                    .card_exp_month
                    .as_ref()
                    .map(|exp_month| exp_month.clone().expose().to_string()),
                "payment_method.proxy_card_details_for_network_transaction_id.card_exp_month",
            )?,
            card_exp_year: required(
                proxy_card_details
                    .card_exp_year
                    .as_ref()
                    .map(|exp_year| exp_year.clone().expose().to_string()),
                "payment_method.proxy_card_details_for_network_transaction_id.card_exp_year",
            )?,
        };

        let card_json = serde_json::to_value(card_data).change_context(
            IntegrationError::RequestEncodingFailed {
                context: Default::default(),
            },
        )?;

        Ok(Self(injector::TokenData {
            specific_token_data: common_utils::SecretSerdeValue::new(card_json),
        }))
    }
}

/// Vault tokens keyed by the placeholder names in a vault-held wallet's connector request. A proxy
/// vault (VGS) swaps each `{{$field}}` for its alias; the Hyperswitch vault reads the single
/// retrieval token from `card_number` (injector `HyperswitchVaultProxyRequest::try_from_injector_request`).
/// Both wallets serialize to the same placeholder keys, so the vault contract does not depend on
/// the wallet.
#[derive(Debug, serde::Serialize)]
#[serde(untagged)]
enum WalletProxyTokenData {
    ApplePay(WalletProxyApplePayTokenData),
    GooglePay(WalletProxyGooglePayTokenData),
}

#[derive(Debug, serde::Serialize)]
struct WalletProxyApplePayTokenData {
    card_number: Secret<String>,
    application_primary_account_number: Secret<String>,
    #[serde(rename = "expiry_month")]
    application_expiration_month: Secret<String>,
    #[serde(rename = "expiry_year")]
    application_expiration_year: Secret<String>,
    #[serde(rename = "cryptogram")]
    online_payment_cryptogram: Secret<String>,
    #[serde(rename = "eci", skip_serializing_if = "Option::is_none")]
    eci_indicator: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    device_manufacturer_identifier: Option<Secret<String>>,
}

#[derive(Debug, serde::Serialize)]
struct WalletProxyGooglePayTokenData {
    card_number: Secret<String>,
    application_primary_account_number: Secret<String>,
    #[serde(rename = "expiry_month")]
    card_exp_month: Secret<String>,
    #[serde(rename = "expiry_year")]
    card_exp_year: Secret<String>,
    /// Absent for a PAN_ONLY token, which carries no cryptogram
    #[serde(skip_serializing_if = "Option::is_none")]
    cryptogram: Option<Secret<String>>,
    #[serde(rename = "eci", skip_serializing_if = "Option::is_none")]
    eci_indicator: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    auth_method: Option<Secret<String>>,
}

impl ForeignTryFrom<&grpc_api_types::payments::WalletProxyDetails> for InjectorTokenData {
    type Error = IntegrationError;

    fn foreign_try_from(
        details: &grpc_api_types::payments::WalletProxyDetails,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let required_token =
            |token: Option<&Secret<String>>,
             field_name: &'static str|
             -> Result<Secret<String>, error_stack::Report<IntegrationError>> {
                token
                    .filter(|token| !token.peek().is_empty())
                    .cloned()
                    .ok_or_else(|| {
                        error_stack::report!(IntegrationError::MissingRequiredField {
                            field_name,
                            context: IntegrationErrorContext {
                                additional_context: Some(
                                    "The value is absent or empty, so the vault proxy has no token to substitute"
                                        .to_string(),
                                ),
                                suggested_action: Some(format!(
                                    "Send the vault token for {field_name} in the wallet proxy details"
                                )),
                                ..Default::default()
                            },
                        })
                    })
            };
        let optional_token = |token: Option<&Secret<String>>| {
            token.filter(|token| !token.peek().is_empty()).cloned()
        };
        let token_data = match details.wallet.as_ref() {
            Some(grpc_api_types::payments::wallet_proxy_details::Wallet::ApplePay(apple_pay)) => {
                let application_primary_account_number = required_token(
                    apple_pay.application_primary_account_number.as_ref(),
                    "wallet_proxy.apple_pay.application_primary_account_number",
                )?;
                WalletProxyTokenData::ApplePay(WalletProxyApplePayTokenData {
                    card_number: application_primary_account_number.clone(),
                    application_primary_account_number,
                    application_expiration_month: required_token(
                        apple_pay.application_expiration_month.as_ref(),
                        "wallet_proxy.apple_pay.application_expiration_month",
                    )?,
                    application_expiration_year: required_token(
                        apple_pay.application_expiration_year.as_ref(),
                        "wallet_proxy.apple_pay.application_expiration_year",
                    )?,
                    online_payment_cryptogram: required_token(
                        apple_pay.online_payment_cryptogram.as_ref(),
                        "wallet_proxy.apple_pay.online_payment_cryptogram",
                    )?,
                    eci_indicator: optional_token(apple_pay.eci_indicator.as_ref()),
                    device_manufacturer_identifier: optional_token(
                        apple_pay.device_manufacturer_identifier.as_ref(),
                    ),
                })
            }
            Some(grpc_api_types::payments::wallet_proxy_details::Wallet::GooglePay(google_pay)) => {
                let application_primary_account_number = required_token(
                    google_pay.application_primary_account_number.as_ref(),
                    "wallet_proxy.google_pay.application_primary_account_number",
                )?;
                WalletProxyTokenData::GooglePay(WalletProxyGooglePayTokenData {
                    card_number: application_primary_account_number.clone(),
                    application_primary_account_number,
                    card_exp_month: required_token(
                        google_pay.card_exp_month.as_ref(),
                        "wallet_proxy.google_pay.card_exp_month",
                    )?,
                    card_exp_year: required_token(
                        google_pay.card_exp_year.as_ref(),
                        "wallet_proxy.google_pay.card_exp_year",
                    )?,
                    cryptogram: optional_token(google_pay.cryptogram.as_ref()),
                    eci_indicator: optional_token(google_pay.eci_indicator.as_ref()),
                    auth_method: optional_token(google_pay.auth_method.as_ref()),
                })
            }
            None => Err(error_stack::report!(
                IntegrationError::MissingRequiredField {
                    field_name: "wallet_proxy.wallet",
                    context: IntegrationErrorContext {
                        additional_context: Some("No wallet is set in wallet_proxy".to_string()),
                        suggested_action: Some(
                            "Set wallet_proxy.apple_pay or wallet_proxy.google_pay".to_string(),
                        ),
                        ..Default::default()
                    },
                }
            ))?,
        };

        let token_json = serde_json::to_value(token_data).map_err(|err| {
            error_stack::Report::new(err).change_context(IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Failed to serialize the wallet proxy token data into injector token data"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })
        })?;

        Ok(Self(injector::TokenData {
            specific_token_data: common_utils::SecretSerdeValue::new(token_json),
        }))
    }
}
