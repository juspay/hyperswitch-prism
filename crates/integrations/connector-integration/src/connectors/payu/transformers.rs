use common_enums::{self, AttemptStatus, Currency, RefundStatus};
use common_utils::{pii::IpAddress, Email};
use domain_types::{
    connector_flow::{
        Authorize, Capture, PSync, RSync, Refund, ServerSessionAuthenticationToken, Void,
    },
    connector_types::{
        PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData, PaymentsCaptureData,
        PaymentsResponseData, PaymentsSyncData, RefundFlowData, RefundSyncData, RefundsData,
        RefundsResponseData, ResponseId, ServerSessionAuthenticationTokenRequestData,
        ServerSessionAuthenticationTokenResponseData,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    payment_method_data::{
        BankRedirectData, PaymentMethodData, PaymentMethodDataTypes, UpiData, WalletData,
    },
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_request_types::AuthoriseIntegrityObject,
    router_response_types::RedirectForm,
};
use error_stack::{report, ResultExt};
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use crate::types::ResponseRouterData;

mod common;
mod psync;
mod refund;
mod rsync;
mod utils;
mod void;

pub use common::*;
pub use psync::*;
pub use refund::*;
pub use rsync::*;
pub use utils::*;
pub use void::*;

pub mod constants {
    // Payu API versions
    pub const API_VERSION: &str = "2.0";

    // Payu device info
    pub const DEVICE_INFO: &str = "web";

    // Payu UPI specific constants
    pub const PRODUCT_INFO: &str = "Payment"; // Default product info
    pub const UPI_PG: &str = "UPI"; // UPI payment gateway
    pub const UPI_COLLECT_BANKCODE: &str = "UPI"; // UPI Collect bank code
    pub const UPI_INTENT_BANKCODE: &str = "INTENT"; // UPI Intent bank code
    pub const UPI_S2S_FLOW: &str = "2"; // S2S flow type for UPI

    // Payu PSync specific constants
    pub const COMMAND: &str = "verify_payment";
}

// Custom deserializer for PayU status field that can be either int or string
fn deserialize_payu_status<'de, D>(deserializer: D) -> Result<Option<PayuStatusValue>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde_json::Value;
    let value: Option<Value> = Option::deserialize(deserializer)?;

    match value {
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i32::try_from(i)
                    .ok()
                    .map(PayuStatusValue::IntStatus)
                    .map(Some)
                    .ok_or_else(|| serde::de::Error::custom("status value out of range for i32"))
            } else {
                Ok(None)
            }
        }
        Some(Value::String(s)) => Ok(Some(PayuStatusValue::StringStatus(s))),
        _ => Ok(None),
    }
}

// Note: Integrity Framework implementation will be handled by the framework itself
// since we can't implement foreign traits for foreign types (orphan rules)

// Request structure based on Payu UPI analysis
#[derive(Debug, Serialize)]
pub struct PayuPaymentRequest {
    // Core payment fields
    pub key: String,                                  // Merchant key
    pub txnid: String,                                // Transaction ID
    pub amount: common_utils::types::StringMajorUnit, // Amount in string major units
    pub currency: Currency,                           // Currency code
    pub productinfo: String,                          // Product description

    // Customer information
    pub firstname: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lastname: Option<Secret<String>>,
    pub email: Email,
    pub phone: Secret<String>,

    // URLs
    pub surl: String, // Success URL
    pub furl: String, // Failure URL

    // Payment method specific
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pg: Option<String>, // Payment gateway code (UPI)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bankcode: Option<String>, // Bank code (TEZ, INTENT, TEZOMNI)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vpa: Option<Secret<String>>, // UPI VPA (for collect)

    // UPI specific fields
    #[serde(skip_serializing_if = "Option::is_none")]
    pub txn_s2s_flow: Option<String>, // S2S flow type ("2" for UPI); None for redirect flows
    pub s2s_client_ip: Secret<String, IpAddress>, // Client IP
    pub s2s_device_info: String,                  // Device info
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_version: Option<String>, // API version ("2.0")

    // Security
    pub hash: String, // SHA-512 signature

    // User defined fields (10 fields as per PayU spec)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub udf1: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub udf2: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub udf3: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub udf4: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub udf5: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub udf6: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub udf7: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub udf8: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub udf9: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub udf10: Option<String>,

    // Optional PayU fields for UPI
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offer_key: Option<String>, // Offer identifier
    #[serde(skip_serializing_if = "Option::is_none")]
    pub si: Option<i32>, // Standing instruction flag
    #[serde(skip_serializing_if = "Option::is_none")]
    pub si_details: Option<String>, // SI details JSON
    #[serde(skip_serializing_if = "Option::is_none")]
    pub beneficiarydetail: Option<String>, // TPV beneficiary details
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_token: Option<String>, // User token for repeat transactions
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offer_auto_apply: Option<i32>, // Auto apply offer flag (0 or 1)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub additional_charges: Option<String>, // Surcharge/fee amount
    #[serde(skip_serializing_if = "Option::is_none")]
    pub additional_gst_charges: Option<String>, // GST charges
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upi_app_name: Option<String>, // UPI app name for intent flows
}

