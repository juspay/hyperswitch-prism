//! Request golden test and outcome mapping (Datawire status, ReturnCode, RespCode, HTTP errors).
#![allow(clippy::expect_used, clippy::panic)]

use std::marker::PhantomData;

use common_enums::{AttemptStatus, AuthenticationType, CaptureMethod, Currency};
use common_utils::types::Money;
use domain_types::{
    connector_flow::Authorize,
    connector_types::{PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData},
    payment_address::PaymentAddress,
    payment_method_data::{Card, DefaultPCIHolder, PaymentMethodData, RawCardNumber},
    router_data::{ConnectorSpecificConfig, FlowStatus, RapidconnectPaymentChannel},
    router_data_v2::RouterDataV2,
    router_response_types::Response,
    types::Connectors,
};
use interfaces::api::ConnectorCommon;
use serde_json::json;

use super::transformers::{RapidconnectAuthorizeRequest, RapidconnectAuthorizeResponse};
use crate::{
    connectors::rapidconnect::{Rapidconnect, RapidconnectRouterData},
    types::ResponseRouterData,
};

const TEST_PAN: &str = "4005571701111111";

fn config() -> ConnectorSpecificConfig {
    ConnectorSpecificConfig::Rapidconnect {
        group_id: "10001".to_string().into(),
        terminal_id: "00000001".to_string().into(),
        tpp_id: "TPP001".to_string().into(),
        payment_channel: RapidconnectPaymentChannel::Ecommerce {
            merchant_id: "RCTST0000000001".to_string().into(),
            datawire_id: "00012345678901234567".to_string().into(),
            merchant_website_url: "www.test.com".to_string(),
        },
        customer_service_phone_number: None,
        merchant_category_code: None,
        merchant_name: None,
        merchant_street_address: None,
        merchant_city: None,
        merchant_state: None,
        merchant_postal_code: None,
        base_url: None,
    }
}

fn flow_data() -> PaymentFlowData {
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
        connector_request_reference_id: "123456789012".to_string(),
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
            card_number: RawCardNumber(TEST_PAN.parse().expect("test PAN")),
            card_exp_month: "12".to_string().into(),
            card_exp_year: "2049".to_string().into(),
            card_cvc: "123".to_string().into(),
            ..Card::default()
        }),
        money: serde_json::from_value::<Money>(json!({"amount": 1234, "currency": "USD"}))
            .expect("money"),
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

type AuthorizeRouterData = RouterDataV2<
    Authorize,
    PaymentFlowData,
    PaymentsAuthorizeData<DefaultPCIHolder>,
    PaymentsResponseData,
>;

fn router_data(capture_method: CaptureMethod) -> AuthorizeRouterData {
    RouterDataV2 {
        flow: PhantomData,
        resource_common_data: flow_data(),
        connector_config: config(),
        request: authorize_data(capture_method),
        response: Err(Default::default()),
    }
}

