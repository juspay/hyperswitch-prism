#![allow(clippy::unwrap_used)]

use super::transformers::{TravelhubPaymentsRequest, TravelhubPaymentsResponse};
use super::{Travelhub, TravelhubRouterData};
use crate::types::ResponseRouterData;
use common_enums::{AttemptStatus, AuthenticationType, CaptureMethod, Currency};
use domain_types::{
    connector_flow::{Authorize, PSync},
    connector_types::{
        PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData, PaymentsSyncData,
    },
    payment_method_data::{Card, DefaultPCIHolder, PaymentMethodData, RawCardNumber},
    router_data::{ConnectorSpecificConfig, ErrorResponse},
    router_data_v2::RouterDataV2,
    router_response_types::RedirectForm,
};
use hyperswitch_masking::Secret;
use serde_json::{json, Value};

type AuthorizeData = RouterDataV2<
    Authorize,
    PaymentFlowData,
    PaymentsAuthorizeData<DefaultPCIHolder>,
    PaymentsResponseData,
>;

fn authorize_data() -> AuthorizeData {
    let mut data = RouterDataV2 {
        flow: std::marker::PhantomData,
        connector_config: ConnectorSpecificConfig::Travelhub {
            username: Secret::new("test-user".into()),
            password: Secret::new("test-password".into()),
            merchant_id: Secret::new("test-merchant".into()),
            base_url: None,
        },
        resource_common_data: PaymentFlowData {
            merchant_id: Default::default(),
            customer_id: Default::default(),
            connector_customer: Default::default(),
            payment_id: Default::default(),
            attempt_id: Default::default(),
            status: Default::default(),
            payment_method: Default::default(),
            payment_method_type: Default::default(),
            description: Default::default(),
            return_url: Default::default(),
            address: Default::default(),
            auth_type: Default::default(),
            connector_feature_data: Default::default(),
            captured_money: Default::default(),
            capturable_money: Default::default(),
            money: Default::default(),
            access_token: Default::default(),
            session_token: Default::default(),
            reference_id: Default::default(),
            connector_order_id: Default::default(),
            preprocessing_id: Default::default(),
            connector_api_version: Default::default(),
            connector_request_reference_id: Default::default(),
            test_mode: Default::default(),
            connector_http_status_code: Default::default(),
            connector_response_headers: Default::default(),
            external_latency: Default::default(),
            connectors: Default::default(),
            raw_connector_response: Default::default(),
            typed_connector_response: Default::default(),
            raw_connector_request: Default::default(),
            typed_connector_request: Default::default(),
            vault_headers: Default::default(),
            connector_response: Default::default(),
            recurring_mandate_payment_data: Default::default(),
            order_details: Default::default(),
            authorized_money: Default::default(),
            l2_l3_data: Default::default(),
            merchant_request_id: Default::default(),
            sender_payment_instrument_id: Default::default(),
            connector_returned_payment_method_details: Default::default(),
            settlement_status: Default::default(),
            raw_connector_status: Default::default(),
        },
        request: PaymentsAuthorizeData {
            purpose_of_payment: None,
            payment_method_data: PaymentMethodData::Card(Card::default()),
            money: common_utils::types::Money::zero(Currency::Unspecified),
            order_tax_amount: Default::default(),
            surcharge_money: Default::default(),
            email: Default::default(),
            customer_document_details: Default::default(),
            customer_date_of_birth: Default::default(),
            customer_name: Default::default(),
            currency: Default::default(),
            confirm: Default::default(),
            billing_descriptor: Default::default(),
            capture_method: Default::default(),
            router_return_url: Default::default(),
            webhook_url: Default::default(),
            complete_authorize_url: Default::default(),
            mandate_id: Default::default(),
            setup_future_usage: Default::default(),
            off_session: Default::default(),
            browser_info: Default::default(),
            order_category: Default::default(),
            session_token: Default::default(),
            access_token: Default::default(),
            customer_acceptance: Default::default(),
            enrolled_for_3ds: Default::default(),
            related_transaction_id: Default::default(),
            payment_experience: Default::default(),
            payment_method_type: Default::default(),
            customer_id: Default::default(),
            request_incremental_authorization: Default::default(),
            metadata: Default::default(),
            authentication_data: Default::default(),
            split_payments: Default::default(),
            split_settlement: Default::default(),
            merchant_order_id: Default::default(),
            shipping_cost: Default::default(),
            merchant_account_id: Default::default(),
            integrity_object: Default::default(),
            integrity_specifications: Default::default(),
            merchant_config_currency: Default::default(),
            all_keys_required: Default::default(),
            request_extended_authorization: Default::default(),
            enable_overcapture: Default::default(),
            setup_mandate_details: Default::default(),
            connector_feature_data: Default::default(),
            connector_testing_data: Default::default(),
            payment_channel: Default::default(),
            enable_partial_authorization: Default::default(),
            locale: Default::default(),
            redirect_response: Default::default(),
            threeds_method_comp_ind: Default::default(),
            continue_redirection_url: Default::default(),
            tokenization: Default::default(),
            mit_category: Default::default(),
            domain_data: Default::default(),
            risk_assessment_data: Default::default(),
            partner_merchant_identifier_details: Default::default(),
            currency_conversion_data: Default::default(),
            is_account_funding_transaction: Default::default(),
            recipient_details: Default::default(),
            sender_details: Default::default(),
            additional_connector_details: Default::default(),
            customer: Default::default(),
            business_country: Default::default(),
            merchant_details: None,
            enable_avs_check: Default::default(),
            enable_account_name_verification: Default::default(),
            payment_expiry: None,
            is_stored_credential: Default::default(),
        },
        response: Err(ErrorResponse::default()),
    };
    data.resource_common_data.auth_type = AuthenticationType::ThreeDs;
    data.resource_common_data.connector_request_reference_id = "order-1".into();
    data.resource_common_data.address = domain_types::payment_address::PaymentAddress::new(
        None,
        Some(domain_types::payment_address::Address {
            address: Some(domain_types::payment_address::AddressDetails {
                country: Some(common_enums::CountryAlpha2::US),
                ..Default::default()
            }),
            ..Default::default()
        }),
        None,
        None,
    );
    data.request.currency = Currency::BRL;
    data.request.money = serde_json::from_value(json!({
        "amount": 100,
        "currency": Currency::BRL,
    }))
    .unwrap();
    data.request.capture_method = Some(CaptureMethod::Automatic);
    data.request.router_return_url = Some("https://merchant.example/return".into());
    data.request.payment_method_data = PaymentMethodData::Card(Card {
        card_number: RawCardNumber("4111111111111111".parse().unwrap()),
        card_exp_month: Secret::new("12".into()),
        card_exp_year: Secret::new("2030".into()),
        card_cvc: Secret::new("123".into()),
        ..Default::default()
    });
    data
}

