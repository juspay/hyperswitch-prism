#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::as_conversions
)]

use super::transformers::*;
use crate::types::ResponseRouterData;
use common_utils::metadata::MaskedMetadata;
use domain_types::{
    connector_flow::Authorize,
    connector_types::{PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData},
    payment_method_data::{DefaultPCIHolder, PaymentMethodData},
    router_data::{ConnectorSpecificConfig, ErrorResponse},
    router_data_v2::RouterDataV2,
    router_request_types::BrowserInformation,
    types::{AuthorizationRequest, Connectors},
    utils::ForeignTryFrom,
};
use domain_types::{connector_flow::Capture as CaptureFlow, connector_types::PaymentsCaptureData};
use domain_types::{connector_flow::Void, connector_types::PaymentVoidData};
use grpc_api_types::payments as proto;
use hyperswitch_masking::Secret;
use interfaces::connector_integration_v2::ConnectorIntegrationV2;
use serde_json::json;

const GOOGLE_PAY_TEST_TOKEN: &str = r#"{"protocolVersion":"ECv2","signature":"test-signature","signedMessage":"test-encrypted-message"}"#;

#[test]
fn browser_schema_is_identical_for_direct_cards_and_google_pay() {
    let card = card_router();
    let mut google_pay = google_pay_router();
    google_pay.request.browser_info = card.request.browser_info.clone();
    let card_body =
        serde_json::to_value(MultisafepayPaymentsRequest::try_from(&card).expect("card"))
            .expect("JSON");
    let wallet_body = serde_json::to_value(
        MultisafepayPaymentsRequest::try_from(&google_pay).expect("Google Pay"),
    )
    .expect("JSON");
    let expected = json!({
        "ip_address": "192.0.2.1", "javascript_enabled": 1, "java_enabled": 0,
        "language": "en-GB", "screen_color_depth": "24", "screen_height": "1080",
        "screen_width": "1920", "time_zone": "-330", "user_agent": "Test browser",
        "accept_header": "text/html"
    });
    assert_eq!(card_body["customer"]["browser"], expected);
    assert_eq!(wallet_body["customer"]["browser"], expected);
}

#[test]
fn browser_optional_google_pay_fields_are_not_invented() {
    let mut router = google_pay_router();
    router.request.browser_info = Some(BrowserInformation {
        java_script_enabled: Some(false),
        language: Some("en".into()),
        ..Default::default()
    });
    let body =
        serde_json::to_value(MultisafepayPaymentsRequest::try_from(&router).expect("Google Pay"))
            .expect("JSON");
    assert_eq!(
        body["customer"]["browser"],
        json!({"javascript_enabled": 0, "language": "en"})
    );
}

fn google_pay_router() -> AuthorizeRouter {
    authorize_router(json!({"google_pay_sdk": {
        "type": "CARD", "description": "Visa 1111",
        "info": {"card_network": "VISA", "card_details": "1111"},
        "tokenization_data": {"tokenization_data": {"encrypted_data": {
            "token_type": "PAYMENT_GATEWAY", "token": GOOGLE_PAY_TEST_TOKEN
        }}}
    }}))
}

#[test]
fn google_pay_direct_forwards_opaque_token_without_customer_details() {
    let request = MultisafepayPaymentsRequest::try_from(&google_pay_router()).expect("Google Pay");
    let body = serde_json::to_value(&request).expect("JSON");
    assert_eq!(body["type"], "direct");
    assert_eq!(body["gateway"], "GOOGLEPAY");
    assert_eq!(body["amount"], 1234);
    assert_eq!(body["gateway_info"]["payment_token"], GOOGLE_PAY_TEST_TOKEN);
    assert_eq!(body["customer"], json!({}));
    let masked = hyperswitch_masking::masked_serialize(&request)
        .expect("masked JSON")
        .to_string();
    assert!(!masked.contains("test-signature"));
    assert!(!masked.contains("test-encrypted-message"));
}

#[test]
fn google_pay_browser_uses_wallet_schema_even_without_email_or_three_ds_preference() {
    let mut router = google_pay_router();
    router.request.browser_info = card_router().request.browser_info;
    router.request.capture_method = Some(common_enums::CaptureMethod::Manual);
    let body =
        serde_json::to_value(MultisafepayPaymentsRequest::try_from(&router).expect("Google Pay"))
            .expect("JSON");
    let browser = &body["customer"]["browser"];
    assert_eq!(browser["javascript_enabled"], 1);
    assert_eq!(browser["java_enabled"], 0);
    assert_eq!(browser["ip_address"], "192.0.2.1");
    assert_eq!(browser["screen_color_depth"], "24");
    assert_eq!(browser["screen_height"], "1080");
    assert_eq!(browser["screen_width"], "1920");
    assert_eq!(browser["time_zone"], "-330");
    assert_eq!(browser["accept_header"], "text/html");
    assert!(body["customer"].get("email").is_none());
    assert_eq!(body["capture"], "manual");
    assert!(body["gateway_info"].get("moto").is_none());
    assert!(body["gateway_info"].get("flexible_3d").is_none());
}

#[test]
fn google_pay_requested_three_ds_requires_complete_browser_data() {
    let mut router = google_pay_router();
    router.resource_common_data.auth_type = common_enums::AuthenticationType::ThreeDs;
    let error = MultisafepayPaymentsRequest::try_from(&router).expect_err("browser required");
    assert!(matches!(
        error.current_context(),
        domain_types::errors::IntegrationError::MissingRequiredField {
            field_name: "browser_info",
            ..
        }
    ));
    router.request.browser_info = Some(BrowserInformation::default());
    assert!(MultisafepayPaymentsRequest::try_from(&router).is_err());
    router.request.browser_info = card_router().request.browser_info;
    assert!(MultisafepayPaymentsRequest::try_from(&router).is_ok());
}

