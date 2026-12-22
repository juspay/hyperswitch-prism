use super::*;

#[derive(Debug, Clone, Copy, strum::EnumString)]
enum WorldpayXmlCardClass {
    C,
    D,
    H,
    P,
    R,
}

impl WorldpayXmlCardClass {
    fn as_card_type(self) -> common_enums::CardType {
        match self {
            Self::C => common_enums::CardType::Credit,
            Self::D => common_enums::CardType::Debit,
            Self::H => common_enums::CardType::ChargeCard,
            Self::P => common_enums::CardType::Prepaid,
            Self::R => common_enums::CardType::Debit,
        }
    }

    fn as_funding_source(self) -> common_enums::FundingSource {
        match self {
            Self::C => common_enums::FundingSource::Credit,
            Self::D => common_enums::FundingSource::Debit,
            Self::H => common_enums::FundingSource::ChargeCard,
            Self::P => common_enums::FundingSource::Prepaid,
            Self::R => common_enums::FundingSource::DeferredDebit,
        }
    }
}

#[derive(Debug, Clone, Copy, strum::EnumString)]
enum WorldpayXmlProductType {
    #[strum(serialize = "CN")]
    Consumer,
    #[strum(serialize = "CP")]
    Commercial,
}

impl WorldpayXmlProductType {
    fn as_card_segment_type(self) -> common_enums::CardSegmentType {
        match self {
            Self::Consumer => common_enums::CardSegmentType::Consumer,
            Self::Commercial => common_enums::CardSegmentType::Commercial,
        }
    }
}

/// The `<paymentMethod>` scheme codes Worldpay returns in an order status reply. Each code is
/// matched whole because `EFTPOS_AU-SSL` and commercial scheme codes contain underscores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::EnumString)]
enum WorldpayXmlPaymentMethodCode {
    #[strum(serialize = "CARD-SSL")]
    AnyCard,
    #[strum(serialize = "AMEX-SSL")]
    Amex,
    #[strum(serialize = "VISA-SSL")]
    Visa,
    #[strum(serialize = "ECMC-SSL")]
    Ecmc,
    #[strum(serialize = "AIRPLUS-SSL")]
    AirPlus,
    #[strum(serialize = "AURORE-SSL")]
    Aurore,
    #[strum(serialize = "CB-SSL")]
    CarteBancaire,
    #[strum(serialize = "DINERS-SSL")]
    Diners,
    #[strum(serialize = "DISCOVER-SSL")]
    Discover,
    #[strum(serialize = "EFTPOS_AU-SSL")]
    EftposAu,
    #[strum(serialize = "GECAPITAL-SSL")]
    GeCapital,
    #[strum(serialize = "MAESTRO-SSL")]
    Maestro,
    #[strum(serialize = "JCB-SSL")]
    Jcb,
    #[strum(serialize = "UATP-SSL")]
    Uatp,
    #[strum(serialize = "UNIONPAY-SSL")]
    UnionPay,
    #[strum(serialize = "VISA_CREDIT-SSL")]
    VisaCredit,
    #[strum(serialize = "VISA_DEBIT-SSL")]
    VisaDebit,
    #[strum(serialize = "VISA_COMMERCIAL_CREDIT-SSL")]
    VisaCommercialCredit,
    #[strum(serialize = "VISA_COMMERCIAL_DEBIT-SSL")]
    VisaCommercialDebit,
    #[strum(serialize = "VISA_ELECTRON-SSL")]
    VisaElectron,
    #[strum(serialize = "ECMC_CREDIT-SSL")]
    EcmcCredit,
    #[strum(serialize = "ECMC_DEBIT-SSL")]
    EcmcDebit,
    #[strum(serialize = "ECMC_COMMERCIAL_CREDIT-SSL")]
    EcmcCommercialCredit,
    #[strum(serialize = "ECMC_COMMERCIAL_DEBIT-SSL")]
    EcmcCommercialDebit,
}

impl WorldpayXmlPaymentMethodCode {
    /// Only the Visa and Mastercard credit/debit codes name the card type; it is the fallback for
    /// replies without `<cardBin>`, which Worldpay returns only with extended BIN data enabled.
    fn card_type(self) -> Option<common_enums::CardType> {
        match self {
            Self::VisaCredit
            | Self::VisaCommercialCredit
            | Self::EcmcCredit
            | Self::EcmcCommercialCredit => Some(common_enums::CardType::Credit),
            Self::VisaDebit
            | Self::VisaCommercialDebit
            | Self::EcmcDebit
            | Self::EcmcCommercialDebit => Some(common_enums::CardType::Debit),
            Self::AnyCard
            | Self::Amex
            | Self::Visa
            | Self::Ecmc
            | Self::AirPlus
            | Self::Aurore
            | Self::CarteBancaire
            | Self::Diners
            | Self::Discover
            | Self::EftposAu
            | Self::GeCapital
            | Self::Maestro
            | Self::Jcb
            | Self::Uatp
            | Self::UnionPay
            | Self::VisaElectron => None,
        }
    }

