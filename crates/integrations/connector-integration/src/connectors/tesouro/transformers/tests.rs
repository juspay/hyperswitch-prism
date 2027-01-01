#![allow(clippy::expect_used, clippy::panic)]

use std::marker::PhantomData;

use common_enums::{
    AttemptStatus, AuthenticationType, AuthorizationStatus, CaptureMethod, Currency, FutureUsage,
    RefundStatus,
};
use common_utils::types::Money;
use domain_types::{
    connector_flow::{
        Authorize, Capture, IncrementalAuthorization, PSync, RSync, Refund, RepeatPayment,
        SetupMandate, Void,
    },
    connector_types::{
        ConnectorMandateReferenceId, MandateIds, MandateReferenceId, MultipleCaptureRequestData,
        NetworkMandateIdRef, NetworkTokenWithNTIRef, PaymentFlowData, PaymentVoidData,
        PaymentsAuthorizeData, PaymentsCaptureData, PaymentsIncrementalAuthorizationData,
        PaymentsResponseData, PaymentsSyncData, RefundFlowData, RefundSyncData, RefundsData,
        RefundsResponseData, RepeatPaymentData, ResponseId, SetupMandateRequestData,
    },
    errors::IntegrationError,
    mandates::CustomerAcceptance,
    payment_address::PaymentAddress,
    payment_method_data::{
        ApplePayPaymentData, Card, DecryptedWalletTokenDetailsForNetworkTransactionId,
        DefaultPCIHolder, GpayTokenizationData, NetworkTokenData, PaymentMethodData, RawCardNumber,
        TokenSource, WalletData,
    },
    router_data::{
        ConnectorSpecificConfig, ErrorResponse, FlowStatus, RecurringMandatePaymentData,
    },
    router_data_v2::RouterDataV2,
    types::Connectors,
};
use hyperswitch_masking::ExposeInterface;
use serde_json::{json, Value};

use super::{
    TesouroAuthorizeRequest, TesouroAuthorizeResponse, TesouroCaptureRequest,
    TesouroCaptureResponse, TesouroIncrementRequest, TesouroIncrementResponse,
    TesouroRefundRequest, TesouroRefundResponse, TesouroRefundSyncRequest,
    TesouroRefundSyncResponse, TesouroRepeatPaymentRequest, TesouroRepeatPaymentResponse,
    TesouroSetupMandateRequest, TesouroSetupMandateResponse, TesouroSyncResponse,
    TesouroVoidRequest, TesouroVoidResponse, TesouroWalletType,
};
use crate::{
    connectors::tesouro::{Tesouro, TesouroRouterData},
    types::ResponseRouterData,
};

fn money() -> Money {
    serde_json::from_value(json!({"amount": 1234, "currency": "USD"}))
        .expect("domain money fixture")
}

fn router_data<F, R>(request: R) -> RouterDataV2<F, PaymentFlowData, R, PaymentsResponseData> {
    RouterDataV2 {
        flow: PhantomData,
        resource_common_data: payment_flow_data(),
        connector_config: ConnectorSpecificConfig::Tesouro {
            api_key: "test-client".to_string().into(),
            api_secret: "test-secret".to_string().into(),
            key1: "test-acceptor".to_string().into(),
            base_url: None,
        },
        request,
        response: Err(Default::default()),
    }
}

fn capture_data() -> PaymentsCaptureData {
    PaymentsCaptureData {
        capture_money: money(),
        currency: Currency::USD,
        connector_transaction_id: ResponseId::ConnectorTransactionId(
            "authorization-id".to_string(),
        ),
        connector_feature_data: Some(json!({"paymentId": "payment-id"}).into()),
        capture_method: Some(CaptureMethod::Manual),
        ..PaymentsCaptureData::default()
    }
}

fn void_data() -> PaymentVoidData {
    PaymentVoidData {
        connector_transaction_id: "authorization-id".to_string(),
        payment_method_data: None,
        cancellation_reason: None,
        integrity_object: None,
        raw_connector_response: None,
        browser_info: None,
        money: Some(money()),
        currency: Some(Currency::USD),
        connector_feature_data: Some(json!({"paymentId": "payment-id"}).into()),
        metadata: None,
        merchant_order_id: None,
        split_payments: None,
        original_authorization_data: None,
    }
}

fn capture_request(
    request: PaymentsCaptureData,
) -> Result<Value, error_stack::Report<IntegrationError>> {
    TesouroCaptureRequest::try_from(TesouroRouterData {
        connector: Tesouro::<DefaultPCIHolder>::new().clone(),
        router_data: router_data::<Capture, _>(request),
    })
    .map(|request| serde_json::to_value(request).expect("serialize capture"))
}

fn capture_response(
    value: Value,
) -> RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData> {
    RouterDataV2::try_from(ResponseRouterData {
        response: serde_json::from_value::<TesouroCaptureResponse>(value)
            .expect("parse capture fixture"),
        router_data: router_data::<Capture, _>(capture_data()),
        http_code: 200,
    })
    .expect("convert capture response")
}

fn void_response(
    value: Value,
) -> RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData> {
    RouterDataV2::try_from(ResponseRouterData {
        response: serde_json::from_value::<TesouroVoidResponse>(value).expect("parse void fixture"),
        router_data: router_data::<Void, _>(void_data()),
        http_code: 200,
    })
    .expect("convert void response")
}

fn transaction(code: &str) -> Value {
    json!({
        "transactionId": "operation-id", "paymentId": "payment-id",
        "processorResponseCode": code, "message": "processor outcome",
        "networkResponseDetails": {"networkResponseCode": "05"}
    })
}

fn assert_transaction(response: PaymentsResponseData) {
    match response {
        PaymentsResponseData::TransactionResponse {
            resource_id,
            connector_metadata,
            ..
        } => {
            assert!(
                matches!(resource_id, ResponseId::ConnectorTransactionId(id) if id == "operation-id")
            );
            assert_eq!(connector_metadata, Some(json!({"paymentId":"payment-id"})));
        }
        _ => panic!("expected transaction response"),
    }
}

fn payment_flow_data() -> PaymentFlowData {
    PaymentFlowData {
        merchant_id: common_utils::id_type::MerchantId::default(),
        customer_id: None,
        connector_customer: None,
        payment_id: "pay_test".to_string(),
        attempt_id: "attempt_test".to_string(),
        status: AttemptStatus::Pending,
        payment_method: common_enums::PaymentMethod::Card,
        payment_method_type: None,
        description: None,
        return_url: None,
        address: PaymentAddress::default(),
        auth_type: AuthenticationType::NoThreeDs,
        connector_feature_data: None,
        captured_money: None,
        capturable_money: None,
        money: None,
        access_token: None,
        session_token: None,
        reference_id: None,
        connector_order_id: None,
        preprocessing_id: None,
        connector_api_version: None,
        connector_request_reference_id: "card-lifecycle".to_string(),
        test_mode: None,
        connector_http_status_code: None,
        connector_response_headers: None,
        external_latency: None,
        connectors: Connectors::default().into(),
        raw_connector_response: None,
        typed_connector_response: None,
        raw_connector_request: None,
        typed_connector_request: None,
        vault_headers: None,
        connector_response: None,
        recurring_mandate_payment_data: None,
        order_details: None,
        authorized_money: None,
        l2_l3_data: None,
        merchant_request_id: None,
        sender_payment_instrument_id: None,
        connector_returned_payment_method_details: None,
        settlement_status: None,
        raw_connector_status: None,
    }
}

fn authorize_data(capture_method: CaptureMethod) -> PaymentsAuthorizeData<DefaultPCIHolder> {
    PaymentsAuthorizeData {
        payment_method_data: PaymentMethodData::Card(Card {
            card_number: RawCardNumber("4111111111111111".parse().expect("test PAN")),
            card_exp_month: "12".to_string().into(),
            card_exp_year: "2030".to_string().into(),
            card_cvc: "123".to_string().into(),
            ..Card::default()
        }),
        money: money(),
        order_tax_amount: None,
        surcharge_money: None,
        email: None,
        customer_document_details: None,
        customer_date_of_birth: None,
        customer_name: None,
        currency: Currency::USD,
        confirm: true,
        billing_descriptor: None,
        capture_method: Some(capture_method),
        router_return_url: None,
        webhook_url: None,
        complete_authorize_url: None,
        mandate_id: None,
        setup_future_usage: None,
        off_session: None,
        is_stored_credential: None,
        browser_info: None,
        order_category: None,
        session_token: None,
        access_token: None,
        customer_acceptance: None,
        enrolled_for_3ds: None,
        related_transaction_id: None,
        payment_experience: None,
        payment_method_type: None,
        customer_id: None,
        request_incremental_authorization: None,
        metadata: None,
        authentication_data: None,
        split_payments: None,
        split_settlement: None,
        merchant_order_id: None,
        shipping_cost: None,
        merchant_account_id: None,
        integrity_object: None,
        integrity_specifications: None,
        merchant_config_currency: None,
        all_keys_required: None,
        request_extended_authorization: None,
        enable_overcapture: None,
        setup_mandate_details: None,
        connector_feature_data: None,
        connector_testing_data: None,
        client_platform: None,
        payment_channel: None,
        enable_partial_authorization: None,
        locale: None,
        redirect_response: None,
        threeds_method_comp_ind: None,
        continue_redirection_url: None,
        tokenization: None,
        mit_category: None,
        domain_data: None,
        risk_assessment_data: None,
        partner_merchant_identifier_details: None,
        currency_conversion_data: None,
        is_account_funding_transaction: None,
        recipient_details: None,
        sender_details: None,
        purpose_of_payment: None,
        additional_connector_details: None,
        customer: None,
        business_country: None,
        merchant_details: None,
        enable_avs_check: None,
        enable_account_name_verification: None,
        payment_expiry: None,
    }
}

#[test]
fn guest_card_authorization_preserves_manual_and_automatic_capture_semantics() {
    for (method, automatic_capture, intent) in [
        (CaptureMethod::Manual, "NEVER", "PRE_AUTHORIZATION"),
        (
            CaptureMethod::Automatic,
            "ON_APPROVAL",
            "FINAL_AUTHORIZATION",
        ),
    ] {
        let data = router_data::<Authorize, _>(authorize_data(method));
        assert!(data.resource_common_data.customer_id.is_none());
        let request = TesouroAuthorizeRequest::try_from(TesouroRouterData {
            connector: Tesouro::<DefaultPCIHolder>::new().clone(),
            router_data: data,
        })
        .expect("build guest card authorization");
        let request = serde_json::to_value(request).expect("serialize authorization");
        let input = request
            .pointer("/variables/authorizeCustomerInitiatedTransactionInput")
            .expect("required request field");
        assert_eq!(
            input
                .pointer("/automaticCapture")
                .expect("required request field"),
            automatic_capture
        );
        assert_eq!(
            input
                .pointer("/authorizationIntent")
                .expect("required request field"),
            intent
        );
        assert_eq!(
            input
                .pointer("/transactionAmountDetails/totalAmount")
                .expect("required request field"),
            12.34
        );
        assert!(input.get("customerId").is_none());
        assert_eq!(
            input
                .pointer("/paymentMethodDetails/cardWithPanDetails/paymentEntryMode")
                .expect("required request field"),
            "KEYED"
        );
    }
}

