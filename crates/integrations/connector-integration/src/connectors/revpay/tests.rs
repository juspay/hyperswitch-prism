//! Unit tests for the revPAY transformers: known-answer signature vectors
//! from the Merchant API doc, response-code → status mappings, amount/expiry
//! formatting, PAN-BIN card-type inference and webhook verification.
#![cfg(test)]
#![allow(clippy::unwrap_used)]
#![allow(clippy::expect_used)]
#![allow(clippy::panic)]
#![allow(clippy::indexing_slicing)]

use super::*;
fn string_amount(value: &str) -> StringMajorUnit {
    serde_json::from_value(serde_json::json!(value)).expect("string amount")
}

use crate::connectors::revpay::RevpayAmountConvertor;
use common_utils::types::MinorUnit;
use domain_types::payment_method_data::DefaultPCIHolder;

// Known-answer vectors from the revPAY Merchant API doc (§3.28 / §3.29)
// with sample key material Merchant Key "1OoL87PmJQ", Merchant ID
// "MER00000000001".

#[test]
fn error_response_parses_revpay_undocumented_422_body() {
    // Exact body captured from the UAT sandbox (HTTP 422) when
    // Transaction_Description is empty: integer `code`, capitalised
    // `Description`. Must parse into the error shape, not blow up.
    let body = r#"{"code":422,"Description":"Unprocessable Entity"}"#;
    let parsed: RevpayErrorResponse =
        serde_json::from_str(body).expect("422 error body must deserialize");
    assert_eq!(parsed.code.as_deref(), Some("422"));
    assert_eq!(parsed.message.as_deref(), Some("Unprocessable Entity"));
}

#[test]
fn error_response_parses_string_code_variant() {
    let body = r#"{"code":"422","Description":"Unprocessable Entity"}"#;
    let parsed: RevpayErrorResponse =
        serde_json::from_str(body).expect("string-code error body must deserialize");
    assert_eq!(parsed.code.as_deref(), Some("422"));
}

#[test]
fn boost_payment_response_accepts_numeric_fields_as_numbers_or_strings() {
    for (payment_id, key_index) in [
        (serde_json::json!(11), serde_json::json!(1)),
        (serde_json::json!("11"), serde_json::json!("1")),
    ] {
        let parsed: RevpayPaymentsResponse = serde_json::from_value(serde_json::json!({
            "Payment_ID": payment_id,
            "Key_Index": key_index,
            "Response_Code": "4G"
        }))
        .expect("revPAY response numeric fields");

        assert_eq!(parsed.payment_id, Some(11));
        assert_eq!(parsed.key_index, Some(1));
    }
}

#[test]
fn payment_response_rejects_non_numeric_payment_id() {
    let result = serde_json::from_value::<RevpayPaymentsResponse>(serde_json::json!({
        "Payment_ID": "UNIONPAY",
        "Key_Index": "1",
        "Response_Code": "4G"
    }));

    assert!(result.is_err());
}

#[test]
fn payment_request_signature_matches_doc_vector() {
    let signature = generate_revpay_signature(
        "1OoL87PmJQ",
        &[&"MER00000000001", &"RF201774111", &"52.40", &"MYR"],
    );
    assert_eq!(
        signature.peek(),
        "0716dc1863519f53d47a11ec603d402782222083b2178f596d210fcb93287e81412dd529fa2adddd8e0cdfa2ddf0bb5e8421f55a105196d4ee58961b253b98a1"
    );
}

#[test]
fn payment_response_signature_matches_doc_vector() {
    // Same formula shape the webhook path (separate task) will verify.
    let signature = generate_revpay_signature(
        "1OoL87PmJQ",
        &[
            &"MER00000000001",
            &"RT000000007222",
            &"00",
            &"RF201774111",
            &"52.40",
            &"MYR",
        ],
    );
    assert_eq!(
        signature.peek(),
        "fc8d556ae2e4fa12836e1192a4f0a793a9672af1d2348da502ef299a6b5169f4402fb6bb282a9e097fe1253b4bfd4f2fa365b7d593b564c585fc79b6c302ecad"
    );
}

fn signature_test_config() -> ConnectorSpecificConfig {
    ConnectorSpecificConfig::Revpay {
        merchant_id: Secret::new("MER_TEST_000001".to_string()),
        merchant_key: Secret::new("test-merchant-key".to_string()),
        key_index: Secret::new("1".to_string()),
        base_url: None,
    }
}

fn signed_payment_response() -> RevpayPaymentsResponse {
    let mut response = RevpayPaymentsResponse {
        revpay_merchant_id: Some("MER_TEST_000001".to_string()),
        payment_id: Some(2),
        transaction_id: Some("txn-test-0001".to_string()),
        reference_number: Some("reference-test-0001".to_string()),
        amount: Some(RevpayAmount::Number(FloatMajorUnit(52.4))),
        currency: Some("MYR".to_string()),
        response_code: RevpayResponseCode::Success,
        error_description: None,
        bank_redirect_url: None,
        key_index: Some(1),
        signature: None,
        bank_reference_number: None,
    };
    response.signature = Some(generate_revpay_signature(
        "test-merchant-key",
        &[
            &"MER_TEST_000001",
            &"txn-test-0001",
            &"00",
            &"reference-test-0001",
            &"52.40",
            &"MYR",
        ],
    ));
    response
}