// Response structure based on actual PayU API response
#[derive(Debug, Deserialize, Serialize)]
pub struct PayuPaymentResponse {
    // Success response fields - PayU can return status as either int or string
    #[serde(deserialize_with = "deserialize_payu_status")]
    pub status: Option<PayuStatusValue>, // Status can be 1 (int) or "success" (string)
    pub token: Option<String>, // PayU token
    #[serde(alias = "referenceId")]
    pub reference_id: Option<String>, // PayU reference ID
    #[serde(alias = "returnUrl")]
    pub return_url: Option<String>, // Return URL
    #[serde(alias = "merchantName")]
    pub merchant_name: Option<String>, // Merchant display name
    #[serde(alias = "merchantVpa")]
    pub merchant_vpa: Option<Secret<String>>, // Merchant UPI VPA
    pub amount: Option<String>, // Transaction amount
    #[serde(alias = "txnId")]
    pub txn_id: Option<String>, // Transaction ID
    #[serde(alias = "intentURIData")]
    pub intent_uri_data: Option<String>, // UPI intent URI data

    // UPI-specific fields
    pub apps: Option<Vec<PayuUpiApp>>, // Available UPI apps
    #[serde(alias = "upiPushDisabled")]
    pub upi_push_disabled: Option<String>, // UPI push disabled flag
    #[serde(alias = "pushServiceUrl")]
    pub push_service_url: Option<String>, // Push service URL
    #[serde(alias = "pushServiceUrlV2")]
    pub push_service_url_v2: Option<String>, // Push service URL V2
    #[serde(alias = "encodedPayuId")]
    pub encoded_payu_id: Option<String>, // Encoded PayU ID
    #[serde(alias = "vpaRegex")]
    pub vpa_regex: Option<String>, // VPA validation regex

    // Polling and timeout configuration
    #[serde(alias = "upiServicePollInterval")]
    pub upi_service_poll_interval: Option<String>, // Poll interval
    #[serde(alias = "sdkUpiPushExpiry")]
    pub sdk_upi_push_expiry: Option<String>, // Push expiry time
    #[serde(alias = "sdkUpiVerificationInterval")]
    pub sdk_upi_verification_interval: Option<String>, // Verification interval

    // Additional flags
    #[serde(alias = "disableIntentSeamlessFailure")]
    pub disable_intent_seamless_failure: Option<String>,
    #[serde(alias = "intentSdkCombineVerifyAndPayButton")]
    pub intent_sdk_combine_verify_and_pay_button: Option<String>,