#[test]
fn google_pay_rejects_missing_or_incompatible_tokens() {
    use domain_types::payment_method_data::{
        GooglePayDecryptedData, GpayTokenizationData, WalletData,
    };
    for (token, token_type) in [
        ("", "PAYMENT_GATEWAY"),
        (" ", "PAYMENT_GATEWAY"),
        (GOOGLE_PAY_TEST_TOKEN, "DIRECT"),
    ] {
        let mut router = google_pay_router();
        if let PaymentMethodData::Wallet(WalletData::GooglePay(wallet)) =
            &mut router.request.payment_method_data
        {
            if let GpayTokenizationData::Encrypted(data) = &mut wallet.tokenization_data {
                data.token = token.into();
                data.token_type = token_type.into();
            }
        }
        let error = MultisafepayPaymentsRequest::try_from(&router).expect_err("invalid token");
        assert!(matches!(
            error.current_context(),
            domain_types::errors::IntegrationError::InvalidWalletToken { .. }
        ));
    }
    let mut router = google_pay_router();
    if let PaymentMethodData::Wallet(WalletData::GooglePay(wallet)) =
        &mut router.request.payment_method_data
    {
        wallet.tokenization_data = GpayTokenizationData::Decrypted(GooglePayDecryptedData {
            card_exp_month: Secret::new("03".into()),
            card_exp_year: Secret::new("2030".into()),
            application_primary_account_number: "4111111111111111".parse().expect("test card"),
            cryptogram: None,
            eci_indicator: None,
        });
    }
    assert!(MultisafepayPaymentsRequest::try_from(&router).is_err());
}

#[test]
fn google_pay_minor_unit_response_and_authentication_redirect_are_handled() {
    let connector = super::Multisafepay::<DefaultPCIHolder>::new();
    let result = connector
        .handle_response_v2(
            &google_pay_router(),
            None,
            capture_response(
                json!({
                    "success": true,
                    "data": {
                        "status": "completed", "financial_status": "completed",
                        "order_id": "google-order-1", "transaction_id": 123456789,
                        "amount": 4995, "currency": "EUR"
                    }
                }),
                200,
            ),
        )
        .expect("Google Pay success");
    assert_eq!(
        result.resource_common_data.status,
        common_enums::AttemptStatus::Charged
    );
    assert!(result.response.is_ok());
    let result = connector
        .handle_response_v2(
            &google_pay_router(),
            None,
            capture_response(challenge_response(), 200),
        )
        .expect("Google Pay challenge");
    assert_eq!(
        result.resource_common_data.status,
        common_enums::AttemptStatus::AuthenticationPending
    );
    let grpc = domain_types::types::generate_payment_authorize_response(result).expect("gRPC");
    assert_challenge_form(grpc.redirection_data);
}

#[test]
fn google_pay_redirect_is_not_supported() {
    use domain_types::payment_method_data::{GooglePayRedirectData, WalletData};
    let mut router = card_router();
    router.request.payment_method_data = PaymentMethodData::Wallet(WalletData::GooglePayRedirect(
        Box::new(GooglePayRedirectData {}),
    ));
    router.request.browser_info = None;
    let error = MultisafepayPaymentsRequest::try_from(&router)
        .expect_err("Google Pay redirect is unsupported");
    assert!(matches!(
        error.current_context(),
        domain_types::errors::IntegrationError::NotImplemented(..)
    ));
}

#[test]
fn email_is_optional_and_supplied_email_is_forwarded() {
    let mut router = card_router();
    let body =
        serde_json::to_value(MultisafepayPaymentsRequest::try_from(&router).expect("card request"))
            .expect("JSON");
    assert_eq!(body["customer"]["browser"]["javascript_enabled"], 1);
    assert_eq!(body["customer"]["browser"]["screen_width"], "1920");
    assert_eq!(body["customer"]["email"], "shopper@example.com");
    router.request.email = None;
    for request in [
        router,
        google_pay_router(),
        authorize_router(json!({"paypal_redirect": {}})),
    ] {
        let body = serde_json::to_value(
            MultisafepayPaymentsRequest::try_from(&request).expect("email is optional"),
        )
        .expect("JSON");
        assert!(body["customer"].get("email").is_none());
    }
}

type VoidRouter = RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>;

fn void_router() -> VoidRouter {
    let wire = proto::PaymentServiceVoidRequest {
        merchant_void_id: Some("reservation/1".into()),
        connector_transaction_id: "123456789".into(),
        cancellation_reason: Some("Customer cancelled the order".into()),
        ..Default::default()
    };
    let mut connectors = Connectors::default();
    connectors.multisafepay.base_url = "https://testapi.multisafepay.com/v1/json/".into();
    VoidRouter {
        flow: std::marker::PhantomData,
        resource_common_data: PaymentFlowData::foreign_try_from((
            wire.clone(),
            connectors,
            &MaskedMetadata::default(),
        ))
        .expect("void flow"),
        connector_config: card_router().connector_config,
        request: PaymentVoidData::foreign_try_from(wire).expect("void request"),
        response: Err(ErrorResponse::default()),
    }
}

#[test]
fn void_request_uses_patch_order_id_and_cancellation_reason() {
    let connector = super::Multisafepay::<DefaultPCIHolder>::new();
    let request = connector
        .build_request_v2(&void_router())
        .expect("void request")
        .expect("HTTP request");
    assert_eq!(request.method, common_utils::Method::Patch);
    assert_eq!(
        request.url,
        "https://testapi.multisafepay.com/v1/json/capture/reservation%2F1"
    );
    assert!(!request.url.contains("api_key"));
    assert!(request
        .headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("api_key")));
    assert_eq!(
        request.typed_connector_request_value.expect("body"),
        json!({
            "status": "cancelled", "reason": "Customer cancelled the order"
        })
    );
}

