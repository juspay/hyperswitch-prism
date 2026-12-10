use super::*;

pub(super) fn amount_conversion_error(context: &str) -> IntegrationError {
    IntegrationError::AmountConversionFailed {
        context: IntegrationErrorContext {
            additional_context: Some(context.to_string()),
            suggested_action: None,
            doc_url: None,
        },
    }
}

/// `Manual` reserves funds on a Hold; everything else charges immediately.
/// `ManualMultiple` and `Scheduled` are rejected up front rather than being silently
/// folded into manual capture by `is_auto_capture()`.
pub fn is_manual_capture(
    capture_method: Option<common_enums::CaptureMethod>,
) -> Result<bool, error_stack::Report<IntegrationError>> {
    match capture_method {
        Some(common_enums::CaptureMethod::Manual) => Ok(true),
        Some(common_enums::CaptureMethod::Automatic)
        | Some(common_enums::CaptureMethod::SequentialAutomatic)
        | None => Ok(false),
        Some(other) => Err(error_stack::report!(IntegrationError::NotImplemented(
            format!("capture_method {other:?} for paydotcom"),
            IntegrationErrorContext {
                additional_context: Some(
                    "Pay.com exposes exactly one Charge (auto capture) and one Hold (manual \
                     capture) endpoint; ManualMultiple and Scheduled have no counterpart"
                        .to_string(),
                ),
                suggested_action: Some("Use capture_method AUTOMATIC or MANUAL".to_string(),),
                doc_url: None,
            },
        ))),
    }
}

pub(super) fn build_three_ds_raw(
    authentication_data: &AuthenticationData,
) -> Result<PaydotcomThreeDsRaw, error_stack::Report<IntegrationError>> {
    let eci = authentication_data.eci.clone().ok_or_else(|| {
        error_stack::report!(IntegrationError::MissingRequiredField {
            field_name: "authentication_data.eci",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "Pay.com external-MPI path requires an ECI value from the 3DS \
                     authentication; it must be present in authentication_data.eci"
                        .to_string(),
                ),
                suggested_action: Some(
                    "Ensure the external MPI returns the ECI indicator and populate \
                     authentication_data.eci before sending the Authorize request"
                        .to_string(),
                ),
                doc_url: None,
            },
        })
    })?;
    let cavv = authentication_data.cavv.clone().ok_or_else(|| {
        error_stack::report!(IntegrationError::MissingRequiredField {
            field_name: "authentication_data.cavv",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "Pay.com external-MPI path requires a CAVV/UCAF authentication value; \
                     it must be present in authentication_data.cavv"
                        .to_string(),
                ),
                suggested_action: Some(
                    "Ensure the external MPI returns the CAVV and populate \
                     authentication_data.cavv before sending the Authorize request"
                        .to_string(),
                ),
                doc_url: None,
            },
        })
    })?;

    Ok(PaydotcomThreeDsRaw {
        eci,
        cavv,
        ds_trans_id: authentication_data.ds_trans_id.clone().map(Secret::new),
        // UCS has no xid; `transaction_id` is not one and must not be mapped here.
        xid: None,
        version: Some(
            authentication_data
                .message_version
                .as_ref()
                .map(|version| version.to_string())
                .unwrap_or_else(|| "2.2.0".to_string()),
        ),
    })
}

