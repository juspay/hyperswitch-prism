//! Response-mapping tests for iPay, using fixtures shaped like real sandbox replies.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use common_enums::{AttemptStatus, Currency, PaymentMethodType};
use common_utils::types::{MinorUnit, Money};
use domain_types::{
    connector_flow::{Authorize, CreateOrder, PSync},
    connector_types::{
        PaymentCreateOrderData, PaymentCreateOrderResponse, PaymentFlowData, PaymentsAuthorizeData,
        PaymentsResponseData, PaymentsSyncData, ResponseId,
    },
    payment_method_data::{DefaultPCIHolder, PaymentMethodData},
    router_data::{
        AdditionalPaymentMethodConnectorResponse, ConnectorSpecificConfig, ErrorResponse,
        FlowStatus,
    },
    router_data_v2::RouterDataV2,
    router_response_types::RedirectForm,
};
use hyperswitch_masking::Secret;
use serde_json::{json, Value};

use super::{
    transformers::{IpayAuthorizeResponse, IpayCreateOrderResponse, IpayPsyncResponse},
    IpayAmountConvertor,
};
use crate::types::ResponseRouterData;

type CreateOrderData =
    RouterDataV2<CreateOrder, PaymentFlowData, PaymentCreateOrderData, PaymentCreateOrderResponse>;
type AuthorizeData = RouterDataV2<
    Authorize,
    PaymentFlowData,
    PaymentsAuthorizeData<DefaultPCIHolder>,
    PaymentsResponseData,
>;
type PSyncData = RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>;

const MD_ORDER: &str = "d364d2f4-39af-47a7-ba98-6be339f22f97";
const ORDER_NUMBER: &str = "pay_cardtest1256789012";
const HTTP_OK: u16 = 200;

fn ron_100() -> Money {
    IpayAmountConvertor::convert_back(MinorUnit::new(100), Currency::RON).unwrap()
}

fn config() -> ConnectorSpecificConfig {
    ConnectorSpecificConfig::Ipay {
        username: Secret::new("test-user".to_string()),
        password: Secret::new("test-password".to_string()),
        base_url: None,
    }
}

fn flow_data() -> PaymentFlowData {
    PaymentFlowData {
        merchant_id: Default::default(),
        customer_id: Default::default(),
        connector_customer: Default::default(),
        payment_id: Default::default(),
        attempt_id: Default::default(),
        status: AttemptStatus::Pending,
        payment_method: Default::default(),
        payment_method_type: Some(PaymentMethodType::Card),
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
        connector_order_id: Some(MD_ORDER.to_string()),
        preprocessing_id: Default::default(),
        connector_api_version: Default::default(),
        connector_request_reference_id: ORDER_NUMBER.to_string(),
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
    }
}

fn create_order_data() -> CreateOrderData {
    RouterDataV2 {
        flow: std::marker::PhantomData,
        resource_common_data: flow_data(),
        connector_config: config(),
        request: PaymentCreateOrderData {
            money: ron_100(),
            currency: Currency::RON,
            integrity_object: None,
            metadata: None,
            webhook_url: None,
            payment_method_type: Some(PaymentMethodType::Card),
            order_details: None,
            setup_future_usage: None,
            customer_id: None,
        },
        response: Err(ErrorResponse::default()),
    }
}

fn authorize_data() -> AuthorizeData {
    RouterDataV2 {
        flow: std::marker::PhantomData,
        resource_common_data: flow_data(),
        connector_config: config(),
        request: PaymentsAuthorizeData {
            purpose_of_payment: None,
            payment_method_data: PaymentMethodData::NetworkToken(Default::default()),
            money: ron_100(),
            order_tax_amount: Default::default(),
            surcharge_money: Default::default(),
            email: Default::default(),
            customer_document_details: Default::default(),
            customer_date_of_birth: Default::default(),
            customer_name: Default::default(),
            currency: Currency::RON,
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
            is_stored_credential: Default::default(),
            payment_expiry: Default::default(),
        },
        response: Err(ErrorResponse::default()),
    }
}

fn psync_data(previous_status: AttemptStatus) -> PSyncData {
    let mut resource_common_data = flow_data();
    resource_common_data.status = previous_status;
    RouterDataV2 {
        flow: std::marker::PhantomData,
        resource_common_data,
        connector_config: config(),
        request: PaymentsSyncData {
            connector_transaction_id: ResponseId::ConnectorTransactionId(MD_ORDER.to_string()),
            money: ron_100(),
            ..Default::default()
        },
        response: Err(ErrorResponse::default()),
    }
}