fn request(
    data: AuthorizeData,
) -> Result<
    TravelhubPaymentsRequest<DefaultPCIHolder>,
    error_stack::Report<domain_types::errors::IntegrationError>,
> {
    TravelhubPaymentsRequest::try_from(TravelhubRouterData {
        connector: Travelhub::<DefaultPCIHolder>::new().clone(),
        router_data: data,
    })
}

#[test]
fn three_ds_requests_travelhub_authentication_and_return_urls() {
    let value = serde_json::to_value(request(authorize_data()).unwrap()).unwrap();
    let card = value.pointer("/payment/paymentCard").unwrap();
    assert_eq!(
        card.get("authentication").and_then(Value::as_bool),
        Some(true)
    );
    assert!(card.get("request3DS").is_none());
    let action_redirects = value
        .get("actionRedirect")
        .and_then(Value::as_array)
        .unwrap();
    for name in ["ACCEPTED", "DECLINED", "CANCELLED", "ERROR", "PENDING"] {
        assert!(action_redirects.iter().any(|entry| {
            entry.get("name").and_then(Value::as_str) == Some(name)
                && entry.get("value").and_then(Value::as_str)
                    == Some("https://merchant.example/return")
        }));
    }
}

#[test]
fn no_three_ds_still_skips_authentication_without_a_return_url() {
    let mut data = authorize_data();
    data.resource_common_data.auth_type = AuthenticationType::NoThreeDs;
    data.request.router_return_url = None;
    let value = serde_json::to_value(request(data).unwrap()).unwrap();
    assert_eq!(
        value
            .pointer("/payment/paymentCard/authentication")
            .and_then(Value::as_bool),
        Some(false)
    );
    assert!(value.get("actionRedirect").is_none());
}

#[test]
fn managed_three_ds_requires_a_return_url() {
    let mut data = authorize_data();
    data.request.router_return_url = None;
    let err = request(data).unwrap_err();
    assert!(format!("{err:?}").contains("return_url"));
}

#[test]
fn documented_hosted_redirect_is_returned_to_the_browser() {
    let response: TravelhubPaymentsResponse = serde_json::from_value(json!({
        "transactionId": "travelhub-1", "orderId": "order-1", "result": "REDIRECTED",
        "redirect": {"url": "https://checkout.example/3ds", "parameters": null}, "response3DS": null
    }))
    .unwrap();
    let result = AuthorizeData::try_from(ResponseRouterData {
        response,
        router_data: authorize_data(),
        http_code: 200,
    })
    .unwrap();
    assert_eq!(
        result.resource_common_data.status,
        AttemptStatus::AuthenticationPending
    );
    let redirect = match result.response.unwrap() {
        PaymentsResponseData::TransactionResponse {
            redirection_data, ..
        } => redirection_data,
        _ => None,
    }
    .unwrap();
    let (endpoint, method) = match *redirect {
        RedirectForm::Form {
            endpoint, method, ..
        } => Some((endpoint, method)),
        _ => None,
    }
    .unwrap();
    assert_eq!(endpoint, "https://checkout.example/3ds");
    assert_eq!(method, common_utils::Method::Get);
}