/// Every field under `authentication_context` is documented as mandatory, so a missing
/// one fails fast instead of producing a request Pay.com will reject.
pub(super) fn build_authentication_context(
    browser_info: Option<&BrowserInformation>,
) -> Result<PaydotcomAuthenticationContext, error_stack::Report<IntegrationError>> {
    let browser_info = browser_info.ok_or_else(|| {
        error_stack::report!(IntegrationError::MissingRequiredField {
            field_name: "browser_info",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "Pay.com gateway-driven 3DS requires the payer's browser information to \
                     build the authentication_context field; browser_info must be populated \
                     when auth_type is ThreeDs and no external-MPI authentication_data is present"
                        .to_string(),
                ),
                suggested_action: Some(
                    "Collect browser information from the frontend (user-agent, screen \
                     dimensions, language, timezone offset, etc.) and pass it in the \
                     payment request"
                        .to_string(),
                ),
                doc_url: None,
            },
        })
    })?;

    let missing = |field: &'static str| {
        error_stack::report!(IntegrationError::MissingRequiredField {
            field_name: field,
            context: IntegrationErrorContext {
                additional_context: Some(format!(
                    "Pay.com authentication_context.browser_details requires `{field}`; \
                     all browser fields are documented as mandatory by the Pay.com API"
                )),
                suggested_action: Some(
                    "Collect the full browser fingerprint on the frontend and include it \
                     in browser_info"
                        .to_string(),
                ),
                doc_url: None,
            },
        })
    };

    Ok(PaydotcomAuthenticationContext {
        browser_details: PaydotcomBrowserDetails {
            java_enabled: browser_info
                .java_enabled
                .ok_or_else(|| missing("browser_info.java_enabled"))?,
            javascript_enabled: browser_info
                .java_script_enabled
                .ok_or_else(|| missing("browser_info.java_script_enabled"))?,
            user_agent: browser_info
                .user_agent
                .clone()
                .ok_or_else(|| missing("browser_info.user_agent"))?,
            accept_header: browser_info
                .accept_header
                .clone()
                .ok_or_else(|| missing("browser_info.accept_header"))?,
            language: browser_info
                .language
                .clone()
                .ok_or_else(|| missing("browser_info.language"))?,
            color_depth: browser_info
                .color_depth
                .ok_or_else(|| missing("browser_info.color_depth"))?,
            screen_height: browser_info
                .screen_height
                .ok_or_else(|| missing("browser_info.screen_height"))?,
            screen_width: browser_info
                .screen_width
                .ok_or_else(|| missing("browser_info.screen_width"))?,
            timezone_offset: browser_info
                .time_zone
                .ok_or_else(|| missing("browser_info.time_zone"))?,
        },
        customer_ip_address: Secret::new(
            browser_info
                .ip_address
                .ok_or_else(|| missing("browser_info.ip_address"))?
                .to_string(),
        ),
    })
}

/// Reads a mirrored resource id back out of `connector_feature_data`.
///
/// This is a *fallback* channel. The primary one is `authentication_data.transaction_id`
/// (see `resource_id_authentication_data`), which is what an orchestrator such as
/// Hyperswitch already carries from PreAuthenticate into Authenticate, and from
/// Authenticate into the settling Authorize, with no connector-specific plumbing.
pub fn pending_resource_id(
    connector_feature_data: Option<&common_utils::pii::SecretSerdeValue>,
) -> Option<String> {
    connector_feature_data.and_then(|metadata| {
        metadata
            .peek()
            .get(PAYDOTCOM_RESOURCE_METADATA_KEY)
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_string)
    })
}

/// Reads the pending `chrg_`/`hld_` id out of `authentication_data.transaction_id`.
///
/// Field 8 of the wire `AuthenticationData` message is documented as "transaction
/// identifier generated by the 3DS system", which is exactly what this id is on Pay.com:
/// the resource the linked authentication session authenticates. Every other member of
/// that message stays empty — Pay.com performs the authentication itself and hands the
/// merchant no CAVV/ECI.
pub fn pending_resource_id_from_authentication_data(
    authentication_data: Option<&AuthenticationData>,
) -> Option<String> {
    authentication_data
        .and_then(|data| data.transaction_id.as_deref())
        .map(str::trim)
        // An external MPI populates this same field with the id its own 3DS system
        // generated, alongside `eci`/`cavv`. That is not a Pay.com resource, and taking it
        // for one would route the Authorize to `Confirm` and then fail in
        // `payment_resource_path`. Only a `chrg_`/`hld_` id is ours.
        .filter(|id| id.starts_with(CHARGE_ID_PREFIX) || id.starts_with(HOLD_ID_PREFIX))
        .map(str::to_string)
}