/// Replaces the text of every `<tag>` element with `placeholder`.
fn replace_text(xml: &str, tag: &str, placeholder: &str) -> String {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let mut out = String::new();
    let mut rest = xml;
    while let Some(start) = rest.find(&open) {
        let text_start = start + open.len();
        let end = text_start + rest[text_start..].find(&close).expect("closed element");
        out.push_str(&rest[..text_start]);
        out.push_str(placeholder);
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// STAN, ClientRef and timestamps change on every request; the rest must not.
fn normalized(xml: &str) -> String {
    let xml = replace_text(xml, "STAN", "{STAN}");
    let xml = replace_text(&xml, "LocalDateTime", "{NOW}");
    let xml = replace_text(&xml, "TrnmsnDateTime", "{NOW}");
    replace_text(&xml, "ClientRef", "{CLIENT_REF}")
}

#[test]
fn authorize_envelope_matches_golden() {
    let request = RapidconnectAuthorizeRequest::try_from(RapidconnectRouterData {
        connector: Rapidconnect::<DefaultPCIHolder>::new().clone(),
        router_data: router_data(CaptureMethod::Manual),
    })
    .expect("authorize request");
    assert_eq!(normalized(&request.xml()), GOLDEN_AUTHORIZE);
}

// Validated against UMF_XML_SCHEMA.xsd (GMF) and rcxml.xsd (envelope).
const GOLDEN_AUTHORIZE: &str = r#"<?xml version="1.0" encoding="UTF-8"?><Request Version="3" ClientTimeout="30" xmlns="http://securetransport.dw/rcservice/xml"><ReqClientID><DID><![CDATA[00012345678901234567]]></DID><App><![CDATA[RAPIDCONNECTSRS]]></App><Auth><![CDATA[10001RCTST0000000001|00000001]]></Auth><ClientRef>{CLIENT_REF}</ClientRef></ReqClientID><Transaction><ServiceID><![CDATA[160]]></ServiceID><Payload Encoding="cdata"><![CDATA[<?xml version="1.0" encoding="UTF-8"?><GMF xmlns="com/fiserv/Merchant/gmfV15.04"><CreditRequest><CommonGrp><PymtType>Credit</PymtType><TxnType>Authorization</TxnType><LocalDateTime>{NOW}</LocalDateTime><TrnmsnDateTime>{NOW}</TrnmsnDateTime><STAN>{STAN}</STAN><RefNum>123456789012</RefNum><OrderNum>123456789012</OrderNum><TPPID>TPP001</TPPID><TermID>00000001</TermID><MerchID>RCTST0000000001</MerchID><POSEntryMode>010</POSEntryMode><POSCondCode>59</POSCondCode><TermCatCode>00</TermCatCode><TermEntryCapablt>01</TermEntryCapablt><TxnAmt>1234</TxnAmt><TxnCrncy>840</TxnCrncy><TermLocInd>1</TermLocInd><CardCaptCap>0</CardCaptCap><GroupID>10001</GroupID></CommonGrp><CardGrp><AcctNum>4005571701111111</AcctNum><CardExpiryDate>204912</CardExpiryDate><CardType>Visa</CardType><CCVInd>Prvded</CCVInd><CCVData>123</CCVData></CardGrp><EcommGrp><EcommTxnInd>03</EcommTxnInd><EcommURL>www.test.com</EcommURL></EcommGrp><VisaGrp><ACI>Y</ACI></VisaGrp></CreditRequest></GMF>]]></Payload></Transaction></Request>"#;

/// A Datawire response around an optional GMF payload.
fn datawire(status: &str, return_code: Option<&str>, gmf: Option<&str>) -> String {
    let transaction = return_code
        .map(|code| {
            let payload = gmf
                .map(|gmf| {
                    format!(
                        r#"<Payload Encoding="cdata"><![CDATA[<GMF xmlns="com/fiserv/Merchant/gmfV15.04">{gmf}</GMF>]]></Payload>"#
                    )
                })
                .unwrap_or_default();
            format!("<TransactionResponse><ReturnCode>{code}</ReturnCode>{payload}</TransactionResponse>")
        })
        .unwrap_or_default();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><Response Version="3" xmlns="http://securetransport.dw/rcservice/xml"><RespClientID><DID>00012345678901234567</DID><ClientRef>0123456VTPP001</ClientRef></RespClientID><Status StatusCode="{status}"></Status>{transaction}</Response>"#
    )
}

fn credit_response(txn_type: &str, response_code: &str) -> String {
    format!(
        "<CreditResponse><CommonGrp><PymtType>Credit</PymtType><TxnType>{txn_type}</TxnType><LocalDateTime>20261218120000</LocalDateTime><TrnmsnDateTime>20261218120000</TrnmsnDateTime><STAN>123456</STAN><RefNum>123456789012</RefNum><TxnAmt>1234</TxnAmt><TxnCrncy>840</TxnCrncy></CommonGrp><RespGrp><RespCode>{response_code}</RespCode><AuthID>OK123C</AuthID><AddtlRespData>TEST</AddtlRespData></RespGrp></CreditResponse>"
    )
}

/// The attempt status Prism reports for an Authorize answered with `xml`.
fn authorize_status(capture_method: CaptureMethod, xml: &str) -> AttemptStatus {
    use common_utils::ext_traits::XmlExt;
    let response: RapidconnectAuthorizeResponse = xml.parse_xml().expect("datawire response");
    let result = AuthorizeRouterData::try_from(ResponseRouterData {
        response,
        router_data: router_data(capture_method),
        http_code: 200,
    })
    .expect("authorize response converts");
    match result.response {
        Ok(_) => result.resource_common_data.status,
        Err(error) => match error.attempt_status {
            Some(FlowStatus::Payment(status)) => status,
            other => panic!("expected a payment status, got {other:?}"),
        },
    }
}

#[test]
fn datawire_status_other_than_ok_is_a_failure() {
    // Datawire guide, Status Code Values: none of these reached the processor.
    for status in [
        "AuthenticationError",
        "UnknownServiceID",
        "XMLError",
        "OtherError",
    ] {
        assert_eq!(
            authorize_status(CaptureMethod::Manual, &datawire(status, None, None)),
            AttemptStatus::Failure,
            "{status}"
        );
    }
}

#[test]
fn datawire_return_codes_map_to_failure_or_pending() {
    // Datawire guide, Return Code Values: "Processor Received? No" is a failure, otherwise unknown.
    for (code, expected) in [
        ("006", AttemptStatus::Failure),
        ("200", AttemptStatus::Failure),
        ("202", AttemptStatus::Failure),
        ("203", AttemptStatus::Pending),
        ("204", AttemptStatus::Pending),
        ("205", AttemptStatus::Pending),
        ("206", AttemptStatus::Pending),
        ("405", AttemptStatus::Pending),
        ("505", AttemptStatus::Pending),
        ("008", AttemptStatus::Pending),
        ("999", AttemptStatus::Pending),
    ] {
        assert_eq!(
            authorize_status(CaptureMethod::Manual, &datawire("OK", Some(code), None)),
            expected,
            "ReturnCode {code}"
        );
    }
}

#[test]
fn response_codes_map_to_the_attempt_status() {
    for (capture_method, txn_type, code, expected) in [
        (
            CaptureMethod::Manual,
            "Authorization",
            "000",
            AttemptStatus::Authorized,
        ),
        (
            CaptureMethod::Automatic,
            "Sale",
            "000",
            AttemptStatus::Charged,
        ),
        (
            CaptureMethod::Manual,
            "Authorization",
            "100",
            AttemptStatus::Failure,
        ),
        // UMF 25.2: 911 needs a timeout reversal, so the outcome is unknown.
        (
            CaptureMethod::Manual,
            "Authorization",
            "911",
            AttemptStatus::Pending,
        ),
        (
            CaptureMethod::Automatic,
            "Sale",
            "911",
            AttemptStatus::Pending,
        ),
    ] {
        let xml = datawire("OK", Some("000"), Some(&credit_response(txn_type, code)));
        assert_eq!(
            authorize_status(capture_method, &xml),
            expected,
            "{txn_type} RespCode {code}"
        );
    }
}

#[test]
fn reject_response_is_a_failure() {
    let reject = "<RejectResponse><CommonGrp><PymtType>Credit</PymtType></CommonGrp><RespGrp><RespCode>001</RespCode><ErrorData>EC000 - XML Validation Error</ErrorData></RespGrp></RejectResponse>";
    assert_eq!(
        authorize_status(
            CaptureMethod::Manual,
            &datawire("OK", Some("000"), Some(reject))
        ),
        AttemptStatus::Failure
    );
}

#[test]
fn http_4xx_is_a_failure_with_the_status_code() {
    // Datawire guide, HTTP Errors & Handling: a 4XX never reached the processor.
    for status_code in [400, 408, 415] {
        let response = Response {
            headers: None,
            response: "<html>refused</html>".into(),
            status_code,
        };
        let error = Rapidconnect::<DefaultPCIHolder>::new()
            .build_error_response(response, None, &config())
            .expect("error response");
        assert_eq!(
            error.attempt_status,
            Some(FlowStatus::Payment(AttemptStatus::Failure))
        );
        assert_eq!(error.code, status_code.to_string());
        assert_eq!(error.status_code, status_code);
    }
}

/// The GMF of an Authorize built from `router_data`.
fn authorize_xml(router_data: AuthorizeRouterData) -> String {
    RapidconnectAuthorizeRequest::try_from(RapidconnectRouterData {
        connector: Rapidconnect::<DefaultPCIHolder>::new().clone(),
        router_data,
    })
    .expect("authorize request")
    .xml()
}

fn card(number: &str) -> PaymentMethodData<DefaultPCIHolder> {
    PaymentMethodData::Card(Card {
        card_number: RawCardNumber(number.parse().expect("test PAN")),
        card_exp_month: "12".to_string().into(),
        card_exp_year: "2049".to_string().into(),
        card_cvc: "123".to_string().into(),
        ..Card::default()
    })
}

const TEST_CAVV: &str = "AAABBBCCCDDDEEEFFFGGGHHHIII=";

/// An externally authenticated card Authorize.
fn three_ds_router_data(pan: &str, authentication: serde_json::Value) -> AuthorizeRouterData {
    let mut data = router_data(CaptureMethod::Manual);
    data.resource_common_data.auth_type = AuthenticationType::ThreeDs;
    data.request.payment_method_data = card(pan);
    data.request.authentication_data =
        Some(serde_json::from_value(authentication).expect("authentication data"));
    data
}

#[test]
fn three_ds_without_authentication_data_is_still_refused() {
    let mut data = router_data(CaptureMethod::Manual);
    data.resource_common_data.auth_type = AuthenticationType::ThreeDs;
    assert!(
        RapidconnectAuthorizeRequest::try_from(RapidconnectRouterData {
            connector: Rapidconnect::<DefaultPCIHolder>::new().clone(),
            router_data: data,
        })
        .is_err()
    );
}

#[test]
fn visa_three_ds_maps_eci_and_sends_the_cavv() {
    for (eci, indicator) in [("05", "01"), ("06", "02")] {
        let xml = authorize_xml(three_ds_router_data(
            TEST_PAN,
            json!({"eci": eci, "cavv": TEST_CAVV}),
        ));
        assert!(
            xml.contains(&format!("<EcommTxnInd>{indicator}</EcommTxnInd>")),
            "{eci}"
        );
        assert!(
            xml.contains(&format!(
                "<SecrTxnGrp><VisaSecrTxnAD>{TEST_CAVV}</VisaSecrTxnAD></SecrTxnGrp>"
            )),
            "{eci}"
        );
    }
}

#[test]
fn unauthenticated_eci_is_a_plain_ecommerce_authorize() {
    let xml = authorize_xml(three_ds_router_data(
        TEST_PAN,
        json!({"eci": "07", "cavv": TEST_CAVV}),
    ));
    assert!(xml.contains("<EcommTxnInd>03</EcommTxnInd>"));
    assert!(!xml.contains("SecrTxnGrp"));
}

#[test]
fn authenticated_eci_without_cavv_is_an_error() {
    let data = three_ds_router_data(TEST_PAN, json!({"eci": "05"}));
    assert!(
        RapidconnectAuthorizeRequest::try_from(RapidconnectRouterData {
            connector: Rapidconnect::<DefaultPCIHolder>::new().clone(),
            router_data: data,
        })
        .is_err()
    );
}

#[test]
fn mastercard_three_ds_sends_ucaf_aav_and_protocol_in_xsd_order() {
    let xml = authorize_xml(three_ds_router_data(
        "5424180011113336",
        json!({
            "eci": "02",
            "cavv": TEST_CAVV,
            "message_version": "2.2.0",
            "ds_trans_id": "f25084f0-5b16-4c0a-ae5d-b24808a95e4b",
        }),
    ));
    assert!(xml.contains("<EcommTxnInd>01</EcommTxnInd>"));
    assert!(xml.contains(&format!(
        "<SecrTxnGrp><UCAFCollectInd>2</UCAFCollectInd><MCSecrAD>{TEST_CAVV}</MCSecrAD><ProgramProtocol>2</ProgramProtocol><DirServerTransID>f25084f0-5b16-4c0a-ae5d-b24808a95e4b</DirServerTransID></SecrTxnGrp>"
    )));
}

#[test]
fn visa_network_token_sends_the_token_and_its_cryptogram() {
    let mut data = router_data(CaptureMethod::Manual);
    data.request.payment_method_data =
        PaymentMethodData::NetworkToken(domain_types::payment_method_data::NetworkTokenData {
            token_number: "4895370012003478".parse().expect("test token"),
            token_exp_month: "03".to_string().into(),
            token_exp_year: "2030".to_string().into(),
            token_cryptogram: Some(TEST_CAVV.to_string().into()),
            eci: Some("05".to_string()),
            card_network: Some(common_enums::CardNetwork::Visa),
            ..Default::default()
        });
    let xml = authorize_xml(data);
    assert!(xml.contains("<AcctNum>4895370012003478</AcctNum><CardExpiryDate>203003</CardExpiryDate><CardType>Visa</CardType></CardGrp>"));
    assert!(xml.contains("<EcommTxnInd>01</EcommTxnInd>"));
    assert!(xml.contains(&format!("<VisaSecrTxnAD>{TEST_CAVV}</VisaSecrTxnAD>")));
    assert!(!xml.contains("DigWltInd"));
}

#[test]
fn estimated_authorization_only_on_a_manual_capture_that_asks_for_it() {
    for (capture_method, requested, expected) in [
        (CaptureMethod::Manual, Some(true), true),
        (CaptureMethod::Manual, None, false),
        (CaptureMethod::Automatic, Some(true), false),
    ] {
        let mut data = router_data(capture_method);
        data.request.request_incremental_authorization = requested;
        let xml = authorize_xml(data);
        assert_eq!(
            xml.contains("<VisaAuthInd>EstAuth</VisaAuthInd>"),
            expected,
            "{capture_method:?} {requested:?}"
        );
    }
}

#[test]
fn approved_estimated_authorization_allows_incremental_and_keeps_the_amount() {
    use common_utils::ext_traits::XmlExt;
    let response: RapidconnectAuthorizeResponse = datawire(
        "OK",
        Some("000"),
        Some(&credit_response("Authorization", "000")),
    )
    .parse_xml()
    .expect("datawire response");
    let mut data = router_data(CaptureMethod::Manual);
    data.request.request_incremental_authorization = Some(true);
    let result = AuthorizeRouterData::try_from(ResponseRouterData {
        response,
        router_data: data,
        http_code: 200,
    })
    .expect("authorize response converts");
    match result.response {
        Ok(PaymentsResponseData::TransactionResponse {
            incremental_authorization_allowed,
            connector_metadata,
            ..
        }) => {
            assert_eq!(incremental_authorization_allowed, Some(true));
            let metadata = connector_metadata.expect("metadata");
            assert_eq!(metadata["estimated_authorization"], json!(true));
            assert_eq!(metadata["authorized_money"]["amount"], json!(1234));
        }
        other => panic!("expected an approved transaction, got {other:?}"),
    }
}

/// An Authorization approved with EstAuth, as its metadata stands.
fn estimated_metadata() -> serde_json::Value {
    json!({
        "stan": "654321",
        "local_date_time": "20261222120000",
        "transmission_date_time": "20261222120000",
        "response_code": "000",
        "ecomm_txn_ind": "03",
        "returned": {"visa_aci": "E"},
        "estimated_authorization": true,
        "authorized_money": {"amount": 1234, "currency": "USD"},
    })
}

fn incremental_xml(metadata: serde_json::Value) -> Result<String, String> {
    use domain_types::{
        connector_flow::IncrementalAuthorization,
        connector_types::PaymentsIncrementalAuthorizationData, connector_types::ResponseId,
    };
    let money = |amount: i64| {
        serde_json::from_value::<Money>(json!({"amount": amount, "currency": "USD"}))
            .expect("money")
    };
    let router_data = RouterDataV2 {
        flow: PhantomData::<IncrementalAuthorization>,
        resource_common_data: flow_data(),
        connector_config: config(),
        request: PaymentsIncrementalAuthorizationData {
            payment_method_data: Some(card(TEST_PAN)),
            money: money(2000),
            additional_money: Some(money(766)),
            network_transaction_id: Some("123456789012345".to_string()),
            network_transaction_link_id: None,
            currency: Currency::USD,
            reason: None,
            connector_transaction_id: ResponseId::ConnectorTransactionId(
                "123456789012".to_string(),
            ),
            connector_feature_data: Some(hyperswitch_masking::Secret::new(metadata)),
        },
        response: Err(Default::default()),
    };
    super::transformers::RapidconnectIncrementalAuthorizationRequest::try_from(
        RapidconnectRouterData {
            connector: Rapidconnect::<DefaultPCIHolder>::new().clone(),
            router_data,
        },
    )
    .map(|request| normalized(&request.xml()))
    .map_err(|error| format!("{error:?}"))
}

#[test]
fn incremental_authorization_sends_the_increase_and_both_totals() {
    let xml = incremental_xml(estimated_metadata()).expect("incremental request");
    for expected in [
        "<TxnType>Authorization</TxnType>",
        "<TxnAmt>766</TxnAmt>",
        "<TranInit>Merchant</TranInit>",
        "<AddtlAmtGrp><AddAmt>1234</AddAmt><AddAmtCrncy>840</AddAmtCrncy><AddAmtType>FirstAuthAmt</AddAmtType></AddtlAmtGrp>",
        "<AddtlAmtGrp><AddAmt>2000</AddAmt><AddAmtCrncy>840</AddAmtCrncy><AddAmtType>TotalAuthAmt</AddAmtType></AddtlAmtGrp>",
        "<VisaGrp><ACI>I</ACI><TransID>123456789012345</TransID><VisaAuthInd>EstAuth</VisaAuthInd></VisaGrp>",
        "<OrigAuthGrp><OrigSTAN>654321</OrigSTAN></OrigAuthGrp>",
    ] {
        assert!(xml.contains(expected), "missing {expected}");
    }
    assert!(!xml.contains("CCVData"));
}

#[test]
fn incremental_authorization_needs_an_estimated_authorization() {
    let mut metadata = estimated_metadata();
    metadata["estimated_authorization"] = json!(false);
    assert!(incremental_xml(metadata).is_err());
}
