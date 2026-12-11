use super::*;

/// Resolve the processing account for a wallet stored-credential payment: the
/// CIT settle of a converted (customer-vaulted, paymentType CARD) wallet handle
/// and the MIT replay. Unlike a raw single-use wallet handle, a converted
/// handle carries no account binding, so Paysafe requires an explicit accountId
/// (5068 without one) — and the MIT must replay the SAME account that processed
/// the initial transaction (3061 "Invalid initial transaction reference"
/// otherwise). Mirrors the Tokenize minting resolution so all three legs agree:
/// Apple Pay → encrypt/decrypt slot by payload variant (decrypt-first chain
/// when the variant is unknown), fallback card no_three_ds; Google Pay → card
/// no_three_ds.
pub(super) fn resolve_wallet_mandate_account(
    account_map: &PaysafePaymentMethodDetails,
    apple_pay_flow_hint: Option<PaysafeApplePayFlow>,
    currency: enums::Currency,
) -> Result<Secret<String>, IntegrationError> {
    match apple_pay_flow_hint {
        Some(flow) => account_map
            .get_account_id(PaysafeAccountKind::ApplePay(flow), currency)
            .or_else(|_| account_map.get_account_id(PaysafeAccountKind::CardNoThreeDs, currency)),
        None => account_map
            .get_account_id(
                PaysafeAccountKind::ApplePay(PaysafeApplePayFlow::Decrypt),
                currency,
            )
            .or_else(|_| {
                account_map.get_account_id(
                    PaysafeAccountKind::ApplePay(PaysafeApplePayFlow::Encrypt),
                    currency,
                )
            })
            .or_else(|_| account_map.get_account_id(PaysafeAccountKind::CardNoThreeDs, currency)),
    }
}

/// Builds the `decryptedToken` tokenizationData block Paysafe expects for a
/// pre-decrypted Google Pay token.
pub(super) fn build_gpay_decrypted_tokenization_data(
    decrypted_data: &GooglePayDecryptedData,
) -> Result<PaysafeGooglePayTokenizationData, error_stack::Report<IntegrationError>> {
    // Take the masked expiry straight from the shared decrypted-data utils
    // (MM month, YYYY year) instead of un-secreting and re-parsing to plain
    // integers — mirrors how cybersource/bankofamerica build predecrypted
    // wallet tokens and keeps the PAN expiry a `Secret`.
    let expiration_month = decrypted_data.get_expiry_month().change_context(
        IntegrationError::MissingRequiredField {
            field_name: "google_pay_decrypted_data.card_exp_month",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "Paysafe Google Pay decrypted tokens must carry the PAN expiration month."
                        .to_string(),
                ),
                ..Default::default()
            },
        },
    )?;

    let expiration_year = decrypted_data.get_four_digit_expiry_year().change_context(
        IntegrationError::MissingRequiredField {
            field_name: "google_pay_decrypted_data.card_exp_year",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "Paysafe Google Pay decrypted tokens must carry the PAN expiration year."
                        .to_string(),
                ),
                ..Default::default()
            },
        },
    )?;

    let pan = Secret::new(
        decrypted_data
            .application_primary_account_number
            .get_card_no(),
    );

    // Paysafe models the decrypted token as two distinct schemas: `tokenWith3DS`
    // (CRYPTOGRAM_3DS + cryptogram + eciIndicator) and `panOnlyToken` (PAN_ONLY, no
    // cryptogram field at all). Selecting on cryptogram presence maps onto them exactly.
    let auth_method = if decrypted_data.cryptogram.is_some() {
        PaysafeGooglePayAuthMethod::Cryptogram3Ds
    } else {
        PaysafeGooglePayAuthMethod::PanOnly
    };

    let payment_method_details = PaysafeGooglePayPaymentMethodDetails {
        auth_method,
        pan,
        expiration_month,
        expiration_year,
        cryptogram: decrypted_data.cryptogram.clone(),
        // Only carried by `tokenWith3DS`; a PAN_ONLY token has no ECI to send.
        eci_indicator: decrypted_data
            .cryptogram
            .as_ref()
            .and_then(|_| decrypted_data.eci_indicator.clone()),
    };

    // TODO(https://github.com/juspay/hyperswitch/issues/11684): HS parses
    // message_id and message_expiration from the decrypted GPay payload
    // internally but drops them before forwarding to UCS via GPayPredecryptData.
    // Until HS propagates these fields, we fall back to a random UUID for
    // message_id (losing Paysafe's replay-detection guarantee) and a far-future
    // placeholder for message_expiration.
    let decrypted_token = PaysafeGooglePayDecryptedToken {
        message_id: common_utils::fp_utils::generate_uuid_v4(),
        message_expiration: GOOGLE_PAY_MESSAGE_EXPIRATION_MS.to_string(),
        payment_method_details,
    };

    Ok(PaysafeGooglePayTokenizationData::Decrypted {
        token_type: GOOGLE_PAY_TOKEN_TYPE.to_string(),
        decrypted_token,
    })
}

