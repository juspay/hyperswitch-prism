use crate::{
    connector_types::{ConnectorResponseHeaders, RawConnectorRequestResponse},
    types::Connectors,
};
use common_enums::Currency;
use hyperswitch_masking::Secret;
use std::sync::Arc;

/// Flow data shared by all SettlementService flows.
///
/// A "batch" is the connector-side group of captured transactions for one
/// scope (merchant / store / terminal / device) that the processor settles
/// together. Prism does not own or persist batches.
#[derive(Debug, Clone)]
pub struct SettlementFlowData {
    pub merchant_id: common_utils::id_type::MerchantId,
    pub connector_request_reference_id: String,
    pub connectors: Arc<Connectors>,
    pub raw_connector_response: Option<Secret<String>>,
    pub typed_connector_response: Option<String>,
    pub raw_connector_request: Option<Secret<String>>,
    pub typed_connector_request: Option<String>,
    pub connector_response_headers: Option<http::HeaderMap>,
}

impl RawConnectorRequestResponse for SettlementFlowData {
    fn set_raw_connector_response(&mut self, response: Option<Secret<String>>) {
        self.raw_connector_response = response;
    }

    fn get_raw_connector_response(&self) -> Option<Secret<String>> {
        self.raw_connector_response.clone()
    }

    fn get_raw_connector_request(&self) -> Option<Secret<String>> {
        self.raw_connector_request.clone()
    }

    fn set_raw_connector_request(&mut self, request: Option<Secret<String>>) {
        self.raw_connector_request = request;
    }

    fn set_typed_connector_response(&mut self, response: Option<String>) {
        self.typed_connector_response = response;
    }

    fn get_typed_connector_response(&self) -> Option<String> {
        self.typed_connector_response.clone()
    }

    fn set_typed_connector_request(&mut self, request: Option<String>) {
        self.typed_connector_request = request;
    }

    fn get_typed_connector_request(&self) -> Option<String> {
        self.typed_connector_request.clone()
    }
}

impl ConnectorResponseHeaders for SettlementFlowData {
    fn set_connector_response_headers(&mut self, headers: Option<http::HeaderMap>) {
        self.connector_response_headers = headers;
    }

    fn get_connector_response_headers(&self) -> Option<&http::HeaderMap> {
        self.connector_response_headers.as_ref()
    }
}

/// Status of a batch read or close.
///
/// Distinct from [`crate::connector_types::SettlementStatus`], which is the
/// per-payment settled / not-settled flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchSettlementStatus {
    /// Batch is accepting transactions.
    Open,
    /// Batch sealed and sent for settlement. Not yet funded.
    Closed,
    /// Funded. Only for connectors that report funding.
    Settled,
    /// Processor is still working; check again later.
    Pending,
    /// Nothing open to read or settle.
    NoOpenBatch,
    /// Close rejected, or batch errored / declined.
    Failed,
    /// Outcome unclear; read the batch before any retry.
    Unknown,
}

impl From<BatchSettlementStatus> for grpc_api_types::settlement::BatchSettlementStatus {
    fn from(status: BatchSettlementStatus) -> Self {
        match status {
            BatchSettlementStatus::Open => Self::Open,
            BatchSettlementStatus::Closed => Self::Closed,
            BatchSettlementStatus::Settled => Self::Settled,
            BatchSettlementStatus::Pending => Self::Pending,
            BatchSettlementStatus::NoOpenBatch => Self::NoOpenBatch,
            BatchSettlementStatus::Failed => Self::Failed,
            BatchSettlementStatus::Unknown => Self::Unknown,
        }
    }
}

/// One total line, e.g. category = credit, card network = visa, metric = sales.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettlementTotalsEntry {
    pub category: String,
    /// `None` marks a category aggregate. Aggregates overlap per-network
    /// lines and must not be added to them.
    pub card_network: Option<String>,
    pub metric: String,
    /// Decimal string in major units, e.g. "123.45".
    pub amount: Option<String>,
    pub count: Option<i64>,
}

/// Totals for one currency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettlementTotalsBucket {
    /// `None` when the connector does not report a currency.
    pub currency: Option<Currency>,
    /// Only when the connector supplies a net amount.
    pub net_amount: Option<String>,
    pub entries: Vec<SettlementTotalsEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SettlementTotals {
    pub buckets: Vec<SettlementTotalsBucket>,
}

/// Request data for closing the connector's open batch.
#[derive(Debug, Clone)]
pub struct SettleBatchRequest {
    pub merchant_settlement_id: Option<String>,
    pub terminal_id: Option<String>,
    pub connector_batch_id: Option<String>,
}

/// Response data from closing a batch.
#[derive(Debug, Clone)]
pub struct SettleBatchResponse {
    pub status: BatchSettlementStatus,
    /// Connector id of this close operation.
    pub connector_settlement_id: Option<String>,
    /// Id of the closed batch, when the connector returns one.
    pub connector_batch_id: Option<String>,
    /// Business date the batch settles under (YYYY-MM-DD).
    pub settlement_date: Option<String>,
    /// Final totals of the closed batch, when returned.
    pub totals: Option<SettlementTotals>,
}

/// Request data for reading the connector's open batch.
#[derive(Debug, Clone)]
pub struct GetBatchDetailsRequest {
    pub merchant_request_id: Option<String>,
    pub terminal_id: Option<String>,
    pub connector_batch_id: Option<String>,
}

/// Response data from reading a batch.
#[derive(Debug, Clone)]
pub struct GetBatchDetailsResponse {
    pub status: BatchSettlementStatus,
    pub connector_batch_id: Option<String>,
    /// Business date the batch settles under (YYYY-MM-DD).
    pub settlement_date: Option<String>,
    /// Current totals. A preview, not the final closed amount.
    pub totals: Option<SettlementTotals>,
}
