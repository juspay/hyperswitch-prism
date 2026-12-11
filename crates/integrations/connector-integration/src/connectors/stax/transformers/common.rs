use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StaxTransactionType {
    Charge,
    PreAuth,
    Refund,
    Void,
}

impl StaxTransactionType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Charge => "charge",
            Self::PreAuth => "pre_auth",
            Self::Refund => "refund",
            Self::Void => "void",
        }
    }
}

/// Additional metadata for Stax transactions
///
/// # Tax Field
/// Stax requires the meta object with at least a tax field.
/// For simple transactions without tax, set tax to 0.
#[derive(Debug, Serialize)]
pub struct StaxMeta {
    /// Tax amount in minor units (cents)
    pub tax: MinorUnit,
}

// ===== AUTHORIZE RESPONSE =====
/// Payment response structure from Stax API
///
/// # Field Strategy
/// Following Hyperswitch's minimal approach - only deserialize the fields we actually need.
/// Serde will automatically ignore any extra fields in the JSON response.
/// This makes deserialization robust against Stax adding new fields.
///
/// # Amount Fields
/// Note: Stax API returns amounts in dollars (f64 major units).
/// The `total` field is in dollars and needs conversion back to MinorUnit
/// when mapping to RouterDataV2.
#[derive(Debug, Deserialize, Serialize)]
pub struct StaxPaymentResponse {
    pub success: bool,
    pub id: String,
    pub is_captured: i8,
    pub is_voided: bool,
    pub child_captures: Vec<ChildCapture>,
    #[serde(rename = "type")]
    pub transaction_type: StaxTransactionType,
    pub pre_auth: bool,
    pub settled_at: Option<String>,
    pub child_transactions: Vec<ChildTransaction>,
    pub message: Option<String>,
    /// Saved payment method token echoed back by Stax. Used to thread the
    /// mandate reference through SetupMandate so that subsequent RepeatPayment
    /// calls can reuse the same tokenized instrument.
    pub payment_method_id: Option<String>,
}

/// Child capture transaction (for pre-auth captures)
#[derive(Debug, Deserialize, Serialize)]
pub struct ChildCapture {
    pub id: String,
}

/// Metadata stored for capture operations
#[derive(Debug, Serialize, Deserialize)]
pub struct StaxMetaData {
    pub capture_id: String,
}

/// Child transaction (for refunds/voids)
#[derive(Debug, Deserialize, Serialize)]
pub struct ChildTransaction {
    pub id: String,
    #[serde(rename = "type")]
    pub transaction_type: StaxTransactionType,
    pub success: bool,
    pub total: Option<FloatMajorUnit>,
    pub reference_id: Option<String>,
    pub created_at: Option<String>,
}