#[test]
fn void_request_requires_reason_and_original_order_reference() {
    let connector = super::Multisafepay::<DefaultPCIHolder>::new();
    for reason in [None, Some(String::new()), Some(" ".into())] {
        let mut router = void_router();
        router.request.cancellation_reason = reason;
        let error = connector
            .build_request_v2(&router)
            .expect_err("missing reason");
        assert!(matches!(
            error.current_context(),
            domain_types::errors::IntegrationError::MissingRequiredField {
                field_name: "cancellation_reason",
                ..
            }
        ));
    }
    for order_id in [String::new(), " ".into(), "x".repeat(51)] {
        let mut router = void_router();
        router.resource_common_data.connector_request_reference_id = order_id;
        assert!(connector.build_request_v2(&router).is_err());
    }
}

#[test]
fn void_success_maps_to_voided_and_preserves_separate_ids() {
    let connector = super::Multisafepay::<DefaultPCIHolder>::new();
    for transaction_id in [json!(123456789), json!("123456789")] {
        let result = connector.handle_response_v2(&void_router(), None, capture_response(json!({
            "success": true, "data": {"success": true, "order_id": "reservation/1", "transaction_id": transaction_id}
        }), 200)).expect("void response");
        assert_eq!(
            result.resource_common_data.status,
            common_enums::AttemptStatus::Voided
        );
        match result.response.expect("void success") {
            PaymentsResponseData::TransactionResponse {
                resource_id,
                connector_response_reference_id,
                redirection_data,
                ..
            } => {
                assert_eq!(
                    resource_id
                        .get_connector_transaction_id()
                        .expect("transaction"),
                    "123456789"
                );
                assert_eq!(
                    connector_response_reference_id.as_deref(),
                    Some("reservation/1")
                );
                assert!(redirection_data.is_none());
            }
            _ => panic!("expected transaction"),
        }
    }
}

#[test]
fn void_errors_include_nested_failure_and_http_errors() {
    use domain_types::router_data::FlowStatus;
    let connector = super::Multisafepay::<DefaultPCIHolder>::new();
    let router = void_router();
    for body in [
        json!({"success": false, "data": [], "error_code": 1006, "error_info": "Cannot cancel"}),
        json!({"success": false, "data": {}, "error_code": 1006, "error_info": "Cannot cancel"}),
        json!({"success": true, "data": {"success": false, "order_id": "reservation/1", "transaction_id": 123456789}, "error_code": 1006, "error_info": "Cannot cancel"}),
    ] {
        let result = connector
            .handle_response_v2(&router, None, capture_response(body, 200))
            .expect("API error");
        assert_eq!(
            result.resource_common_data.status,
            common_enums::AttemptStatus::VoidFailed
        );
        let error = result.response.expect_err("void failure");
        assert_eq!(error.code, "1006");
        assert_eq!(error.message, "Cannot cancel");
        assert!(matches!(
            error.attempt_status,
            Some(FlowStatus::Payment(common_enums::AttemptStatus::VoidFailed))
        ));
    }
    let error = <super::Multisafepay<DefaultPCIHolder> as ConnectorIntegrationV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>>::get_error_response_v2(
        connector, capture_response(json!({"success": false, "data": [], "error_code": 1006, "error_info": "Order not found"}), 404), None, &router.connector_config,
    ).expect("HTTP error");
    assert_eq!(error.code, "1006");
    assert_eq!(error.status_code, 404);
    assert!(matches!(
        error.attempt_status,
        Some(FlowStatus::Payment(common_enums::AttemptStatus::VoidFailed))
    ));
}

#[test]
fn void_malformed_success_does_not_cancel_the_payment() {
    let connector = super::Multisafepay::<DefaultPCIHolder>::new();
    for data in [
        json!([]),
        json!({}),
        json!({"order_id": "reservation/1"}),
        json!({"success": true}),
    ] {
        assert!(connector
            .handle_response_v2(
                &void_router(),
                None,
                capture_response(json!({"success": true, "data": data}), 200)
            )
            .is_err());
    }
}

#[test]
fn void_cancelled_order_stays_voided_on_sync() {
    use domain_types::{
        connector_flow::PSync,
        connector_types::{PaymentsSyncData, ResponseId},
    };
    let authorize = card_router();
    let router = RouterDataV2::<PSync, _, _, PaymentsResponseData> {
        flow: std::marker::PhantomData,
        resource_common_data: authorize.resource_common_data,
        connector_config: authorize.connector_config,
        request: PaymentsSyncData {
            connector_transaction_id: ResponseId::ConnectorTransactionId("123456789".into()),
            capture_method: Some(common_enums::CaptureMethod::Manual),
            ..Default::default()
        },
        response: Err(ErrorResponse::default()),
    };
    let result = super::Multisafepay::<DefaultPCIHolder>::new().handle_response_v2(&router, None, capture_response(json!({
        "success": true, "data": {"status": "cancelled", "order_id": "reservation/1", "transaction_id": 123456789}
    }), 200)).expect("sync cancelled order");
    assert_eq!(
        result.resource_common_data.status,
        common_enums::AttemptStatus::Voided
    );
}

type CaptureRouter =
    RouterDataV2<CaptureFlow, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>;

fn capture_router(amount: i64) -> CaptureRouter {
    let wire = proto::PaymentServiceCaptureRequest {
        merchant_capture_id: Some("reservation/1".into()),
        connector_transaction_id: "123456789".into(),
        amount_to_capture: Some(proto::Money {
            minor_amount: amount,
            currency: proto::Currency::Eur as i32,
        }),
        capture_method: Some(proto::CaptureMethod::Manual as i32),
        ..Default::default()
    };
    let mut connectors = Connectors::default();
    connectors.multisafepay.base_url = "https://testapi.multisafepay.com/v1/json/".into();
    CaptureRouter {
        flow: std::marker::PhantomData,
        resource_common_data: PaymentFlowData::foreign_try_from((
            wire.clone(),
            connectors,
            &MaskedMetadata::default(),
        ))
        .expect("capture flow"),
        connector_config: card_router().connector_config,
        request: PaymentsCaptureData::foreign_try_from(wire).expect("capture request"),
        response: Err(ErrorResponse::default()),
    }
}