#[test]
fn unsupported_capture_modes_and_three_ds_remain_rejected() {
    for method in [CaptureMethod::ManualMultiple, CaptureMethod::Scheduled] {
        let result = TesouroAuthorizeRequest::try_from(TesouroRouterData {
            connector: Tesouro::<DefaultPCIHolder>::new().clone(),
            router_data: router_data::<Authorize, _>(authorize_data(method)),
        });
        assert!(matches!(
            result.expect_err("unsupported mode").current_context(),
            IntegrationError::CaptureMethodNotSupported { .. }
        ));
    }
    let mut data = router_data::<Authorize, _>(authorize_data(CaptureMethod::Manual));
    data.resource_common_data.auth_type = AuthenticationType::ThreeDs;
    let result = TesouroAuthorizeRequest::try_from(TesouroRouterData {
        connector: Tesouro::<DefaultPCIHolder>::new().clone(),
        router_data: data,
    });
    assert!(matches!(
        result
            .expect_err("3DS must not be downgraded")
            .current_context(),
        IntegrationError::NotSupported { .. }
    ));
}

#[test]
fn authorization_response_uses_capture_mode_and_retains_cohort_id() {
    for (method, typename, expected) in [
        (
            CaptureMethod::Manual,
            "AuthorizationApproval",
            AttemptStatus::Authorized,
        ),
        (
            CaptureMethod::Automatic,
            "AuthorizationApproval",
            AttemptStatus::Charged,
        ),
        (
            CaptureMethod::Manual,
            "AuthorizationDecline",
            AttemptStatus::AuthorizationFailed,
        ),
    ] {
        let response: TesouroAuthorizeResponse = serde_json::from_value(json!({"data": {
            "authorizeCustomerInitiatedTransaction": {"authorizationResponse": {
                "__typename": typename, "transactionId": "operation-id", "paymentId": "payment-id", "processorResponseCode": if typename == "AuthorizationApproval" { "A0000" } else { "D1005" }, "message": "processor outcome"
            }}
        }}))
        .expect("parse authorization");
        let result = RouterDataV2::try_from(ResponseRouterData {
            response,
            router_data: router_data::<Authorize, _>(authorize_data(method)),
            http_code: 200,
        })
        .expect("convert authorization");
        assert_eq!(result.resource_common_data.status, expected);
        if expected == AttemptStatus::AuthorizationFailed {
            assert!(result.response.is_err());
        } else {
            assert_transaction(result.response.expect("approved"));
        }
    }
}

#[test]
fn capture_uses_cohort_id_explicit_amount_and_distinct_retry_reference() {
    let request = capture_request(capture_data()).expect("capture request");
    assert_eq!(
        request
            .pointer("/variables/captureAuthorizationInput")
            .expect("required request field"),
        &json!({
            "acceptorId": "test-acceptor", "paymentId": "payment-id",
            "transactionReference": "capture_card-lifecycle",
            "transactionAmountDetails": {"totalAmount": 12.34, "currency": "USD"}
        })
    );
    assert_eq!(
        request,
        capture_request(capture_data()).expect("same operation retry")
    );
    let mut string_metadata = capture_data();
    string_metadata.connector_feature_data = Some(json!("{\"paymentId\":\"payment-id\"}").into());
    assert_eq!(
        request,
        capture_request(string_metadata).expect("legacy string metadata")
    );
}

#[test]
fn capture_rejects_missing_invalid_metadata_and_multiple_capture() {
    for metadata in [
        None,
        Some(json!({})),
        Some(json!({"paymentId":""})),
        Some(json!("invalid-json")),
    ] {
        let mut data = capture_data();
        data.connector_feature_data = metadata.map(Into::into);
        assert!(capture_request(data).is_err());
    }
    let mut data = capture_data();
    data.multiple_capture_data = Some(MultipleCaptureRequestData {
        capture_sequence: 1,
        capture_reference: "first".to_string(),
    });
    assert!(matches!(
        capture_request(data)
            .expect_err("multiple capture unsupported")
            .current_context(),
        IntegrationError::CaptureMethodNotSupported { .. }
    ));
}

#[test]
fn full_void_uses_authorization_id_and_omits_amount() {
    let request = TesouroVoidRequest::try_from(TesouroRouterData {
        connector: Tesouro::<DefaultPCIHolder>::new().clone(),
        router_data: router_data::<Void, _>(void_data()),
    })
    .expect("void request");
    let request = serde_json::to_value(request).expect("serialize void");
    assert_eq!(
        request
            .pointer("/variables/reverseTransactionInput")
            .expect("required request field"),
        &json!({
            "acceptorId":"test-acceptor", "transactionId":"authorization-id", "transactionReference":"rev_card-lifecycle"
        })
    );
    let mut data = void_data();
    data.connector_transaction_id.clear();
    assert!(TesouroVoidRequest::try_from(TesouroRouterData {
        connector: Tesouro::<DefaultPCIHolder>::new().clone(),
        router_data: router_data::<Void, _>(data),
    })
    .is_err());
}

#[test]
fn capture_and_void_approval_retain_operation_and_cohort_ids() {
    let capture = capture_response(
        json!({"data":{"captureAuthorization":{"captureAuthorizationResponse":transaction("A0000")}}}),
    );
    assert_eq!(capture.resource_common_data.status, AttemptStatus::Charged);
    assert_transaction(capture.response.expect("capture approved"));
    let void = void_response(
        json!({"data":{"reverseTransaction":{"reverseTransactionResponse":transaction("A0000")}}}),
    );
    assert_eq!(void.resource_common_data.status, AttemptStatus::Voided);
    assert_transaction(void.response.expect("void approved"));
}

#[test]
fn lifecycle_declines_preserve_processor_and_network_codes() {
    let capture = capture_response(
        json!({"data":{"captureAuthorization":{"captureAuthorizationResponse":transaction("D1005")}}}),
    );
    assert_eq!(
        capture.resource_common_data.status,
        AttemptStatus::CaptureFailed
    );
    let void = void_response(
        json!({"data":{"reverseTransaction":{"reverseTransactionResponse":transaction("D1005")}}}),
    );
    assert_eq!(void.resource_common_data.status, AttemptStatus::VoidFailed);
    for result in [capture.response, void.response] {
        let error = result.expect_err("decline");
        assert_eq!(error.code, "D1005");
        assert_eq!(error.network_decline_code.as_deref(), Some("05"));
        assert_eq!(
            error.connector_transaction_id.as_deref(),
            Some("operation-id")
        );
    }
}

#[test]
fn uncertain_and_partial_outcomes_are_not_reported_as_full_success() {
    for code in ["A0001", "E1001", "E1002", "E1006", "E9999", "FUTURE_CODE"] {
        let capture = capture_response(
            json!({"data":{"captureAuthorization":{"captureAuthorizationResponse":transaction(code)}}}),
        );
        assert_eq!(
            capture.resource_common_data.status,
            AttemptStatus::CaptureInitiated
        );
        assert_eq!(capture.response.expect_err("uncertain capture").code, code);
        let void = void_response(
            json!({"data":{"reverseTransaction":{"reverseTransactionResponse":transaction(code)}}}),
        );
        assert_eq!(
            void.resource_common_data.status,
            AttemptStatus::VoidInitiated
        );
    }
    for code in ["A0001", "A0002"] {
        let void = void_response(
            json!({"data":{"reverseTransaction":{"reverseTransactionResponse":transaction(code)}}}),
        );
        assert_eq!(
            void.resource_common_data.status,
            AttemptStatus::VoidInitiated
        );
        assert!(void.response.is_err());
    }
}

#[test]
fn graphql_errors_and_mutation_errors_are_not_hidden_by_success_data() {
    let root_error = json!({"message":"invalid reference", "extensions":{"code":"GRAPHQL_VALIDATION_FAILED", "reason":"invalid input"}});
    let capture = capture_response(json!({"data":null,"errors":[root_error.clone()]}));
    assert_eq!(
        capture.resource_common_data.status,
        AttemptStatus::CaptureFailed
    );
    assert_eq!(
        capture.response.expect_err("root error").code,
        "GRAPHQL_VALIDATION_FAILED"
    );
    let void = void_response(
        json!({"data":{"reverseTransaction":{"reverseTransactionResponse":transaction("A0000")}},"errors":[root_error]}),
    );
    assert_eq!(
        void.resource_common_data.status,
        AttemptStatus::VoidInitiated
    );
    assert_eq!(
        void.response
            .expect_err("mixed root error")
            .reason
            .as_deref(),
        Some("invalid input")
    );
    let error = json!({"message":"amount exceeds authorization", "processorResponseCode":"E1009", "transactionId":"failed-operation"});
    let capture = capture_response(
        json!({"data":{"captureAuthorization":{"captureAuthorizationResponse":transaction("A0000"),"errors":[error.clone()]}}}),
    );
    assert_eq!(capture.response.expect_err("mutation error").code, "E1009");
    let void = void_response(
        json!({"data":{"reverseTransaction":{"reverseTransactionResponse":null,"errors":[error]}}}),
    );
    assert_eq!(
        void.response
            .expect_err("mutation error")
            .connector_transaction_id
            .as_deref(),
        Some("failed-operation")
    );
}

#[test]
fn empty_lifecycle_payload_is_an_unexpected_response() {
    let response: TesouroCaptureResponse = serde_json::from_value(
        json!({"data":{"captureAuthorization":{"captureAuthorizationResponse":null,"errors":[]}}}),
    )
    .expect("parse empty payload");
    let result = RouterDataV2::try_from(ResponseRouterData {
        response,
        router_data: router_data::<Capture, _>(capture_data()),
        http_code: 200,
    });
    assert!(result.is_err());
}

#[test]
fn sync_preserves_payment_id_for_capture_after_authorization_sync() {
    for (typename, expected) in [
        ("ApprovedAuthorization", AttemptStatus::Authorized),
        ("ApprovedCapture", AttemptStatus::Charged),
        ("ApprovedReversal", AttemptStatus::Voided),
    ] {
        let response: TesouroSyncResponse = serde_json::from_value(json!({"data":{
            "paymentTransaction":{"id":"operation-id", "paymentId":"payment-id", "__typename":typename}
        }})).expect("parse sync fixture");
        let result = RouterDataV2::try_from(ResponseRouterData {
            response,
            router_data: router_data::<PSync, _>(PaymentsSyncData {
                capture_method: Some(CaptureMethod::Manual),
                ..PaymentsSyncData::default()
            }),
            http_code: 200,
        })
        .expect("convert sync");
        assert_eq!(result.resource_common_data.status, expected);
        assert_transaction(result.response.expect("synced transaction"));
    }
}

#[test]
fn capture_reference_reserves_space_for_operation_prefix() {
    let mut data = router_data::<Capture, _>(capture_data());
    data.resource_common_data.connector_request_reference_id = "a".repeat(28);
    let request = TesouroCaptureRequest::try_from(TesouroRouterData {
        connector: Tesouro::<DefaultPCIHolder>::new().clone(),
        router_data: data.clone(),
    })
    .expect("maximum reference length");
    let request = serde_json::to_value(request).expect("serialize capture");
    assert_eq!(
        request
            .pointer("/variables/captureAuthorizationInput/transactionReference")
            .expect("required request field")
            .as_str()
            .expect("reference")
            .len(),
        36
    );
    data.resource_common_data
        .connector_request_reference_id
        .push('a');
    let result = TesouroCaptureRequest::try_from(TesouroRouterData {
        connector: Tesouro::<DefaultPCIHolder>::new().clone(),
        router_data: data,
    });
    assert!(matches!(
        result.expect_err("reference too long").current_context(),
        IntegrationError::MaxFieldLengthViolated { .. }
    ));
}