    /// The scheme code supplies the network; the other BIN attributes come from `<cardBin>`.
    fn card_network(self) -> Option<common_enums::CardNetwork> {
        match self {
            Self::Amex => Some(common_enums::CardNetwork::AmericanExpress),
            Self::Visa
            | Self::VisaCredit
            | Self::VisaDebit
            | Self::VisaCommercialCredit
            | Self::VisaCommercialDebit
            | Self::VisaElectron => Some(common_enums::CardNetwork::Visa),
            Self::Ecmc
            | Self::EcmcCredit
            | Self::EcmcDebit
            | Self::EcmcCommercialCredit
            | Self::EcmcCommercialDebit => Some(common_enums::CardNetwork::Mastercard),
            Self::CarteBancaire => Some(common_enums::CardNetwork::CartesBancaires),
            Self::Diners => Some(common_enums::CardNetwork::DinersClub),
            Self::Discover => Some(common_enums::CardNetwork::Discover),
            Self::Jcb => Some(common_enums::CardNetwork::JCB),
            Self::UnionPay => Some(common_enums::CardNetwork::UnionPay),
            Self::Maestro => Some(common_enums::CardNetwork::Maestro),
            Self::AirPlus => Some(common_enums::CardNetwork::AirPlus),
            Self::Aurore => Some(common_enums::CardNetwork::Aurore),
            Self::EftposAu => Some(common_enums::CardNetwork::EftposAustralia),
            Self::GeCapital => Some(common_enums::CardNetwork::GeCapital),
            Self::Uatp => Some(common_enums::CardNetwork::Uatp),
            // Worldpay's "card type not known", so there is no scheme to report.
            Self::AnyCard => None,
        }
    }
}

pub(in crate::connectors::worldpayxml) fn get_worldpayxml_connector_response(
    payment: &responses::WorldpayxmlPayment,
    token: Option<&responses::WorldpayxmlToken>,
    payment_method_type: Option<common_enums::PaymentMethodType>,
) -> Option<ConnectorResponseData> {
    let auth_code = payment
        .authorisation_id
        .as_ref()
        .and_then(|auth_id| auth_id.id.clone());

    let card_bin = payment.card_bin.as_ref();
    let issuer_name = card_bin.and_then(|card_bin| card_bin.issuer_name.clone());
    let issuer_country = card_bin
        .and_then(|card_bin| card_bin.issuer_country_code.as_deref())
        .and_then(utils::parse_country_code);
    // Wallet replies can also carry issuer details outside the extended BIN metadata.
    let (issuer_name, issuer_country) = match payment_method_type {
        Some(
            common_enums::PaymentMethodType::GooglePay | common_enums::PaymentMethodType::ApplePay,
        ) => (
            issuer_name.or_else(|| payment.issuer_name.clone()),
            issuer_country.or_else(|| {
                payment
                    .issuer_country_code
                    .as_deref()
                    .and_then(utils::parse_country_code)
            }),
        ),
        _ => (issuer_name, issuer_country),
    };
    let card_subtype = token
        .and_then(|token| token.payment_instrument.as_ref())
        .and_then(|instrument| instrument.emvco_token_details.as_ref())
        .and_then(|details| details.derived.as_ref())
        .and_then(|derived| derived.card_sub_brand.clone());
    let card_class = card_bin
        .and_then(|card_bin| card_bin.card_class.as_deref())
        .and_then(utils::parse_or_log_unrecognised::<WorldpayXmlCardClass>);
    let payment_method_code = payment
        .payment_method
        .as_deref()
        .and_then(utils::parse_or_log_unrecognised::<WorldpayXmlPaymentMethodCode>);
    let card_type = card_class
        .map(WorldpayXmlCardClass::as_card_type)
        .or_else(|| payment_method_code.and_then(WorldpayXmlPaymentMethodCode::card_type));
    let funding_source = card_class.map(WorldpayXmlCardClass::as_funding_source);
    let card_segment_type = card_bin
        .and_then(|card_bin| card_bin.product_type.as_deref())
        .and_then(utils::parse_or_log_unrecognised::<WorldpayXmlProductType>)
        .map(WorldpayXmlProductType::as_card_segment_type);

    let additional_payment_method_data = match payment_method_type {
        Some(common_enums::PaymentMethodType::GooglePay) => {
            AdditionalPaymentMethodConnectorResponse::GooglePay {
                auth_code,
                payment_checks: None,
                // No confirmed source distinguishes device PAN and underlying-card BINs here.
                device_pan_bin: None,
                card_bin: None,
                card_subtype,
                card_segment_type,
                funding_source,
                card_type,
                issuer_name,
                issuer_country,
            }
        }
        Some(common_enums::PaymentMethodType::ApplePay) => {
            AdditionalPaymentMethodConnectorResponse::ApplePay {
                auth_code,
                payment_checks: None,
                // No confirmed source distinguishes device PAN and underlying-card BINs here.
                device_pan_bin: None,
                card_bin: None,
                card_subtype,
                card_segment_type,
                funding_source,
                issuer_name,
                issuer_country,
            }
        }
        _ => {
            let processor_card_network =
                payment_method_code.and_then(WorldpayXmlPaymentMethodCode::card_network);

            AdditionalPaymentMethodConnectorResponse::Card {
                authentication_data: None,
                payment_checks: None,
                card_network: None,
                domestic_network: None,
                auth_code,
                processor_card_network,
                card_type,
                funding_source,
                card_segment_type,
                card_subtype,
                issuer_name,
                issuer_country,
            }
        }
    };

    Some(ConnectorResponseData::with_additional_payment_method_data(
        additional_payment_method_data,
    ))
}