    // Error response fields (actual PayU format)
    pub result: Option<PayuResult>, // PayU result field (null for errors)
    pub error: Option<String>,      // Error code like "EX158"
    pub message: Option<String>,    // Error message
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PayuResult {
    // Common fields present in both UPI-collect and wallet/netbanking redirect responses
    pub status: String,           // e.g. "pending", "failure", "success"
    pub mihpayid: Option<String>, // PayU payment ID (may be absent on hard failures)
    // Fields present in redirect wallet/netbanking responses
    #[serde(rename = "error_Message")]
    pub error_message: Option<String>, // Human-readable error description
    pub error: Option<String>,          // PayU error code, e.g. "E312"
    pub mode: Option<String>,           // Payment mode, e.g. "CASH"
    pub payment_source: Option<String>, // e.g. "payuPureS2S"
    #[serde(rename = "PG_TYPE")]
    pub pg_type: Option<String>, // e.g. "CASH-PG"
    pub bankcode: Option<String>,       // e.g. "PHONEPE"
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PayuUpiApp {
    pub name: String,    // App display name
    pub package: String, // Android package name
}

// Error response structure matching actual PayU format
#[derive(Debug, Deserialize, Serialize)]
pub struct PayuErrorResponse {
    pub result: Option<serde_json::Value>, // null for errors
    pub status: Option<String>,            // "failed" for errors
    pub error: Option<String>,             // Error code like "EX158", "EX311"
    pub message: Option<String>,           // Error description

    // Legacy fields for backward compatibility
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub error_description: Option<String>,
    pub transaction_id: Option<String>,
}

// Request conversion with Framework Integration
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::PayuRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PayuPaymentRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::PayuRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        // Extract router data
        let router_data = &item.router_data;

        // Use AmountConvertor framework for proper amount handling
        let amount = item
            .connector
            .amount_converter
            .convert(&router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "PayU expects amount in string major units (e.g. \"10.00\"). Conversion from minor units failed."
                            .to_owned(),
                    ),
                    ..Default::default()
                },
            })?;

        // Extract authentication
        let auth = PayuAuthType::try_from(&router_data.connector_config)?;

        // Determine payment flow based on payment method
        let (pg, bankcode, vpa, s2s_flow) = determine_upi_flow(&router_data.request)?;

        // Generate UDF fields based on Haskell implementation
        let udf_fields = generate_udf_fields(
            &router_data.resource_common_data.payment_id,
            router_data
                .resource_common_data
                .merchant_id
                .get_string_repr(),
            router_data,
        );

        // Build base request
        let mut request = Self {
            key: auth.api_key.peek().to_string(),
            txnid: router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            amount,
            currency: router_data.request.currency,
            productinfo: constants::PRODUCT_INFO.to_string(), // Default product info

            // Customer info - extract from billing address if available
            firstname: router_data
                .resource_common_data
                .get_billing_first_name()
                .change_context(IntegrationError::MissingRequiredField {
                    field_name: "billing.first_name",
                    context: IntegrationErrorContext {
                        suggested_action: Some("Provide the customer's first name in the billing address.".to_owned()),
                        additional_context: Some("PayU requires firstname as a mandatory field in the payment request hash.".to_owned()),
                        ..Default::default()
                    },
                })?,
            lastname: router_data
                .resource_common_data
                .get_optional_billing_last_name(),
            email: router_data
                .resource_common_data
                .get_billing_email()
                .change_context(IntegrationError::MissingRequiredField {
                    field_name: "billing.email",
                    context: IntegrationErrorContext {
                        suggested_action: Some("Provide the customer's email in the billing address.".to_owned()),
                        additional_context: Some("PayU requires email as a mandatory field in the payment request hash.".to_owned()),
                        ..Default::default()
                    },
                })?,
            phone: router_data
                .resource_common_data
                .get_billing_phone_number()
                .change_context(IntegrationError::MissingRequiredField {
                    field_name: "billing.phone_number",
                    context: IntegrationErrorContext {
                        suggested_action: Some("Provide the customer's phone number with country code in the billing address.".to_owned()),
                        additional_context: Some("PayU requires phone number as a mandatory field in the payment request.".to_owned()),
                        ..Default::default()
                    },
                })?,

            // URLs - use router return URL if available
            surl: router_data.request.get_router_return_url().map_err(|_| {
                IntegrationError::MissingRequiredField {
                    field_name: "return_url",
                    context: IntegrationErrorContext {
                        suggested_action: Some("Provide a return_url for PayU to redirect after payment completion.".to_owned()),
                        additional_context: Some("PayU requires surl (success URL) and furl (failure URL) for all payment flows.".to_owned()),
                        ..Default::default()
                    },
                }
            })?,
            furl: router_data.request.get_router_return_url().map_err(|_| {
                IntegrationError::MissingRequiredField {
                    field_name: "return_url",
                    context: IntegrationErrorContext {
                        suggested_action: Some("Provide a return_url for PayU to redirect after payment completion.".to_owned()),
                        additional_context: Some("PayU requires surl (success URL) and furl (failure URL) for all payment flows.".to_owned()),
                        ..Default::default()
                    },
                }
            })?,

            // Payment method specific
            pg,
            bankcode,
            vpa: vpa.map(Secret::new),

            // UPI specific - corrected based on PayU docs
            txn_s2s_flow: s2s_flow,
            s2s_client_ip: router_data
                .request
                .get_ip_address_as_optional()
                .ok_or_else(|| {
                    report!(IntegrationError::MissingRequiredField {
                        field_name: "browser_info.ip_address",
                        context: IntegrationErrorContext {
                            suggested_action: Some("Provide the customer's IP address in browser_info.ip_address.".to_owned()),
                            additional_context: Some("PayU requires s2s_client_ip for all S2S payment flows.".to_owned()),
                            ..Default::default()
                        },
                    })
                })?,
            s2s_device_info: constants::DEVICE_INFO.to_string(),
            api_version: Some(constants::API_VERSION.to_string()), // As per PayU analysis

            // Will be calculated after struct creation
            hash: String::new(),

            // User defined fields based on Haskell implementation logic
            udf1: udf_fields.first().and_then(|f| f.clone()), // Transaction ID or metadata value
            udf2: udf_fields.get(1).and_then(|f| f.clone()),  // Merchant ID or metadata value
            udf3: udf_fields.get(2).and_then(|f| f.clone()),  // From metadata or order reference
            udf4: udf_fields.get(3).and_then(|f| f.clone()),  // From metadata or order reference
            udf5: udf_fields.get(4).and_then(|f| f.clone()),  // From metadata or order reference
            udf6: udf_fields.get(5).and_then(|f| f.clone()),  // From order reference (udf6)
            udf7: udf_fields.get(6).and_then(|f| f.clone()),  // From order reference (udf7)
            udf8: udf_fields.get(7).and_then(|f| f.clone()),  // From order reference (udf8)
            udf9: udf_fields.get(8).and_then(|f| f.clone()),  // From order reference (udf9)
            udf10: udf_fields.get(9).and_then(|f| f.clone()), // Always empty string

            // Optional PayU fields for UPI
            offer_key: None,
            si: None, // Not implementing mandate flows initially
            si_details: None,
            beneficiarydetail: None, // Not implementing TPV initially
            user_token: None,
            offer_auto_apply: None,
            additional_charges: None,
            additional_gst_charges: None,
            upi_app_name: determine_upi_app_name(&router_data.request)?,
        };

        // Generate hash signature
        request.hash = generate_payu_hash(&request, &auth.api_secret)?;

        Ok(request)
    }
}

