// This file is auto-generated. Do not edit manually.
// Replace YOUR_API_KEY and placeholder values with real data.
// Regenerate: python3 scripts/generate-connector-docs.py ecpay
//
// Ecpay — all scenarios and flows in one file.
// Run a scenario:  cargo run --example ecpay -- process_checkout_card
use grpc_api_types::payments::connector_specific_config;
use grpc_api_types::payments::*;
use hyperswitch_masking::Secret;
use hyperswitch_payments_client::ConnectorClient;
use std::collections::HashMap;

#[allow(dead_code)]
pub const SUPPORTED_FLOWS: &[&str] = &[
    "capture",
    "get",
    "parse_event",
    "refund",
    "refund_get",
    "void",
];

#[allow(dead_code)]
fn build_client() -> ConnectorClient {
    // Configure the connector with authentication
    let config = ConnectorConfig {
        connector_config: Some(ConnectorSpecificConfig {
            config: Some(connector_specific_config::Config::Ecpay(EcpayConfig {
                merchant_id: Some(hyperswitch_masking::Secret::new(
                    "YOUR_MERCHANT_ID".to_string(),
                )), // Authentication credential
                hash_key: Some(hyperswitch_masking::Secret::new(
                    "YOUR_HASH_KEY".to_string(),
                )), // Authentication credential
                hash_iv: Some(hyperswitch_masking::Secret::new("YOUR_HASH_IV".to_string())), // Authentication credential
                credit_check_code: Some(hyperswitch_masking::Secret::new(
                    "YOUR_CREDIT_CHECK_CODE".to_string(),
                )), // Authentication credential
                base_url: Some("https://sandbox.example.com".to_string()), // Base URL for API calls
                ..Default::default()
            })),
        }),
        options: Some(SdkOptions {
            environment: Environment::Sandbox.into(),
        }),
    };
    ConnectorClient::new(config, None).unwrap()
}

pub fn build_capture_request(connector_transaction_id: &str) -> PaymentServiceCaptureRequest {
    PaymentServiceCaptureRequest {
        merchant_capture_id: Some("probe_capture_001".to_string()), // Identification.
        connector_transaction_id: connector_transaction_id.to_string(),
        amount_to_capture: Some(Money {
            // Capture Details.
            minor_amount: 10000,
            currency: Currency::Twd.into(),
        }),
        connector_feature_data: Some(Secret::new(
            "{\"trade_no\":\"2612021114009298\",\"gwsr\":\"14815341\",\"trade_amt\":100}"
                .to_string(),
        )), // Connector-specific metadata for the transaction.
        ..Default::default()
    }
}

pub fn build_get_request(connector_transaction_id: &str) -> PaymentServiceGetRequest {
    PaymentServiceGetRequest {
        merchant_transaction_id: Some("probe_merchant_txn_001".to_string()), // Identification.
        connector_transaction_id: connector_transaction_id.to_string(),
        amount: Some(Money {
            // Amount Information.
            minor_amount: 1000,
            currency: Currency::Usd.into(),
        }),
        ..Default::default()
    }
}

