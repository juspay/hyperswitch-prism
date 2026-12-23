// This file is auto-generated. Do not edit manually.
// Replace YOUR_API_KEY and placeholder values with real data.
// Regenerate: python3 scripts/generate-connector-docs.py worldpayraft
//
// Worldpayraft — all scenarios and flows in one file.
// Run a scenario:  cargo run --example worldpayraft -- process_checkout_card
use cards::CardNumber;
use grpc_api_types::payments::connector_specific_config;
use grpc_api_types::payments::payment_method;
use grpc_api_types::payments::*;
use hyperswitch_masking::{PeekInterface, Secret};
use hyperswitch_payments_client::ConnectorClient;
use std::collections::HashMap;
use std::str::FromStr;

#[allow(dead_code)]
pub const SUPPORTED_FLOWS: &[&str] = &[
    "authorize",
    "capture",
    "get",
    "incremental_authorization",
    "proxy_authorize",
    "proxy_setup_recurring",
    "recurring_charge",
    "refund",
    "reverse",
    "setup_recurring",
    "void",
];

#[allow(dead_code)]
fn build_client() -> ConnectorClient {
    // Configure the connector with authentication
    let config = ConnectorConfig {
        connector_config: Some(ConnectorSpecificConfig {
            config: Some(connector_specific_config::Config::Worldpayraft(
                WorldpayraftConfig {
                    license: Some(hyperswitch_masking::Secret::new("YOUR_LICENSE".to_string())), // Authentication credential
                    merchant_id: Some(hyperswitch_masking::Secret::new(
                        "YOUR_MERCHANT_ID".to_string(),
                    )), // Authentication credential
                    stp_bank_id: Some(hyperswitch_masking::Secret::new(
                        "YOUR_STP_BANK_ID".to_string(),
                    )), // Authentication credential
                    stp_terminal_id: Some(hyperswitch_masking::Secret::new(
                        "YOUR_STP_TERMINAL_ID".to_string(),
                    )), // Authentication credential
                    base_url: Some("https://sandbox.example.com".to_string()), // Base URL for API calls
                    ..Default::default()
                },
            )),
        }),
        options: Some(SdkOptions {
            environment: Environment::Sandbox.into(),
        }),
    };
    ConnectorClient::new(config, None).unwrap()
}

pub fn build_authorize_request(
    capture_method: &str,
    merchant_transaction_id: &str,
) -> PaymentServiceAuthorizeRequest {
    PaymentServiceAuthorizeRequest {
        merchant_transaction_id: Some(merchant_transaction_id.to_string()), // Identification.
        amount: Some(Money {
            // The amount for the payment.
            minor_amount: 1000,
            currency: Currency::Usd.into(),
        }),
        payment_method: Some(PaymentMethod {
            // Payment method to be used.
            payment_method: Some(payment_method::PaymentMethod::Card(CardDetails {
                card_number: Some(CardNumber::from_str("4111111111111111").unwrap()), // Card Identification.
                card_exp_month: Some(Secret::new("03".to_string())),
                card_exp_year: Some(Secret::new("2030".to_string())),
                card_cvc: Some(Secret::new("737".to_string())),
                card_holder_name: Some(Secret::new("John Doe".to_string())), // Cardholder Information.
                ..Default::default()
            })),
            ..Default::default()
        }),
        capture_method: Some(
            CaptureMethod::from_str_name(capture_method)
                .unwrap_or_default()
                .into(),
        ), // Method for capturing the payment.
        address: Some(PaymentAddress {
            // Address Information.
            billing_address: Some(Address {
                ..Default::default()
            }),
            ..Default::default()
        }),
        auth_type: AuthenticationType::NoThreeDs.into(), // Authentication Details.
        return_url: Some("https://example.com/return".to_string()), // URLs for Redirection and Webhooks.
        ..Default::default()
    }
}

pub fn build_capture_request(
    connector_transaction_id: &str,
    merchant_capture_id: &str,
    connector_feature_data: &str,
) -> PaymentServiceCaptureRequest {
    PaymentServiceCaptureRequest {
        merchant_capture_id: Some(merchant_capture_id.to_string()), // Identification.
        connector_transaction_id: connector_transaction_id.to_string(),
        amount_to_capture: Some(Money {
            // Capture Details.
            minor_amount: 1000,
            currency: Currency::Usd.into(),
        }),
        connector_feature_data: Some(Secret::new(connector_feature_data.to_string())), // Connector-specific metadata for the transaction.
        ..Default::default()
    }
}

