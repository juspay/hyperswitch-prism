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
        AsiapayRSyncRecord, AsiapayRSyncResponse, AsiapayRefundResponse, AsiapayWebhookBody,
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
        resource_common_data: refund_flow_data(),
        connector_config: connector_config(AsiapaySecureHashAlgorithm::Sha256),
        request: RefundSyncData {
            connector_transaction_id: "test-pay-ref".to_string(),
            connector_refund_id: "test-pay-ref".to_string(),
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
            refund_id: "test-refund".to_string(),
            connector_transaction_id: "test-pay-ref".to_string(),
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

fn rsync_result(status: AsiapayOrderStatus, err_msg: &str) -> RSyncRouterData {
    let response = AsiapayRSyncResponse {
        record: Some(AsiapayRSyncRecord {
            order_status: Some(status),
            err_msg: Some(err_msg.to_string()),
            pay_ref: Some("test-pay-ref".to_string()),
            ..Default::default()
        }),
    };
    RSyncRouterData::try_from(ResponseRouterData {
        response,
        router_data: rsync_router_data(),
        http_code: 200,
    })
    .expect("RSync response transformation must not become a hard error")
}

fn refund_result(status: AsiapayOrderStatus, result_code: Option<&str>) -> RefundRouterData {
    let response = AsiapayRefundResponse {
        result_code: result_code.map(str::to_string),
        order_status: Some(status),
        order_ref: Some("test-order".to_string()),
        pay_ref: Some("test-pay-ref".to_string()),
        amt: Some(
            serde_json::from_value(json!("2.50")).expect("test refund amount must construct"),
        ),
        cur: Some("840".to_string()),
        err_msg: None,
    };
    RefundRouterData::try_from(ResponseRouterData {
        response,
        router_data: refund_router_data(),
        http_code: 200,
    })
    .expect("Refund response transformation must not become a hard error")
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
fn rsync_response_unpacks_record_envelope() {
    let response: AsiapayRSyncResponse =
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

    let result = rsync_result(AsiapayOrderStatus::Accepted, "Query Successfully");
    assert_eq!(result.resource_common_data.status, RefundStatus::Pending);
    let response = result.response.expect("Accepted is pending for RSync");
    assert_eq!(response.refund_status, RefundStatus::Pending);
    assert_eq!(response.connector_refund_id, "test-pay-ref");
}

#[test]
fn rsync_empty_records_returns_pending_error_response() {
    let response: AsiapayRSyncResponse =
        quick_xml::de::from_str(EMPTY_QUERY_XML).expect("empty records is valid XML");
    assert!(response.record.is_none());

    let result = RSyncRouterData::try_from(ResponseRouterData {
        response,
        router_data: rsync_router_data(),
        http_code: 200,
    })
    .expect("empty records must remain an in-band result");
    assert_eq!(result.resource_common_data.status, RefundStatus::Pending);
    let error = result
        .response
        .expect_err("an empty RSync envelope must produce ErrorResponse");
    assert_eq!(error.message, "AsiaPay returned an empty sync response");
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
fn refund_status_mapping_is_pending_safe_and_handles_reversals() {
    for (status, result_code, expected) in [
        (
            AsiapayOrderStatus::Refunded,
            Some("0"),
            RefundStatus::Success,
        ),
        (
            AsiapayOrderStatus::PartialRefunded,
            Some("0"),
            RefundStatus::Success,
        ),
        (
            AsiapayOrderStatus::AcceptedAdj,
            Some("0"),
            RefundStatus::Success,
        ),
        (AsiapayOrderStatus::Voided, Some("0"), RefundStatus::Success),
        (
            AsiapayOrderStatus::ReversalAuth,
            Some("0"),
            RefundStatus::Success,
        ),
        (
            AsiapayOrderStatus::RequestRefund,
            Some("0"),
            RefundStatus::Pending,
        ),
        (
            AsiapayOrderStatus::Unknown,
            Some("0"),
            RefundStatus::Pending,
        ),
        (AsiapayOrderStatus::Refunded, None, RefundStatus::Pending),
        (AsiapayOrderStatus::Rejected, None, RefundStatus::Failure),
    ] {
        let result = refund_result(status, result_code);
        assert_eq!(result.resource_common_data.status, expected);
        if expected == RefundStatus::Failure {
            let error = result
                .response
                .expect_err("Rejected refund must be an error");
            assert!(matches!(
                error.attempt_status,
                Some(FlowStatus::Refund(RefundStatus::Failure))
            ));
        } else {
            assert_eq!(
                result
                    .response
                    .expect("refund remains non-terminal")
                    .refund_status,
                expected
            );
        }
    }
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