fn capture_response(
    body: serde_json::Value,
    status_code: u16,
) -> domain_types::router_response_types::Response {
    domain_types::router_response_types::Response {
        headers: None,
        response: serde_json::to_vec(&body).expect("response JSON").into(),
        status_code,
    }
}

#[test]
fn capture_request_uses_order_reference_and_requested_minor_amount() {
    let connector = super::Multisafepay::<DefaultPCIHolder>::new();
    for amount in [1234, 100] {
        let request = connector
            .build_request_v2(&capture_router(amount))
            .expect("build capture")
            .expect("HTTP request");
        assert_eq!(request.method, common_utils::Method::Post);
        assert_eq!(
            request.url,
            "https://testapi.multisafepay.com/v1/json/orders/reservation%2F1/capture"
        );
        assert!(!request.url.contains("api_key"));
        assert!(request
            .headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("api_key")));
        assert_eq!(
            request.typed_connector_request_value.expect("body"),
            json!({
                "amount": amount, "new_order_status": "completed"
            })
        );
    }
}

#[test]
fn capture_request_validates_ids_and_amount() {
    let connector = super::Multisafepay::<DefaultPCIHolder>::new();
    assert!(connector.build_request_v2(&capture_router(-1)).is_err());
    for id in [String::new(), " ".into(), "x".repeat(51)] {
        let mut router = capture_router(100);
        router.resource_common_data.connector_request_reference_id = id;
        assert!(connector.build_request_v2(&router).is_err());
    }
}

#[test]
fn capture_success_without_status_preserves_captured_order_and_amount() {
    let connector = super::Multisafepay::<DefaultPCIHolder>::new();
    for (amount, order_id) in [(1234, "reservation/1"), (100, "partial-capture-1")] {
        let result = connector
            .handle_response_v2(
                &capture_router(amount),
                None,
                capture_response(
                    json!({
                        "success": true, "data": {"transaction_id": 123456789, "order_id": order_id}
                    }),
                    200,
                ),
            )
            .expect("capture mapping");
        assert_eq!(
            result.resource_common_data.status,
            common_enums::AttemptStatus::Charged
        );
        let grpc =
            domain_types::types::generate_payment_capture_response(result).expect("capture gRPC");
        assert_eq!(grpc.connector_transaction_id, "123456789");
        assert_eq!(grpc.connector_reference_id.as_deref(), Some(order_id));
        assert_eq!(grpc.captured_amount.expect("captured amount"), amount);
    }
}

#[test]
fn capture_malformed_success_is_rejected() {
    let connector = super::Multisafepay::<DefaultPCIHolder>::new();
    for data in [
        json!({}),
        json!([]),
        json!({"order_id": "", "transaction_id": ""}),
    ] {
        assert!(connector
            .handle_response_v2(
                &capture_router(100),
                None,
                capture_response(json!({"success": true, "data": data}), 200)
            )
            .is_err());
    }
}

#[test]
fn capture_order_reference_is_separate_from_transaction_id_in_authorization_and_sync() {
    use domain_types::{
        connector_flow::PSync,
        connector_types::{PaymentsSyncData, ResponseId},
    };
    let mut authorize = card_router();
    authorize.request.capture_method = Some(common_enums::CaptureMethod::Manual);
    let response = json!({"success": true, "data": {
        "order_id": "reservation-1", "transaction_id": 123456789,
        "status": "completed", "financial_status": "initialized"
    }});
    let authorized = AuthorizeRouter::try_from(ResponseRouterData {
        response: serde_json::from_value::<MultisafepayPaymentsResponse>(response.clone())
            .expect("response"),
        router_data: authorize.clone(),
        http_code: 200,
    })
    .expect("authorization");
    let sync = RouterDataV2::<PSync, _, _, PaymentsResponseData> {
        flow: std::marker::PhantomData,
        resource_common_data: authorize.resource_common_data,
        connector_config: authorize.connector_config,
        request: PaymentsSyncData {
            connector_transaction_id: ResponseId::ConnectorTransactionId("123456789".into()),
            capture_method: Some(common_enums::CaptureMethod::Manual),
            ..Default::default()
        },
        response: Err(ErrorResponse::default()),
    };
    let synced = RouterDataV2::<PSync, _, _, _>::try_from(ResponseRouterData {
        response: serde_json::from_value::<MultisafepayPaymentsResponse>(response)
            .expect("response"),
        router_data: sync,
        http_code: 200,
    })
    .expect("sync");
    for (status, response) in [
        (authorized.resource_common_data.status, authorized.response),
        (synced.resource_common_data.status, synced.response),
    ] {
        assert_eq!(status, common_enums::AttemptStatus::Authorized);
        match response.expect("payment") {
            PaymentsResponseData::TransactionResponse {
                resource_id,
                connector_response_reference_id,
                ..
            } => {
                assert_eq!(
                    resource_id.get_connector_transaction_id().expect("ID"),
                    "123456789"
                );
                assert_eq!(
                    connector_response_reference_id.as_deref(),
                    Some("reservation-1")
                );
            }
            _ => panic!("expected transaction"),
        }
    }
}