#[test]
fn external_authentication_is_forwarded_without_reauthenticating() {
    let mut data = authorize_data();
    data.request.router_return_url = None;
    data.request.authentication_data = Some(
        serde_json::from_value(json!({
            "cavv": "external-cavv", "eci": "05", "ds_trans_id": "directory-transaction"
        }))
        .unwrap(),
    );
    let value = serde_json::to_value(request(data).unwrap()).unwrap();
    let card = value.pointer("/payment/paymentCard").unwrap();
    assert_eq!(
        card.get("authentication").and_then(Value::as_bool),
        Some(false)
    );
    let request_3ds = card.get("request3DS").unwrap();
    assert_eq!(
        request_3ds.get("cavv").and_then(Value::as_str),
        Some("external-cavv")
    );
    assert_eq!(request_3ds.get("eci").and_then(Value::as_str), Some("05"));
    assert!(value.get("actionRedirect").is_none());
}

#[test]
fn blank_return_url_is_rejected_for_managed_authentication() {
    let mut data = authorize_data();
    data.request.router_return_url = Some("   ".into());
    assert!(request(data).is_err());
}

#[test]
fn redirected_without_a_destination_is_rejected() {
    for redirect in [Value::Null, json!({"url": ""}), json!({"url": "   "})] {
        let response: TravelhubPaymentsResponse = serde_json::from_value(json!({
            "transactionId": "travelhub-1", "result": "REDIRECTED", "redirect": redirect
        }))
        .unwrap();
        assert!(AuthorizeData::try_from(ResponseRouterData {
            response,
            router_data: authorize_data(),
            http_code: 200
        })
        .is_err());
    }
}

#[test]
fn hosted_redirect_takes_precedence_over_legacy_acs_data() {
    let response: TravelhubPaymentsResponse = serde_json::from_value(json!({
        "transactionId": "travelhub-1", "result": "REDIRECTED",
        "redirect": {"url": "https://checkout.example/3ds"},
        "response3DS": {"acsURL": "https://acs.example/challenge", "paReq": "challenge"}
    }))
    .unwrap();
    let result = AuthorizeData::try_from(ResponseRouterData {
        response,
        router_data: authorize_data(),
        http_code: 200,
    })
    .unwrap();
    let redirect = match result.response.unwrap() {
        PaymentsResponseData::TransactionResponse {
            redirection_data, ..
        } => redirection_data,
        _ => None,
    }
    .unwrap();
    let (endpoint, method) = match *redirect {
        RedirectForm::Form {
            endpoint, method, ..
        } => Some((endpoint, method)),
        _ => None,
    }
    .unwrap();
    assert_eq!(endpoint, "https://checkout.example/3ds");
    assert_eq!(method, common_utils::Method::Get);
}

#[test]
fn sync_distinguishes_authorization_capture_and_authentication_only() {
    type SyncData = RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>;
    for (capture_method, result, expected) in [
        (CaptureMethod::Manual, "APPROVED", AttemptStatus::Authorized),
        (CaptureMethod::Automatic, "APPROVED", AttemptStatus::Charged),
        (CaptureMethod::Manual, "CAPTURED", AttemptStatus::Charged),
        (
            CaptureMethod::Automatic,
            "AUTHENTICATED",
            AttemptStatus::Pending,
        ),
        (
            CaptureMethod::Automatic,
            "PENDING_COMPLETION",
            AttemptStatus::Pending,
        ),
        (
            CaptureMethod::Automatic,
            "REDIRECTED",
            AttemptStatus::AuthenticationPending,
        ),
        (CaptureMethod::Automatic, "DECLINED", AttemptStatus::Failure),
        (CaptureMethod::Automatic, "CANCELLED", AttemptStatus::Voided),
    ] {
        let initial = authorize_data();
        let router_data = SyncData {
            flow: std::marker::PhantomData,
            resource_common_data: initial.resource_common_data,
            connector_config: initial.connector_config,
            request: PaymentsSyncData {
                capture_method: Some(capture_method),
                money: initial.request.money,
                ..Default::default()
            },
            response: Err(ErrorResponse::default()),
        };
        let response: TravelhubPaymentsResponse = serde_json::from_value(json!({
            "transactionId": "travelhub-1", "orderId": "order-1", "result": result
        }))
        .unwrap();
        let converted = SyncData::try_from(ResponseRouterData {
            response,
            router_data,
            http_code: 200,
        })
        .unwrap();
        assert_eq!(converted.resource_common_data.status, expected, "{result}");
    }
}

#[test]
fn browser_return_cannot_supply_authoritative_payment_data() {
    use domain_types::connector_types::{HttpMethod, RequestDetails};
    use interfaces::connector_types::VerifyRedirectResponse;
    let connector = Travelhub::<DefaultPCIHolder>::new();
    let request = RequestDetails {
        method: HttpMethod::Get,
        uri: None,
        headers: Default::default(),
        body: vec![],
        query_params: Some(
            json!({
                "transactionId": "different-transaction", "statusCode": "APPROVED",
                "paymentAmount": "1", "orderSignature": "forged"
            })
            .to_string(),
        ),
    };
    assert!(!connector
        .verify_redirect_response_source(&request, None)
        .unwrap());
    let response = connector.process_redirect_response(&request, None).unwrap();
    assert!(response.status.is_none());
    assert!(response.resource_id.is_none());
    assert!(response.response_money.is_none());
}