pub(super) const API_VERSION: &str = "1.4";
const WORLDPAYXML_SUPPORTED_3DS_MAJOR_VERSION: u64 = 2;

/// `captureDelay` value that leaves the order uncaptured, for manual capture.
pub(super) const CAPTURE_DELAY_MANUAL: &str = "OFF";
pub(super) const CAPTURE_DELAY_AUTOMATIC: &str = "0";

#[derive(Debug, Clone)]
pub struct WorldpayxmlAuthType {
    pub api_username: Secret<String>,
    pub api_password: Secret<String>,
    pub merchant_code: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for WorldpayxmlAuthType {
    type Error = Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Worldpayxml {
                api_username,
                api_password,
                merchant_code,
                ..
            } => Ok(Self {
                api_username: api_username.to_owned(),
                api_password: api_password.to_owned(),
                merchant_code: merchant_code.to_owned(),
            }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            }
            .into()),
        }
    }
}

// Helper function to get currency exponent

pub(super) const DEFAULT_PAYMENT_DESCRIPTION: &str = "Payment";

pub(super) fn get_worldpayxml_info_3d_secure(
    authentication_data: Option<&domain_types::router_request_types::AuthenticationData>,
) -> Result<Option<requests::WorldpayxmlExternalInfo3DSecure>, Report<IntegrationError>> {
    let Some(authentication_data) = authentication_data else {
        return Ok(None);
    };

    let has_external_authentication_result = authentication_data.ds_trans_id.is_some()
        || authentication_data.cavv.is_some()
        || authentication_data.eci.is_some()
        || authentication_data.trans_status.is_some();

    let Some(message_version) = authentication_data.message_version.as_ref() else {
        // AuthenticationData can also carry non-3DS-result metadata (for example, an exemption).
        // Since Worldpay exemption mapping is intentionally out of scope, omit that metadata.
        if !has_external_authentication_result {
            return Ok(None);
        }

        return Err(IntegrationError::MissingRequiredField {
            field_name: "authentication_data.message_version",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "Worldpay XML needs the 3DS protocol version to submit externally authenticated payment data."
                        .to_string(),
                ),
                suggested_action: Some(
                    "Pass the external authentication result with a 2.x message_version."
                        .to_string(),
                ),
                ..Default::default()
            },
        }
        .into());
    };

    if message_version.get_major() != WORLDPAYXML_SUPPORTED_3DS_MAJOR_VERSION {
        return Err(IntegrationError::FlowNotSupported {
            flow: format!("External 3DS {} authorization", message_version),
            connector: "worldpayxml".to_string(),
            context: IntegrationErrorContext {
                additional_context: Some(
                    "The Worldpay XML external-authentication mapping implemented by this connector supports only 3DS2 results."
                        .to_string(),
                ),
                suggested_action: Some(
                    "Pass a completed 3DS2 authentication result with a 2.x message_version."
                        .to_string(),
                ),
                ..Default::default()
            },
        }
        .into());
    }

    if authentication_data
        .eci
        .as_ref()
        .is_some_and(|eci| eci.len() != 2 || !eci.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return Err(IntegrationError::InvalidDataFormat {
            field_name: "authentication_data.eci",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "Worldpay XML expects ECI as exactly two ASCII digits (for example, 05)."
                        .to_string(),
                ),
                suggested_action: Some(
                    "Pass the scheme-provided numeric ECI instead of a semantic authentication status."
                        .to_string(),
                ),
                ..Default::default()
            },
        }
        .into());
    }

    Ok(Some(requests::WorldpayxmlExternalInfo3DSecure {
        three_ds_version: message_version.to_string(),
        ds_transaction_id: authentication_data.ds_trans_id.clone(),
        cavv: authentication_data.cavv.clone(),
        eci: authentication_data.eci.clone(),
        transaction_status: authentication_data
            .trans_status
            .as_ref()
            .map(requests::WorldpayxmlTransactionStatus::from),
    }))
}

