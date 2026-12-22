#![allow(clippy::expect_used, clippy::panic)]

use common_enums::MitCategory;
use hyperswitch_masking::{ExposeInterface, Secret};

use super::transformers::*;

#[test]
fn eci_maps_to_converge_values_after_stripping_leading_zeros() {
    for (eci, expected) in [
        (Some("05"), 5),
        (Some("5"), 5),
        (Some("02"), 5),
        (Some("06"), 6),
        (Some("01"), 6),
        (Some(" 06 "), 6),
        (Some("07"), 7),
        (Some("03"), 7),
        (Some("00"), 7),
        (Some("0"), 7),
        (Some(""), 7),
        (None, 7),
    ] {
        assert_eq!(
            get_converge_eci(eci).expect("supported ECI"),
            expected,
            "eci {eci:?}"
        );
    }
}

#[test]
fn unknown_eci_is_refused() {
    for eci in ["04", "08", "9", "AB"] {
        assert!(get_converge_eci(Some(eci)).is_err(), "eci {eci}");
    }
}

#[test]
fn mit_category_maps_to_cof_indicator() {
    for (category, expected) in [
        (None, "M01"),
        (Some(MitCategory::Unscheduled), "M01"),
        (Some(MitCategory::Recurring), "M02"),
        (Some(MitCategory::Subscription), "M03"),
        (Some(MitCategory::Installment), "M04"),
        (Some(MitCategory::Resubmission), "M08"),
    ] {
        let indicator = CofIndicator::from(category.clone());
        assert_eq!(
            serde_json::to_value(indicator).expect("serialize indicator"),
            serde_json::json!(expected),
            "{category:?}"
        );
    }
    assert_eq!(
        serde_json::to_value(CofIndicator::ConsumerAdHoc).expect("serialize indicator"),
        serde_json::json!("C01")
    );
}

#[test]
fn fit_to_length_keeps_the_tail() {
    assert_eq!(fit_to_length("short", 25), "short");
    assert_eq!(fit_to_length("exactly5", 8), "exactly5");
    // Over the limit: the leading characters go, the unique tail stays.
    assert_eq!(
        fit_to_length("pay_abcdefghij_1234567890", 17),
        "efghij_1234567890"
    );
    assert_eq!(fit_to_length("ééééé", 3), "ééé");
    assert_eq!(fit_to_length("", 3), "");
}

fn approved(token_response: Option<&str>, token: Option<&str>) -> PaymentResponse {
    PaymentResponse {
        ssl_result: SslResult::Approved,
        ssl_txn_id: "txn-1".to_string(),
        ssl_result_message: "APPROVAL".to_string(),
        ssl_token: token.map(|t| Secret::new(t.to_string())),
        ssl_approval_code: Some("CVI877".to_string()),
        ssl_transaction_type: None,
        ssl_cvv2_response: None,
        ssl_avs_response: None,
        ssl_token_response: token_response.map(str::to_string),
        ssl_ps2000_data: Some("A7540760482850875100A".to_string()),
        ssl_oar_data: Some("010012345600000000001".to_string()),
    }
}

#[test]
fn saved_card_token_requires_a_stored_token() {
    assert_eq!(
        get_saved_card_token(&approved(Some("SUCCESS"), Some("4421912014039990"))).as_deref(),
        Some("4421912014039990")
    );
    // SetupMandate and Authorize report no mandate in these cases.
    assert_eq!(
        get_saved_card_token(&approved(Some("FAILURE"), Some("4421912014039990"))),
        None
    );
    assert_eq!(get_saved_card_token(&approved(Some("SUCCESS"), None)), None);
    assert_eq!(get_saved_card_token(&approved(None, None)), None);
}

#[test]
fn saved_card_mandate_keeps_cit_data_for_mit() {
    let mandate = get_saved_card_mandate(&approved(Some("SUCCESS"), Some("4421912014039990")))
        .expect("mandate");
    let metadata: ElavonMandateMetadata =
        serde_json::from_value(mandate.mandate_metadata.expect("metadata").expose())
            .expect("metadata shape");
    assert_eq!(
        metadata.ssl_ps2000_data.as_deref(),
        Some("A7540760482850875100A")
    );
    assert_eq!(
        metadata.ssl_oar_data.as_deref(),
        Some("010012345600000000001")
    );
    assert_eq!(metadata.ssl_approval_code.as_deref(), Some("CVI877"));
}