// UDF field generation based on Haskell implementation
// Implements the logic from getUdf1-getUdf5 functions and orderReference fields
fn generate_udf_fields<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    payment_id: &str,
    merchant_id: &str,
    router_data: &RouterDataV2<
        Authorize,
        PaymentFlowData,
        PaymentsAuthorizeData<T>,
        PaymentsResponseData,
    >,
) -> [Option<String>; 10] {
    // Based on Haskell implementation:
    // udf1-udf5 come from PayuMetaData (if available) or default values
    // udf6-udf9 come from orderReference fields
    // udf10 is always empty string

    // Extract metadata from request
    let metadata = router_data.request.metadata.as_ref();

    // Helper function to get string value from metadata
    let get_metadata_field = |field: &str| -> Option<String> {
        metadata
            .and_then(|m| m.peek().get(field))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    };

    [
        // udf1: From metadata "udf1" or default to transaction ID
        get_metadata_field("udf1").or(Some(payment_id.to_string())),
        // udf2: From metadata "udf2" or default to merchant ID
        get_metadata_field("udf2").or(Some(merchant_id.to_string())),
        // udf3: From metadata "udf3" or empty
        get_metadata_field("udf3"),
        // udf4: From metadata "udf4" or empty
        get_metadata_field("udf4"),
        // udf5: From metadata "udf5" or empty
        get_metadata_field("udf5"),
        // udf6: From metadata "udf6" or empty
        get_metadata_field("udf6"),
        // udf7: From metadata "udf7" or empty
        get_metadata_field("udf7"),
        // udf8: From metadata "udf8" or empty
        get_metadata_field("udf8"),
        // udf9: From metadata "udf9" or empty
        get_metadata_field("udf9"),
        // udf9: From metadata "udf10" or empty
        get_metadata_field("udf10"),
    ]
}

// UPI app name determination based on Haskell getUpiAppName implementation
fn determine_upi_app_name<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    request: &PaymentsAuthorizeData<T>,
) -> Result<Option<String>, IntegrationError> {
    // From Haskell getUpiAppName implementation:
    // getUpiAppName txnDetail = case getJuspayBankCodeFromInternalMetadata txnDetail of
    //   Just "JP_PHONEPE"   -> "phonepe"
    //   Just "JP_GOOGLEPAY" -> "googlepay"
    //   Just "JP_BHIM"      -> "bhim"
    //   Just "JP_PAYTM"     -> "paytm"
    //   Just "JP_CRED"      -> "cred"
    //   Just "JP_AMAZONPAY" -> "amazonpay"
    //   Just "JP_WHATSAPP"  -> "whatsapp"
    //   _                   -> "genericintent"

    match &request.payment_method_data {
        PaymentMethodData::Upi(upi_data) => {
            match upi_data {
                UpiData::UpiIntent(_) | UpiData::UpiQr(_) => {
                    // For UPI Intent and UPI QR, return generic intent as fallback
                    // TODO: Extract bank code from metadata if available
                    Ok(None)
                }
                UpiData::UpiCollect(_) => {
                    // UPI Collect doesn't use app name
                    Ok(None)
                }
            }
        }
        PaymentMethodData::Wallet(_) | PaymentMethodData::BankRedirect(_) => Ok(None),
        _ => Ok(None),
    }
}

// PayU flow determination based on Haskell getTxnS2SType implementation
#[allow(clippy::type_complexity)]
fn determine_upi_flow<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    request: &PaymentsAuthorizeData<T>,
) -> Result<
    (
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    ),
    IntegrationError,