#[test]
fn capture_errors_preserve_provider_details_and_capture_failure() {
    use domain_types::router_data::FlowStatus;
    let connector = super::Multisafepay::<DefaultPCIHolder>::new();
    let router = capture_router(100);
    let body = json!({"success": false, "data": [], "error_code": 1019, "error_info": "Blocked"});
    let result = connector
        .handle_response_v2(&router, None, capture_response(body.clone(), 200))
        .expect("API error");
    assert_eq!(
        result.resource_common_data.status,
        common_enums::AttemptStatus::CaptureFailed
    );
    let api_error = result.response.expect_err("capture declined");
    let http_error = <super::Multisafepay<DefaultPCIHolder> as ConnectorIntegrationV2<
        CaptureFlow,
        PaymentFlowData,
        PaymentsCaptureData,
        PaymentsResponseData,
    >>::get_error_response_v2(
        connector,
        capture_response(body, 400),
        None,
        &router.connector_config,
    )
    .expect("HTTP error");
    for error in [api_error, http_error] {
        assert_eq!(error.code, "1019");
        assert_eq!(error.message, "Blocked");
        assert!(matches!(
            error.attempt_status,
            Some(FlowStatus::Payment(
                common_enums::AttemptStatus::CaptureFailed
            ))
        ));
    }
}

type AuthorizeRouter = RouterDataV2<
    Authorize,
    PaymentFlowData,
    PaymentsAuthorizeData<DefaultPCIHolder>,
    PaymentsResponseData,
>;

fn authorize_router(method: serde_json::Value) -> AuthorizeRouter {
    // Deserialize the HTTP payment-method envelope before using the same domain
    // conversions as the service. This catches schema and dispatch regressions.
    let payment_method: proto::PaymentMethod = serde_json::from_value(json!({
        "payment_method": method
    }))
    .expect("HTTP payment method");
    let pmd = PaymentMethodData::<DefaultPCIHolder>::foreign_try_from(payment_method.clone())
        .expect("domain payment method");
    let wire = proto::PaymentServiceAuthorizeRequest {
        merchant_transaction_id: Some("payment-unique-reference".into()),
        amount: Some(proto::Money {
            minor_amount: 1234,
            currency: proto::Currency::Eur as i32,
        }),
        payment_method: Some(payment_method),
        address: Some(Default::default()),
        return_url: Some("https://merchant.example/return".into()),
        webhook_url: Some("https://merchant.example/webhook".into()),
        description: Some("Direct card order".into()),
        ..Default::default()
    };
    let authorization = AuthorizationRequest::from(wire);
    let resource_common_data = PaymentFlowData::foreign_try_from((
        authorization.clone(),
        Connectors::default(),
        &MaskedMetadata::default(),
    ))
    .expect("payment flow");
    let request =
        PaymentsAuthorizeData::foreign_try_from((authorization, pmd)).expect("authorize request");
    RouterDataV2 {
        flow: std::marker::PhantomData,
        resource_common_data,
        connector_config: ConnectorSpecificConfig::Multisafepay {
            api_key: Secret::new("test-key".into()),
            base_url: None,
        },
        request,
        response: Err(ErrorResponse::default()),
    }
}

fn card_router() -> AuthorizeRouter {
    let mut router = authorize_router(json!({"card": {
        "card_number": "4111111111111111",
        "card_exp_month": "03", "card_exp_year": "2030", "card_cvc": "123",
        "card_holder_name": "Test Holder"
    }}));
    router.request.email = Some("shopper@example.com".parse().expect("email"));
    router.request.browser_info = Some(BrowserInformation {
        color_depth: Some(24),
        java_enabled: Some(false),
        java_script_enabled: Some(true),
        language: Some("en-GB".into()),
        screen_height: Some(1080),
        screen_width: Some(1920),
        time_zone: Some(-330),
        user_agent: Some("Test browser".into()),
        ip_address: Some("192.0.2.1".parse().expect("IP")),
        accept_header: Some("text/html".into()),
        ..Default::default()
    });
    router
}

#[test]
fn direct_card_request_contains_card_and_browser_details() {
    let router = card_router();
    let request = MultisafepayPaymentsRequest::try_from(&router).expect("direct request");
    let body = serde_json::to_value(&request).expect("JSON");
    assert_eq!(body["type"], "direct");
    assert_eq!(body["gateway"], "VISA");
    assert_eq!(body["amount"], 1234);
    assert_eq!(body["currency"], "EUR");
    assert_eq!(body["gateway_info"]["card_number"], "4111111111111111");
    assert_eq!(body["gateway_info"]["card_holder_name"], "Test Holder");
    assert_eq!(body["gateway_info"]["card_expiry_date"], 3003);
    assert_eq!(body["gateway_info"]["card_cvc"], "123");
    assert_eq!(body["customer"]["ip_address"], "192.0.2.1");
    assert_eq!(body["customer"]["browser"]["screen_color_depth"], "24");
    assert_eq!(body["customer"]["browser"]["time_zone"], "-330");
    assert_eq!(body["customer"]["browser"]["javascript_enabled"], 1);
    assert_eq!(body["customer"]["browser"]["java_enabled"], 0);
    assert_eq!(body["customer"]["browser"]["ip_address"], "192.0.2.1");
    assert_eq!(
        body["payment_options"]["notification_url"],
        "https://merchant.example/webhook"
    );
    assert_eq!(body["gateway_info"]["moto"], false);
    assert_eq!(body["gateway_info"]["flexible_3d"], false);
    assert!(body["gateway_info"].get("term_url").is_none());
    assert!(body.get("capture").is_none());
    assert!(body["customer"].get("disable_send_email").is_none());
    assert!(body.get("days_active").is_none());
    assert!(body.get("seconds_active").is_none());
    let masked = hyperswitch_masking::masked_serialize(&request)
        .expect("masked JSON")
        .to_string();
    assert!(!masked.contains("4111111111111111"));
    assert!(!masked.contains("Test Holder"));
}

