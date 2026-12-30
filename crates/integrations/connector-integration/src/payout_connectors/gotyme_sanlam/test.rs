#![allow(clippy::expect_used)]

use std::{marker::PhantomData, sync::Arc};

use common_enums::{BankNames, Currency};
use common_utils::types::Money;
use domain_types::{
    connector_flow::{PayoutGet, PayoutTransfer},
    payment_method_data::DefaultPCIHolder,
    payouts::{
        payout_method_data::{
            Bank, PayoutMethodData, PayshapBankTransfer, PayshapProxyBankTransfer,
        },
        payouts_types::{
            PayoutFlowData, PayoutGetRequest, PayoutGetResponse, PayoutTransferRequest,
            PayoutTransferResponse,
        },
    },
    router_data::{ConnectorSpecificConfig, ErrorResponse},
    router_data_v2::RouterDataV2,
    types::{ConnectorParams, Connectors},
};
use hyperswitch_masking::Secret;
use interfaces::connector_integration_v2::{
    BoxedConnectorIntegrationV2, ConnectorIntegrationAnyV2,
};
use serde_json::{json, Value};

use super::GotymeSanlamPayouts;

const BASE_URL: &str = "https://gotyme-sanlam.example.com";
const API_KEY: &str = "test-api-key";
const PROFILE_ID: &str = "profile-123";
const MERCHANT_ID: &str = "merchant-456";
const CONNECTOR_ID: &str = "connector-789";
const IDEMPOTENCY_KEY: &str = "payout-idempotency-key";

fn connector_config() -> ConnectorSpecificConfig {
    ConnectorSpecificConfig::GotymeSanlam {
        api_key: Secret::new(API_KEY.to_string()),
        profile_id: PROFILE_ID.to_string(),
        merchant_id: MERCHANT_ID.to_string(),
        connector_id: CONNECTOR_ID.to_string(),
        base_url: None,
    }
}

fn flow_data() -> PayoutFlowData {
    PayoutFlowData {
        merchant_id: common_utils::id_type::MerchantId::default(),
        payout_id: "payout-123".to_string(),
        connectors: Arc::new(Connectors {
            gotyme_sanlam: ConnectorParams {
                base_url: BASE_URL.to_string(),
                ..Default::default()
            },
            ..Default::default()
        }),
        connector_request_reference_id: "payout-123".to_string(),
        raw_connector_response: None,
        typed_connector_response: None,
        connector_response_headers: None,
        raw_connector_request: None,
        typed_connector_request: None,
        access_token: None,
        test_mode: None,
        description: Some("test payout".to_string()),
        merchant_request_id: Some(IDEMPOTENCY_KEY.to_string()),
        vault_headers: None,
    }
}

fn wire_body(request: &common_utils::request::Request) -> Value {
    let (body, _) = request
        .body
        .as_ref()
        .expect("request must contain a body")
        .get_body_bytes()
        .expect("request body must serialize");

    serde_json::from_slice(&body.expect("JSON request must contain bytes"))
        .expect("request body must be valid JSON")
}

fn assert_request_metadata(request: &common_utils::request::Request) {
    assert_eq!(request.url, format!("{BASE_URL}/invoke/{MERCHANT_ID}"));
    assert_eq!(request.method, common_utils::request::Method::Post);
    assert_eq!(
        request
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("Content-Type"))
            .map(|(_, value)| value.clone().into_inner()),
        Some("application/json".to_string())
    );
    assert_eq!(
        request
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("X-Api-Key"))
            .map(|(_, value)| value.clone().into_inner()),
        Some(API_KEY.to_string())
    );
}

fn payout_transfer_router_data(
    payout_method_data: PayoutMethodData<DefaultPCIHolder>,
) -> RouterDataV2<
    PayoutTransfer,
    PayoutFlowData,
    PayoutTransferRequest<DefaultPCIHolder>,
    PayoutTransferResponse,