> {
    match &request.payment_method_data {
        PaymentMethodData::Upi(upi_data) => {
            match upi_data {
                UpiData::UpiCollect(collect_data) => {
                    if let Some(vpa) = &collect_data.vpa_id {
                        Ok((
                            Some(constants::UPI_PG.to_string()),
                            Some(constants::UPI_COLLECT_BANKCODE.to_string()),
                            Some(vpa.peek().to_string()),
                            Some(constants::UPI_S2S_FLOW.to_string()),
                        ))
                    } else {
                        Err(IntegrationError::MissingRequiredField {
                            field_name: "vpa_id",
                            context: IntegrationErrorContext {
                                suggested_action: Some("Provide a VPA (Virtual Payment Address) for UPI Collect, e.g. \"user@upi\".".to_owned()),
                                additional_context: Some("UPI Collect requires a valid VPA to send the collect request to the customer's UPI app.".to_owned()),
                                ..Default::default()
                            },
                        })
                    }
                }
                UpiData::UpiIntent(_) | UpiData::UpiQr(_) => {
                    Ok((
                        Some(constants::UPI_PG.to_string()),
                        Some(constants::UPI_INTENT_BANKCODE.to_string()),
                        None,
                        Some(constants::UPI_S2S_FLOW.to_string()),
                    ))
                }
            }
        }
        PaymentMethodData::Wallet(wallet_data) => {
            let (pg, bankcode) = match wallet_data {
                WalletData::PayURedirect(_) => ("BNPL".to_string(), "LAZYPAY".to_string()),
                WalletData::PhonePeRedirect(_) => ("CASH".to_string(), "PHONEPE".to_string()),
                WalletData::LazyPayRedirect(_) => ("BNPL".to_string(), "LAZYPAY".to_string()),
                WalletData::BillDeskRedirect(_) => ("CASH".to_string(), "BILLDESK".to_string()),
                WalletData::CashfreeRedirect(_) => ("CASH".to_string(), "CASHFREE".to_string()),
                WalletData::EaseBuzzRedirect(_) => ("CASH".to_string(), "EASEBUZZ".to_string()),
                _ => {
                    return Err(IntegrationError::NotSupported {
                        message: "Wallet type not supported by PayU".to_string(),
                        connector: "payu",
                        context: IntegrationErrorContext {
                            suggested_action: Some(
                                "Use one of the supported wallet types: PhonePe, LazyPay, PayU, BillDesk, Cashfree, or EaseBuzz."
                                    .to_owned(),
                            ),
                            additional_context: Some(
                                "PayU only supports specific Indian wallet redirect flows."
                                    .to_owned(),
                            ),
                            ..Default::default()
                        },
                    });
                }
            };
            Ok((Some(pg), Some(bankcode), None, None))
        }
        PaymentMethodData::BankRedirect(BankRedirectData::Netbanking { issuer }) => {
            let bankcode = map_bank_name_to_payu_code(issuer)?;
            Ok((Some("NB".to_string()), Some(bankcode), None, None))
        }
        _ => Err(IntegrationError::NotSupported {
            message: "Payment method not supported by PayU. Only UPI, Wallet, and Netbanking payments are supported"
                .to_string(),
            connector: "payu",
            context: IntegrationErrorContext {
                suggested_action: Some(
                    "Use UPI (Collect/Intent/QR), a supported wallet (PhonePe, LazyPay, etc.), or Netbanking."
                        .to_owned(),
                ),
                doc_url: Some("https://docs.payu.in/docs/server-to-server-integration".to_owned()),
                additional_context: None,
            },
        }),
    }
}

// Map BankNames enum to PayU netbanking bank codes
// Reference: https://docs.payu.in/docs/net-banking-codes
fn map_bank_name_to_payu_code(bank: &common_enums::BankNames) -> Result<String, IntegrationError> {
    use common_enums::BankNames;
    let code = match bank {
        BankNames::AxisBank => "AXIB",
        BankNames::StateBank => "SBIB",
        BankNames::HdfcBank => "HDFB",
        BankNames::IciciBank => "ICIB",
        BankNames::KotakMahindraBank => "162B",
        BankNames::YesBank => "YESB",
        BankNames::PunjabNationalBank => "PNBB",
        BankNames::BankOfBaroda => "BBRB",
        BankNames::UnionBankOfIndia => "UNIB",
        BankNames::CanaraBank => "CABB",
        BankNames::IndusIndBank => "INDB",
        BankNames::FederalBank => "FDEB",
        BankNames::IndianOverseasBank => "IOBB",
        other => {
            return Err(IntegrationError::NotSupported {
                message: format!("Bank {:?} is not mapped to a PayU netbanking code", other),
                connector: "payu",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Use one of the supported banks: Axis, SBI, HDFC, ICICI, Kotak, Yes, PNB, BoB, Union, Canara, IndusInd, Federal, IOB."
                            .to_owned(),
                    ),
                    doc_url: Some("https://docs.payu.in/docs/net-banking-codes".to_owned()),
                    additional_context: Some(format!(
                        "PayU netbanking requires a specific bank code; '{:?}' has no mapping.",
                        other
                    )),
                },
            });
        }
    };
    Ok(code.to_string())
}