#[test]
fn card_authentication_type_controls_flexible_3d_and_term_url() {
    for (auth_type, expected_three_ds) in [
        (common_enums::AuthenticationType::ThreeDs, true),
        (common_enums::AuthenticationType::NoThreeDs, false),
    ] {
        let mut router = card_router();
        router.resource_common_data.auth_type = auth_type;
        let request = MultisafepayPaymentsRequest::try_from(&router).expect("card request");
        let body = serde_json::to_value(request).expect("JSON");
        assert_eq!(body["gateway_info"]["flexible_3d"], expected_three_ds);
        assert_eq!(body["gateway_info"]["moto"], false);
        assert_eq!(
            body["payment_options"]["redirect_url"],
            "https://merchant.example/return"
        );
        if expected_three_ds {
            assert_eq!(
                body["gateway_info"]["term_url"],
                body["payment_options"]["redirect_url"]
            );
        } else {
            assert!(body["gateway_info"].get("term_url").is_none());
        }
    }
}

#[test]
fn card_payment_channel_is_serialized_as_moto() {
    use common_enums::PaymentChannel;

    for (channel, expected) in [
        (Some(PaymentChannel::MailOrder), true),
        (Some(PaymentChannel::TelephoneOrder), true),
        (Some(PaymentChannel::Ecommerce), false),
        (None, false),
    ] {
        let mut router = card_router();
        router.request.payment_channel = channel;
        if expected {
            router.request.browser_info = None;
        }
        let request = MultisafepayPaymentsRequest::try_from(&router).expect("card request");
        let body = serde_json::to_value(request).expect("JSON");
        assert_eq!(body["gateway_info"]["moto"], expected);
        assert_eq!(body["customer"].get("browser").is_none(), expected);
    }
}

#[test]
fn direct_card_requires_browser_data() {
    let mut router = card_router();
    router.request.browser_info = None;
    let error = MultisafepayPaymentsRequest::try_from(&router).expect_err("browser required");
    assert!(matches!(
        error.current_context(),
        domain_types::errors::IntegrationError::MissingRequiredField {
            field_name: "browser_info",
            ..
        }
    ));
    router.request.browser_info = Some(BrowserInformation::default());
    assert!(MultisafepayPaymentsRequest::try_from(&router).is_err());
}

#[test]
fn unsupported_capture_methods_are_rejected() {
    for method in [
        common_enums::CaptureMethod::ManualMultiple,
        common_enums::CaptureMethod::Scheduled,
    ] {
        let mut router = card_router();
        router.request.capture_method = Some(method);
        let error =
            MultisafepayPaymentsRequest::try_from(&router).expect_err("capture unsupported");
        assert!(matches!(
            error.current_context(),
            domain_types::errors::IntegrationError::CaptureMethodNotSupported { .. }
        ));
    }
}

#[test]
fn billing_and_shipping_are_sent_to_their_respective_objects() {
    use domain_types::payment_address::{Address, AddressDetails, PaymentAddress};
    let mut router = card_router();
    let address = |city: &str| Address {
        address: Some(AddressDetails {
            city: Some(Secret::new(city.into())),
            ..Default::default()
        }),
        ..Default::default()
    };
    router.resource_common_data.address = PaymentAddress::new(
        Some(address("Shipping city")),
        Some(address("Billing city")),
        None,
        None,
    );
    let body =
        serde_json::to_value(MultisafepayPaymentsRequest::try_from(&router).expect("request"))
            .expect("JSON");
    assert_eq!(body["customer"]["city"], "Billing city");
    assert_eq!(body["delivery"]["city"], "Shipping city");
}

fn response_router(response: serde_json::Value) -> AuthorizeRouter {
    AuthorizeRouter::try_from(ResponseRouterData {
        response: serde_json::from_value::<MultisafepayPaymentsResponse>(response)
            .expect("response JSON"),
        router_data: card_router(),
        http_code: 200,
    })
    .expect("response mapping")
}

#[test]
fn completed_payment_does_not_redirect_to_merchant_success_url() {
    let result = response_router(json!({"success": true, "data": {
        "status": "completed", "order_id": "order-1", "transaction_id": 1779441514109414_i64,
        "payment_url": "https://merchant.example/success"
    }}));
    assert_eq!(
        result.resource_common_data.status,
        common_enums::AttemptStatus::Charged
    );
    match result.response.expect("payment") {
        PaymentsResponseData::TransactionResponse {
            redirection_data,
            resource_id,
            ..
        } => {
            assert!(redirection_data.is_none());
            assert_eq!(
                resource_id
                    .get_connector_transaction_id()
                    .expect("transaction ID"),
                "1779441514109414"
            );
        }
        _ => panic!("expected transaction"),
    }
}

#[test]
fn challenge_response_preserves_authentication_redirect() {
    let result = response_router(challenge_response());
    assert_eq!(
        result.resource_common_data.status,
        common_enums::AttemptStatus::AuthenticationPending
    );
    let grpc = domain_types::types::generate_payment_authorize_response(result)
        .expect("authorize gRPC response");
    assert_challenge_form(grpc.redirection_data);
}

// Same response shape as a direct-card 3DS challenge, with synthetic identifiers.
fn challenge_response() -> serde_json::Value {
    json!({"success": true, "data": {
        "order_id": "order-1", "transaction_id": 1234567890,
        "amount": 100, "currency": "USD",
        "status": "initialized", "financial_status": "initialized",
        "customer_verification": {"type": "form", "html": "<form>test challenge</form>"},
        "payment_url": "https://testpay.multisafepay.com/customer-verification?sessionid=test-session&type=3ds&md=test-md&lang=en_FI"
    }})
}

fn assert_challenge_form(form: Option<proto::RedirectForm>) {
    match form
        .expect("redirect data")
        .form_type
        .expect("redirect type")
    {
        proto::redirect_form::FormType::Form(form) => {
            assert_eq!(
                form.endpoint,
                "https://testpay.multisafepay.com/customer-verification"
            );
            assert_eq!(form.method(), proto::HttpMethod::Get);
            assert_eq!(form.form_fields.len(), 4);
            assert_eq!(form.form_fields["sessionid"], "test-session");
            assert_eq!(form.form_fields["type"], "3ds");
            assert_eq!(form.form_fields["md"], "test-md");
            assert_eq!(form.form_fields["lang"], "en_FI");
        }
        _ => panic!("browser challenge must be a GET form, not an SDK URI"),
    }
}

