use super::*;

// ============================================================================
// Payment Request Types
// ============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct PowertranzPaymentsRequest<T: PaymentMethodDataTypes> {
    pub transaction_identifier: String,
    pub total_amount: FloatMajorUnit,
    pub currency_code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub three_d_secure: Option<bool>,
    pub source: PowertranzSource<T>,
    pub order_identifier: String,
    pub extended_data: Option<serde_json::Value>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct PowertranzSource<T: PaymentMethodDataTypes> {
    pub cardholder_name: Secret<String>,
    pub card_pan: RawCardNumber<T>,
    pub card_cvv: Secret<String>,
    pub card_expiration: Secret<String>,
}

// Type definition for Capture, Void, Refund Request
#[derive(Default, Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct PowertranzBaseRequest {
    pub transaction_identifier: String,
    pub total_amount: Option<FloatMajorUnit>,
    pub refund: Option<bool>,
}

// ============================================================================
// Payment Response Types
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct PowertranzPaymentsResponse {
    pub transaction_type: u8,
    /// Approved field is present in authorize/capture/void responses but not in sync responses
    #[serde(default)]
    pub approved: Option<bool>,
    pub transaction_identifier: String,
    #[serde(rename = "IsoResponseCode")]
    pub iso_response_code: String,
    pub response_message: String,
    /// Authorization code (present in sync responses)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authorization_code: Option<String>,
    /// RRN - Retrieval Reference Number (present in sync responses)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rrn: Option<String>,
    pub errors: Option<Vec<PowertranzError>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct PowertranzRefundResponse {
    pub transaction_type: u8,
    /// Approved field is present in refund responses but not in sync responses
    #[serde(default)]
    pub approved: Option<bool>,
    pub transaction_identifier: String,
    #[serde(rename = "IsoResponseCode")]
    pub iso_response_code: String,
    pub response_message: String,
    pub errors: Option<Vec<PowertranzError>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct PowertranzError {
    pub code: String,
    pub message: String,
}

// ============================================================================
// Error Response Types
// ============================================================================

/// PowerTranz ISO response codes that indicate success
/// Reference: Hyperswitch powertranz implementation
pub(super) const ISO_SUCCESS_CODES: [&str; 7] = [
    "00",  // Approved or completed successfully
    "3D0", // 3D Secure authentication successful
    "3D1", // 3D Secure authentication attempted
    "HP0", // HostedPay success
    "TK0", // Token success
    "SP4", // Split payment success
    "FC0", // Fraud check success
];