#[test]
fn payment_response_signature_verification_covers_valid_and_invalid_inputs() {
    let config = signature_test_config();
    let response = signed_payment_response();
    assert!(verify_payment_response_signature(&response, &config, 200).is_ok());

    let mut tampered = signed_payment_response();
    tampered.reference_number = Some("tampered".to_string());
    assert!(verify_payment_response_signature(&tampered, &config, 200).is_err());

    let mut wrong_key_index = signed_payment_response();
    wrong_key_index.key_index = Some(2);
    assert!(verify_payment_response_signature(&wrong_key_index, &config, 200).is_err());

    let mut missing_preimage = signed_payment_response();
    missing_preimage.amount = None;
    assert!(verify_payment_response_signature(&missing_preimage, &config, 200).is_err());

    let mut unsigned_success = signed_payment_response();
    unsigned_success.signature = None;
    assert!(verify_payment_response_signature(&unsigned_success, &config, 200).is_err());

    let mut signed_in_flight = signed_payment_response();
    signed_in_flight.transaction_id = None;
    signed_in_flight.response_code = RevpayResponseCode::RedirectRequired;
    signed_in_flight.signature = Some(generate_revpay_signature(
        "test-merchant-key",
        &[
            &"MER_TEST_000001",
            &"",
            &"09",
            &"reference-test-0001",
            &"52.40",
            &"MYR",
        ],
    ));
    assert!(verify_payment_response_signature(&signed_in_flight, &config, 200).is_ok());
}

fn signed_refund_response() -> RevpayRefundResponse {
    let mut response = RevpayRefundResponse {
        revpay_merchant_id: Some("MER_TEST_000001".to_string()),
        transaction_id: Some("refund-txn-test-0001".to_string()),
        reference_number: Some("refund-reference-test-0001".to_string()),
        original_reference_number: Some("reference-test-0001".to_string()),
        refund_amount: Some(RevpayAmount::Text(string_amount("10.00"))),
        amount_balance: None,
        response_code: RevpayResponseCode::Success,
        error_description: None,
        key_index: Some(1),
        signature: None,
    };
    response.signature = Some(generate_revpay_signature(
        "test-merchant-key",
        &[
            &"MER_TEST_000001",
            &"refund-txn-test-0001",
            &"00",
            &"refund-reference-test-0001",
            &"10.00",
        ],
    ));
    response
}

#[test]
fn refund_response_signature_verification_covers_valid_and_invalid_inputs() {
    let config = signature_test_config();
    let response = signed_refund_response();
    assert!(verify_refund_response_signature(&response, &config, 200).is_ok());

    let mut tampered = signed_refund_response();
    tampered.refund_amount = Some(RevpayAmount::Text(string_amount("10.01")));
    assert!(verify_refund_response_signature(&tampered, &config, 200).is_err());

    let mut wrong_key_index = signed_refund_response();
    wrong_key_index.key_index = Some(2);
    assert!(verify_refund_response_signature(&wrong_key_index, &config, 200).is_err());

    let mut missing_preimage = signed_refund_response();
    missing_preimage.reference_number = None;
    assert!(verify_refund_response_signature(&missing_preimage, &config, 200).is_err());

    let mut unsigned_success = signed_refund_response();
    unsigned_success.signature = None;
    assert!(verify_refund_response_signature(&unsigned_success, &config, 200).is_err());
}

#[test]
fn refund_request_signature_matches_offline_vector() {
    // Refund formula (§3.10): sha512(key + mid + Reference_Number +
    // Refund_Amount + Original_Reference_Number) — no Currency, original
    // reference appended. Self-computed offline:
    //   python3 -c 'import hashlib; print(hashlib.sha512(
    //       b"1OoL87PmJQMER00000000001RF20177411210.00RF201774111").hexdigest())'
    let signature = generate_revpay_signature(
        "1OoL87PmJQ",
        &[&"MER00000000001", &"RF201774112", &"10.00", &"RF201774111"],
    );
    assert_eq!(
        signature.peek(),
        "981aa4c5b4109e97969e75916eb3c69476eea1180af60d87997916ae5f21f7aa13e384f4dcd7e3aebdd8ccd4571ba1c16e1dbf6f36c5a74b936a943d0fa820bf"
    );
}

