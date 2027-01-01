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
    router_request_types::BrowserInformation,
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
            client_platform: Default::default(),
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
    data.request.customer_id = Some("cst_test".parse().unwrap());
    data.resource_common_data.customer_id = data.request.customer_id.clone();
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
    data.request.browser_info = Some(BrowserInformation {
        color_depth: Some(24),
        java_enabled: Some(false),
        java_script_enabled: Some(true),
        language: Some("en-US".into()),
        screen_height: Some(1080),
        screen_width: Some(1920),
        time_zone: Some(-330),
        ip_address: Some("127.0.0.1".parse().unwrap()),
        accept_header: Some("text/html".into()),
        user_agent: Some("Mozilla/5.0".into()),
        ..Default::default()
    });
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
    assert_eq!(value.get("salesChannel"), Some(&json!("WEB")));
    assert_eq!(value.get("countryCode"), Some(&json!("US")));
    let card = value.pointer("/payment/paymentCard").unwrap();
    assert_eq!(
        card.get("authentication").and_then(Value::as_bool),
        Some(true)
    );
    assert!(card.get("request3DS").is_none());
    assert_eq!(
        value.get("customer"),
        Some(&json!({
            "customerId": "cst_test",
            "device": {
                "acceptHeader": "text/html",
                "userAgent": "Mozilla/5.0",
                "locale": "en-US",
                "ipAddress": "127.0.0.1",
                "timezoneOffsetUtcMinutes": -330,
                "browserData": {
                    "javaEnabled": false,
                    "javaScriptEnabled": true,
                    "colorDepth": 24,
                    "screenHeight": "1080",
                    "screenWidth": "1920"
                }
            }
        }))
    );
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
    data.request.browser_info = None;
    data.request.router_return_url = None;
    let value = serde_json::to_value(request(data).unwrap()).unwrap();
    assert_eq!(
        value
            .pointer("/payment/paymentCard/authentication")
            .and_then(Value::as_bool),
        Some(false)
    );
    assert!(value.get("actionRedirect").is_none());
    assert_eq!(
        value.get("customer"),
        Some(&json!({ "customerId": "cst_test" }))
    );
}