#[test]
fn google_pay_payload_carries_token_and_billing_address() {
    use domain_types::{
        payment_address::AddressDetails,
        payment_method_data::{
            GooglePayPaymentMethodInfo, GooglePayWalletData, GpayEncryptedTokenizationData,
            GpayTokenizationData, WalletData,
        },
    };

    let wallet = WalletData::GooglePay(Box::new(GooglePayWalletData {
        pm_type: "CARD".to_string(),
        description: "Visa 1111".to_string(),
        info: GooglePayPaymentMethodInfo {
            card_network: "VISA".to_string(),
            card_details: "1111".to_string(),
            assurance_details: None,
        },
        tokenization_data: GpayTokenizationData::Encrypted(GpayEncryptedTokenizationData {
            token_type: "PAYMENT_GATEWAY".to_string(),
            token: r#"{"signature":"sig","protocolVersion":"ECv2"}"#.to_string(),
        }),
    }));
    let billing = AddressDetails {
        line1: Some(Secret::new("1 Test St".to_string())),
        zip: Some(Secret::new("12345".to_string())),
        country: Some(common_enums::CountryAlpha2::US),
        ..Default::default()
    };

    let payload = get_google_pay_payload(&wallet, Some(&billing)).expect("encrypted Google Pay");
    let json: serde_json::Value = serde_json::from_str(&payload.expose()).expect("payload is JSON");
    let field = |path: &str| {
        json.pointer(path)
            .and_then(|v| v.as_str())
            .map(str::to_string)
    };
    assert_eq!(
        field("/paymentMethodData/tokenizationData/token").as_deref(),
        Some(r#"{"signature":"sig","protocolVersion":"ECv2"}"#)
    );
    let address = "/paymentMethodData/info/billingAddress";
    assert_eq!(
        field(&format!("{address}/countryCode")).as_deref(),
        Some("US")
    );
    assert_eq!(
        field(&format!("{address}/address1")).as_deref(),
        Some("1 Test St")
    );
    assert_eq!(
        field(&format!("{address}/postalCode")).as_deref(),
        Some("12345")
    );
    // Absent address parts are left out rather than sent empty.
    assert!(json.pointer(&format!("{address}/locality")).is_none());
    assert!(json.pointer(&format!("{address}/sortingCode")).is_none());
}

#[test]
fn cvv_indicator_serializes_as_converge_code() {
    assert_eq!(
        serde_json::to_string(&CvvIndicator::Present).expect("serializes"),
        "1"
    );
    assert_eq!(
        serde_json::to_string(&CvvIndicator::Bypassed).expect("serializes"),
        "0"
    );
}

#[test]
fn three_ds_server_trans_id_is_read_from_cres() {
    use base64::Engine;
    let cres = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(
        r#"{"threeDSServerTransID":"8a880dc0-d2d2-4067-bcb1-b08d1690b26e","acsTransID":"x","messageType":"CRes","transStatus":"Y"}"#,
    );
    assert_eq!(
        get_three_ds_server_trans_id_from_cres(&cres).expect("valid cres"),
        "8a880dc0-d2d2-4067-bcb1-b08d1690b26e"
    );
    // ACS implementations differ on padding.
    assert!(get_three_ds_server_trans_id_from_cres(&format!("{cres}==")).is_ok());
    assert!(get_three_ds_server_trans_id_from_cres("not-a-cres").is_err());
}

#[test]
fn three_ds_legs_refuse_an_empty_efs_token() {
    use domain_types::connector_types::ServerAuthenticationTokenResponseData;
    let token = |value: &str| ServerAuthenticationTokenResponseData {
        access_token: Secret::new(value.to_string()),
        token_type: Some("Bearer".to_string()),
        expires_in: Some(590),
    };
    assert!(get_bearer_token(None).is_err());
    assert!(get_bearer_token(Some(&token(""))).is_err());
    assert_eq!(
        get_bearer_token(Some(&token("abc"))).expect("token"),
        "Bearer abc"
    );
}

#[test]
fn three_ds_authenticate_response_parses_frictionless_challenge_and_error() {
    use ElavonThreeDsAuthenticateResponse as R;
    let frictionless: R = serde_json::from_str(
        r#"{"messageId":"m","aRes":{"messageVersion":"2.2.0","threeDSServerTransID":"t","dsTransID":"d","transStatus":"Y","authenticationValue":"cavv","eci":"05"}}"#,
    )
    .expect("ARes");
    assert!(matches!(frictionless, R::Result { creq: None, .. }));
    let challenge: R = serde_json::from_str(
        r#"{"messageId":"m","aRes":{"threeDSServerTransID":"t","transStatus":"C","acsURL":"https://acs"},"creq":"abc"}"#,
    )
    .expect("challenge");
    assert!(matches!(challenge, R::Result { creq: Some(_), .. }));
    let error: R = serde_json::from_str(
        r#"{"messageId":"m","error":{"errorCode":"201","errorDescription":"Missing required data element","threeDSServerTransID":"t"}}"#,
    )
    .expect("error");
    assert!(matches!(error, R::Error { .. }));
}

#[test]
fn three_ds_challenge_result_response_parses_success_failure_and_error() {
    use common_enums::TransactionStatus;
    use ElavonThreeDsChallengeResultResponse as R;
    let success: R = serde_json::from_str(
        r#"{"messageType":"RReq","messageVersion":"2.2.0","threeDSServerTransID":"t","dsTransID":"d","acsTransID":"a","transStatus":"Y","authenticationValue":"cavv","eci":"05"}"#,
    )
    .expect("RReq");
    match success {
        R::Result(result) => {
            assert_eq!(result.trans_status, TransactionStatus::Success);
            assert_eq!(result.eci.as_deref(), Some("05"));
            assert_eq!(
                result.authentication_value.map(|value| value.expose()),
                Some("cavv".to_string())
            );
        }
        R::Error { .. } => panic!("expected a challenge result"),
    }
    let failed: R = serde_json::from_str(
        r#"{"threeDSServerTransID":"t","transStatus":"N","transStatusReason":"01"}"#,
    )
    .expect("failed RReq");
    assert!(matches!(
        failed,
        R::Result(ref result) if result.trans_status == TransactionStatus::Failure
            && result.trans_status_reason.as_deref() == Some("01")
    ));
    let error: R = serde_json::from_str(
        r#"{"error":{"errorCode":"305","errorComponent":"S","errorDescription":"Transaction not found","threeDSServerTransID":"t"}}"#,
    )
    .expect("error");
    assert!(matches!(
        error,
        R::Error { ref error } if error.error_code.as_deref() == Some("305")
    ));
}

#[test]
fn cres_from_another_authentication_is_refused() {
    assert!(check_cres_belongs_to_authentication("t-1", None).is_ok());
    assert!(check_cres_belongs_to_authentication("t-1", Some("t-1")).is_ok());
    assert!(check_cres_belongs_to_authentication("t-2", Some("t-1")).is_err());
}

#[test]
fn echoed_challenge_ares_goes_to_post_authenticate_not_authorize() {
    use common_enums::{AuthenticationType, PaymentMethod};
    use domain_types::payment_method_data::DefaultPCIHolder;
    use interfaces::connector_types::{AuthenticationStep, RedirectState, ValidationTrait};

    use crate::connectors::Elavon;

    let a_res = |body: &str| match serde_json::from_str::<ElavonThreeDsAuthenticateResponse>(body)
        .expect("ARes")
    {
        ElavonThreeDsAuthenticateResponse::Result { a_res, .. } => a_res.authentication_data(),
        ElavonThreeDsAuthenticateResponse::Error { .. } => panic!("expected an ARes"),
    };
    let challenge = a_res(
        r#"{"aRes":{"threeDSServerTransID":"t","dsTransID":"d","transStatus":"C","acsURL":"https://acs"},"creq":"abc"}"#,
    );
    let frictionless = a_res(
        r#"{"aRes":{"threeDSServerTransID":"t","dsTransID":"d","transStatus":"Y","authenticationValue":"cavv","eci":"05"}}"#,
    );
    let connector = Elavon::<DefaultPCIHolder>::new();
    let step = |state, data| {
        connector.next_authentication_step(
            AuthenticationType::ThreeDs,
            PaymentMethod::Card,
            state,
            None,
            None,
            Some(data),
        )
    };
    assert_eq!(
        step(RedirectState::RedirectWithParams, &challenge),
        AuthenticationStep::PostAuthenticate
    );
    assert_eq!(
        step(RedirectState::InitialRequest, &frictionless),
        AuthenticationStep::Authorize
    );
}

#[test]
fn google_pay_request_carries_external_three_ds_results_only_when_given() {
    let request = |three_ds| WalletPaymentRequest {
        ssl_transaction_type: TransactionType::CcSale,
        ssl_account_id: Secret::new("account".to_string()),
        ssl_user_id: Secret::new("user".to_string()),
        ssl_pin: Secret::new("pin".to_string()),
        ssl_vendor_id: None,
        ssl_amount: serde_json::from_str("\"1.00\"").expect("amount"),
        ssl_transaction_source: "X_HPP",
        ssl_google_pay: Secret::new("{}".to_string()),
        ssl_email: None,
        ssl_first_name: None,
        ssl_last_name: None,
        ssl_avs_address: None,
        ssl_avs_zip: None,
        ssl_customer_code: None,
        ssl_invoice_number: None,
        ssl_add_token: None,
        ssl_get_token: None,
        ssl_cit_mit_cof_indicator: None,
        three_ds,
    };
    let xml = |request: &WalletPaymentRequest| {
        quick_xml::se::to_string_with_root("txn", request).expect("Converge XML")
    };

    let with_results = xml(&request(Some(ElavonThreeDsFields {
        ssl_eci_ind: 5,
        ssl_3dsecure_value: Some(Secret::new("cavv".to_string())),
        ssl_program_protocol: Some(2),
        ssl_dir_server_tran_id: Some("ds-id".to_string()),
        ssl_3ds_server_trans_id: Some("server-id".to_string()),
        ssl_3ds_message_version: Some("2.2.0".to_string()),
        ssl_3ds_trans_status: Some(common_enums::TransactionStatus::Success),
    })));
    for field in [
        "<ssl_eci_ind>5</ssl_eci_ind>",
        "<ssl_3dsecure_value>cavv</ssl_3dsecure_value>",
        "<ssl_program_protocol>2</ssl_program_protocol>",
        "<ssl_dir_server_tran_id>ds-id</ssl_dir_server_tran_id>",
        "<ssl_3ds_server_trans_id>server-id</ssl_3ds_server_trans_id>",
        "<ssl_3ds_message_version>2.2.0</ssl_3ds_message_version>",
        "<ssl_3ds_trans_status>Y</ssl_3ds_trans_status>",
    ] {
        assert!(
            with_results.contains(field),
            "{field} missing from {with_results}"
        );
    }

    assert!(!xml(&request(None)).contains("ssl_eci_ind"));
}

#[test]
fn export_webhook_maps_results_and_ignores_gateway_errors() {
    use domain_types::connector_types::EventType;
    let export = |body: &str| -> ElavonExportWebhook {
        serde_urlencoded::from_str(body).expect("form body")
    };
    assert_eq!(
        export("ssl_txn_id=t&ssl_transaction_type=SALE&ssl_result=0").event_type(),
        EventType::PaymentIntentSuccess
    );
    assert_eq!(
        export("ssl_txn_id=t&ssl_transaction_type=ccauthonly&ssl_result=1").event_type(),
        EventType::PaymentIntentAuthorizationFailure
    );
    assert_eq!(
        export("ssl_txn_id=t&ssl_transaction_type=RETURN&ssl_result=0").event_type(),
        EventType::RefundSuccess
    );
    // A gateway error names the transaction but decides nothing about it.
    assert_eq!(
        export("ssl_txn_id=t&ssl_transaction_type=COMPLETE&errorCode=5040").event_type(),
        EventType::IncomingWebhookEventUnspecified
    );
    assert_eq!(
        export("errorCode=4025&errorMessage=x").event_type(),
        EventType::IncomingWebhookEventUnspecified
    );
    assert_eq!(
        export("ssl_txn_id=t&ssl_transaction_type=VOID&ssl_result=0").event_type(),
        EventType::IncomingWebhookEventUnspecified
    );
    assert_eq!(
        export("ssl_txn_id=t&ssl_transaction_type=CCCOMPLETE&ssl_result=0").event_type(),
        EventType::PaymentIntentCaptureSuccess
    );
    assert_eq!(
        export("ssl_txn_id=t&ssl_transaction_type=ccdelete&ssl_result=0").event_type(),
        EventType::PaymentIntentCancelled
    );
    // A blank id cannot be matched, so the export must not claim an event.
    assert_eq!(
        export("ssl_txn_id=&ssl_transaction_type=SALE&ssl_result=0").event_type(),
        EventType::IncomingWebhookEventUnspecified
    );
    // FORCE is a standalone sale with its own id, not the capture of an earlier auth.
    assert_eq!(
        export("ssl_txn_id=t&ssl_transaction_type=CCFORCE&ssl_result=0").event_type(),
        EventType::IncomingWebhookEventUnspecified
    );
    // An unknown or empty type is still a valid export, not a parse failure.
    assert_eq!(
        export("ssl_txn_id=t&ssl_transaction_type=&ssl_result=0").event_type(),
        EventType::IncomingWebhookEventUnspecified
    );
}

fn export_request(
    body: &str,
    authorization: Option<&str>,
) -> domain_types::connector_types::RequestDetails {
    domain_types::connector_types::RequestDetails {
        method: domain_types::connector_types::HttpMethod::Post,
        uri: None,
        headers: authorization
            .map(|value| ("authorization".to_string(), value.to_string()))
            .into_iter()
            .collect(),
        body: body.as_bytes().to_vec(),
        query_params: None,
    }
}

#[test]
fn export_webhook_source_is_verified_by_basic_auth() {
    use base64::Engine;
    use domain_types::{
        connector_types::ConnectorWebhookSecrets, payment_method_data::DefaultPCIHolder,
    };
    use interfaces::webhooks::IncomingWebhook;

    use crate::connectors::Elavon;

    let connector = Elavon::<DefaultPCIHolder>::new();
    let secret = |value: &str| {
        Some(ConnectorWebhookSecrets {
            secret: value.as_bytes().to_vec(),
            additional_secret: None,
        })
    };
    let basic = |value: &str| {
        format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(value)
        )
    };
    let verify = |authorization: Option<&str>, secrets| {
        connector
            .verify_webhook_source(
                export_request(
                    "ssl_txn_id=t&ssl_transaction_type=SALE&ssl_result=0",
                    authorization,
                ),
                secrets,
                None,
            )
            .expect("verification result")
    };
    let good = basic("user:pass");
    assert!(verify(Some(&good), secret("user:pass")));
    assert!(!verify(Some(&basic("user:wrong")), secret("user:pass")));
    assert!(!verify(None, secret("user:pass")));
    assert!(!verify(Some(&good), secret("")));
    assert!(!verify(Some(&good), None));
}