#[test]
fn lifecycle_timeout_errors_retain_pending_status_and_reconciliation_id() {
    let error = json!({"message":"network timed out", "processorResponseCode":"E1002", "transactionId":"uncertain-operation"});
    let capture = capture_response(
        json!({"data":{"captureAuthorization":{"captureAuthorizationResponse":null,"errors":[error.clone()]}}}),
    );
    assert_eq!(
        capture.resource_common_data.status,
        AttemptStatus::CaptureInitiated
    );
    assert_eq!(
        capture
            .response
            .expect_err("timeout")
            .connector_transaction_id
            .as_deref(),
        Some("uncertain-operation")
    );
    let void = void_response(
        json!({"data":{"reverseTransaction":{"reverseTransactionResponse":null,"errors":[error]}}}),
    );
    assert_eq!(
        void.resource_common_data.status,
        AttemptStatus::VoidInitiated
    );
}

#[test]
fn lifecycle_validation_errors_include_actionable_context() {
    let mut capture = capture_data();
    capture.connector_feature_data = None;
    let missing_metadata = capture_request(capture).expect_err("missing payment metadata");
    let context = missing_metadata.current_context().integration_context();
    assert!(context
        .additional_context
        .as_deref()
        .expect("capture detail")
        .contains("paymentId"));
    assert!(context
        .suggested_action
        .as_deref()
        .expect("capture remediation")
        .contains("connector_feature_data"));

    let unsupported = TesouroAuthorizeRequest::try_from(TesouroRouterData {
        connector: Tesouro::<DefaultPCIHolder>::new().clone(),
        router_data: router_data::<Authorize, _>(authorize_data(CaptureMethod::Scheduled)),
    })
    .expect_err("scheduled capture unsupported");
    let context = unsupported.current_context().integration_context();
    assert!(context
        .additional_context
        .as_deref()
        .expect("capture method detail")
        .contains("single manual capture"));
    assert!(context
        .suggested_action
        .as_deref()
        .expect("capture method remediation")
        .contains("Manual"));
}

fn connector_mandate() -> MandateReferenceId {
    MandateReferenceId::ConnectorMandateId(ConnectorMandateReferenceId::new(
        Some("saved-token".to_string()),
        None,
        None,
        Some(
            json!({"activityDate":"2026-01-15", "expirationMonth":"7", "expirationYear":"30"})
                .into(),
        ),
        Some("original-cit-payment".to_string()),
        None,
        None,
    ))
}

fn repeat_data() -> RepeatPaymentData<DefaultPCIHolder> {
    RepeatPaymentData {
        mandate_reference: connector_mandate(),
        money: money(),
        currency: Currency::USD,
        merchant_order_id: None,
        metadata: None,
        webhook_url: None,
        integrity_object: None,
        integrity_specifications: None,
        capture_method: None,
        browser_info: None,
        email: None,
        customer_document_details: None,
        payment_method_type: None,
        connector_feature_data: None,
        off_session: None,
        router_return_url: None,
        complete_authorize_url: None,
        split_payments: None,
        split_settlement: None,
        recurring_mandate_payment_data: None,
        shipping_cost: None,
        payment_channel: None,
        mit_category: None,
        enable_partial_authorization: None,
        billing_descriptor: None,
        payment_method_data: PaymentMethodData::MandatePayment,
        authentication_data: None,
        locale: None,
        connector_testing_data: None,
        merchant_account_id: None,
        merchant_configured_currency: None,
        additional_payment_data: None,
        partner_merchant_identifier_details: None,
        is_account_funding_transaction: None,
        recipient_details: None,
        sender_details: None,
        purpose_of_payment: None,
        additional_connector_details: None,
        customer: None,
        currency_conversion_data: None,
    }
}

fn setup_data() -> SetupMandateRequestData<DefaultPCIHolder> {
    SetupMandateRequestData {
        currency: Currency::USD,
        payment_method_data: authorize_data(CaptureMethod::Automatic).payment_method_data,
        confirm: true,
        billing_descriptor: None,
        customer_acceptance: None,
        mandate_id: None,
        setup_future_usage: None,
        off_session: None,
        is_stored_credential: None,
        setup_mandate_details: None,
        router_return_url: None,
        webhook_url: None,
        browser_info: None,
        email: None,
        customer_document_details: None,
        customer_name: None,
        return_url: None,
        payment_method_type: None,
        request_incremental_authorization: false,
        metadata: None,
        complete_authorize_url: None,
        capture_method: None,
        merchant_order_id: None,
        money: None,
        shipping_cost: None,
        customer_id: None,
        integrity_object: None,
        client_platform: None,
        payment_channel: None,
        enable_partial_authorization: None,
        enable_account_name_verification: None,
        locale: None,
        connector_testing_data: None,
        mit_category: None,
        split_payments: None,
        authentication_data: None,
        partner_merchant_identifier_details: None,
        is_account_funding_transaction: None,
        recipient_details: None,
        sender_details: None,
        purpose_of_payment: None,
        additional_connector_details: None,
        customer: None,
        order_category: None,
        enable_avs_check: None,
    }
}

fn refund_router<F, R>(request: R) -> RouterDataV2<F, RefundFlowData, R, RefundsResponseData> {
    RouterDataV2 {
        flow: PhantomData,
        connector_config: router_data::<Authorize, _>(authorize_data(CaptureMethod::Automatic))
            .connector_config,
        resource_common_data: RefundFlowData {
            merchant_id: Default::default(),
            status: RefundStatus::Pending,
            refund_id: None,
            connectors: Connectors::default().into(),
            connector_request_reference_id: "refund-operation".to_string(),
            raw_connector_response: None,
            typed_connector_response: None,
            connector_response_headers: None,
            raw_connector_request: None,
            typed_connector_request: None,
            access_token: None,
            connector_feature_data: None,
            test_mode: None,
            payment_method: None,
            merchant_request_id: None,
            raw_connector_status: None,
        },
        request,
        response: Err(Default::default()),
    }
}

fn refund_data() -> RefundsData {
    RefundsData {
        currency: Currency::USD,
        refund_money: money(),
        payment_money: money(),
        connector_feature_data: Some(json!({"paymentId":"payment-id"}).into()),
        ..RefundsData::default()
    }
}

fn refund_sync_data() -> RefundSyncData {
    RefundSyncData {
        connector_transaction_id: "original-auth".to_string(),
        connector_refund_id: "refund-id".to_string(),
        reason: None,
        refund_connector_metadata: None,
        refund_status: RefundStatus::Pending,
        all_keys_required: None,
        integrity_object: None,
        browser_info: None,
        split_refunds: None,
        connector_feature_data: None,
        refund_money: None,
        connector_order_id: None,
    }
}

fn increment_data() -> PaymentsIncrementalAuthorizationData {
    PaymentsIncrementalAuthorizationData {
        payment_method_data: None,
        money: serde_json::from_value(json!({"amount":1500,"currency":"USD"}))
            .expect("total money"),
        additional_money: Some(
            serde_json::from_value(json!({"amount":266,"currency":"USD"})).expect("delta money"),
        ),
        network_transaction_id: None,
        currency: Currency::USD,
        reason: None,
        connector_transaction_id: ResponseId::ConnectorTransactionId("original-auth".to_string()),
        connector_feature_data: Some(json!({"paymentId":"payment-id"}).into()),
    }
}

fn authorize_request(data: PaymentsAuthorizeData<DefaultPCIHolder>) -> Value {
    serde_json::to_value(
        TesouroAuthorizeRequest::try_from(TesouroRouterData {
            connector: Tesouro::<DefaultPCIHolder>::new().clone(),
            router_data: router_data::<Authorize, _>(data),
        })
        .expect("authorize request"),
    )
    .expect("serialize authorization")
}

fn recurring_request(
    data: RepeatPaymentData<DefaultPCIHolder>,
) -> Result<Value, error_stack::Report<IntegrationError>> {
    TesouroRepeatPaymentRequest::try_from(TesouroRouterData {
        connector: Tesouro::<DefaultPCIHolder>::new().clone(),
        router_data: router_data::<RepeatPayment, _>(data),
    })
    .map(|request| serde_json::to_value(request).expect("serialize recurring"))
}

#[test]
fn first_storage_and_repeat_cit_have_distinct_entry_modes() {
    for mode in [CaptureMethod::Manual, CaptureMethod::Automatic] {
        let mut first = authorize_data(mode);
        first.setup_future_usage = Some(FutureUsage::OffSession);
        first.customer_acceptance = Some(CustomerAcceptance::default());
        let first = authorize_request(first);
        let card = first.pointer("/variables/authorizeCustomerInitiatedTransactionInput/paymentMethodDetails/cardWithPanDetails").expect("card");
        assert_eq!(card.get("paymentEntryMode"), Some(&json!("KEYED")));
        assert_eq!(card.get("storageIntent"), Some(&json!("STORE_ON_FILE")));
        let mut saved = authorize_data(mode);
        saved.is_stored_credential = Some(true);
        if let PaymentMethodData::Card(card) = &mut saved.payment_method_data {
            card.card_cvc = String::new().into();
        }
        let saved = authorize_request(saved);
        let card = saved.pointer("/variables/authorizeCustomerInitiatedTransactionInput/paymentMethodDetails/cardWithPanDetails").expect("card");
        assert_eq!(card.get("paymentEntryMode"), Some(&json!("ON_FILE")));
        assert!(card.get("storageIntent").is_none());
        assert_eq!(
            card.pointer("/securityCode/omissionReason"),
            Some(&json!("VERIFICATION_NOT_REQUESTED"))
        );
    }
}

#[test]
fn payment_amounts_use_the_currency_from_their_money() {
    let expected = json!({"totalAmount":12.34,"currency":"USD"});
    let mut authorize = authorize_data(CaptureMethod::Manual);
    authorize.currency = Currency::EUR;
    assert_eq!(
        authorize_request(authorize).pointer(
            "/variables/authorizeCustomerInitiatedTransactionInput/transactionAmountDetails"
        ),
        Some(&expected),
    );
    for off_session in [false, true] {
        let mut repeat = repeat_data();
        repeat.currency = Currency::EUR;
        repeat.off_session = Some(off_session);
        let request = recurring_request(repeat).expect("recurring request");
        let input = if off_session {
            "authorizeRecurringInput"
        } else {
            "authorizeCustomerInitiatedTransactionInput"
        };
        assert_eq!(
            request.pointer(&format!("/variables/{input}/transactionAmountDetails")),
            Some(&expected)
        );
    }
    let mut capture = capture_data();
    capture.currency = Currency::EUR;
    assert_eq!(
        capture_request(capture)
            .expect("capture request")
            .pointer("/variables/captureAuthorizationInput/transactionAmountDetails"),
        Some(&expected),
    );
    let mut refund = refund_data();
    refund.currency = Currency::EUR;
    let request = TesouroRefundRequest::try_from(TesouroRouterData {
        connector: Tesouro::<DefaultPCIHolder>::new().clone(),
        router_data: refund_router::<Refund, _>(refund),
    })
    .expect("refund request");
    assert_eq!(
        serde_json::to_value(request)
            .expect("serialize refund")
            .pointer("/variables/refundPreviousPaymentInput/transactionAmountDetails"),
        Some(&expected),
    );
}