#[test]
fn managed_three_ds_requires_browser_device_data() {
    let mut data = authorize_data();
    data.request.browser_info = None;
    let err = request(data).unwrap_err();
    assert!(format!("{err:?}").contains("browser_info"));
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

type RepeatData = RouterDataV2<
    domain_types::connector_flow::RepeatPayment,
    PaymentFlowData,
    domain_types::connector_types::RepeatPaymentData<DefaultPCIHolder>,
    PaymentsResponseData,
>;
fn repeat_data() -> RepeatData {
    use domain_types::connector_types::{
        ConnectorMandateReferenceId, MandateReferenceId, RepeatPaymentData,
    };
    use domain_types::payment_address::{Address, AddressDetails, PaymentAddress};
    let auth = authorize_data();
    let mut data = RepeatData {
        flow: std::marker::PhantomData,
        connector_config: auth.connector_config,
        resource_common_data: auth.resource_common_data,
        response: Err(ErrorResponse::default()),
        request: RepeatPaymentData {
            mandate_reference: MandateReferenceId::ConnectorMandateId(
                ConnectorMandateReferenceId::new(
                    Some("stored-token".into()),
                    None,
                    None,
                    None,
                    None,
                    Some("scheme-initial".into()),
                    None,
                ),
            ),
            money: auth.request.money,
            currency: auth.request.currency,
            merchant_order_id: Default::default(),
            metadata: Default::default(),
            webhook_url: Default::default(),
            integrity_object: Default::default(),
            integrity_specifications: Default::default(),
            capture_method: Default::default(),
            browser_info: Default::default(),
            email: Default::default(),
            customer_document_details: Default::default(),
            payment_method_type: Default::default(),
            connector_feature_data: Default::default(),
            off_session: Default::default(),
            router_return_url: Default::default(),
            complete_authorize_url: Default::default(),
            split_payments: Default::default(),
            split_settlement: Default::default(),
            recurring_mandate_payment_data: Default::default(),
            shipping_cost: Default::default(),
            payment_channel: Default::default(),
            mit_category: Default::default(),
            enable_partial_authorization: Default::default(),
            billing_descriptor: Default::default(),
            payment_method_data: PaymentMethodData::MandatePayment,
            authentication_data: Default::default(),
            locale: Default::default(),
            connector_testing_data: Default::default(),
            merchant_account_id: Default::default(),
            merchant_configured_currency: Default::default(),
            additional_payment_data: Default::default(),
            partner_merchant_identifier_details: Default::default(),
            is_account_funding_transaction: Default::default(),
            recipient_details: Default::default(),
            sender_details: Default::default(),
            purpose_of_payment: Default::default(),
            additional_connector_details: Default::default(),
            customer: Default::default(),
            currency_conversion_data: Default::default(),
        },
    };
    data.resource_common_data.address = PaymentAddress::new(
        None,
        Some(Address {
            address: Some(AddressDetails {
                country: Some(common_enums::CountryAlpha2::IN),
                ..Default::default()
            }),
            ..Default::default()
        }),
        None,
        None,
    );
    data
}

#[test]
fn paid_card_registration_requests_tokenization_only_when_requested() {
    let ordinary = serde_json::to_value(request(authorize_data()).unwrap()).unwrap();
    assert!(ordinary.get("tokenize").is_none());
    let mut data = authorize_data();
    data.request.setup_future_usage = Some(common_enums::FutureUsage::OffSession);
    let value = serde_json::to_value(request(data).unwrap()).unwrap();
    assert_eq!(value.get("tokenize"), Some(&json!(true)));
    assert_eq!(
        value.get("unscheduledCardOnFileRequestor"),
        Some(&json!("cardholderInitiated"))
    );
    assert_eq!(
        value.get("unscheduledCardOnFileSequenceIndicator"),
        Some(&json!("first"))
    );
    assert_eq!(
        value.pointer("/customer/customerId"),
        Some(&json!("cst_test"))
    );
}

#[test]
fn tokenization_requires_customer_id() {
    let mut data = authorize_data();
    data.request.setup_future_usage = Some(common_enums::FutureUsage::OffSession);
    data.request.customer_id = None;
    let err = request(data).unwrap_err();
    assert!(format!("{err:?}").contains("customer_id"));
}

#[test]
fn zero_value_and_subscription_registration_are_not_enabled() {
    let mut data = authorize_data();
    data.request.setup_future_usage = Some(common_enums::FutureUsage::OffSession);
    data.request.money = serde_json::from_value(json!({"amount":0,"currency":"BRL"})).unwrap();
    assert!(request(data).is_err());
    let mut data = authorize_data();
    data.request.setup_future_usage = Some(common_enums::FutureUsage::OffSession);
    data.request.mit_category = Some(common_enums::MitCategory::Subscription);
    assert!(request(data).is_err());
}

#[test]
fn registration_returns_token_and_original_scheme_reference() {
    let result = AuthorizeData::try_from(ResponseRouterData {
        response: serde_json::from_value::<TravelhubPaymentsResponse>(json!({"result":"APPROVED", "transactionId":"initial", "token":"stored-token", "schemeTransactionId":"scheme-initial"})).unwrap(),
        router_data: authorize_data(), http_code: 200,
    }).unwrap();
    let response = result.response.unwrap();
    assert!(
        matches!(&response, PaymentsResponseData::TransactionResponse { .. }),
        "expected a transaction response"
    );
    let PaymentsResponseData::TransactionResponse {
        mandate_reference,
        network_txn_id,
        ..
    } = response
    else {
        return;
    };
    assert_eq!(
        mandate_reference.unwrap().connector_mandate_id.as_deref(),
        Some("stored-token")
    );
    assert_eq!(network_txn_id.as_deref(), Some("scheme-initial"));
}

#[test]
fn repeat_payment_sends_token_and_initial_scheme_id_without_card_or_three_ds() {
    use super::transformers::TravelhubRepeatPaymentRequest;
    for (capture_method, capture) in [
        (None, true),
        (Some(CaptureMethod::Automatic), true),
        (Some(CaptureMethod::Manual), false),
    ] {
        let mut data = repeat_data();
        data.request.capture_method = capture_method;
        let payload =
            serde_json::to_value(TravelhubRepeatPaymentRequest::try_from(&data).unwrap()).unwrap();
        assert_eq!(payload.get("token"), Some(&json!("stored-token")));
        assert_eq!(
            payload.get("schemeTransactionId"),
            Some(&json!("scheme-initial"))
        );
        assert_eq!(
            payload.get("unscheduledCardOnFileRequestor"),
            Some(&json!("merchantInitiated"))
        );
        assert_eq!(
            payload.get("unscheduledCardOnFileSequenceIndicator"),
            Some(&json!("subsequent"))
        );
        assert_eq!(payload.get("capture"), Some(&json!(capture)));
        assert_eq!(payload.get("salesChannel"), Some(&json!("WEB")));
        assert_eq!(payload.get("countryCode"), Some(&json!("IN")));
        assert_eq!(
            payload.pointer("/customer/customerId"),
            Some(&json!("cst_test"))
        );
        assert!(payload.get("payment").is_none());
        assert!(payload.get("actionRedirect").is_none());
    }
}

#[test]
fn repeat_payment_requires_customer_id() {
    use super::transformers::TravelhubRepeatPaymentRequest;
    let mut data = repeat_data();
    data.resource_common_data.customer_id = None;
    let err = TravelhubRepeatPaymentRequest::try_from(&data).unwrap_err();
    assert!(format!("{err:?}").contains("customer_id"));
}

#[test]
fn repeat_payment_rejects_missing_references_country_and_scheduled_categories() {
    use super::transformers::TravelhubRepeatPaymentRequest;
    use domain_types::connector_types::{ConnectorMandateReferenceId, MandateReferenceId};
    for (token, scheme) in [
        (None, Some("scheme")),
        (Some("token"), None),
        (Some(" "), Some("scheme")),
    ] {
        let mut data = repeat_data();
        data.request.mandate_reference =
            MandateReferenceId::ConnectorMandateId(ConnectorMandateReferenceId::new(
                token.map(str::to_owned),
                None,
                None,
                None,
                None,
                scheme.map(str::to_owned),
                None,
            ));
        assert!(TravelhubRepeatPaymentRequest::try_from(&data).is_err());
    }
    let mut data = repeat_data();
    data.resource_common_data.address = Default::default();
    assert!(TravelhubRepeatPaymentRequest::try_from(&data).is_err());
    let mut data = repeat_data();
    data.request.mit_category = Some(common_enums::MitCategory::Subscription);
    assert!(TravelhubRepeatPaymentRequest::try_from(&data).is_err());
}

#[test]
fn repeat_payment_maps_approved_and_declined_responses() {
    for (result, success) in [("APPROVED", true), ("DECLINED", false)] {
        let data = RepeatData::try_from(ResponseRouterData {
            response: serde_json::from_value::<TravelhubPaymentsResponse>(json!({"result":result,"transactionId":"repeat-1","messages":{"code":"1010","description":"gateway message"}})).unwrap(),
            router_data: repeat_data(), http_code: 200,
        }).unwrap();
        assert_eq!(data.response.is_ok(), success);
        if success {
            assert_eq!(data.resource_common_data.status, AttemptStatus::Charged);
        } else {
            assert_eq!(data.response.unwrap_err().code, "1010");
        }
    }
}

#[test]
fn sync_preserves_mandate_token_after_redirect_completion() {
    type SyncData = RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>;
    let initial = authorize_data();
    let data = SyncData {
        flow: std::marker::PhantomData,
        resource_common_data: initial.resource_common_data,
        connector_config: initial.connector_config,
        request: PaymentsSyncData {
            money: initial.request.money,
            ..Default::default()
        },
        response: Err(ErrorResponse::default()),
    };
    let converted = SyncData::try_from(ResponseRouterData {
        response: serde_json::from_value::<TravelhubPaymentsResponse>(json!({"result":"APPROVED","token":"stored-token","schemeTransactionId":"scheme-initial"})).unwrap(),
        router_data: data, http_code: 200,
    }).unwrap();
    assert!(matches!(
        converted.response,
        Ok(PaymentsResponseData::TransactionResponse {
            mandate_reference: Some(_),
            network_txn_id: Some(_),
            ..
        })
    ));
}

#[test]
fn wallet_mandates_are_rejected() {
    use domain_types::payment_method_data::WalletData;
    let wallet = PaymentMethodData::Wallet(WalletData::GooglePayRedirect(Box::new(
        domain_types::payment_method_data::GooglePayRedirectData {},
    )));
    let mut initial = authorize_data();
    initial.request.setup_future_usage = Some(common_enums::FutureUsage::OffSession);
    initial.request.payment_method_data = wallet.clone();
    assert!(request(initial).is_err());
    let mut repeat = repeat_data();
    repeat.request.payment_method_data = wallet;
    assert!(super::transformers::TravelhubRepeatPaymentRequest::try_from(&repeat).is_err());
}

#[test]
fn euler_recurring_category_uses_unscheduled_card_on_file() {
    use super::transformers::TravelhubRepeatPaymentRequest;
    for category in [
        None,
        Some(common_enums::MitCategory::Unscheduled),
        Some(common_enums::MitCategory::Recurring),
    ] {
        let mut initial = authorize_data();
        initial.request.setup_future_usage = Some(common_enums::FutureUsage::OffSession);
        initial.request.mit_category = category.clone();
        let payload = serde_json::to_value(request(initial).unwrap()).unwrap();
        assert_eq!(payload.get("tokenize"), Some(&json!(true)));
        assert_eq!(
            payload.get("unscheduledCardOnFileRequestor"),
            Some(&json!("cardholderInitiated"))
        );
        assert_eq!(
            payload.get("unscheduledCardOnFileSequenceIndicator"),
            Some(&json!("first"))
        );

        let mut repeat = repeat_data();
        repeat.request.mit_category = category;
        let payload =
            serde_json::to_value(TravelhubRepeatPaymentRequest::try_from(&repeat).unwrap())
                .unwrap();
        assert_eq!(
            payload.get("unscheduledCardOnFileRequestor"),
            Some(&json!("merchantInitiated"))
        );
        assert_eq!(
            payload.get("unscheduledCardOnFileSequenceIndicator"),
            Some(&json!("subsequent"))
        );
        assert_eq!(payload.get("token"), Some(&json!("stored-token")));
        assert_eq!(
            payload.get("schemeTransactionId"),
            Some(&json!("scheme-initial"))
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