#[test]
fn zero_value_card_validation_does_not_capture() {
    for capture_method in [
        None,
        Some(CaptureMethod::Automatic),
        Some(CaptureMethod::Manual),
    ] {
        let mut data = authorize_data();
        data.request.money = common_utils::types::Money::zero(Currency::USD);
        data.request.currency = Currency::USD;
        data.request.capture_method = capture_method;
        let payload = serde_json::to_value(request(data).unwrap()).unwrap();
        assert_eq!(payload.get("amount"), Some(&json!(0)));
        assert_eq!(payload.get("capture"), Some(&json!(false)));
        assert_eq!(payload.get("currency"), Some(&json!("USD")));
    }
}

#[test]
fn zero_value_approval_is_authorized_for_authorize_and_sync() {
    for capture_method in [
        None,
        Some(CaptureMethod::Automatic),
        Some(CaptureMethod::Manual),
    ] {
        let mut data = authorize_data();
        data.request.money = common_utils::types::Money::zero(Currency::USD);
        data.request.capture_method = capture_method;
        let response: TravelhubPaymentsResponse = serde_json::from_value(json!({
            "transactionId": "zero-auth", "result": "APPROVED"
        }))
        .unwrap();
        let result = AuthorizeData::try_from(ResponseRouterData {
            response,
            router_data: data,
            http_code: 200,
        })
        .unwrap();
        assert_eq!(
            result.resource_common_data.status,
            AttemptStatus::Authorized
        );
        let sync = RouterDataV2::<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData> {
            flow: std::marker::PhantomData,
            resource_common_data: result.resource_common_data,
            connector_config: result.connector_config,
            request: PaymentsSyncData {
                money: common_utils::types::Money::zero(Currency::USD),
                capture_method,
                ..Default::default()
            },
            response: Err(ErrorResponse::default()),
        };
        let response: TravelhubPaymentsResponse =
            serde_json::from_value(json!({"transactionId": "zero-auth", "result": "APPROVED"}))
                .unwrap();
        let result = RouterDataV2::<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>::try_from(ResponseRouterData { response, router_data: sync, http_code: 200 }).unwrap();
        assert_eq!(
            result.resource_common_data.status,
            AttemptStatus::Authorized
        );
    }
}

#[test]
fn nonzero_capture_intent_is_preserved() {
    for (method, capture) in [
        (CaptureMethod::Automatic, true),
        (CaptureMethod::Manual, false),
    ] {
        let mut data = authorize_data();
        data.request.capture_method = Some(method);
        let payload = serde_json::to_value(request(data).unwrap()).unwrap();
        assert_eq!(payload.get("amount"), Some(&json!(100)));
        assert_eq!(payload.get("capture"), Some(&json!(capture)));
    }
}

#[test]
fn business_failure_preserves_gateway_messages_and_falls_back_to_result() {
    for (messages, code, message, reason) in [
        (
            json!({"code":"1010", "description":"declined payment with status REJECTED",
                "message":[{"code":"430900", "level":"ERROR", "description":"No valid providers found for property combination"}]}),
            "1010",
            "declined payment with status REJECTED",
            Some("430900: No valid providers found for property combination"),
        ),
        (Value::Null, "DECLINED", "DECLINED", None),
        (json!({"code":"1010"}), "1010", "DECLINED", None),
        (
            json!({"description":"declined", "message":[]}),
            "DECLINED",
            "declined",
            None,
        ),
    ] {
        let response: TravelhubPaymentsResponse = serde_json::from_value(json!({
            "transactionId":"FU7CBZH3LGGA79T", "result":"DECLINED", "messages": messages
        }))
        .unwrap();
        let result = AuthorizeData::try_from(ResponseRouterData {
            response,
            router_data: authorize_data(),
            http_code: 200,
        })
        .unwrap();
        assert_eq!(result.resource_common_data.status, AttemptStatus::Failure);
        let raw = result.resource_common_data.raw_connector_status.unwrap();
        assert_eq!(raw.code.as_deref(), Some(code));
        assert_eq!(raw.message.as_deref(), Some(message));
        assert_eq!(raw.reason.as_deref(), reason);
        let error = result.response.unwrap_err();
        assert_eq!(error.code, code);
        assert_eq!(error.message, message);
        assert_eq!(error.reason.as_deref(), reason);
        assert_eq!(
            error.connector_transaction_id.as_deref(),
            Some("FU7CBZH3LGGA79T")
        );
    }
}

#[test]
fn card_authorization_requires_billing_country() {
    let mut data = authorize_data();
    data.resource_common_data.address = Default::default();
    assert!(request(data).is_err());
}

