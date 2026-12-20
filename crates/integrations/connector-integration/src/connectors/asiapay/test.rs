//! AsiaPay unit tests use synthetic identifiers and credentials only.
//! Hash expectations were independently generated with Python `hashlib`.

#![allow(clippy::expect_used, clippy::panic)]

use std::marker::PhantomData;

use common_enums::{AttemptStatus, Currency, RefundStatus};
use common_utils::types::{MinorUnit, Money, StringMajorUnit};
use domain_types::{
    connector_flow::{PSync, RSync, Refund},
    connector_types::{
        EventType, HttpMethod, PaymentFlowData, PaymentsResponseData, PaymentsSyncData,
        RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData, RequestDetails,
        ResponseId,
    },
    errors::IntegrationError,
    payment_method_data::DefaultPCIHolder,
    router_data::{AsiapaySecureHashAlgorithm, ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    utils::ForeignTryFrom,
};
use hyperswitch_masking::Secret;
use interfaces::webhooks::IncomingWebhook;
use serde_json::json;

use super::{
    transformers::{
        build_native_authorize_response, compute_asiapay_webhook_secure_hash,
        map_asiapay_payment_webhook_status, map_asiapay_webhook_event_type, sign_payment_request,
        AsiapayAuthType, AsiapayLanguage, AsiapayLinePayAuthorizeRequest, AsiapayLinePayMethod,
        AsiapayOrderStatus, AsiapayPSyncRequest, AsiapayPSyncResponse, AsiapayPayType,
        AsiapayRSyncRecord, AsiapayRSyncRequest, AsiapayRSyncResponse, AsiapayRefundRequest,
        AsiapayRefundResponse, AsiapayWebhookBody,
    },
    Asiapay, AsiapayRouterData,
};
use crate::types::ResponseRouterData;

const QUERY_XML: &str = r#"<records>
<record>
<orderStatus>Accepted</orderStatus>
<ref>test-order</ref>
<payRef>test-pay-ref</payRef>
<amt>10.00</amt>
<cur>840</cur>
<prc>0</prc>
<src>0</src>
<authId>test-auth-id</authId>
<errMsg>Query Successfully</errMsg>
</record>
</records>"#;

const EMPTY_QUERY_XML: &str = "<records></records>";

const ORIGINAL_PAYMENT_PAY_REF: &str = "PAY-ORIGINAL-9001";
const ORIGINAL_ORDER_REF: &str = "ORDER-9001";
const TARGET_REFUND_REF: &str = "RF-0002";
const TARGET_REFUND_PAY_REF: &str = "PAY-REFUND-0002";
const OTHER_REFUND_PAY_REF: &str = "PAY-REFUND-0001";

// OnlineReversal Query returns refunds, the remaining payment, and order-level
// system records together. Both refunds intentionally have the same amount.
const PARTIAL_REFUND_QUERY_XML: &str = r#"<records>
<record>
<orderStatus>Refunded</orderStatus>
<ref>ORDER-9001</ref>
<payRef>PAY-REFUND-0001</payRef>
<refundref>RF-0001</refundref>
<amt>-2.50</amt>
<cur>840</cur>
<prc>0</prc>
<src>0</src>
<errMsg>Query Successfully</errMsg>
</record>
<record>
<orderStatus>PartialRefunded</orderStatus>
<ref>ORDER-9001</ref>
<payRef>PAY-REFUND-0002</payRef>
<refundref>RF-0002</refundref>
<amt>-2.50</amt>
<cur>840</cur>
<prc>0</prc>
<src>0</src>
<errMsg>Query Successfully</errMsg>
</record>
<record>
<orderStatus>Accepted_Adj</orderStatus>
<ref>ORDER-9001</ref>
<payRef>PAY-ORIGINAL-9001</payRef>
<amt>7.50</amt>
<cur>840</cur>
<prc>0</prc>
<src>0</src>
<errMsg>Query Successfully</errMsg>
</record>
<record>
<orderStatus>PartialRefunded</orderStatus>
<ref>ORDER-9001</ref>
<payRef>PAY-SYSTEM-9001</payRef>
<amt>2.50</amt>
<cur>840</cur>
<prc>0</prc>
<src>0</src>
<errMsg>Query Successfully</errMsg>
</record>
</records>"#;

type PSyncRouterData = RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>;
type RSyncRouterData = RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>;
type RefundRouterData = RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>;

fn connector_config(algorithm: AsiapaySecureHashAlgorithm) -> ConnectorSpecificConfig {
    ConnectorSpecificConfig::Asiapay {
        merchant_id: Secret::new("test-merchant".to_string()),
        login_id: Secret::new("test-login".to_string()),
        password: Secret::new("test-password".to_string()),
        secure_hash_secret: Secret::new("test-hash-secret".to_string()),
        secure_hash_algorithm: Some(algorithm),
        base_url: None,
    }
}

/// `Money::from_minor_unit` is disallowed in connector code; deserialize instead.
fn money(amount: i64, currency: Currency) -> Money {
    serde_json::from_value(json!({ "amount": amount, "currency": currency })).expect("money")
}

fn payment_flow_data() -> PaymentFlowData {
    PaymentFlowData {
        merchant_id: Default::default(),
        customer_id: None,
        connector_customer: None,
        payment_id: "test-payment".to_string(),
        attempt_id: "test-attempt".to_string(),
        status: AttemptStatus::Pending,
        payment_method: Default::default(),
        payment_method_type: None,
        description: None,
        return_url: None,
        address: Default::default(),
        auth_type: Default::default(),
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
        connector_request_reference_id: "test-order".to_string(),
        test_mode: None,
        connector_http_status_code: None,
        connector_response_headers: None,
        external_latency: None,
        connectors: Default::default(),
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

fn psync_router_data() -> PSyncRouterData {
    RouterDataV2 {
        flow: PhantomData,
        resource_common_data: payment_flow_data(),
        connector_config: connector_config(AsiapaySecureHashAlgorithm::Sha256),
        request: PaymentsSyncData {
            connector_transaction_id: ResponseId::ConnectorTransactionId(
                "test-pay-ref".to_string(),
            ),
            money: money(1000, Currency::USD),
            ..Default::default()
        },
        response: Err(ErrorResponse::default()),
    }
}

fn refund_flow_data() -> RefundFlowData {
    RefundFlowData {
        merchant_id: Default::default(),
        status: RefundStatus::Pending,
        refund_id: Some("test-refund".to_string()),
        connectors: Default::default(),
        connector_request_reference_id: "test-order".to_string(),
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
    }
}

fn rsync_router_data() -> RSyncRouterData {
    RouterDataV2 {
        flow: PhantomData,
        resource_common_data: RefundFlowData {
            connector_request_reference_id: TARGET_REFUND_REF.to_string(),
            ..refund_flow_data()
        },
        connector_config: connector_config(AsiapaySecureHashAlgorithm::Sha256),
        request: RefundSyncData {
            connector_transaction_id: ORIGINAL_PAYMENT_PAY_REF.to_string(),
            connector_refund_id: TARGET_REFUND_REF.to_string(),
            connector_order_id: Some(ORIGINAL_ORDER_REF.to_string()),
            ..Default::default()
        },
        response: Err(ErrorResponse::default()),
    }
}

fn refund_router_data() -> RefundRouterData {
    RouterDataV2 {
        flow: PhantomData,
        resource_common_data: refund_flow_data(),
        connector_config: connector_config(AsiapaySecureHashAlgorithm::Sha256),
        request: RefundsData {
            refund_id: TARGET_REFUND_REF.to_string(),
            connector_transaction_id: ORIGINAL_PAYMENT_PAY_REF.to_string(),
            currency: Currency::USD,
            payment_money: money(1000, Currency::USD),
            refund_money: money(250, Currency::USD),
            ..Default::default()
        },
        response: Err(ErrorResponse::default()),
    }
}

fn webhook_body() -> AsiapayWebhookBody {
    AsiapayWebhookBody {
        success_code: Some("0".to_string()),
        prc: Some("0".to_string()),
        src: Some("0".to_string()),
        order_ref: Some("test-order".to_string()),
        pay_ref: Some("test-pay-ref".to_string()),
        cur: Some("840".to_string()),
        amt: Some("10.00".to_string()),
        payer_auth: Some("U".to_string()),
        merchant_id: Some("test-merchant".to_string()),
        ..Default::default()
    }
}

fn webhook_request(secure_hash: &str) -> RequestDetails {
    RequestDetails {
        method: HttpMethod::Post,
        uri: None,
        headers: Default::default(),
        body: format!(
            "src=0&prc=0&successcode=0&Ref=test-order&PayRef=test-pay-ref&Cur=840&Amt=10.00&payerAuth=U&MerchantId=test-merchant&secureHash={secure_hash}"
        )
        .into_bytes(),
        query_params: None,
    }
}

fn build_refund_request(
    router_data: RefundRouterData,
) -> Result<AsiapayRefundRequest, error_stack::Report<IntegrationError>> {
    AsiapayRefundRequest::try_from(AsiapayRouterData {
        connector: Asiapay::<DefaultPCIHolder>::new().clone(),
        router_data,
    })
}

fn build_rsync_request(
    router_data: RSyncRouterData,
) -> Result<AsiapayRSyncRequest, error_stack::Report<IntegrationError>> {
    AsiapayRSyncRequest::try_from(AsiapayRouterData {
        connector: Asiapay::<DefaultPCIHolder>::new().clone(),
        router_data,
    })
}

fn assert_missing_required_field(
    error: &error_stack::Report<IntegrationError>,
    expected_field: &str,
) {
    match error.current_context() {
        IntegrationError::MissingRequiredField { field_name, .. } => {
            assert_eq!(*field_name, expected_field)
        }
        other => panic!("expected MissingRequiredField, got {other:?}"),
    }
}

fn partial_refund_response() -> AsiapayRSyncResponse {
    quick_xml::de::from_str(PARTIAL_REFUND_QUERY_XML).expect("repeated refund query XML must parse")
}

fn rsync_record(response: &AsiapayRSyncResponse, index: usize) -> &AsiapayRSyncRecord {
    response
        .record
        .get(index)
        .expect("RSync fixture should contain the requested record")
}

fn rsync_record_mut(response: &mut AsiapayRSyncResponse, index: usize) -> &mut AsiapayRSyncRecord {
    response
        .record
        .get_mut(index)
        .expect("RSync fixture should contain the requested mutable record")
}

fn transform_rsync_response(
    response: AsiapayRSyncResponse,
    router_data: RSyncRouterData,
) -> RSyncRouterData {
    RSyncRouterData::try_from(ResponseRouterData {
        response,
        router_data,
        http_code: 200,
    })
    .expect("RSync response transformation must not become a hard error")
}

fn assert_rsync_money_requires_manual_review(result: RSyncRouterData, expected_code: &str) {
    assert_eq!(
        result.resource_common_data.status,
        RefundStatus::ManualReview
    );
    let error = result
        .response
        .expect_err("money mismatch must not succeed");
    assert_eq!(error.code, expected_code);
    assert_eq!(
        error.connector_transaction_id.as_deref(),
        Some(ORIGINAL_PAYMENT_PAY_REF)
    );
    assert!(matches!(
        error.attempt_status,
        Some(FlowStatus::Refund(RefundStatus::ManualReview))
    ));
}

fn rsync_result(status: AsiapayOrderStatus, err_msg: &str) -> RSyncRouterData {
    let response = AsiapayRSyncResponse {
        record: vec![AsiapayRSyncRecord {
            order_status: Some(status),
            order_ref: Some(ORIGINAL_ORDER_REF.to_string()),
            err_msg: Some(err_msg.to_string()),
            pay_ref: Some(TARGET_REFUND_PAY_REF.to_string()),
            refund_ref: Some(TARGET_REFUND_REF.to_string()),
            prc: Some("0".to_string()),
            src: Some("0".to_string()),
            ..Default::default()
        }],
    };
    transform_rsync_response(response, rsync_router_data())
}

fn refund_response(status: AsiapayOrderStatus, result_code: Option<&str>) -> AsiapayRefundResponse {
    AsiapayRefundResponse {
        result_code: result_code.map(str::to_string),
        order_status: Some(status),
        order_ref: Some(ORIGINAL_ORDER_REF.to_string()),
        pay_ref: Some(ORIGINAL_PAYMENT_PAY_REF.to_string()),
        amt: Some(
            serde_json::from_value(json!("2.50")).expect("test refund amount must construct"),
        ),
        cur: Some("840".to_string()),
        err_msg: None,
    }
}

fn transform_refund_response(response: AsiapayRefundResponse) -> RefundRouterData {
    RefundRouterData::try_from(ResponseRouterData {
        response,
        router_data: refund_router_data(),
        http_code: 200,
    })
    .expect("Refund response transformation must not become a hard error")
}

fn refund_result(status: AsiapayOrderStatus, result_code: Option<&str>) -> RefundRouterData {
    transform_refund_response(refund_response(status, result_code))
}

#[test]
fn payment_signing_matches_known_sha1_and_sha256_vectors() {
    for (algorithm, expected) in [
        (
            AsiapaySecureHashAlgorithm::Sha1,
            "c9cff24c0646327bd9ece8aa75d8195f6be35533",
        ),
        (
            AsiapaySecureHashAlgorithm::Sha256,
            "115b18474b0bc3c24714d941bc09a2c6d3427611a02401e344de4be6a270d432",
        ),
    ] {
        let hash = sign_payment_request(
            "test-merchant",
            "test-order",
            "840",
            "10.00",
            "N",
            "test-hash-secret",
            algorithm,
        )
        .expect("supported secure hash algorithm must sign");
        assert_eq!(hash, expected);
    }
}

#[test]
fn secure_hash_algorithm_config_is_validated_without_proto_integers() {
    for (value, expected) in [
        (1, AsiapaySecureHashAlgorithm::Sha1),
        (2, AsiapaySecureHashAlgorithm::Sha256),
    ] {
        assert_eq!(
            AsiapaySecureHashAlgorithm::foreign_try_from(value)
                .expect("secure_hash_algorithm must support valid proto values"),
            expected
        );
    }

    for value in [0, 99] {
        let error = AsiapaySecureHashAlgorithm::foreign_try_from(value)
            .expect_err("UNSPECIFIED and unknown proto values must be rejected");
        assert!(format!("{error:?}").contains("secure_hash_algorithm"));
    }

    let mut config = connector_config(AsiapaySecureHashAlgorithm::Sha256);
    match &mut config {
        ConnectorSpecificConfig::Asiapay {
            secure_hash_algorithm,
            ..
        } => *secure_hash_algorithm = None,
        _ => panic!("AsiaPay test fixture must use AsiaPay config"),
    }
    assert!(
        AsiapayAuthType::try_from(&config).is_err(),
        "missing or legacy UNSPECIFIED algorithms retain their per-flow auth error"
    );
}

#[test]
fn line_pay_method_serializes_to_linepay() {
    let encoded =
        serde_json::to_string(&AsiapayLinePayMethod::LinePay).expect("LINE Pay method serializes");
    assert_eq!(encoded, "\"LINEPAY\"");
}

#[test]
fn line_pay_request_serializes_cptb_fields() {
    let amount =
        serde_json::from_value(json!("10.00")).expect("test LINE Pay amount must construct");
    let request = AsiapayLinePayAuthorizeRequest {
        merchant_id: Secret::new("test-merchant".to_string()),
        order_ref: "test-line-order".to_string(),
        amount,
        curr_code: "840".to_string(),
        lang: AsiapayLanguage::English,
        pay_type: AsiapayPayType::N,
        pay_method: AsiapayLinePayMethod::LinePay,
        success_url: "https://merchant.example.test/return".to_string(),
        fail_url: "https://merchant.example.test/return".to_string(),
        error_url: "https://merchant.example.test/return".to_string(),
        cancel_url: "https://merchant.example.test/return".to_string(),
        secure_hash: "test-signature".to_string(),
        remark: Some("test payment".to_string()),
    };

    let form = serde_urlencoded::to_string(request).expect("LINE Pay request serializes");
    for field in [
        "merchantId=test-merchant",
        "orderRef=test-line-order",
        "amount=10.00",
        "currCode=840",
        "lang=E",
        "payType=N",
        "payMethod=LINEPAY",
        "successUrl=",
        "failUrl=",
        "errorUrl=",
        "cancelUrl=",
        "secureHash=test-signature",
        "remark=test",
    ] {
        assert!(form.contains(field), "missing form field {field}");
    }
    for field in [
        "pMethod=",
        "cardNo=",
        "loginId=",
        "password=",
        "secure_hash_secret=",
        "threeDSTransType=",
    ] {
        assert!(!form.contains(field), "unexpected form field {field}");
    }
}

#[test]
fn native_authorize_does_not_claim_order_ref_is_a_connector_id() {
    let native = build_native_authorize_response(
        "test-order".to_string(),
        "<!doctype html><p>test</p>".to_string(),
        MinorUnit::new(1000),
        Currency::USD,
    );

    match native.response {
        PaymentsResponseData::TransactionResponse {
            resource_id,
            connector_response_reference_id,
            ..
        } => {
            assert!(matches!(resource_id, ResponseId::NoResponseId));
            assert_eq!(
                connector_response_reference_id.as_deref(),
                Some("test-order")
            );
        }
        _ => panic!("native Authorize must return TransactionResponse"),
    }
}

#[test]
fn refund_request_uses_online_reversal_with_distinct_payment_and_refund_ids() {
    let request = build_refund_request(refund_router_data())
        .expect("a valid partial refund must build an OnlineReversal request");

    assert_eq!(request.pay_ref, ORIGINAL_PAYMENT_PAY_REF);
    assert_ne!(request.pay_ref, request.refund_ref);
    assert_eq!(request.refund_ref, TARGET_REFUND_REF);
    assert_eq!(request.amount.get_amount_as_string(), "2.50");
    assert!(!request.amount.get_amount_as_string().starts_with('-'));

    let form = serde_urlencoded::to_string(&request).expect("Refund request must serialize");
    let fields: std::collections::HashMap<String, String> =
        serde_urlencoded::from_str(&form).expect("serialized Refund fields must parse");
    assert_eq!(
        fields.get("actionType").map(String::as_str),
        Some("OnlineReversal")
    );
    assert_eq!(
        fields.get("payRef").map(String::as_str),
        Some(ORIGINAL_PAYMENT_PAY_REF)
    );
    assert_eq!(
        fields.get("refundRef").map(String::as_str),
        Some(TARGET_REFUND_REF)
    );
    assert_eq!(fields.get("amount").map(String::as_str), Some("2.50"));
}

#[test]
fn refund_request_rejects_a_blank_merchant_refund_reference() {
    for blank in ["", "  \t\n"] {
        let mut router_data = refund_router_data();
        router_data.request.refund_id = blank.to_string();
        router_data.request.connector_transaction_id = ORIGINAL_PAYMENT_PAY_REF.to_string();

        let error = build_refund_request(router_data)
            .expect_err("the original payment payRef must not replace a blank refundRef");
        assert_missing_required_field(&error, "merchant_refund_id");
    }
}

#[test]
fn rsync_request_queries_original_order_ref_without_a_pay_ref_key() {
    let router_data = rsync_router_data();
    assert_ne!(ORIGINAL_ORDER_REF, TARGET_REFUND_REF);
    assert_ne!(ORIGINAL_ORDER_REF, ORIGINAL_PAYMENT_PAY_REF);
    assert_ne!(TARGET_REFUND_REF, ORIGINAL_PAYMENT_PAY_REF);

    let request = build_rsync_request(router_data).expect("valid RSync identities must build");
    assert_eq!(request.order_ref, ORIGINAL_ORDER_REF);

    let form = serde_urlencoded::to_string(&request).expect("RSync request must serialize");
    let fields: std::collections::HashMap<String, String> =
        serde_urlencoded::from_str(&form).expect("serialized RSync fields must parse");
    assert_eq!(fields.get("actionType").map(String::as_str), Some("Query"));
    assert_eq!(
        fields.get("orderRef").map(String::as_str),
        Some(ORIGINAL_ORDER_REF)
    );
    assert!(!fields.contains_key("payRef"));
    assert!(!fields.contains_key("refundRef"));
}

#[test]
fn rsync_request_requires_the_original_order_ref() {
    for order_ref in [None, Some(""), Some("  \t")] {
        let mut router_data = rsync_router_data();
        router_data.request.connector_order_id = order_ref.map(str::to_string);

        let error = build_rsync_request(router_data)
            .expect_err("neither payment payRef nor refundRef can replace connector_order_id");
        assert_missing_required_field(&error, "connector_order_id");
    }
}

#[test]
fn rsync_request_requires_merchant_refund_ref_not_connector_refund_id_fallback() {
    for blank in ["", "  \t"] {
        let mut router_data = rsync_router_data();
        router_data
            .resource_common_data
            .connector_request_reference_id = blank.to_string();
        router_data.request.connector_refund_id = TARGET_REFUND_PAY_REF.to_string();

        let error = build_rsync_request(router_data).expect_err(
            "a resolved refund payRef on connector_refund_id must not supply the Query target",
        );
        assert_missing_required_field(&error, "connector_request_reference_id");
    }
}

#[test]
fn rsync_request_requires_original_payment_pay_ref() {
    for blank in ["", "  \t"] {
        let mut router_data = rsync_router_data();
        router_data.request.connector_transaction_id = blank.to_string();

        let error = build_rsync_request(router_data)
            .expect_err("RSync must preserve the original payment identity");
        assert_missing_required_field(&error, "connector_transaction_id");
    }
}

#[test]
fn psync_request_prefers_pay_ref_and_falls_back_to_order_ref() {
    for (resource_id, expected_pay_ref, expected_order_ref) in [
        (
            ResponseId::ConnectorTransactionId("test-pay-ref".to_string()),
            Some("test-pay-ref"),
            None,
        ),
        (ResponseId::NoResponseId, None, Some("test-order")),
        (
            ResponseId::ConnectorTransactionId("  ".to_string()),
            None,
            Some("test-order"),
        ),
        (
            ResponseId::EncodedData("not-a-control-reference".to_string()),
            None,
            Some("test-order"),
        ),
    ] {
        let mut router_data = psync_router_data();
        router_data.request.connector_transaction_id = resource_id;
        let request = AsiapayPSyncRequest::try_from(AsiapayRouterData {
            connector: Asiapay::<DefaultPCIHolder>::new().clone(),
            router_data,
        })
        .expect("a valid PSync lookup key must build a request");

        assert_eq!(request.pay_ref.as_deref(), expected_pay_ref);
        assert_eq!(request.order_ref.as_deref(), expected_order_ref);
        let form = serde_urlencoded::to_string(&request).expect("PSync request must serialize");
        assert_eq!(form.contains("payRef="), expected_pay_ref.is_some());
        assert_eq!(form.contains("orderRef="), expected_order_ref.is_some());
    }
}

#[test]
fn psync_request_rejects_an_empty_lookup_identity() {
    let mut router_data = psync_router_data();
    router_data.request.connector_transaction_id = ResponseId::NoResponseId;
    router_data
        .resource_common_data
        .connector_request_reference_id = "  ".to_string();

    assert!(
        AsiapayPSyncRequest::try_from(AsiapayRouterData {
            connector: Asiapay::<DefaultPCIHolder>::new().clone(),
            router_data,
        })
        .is_err(),
        "PSync must not send a query without payRef or orderRef"
    );
}

#[test]
fn psync_response_unpacks_record_envelope() {
    let response: AsiapayPSyncResponse =
        quick_xml::de::from_str(QUERY_XML).expect("query XML must parse");
    let record = response
        .record
        .as_ref()
        .expect("successful query must carry a record");

    assert!(matches!(
        record.order_status,
        Some(AsiapayOrderStatus::Accepted)
    ));
    assert_eq!(record.order_ref.as_deref(), Some("test-order"));
    assert_eq!(record.pay_ref.as_deref(), Some("test-pay-ref"));
    assert_eq!(
        record
            .amt
            .as_ref()
            .map(StringMajorUnit::get_amount_as_string)
            .as_deref(),
        Some("10.00")
    );
    assert_eq!(record.cur.as_deref(), Some("840"));

    let result = PSyncRouterData::try_from(ResponseRouterData {
        response,
        router_data: psync_router_data(),
        http_code: 200,
    })
    .expect("query response must transform");
    assert_eq!(result.resource_common_data.status, AttemptStatus::Charged);
    let integrity = result
        .request
        .integrity_object
        .as_ref()
        .expect("PSync must preserve response money");
    assert_eq!(integrity.amount, MinorUnit::new(1000));
    assert_eq!(integrity.currency, Currency::USD);
    match result.response.as_ref().expect("Accepted query succeeds") {
        PaymentsResponseData::TransactionResponse {
            resource_id,
            connector_response_reference_id,
            network_txn_id,
            ..
        } => {
            assert!(matches!(
                resource_id,
                ResponseId::ConnectorTransactionId(id) if id == "test-pay-ref"
            ));
            assert_eq!(
                connector_response_reference_id.as_deref(),
                Some("test-order")
            );
            assert!(network_txn_id.is_none());
        }
        _ => panic!("PSync must return TransactionResponse"),
    }
}

#[test]
fn psync_empty_records_returns_pending_error_response() {
    let response: AsiapayPSyncResponse =
        quick_xml::de::from_str(EMPTY_QUERY_XML).expect("empty records is valid XML");
    assert!(response.record.is_none());

    let result = PSyncRouterData::try_from(ResponseRouterData {
        response,
        router_data: psync_router_data(),
        http_code: 200,
    })
    .expect("empty records must remain an in-band result");
    assert_eq!(result.resource_common_data.status, AttemptStatus::Pending);
    let error = result
        .response
        .expect_err("an empty PSync envelope must produce ErrorResponse");
    assert_eq!(error.message, "AsiaPay returned an empty sync response");
    assert!(matches!(
        error.attempt_status,
        Some(FlowStatus::Payment(AttemptStatus::Pending))
    ));
}

#[test]
fn rsync_selects_second_exact_refund_with_same_amount_and_preserves_identity() {
    let response = partial_refund_response();
    assert_eq!(response.record.len(), 4);
    assert_eq!(
        rsync_record(&response, 0).refund_ref.as_deref(),
        Some("RF-0001")
    );
    assert_eq!(
        rsync_record(&response, 1).refund_ref.as_deref(),
        Some(TARGET_REFUND_REF)
    );
    assert!(rsync_record(&response, 2).refund_ref.is_none());
    assert!(rsync_record(&response, 3).refund_ref.is_none());
    assert!(matches!(
        rsync_record(&response, 2).order_status,
        Some(AsiapayOrderStatus::AcceptedAdj)
    ));
    assert!(matches!(
        rsync_record(&response, 3).order_status,
        Some(AsiapayOrderStatus::PartialRefunded)
    ));
    for index in [0, 1] {
        assert_eq!(
            rsync_record(&response, index)
                .amt
                .as_ref()
                .map(StringMajorUnit::get_amount_as_string)
                .as_deref(),
            Some("-2.50")
        );
    }

    let mut router_data = rsync_router_data();
    router_data.request.refund_money = Some(money(250, Currency::USD));
    let result = transform_rsync_response(response, router_data);
    assert_eq!(result.resource_common_data.status, RefundStatus::Success);
    assert_eq!(
        result.resource_common_data.connector_request_reference_id,
        TARGET_REFUND_REF
    );
    assert_eq!(
        result.request.connector_transaction_id,
        ORIGINAL_PAYMENT_PAY_REF
    );
    assert_eq!(
        result.request.connector_order_id.as_deref(),
        Some(ORIGINAL_ORDER_REF)
    );

    let refund_data = result.response.as_ref().expect("matched refund succeeds");
    assert_eq!(refund_data.refund_status, RefundStatus::Success);
    assert_eq!(refund_data.connector_refund_id, TARGET_REFUND_PAY_REF);
    assert_ne!(refund_data.connector_refund_id, OTHER_REFUND_PAY_REF);

    let integrity = result
        .request
        .integrity_object
        .as_ref()
        .expect("RSync must preserve request identities");
    assert_eq!(integrity.connector_transaction_id, ORIGINAL_PAYMENT_PAY_REF);
    assert_eq!(integrity.connector_refund_id, TARGET_REFUND_REF);
    assert_ne!(
        integrity.connector_transaction_id,
        integrity.connector_refund_id
    );
    assert_ne!(integrity.connector_refund_id, TARGET_REFUND_PAY_REF);
}

#[test]
fn rsync_validates_negative_twd_amount_and_iso_currency_on_exact_refund() {
    let mut response = partial_refund_response();
    rsync_record_mut(&mut response, 1).amt =
        Some(serde_json::from_value(json!("-10")).expect("negative refund amount must construct"));
    rsync_record_mut(&mut response, 1).cur = Some("901".to_string());
    let mut router_data = rsync_router_data();
    router_data.request.refund_money = Some(money(1000, Currency::TWD));

    let result = transform_rsync_response(response, router_data);
    assert_eq!(result.resource_common_data.status, RefundStatus::Success);
    let refund_data = result
        .response
        .as_ref()
        .expect("the exact refund amount and ISO currency must match");
    assert_eq!(refund_data.refund_status, RefundStatus::Success);
    assert_eq!(refund_data.connector_refund_id, TARGET_REFUND_PAY_REF);
}

#[test]
fn rsync_matched_refund_amount_or_currency_mismatch_requires_manual_review() {
    let mut amount_router_data = rsync_router_data();
    amount_router_data.request.refund_money = Some(money(300, Currency::USD));
    let amount_result = transform_rsync_response(partial_refund_response(), amount_router_data);
    assert_rsync_money_requires_manual_review(amount_result, "ASIAPAY_REFUND_MONEY_MISMATCH");

    // Keep the normalized amount equal to 1000 minor units, but make only the
    // currency differ: -10 TWD (901) versus the requested 10 USD (840).
    let mut currency_response = partial_refund_response();
    rsync_record_mut(&mut currency_response, 1).amt =
        Some(serde_json::from_value(json!("-10")).expect("negative refund amount must construct"));
    rsync_record_mut(&mut currency_response, 1).cur = Some("901".to_string());
    let mut currency_router_data = rsync_router_data();
    currency_router_data.request.refund_money = Some(money(1000, Currency::USD));
    let currency_result = transform_rsync_response(currency_response, currency_router_data);
    assert_rsync_money_requires_manual_review(currency_result, "ASIAPAY_REFUND_MONEY_MISMATCH");
}

#[test]
fn rsync_missing_or_unusable_matched_refund_money_cannot_be_verified() {
    for missing_currency in [false, true] {
        let mut response = partial_refund_response();
        if missing_currency {
            rsync_record_mut(&mut response, 1).cur = None;
        } else {
            rsync_record_mut(&mut response, 1).amt = None;
        }
        let mut router_data = rsync_router_data();
        router_data.request.refund_money = Some(money(250, Currency::USD));
        assert_rsync_money_requires_manual_review(
            transform_rsync_response(response, router_data),
            "ASIAPAY_REFUND_MONEY_UNVERIFIED",
        );
    }

    let mut response = partial_refund_response();
    rsync_record_mut(&mut response, 1).cur = Some("unsupported-currency".to_string());
    let mut router_data = rsync_router_data();
    router_data.request.refund_money = Some(money(250, Currency::USD));
    assert_rsync_money_requires_manual_review(
        transform_rsync_response(response, router_data),
        "ASIAPAY_REFUND_MONEY_UNVERIFIED",
    );

    for invalid_amount in ["not-a-number", "", "-92233720368547758.08"] {
        let mut response = partial_refund_response();
        rsync_record_mut(&mut response, 1).amt = Some(
            serde_json::from_value(json!(invalid_amount))
                .expect("raw StringMajorUnit must preserve the wire value"),
        );
        let mut router_data = rsync_router_data();
        router_data.request.refund_money = Some(money(250, Currency::USD));
        assert_rsync_money_requires_manual_review(
            transform_rsync_response(response, router_data),
            "ASIAPAY_REFUND_MONEY_UNVERIFIED",
        );
    }
}

#[test]
fn rsync_unrelated_refund_money_cannot_make_target_validation_succeed() {
    let mut response = partial_refund_response();
    // Other records match the requested amount, but are not selected. The
    // exact target instead carries 3 TWD and cannot pass a 10 TWD comparison.
    rsync_record_mut(&mut response, 1).amt =
        Some(serde_json::from_value(json!("-3")).expect("target refund amount must construct"));
    rsync_record_mut(&mut response, 1).cur = Some("901".to_string());
    rsync_record_mut(&mut response, 0).amt =
        Some(serde_json::from_value(json!("-10")).expect("unrelated refund amount must construct"));
    rsync_record_mut(&mut response, 0).cur = Some("901".to_string());
    let mut router_data = rsync_router_data();
    router_data.request.refund_money = Some(money(1000, Currency::TWD));

    assert_rsync_money_requires_manual_review(
        transform_rsync_response(response, router_data),
        "ASIAPAY_REFUND_MONEY_MISMATCH",
    );
}

#[test]
fn rsync_empty_records_returns_nonterminal_not_found_error() {
    let response: AsiapayRSyncResponse =
        quick_xml::de::from_str(EMPTY_QUERY_XML).expect("empty records is valid XML");
    assert!(response.record.is_empty());

    let result = transform_rsync_response(response, rsync_router_data());
    assert_eq!(result.resource_common_data.status, RefundStatus::Pending);
    let error = result
        .response
        .expect_err("an empty RSync envelope must produce ErrorResponse");
    assert_eq!(error.code, "ASIAPAY_REFUND_RECORD_NOT_FOUND");
    assert_eq!(
        error.connector_transaction_id.as_deref(),
        Some(ORIGINAL_PAYMENT_PAY_REF)
    );
    assert!(matches!(
        error.attempt_status,
        Some(FlowStatus::Refund(RefundStatus::Pending))
    ));
}

#[test]
fn payment_status_mapping_covers_wire_states_and_unknown() {
    for (status, expected) in [
        (AsiapayOrderStatus::Accepted, AttemptStatus::Charged),
        (AsiapayOrderStatus::Captured, AttemptStatus::Charged),
        (AsiapayOrderStatus::AcceptedAdj, AttemptStatus::Charged),
        (AsiapayOrderStatus::RequestRefund, AttemptStatus::Charged),
        (
            AsiapayOrderStatus::RequestPartialRefund,
            AttemptStatus::Charged,
        ),
        (AsiapayOrderStatus::Refunded, AttemptStatus::Charged),
        (AsiapayOrderStatus::PartialRefunded, AttemptStatus::Charged),
        (AsiapayOrderStatus::Authorized, AttemptStatus::Authorized),
        (
            AsiapayOrderStatus::AuthorizedAdj,
            AttemptStatus::PartialCharged,
        ),
        (AsiapayOrderStatus::Pending, AttemptStatus::Pending),
        (AsiapayOrderStatus::PendingFeedback, AttemptStatus::Pending),
        (AsiapayOrderStatus::Capturing, AttemptStatus::Pending),
        (AsiapayOrderStatus::Voiding, AttemptStatus::Pending),
        (AsiapayOrderStatus::ChargeBack, AttemptStatus::Pending),
        (
            AsiapayOrderStatus::PartialChargeBack,
            AttemptStatus::Pending,
        ),
        (AsiapayOrderStatus::Unknown, AttemptStatus::Pending),
        (
            AsiapayOrderStatus::Pending3d,
            AttemptStatus::AuthenticationPending,
        ),
        (AsiapayOrderStatus::Voided, AttemptStatus::Voided),
        (AsiapayOrderStatus::ReversalAuth, AttemptStatus::Voided),
        (AsiapayOrderStatus::Rejected, AttemptStatus::Failure),
    ] {
        assert_eq!(AttemptStatus::from(status), expected);
    }

    let unknown: AsiapayOrderStatus = serde_json::from_value(json!("FutureStatus"))
        .expect("unknown wire values must deserialize");
    assert_eq!(AttemptStatus::from(unknown), AttemptStatus::Pending);
}

#[test]
fn refund_result_code_zero_is_synchronous_success_and_unknown_results_stay_nonterminal() {
    for (status, result_code, expected, expect_error) in [
        (
            AsiapayOrderStatus::Refunded,
            Some("0"),
            RefundStatus::Success,
            false,
        ),
        (
            AsiapayOrderStatus::PartialRefunded,
            Some("0"),
            RefundStatus::Success,
            false,
        ),
        (
            AsiapayOrderStatus::AcceptedAdj,
            Some("0"),
            RefundStatus::Success,
            false,
        ),
        (
            AsiapayOrderStatus::Voided,
            Some("0"),
            RefundStatus::Success,
            false,
        ),
        (
            AsiapayOrderStatus::ReversalAuth,
            Some("0"),
            RefundStatus::Success,
            false,
        ),
        (
            AsiapayOrderStatus::RequestRefund,
            Some("0"),
            RefundStatus::Success,
            false,
        ),
        (
            AsiapayOrderStatus::RequestPartialRefund,
            Some("0"),
            RefundStatus::Success,
            false,
        ),
        (
            AsiapayOrderStatus::Unknown,
            Some("0"),
            RefundStatus::Success,
            false,
        ),
        (
            AsiapayOrderStatus::Refunded,
            Some("future"),
            RefundStatus::Pending,
            true,
        ),
        (
            AsiapayOrderStatus::Refunded,
            None,
            RefundStatus::Pending,
            false,
        ),
        (
            AsiapayOrderStatus::Rejected,
            None,
            RefundStatus::Failure,
            true,
        ),
    ] {
        let result = refund_result(status, result_code);
        assert_eq!(result.resource_common_data.status, expected);
        if expect_error {
            let error = result.response.expect_err("expected in-band Refund error");
            assert!(matches!(
                error.attempt_status,
                Some(FlowStatus::Refund(status)) if status == expected
            ));
            assert_eq!(
                error.connector_transaction_id.as_deref(),
                Some(ORIGINAL_PAYMENT_PAY_REF)
            );
        } else {
            let response = result.response.expect("refund has no in-band error");
            assert_eq!(response.refund_status, expected);
            assert_eq!(response.connector_refund_id, TARGET_REFUND_REF);
            assert_ne!(response.connector_refund_id, ORIGINAL_PAYMENT_PAY_REF);
        }
    }
}

#[test]
fn refund_result_minus_one_is_terminal_failure_with_original_payment_identity() {
    let mut response = refund_response(AsiapayOrderStatus::RequestPartialRefund, Some("-1"));
    response.err_msg = Some("Last refund ref in process".to_string());

    let result = transform_refund_response(response);
    assert_eq!(result.resource_common_data.status, RefundStatus::Failure);
    let error = result
        .response
        .expect_err("resultCode=-1 must be an in-band terminal failure");
    assert_eq!(error.code, "-1");
    assert_eq!(error.message, "Last refund ref in process");
    assert_eq!(error.reason.as_deref(), Some("Last refund ref in process"));
    assert_eq!(
        error.connector_transaction_id.as_deref(),
        Some(ORIGINAL_PAYMENT_PAY_REF)
    );
    assert!(matches!(
        error.attempt_status,
        Some(FlowStatus::Refund(RefundStatus::Failure))
    ));
}

#[test]
fn online_reversal_payment_amount_does_not_create_false_refund_integrity_mismatch() {
    // Mirrors the reported shape: a 50 TWD payment, a 10 TWD refund, and a
    // remaining/adjusted 30 TWD payment-level response. The 30 TWD is NOT this
    // refund's amount and must not become its response integrity object.
    // Identifiers and credentials in this test are synthetic.
    let mut response = refund_response(AsiapayOrderStatus::PartialRefunded, Some("0"));
    response.amt =
        Some(serde_json::from_value(json!("30.0")).expect("payment-level amount must construct"));
    response.cur = Some("901".to_string());
    let mut router_data = refund_router_data();
    router_data.request.currency = Currency::TWD;
    router_data.request.payment_money = money(5000, Currency::TWD);
    router_data.request.refund_money = money(1000, Currency::TWD);

    let result = RefundRouterData::try_from(ResponseRouterData {
        response,
        router_data,
        http_code: 200,
    })
    .expect("OnlineReversal response must transform");
    assert_eq!(result.resource_common_data.status, RefundStatus::Success);
    let response = result.response.as_ref().expect("resultCode=0 is success");
    assert_eq!(response.refund_status, RefundStatus::Success);
    assert_eq!(response.connector_refund_id, TARGET_REFUND_REF);
    assert!(result.request.integrity_object.is_none());
    assert_eq!(
        result.request.connector_transaction_id,
        ORIGINAL_PAYMENT_PAY_REF
    );
    assert_eq!(result.request.refund_money, money(1000, Currency::TWD));
}

#[test]
fn rsync_status_mapping_is_pending_safe_for_unknown_and_query_errors() {
    for (status, err_msg, expected, expect_error) in [
        (
            AsiapayOrderStatus::Refunded,
            "Query Successfully",
            RefundStatus::Success,
            false,
        ),
        (
            AsiapayOrderStatus::PartialRefunded,
            "Query Successfully",
            RefundStatus::Success,
            false,
        ),
        (
            AsiapayOrderStatus::AcceptedAdj,
            "Query Successfully",
            RefundStatus::Success,
            false,
        ),
        (
            AsiapayOrderStatus::Voided,
            "Query Successfully",
            RefundStatus::Success,
            false,
        ),
        (
            AsiapayOrderStatus::ReversalAuth,
            "Query Successfully",
            RefundStatus::Success,
            false,
        ),
        (
            AsiapayOrderStatus::RequestRefund,
            "Query Successfully",
            RefundStatus::Pending,
            false,
        ),
        (
            AsiapayOrderStatus::Unknown,
            "Query Successfully",
            RefundStatus::Pending,
            false,
        ),
        (
            AsiapayOrderStatus::Rejected,
            "Query Successfully",
            RefundStatus::Failure,
            true,
        ),
        (
            AsiapayOrderStatus::Refunded,
            "Order Not Found",
            RefundStatus::Pending,
            true,
        ),
    ] {
        let result = rsync_result(status, err_msg);
        assert_eq!(result.resource_common_data.status, expected);
        if expect_error {
            let error = result.response.expect_err("expected in-band RSync error");
            assert!(matches!(
                error.attempt_status,
                Some(FlowStatus::Refund(status)) if status == expected
            ));
        } else {
            assert_eq!(
                result
                    .response
                    .expect("RSync remains non-terminal")
                    .refund_status,
                expected
            );
        }
    }
}

#[test]
fn rsync_unsuccessful_target_ignores_unrelated_successful_and_system_records() {
    let mut response = partial_refund_response();
    rsync_record_mut(&mut response, 1).order_status =
        Some(AsiapayOrderStatus::RequestPartialRefund);

    let result = transform_rsync_response(response, rsync_router_data());
    assert_eq!(result.resource_common_data.status, RefundStatus::Pending);
    let refund_data = result
        .response
        .expect("a pending matched target is not a Query failure");
    assert_eq!(refund_data.refund_status, RefundStatus::Pending);
    assert_eq!(refund_data.connector_refund_id, TARGET_REFUND_PAY_REF);
}

#[test]
fn rsync_unrelated_rejected_refund_does_not_fail_successful_target() {
    let mut response = partial_refund_response();
    rsync_record_mut(&mut response, 0).order_status = Some(AsiapayOrderStatus::Rejected);

    let result = transform_rsync_response(response, rsync_router_data());
    assert_eq!(result.resource_common_data.status, RefundStatus::Success);
    let refund_data = result
        .response
        .expect("an unrelated rejected refund must not fail the target");
    assert_eq!(refund_data.refund_status, RefundStatus::Success);
    assert_eq!(refund_data.connector_refund_id, TARGET_REFUND_PAY_REF);
}

#[test]
fn rsync_case_mismatch_missing_refund_ref_and_no_match_are_nonterminal_errors() {
    for (requested_ref, omit_target_ref) in [
        ("rf-0002", false),
        (TARGET_REFUND_REF, true),
        ("RF-NOT-PRESENT", false),
    ] {
        let mut response = partial_refund_response();
        if omit_target_ref {
            rsync_record_mut(&mut response, 1).refund_ref = None;
        }
        let mut router_data = rsync_router_data();
        router_data
            .resource_common_data
            .connector_request_reference_id = requested_ref.to_string();

        let result = transform_rsync_response(response, router_data);
        assert_eq!(result.resource_common_data.status, RefundStatus::Pending);
        let error = result
            .response
            .expect_err("an absent exact refundref match must be actionable");
        assert_eq!(error.code, "ASIAPAY_REFUND_RECORD_NOT_FOUND");
        assert_eq!(
            error.connector_transaction_id.as_deref(),
            Some(ORIGINAL_PAYMENT_PAY_REF)
        );
        assert!(matches!(
            error.attempt_status,
            Some(FlowStatus::Refund(RefundStatus::Pending))
        ));
    }
}

#[test]
fn rsync_duplicate_exact_refund_refs_are_ambiguous_and_nonterminal() {
    let mut response = partial_refund_response();
    let mut duplicate = response
        .record
        .get(1)
        .cloned()
        .expect("target refund record should exist");
    duplicate.pay_ref = Some("PAY-REFUND-DUPLICATE".to_string());
    response.record.push(duplicate);

    let result = transform_rsync_response(response, rsync_router_data());
    assert_eq!(result.resource_common_data.status, RefundStatus::Pending);
    let error = result
        .response
        .expect_err("duplicate exact refundref records must never select first or last");
    assert_eq!(error.code, "ASIAPAY_AMBIGUOUS_REFUND_REF");
    assert!(error.message.contains(TARGET_REFUND_REF));
    assert_eq!(
        error.connector_transaction_id.as_deref(),
        Some(ORIGINAL_PAYMENT_PAY_REF)
    );
    assert!(matches!(
        error.attempt_status,
        Some(FlowStatus::Refund(RefundStatus::Pending))
    ));
}

#[test]
fn rsync_matched_rejected_target_is_terminal_with_original_payment_error_identity() {
    let mut response = partial_refund_response();
    rsync_record_mut(&mut response, 1).order_status = Some(AsiapayOrderStatus::Rejected);
    rsync_record_mut(&mut response, 1).prc = Some("-8".to_string());
    rsync_record_mut(&mut response, 1).src = Some("12".to_string());

    let result = transform_rsync_response(response, rsync_router_data());
    assert_eq!(result.resource_common_data.status, RefundStatus::Failure);
    let error = result
        .response
        .expect_err("only the matched target's rejection is refund Failure");
    assert_eq!(error.code, "-8");
    assert_eq!(error.message, "AsiaPay failed with prc: -8, src: 12");
    assert_eq!(
        error.connector_transaction_id.as_deref(),
        Some(ORIGINAL_PAYMENT_PAY_REF)
    );
    assert_ne!(
        error.connector_transaction_id.as_deref(),
        Some(TARGET_REFUND_PAY_REF)
    );
    assert!(matches!(
        error.attempt_status,
        Some(FlowStatus::Refund(RefundStatus::Failure))
    ));
}

#[test]
fn rsync_lone_query_error_record_preserves_nonterminal_error_and_payment_id() {
    let response = AsiapayRSyncResponse {
        record: vec![AsiapayRSyncRecord {
            order_status: Some(AsiapayOrderStatus::Refunded),
            pay_ref: Some(TARGET_REFUND_PAY_REF.to_string()),
            err_msg: Some("Last refund ref in process".to_string()),
            prc: Some("-1".to_string()),
            src: Some("409".to_string()),
            ..Default::default()
        }],
    };

    let result = transform_rsync_response(response, rsync_router_data());
    assert_eq!(result.resource_common_data.status, RefundStatus::Pending);
    let error = result
        .response
        .expect_err("a genuine Query error must remain an ErrorResponse");
    assert_eq!(error.code, "-1");
    assert_eq!(error.message, "Last refund ref in process");
    assert_eq!(
        error.connector_transaction_id.as_deref(),
        Some(ORIGINAL_PAYMENT_PAY_REF)
    );
    assert!(matches!(
        error.attempt_status,
        Some(FlowStatus::Refund(RefundStatus::Pending))
    ));
}

#[test]
fn rsync_recovers_ambiguous_mutation_without_switching_refund_or_payment_identity() {
    // This models reconciliation after an ambiguous mutation response (possibly
    // a client-side timeout); it neither performs nor simulates network I/O.
    let mut initial = rsync_router_data();
    initial.request.connector_refund_id.clear();
    let recovered = transform_rsync_response(partial_refund_response(), initial);
    assert_eq!(recovered.resource_common_data.status, RefundStatus::Success);
    let resolved_refund_id = recovered
        .response
        .as_ref()
        .expect("the matching Query record resolves the refund")
        .connector_refund_id
        .clone();
    assert_eq!(resolved_refund_id, TARGET_REFUND_PAY_REF);
    let initial_integrity = recovered
        .request
        .integrity_object
        .as_ref()
        .expect("the first recovery sync preserves request identities");
    assert_eq!(
        initial_integrity.connector_transaction_id,
        ORIGINAL_PAYMENT_PAY_REF
    );
    assert!(initial_integrity.connector_refund_id.is_empty());

    // A later request may carry the resolved gateway refund payRef, but its
    // merchant refundRef remains the only record-selection key.
    let mut subsequent = rsync_router_data();
    subsequent.request.connector_refund_id = resolved_refund_id.clone();
    assert_eq!(
        subsequent.request.connector_order_id.as_deref(),
        Some(ORIGINAL_ORDER_REF)
    );
    assert_eq!(
        subsequent.request.connector_transaction_id,
        ORIGINAL_PAYMENT_PAY_REF
    );
    let resolved = transform_rsync_response(partial_refund_response(), subsequent);
    assert_eq!(resolved.resource_common_data.status, RefundStatus::Success);
    assert_eq!(
        resolved.resource_common_data.connector_request_reference_id,
        TARGET_REFUND_REF
    );
    assert_eq!(
        resolved
            .response
            .as_ref()
            .expect("the merchant refundRef still selects RF-0002")
            .connector_refund_id,
        TARGET_REFUND_PAY_REF
    );
    let integrity = resolved
        .request
        .integrity_object
        .as_ref()
        .expect("subsequent RSync must retain original identities");
    assert_eq!(integrity.connector_transaction_id, ORIGINAL_PAYMENT_PAY_REF);
    assert_eq!(integrity.connector_refund_id, resolved_refund_id);
    assert_ne!(integrity.connector_transaction_id, TARGET_REFUND_PAY_REF);
}

#[test]
fn webhook_status_mapping_keeps_unknown_and_pending_non_terminal() {
    for (success_code, expected_status, expected_event) in [
        (
            Some("0"),
            AttemptStatus::Charged,
            EventType::PaymentIntentSuccess,
        ),
        (
            Some("1"),
            AttemptStatus::Failure,
            EventType::PaymentIntentFailure,
        ),
        (
            Some("2"),
            AttemptStatus::Pending,
            EventType::IncomingWebhookEventUnspecified,
        ),
        (
            Some("future"),
            AttemptStatus::Pending,
            EventType::IncomingWebhookEventUnspecified,
        ),
        (
            None,
            AttemptStatus::Pending,
            EventType::IncomingWebhookEventUnspecified,
        ),
    ] {
        let body = AsiapayWebhookBody {
            success_code: success_code.map(str::to_string),
            ..Default::default()
        };
        assert_eq!(map_asiapay_payment_webhook_status(&body), expected_status);
        assert_eq!(map_asiapay_webhook_event_type(&body), expected_event);
    }
}

#[test]
fn webhook_hash_matches_documented_signing_string_for_both_algorithms() {
    for (algorithm, expected) in [
        (
            AsiapaySecureHashAlgorithm::Sha1,
            "5c6895e0dcecfb0c94135fa399b4e40b8fc8b0e2",
        ),
        (
            AsiapaySecureHashAlgorithm::Sha256,
            "232a11335f11d0b8eb4c002774235ebc5cce82a439f69232ed7066482bbf7a1f",
        ),
    ] {
        let hash =
            compute_asiapay_webhook_secure_hash(&webhook_body(), "test-hash-secret", algorithm)
                .expect("complete webhook body must be signable");
        assert_eq!(hash, expected);
    }

    let mut incomplete = webhook_body();
    incomplete.payer_auth = None;
    assert!(compute_asiapay_webhook_secure_hash(
        &incomplete,
        "test-hash-secret",
        AsiapaySecureHashAlgorithm::Sha256,
    )
    .is_err());
}

#[test]
fn webhook_verification_normalizes_hash_case_and_rejects_mismatch() {
    let hash = compute_asiapay_webhook_secure_hash(
        &webhook_body(),
        "test-hash-secret",
        AsiapaySecureHashAlgorithm::Sha256,
    )
    .expect("complete webhook body must be signable");
    let connector = Asiapay::<DefaultPCIHolder>::new();

    let verification = connector
        .verify_webhook_source(
            webhook_request(&hash.to_ascii_uppercase()),
            None,
            Some(connector_config(AsiapaySecureHashAlgorithm::Sha256)),
        )
        .expect("complete webhook with correct credentials must verify");
    assert!(
        verification,
        "uppercase hexadecimal must normalize before comparison"
    );

    let rejected = connector
        .verify_webhook_source(
            webhook_request(&"0".repeat(64)),
            None,
            Some(connector_config(AsiapaySecureHashAlgorithm::Sha256)),
        )
        .expect("a well-formed but incorrect hash must return a verification result");
    assert!(!rejected);
}

#[test]
fn payment_webhook_keeps_pay_ref_and_order_ref_separate() {
    let hash = compute_asiapay_webhook_secure_hash(
        &webhook_body(),
        "test-hash-secret",
        AsiapaySecureHashAlgorithm::Sha256,
    )
    .expect("complete webhook body must be signable");
    let response = Asiapay::<DefaultPCIHolder>::new()
        .process_payment_webhook(webhook_request(&hash), None, None, None)
        .expect("valid webhook body must produce payment details");

    assert!(matches!(
        response.resource_id,
        Some(ResponseId::ConnectorTransactionId(ref id)) if id == "test-pay-ref"
    ));
    assert_eq!(
        response.connector_response_reference_id.as_deref(),
        Some("test-order")
    );
    assert_eq!(
        response.connector_request_reference_id.as_deref(),
        Some("test-order")
    );
}

#[test]
fn merchant_api_rejects_html_without_rejecting_urlencoded_data() {
    let html = bytes::Bytes::from_static(b"  \n<html><body>synthetic error</body></html>");
    assert!(super::preprocess_merchant_api_response(html, 200).is_err());

    let form = bytes::Bytes::from_static(b"resultCode=0&orderStatus=Accepted");
    let parsed = super::preprocess_merchant_api_response(form, 200)
        .expect("valid Merchant API form data must still be converted");
    let parsed: serde_json::Value =
        serde_json::from_slice(&parsed).expect("Merchant API conversion must produce JSON");
    assert_eq!(
        parsed.get("resultCode").and_then(|value| value.as_str()),
        Some("0")
    );
    assert_eq!(
        parsed.get("orderStatus").and_then(|value| value.as_str()),
        Some("Accepted")
    );
}

#[test]
fn redirect_decodes_and_propagates_order_ref_for_psync() {
    for (query, expected) in [
        ("ignored=value&Ref=A%2FB", "A/B"),
        ("Ref=A+B", "A B"),
        ("Ref=order%20with%20%25%26", "order with %&"),
    ] {
        let response = super::redirect_details_from_query_params(Some(query));
        assert!(
            response.resource_id.is_none(),
            "an unsigned Ref callback is a merchant orderRef, not a gateway PayRef"
        );
        assert_eq!(
            response.connector_response_reference_id.as_deref(),
            Some(expected)
        );
        assert!(response.status.is_none());
        assert!(response.response_money.is_none());
    }
}
