use common_enums::{AttemptStatus, RefundStatus};
use common_utils::{
    pii::EmailStrategy,
    types::{AmountConvertor, StringMajorUnit, StringMajorUnitForConnector},
};
use domain_types::{
    connector_flow::{Authorize, Capture, CreateOrder, PSync, RSync, Refund},
    connector_types::{
        PaymentCreateOrderData, PaymentCreateOrderResponse, PaymentFlowData, PaymentsAuthorizeData,
        PaymentsCaptureData, PaymentsResponseData, PaymentsSyncData, RefundFlowData,
        RefundSyncData, RefundsData, RefundsResponseData, ResponseId,
    },
    errors::{self, IntegrationError},
    payment_method_data::{
        BankRedirectData, PaymentMethodData, PaymentMethodDataTypes, UpiData, WalletData,
    },
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_response_types::RedirectForm,
};
use error_stack::ResultExt;
use hyperswitch_masking::{PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use crate::{connectors::easebuzz::EasebuzzRouterData, types::ResponseRouterData};

mod common;
mod psync;
mod refund;
mod rsync;
mod utils;

pub use common::*;
pub use psync::*;
pub use refund::*;
pub use rsync::*;
use utils::*;

pub trait ForeignTryFrom<F>: Sized {
    type Error;
    fn foreign_try_from(from: F) -> Result<Self, Self::Error>;
}

// ============================================================================
// InitiateLink Types (Step 1 — get access_key)
// ============================================================================

/// Compute SHA-512 hash for initiateLink request.
/// Formula: SHA512(key|txnid|amount|productinfo|firstname|email|udf1|udf2|...|udf10|salt)
pub fn compute_initiate_link_hash(
    key: &str,
    txnid: &str,
    amount: &str,
    productinfo: &str,
    firstname: &str,
    email: &str,
    salt: &Secret<String>,
) -> String {
    use sha2::{Digest, Sha512};
    // udf1..udf10 are empty strings
    let empty = "";
    let salt_str = salt.peek();
    let input = format!(
        "{key}|{txnid}|{amount}|{productinfo}|{firstname}|{email}|{e}|{e}|{e}|{e}|{e}|{e}|{e}|{e}|{e}|{e}|{salt_str}",
        e = empty
    );
    let mut hasher = Sha512::new();
    hasher.update(input.as_bytes());
    format!("{:x}", hasher.finalize())
}

/// Request to POST /payment/initiateLink
#[derive(Debug, Serialize)]
pub struct EasebuzzInitiateLinkRequest {
    pub key: Secret<String>,
    pub txnid: String,
    pub amount: StringMajorUnit,
    pub productinfo: String,
    pub firstname: String,
    pub phone: String,
    pub email: Secret<String, EmailStrategy>,
    pub surl: String,
    pub furl: String,
    pub hash: String,
    pub request_flow: String,
}

/// Response from POST /payment/initiateLink
#[derive(Debug, Deserialize, Serialize)]
pub struct EasebuzzInitiateLinkResponse {
    pub status: i32,
    pub data: String,
    pub error_desc: Option<String>,
}

// -- CreateOrder request transformation (initiateLink) --

impl
    TryFrom<
        &RouterDataV2<
            CreateOrder,
            PaymentFlowData,
            PaymentCreateOrderData,
            PaymentCreateOrderResponse,
        >,
    > for EasebuzzInitiateLinkRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        router_data: &RouterDataV2<
            CreateOrder,
            PaymentFlowData,
            PaymentCreateOrderData,
            PaymentCreateOrderResponse,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = EasebuzzAuthType::try_from(&router_data.connector_config).change_context(
            IntegrationError::FailedToObtainAuthType {
                context: errors::IntegrationErrorContext {
                    suggested_action: Some(
                        "Provide ConnectorSpecificConfig::Easebuzz with api_key and api_salt"
                            .to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "Easebuzz requires api_key and api_salt in ConnectorSpecificConfig"
                            .to_string(),
                    ),
                },
            },
        )?;

        let amount_str = StringMajorUnitForConnector
            .convert(&router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: errors::IntegrationErrorContext {
                    suggested_action: Some(
                        "Verify amount and currency are valid for major-unit conversion"
                            .to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "Failed to convert amount to major units for Easebuzz initiateLink"
                            .to_string(),
                    ),
                },
            })?;
        let txnid = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        // Extract customer info from metadata or use defaults
        let metadata = router_data.request.metadata.as_ref().and_then(|m| {
            serde_json::from_value::<serde_json::Map<String, serde_json::Value>>(m.peek().clone())
                .ok()
        });

        let get_field = |key: &str, default: &str| -> String {
            metadata
                .as_ref()
                .and_then(|m| m.get(key))
                .and_then(|v| v.as_str())
                .unwrap_or(default)
                .to_string()
        };

        let productinfo = get_field("productinfo", "Payment");
        let firstname = get_field("firstname", "Customer");
        let email = get_field("email", "customer@example.com");
        let phone = get_field("phone", "9999999999");

        let return_url = router_data
            .resource_common_data
            .return_url
            .clone()
            .unwrap_or_else(|| "https://example.com/return".to_string());

        let key_str = auth.api_key.peek().to_string();
        let amount_for_hash = string_major_unit_to_string(&amount_str);

        let hash = compute_initiate_link_hash(
            &key_str,
            &txnid,
            &amount_for_hash,
            &productinfo,
            &firstname,
            &email,
            &auth.api_salt,
        );

        Ok(Self {
            key: auth.api_key.clone(),
            txnid,
            amount: amount_str,
            productinfo,
            firstname,
            phone,
            email: Secret::new(email),
            surl: return_url.clone(),
            furl: return_url,
            hash,
            request_flow: "SEAMLESS".to_string(),
        })
    }
}

