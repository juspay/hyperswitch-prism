//! Unit tests for the ECPay connector.
//!
//! Expected values never come from the code under test:
//! - CheckMacValue vectors are ECPay's documented examples or values ECPay itself computed
//!   on real stage responses and notifications;
//! - response fixtures are bodies recorded from `payment-stage.ecpay.com.tw` with the
//!   public test merchant 3002607 (2026-11-30 to 2026-12-23);
//! - derived identifiers were computed independently (Python `hashlib`).
#![allow(clippy::unwrap_used)]
#![allow(clippy::expect_used)]
#![allow(clippy::panic)]
#![allow(clippy::indexing_slicing)]

use std::collections::HashMap;

use common_enums::{AttemptStatus, Currency, RefundStatus};
use common_utils::types::{MinorUnit, Money};
use domain_types::{
    connector_flow::{Authorize, Capture, PSync, RSync, Refund, Void},
    connector_types::{
        ConnectorWebhookSecrets, EventType, HttpMethod, PaymentFlowData, PaymentVoidData,
        PaymentsAuthorizeData, PaymentsCaptureData, PaymentsResponseData, PaymentsSyncData,
        RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData, RequestDetails,
        ResponseId, WebhookResourceReference,
    },
    errors::{ConnectorError, IntegrationError, WebhookError},
    payment_address::OrderDetailsWithAmount,
    payment_method_data::{CardRedirectData, DefaultPCIHolder, PaymentMethodData},
    router_data::{ConnectorSpecificConfig, FlowStatus},
    router_data_v2::RouterDataV2,
    router_response_types::{RedirectForm, Response},
    types::Connectors,
};
use hyperswitch_masking::{PeekInterface, Secret};
use interfaces::{
    connector_integration_v2::ConnectorIntegrationV2,
    webhooks::{IncomingWebhook, IncomingWebhookFlowError},
};
use serde_json::json;
use time::macros::datetime;

use super::{transformers::*, Ecpay, EcpayRouterData};
use crate::types::ResponseRouterData;

// =============================================================================
// FIXTURES
// =============================================================================

const STAGE_BASE_URL: &str = "https://payment-stage.ecpay.com.tw";

/// ECPay's official public stage merchant 3002607 (https://developers.ecpay.com.tw/?p=2856).
/// Test environment only. The CreditCheckCode is the shared stage account's.
fn stage_config() -> ConnectorSpecificConfig {
    ConnectorSpecificConfig::Ecpay {
        merchant_id: Secret::new("3002607".to_string()),
        hash_key: Secret::new("pwFHCqoQZGmho4w6".to_string()),
        hash_iv: Secret::new("EkRm7iFT261dpevs".to_string()),
        credit_check_code: Secret::new("46641799".to_string()),
        base_url: None,
    }
}

fn stage_keys() -> EcpaySigningKeys {
    EcpaySigningKeys {
        hash_key: Secret::new("pwFHCqoQZGmho4w6".to_string()),
        hash_iv: Secret::new("EkRm7iFT261dpevs".to_string()),
    }
}

/// `Money::from_minor_unit` is disallowed in connector code; deserialize instead.
fn money(minor_units: i64, currency: Currency) -> Money {
    serde_json::from_value(json!({ "amount": minor_units, "currency": currency })).expect("money")
}

fn connectors() -> std::sync::Arc<Connectors> {
    let mut connectors = Connectors::default();
    connectors.ecpay.base_url = STAGE_BASE_URL.to_string();
    connectors.into()
}