#[test]
fn recurring_metadata_fills_missing_fields_without_overwriting_stored_values() {
    for (stored_date, feature_date, request_date, expected_date) in [
        (None, Some("2026-01-15"), Some("2026-02-10"), "2026-01-15"),
        (None, None, Some("2026-02-10"), "2026-02-10"),
        (
            Some("2026-01-01"),
            Some("2026-01-15"),
            Some("2026-02-10"),
            "2026-01-01",
        ),
    ] {
        let mut data = repeat_data();
        data.mandate_reference = MandateReferenceId::ConnectorMandateId(ConnectorMandateReferenceId::new(
            Some("token".to_string()), None, None,
            Some(json!({"activityDate":stored_date,"expirationMonth":"07","expirationYear":"2030"}).into()),
            Some("cit".to_string()), None, None,
        ));
        data.connector_feature_data = Some(
            json!({"paymentId":"cit","activityDate":feature_date,"expirationYear":"2040"}).into(),
        );
        data.metadata = Some(json!({"originalPurchaseDate":request_date}).into());
        let request = recurring_request(data).expect("fallback original date");
        let input = request
            .pointer("/variables/authorizeRecurringInput")
            .expect("MIT input");
        assert_eq!(
            input.get("originalPurchaseDate"),
            Some(&json!(expected_date))
        );
        assert_eq!(
            input.pointer("/paymentMethodDetails/acquirerTokenDetails/expirationYear"),
            Some(&json!("2030"))
        );
    }
}

#[test]
fn network_mit_stops_reading_metadata_when_the_original_date_is_known() {
    for stored_date in [false, true] {
        let mut data = repeat_data();
        data.mandate_reference = MandateReferenceId::NetworkMandateId(NetworkMandateIdRef {
            network_transaction_id: "external-nti".to_string(),
            transaction_link_id: None,
        });
        data.payment_method_data = authorize_data(CaptureMethod::Manual).payment_method_data;
        let date = json!({"activityDate":"2026-01-15"});
        if stored_date {
            data.recurring_mandate_payment_data = Some(RecurringMandatePaymentData {
                payment_method_type: None,
                original_payment_authorized_money: None,
                mandate_metadata: Some(date.into()),
            });
            data.connector_feature_data = Some(json!({"activityDate":42}).into());
        } else {
            data.connector_feature_data = Some(date.into());
        }
        data.metadata =
            Some(json!({"originalPurchaseDate":42,"walletType":{},"expirationMonth":[]}).into());
        let request = recurring_request(data).expect("known date bypasses merchant metadata");
        assert_eq!(
            request.pointer("/variables/authorizeRecurringInput/originalPurchaseDate"),
            Some(&json!("2026-01-15"))
        );
    }
}

#[test]
fn merchant_date_fallback_ignores_credential_fields() {
    let mut data = repeat_data();
    data.mandate_reference = MandateReferenceId::NetworkMandateId(NetworkMandateIdRef {
        network_transaction_id: "external-nti".to_string(),
        transaction_link_id: None,
    });
    data.payment_method_data = authorize_data(CaptureMethod::Manual).payment_method_data;
    data.connector_feature_data = Some(json!({"paymentId":"cit","expirationMonth":[]}).into());
    data.metadata = Some(json!({"originalPurchaseDate":"2026-01-15","walletType":{},"expirationMonth":[],"expirationYear":42}).into());
    let request = recurring_request(data).expect("only the date is parsed from merchant metadata");
    assert_eq!(
        request.pointer("/variables/authorizeRecurringInput/originalPurchaseDate"),
        Some(&json!("2026-01-15"))
    );
    assert_eq!(request.pointer("/variables/authorizeRecurringInput/paymentMethodDetails/cardWithPanDetails/expirationYear"), Some(&json!("2030")));

    for stored_expiry in [false, true] {
        let mut data = repeat_data();
        data.mandate_reference =
            MandateReferenceId::ConnectorMandateId(ConnectorMandateReferenceId::new(
                Some("token".to_string()),
                None,
                None,
                Some(
                    if stored_expiry {
                        json!({"expirationMonth":"07","expirationYear":"2030"})
                    } else {
                        json!({})
                    }
                    .into(),
                ),
                Some("cit".to_string()),
                None,
                None,
            ));
        data.metadata = Some(json!({"originalPurchaseDate":"2026-01-15","expirationMonth":"12","expirationYear":"2040","walletType":"APPLE_PAY"}).into());
        let result = recurring_request(data);
        if stored_expiry {
            let request = result.expect("stored expiry and fallback date");
            let token = request
                .pointer(
                    "/variables/authorizeRecurringInput/paymentMethodDetails/acquirerTokenDetails",
                )
                .expect("token details");
            assert_eq!(token.get("expirationMonth"), Some(&json!("07")));
            assert_eq!(token.get("expirationYear"), Some(&json!("2030")));
            assert!(token.get("walletType").is_none_or(Value::is_null));
        } else {
            let error = result.expect_err("merchant metadata cannot supply token expiry");
            assert!(matches!(
                error.current_context(),
                IntegrationError::MissingRequiredField {
                    field_name: "expiration_month",
                    ..
                }
            ));
        }
    }
}

#[test]
fn partial_authorization_opt_in_is_rejected() {
    for enabled in [None, Some(false), Some(true)] {
        let mut authorize = authorize_data(CaptureMethod::Manual);
        authorize.enable_partial_authorization = enabled;
        let authorize = TesouroAuthorizeRequest::try_from(TesouroRouterData {
            connector: Tesouro::<DefaultPCIHolder>::new().clone(),
            router_data: router_data::<Authorize, _>(authorize),
        });
        let mut repeat = repeat_data();
        repeat.enable_partial_authorization = enabled;
        let repeat = recurring_request(repeat);
        let mut setup = setup_data();
        setup.enable_partial_authorization = enabled;
        let setup = TesouroSetupMandateRequest::try_from(TesouroRouterData {
            connector: Tesouro::<DefaultPCIHolder>::new().clone(),
            router_data: router_data::<SetupMandate, _>(setup),
        });
        if enabled == Some(true) {
            for error in [
                authorize.expect_err("partial authorization"),
                repeat.expect_err("partial recurring authorization"),
                setup.expect_err("partial verification"),
            ] {
                assert!(matches!(
                    error.current_context(),
                    IntegrationError::NotSupported { .. }
                ));
                assert!(error
                    .current_context()
                    .integration_context()
                    .suggested_action
                    .is_some());
            }
        } else {
            assert!(authorize.is_ok());
            assert!(repeat.is_ok());
            assert!(setup.is_ok());
        }
    }
}

#[test]
fn documented_validation_errors_fail_but_unknown_errors_remain_pending() {
    for code in [
        "E1003", "E1004", "E1005", "E1007", "E1008", "E1009", "E1010", "E1011", "E9999",
    ] {
        for in_band in [false, true] {
            let payload = if in_band {
                json!({"errors":[{"message":"request rejected","processorResponseCode":code,"transactionId":"operation-id"}]})
            } else {
                json!({"captureAuthorizationResponse":transaction(code)})
            };
            let result = capture_response(json!({"data":{"captureAuthorization":payload}}));
            assert_eq!(
                result.resource_common_data.status,
                if code == "E9999" {
                    AttemptStatus::CaptureInitiated
                } else {
                    AttemptStatus::CaptureFailed
                }
            );
            assert_eq!(result.response.expect_err("processor error").code, code);
        }
    }
}

fn assert_approval_response(response: Result<PaymentsResponseData, ErrorResponse>, code: &str) {
    if code == "A0001" {
        let error = response.expect_err("partial approval requires reconciliation");
        assert_eq!(error.code, "A0001");
        assert_eq!(
            error.connector_transaction_id.as_deref(),
            Some("operation-id")
        );
    } else {
        assert_transaction(response.expect("approved purchase"));
    }
}

#[test]
fn partial_approvals_require_reconciliation_and_purchase_approvals_succeed() {
    for (capture_method, approved_status) in [
        (CaptureMethod::Manual, AttemptStatus::Authorized),
        (CaptureMethod::Automatic, AttemptStatus::Charged),
    ] {
        for (code, expected) in [
            ("A0001", AttemptStatus::Pending),
            ("A0002", approved_status),
        ] {
            let result = RouterDataV2::try_from(ResponseRouterData {
                response: serde_json::from_value::<TesouroAuthorizeResponse>(json!({"data":{"authorizeCustomerInitiatedTransaction":{"authorizationResponse":transaction(code)}}})).expect("authorization response"),
                router_data: router_data::<Authorize, _>(authorize_data(capture_method)),
                http_code:200,
            }).expect("map authorization approval");
            assert_eq!(result.resource_common_data.status, expected);
            assert_approval_response(result.response, code);
            let mut repeat = repeat_data();
            repeat.capture_method = Some(capture_method);
            let result = RouterDataV2::try_from(ResponseRouterData {
                response: serde_json::from_value::<TesouroRepeatPaymentResponse>(json!({"data":{"authorizeRecurring":{"authorizationResponse":transaction(code)}}})).expect("recurring response"),
                router_data: router_data::<RepeatPayment, _>(repeat), http_code:200,
            }).expect("map recurring approval");
            assert_eq!(result.resource_common_data.status, expected);
            assert_approval_response(result.response, code);
            for transaction_type in [Some("AUTHORIZATION"), None] {
                let result = RouterDataV2::try_from(ResponseRouterData {
                    response: serde_json::from_value::<TesouroSyncResponse>(json!({"data":{"paymentTransaction":{"id":"operation-id","paymentId":"payment-id","transactionType":transaction_type,"__typename":"ApprovedAuthorization","processorResponseCode":code}}})).expect("sync approval"),
                    router_data: router_data::<PSync, _>(PaymentsSyncData {capture_method:Some(capture_method), ..PaymentsSyncData::default()}), http_code:200,
                }).expect("map sync approval");
                assert_eq!(
                    result.resource_common_data.status,
                    if code == "A0001" {
                        AttemptStatus::Authorizing
                    } else {
                        expected
                    }
                );
                assert_approval_response(result.response, code);
            }
        }
    }
}

#[test]
fn partial_capture_and_sale_sync_never_report_success() {
    for (kind, typename, expected) in [
        (
            "CAPTURE",
            "ApprovedCapture",
            AttemptStatus::CaptureInitiated,
        ),
        ("SALE", "AcceptedSale", AttemptStatus::Pending),
    ] {
        for transaction_type in [Some(kind), None] {
            let mut data = router_data::<PSync, _>(PaymentsSyncData::default());
            data.resource_common_data.status = AttemptStatus::Charged;
            let result = RouterDataV2::try_from(ResponseRouterData {
                response: serde_json::from_value::<TesouroSyncResponse>(json!({"data":{"paymentTransaction":{"id":"operation-id","paymentId":"payment-id","transactionType":transaction_type,"__typename":typename,"processorResponseCode":"A0001"}}})).expect("partial sync response"),
                router_data:data, http_code:200,
            }).expect("partial sync conversion");
            assert_eq!(result.resource_common_data.status, expected);
            assert_approval_response(result.response, "A0001");
        }
    }
}

