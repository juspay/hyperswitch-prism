use std::str::FromStr;

use super::transformers::*;
use common_utils::FloatMajorUnit;
use hyperswitch_masking::Secret;
use serde::de::DeserializeOwned;

/// Every entry the vault proxy maps must be the value CommerceHub's own ECI mapping gives, so a
/// vault-held wallet and a decrypted wallet send the same `eciIndicator` for the same ECI.
#[test]
fn vault_eci_modifier_matches_the_eci_mapping() {
    let table = FISERV_VAULT_ECI_MODIFIER
        .strip_prefix("map(")
        .and_then(|table| table.strip_suffix(')'));
    assert!(table.is_some(), "the modifier is not a map table");
    table
        .into_iter()
        .flat_map(|table| table.split(','))
        .for_each(|entry| {
            let (eci, indicator) = entry.split_once(':').unwrap_or((entry, ""));
            let mapped = FiservcommercehubEciIndicator::from_str(eci)
                .ok()
                .and_then(|mapped| serde_json::to_value(mapped).ok());
            assert_eq!(
                mapped,
                Some(serde_json::json!(indicator)),
                "ECI {eci} maps differently"
            );
        });
}

fn parse_fixture<T: DeserializeOwned>(fixture: serde_json::Value) -> Option<T> {
    let result = serde_json::from_value(fixture);
    assert!(
        result.is_ok(),
        "fixture failed to deserialize: {:?}",
        result.as_ref().err()
    );
    result.ok()
}

fn three_ds_response(
    transaction_type: &str,
    transaction_state: &str,
    response_code: &str,
    authentication_status: Option<&str>,
    challenge_indicator: Option<bool>,
) -> Option<FiservcommercehubThreeDsResponse> {
    let mut authentication_result = serde_json::Map::from_iter([
        (
            "authenticationTransactionId".to_string(),
            serde_json::json!("auth-123"),
        ),
        ("serviceProvider".to_string(), serde_json::json!("CARDINAL")),
    ]);
    if let Some(status) = authentication_status {
        authentication_result.insert(
            "authenticationStatus".to_string(),
            serde_json::json!(status),
        );
    }
    if let Some(indicator) = challenge_indicator {
        authentication_result.insert(
            "challengeIndicator".to_string(),
            serde_json::json!(indicator),
        );
    }

    parse_fixture(serde_json::json!({
        "gatewayResponse": {
            "transactionType": transaction_type,
            "transactionState": transaction_state
        },
        "processorResponseDetails": {
            "approvalStatus": "APPROVED",
            "responseCode": response_code
        },
        "additionalData3DS": serde_json::Value::Object(authentication_result)
    }))
}

fn authentication_reference() -> FiservcommercehubAuthenticationReference {
    FiservcommercehubAuthenticationReference {
        authentication_transaction_id: "auth-123".to_string(),
    }
}

#[test]
fn initialize_fixture_is_accepted_and_requires_device_data_fields() {
    let fixture = serde_json::json!({
        "gatewayResponse": {
            "transactionType": "INITIALIZE",
            "transactionState": "INITIALIZED"
        },
        "processorResponseDetails": {
            "approvalStatus": "APPROVED",
            "responseCode": "000"
        },
        "additionalData3DS": {
            "authenticationTransactionId": "auth-123",
            "serviceProvider": "CARDINAL",
            "methodData": {
                "encodedToken": "fixture-jwt",
                "dataCollectionUrl": "https://centinel.example.test/collect"
            }
        }
    });
    let Some(response) = parse_fixture::<FiservcommercehubThreeDsResponse>(fixture) else {
        return;
    };

    let initialize_result = response.initialization_result(201);
    assert!(
        initialize_result.is_ok(),
        "initialize response rejected: {initialize_result:?}"
    );
    let Some(initialize_result) = initialize_result.ok() else {
        return;
    };
    assert!(initialize_result.method_data.is_some());
}

#[test]
fn frictionless_y_and_a_authentication_fixtures_are_accepted() {
    for status in ["Y", "A"] {
        let Some(response) = three_ds_response(
            "AUTHENTICATION",
            "AUTHENTICATED",
            "000",
            Some(status),
            Some(false),
        ) else {
            return;
        };
        let outcome = response.authentication_outcome(
            &authentication_reference(),
            common_enums::AuthenticationStage::DeviceDataCollectionPending,
            201,
        );
        assert!(
            outcome.is_ok(),
            "frictionless response rejected: {outcome:?}"
        );
        let Some(outcome) = outcome.ok() else { return };

        assert_eq!(
            outcome.attempt_status,
            common_enums::AttemptStatus::AuthenticationSuccessful
        );
        assert!(outcome.redirection_data.is_none());
    }
}