pub(super) fn create_paysafe_billing_details(
    resource_common_data: &PaymentFlowData,
) -> Result<Option<PaysafeBillingDetails>, error_stack::Report<IntegrationError>> {
    let billing_address = resource_common_data.get_billing_address()?;
    // Paysafe rejects optional strings that are present but empty (error 5068:
    // "size must be between 1 and 50 where leading and trailing spaces are
    // omitted"), so blank values must be omitted rather than sent as "".
    let non_empty = |value: Option<Secret<String>>| value.filter(|v| !v.peek().trim().is_empty());
    // Only send billing details if billing mandatory fields are available
    if let (Some(zip), Some(country), Some(state)) = (
        resource_common_data.get_optional_billing_zip(),
        resource_common_data.get_optional_billing_country(),
        billing_address.to_state_code_as_optional()?,
    ) {
        Ok(Some(PaysafeBillingDetails {
            nick_name: non_empty(resource_common_data.get_optional_billing_first_name()),
            street: non_empty(resource_common_data.get_optional_billing_line1()),
            street2: non_empty(resource_common_data.get_optional_billing_line2()),
            city: non_empty(resource_common_data.get_optional_billing_city()),
            zip,
            country,
            state,
        }))
    } else {
        Ok(None)
    }
}

/// Same extraction from a raw `connector_feature_data` value. The Tokenize
/// proto conversion carries the feature data on the request
/// (`PaymentMethodTokenizationData`), not on `PaymentFlowData`, so the wallet
/// vault-conversion leg reads it from there.
pub(crate) fn paysafe_parse_feature_data_handle_token(
    feature_data: Option<&common_utils::pii::SecretSerdeValue>,
) -> Option<Secret<String>> {
    feature_data
        .and_then(|metadata_value| {
            metadata_value
                .clone()
                .parse_value::<PaysafeMeta>("PaysafeMeta")
                .ok()
        })
        .map(|meta| meta.payment_handle_token)
}

// Status Mapping Functions

pub fn get_paysafe_payment_status(
    status: PaysafePaymentStatus,
    capture_method: Option<enums::CaptureMethod>,
) -> enums::AttemptStatus {
    match status {
        PaysafePaymentStatus::Completed => match capture_method {
            Some(enums::CaptureMethod::Manual) => enums::AttemptStatus::Authorized,
            Some(enums::CaptureMethod::Automatic) | None => enums::AttemptStatus::Charged,
            Some(enums::CaptureMethod::SequentialAutomatic)
            | Some(enums::CaptureMethod::ManualMultiple)
            | Some(enums::CaptureMethod::Scheduled) => enums::AttemptStatus::Unresolved,
        },
        PaysafePaymentStatus::Failed => enums::AttemptStatus::Failure,
        PaysafePaymentStatus::Pending | PaysafePaymentStatus::Processing => {
            enums::AttemptStatus::Pending
        }
        PaysafePaymentStatus::Cancelled => enums::AttemptStatus::Voided,
    }
}

/// Carry the Paysafe `paymentHandleToken` to the settle Authorize inside
/// `AuthenticationData.threeds_server_transaction_id` — the only field HS forwards on the
/// complete-authorize path, and free to reuse since Paysafe has no real 3DS-server txn id.
pub(super) fn paysafe_handle_token_authentication_data(
    payment_handle_token: &Secret<String>,
) -> domain_types::router_request_types::AuthenticationData {
    domain_types::router_request_types::AuthenticationData {
        threeds_server_transaction_id: Some(payment_handle_token.peek().to_string()),
        trans_status: None,
        eci: None,
        cavv: None,
        ucaf_collection_indicator: None,
        message_version: None,
        ds_trans_id: None,
        acs_transaction_id: None,
        transaction_id: None,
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
