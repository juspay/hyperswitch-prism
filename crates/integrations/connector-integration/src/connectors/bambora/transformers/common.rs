use super::*;

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PaymentMethodType {
    Card,
}

// Response Types

/// Bambora transaction type enum
/// Represents the type of transaction as returned by Bambora API
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub enum BamboraPaymentType {
    /// Payment (auto-captured or completed)
    #[serde(rename = "P")]
    Payment,
    /// Pre-authorization (authorized, not captured)
    #[serde(rename = "PA")]
    PreAuth,
    /// Pre-auth completion (captured)
    #[serde(rename = "PAC")]
    PreAuthCompletion,
    /// Return/Refund
    #[serde(rename = "R")]
    Return,
    /// Void payment
    #[serde(rename = "VP")]
    VoidPayment,
    /// Void refund
    #[serde(rename = "VR")]
    VoidRefund,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct BamboraPaymentsResponse {
    #[serde(deserialize_with = "str_or_i32")]
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authorizing_merchant_id: Option<i32>,
    #[serde(deserialize_with = "str_or_i32")]
    pub approved: String, // "1" for approved, "0" for declined
    pub message: String,
    #[serde(deserialize_with = "str_or_i32")]
    pub message_id: String,
    pub auth_code: String,
    pub created: String,
    pub order_number: String,
    #[serde(rename = "type")]
    pub payment_type: BamboraPaymentType,
    pub amount: FloatMajorUnit,
    pub payment_method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub risk_score: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<BamboraCardResponse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub links: Option<Vec<serde_json::Value>>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct BamboraCardResponse {
    pub card_type: String,
    pub last_four: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_bin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address_match: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub postal_result: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avs_result: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cvd_result: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avs: Option<BamboraAvsDetails>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct BamboraAvsDetails {
    pub id: String,
    pub message: String,
    pub processed: bool,
}