#[test]
fn saved_connector_token_remains_customer_initiated() {
    for mode in [CaptureMethod::Manual, CaptureMethod::Automatic] {
        let mut data = authorize_data(mode);
        data.payment_method_data = PaymentMethodData::MandatePayment;
        data.off_session = Some(false);
        data.mandate_id = Some(MandateIds {
            mandate_id: None,
            mandate_reference_id: Some(connector_mandate()),
        });
        let request = authorize_request(data);
        let token = request.pointer("/variables/authorizeCustomerInitiatedTransactionInput/paymentMethodDetails/acquirerTokenDetails").expect("CIT acquirer token");
        assert_eq!(token.get("token"), Some(&json!("saved-token")));
        assert_eq!(token.get("expirationMonth"), Some(&json!("07")));
        assert_eq!(token.get("expirationYear"), Some(&json!("2030")));
        assert!(request
            .pointer("/variables/authorizeRecurringInput")
            .is_none());
    }
}

#[test]
fn zero_setup_verifies_without_amount_in_both_capture_modes() {
    for mode in [CaptureMethod::Manual, CaptureMethod::Automatic] {
        let mut data = setup_data();
        data.capture_method = Some(mode);
        let request = TesouroSetupMandateRequest::try_from(TesouroRouterData {
            connector: Tesouro::<DefaultPCIHolder>::new().clone(),
            router_data: router_data::<SetupMandate, _>(data),
        })
        .expect("verification request");
        let request = serde_json::to_value(request).expect("serialize verification");
        let input = request
            .pointer("/variables/verifyAccountInput")
            .expect("verification input");
        assert!(input.get("transactionAmountDetails").is_none());
        assert!(input.get("automaticCapture").is_none());
    }
}

#[test]
fn verification_validates_processor_result_and_allows_absent_token() {
    for (code, expected) in [
        ("A0000", AttemptStatus::Charged),
        ("A0004", AttemptStatus::Charged),
        ("D1005", AttemptStatus::Failure),
        ("E1002", AttemptStatus::Pending),
        ("A0001", AttemptStatus::Pending),
    ] {
        let response: TesouroSetupMandateResponse = serde_json::from_value(
            json!({"data":{"verifyAccount":{"verifyAccountResponse":transaction(code)}}}),
        )
        .expect("verification response");
        let result = RouterDataV2::try_from(ResponseRouterData {
            response,
            router_data: router_data::<SetupMandate, _>(setup_data()),
            http_code: 200,
        })
        .expect("map verification");
        assert_eq!(result.resource_common_data.status, expected);
        if expected == AttemptStatus::Charged {
            assert!(matches!(
                result.response,
                Ok(PaymentsResponseData::TransactionResponse {
                    mandate_reference: None,
                    ..
                })
            ));
        } else {
            assert!(result.response.is_err());
        }
    }
}

#[test]
fn authorization_preserves_network_id_mandate_and_error_precedence() {
    let mut response = transaction("A0000");
    let object = response.as_object_mut().expect("transaction object");
    object.insert("tokenDetails".to_string(), json!({"token":"new-token"}));
    object.insert("activityDate".to_string(), json!("2026-01-15"));
    object.insert("networkTransactionId".to_string(), json!("network-id"));
    for mixed in [false, true] {
        let result = RouterDataV2::try_from(ResponseRouterData {
            response: serde_json::from_value::<TesouroAuthorizeResponse>(json!({"data":{"authorizeCustomerInitiatedTransaction":{"authorizationResponse":response}}, "errors":if mixed {json!([{"message":"root failure"}])} else {json!([])}})).expect("authorize payload"),
            router_data: router_data::<Authorize, _>(authorize_data(CaptureMethod::Manual)), http_code:200,
        }).expect("map authorization");
        if mixed {
            assert_eq!(result.resource_common_data.status, AttemptStatus::Pending);
            assert!(result.response.is_err());
        } else {
            match result.response.expect("approved") {
                PaymentsResponseData::TransactionResponse {
                    mandate_reference: Some(mandate),
                    network_txn_id,
                    connector_metadata,
                    incremental_authorization_allowed,
                    ..
                } => {
                    assert_eq!(network_txn_id.as_deref(), Some("network-id"));
                    assert_eq!(
                        connector_metadata,
                        Some(json!({"paymentId":"payment-id", "activityDate":"2026-01-15"}))
                    );
                    assert_eq!(incremental_authorization_allowed, Some(true));
                    assert_eq!(
                        mandate
                            .connector_mandate_request_reference_id
                            .as_ref()
                            .map(|id| hyperswitch_masking::PeekInterface::peek(id).as_str()),
                        Some("payment-id")
                    );
                    let metadata = mandate.mandate_metadata.expect("metadata").expose();
                    assert_eq!(metadata.get("activityDate"), Some(&json!("2026-01-15")));
                    assert_eq!(metadata.get("expirationYear"), Some(&json!("2030")));
                }
                _ => panic!("approved mandate"),
            }
        }
    }
}

#[test]
fn connector_recurring_uses_original_reference_date_and_expiry() {
    for (mode, capture) in [
        (CaptureMethod::Automatic, "ON_APPROVAL"),
        (CaptureMethod::Manual, "NEVER"),
    ] {
        let mut data = repeat_data();
        data.capture_method = Some(mode);
        let request = recurring_request(data).expect("recurring request");
        let input = request
            .pointer("/variables/authorizeRecurringInput")
            .expect("input");
        assert_eq!(
            input.pointer("/citReference/citPaymentId"),
            Some(&json!("original-cit-payment"))
        );
        assert_eq!(
            input.get("originalPurchaseDate"),
            Some(&json!("2026-01-15"))
        );
        assert_eq!(input.get("automaticCapture"), Some(&json!(capture)));
        assert_eq!(
            input.pointer("/paymentMethodDetails/acquirerTokenDetails/expirationMonth"),
            Some(&json!("07"))
        );
    }
}

#[test]
fn recurring_rejects_missing_original_metadata() {
    for metadata in [
        json!({"expirationMonth":"07","expirationYear":"2030"}),
        json!({"activityDate":"invalid-date","expirationMonth":"07","expirationYear":"2030"}),
        json!({"activityDate":"2026-01-15"}),
    ] {
        let mut data = repeat_data();
        data.mandate_reference =
            MandateReferenceId::ConnectorMandateId(ConnectorMandateReferenceId::new(
                Some("token".to_string()),
                None,
                None,
                Some(metadata.into()),
                Some("cit".to_string()),
                None,
                None,
            ));
        assert!(recurring_request(data).is_err());
    }
    let mut data = repeat_data();
    data.mandate_reference =
        MandateReferenceId::ConnectorMandateId(ConnectorMandateReferenceId::new(
            Some("token".to_string()),
            None,
            None,
            Some(
                json!({"activityDate":"2026-01-15","expirationMonth":"07","expirationYear":"2030"})
                    .into(),
            ),
            None,
            None,
            None,
        ));
    assert!(recurring_request(data).is_err());
}

#[test]
fn network_recurring_uses_correct_reference_and_omits_consumed_cryptogram() {
    for network_token in [false, true] {
        let mut data = repeat_data();
        data.metadata = Some(json!({"originalPurchaseDate":"2026-02-10"}).into());
        if network_token {
            data.mandate_reference =
                MandateReferenceId::NetworkTokenWithNTI(NetworkTokenWithNTIRef {
                    network_transaction_id: "external-nti".to_string(),
                    transaction_link_id: None,
                    token_exp_month: None,
                    token_exp_year: None,
                });
            data.payment_method_data = PaymentMethodData::NetworkToken(NetworkTokenData {
                token_number: "4111111111111111".parse().expect("network token"),
                token_exp_month: "7".to_string().into(),
                token_exp_year: "30".to_string().into(),
                token_cryptogram: Some("consumed".to_string().into()),
                ..NetworkTokenData::default()
            });
        } else {
            data.mandate_reference = MandateReferenceId::NetworkMandateId(NetworkMandateIdRef {
                network_transaction_id: "external-nti".to_string(),
                transaction_link_id: None,
            });
            data.payment_method_data = authorize_data(CaptureMethod::Automatic).payment_method_data;
        }
        let request = recurring_request(data.clone()).expect("network recurring");
        let input = request
            .pointer("/variables/authorizeRecurringInput")
            .expect("input");
        assert_eq!(
            input.pointer("/citReference/mitPassThrough/citNetworkTransactionId"),
            Some(&json!("external-nti"))
        );
        assert!(input.pointer("/citReference/citPaymentId").is_none());
        if network_token {
            let token = input
                .pointer("/paymentMethodDetails/networkTokenPassThroughDetails")
                .expect("token");
            assert!(token.get("cryptogram").is_none());
            assert_eq!(token.get("expirationYear"), Some(&json!("2030")));
        } else {
            assert_eq!(
                input.pointer("/paymentMethodDetails/cardWithPanDetails/paymentEntryMode"),
                Some(&json!("ON_FILE"))
            );
            assert!(input
                .pointer("/paymentMethodDetails/cardWithPanDetails/securityCode/value")
                .is_none());
        }
        data.payment_method_data = PaymentMethodData::MandatePayment;
        assert!(recurring_request(data).is_err());
    }
}

#[test]
fn repeated_mit_does_not_replace_original_cit_reference() {
    let mut transaction = transaction("A0000");
    let object = transaction.as_object_mut().expect("transaction");
    object.insert("tokenDetails".to_string(), json!({"token":"renewed-token"}));
    object.insert("activityDate".to_string(), json!("2026-12-08"));
    let result = RouterDataV2::try_from(ResponseRouterData {
        response: serde_json::from_value::<TesouroRepeatPaymentResponse>(
            json!({"data":{"authorizeRecurring":{"authorizationResponse":transaction}}}),
        )
        .expect("recurring response"),
        router_data: router_data::<RepeatPayment, _>(repeat_data()),
        http_code: 200,
    })
    .expect("map recurring response");
    match result.response.expect("approved") {
        PaymentsResponseData::TransactionResponse {
            mandate_reference: Some(reference),
            ..
        } => {
            assert_eq!(
                reference
                    .connector_mandate_request_reference_id
                    .as_ref()
                    .map(|id| hyperswitch_masking::PeekInterface::peek(id).as_str()),
                Some("original-cit-payment")
            );
            assert_eq!(
                reference
                    .mandate_metadata
                    .expect("metadata")
                    .expose()
                    .get("activityDate"),
                Some(&json!("2026-01-15"))
            );
        }
        _ => panic!("mandate response"),
    }
}