#[test]
fn response_code_maps_to_refund_status() {
    // §2.5: only "00" is a synchronous acceptance; all else is declined.
    assert_eq!(
        RevpayResponseCode::Success.refund_status(),
        RefundStatus::Success
    );
    assert_eq!(
        RevpayResponseCode::RedirectRequired.refund_status(),
        RefundStatus::Failure
    );
    assert_eq!(
        RevpayResponseCode::PendingAuthorization.refund_status(),
        RefundStatus::Failure
    );
    assert_eq!(
        RevpayResponseCode::TransactionNotFound.refund_status(),
        RefundStatus::Failure
    );
    assert_eq!(
        RevpayResponseCode::Unknown("30".to_string()).refund_status(),
        RefundStatus::Failure
    );
}

#[test]
fn response_code_maps_to_refund_sync_status() {
    // Flow 4: "00" → Success, "09"/"99" → Pending (in flight — a status
    // query must stay resolvable). "76" is Pending, NOT Failure: whether
    // the inquiry resolves refund references is unverified, so not-found
    // must never terminally fail a refund the Refund call accepted.
    assert_eq!(
        RevpayResponseCode::Success.refund_sync_status(),
        RefundStatus::Success
    );
    assert_eq!(
        RevpayResponseCode::RedirectRequired.refund_sync_status(),
        RefundStatus::Pending
    );
    assert_eq!(
        RevpayResponseCode::PendingAuthorization.refund_sync_status(),
        RefundStatus::Pending
    );
    assert_eq!(
        RevpayResponseCode::TransactionNotFound.refund_sync_status(),
        RefundStatus::Pending
    );
    assert_eq!(
        RevpayResponseCode::Unknown("30".to_string()).refund_sync_status(),
        RefundStatus::Pending
    );
    assert_eq!(
        RevpayResponseCode::Unknown("1A".to_string()).refund_sync_status(),
        RefundStatus::Failure
    );
}

#[test]
fn amount_formats_major_with_two_decimals() {
    // RM 52.40 — the bytes revPAY signs must carry the literal dot.
    let amount = RevpayAmountConvertor::convert(
        &serde_json::from_value::<Money>(serde_json::json!({"amount": 5240, "currency": "MYR"}))
            .expect("domain money fixture"),
    )
    .expect("amount conversion should succeed for MYR");
    assert_eq!(
        serde_json::to_value(&amount).expect("amount serialization"),
        "52.40"
    );
    assert_eq!(
        serde_json::to_string(&amount).expect("amount serializes"),
        "\"52.40\""
    );
}

#[test]
fn payment_response_parses_uat_redirect_body_with_null_transaction_id() {
    // Captured verbatim from the UAT sandbox (22 Oct 2026) against the
    // gateway's test card: the "09 Request in progress" redirect response
    // has `Transaction_ID: null` plus many optional null fields. Must
    // parse and surface the redirect URL.
    let body = r#"{"Revpay_Merchant_ID":"MER_TEST_000001","Payment_ID":2,"Bank_Code":null,"Transaction_ID":null,"Reference_Number":"test-reference-0001","Amount":"10.00","Currency":"MYR","Transaction_Description":"Payment test-reference-0001","Response_Code":"09","Error_Description":"Request in progress.","Key_Index":1,"Signature":"e4b159","Settlement_Amount":null,"Settlement_Currency":null,"Settlement_FX_Rate":null,"Request_Datetime":null,"Response_Datetime":null,"Ecomm_Marketplace":null,"Promo_Code":null,"Funding_Pan_Mask":null,"Funding_Bin":null,"Funding_Exp_Date":null,"Token_Pan":null,"Token_Exp_Date":null,"Fraud_Score":null,"Bank_Reference_Number":null,"Bank_Redirect_URL":"https://sandbox.revpay.example/v1/payment/intents/test-intent/redirect"}"#;
    let parsed: RevpayPaymentsResponse =
        serde_json::from_str(body).expect("UAT redirect body must deserialize");
    assert_eq!(parsed.transaction_id, None);
    assert!(matches!(
        parsed.response_code,
        RevpayResponseCode::RedirectRequired
    ));
    assert_eq!(
        parsed.bank_redirect_url.as_deref(),
        Some("https://sandbox.revpay.example/v1/payment/intents/test-intent/redirect")
    );
}

#[test]
fn authorization_keeps_merchant_reference_as_payment_id() {
    let response = RevpayPaymentsResponse {
        revpay_merchant_id: None,
        payment_id: Some(2),
        transaction_id: Some("gateway-id".to_string()),
        reference_number: Some("reference".to_string()),
        amount: Some(RevpayAmount::Text(string_amount("10.00"))),
        currency: Some("MYR".to_string()),
        response_code: RevpayResponseCode::RedirectRequired,
        error_description: Some("Request in progress.".to_string()),
        bank_redirect_url: Some("https://example.com/redirect".to_string()),
        key_index: Some(1),
        signature: Some(Secret::new("signature".to_string())),
        bank_reference_number: None,
    };

    // The merchant reference is stable before and after a gateway ID exists.
    assert!(matches!(
        authorize_resource_id(&response, 200).expect("reference number is a valid interim id"),
        ResponseId::ConnectorTransactionId(id) if id == "reference"
    ));
}