fn google_pay_data(cryptogram: Option<&str>) -> AuthorizeData {
    use domain_types::payment_method_data::{
        GooglePayDecryptedData, GooglePayPaymentMethodInfo, GooglePayWalletData,
        GpayTokenizationData, WalletData,
    };
    let mut data = authorize_data();
    data.resource_common_data.customer_id =
        Some(serde_json::from_value(json!("customer-1")).unwrap());
    data.request.browser_info = Some(
        serde_json::from_value(json!({
            "accept_header":"text/html", "user_agent":"test-browser", "language":"en-US",
            "ip_address":"127.0.0.1", "time_zone":-330, "java_enabled":false,
            "java_script_enabled":true, "color_depth":24, "screen_height":1080, "screen_width":1920
        }))
        .unwrap(),
    );
    data.request.payment_method_data =
        PaymentMethodData::Wallet(WalletData::GooglePay(Box::new(GooglePayWalletData {
            pm_type: "CARD".into(),
            description: "test card".into(),
            info: GooglePayPaymentMethodInfo {
                card_network: "VISA".into(),
                card_details: "1111".into(),
                assurance_details: None,
            },
            tokenization_data: GpayTokenizationData::Decrypted(GooglePayDecryptedData {
                application_primary_account_number: "4111111111111111".parse().unwrap(),
                card_exp_month: Secret::new("12".into()),
                card_exp_year: Secret::new("2030".into()),
                cryptogram: cryptogram.map(|v| Secret::new(v.to_string())),
                eci_indicator: Some("7".into()),
            }),
        })));
    data
}

#[test]
fn google_pay_pan_only_three_ds_sends_customer_device_and_redirects() {
    let data = google_pay_data(None);
    let payload = serde_json::to_value(request(data.clone()).unwrap()).unwrap();
    assert_eq!(
        payload.pointer("/payment/googlePay/card/authMethod"),
        Some(&json!("PAN_ONLY"))
    );
    assert_eq!(
        payload.pointer("/customer/customerId"),
        Some(&json!("customer-1"))
    );
    assert_eq!(
        payload.pointer("/customer/device/timezoneOffsetUtcMinutes"),
        Some(&json!(-330))
    );
    assert_eq!(
        payload.pointer("/customer/device/browserData/screenHeight"),
        Some(&json!("1080"))
    );
    assert_eq!(
        payload.pointer("/actionRedirect/0/value"),
        Some(&json!("https://merchant.example/return"))
    );
    assert!(payload
        .pointer("/payment/googlePay/card/cryptogram")
        .is_none());
    assert!(payload.pointer("/payment/googlePay/card/eci").is_none());
    let response: TravelhubPaymentsResponse = serde_json::from_value(json!({"transactionId":"gpay-1","result":"REDIRECTED","redirect":{"url":"https://checkout.example/3ds"}})).unwrap();
    let result = AuthorizeData::try_from(ResponseRouterData {
        response,
        router_data: data,
        http_code: 200,
    })
    .unwrap();
    assert_eq!(
        result.resource_common_data.status,
        AttemptStatus::AuthenticationPending
    );
    assert!(matches!(
        result.response.unwrap(),
        PaymentsResponseData::TransactionResponse {
            redirection_data: Some(_),
            ..
        }
    ));
}

#[test]
fn google_pay_cryptogram_uses_eci_and_skips_managed_three_ds() {
    let mut data = google_pay_data(Some("test-cryptogram"));
    data.request.browser_info = None;
    data.request.router_return_url = None;
    let payload = serde_json::to_value(request(data).unwrap()).unwrap();
    assert_eq!(
        payload.pointer("/payment/googlePay/card/authMethod"),
        Some(&json!("CRYPTOGRAM_3DS"))
    );
    assert_eq!(
        payload.pointer("/payment/googlePay/card/eci"),
        Some(&json!("7"))
    );
    assert_eq!(
        payload.pointer("/payment/googlePay/card/cryptogram"),
        Some(&json!("test-cryptogram"))
    );
    assert!(payload
        .pointer("/payment/googlePay/card/eciIndicator")
        .is_none());
    assert!(payload.get("actionRedirect").is_none());
}

#[test]
fn google_pay_pan_only_validates_three_ds_inputs() {
    let mut data = google_pay_data(None);
    data.request.router_return_url = None;
    assert!(request(data).is_err());
    let mut data = google_pay_data(None);
    data.request.browser_info = None;
    assert!(request(data).is_err());
    let mut data = google_pay_data(None);
    data.resource_common_data.customer_id = None;
    assert!(request(data).is_err());
    let mut data = google_pay_data(None);
    data.resource_common_data.auth_type = AuthenticationType::NoThreeDs;
    data.request.browser_info = None;
    data.request.router_return_url = None;
    assert!(request(data).is_ok());
}

#[test]
fn google_pay_approval_and_sync_preserve_capture_intent() {
    use domain_types::connector_types::PaymentsSyncData;
    for cryptogram in [None, Some("test-cryptogram")] {
        for (capture, status) in [
            (CaptureMethod::Automatic, AttemptStatus::Charged),
            (CaptureMethod::Manual, AttemptStatus::Authorized),
        ] {
            let mut data = google_pay_data(cryptogram);
            data.request.capture_method = Some(capture);
            let money = data.request.money.clone();
            let response: TravelhubPaymentsResponse =
                serde_json::from_value(json!({"transactionId":"gpay-1","result":"APPROVED"}))
                    .unwrap();
            let authorized = AuthorizeData::try_from(ResponseRouterData {
                response,
                router_data: data,
                http_code: 200,
            })
            .unwrap();
            assert_eq!(authorized.resource_common_data.status, status);
            let sync =
                RouterDataV2::<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData> {
                    flow: std::marker::PhantomData,
                    resource_common_data: authorized.resource_common_data,
                    connector_config: authorized.connector_config,
                    request: PaymentsSyncData {
                        money,
                        capture_method: Some(capture),
                        ..Default::default()
                    },
                    response: Err(ErrorResponse::default()),
                };
            let response: TravelhubPaymentsResponse =
                serde_json::from_value(json!({"transactionId":"gpay-1","result":"APPROVED"}))
                    .unwrap();
            let synced = RouterDataV2::<
                PSync,
                PaymentFlowData,
                PaymentsSyncData,
                PaymentsResponseData,
            >::try_from(ResponseRouterData {
                response,
                router_data: sync,
                http_code: 200,
            })
            .unwrap();
            assert_eq!(synced.resource_common_data.status, status);
        }
    }
}

