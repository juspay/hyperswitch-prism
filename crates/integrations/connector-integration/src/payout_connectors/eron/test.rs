#![allow(clippy::expect_used)]

use std::{collections::HashMap, sync::Arc};

use common_enums::{BankType, CountryAlpha2, Currency, PayoutStatus};
use domain_types::{
    connector_flow::PayoutEligibility,
    connector_types::{
        ConnectorEnum, ConnectorVariant, EventType, PayoutConnectorEnum, RequestDetails,
        WebhookResourceReference,
    },
    payment_address::{Address, AddressDetails},
    payment_method_data::DefaultPCIHolder,
    payouts::payouts_types::{PayoutEligibilityRequest, PayoutEligibilityResponse},
    payouts::{
        payout_method_data::{Bank, PayoutMethodData, TesBankTransfer},
        payouts_types::{PayoutAddress, PayoutCustomer},
    },
    router_data::FlowStatus,
    types::ConnectorParams,
    utils::ForeignTryFrom,
};
use hyperswitch_masking::Secret;
use interfaces::webhooks::IncomingWebhook;
use serde_json::{json, Value};

use super::*;

type Transfer =
    RouterDataV2<PayoutTransfer, PayoutFlowData, PayoutTransferRequest, PayoutTransferResponse>;
type Get = RouterDataV2<PayoutGet, PayoutFlowData, PayoutGetRequest, PayoutGetResponse>;
type Eligibility = RouterDataV2<
    PayoutEligibility,
    PayoutFlowData,
    PayoutEligibilityRequest,
    PayoutEligibilityResponse,
>;