// -- CreateOrder response transformation (initiateLink → access_key) --

impl ForeignTryFrom<(EasebuzzInitiateLinkResponse, Self, u16, bool)>
    for RouterDataV2<
        CreateOrder,
        PaymentFlowData,
        PaymentCreateOrderData,
        PaymentCreateOrderResponse,
    >
{
    type Error = error_stack::Report<IntegrationError>;

    fn foreign_try_from(
        (response, data, status_code, _): (EasebuzzInitiateLinkResponse, Self, u16, bool),
    ) -> Result<Self, Self::Error> {
        if response.status != 1 {
            let err_msg = response
                .error_desc
                .unwrap_or_else(|| "InitiateLink failed".to_string());
            return Ok(Self {
                response: Err(ErrorResponse {
                    status_code,
                    code: response.status.to_string(),
                    message: err_msg.clone(),
                    reason: Some(err_msg),
                    attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                    connector_transaction_id: None,
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..data
            });
        }

        // response.data is the access_key — store it as connector_order_id
        let access_key = response.data.clone();
        let order_response = PaymentCreateOrderResponse {
            connector_order_id: access_key.clone(),
            session_data: None,
        };

        Ok(Self {
            response: Ok(order_response),
            resource_common_data: PaymentFlowData {
                connector_order_id: Some(access_key),
                ..data.resource_common_data
            },
            ..data
        })
    }
}

impl TryFrom<ResponseRouterData<EasebuzzInitiateLinkResponse, Self>>
    for RouterDataV2<
        CreateOrder,
        PaymentFlowData,
        PaymentCreateOrderData,
        PaymentCreateOrderResponse,
    >
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: ResponseRouterData<EasebuzzInitiateLinkResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Self::foreign_try_from((item.response, item.router_data, item.http_code, false))
    }
}

// ============================================================================
// Seamless Payment Request Types (Step 2)
// ============================================================================

/// Easebuzz Seamless Transaction Request
/// Sent to `POST /initiate_seamless_payment/`
#[derive(Debug, Serialize)]
pub struct EasebuzzPaymentsRequest {
    /// Access key from initiateLink step
    pub access_key: String,
    /// Payment mode: UPI, NB, MW (wallet), CARD, etc.
    pub payment_mode: String,
    /// UPI VPA for UPI Collect flow
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upi_va: Option<Secret<String>>,
    /// UPI QR flag (set to "1" for QR flow)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upi_qr: Option<String>,
    /// Bank code for NB and Wallet (MW) flows
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bank_code: Option<String>,
    /// Request mode for S2S response
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_mode: Option<String>,
}

// ============================================================================
// Response Types
// ============================================================================

/// Status from EaseBuzz seamless transaction response
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EasebuzzPaymentStatus {
    Success,
    Failure,
    Bounced,
    #[serde(other)]
    Unknown,
}

