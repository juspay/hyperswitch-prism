// Test fixtures construct domain Money directly.
#![allow(clippy::disallowed_methods)]

use super::*;
use serde_json::json;

fn payment_flow_data() -> PaymentFlowData {
    PaymentFlowData {
        merchant_id: common_utils::id_type::MerchantId::default(),
        customer_id: None,
        connector_customer: None,
        payment_id: "pay_test".to_string(),
        attempt_id: "attempt_test".to_string(),
        status: AttemptStatus::Pending,
        payment_method: common_enums::PaymentMethod::BankTransfer,
        payment_method_type: None,
        description: None,
        return_url: None,
        address: domain_types::payment_address::PaymentAddress::new(None, None, None, None),
        auth_type: common_enums::AuthenticationType::NoThreeDs,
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
        connector_request_reference_id: "ref_test".to_string(),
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

#[test]
fn sale_id_uses_only_the_stable_connector_reference() {
    let flow = PaymentFlowData {
        connector_request_reference_id: "sale-reference".to_owned(),
        merchant_request_id: Some("poll-reference".to_owned()),
        ..payment_flow_data()
    };
    assert_eq!(
        normalize_request_id(&flow.connector_request_reference_id)
            .ok()
            .as_deref(),
        Some("sale-reference")
    );
    assert!(flow.connector_feature_data.is_none());
}

#[test]
fn sync_uses_the_caller_poll_reference_without_hashing() {
    let mut flow = PaymentFlowData {
        connector_request_reference_id: "sale-reference".to_owned(),
        merchant_request_id: Some("poll-one".to_owned()),
        ..payment_flow_data()
    };
    assert_eq!(
        flow.get_merchant_request_id().ok().as_deref(),
        Some("poll-one")
    );
    assert_eq!(
        normalize_request_id(&flow.connector_request_reference_id)
            .ok()
            .as_deref(),
        Some("sale-reference")
    );
    flow.merchant_request_id = Some("poll-two".to_owned());
    assert_eq!(
        flow.get_merchant_request_id().ok().as_deref(),
        Some("poll-two")
    );
    flow.merchant_request_id = None;
    assert!(flow.get_merchant_request_id().is_err());
    flow.connector_request_reference_id.clear();
    assert!(normalize_request_id(&flow.connector_request_reference_id).is_err());
}

#[test]
fn deserializes_only_the_landbank_payment_method() {
    for (field, value) in [
        ("pmethod", "creditcard"),
        ("pchannel", "bpi_online"),
        ("pchannel", "dp_ph"),
        ("payment_action", "direct_otc"),
    ] {
        let mut method = json!({
            "pmethod": "onlinebanktransfer",
            "pchannel": "br_landbank_ph",
            "payment_action": "url_link"
        });
        method[field] = json!(value);
        assert!(serde_json::from_value::<PaynamicsMethod>(method).is_err());
    }
}

#[test]
fn enum_strings_match_serialized_signature_values() {
    assert_eq!(
        PaynamicsPaymentMethod::OnlineBankTransfer.as_ref(),
        "onlinebanktransfer"
    );
    assert_eq!(PaynamicsPaymentAction::UrlLink.as_ref(), "url_link");
    assert_eq!(PaynamicsCollectionMethod::SinglePay.as_ref(), "single_pay");
    assert_eq!(
        serde_json::to_value(PaynamicsChannel::BrLandbankPh).ok(),
        Some(json!("br_landbank_ph"))
    );
}

#[test]
fn query_signature_matches_known_sha512_concatenation() {
    let signature = sign_fields(
        &["test-merchant", "query-001", "sale-001"],
        &Secret::new("test-key".to_owned()),
    );
    assert_eq!(
        signature.peek(),
        "6b21f076e553b216b5dd6ec11f7b2bfe199905a00dec70a515cba4f33df915a2aa8be4528d308da033d2bf6be31471b28b6e44c870fb2fadbe3415353fc383b1"
    );
}

#[test]
fn php_amount_conversion_keeps_exact_minor_units() {
    let amount = convert_amount(MinorUnit::new(1001), common_enums::Currency::PHP)
        .expect("PHP exact minor units");
    assert_eq!(serde_json::to_value(amount).ok(), Some(json!("10.01")));
    assert!(convert_amount(MinorUnit::new(-1), common_enums::Currency::PHP).is_err());
}

#[test]
fn workflow_redirect_info_is_an_optional_string() {
    for info in [json!(null), json!("https://example.com/paynamics/payment")] {
        let response: PaynamicsPaymentResponse = serde_json::from_value(json!({
            "response_code": "GR033",
            "payment_action_info": info
        }))
        .expect("Workflow string or null redirect");
        assert_eq!(response.redirect().is_some(), !info.is_null());
    }
    assert!(serde_json::from_value::<PaynamicsPaymentResponse>(json!({
        "response_code": "GR033", "payment_action_info": {"unexpected": "object"}
    }))
    .is_err());
}

#[test]
fn typed_authorize_sections_preserve_the_sale_wire_values() {
    let key = Secret::new("synthetic-key".to_owned());
    let amount =
        convert_amount(MinorUnit::new(10000), common_enums::Currency::PHP).expect("PHP F2");
    let amount_text = "100.00";
    let signature = sign_fields(
        &[
            "synthetic-merchant",
            "sale-001",
            "https://example.com/notify",
            "https://example.com/return",
            "https://example.com/return",
            "onlinebanktransfer",
            "url_link",
            "",
            "single_pay",
            "",
            "",
            "",
            &amount_text,
            "PHP",
            "",
            "0",
            "1",
        ],
        &key,
    );
    let request = PaynamicsAuthorizeRequest {
        transaction: PaynamicsTransaction {
            merchant_id: Secret::new("synthetic-merchant".to_owned()),
            request_id: "sale-001".to_owned(),
            notification_url: Secret::new("https://example.com/notify".to_owned()),
            response_url: Some(Secret::new("https://example.com/return".to_owned())),
            cancel_url: Some(Secret::new("https://example.com/return".to_owned())),
            pmethod: Some(PaynamicsPaymentMethod::OnlineBankTransfer),
            pchannel: Some(PaynamicsChannel::BrLandbankPh),
            payment_action: PaynamicsPaymentAction::UrlLink,
            collection_method: PaynamicsCollectionMethod::SinglePay,
            amount: amount.clone(),
            currency: common_enums::Currency::PHP,
            payment_notification_status: 0,
            payment_notification_channel: Some(1),
            signature: signature.clone(),
        },
        customer_info: PaynamicsCustomerInfo {
            fname: Secret::new("Test".to_owned()),
            lname: Secret::new("Customer".to_owned()),
            mname: None,
            email: Some(Secret::new("test@example.com".to_owned())),
            phone: None,
            mobile: None,
            dob: None,
            signature: sign_fields(
                &["Test", "Customer", "", "test@example.com", "", "", ""],
                &key,
            ),
        },
        billing_info: Some(PaynamicsBillingInfo {
            billing_address1: Some(Secret::new("123 Test Street".to_owned())),
            ..PaynamicsBillingInfo::default()
        }),
        order_details: Some(PaynamicsOrderDetails {
            orders: vec![PaynamicsOrderLine {
                itemname: Secret::new("Test order".to_owned()),
                quantity: "1".to_owned(),
                unitprice: amount.clone(),
                totalprice: amount.clone(),
            }],
            subtotalprice: amount.clone(),
            shippingprice: None,
            discountamount: None,
            totalorderamount: amount,
        }),
    };
    let json = serde_json::to_value(&request).expect("typed sale serialization");
    assert_eq!(
        json["transaction"],
        json!({
            "merchant_id":"synthetic-merchant", "request_id":"sale-001",
            "notification_url":"https://example.com/notify", "response_url":"https://example.com/return", "cancel_url":"https://example.com/return",
            "pmethod":"onlinebanktransfer", "pchannel":"br_landbank_ph", "payment_action":"url_link", "collection_method":"single_pay", "amount":"100.00", "currency":"PHP", "payment_notification_status":0, "payment_notification_channel":1, "signature":signature.peek()
        })
    );
    assert_eq!(
        json["billing_info"],
        json!({"billing_address1":"123 Test Street"})
    );
    assert!(json["customer_info"].get("mname").is_none());
    assert_eq!(
        json["order_details"],
        json!({
            "orders":[{"itemname":"Test order", "quantity":"1", "unitprice":"100.00", "totalprice":"100.00"}], "subtotalprice":"100.00", "totalorderamount":"100.00"
        })
    );
    let debug = format!("{request:?}");
    for private_value in [
        "synthetic-merchant",
        "test@example.com",
        "123 Test Street",
        "Test order",
        signature.peek(),
    ] {
        assert!(
            !debug.contains(private_value),
            "sensitive leaf must stay masked"
        );
    }
}

#[test]
fn shared_amount_converter_keeps_large_values_and_currency_precision_exact() {
    for (minor, currency, wire) in [
        (
            i64::MAX,
            common_enums::Currency::PHP,
            "92233720368547758.07",
        ),
        (1001, common_enums::Currency::JPY, "1001.00"),
        (1000, common_enums::Currency::KWD, "1.00"),
        (0, common_enums::Currency::PHP, "0.00"),
    ] {
        let amount = convert_amount(MinorUnit::new(minor), currency).expect("exact F2 amount");
        assert_eq!(serde_json::to_value(&amount).expect("wire amount"), wire);
        let restored = StringMajorUnitWithTwoDecimalsForConnector
            .convert_back(amount, currency)
            .expect("exact minor-unit round trip");
        assert_eq!(restored.amount(), MinorUnit::new(minor));
    }
    assert!(convert_amount(MinorUnit::new(1001), common_enums::Currency::KWD).is_err());
}

#[test]
fn typed_sale_amount_contributes_the_same_signature_bytes() {
    let key = Secret::new("synthetic-key".to_owned());
    let amount =
        convert_amount(MinorUnit::new(10000), common_enums::Currency::PHP).expect("F2 amount");
    let typed = sign_typed_fields(&[&"prefix", &amount, &"suffix"], &key);
    let expected = sign_fields(&["prefix", "100.00", "suffix"], &key);
    assert_eq!(typed.peek(), expected.peek());
}

#[test]
fn missing_or_empty_order_details_do_not_block_a_sale() {
    let money = Money::from_minor_unit(MinorUnit::new(10000), common_enums::Currency::PHP);
    for orders in [None, Some(&[][..])] {
        assert!(build_order_details(orders, None, &money)
            .expect("optional order details")
            .is_none());
    }
}

#[test]
fn zero_shipping_and_discount_are_omitted_but_supplied_totals_are_checked() {
    let orders = [domain_types::payment_address::OrderDetailsWithAmount {
        product_name: "Test order".to_owned(),
        quantity: 1,
        amount: MinorUnit::new(10000),
        ..Default::default()
    }];
    let money = Money::from_minor_unit(MinorUnit::new(10000), common_enums::Currency::PHP);
    let details = build_order_details(Some(&orders), Some(MinorUnit::new(0)), &money)
        .expect("valid supplied details")
        .expect("present order");
    let wire = serde_json::to_value(details).expect("order serialization");
    assert!(wire.get("shippingprice").is_none());
    assert!(wire.get("discountamount").is_none());
    assert_eq!(wire["subtotalprice"], "100.00");
    assert_eq!(wire["totalorderamount"], "100.00");
    let incorrect = Money::from_minor_unit(MinorUnit::new(10001), common_enums::Currency::PHP);
    assert!(build_order_details(Some(&orders), None, &incorrect).is_err());
    let with_shipping = Money::from_minor_unit(MinorUnit::new(11000), common_enums::Currency::PHP);
    let details = build_order_details(Some(&orders), Some(MinorUnit::new(1000)), &with_shipping)
        .expect("valid shipping total")
        .expect("present order");
    assert_eq!(
        serde_json::to_value(details).expect("shipping serialization")["shippingprice"],
        "10.00"
    );
}

#[test]
fn request_id_normalization_is_stable_across_flows_and_preserves_short_ids() {
    let original = "r".repeat(33);
    let sale = normalize_request_id(&original).expect("sale reference");
    let sync_target = normalize_request_id(&original).expect("same reference on sync");
    assert_eq!(sale, sync_target);
    assert_eq!(sale, "14f49d6ea74f4c59254d8fa5cbb22f88");
    assert_eq!(sale.len(), 32);
    assert_ne!(
        sale,
        normalize_request_id(&"s".repeat(33)).expect("different reference")
    );
    for original in ["short-id".to_owned(), "x".repeat(32)] {
        assert_eq!(normalize_request_id(&original).ok(), Some(original));
    }
    for invalid in ["", "has\nnewline", "has\tcontrol"] {
        assert!(normalize_request_id(invalid).is_err());
    }
}

#[test]
fn optional_customer_fields_are_omitted_without_changing_signature_order() {
    let signature = sign_fields(
        &["Test", "Customer", "", "", "", "", ""],
        &Secret::new("test-key".to_owned()),
    );
    let customer = PaynamicsCustomerInfo {
        fname: Secret::new("Test".to_owned()),
        lname: Secret::new("Customer".to_owned()),
        mname: None,
        email: None,
        phone: None,
        mobile: None,
        dob: None,
        signature: signature.clone(),
    };
    assert_eq!(
        serde_json::to_value(customer).expect("customer serialization"),
        json!({
            "fname": "Test", "lname": "Customer", "signature": signature.peek()
        })
    );
}