// Helper function to get payment method XML element
pub(super) fn get_worldpayxml_payment_method<T>(
    payment_method_data: &PaymentMethodData<T>,
    card: &Card<T>,
    resource_common_data: &PaymentFlowData,
) -> Result<requests::WorldpayxmlPaymentMethod, Report<IntegrationError>>
where
    T: PaymentMethodDataTypes,
{
    match payment_method_data {
        PaymentMethodData::Card(_) => {
            let formatted_year = utils::pad_expiry_year_to_four_digits(&card.card_exp_year);

            let card_holder_name = resource_common_data
                .get_card_holder_name(card.card_holder_name.as_ref())
                .map(utils::normalize_cardholder_name)?;

            let card_data = requests::WorldpayxmlCard {
                card_number: Secret::new(card.card_number.peek().to_string()),
                expiry_date: requests::WorldpayxmlExpiryDate {
                    date: requests::WorldpayxmlDate {
                        month: card.card_exp_month.clone(),
                        year: formatted_year,
                    },
                },
                card_holder_name: Some(card_holder_name),
                cvc: Some(card.card_cvc.clone()),
            };

            match card.card_network.as_ref() {
                Some(network) => match network {
                    common_enums::CardNetwork::Visa => {
                        Ok(requests::WorldpayxmlPaymentMethod::Visa(card_data))
                    }
                    common_enums::CardNetwork::Mastercard => {
                        Ok(requests::WorldpayxmlPaymentMethod::Ecmc(card_data))
                    }
                    _ => Ok(requests::WorldpayxmlPaymentMethod::Card(card_data)),
                },
                None => Ok(requests::WorldpayxmlPaymentMethod::Card(card_data)),
            }
        }
        _ => Err(IntegrationError::NotSupported {
            message: "Selected payment method".to_string(),
            connector: "worldpayxml",
            context: Default::default(),
        }
        .into()),
    }
}