/// EaseBuzz Seamless Transaction Response
/// Uses serde_json::Value to handle both JSON and HTML (redirect) responses
#[derive(Debug, Deserialize, Serialize)]
pub struct EasebuzzPaymentsResponse(pub serde_json::Value);

// ============================================================================
// Request Transformation
// ============================================================================

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EasebuzzRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for EasebuzzPaymentsRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: EasebuzzRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        // Determine payment mode and payment-method-specific fields
        let (payment_mode, upi_va, upi_qr, bank_code) = match &router_data
            .request
            .payment_method_data
        {
            PaymentMethodData::Upi(upi_data) => match upi_data {
                UpiData::UpiCollect(collect_data) => {
                    let vpa = collect_data
                        .vpa_id
                        .as_ref()
                        .map(|v| Secret::new(v.peek().to_string()));
                    ("UPI".to_string(), vpa, None, None)
                }
                UpiData::UpiIntent(_) => ("UPI".to_string(), None, None, None),
                UpiData::UpiQr(_) => ("UPI".to_string(), None, Some("1".to_string()), None),
            },
            PaymentMethodData::Wallet(WalletData::EaseBuzzRedirect(_)) => {
                ("MW".to_string(), None, None, None)
            }
            PaymentMethodData::BankRedirect(BankRedirectData::Netbanking { issuer }) => {
                ("NB".to_string(), None, None, Some(issuer.to_string()))
            }
            _ => {
                return Err(error_stack::report!(IntegrationError::NotImplemented(
                        "This payment method is not supported for Easebuzz".to_string(),
                        errors::IntegrationErrorContext {
                            suggested_action: Some(
                                "Use a supported payment method: Card, UPI, Wallet, or NetBanking".to_string(),
                            ),
                            doc_url: None,
                            additional_context: Some(
                                "Easebuzz supports Card, UPI Collect/Intent/QR, Wallet, and NetBanking only".to_string(),
                            ),
                        },
                    )));
            }
        };

        // access_key comes from the CreateOrder (initiateLink) step
        let access_key = router_data
            .resource_common_data
            .connector_order_id
            .clone()
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "connector_order_id",
                context: errors::IntegrationErrorContext {
                    suggested_action: Some(
                        "Call PaymentService.CreateOrder first to obtain an access_key, then pass it as connector_order_id in the Authorize request".to_string()
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "Easebuzz seamless API requires a two-step flow: POST /payment/initiateLink returns an access_key which must be passed to POST /initiate_seamless_payment/".to_string()
                    ),
                },
            })?;

        Ok(Self {
            access_key,
            payment_mode,
            upi_va,
            upi_qr,
            bank_code,
            request_mode: Some("S2S".to_string()),
        })
    }
}

// ============================================================================
// Response Transformation
// ============================================================================

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<EasebuzzPaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<EasebuzzPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let raw_value = &item.response.0;
        let router_data = item.router_data;

        // If the response is not a JSON object, treat as HTML redirect (UPI pending)
        let obj = match raw_value.as_object() {
            Some(obj) => obj,
            None => {
                let txn_id = router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone();
                return Ok(Self {
                    response: Ok(PaymentsResponseData::TransactionResponse {
                        resource_id: ResponseId::ConnectorTransactionId(txn_id),
                        redirection_data: None,
                        mandate_reference: None,
                        connector_metadata: None,
                        network_txn_id: None,
                        network_txn_link_id: None,
                        connector_response_reference_id: None,
                        incremental_authorization_allowed: None,
                        status_code: item.http_code,
                        splits: None,
                        payment_account_reference: None,
                    }),
                    resource_common_data: PaymentFlowData {
                        status: AttemptStatus::Pending,
                        ..router_data.resource_common_data
                    },
                    ..router_data
                });
            }
        };

        let get_str = |key: &str| -> Option<String> {
            obj.get(key).and_then(|v| v.as_str()).map(|s| s.to_string())
        };

        // Map status
        let status = match get_str("status").as_deref() {
            Some("success") | Some("SUCCESS") => AttemptStatus::Charged,
            Some("failure") | Some("FAILURE") | Some("failed") | Some("FAILED") => {
                AttemptStatus::Failure
            }
            _ => AttemptStatus::Pending,
        };

        // Check for error
        let error_field = get_str("error");
        if let Some(ref err) = error_field {
            if !err.is_empty() && err != "0" {
                let error_message = get_str("error_Message");
                return Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status: AttemptStatus::Failure,
                        ..router_data.resource_common_data
                    },
                    response: Err(ErrorResponse {
                        status_code: item.http_code,
                        code: err.clone(),
                        message: error_message
                            .clone()
                            .unwrap_or_else(|| "Payment failed".to_string()),
                        reason: error_message,
                        attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                        connector_transaction_id: get_str("easepayid"),
                        network_decline_code: None,
                        network_advice_code: None,
                        network_error_message: None,
                        typed_connector_response: None,
                        raw_connector_response: None,
                        raw_connector_request: None,
                        typed_connector_request: None,
                    }),
                    ..router_data
                });
            }
        }

        let transaction_id = get_str("easepayid")
            .or_else(|| get_str("txnid"))
            .unwrap_or_else(|| {
                router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone()
            });

        // Build redirect data if redirect URL is available
        let redirect_url = get_str("return_url")
            .or_else(|| get_str("intent_link"))
            .or_else(|| get_str("qr_url"));

        let redirection_data = redirect_url.map(|url| {
            Box::new(RedirectForm::Form {
                endpoint: url,
                method: common_utils::request::Method::Get,
                form_fields: std::collections::HashMap::new(),
            })
        });

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(transaction_id),
                redirection_data,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: get_str("txnid"),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}