pub fn build_get_request(
    connector_transaction_id: &str,
    merchant_transaction_id: &str,
    capture_method: &str,
    connector_feature_data: &str,
) -> PaymentServiceGetRequest {
    PaymentServiceGetRequest {
        merchant_transaction_id: Some(merchant_transaction_id.to_string()), // Identification.
        connector_transaction_id: connector_transaction_id.to_string(),
        capture_method: Some(
            CaptureMethod::from_str_name(capture_method)
                .unwrap_or_default()
                .into(),
        ), // Capture Settings.
        amount: Some(Money {
            // Amount Information.
            minor_amount: 1000,
            currency: Currency::Usd.into(),
        }),
        payment_method_type: Some(PaymentMethodType::Credit.into()), // Payment method type, supplied by the caller so connectors that need it on sync (e.g. Adyen, to build connector_response) can populate it.
        connector_feature_data: Some(Secret::new(connector_feature_data.to_string())), // Connector-specific metadata for the transaction.
        ..Default::default()
    }
}

pub fn build_incremental_authorization_request(
    merchant_authorization_id: &str,
    connector_feature_data: &str,
) -> PaymentServiceIncrementalAuthorizationRequest {
    PaymentServiceIncrementalAuthorizationRequest {
        merchant_authorization_id: Some(merchant_authorization_id.to_string()), // Identification.
        connector_transaction_id: "19260723171214000233".to_string(),
        amount: Some(Money {
            // New total authorized amount, including this increase.
            minor_amount: 1100,
            currency: Currency::Usd.into(),
        }),
        reason: Some("incremental_auth_probe".to_string()), // Optional Fields.
        additional_amount: Some(Money {
            // Increase over the current authorized total. Must use the same currency as amount.
            minor_amount: 100,
            currency: Currency::Usd.into(),
        }),
        payment_method: Some(PaymentMethod {
            // Original payment method, for connectors that require it again on an increase (e.g. Worldpay RAFT).
            payment_method: Some(payment_method::PaymentMethod::CardWithNoCvc(
                CardDetailsWithNoCvc {
                    card_number: Some(CardNumber::from_str("4111111111111111").unwrap()), // Card Identification.
                    card_exp_month: Some(Secret::new("03".to_string())),
                    card_exp_year: Some(Secret::new("2030".to_string())),
                    card_network: Some(CardNetwork::Visa.into()),
                    ..Default::default()
                },
            )),
            ..Default::default()
        }),
        connector_feature_data: Some(Secret::new(connector_feature_data.to_string())),
        ..Default::default()
    }
}

pub fn build_proxy_authorize_request() -> PaymentServiceProxyAuthorizeRequest {
    PaymentServiceProxyAuthorizeRequest {
        merchant_transaction_id: Some("probe_proxy_txn_001".to_string()),
        amount: Some(Money {
            minor_amount: 1000,
            currency: Currency::Usd.into(),
        }),
        card_proxy: Some(ProxyCardDetails {
            // Card proxy for vault-aliased payments (VGS, Basis Theory, Spreedly). Real card values are substituted by the proxy before reaching the connector.
            card_number: Some(Secret::new("4111111111111111".to_string())), // Card Identification.
            card_exp_month: Some(Secret::new("03".to_string())),
            card_exp_year: Some(Secret::new("2030".to_string())),
            card_cvc: Some(Secret::new("123".to_string())),
            card_holder_name: Some(Secret::new("John Doe".to_string())), // Cardholder Information.
            card_network: Some(CardNetwork::Visa.into()),
            ..Default::default()
        }),
        address: Some(PaymentAddress {
            billing_address: Some(Address {
                ..Default::default()
            }),
            ..Default::default()
        }),
        capture_method: Some(CaptureMethod::Automatic.into()),
        auth_type: AuthenticationType::NoThreeDs.into(),
        return_url: Some("https://example.com/return".to_string()),
        ..Default::default()
    }
}