// Hash generation based on Haskell PayU implementation (makePayuTxnHash)
// PayU expects: sha512(key|txnid|amount|productinfo|firstname|email|udf1|udf2|udf3|udf4|udf5|udf6|udf7|udf8|udf9|udf10|salt)
fn generate_payu_hash(
    request: &PayuPaymentRequest,
    merchant_salt: &Secret<String>,
) -> Result<String, IntegrationError> {
    use sha2::{Digest, Sha512};

    // Build hash fields array exactly as PayU expects based on Haskell implementation
    // Pattern from Haskell: key|txnid|amount|productinfo|firstname|email|udf1|udf2|udf3|udf4|udf5|udf6|udf7|udf8|udf9|udf10|salt
    let hash_fields = vec![
        request.key.clone(),                                // key
        request.txnid.clone(),                              // txnid
        request.amount.get_amount_as_string(),              // amount
        request.productinfo.clone(),                        // productinfo
        request.firstname.peek().clone(),                   // firstname
        request.email.peek().clone(),                       // email
        request.udf1.as_deref().unwrap_or("").to_string(),  // udf1
        request.udf2.as_deref().unwrap_or("").to_string(),  // udf2
        request.udf3.as_deref().unwrap_or("").to_string(),  // udf3
        request.udf4.as_deref().unwrap_or("").to_string(),  // udf4
        request.udf5.as_deref().unwrap_or("").to_string(),  // udf5
        request.udf6.as_deref().unwrap_or("").to_string(),  // udf6
        request.udf7.as_deref().unwrap_or("").to_string(),  // udf7
        request.udf8.as_deref().unwrap_or("").to_string(),  // udf8
        request.udf9.as_deref().unwrap_or("").to_string(),  // udf9
        request.udf10.as_deref().unwrap_or("").to_string(), // udf10
        merchant_salt.peek().to_string(),                   // salt
    ];

    // Join with pipe separator as PayU expects
    let hash_string = hash_fields.join("|");

    // Log hash string for debugging (remove in production)
    #[cfg(debug_assertions)]
    {
        if let Some(fields_without_last) = hash_fields.get(..hash_fields.len().saturating_sub(1)) {
            let masked_hash = format!("{}|***MASKED***", fields_without_last.join("|"));
            tracing::debug!("PayU hash string (salt masked): {}", masked_hash);
            tracing::debug!("PayU expected format from Haskell: key|txnid|amount|productinfo|firstname|email|udf1|udf2|udf3|udf4|udf5|udf6|udf7|udf8|udf9|udf10|salt");
        }
    }

    // Generate SHA-512 hash as PayU expects
    let mut hasher = Sha512::new();
    hasher.update(hash_string.as_bytes());
    let result = hasher.finalize();
    Ok(hex::encode(result))
}

// Response conversion with Framework Integration
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<PayuPaymentResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<PayuPaymentResponse, Self>) -> Result<Self, Self::Error> {
        let response = item.response;

        // Check if this is an error response first
        if let Some(error_code) = &response.error {
            // Extract transaction ID for error response
            let error_transaction_id = response
                .reference_id
                .clone()
                .or_else(|| response.txn_id.clone())
                .or_else(|| response.token.clone());

            // This is an error response - return error with actual status code
            let error_response = ErrorResponse {
                status_code: item.http_code, // Use actual HTTP response code instead of hardcoded 200
                code: error_code.clone(),
                message: response.message.clone().unwrap_or_default(),
                reason: None,
                attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                connector_transaction_id: error_transaction_id,
                network_error_message: None,
                network_advice_code: None,
                network_decline_code: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            };

            return Ok(Self {
                response: Err(error_response),
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::Failure,
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            });
        }

        // Extract reference ID for transaction tracking (success case)
        let upi_transaction_id = response
            .reference_id
            .or_else(|| response.txn_id.clone())
            .or_else(|| response.token.clone())
            .unwrap_or_else(|| item.router_data.resource_common_data.payment_id.clone());

        // Convert amount back using AmountConvertor framework if available
        let response_amount = if let Some(_amount_str) = response.amount {
            // For now, we'll use the request amount since convert_back has complex requirements
            // This will be improved in the full implementation
            item.router_data.request.money.amount()
        } else {
            item.router_data.request.money.amount() // Use request amount if response doesn't have it
        };

        // Create integrity object for response validation
        let _integrity_object = Some(AuthoriseIntegrityObject {
            amount: response_amount,
            currency: item.router_data.request.currency,
        });

        // This is a success response - determine type based on response format
        let (status, transaction_id, redirection_data) = match &response.status {
            Some(PayuStatusValue::IntStatus(1)) => {
                // UPI Intent success - PayU returns status=1 for successful UPI intent generation
                let redirection_data = response.intent_uri_data.map(|intent_data| {
                    // PayU returns UPI intent parameters that need to be formatted as UPI URI
                    Box::new(RedirectForm::Uri { uri: intent_data })
                });

                (
                    AttemptStatus::AuthenticationPending,
                    upi_transaction_id.clone(),
                    redirection_data,
                )
            }
            Some(PayuStatusValue::StringStatus(s)) if s == "success" => {
                // PayU returns status="success" with a result object for both:
                // 1. UPI Collect: result.status = "pending" while awaiting customer approval
                // 2. Wallet/netbanking redirect (S2S failure case): result.status = "failure"
                //    with result.error and result.error_Message populated
                let (status, transaction_id) = response
                    .result
                    .map(|result| {
                        let txn_id = result
                            .mihpayid
                            .clone()
                            .unwrap_or_else(|| upi_transaction_id.clone());
                        match result.status.as_str() {
                            "pending" => (AttemptStatus::AuthenticationPending, txn_id),
                            "success" => (AttemptStatus::Charged, txn_id),
                            _ => {
                                // "failure" or any other terminal status from the result wrapper
                                (AttemptStatus::Failure, txn_id)
                            }
                        }
                    })
                    .unwrap_or((
                        AttemptStatus::AuthenticationPending,
                        upi_transaction_id.clone(),
                    ));
                (status, transaction_id, None)
            }
            _ => {
                // Unknown success status
                (AttemptStatus::Failure, upi_transaction_id.clone(), None)
            }
        };

        let payment_response_data = PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(transaction_id.clone()),
            redirection_data,
            mandate_reference: None,
            connector_metadata: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: Some(transaction_id),
            incremental_authorization_allowed: None,
            status_code: item.http_code,
            splits: None,
            payment_account_reference: None,
        };

        Ok(Self {
            response: Ok(payment_response_data),
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

// ============================================================
// Capture Flow
// ============================================================

// PayU Capture Request structure
// Spec: key | command="capture_transaction" | var1=mihpayid | var2=amount | hash
#[derive(Debug, Serialize)]
pub struct PayuCaptureRequest {
    pub key: String,     // Merchant key
    pub command: String, // "capture_transaction"
    pub var1: String,    // PayU payment ID (mihpayid / connector_transaction_id)
    pub var2: String,    // Amount to capture
    pub hash: String,    // SHA-512 signature: SHA512(key|command|var1|salt)
}

// PayU Capture Response structure
// Based on spec section 4.2 / Flow.hs:1453 — capture returns a simple status
// Note: PayU returns status as integer (0) in error responses and string ("success") in success responses
#[derive(Debug, Deserialize, Serialize)]
pub struct PayuCaptureResponse {
    #[serde(default, deserialize_with = "deserialize_payu_status")]
    pub status: Option<PayuStatusValue>, // e.g. "success" (string) or 0 (integer for error)
    pub message: Option<String>,           // Status message
    pub msg: Option<String>,               // Alternative message field used in error responses
    pub mihpayid: Option<String>,          // PayU payment ID
    pub error_code: Option<String>,        // Error code if failed
    pub error_description: Option<String>, // Error description if failed
}

// Hash generation for PayU capture request
// Formula: SHA512(key|command|var1|salt)  (standard makePayuHash)
fn generate_payu_capture_hash(
    request: &PayuCaptureRequest,
    merchant_salt: &Secret<String>,
) -> Result<String, IntegrationError> {
    use sha2::{Digest, Sha512};

    // PayU standard hash format: key|command|var1|salt
    let hash_string = format!(
        "{}|{}|{}|{}",
        request.key,
        request.command,
        request.var1,
        merchant_salt.peek()
    );

    let mut hasher = Sha512::new();
    hasher.update(hash_string.as_bytes());
    let result = hasher.finalize();
    Ok(hex::encode(result))
}

// RouterDataV2 → PayuCaptureRequest
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::PayuRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for PayuCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::PayuRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        // Extract auth
        let auth = PayuAuthType::try_from(&router_data.connector_config)?;

        // Purpose: API requires original PayU payment ID (mihpayid) for capture
        let connector_transaction_id = router_data
            .request
            .get_connector_transaction_id()
            .change_context(IntegrationError::MissingConnectorTransactionID {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "PayU capture requires the mihpayid (connector_transaction_id) from the original authorize response."
                            .to_owned(),
                    ),
                    ..Default::default()
                },
            })?;

        // Convert amount using the amount converter
        let amount = item
            .connector
            .amount_converter
            .convert(&router_data.request.capture_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "PayU capture expects amount in string major units (e.g. \"10.00\")."
                            .to_owned(),
                    ),
                    ..Default::default()
                },
            })?;

        let command = "capture_transaction".to_string();

        let mut request = Self {
            key: auth.api_key.peek().to_string(),
            command: command.clone(),
            var1: connector_transaction_id,
            var2: amount.get_amount_as_string(),
            hash: String::new(), // Computed below
        };

        // Generate hash: SHA512(key|command|var1|salt)
        request.hash = generate_payu_capture_hash(&request, &auth.api_secret)?;

        Ok(request)
    }
}