#[test]
fn challenge_364_fixture_returns_challenge_action() {
    let fixture = serde_json::Map::from_iter([
        (
            "gatewayResponse".to_string(),
            serde_json::json!({
                "transactionType": "AUTHENTICATION",
                "transactionState": "WAITING"
            }),
        ),
        (
            "processorResponseDetails".to_string(),
            serde_json::json!({
                "approvalStatus": "APPROVED",
                "responseCode": "364"
            }),
        ),
        (
            "additionalData3DS".to_string(),
            serde_json::json!({
                "authenticationTransactionId": "auth-123",
                "serviceProvider": "CARDINAL",
                "authenticationStatus": "C",
                "challengeIndicator": true,
                "challengeToken": "fixture-jwt",
                "stepUpUrl": "https://centinel.example.test/challenge"
            }),
        ),
    ]);
    let Some(response) =
        parse_fixture::<FiservcommercehubThreeDsResponse>(serde_json::Value::Object(fixture))
    else {
        return;
    };

    let outcome = response.authentication_outcome(
        &authentication_reference(),
        common_enums::AuthenticationStage::DeviceDataCollectionPending,
        201,
    );
    assert!(outcome.is_ok(), "challenge response rejected: {outcome:?}");
    let Some(outcome) = outcome.ok() else { return };
    assert_eq!(
        outcome.attempt_status,
        common_enums::AttemptStatus::AuthenticationPending
    );
    assert!(outcome.redirection_data.is_some());
}

#[test]
fn verify_fixture_accepts_completed_challenge_with_attempted_status() {
    let Some(response) = three_ds_response(
        "AUTHENTICATION",
        "AUTHENTICATED",
        "000",
        Some("A"),
        Some(true),
    ) else {
        return;
    };
    let outcome = response.authentication_outcome(
        &authentication_reference(),
        common_enums::AuthenticationStage::ChallengePending,
        201,
    );
    assert!(outcome.is_ok(), "verify response rejected: {outcome:?}");
    let Some(outcome) = outcome.ok() else { return };

    assert_eq!(
        outcome.attempt_status,
        common_enums::AttemptStatus::AuthenticationSuccessful
    );
    assert_eq!(
        outcome.authentication_data.trans_status,
        Some(common_enums::TransactionStatus::NotVerified)
    );
}

#[test]
fn failed_rejected_and_unavailable_authentication_fixtures_fail_closed() {
    for status in ["N", "R", "U"] {
        let Some(response) = three_ds_response(
            "AUTHENTICATION",
            "AUTHENTICATED",
            "000",
            Some(status),
            Some(false),
        ) else {
            return;
        };
        let outcome = response.authentication_outcome(
            &authentication_reference(),
            common_enums::AuthenticationStage::DeviceDataCollectionPending,
            201,
        );
        assert!(
            outcome.is_ok(),
            "negative response mapping failed: {outcome:?}"
        );
        let Some(outcome) = outcome.ok() else { return };
        assert_eq!(
            outcome.attempt_status,
            common_enums::AttemptStatus::AuthenticationFailed
        );
        assert_eq!(
            outcome.authentication_data.authentication_stage,
            Some(common_enums::AuthenticationStage::Failed)
        );
    }
}

#[test]
fn authorize_reference_requires_ready_to_authorize_stage() {
    let authentication_data = domain_types::router_request_types::AuthenticationData {
        authentication_stage: Some(common_enums::AuthenticationStage::ChallengePending),
        trans_status: None,
        eci: None,
        cavv: None,
        ucaf_collection_indicator: None,
        threeds_server_transaction_id: None,
        message_version: None,
        ds_trans_id: None,
        acs_transaction_id: None,
        transaction_id: Some("auth-123".to_string()),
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
    };
    let result = FiservcommercehubAuthenticationReference::try_from((
        Some(&authentication_data),
        common_enums::AuthenticationStage::ReadyToAuthorize,
    ));

    assert!(result.is_err());
}

#[test]
fn completed_challenge_may_retain_challenge_indicator() {
    assert!(challenge_indicator_allows_success(
        common_enums::AuthenticationStage::ChallengePending,
        Some(true),
    ));
    assert!(!challenge_indicator_allows_success(
        common_enums::AuthenticationStage::DeviceDataCollectionPending,
        Some(true),
    ));
    assert!(challenge_indicator_allows_success(
        common_enums::AuthenticationStage::DeviceDataCollectionPending,
        Some(false),
    ));
}