#[test]
fn response_without_any_identifier_is_rejected() {
    let response = RevpayPaymentsResponse {
        revpay_merchant_id: None,
        payment_id: Some(2),
        transaction_id: None,
        reference_number: None,
        amount: Some(RevpayAmount::Text(string_amount("10.00"))),
        currency: Some("MYR".to_string()),
        response_code: RevpayResponseCode::RedirectRequired,
        error_description: Some("Request in progress.".to_string()),
        bank_redirect_url: Some("https://example.com/redirect".to_string()),
        key_index: Some(1),
        signature: Some(Secret::new("signature".to_string())),
        bank_reference_number: None,
    };

    assert!(authorize_resource_id(&response, 200).is_err());
}

fn expiry_card(month: &str, year: &str) -> Card<DefaultPCIHolder> {
    Card {
        card_number: RawCardNumber(
            cards::CardNumber::from_str("4111111111111111").expect("test card number"),
        ),
        card_exp_month: Secret::new(month.to_string()),
        card_exp_year: Secret::new(year.to_string()),
        card_cvc: Secret::new("123".to_string()),
        card_issuer: None,
        card_network: None,
        card_type: None,
        card_issuing_country: None,
        bank_code: None,
        nick_name: None,
        card_holder_name: None,
        co_badged_card_data: None,
    }
}

#[test]
fn exp_date_formats_strict_yyyymm() {
    // revPAY `Funding_Exp_Date` is YYYYMM — the UAT gateway's own sample
    // is "203901" = January 2039.
    let exp =
        revpay_funding_exp_date(&expiry_card("01", "2039")).expect("valid expiry must format");
    assert_eq!(exp.peek(), "203901");
    let exp = revpay_funding_exp_date(&expiry_card("1", "39")).expect("valid expiry must format");
    assert_eq!(exp.peek(), "203901");
}

#[test]
fn exp_date_rejects_malformed_values() {
    // Anything but M/MM + YY/YYYY must fail locally instead of surfacing
    // as revPAY Response_Code 14 "Invalid buyer account or card
    // information" (the gateway rejects a malformed Funding_Exp_Date).
    for (month, year) in [
        ("13", "2039"),
        ("0", "2039"),
        ("01", "01/2039"),
        ("01", ""),
        ("Jan", "2039"),
        ("01", "039"),
        ("01", "20391"),
    ] {
        assert!(
            revpay_funding_exp_date(&expiry_card(month, year)).is_err(),
            "month={month} year={year} must be rejected"
        );
    }
}

#[test]
fn card_type_infers_from_pan_bin() {
    // UCS `card_network` is absent on the euler /txns path, so `Card_Type`
    // (Appendix H) is inferred from the PAN; a missing Card_Type is a
    // gateway-confirmed cause of Response_Code 14.
    assert!(matches!(
        card_type_from_pan("4111111111111111"),
        Some(RevpayCardType::Visa)
    ));
    // The gateway's own UAT test card is a MasterCard BIN.
    assert!(matches!(
        card_type_from_pan("5123450000000008"),
        Some(RevpayCardType::Mastercard)
    ));
    assert!(matches!(
        card_type_from_pan("5123-4500 0000-0008"),
        Some(RevpayCardType::Mastercard)
    ));
    assert!(matches!(
        card_type_from_pan("2221000000000009"),
        Some(RevpayCardType::Mastercard)
    ));
    assert!(matches!(
        card_type_from_pan("378282246310005"),
        Some(RevpayCardType::Amex)
    ));
    // BIN 62 is UnionPay; explicit network selection handles MyDebit co-badging.
    assert!(matches!(
        card_type_from_pan("6250941234567890"),
        Some(RevpayCardType::UnionPay)
    ));
    assert!(card_type_from_pan("9999").is_none());
}

#[test]
fn authorize_attempt_status_is_decided_by_code_and_redirect_url() {
    assert_eq!(
        authorize_attempt_status(&RevpayResponseCode::Success, None),
        AttemptStatus::Charged
    );
    assert_eq!(
        authorize_attempt_status(&RevpayResponseCode::Success, Some("https://bank/redirect")),
        AttemptStatus::Charged
    );
    assert_eq!(
        authorize_attempt_status(
            &RevpayResponseCode::RedirectRequired,
            Some("https://bank/redirect")
        ),
        AttemptStatus::AuthenticationPending
    );
    // A redirect reply without its URL is a failed attempt, not pending.
    assert_eq!(
        authorize_attempt_status(&RevpayResponseCode::RedirectRequired, None),
        AttemptStatus::AuthorizationFailed
    );
    // FPX B2B settles asynchronously — still resolvable.
    assert_eq!(
        authorize_attempt_status(&RevpayResponseCode::PendingAuthorization, None),
        AttemptStatus::Pending
    );
    // One-shot sale: any decline is an authorization failure.
    for code in [
        RevpayResponseCode::TransactionNotFound,
        RevpayResponseCode::Unknown("1A".to_string()),
        RevpayResponseCode::Unknown("01".to_string()),
    ] {
        assert_eq!(
            authorize_attempt_status(&code, Some("https://bank/redirect")),
            AttemptStatus::AuthorizationFailed,
            "{code:?}"
        );
        assert_eq!(
            authorize_attempt_status(&code, None),
            AttemptStatus::AuthorizationFailed,
            "{code:?}"
        );
    }
}