fn payment_flow() -> PaymentFlowData {
    PaymentFlowData {
        merchant_id: Default::default(),
        customer_id: None,
        connector_customer: None,
        payment_id: Default::default(),
        attempt_id: Default::default(),
        status: AttemptStatus::AuthenticationPending,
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
        connector_request_reference_id: "pay_K4vQ7xYb2Lm9Nc3Pq8Rs_1".to_string(),
        test_mode: None,
        connector_http_status_code: None,
        connector_response_headers: None,
        external_latency: None,
        connectors: connectors(),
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
        status: RefundStatus::Pending,
        refund_id: None,
        connectors: connectors(),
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

fn payment_router<F, Req>(
    request: Req,
) -> RouterDataV2<F, PaymentFlowData, Req, PaymentsResponseData> {
    RouterDataV2 {
        flow: std::marker::PhantomData,
        resource_common_data: payment_flow(),
        connector_config: stage_config(),
        request,
        response: Err(Default::default()),
    }
}

fn refund_router<F, Req>(
    request: Req,
) -> RouterDataV2<F, RefundFlowData, Req, RefundsResponseData> {
    RouterDataV2 {
        flow: std::marker::PhantomData,
        resource_common_data: refund_flow(),
        connector_config: stage_config(),
        request,
        response: Err(Default::default()),
    }
}

fn wrap<R: crate::connectors::macros::FlowTypes>(
    router_data: R,
) -> EcpayRouterData<R, DefaultPCIHolder> {
    EcpayRouterData {
        connector: Ecpay::<DefaultPCIHolder>::new().clone(),
        router_data,
    }
}

type AuthorizeRouter = RouterDataV2<
    Authorize,
    PaymentFlowData,
    PaymentsAuthorizeData<DefaultPCIHolder>,
    PaymentsResponseData,
>;
type SyncRouter = RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>;
type CaptureRouter =
    RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>;
type VoidRouter = RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>;
type RefundRouter = RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>;
type RefundSyncRouter = RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>;

/// What PSync records for a paid order (stage, 2026-12-02): the metadata later flows need.
fn order_g_feature_data() -> common_utils::pii::SecretSerdeValue {
    common_utils::pii::SecretSerdeValue::new(json!({
        "trade_no": "2612021114009298",
        "gwsr": "14815341",
        "trade_amt": 100
    }))
}

fn authorize_request() -> PaymentsAuthorizeData<DefaultPCIHolder> {
    PaymentsAuthorizeData {
        purpose_of_payment: None,
        payment_method_data: PaymentMethodData::CardRedirect(CardRedirectData::CardRedirect {}),
        money: money(10000, Currency::TWD),
        order_tax_amount: None,
        surcharge_money: None,
        email: None,
        customer_document_details: None,
        customer_date_of_birth: None,
        customer_name: None,
        currency: Currency::TWD,
        confirm: true,
        billing_descriptor: None,
        capture_method: Some(common_enums::CaptureMethod::Manual),
        router_return_url: Some(
            "https://hs.example.test/payments/pay_1/merchant_1/redirect/response/ecpay".to_string(),
        ),
        webhook_url: Some("https://hs.example.test/webhooks/merchant_1/mca_1".to_string()),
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
        additional_connector_details: None,
        customer: None,
        business_country: None,
        merchant_details: None,
        enable_avs_check: None,
        enable_account_name_verification: None,
        payment_expiry: None,
    }
}

fn authorize_router(request: PaymentsAuthorizeData<DefaultPCIHolder>) -> AuthorizeRouter {
    payment_router(request)
}

fn sync_router(merchant_trade_no: &str) -> SyncRouter {
    payment_router(PaymentsSyncData {
        connector_transaction_id: ResponseId::ConnectorTransactionId(merchant_trade_no.to_string()),
        money: money(10000, Currency::TWD),
        ..Default::default()
    })
}

fn void_request(feature_data: Option<common_utils::pii::SecretSerdeValue>) -> PaymentVoidData {
    PaymentVoidData {
        payment_method_data: None,
        connector_transaction_id: "HSGXFsFu3iAEFhVnjXLm".to_string(),
        cancellation_reason: None,
        integrity_object: None,
        raw_connector_response: None,
        browser_info: None,
        money: None,
        currency: Some(Currency::TWD),
        connector_feature_data: feature_data,
        metadata: None,
        merchant_order_id: None,
        split_payments: None,
        original_authorization_data: None,
    }
}

fn refund_request(refund_minor: i64) -> RefundsData {
    RefundsData {
        refund_id: "ref_Ab12Cd34".to_string(),
        connector_transaction_id: "HSGXFsFu3iAEFhVnjXLm".to_string(),
        currency: Currency::TWD,
        payment_money: money(10000, Currency::TWD),
        refund_money: money(refund_minor, Currency::TWD),
        connector_feature_data: Some(order_g_feature_data()),
        ..Default::default()
    }
}

fn form_webhook(body: &str) -> RequestDetails {
    RequestDetails {
        method: HttpMethod::Post,
        uri: None,
        headers: HashMap::from([(
            "content-type".to_owned(),
            "application/x-www-form-urlencoded".to_owned(),
        )]),
        body: body.as_bytes().to_vec(),
        query_params: None,
    }
}

// Stage QueryTrade/V2 answers.
const DETAIL_AUTHORIZED: &str = r#"{"RtnMsg":"","RtnValue":{"TradeID":"14815341","amount":"100","clsamt":"0","authtime":"2026/12/2 上午 11:14:42","status":"已授權","close_data":null}}"#;
const DETAIL_CAPTURE_QUEUED: &str = r#"{"RtnMsg":"","RtnValue":{"TradeID":"14815341","amount":"100","clsamt":"0","authtime":"2026/12/2 上午 11:14:42","status":"要關帳","close_data":[{"sno":"1703405","status":"要關帳","amount":"100","datetime":"2026/12/2 上午 11:15:22"}]}}"#;
const DETAIL_CAPTURED: &str = r#"{"RtnMsg":"","RtnValue":{"TradeID":"14815341","amount":"100","clsamt":"100","authtime":"2026/12/2 上午 11:14:42","status":"已關帳","close_data":[{"sno":"1703405","status":"已關帳","amount":"100","datetime":"2026/12/2 上午 11:15:22"}]}}"#;
const DETAIL_CAPTURE_CANCELLED: &str = r#"{"RtnMsg":"","RtnValue":{"TradeID":"14829945","amount":"100","clsamt":"0","authtime":"2026/12/8 下午 10:24:16","status":"操作取消","close_data":[{"sno":"1711535","status":"操作取消","amount":"100","datetime":"2026/12/8 下午 10:24:52"}]}}"#;
const DETAIL_RELEASED: &str = r#"{"RtnMsg":"","RtnValue":{"TradeID":"14829945","amount":"100","clsamt":"0","authtime":"2026/12/8 下午 10:24:16","status":"已取消","close_data":null}}"#;
const DETAIL_REFUND_QUEUED: &str = r#"{"RtnMsg":"","RtnValue":{"TradeID":"14810657","amount":"100","clsamt":"100","authtime":"2026/11/30 下午 11:13:07","status":"要關帳","close_data":[{"sno":"1699703","status":"已關帳","amount":"100","datetime":"2026/11/30 下午 11:14:16"},{"sno":"1699705","status":"要關帳","amount":"-50","datetime":"2026/12/1 下午 11:14:44"}]}}"#;
const DETAIL_WRONG_CHECK_CODE: &str = r#"{"RtnMsg":"商家檢查碼錯誤","RtnValue":null}"#;

// Stage QueryTradeInfo answers (CheckMacValue computed by ECPay).
const QUERY_PAID_G: &str = "AlipayID=&AlipayTradeNo=&amount=100&ATMAccBank=&ATMAccNo=&auth_code=777777&card4no=2222&card6no=431195&CustomField1=&CustomField2=&CustomField3=&CustomField4=&eci=0&ExecTimes=&Frequency=&gwsr=14815341&HandlingCharge=2&ItemName=Test item&MerchantID=3002607&MerchantTradeNo=HSGXFsFu3iAEFhVnjXLm&PayFrom=&PaymentDate=2026/12/02 11:14:45&PaymentNo=&PaymentType=Credit_CreditCard&PaymentTypeChargeFee=3&PeriodAmount=&PeriodType=&process_date=2026/12/02 11:14:45&red_dan=0&red_de_amt=0&red_ok_amt=0&red_yet=0&staed=0&stage=0&stast=0&StoreID=&TenpayTradeNo=&TotalSuccessAmount=&TotalSuccessTimes=&TradeAmt=100&TradeDate=2026/12/02 11:14:00&TradeNo=2612021114009298&TradeStatus=1&WebATMAccBank=&WebATMAccNo=&WebATMBankName=&CheckMacValue=A4CF729441EE360C7BC47800824A8FA25700088523A6A8D230691E28DC7DA403";
const QUERY_UNPAID_X: &str = "CustomField1=&CustomField2=&CustomField3=&CustomField4=&HandlingCharge=0&ItemName=Test item&MerchantID=3002607&MerchantTradeNo=HSXeQ02MgR4BlprfDckN&PaymentDate=&PaymentType=&PaymentTypeChargeFee=0&StoreID=&TradeAmt=100&TradeDate=2026/11/30 23:07:49&TradeNo=2611302307495642&TradeStatus=0&CheckMacValue=D0D6D11C58FD9E152681267D4F46D984CC4184CFCDDC27E2FA59BA6B0AA5AEC2";
const QUERY_NOT_FOUND: &str = "HandlingCharge=0&ItemName=&MerchantID=3002607&MerchantTradeNo=HSG5UDMx9xUGUvkABg71&PaymentDate=&PaymentType=&PaymentTypeChargeFee=0&TradeAmt=0&TradeDate=&TradeNo=&TradeStatus=10200047&CheckMacValue=662F99CD5C2648D2DE7015598FBF795E5493E8DE17663B221E131C7B1D6A99C1";
const QUERY_STALE_TIMESTAMP: &str = "HandlingCharge=0&ItemName=&MerchantID=3002607&MerchantTradeNo=HSG5UDMx9xUGUvkABg71&PaymentDate=&PaymentType=&PaymentTypeChargeFee=0&TradeAmt=0&TradeDate=&TradeNo=&TradeStatus=10200084&CheckMacValue=F8CDF84D267621FE9621943ED55257856FB5DC3A04432D3317ECEC3D733DBD04";

// Stage DoAction answers.
const DO_ACTION_SUCCEEDED: &str = "MerchantID=3002607&Merchant=3002607&MerchantTradeNo=HSGXFsFu3iAEFhVnjXLm&TradeNo=2612021114009298&RtnCode=1&RtnMsg=Succeeded.";
const DO_ACTION_ALREADY_CLOSED: &str = "MerchantID=3002607&Merchant=3002607&MerchantTradeNo=HSQrazoWHG6taAwta9Td&TradeNo=2611302312405648&RtnCode=10000002&RtnMsg=更新失敗.(error_close)";
const DO_ACTION_REFUND_BEFORE_CAPTURE: &str = "MerchantID=3002607&Merchant=3002607&MerchantTradeNo=HSHYuq69P9zxj5XWhMFT&TradeNo=2612082213375866&RtnCode=10000002&RtnMsg=更新失敗.(error_amount_R)";
const DO_ACTION_VOID_AFTER_CAPTURE: &str = "MerchantID=3002607&Merchant=3002607&MerchantTradeNo=HSHYuq69P9zxj5XWhMFT&TradeNo=2612082213375866&RtnCode=10000002&RtnMsg=更新失敗.(error_closed)";
const DO_ACTION_CAPTURE_AFTER_21_DAYS: &str = "MerchantID=3002607&Merchant=3002607&MerchantTradeNo=HSFCRdzzcfi2k912DOsM&TradeNo=2612010949016314&RtnCode=10000002&RtnMsg=更新失敗.(error_overDAY)";
const DO_ACTION_CAPTURE_AFTER_VOID: &str = "MerchantID=3002607&Merchant=3002607&MerchantTradeNo=HSPjvYMYAMjXAHQoCpU5&TradeNo=2611302310035644&RtnCode=10000002&RtnMsg=更新失敗.(error_nopay)";
const DO_ACTION_VOID_AGAIN: &str = "MerchantID=3002607&Merchant=3002607&MerchantTradeNo=45aa5475c89579748a60&TradeNo=2612211336161047&RtnCode=10000002&RtnMsg=更新失敗.(error_nopay)";
const DO_ACTION_ORDER_NOT_FOUND: &str = "MerchantID=3002607&Merchant=3002607&MerchantTradeNo=HSIJ0deG60y9WqsjeXVY&TradeNo=2612082215025872&RtnCode=0&RtnMsg=訂單不存在";
const DO_ACTION_EMPTY_TRADE_NO: &str = "MerchantID=3002607&Merchant=3002607&MerchantTradeNo=&TradeNo=&RtnCode=10200027&RtnMsg=TradeNo Error.";

// Stage notifications (CheckMacValue computed by ECPay).
const NOTIFICATION_P: &str = "CustomField1=&CustomField2=&CustomField3=&CustomField4=&MerchantID=3002607&MerchantTradeNo=HSPjvYMYAMjXAHQoCpU5&PaymentDate=2026/11/30 23:12:31&PaymentType=Credit_CreditCard&PaymentTypeChargeFee=3&RtnCode=1&RtnMsg=交易成功&SimulatePaid=0&StoreID=&TradeAmt=100&TradeDate=2026/11/30 23:10:03&TradeNo=2611302310035644&CheckMacValue=B1F99ACBE663AA4B866DE00D72BEE71A8B9C756876994CD6991A7BF2FDC1BDF6";
/// Created with `NeedExtraPaidInfo=Y`: 46 fields, mixed-case names, many empty values.
const NOTIFICATION_Q: &str = "AlipayID=&AlipayTradeNo=&amount=100&ATMAccBank=&ATMAccNo=&auth_code=777777&card4no=2222&card6no=431195&CustomField1=&CustomField2=&CustomField3=&CustomField4=&eci=0&ExecTimes=&Frequency=&gwsr=14810657&MerchantID=3002607&MerchantTradeNo=HSQrazoWHG6taAwta9Td&PayFrom=&PaymentDate=2026/11/30 23:13:12&PaymentNo=&PaymentType=Credit_CreditCard&PaymentTypeChargeFee=3&PeriodAmount=&PeriodType=&process_date=2026/11/30 23:13:12&red_dan=0&red_de_amt=0&red_ok_amt=0&red_yet=0&RtnCode=1&RtnMsg=交易成功&SimulatePaid=0&staed=0&stage=0&stast=0&StoreID=&TenpayTradeNo=&TotalSuccessAmount=&TotalSuccessTimes=&TradeAmt=100&TradeDate=2026/11/30 23:12:40&TradeNo=2611302312405648&WebATMAccBank=&WebATMAccNo=&WebATMBankName=&CheckMacValue=7B7B85EFAD8F045DD32C16D83B8746F27E4CF706E277C5E02A0A537804EAE280";
/// ECPay's resend of Q after the first delivery was refused: `RtnMsg` reads `paid` and
/// `CheckMacValue` sits in the middle of the body.
const NOTIFICATION_Q_RESEND: &str = "AlipayID=&AlipayTradeNo=&amount=100&ATMAccBank=&ATMAccNo=&auth_code=777777&card4no=2222&card6no=431195&CheckMacValue=49B86FB26DB0DB69AB722DB4CD0692773A7A57A9A8236CBF624A8F3C545882C2&CustomField1=&CustomField2=&CustomField3=&CustomField4=&eci=0&ExecTimes=&Frequency=&gwsr=14810657&MerchantID=3002607&MerchantTradeNo=HSQrazoWHG6taAwta9Td&PayFrom=&PaymentDate=2026/11/30 23:13:12&PaymentNo=&PaymentType=Credit_CreditCard&PaymentTypeChargeFee=3&PeriodAmount=&PeriodType=&process_date=2026/11/30 23:13:12&red_dan=0&red_de_amt=0&red_ok_amt=0&red_yet=0&RtnCode=1&RtnMsg=paid&SimulatePaid=0&staed=0&stage=0&stast=0&StoreID=&TenpayTradeNo=&TotalSuccessAmount=&TotalSuccessTimes=&TradeAmt=100&TradeDate=2026/11/30 23:12:40&TradeNo=2611302312405648&WebATMAccBank=&WebATMAccNo=&WebATMBankName=";

// =============================================================================
// AUTH
// =============================================================================

#[test]
fn auth_type_reads_all_four_ecpay_credentials() {
    let auth = EcpayAuthType::try_from(&stage_config()).expect("ecpay config must convert");

    assert_eq!(auth.merchant_id.peek(), "3002607");
    assert_eq!(auth.signing_keys.hash_key.peek(), "pwFHCqoQZGmho4w6");
    assert_eq!(auth.signing_keys.hash_iv.peek(), "EkRm7iFT261dpevs");
    assert_eq!(auth.credit_check_code.peek(), "46641799");
}

#[test]
fn auth_type_rejects_another_connectors_config() {
    let config = ConnectorSpecificConfig::Stripe {
        api_key: Secret::new("sk_test".to_string()),
        base_url: None,
    };

    let error = EcpayAuthType::try_from(&config).expect_err("a non-ECPay config must fail");

    assert!(matches!(
        error.current_context(),
        IntegrationError::FailedToObtainAuthType { .. }
    ));
}

// =============================================================================
// CHECKMACVALUE
// =============================================================================

/// Vector 1: the official request example, https://developers.ecpay.com.tw/?p=2902.
#[test]
fn check_mac_value_matches_official_request_example() {
    let params = [
        ("TradeDesc", "促銷方案"),
        ("PaymentType", "aio"),
        ("MerchantTradeDate", "2023/03/12 15:30:23"),
        ("MerchantTradeNo", "ecpay20230312153023"),
        ("MerchantID", "3002607"),
        ("ReturnURL", "https://www.ecpay.com.tw/receive.php"),
        ("ItemName", "Apple iphone 15"),
        ("TotalAmount", "30000"),
        ("ChoosePayment", "ALL"),
        ("EncryptType", "1"),
    ];

    assert_eq!(
        generate_check_mac_value(&params, &stage_keys()),
        "6C51C9E6888DE861FD62FB1DD17029FC742634498FD813DC43D4243B5685B840"
    );
}

/// Vector 2: the official notification example, https://developers.ecpay.com.tw/?p=2878.
/// Empty-valued fields are part of the signature.
#[test]
fn check_mac_value_matches_official_notification_example_with_empty_fields() {
    let params = [
        ("CustomField1", ""),
        ("CustomField2", ""),
        ("CustomField3", ""),
        ("CustomField4", ""),
        ("MerchantID", "3002607"),
        ("MerchantTradeNo", "D9RMXNrihUYM"),
        ("PaymentDate", "2024/12/31 12:26:09"),
        ("PaymentType", "Credit_CreditCard"),
        ("PaymentTypeChargeFee", "10"),
        ("RtnCode", "1"),
        ("RtnMsg", "交易成功"),
        ("SimulatePaid", "0"),
        ("StoreID", ""),
        ("TradeAmt", "402"),
        ("TradeDate", "2024/12/31 12:25:43"),
        ("TradeNo", "2412311225437371"),
        // A received CheckMacValue is never part of its own preimage.
        (
            "CheckMacValue",
            "85D927637935683EA756CDEF76498FEB9F5D098A7A1AC4F0CB3B3609A9D4116A",
        ),
    ];

    assert_eq!(
        generate_check_mac_value(&params, &stage_keys()),
        "85D927637935683EA756CDEF76498FEB9F5D098A7A1AC4F0CB3B3609A9D4116A"
    );
    assert!(check_mac_value_matches(&params, &stage_keys()));
}

/// Vector 3: a real stage notification with mixed-case names. Only a case-insensitive
/// sort reproduces ECPay's value (an ordinal sort puts `MerchantID` before `amount`).
#[test]
fn check_mac_value_sorts_mixed_case_names_case_insensitively() {
    let fields = EcpayFields::from_form_body(NOTIFICATION_Q.as_bytes());

    assert!(fields.has_valid_check_mac_value(&stage_keys()));
}

#[test]
fn check_mac_value_mismatch_and_absence_are_rejected() {
    let tampered = NOTIFICATION_P.replace("TradeAmt=100", "TradeAmt=1");
    let unsigned = &NOTIFICATION_P[..NOTIFICATION_P.find("&CheckMacValue").unwrap()];

    assert!(EcpayFields::from_form_body(NOTIFICATION_P.as_bytes())
        .has_valid_check_mac_value(&stage_keys()));
    assert!(
        !EcpayFields::from_form_body(tampered.as_bytes()).has_valid_check_mac_value(&stage_keys())
    );
    assert!(
        !EcpayFields::from_form_body(unsigned.as_bytes()).has_valid_check_mac_value(&stage_keys())
    );
}

/// The encoding table in https://developers.ecpay.com.tw/?p=2904 (.NET
/// `HttpUtility.UrlEncode`), lower-cased as the hash input is.
#[test]
fn ecpay_url_encode_follows_the_dotnet_table() {
    let cases = [
        ("-_.!*()", "-_.!*()"),
        ("a b", "a+b"),
        ("~", "%7e"),
        (
            "@#$%^&=+;?/\\><[]{}:,|`'\"",
            "%40%23%24%25%5e%26%3d%2b%3b%3f%2f%5c%3e%3c%5b%5d%7b%7d%3a%2c%7c%60%27%22",
        ),
        ("促銷", "%e4%bf%83%e9%8a%b7"),
        ("AZaz09", "azaz09"),
    ];

    for (input, expected) in cases {
        assert_eq!(
            ecpay_url_encode(input).to_lowercase(),
            expected,
            "input {input:?}"
        );
    }
}

/// Signing serializes the request and signs those same pairs: a request shaped like the
/// official example (Vector 1) must carry the official CheckMacValue.
#[test]
fn signed_request_signs_exactly_the_fields_it_sends() {
    #[derive(serde::Serialize)]
    struct OfficialExample {
        #[serde(rename = "TradeDesc")]
        trade_desc: &'static str,
        #[serde(rename = "PaymentType")]
        payment_type: &'static str,
        #[serde(rename = "MerchantTradeDate")]
        merchant_trade_date: &'static str,
        #[serde(rename = "MerchantTradeNo")]
        merchant_trade_no: &'static str,
        #[serde(rename = "MerchantID")]
        merchant_id: &'static str,
        #[serde(rename = "ReturnURL")]
        return_url: &'static str,
        #[serde(rename = "ItemName")]
        item_name: &'static str,
        #[serde(rename = "TotalAmount")]
        total_amount: i64,
        #[serde(rename = "ChoosePayment")]
        choose_payment: &'static str,
        #[serde(rename = "EncryptType")]
        encrypt_type: i64,
    }

    let signed = EcpaySigned::sign(
        OfficialExample {
            trade_desc: "促銷方案",
            payment_type: "aio",
            merchant_trade_date: "2023/03/12 15:30:23",
            merchant_trade_no: "ecpay20230312153023",
            merchant_id: "3002607",
            return_url: "https://www.ecpay.com.tw/receive.php",
            item_name: "Apple iphone 15",
            total_amount: 30000,
            choose_payment: "ALL",
            encrypt_type: 1,
        },
        &stage_keys(),
    )
    .unwrap();
    let form = signed.into_form_fields().unwrap();

    assert_eq!(
        form["CheckMacValue"],
        "6C51C9E6888DE861FD62FB1DD17029FC742634498FD813DC43D4243B5685B840"
    );
    assert_eq!(form["TotalAmount"], "30000");
    assert_eq!(form.len(), 11);
}

// =============================================================================
// AMOUNT, IDS, TIME, TEXT
// =============================================================================

#[test]
fn amount_converts_whole_twd_minor_units_to_dollars() {
    let amount = EcpayAmount::from_money(&money(10000, Currency::TWD)).unwrap();

    assert_eq!(amount.to_string(), "100");
}

#[test]
fn amount_rejects_fractional_twd() {
    // TWD 100.50: TotalAmount only takes integers (https://developers.ecpay.com.tw/?p=2862).
    let error = EcpayAmount::from_money(&money(10050, Currency::TWD))
        .expect_err("fractional TWD must be rejected, not rounded");

    assert!(matches!(
        error.current_context(),
        IntegrationError::InvalidDataFormat {
            field_name: "amount",
            ..
        }
    ));
}

#[test]
fn amount_rejects_currencies_other_than_twd() {
    let error = EcpayAmount::from_money(&money(10000, Currency::USD))
        .expect_err("non-TWD must be rejected");

    assert!(matches!(
        error.current_context(),
        IntegrationError::NotSupported { .. }
    ));
}

#[test]
fn amount_reported_by_ecpay_converts_back_to_minor_units() {
    // ECPay reports TradeAmt=100 for a TWD 100 order (seen on stage).
    let money = EcpayAmount::from_wire("100")
        .and_then(EcpayAmount::to_money)
        .unwrap();

    assert_eq!(money.amount(), MinorUnit::new(10000));
    assert_eq!(money.currency(), Currency::TWD);
    assert!(EcpayAmount::from_wire("10.5").is_none());
}

/// ECPay: at most 20 letters and digits, unique per merchant, and an order that failed
/// cannot be paid again under its number (ECPay technical support, 2026-12-08).
#[test]
fn merchant_trade_no_is_20_letters_and_digits_and_new_every_time() {
    let first = EcpayMerchantTradeNo::generate().into_string();
    let second = EcpayMerchantTradeNo::generate().into_string();

    for number in [&first, &second] {
        assert_eq!(number.len(), 20, "{number}");
        assert!(
            number.chars().all(|c| c.is_ascii_alphanumeric()),
            "{number}"
        );
    }
    assert_ne!(first, second);
}

#[test]
fn ecpay_times_are_taiwan_time() {
    // 03:14 UTC is 11:14 in Taiwan (UTC+8).
    assert_eq!(
        to_ecpay_date_time(datetime!(2026-12-02 03:14:00)).unwrap(),
        "2026/12/02 11:14:00"
    );
    assert_eq!(
        from_ecpay_date_time("2026/12/02 11:14:00"),
        Some(datetime!(2026-12-02 03:14:00))
    );
    assert_eq!(from_ecpay_date_time(""), None);
}

#[test]
fn free_text_keeps_letters_digits_and_single_spaces() {
    assert_eq!(
        sanitize_text("Apple iPhone 15 (128GB); rm -rf /", 400),
        "Apple iPhone 15 128GB rm rf"
    );
    assert_eq!(sanitize_text("綠界 測試商品#1", 400), "綠界 測試商品 1");
    assert_eq!(sanitize_text("abcdef", 3), "abc");
}

#[test]
fn rtn_msg_reason_reads_the_parenthesised_token() {
    assert_eq!(
        rtn_msg_reason("更新失敗.(error_close)"),
        Some("error_close")
    );
    assert_eq!(
        rtn_msg_reason("更新失敗.(error_amount_R)"),
        Some("error_amount_R")
    );
    assert_eq!(rtn_msg_reason("訂單不存在"), None);
    assert_eq!(rtn_msg_reason("Succeeded."), None);
}

// =============================================================================
// RECEIVED FIELDS
// =============================================================================

#[test]
fn api_responses_keep_raw_values_and_a_literal_plus() {
    // ECPay sends API response values unencoded; a `+` is a plus, as in ECPay's PHP SDK.
    let fields = EcpayFields::from_api_response(
        "ItemName=A+B&TradeDate=2026/12/02 11:14:00&RtnMsg=訂單不存在".as_bytes(),
    );

    assert_eq!(fields.get("ItemName"), Some("A+B"));
    assert_eq!(fields.get("TradeDate"), Some("2026/12/02 11:14:00"));
    assert_eq!(fields.get("RtnMsg"), Some("訂單不存在"));
}

#[test]
fn real_query_trade_info_answers_verify() {
    for body in [
        QUERY_PAID_G,
        QUERY_UNPAID_X,
        QUERY_NOT_FOUND,
        QUERY_STALE_TIMESTAMP,
    ] {
        let fields = EcpayFields::from_api_response(body.as_bytes());
        assert!(fields.has_valid_check_mac_value(&stage_keys()), "{body}");
    }
}

// =============================================================================
// AUTHORIZE
// =============================================================================

fn checkout_form(router: &AuthorizeRouter) -> (String, HashMap<String, String>) {
    let result = handle_authorize_response(
        router,
        None,
        Response {
            headers: None,
            response: bytes::Bytes::new(),
            status_code: 200,
        },
    )
    .expect("authorize");
    assert_eq!(
        result.resource_common_data.status,
        AttemptStatus::AuthenticationPending
    );
    match result.response.expect("redirect") {
        PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(id),
            redirection_data: Some(form),
            ..
        } => match *form {
            RedirectForm::Form {
                endpoint,
                method,
                form_fields,
            } => {
                assert_eq!(
                    endpoint,
                    "https://payment-stage.ecpay.com.tw/Cashier/AioCheckOut/V5"
                );
                assert_eq!(method, common_utils::Method::Post);
                assert_eq!(form_fields["MerchantTradeNo"], id);
                (id, form_fields)
            }
            other => panic!("expected a form redirect, got {other:?}"),
        },
        other => panic!("expected a transaction response with a redirect, got {other:?}"),
    }
}

#[test]
fn authorize_returns_a_signed_checkout_form() {
    let mut router = authorize_router(authorize_request());
    router.resource_common_data.description = Some("Coffee beans (1kg)".to_string());

    let (merchant_trade_no, form) = checkout_form(&router);

    assert_eq!(merchant_trade_no.len(), 20);
    assert_eq!(form["MerchantID"], "3002607");
    assert_eq!(form["PaymentType"], "aio");
    assert_eq!(form["TotalAmount"], "100");
    assert_eq!(form["ChoosePayment"], "Credit");
    assert_eq!(form["EncryptType"], "1");
    assert_eq!(form["NeedExtraPaidInfo"], "Y");
    // ECPay captures a UnionPay payment at once, so the option is hidden.
    assert_eq!(form["UnionPay"], "2");
    assert_eq!(
        form["ReturnURL"],
        "https://hs.example.test/webhooks/merchant_1/mca_1"
    );
    assert_eq!(
        form["OrderResultURL"],
        "https://hs.example.test/payments/pay_1/merchant_1/redirect/response/ecpay"
    );
    assert_eq!(form["ClientBackURL"], form["OrderResultURL"]);
    assert_eq!(form["TradeDesc"], "Coffee beans 1kg");
    assert_eq!(form["ItemName"], "Coffee beans 1kg");
    assert!(from_ecpay_date_time(&form["MerchantTradeDate"]).is_some());
    // The form carries a CheckMacValue over exactly its own fields.
    let pairs: Vec<(&str, &str)> = form.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert!(check_mac_value_matches(&pairs, &stage_keys()));
    assert_eq!(form.len(), 15);
}

/// A retried payment, or a second merchant on the same ECPay account, can repeat the
/// caller's reference. Each order still needs its own number, or ECPay refuses the second
/// one as a duplicate and the shopper cannot pay.
#[test]
fn authorize_gives_every_order_its_own_number_even_for_a_repeated_reference() {
    let router = authorize_router(authorize_request());

    let (first, _) = checkout_form(&router);
    let (second, _) = checkout_form(&router);

    assert_ne!(first, second);
}

#[test]
fn authorize_item_name_lists_products() {
    let mut router = authorize_router(authorize_request());
    router.resource_common_data.order_details = Some(vec![
        OrderDetailsWithAmount {
            product_name: "Drip coffee".to_string(),
            ..Default::default()
        },
        OrderDetailsWithAmount {
            product_name: "濾掛咖啡 #2".to_string(),
            ..Default::default()
        },
    ]);

    let (_, form) = checkout_form(&router);

    assert_eq!(form["ItemName"], "Drip coffee#濾掛咖啡 2");
    assert_eq!(form["TradeDesc"], "Online payment");
}

/// A paid order is only authorized, and nothing captures it unless the merchant asks. An
/// absent capture method means automatic, so it is refused like `Automatic`: accepting it
/// would leave the caller waiting for money that is never captured.
#[test]
fn authorize_accepts_only_manual_capture() {
    use common_enums::CaptureMethod;

    let validate = |capture_method| {
        validate_authorize_request(&authorize_router(PaymentsAuthorizeData {
            capture_method,
            ..authorize_request()
        }))
    };

    assert!(validate(Some(CaptureMethod::Manual)).is_ok());
    for refused in [
        Some(CaptureMethod::Automatic),
        Some(CaptureMethod::SequentialAutomatic),
        Some(CaptureMethod::ManualMultiple),
        Some(CaptureMethod::Scheduled),
        None,
    ] {
        let error = validate(refused).expect_err("only manual capture is supported");
        assert!(
            matches!(
                error.current_context(),
                IntegrationError::CaptureMethodNotSupported { .. }
            ),
            "{refused:?}"
        );
        // Hyperswitch shows this text to the merchant. It appends "is not supported by ecpay"
        // to a text without the connector's name, which garbles a full sentence.
        let context = error.current_context().integration_context();
        let text = context.additional_context.as_deref().unwrap();
        let method = refused.unwrap_or_default();
        assert!(
            text.contains(&format!("{method} capture is not supported by ecpay")),
            "{text}"
        );
    }
}

#[test]
fn authorize_rejects_what_ecpay_aio_cannot_do() {
    let knet = PaymentsAuthorizeData {
        payment_method_data: PaymentMethodData::CardRedirect(CardRedirectData::Knet {}),
        ..authorize_request()
    };
    let error = validate_authorize_request(&authorize_router(knet)).expect_err("knet");
    assert!(matches!(
        error.current_context(),
        IntegrationError::NotImplemented(..)
    ));

    let usd = PaymentsAuthorizeData {
        money: money(10000, Currency::USD),
        currency: Currency::USD,
        ..authorize_request()
    };
    let error = validate_authorize_request(&authorize_router(usd)).expect_err("usd");
    assert!(matches!(
        error.current_context(),
        IntegrationError::NotSupported { .. }
    ));

    let no_webhook = PaymentsAuthorizeData {
        webhook_url: None,
        ..authorize_request()
    };
    assert!(validate_authorize_request(&authorize_router(no_webhook)).is_err());

    assert!(validate_authorize_request(&authorize_router(authorize_request())).is_ok());
}

// =============================================================================
// PSYNC
// =============================================================================

#[test]
fn trade_outcome_classifies_every_trade_status() {
    let created = datetime!(2026-12-02 03:14:00);
    let cases = [
        (
            EcpayTradeStatus::Paid,
            Some(created),
            created,
            EcpayTradeOutcome::Paid,
        ),
        (
            EcpayTradeStatus::Unpaid,
            Some(created),
            created,
            EcpayTradeOutcome::AwaitingShopper,
        ),
        // Exactly at the window: still waiting. One second past it: expired.
        (
            EcpayTradeStatus::Unpaid,
            Some(created),
            created + UNPAID_ORDER_EXPIRY,
            EcpayTradeOutcome::AwaitingShopper,
        ),
        (
            EcpayTradeStatus::Unpaid,
            Some(created),
            created + UNPAID_ORDER_EXPIRY + time::Duration::seconds(1),
            EcpayTradeOutcome::Expired,
        ),
        (
            EcpayTradeStatus::Unpaid,
            None,
            created,
            EcpayTradeOutcome::Inconclusive,
        ),
        (
            EcpayTradeStatus::NotEstablished,
            None,
            created,
            EcpayTradeOutcome::Failed,
        ),
        (
            EcpayTradeStatus::OrderNotFound,
            None,
            created,
            EcpayTradeOutcome::AwaitingShopper,
        ),
        (
            EcpayTradeStatus::CheckMacValueError,
            None,
            created,
            EcpayTradeOutcome::Inconclusive,
        ),
        (
            EcpayTradeStatus::TimeStampExpired,
            None,
            created,
            EcpayTradeOutcome::Inconclusive,
        ),
        (
            EcpayTradeStatus::Unknown,
            None,
            created,
            EcpayTradeOutcome::Inconclusive,
        ),
    ];
    for (status, trade_date, now, expected) in cases {
        assert_eq!(
            trade_outcome(status, trade_date, now),
            expected,
            "{status:?}"
        );
    }
    assert_eq!(UNPAID_ORDER_EXPIRY, time::Duration::hours(24));
}

#[test]
fn unknown_trade_status_code_deserializes_as_unknown() {
    let fields = EcpayFields::from_api_response(b"MerchantTradeNo=X&TradeStatus=10299999");

    let info: EcpayTradeInfo = fields.to_typed().unwrap();

    assert_eq!(info.trade_status, EcpayTradeStatus::Unknown);
}

/// The answer `body` to a sync of `router`, read the way the connector reads it.
fn sync_answer(
    router: &SyncRouter,
    body: &str,
) -> Result<SyncRouter, error_stack::Report<ConnectorError>> {
    ConnectorIntegrationV2::<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>::handle_response_v2(
        Ecpay::<DefaultPCIHolder>::new(),
        router,
        None,
        Response {
            headers: None,
            response: bytes::Bytes::copy_from_slice(body.as_bytes()),
            status_code: 200,
        },
    )
}

/// The URL and the form fields a sync of `router` sends.
fn sync_request(router: &SyncRouter) -> (String, HashMap<String, String>) {
    let request = ConnectorIntegrationV2::<
        PSync,
        PaymentFlowData,
        PaymentsSyncData,
        PaymentsResponseData,
    >::build_request_v2(Ecpay::<DefaultPCIHolder>::new(), router)
    .unwrap()
    .unwrap();
    let body = request.body.unwrap().get_inner_value();
    let form = url::form_urlencoded::parse(body.peek().as_bytes())
        .into_owned()
        .collect();
    (request.url, form)
}

fn psync(body: &str, queried: &str) -> Result<SyncRouter, error_stack::Report<ConnectorError>> {
    sync_answer(&sync_router(queried), body)
}

#[test]
fn psync_paid_order_is_authorized_and_records_trade_no_and_gwsr() {
    let result = psync(QUERY_PAID_G, "HSGXFsFu3iAEFhVnjXLm").unwrap();

    assert_eq!(
        result.resource_common_data.status,
        AttemptStatus::Authorized
    );
    match result.response.unwrap() {
        PaymentsResponseData::TransactionResponse {
            resource_id,
            connector_metadata,
            connector_response_reference_id,
            ..
        } => {
            assert!(
                matches!(resource_id, ResponseId::ConnectorTransactionId(id) if id == "HSGXFsFu3iAEFhVnjXLm")
            );
            assert_eq!(
                connector_response_reference_id.as_deref(),
                Some("2612021114009298")
            );
            assert_eq!(
                connector_metadata,
                Some(json!({"trade_no": "2612021114009298", "gwsr": "14815341", "trade_amt": 100}))
            );
        }
        other => panic!("unexpected {other:?}"),
    }
    let integrity = result.request.integrity_object.unwrap();
    assert_eq!(integrity.amount, MinorUnit::new(10000));
    assert_eq!(integrity.currency, Currency::TWD);
}

#[test]
fn psync_unpaid_order_past_the_window_is_expired() {
    // This order was created on 2026-11-30 and never paid; ECPay still reports TradeStatus=0.
    let result = psync(QUERY_UNPAID_X, "HSXeQ02MgR4BlprfDckN").unwrap();

    assert_eq!(result.resource_common_data.status, AttemptStatus::Expired);
    let error = result.response.unwrap_err();
    assert_eq!(error.code, PAYMENT_PAGE_EXPIRED);
    assert_eq!(
        error.attempt_status,
        Some(FlowStatus::Payment(AttemptStatus::Expired))
    );
}

#[test]
fn psync_order_not_yet_submitted_is_still_awaiting_the_shopper() {
    let result = psync(QUERY_NOT_FOUND, "HSG5UDMx9xUGUvkABg71").unwrap();

    assert_eq!(
        result.resource_common_data.status,
        AttemptStatus::AuthenticationPending
    );
    assert!(result.response.is_ok());
    // "No such order" echoes TradeAmt=0, which must not be compared.
    assert!(result.request.integrity_object.is_none());
}

#[test]
fn psync_request_level_error_leaves_the_status_unchanged() {
    let result = psync(QUERY_STALE_TIMESTAMP, "HSG5UDMx9xUGUvkABg71").unwrap();

    assert_eq!(
        result.resource_common_data.status,
        AttemptStatus::AuthenticationPending
    );
    let error = result.response.unwrap_err();
    assert_eq!(error.code, "10200084");
    assert_eq!(error.attempt_status, None);
    // The answer echoes TradeAmt=0. The server compares amounts on every answer, error
    // or not, so comparing this one would mark the payment IntegrityFailure.
    assert!(result.request.integrity_object.is_none());
}

#[test]
fn psync_rejects_a_tampered_or_foreign_answer() {
    let tampered = QUERY_UNPAID_X.replace("TradeStatus=0", "TradeStatus=1");
    assert!(psync(&tampered, "HSXeQ02MgR4BlprfDckN").is_err());
    // A genuine answer about another order.
    assert!(psync(QUERY_PAID_G, "HSXeQ02MgR4BlprfDckN").is_err());
}

#[test]
fn psync_request_signs_the_queried_merchant_trade_no() {
    let (url, form) = sync_request(&sync_router("HSGXFsFu3iAEFhVnjXLm"));

    assert_eq!(url, format!("{STAGE_BASE_URL}/Cashier/QueryTradeInfo/V5"));
    assert_eq!(form["MerchantTradeNo"], "HSGXFsFu3iAEFhVnjXLm");
    assert_eq!(form["PlatformID"], "");
    assert!(form["TimeStamp"].parse::<i64>().is_ok());
    let pairs: Vec<(&str, &str)> = form.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert!(check_mac_value_matches(&pairs, &stage_keys()));
}

/// A sync of an order already recorded as paid: Hyperswitch sends the metadata back.
fn paid_sync_router(gwsr: &str) -> SyncRouter {
    let mut router = sync_router("HSGXFsFu3iAEFhVnjXLm");
    router.request.connector_feature_data = Some(common_utils::pii::SecretSerdeValue::new(json!({
        "trade_no": "2612021114009298",
        "gwsr": gwsr,
        "trade_amt": 100
    })));
    router
}

/// QueryTradeInfo keeps answering "paid" after the capture, so an order known to be paid is
/// followed with the card transaction detail instead.
#[test]
fn psync_of_a_paid_order_queries_its_credit_detail() {
    let (url, form) = sync_request(&paid_sync_router("14815341"));

    assert_eq!(url, format!("{STAGE_BASE_URL}/CreditDetail/QueryTrade/V2"));
    assert_eq!(form["MerchantID"], "3002607");
    assert_eq!(form["CreditRefundId"], "14815341");
    assert_eq!(form["CreditAmount"], "100");
    assert_eq!(form["CreditCheckCode"], "46641799");
    let pairs: Vec<(&str, &str)> = form.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert!(check_mac_value_matches(&pairs, &stage_keys()));
}

#[test]
fn psync_with_unusable_feature_data_queries_the_order() {
    let mut router = sync_router("HSGXFsFu3iAEFhVnjXLm");
    router.request.connector_feature_data = Some(common_utils::pii::SecretSerdeValue::new(
        json!({"unrelated": "value"}),
    ));

    let (url, _) = sync_request(&router);

    assert_eq!(url, format!("{STAGE_BASE_URL}/Cashier/QueryTradeInfo/V5"));
    assert_eq!(
        sync_answer(&router, QUERY_PAID_G)
            .unwrap()
            .resource_common_data
            .status,
        AttemptStatus::Authorized
    );
}

/// Real stage answers for each state an authorization goes through.
#[test]
fn psync_of_a_paid_order_reports_its_capture_or_void() {
    for (gwsr, answer, expected) in [
        ("14815341", DETAIL_AUTHORIZED, AttemptStatus::Authorized),
        ("14815341", DETAIL_CAPTURE_QUEUED, AttemptStatus::Charged),
        ("14815341", DETAIL_CAPTURED, AttemptStatus::Charged),
        // The capture was cancelled with `E`: the authorization still stands.
        (
            "14829945",
            DETAIL_CAPTURE_CANCELLED,
            AttemptStatus::Authorized,
        ),
        ("14829945", DETAIL_RELEASED, AttemptStatus::Voided),
        // A queued refund makes the order's own status "to be closed" again.
        ("14810657", DETAIL_REFUND_QUEUED, AttemptStatus::Charged),
    ] {
        let result = sync_answer(&paid_sync_router(gwsr), answer).unwrap();

        assert_eq!(result.resource_common_data.status, expected, "{answer}");
        assert!(result.response.is_ok(), "{answer}");
    }
}

#[test]
fn psync_of_a_paid_order_keeps_its_metadata_and_reports_its_amount() {
    let result = sync_answer(&paid_sync_router("14815341"), DETAIL_CAPTURED).unwrap();

    match result.response.unwrap() {
        PaymentsResponseData::TransactionResponse {
            resource_id,
            connector_metadata,
            connector_response_reference_id,
            ..
        } => {
            assert!(
                matches!(resource_id, ResponseId::ConnectorTransactionId(id) if id == "HSGXFsFu3iAEFhVnjXLm")
            );
            assert_eq!(
                connector_response_reference_id.as_deref(),
                Some("2612021114009298")
            );
            assert_eq!(
                connector_metadata,
                Some(json!({"trade_no": "2612021114009298", "gwsr": "14815341", "trade_amt": 100}))
            );
        }
        other => panic!("unexpected {other:?}"),
    }
    let integrity = result.request.integrity_object.unwrap();
    assert_eq!(integrity.amount, MinorUnit::new(10000));
    assert_eq!(integrity.currency, Currency::TWD);
}

/// Derived from [`DETAIL_AUTHORIZED`] and [`DETAIL_CAPTURE_QUEUED`]: states ECPay lists but
/// stage never showed, and ones it does not list.
#[test]
fn psync_of_a_paid_order_concludes_nothing_from_an_unclear_answer() {
    for answer in [
        DETAIL_WRONG_CHECK_CODE.to_string(),
        r#"{"RtnMsg":"","RtnValue":null}"#.to_string(),
        DETAIL_AUTHORIZED.replace("已授權", "未授權"),
        DETAIL_AUTHORIZED.replace("已授權", "處理中"),
        DETAIL_CAPTURE_QUEUED.replace("要關帳", "處理中"),
    ] {
        let mut router = paid_sync_router("14815341");
        router.resource_common_data.status = AttemptStatus::Authorized;

        let result = sync_answer(&router, &answer).unwrap();

        assert_eq!(
            result.resource_common_data.status,
            AttemptStatus::Authorized,
            "{answer}"
        );
        assert!(result.request.integrity_object.is_none(), "{answer}");
        assert_eq!(
            result.response.unwrap_err().attempt_status,
            None,
            "{answer}"
        );
    }
}

/// Derived from [`DETAIL_AUTHORIZED`]: stage never closes an order by itself, so an answer
/// about an auto-closed one was never recorded. The order's own status is enough.
#[test]
fn psync_of_a_closed_order_without_a_close_record_is_charged() {
    let answer = DETAIL_AUTHORIZED.replace("已授權", "已關帳");

    let result = sync_answer(&paid_sync_router("14815341"), &answer).unwrap();

    assert_eq!(result.resource_common_data.status, AttemptStatus::Charged);
}

#[test]
fn psync_of_a_paid_order_shows_why_the_detail_query_failed() {
    let result = sync_answer(&paid_sync_router("14815341"), DETAIL_WRONG_CHECK_CODE).unwrap();

    assert_eq!(result.response.unwrap_err().message, "商家檢查碼錯誤");
}

/// The docs say a failed query returns an "empty value", without saying which one. Stage
/// answered null; an empty string has to read the same.
#[test]
fn a_failed_detail_query_may_answer_an_empty_string() {
    let answer = r#"{"RtnMsg":"error_nopay","RtnValue":""}"#;

    let payment = sync_answer(&paid_sync_router("14815341"), answer).unwrap();
    assert_eq!(payment.response.unwrap_err().message, "error_nopay");

    let refund = rsync(answer);
    assert_eq!(refund.resource_common_data.status, RefundStatus::Pending);
    assert_eq!(refund.response.unwrap_err().message, "error_nopay");
}

#[test]
fn psync_rejects_an_answer_to_another_query() {
    // Another authorization.
    assert!(sync_answer(&paid_sync_router("14829945"), DETAIL_CAPTURED).is_err());
    // The other API's answer, either way round.
    assert!(sync_answer(&paid_sync_router("14815341"), QUERY_PAID_G).is_err());
    assert!(psync(DETAIL_CAPTURED, "HSGXFsFu3iAEFhVnjXLm").is_err());
}

// =============================================================================
// DOACTION: CAPTURE / VOID / REFUND
// =============================================================================

#[test]
fn do_action_outcomes_follow_rtn_code() {
    let outcome = |body: &str| {
        EcpayFields::from_api_response(body.as_bytes())
            .to_typed::<EcpayDoActionResult>()
            .unwrap()
            .outcome()
    };

    assert_eq!(
        outcome(DO_ACTION_SUCCEEDED),
        EcpayDoActionOutcome::Succeeded
    );
    assert_eq!(
        outcome(DO_ACTION_ALREADY_CLOSED),
        EcpayDoActionOutcome::Refused {
            reason: Some("error_close".to_string())
        }
    );
    assert_eq!(
        outcome(DO_ACTION_VOID_AFTER_CAPTURE),
        EcpayDoActionOutcome::Refused {
            reason: Some("error_closed".to_string())
        }
    );
    assert_eq!(
        outcome(DO_ACTION_ORDER_NOT_FOUND),
        EcpayDoActionOutcome::Rejected
    );
    assert_eq!(
        outcome(DO_ACTION_EMPTY_TRADE_NO),
        EcpayDoActionOutcome::Rejected
    );
}

fn capture_router() -> CaptureRouter {
    payment_router(PaymentsCaptureData {
        capture_money: money(10000, Currency::TWD),
        currency: Currency::TWD,
        connector_transaction_id: ResponseId::ConnectorTransactionId(
            "HSGXFsFu3iAEFhVnjXLm".to_string(),
        ),
        connector_feature_data: Some(order_g_feature_data()),
        ..Default::default()
    })
}

fn capture(body: &str) -> CaptureRouter {
    CaptureRouter::try_from(ResponseRouterData {
        response: EcpayDoActionResponse(EcpayFields::from_api_response(body.as_bytes())),
        router_data: capture_router(),
        http_code: 200,
    })
    .unwrap()
}

#[test]
fn capture_request_sends_action_c_with_trade_no() {
    let form = EcpayCaptureRequest::try_from(wrap(capture_router()))
        .unwrap()
        .into_form_fields()
        .unwrap();

    assert_eq!(form["Action"], "C");
    assert_eq!(form["TradeNo"], "2612021114009298");
    assert_eq!(form["MerchantTradeNo"], "HSGXFsFu3iAEFhVnjXLm");
    assert_eq!(form["TotalAmount"], "100");
}

#[test]
fn capture_refuses_partial_amounts_and_missing_metadata() {
    let mut partial = capture_router();
    partial.request.capture_money = money(5000, Currency::TWD);
    assert!(matches!(
        EcpayCaptureRequest::try_from(wrap(partial))
            .unwrap_err()
            .current_context(),
        IntegrationError::NotSupported { .. }
    ));

    let mut no_metadata = capture_router();
    no_metadata.request.connector_feature_data = None;
    assert!(matches!(
        EcpayCaptureRequest::try_from(wrap(no_metadata))
            .unwrap_err()
            .current_context(),
        IntegrationError::MissingRequiredField { .. }
    ));
}

#[test]
fn capture_of_an_already_closed_order_is_charged() {
    assert_eq!(
        capture(DO_ACTION_SUCCEEDED).resource_common_data.status,
        AttemptStatus::Charged
    );
    // `error_close`: ECPay has already captured it; a repeated capture never charges twice.
    let closed = capture(DO_ACTION_ALREADY_CLOSED);
    assert_eq!(closed.resource_common_data.status, AttemptStatus::Charged);
    assert!(closed.response.is_ok());
}

/// ECPay did not capture, so the shopper's card is still authorized. Hyperswitch ends the
/// payment as failed on `CaptureFailed`, and on an error without a status, so the status has
/// to be said: it is what lets the merchant capture again or release the authorization.
#[test]
fn capture_that_ecpay_did_not_make_keeps_the_payment_authorized() {
    for (body, code) in [
        (DO_ACTION_ORDER_NOT_FOUND, "0"),
        (DO_ACTION_CAPTURE_AFTER_21_DAYS, "10000002"),
    ] {
        let result = capture(body);

        assert_eq!(
            result.resource_common_data.status,
            AttemptStatus::Authorized,
            "{body}"
        );
        let error = result.response.unwrap_err();
        assert_eq!(error.code, code);
        assert_eq!(
            error.attempt_status,
            Some(FlowStatus::Payment(AttemptStatus::Authorized)),
            "{body}"
        );
    }
}

/// The authorization was released, so there is nothing left to capture.
#[test]
fn capture_of_a_released_authorization_fails() {
    let failed = capture(DO_ACTION_CAPTURE_AFTER_VOID);

    assert_eq!(
        failed.resource_common_data.status,
        AttemptStatus::CaptureFailed
    );
    assert_eq!(
        failed.response.unwrap_err().attempt_status,
        Some(FlowStatus::Payment(AttemptStatus::CaptureFailed))
    );
}

#[test]
fn capture_after_21_days_explains_the_limit() {
    let error = capture(DO_ACTION_CAPTURE_AFTER_21_DAYS)
        .response
        .unwrap_err();

    assert!(error.reason.unwrap().contains("21 days"));
}

fn error_response<F, Req>(status_code: u16) -> domain_types::router_data::ErrorResponse
where
    Ecpay<DefaultPCIHolder>: ConnectorIntegrationV2<F, PaymentFlowData, Req, PaymentsResponseData>,
{
    ConnectorIntegrationV2::<F, PaymentFlowData, Req, PaymentsResponseData>::get_error_response_v2(
        Ecpay::<DefaultPCIHolder>::new(),
        Response {
            headers: None,
            response: bytes::Bytes::new(),
            status_code,
        },
        None,
        &stage_config(),
    )
    .unwrap()
}

/// ECPay answers HTTP 403 when it is called too often, without doing anything: a merchant
/// that captures a day's orders in one go must not see the rest of them fail.
#[test]
fn rate_limited_capture_and_void_keep_the_payment_authorized() {
    let authorized = Some(FlowStatus::Payment(AttemptStatus::Authorized));

    assert_eq!(
        error_response::<Capture, PaymentsCaptureData>(403).attempt_status,
        authorized
    );
    assert_eq!(
        error_response::<Void, PaymentVoidData>(403).attempt_status,
        authorized
    );
    // Reported as 429: Hyperswitch does not read the status of a non-2xx answer, and ends the
    // payment as failed when a capture answers 403.
    assert_eq!(
        error_response::<Capture, PaymentsCaptureData>(403).status_code,
        429
    );
    // A server error leaves the outcome unknown: no status, so the caller syncs.
    assert_eq!(
        error_response::<Capture, PaymentsCaptureData>(500).status_code,
        500
    );
    assert_eq!(
        error_response::<Capture, PaymentsCaptureData>(500).attempt_status,
        None
    );
    assert_eq!(
        error_response::<Void, PaymentVoidData>(500).attempt_status,
        None
    );
    // The limit says nothing about the payment on a sync.
    assert_eq!(
        error_response::<PSync, PaymentsSyncData>(403).attempt_status,
        None
    );
}

/// ECPay documents only the HTTP status of its rate limit, so the connector names the error.
#[test]
fn rate_limit_has_its_own_error_code() {
    let limited = error_response::<PSync, PaymentsSyncData>(403);

    assert_eq!(limited.code, "CONNECTOR_RATE_LIMITED");
    assert!(limited.message.contains("wait 30 minutes"));
    assert_eq!(
        error_response::<PSync, PaymentsSyncData>(500).code,
        common_utils::consts::NO_ERROR_CODE
    );
}

fn void(body: &str) -> VoidRouter {
    VoidRouter::try_from(ResponseRouterData {
        response: EcpayDoActionResponse(EcpayFields::from_api_response(body.as_bytes())),
        router_data: payment_router(void_request(Some(order_g_feature_data()))),
        http_code: 200,
    })
    .unwrap()
}

#[test]
fn void_sends_action_n_for_the_whole_order() {
    let form = EcpayVoidRequest::try_from(wrap(payment_router::<Void, _>(void_request(Some(
        order_g_feature_data(),
    )))))
    .unwrap()
    .into_form_fields()
    .unwrap();

    assert_eq!(form["Action"], "N");
    assert_eq!(form["TotalAmount"], "100");
}

#[test]
fn void_of_an_unpaid_order_is_refused_with_the_reason() {
    // Before the shopper pays, ECPay has no TradeNo for the order, so nothing can be
    // released. Cancelling locally is unsafe: the shopper can still pay on the open page.
    let error = EcpayVoidRequest::try_from(wrap(payment_router::<Void, _>(void_request(None))))
        .unwrap_err();

    match error.current_context() {
        IntegrationError::NotSupported {
            message, context, ..
        } => {
            assert!(message.contains("unpaid"), "{message}");
            let action = context.suggested_action.as_deref().unwrap_or_default();
            // An order the shopper reached expires on a sync after a day; a checkout form
            // that was never submitted leaves no order at ECPay, so it never expires.
            assert!(action.contains("expired a day after"), "{action}");
            assert!(action.contains("never submitted"), "{action}");
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn accepted_void_is_voided() {
    assert_eq!(
        void(DO_ACTION_SUCCEEDED).resource_common_data.status,
        AttemptStatus::Voided
    );
}

/// The first answer was lost, so the merchant voids again: ECPay holds nothing any more, which
/// is what the void asked for.
#[test]
fn void_of_a_released_authorization_is_voided() {
    let repeated = void(DO_ACTION_VOID_AGAIN);

    assert_eq!(repeated.resource_common_data.status, AttemptStatus::Voided);
    assert!(repeated.response.is_ok());
}

/// `error_closed`: ECPay has already captured the order, for example by the account's daily
/// auto-close. Hyperswitch ends a payment as failed on `VoidFailed`, which would hide that
/// the shopper was charged. Kept authorized, the next sync reports the capture.
#[test]
fn void_of_a_captured_order_keeps_the_status_and_points_to_a_refund() {
    let refused = void(DO_ACTION_VOID_AFTER_CAPTURE);

    assert_eq!(
        refused.resource_common_data.status,
        AttemptStatus::Authorized
    );
    let error = refused.response.unwrap_err();
    assert_eq!(
        error.attempt_status,
        Some(FlowStatus::Payment(AttemptStatus::Authorized))
    );
    let reason = error.reason.unwrap();
    assert!(reason.contains("already captured"), "{reason}");
    assert!(reason.contains("refund"), "{reason}");
}

#[test]
fn void_not_acted_on_keeps_the_payment_authorized() {
    let result = void(DO_ACTION_ORDER_NOT_FOUND);

    assert_eq!(
        result.resource_common_data.status,
        AttemptStatus::Authorized
    );
    assert_eq!(
        result.response.unwrap_err().attempt_status,
        Some(FlowStatus::Payment(AttemptStatus::Authorized))
    );
}

fn refund(body: &str) -> RefundRouter {
    RefundRouter::try_from(ResponseRouterData {
        response: EcpayDoActionResponse(EcpayFields::from_api_response(body.as_bytes())),
        router_data: refund_router(refund_request(5000)),
        http_code: 200,
    })
    .unwrap()
}

#[test]
fn refund_sends_action_r_with_the_refund_amount() {
    let form = EcpayRefundRequest::try_from(wrap(refund_router::<Refund, _>(refund_request(5000))))
        .unwrap()
        .into_form_fields()
        .unwrap();

    assert_eq!(form["Action"], "R");
    assert_eq!(form["TotalAmount"], "50");
    assert_eq!(form["TradeNo"], "2612021114009298");
}

#[test]
fn accepted_refund_is_pending_with_a_gwsr_keyed_refund_id() {
    let result = refund(DO_ACTION_SUCCEEDED);

    assert_eq!(result.resource_common_data.status, RefundStatus::Pending);
    let response = result.response.unwrap();
    assert_eq!(response.connector_refund_id, "14815341-ref_Ab12Cd34");
    assert_eq!(response.refund_status, RefundStatus::Pending);
}

#[test]
fn refused_refund_fails_and_explains_a_refund_before_capture() {
    let result = refund(DO_ACTION_REFUND_BEFORE_CAPTURE);

    assert_eq!(result.resource_common_data.status, RefundStatus::Failure);
    let error = result.response.unwrap_err();
    assert_eq!(error.code, "10000002");
    assert_eq!(error.message, "更新失敗.(error_amount_R)");
    assert!(error
        .reason
        .unwrap()
        .contains("before the order is captured"));
    assert_eq!(
        error.attempt_status,
        Some(FlowStatus::Refund(RefundStatus::Failure))
    );
}

#[test]
fn connector_refund_id_round_trips_gwsr() {
    let id = EcpayConnectorRefundId::build("14815341", "ref_a-b");

    assert_eq!(id, "14815341-ref_a-b");
    assert_eq!(EcpayConnectorRefundId::gwsr(&id), Some("14815341"));
    assert_eq!(EcpayConnectorRefundId::gwsr("ref_without_gwsr"), None);
    assert_eq!(EcpayConnectorRefundId::gwsr("abc-ref"), None);
}

// =============================================================================
// RSYNC
// =============================================================================

fn records(json: serde_json::Value) -> Vec<EcpayCloseRecord> {
    serde_json::from_value(json).unwrap()
}

#[test]
fn refund_status_is_read_from_the_refund_records() {
    // Capture and refund both queued.
    let queued = records(json!([
        {"sno": "1699703", "status": "要關帳", "amount": "100", "datetime": "2026/11/30 下午 11:14:16"},
        {"sno": "1699705", "status": "要關帳", "amount": "-50", "datetime": "2026/12/1 下午 11:14:44"}
    ]));
    // Capture settled, refund still queued.
    let refund_queued = records(json!([
        {"sno": "1711533", "status": "已關帳", "amount": "100", "datetime": "2026/12/8 下午 10:17:24"},
        {"sno": "1711534", "status": "要關帳", "amount": "-100", "datetime": "2026/12/9 下午 10:17:50"}
    ]));
    // Both settled.
    let settled = records(json!([
        {"sno": "1699703", "status": "已關帳", "amount": "100", "datetime": "2026/11/30 下午 11:14:16"},
        {"sno": "1699705", "status": "已關帳", "amount": "-50", "datetime": "2026/12/1 下午 11:14:44"}
    ]));
    // A capture and no refund record.
    let capture_only = records(json!([
        {"sno": "1703405", "status": "要關帳", "amount": "100", "datetime": "2026/12/2 上午 11:15:22"}
    ]));
    let cancelled = records(json!([
        {"sno": "1", "status": "已關帳", "amount": "100", "datetime": "x"},
        {"sno": "2", "status": "操作取消", "amount": "-100", "datetime": "x"}
    ]));
    let unknown = records(json!([
        {"sno": "2", "status": "退刷中", "amount": "-100", "datetime": "x"}
    ]));
    let mixed = records(json!([
        {"sno": "2", "status": "已關帳", "amount": "-30", "datetime": "x"},
        {"sno": "3", "status": "已取消", "amount": "-20", "datetime": "x"}
    ]));

    let cases = [
        ("queued", &queued, 50, RefundStatus::Pending),
        ("refund queued", &refund_queued, 100, RefundStatus::Pending),
        ("settled", &settled, 50, RefundStatus::Success),
        ("capture only", &capture_only, 50, RefundStatus::Pending),
        ("no records", &vec![], 50, RefundStatus::Pending),
        ("cancelled", &cancelled, 100, RefundStatus::Failure),
        ("unknown", &unknown, 100, RefundStatus::Pending),
        // Either record can hold a refund of 20; only the settled one can hold 30.
        ("mixed, 20", &mixed, 20, RefundStatus::Pending),
        ("mixed, 30", &mixed, 30, RefundStatus::Success),
    ];
    for (name, records, refunded, expected) in cases {
        let refunded = Some(EcpayAmount::from_whole_twd(refunded));
        assert_eq!(
            refund_status_from_records(records, refunded),
            expected,
            "{name}"
        );
    }
}

#[test]
fn a_record_smaller_than_the_refund_is_not_its_record() {
    let status = |records: &[EcpayCloseRecord], refunded: i64| {
        refund_status_from_records(records, Some(EcpayAmount::from_whole_twd(refunded)))
    };
    // Stage, 2026-12-23: 30 refunded and settled two days earlier, then 20 more.
    let second_queued = records(json!([
        {"sno": "1728963", "status": "已關帳", "amount": "100", "datetime": "2026/12/21 下午 01:38:40"},
        {"sno": "1728964", "status": "已關帳", "amount": "-30", "datetime": "2026/12/22 下午 01:38:57"},
        {"sno": "1732612", "status": "要關帳", "amount": "-20", "datetime": "2026/12/23 下午 09:19:25"}
    ]));
    // The settled refund stays settled; the new one waits for its record.
    assert_eq!(status(&second_queued, 30), RefundStatus::Success);
    assert_eq!(status(&second_queued, 20), RefundStatus::Pending);

    // A refund of 50 whose record is not listed yet is not settled by the older 30.
    assert_eq!(status(&second_queued[..2], 50), RefundStatus::Pending);

    // 10 more merged into the queued record: both records can now hold a refund of 30,
    // so it reads pending until the second record settles.
    let merged = records(json!([
        {"sno": "1728964", "status": "已關帳", "amount": "-30", "datetime": "2026/12/22 下午 01:38:57"},
        {"sno": "1732612", "status": "要關帳", "amount": "-30", "datetime": "2026/12/23 下午 09:19:25"}
    ]));
    assert_eq!(status(&merged, 30), RefundStatus::Pending);

    // An amount that cannot be read rules nothing out.
    let unreadable = records(json!([
        {"sno": "1", "status": "已關帳", "amount": "-30", "datetime": "x"},
        {"sno": "2", "status": "要關帳", "amount": "-x", "datetime": "x"}
    ]));
    assert_eq!(status(&unreadable, 30), RefundStatus::Pending);
}

#[test]
fn rsync_compares_the_records_with_the_refund_amount() {
    // The refund queried is 50; the only settled record is an older refund of 30.
    let result = rsync(
        r#"{"RtnMsg":"","RtnValue":{"TradeID":"14810657","close_data":[{"sno":"1728963","status":"已關帳","amount":"100"},{"sno":"1728964","status":"已關帳","amount":"-30"}]}}"#,
    );

    assert_eq!(
        result.response.unwrap().refund_status,
        RefundStatus::Pending
    );
}

fn rsync_router() -> RefundSyncRouter {
    refund_router(RefundSyncData {
        connector_transaction_id: "HSQrazoWHG6taAwta9Td".to_string(),
        connector_refund_id: "14810657-ref_Ab12Cd34".to_string(),
        refund_money: Some(money(5000, Currency::TWD)),
        ..Default::default()
    })
}

fn rsync(body: &str) -> RefundSyncRouter {
    RefundSyncRouter::try_from(ResponseRouterData {
        response: serde_json::from_str::<EcpayRefundSyncResponse>(body).unwrap(),
        router_data: rsync_router(),
        http_code: 200,
    })
    .unwrap()
}

#[test]
fn rsync_request_queries_the_gwsr_with_the_check_code() {
    let form = EcpayRefundSyncRequest::try_from(wrap(rsync_router()))
        .unwrap()
        .into_form_fields()
        .unwrap();

    assert_eq!(form["CreditRefundId"], "14810657");
    assert_eq!(form["CreditAmount"], "50");
    assert_eq!(form["CreditCheckCode"], "46641799");
}

#[test]
fn rsync_maps_real_stage_answers() {
    let settled = rsync(
        r#"{"RtnMsg":"","RtnValue":{"TradeID":"14810657","amount":"100","clsamt":"50","authtime":"2026/11/30 下午 11:13:07","status":"已關帳","close_data":[{"sno":"1699703","status":"已關帳","amount":"100","datetime":"2026/11/30 下午 11:14:16"},{"sno":"1699705","status":"已關帳","amount":"-50","datetime":"2026/12/1 下午 11:14:44"}]}}"#,
    );
    assert_eq!(
        settled.response.unwrap().refund_status,
        RefundStatus::Success
    );

    let queued = rsync(
        r#"{"RtnMsg":"","RtnValue":{"TradeID":"14810657","amount":"100","clsamt":"0","authtime":"2026/11/30 下午 11:13:07","status":"要關帳","close_data":[{"sno":"1699703","status":"要關帳","amount":"100","datetime":"2026/11/30 下午 11:14:16"},{"sno":"1699705","status":"要關帳","amount":"-50","datetime":"2026/12/1 下午 11:14:44"}]}}"#,
    );
    assert_eq!(
        queued.response.unwrap().refund_status,
        RefundStatus::Pending
    );
}

#[test]
fn rsync_failed_query_keeps_the_refund_status() {
    let result = rsync(r#"{"RtnMsg":"商家檢查碼錯誤","RtnValue":null}"#);

    assert_eq!(result.resource_common_data.status, RefundStatus::Pending);
    let error = result.response.unwrap_err();
    assert_eq!(error.message, "商家檢查碼錯誤");
    assert_eq!(error.attempt_status, None);
}

#[test]
fn rsync_rejects_an_answer_about_another_authorization() {
    let result = RefundSyncRouter::try_from(ResponseRouterData {
        response: serde_json::from_str::<EcpayRefundSyncResponse>(
            r#"{"RtnMsg":"","RtnValue":{"TradeID":"14815341","close_data":null}}"#,
        )
        .unwrap(),
        router_data: rsync_router(),
        http_code: 200,
    });

    assert!(result.is_err());
}

// =============================================================================
// WEBHOOK
// =============================================================================

#[test]
fn real_notifications_verify_with_the_connector_config() {
    let connector = Ecpay::<DefaultPCIHolder>::new();
    for body in [NOTIFICATION_P, NOTIFICATION_Q, NOTIFICATION_Q_RESEND] {
        assert!(
            connector
                .verify_webhook_source(form_webhook(body), None, Some(stage_config()))
                .unwrap(),
            "{body}"
        );
    }
    let tampered = NOTIFICATION_P.replace("RtnCode=1", "RtnCode=2");
    assert!(!connector
        .verify_webhook_source(form_webhook(&tampered), None, Some(stage_config()))
        .unwrap());
}

#[test]
fn notifications_verify_with_webhook_secrets_when_no_config_is_given() {
    let connector = Ecpay::<DefaultPCIHolder>::new();
    let secrets = ConnectorWebhookSecrets {
        secret: b"pwFHCqoQZGmho4w6".to_vec(),
        additional_secret: Some(Secret::new("EkRm7iFT261dpevs".to_string())),
    };

    assert!(connector
        .verify_webhook_source(form_webhook(NOTIFICATION_P), Some(secrets), None)
        .unwrap());
    let error = connector
        .verify_webhook_source(form_webhook(NOTIFICATION_P), None, None)
        .unwrap_err();
    assert!(matches!(
        error.current_context(),
        WebhookError::WebhookVerificationSecretNotFound
    ));
}

#[test]
fn paid_notification_and_its_resend_report_the_same_payment() {
    let connector = Ecpay::<DefaultPCIHolder>::new();
    for body in [NOTIFICATION_Q, NOTIFICATION_Q_RESEND] {
        let request = form_webhook(body);
        assert_eq!(
            connector.get_event_type(request.clone()).unwrap(),
            EventType::PaymentIntentAuthorizationSuccess
        );
        match connector
            .get_webhook_event_reference(request.clone())
            .unwrap()
        {
            Some(WebhookResourceReference::Payment(reference)) => assert_eq!(
                reference.connector_transaction_id.as_deref(),
                Some("HSQrazoWHG6taAwta9Td")
            ),
            other => panic!("unexpected {other:?}"),
        }
        let details = connector
            .process_payment_webhook(request, None, None, None)
            .unwrap();
        assert_eq!(details.status, AttemptStatus::Authorized);
        assert_eq!(
            details.connector_response_reference_id.as_deref(),
            Some("2611302312405648")
        );
        assert_eq!(details.amount.unwrap().amount(), MinorUnit::new(10000));
        assert!(details.error_code.is_none());
    }
}

/// ECPay sends the notification and the browser redirect in no fixed order. When the
/// notification wins, the caller applies it without a PSync, so it must carry the same
/// metadata PSync records, or Capture, Void and Refund have no TradeNo.
#[test]
fn paid_notification_carries_the_metadata_later_flows_need() {
    let connector = Ecpay::<DefaultPCIHolder>::new();
    // Values ECPay sent for a real order (stage, 2026-11-30).
    let stage_order = json!({
        "trade_no": "2611302312405648",
        "gwsr": "14810657",
        "trade_amt": 100
    });
    for body in [NOTIFICATION_Q, NOTIFICATION_Q_RESEND] {
        assert_eq!(
            connector
                .get_webhook_connector_feature_data(&form_webhook(body))
                .unwrap(),
            Some(stage_order.clone()),
            "{body}"
        );
    }
}

#[test]
fn notifications_that_are_not_a_paid_card_order_carry_no_metadata() {
    let connector = Ecpay::<DefaultPCIHolder>::new();
    let feature_data = |body: String| {
        connector
            .get_webhook_connector_feature_data(&form_webhook(&body))
            .unwrap()
    };

    // Paid, but sent without NeedExtraPaidInfo: no gwsr, so RSync could not use it.
    assert_eq!(feature_data(NOTIFICATION_P.to_string()), None);
    for body in [
        NOTIFICATION_Q.replace("RtnCode=1", "RtnCode=10100248"),
        NOTIFICATION_Q.replace("RtnCode=1", "RtnCode=10300066"),
        NOTIFICATION_Q.replace("SimulatePaid=0", "SimulatePaid=1"),
    ] {
        assert_eq!(feature_data(body.clone()), None, "{body}");
    }
}

#[test]
fn payment_webhook_content_returns_the_metadata_like_a_psync() {
    let connector_data = crate::types::ConnectorData::<DefaultPCIHolder>::get_connector_by_name(
        &domain_types::connector_types::ConnectorEnum::Ecpay,
    );
    let content = crate::webhook_utils::get_payments_webhook_content(
        connector_data,
        form_webhook(NOTIFICATION_Q),
        None,
        Some(stage_config()),
        None,
        false,
    )
    .unwrap();

    let Some(grpc_api_types::payments::event_content::Content::PaymentsResponse(response)) =
        content.content
    else {
        panic!("expected a payments response");
    };
    let feature_data = response
        .connector_feature_data
        .expect("connector_feature_data");
    let recorded: EcpayConnectorMetadata = serde_json::from_str(feature_data.peek()).unwrap();
    assert_eq!(
        recorded,
        EcpayConnectorMetadata {
            trade_no: "2611302312405648".to_string(),
            gwsr: "14810657".to_string(),
            trade_amt: 100,
        }
    );
}

#[test]
fn notification_outcomes_follow_rtn_code_and_simulate_paid() {
    let connector = Ecpay::<DefaultPCIHolder>::new();
    let event = |body: String| connector.get_event_type(form_webhook(&body)).unwrap();

    assert_eq!(
        event(NOTIFICATION_P.replace("SimulatePaid=0", "SimulatePaid=1")),
        EventType::IncomingWebhookEventUnspecified
    );
    assert_eq!(
        event(NOTIFICATION_P.replace("RtnCode=1", "RtnCode=10300066")),
        EventType::PaymentIntentProcessing
    );
    assert_eq!(
        event(NOTIFICATION_P.replace("RtnCode=1", "RtnCode=10100248")),
        EventType::PaymentIntentFailure
    );

    let declined = NOTIFICATION_P
        .replace("RtnCode=1", "RtnCode=10100248")
        .replace("RtnMsg=交易成功", "RtnMsg=拒絕交易");
    let details = connector
        .process_payment_webhook(form_webhook(&declined), None, None, None)
        .unwrap();
    assert_eq!(details.status, AttemptStatus::Failure);
    assert_eq!(details.error_code.as_deref(), Some("10100248"));
    assert_eq!(details.error_message.as_deref(), Some("拒絕交易"));
}

#[test]
fn webhook_ack_is_the_exact_body_ecpay_expects() {
    let connector = Ecpay::<DefaultPCIHolder>::new();

    let ack = connector
        .get_webhook_api_response(form_webhook(NOTIFICATION_P), None, None)
        .unwrap();
    assert_eq!(ack.status_code, 200);
    assert_eq!(ack.body.as_deref(), Some(&b"1|OK"[..]));

    let refused = connector
        .get_webhook_api_response(
            form_webhook(NOTIFICATION_P),
            Some(IncomingWebhookFlowError::InternalError),
            None,
        )
        .unwrap();
    assert_ne!(refused.body.as_deref(), Some(&b"1|OK"[..]));
}

#[test]
fn sample_webhook_body_is_a_verifiable_notification() {
    let connector = Ecpay::<DefaultPCIHolder>::new();
    let body = std::str::from_utf8(connector.sample_webhook_body()).unwrap();

    assert!(connector
        .verify_webhook_source(form_webhook(body), None, Some(stage_config()))
        .unwrap());
    // The docs generator escapes other characters as `\uXXXX`, which breaks the Rust example.
    assert!(body.is_ascii(), "{body}");
}