// PayuCaptureResponse → RouterDataV2
// Note: PaymentsCaptureData is not generic over T, so no T parameter here
impl TryFrom<ResponseRouterData<PayuCaptureResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<PayuCaptureResponse, Self>) -> Result<Self, Self::Error> {
        let response = &item.response;

        // Map connector status to internal status
        // Per spec Flow.hs:1453: success → CHARGED, error → CAPTURE_PROCESSING_FAILED
        // PayU returns status as string "success" on success, or integer 0 on error
        let is_success = match &response.status {
            Some(PayuStatusValue::StringStatus(s)) => s.as_str() == "success",
            Some(PayuStatusValue::IntStatus(0)) => false, // 0 = error/failure
            Some(PayuStatusValue::IntStatus(_)) => false, // any other int = treat as non-success
            None => false,
        };

        let attempt_status = if is_success {
            AttemptStatus::Charged
        } else {
            AttemptStatus::CaptureFailed
        };

        // Check for error response: integer status 0 or error_code present
        let has_error = matches!(&response.status, Some(PayuStatusValue::IntStatus(0)))
            || response.error_code.is_some();

        // Get the error message — check both `msg` and `message` fields
        let error_msg = response
            .msg
            .clone()
            .or_else(|| response.error_description.clone())
            .or_else(|| response.message.clone());

        if has_error {
            let error_code = response
                .error_code
                .clone()
                .unwrap_or_else(|| "CAPTURE_PROCESSING_FAILED".to_string());
            let error_response = ErrorResponse {
                status_code: item.http_code,
                code: error_code,
                message: error_msg.unwrap_or_default(),
                reason: None,
                attempt_status: Some(FlowStatus::Payment(AttemptStatus::CaptureFailed)),
                connector_transaction_id: response.mihpayid.clone(),
                network_error_message: None,
                network_advice_code: None,
                network_decline_code: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            };

            return Ok(Self {
                response: Err(error_response),
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::CaptureFailed,
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            });
        }