#[test]
fn unionpay_explicit_network_maps_to_cnp_rail() {
    let (payment_id, card_type) =
        card_payment_details(Some(&CardNetwork::UnionPay), "6250941234567890")
            .expect("UnionPay is supported");
    assert_eq!(payment_id, UNIONPAY_CNP_PAYMENT_ID);
    assert!(matches!(card_type, Some(RevpayCardType::UnionPay)));
}

#[test]
fn unsupported_explicit_card_network_is_rejected() {
    assert!(card_payment_details(Some(&CardNetwork::JCB), "3530111333300000").is_err());
}

#[test]
fn card_type_serializes_to_appendix_h_codes() {
    assert_eq!(
        serde_json::to_string(&RevpayCardType::Visa).expect("serialize"),
        "\"02\""
    );
    assert_eq!(
        serde_json::to_string(&RevpayCardType::Mastercard).expect("serialize"),
        "\"03\""
    );
    assert_eq!(
        serde_json::to_string(&RevpayCardType::Amex).expect("serialize"),
        "\"04\""
    );
    assert_eq!(
        serde_json::to_string(&RevpayCardType::MyDebit).expect("serialize"),
        "\"05\""
    );
}

#[test]
fn issuer_country_maps_to_alpha3() {
    // The billing-address country is the primary source.
    assert_eq!(
        issuer_country_alpha3(Some(CountryAlpha2::MY), None).as_deref(),
        Some("MYS")
    );
    assert_eq!(
        issuer_country_alpha3(Some(CountryAlpha2::MY), Some("in")).as_deref(),
        Some("MYS"),
        "billing country wins over the card's issuing country"
    );
    // Fallback is card_issuing_country_alpha2. A three-letter code is passed
    // through uppercased (gateway sample sends "MYS"), a two-letter code is
    // normalised to alpha-3.
    assert_eq!(
        issuer_country_alpha3(None, Some("mys")).as_deref(),
        Some("MYS")
    );
    assert_eq!(
        issuer_country_alpha3(None, Some("in")).as_deref(),
        Some("IND")
    );
    assert_eq!(issuer_country_alpha3(None, Some("INDIA")), None);
    assert_eq!(issuer_country_alpha3(None, Some("  ")), None);
    assert_eq!(issuer_country_alpha3(None, None), None);
}

#[test]
fn amount_round_trips_through_wire_form() {
    let amount = RevpayAmountConvertor::convert(
        &serde_json::from_value::<Money>(serde_json::json!({"amount": 1000, "currency": "MYR"}))
            .expect("domain money fixture"),
    )
    .expect("amount conversion should succeed");
    assert_eq!(
        serde_json::to_value(&amount).expect("amount serialization"),
        "10.00"
    );
    let back = RevpayAmountConvertor::convert_back(amount, Currency::MYR)
        .expect("convert_back should succeed");
    assert_eq!(back.amount(), MinorUnit::new(1000));

    // Zero-exponent currency: no minor units, still rendered with two decimals.
    let jpy = RevpayAmountConvertor::convert(
        &serde_json::from_value::<Money>(serde_json::json!({"amount": 1000, "currency": "JPY"}))
            .expect("domain money fixture"),
    )
    .expect("JPY conversion should succeed");
    assert_eq!(
        serde_json::to_value(&jpy).expect("amount serialization"),
        "1000.00"
    );
    let back = RevpayAmountConvertor::convert_back(jpy, Currency::JPY)
        .expect("convert_back should succeed");
    assert_eq!(back.amount(), MinorUnit::new(1000));
}

// ============================================================================
// WEBHOOK TESTS (Flow 5) — doc-vector-based, key "1OoL87PmJQ"
// ============================================================================
//
// Positive vector recomputed offline (matches the doc's §3.29 response
// signature KA-vector):
//   python3 -c 'import hashlib; print(hashlib.sha512(
//       b"1OoL87PmJQMER00000000001RT00000000722200RF20177411152.40MYR"
//   ).hexdigest())'
const WEBHOOK_DOC_SIGNATURE: &str = "fc8d556ae2e4fa12836e1192a4f0a793a9672af1d2348da502ef299a6b5169f4402fb6bb282a9e097fe1253b4bfd4f2fa365b7d593b564c585fc79b6c302ecad";