#[test]
fn export_webhook_reference_is_a_refund_only_for_returns() {
    use domain_types::{
        connector_types::WebhookResourceReference, payment_method_data::DefaultPCIHolder,
    };
    use interfaces::webhooks::IncomingWebhook;

    use crate::connectors::Elavon;

    let connector = Elavon::<DefaultPCIHolder>::new();
    let reference = |body: &str| {
        connector
            .get_webhook_event_reference(export_request(body, None))
            .expect("reference")
    };
    assert!(matches!(
        reference("ssl_txn_id=r1&ssl_transaction_type=RETURN&ssl_result=0"),
        Some(WebhookResourceReference::Refund(ref refund))
            if refund.connector_refund_id.as_deref() == Some("r1")
    ));
    for transaction_type in ["SALE", "AUTHONLY", "COMPLETE", "DELETE"] {
        assert!(
            matches!(
                reference(&format!("ssl_txn_id=p1&ssl_transaction_type={transaction_type}&ssl_result=0")),
                Some(WebhookResourceReference::Payment(ref payment))
                    if payment.connector_transaction_id.as_deref() == Some("p1")
            ),
            "{transaction_type}"
        );
    }
    assert!(reference("ssl_txn_id=v1&ssl_transaction_type=VOID&ssl_result=0").is_none());
    assert!(reference("ssl_txn_id=&ssl_transaction_type=SALE&ssl_result=0").is_none());
}