/// Builds the Worldpay payment method element for an Apple Pay or Google Pay wallet.
///
/// Wallet data that arrives already decrypted goes over `EMVCO_TOKEN-SSL` as a network token
/// (PAN + cryptogram), which is the only shape Worldpay will register against a stored-credential
/// agreement. Data that arrives still encrypted — the connector decryption flow, where Worldpay
/// decrypts at its end — is forwarded on the wallet-specific element instead.
///
/// `customer_name` is only carried on the Google Pay elements; Apple Pay's decrypted token has no
/// cardholder name associated with it, matching how hyperswitch builds these requests.
pub(super) fn get_worldpayxml_wallet_payment_method(
    wallet_data: &WalletData,
    customer_name: Option<Secret<String>>,
) -> Result<requests::WorldpayxmlPaymentMethod, Report<IntegrationError>> {
    match wallet_data {
        WalletData::ApplePay(apple_pay_data) => {
            match apple_pay_data
                .payment_data
                .get_decrypted_apple_pay_payment_data_optional()
            {
                Some(decrypt_data) => Ok(requests::WorldpayxmlPaymentMethod::EmvcoToken(
                    requests::WorldpayxmlEmvcoTokenData {
                        token_type: requests::WorldpayxmlEmvcoTokenType::Applepay,
                        token_number: Secret::new(
                            decrypt_data
                                .application_primary_account_number
                                .peek()
                                .to_string(),
                        ),
                        expiry_date: requests::WorldpayxmlExpiryDate {
                            date: requests::WorldpayxmlDate {
                                month: decrypt_data.get_expiry_month(),
                                year: decrypt_data.get_four_digit_expiry_year(),
                            },
                        },
                        card_holder_name: None,
                        cryptogram: Some(
                            decrypt_data.payment_data.online_payment_cryptogram.clone(),
                        ),
                        eci_indicator: decrypt_data.payment_data.eci_indicator.clone(),
                    },
                )),
                None => {
                    let encrypted_data = apple_pay_data
                        .payment_data
                        .get_encrypted_apple_pay_payment_data_mandatory()
                        .change_context(IntegrationError::MissingRequiredField {
                            field_name: "apple_pay_encrypted_data",
                            context: IntegrationErrorContext {
                                additional_context: Some(
                                    "The Apple Pay payload carried neither decrypted token data \
                                     nor an encrypted payment token."
                                        .to_string(),
                                ),
                                suggested_action: Some(
                                    "Send the PKPaymentToken's paymentData, or decrypt the token \
                                     before forwarding it."
                                        .to_string(),
                                ),
                                ..Default::default()
                            },
                        })?;

                    let decoded_data = BASE64_STANDARD_ENGINE
                        .decode(encrypted_data)
                        .change_context(IntegrationError::InvalidDataFormat {
                            field_name: "apple_pay_encrypted_data",
                            context: IntegrationErrorContext {
                                additional_context: Some(
                                    "The Apple Pay payment token is not valid base64.".to_string(),
                                ),
                                suggested_action: Some(
                                    "Forward the wallet payload exactly as the Apple Pay SDK \
                                     produced it."
                                        .to_string(),
                                ),
                                ..Default::default()
                            },
                        })?;

                    let apple_pay_token: requests::WorldpayxmlApplePayData =
                        serde_json::from_slice(&decoded_data).change_context(
                            IntegrationError::InvalidDataFormat {
                                field_name: "apple_pay_token_json",
                                context: IntegrationErrorContext {
                                    additional_context: Some("The decoded Apple Pay payment token is not the JSON envelope Worldpay expects (header, signature, version, data).".to_string()),
                                    suggested_action: Some("Forward the wallet payload exactly as the Apple Pay SDK produced it.".to_string()),
                                    ..Default::default()
                                },
                            },
                        )?;

                    Ok(requests::WorldpayxmlPaymentMethod::ApplePay(
                        apple_pay_token,
                    ))
                }
            }
        }
        WalletData::GooglePay(google_pay_data) => match &google_pay_data.tokenization_data {
            GpayTokenizationData::Decrypted(decrypt_data) => {
                let expiry_date = requests::WorldpayxmlExpiryDate {
                    date: requests::WorldpayxmlDate {
                        month: decrypt_data.card_exp_month.clone(),
                        year: decrypt_data.get_four_digit_expiry_year().change_context(
                            IntegrationError::MissingRequiredField {
                                field_name: "google_pay_decrypted_data.card_exp_year",
                                context: IntegrationErrorContext {
                                    additional_context: Some("The decrypted Google Pay expiry year could not be widened to four digits.".to_string()),
                                    suggested_action: Some("Check the expiry year on the decrypted token.".to_string()),
                                    ..Default::default()
                                },
                            },
                        )?,
                    },
                };

                match &decrypt_data.cryptogram {
                    Some(cryptogram) => Ok(requests::WorldpayxmlPaymentMethod::EmvcoToken(
                        requests::WorldpayxmlEmvcoTokenData {
                            token_type: requests::WorldpayxmlEmvcoTokenType::Googlepay,
                            token_number: Secret::new(
                                decrypt_data
                                    .application_primary_account_number
                                    .peek()
                                    .to_string(),
                            ),
                            expiry_date,
                            card_holder_name: customer_name.clone(),
                            cryptogram: Some(cryptogram.clone()),
                            eci_indicator: decrypt_data.eci_indicator.clone(),
                        },
                    )),
                    // No cryptogram: nothing token-specific left, so send the PAN as a card.
                    None => Ok(requests::WorldpayxmlPaymentMethod::Card(
                        requests::WorldpayxmlCard {
                            card_number: Secret::new(
                                decrypt_data
                                    .application_primary_account_number
                                    .peek()
                                    .to_string(),
                            ),
                            expiry_date,
                            card_holder_name: customer_name.clone(),
                            cvc: None,
                        },
                    )),
                }
            }
            GpayTokenizationData::Encrypted(encrypted_token) => {
                let parsed_token: requests::WorldpayxmlGooglePayData = serde_json::from_str(
                    &encrypted_token.token,
                )
                .change_context(IntegrationError::InvalidDataFormat {
                    field_name: "google_pay_token_json",
                    context: IntegrationErrorContext {
                        additional_context: Some("The Google Pay token is not the JSON envelope Worldpay expects (protocolVersion, signature, signedMessage).".to_string()),
                        suggested_action: Some("Forward the wallet payload exactly as the Google Pay SDK produced it.".to_string()),
                        ..Default::default()
                    },
                })?;

                Ok(requests::WorldpayxmlPaymentMethod::PayWithGoogle(
                    parsed_token,
                ))
            }
        },
        _ => Err(IntegrationError::NotSupported {
            message: "Selected wallet".to_string(),
            connector: "worldpayxml",
            context: Default::default(),
        }
        .into()),
    }
}