> {
    RouterDataV2 {
        flow: PhantomData::<PayoutTransfer>,
        resource_common_data: flow_data(),
        connector_config: connector_config(),
        request: PayoutTransferRequest {
            merchant_payout_id: Some("payout-123".to_string()),
            connector_quote_id: None,
            connector_payout_id: None,
            money: serde_json::from_value::<Money>(json!({
                "amount": 12_345,
                "currency": Currency::ZAR,
            }))
            .expect("valid money fixture"),
            destination_currency: Currency::ZAR,
            priority: None,
            connector_payout_method_id: None,
            webhook_url: None,
            payout_method_data: Some(payout_method_data),
            address: None,
            source_bank_data: None,
            customer: None,
            connector_eligibility_reference_id: None,
            payout_connector_metadata: None,
            billing_descriptor: None,
            funds_transfer_type: None,
            purpose: None,
            vendor_account_details: None,
        },
        response: Err(ErrorResponse::default()),
    }
}

#[test]
fn payout_transfer_request_serialization() {
    let test_cases = [
        (
            PayoutMethodData::Bank(Bank::Payshap(PayshapBankTransfer {
                bank_account_number: Secret::new("1234567890".to_string()),
                account_holder_name: Some(Secret::new("Test Recipient".to_string())),
                bank_name: Some(BankNames::Absa),
            })),
            json!({
                "profileId": PROFILE_ID,
                "connectorId": CONNECTOR_ID,
                "connectorType": "PAYOUT",
                "flow": "payoutCreate",
                "payload": {
                    "accountName": "Test Recipient",
                    "accountNumber": "1234567890",
                    "bankName": "absa",
                    "amount": "123.45",
                    "idempotencyKey": IDEMPOTENCY_KEY,
                    "description": "test payout"
                }
            }),
        ),
        (
            PayoutMethodData::Bank(Bank::PayshapProxy(PayshapProxyBankTransfer {
                cellphone: Some(Secret::new("+27821234567".to_string())),
                shap_id: Some(Secret::new("recipient@shap".to_string())),
            })),
            json!({
                "profileId": PROFILE_ID,
                "connectorId": CONNECTOR_ID,
                "connectorType": "PAYOUT",
                "flow": "payoutCreate",
                "payload": {
                    "saId": "recipient@shap",
                    "amount": "123.45",
                    "idempotencyKey": IDEMPOTENCY_KEY,
                    "description": "test payout"
                }
            }),
        ),
    ];
    let connector = GotymeSanlamPayouts::<DefaultPCIHolder>::new();
    let integration: BoxedConnectorIntegrationV2<
        '_,
        PayoutTransfer,
        PayoutFlowData,
        PayoutTransferRequest<DefaultPCIHolder>,
        PayoutTransferResponse,
    > = connector.get_connector_integration_v2();

    for (payout_method_data, expected_body) in test_cases {
        let router_data = payout_transfer_router_data(payout_method_data);
        let request = integration
            .build_request_v2(&router_data)
            .expect("payout transfer request must build")
            .expect("payout transfer must produce an HTTP request");

        assert_request_metadata(&request);
        assert_eq!(wire_body(&request), expected_body);
    }
}

#[test]
fn payout_get_request_serialization() {
    let router_data = RouterDataV2 {
        flow: PhantomData::<PayoutGet>,
        resource_common_data: flow_data(),
        connector_config: connector_config(),
        request: PayoutGetRequest {
            merchant_payout_id: Some("payout-123".to_string()),
            connector_payout_id: Some("processor-payout-123".to_string()),
            customer: None,
            source_bank_data: None,
            payout_method_type: None,
        },
        response: Err(ErrorResponse::default()),
    };
    let connector = GotymeSanlamPayouts::<DefaultPCIHolder>::new();
    let integration: BoxedConnectorIntegrationV2<
        '_,
        PayoutGet,
        PayoutFlowData,
        PayoutGetRequest,
        PayoutGetResponse,
    > = connector.get_connector_integration_v2();

    let request = integration
        .build_request_v2(&router_data)
        .expect("payout get request must build")
        .expect("payout get must produce an HTTP request");

    assert_request_metadata(&request);
    assert_eq!(
        wire_body(&request),
        json!({
            "profileId": PROFILE_ID,
            "connectorId": CONNECTOR_ID,
            "connectorType": "PAYOUT",
            "flow": "payoutSync",
            "payload": {
                "idempotencyKey": IDEMPOTENCY_KEY
            }
        })
    );
}
