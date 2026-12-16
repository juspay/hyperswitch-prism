use crate::{
    connector_types::{ConnectorResponseHeaders, RawConnectorRequestResponse},
    types::Connectors,
};
use common_enums::{CardNetwork, CardType, Currency};
use common_utils::types::MinorUnit;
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
/// Headline totals for a batch. Every amount is paired with `currency`.
/// Fields are optional because connectors report different subsets.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BatchTotalsSummary {
    /// Gross sales, in the minor units of `currency`.
    pub gross_sales_amount: Option<MinorUnit>,
    pub gross_sales_count: Option<i64>,
    /// Gross refunds, in the minor units of `currency`.
    pub gross_refund_amount: Option<MinorUnit>,
    pub gross_refund_count: Option<i64>,
    /// The connector's own net (sales minus refunds). When `Some`, it is
    /// authoritative and must be used verbatim, not recomputed from the gross
    /// fields; when `None`, a consumer may derive it from
    /// `gross_sales_amount - gross_refund_amount`. Set only when the connector
    /// reports a net directly.
    pub net_amount: Option<MinorUnit>,
    /// Currency these totals are expressed in. `None` only when the connector
    /// reports neither a currency nor a known default.
    pub currency: Option<Currency>,
}

/// One line of the connector-specific breakdown, e.g. category = credit,
/// card network = visa, entry_type = sales. Amounts share the summary's
/// `currency`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettlementTotalsEntry {
    /// Card funding type this line aggregates. `None` when the bucket is not a
    /// card type (e.g. gift / EBT / loyalty).
    pub category: Option<CardType>,
    /// `None` marks a category aggregate. Aggregates overlap per-network
    /// lines and must not be added to them.
    pub card_network: Option<CardNetwork>,
    /// e.g. "sales", "refunds".
    pub entry_type: String,
    /// In the minor units of the summary's `currency`.
    pub total_amount: Option<MinorUnit>,
    pub transaction_count: Option<i64>,
}

/// Batch totals: a common headline summary plus an optional connector-specific
/// breakdown.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SettlementTotals {
    pub summary: Option<BatchTotalsSummary>,
    pub breakdown: Vec<SettlementTotalsEntry>,
}

/// Request data for closing the connector's open batch.
#[derive(Debug, Clone)]
pub struct SettleBatchRequest {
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
pub struct GetBatchRequest {
    pub terminal_id: Option<String>,
    pub connector_batch_id: Option<String>,
}

/// Response data from reading a batch.
#[derive(Debug, Clone)]
pub struct GetBatchResponse {
    pub status: BatchSettlementStatus,
    pub connector_batch_id: Option<String>,
    /// Business date the batch settles under (YYYY-MM-DD).
    pub settlement_date: Option<String>,
    /// Current totals. A preview, not the final closed amount.
    pub totals: Option<SettlementTotals>,
}