/// Builds the payment method element for a vault-held Apple Pay / Google Pay. Every value is a
/// vault placeholder (in element text or the expiry date attributes) that the vault proxy fills
/// with the account number, expiry (MM, YYYY), cryptogram and ECI before the request reaches
/// Worldpay. A wallet with a cryptogram is an `EMVCO_TOKEN-SSL`, with `eciIndicator` only when the
/// payment carries an ECI token. A Google Pay `PAN_ONLY` token has no cryptogram, so its funding
/// PAN goes as a `CARD-SSL`, as for a `PAN_ONLY` token decrypted outside the vault.
pub(crate) fn get_worldpayxml_wallet_proxy_payment_method(
    wallet_proxy: &WalletProxyData,
    customer_name: Option<Secret<String>>,
) -> requests::WorldpayxmlPaymentMethod {
    let expiry_date = requests::WorldpayxmlExpiryDate {
        date: requests::WorldpayxmlDate {
            month: wallet_proxy.get_expiry_month().clone(),
            year: wallet_proxy.get_expiry_year().clone(),
        },
    };
    match wallet_proxy.get_cryptogram() {
        Some(cryptogram) => {
            requests::WorldpayxmlPaymentMethod::EmvcoToken(requests::WorldpayxmlEmvcoTokenData {
                token_type: match wallet_proxy {
                    WalletProxyData::ApplePay(_) => requests::WorldpayxmlEmvcoTokenType::Applepay,
                    WalletProxyData::GooglePay(_) => requests::WorldpayxmlEmvcoTokenType::Googlepay,
                },
                token_number: wallet_proxy
                    .get_application_primary_account_number()
                    .clone(),
                expiry_date,
                card_holder_name: None,
                cryptogram: Some(cryptogram.clone()),
                eci_indicator: wallet_proxy
                    .get_eci_indicator()
                    .map(|eci| eci.peek().clone()),
            })
        }
        None => requests::WorldpayxmlPaymentMethod::Card(requests::WorldpayxmlCard {
            card_number: wallet_proxy
                .get_application_primary_account_number()
                .clone(),
            expiry_date,
            card_holder_name: customer_name,
            cvc: None,
        }),
    }
}

/// Number of decimal places Worldpay expects for the order currency.
pub(super) fn get_worldpayxml_exponent(
    currency: common_enums::Currency,
) -> Result<String, Report<IntegrationError>> {
    currency
        .number_of_digits_after_decimal_point()
        .map(|digits| digits.to_string())
        .map_err(|err| {
            IntegrationError::InvalidDataFormat {
                field_name: "currency",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Use an ISO 4217 currency Worldpay accepts (e.g. GBP, USD, EUR)."
                            .to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(format!(
                        "Currency {currency:?} has no known minor-unit exponent: {err}"
                    )),
                },
            }
            .into()
        })
}

pub(super) fn get_worldpayxml_billing_address(
    resource_common_data: &PaymentFlowData,
) -> Option<requests::WorldpayxmlBillingAddress> {
    let billing = resource_common_data.address.get_payment_billing()?;
    let telephone_number = billing.phone.as_ref().and_then(|phone| {
        phone
            .get_number_with_country_code()
            .or_else(|_| phone.get_number())
            .ok()
    });
    let addr = billing.address.as_ref()?;

    let address1 = addr.get_optional_line1()?;
    let postal_code = addr.get_optional_zip()?;
    let city = addr.get_optional_city()?.expose();
    let country_code = addr.get_optional_country()?;

    Some(requests::WorldpayxmlBillingAddress {
        address: requests::WorldpayxmlAddress {
            first_name: addr.get_optional_first_name(),
            last_name: addr.get_optional_last_name(),
            address1,
            address2: addr.get_optional_line2(),
            address3: addr.line3.clone(),
            postal_code,
            city,
            state: addr.get_optional_state(),
            country_code,
            telephone_number,
        },
    })
}

/// Resolves the `authenticatedShopperID` Worldpay ties shopper-scoped tokens to.
///
/// Requests that create or spend such a token cannot work without it, so those callers pass
/// `is_required` and get a missing-field error rather than a connector-side rejection.
pub(super) fn get_worldpayxml_authenticated_shopper_id(
    resource_common_data: &PaymentFlowData,
    is_required: bool,
) -> Result<Option<Secret<String>>, Report<IntegrationError>> {
    match resource_common_data.connector_customer.clone() {
        Some(connector_customer) => Ok(Some(Secret::new(connector_customer))),
        None if is_required => Err(IntegrationError::MissingRequiredField {
            field_name: "connector_customer_id",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "Worldpay ties shopper-scoped tokens to authenticatedShopperID, so a \
                     customer-initiated mandate cannot be registered without it."
                        .to_string(),
                ),
                suggested_action: Some(
                    "Send customer.connector_customer_id on the request.".to_string(),
                ),
                ..Default::default()
            },
        }
        .into()),
        None => Ok(None),
    }
}

pub(crate) fn sign_worldpayxml_jwt<C: Serialize>(
    claims: &C,
    jwt_mac_key: &Secret<String>,
    http_code: u16,
) -> Result<String, Report<ConnectorError>> {
    let claims_map = match serde_json::to_value(claims) {
        Ok(serde_json::Value::Object(map)) => map,
        _ => {
            return Err(utils::response_handling_fail(
                http_code,
                "worldpayxml: failed to serialize the 3ds jwt claims.",
            )
            .into())
        }
    };
    let payload = josekit::jwt::JwtPayload::from_map(claims_map).change_context(
        utils::response_handling_fail(
            http_code,
            "worldpayxml: failed to build the 3ds jwt payload.",
        ),
    )?;
    let signer = josekit::jws::alg::hmac::HmacJwsAlgorithm::Hs256
        .signer_from_bytes(jwt_mac_key.peek().as_bytes())
        .change_context(utils::response_handling_fail(
            http_code,
            "worldpayxml: jwt_mac_key is not a valid HS256 key.",
        ))?;
    let mut header = josekit::jws::JwsHeader::new();
    header.set_algorithm("HS256");
    josekit::jwt::encode_with_signer(&payload, &header, &signer).change_context(
        utils::response_handling_fail(http_code, "worldpayxml: failed to sign the 3ds jwt."),
    )
}