fn connector() -> &'static EronPayouts<DefaultPCIHolder> {
    EronPayouts::new()
}
fn config() -> ConnectorSpecificConfig {
    ConnectorSpecificConfig::Eron {
        api_key: Secret::new("login".into()),
        key1: Secret::new("passphrase".into()),
        api_secret: Secret::new("secret".into()),
        base_url: None,
    }
}
fn common() -> PayoutFlowData {
    PayoutFlowData {
        merchant_id: Default::default(),
        payout_id: "payout_123".into(),
        connectors: Arc::new(Connectors {
            eron: ConnectorParams {
                base_url: "https://api-stg.eroninternational.com/".into(),
                ..Default::default()
            },
            ..Default::default()
        }),
        connector_request_reference_id: "attempt_456".into(),
        raw_connector_response: None,
        typed_connector_response: None,
        connector_response_headers: None,
        raw_connector_request: None,
        typed_connector_request: None,
        access_token: None,
        test_mode: Some(true),
        description: None,
        merchant_request_id: Some("payout_123_1".into()),
        vault_headers: None,
    }
}
fn tes() -> TesBankTransfer {
    TesBankTransfer {
        bank_code: Some("001".into()),
        bank_account_number: Secret::new("0056687456".into()),
        tax_id: Some(Secret::new("56765869".into())),
        account_holder_name: Some(Secret::new("José Prueba".into())),
        bank_account_type: Some(BankType::Checking),
    }
}
fn money(amount: i64, currency: Currency) -> common_utils::types::Money {
    serde_json::from_value(json!({"amount": amount, "currency": currency})).expect("money fixture")
}
fn transfer() -> Transfer {
    RouterDataV2 {
        flow: PhantomData,
        resource_common_data: common(),
        connector_config: config(),
        response: Err(ErrorResponse::default()),
        request: PayoutTransferRequest {
            merchant_payout_id: Some("payout_123".into()),
            connector_quote_id: None,
            connector_payout_id: None,
            money: money(12345, Currency::CLP),
            destination_currency: Currency::CLP,
            priority: None,
            connector_payout_method_id: None,
            webhook_url: Some("https://merchant.example/eron".into()),
            payout_method_data: Some(PayoutMethodData::Bank(Bank::Tes(tes()))),
            address: Some(PayoutAddress {
                shipping_address: None,
                billing_address: Some(Address {
                    address: Some(AddressDetails {
                        country: Some(CountryAlpha2::CL),
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
            }),
            source_bank_data: None,
            customer: Some(PayoutCustomer {
                name: Some("José Prueba".into()),
                email: None,
                merchant_customer_id: Some("cus_123".into()),
                connector_customer_id: None,
                phone_number: None,
                phone_country_code: None,
                date_of_birth: None,
            }),
            connector_eligibility_reference_id: None,
            payout_connector_metadata: None,
            billing_descriptor: None,
            funds_transfer_type: None,
            purpose: None,
            vendor_account_details: None,
        },
    }
}
fn get(provider_id: Option<&str>) -> Get {
    RouterDataV2 {
        flow: PhantomData,
        resource_common_data: common(),
        connector_config: config(),
        response: Err(ErrorResponse::default()),
        request: PayoutGetRequest {
            merchant_payout_id: Some("payout_123".into()),
            connector_payout_id: provider_id.map(str::to_owned),
            customer: None,
            source_bank_data: None,
            payout_method_type: None,
        },
    }
}
fn eligibility() -> Eligibility {
    let request = transfer().request;
    RouterDataV2 {
        flow: PhantomData,
        resource_common_data: common(),
        connector_config: config(),
        response: Err(ErrorResponse::default()),
        request: PayoutEligibilityRequest {
            merchant_payout_id: request.merchant_payout_id,
            money: request.money,
            destination_currency: request.destination_currency,
            payout_method_data: request.payout_method_data,
            source_bank_data: None,
            customer: request.customer,
            address: None,
        },
    }
}
fn response(status: u16, body: Value) -> Response {
    Response {
        headers: None,
        response: body.to_string().into(),
        status_code: status,
    }
}
fn body(request: &Request) -> Vec<u8> {
    request
        .body
        .as_ref()
        .expect("body")
        .get_body_bytes()
        .expect("wire bytes")
        .0
        .expect("bytes")
}
fn header(request: &Request, name: &str) -> String {
    request
        .headers
        .iter()
        .find(|(key, _)| key == name)
        .expect("header")
        .1
        .clone()
        .into_inner()
}

#[test]
fn transfer_signs_exact_wire_bytes_and_masks_sensitive_fields() {
    let request = connector()
        .build_request_v2(&transfer())
        .expect("build")
        .expect("HTTP request");
    let bytes = body(&request);
    let value: Value = serde_json::from_slice(&bytes).expect("JSON");
    assert_eq!(request.method, Method::Post);
    assert_eq!(
        request.url,
        "https://api-stg.eroninternational.com/v3/cashout"
    );
    assert_eq!(value.get("amount"), Some(&json!(12345)));
    assert_eq!(value.get("bank_code"), Some(&json!("001")));
    assert_eq!(value.get("country"), Some(&json!("CL")));
    assert_eq!(value.get("currency"), Some(&json!("CLP")));
    assert!(value.get("bank_branch").is_none());
    assert_eq!(value.get("bank_account"), Some(&json!("0056687456")));
    assert_eq!(value.get("external_id"), Some(&json!("payout_123_1")));
    assert_eq!(value.get("beneficiary_name"), Some(&json!("José Prueba")));
    let expected = hex::encode(
        ring::hmac::sign(
            &ring::hmac::Key::new(ring::hmac::HMAC_SHA256, b"secret"),
            &bytes,
        )
        .as_ref(),
    );
    assert_eq!(header(&request, "Payload-Signature"), expected);
    assert!(request.headers.iter().any(|(k, _)| k == "User-Agent"));
    let masked = request
        .typed_connector_request_value
        .expect("masked typed request")
        .to_string();
    for sensitive in [
        "passphrase",
        "56765869",
        "0056687456",
        "José",
        "merchant.example",
    ] {
        assert!(
            !masked.contains(sensitive),
            "typed request leaked a sensitive field"
        );
    }
    // Exact CLP units even above f64's exact integer range.
    let mut data = transfer();
    data.request.money = money(9_007_199_254_740_993, Currency::CLP);
    let bytes = body(
        &connector()
            .build_request_v2(&data)
            .expect("build")
            .expect("request"),
    );
    assert!(String::from_utf8(bytes)
        .expect("UTF8")
        .contains("9007199254740993"));
}

#[test]
fn transfer_validates_amount_and_prevents_resubmitting_a_known_cashout() {
    let mut data = transfer();
    data.request.webhook_url = Some("https://example.com:8443/callback".into());
    assert!(connector().build_request_v2(&data).is_ok());
    for amount in [0, -1] {
        let mut data = transfer();
        data.request.money = money(amount, Currency::CLP);
        assert!(connector().build_request_v2(&data).is_err());
    }
    let mut data = transfer();
    data.request.connector_payout_id = Some("123".into());
    assert!(connector().build_request_v2(&data).is_err());
}

#[test]
fn transfer_ignores_unused_fields_and_does_not_require_customer_identity() {
    let expected = body(
        &connector()
            .build_request_v2(&transfer())
            .expect("build")
            .expect("request"),
    );
    let mut data = transfer();
    data.request.customer = None;
    data.request.connector_quote_id = Some("quote".into());
    data.request.source_bank_data = Some(Bank::Tes(tes()));
    data.request.connector_payout_method_id = Some("provider_token".into());
    data.request.purpose = Some(domain_types::payouts::payouts_types::PayoutPurpose::Income);
    data.request.funds_transfer_type =
        Some(domain_types::payouts::payouts_types::PayoutFundsTransferType::FundsDisbursement);
    data.request.vendor_account_details = Some(Default::default());
    for priority in [
        common_enums::PayoutPriority::Instant,
        common_enums::PayoutPriority::Fast,
        common_enums::PayoutPriority::Regular,
        common_enums::PayoutPriority::Wire,
        common_enums::PayoutPriority::CrossBorder,
    ] {
        data.request.priority = Some(priority);
        let request = connector()
            .build_request_v2(&data)
            .expect("unused fields accepted")
            .expect("request");
        assert_eq!(body(&request), expected);
    }
    let mut data = transfer();
    data.request
        .customer
        .as_mut()
        .expect("customer fixture")
        .merchant_customer_id = None;
    let request = connector()
        .build_request_v2(&data)
        .expect("customer ID is not required")
        .expect("request");
    assert_eq!(body(&request), expected);
}

#[test]
fn tes_validation_covers_accounts_documents_types_and_required_fields() {
    use transformers::EronBeneficiary;
    for account in [
        "12345",
        "12345678901234567",
        "12345X",
        "12-3456",
        "１２３４５６",
    ] {
        let mut method = tes();
        method.bank_account_number = Secret::new(account.into());
        assert!(EronBeneficiary::try_from(&method).is_err());
    }
    for account in ["123456", "0000123456789012"] {
        let mut method = tes();
        method.bank_account_number = Secret::new(account.into());
        assert!(EronBeneficiary::try_from(&method).is_ok());
    }
    for tax_id in [
        "1234567",
        "1234567890",
        "12.345.678-9",
        "ABC12345",
        "",
        "56765869",
        "12345678K",
        "1234567k",
    ] {
        let mut method = tes();
        method.tax_id = Some(Secret::new(tax_id.into()));
        let beneficiary = EronBeneficiary::try_from(&method).expect("document passed to Eron");
        assert_eq!(beneficiary.document.peek(), tax_id);
    }
    for code in ["1", "000", "ABC", "10000", ""] {
        let mut method = tes();
        method.bank_code = Some(code.into());
        assert!(EronBeneficiary::try_from(&method).is_err());
    }
    for (account_type, expected) in [
        (BankType::Checking, "C"),
        (BankType::Current, "C"),
        (BankType::Savings, "S"),
        (BankType::Salary, "V"),
    ] {
        let mut method = tes();
        method.bank_account_type = Some(account_type);
        assert_eq!(
            serde_json::to_value(
                EronBeneficiary::try_from(&method)
                    .expect("supported type")
                    .account_type
            )
            .expect("account type JSON"),
            expected
        );
    }
    for field in [
        "bank_code",
        "tax_id",
        "bank_account_type",
        "account_holder_name",
    ] {
        let mut method = tes();
        match field {
            "bank_code" => method.bank_code = None,
            "tax_id" => method.tax_id = None,
            "bank_account_type" => method.bank_account_type = None,
            _ => method.account_holder_name = None,
        }
        assert!(
            EronBeneficiary::try_from(&method).is_err(),
            "missing {field}"
        );
    }
    let mut method = tes();
    method.account_holder_name = Some(Secret::new(" ".into()));
    assert!(EronBeneficiary::try_from(&method).is_err());
    method.account_holder_name = Some(Secret::new("x".repeat(101)));
    assert!(EronBeneficiary::try_from(&method).is_err());
    let pix: PayoutMethodData = PayoutMethodData::Bank(Bank::Pix(Default::default()));
    assert!(EronBeneficiary::try_from(&pix).is_err());
}

#[test]
fn create_is_pending_and_requires_a_valid_provider_id() {
    for id in [json!(8405147), json!("8405147")] {
        let data = connector()
            .handle_response_v2(&transfer(), None, response(200, json!({"cashout_id":id})))
            .expect("handle");
        let result = data.response.expect("accepted");
        assert_eq!(result.payout_status, PayoutStatus::Pending);
        assert_eq!(result.connector_payout_id.as_deref(), Some("8405147"));
    }
    for id in [json!(""), json!(0), json!("not-an-id")] {
        assert!(connector()
            .handle_response_v2(&transfer(), None, response(200, json!({"cashout_id":id})))
            .is_err());
    }
    let data = connector()
        .handle_response_v2(
            &transfer(),
            None,
            response(
                200,
                json!({"code":511,"message":"External ID already used"}),
            ),
        )
        .expect("handle");
    let error = data.response.expect_err("business error");
    assert_eq!(error.code, "511");
    assert_eq!(
        error.attempt_status,
        Some(FlowStatus::Payout(PayoutStatus::Pending))
    );
}

#[test]
fn sync_supports_external_reference_and_preserves_existing_provider_id() {
    let mut supported = get(Some("8405147"));
    supported.request.payout_method_type = Some(common_enums::PaymentMethodType::Tes);
    assert!(connector().build_request_v2(&supported).is_ok());
    supported.request.payout_method_type = Some(common_enums::PaymentMethodType::Pix);
    assert!(connector().build_request_v2(&supported).is_err());
    for (id, field, expected) in [
        (Some("8405147"), "cashout_id", json!(8405147)),
        (None, "external_id", json!("payout_123_1")),
    ] {
        let request = connector()
            .build_request_v2(&get(id))
            .expect("build")
            .expect("request");
        assert_eq!(
            request.url,
            "https://api-stg.eroninternational.com/v3/cashout/status"
        );
        let value: Value = serde_json::from_slice(&body(&request)).expect("JSON");
        assert_eq!(value.get(field), Some(&expected));
        let data = connector()
            .handle_response_v2(&get(id), None, response(200, json!({"cashout_status":1})))
            .expect("handle");
        assert_eq!(
            data.response
                .expect("success")
                .connector_payout_id
                .as_deref(),
            id
        );
    }
    assert!(connector().build_request_v2(&get(Some("invalid"))).is_err());
}

#[test]
fn sync_maps_every_status_and_reversal_without_assuming_success() {
    for (raw, expected) in [
        (0, PayoutStatus::Pending),
        (1, PayoutStatus::Success),
        (2, PayoutStatus::Cancelled),
        (3, PayoutStatus::Failure),
        (4, PayoutStatus::Pending),
        (5, PayoutStatus::Pending),
    ] {
        let data = connector().handle_response_v2(&get(Some("42")), None, response(200,json!({"cashout_status":raw,"rejection_code":800,"rejection_reason":"Invalid account"}))).expect("handle");
        match data.response {
            Ok(value) => assert_eq!(value.payout_status, expected),
            Err(error) => {
                assert_eq!(error.attempt_status, Some(FlowStatus::Payout(expected)));
                assert_eq!(error.connector_transaction_id.as_deref(), Some("42"));
            }
        }
    }
    for code in [json!(826), json!("826")] {
        let data = connector().handle_response_v2(&get(Some("42")), None, response(200,json!({"cashout_status":3,"rejection_code":code,"rejection_reason":"Withdrawal reversed"}))).expect("handle");
        assert_eq!(
            data.response
                .expect_err("reversal includes reason")
                .attempt_status,
            Some(FlowStatus::Payout(PayoutStatus::Reversed))
        );
    }
    for value in [
        json!({"cashout_status":99}),
        json!({"cashout_status":1,"rejection_code":826}),
        json!({}),
    ] {
        assert!(connector()
            .handle_response_v2(&get(None), None, response(200, value))
            .is_err());
    }
}

#[test]
fn sync_recovers_cashout_id_for_later_queries_and_terminal_errors() {
    for id in [json!(42), json!("42")] {
        for status in 0..=5 {
            let result = connector()
                .handle_response_v2(
                    &get(None),
                    None,
                    response(200, json!({"cashout_status": status, "cashout_id": id})),
                )
                .expect("status response");
            let connector_id = match result.response {
                Ok(value) => value.connector_payout_id,
                Err(error) => error.connector_transaction_id,
            };
            assert_eq!(connector_id.as_deref(), Some("42"));
            let request = connector()
                .build_request_v2(&get(connector_id.as_deref()))
                .expect("subsequent sync")
                .expect("request");
            let value: Value = serde_json::from_slice(&body(&request)).expect("JSON");
            assert_eq!(value.get("cashout_id"), Some(&json!(42)));
            assert!(value.get("external_id").is_none());
        }
        let result = connector()
            .handle_response_v2(
                &get(None),
                None,
                response(
                    200,
                    json!({"cashout_status": 3, "rejection_code": 826, "cashout_id": id}),
                ),
            )
            .expect("reversal response");
        let error = result.response.expect_err("reversed");
        assert_eq!(error.connector_transaction_id.as_deref(), Some("42"));
        assert_eq!(
            error.attempt_status,
            Some(FlowStatus::Payout(PayoutStatus::Reversed))
        );
    }
    for id in [json!(0), json!("invalid"), json!("-1")] {
        assert!(connector()
            .handle_response_v2(
                &get(None),
                None,
                response(200, json!({"cashout_status": 1, "cashout_id": id})),
            )
            .is_err());
    }
}

#[test]
fn unrecognized_http_errors_do_not_collide_with_business_declines() {
    for status in [401, 402] {
        for payload in ["<html>proxy error</html>", r#"{"message":"proxy error"}"#] {
            let error = <EronPayouts<DefaultPCIHolder> as ConnectorIntegrationV2<
                PayoutTransfer,
                PayoutFlowData,
                PayoutTransferRequest,
                PayoutTransferResponse,
            >>::get_error_response_v2(
                connector(),
                Response {
                    headers: None,
                    response: payload.into(),
                    status_code: status,
                },
                None,
                &config(),
            )
            .expect("HTTP error");
            assert_eq!(error.code, NO_ERROR_CODE);
            assert_eq!(error.message, NO_ERROR_MESSAGE);
            assert_eq!(error.status_code, status);
            assert_eq!(
                error.attempt_status,
                Some(FlowStatus::Payout(PayoutStatus::Pending))
            );
        }
        let error = <EronPayouts<DefaultPCIHolder> as ConnectorIntegrationV2<
            PayoutTransfer,
            PayoutFlowData,
            PayoutTransferRequest,
            PayoutTransferResponse,
        >>::get_error_response_v2(
            connector(),
            response(400, json!({"code": status})),
            None,
            &config(),
        )
        .expect("explicit provider decline");
        assert_eq!(
            error.attempt_status,
            Some(FlowStatus::Payout(PayoutStatus::Failure))
        );
    }
}

#[test]
fn chile_eligibility_is_unsupported_without_a_provider_request() {
    assert!(connector().build_request_v2(&eligibility()).is_err());
}

#[test]
fn errors_preserve_provider_codes_but_not_raw_untyped_bodies() {
    let error = connector().build_error_response(response(412,json!({"error":{"code":"300","message":"Invalid params","details":{"document":"sensitive-document"}}})),None,&config()).expect("error");
    assert_eq!(error.code, "300");
    assert_eq!(error.message, "Invalid params");
    assert!(!error
        .typed_connector_response
        .expect("typed")
        .contains("sensitive-document"));
    let error = connector()
        .build_error_response(
            Response {
                headers: None,
                response: "<html>sensitive-document</html>".into(),
                status_code: 502,
            },
            None,
            &config(),
        )
        .expect("gateway error");
    assert_eq!(error.attempt_status, None);
    assert_eq!(error.reason, None);
    assert!(!error.message.contains("sensitive-document"));
}

#[test]
fn only_definitive_submission_declines_mark_funds_movement_failed() {
    for (code, status, expected) in [
        ("300", 412, Some(FlowStatus::Payout(PayoutStatus::Failure))),
        ("502", 400, Some(FlowStatus::Payout(PayoutStatus::Failure))),
        ("504", 400, Some(FlowStatus::Payout(PayoutStatus::Failure))),
        ("511", 400, Some(FlowStatus::Payout(PayoutStatus::Pending))),
        ("537", 400, Some(FlowStatus::Payout(PayoutStatus::Pending))),
        ("703", 500, None),
        (
            "unknown",
            400,
            Some(FlowStatus::Payout(PayoutStatus::Pending)),
        ),
        ("502", 502, None),
    ] {
        let res = || response(status, json!({"code": code, "message": "provider error"}));
        let get_error = if status >= 500 {
            <EronPayouts<DefaultPCIHolder> as ConnectorIntegrationV2<
                PayoutGet,
                PayoutFlowData,
                PayoutGetRequest,
                PayoutGetResponse,
            >>::get_5xx_error_response(connector(), res(), None, &config())
        } else {
            <EronPayouts<DefaultPCIHolder> as ConnectorIntegrationV2<
                PayoutGet,
                PayoutFlowData,
                PayoutGetRequest,
                PayoutGetResponse,
            >>::get_error_response_v2(connector(), res(), None, &config())
        }
        .expect("read error");
        assert_eq!(
            get_error.attempt_status, None,
            "read errors never change state"
        );
        let error = if status >= 500 {
            <EronPayouts<DefaultPCIHolder> as ConnectorIntegrationV2<
                PayoutTransfer,
                PayoutFlowData,
                PayoutTransferRequest,
                PayoutTransferResponse,
            >>::get_5xx_error_response(connector(), res(), None, &config())
        } else {
            <EronPayouts<DefaultPCIHolder> as ConnectorIntegrationV2<
                PayoutTransfer,
                PayoutFlowData,
                PayoutTransferRequest,
                PayoutTransferResponse,
            >>::get_error_response_v2(connector(), res(), None, &config())
        }
        .expect("submission error");
        assert_eq!(error.attempt_status, expected, "submission code {code}");
        let mut data = transfer();
        data.response = Err(error);
        let wire = domain_types::payouts::types::generate_payout_transfer_response(data)
            .expect("normalize submission outcome");
        let expected_wire = match expected {
            Some(FlowStatus::Payout(PayoutStatus::Failure)) => {
                grpc_api_types::payouts::payout_enums::PayoutStatus::Failed
            }
            Some(FlowStatus::Payout(PayoutStatus::Pending)) => {
                grpc_api_types::payouts::payout_enums::PayoutStatus::Pending
            }
            _ => grpc_api_types::payouts::payout_enums::PayoutStatus::default(),
        };
        assert_eq!(wire.payout_status(), expected_wire);
        assert_eq!(wire.status_code, u32::from(status));
    }
}

fn notification(external: &str) -> RequestDetails {
    let message = format!("Be4{external}Bo7");
    let control = hex::encode_upper(
        ring::hmac::sign(
            &ring::hmac::Key::new(ring::hmac::HMAC_SHA256, b"secret"),
            message.as_bytes(),
        )
        .as_ref(),
    );
    let body = serde_urlencoded::to_string([
        ("external_id", external),
        ("control", &control),
        ("cashout_id", "untrusted"),
        ("status_reason", "unsigned"),
    ])
    .expect("form");
    RequestDetails {
        method: domain_types::connector_types::HttpMethod::Post,
        uri: None,
        headers: HashMap::new(),
        body: body.into_bytes(),
        query_params: None,
    }
}

#[test]
fn webhook_verifies_signature_through_existing_payout_event() {
    let request = notification("payout + café");
    let source_verified = connector()
        .verify_webhook_source(request.clone(), None, Some(config()))
        .expect("valid signature");
    assert!(
        source_verified,
        "a valid reference signature verifies the source"
    );
    assert_eq!(
        connector().get_event_type(request.clone()).expect("type"),
        EventType::PayoutProcessing
    );
    let data = crate::types::ConnectorData::<DefaultPCIHolder>::get_connector_by_name(
        &ConnectorEnum::Eron,
    );
    assert!(data
        .connector
        .verify_webhook_source(request.clone(), None, Some(config()))
        .expect("shared Eron connector delegates Cashouts verification"));
    let result = crate::webhook_utils::process_webhook_event(
        data,
        request,
        None,
        Some(config()),
        source_verified,
        None,
        None,
        true,
    )
    .expect("actual common dispatcher");
    assert!(result.source_verified);
    let payout = match result.event_content.expect("content").content {
        Some(grpc_api_types::payments::event_content::Content::PayoutsResponse(payout)) => {
            Some(payout)
        }
        _ => None,
    }
    .expect("existing payout response");
    assert_eq!(payout.merchant_payout_id.as_deref(), Some("payout + café"));
    assert_eq!(payout.connector_payout_id, None);
    assert_eq!(
        payout.payout_status,
        Some(grpc_api_types::payouts::payout_enums::PayoutStatus::Pending.into())
    );
}

#[test]
fn webhook_rejects_tampered_signed_data_and_duplicate_fields() {
    let mut request = notification("payout_123");
    request.body.extend_from_slice(b"&external_id=other");
    assert!(connector()
        .verify_webhook_source(request, None, Some(config()))
        .is_err());
    let mut request = notification("payout_123");
    request.body = String::from_utf8(request.body)
        .expect("UTF8")
        .replace("payout_123", "payout_124")
        .into_bytes();
    assert!(!connector()
        .verify_webhook_source(request, None, Some(config()))
        .expect("tampered reference fails signature verification"));
    let mut request = notification("payout_123");
    request.body.extend_from_slice(b"&control=ABC");
    assert!(connector()
        .verify_webhook_source(request, None, Some(config()))
        .is_err());
}

#[test]
fn webhook_returns_false_for_invalid_signatures() {
    for control in ["ABC".to_string(), "G".repeat(64), "0".repeat(64)] {
        let mut request = notification("payout_123");
        request.body = serde_urlencoded::to_string([
            ("external_id", "payout_123"),
            ("control", control.as_str()),
            ("cashout_id", "42"),
        ])
        .expect("form")
        .into_bytes();
        assert!(!connector()
            .verify_webhook_source(request, None, Some(config()))
            .expect("invalid signature is not verified"));
    }
}

#[test]
fn shared_webhook_routes_deposits_away_and_rejects_ambiguous_payloads() {
    let data = crate::types::ConnectorData::<DefaultPCIHolder>::get_connector_by_name(
        &ConnectorEnum::Eron,
    );
    // JSON deposit notifications are payment events, never payouts.
    for payload in [
        json!({"deposit_id": 42}).to_string(),
        json!({"deposit_id": 42, "external_id": "payment_123", "control": "ABC"}).to_string(),
    ] {
        let mut request = notification("payment_123");
        request.body = payload.into_bytes();
        assert_eq!(
            data.connector
                .get_event_type(request.clone())
                .expect("event"),
            EventType::PaymentIntentProcessing
        );
        assert!(matches!(
            data.connector
                .get_webhook_event_reference(request.clone())
                .expect("reference"),
            Some(WebhookResourceReference::Payment(_))
        ));
        assert!(data
            .connector
            .process_payout_webhook(request, None, Some(config()))
            .is_err());
    }
    let valid = notification("payment_123");
    let form = String::from_utf8(valid.body.clone()).expect("form");
    let ambiguous = form
        .split('&')
        .filter(|field| !field.starts_with("cashout_id="))
        .collect::<Vec<_>>()
        .join("&");
    for payload in [
        ambiguous.clone(),
        format!("{ambiguous}&deposit_id=42"),
        format!("{form}&deposit_id=42"),
        format!("{ambiguous}&cashout_id="),
    ] {
        let mut request = valid.clone();
        request.body = payload.into_bytes();
        assert!(data.connector.get_event_type(request.clone()).is_err());
        assert!(data
            .connector
            .get_webhook_event_reference(request.clone())
            .is_err());
        assert!(data
            .connector
            .verify_webhook_source(request.clone(), None, Some(config()))
            .is_err());
        assert!(data
            .connector
            .process_payout_webhook(request, None, Some(config()))
            .is_err());
    }
}

#[test]
fn webhook_accepts_both_hex_cases_with_constant_time_signature_verification() {
    let request = notification("payout_123");
    let fields: Vec<(String, String)> = serde_urlencoded::from_bytes(&request.body).expect("form");
    for lowercase in [false, true] {
        let mut request = request.clone();
        let fields: Vec<_> = fields
            .iter()
            .map(|(key, value)| {
                let value = if key == "control" && lowercase {
                    value.to_ascii_lowercase()
                } else {
                    value.clone()
                };
                (key, value)
            })
            .collect();
        request.body = serde_urlencoded::to_string(&fields)
            .expect("form")
            .into_bytes();
        assert!(connector()
            .verify_webhook_source(request, None, Some(config()))
            .expect("verify"));
    }
}

#[test]
fn typed_bank_and_error_details_remain_masked() {
    let bank_response: EronGetResponse = serde_json::from_value(json!({
        "cashout_status": 1,
        "bank": {"code": "001", "name": "Bank", "branch": "secret-branch",
            "account": "secret-account", "beneficiary_name": "secret-name"},
    }))
    .expect("documented bank schema");
    let bank = serde_json::to_value(bank_response.bank.as_ref().expect("bank").peek())
        .expect("bank fields");
    assert_eq!(bank.get("account"), Some(&json!("secret-account")));
    let masked =
        macros::serialize_typed_connector_payload(&bank_response, "typed_connector_response")
            .expect("typed response");
    for secret in ["secret-branch", "secret-account", "secret-name"] {
        assert!(!masked.contains(secret));
    }
    for details in [
        json!("private-details"),
        json!({"document": "private-details"}),
    ] {
        let error = connector()
            .build_error_response(
                response(400, json!({"code": 300, "details": details})),
                None,
                &config(),
            )
            .expect("provider error");
        assert_eq!(error.code, "300");
        assert!(!error
            .typed_connector_response
            .expect("typed error")
            .contains("private-details"));
    }
}

#[test]
fn eron_auth_dispatch_and_base_url_override_are_registered() {
    assert_eq!(
        grpc_api_types::payments::Connector::from_str_name("ERON"),
        Some(grpc_api_types::payments::Connector::Eron)
    );
    let auth_type = grpc_api_types::payments::connector_specific_config::Config::Eron(
        grpc_api_types::payments::EronConfig {
            api_key: Some(Secret::new("login".into())),
            key1: Some(Secret::new("passphrase".into())),
            api_secret: Some(Secret::new("secret".into())),
            base_url: Some("https://eron.example".into()),
        },
    );
    let grpc_config = grpc_api_types::payments::ConnectorSpecificConfig {
        config: Some(auth_type.clone()),
    };
    let domain_config =
        ConnectorSpecificConfig::foreign_try_from(grpc_config).expect("credential conversion");
    let payout_auth = EronAuth::try_from(&domain_config).expect("payout auth");
    assert_eq!(payout_auth.pass, Secret::new("passphrase".into()));
    assert!(crate::connectors::eron::transformers::EronAuthType::try_from(&domain_config).is_ok());
    let patch = domain_config
        .connector_config_override_patch()
        .expect("base URL override");
    assert!(patch.to_string().contains("https://eron.example"));
    let variant = ConnectorVariant::foreign_try_from(auth_type.clone()).expect("variant");
    assert_eq!(variant.as_payment(), Some(ConnectorEnum::Eron));
    assert_eq!(
        PayoutConnectorEnum::foreign_try_from(auth_type).expect("payout variant"),
        PayoutConnectorEnum::Eron
    );
}

#[test]
fn tes_proto_conversion_preserves_identity_and_rejects_invalid_inputs() {
    let wire = grpc_api_types::payouts::TesBankTransferPayout {
        bank_account_number: Some(Secret::new("0056687456".into())),
        bank_code: Some("001".into()),
        bank_account_type: Some(grpc_api_types::payments::BankType::Checking.into()),
        account_holder_name: Some(Secret::new("José Prueba".into())),
        tax_id: Some(Secret::new("56765869".into())),
    };
    let method: PayoutMethodData =
        PayoutMethodData::foreign_try_from(grpc_api_types::payouts::PayoutMethod {
            payout_method_data: Some(
                grpc_api_types::payouts::payout_method::PayoutMethodData::Tes(wire.clone()),
            ),
        })
        .expect("TES proto method");
    let decoded = match method {
        PayoutMethodData::Bank(Bank::Tes(tes)) => Some(tes),
        _ => None,
    }
    .expect("Bank::Tes");
    assert_eq!(decoded, tes());
    let mut missing = wire.clone();
    missing.bank_account_number = None;
    assert!(TesBankTransfer::foreign_try_from(missing).is_err());
    let mut invalid = wire;
    invalid.bank_account_type = Some(999);
    assert!(TesBankTransfer::foreign_try_from(invalid).is_err());
    assert_eq!(
        common_enums::PaymentMethodType::foreign_try_from(
            grpc_api_types::payments::PaymentMethodType::Tes
        )
        .expect("TES method type"),
        common_enums::PaymentMethodType::Tes
    );
    assert_eq!(
        common_enums::PaymentMethod::foreign_try_from(
            grpc_api_types::payments::PaymentMethodType::Tes
        )
        .expect("bank transfer category"),
        common_enums::PaymentMethod::BankTransfer
    );
}

#[test]
fn closed_loop_rejection_is_preserved_as_a_definitive_decline() {
    let result = connector()
        .handle_response_v2(
            &transfer(),
            None,
            response(
                200,
                json!({"code":525,"description":"Close loop rejection"}),
            ),
        )
        .expect("business error");
    let normalized = domain_types::payouts::types::generate_payout_transfer_response(result)
        .expect("normalized decline");
    assert_eq!(
        normalized.payout_status,
        Some(grpc_api_types::payouts::payout_enums::PayoutStatus::Failed.into())
    );
    let detail = normalized
        .error
        .expect("error")
        .connector_details
        .expect("provider error");
    assert_eq!(detail.code.as_deref(), Some("525"));
    assert_eq!(detail.message.as_deref(), Some("Close loop rejection"));
}

#[test]
fn usd_amounts_use_exact_major_units_and_sign_the_wire_body() {
    for (minor, expected) in [
        (1, "0.01"),
        (100, "1.00"),
        (12345, "123.45"),
        (9_007_199_254_740_993, "90071992547409.93"),
        (i64::MAX, "92233720368547758.07"),
    ] {
        let mut data = transfer();
        data.request.money = money(minor, Currency::USD);
        data.request.destination_currency = Currency::USD;
        let request = connector()
            .build_request_v2(&data)
            .expect("USD build")
            .expect("request");
        let bytes = body(&request);
        let wire = String::from_utf8(bytes.clone()).expect("UTF8");
        assert!(
            wire.contains(&format!("\"amount\":{expected},")),
            "unexpected USD amount"
        );
        let value: Value = serde_json::from_slice(&bytes).expect("JSON");
        assert_eq!(value.get("currency"), Some(&json!("USD")));
        assert_eq!(value.get("country"), Some(&json!("CL")));
        assert_eq!(value.get("account_type"), Some(&json!("C")));
        assert_eq!(value.get("type"), Some(&json!("json")));
        assert_eq!(
            header(&request, "Payload-Signature"),
            hex::encode(
                ring::hmac::sign(
                    &ring::hmac::Key::new(ring::hmac::HMAC_SHA256, b"secret"),
                    &bytes
                )
                .as_ref()
            )
        );
    }
    for minor in [0, -1] {
        let mut data = transfer();
        data.request.money = money(minor, Currency::USD);
        data.request.destination_currency = Currency::USD;
        assert!(connector().build_request_v2(&data).is_err());
    }
}

#[test]
fn notification_urls_are_forwarded_unchanged() {
    for callback in [
        "relative",
        "ftp://merchant.example/callback",
        "https://user:secret@merchant.example/callback",
        "https://merchant.example/callback#fragment",
        "https://merchant.example:8443/callback",
    ] {
        let mut data = transfer();
        data.request.webhook_url = Some(callback.into());
        let request = connector()
            .build_request_v2(&data)
            .expect("notification URL is forwarded")
            .expect("HTTP request");
        let value: Value = serde_json::from_slice(&body(&request)).expect("JSON");
        assert_eq!(value.get("notification_url"), Some(&json!(callback)));
    }
    let mut data = transfer();
    Arc::make_mut(&mut data.resource_common_data.connectors)
        .eron
        .base_url = "https://api-stg.eroninternational.com/".into();
    data.request.webhook_url = Some("https://merchant.example/callback?token=test".into());
    assert!(connector().build_request_v2(&data).is_ok());
}

#[test]
fn merchant_reference_validation_is_shared_by_transfer_get_and_webhooks() {
    for (reference, valid) in [
        ("é".repeat(100), true),
        ("é".repeat(101), false),
        (" ".into(), false),
        (String::new(), false),
    ] {
        let mut transfer_data = transfer();
        transfer_data.resource_common_data.merchant_request_id = Some(reference.clone());
        assert_eq!(connector().build_request_v2(&transfer_data).is_ok(), valid);
        let mut get_data = get(None);
        get_data.resource_common_data.merchant_request_id = Some(reference.clone());
        assert_eq!(connector().build_request_v2(&get_data).is_ok(), valid);
        assert_eq!(
            connector().get_event_type(notification(&reference)).is_ok(),
            valid
        );
    }
    let mut data = get(None);
    data.resource_common_data.merchant_request_id = Some(" ".into());
    let error = connector()
        .build_request_v2(&data)
        .expect_err("blank reference");
    assert!(matches!(
        error.current_context(),
        IntegrationError::InvalidDataFormat {
            field_name: "merchant_request_id",
            ..
        }
    ));
    data.resource_common_data.merchant_request_id = None;
    let error = connector()
        .build_request_v2(&data)
        .expect_err("missing reference");
    assert!(matches!(
        error.current_context(),
        IntegrationError::MissingRequiredField {
            field_name: "merchant_request_id",
            ..
        }
    ));
}

#[test]
fn invalid_status_conversion_preserves_the_provider_http_status() {
    let status: EronGetResponse =
        serde_json::from_value(json!({"cashout_status":99})).expect("status");
    let response = ResponseRouterData {
        response: status,
        router_data: get(None),
        http_code: 202,
    };
    let error = PayoutStatus::try_from(&response).expect_err("unknown state");
    assert_eq!(error.current_context().http_status_code(), Some(202));
    assert!(error
        .current_context()
        .additional_context()
        .expect("context")
        .contains("unknown or inconsistent"));
}

#[test]
fn tes_source_bank_data_maps_to_domain_without_losing_details() {
    let expected = tes();
    let proto = grpc_api_types::payouts::SourceBankData {
        source_bank_data: Some(
            grpc_api_types::payouts::source_bank_data::SourceBankData::Tes(
                grpc_api_types::payouts::TesBankTransferPayout {
                    bank_account_number: Some(expected.bank_account_number.clone()),
                    bank_code: expected.bank_code.clone(),
                    bank_account_type: Some(grpc_api_types::payments::BankType::Checking.into()),
                    account_holder_name: expected.account_holder_name.clone(),
                    tax_id: expected.tax_id.clone(),
                },
            ),
        ),
    };
    assert_eq!(
        Bank::foreign_try_from(proto).expect("TES source bank data"),
        Bank::Tes(expected)
    );
}

#[test]
fn webhook_reference_preserves_the_attempt_used_for_transfer_and_get() {
    for attempt_id in ["payout_123_1", "payout_123_2"] {
        let mut transfer_data = transfer();
        transfer_data.resource_common_data.merchant_request_id = Some(attempt_id.into());
        let transfer_request = connector()
            .build_request_v2(&transfer_data)
            .expect("transfer request")
            .expect("outbound transfer");
        let transfer_body: Value =
            serde_json::from_slice(&body(&transfer_request)).expect("transfer JSON");
        assert_eq!(
            transfer_body.get("external_id").and_then(Value::as_str),
            Some(attempt_id)
        );
        assert_ne!(
            Some(attempt_id),
            transfer_data.request.merchant_payout_id.as_deref()
        );

        // A retry of the same attempt reuses its exact external_id.
        let retry = connector()
            .build_request_v2(&transfer_data)
            .expect("retry request")
            .expect("outbound retry");
        assert_eq!(body(&retry), body(&transfer_request));

        let mut get_data = get(None);
        get_data.resource_common_data.merchant_request_id = Some(attempt_id.into());
        let get_request = connector()
            .build_request_v2(&get_data)
            .expect("Get request")
            .expect("outbound Get");
        let get_body: Value = serde_json::from_slice(&body(&get_request)).expect("Get JSON");
        assert_eq!(
            get_body.get("external_id").and_then(Value::as_str),
            Some(attempt_id)
        );

        let reference = connector()
            .get_webhook_event_reference(notification(attempt_id))
            .expect("webhook reference")
            .expect("payout reference");
        assert!(matches!(
            reference,
            WebhookResourceReference::Payout(reference)
                if reference.merchant_payout_id.as_deref() == Some(attempt_id)
                    && reference.connector_payout_id.is_none()
        ));
    }
}

#[test]
fn transfer_requires_attempt_reference_and_provider_id_sync_does_not() {
    let mut data = transfer();
    data.resource_common_data.merchant_request_id = None;
    let error = connector()
        .build_request_v2(&data)
        .expect_err("missing attempt reference");
    assert!(matches!(
        error.current_context(),
        IntegrationError::MissingRequiredField {
            field_name: "merchant_request_id",
            ..
        }
    ));

    let mut data = get(Some("8405147"));
    data.resource_common_data.merchant_request_id = None;
    assert!(connector().build_request_v2(&data).is_ok());
}

#[test]
fn transfer_requires_and_forwards_billing_country() {
    for address in [
        None,
        Some(PayoutAddress {
            shipping_address: None,
            billing_address: None,
        }),
        Some(PayoutAddress {
            shipping_address: None,
            billing_address: Some(Address::default()),
        }),
        Some(PayoutAddress {
            shipping_address: None,
            billing_address: Some(Address {
                address: Some(AddressDetails::default()),
                ..Default::default()
            }),
        }),
    ] {
        let mut data = transfer();
        data.request.address = address;
        let error = connector()
            .build_request_v2(&data)
            .expect_err("billing country is required");
        assert!(matches!(
            error.current_context(),
            IntegrationError::MissingRequiredField { .. }
        ));
    }

    for country in [CountryAlpha2::CL, CountryAlpha2::BR] {
        let mut data = transfer();
        data.request
            .address
            .as_mut()
            .and_then(|address| address.billing_address.as_mut())
            .and_then(|billing| billing.address.as_mut())
            .expect("billing fixture")
            .country = Some(country);
        let request = connector()
            .build_request_v2(&data)
            .expect("billing country is forwarded to Eron")
            .expect("HTTP request");
        let value: Value = serde_json::from_slice(&body(&request)).expect("JSON");
        assert_eq!(value.get("country"), Some(&json!(country)));
    }
}

#[test]
fn transfer_uses_money_currency_without_destination_equality_check() {
    for (currency, destination_currency, expected_amount) in [
        (Currency::CLP, Currency::USD, json!(12345)),
        (Currency::USD, Currency::CLP, json!(123.45)),
    ] {
        let mut data = transfer();
        data.request.money = money(12345, currency);
        data.request.destination_currency = destination_currency;
        let request = connector()
            .build_request_v2(&data)
            .expect("different destination currency is allowed")
            .expect("request");
        let value: Value = serde_json::from_slice(&body(&request)).expect("request JSON");
        assert_eq!(value.get("currency"), Some(&json!(currency)));
        assert_eq!(value.get("amount"), Some(&expected_amount));
        assert_eq!(value.get("country"), Some(&json!("CL")));
    }
}

#[test]
fn empty_api_root_reports_configuration_error() {
    for root in ["", "   "] {
        let mut connectors = Connectors::default();
        connectors.eron.base_url = root.into();
        for path in ["/v3/cashout", "/v3/cashout/status"] {
            let error = connector()
                .endpoint(&connectors, path)
                .expect_err("empty API root");
            assert!(matches!(
                error.current_context(),
                IntegrationError::InvalidConnectorConfig {
                    config: "eron.base_url",
                    ..
                }
            ));
        }
    }
}