pub fn build_proxy_setup_recurring_request() -> PaymentServiceProxySetupRecurringRequest {
    PaymentServiceProxySetupRecurringRequest {
        merchant_recurring_payment_id: "probe_proxy_mandate_001".to_string(),
        amount: Some(Money {
            minor_amount: 0,
            currency: Currency::Usd.into(),
        }),
        card_proxy: Some(ProxyCardDetails {
            // Card proxy for vault-aliased payments.
            card_number: Some(Secret::new("4111111111111111".to_string())), // Card Identification.
            card_exp_month: Some(Secret::new("03".to_string())),
            card_exp_year: Some(Secret::new("2030".to_string())),
            card_cvc: Some(Secret::new("123".to_string())),
            card_holder_name: Some(Secret::new("John Doe".to_string())), // Cardholder Information.
            card_network: Some(CardNetwork::Visa.into()),
            ..Default::default()
        }),
        address: Some(PaymentAddress {
            billing_address: Some(Address {
                ..Default::default()
            }),
            ..Default::default()
        }),
        customer_acceptance: Some(CustomerAcceptance {
            acceptance_type: AcceptanceType::Offline.into(), // Type of acceptance (e.g., online, offline).
            accepted_at: 0, // Timestamp when the acceptance was made (Unix timestamp, seconds since epoch).
            ..Default::default()
        }),
        auth_type: AuthenticationType::NoThreeDs.into(),
        setup_future_usage: Some(FutureUsage::OffSession.into()),
        ..Default::default()
    }
}

pub fn build_recurring_charge_request() -> RecurringPaymentServiceChargeRequest {
    RecurringPaymentServiceChargeRequest {
        connector_recurring_payment_id: Some(MandateReference {
            // Reference to existing mandate.
            // mandate_id_type: {"connector_mandate_id": {"connector_mandate_id": "probe-mandate-123"}}
            ..Default::default()
        }),
        amount: Some(Money {
            // Amount Information.
            minor_amount: 1000,
            currency: Currency::Usd.into(),
        }),
        payment_method: Some(PaymentMethod {
            // Optional payment Method Information (for network transaction flows).
            payment_method: Some(payment_method::PaymentMethod::Token(
                TokenPaymentMethodType {
                    token: Some(Secret::new("probe_pm_token".to_string())), // The token string representing a payment method.
                    ..Default::default()
                },
            )),
            ..Default::default()
        }),
        return_url: Some("https://example.com/recurring-return".to_string()),
        connector_customer_id: Some("cust_probe_123".to_string()),
        payment_method_type: Some(PaymentMethodType::PayPal.into()),
        off_session: Some(true), // Behavioral Flags and Preferences.
        ..Default::default()
    }
}

pub fn build_refund_request(
    connector_transaction_id: &str,
    connector_feature_data: &str,
) -> PaymentServiceRefundRequest {
    PaymentServiceRefundRequest {
        merchant_refund_id: Some("probe_refund_001".to_string()), // Identification.
        connector_transaction_id: connector_transaction_id.to_string(),
        payment_amount: 1000, // Amount Information.
        refund_amount: Some(Money {
            minor_amount: 1000,
            currency: Currency::Usd.into(),
        }),
        reason: Some("customer_request".to_string()), // Reason for the refund.
        payment_method: Some(PaymentMethod {
            // Original payment method, for connectors that require it again on refund (e.g. Worldpay RAFT).
            payment_method: Some(payment_method::PaymentMethod::CardWithNoCvc(
                CardDetailsWithNoCvc {
                    card_number: Some(CardNumber::from_str("4111111111111111").unwrap()), // Card Identification.
                    card_exp_month: Some(Secret::new("03".to_string())),
                    card_exp_year: Some(Secret::new("2030".to_string())),
                    card_holder_name: Some(Secret::new("John Doe".to_string())), // Cardholder Information.
                    card_network: Some(CardNetwork::Visa.into()),
                    ..Default::default()
                },
            )),
            ..Default::default()
        }),
        connector_feature_data: Some(Secret::new(connector_feature_data.to_string())), // Connector-specific metadata for the transaction.
        ..Default::default()
    }
}