/// Locally builds the Worldpayxml device-data-collection (DDC) response: no
/// outbound call is made, the shopper's browser talks to Cardinal directly.
pub(crate) fn handle_pre_authenticate_response<
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
>(
    data: &RouterDataV2<
        PreAuthenticate,
        PaymentFlowData,
        PaymentsPreAuthenticateData<T>,
        PaymentsResponseData,
    >,
    _event_builder: Option<&mut common_utils::events::Event>,
    res: Response,
) -> CustomResult<
    RouterDataV2<
        PreAuthenticate,
        PaymentFlowData,
        PaymentsPreAuthenticateData<T>,
        PaymentsResponseData,
    >,
    ConnectorError,
> {
    // Fail before rendering the DDC page when the browser data the authorize leg
    // will need is absent, matching the hyperswitch PreAuthenticate validations.
    let browser_info = data
        .request
        .browser_info
        .as_ref()
        .ok_or(utils::response_handling_fail(
            res.status_code,
            "worldpayxml: browser_info is required for device data collection.",
        ))?;
    if browser_info.accept_header.is_none() {
        return Err(utils::response_handling_fail(
            res.status_code,
            "worldpayxml: browser_info.accept_header is required for device data collection.",
        )
        .into());
    }
    if browser_info.user_agent.is_none() {
        return Err(utils::response_handling_fail(
            res.status_code,
            "worldpayxml: browser_info.user_agent is required for device data collection.",
        )
        .into());
    }

    let bin = match &data.request.payment_method_data {
        Some(PaymentMethodData::Card(card)) => {
            let _card_holder_name = data
                .resource_common_data
                .get_card_holder_name(card.card_holder_name.as_ref())
                .change_context(utils::response_handling_fail(
                    res.status_code,
                    "worldpayxml: card_holder_name or billing full name is required for device data collection.",
                ))?;

            card.card_number.peek().chars().take(6).collect::<String>()
        }
        Some(PaymentMethodData::Wallet(WalletData::GooglePay(gpay))) => {
            match &gpay.tokenization_data {
                GpayTokenizationData::Decrypted(decrypt_data) => {
                    let _billing_full_name = data
                        .resource_common_data
                        .get_billing_full_name()
                        .change_context(utils::response_handling_fail(
                            res.status_code,
                            "worldpayxml: billing full name is required for decrypted google pay flow.",
                        ))?;

                    decrypt_data.application_primary_account_number.get_card_isin()
                }
                GpayTokenizationData::Encrypted(_) => {
                    return Err(utils::response_handling_fail(
                        res.status_code,
                        "worldpayxml: device data collection needs the card bin; an encrypted google pay token does not carry it.",
                    )
                    .into())
                }
            }
        }
        _ => {
            return Err(utils::response_handling_fail(
                res.status_code,
                "worldpayxml: device data collection is only supported for cards and decrypted google pay.",
            )
            .into())
        }
    };

    let (iss, org_unit_id, jwt_mac_key) = match &data.connector_config {
        ConnectorSpecificConfig::Worldpayxml {
            issuer_id: Some(issuer_id),
            organizational_unit_id: Some(organizational_unit_id),
            jwt_mac_key: Some(jwt_mac_key),
            ..
        } => (
            issuer_id.clone(),
            organizational_unit_id.clone(),
            jwt_mac_key.clone(),
        ),
        _ => {
            return Err(utils::response_handling_fail(
                res.status_code,
                "worldpayxml: issuer_id, organizational_unit_id and jwt_mac_key must be configured in the connector metadata for 3ds.",
            )
            .into())
        }
    };
    let iat = u64::try_from(common_utils::date_time::now_unix_timestamp()).map_err(|_| {
        utils::response_handling_fail(
            res.status_code,
            "worldpayxml: system time is before the unix epoch.",
        )
    })?;
    let jwt = sign_worldpayxml_jwt(
        &requests::WorldpayxmlDdcJwt {
            jti: common_utils::fp_utils::generate_uuid_v4(),
            iat,
            iss,
            org_unit_id,
        },
        &jwt_mac_key,
        res.status_code,
    )?;

    let mut router_data = data.clone();
    router_data.resource_common_data.status = AttemptStatus::DeviceDataCollectionPending;
    router_data.response = Ok(PaymentsResponseData::PreAuthenticateResponse {
        resource_id: None,
        authentication_data: None,
        redirection_data: Some(Box::new(RedirectForm::WorldpayxmlDDCForm {
            bin,
            jwt: Secret::new(jwt),
        })),
        connector_response_reference_id: Some(
            data.resource_common_data
                .connector_request_reference_id
                .clone(),
        ),
        status_code: res.status_code,
    });
    Ok(router_data)
}