// ============================================================================
// Capture Types
// ============================================================================

/// Easebuzz Direct Authorization Capture Request
/// POST to `/payment/v1/capture/direct`
#[derive(Debug, Serialize)]
pub struct EasebuzzCaptureRequest {
    /// Merchant API key
    pub key: Secret<String>,
    /// Easebuzz transaction ID (easepayid) from authorize step
    pub txnid: String,
    /// Transaction amount in major units (rupees), e.g. "100.0"
    pub amount: String,
    /// HMAC-SHA512 hash for authentication
    pub hash: String,
}

/// Compute SHA-512 hash for Easebuzz Capture
/// Formula: sha512(key|txnid|amount|salt)
fn compute_easebuzz_capture_hash(
    key: &str,
    txnid: &str,
    amount: &str,
    salt: &Secret<String>,
) -> String {
    use sha2::{Digest, Sha512};
    let salt_str = salt.peek();
    let input = format!("{key}|{txnid}|{amount}|{salt_str}");
    let mut hasher = Sha512::new();
    hasher.update(input.as_bytes());
    format!("{:x}", hasher.finalize())
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EasebuzzRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for EasebuzzCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: EasebuzzRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = EasebuzzAuthType::try_from(&router_data.connector_config).change_context(
            IntegrationError::FailedToObtainAuthType {
                context: errors::IntegrationErrorContext {
                    suggested_action: Some(
                        "Provide ConnectorSpecificConfig::Easebuzz with api_key and api_salt"
                            .to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "Easebuzz requires api_key and api_salt in ConnectorSpecificConfig"
                            .to_string(),
                    ),
                },
            },
        )?;

        // Purpose: API requires original transaction reference for capture
        let txnid = router_data
            .request
            .get_connector_transaction_id()
            .change_context(IntegrationError::MissingConnectorTransactionID {
                context: errors::IntegrationErrorContext {
                    suggested_action: Some(
                        "Propagate the easepayid returned by the original Authorize response".to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some("Easebuzz capture/refund requires the easepayid from the original authorize response".to_string()),
                },
            })?;

        let amount = item
            .connector
            .amount_converter
            .convert(&router_data.request.capture_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: errors::IntegrationErrorContext {
                    suggested_action: Some(
                        "Verify the capture amount and currency are valid for major-unit conversion".to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(
                        "Failed to convert capture amount for Easebuzz".to_string(),
                    ),
                },
            })?;
        let amount_for_hash = string_major_unit_to_string(&amount);

        let key_str = auth.api_key.peek().to_string();

        let hash =
            compute_easebuzz_capture_hash(&key_str, &txnid, &amount_for_hash, &auth.api_salt);

        Ok(Self {
            key: auth.api_key.clone(),
            txnid,
            amount: amount_for_hash,
            hash,
        })
    }
}

/// Inner data payload within the successful AuthZ response
#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct EasebuzzAuthZData {
    pub status: String,
    pub txnid: Option<String>,
    pub easepayid: Option<String>,
    pub error: Option<String>,
    #[serde(rename = "error_Message")]
    pub error_message: Option<String>,
}