pub fn build_reverse_request(
    connector_transaction_id: &str,
    merchant_reverse_id: &str,
    connector_feature_data: &str,
) -> PaymentServiceReverseRequest {
    PaymentServiceReverseRequest {
        merchant_reverse_id: Some(merchant_reverse_id.to_string()), // Identification.
        connector_transaction_id: connector_transaction_id.to_string(),
        amount: Some(Money {
            // Original payment amount and currency.
            minor_amount: 1000,
            currency: Currency::Usd.into(),
        }),
        payment_method: Some(PaymentMethod {
            // Original payment method for connectors that require PAN and expiry again.
            payment_method: Some(payment_method::PaymentMethod::CardWithNoCvc(
                CardDetailsWithNoCvc {
                    card_number: Some(CardNumber::from_str("4111111111111111").unwrap()), // Card Identification.
                    card_exp_month: Some(Secret::new("03".to_string())),
                    card_exp_year: Some(Secret::new("2030".to_string())),
                    card_network: Some(CardNetwork::Visa.into()),
                    ..Default::default()
                },
            )),
            ..Default::default()
        }),
        capture_method: Some(CaptureMethod::Manual.into()), // Original payment's capture method, not the reversal's disposition. Worldpay RAFT reverses MANUAL completions and AUTOMATIC purchases at different endpoints.
        connector_feature_data: Some(Secret::new(connector_feature_data.to_string())), // Connector-specific metadata for the transaction.
        ..Default::default()
    }
}

pub fn build_setup_recurring_request() -> PaymentServiceSetupRecurringRequest {
    PaymentServiceSetupRecurringRequest {
        merchant_recurring_payment_id: "probe_mandate_001".to_string(), // Identification.
        amount: Some(Money {
            // Mandate Details.
            minor_amount: 0,
            currency: Currency::Usd.into(),
        }),
        payment_method: Some(PaymentMethod {
            payment_method: Some(payment_method::PaymentMethod::Card(CardDetails {
                card_number: Some(CardNumber::from_str("4111111111111111").unwrap()), // Card Identification.
                card_exp_month: Some(Secret::new("03".to_string())),
                card_exp_year: Some(Secret::new("2030".to_string())),
                card_cvc: Some(Secret::new("737".to_string())),
                card_holder_name: Some(Secret::new("John Doe".to_string())), // Cardholder Information.
                ..Default::default()
            })),
            ..Default::default()
        }),
        address: Some(PaymentAddress {
            // Address Information.
            billing_address: Some(Address {
                ..Default::default()
            }),
            ..Default::default()
        }),
        auth_type: AuthenticationType::NoThreeDs.into(), // Type of authentication to be used.
        enrolled_for_3ds: false, // Indicates if the customer is enrolled for 3D Secure.
        return_url: Some("https://example.com/mandate-return".to_string()), // URL to redirect after setup.
        setup_future_usage: Some(FutureUsage::OffSession.into()), // Indicates future usage intention.
        request_incremental_authorization: false, // Indicates if incremental authorization is requested.
        customer_acceptance: Some(CustomerAcceptance {
            // Details of customer acceptance.
            acceptance_type: AcceptanceType::Offline.into(), // Type of acceptance (e.g., online, offline).
            accepted_at: 0, // Timestamp when the acceptance was made (Unix timestamp, seconds since epoch).
            ..Default::default()
        }),
        ..Default::default()
    }
}

pub fn build_void_request(
    connector_transaction_id: &str,
    merchant_void_id: &str,
    connector_feature_data: &str,
) -> PaymentServiceVoidRequest {
    PaymentServiceVoidRequest {
        merchant_void_id: Some(merchant_void_id.to_string()), // Identification.
        connector_transaction_id: connector_transaction_id.to_string(),
        amount: Some(Money {
            // Amount Information.
            minor_amount: 1000,
            currency: Currency::Usd.into(),
        }),
        connector_feature_data: Some(Secret::new(connector_feature_data.to_string())), // Connector-specific metadata for the transaction.
        ..Default::default()
    }
}

// Scenario: One-step Payment (Authorize + Capture)
// Simple payment that authorizes and captures in one call. Use for immediate charges.
#[allow(dead_code)]
pub async fn process_checkout_autocapture(
    client: &ConnectorClient,
    _merchant_transaction_id: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    // Step 1: Authorize — reserve funds on the payment method
    let authorize_response = client
        .authorize(
            build_authorize_request("AUTOMATIC", _merchant_transaction_id),
            &HashMap::new(),
            None,
        )
        .await?;

    match authorize_response.status() {
        PaymentStatus::Failure | PaymentStatus::AuthorizationFailed => {
            return Err(format!("Payment failed: {:?}", authorize_response.error).into())
        }
        PaymentStatus::Pending => return Ok("pending — awaiting webhook".to_string()),
        _ => {}
    }

    Ok(format!(
        "Payment: {:?} — {}",
        authorize_response.status(),
        authorize_response
            .connector_transaction_id
            .as_deref()
            .unwrap_or("")
    ))
}