/// Maps the `lastEvent` of a payment order onto an attempt status.
///
/// Only the events that belong to an authorisation/capture journey are mapped. A refund- or
/// payout-family event on a payment order means the response does not describe the order we asked
/// about, so it is reported as a protocol violation instead of being flattened into `Failure`,
/// which would be indistinguishable from a genuine decline.
pub(super) fn map_worldpayxml_authorize_status(
    last_event: &WorldpayxmlLastEvent,
    is_auto_capture: bool,
    previous_status: Option<&AttemptStatus>,
    http_code: u16,
) -> Result<AttemptStatus, ConnectorError> {
    match last_event {
        WorldpayxmlLastEvent::Authorised => {
            if is_auto_capture {
                // The order was submitted for automatic capture, so an authorisation already
                // settles the attempt — there is no separate capture to wait for.
                Ok(AttemptStatus::Charged)
            } else {
                Ok(match previous_status {
                    Some(AttemptStatus::CaptureInitiated) => AttemptStatus::CaptureInitiated,
                    Some(AttemptStatus::VoidInitiated) => AttemptStatus::VoidInitiated,
                    _ => AttemptStatus::Authorized,
                })
            }
        }
        WorldpayxmlLastEvent::Refused => Ok(AttemptStatus::Failure),
        // Worldpay expires an authorisation that outlives its auth window (a manual-capture order
        // left uncaptured, say). The money can never be taken, so this is terminal — not a
        // protocol violation to error on.
        WorldpayxmlLastEvent::Expired => Ok(AttemptStatus::Failure),
        WorldpayxmlLastEvent::Cancelled => Ok(AttemptStatus::Voided),
        WorldpayxmlLastEvent::Captured
        | WorldpayxmlLastEvent::Settled
        | WorldpayxmlLastEvent::SettledByMerchant => Ok(AttemptStatus::Charged),
        WorldpayxmlLastEvent::SentForAuthorisation => Ok(AttemptStatus::Authorizing),
        WorldpayxmlLastEvent::Unknown => Ok(retain_previous_attempt_status(previous_status)),
        _ => Err(utils::unexpected_response_fail(
            http_code,
            "worldpayxml: lastEvent is not part of a payment authorisation lifecycle.",
        )),
    }
}

/// Worldpay keeps introducing journey events. An unrecognised one says nothing about the order, so
/// hold the status we already had rather than guessing at a terminal state.
pub(super) fn retain_previous_attempt_status(
    previous_status: Option<&AttemptStatus>,
) -> AttemptStatus {
    let status = previous_status.copied().unwrap_or_default();
    tracing::warn!(
        retained_status = ?status,
        "worldpayxml: unknown lastEvent received; retaining previous attempt status"
    );
    status
}

/// Builds the mandate reference Hyperswitch stores for later merchant-initiated payments.
///
/// The Worldpay payment token is what the merchant-initiated payment is charged against, and the
/// scheme transaction identifier chains it back to the customer-initiated transaction.
/// The two response elements a mandate reference is built from.
///
/// A bare local type rather than a tuple: the orphan rule only accepts a local type as the
/// conversion's parameter when it is not wrapped in a foreign type constructor, and a tuple is
/// foreign.
pub struct WorldpayxmlMandateSource<'a> {
    pub token: &'a responses::WorldpayxmlToken,
    pub payment: &'a responses::WorldpayxmlPayment,
}

impl From<WorldpayxmlMandateSource<'_>> for MandateReference {
    fn from(WorldpayxmlMandateSource { token, payment }: WorldpayxmlMandateSource<'_>) -> Self {
        Self {
            connector_mandate_id: Some(token.token_details.payment_token_id.peek().to_string()),
            payment_method_id: None,
            mandate_metadata: None,
            connector_mandate_request_reference_id: payment
                .scheme_response
                .as_ref()
                .map(|scheme_response| scheme_response.transaction_identifier.clone()),
        }
    }
}

pub(super) fn get_worldpayxml_mandate_reference(
    order_status: &responses::WorldpayxmlOrderStatus,
    payment: &responses::WorldpayxmlPayment,
) -> Option<Box<MandateReference>> {
    order_status.token.as_ref().map(|token| {
        Box::new(MandateReference::from(WorldpayxmlMandateSource {
            token,
            payment,
        }))
    })
}
