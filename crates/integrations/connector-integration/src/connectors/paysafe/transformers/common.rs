use super::*;

/// Google Pay `paymentMethodData.type` — always CARD for gateway tokens.
pub(super) const GOOGLE_PAY_PM_TYPE: &str = "CARD";
/// Google Pay `tokenizationData.type` for gateway (non-direct) tokenization.
pub(super) const GOOGLE_PAY_TOKEN_TYPE: &str = "PAYMENT_GATEWAY";
/// Placeholder epoch-millis expiry for the reconstructed Google Pay decrypted
/// token: hyperswitch drops the original message_expiration before forwarding
/// (see issue #11684 referenced below), so we send a far-future value that
/// Paysafe accepts instead of failing the payment.
pub(super) const GOOGLE_PAY_MESSAGE_EXPIRATION_MS: &str = "9999999999999";

// Auth Type

#[derive(Debug, Clone)]
pub struct PaysafeAuthType {
    pub username: Secret<String>,
    pub password: Secret<String>,
    pub account_id: Option<PaysafePaymentMethodDetails>,
}

impl TryFrom<&ConnectorSpecificConfig> for PaysafeAuthType {
    type Error = IntegrationError;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Paysafe {
                username,
                password,
                account_id,
                ..
            } => Ok(Self {
                username: username.clone(),
                password: password.clone(),
                account_id: account_id.clone(),
            }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Paysafe requires ConnectorSpecificConfig::Paysafe with username/password (Basic auth) and the per-method account_id map."
                            .to_string(),
                    ),
                    ..Default::default()
                },
            }),
        }
    }
}

/// Self-contained mandate reference encoded into `connector_mandate_id`.
///
/// The gRPC recurring path cannot carry `mandate_metadata` (the proto
/// `ConnectorMandateReferenceId` has no metadata field and the Charge ->
/// RepeatPaymentData conversion hardcodes it to `None`), so the CIT Authorize
/// response encodes BOTH the reusable payment-handle token and the initial
/// transaction id (Paysafe payment `id`) into `connector_mandate_id`. The MIT
/// RepeatPayment request decodes both back out. Older bare-token values are
/// still handled via the `mandate_metadata` fallback.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PaysafeMandateReference {
    /// Serialized as `t` (was `payment_handle_token`): hyperswitch's legacy
    /// `mandate` table stores this whole JSON in a VARCHAR(128)
    /// `connector_mandate_id` column, so every byte counts. `alias` keeps
    /// mandates minted with the long key decodable.
    #[serde(rename = "t", alias = "payment_handle_token")]
    pub payment_handle_token: String,
    /// Serialized as `i` (was `initial_transaction_id`); same byte-budget +
    /// backward-compat rationale as `payment_handle_token`.
    #[serde(rename = "i", alias = "initial_transaction_id")]
    pub initial_transaction_id: String,
    /// Which payment method (and, for Apple Pay, which encrypt/decrypt account
    /// slot) minted the vaulted handle. Drives the MIT `accountId` resolution —
    /// the MIT must replay the exact account the CIT settled under, or Paysafe
    /// rejects it with 3061. Absent on mandates issued before this field
    /// existed, and omitted for cards — both treated as Card no_three_ds.
    ///
    /// Serialized as `pm` for the same VARCHAR(128) budget reason; `alias`
    /// keeps mandates minted with the long key decodable.
    #[serde(
        default,
        rename = "pm",
        alias = "payment_method",
        skip_serializing_if = "Option::is_none"
    )]
    pub payment_method: Option<PaysafeMandatePaymentMethod>,
}

/// Discriminator for the account slot a wallet mandate was minted under. Apple
/// Pay is split by encrypt/decrypt flow because those are distinct Paysafe
/// processing accounts and the MIT must replay the CIT's exact one (3061
/// otherwise). `ApplePay` (flow unknown) is stamped when the CIT settled a
/// token-only handle, where the encrypt/decrypt distinction is lost and both
/// legs fall back to the same decrypt-first chain. Values are kept short to fit
/// the VARCHAR(128) `connector_mandate_id` budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PaysafeMandatePaymentMethod {
    #[serde(rename = "card")]
    Card,
    #[serde(rename = "ap")]
    ApplePay,
    #[serde(rename = "ap_e")]
    ApplePayEncrypt,
    #[serde(rename = "ap_d")]
    ApplePayDecrypt,
    #[serde(rename = "gp")]
    GooglePay,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PaysafeMeta {
    pub payment_handle_token: Secret<String>,
}