// Scenario: Card Payment (Authorize + Capture)
// Two-step card payment. First authorize, then capture. Use when you need to verify funds before finalizing.
#[allow(dead_code)]
pub async fn process_checkout_card(
    client: &ConnectorClient,
    _merchant_transaction_id: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    // Step 1: Authorize — reserve funds on the payment method
    let authorize_response = client
        .authorize(
            build_authorize_request("MANUAL", _merchant_transaction_id),
            &HashMap::new(),
            None,
        )
        .await?;

    match authorize_response.status() {
        PaymentStatus::Failure | PaymentStatus::AuthorizationFailed => {
            return Err(format!("Payment failed: {:?}", authorize_response.error).into())
        }
        PaymentStatus::Pending => return Ok("pending — awaiting webhook".to_string()),
        _ => {}
    }

    // Step 2: Capture — settle the reserved funds
    let capture_response = client
        .capture(
            build_capture_request(
                authorize_response
                    .connector_transaction_id
                    .as_deref()
                    .unwrap_or(""),
                _merchant_transaction_id,
                authorize_response
                    .connector_feature_data
                    .as_ref()
                    .map(|data| data.peek().as_str())
                    .unwrap_or("{}"),
            ),
            &HashMap::new(),
            None,
        )
        .await?;

    if capture_response.status() == PaymentStatus::Failure {
        return Err(format!("Capture failed: {:?}", capture_response.error).into());
    }

    Ok(format!(
        "Payment completed: {}",
        authorize_response
            .connector_transaction_id
            .as_deref()
            .unwrap_or("")
    ))
}

// Scenario: Refund
// Return funds to the customer for a completed payment.
#[allow(dead_code)]
pub async fn process_refund(
    client: &ConnectorClient,
    _merchant_transaction_id: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    // Step 1: Authorize — reserve funds on the payment method
    let authorize_response = client
        .authorize(
            build_authorize_request("AUTOMATIC", _merchant_transaction_id),
            &HashMap::new(),
            None,
        )
        .await?;

    match authorize_response.status() {
        PaymentStatus::Failure | PaymentStatus::AuthorizationFailed => {
            return Err(format!("Payment failed: {:?}", authorize_response.error).into())
        }
        PaymentStatus::Pending => return Ok("pending — awaiting webhook".to_string()),
        _ => {}
    }

    // Step 2: Refund — return funds to the customer
    let refund_response = client
        .refund(
            build_refund_request(
                authorize_response
                    .connector_transaction_id
                    .as_deref()
                    .unwrap_or(""),
                authorize_response
                    .connector_feature_data
                    .as_ref()
                    .map(|data| data.peek().as_str())
                    .unwrap_or("{}"),
            ),
            &HashMap::new(),
            None,
        )
        .await?;

    if refund_response.status() == RefundStatus::RefundFailure {
        return Err(format!("Refund failed: {:?}", refund_response.error).into());
    }

    Ok(format!("Refunded: {:?}", refund_response.status()))
}

// Scenario: Void Payment
// Cancel an authorized but not-yet-captured payment.
#[allow(dead_code)]
pub async fn process_void_payment(
    client: &ConnectorClient,
    _merchant_transaction_id: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    // Step 1: Authorize — reserve funds on the payment method
    let authorize_response = client
        .authorize(
            build_authorize_request("MANUAL", _merchant_transaction_id),
            &HashMap::new(),
            None,
        )
        .await?;

    match authorize_response.status() {
        PaymentStatus::Failure | PaymentStatus::AuthorizationFailed => {
            return Err(format!("Payment failed: {:?}", authorize_response.error).into())
        }
        PaymentStatus::Pending => return Ok("pending — awaiting webhook".to_string()),
        _ => {}
    }

    // Step 2: Void — release reserved funds (cancel authorization)
    let void_response = client
        .void(
            build_void_request(
                authorize_response
                    .connector_transaction_id
                    .as_deref()
                    .unwrap_or(""),
                _merchant_transaction_id,
                authorize_response
                    .connector_feature_data
                    .as_ref()
                    .map(|data| data.peek().as_str())
                    .unwrap_or("{}"),
            ),
            &HashMap::new(),
            None,
        )
        .await?;

    Ok(format!("Voided: {:?}", void_response.status()))
}