/// Builds the `AuthenticationData` that carries the pending resource id to the next leg.
///
/// Only `transaction_id` is populated, deliberately: an `eci`/`cavv` here would be
/// indistinguishable from a merchant-supplied external-MPI authentication (see
/// `three_ds_mode`), and Pay.com does not return either on this journey anyway.
pub fn resource_id_authentication_data(resource_id: &str) -> AuthenticationData {
    AuthenticationData {
        trans_status: None,
        eci: None,
        cavv: None,
        ucaf_collection_indicator: None,
        threeds_server_transaction_id: None,
        message_version: None,
        ds_trans_id: None,
        acs_transaction_id: None,
        transaction_id: Some(resource_id.to_string()),
        network_params: None,
        exemption_indicator: None,
        created_at: None,
        challenge_code: None,
        challenge_cancel: None,
        challenge_code_reason: None,
        message_extension: None,
        authentication_type: None,
        acs_signed_content: None,
        acs_reference_number: None,
        directory_server_id: None,
        scheme_id: None,
        authentication_stage: None,
    }
}

/// Builds the shared Charge/Hold creation body used by both Authorize's `Create` leg and
/// PreAuthenticate.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_create_resource_request<T: PaymentMethodDataTypes>(
    card: &Card<T>,
    amount: MinorUnit,
    currency: common_enums::Currency,
    common: &PaymentFlowData,
    request_email: Option<common_utils::pii::Email>,
    customer_reference_id: Option<String>,
    three_ds: Option<PaydotcomThreeDsRaw>,
    authentication_context: Option<PaydotcomAuthenticationContext>,
    request_threed_secure: PaydotcomThreeDsRequest,
) -> Result<PaydotcomCreateResourceRequest<T>, error_stack::Report<IntegrationError>> {
    let billing_address = PaydotcomAddress {
        line1: common.get_optional_billing_line1(),
        line2: common.get_optional_billing_line2(),
        city: common.get_optional_billing_city(),
        state: common.get_optional_billing_state(),
        postal_code: common.get_optional_billing_zip(),
        country: common.get_optional_billing_country(),
    };
    let billing_address = (!billing_address.is_empty()).then_some(billing_address);

    // `email` is the one mandatory member of `billing_details`, so the object is only
    // emitted when an email is available.
    let billing_details = common
        .get_optional_billing_email()
        .or(request_email)
        .map(|email| PaydotcomBillingDetails {
            email,
            name: common.get_optional_billing_full_name(),
            phone: common.get_optional_billing_phone_number(),
            address: billing_address.clone(),
        });

    Ok(PaydotcomCreateResourceRequest {
        amount,
        currency,
        reference: Some(common.connector_request_reference_id.clone()),
        customer_reference_id,
        payment_method_options: Some(PaydotcomPaymentMethodOptions {
            card: PaydotcomCardOptions {
                request_threed_secure,
            },
        }),
        source_data: PaydotcomSourceData {
            source_type: PaydotcomSourceType::Card,
            card: Some(PaydotcomCardSourceDetails {
                number: card.card_number.clone(),
                expiry_month: card.get_card_expiry_month_2_digit()?,
                expiry_year: card.get_expiry_year_4_digit(),
                cvc: card.card_cvc.clone(),
                name: card.card_holder_name.clone().ok_or_else(|| {
                    error_stack::report!(IntegrationError::MissingRequiredField {
                        field_name: "payment_method_data.card.card_holder_name",
                        context: IntegrationErrorContext {
                            additional_context: Some(
                                "Pay.com source_data.card.name is mandatory and must match the \
                                 name as it appears on the card; the billing name is deliberately \
                                 not used as a fallback because the two can differ"
                                    .to_string(),
                            ),
                            suggested_action: Some(
                                "Pass the cardholder name in \
                                 payment_method_data.card.card_holder_name"
                                    .to_string(),
                            ),
                            doc_url: None,
                        },
                    })
                })?,
                billing_address,
                three_ds,
                authentication_context,
            }),
            network_token: None,
            billing_details,
            setup_future_usage: None,
        },
    })
}