fn create_order(body: Value) -> CreateOrderData {
    let response: IpayCreateOrderResponse = serde_json::from_value(body).unwrap();
    CreateOrderData::try_from(ResponseRouterData {
        response,
        router_data: create_order_data(),
        http_code: HTTP_OK,
    })
    .unwrap()
}

fn authorize(body: Value) -> AuthorizeData {
    let response: IpayAuthorizeResponse = serde_json::from_value(body).unwrap();
    AuthorizeData::try_from(ResponseRouterData {
        response,
        router_data: authorize_data(),
        http_code: HTTP_OK,
    })
    .unwrap()
}

fn psync(body: Value, previous_status: AttemptStatus) -> PSyncData {
    let response: IpayPsyncResponse = serde_json::from_value(body).unwrap();
    PSyncData::try_from(ResponseRouterData {
        response,
        router_data: psync_data(previous_status),
        http_code: HTTP_OK,
    })
    .unwrap()
}

/// A getOrderStatusExtended reply in RON, like the sandbox sample.
fn order_status_body(order_status: Value) -> Value {
    json!({
        "errorCode": "0",
        "errorMessage": "Success",
        "orderNumber": ORDER_NUMBER,
        "orderStatus": order_status,
        "actionCode": 0,
        "actionCodeDescription": "Request processed successfully",
        "amount": 100,
        "currency": "946",
        "cardAuthInfo": { "approvalCode": "588269" },
        "authRefNum": "310808202031",
        "paymentAmountInfo": { "depositedAmount": 100 }
    })
}

fn is_payment_failure(error: &ErrorResponse) -> bool {
    matches!(
        error.attempt_status,
        Some(FlowStatus::Payment(AttemptStatus::Failure))
    )
}

fn auth_code_and_rrn(data: &PaymentFlowData) -> (Option<String>, Option<Value>) {
    match data
        .connector_response
        .as_ref()
        .and_then(|response| response.additional_payment_method_data.as_ref())
    {
        Some(AdditionalPaymentMethodConnectorResponse::Card {
            auth_code,
            authentication_data,
            ..
        }) => (auth_code.clone(), authentication_data.clone()),
        _ => (None, None),
    }
}

// ----------------------------------------------------------------------------
// CreateOrder (register.do)
// ----------------------------------------------------------------------------

#[test]
fn create_order_success_returns_md_order_as_connector_order_id() {
    let result = create_order(json!({
        "orderId": MD_ORDER,
        "formUrl": "https://ecclients-sandbox.btrl.ro/payment/merchants/test/payment.html"
    }));
    assert_eq!(result.resource_common_data.status, AttemptStatus::Pending);
    assert_eq!(
        result.resource_common_data.connector_order_id.as_deref(),
        Some(MD_ORDER)
    );
    assert_eq!(result.response.unwrap().connector_order_id, MD_ORDER);
}

#[test]
fn create_order_error_code_returns_ipay_error() {
    let result = create_order(json!({
        "errorCode": "1",
        "errorMessage": "Order number is duplicated"
    }));
    assert_eq!(result.resource_common_data.status, AttemptStatus::Failure);
    let error = result.response.unwrap_err();
    assert_eq!(error.code, "1");
    assert_eq!(error.message, "Order number is duplicated");
}

#[test]
fn create_order_without_order_id_is_not_a_success() {
    // Success code (or none) but no orderId: the response is malformed, never a registered order.
    for body in [json!({ "errorCode": "0" }), json!({})] {
        let result = create_order(body);
        assert_eq!(result.resource_common_data.status, AttemptStatus::Failure);
        let error = result.response.unwrap_err();
        assert_eq!(error.message, "register.do returned no orderId");
        assert_eq!(
            error.reason.as_deref(),
            Some("register.do returned no orderId")
        );
    }
}

// ----------------------------------------------------------------------------
// Authorize (processform.do)
// ----------------------------------------------------------------------------

#[test]
fn authorize_approved_is_charged_with_auth_code_and_rrn() {
    let result = authorize(json!({
        "info": "Your order is proceeded, redirecting...",
        "errorCode": 0,
        "actionCode": 0,
        "actionCodeDescription": "Payment approved and completed successfully",
        "refNum": "310810539661",
        "approvalCode": "739122"
    }));
    assert_eq!(result.resource_common_data.status, AttemptStatus::Charged);
    let (auth_code, authentication_data) = auth_code_and_rrn(&result.resource_common_data);
    assert_eq!(auth_code.as_deref(), Some("739122"));
    assert_eq!(
        authentication_data,
        Some(json!({ "retrieval_reference_number": "310810539661" }))
    );
    match result.response.unwrap() {
        PaymentsResponseData::TransactionResponse {
            resource_id,
            connector_response_reference_id,
            ..
        } => {
            assert!(matches!(
                resource_id,
                ResponseId::ConnectorTransactionId(id) if id == MD_ORDER
            ));
            assert_eq!(
                connector_response_reference_id.as_deref(),
                Some(ORDER_NUMBER)
            );
        }
        other => panic!("unexpected response {other:?}"),
    }
}

