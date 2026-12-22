#![allow(clippy::expect_used)]

use common_utils::crypto::{HmacSha256, SignMessage};
use domain_types::{
    connector_types::{
        PaymentFlowData, PaymentsResponseData, PaymentsSyncData, RefundFlowData, RefundSyncData,
        RefundsResponseData,
    },
    payment_method_data::{CardRedirectData, DefaultPCIHolder},
    router_data::ConnectorSpecificConfig,
    router_data_v2::RouterDataV2,
};
use hyperswitch_masking::{Maskable, Secret};

use super::{transformers::EronPaymentMethod, Eron};

const API_KEY: &str = "merchant-api-key";
const READ_ONLY_KEY: &str = "read-only-key";
const API_SECRET: &str = "api-secret";

fn config() -> ConnectorSpecificConfig {
    ConnectorSpecificConfig::Eron {
        api_key: Secret::new(API_KEY.to_owned()),
        key1: Secret::new(READ_ONLY_KEY.to_owned()),
        api_secret: Secret::new(API_SECRET.to_owned()),
        base_url: None,
    }
}

fn payment_flow() -> PaymentFlowData {
    PaymentFlowData {
        merchant_id: Default::default(),
        customer_id: None,
        connector_customer: None,
        payment_id: Default::default(),
        attempt_id: Default::default(),
        status: common_enums::AttemptStatus::Pending,
        payment_method: common_enums::PaymentMethod::CardRedirect,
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
        connector_request_reference_id: Default::default(),
        test_mode: None,
        connector_http_status_code: None,
        connector_response_headers: None,
        external_latency: None,
        connectors: domain_types::types::Connectors::default().into(),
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

fn refund_flow() -> RefundFlowData {
    RefundFlowData {
        merchant_id: Default::default(),
        status: common_enums::RefundStatus::Pending,
        refund_id: None,
        connectors: domain_types::types::Connectors::default().into(),
        connector_request_reference_id: Default::default(),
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

fn header(headers: &[(String, Maskable<String>)], name: &str) -> String {
    headers
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.clone().into_inner())
        .expect("header present")
}

/// A status GET carries no body, so the signature covers `X-Date || X-Login`.
fn assert_status_headers_use_api_key(headers: &[(String, Maskable<String>)]) {
    assert_eq!(header(headers, "X-Login"), API_KEY);
    let x_date = header(headers, "X-Date");
    let signature = HmacSha256
        .sign_message(
            API_SECRET.as_bytes(),
            format!("{x_date}{API_KEY}").as_bytes(),
        )
        .expect("sign");
    assert_eq!(
        header(headers, "Authorization"),
        format!("ERON {}", hex::encode(signature))
    );
}

#[test]
fn status_calls_send_api_key_as_x_login() {
    let connector = Eron::<DefaultPCIHolder>::new();

    let psync: RouterDataV2<_, PaymentFlowData, PaymentsSyncData, PaymentsResponseData> =
        RouterDataV2 {
            flow: std::marker::PhantomData::<domain_types::connector_flow::PSync>,
            resource_common_data: payment_flow(),
            connector_config: config(),
            request: PaymentsSyncData::default(),
            response: Err(Default::default()),
        };
    assert_status_headers_use_api_key(&connector.build_headers(&psync).expect("PSync headers"));

    let rsync: RouterDataV2<_, RefundFlowData, RefundSyncData, RefundsResponseData> =
        RouterDataV2 {
            flow: std::marker::PhantomData::<domain_types::connector_flow::RSync>,
            resource_common_data: refund_flow(),
            connector_config: config(),
            request: RefundSyncData::default(),
            response: Err(Default::default()),
        };
    assert_status_headers_use_api_key(&connector.build_headers(&rsync).expect("RSync headers"));
}

#[test]
fn card_redirect_markers_resolve_to_webpay() {
    // Hyperswitch sends WebPay as the generic `CardRedirect {}` marker.
    for data in [
        CardRedirectData::Webpay {},
        CardRedirectData::CardRedirect {},
    ] {
        let method = EronPaymentMethod::try_from(&data).expect("resolves to WebPay");
        assert_eq!(method, EronPaymentMethod::Webpay);
        assert_eq!(method.code(), "WP");
    }
}

#[test]
fn other_card_redirects_are_rejected() {
    for data in [
        CardRedirectData::Knet {},
        CardRedirectData::Benefit {},
        CardRedirectData::MomoAtm {},
    ] {
        assert!(EronPaymentMethod::try_from(&data).is_err());
    }
}

#[test]
fn deposit_notification_triggers_psync() {
    use domain_types::connector_types::{
        EventType, HttpMethod, RequestDetails, ResponseId, WebhookResourceReference,
    };
    use interfaces::webhooks::IncomingWebhook;

    let connector = Eron::<DefaultPCIHolder>::new();
    let request = RequestDetails {
        method: HttpMethod::Post,
        uri: None,
        headers: Default::default(),
        body: br#"{"deposit_id": 301791492}"#.to_vec(),
        query_params: None,
    };

    // Unverified on purpose, so the caller PSyncs for the status.
    assert!(!connector
        .verify_webhook_source(request.clone(), None, Some(config()))
        .expect("verify"));
    assert_eq!(
        connector
            .get_event_type(request.clone())
            .expect("event type"),
        EventType::PaymentIntentProcessing
    );
    assert!(matches!(
        connector
            .get_webhook_event_reference(request.clone())
            .expect("reference"),
        Some(WebhookResourceReference::Payment(reference))
            if reference.connector_transaction_id.as_deref() == Some("301791492")
    ));
    let details = connector
        .process_payment_webhook(request, None, Some(config()), None)
        .expect("details");
    assert_eq!(details.status, common_enums::AttemptStatus::Unspecified);
    assert!(matches!(
        details.resource_id,
        Some(ResponseId::ConnectorTransactionId(id)) if id == "301791492"
    ));
}

#[test]
fn webpay_refunds_are_rejected_locally() {
    use domain_types::{connector_types::RefundsData, payment_method_data::PaymentMethodData};
    use interfaces::connector_integration_v2::ConnectorIntegrationV2;

    let refund: RouterDataV2<_, RefundFlowData, RefundsData, RefundsResponseData> = RouterDataV2 {
        flow: std::marker::PhantomData::<domain_types::connector_flow::Refund>,
        resource_common_data: refund_flow(),
        connector_config: config(),
        request: RefundsData {
            connector_transaction_id: "301791756".to_owned(),
            payment_method_data: Some(PaymentMethodData::CardRedirect(
                CardRedirectData::CardRedirect {},
            )),
            ..Default::default()
        },
        response: Err(Default::default()),
    };
    // Eron supports no refunds for Chile payment methods, WebPay included.
    let error = Eron::<DefaultPCIHolder>::new()
        .get_request_body(&refund)
        .expect_err("WebPay refund must be rejected");
    assert!(format!("{error:?}").contains("WebPay"));
}