#[test]
fn challenge_sync_preserves_authentication_redirect() {
    use domain_types::connector_flow::PSync;
    use domain_types::connector_types::{PaymentsSyncData, ResponseId};

    let authorize = card_router();
    let router = RouterDataV2::<PSync, _, _, PaymentsResponseData> {
        flow: std::marker::PhantomData,
        resource_common_data: authorize.resource_common_data,
        connector_config: authorize.connector_config,
        request: PaymentsSyncData {
            connector_transaction_id: ResponseId::ConnectorTransactionId("1234567890".into()),
            ..Default::default()
        },
        response: Err(ErrorResponse::default()),
    };
    let result = RouterDataV2::<PSync, _, _, _>::try_from(ResponseRouterData {
        response: serde_json::from_value::<MultisafepayPaymentsResponse>(challenge_response())
            .expect("challenge response"),
        router_data: router,
        http_code: 200,
    })
    .expect("sync response");
    assert_eq!(
        result.resource_common_data.status,
        common_enums::AttemptStatus::AuthenticationPending
    );
    let grpc =
        domain_types::types::generate_payment_sync_response(result).expect("sync gRPC response");
    assert_challenge_form(grpc.redirection_data);
}

#[test]
fn challenge_with_invalid_redirect_url_returns_an_error() {
    let mut response = challenge_response();
    response["data"]["payment_url"] = json!("not a valid URL");
    let result = AuthorizeRouter::try_from(ResponseRouterData {
        response: serde_json::from_value::<MultisafepayPaymentsResponse>(response)
            .expect("response JSON"),
        router_data: card_router(),
        http_code: 200,
    });
    assert!(result.is_err());
}

#[test]
fn api_error_envelopes_preserve_codes_on_http_200() {
    for body in [
        json!({"success": false, "data": [], "error_code": 1019, "error_info": "The site is blocked"}),
        json!({"success": false, "data": {}, "error_code": 1019, "error_info": "The site is blocked"}),
        json!({"success": false, "data": null, "error_code": 1019, "error_info": "The site is blocked"}),
        json!({"success": false, "error_code": 1019, "error_info": "The site is blocked"}),
        json!({"success": false, "data": {"error_code": 9999, "error_info": "Ignored nested details"}, "error_code": 1019, "error_info": "The site is blocked"}),
        json!({"success": false, "data": {"status": "completed", "order_id": "order-1"}, "error_code": 1019, "error_info": "The site is blocked"}),
        // Error payloads must not be parsed as successful payment data.
        json!({"success": false, "data": {"amount": "invalid"}, "error_code": 1019, "error_info": "The site is blocked"}),
    ] {
        let result = response_router(body);
        assert_eq!(
            result.resource_common_data.status,
            common_enums::AttemptStatus::Failure
        );
        let error = result.response.expect_err("API error");
        assert_eq!(error.code, "1019");
        assert_eq!(error.message, "The site is blocked");
    }
}

#[test]
fn documented_card_error_response_preserves_top_level_details() {
    for body in [
        json!({"success": false, "data": [], "error_code": 1019, "error_info": "The site is blocked in your account."}),
        json!({"success": false, "data": {}, "error_code": 1019, "error_info": "The site is blocked in your account."}),
    ] {
        let response = serde_json::from_value::<MultisafepayPaymentsResponse>(body.clone())
            .expect("error JSON");
        let MultisafepayPaymentsResponse::Error(response) = response else {
            panic!("expected error variant");
        };
        assert_eq!(response.data.as_ref(), body.get("data"));
        let error = response.into_error_response(404);
        assert_eq!(error.code, "1019");
        assert_eq!(error.message, "The site is blocked in your account.");
        assert_eq!(error.status_code, 404);
    }
}

#[test]
fn expired_payment_is_terminal() {
    let result = response_router(
        json!({"success": true, "data": {"order_id": "order-1", "status": "expired"}}),
    );
    assert_eq!(
        result.resource_common_data.status,
        common_enums::AttemptStatus::Expired
    );
}

#[test]
fn response_variant_is_selected_by_success_without_requiring_an_error_code() {
    for data in [
        json!([]),
        json!({"status": "completed"}),
        serde_json::Value::Null,
    ] {
        let body = json!({"success": false, "data": data});
        let response = serde_json::from_value::<MultisafepayPaymentsResponse>(body.clone())
            .expect("error without error_code");
        let MultisafepayPaymentsResponse::Error(error) = response else {
            panic!("success false must select the error variant");
        };
        assert!(error.error_code.is_none());
        assert_eq!(
            serde_json::to_value(&MultisafepayPaymentsResponse::Error(error)).expect("JSON")
                ["success"],
            false
        );
        let result = response_router(body);
        assert_eq!(
            result.resource_common_data.status,
            common_enums::AttemptStatus::Failure
        );
        assert_eq!(
            result.response.expect_err("decline").code,
            common_utils::consts::NO_ERROR_CODE
        );
    }
    let response = serde_json::from_value::<MultisafepayPaymentsResponse>(json!({
        "success": true,
        "data": {"order_id": "order-1", "status": "completed", "amount": 100},
        "error_code": 1019
    }))
    .expect("success flag takes precedence over error_code");
    assert!(matches!(response, MultisafepayPaymentsResponse::Success(_)));
}

#[test]
fn response_requires_a_boolean_success_flag() {
    for body in [
        json!({"data": {}, "error_code": 1019}),
        json!({"success": "true", "data": {}}),
        json!({"success": null, "data": {}}),
        json!({"success": 0, "error_code": 1019}),
    ] {
        assert!(serde_json::from_value::<MultisafepayPaymentsResponse>(body).is_err());
    }
}

