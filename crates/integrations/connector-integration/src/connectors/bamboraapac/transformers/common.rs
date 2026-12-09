use super::*;

#[derive(Debug, Serialize)]
pub(super) struct SecurityXml {
    #[serde(rename = "UserName")]
    pub(super) username: String,
    #[serde(rename = "Password")]
    pub(super) password: String,
}

// Query Transaction XML structure
#[derive(Debug, Serialize)]
#[serde(rename = "QueryTransaction")]
struct QueryTransactionXml {
    #[serde(rename = "Criteria")]
    criteria: QueryCriteriaXml,
    #[serde(rename = "Security")]
    security: SecurityXml,
}

#[derive(Debug, Serialize)]
struct QueryCriteriaXml {
    #[serde(rename = "AccountNumber")]
    account_number: String,
    #[serde(rename = "TrnStartTimestamp")]
    trn_start_timestamp: &'static str,
    #[serde(rename = "TrnEndTimestamp")]
    trn_end_timestamp: &'static str,
    #[serde(rename = "Receipt")]
    receipt: String,
}

// ============================================================================
// END XML SERIALIZATION STRUCTURES
// ============================================================================

// Authentication Type Definition
#[derive(Debug, Clone)]
pub struct BamboraapacAuthType {
    pub username: Secret<String>,
    pub password: Secret<String>,
    pub account_number: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for BamboraapacAuthType {
    type Error = IntegrationError;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Bamboraapac {
                username,
                password,
                account_number,
                ..
            } => Ok(Self {
                username: username.clone(),
                password: password.clone(),
                account_number: account_number.clone(),
            }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            }),
        }
    }
}

// Transaction Types for Bambora APAC
#[derive(Debug, Clone, Copy, Serialize)]
pub enum BamboraapacTrnType {
    Purchase = 1,
    PreAuth = 2,
    Capture = 3,
    Refund = 5,
    DirectDebit = 7,
}

impl From<BamboraapacTrnType> for i32 {
    fn from(trn_type: BamboraapacTrnType) -> Self {
        match trn_type {
            BamboraapacTrnType::Purchase => 1,
            BamboraapacTrnType::PreAuth => 2,
            BamboraapacTrnType::Capture => 3,
            BamboraapacTrnType::Refund => 5,
            BamboraapacTrnType::DirectDebit => 7,
        }
    }
}

// Response Structure - Nested SOAP/XML response
// This matches the structure after removing namespace prefixes
// The Envelope wrapper is automatically skipped by the XML deserializer
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct BamboraapacPaymentResponse {
    pub body: BodyResponse,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct BodyResponse {
    pub submit_single_payment_response: SubmitSinglePaymentResponse,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct SubmitSinglePaymentResponse {
    pub submit_single_payment_result: String, // HTML-encoded XML string
}

// Inner payment response structure (after decoding HTML entities)
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct PaymentResponse {
    pub response_code: u8,
    pub receipt: String,
    pub credit_card_token: Option<String>,
    pub declined_code: Option<String>,
    pub declined_message: Option<String>,
}

// ============================================================================
// SYNC FLOW STRUCTURES (PSync and RSync)
// ============================================================================

// Sync Request Structure
#[derive(Debug, Clone, Serialize)]
pub struct BamboraapacSyncRequest {
    pub account_number: Secret<String>,
    pub receipt: String, // Transaction receipt/ID to query
    pub username: Secret<String>,
    pub password: Secret<String>,
}

// Sync Response Structure
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct BamboraapacSyncResponse {
    pub body: SyncBodyResponse,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct QueryTransactionResponse {
    pub query_transaction_result: String, // HTML-encoded XML string
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct SyncBodyResponse {
    pub query_transaction_response: QueryTransactionResponse,
}

// Inner sync response structures (after decoding HTML entities)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct SyncResponse {
    pub response_code: u8,
    pub receipt: String,
    pub declined_code: Option<String>,
    pub declined_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct QueryResponse {
    #[serde(rename = "Response")]
    pub response: Option<SyncResponse>,
}

impl GetSoapXml for BamboraapacSyncRequest {
    fn to_soap_xml(&self) -> String {
        // Build the inner QueryTransaction XML using quick-xml
        let query_xml = QueryTransactionXml {
            criteria: QueryCriteriaXml {
                account_number: self.account_number.peek().to_string(),
                trn_start_timestamp: "2024-06-23 00:00:00",
                trn_end_timestamp: "2099-12-31 23:59:59",
                receipt: self.receipt.clone(),
            },
            security: SecurityXml {
                username: self.username.peek().to_string(),
                password: self.password.peek().to_string(),
            },
        };

        // Serialize using quick-xml
        let query_xml_string = quick_xml::se::to_string(&query_xml)
            .unwrap_or_else(|_| String::from("<QueryTransaction/>"));

        // Wrap in SOAP envelope
        format!(
            r#"<soapenv:Envelope xmlns:soapenv="http://schemas.xmlsoap.org/soap/envelope/" xmlns:dts="http://www.ippayments.com.au/interface/api/dts">
<soapenv:Header/>
<soapenv:Body>
<dts:QueryTransaction>
<dts:queryXML><![CDATA[{query_xml_string}]]></dts:queryXML>
</dts:QueryTransaction>
</soapenv:Body>
</soapenv:Envelope>"#
        )
    }
}