// Scenario: Get Payment Status
// Retrieve current payment status from the connector.
#[allow(dead_code)]
pub async fn process_get_payment(
    client: &ConnectorClient,
    _merchant_transaction_id: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    // Step 1: Authorize — reserve funds on the payment method
    let authorize_response = client
        .authorize(
            build_authorize_request("MANUAL", _merchant_transaction_id),
            &HashMap::new(),
            None,
        )
        .await?;

    match authorize_response.status() {
        PaymentStatus::Failure | PaymentStatus::AuthorizationFailed => {
            return Err(format!("Payment failed: {:?}", authorize_response.error).into())
        }
        PaymentStatus::Pending => return Ok("pending — awaiting webhook".to_string()),
        _ => {}
    }

    // Step 2: Get — retrieve current payment status from the connector
    let get_response = client
        .get(
            build_get_request(
                authorize_response
                    .connector_transaction_id
                    .as_deref()
                    .unwrap_or(""),
                _merchant_transaction_id,
                "MANUAL",
                authorize_response
                    .connector_feature_data
                    .as_ref()
                    .map(|data| data.peek().as_str())
                    .unwrap_or("{}"),
            ),
            &HashMap::new(),
            None,
        )
        .await?;

    Ok(format!("Status: {:?}", get_response.status()))
}

// Flow: PaymentService.Authorize (Card)
#[allow(dead_code)]
pub async fn process_authorize(
    client: &ConnectorClient,
    _merchant_transaction_id: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let response = client
        .authorize(
            build_authorize_request("AUTOMATIC", _merchant_transaction_id),
            &HashMap::new(),
            None,
        )
        .await?;
    match response.status() {
        PaymentStatus::Failure | PaymentStatus::AuthorizationFailed => {
            Err(format!("Authorize failed: {:?}", response.error).into())
        }
        PaymentStatus::Pending => Ok("pending — await webhook".to_string()),
        _ => Ok(format!(
            "Authorized: {}",
            response.connector_transaction_id.as_deref().unwrap_or("")
        )),
    }
}

// Flow: PaymentService.Capture
#[allow(dead_code)]
pub async fn process_capture(
    client: &ConnectorClient,
    _merchant_transaction_id: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let response = client.capture(build_capture_request("19260723171214000233", _merchant_transaction_id, "{\"transaction_type\":\"credit\",\"reference_trace_numbers\":{\"authorization_number\":\"123456\",\"retrieval_ref_number\":\"123456789012\",\"system_trace_number\":\"000001\"}}"), &HashMap::new(), None).await?;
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
            build_get_request(
                "probe_connector_txn_001",
                _merchant_transaction_id,
                "MANUAL",
                "{}",
            ),
            &HashMap::new(),
            None,
        )
        .await?;
    Ok(format!("status: {:?}", response.status()))
}

// Flow: PaymentService.IncrementalAuthorization
#[allow(dead_code)]
pub async fn process_incremental_authorization(
    client: &ConnectorClient,
    _merchant_transaction_id: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let response = client.incremental_authorization(build_incremental_authorization_request(_merchant_transaction_id, "{\"transaction_type\":\"credit\",\"reference_trace_numbers\":{\"authorization_number\":\"123456\",\"retrieval_ref_number\":\"123456789012\",\"system_trace_number\":\"000001\"},\"original_authorized_amount\":{\"amount\":1000,\"currency\":\"USD\"},\"terminal_data\":{\"EntryMode\":\"KEYED\",\"POSConditionCode\":\"59\",\"TerminalEntryCap\":\"0\"},\"ecommerce_data\":{\"E-commerceIndicator\":\"07\"},\"proc_flags_indicators\":{\"EstimatedAuth\":\"Y\"},\"brand_specific_data\":{\"VisaSpecificData\":{\"VisaTransactionId\":\"263010131742906\"}}}"), &HashMap::new(), None).await?;
    Ok(format!("status: {:?}", response.status()))
}

// Flow: PaymentService.ProxyAuthorize
#[allow(dead_code)]
pub async fn process_proxy_authorize(
    client: &ConnectorClient,
    _merchant_transaction_id: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let response = client
        .proxy_authorize(build_proxy_authorize_request(), &HashMap::new(), None)
        .await?;
    Ok(format!("status: {:?}", response.status()))
}

// Flow: PaymentService.ProxySetupRecurring
#[allow(dead_code)]
pub async fn process_proxy_setup_recurring(
    client: &ConnectorClient,
    _merchant_transaction_id: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let response = client
        .proxy_setup_recurring(build_proxy_setup_recurring_request(), &HashMap::new(), None)
        .await?;
    Ok(format!("status: {:?}", response.status()))
}