#[allow(dead_code)]
pub fn build_handle_event_request() -> EventServiceHandleRequest {
    EventServiceHandleRequest {
        merchant_event_id: Some("probe_event_001".to_string()),
        request_details: Some(RequestDetails {
            method: HttpMethod::Post.into(),  // HTTP method of the request (e.g., GET, POST).
            uri: Some("https://example.com/webhook".to_string()),  // URI of the request.
            headers: [].into_iter().collect::<HashMap<_, _>>(),  // Headers of the HTTP request.
            body: "AlipayID=&AlipayTradeNo=&amount=100&ATMAccBank=&ATMAccNo=&auth_code=777777&card4no=2222&card6no=431195&CheckMacValue=49B86FB26DB0DB69AB722DB4CD0692773A7A57A9A8236CBF624A8F3C545882C2&CustomField1=&CustomField2=&CustomField3=&CustomField4=&eci=0&ExecTimes=&Frequency=&gwsr=14810657&MerchantID=3002607&MerchantTradeNo=HSQrazoWHG6taAwta9Td&PayFrom=&PaymentDate=2026/11/30 23:13:12&PaymentNo=&PaymentType=Credit_CreditCard&PaymentTypeChargeFee=3&PeriodAmount=&PeriodType=&process_date=2026/11/30 23:13:12&red_dan=0&red_de_amt=0&red_ok_amt=0&red_yet=0&RtnCode=1&RtnMsg=paid&SimulatePaid=0&staed=0&stage=0&stast=0&StoreID=&TenpayTradeNo=&TotalSuccessAmount=&TotalSuccessTimes=&TradeAmt=100&TradeDate=2026/11/30 23:12:40&TradeNo=2611302312405648&WebATMAccBank=&WebATMAccNo=&WebATMBankName=".as_bytes().to_vec(),  // Body of the HTTP request.
            ..Default::default()
        }),
        ..Default::default()
    }
}

pub fn build_parse_event_request() -> EventServiceParseRequest {
    EventServiceParseRequest {
        request_details: Some(RequestDetails {
            method: HttpMethod::Post.into(),  // HTTP method of the request (e.g., GET, POST).
            uri: Some("https://example.com/webhook".to_string()),  // URI of the request.
            headers: [].into_iter().collect::<HashMap<_, _>>(),  // Headers of the HTTP request.
            body: "AlipayID=&AlipayTradeNo=&amount=100&ATMAccBank=&ATMAccNo=&auth_code=777777&card4no=2222&card6no=431195&CheckMacValue=49B86FB26DB0DB69AB722DB4CD0692773A7A57A9A8236CBF624A8F3C545882C2&CustomField1=&CustomField2=&CustomField3=&CustomField4=&eci=0&ExecTimes=&Frequency=&gwsr=14810657&MerchantID=3002607&MerchantTradeNo=HSQrazoWHG6taAwta9Td&PayFrom=&PaymentDate=2026/11/30 23:13:12&PaymentNo=&PaymentType=Credit_CreditCard&PaymentTypeChargeFee=3&PeriodAmount=&PeriodType=&process_date=2026/11/30 23:13:12&red_dan=0&red_de_amt=0&red_ok_amt=0&red_yet=0&RtnCode=1&RtnMsg=paid&SimulatePaid=0&staed=0&stage=0&stast=0&StoreID=&TenpayTradeNo=&TotalSuccessAmount=&TotalSuccessTimes=&TradeAmt=100&TradeDate=2026/11/30 23:12:40&TradeNo=2611302312405648&WebATMAccBank=&WebATMAccNo=&WebATMBankName=".as_bytes().to_vec(),  // Body of the HTTP request.
            ..Default::default()
        }),
    }
}

pub fn build_refund_request(connector_transaction_id: &str) -> PaymentServiceRefundRequest {
    PaymentServiceRefundRequest {
        merchant_refund_id: Some("probe_refund_001".to_string()), // Identification.
        connector_transaction_id: connector_transaction_id.to_string(),
        payment_amount: 1000, // Amount Information.
        refund_amount: Some(Money {
            minor_amount: 1000,
            currency: Currency::Twd.into(),
        }),
        reason: Some("customer_request".to_string()), // Reason for the refund.
        connector_feature_data: Some(Secret::new(
            "{\"trade_no\":\"2612021114009298\",\"gwsr\":\"14815341\",\"trade_amt\":100}"
                .to_string(),
        )), // Connector-specific metadata for the transaction.
        ..Default::default()
    }
}