#[test]
fn authorize_error_code_as_string_is_read_like_a_number() {
    let result = authorize(json!({ "errorCode": "0", "actionCode": 0 }));
    assert_eq!(result.resource_common_data.status, AttemptStatus::Charged);
}

#[test]
fn authorize_acs_challenge_redirects_to_acs_with_creq() {
    let acs_url = "https://ecclients-sandbox.btrl.ro/test_acs2/acs/api/3ds2/creqbrw/fe99bf2d";
    let result = authorize(json!({
        "info": "Your order is proceeded, redirecting...",
        "acsUrl": acs_url,
        "cReq": "eyJ0aHJlZURTU2VydmVyVHJhbnNJRCI6ImZlOTkifQ",
        "errorCode": 0
    }));
    assert_eq!(
        result.resource_common_data.status,
        AttemptStatus::AuthenticationPending
    );
    match result.response.unwrap() {
        PaymentsResponseData::TransactionResponse {
            redirection_data, ..
        } => match redirection_data.map(|form| *form) {
            Some(RedirectForm::Form {
                endpoint,
                form_fields,
                ..
            }) => {
                assert_eq!(endpoint, acs_url);
                assert_eq!(
                    form_fields.get("creq").map(String::as_str),
                    Some("eyJ0aHJlZURTU2VydmVyVHJhbnNJRCI6ImZlOTkifQ")
                );
            }
            other => panic!("expected a 3DS form, got {other:?}"),
        },
        other => panic!("unexpected response {other:?}"),
    }
    assert_eq!(
        auth_code_and_rrn(&result.resource_common_data),
        (None, None)
    );
}

#[test]
fn authorize_non_zero_action_code_is_declined() {
    let result = authorize(json!({
        "info": "Payment declined. Please, contact with your bank.",
        "errorCode": 0,
        "actionCode": 801,
        "actionCodeDescription": "Issuer timeout",
        "refNum": "310810817551",
        "approvalCode": "000000"
    }));
    assert_eq!(result.resource_common_data.status, AttemptStatus::Failure);
    assert_eq!(
        auth_code_and_rrn(&result.resource_common_data),
        (None, None)
    );
    let error = result.response.unwrap_err();
    assert!(is_payment_failure(&error));
    assert_eq!(error.code, "801");
    assert_eq!(error.message, "Issuer timeout");
    assert_eq!(error.network_decline_code, None);
    assert_eq!(error.connector_transaction_id.as_deref(), Some(MD_ORDER));
}

#[test]
fn authorize_without_action_code_or_challenge_is_pending() {
    for body in [
        json!({ "info": "Redirecting...", "errorCode": 0 }),
        json!({ "error": "Please reload payment page", "errorCode": 0 }),
        // A challenge needs both acsUrl and cReq.
        json!({ "acsUrl": "https://acs.example", "errorCode": 0 }),
    ] {
        let result = authorize(body);
        assert_eq!(result.resource_common_data.status, AttemptStatus::Pending);
        assert!(result.response.is_ok());
    }
}

#[test]
fn authorize_invalid_cardholder_name_is_failure() {
    let result = authorize(json!({
        "errorCode": 1,
        "errorMessage": "The cardholder name is invalid"
    }));
    assert_eq!(result.resource_common_data.status, AttemptStatus::Failure);
    let error = result.response.unwrap_err();
    assert!(is_payment_failure(&error));
    assert_eq!(error.code, "1");
    assert_eq!(error.message, "The cardholder name is invalid");
}

#[test]
fn authorize_other_or_missing_error_code_is_pending() {
    for body in [
        json!({ "errorCode": 5, "errorMessage": "No payment attempts remaining" }),
        json!({ "errorCode": 7, "actionCode": 0 }),
        // errorCode is mandatory on processform, so its absence is never trusted.
        json!({ "actionCode": 0 }),
        json!({ "actionCode": 801, "actionCodeDescription": "Issuer timeout" }),
    ] {
        let result = authorize(body);
        assert_eq!(result.resource_common_data.status, AttemptStatus::Pending);
        assert!(result.response.is_ok());
    }
}