fn webhook_auth() -> RevpayAuthType {
    RevpayAuthType {
        merchant_id: Secret::new("MER00000000001".to_string()),
        merchant_key: Secret::new("1OoL87PmJQ".to_string()),
        key_index: 1,
    }
}

fn webhook_form_body(amount: &str, key_index: &str, signature: &str) -> String {
    format!(
        "Revpay_Merchant_ID=MER00000000001&Payment_ID=2&Bank_Code=MB2U&\
         Transaction_ID=RT000000007222&Reference_Number=RF201774111&\
         Bank_Reference_Number=BR000001&Amount={amount}&Currency=MYR&\
         Transaction_Description=Order+RF201774111&Fraud_Score=0&\
         Response_Code=00&Error_Description=&Key_Index={key_index}&\
         Signature={signature}&Request_Datetime=2020-01-01+12%3A00%3A00&\
         Response_Datetime=2020-01-01+12%3A00%3A05"
    )
}

#[test]
fn webhook_body_parses_form_encoded() {
    let body: RevpayWebhookBody =
        serde_urlencoded::from_str(&webhook_form_body("52.40", "1", WEBHOOK_DOC_SIGNATURE))
            .expect("form-encoded webhook body parses");
    assert_eq!(body.revpay_merchant_id, "MER00000000001");
    assert_eq!(body.payment_id, Some(2));
    assert_eq!(body.transaction_id, "RT000000007222");
    assert_eq!(body.reference_number, "RF201774111");
    assert_eq!(body.amount, string_amount("52.40"));
    assert_eq!(body.currency, Currency::MYR);
    assert_eq!(body.response_code, RevpayResponseCode::Success);
    assert_eq!(body.error_description, Some(String::new()));
    assert_eq!(body.key_index, "1");
    assert_eq!(body.signature.peek(), WEBHOOK_DOC_SIGNATURE);
}

#[test]
fn webhook_signature_verify_accepts_doc_vector() {
    let body: RevpayWebhookBody =
        serde_urlencoded::from_str(&webhook_form_body("52.40", "1", WEBHOOK_DOC_SIGNATURE))
            .expect("form-encoded webhook body parses");
    assert!(body.verifies_against(&webhook_auth()));
}

#[test]
fn webhook_signature_verify_rejects_tampered_amount() {
    // Same body, same signature, but Amount flipped 52.40 -> 52.41: the
    // recomputed sha512 preimage differs, so verification MUST fail.
    let body: RevpayWebhookBody =
        serde_urlencoded::from_str(&webhook_form_body("52.41", "1", WEBHOOK_DOC_SIGNATURE))
            .expect("form-encoded webhook body parses");
    assert!(!body.verifies_against(&webhook_auth()));
}

#[test]
fn webhook_signature_verify_rejects_unknown_key_index() {
    // A Key_Index we do not hold cannot verify — we keep exactly one key.
    let body: RevpayWebhookBody =
        serde_urlencoded::from_str(&webhook_form_body("52.40", "2", WEBHOOK_DOC_SIGNATURE))
            .expect("form-encoded webhook body parses");
    assert!(!body.verifies_against(&webhook_auth()));
}

#[test]
fn webhook_event_and_status_mapping_follows_response_code() {
    let parse = |code: &str| RevpayWebhookBody {
        revpay_merchant_id: "MER00000000001".to_string(),
        payment_id: None,
        bank_code: None,
        transaction_id: "RT000000007222".to_string(),
        reference_number: "RF201774111".to_string(),
        bank_reference_number: None,
        amount: string_amount("52.40"),
        currency: Currency::MYR,
        transaction_description: None,
        fraud_score: None,
        response_code: serde_json::from_str::<RevpayResponseCode>(&format!("\"{code}\""))
            .expect("response code parses"),
        error_description: (code != "00" && code != "09" && code != "99")
            .then(|| "Declined".to_string()),
        key_index: "1".to_string(),
        signature: Secret::new(WEBHOOK_DOC_SIGNATURE.to_string()),
        request_datetime: None,
        response_datetime: None,
    };

    // "00" — final success for a payment that left Authorize pending.
    let body = parse("00");
    assert_eq!(body.event_type(), EventType::PaymentIntentSuccess);
    assert_eq!(body.attempt_status(), AttemptStatus::Charged);
    assert_eq!(body.failure_details(), None);

    // "09"/"99" — still resolvable; NOT a failure and NOT terminal.
    let body = parse("99");
    assert_eq!(body.event_type(), EventType::PaymentIntentProcessing);
    assert_eq!(body.attempt_status(), AttemptStatus::Pending);
    assert_eq!(body.failure_details(), None);

    // Terminal failure carries the raw code + description.
    let body = parse("1A");
    assert_eq!(body.event_type(), EventType::PaymentIntentFailure);
    assert_eq!(body.attempt_status(), AttemptStatus::AuthorizationFailed);
    assert_eq!(
        body.failure_details(),
        Some(("1A".to_string(), "Declined".to_string()))
    );
}

