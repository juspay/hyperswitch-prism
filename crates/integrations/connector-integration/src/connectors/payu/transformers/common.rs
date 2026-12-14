use super::*;

// PayU Status enum to handle both integer and string status values
#[derive(Debug, Serialize, Clone)]
pub enum PayuStatusValue {
    IntStatus(i32),       // 1 for UPI Intent success
    StringStatus(String), // "success" for UPI Collect success
}

// Authentication structure based on Payu analysis
#[derive(Debug, Clone)]
pub struct PayuAuthType {
    pub api_key: Secret<String>,
    pub api_secret: Secret<String>, // Merchant salt for signature
}

impl TryFrom<&ConnectorSpecificConfig> for PayuAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Payu {
                api_key,
                api_secret,
                ..
            } => Ok(Self {
                api_key: api_key.to_owned(),
                api_secret: api_secret.to_owned(),
            }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Provide a PayuConfig with api_key and api_secret in the connector configuration."
                            .to_owned(),
                    ),
                    doc_url: Some("https://docs.payu.in/docs/server-to-server-integration".to_owned()),
                    additional_context: Some(
                        "PayU requires body-key authentication with a merchant key (api_key) and salt (api_secret)."
                            .to_owned(),
                    ),
                },
            }
            .into()),
        }
    }
}

// PayU Transaction Detail structure from sync response
#[derive(Debug, Deserialize, Serialize)]
pub struct PayuTransactionDetail {
    pub mihpayid: Option<String>,         // PayU transaction ID
    pub txnid: Option<String>,            // Merchant transaction ID
    pub amount: Option<String>,           // Transaction amount
    pub status: String, // Transaction status: "success", "failure", "pending", "cancel"
    pub firstname: Option<String>, // Customer first name
    pub lastname: Option<String>, // Customer last name
    pub email: Option<Secret<String>>, // Customer email
    pub phone: Option<Secret<String>>, // Customer phone
    pub productinfo: Option<String>, // Product description
    pub hash: Option<String>, // Response hash for verification
    pub field1: Option<String>, // UPI transaction ID
    pub field2: Option<String>, // Bank reference number
    pub field3: Option<String>, // Payment source
    pub field9: Option<String>, // Additional field
    pub error_code: Option<String>, // Error code if failed
    pub error_message: Option<String>, // Error message if failed
    pub card_token: Option<String>, // Card token if applicable
    pub card_category: Option<String>, // Card category
    pub offer_key: Option<String>, // Offer key used
    pub discount: Option<String>, // Discount applied
    pub net_amount_debit: Option<String>, // Net amount debited
    pub addedon: Option<String>, // Transaction timestamp
    pub payment_source: Option<String>, // Payment method used
    pub bank_ref_num: Option<String>, // Bank reference number
    pub upi_va: Option<String>, // UPI virtual address
    pub cardnum: Option<String>, // Masked card number
    pub issuing_bank: Option<String>, // Card issuing bank
}