// Test assertions intentionally fail with descriptive messages.
#[allow(clippy::expect_used, clippy::panic)]
mod webhook_tests {
    use base64::Engine;
    use common_enums::{AttemptStatus, CaptureMethod, Currency};
    use domain_types::{
        connector_types::{
            ConnectorWebhookSecrets, EventContext, EventType, HttpMethod, RequestDetails,
            ResponseId, WebhookResourceReference,
        },
        errors::WebhookError,
        payment_method_data::DefaultPCIHolder,
        router_data::ConnectorSpecificConfig,
    };
    use interfaces::webhooks::IncomingWebhook;
    use serde_json::json;

    use crate::connectors::travelhub::{
        transformers::{TravelhubConfirmation, TRAVELHUB_WEBHOOK_SAMPLE},
        Travelhub,
    };

    const APPROVED_BODY: &str = r#"{
      "merchantId": "00000000",
      "orderId": "test-order-approved",
      "transactionId": "TESTTXN00000001",
      "authorizationCode": "000001",
      "result": "APPROVED",
      "amount": 10100,
      "currency": "EUR",
      "paymentMethodCode": "108",
      "timestamp": "20260101000000",
      "token": "TE:A:gcconnect:T:00000000-0000-4000-8000-000000000001:P:108",
      "response3DS": {
        "cavv": "AAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        "eci": "5",
        "xid": "00000000000000000000",
        "exemptionOutput": { "exemptionRaised": "none", "exemptionRequest": "none" }
      },
      "cardInfo": { "cardNumber": "************0000", "expiryDate": "1230" }
    }"#;

    const CAPTURED_BODY: &str = r#"{
      "merchantId": "00000000",
      "orderId": "test-order-captured",
      "transactionId": "TESTTXN00000002",
      "authorizationCode": "000002",
      "result": "CAPTURED",
      "amount": 49200,
      "currency": "EUR",
      "paymentMethodCode": "108",
      "timestamp": "20260101000100",
      "response3DS": {
        "cavv": "AAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        "eci": "05",
        "threeDSecureVersion": "2.2.0",
        "directoryServerTransactionId": "00000000-0000-4000-8000-000000000002",
        "threeDServerTransactionId": "00000000-0000-4000-8000-000000000003",
        "exemptionOutput": { "exemptionRaised": "none", "exemptionRequest": "none" },
        "threeDSecureData": {
          "acsTransactionId": "00000000-0000-4000-8000-000000000004",
          "method": "frictionless",
          "utcTimestamp": "202601010000"
        }
      },
      "cardInfo": { "cardNumber": "************0000", "expiryDate": "1230" }
    }"#;

    fn connector() -> &'static Travelhub<DefaultPCIHolder> {
        Travelhub::new()
    }

    fn request(body: &str, authorization: Option<&str>) -> RequestDetails {
        RequestDetails {
            method: HttpMethod::Post,
            uri: Some("/webhooks/travelhub".to_string()),
            headers: authorization
                .map(|value| ("authorization".to_string(), value.to_string()))
                .into_iter()
                .collect(),
            body: body.as_bytes().to_vec(),
            query_params: None,
        }
    }

    fn confirmation_body(result: &str, amount: Option<i64>) -> String {
        let mut body = json!({
            "merchantId": "00000000",
            "orderId": "order-123",
            "transactionId": "transaction-456",
            "result": result,
            "currency": "EUR",
            "paymentMethodCode": "108",
            "timestamp": "20260101000100"
        });
        if let Some(amount) = amount {
            body.as_object_mut()
                .expect("confirmation fixture must be an object")
                .insert("amount".to_string(), json!(amount));
        }
        body.to_string()
    }

    fn webhook_secret(value: &str) -> Option<ConnectorWebhookSecrets> {
        Some(ConnectorWebhookSecrets {
            secret: value.as_bytes().to_vec(),
            additional_secret: None,
        })
    }

    fn basic(credentials: &str) -> String {
        format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(credentials)
        )
    }

    fn verify(
        authorization: Option<String>,
        secret: Option<ConnectorWebhookSecrets>,
        config: Option<ConnectorSpecificConfig>,
    ) -> bool {
        connector()
            .verify_webhook_source(
                request(APPROVED_BODY, authorization.as_deref()),
                secret,
                config,
            )
            .expect("Basic verification should return a boolean")
    }

    #[test]
    fn supplier_confirmation_samples_parse_with_nested_fields_and_amounts() {
        for (body, transaction_id, minor_amount, status) in [
            (
                APPROVED_BODY,
                "TESTTXN00000001",
                10100,
                AttemptStatus::Authorized,
            ),
            (
                CAPTURED_BODY,
                "TESTTXN00000002",
                49200,
                AttemptStatus::CaptureInitiated,
            ),
        ] {
            let details = connector()
                .process_payment_webhook(request(body, None), None, None, None)
                .expect("supplier sample should be processed");
            assert_eq!(details.status, status);
            assert_eq!(
                details.connector_request_reference_id.as_deref(),
                if minor_amount == 10100 {
                    Some("test-order-approved")
                } else {
                    Some("test-order-captured")
                }
            );
            match details.resource_id.as_ref() {
                Some(ResponseId::ConnectorTransactionId(id)) => assert_eq!(id, transaction_id),
                other => panic!("unexpected sample resource ID: {other:?}"),
            }
            let money = details.amount.as_ref().expect("sample amount");
            assert_eq!(money.amount().get_amount_as_i64(), minor_amount);
            assert_eq!(money.currency(), Currency::EUR);
            assert_eq!(details.raw_connector_response.as_deref(), Some(body));

            let confirmation: TravelhubConfirmation =
                serde_json::from_str(body).expect("Confirmation schema");
            let response3ds = confirmation.response3ds.as_ref().expect("response3DS");
            let card_info = confirmation.card_info.as_ref().expect("cardInfo");
            assert!(confirmation.token.is_some() || minor_amount == 49200);
            if minor_amount == 10100 {
                assert_eq!(response3ds.eci.as_deref(), Some("5"));
                assert_eq!(
                    response3ds
                        .exemption_output
                        .as_ref()
                        .and_then(|output| output.exemption_raised.as_deref()),
                    Some("none")
                );
                assert_eq!(card_info.expiry_date.as_deref(), Some("1230"));
            } else {
                assert_eq!(response3ds.eci.as_deref(), Some("05"));
                let secure_data = response3ds
                    .three_ds_secure_data
                    .as_ref()
                    .expect("threeDSecureData");
                assert_eq!(secure_data.method.as_deref(), Some("frictionless"));
                assert_eq!(
                    secure_data.acs_transaction_id.as_deref(),
                    Some("00000000-0000-4000-8000-000000000004")
                );
                assert_eq!(card_info.card_number.as_deref(), Some("************0000"));
            }
        }
    }

    #[test]
    fn every_confirmation_result_maps_to_the_expected_event_type() {
        for (result, expected) in [
            ("APPROVED", EventType::PaymentIntentAuthorizationSuccess),
            ("DECLINED", EventType::PaymentIntentFailure),
            ("REDIRECTED", EventType::PaymentActionRequired),
            ("ERROR", EventType::IncomingWebhookEventUnspecified),
            ("CANCELLED", EventType::PaymentIntentCancelled),
            ("CAPTURED", EventType::PaymentIntentProcessing),
            ("REFUNDED", EventType::IncomingWebhookEventUnspecified),
            ("PENDING", EventType::PaymentIntentProcessing),
            ("INVALID", EventType::IncomingWebhookEventUnspecified),
            ("SETTLED", EventType::PaymentIntentSuccess),
            ("FUTURE_RESULT", EventType::IncomingWebhookEventUnspecified),
        ] {
            let actual = connector()
                .get_event_type(request(&confirmation_body(result, Some(10100)), None))
                .expect("event type");
            assert_eq!(actual, expected, "{result}");
        }
    }

    #[test]
    fn payment_statuses_do_not_infer_capture_from_configuration() {
        for (result, expected) in [
            ("APPROVED", AttemptStatus::Authorized),
            ("DECLINED", AttemptStatus::Failure),
            ("REDIRECTED", AttemptStatus::AuthenticationPending),
            ("ERROR", AttemptStatus::Unspecified),
            ("CANCELLED", AttemptStatus::Voided),
            ("CAPTURED", AttemptStatus::CaptureInitiated),
            ("REFUNDED", AttemptStatus::Unspecified),
            ("PENDING", AttemptStatus::Pending),
            ("INVALID", AttemptStatus::Unspecified),
            ("SETTLED", AttemptStatus::Charged),
            ("FUTURE_RESULT", AttemptStatus::Unspecified),
        ] {
            let details = connector()
                .process_payment_webhook(
                    request(&confirmation_body(result, Some(10100)), None),
                    None,
                    None,
                    None,
                )
                .expect("payment-shaped details");
            assert_eq!(details.status, expected, "{result}");
        }

        for (capture_method, amount, expected) in [
            (None, Some(10100), AttemptStatus::Authorized),
            (
                Some(CaptureMethod::Automatic),
                Some(10100),
                AttemptStatus::Authorized,
            ),
            (
                Some(CaptureMethod::Automatic),
                Some(0),
                AttemptStatus::Authorized,
            ),
            (
                Some(CaptureMethod::Automatic),
                None,
                AttemptStatus::Authorized,
            ),
            (
                Some(CaptureMethod::SequentialAutomatic),
                Some(10100),
                AttemptStatus::Authorized,
            ),
            (
                Some(CaptureMethod::Manual),
                Some(10100),
                AttemptStatus::Authorized,
            ),
            (
                Some(CaptureMethod::ManualMultiple),
                Some(10100),
                AttemptStatus::Authorized,
            ),
            (
                Some(CaptureMethod::Scheduled),
                Some(10100),
                AttemptStatus::Authorized,
            ),
        ] {
            let details = connector()
                .process_payment_webhook(
                    request(&confirmation_body("APPROVED", amount), None),
                    None,
                    None,
                    capture_method.map(|capture_method| EventContext {
                        capture_method: Some(capture_method),
                    }),
                )
                .expect("capture context matrix");
            assert_eq!(details.status, expected, "{capture_method:?}, {amount:?}");
        }
    }

    #[test]
    fn event_references_distinguish_parent_payment_and_refund_ids() {
        for result in ["APPROVED", "ERROR", "INVALID"] {
            match connector()
                .get_webhook_event_reference(request(&confirmation_body(result, Some(10100)), None))
                .expect("payment reference")
            {
                Some(WebhookResourceReference::Payment(reference)) => {
                    assert_eq!(
                        reference.connector_transaction_id.as_deref(),
                        Some("transaction-456")
                    );
                    assert_eq!(
                        reference.merchant_transaction_id.as_deref(),
                        Some("order-123")
                    );
                    assert!(reference.connector_preprocessing_id.is_none());
                }
                other => panic!("unexpected payment reference for {result}: {other:?}"),
            }
        }

        assert!(connector()
            .get_webhook_event_reference(request(&confirmation_body("REFUNDED", Some(10100)), None))
            .expect("unsupported refund reference")
            .is_none());
        assert!(connector()
            .get_webhook_event_reference(request(
                &confirmation_body("FUTURE_RESULT", Some(10100)),
                None,
            ))
            .expect("unknown reference")
            .is_none());
    }

    #[test]
    fn refund_processing_is_unsupported_without_a_unique_refund_reference() {
        assert!(connector()
            .process_refund_webhook(
                request(&confirmation_body("REFUNDED", Some(10100)), None),
                None,
                None
            )
            .is_err());
    }

    #[test]
    fn optional_basic_auth_accepts_only_exact_configured_credentials() {
        let expected = basic("webhook-user:webhook-password");
        assert!(verify(
            Some(expected.clone()),
            webhook_secret("webhook-user:webhook-password"),
            None
        ));
        assert!(verify(
            Some(format!("  {expected}  ")),
            webhook_secret("webhook-user:webhook-password"),
            None
        ));
        assert!(!verify(
            Some(basic("webhook-user:wrong-password")),
            webhook_secret("webhook-user:webhook-password"),
            None
        ));
        assert!(!verify(
            None,
            webhook_secret("webhook-user:webhook-password"),
            None
        ));
        assert!(!verify(
            Some("Basic not-base64".to_string()),
            webhook_secret("webhook-user:webhook-password"),
            None
        ));
        assert!(!verify(
            Some(format!(
                "Bearer {}",
                base64::engine::general_purpose::STANDARD.encode("webhook-user:webhook-password")
            )),
            webhook_secret("webhook-user:webhook-password"),
            None
        ));
        assert!(!verify(
            Some("not-an-authorization-value".to_string()),
            webhook_secret("webhook-user:webhook-password"),
            None
        ));
        assert!(!verify(Some(expected.clone()), webhook_secret(""), None));
        assert!(!verify(Some(expected.clone()), None, None));

        let partner_api_config = ConnectorSpecificConfig::Travelhub {
            username: hyperswitch_masking::Secret::new("webhook-user".to_string()),
            password: hyperswitch_masking::Secret::new("webhook-password".to_string()),
            merchant_id: hyperswitch_masking::Secret::new("00000000".to_string()),
            base_url: None,
        };
        assert!(!verify(Some(expected), None, Some(partner_api_config)));
    }

    #[test]
    fn malformed_json_and_missing_result_are_rejected() {
        let malformed = connector()
            .get_event_type(request("{not-json", None))
            .expect_err("malformed JSON must fail");
        assert_eq!(
            malformed.current_context(),
            &WebhookError::WebhookBodyDecodingFailed
        );

        let missing_result = connector()
            .get_event_type(request(r#"{"orderId":"order-123"}"#, None))
            .expect_err("missing result must fail");
        assert_eq!(
            missing_result.current_context(),
            &WebhookError::WebhookMissingRequiredField { field: "result" }
        );
    }

    #[test]
    fn sample_body_is_the_supplier_approved_confirmation() {
        let sample = connector().sample_webhook_body();
        assert_eq!(sample, TRAVELHUB_WEBHOOK_SAMPLE);
        let body = std::str::from_utf8(sample).expect("sample must be UTF-8 JSON");
        let details = connector()
            .process_payment_webhook(request(body, None), None, None, None)
            .expect("sample must be processable");
        assert_eq!(details.status, AttemptStatus::Authorized);
        assert_eq!(
            details.connector_request_reference_id.as_deref(),
            Some("test-order-approved")
        );
        assert_eq!(details.raw_connector_response.as_deref(), Some(body));
    }
}