/// Builds a [`PaydotcomSourceData`] for Apple Pay or Google Pay wallet payments.
///
/// Dispatches on the wallet sub-variant and on whether the token is already decrypted
/// (DPAN path → `network_token`) or still encrypted (blob path → `applepay`/`googlepay`).
///
/// `setup_future_usage` is caller-supplied: Authorize passes the mapped request value;
/// SetupMandate always passes `Some(OffSession)`.
pub(super) fn build_wallet_source_data<T: PaymentMethodDataTypes>(
    wallet_data: &WalletData,
    common: &PaymentFlowData,
    request_email: Option<common_utils::pii::Email>,
    setup_future_usage: Option<PaydotcomSetupFutureUsage>,
) -> Result<PaydotcomSourceData<T>, error_stack::Report<IntegrationError>> {
    let billing_details = common
        .get_optional_billing_email()
        .or(request_email)
        .map(|email| PaydotcomBillingDetails {
            email,
            name: common.get_optional_billing_full_name(),
            phone: common.get_optional_billing_phone_number(),
            address: {
                let addr = PaydotcomAddress {
                    line1: common.get_optional_billing_line1(),
                    line2: common.get_optional_billing_line2(),
                    city: common.get_optional_billing_city(),
                    state: common.get_optional_billing_state(),
                    postal_code: common.get_optional_billing_zip(),
                    country: common.get_optional_billing_country(),
                };
                (!addr.is_empty()).then_some(addr)
            },
        });

    match wallet_data {
        WalletData::ApplePay(apple_pay) => match &apple_pay.payment_data {
            ApplePayPaymentData::Decrypted(decrypted) => {
                let cryptogram_data = &decrypted.payment_data;
                // ECI is optional on the decrypted Apple Pay payload — Amex/Discover tokens
                // routinely omit it. Pass through as Option; Pay.com decides whether to
                // accept the token without it.
                let eci = cryptogram_data.eci_indicator.clone();
                let cryptogram = cryptogram_data.online_payment_cryptogram.clone();

                Ok(PaydotcomSourceData {
                    source_type: PaydotcomSourceType::NetworkToken,
                    card: None,
                    network_token: Some(PaydotcomNetworkTokenDetails {
                        token: Secret::new(
                            decrypted
                                .application_primary_account_number
                                .peek()
                                .to_string(),
                        ),
                        token_type: PaydotcomNetworkTokenType::Applepay,
                        expiry_month: decrypted.get_expiry_month(),
                        expiry_year: decrypted.get_four_digit_expiry_year(),
                        three_ds: PaydotcomNetworkTokenThreeDs { eci, cryptogram },
                    }),
                    billing_details,
                    setup_future_usage,
                })
            }
            // Encrypted blob forwarding is not supported — use the pre-decrypted DPAN path.
            ApplePayPaymentData::Encrypted(_) => {
                Err(error_stack::report!(IntegrationError::NotImplemented(
                    "apple_pay encrypted blob".to_string(),
                    IntegrationErrorContext {
                        additional_context: Some(
                            "Pay.com integration only supports the pre-decrypted DPAN path \
                             (network_token). Decrypt the PKPaymentToken on your server and \
                             provide application_primary_account_number + cryptogram."
                                .to_string(),
                        ),
                        suggested_action: None,
                        doc_url: None,
                    },
                )))
            }
        },

        WalletData::GooglePay(google_pay) => match &google_pay.tokenization_data {
            GpayTokenizationData::Decrypted(decrypted) => {
                let cryptogram = decrypted.cryptogram.clone().ok_or_else(|| {
                    error_stack::report!(IntegrationError::MissingRequiredField {
                        field_name: "google_pay_decrypted_data.cryptogram",
                        context: IntegrationErrorContext {
                            additional_context: Some(
                                "Pay.com network_token requires a cryptogram; PAN_ONLY tokens \
                                 are not supported. Use CRYPTOGRAM_3DS in your Google Pay \
                                 configuration."
                                    .to_string(),
                            ),
                            suggested_action: None,
                            doc_url: None,
                        },
                    })
                })?;
                let eci = decrypted.eci_indicator.clone();
                let expiry_year = decrypted.get_four_digit_expiry_year().change_context(
                    IntegrationError::InvalidDataFormat {
                        field_name: "google_pay_decrypted_data.card_exp_year",
                        context: IntegrationErrorContext {
                            additional_context: Some(
                                "Pay.com network_token.expiry_year must be a 4-digit year; \
                                 the value from the decrypted Google Pay token could not be parsed"
                                    .to_string(),
                            ),
                            suggested_action: None,
                            doc_url: None,
                        },
                    },
                )?;
                let expiry_month = decrypted.get_expiry_month().change_context(
                    IntegrationError::InvalidDataFormat {
                        field_name: "google_pay_decrypted_data.card_exp_month",
                        context: IntegrationErrorContext {
                            additional_context: Some(
                                "Pay.com network_token.expiry_month must be a 2-digit \
                                 zero-padded month (MM); the value from the decrypted \
                                 Google Pay token could not be parsed"
                                    .to_string(),
                            ),
                            suggested_action: None,
                            doc_url: None,
                        },
                    },
                )?;

                Ok(PaydotcomSourceData {
                    source_type: PaydotcomSourceType::NetworkToken,
                    card: None,
                    network_token: Some(PaydotcomNetworkTokenDetails {
                        token: Secret::new(
                            decrypted
                                .application_primary_account_number
                                .peek()
                                .to_string(),
                        ),
                        token_type: PaydotcomNetworkTokenType::Googlepay,
                        expiry_month,
                        expiry_year,
                        // Google Pay CRYPTOGRAM_3DS always carries an ECI; wrap it for
                        // the shared Option<String> field (Apple Pay may omit it).
                        three_ds: PaydotcomNetworkTokenThreeDs { eci, cryptogram },
                    }),
                    billing_details,
                    setup_future_usage,
                })
            }
            // Encrypted blob forwarding is not supported — use the pre-decrypted DPAN path.
            GpayTokenizationData::Encrypted(_) => {
                Err(error_stack::report!(IntegrationError::NotImplemented(
                    "google_pay encrypted blob".to_string(),
                    IntegrationErrorContext {
                        additional_context: Some(
                            "Pay.com integration only supports the pre-decrypted DPAN path \
                             (network_token). Decrypt the signedMessage on your server and \
                             provide application_primary_account_number + cryptogram."
                                .to_string(),
                        ),
                        suggested_action: None,
                        doc_url: None,
                    },
                )))
            }
        },

        _ => Err(error_stack::report!(IntegrationError::NotImplemented(
            get_unimplemented_payment_method_error_message("paydotcom"),
            IntegrationErrorContext {
                additional_context: Some(
                    "Pay.com wallet integration supports only the pre-decrypted DPAN path \
                     for Apple Pay and Google Pay (source_data.type = \"network_token\"); \
                     other wallet variants are out of scope."
                        .to_string(),
                ),
                suggested_action: Some(
                    "Use WalletData::ApplePay with ApplePayPaymentData::Decrypted or \
                     WalletData::GooglePay with GpayTokenizationData::Decrypted."
                        .to_string(),
                ),
                doc_url: None,
            },
        ))),
    }
}

/// PSync and Void both address a resource by the prefix of the stored
/// `connector_transaction_id`; this keeps the auto/manual capture split invisible to the
/// rest of UCS.
pub fn payment_resource_path(
    connector_transaction_id: &str,
) -> Result<String, error_stack::Report<IntegrationError>> {
    if connector_transaction_id.starts_with(HOLD_ID_PREFIX) {
        Ok(format!("/v1/holds/{connector_transaction_id}"))
    } else if connector_transaction_id.starts_with(CHARGE_ID_PREFIX) {
        Ok(format!("/v1/charges/{connector_transaction_id}"))
    } else {
        Err(error_stack::report!(
            IntegrationError::MissingConnectorTransactionID {
                context: IntegrationErrorContext {
                    additional_context: Some(format!(
                        "Pay.com resource ids are prefixed `chrg_` or `hld_`; got \
                         `{connector_transaction_id}`"
                    )),
                    suggested_action: Some(
                        "Sync the payment only after Authorize returned a connector \
                         transaction id"
                            .to_string(),
                    ),
                    doc_url: None,
                },
            }
        ))
    }
}