pub fn build_refund_get_request() -> RefundServiceGetRequest {
    RefundServiceGetRequest {
        merchant_refund_id: Some("probe_refund_001".to_string()), // Identification.
        connector_transaction_id: "fdc6b67491bf140ce457".to_string(),
        refund_id: "probe_refund_id_001".to_string(), // Deprecated.
        connector_refund_id: "14815341-probe_refund_id_001".to_string(),
        refund_amount: Some(Money {
            // Amount Information.
            minor_amount: 1000,
            currency: Currency::Twd.into(),
        }),
        ..Default::default()
    }
}

pub fn build_void_request(connector_transaction_id: &str) -> PaymentServiceVoidRequest {
    PaymentServiceVoidRequest {
        merchant_void_id: Some("probe_void_001".to_string()), // Identification.
        connector_transaction_id: connector_transaction_id.to_string(),
        connector_feature_data: Some(Secret::new(
            "{\"trade_no\":\"2612021114009298\",\"gwsr\":\"14815341\",\"trade_amt\":100}"
                .to_string(),
        )), // Connector-specific metadata for the transaction.
        ..Default::default()
    }
}

// Flow: PaymentService.Capture
#[allow(dead_code)]
pub async fn process_capture(
    client: &ConnectorClient,
    _merchant_transaction_id: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let response = client
        .capture(
            build_capture_request("fdc6b67491bf140ce457"),
            &HashMap::new(),
            None,
        )
        .await?;
    Ok(format!("status: {:?}", response.status()))
}

// Flow: PaymentService.Get
#[allow(dead_code)]
pub async fn process_get(
    client: &ConnectorClient,
    _merchant_transaction_id: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let response = client
        .get(
            build_get_request("fdc6b67491bf140ce457"),
            &HashMap::new(),
            None,
        )
        .await?;
    Ok(format!("status: {:?}", response.status()))
}

// Flow: EventService.ParseEvent
#[allow(dead_code)]
pub async fn process_parse_event(
    client: &ConnectorClient,
    _merchant_transaction_id: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let response = client.parse_event(build_parse_event_request())?;
    Ok(format!("{response:?}"))
}

// Flow: PaymentService.Refund
#[allow(dead_code)]
pub async fn process_refund(
    client: &ConnectorClient,
    _merchant_transaction_id: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let response = client
        .refund(
            build_refund_request("fdc6b67491bf140ce457"),
            &HashMap::new(),
            None,
        )
        .await?;
    Ok(format!("status: {:?}", response.status()))
}

// Flow: RefundService.Get
#[allow(dead_code)]
pub async fn process_refund_get(
    client: &ConnectorClient,
    _merchant_transaction_id: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let response = client
        .refund_get(build_refund_get_request(), &HashMap::new(), None)
        .await?;
    Ok(format!("status: {:?}", response.status()))
}

// Flow: PaymentService.Void
#[allow(dead_code)]
pub async fn process_void(
    client: &ConnectorClient,
    _merchant_transaction_id: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let response = client
        .void(
            build_void_request("fdc6b67491bf140ce457"),
            &HashMap::new(),
            None,
        )
        .await?;
    Ok(format!("status: {:?}", response.status()))
}

#[allow(dead_code)]
#[tokio::main]
async fn main() {
    let client = build_client();
    let flow = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "process_capture".to_string());
    let result: Result<String, Box<dyn std::error::Error>> = match flow.as_str() {
        "process_capture" => process_capture(&client, "txn_001").await,
        "process_get" => process_get(&client, "txn_001").await,
        "process_parse_event" => process_parse_event(&client, "txn_001").await,
        "process_refund" => process_refund(&client, "txn_001").await,
        "process_refund_get" => process_refund_get(&client, "txn_001").await,
        "process_void" => process_void(&client, "txn_001").await,
        _ => {
            eprintln!("Unknown flow: {}. Available: process_capture, process_get, process_parse_event, process_refund, process_refund_get, process_void", flow);
            return;
        }
    };
    match result {
        Ok(msg) => println!("✓ {msg}"),
        Err(e) => eprintln!("✗ {e}"),
    }
}