#[test]
fn increment_sends_delta_and_preserves_original_payment_status() {
    let request = TesouroIncrementRequest::try_from(TesouroRouterData {
        connector: Tesouro::<DefaultPCIHolder>::new().clone(),
        router_data: router_data::<IncrementalAuthorization, _>(increment_data()),
    })
    .expect("increment request");
    let request = serde_json::to_value(request).expect("serialize increment");
    assert_eq!(
        request
            .pointer("/variables/incrementAuthorizationInput/transactionAmountDetails/totalAmount"),
        Some(&json!(2.66))
    );
    assert_eq!(
        request.pointer("/variables/incrementAuthorizationInput/paymentId"),
        Some(&json!("payment-id"))
    );
    for code in ["A0000", "D1005", "E1002"] {
        let mut data = router_data::<IncrementalAuthorization, _>(increment_data());
        data.resource_common_data.status = AttemptStatus::Authorized;
        let result=RouterDataV2::try_from(ResponseRouterData {
            response:serde_json::from_value::<TesouroIncrementResponse>(json!({"data":{"incrementAuthorization":{"incrementAuthorizationResponse":transaction(code)}}})).expect("increment response"),
            router_data:data,http_code:200,
        }).expect("map increment");
        assert_eq!(
            result.resource_common_data.status,
            AttemptStatus::Authorized
        );
        if code == "A0000" {
            assert!(matches!(
                result.response,
                Ok(PaymentsResponseData::IncrementalAuthorizationResponse {
                    status: AuthorizationStatus::Success,
                    ..
                })
            ));
        } else if code == "E1002" {
            assert!(matches!(
                result.response,
                Ok(PaymentsResponseData::IncrementalAuthorizationResponse {
                    status: AuthorizationStatus::Unresolved,
                    connector_authorization_id: Some(_),
                    ..
                })
            ));
            assert_eq!(
                result
                    .resource_common_data
                    .raw_connector_status
                    .expect("raw timeout code")
                    .code
                    .as_deref(),
                Some("E1002")
            );
        } else {
            assert!(result
                .response
                .expect_err("increment rejected")
                .attempt_status
                .is_none());
        }
    }
    let mut data = increment_data();
    data.additional_money = None;
    assert!(TesouroIncrementRequest::try_from(TesouroRouterData {
        connector: Tesouro::<DefaultPCIHolder>::new().clone(),
        router_data: router_data::<IncrementalAuthorization, _>(data)
    })
    .is_err());
}

#[test]
fn single_partial_capture_sends_requested_amount() {
    let mut data = capture_data();
    data.capture_money = serde_json::from_value(json!({"amount":500,"currency":"USD"}))
        .expect("partial capture money");
    let request = capture_request(data).expect("partial capture");
    assert_eq!(
        request
            .pointer("/variables/captureAuthorizationInput/transactionAmountDetails/totalAmount"),
        Some(&json!(5.0))
    );
}

#[test]
fn refunds_use_payment_cohort_and_refund_scoped_status() {
    for amount in [1234, 500] {
        let mut data = refund_data();
        data.refund_money = serde_json::from_value(json!({"amount":amount,"currency":"USD"}))
            .expect("refund amount");
        let request = TesouroRefundRequest::try_from(TesouroRouterData {
            connector: Tesouro::<DefaultPCIHolder>::new().clone(),
            router_data: refund_router::<Refund, _>(data),
        })
        .expect("refund request");
        let request = serde_json::to_value(request).expect("serialize refund");
        assert_eq!(
            request.pointer("/variables/refundPreviousPaymentInput/paymentId"),
            Some(&json!("payment-id"))
        );
        assert_eq!(
            request.pointer("/variables/refundPreviousPaymentInput/transactionReference"),
            Some(&json!("refund_refund-operation"))
        );
        assert_eq!(
            request.pointer(
                "/variables/refundPreviousPaymentInput/transactionAmountDetails/totalAmount"
            ),
            Some(&json!(f64::from(amount) / 100.0))
        );
    }
    for (code, status) in [
        ("A0000", RefundStatus::Success),
        ("D1005", RefundStatus::Failure),
        ("E1002", RefundStatus::Pending),
    ] {
        let result=RouterDataV2::try_from(ResponseRouterData {
            response:serde_json::from_value::<TesouroRefundResponse>(json!({"data":{"refundPreviousPayment":{"refundPreviousPaymentResponse":transaction(code)}}})).expect("refund response"),
            router_data:refund_router::<Refund,_>(refund_data()),http_code:200,
        }).expect("map refund");
        assert_eq!(result.resource_common_data.status, status);
        if status != RefundStatus::Failure {
            assert_eq!(
                result.response.expect("refund success").connector_refund_id,
                "operation-id"
            );
        } else {
            assert!(
                matches!(result.response.expect_err("refund error").attempt_status,Some(FlowStatus::Refund(actual)) if actual==status)
            );
        }
    }
}

#[test]
fn refund_sync_uses_refund_id_and_rejects_unrelated_transactions() {
    let request = TesouroRefundSyncRequest::try_from(TesouroRouterData {
        connector: Tesouro::<DefaultPCIHolder>::new().clone(),
        router_data: refund_router::<RSync, _>(refund_sync_data()),
    })
    .expect("sync request");
    assert_eq!(
        serde_json::to_value(request)
            .expect("serialize sync")
            .pointer("/variables/paymentTransactionId"),
        Some(&json!("refund-id"))
    );
    for (id, kind, code, expected) in [
        ("refund-id", "REFUND", "A0000", Some(RefundStatus::Success)),
        ("refund-id", "REFUND", "D1005", Some(RefundStatus::Failure)),
        ("refund-id", "REFUND", "E1002", Some(RefundStatus::Pending)),
        ("other-id", "REFUND", "A0000", None),
        ("refund-id", "SALE", "A0000", None),
    ] {
        let result=RouterDataV2::try_from(ResponseRouterData {
            response:serde_json::from_value::<TesouroRefundSyncResponse>(json!({"data":{"paymentTransaction":{"id":id,"transactionType":kind,"processorResponseCode":code,"processorResponseMessage":"result"}}})).expect("refund lookup"),
            router_data:refund_router::<RSync,_>(refund_sync_data()),http_code:200,
        });
        if let Some(expected) = expected {
            assert_eq!(
                result
                    .expect("map refund lookup")
                    .resource_common_data
                    .status,
                expected
            );
        } else {
            assert!(result.is_err());
        }
    }
    let result = RouterDataV2::try_from(ResponseRouterData {
        response: serde_json::from_value::<TesouroRefundSyncResponse>(
            json!({"data":{"paymentTransaction":null}}),
        )
        .expect("null refund lookup"),
        router_data: refund_router::<RSync, _>(refund_sync_data()),
        http_code: 200,
    });
    assert!(result.is_err());
}

#[test]
fn payment_sync_uses_current_transaction_type_and_processor_code() {
    for (kind, code, expected) in [
        ("AUTHORIZATION", "A0000", AttemptStatus::Authorized),
        ("CAPTURE", "A0000", AttemptStatus::Charged),
        ("CAPTURE", "E1002", AttemptStatus::CaptureInitiated),
        ("CAPTURE", "E1009", AttemptStatus::CaptureFailed),
        ("REVERSAL", "A0000", AttemptStatus::Voided),
        ("FUTURE_TYPE", "A0000", AttemptStatus::Authorized),
    ] {
        let mut data = router_data::<PSync, _>(PaymentsSyncData {
            capture_method: Some(CaptureMethod::Manual),
            ..PaymentsSyncData::default()
        });
        data.resource_common_data.status = AttemptStatus::Authorized;
        let result=RouterDataV2::try_from(ResponseRouterData {
            response:serde_json::from_value::<TesouroSyncResponse>(json!({"data":{"paymentTransaction":{"id":"operation-id","paymentId":"payment-id","transactionType":kind,"processorResponseCode":code,"processorResponseMessage":"outcome"}}})).expect("current sync response"),
            router_data:data,http_code:200,
        }).expect("map current sync");
        assert_eq!(result.resource_common_data.status, expected);
    }
}

#[test]
fn unsafe_increment_amounts_and_direct_overcapture_are_rejected() {
    for (amount, currency) in [(0, "USD"), (-1, "USD"), (1600, "USD"), (100, "EUR")] {
        let mut data = increment_data();
        data.additional_money = Some(
            serde_json::from_value(json!({"amount":amount,"currency":currency}))
                .expect("invalid increment money"),
        );
        assert!(TesouroIncrementRequest::try_from(TesouroRouterData {
            connector: Tesouro::<DefaultPCIHolder>::new().clone(),
            router_data: router_data::<IncrementalAuthorization, _>(data)
        })
        .is_err());
    }
    let mut data = authorize_data(CaptureMethod::Manual);
    data.enable_overcapture = Some(true);
    assert!(TesouroAuthorizeRequest::try_from(TesouroRouterData {
        connector: Tesouro::<DefaultPCIHolder>::new().clone(),
        router_data: router_data::<Authorize, _>(data)
    })
    .is_err());
}

#[test]
fn on_session_charge_uses_cit_and_needs_no_original_purchase_date() {
    for mode in [CaptureMethod::Manual, CaptureMethod::Automatic] {
        let mut data = repeat_data();
        data.off_session = Some(false);
        data.capture_method = Some(mode);
        data.mandate_reference =
            MandateReferenceId::ConnectorMandateId(ConnectorMandateReferenceId::new(
                Some("saved-token".to_string()),
                None,
                None,
                Some(json!({"expirationMonth":"07","expirationYear":"2030"}).into()),
                None,
                None,
                None,
            ));
        let request = recurring_request(data.clone()).expect("on-session saved card");
        assert!(request.pointer("/variables/authorizeCustomerInitiatedTransactionInput/paymentMethodDetails/acquirerTokenDetails").is_some());
        assert!(request
            .pointer("/variables/authorizeRecurringInput")
            .is_none());
        let mut response = transaction("A0000");
        let object = response.as_object_mut().expect("CIT response");
        object.insert("tokenDetails".to_string(), json!({"token":"saved-token"}));
        object.insert("activityDate".to_string(), json!("2026-12-08"));
        let result=RouterDataV2::try_from(ResponseRouterData {
            response:serde_json::from_value::<TesouroRepeatPaymentResponse>(json!({"data":{"authorizeCustomerInitiatedTransaction":{"authorizationResponse":response}}})).expect("CIT through Charge response"),
            router_data:router_data::<RepeatPayment,_>(data),http_code:200,
        }).expect("map on-session charge");
        match result.response.expect("CIT approved") {
            PaymentsResponseData::TransactionResponse {
                mandate_reference: Some(reference),
                ..
            } => {
                assert_eq!(
                    reference
                        .connector_mandate_request_reference_id
                        .as_ref()
                        .map(|id| hyperswitch_masking::PeekInterface::peek(id).as_str()),
                    Some("payment-id")
                );
                assert_eq!(
                    reference
                        .mandate_metadata
                        .expect("new CIT metadata")
                        .expose()
                        .get("activityDate"),
                    Some(&json!("2026-12-08"))
                );
            }
            _ => panic!("CIT mandate"),
        }
    }
}

fn wallet_data(wallet: TesouroWalletType) -> PaymentMethodData<DefaultPCIHolder> {
    PaymentMethodData::Wallet(match wallet {
        TesouroWalletType::ApplePay => WalletData::ApplePay(serde_json::from_value(json!({
            "payment_data": {
                "application_primary_account_number": "4111111111111111",
                "application_expiration_month": "7",
                "application_expiration_year": "30",
                "payment_data": {"online_payment_cryptogram": "fresh-cryptogram", "eci_indicator": "05"}
            },
            "payment_method": {"display_name": "Visa", "network": "Visa", "type": "debit"},
            "transaction_identifier": "wallet-transaction"
        })).expect("Apple Pay fixture")),
        TesouroWalletType::GooglePay => WalletData::GooglePay(serde_json::from_value(json!({
            "type": "CARD", "description": "Visa",
            "info": {"card_network": "VISA", "card_details": "1111"},
            "tokenization_data": {
                "cardExpMonth": "7", "cardExpYear": "30",
                "applicationPrimaryAccountNumber": "4111111111111111",
                "cryptogram": "fresh-cryptogram", "eciIndicator": "05"
            }
        })).expect("Google Pay fixture")),
    })
}