#[test]
fn authorize_serializes_external_3ds_data_with_documented_key() {
    let request = FiservcommercehubSourceAuthorizeRequest {
        amount: FiservcommercehubAuthorizeAmount {
            currency: common_enums::Currency::USD,
            total: FloatMajorUnit::zero(),
        },
        source: FiservcommercehubSourceData::PaymentToken(FiservcommercehubPaymentTokenSource {
            token_data: Secret::new("fixture-token".to_string()),
            token_source: "TRANSARMOR".to_string(),
            decline_duplicates: None,
            card: None,
            cryptogram: None,
        }),
        merchant_details: FiservcommercehubMerchantDetails {
            merchant_id: Secret::new("fixture-merchant".to_string()),
            terminal_id: Secret::new("fixture-terminal".to_string()),
        },
        transaction_details: FiservcommercehubTransactionDetailsReq {
            capture_flag: false,
            merchant_transaction_id: "fixture-transaction".to_string(),
            merchant_order_id: None,
            merchant_invoice_number: None,
            create_token: None,
        },
        transaction_interaction: FiservcommercehubTransactionInteractionReq {
            origin: FiservcommercehubOrigin::Ecom,
            eci_indicator: Some(FiservcommercehubEciIndicator::SecureEcom),
        },
        additional_data_3ds: Some(FiservcommercehubAdditionalData3DS {
            ds_transaction_id: None,
            authentication_status: Some("Y".to_string()),
            acs_transaction_id: None,
            mpi_data: None,
            version_data: None,
        }),
        stored_credentials: None,
        network_details: None,
    };

    let serialized = serde_json::to_value(request);
    assert!(
        serialized.is_ok(),
        "authorize request failed to serialize: {:?}",
        serialized.as_ref().err()
    );
    let Some(serialized) = serialized.ok() else {
        return;
    };
    assert_eq!(
        serialized.get("additionalData3DS"),
        Some(&serde_json::json!({ "authenticationStatus": "Y" }))
    );
    assert!(serialized.get("additionalData3ds").is_none());
}

/// A vault-held wallet becomes Fiserv's MUPK `DecryptedWallet`: the block and the field lengths
/// are vault placeholders, which the vault proxy fills before it encrypts the block.
#[test]
fn vault_wallet_source_is_an_encrypted_decrypted_wallet_of_placeholders() {
    use domain_types::payment_method_data::{WalletProxyApplePay, WalletProxyData};

    let source = build_vault_wallet_source(
        &WalletProxyData::ApplePay(WalletProxyApplePay::new(true, true, None, None, None)),
        "key-id".to_string(),
    );
    assert_eq!(
        serde_json::to_value(&source).ok(),
        Some(serde_json::json!({
            "sourceType": "DecryptedWallet",
            "walletType": "APPLE_PAY",
            "encryptionData": {
                "keyId": "key-id",
                "encryptionType": "RSA",
                "encryptionBlock": "{{$cryptogram}}{{$application_primary_account_number}}{{$expiry_month}}{{$expiry_year | exp_year_4}}",
                "encryptionBlockFields": "cavv:{{$cryptogram | byte_length}},card.cardData:{{$application_primary_account_number | byte_length}},card.expirationMonth:{{$expiry_month | byte_length}},card.expirationYear:4",
                "encryptionTarget": "MANUAL"
            },
            "accountType": "DPAN"
        }))
    );
}

#[test]
fn rate_limit_preserves_status_for_unstructured_bodies() {
    use super::{ConnectorCommon, ConnectorSpecificConfig, Fiservcommercehub, Response};
    use domain_types::payment_method_data::DefaultPCIHolder;

    for body in ["", "Try again later", "<html>Try again later</html>"] {
        let result = Fiservcommercehub::<DefaultPCIHolder>::new().build_error_response(
            Response {
                headers: None,
                response: body.into(),
                status_code: 429,
            },
            None,
            &ConnectorSpecificConfig::NoKey,
        );
        assert_eq!(
            result.as_ref().ok().map(|error| (
                error.status_code,
                error.code.as_str(),
                error.attempt_status.is_none(),
            )),
            Some((429, "CONNECTOR_RATE_LIMITED", true)),
            "{result:?}"
        );
    }
}

#[test]
fn rate_limit_preserves_structured_connector_error() {
    use super::{ConnectorCommon, ConnectorSpecificConfig, Fiservcommercehub, Response};
    use domain_types::payment_method_data::DefaultPCIHolder;

    let result = Fiservcommercehub::<DefaultPCIHolder>::new().build_error_response(
        Response {
            headers: None,
            response:
                r#"{"error":[{"type":"API_ERROR","code":"LIMIT","message":"Try again later"}]}"#
                    .into(),
            status_code: 429,
        },
        None,
        &ConnectorSpecificConfig::NoKey,
    );
    assert_eq!(
        result
            .as_ref()
            .ok()
            .map(|error| (error.status_code, error.code.as_str())),
        Some((429, "LIMIT")),
        "{result:?}"
    );
}