#[test]
fn response_code_deserializes_known_and_unknown_codes() {
    assert_eq!(
        serde_json::from_str::<RevpayResponseCode>("\"00\"").expect("00 parses"),
        RevpayResponseCode::Success
    );
    assert_eq!(
        serde_json::from_str::<RevpayResponseCode>("\"09\"").expect("09 parses"),
        RevpayResponseCode::RedirectRequired
    );
    assert_eq!(
        serde_json::from_str::<RevpayResponseCode>("\"99\"").expect("99 parses"),
        RevpayResponseCode::PendingAuthorization
    );
    // Inquiry-side mapping round-trip for the documented pending codes.
    assert_eq!(
        RevpayResponseCode::Success.psync_status(),
        AttemptStatus::Charged
    );
    assert_eq!(
        RevpayResponseCode::RedirectRequired.psync_status(),
        AttemptStatus::Pending
    );
    assert_eq!(
        RevpayResponseCode::PendingAuthorization.psync_status(),
        AttemptStatus::Pending
    );
    assert_eq!(
        RevpayResponseCode::TransactionNotFound.psync_status(),
        AttemptStatus::Pending
    );
    assert_eq!(
        RevpayResponseCode::Unknown("1A".to_string()).psync_status(),
        AttemptStatus::Failure
    );
    assert_eq!(
        serde_json::from_str::<RevpayResponseCode>("\"1A\"").expect("1A parses"),
        RevpayResponseCode::Unknown("1A".to_string())
    );
}

#[test]
fn webhook_typed_amount_preserves_signed_text() {
    let body: RevpayWebhookBody =
        serde_urlencoded::from_str(&webhook_form_body("52.4", "1", WEBHOOK_DOC_SIGNATURE))
            .expect("webhook parses");
    assert_eq!(body.amount, string_amount("52.4"));
    // Same numeric value, different signed bytes: never normalize to 52.40.
    assert!(!body.verifies_against(&webhook_auth()));
}

#[test]
fn webhook_rejects_unknown_currency() {
    let form = webhook_form_body("52.40", "1", WEBHOOK_DOC_SIGNATURE)
        .replace("Currency=MYR", "Currency=INVALID");
    assert!(serde_urlencoded::from_str::<RevpayWebhookBody>(&form).is_err());
}

#[test]
fn response_amount_accepts_shared_string_and_float_types() {
    for raw in ["\"52.40\"", "52.4"] {
        let amount: RevpayAmount = serde_json::from_str(raw).expect("response amount");
        let money = amount.to_money(Currency::MYR).expect("money conversion");
        assert_eq!(money.amount(), MinorUnit::new(5240));
        assert_eq!(money.currency(), Currency::MYR);
    }
}

#[test]
fn webhook_amount_supplies_integrity_money() {
    let body: RevpayWebhookBody =
        serde_urlencoded::from_str(&webhook_form_body("52.40", "1", WEBHOOK_DOC_SIGNATURE))
            .expect("webhook body");
    let money = body.money().expect("webhook money");
    assert_eq!(money.amount(), MinorUnit::new(5240));
    assert_eq!(money.currency(), Currency::MYR);
    assert!(body.verifies_against(&webhook_auth()));
}

#[test]
fn webhook_response_exposes_amount_and_only_successful_capture() {
    use domain_types::connector_types::{HttpMethod, RequestDetails};
    use interfaces::webhooks::IncomingWebhook;
    let connector = crate::connectors::revpay::Revpay::<DefaultPCIHolder>::new();
    for (code, captured) in [("00", true), ("09", false), ("30", false)] {
        let request = RequestDetails {
            method: HttpMethod::Post,
            uri: None,
            headers: Default::default(),
            body: webhook_form_body("52.40", "1", WEBHOOK_DOC_SIGNATURE)
                .replace("Response_Code=00", &format!("Response_Code={code}"))
                .into_bytes(),
            query_params: None,
        };
        let response = connector
            .process_payment_webhook(request, None, None, None)
            .expect("webhook response");
        assert!(matches!(&response.resource_id,
            Some(ResponseId::ConnectorTransactionId(id)) if id == "RF201774111"));
        let amount = response.amount.expect("integrity money");
        assert_eq!(amount.amount(), MinorUnit::new(5240));
        assert_eq!(amount.currency(), Currency::MYR);
        assert_eq!(response.captured_money.is_some(), captured);
    }
}