fn wallet_mandate(wallet: TesouroWalletType) -> MandateReferenceId {
    MandateReferenceId::ConnectorMandateId(ConnectorMandateReferenceId::new(
        Some("saved-wallet-token".to_string()), None, None,
        Some(json!({"walletType": wallet, "activityDate": "2026-01-15", "expirationMonth": "07", "expirationYear": "2030"}).into()),
        Some("original-wallet-cit".to_string()), None, None,
    ))
}

fn wallet_transaction() -> Value {
    let mut value = transaction("A0000");
    let object = value.as_object_mut().expect("transaction");
    object.insert(
        "tokenDetails".to_string(),
        json!({"token": "saved-wallet-token"}),
    );
    object.insert("activityDate".to_string(), json!("2026-12-08"));
    object.insert("networkTransactionId".to_string(), json!("wallet-nti"));
    value
}

#[test]
fn wallet_guest_one_time_and_nonzero_setup_support_both_capture_modes() {
    for wallet in [TesouroWalletType::ApplePay, TesouroWalletType::GooglePay] {
        for mode in [CaptureMethod::Manual, CaptureMethod::Automatic] {
            for (has_customer, save) in [(false, false), (true, false), (true, true)] {
                let mut data = authorize_data(mode);
                data.payment_method_data = wallet_data(wallet);
                if has_customer {
                    data.customer_id =
                        Some(serde_json::from_value(json!("customer")).expect("customer ID"));
                }
                if save {
                    data.setup_future_usage = Some(FutureUsage::OffSession);
                    data.customer_acceptance = Some(CustomerAcceptance::default());
                }
                let request = authorize_request(data.clone());
                let input = request
                    .pointer("/variables/authorizeCustomerInitiatedTransactionInput")
                    .expect("CIT input");
                assert_eq!(
                    input.get("automaticCapture"),
                    Some(&json!(if mode == CaptureMethod::Manual {
                        "NEVER"
                    } else {
                        "ON_APPROVAL"
                    }))
                );
                assert_eq!(
                    input.get("authorizationIntent"),
                    Some(&json!(if mode == CaptureMethod::Manual {
                        "PRE_AUTHORIZATION"
                    } else {
                        "FINAL_AUTHORIZATION"
                    }))
                );
                let token = input
                    .pointer("/paymentMethodDetails/networkTokenPassThroughDetails")
                    .expect("wallet token");
                assert_eq!(token.get("walletType"), Some(&json!(wallet)));
                assert_eq!(token.get("cryptogram"), Some(&json!("fresh-cryptogram")));
                assert_eq!(token.get("expirationMonth"), Some(&json!("07")));
                assert_eq!(token.get("expirationYear"), Some(&json!("2030")));
                assert_eq!(token.get("ecommerceIndicator"), Some(&json!("05")));
                let mut router = router_data::<Authorize, _>(data);
                router.resource_common_data.payment_method = common_enums::PaymentMethod::Wallet;
                let result = RouterDataV2::try_from(ResponseRouterData {
                    response: serde_json::from_value::<TesouroAuthorizeResponse>(json!({"data":{"authorizeCustomerInitiatedTransaction":{"authorizationResponse":wallet_transaction()}}})).expect("wallet response"),
                    router_data: router, http_code: 200,
                }).expect("map wallet response");
                assert_eq!(
                    result.resource_common_data.status,
                    if mode == CaptureMethod::Manual {
                        AttemptStatus::Authorized
                    } else {
                        AttemptStatus::Charged
                    }
                );
                match result.response.expect("approved wallet") {
                    PaymentsResponseData::TransactionResponse {
                        mandate_reference: Some(reference),
                        network_txn_id,
                        incremental_authorization_allowed,
                        ..
                    } => {
                        let metadata = reference
                            .mandate_metadata
                            .expect("mandate metadata")
                            .expose();
                        assert_eq!(metadata.get("walletType"), Some(&json!(wallet)));
                        assert_eq!(metadata.get("activityDate"), Some(&json!("2026-12-08")));
                        assert_eq!(network_txn_id.as_deref(), Some("wallet-nti"));
                        assert_eq!(
                            incremental_authorization_allowed,
                            Some(mode == CaptureMethod::Manual)
                        );
                        assert!(metadata.get("cryptogram").is_none());
                        assert!(metadata.get("tokenValue").is_none());
                    }
                    _ => panic!("wallet transaction"),
                }
            }
        }
    }
}

#[test]
fn wallet_zero_setup_persists_a_mandate_usable_without_the_wallet_payload() {
    for wallet in [TesouroWalletType::ApplePay, TesouroWalletType::GooglePay] {
        for mode in [CaptureMethod::Manual, CaptureMethod::Automatic] {
            let mut data = setup_data();
            data.payment_method_data = wallet_data(wallet);
            data.capture_method = Some(mode);
            let request = TesouroSetupMandateRequest::try_from(TesouroRouterData {
                connector: Tesouro::<DefaultPCIHolder>::new().clone(),
                router_data: router_data::<SetupMandate, _>(data.clone()),
            })
            .expect("wallet verification request");
            let request = serde_json::to_value(request).expect("serialize verification");
            let input = request
                .pointer("/variables/verifyAccountInput")
                .expect("verification");
            assert!(input.get("transactionAmountDetails").is_none());
            assert!(input.get("automaticCapture").is_none());
            assert_eq!(
                input.pointer("/paymentMethodDetails/networkTokenPassThroughDetails/walletType"),
                Some(&json!(wallet))
            );
            let result = RouterDataV2::try_from(ResponseRouterData {
                response: serde_json::from_value::<TesouroSetupMandateResponse>(json!({"data":{"verifyAccount":{"verifyAccountResponse":wallet_transaction()}}})).expect("verify response"),
                router_data: router_data::<SetupMandate, _>(data), http_code: 200,
            }).expect("map verification");
            match result.response.expect("verified") {
                PaymentsResponseData::TransactionResponse {
                    mandate_reference: Some(reference),
                    ..
                } => {
                    let mut repeat = repeat_data();
                    repeat.capture_method = Some(mode);
                    repeat.mandate_reference =
                        MandateReferenceId::ConnectorMandateId(ConnectorMandateReferenceId::new(
                            reference.connector_mandate_id.map(ExposeInterface::expose),
                            None,
                            None,
                            reference.mandate_metadata,
                            reference
                                .connector_mandate_request_reference_id
                                .map(ExposeInterface::expose),
                            None,
                            None,
                        ));
                    let request = recurring_request(repeat).expect("charge verified wallet");
                    let input = request
                        .pointer("/variables/authorizeRecurringInput")
                        .expect("MIT");
                    assert_eq!(
                        input.pointer("/paymentMethodDetails/acquirerTokenDetails/walletType"),
                        Some(&json!(wallet))
                    );
                    assert_eq!(
                        input.pointer("/paymentMethodDetails/acquirerTokenDetails/expirationMonth"),
                        Some(&json!("07"))
                    );
                    assert_eq!(
                        input.pointer("/paymentMethodDetails/acquirerTokenDetails/expirationYear"),
                        Some(&json!("2030"))
                    );
                    assert_eq!(
                        input.get("originalPurchaseDate"),
                        Some(&json!("2026-12-08"))
                    );
                }
                _ => panic!("verified wallet mandate"),
            }
        }
    }
}

#[test]
fn saved_wallet_cit_and_mit_use_explicit_session_semantics_and_preserve_metadata() {
    for wallet in [TesouroWalletType::ApplePay, TesouroWalletType::GooglePay] {
        for off_session in [None, Some(true), Some(false)] {
            for mode in [CaptureMethod::Manual, CaptureMethod::Automatic] {
                let mut data = repeat_data();
                data.mandate_reference = wallet_mandate(wallet);
                data.off_session = off_session;
                data.capture_method = Some(mode);
                let request = recurring_request(data.clone()).expect("saved wallet charge");
                let cit = off_session == Some(false);
                let input = request
                    .pointer(if cit {
                        "/variables/authorizeCustomerInitiatedTransactionInput"
                    } else {
                        "/variables/authorizeRecurringInput"
                    })
                    .expect("charge input");
                let token = input
                    .pointer("/paymentMethodDetails/acquirerTokenDetails")
                    .expect("saved credential");
                assert_eq!(token.get("walletType"), Some(&json!(wallet)));
                assert_eq!(token.get("token"), Some(&json!("saved-wallet-token")));
                assert!(token.get("cryptogram").is_none());
                if cit {
                    assert!(input.get("originalPurchaseDate").is_none());
                    assert!(input.get("citReference").is_none());
                } else {
                    assert_eq!(
                        input.get("originalPurchaseDate"),
                        Some(&json!("2026-01-15"))
                    );
                    assert_eq!(
                        input.pointer("/citReference/citPaymentId"),
                        Some(&json!("original-wallet-cit"))
                    );
                }
                let operation = if cit {
                    "authorizeCustomerInitiatedTransaction"
                } else {
                    "authorizeRecurring"
                };
                let result = RouterDataV2::try_from(ResponseRouterData {
                    response: serde_json::from_value::<TesouroRepeatPaymentResponse>(
                        json!({"data":{operation:{"authorizationResponse":wallet_transaction()}}}),
                    )
                    .expect("charge response"),
                    router_data: router_data::<RepeatPayment, _>(data),
                    http_code: 200,
                })
                .expect("map charge");
                assert_eq!(
                    result.resource_common_data.status,
                    if mode == CaptureMethod::Manual {
                        AttemptStatus::Authorized
                    } else {
                        AttemptStatus::Charged
                    }
                );
                match result.response.expect("approved charge") {
                    PaymentsResponseData::TransactionResponse {
                        mandate_reference: Some(reference),
                        ..
                    } => {
                        assert_eq!(
                            reference
                                .connector_mandate_request_reference_id
                                .as_ref()
                                .map(|id| hyperswitch_masking::PeekInterface::peek(id).as_str()),
                            Some(if cit {
                                "payment-id"
                            } else {
                                "original-wallet-cit"
                            })
                        );
                        let metadata = reference.mandate_metadata.expect("metadata").expose();
                        assert_eq!(
                            metadata.get("activityDate"),
                            Some(&json!(if cit { "2026-12-08" } else { "2026-01-15" }))
                        );
                        assert_eq!(metadata.get("walletType"), Some(&json!(wallet)));
                        assert_eq!(metadata.get("expirationYear"), Some(&json!("2030")));
                    }
                    _ => panic!("charge mandate"),
                }
            }
        }
    }
}

