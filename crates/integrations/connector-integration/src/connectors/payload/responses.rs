use common_utils::FloatMajorUnit;
use hyperswitch_masking::Secret;
use serde::{Deserialize, Serialize};

// PaymentsResponse
#[derive(Default, Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum PayloadPaymentStatus {
    Authorized,
    Declined,
    Processed,
    #[default]
    Processing,
    Rejected,
    Voided,
    /// Any status Payload documents outside the set above (e.g. v2 `adjusted`,
    /// https://docs.payload.com/v2/api-reference/transaction). Never terminal:
    /// the payment keeps its previous attempt status.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PayloadPaymentsResponse {
    PayloadCardsResponse(PayloadCardsResponseData),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum AvsResponse {
    Unknown,
    NoMatch,
    Zip,
    Street,
    StreetAndZip,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PayloadCardsResponseData {
    pub amount: FloatMajorUnit,
    pub avs: Option<AvsResponse>,
    pub customer_id: Option<Secret<String>>,
    #[serde(rename = "id")]
    pub transaction_id: String,
    #[serde(rename = "payment_method_id")]
    pub connector_payment_method_id: Option<Secret<String>>,
    pub processing_id: Option<Secret<String>>,
    pub processing_method_id: Option<String>,
    pub ref_number: Option<String>,
    pub status: PayloadPaymentStatus,
    pub status_code: Option<String>,
    pub status_message: Option<String>,
    #[serde(rename = "type")]
    pub response_type: Option<String>,
}

// Type definition for Refund Response
// Added based on assumptions since this is not provided in the documentation
#[derive(Debug, Copy, Serialize, Default, Deserialize, Clone)]
#[serde(rename_all = "snake_case")]
pub enum RefundStatus {
    Declined,
    Processed,
    #[default]
    Processing,
    Rejected,
    /// Any refund status outside the documented set
    /// (https://docs.payload.com/v2/api-reference/transaction). Never terminal: maps to
    /// `RefundStatus::Pending`.
    #[serde(other)]
    Unknown,
}

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub struct RefundsLedger {
    pub amount: FloatMajorUnit,
    #[serde(rename = "assoc_transaction_id")]
    pub associated_transaction_id: String, // Connector transaction id
    #[serde(rename = "id")]
    pub ledger_id: Secret<String>,
}

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub struct PayloadRefundResponse {
    pub amount: FloatMajorUnit,
    #[serde(rename = "id")]
    pub transaction_id: String,
    pub ledger: Vec<RefundsLedger>,
    #[serde(rename = "payment_method_id")]
    pub connector_payment_method_id: Option<Secret<String>>,
    pub processing_id: Option<Secret<String>>,
    pub ref_number: Option<String>,
    pub status: RefundStatus,
    pub status_code: Option<String>,
    pub status_message: Option<String>,
}

#[derive(Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct PayloadErrorResponse {
    pub error_type: String,
    pub error_description: String,
    pub object: String,
    /// Payload returns arbitrary details in JSON format
    pub details: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum PayloadWebhooksTrigger {
    Payment,
    Processed,
    Authorized,
    Credit,
    Refund,
    Reversal,
    Void,
    AutomaticPayment,
    Decline,
    Deposit,
    Reject,
    #[serde(rename = "payment_activation:status")]
    PaymentActivationStatus,
    #[serde(rename = "payment_link:status")]
    PaymentLinkStatus,
    ProcessingStatus,
    BankAccountReject,
    Chargeback,
    ChargebackReversal,
    #[serde(rename = "transaction:operation")]
    TransactionOperation,
    #[serde(rename = "transaction:operation:clear")]
    TransactionOperationClear,
    /// Any trigger outside the set above (e.g. `adjusted`, `payout`, `withdraw`,
    /// `intent:status`; https://docs.payload.com/apis/webhooks/triggers/). An undocumented
    /// trigger must not fail body decoding; it maps to an unspecified event.
    #[serde(other)]
    Unknown,
}

impl PayloadWebhooksTrigger {
    /// Wire spelling of the trigger, reported as the raw connector status.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Payment => "payment",
            Self::Processed => "processed",
            Self::Authorized => "authorized",
            Self::Credit => "credit",
            Self::Refund => "refund",
            Self::Reversal => "reversal",
            Self::Void => "void",
            Self::AutomaticPayment => "automatic_payment",
            Self::Decline => "decline",
            Self::Deposit => "deposit",
            Self::Reject => "reject",
            Self::PaymentActivationStatus => "payment_activation:status",
            Self::PaymentLinkStatus => "payment_link:status",
            Self::ProcessingStatus => "processing_status",
            Self::BankAccountReject => "bank_account_reject",
            Self::Chargeback => "chargeback",
            Self::ChargebackReversal => "chargeback_reversal",
            Self::TransactionOperation => "transaction:operation",
            Self::TransactionOperationClear => "transaction:operation:clear",
            Self::Unknown => "unknown",
        }
    }
}

// Webhook body: {object, event_id, trigger, triggered_on{id, object, value}}
// (https://docs.payload.com/v2/orchestrate/webhooks). `webhook_id`, `triggered_at` and `url`
// are not in the documented body (the Hyperswitch reference reads them), so they are optional.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PayloadWebhookEvent {
    pub object: String,
    pub event_id: Option<String>,
    pub trigger: PayloadWebhooksTrigger,
    pub webhook_id: Option<String>,
    pub triggered_at: Option<String>,
    pub triggered_on: PayloadEventDetails,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PayloadEventDetails {
    #[serde(rename = "id")]
    pub transaction_id: Option<String>,
    pub object: String,
    pub value: Option<serde_json::Value>, // Changed to handle any value type including null
}

// CreateConnectorCustomer response — POST /customers
// Mirrors the hyperswitch reference at
// hyperswitch/crates/hyperswitch_connectors/src/connectors/payload/responses.rs
// (struct CustomerResponse). Only the `id` field is required to populate
// `ConnectorCustomerResponse.connector_customer_id` in UCS.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PayloadCustomerResponse {
    pub id: String,
}

// Type aliases to avoid duplicate templating types in macro
pub type PayloadAuthorizeResponse = PayloadPaymentsResponse;
pub type PayloadPSyncResponse = PayloadPaymentsResponse;
pub type PayloadCaptureResponse = PayloadPaymentsResponse;
pub type PayloadVoidResponse = PayloadPaymentsResponse;
pub type PayloadSetupMandateResponse = PayloadPaymentsResponse;
pub type PayloadRepeatPaymentResponse = PayloadPaymentsResponse;
pub type PayloadRSyncResponse = PayloadRefundResponse;