// ----------------------------------------------------------------------------
// PSync (getOrderStatusExtended.do)
// ----------------------------------------------------------------------------

#[test]
fn psync_order_status_maps_to_attempt_status() {
    for (order_status, expected) in [
        (0, AttemptStatus::Pending),
        (1, AttemptStatus::Authorized),
        (2, AttemptStatus::Charged),
        (3, AttemptStatus::Voided),
        (4, AttemptStatus::Charged),
        (5, AttemptStatus::AuthenticationPending),
        (7, AttemptStatus::Charged),
    ] {
        let result = psync(
            order_status_body(json!(order_status)),
            AttemptStatus::AuthenticationPending,
        );
        assert_eq!(
            result.resource_common_data.status, expected,
            "orderStatus {order_status}"
        );
        assert!(result.response.is_ok(), "orderStatus {order_status}");
    }
}

#[test]
fn psync_declined_order_is_failure_with_action_code() {
    let mut body = order_status_body(json!(6));
    body["actionCode"] = json!(861);
    body["actionCodeDescription"] = json!("Invalid expiry date.");
    let result = psync(body, AttemptStatus::Pending);
    assert_eq!(result.resource_common_data.status, AttemptStatus::Failure);
    let error = result.response.unwrap_err();
    assert!(is_payment_failure(&error));
    assert_eq!(error.code, "861");
    assert_eq!(error.message, "Invalid expiry date.");
}

#[test]
fn psync_unknown_or_missing_order_status_keeps_previous_status() {
    let mut without_status = order_status_body(Value::Null);
    without_status
        .as_object_mut()
        .unwrap()
        .remove("orderStatus");
    for body in [order_status_body(json!(99)), without_status] {
        let result = psync(body, AttemptStatus::AuthenticationPending);
        assert_eq!(
            result.resource_common_data.status,
            AttemptStatus::AuthenticationPending
        );
    }
}

#[test]
fn psync_charged_reports_captured_amount_auth_code_and_rrn() {
    let result = psync(order_status_body(json!(2)), AttemptStatus::Pending);
    assert_eq!(result.resource_common_data.captured_money, Some(ron_100()));
    let (auth_code, authentication_data) = auth_code_and_rrn(&result.resource_common_data);
    assert_eq!(auth_code.as_deref(), Some("588269"));
    assert_eq!(
        authentication_data,
        Some(json!({ "retrieval_reference_number": "310808202031" }))
    );
    let integrity = result.request.integrity_object.unwrap();
    assert_eq!(integrity.amount, MinorUnit::new(100));
    assert_eq!(integrity.currency, Currency::RON);
}

#[test]
fn psync_credentials_error_code_two_is_failure() {
    let result = psync(
        json!({ "errorCode": "2", "errorMessage": "The order is declined" }),
        AttemptStatus::Pending,
    );
    assert_eq!(result.resource_common_data.status, AttemptStatus::Failure);
    let error = result.response.unwrap_err();
    assert!(is_payment_failure(&error));
    assert_eq!(error.code, "2");
}

#[test]
fn psync_other_error_codes_leave_status_unchanged() {
    for code in ["1", "5", "6", "7"] {
        let result = psync(
            json!({ "errorCode": code, "errorMessage": "Unregistered OrderId" }),
            AttemptStatus::AuthenticationPending,
        );
        assert_eq!(
            result.resource_common_data.status,
            AttemptStatus::AuthenticationPending,
            "errorCode {code}"
        );
        let error = result.response.unwrap_err();
        assert_eq!(error.attempt_status, None, "errorCode {code}");
        assert_eq!(error.code, code);
    }
}

#[test]
fn psync_unknown_echoed_currency_falls_back_to_payment_currency() {
    for code in [json!("000"), json!("999"), Value::Null] {
        let mut body = order_status_body(json!(2));
        body["currency"] = code;
        let result = psync(body, AttemptStatus::Pending);
        assert_eq!(result.resource_common_data.status, AttemptStatus::Charged);
        assert_eq!(
            result.request.integrity_object.unwrap().currency,
            Currency::RON
        );
    }
}

#[test]
fn psync_different_echoed_currency_is_reported_for_the_integrity_check() {
    let mut body = order_status_body(json!(2));
    body["currency"] = json!("978");
    let result = psync(body, AttemptStatus::Pending);
    assert_eq!(
        result.request.integrity_object.unwrap().currency,
        Currency::EUR
    );
}