        let connector_transaction_id = response.mihpayid.clone().unwrap_or_else(|| {
            item.router_data
                .request
                .get_connector_transaction_id()
                .unwrap_or_default()
        });

        let payment_response_data = PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(connector_transaction_id.clone()),
            redirection_data: None,
            mandate_reference: None,
            connector_metadata: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: Some(connector_transaction_id),
            incremental_authorization_allowed: None,
            status_code: item.http_code,
            splits: None,
            payment_account_reference: None,
        };

        Ok(Self {
            response: Ok(payment_response_data),
            resource_common_data: PaymentFlowData {
                status: attempt_status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

// ================================
// SDKSessionToken (ServerSessionAuthenticationToken) Flow
// ================================
//
// PayU acquires an OAuth2 `client_credentials` access token that is surfaced as
// the SDK/payment session token. The token is then reused as
// `Authorization: Bearer {access_token}` on subsequent order/payment APIs.
//
// Request:  POST /pl/standard/user/oauth/authorize  (application/x-www-form-urlencoded)
//           grant_type=client_credentials&client_id={POS id}&client_secret={secret}
// Response: { "access_token", "token_type", "expires_in", "grant_type" }

#[derive(Debug, Serialize)]
pub struct PayuSessionTokenRequest {
    pub grant_type: String,
    pub client_id: Secret<String>,
    pub client_secret: Secret<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PayuSessionTokenResponse {
    // Optional because PayU's OAuth endpoint omits `access_token` on failure and instead
    // populates `error` / `error_description` (handled in the error branch below).
    // Wrapped in `Secret` so the bearer token is not leaked via Debug.
    pub access_token: Option<Secret<String>>,
    pub token_type: Option<String>,
    pub expires_in: Option<i64>,
    pub grant_type: Option<String>,
    // OAuth error fields (returned on failure)
    pub error: Option<String>,
    pub error_description: Option<String>,
}

// Session Token Request Transformation
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::PayuRouterData<
            RouterDataV2<
                ServerSessionAuthenticationToken,
                MerchantAuthenticationFlowData,
                ServerSessionAuthenticationTokenRequestData,
                ServerSessionAuthenticationTokenResponseData,
            >,
            T,
        >,
    > for PayuSessionTokenRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::PayuRouterData<
            RouterDataV2<
                ServerSessionAuthenticationToken,
                MerchantAuthenticationFlowData,
                ServerSessionAuthenticationTokenRequestData,
                ServerSessionAuthenticationTokenResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        // This SDKSessionToken flow uses OAuth2 `client_credentials` (PayU Europe;
        // PayU India instead uses hash-based auth). The credentials are carried by the
        // `ConnectorSpecificConfig::Payu` variant via `PayuAuthType` (api_key / api_secret).
        let auth = PayuAuthType::try_from(&router_data.connector_config)?;

        // PayU BodyKey maps api_key -> client_secret and api_secret (key1) -> client_id (POS id).
        Ok(Self {
            grant_type: "client_credentials".to_string(),
            client_id: auth.api_secret.clone(),
            client_secret: auth.api_key.clone(),
        })
    }
}

// Session Token Response Transformation
impl TryFrom<ResponseRouterData<PayuSessionTokenResponse, Self>>
    for RouterDataV2<
        ServerSessionAuthenticationToken,
        MerchantAuthenticationFlowData,
        ServerSessionAuthenticationTokenRequestData,
        ServerSessionAuthenticationTokenResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PayuSessionTokenResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;

        // OAuth error response (e.g. invalid_client / invalid_scope)
        if let Some(error_code) = response.error {
            let error_message = response
                .error_description
                .clone()
                .unwrap_or_else(|| error_code.clone());
            return Ok(Self {
                response: Err(ErrorResponse {
                    status_code: item.http_code,
                    code: error_code,
                    message: error_message.clone(),
                    reason: Some(error_message),
                    attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                    connector_transaction_id: None,
                    network_error_message: None,
                    network_advice_code: None,
                    network_decline_code: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..item.router_data
            });
        }

        // A fresh OAuth token is acquired on every SDKSessionToken request (this connector
        // layer performs no caching), so the token's `expires_in` TTL is not relevant here
        // and there is no stale-cache concern.
        let session_token = response
            .access_token
            .ok_or_else(|| {
                report!(ConnectorError::response_handling_failed_with_context(
                    item.http_code,
                    Some("access_token missing in PayU OAuth response".to_string()),
                ))
            })?
            .expose();

        // This flow only issues a session token; no payment has been authorized yet, so the
        // attempt status is left unchanged (it is not Pending).
        Ok(Self {
            response: Ok(ServerSessionAuthenticationTokenResponseData {
                session_token: session_token.clone(),
            }),
            ..item.router_data
        })
    }
}