// Flow: RecurringPaymentService.Charge
#[allow(dead_code)]
pub async fn process_recurring_charge(
    client: &ConnectorClient,
    _merchant_transaction_id: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let response = client
        .recurring_charge(build_recurring_charge_request(), &HashMap::new(), None)
        .await?;
    Ok(format!("status: {:?}", response.status()))
}

// Flow: PaymentService.Reverse
#[allow(dead_code)]
pub async fn process_reverse(
    client: &ConnectorClient,
    _merchant_transaction_id: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let response = client.reverse(build_reverse_request("19260723171214000233", _merchant_transaction_id, "{\"transaction_type\":\"credit\",\"reference_trace_numbers\":{\"authorization_number\":\"123456\",\"retrieval_ref_number\":\"123456789012\",\"system_trace_number\":\"000001\"},\"original_authorized_amount\":{\"amount\":1000,\"currency\":\"USD\"},\"terminal_data\":{\"EntryMode\":\"KEYED\",\"POSConditionCode\":\"59\",\"TerminalEntryCap\":\"0\"},\"ecommerce_data\":{\"E-commerceIndicator\":\"07\"}}"), &HashMap::new(), None).await?;
    Ok(format!("status: {:?}", response.status()))
}

// Flow: PaymentService.SetupRecurring
#[allow(dead_code)]
pub async fn process_setup_recurring(
    client: &ConnectorClient,
    _merchant_transaction_id: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let response = client
        .setup_recurring(build_setup_recurring_request(), &HashMap::new(), None)
        .await?;
    if response.status() == PaymentStatus::Failure {
        return Err(format!("Setup failed: {:?}", response.error).into());
    }
    Ok(format!(
        "Mandate: {}",
        response
            .connector_recurring_payment_id
            .as_deref()
            .unwrap_or("")
    ))
}

// Flow: PaymentService.Void
#[allow(dead_code)]
pub async fn process_void(
    client: &ConnectorClient,
    _merchant_transaction_id: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let response = client.void(build_void_request("19260723171214000233", _merchant_transaction_id, "{\"transaction_type\":\"credit\",\"reference_trace_numbers\":{\"authorization_number\":\"123456\",\"retrieval_ref_number\":\"123456789012\",\"system_trace_number\":\"000001\"}}"), &HashMap::new(), None).await?;
    Ok(format!("status: {:?}", response.status()))
}

#[allow(dead_code)]
#[tokio::main]
async fn main() {
    let client = build_client();
    let flow = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "process_checkout_autocapture".to_string());
    let result: Result<String, Box<dyn std::error::Error>> = match flow.as_str() {
        "process_checkout_autocapture" => process_checkout_autocapture(&client, "order_001").await,
        "process_checkout_card" => process_checkout_card(&client, "order_001").await,
        "process_refund" => process_refund(&client, "order_001").await,
        "process_void_payment" => process_void_payment(&client, "order_001").await,
        "process_get_payment" => process_get_payment(&client, "order_001").await,
        "process_authorize" => process_authorize(&client, "txn_001").await,
        "process_capture" => process_capture(&client, "txn_001").await,
        "process_get" => process_get(&client, "txn_001").await,
        "process_incremental_authorization" => {
            process_incremental_authorization(&client, "txn_001").await
        }
        "process_proxy_authorize" => process_proxy_authorize(&client, "txn_001").await,
        "process_proxy_setup_recurring" => process_proxy_setup_recurring(&client, "txn_001").await,
        "process_recurring_charge" => process_recurring_charge(&client, "txn_001").await,
        "process_reverse" => process_reverse(&client, "txn_001").await,
        "process_setup_recurring" => process_setup_recurring(&client, "txn_001").await,
        "process_void" => process_void(&client, "txn_001").await,
        _ => {
            eprintln!("Unknown flow: {}. Available: process_checkout_autocapture, process_checkout_card, process_refund, process_void_payment, process_get_payment, process_authorize, process_capture, process_get, process_incremental_authorization, process_proxy_authorize, process_proxy_setup_recurring, process_recurring_charge, process_reverse, process_setup_recurring, process_void", flow);
            return;
        }
    };
    match result {
        Ok(msg) => println!("✓ {msg}"),
        Err(e) => eprintln!("✗ {e}"),
    }
}