#[test]
fn redirect_response_processes_json_query_and_preserves_merchant_reference() {
    use std::collections::HashMap;

    use domain_types::connector_types::{HttpMethod, RequestDetails};
    use interfaces::connector_types::VerifyRedirectResponse;

    let fields: HashMap<String, String> =
        serde_urlencoded::from_str(&webhook_form_body("52.40", "1", WEBHOOK_DOC_SIGNATURE))
            .expect("callback fields");
    let mut query = serde_json::to_value(fields).expect("JSON query params");
    let query_object = query.as_object_mut().expect("query object");
    // Euler may retain numeric JSON types for numeric callback fields even
    // though every value originated in an HTTP query string.
    query_object.insert("Payment_ID".to_string(), serde_json::json!(2));
    query_object.insert("Key_Index".to_string(), serde_json::json!(1));
    let request = RequestDetails {
        method: HttpMethod::Get,
        uri: None,
        headers: Default::default(),
        body: vec![],
        query_params: Some(query.to_string()),
    };
    let connector = crate::connectors::revpay::Revpay::<DefaultPCIHolder>::new();
    let response = connector
        .process_redirect_response(&request, None)
        .expect("redirect response");

    assert!(matches!(response.resource_id,
        Some(ResponseId::ConnectorTransactionId(id)) if id == "RF201774111"));
    assert_eq!(
        response.connector_response_reference_id.as_deref(),
        Some("RF201774111")
    );
    assert_eq!(response.status, Some(AttemptStatus::Charged));
    let money = response.response_money.expect("redirect integrity money");
    assert_eq!(money.amount(), MinorUnit::new(5240));
    assert_eq!(money.currency(), Currency::MYR);
    assert_eq!(response.error_code, None);
}

#[test]
fn redirect_response_signature_verification_rejects_tampering() {
    use domain_types::connector_types::{
        ConnectorRedirectResponseSecrets, HttpMethod, RequestDetails,
    };
    use interfaces::{
        connector_types::VerifyRedirectResponse, verification::ConnectorSourceVerificationSecrets,
    };

    let connector = crate::connectors::revpay::Revpay::<DefaultPCIHolder>::new();
    let secrets = || {
        Some(ConnectorSourceVerificationSecrets::RedirectResponseSecret(
            ConnectorRedirectResponseSecrets {
                secret: b"1OoL87PmJQ".to_vec(),
                additional_secret: None,
            },
        ))
    };
    let request = |amount: &str| RequestDetails {
        method: HttpMethod::Get,
        uri: None,
        headers: Default::default(),
        body: vec![],
        query_params: Some(webhook_form_body(amount, "1", WEBHOOK_DOC_SIGNATURE)),
    };

    assert!(connector
        .verify_redirect_response_source(&request("52.40"), secrets())
        .expect("valid redirect verification"));
    assert!(!connector
        .verify_redirect_response_source(&request("52.41"), secrets())
        .expect("tampered redirect verification"));
    assert!(connector
        .verify_redirect_response_source(&request("52.40"), None)
        .is_err());
}

#[test]
fn redirect_response_combined_secrets_verify_and_require_the_redirect_secret() {
    use domain_types::connector_types::{
        ConnectorRedirectResponseSecrets, HttpMethod, RequestDetails,
    };
    use interfaces::{
        connector_types::VerifyRedirectResponse, verification::ConnectorSourceVerificationSecrets,
    };

    let connector = crate::connectors::revpay::Revpay::<DefaultPCIHolder>::new();
    let secrets = |redirect_response_secret| {
        Some(
            ConnectorSourceVerificationSecrets::AuthWithRedirectResponseSecret {
                // Deliberately different from the key used by the signed response.
                // RevPay must select the redirect secret, not this connector config.
                auth_headers: signature_test_config(),
                redirect_response_secret,
            },
        )
    };
    let correct_secret = || ConnectorRedirectResponseSecrets {
        secret: b"1OoL87PmJQ".to_vec(),
        additional_secret: None,
    };
    let request = |amount: &str| RequestDetails {
        method: HttpMethod::Get,
        uri: None,
        headers: Default::default(),
        body: vec![],
        query_params: Some(webhook_form_body(amount, "1", WEBHOOK_DOC_SIGNATURE)),
    };

    assert!(connector
        .verify_redirect_response_source(&request("52.40"), secrets(Some(correct_secret())),)
        .expect("valid combined-secret redirect verification"));
    assert!(!connector
        .verify_redirect_response_source(&request("52.41"), secrets(Some(correct_secret())),)
        .expect("tampered combined-secret redirect verification"));
    assert!(connector
        .verify_redirect_response_source(&request("52.40"), secrets(None))
        .is_err());
}

#[test]
fn redirect_response_rejects_malformed_json_instead_of_treating_it_as_form_data() {
    use domain_types::connector_types::{HttpMethod, RequestDetails};
    use interfaces::connector_types::VerifyRedirectResponse;

    let connector = crate::connectors::revpay::Revpay::<DefaultPCIHolder>::new();
    let request = RequestDetails {
        method: HttpMethod::Get,
        uri: None,
        headers: Default::default(),
        body: vec![],
        query_params: Some(r#"{"Reference_Number":"RF201774111""#.to_string()),
    };

    assert!(connector.process_redirect_response(&request, None).is_err());
}