/// Successful AuthZ capture response: ValidAuthZResponse(EasebuzzOnlyAuthZResponse)
#[derive(Debug, Deserialize, Serialize)]
pub struct EasebuzzOnlyAuthZResponse {
    #[serde(rename = "data")]
    pub data: EasebuzzAuthZData,
}

/// Error AuthZ capture response: EasebuzzRedirectAuthzErrorResponse
#[derive(Debug, Deserialize, Serialize)]
pub struct EasebuzzAuthZErrorResponse {
    #[serde(rename = "error_Message")]
    pub error_message: Option<String>,
    pub error: Option<String>,
    pub status: Option<String>,
}

/// Top-level response from POST /payment/v1/capture/direct
#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum EasebuzzCaptureResponse {
    /// Successful: contains nested _data with status
    Success(EasebuzzOnlyAuthZResponse),
    /// Error: authorization failed
    Error(EasebuzzAuthZErrorResponse),
}

impl TryFrom<ResponseRouterData<EasebuzzCaptureResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<EasebuzzCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;

        match &item.response {
            EasebuzzCaptureResponse::Success(success_resp) => {
                let txn_data = &success_resp.data;

                // Check for error field in _data
                if let Some(ref err) = txn_data.error {
                    if !err.is_empty() && err != "0" {
                        return Ok(Self {
                            resource_common_data: PaymentFlowData {
                                status: AttemptStatus::Failure,
                                ..router_data.resource_common_data
                            },
                            response: Err(ErrorResponse {
                                status_code: item.http_code,
                                code: err.clone(),
                                message: txn_data
                                    .error_message
                                    .clone()
                                    .unwrap_or_else(|| "Capture failed".to_string()),
                                reason: txn_data.error_message.clone(),
                                attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                                connector_transaction_id: txn_data.easepayid.clone(),
                                network_decline_code: None,
                                network_advice_code: None,
                                network_error_message: None,
                                typed_connector_response: None,
                                raw_connector_response: None,
                                raw_connector_request: None,
                                typed_connector_request: None,
                            }),
                            ..router_data
                        });
                    }
                }

                // Map status from _data.status using getTxnStatus logic
                let status = match txn_data.status.to_lowercase().as_str() {
                    "success" => AttemptStatus::Charged,
                    "initiated" | "pending" | "in_process" => AttemptStatus::Pending,
                    _ => AttemptStatus::Failure,
                };

                let transaction_id = txn_data
                    .easepayid
                    .clone()
                    .or_else(|| txn_data.txnid.clone())
                    .unwrap_or_else(|| {
                        router_data
                            .resource_common_data
                            .connector_request_reference_id
                            .clone()
                    });

                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status,
                        ..router_data.resource_common_data
                    },
                    response: Ok(PaymentsResponseData::TransactionResponse {
                        resource_id: ResponseId::ConnectorTransactionId(transaction_id),
                        redirection_data: None,
                        mandate_reference: None,
                        connector_metadata: None,
                        network_txn_id: None,
                        network_txn_link_id: None,
                        connector_response_reference_id: txn_data.txnid.clone(),
                        incremental_authorization_allowed: None,
                        status_code: item.http_code,
                        splits: None,
                        payment_account_reference: None,
                    }),
                    ..router_data
                })
            }
            EasebuzzCaptureResponse::Error(err_resp) => {
                let err_msg = err_resp
                    .error_message
                    .clone()
                    .or_else(|| err_resp.error.clone())
                    .unwrap_or_else(|| "Authorization capture failed".to_string());

                let err_code = err_resp
                    .status
                    .clone()
                    .unwrap_or_else(|| "AUTHORIZATION_FAILED".to_string());

                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status: AttemptStatus::Failure,
                        ..router_data.resource_common_data
                    },
                    response: Err(ErrorResponse {
                        status_code: item.http_code,
                        code: err_code,
                        message: err_msg.clone(),
                        reason: Some(err_msg),
                        attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                        connector_transaction_id: None,
                        network_decline_code: None,
                        network_advice_code: None,
                        network_error_message: None,
                        typed_connector_response: None,
                        raw_connector_response: None,
                        raw_connector_request: None,
                        typed_connector_request: None,
                    }),
                    ..router_data
                })
            }
        }
    }
}
