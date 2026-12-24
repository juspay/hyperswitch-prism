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
        // UMF 23.1: 785 is an approval only on a $0 Verification or a Refund.
        (
            CaptureMethod::Manual,
            "Authorization",
            "785",
            AttemptStatus::Failure,
        ),
        (
            CaptureMethod::Automatic,
            "Sale",
            "785",
            AttemptStatus::Failure,
        ),
        // UMF 23.1: 923 is still in progress, so the outcome is unknown.
        (
            CaptureMethod::Automatic,
            "Sale",
            "923",
            AttemptStatus::Pending,
        ),
        // A duplicate is a failure.
        (
            CaptureMethod::Automatic,
            "Sale",
            "913",
            AttemptStatus::Failure,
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