#[test]
fn malformed_success_is_not_reinterpreted_as_a_decline() {
    let connector = super::Multisafepay::<DefaultPCIHolder>::new();
    for body in [
        json!({"success": true, "data": []}),
        json!({"success": true, "data": null}),
        json!({"success": true}),
        json!({"success": true, "data": [], "error_code": 1019, "error_info": "Must not become a decline"}),
        json!({"success": true, "data": {"amount": "invalid"}}),
        json!({"success": true, "data": {"amount": 49.95}}),
        json!({"success": true, "data": {"transaction_id": 1.5}}),
        json!({"success": true, "data": {"transaction_id": true}}),
        json!({"success": true, "data": {"transaction_id": {}}}),
    ] {
        assert!(connector
            .handle_response_v2(&google_pay_router(), None, capture_response(body, 200))
            .is_err());
    }
}

#[test]
fn redirect_wallet_still_works_without_card_browser_information() {
    let mut router = authorize_router(json!({"paypal_redirect": {}}));
    router.request.email = Some("shopper@example.com".parse().expect("email"));
    let request = MultisafepayPaymentsRequest::try_from(&router).expect("redirect request");
    let body = serde_json::to_value(&request).expect("JSON");
    assert_eq!(body["type"], "redirect");
    assert_eq!(body["gateway"], "PAYPAL");
    assert!(body["customer"].get("browser").is_none());
    assert!(body.get("gateway_info").is_none());
}

#[test]
fn manual_capture_is_sent_and_authorization_is_not_reported_as_charged() {
    let mut router = card_router();
    router.request.capture_method = Some(common_enums::CaptureMethod::Manual);
    let body = serde_json::to_value(
        MultisafepayPaymentsRequest::try_from(&router).expect("manual request"),
    )
    .expect("JSON");
    assert_eq!(body["capture"], "manual");
    for (financial_status, expected) in [
        ("initialized", common_enums::AttemptStatus::Authorized),
        ("completed", common_enums::AttemptStatus::Charged),
    ] {
        let result = AuthorizeRouter::try_from(ResponseRouterData {
            response: serde_json::from_value::<MultisafepayPaymentsResponse>(json!({"success": true, "data": {
                "order_id": "order-1", "status": "completed", "financial_status": financial_status,
                "payment_url": "https://merchant.example/success"
            }})).expect("response"),
            router_data: router.clone(), http_code: 200,
        }).expect("response mapping");
        assert_eq!(result.resource_common_data.status, expected);
    }
}

#[test]
fn all_customer_fields_are_mapped_and_sensitive_details_are_masked() {
    use domain_types::payment_address::{
        Address, AddressDetails, PaymentAddress, PhoneDetails, StateDetails,
    };
    let mut router = card_router();
    router.resource_common_data.address = PaymentAddress::new(
        None,
        Some(Address {
            address: Some(AddressDetails {
                first_name: Some(Secret::new("Jane".into())),
                last_name: Some(Secret::new("Doe".into())),
                line1: Some(Secret::new("Main Street".into())),
                line2: Some(Secret::new("Suite 5".into())),
                city: Some(Secret::new("Amsterdam".into())),
                zip: Some(Secret::new("1234 AB".into())),
                state: Some(StateDetails::from_code(Secret::new("NH".into()))),
                country: Some(common_enums::CountryAlpha2::NL),
                ..Default::default()
            }),
            phone: Some(PhoneDetails {
                number: Some(Secret::new("612345678".into())),
                country_code: Some("31".into()),
            }),
            ..Default::default()
        }),
        None,
        None,
    );
    router.request.customer_id = Some(
        common_utils::id_type::CustomerId::try_from(std::borrow::Cow::from(
            "customer-123".to_string(),
        ))
        .expect("customer ID"),
    );
    router
        .request
        .browser_info
        .as_mut()
        .expect("browser")
        .referer = Some("https://merchant.example/checkout".into());
    let request = MultisafepayPaymentsRequest::try_from(&router).expect("customer request");
    let body = serde_json::to_value(&request).expect("JSON");
    let customer = &body["customer"];
    for (field, expected) in [
        ("first_name", "Jane"),
        ("last_name", "Doe"),
        ("address1", "Main Street"),
        ("address2", "Suite 5"),
        ("zip_code", "1234 AB"),
        ("city", "Amsterdam"),
        ("state", "NH"),
        ("country", "NL"),
        ("phone", "+31612345678"),
        ("email", "shopper@example.com"),
        ("reference", "customer-123"),
        ("user_agent", "Test browser"),
        ("referrer", "https://merchant.example/checkout"),
    ] {
        assert_eq!(customer[field], expected, "{field}");
    }
    assert!(customer.get("disable_send_email").is_none());
    assert!(customer.get("house_number").is_none());
    let masked = hyperswitch_masking::masked_serialize(&request)
        .expect("masked JSON")
        .to_string();
    for value in ["Main Street", "Suite 5", "+31612345678", "1234 AB"] {
        assert!(!masked.contains(value));
    }
}

#[test]
fn customer_address_is_forwarded_without_truncation() {
    use domain_types::payment_address::{Address, AddressDetails, PaymentAddress};
    let mut router = card_router();
    for length in [64, 65] {
        let address_line = "A".repeat(length);
        router.resource_common_data.address = PaymentAddress::new(
            None,
            Some(Address {
                address: Some(AddressDetails {
                    line2: Some(Secret::new(address_line.clone())),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            None,
            None,
        );
        let body = serde_json::to_value(
            MultisafepayPaymentsRequest::try_from(&router).expect("customer request"),
        )
        .expect("JSON");
        assert_eq!(body["customer"]["address2"], address_line);
    }
}