#[test]
fn wallet_nti_recurring_accepts_both_reference_types_without_a_cryptogram() {
    for wallet in [TesouroWalletType::ApplePay, TesouroWalletType::GooglePay] {
        for network_token_reference in [false, true] {
            for mode in [CaptureMethod::Manual, CaptureMethod::Automatic] {
                let mut data = repeat_data();
                data.capture_method = Some(mode);
                data.metadata = Some(json!({"originalPurchaseDate": "2026-01-15"}).into());
                data.mandate_reference = if network_token_reference {
                    MandateReferenceId::NetworkTokenWithNTI(NetworkTokenWithNTIRef {
                        network_transaction_id: "wallet-nti".to_string(),
                        transaction_link_id: None,
                        token_exp_month: None,
                        token_exp_year: None,
                    })
                } else {
                    MandateReferenceId::NetworkMandateId(NetworkMandateIdRef {
                        network_transaction_id: "wallet-nti".to_string(),
                        transaction_link_id: None,
                    })
                };
                data.payment_method_data =
                    PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(
                        DecryptedWalletTokenDetailsForNetworkTransactionId {
                            decrypted_token: "4111111111111111".parse().expect("wallet token"),
                            token_exp_month: "7".to_string().into(),
                            token_exp_year: "30".to_string().into(),
                            eci: Some("05".to_string()),
                            token_source: Some(match wallet {
                                TesouroWalletType::ApplePay => TokenSource::ApplePay,
                                TesouroWalletType::GooglePay => TokenSource::GooglePay,
                            }),
                            ..Default::default()
                        },
                    );
                let request = recurring_request(data.clone()).expect("wallet NTI charge");
                let input = request
                    .pointer("/variables/authorizeRecurringInput")
                    .expect("MIT");
                assert_eq!(
                    input.pointer("/citReference/mitPassThrough/citNetworkTransactionId"),
                    Some(&json!("wallet-nti"))
                );
                assert_eq!(
                    input.get("automaticCapture"),
                    Some(&json!(if mode == CaptureMethod::Manual {
                        "NEVER"
                    } else {
                        "ON_APPROVAL"
                    }))
                );
                let token = input
                    .pointer("/paymentMethodDetails/networkTokenPassThroughDetails")
                    .expect("network token");
                assert_eq!(token.get("walletType"), Some(&json!(wallet)));
                assert_eq!(token.get("expirationMonth"), Some(&json!("07")));
                assert_eq!(token.get("expirationYear"), Some(&json!("2030")));
                assert_eq!(token.get("ecommerceIndicator"), Some(&json!("05")));
                assert!(token.get("cryptogram").is_none());
                if let PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(
                    token,
                ) = &mut data.payment_method_data
                {
                    token.token_source = None;
                }
                assert!(recurring_request(data).is_err());
            }
        }
    }
}

#[test]
fn wallet_cit_and_verification_reject_encrypted_invalid_or_incomplete_credentials() {
    for wallet in [TesouroWalletType::ApplePay, TesouroWalletType::GooglePay] {
        for invalid in ["encrypted", "cryptogram", "month", "year"] {
            let mut payment_method = wallet_data(wallet);
            match &mut payment_method {
                PaymentMethodData::Wallet(WalletData::ApplePay(wallet)) => {
                    if invalid == "encrypted" {
                        wallet.payment_data =
                            ApplePayPaymentData::Encrypted("encrypted-token".to_string());
                    } else if let ApplePayPaymentData::Decrypted(data) = &mut wallet.payment_data {
                        match invalid {
                            "cryptogram" => {
                                data.payment_data.online_payment_cryptogram = " ".to_string().into()
                            }
                            "month" => data.application_expiration_month = "13".to_string().into(),
                            "year" => data.application_expiration_year = "20xx".to_string().into(),
                            _ => panic!("unexpected wallet fixture"),
                        }
                    }
                }
                PaymentMethodData::Wallet(WalletData::GooglePay(wallet)) => {
                    if invalid == "encrypted" {
                        wallet.tokenization_data = GpayTokenizationData::Encrypted(
                            serde_json::from_value(
                                json!({"type": "PAYMENT_GATEWAY", "token": "encrypted-token"}),
                            )
                            .expect("encrypted fixture"),
                        );
                    } else if let GpayTokenizationData::Decrypted(data) =
                        &mut wallet.tokenization_data
                    {
                        match invalid {
                            "cryptogram" => data.cryptogram = None,
                            "month" => data.card_exp_month = "13".to_string().into(),
                            "year" => data.card_exp_year = "20xx".to_string().into(),
                            _ => panic!("unexpected wallet fixture"),
                        }
                    }
                }
                _ => panic!("unexpected wallet fixture"),
            }
            let mut authorize = authorize_data(CaptureMethod::Automatic);
            authorize.payment_method_data = payment_method.clone();
            let error = TesouroAuthorizeRequest::try_from(TesouroRouterData {
                connector: Tesouro::<DefaultPCIHolder>::new().clone(),
                router_data: router_data::<Authorize, _>(authorize),
            })
            .expect_err("invalid wallet authorization");
            if invalid == "encrypted" {
                assert!(matches!(
                    error.current_context(),
                    IntegrationError::NotSupported { .. }
                ));
            }
            assert!(error
                .current_context()
                .integration_context()
                .suggested_action
                .is_some());
            let mut setup = setup_data();
            setup.payment_method_data = payment_method;
            let error = TesouroSetupMandateRequest::try_from(TesouroRouterData {
                connector: Tesouro::<DefaultPCIHolder>::new().clone(),
                router_data: router_data::<SetupMandate, _>(setup),
            })
            .expect_err("invalid wallet verification");
            if invalid == "encrypted" {
                assert!(matches!(
                    error.current_context(),
                    IntegrationError::NotSupported { .. }
                ));
            }
        }
    }
}

#[test]
fn unsupported_wallet_capture_modes_are_rejected_before_submission() {
    for wallet in [TesouroWalletType::ApplePay, TesouroWalletType::GooglePay] {
        for mode in [CaptureMethod::Scheduled, CaptureMethod::ManualMultiple] {
            let mut data = authorize_data(mode);
            data.payment_method_data = wallet_data(wallet);
            assert!(TesouroAuthorizeRequest::try_from(TesouroRouterData {
                connector: Tesouro::<DefaultPCIHolder>::new().clone(),
                router_data: router_data::<Authorize, _>(data),
            })
            .is_err());
            let mut repeat = repeat_data();
            repeat.mandate_reference = wallet_mandate(wallet);
            repeat.capture_method = Some(mode);
            assert!(recurring_request(repeat).is_err());
        }
    }
}

#[test]
fn legacy_wallet_mandates_use_the_request_subtype_and_cit_needs_no_prior_transaction() {
    for (wallet, subtype) in [
        (
            TesouroWalletType::ApplePay,
            common_enums::PaymentMethodType::ApplePay,
        ),
        (
            TesouroWalletType::GooglePay,
            common_enums::PaymentMethodType::GooglePay,
        ),
    ] {
        let mut data = repeat_data();
        data.payment_method_type = Some(subtype);
        let request = recurring_request(data.clone()).expect("legacy wallet MIT");
        assert_eq!(request.pointer("/variables/authorizeRecurringInput/paymentMethodDetails/acquirerTokenDetails/walletType"), Some(&json!(wallet)));
        data.off_session = Some(false);
        data.mandate_reference =
            MandateReferenceId::ConnectorMandateId(ConnectorMandateReferenceId::new(
                Some("token".to_string()),
                None,
                None,
                Some(json!({"expirationMonth":"07", "expirationYear":"2030"}).into()),
                None,
                None,
                None,
            ));
        let request = recurring_request(data).expect("wallet CIT without original date/reference");
        let input = request
            .pointer("/variables/authorizeCustomerInitiatedTransactionInput")
            .expect("CIT");
        assert_eq!(
            input.pointer("/paymentMethodDetails/acquirerTokenDetails/walletType"),
            Some(&json!(wallet))
        );
        assert!(input.get("citReference").is_none());
    }
}

#[test]
fn wallet_follow_up_flows_use_payment_and_operation_ids_without_wallet_credentials() {
    for wallet in [TesouroWalletType::ApplePay, TesouroWalletType::GooglePay] {
        let mut initial = authorize_data(CaptureMethod::Manual);
        initial.payment_method_data = wallet_data(wallet);
        let result = RouterDataV2::try_from(ResponseRouterData {
            response: serde_json::from_value::<TesouroAuthorizeResponse>(json!({"data":{"authorizeCustomerInitiatedTransaction":{"authorizationResponse":wallet_transaction()}}})).expect("authorization response"),
            router_data: router_data::<Authorize, _>(initial), http_code: 200,
        }).expect("wallet authorization");
        let (metadata, transaction_id) = match result.response.expect("approved") {
            PaymentsResponseData::TransactionResponse {
                connector_metadata: Some(metadata),
                resource_id: ResponseId::ConnectorTransactionId(id),
                ..
            } => (metadata, id),
            _ => panic!("approved wallet identifiers"),
        };
        for amount in [500, 1234] {
            let amount_money: Money =
                serde_json::from_value(json!({"amount": amount, "currency": "USD"}))
                    .expect("amount");
            let mut capture = capture_data();
            capture.capture_money = amount_money.clone();
            capture.connector_feature_data = Some(metadata.clone().into());
            capture.connector_transaction_id =
                ResponseId::ConnectorTransactionId(transaction_id.clone());
            let mut router = router_data::<Capture, _>(capture);
            router.resource_common_data.payment_method = common_enums::PaymentMethod::Wallet;
            let request = TesouroCaptureRequest::try_from(TesouroRouterData {
                connector: Tesouro::<DefaultPCIHolder>::new().clone(),
                router_data: router,
            })
            .expect("capture wallet");
            let request = serde_json::to_value(request).expect("capture JSON");
            let input = request
                .pointer("/variables/captureAuthorizationInput")
                .expect("capture");
            assert_eq!(input.get("paymentId"), Some(&json!("payment-id")));
            assert_eq!(
                input.pointer("/transactionAmountDetails/totalAmount"),
                Some(&json!(if amount == 500 { 5.0 } else { 12.34 }))
            );
            let mut refund = refund_data();
            refund.refund_money = amount_money;
            refund.connector_feature_data = Some(metadata.clone().into());
            let request = TesouroRefundRequest::try_from(TesouroRouterData {
                connector: Tesouro::<DefaultPCIHolder>::new().clone(),
                router_data: refund_router::<Refund, _>(refund),
            })
            .expect("refund wallet");
            let request = serde_json::to_value(request).expect("refund JSON");
            assert_eq!(
                request.pointer("/variables/refundPreviousPaymentInput/paymentId"),
                Some(&json!("payment-id"))
            );
        }
        let mut void = void_data();
        void.connector_transaction_id = transaction_id.clone();
        let mut router = router_data::<Void, _>(void);
        router.resource_common_data.payment_method = common_enums::PaymentMethod::Wallet;
        let request = TesouroVoidRequest::try_from(TesouroRouterData {
            connector: Tesouro::<DefaultPCIHolder>::new().clone(),
            router_data: router,
        })
        .expect("void wallet");
        let request = serde_json::to_value(request).expect("void JSON");
        assert_eq!(
            request.pointer("/variables/reverseTransactionInput/transactionId"),
            Some(&json!(transaction_id))
        );
        assert!(request
            .pointer("/variables/reverseTransactionInput/transactionAmountDetails")
            .is_none());
        let mut increment = increment_data();
        increment.connector_feature_data = Some(metadata.into());
        let mut router = router_data::<IncrementalAuthorization, _>(increment);
        router.resource_common_data.payment_method = common_enums::PaymentMethod::Wallet;
        let request = TesouroIncrementRequest::try_from(TesouroRouterData {
            connector: Tesouro::<DefaultPCIHolder>::new().clone(),
            router_data: router,
        })
        .expect("increment wallet");
        let request = serde_json::to_value(request).expect("increment JSON");
        assert_eq!(
            request.pointer("/variables/incrementAuthorizationInput/paymentId"),
            Some(&json!("payment-id"))
        );
        assert_eq!(
            request.pointer(
                "/variables/incrementAuthorizationInput/transactionAmountDetails/totalAmount"
            ),
            Some(&json!(2.66))
        );
    }
}
