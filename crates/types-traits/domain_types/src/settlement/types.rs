use crate::{
    connector_flow::{GetBatchDetails, SettleBatch},
    errors::{ConnectorError, IntegrationError},
    router_data::ErrorResponse,
    router_data_v2::RouterDataV2,
    settlement::settlement_types::{
        BatchSettlementStatus, GetBatchDetailsRequest, GetBatchDetailsResponse, SettleBatchRequest,
        SettleBatchResponse, SettlementFlowData, SettlementTotals,
    },
    types::Connectors,
    utils::{
        extract_connector_request_reference_id, extract_merchant_id_from_metadata, ForeignTryFrom,
    },
};
use common_utils::metadata::MaskedMetadata;

fn settlement_flow_data(
    reference: &Option<String>,
    connectors: Connectors,
    metadata: &MaskedMetadata,
) -> Result<SettlementFlowData, error_stack::Report<IntegrationError>> {
    Ok(SettlementFlowData {
        merchant_id: extract_merchant_id_from_metadata(metadata)?,
        connector_request_reference_id: extract_connector_request_reference_id(reference),
        connectors: connectors.into(),
        raw_connector_response: None,
        raw_connector_request: None,
        typed_connector_request: None,
        typed_connector_response: None,
        connector_response_headers: None,
    })
}

impl
    ForeignTryFrom<(
        grpc_api_types::settlement::SettlementServiceSettleBatchRequest,
        Connectors,
        &MaskedMetadata,
    )> for SettlementFlowData
{
    type Error = IntegrationError;
    fn foreign_try_from(
        (value, connectors, metadata): (
            grpc_api_types::settlement::SettlementServiceSettleBatchRequest,
            Connectors,
            &MaskedMetadata,
        ),
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        settlement_flow_data(&value.merchant_settlement_id, connectors, metadata)
    }
}

impl
    ForeignTryFrom<(
        grpc_api_types::settlement::SettlementServiceGetBatchDetailsRequest,
        Connectors,
        &MaskedMetadata,
    )> for SettlementFlowData
{
    type Error = IntegrationError;
    fn foreign_try_from(
        (value, connectors, metadata): (
            grpc_api_types::settlement::SettlementServiceGetBatchDetailsRequest,
            Connectors,
            &MaskedMetadata,
        ),
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        settlement_flow_data(&value.merchant_request_id, connectors, metadata)
    }
}

impl ForeignTryFrom<grpc_api_types::settlement::SettlementServiceSettleBatchRequest>
    for SettleBatchRequest
{
    type Error = IntegrationError;
    fn foreign_try_from(
        value: grpc_api_types::settlement::SettlementServiceSettleBatchRequest,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        Ok(Self {
            merchant_settlement_id: value.merchant_settlement_id,
            terminal_id: non_empty(value.terminal_id),
            connector_batch_id: non_empty(value.connector_batch_id),
        })
    }
}

impl ForeignTryFrom<grpc_api_types::settlement::SettlementServiceGetBatchDetailsRequest>
    for GetBatchDetailsRequest
{
    type Error = IntegrationError;
    fn foreign_try_from(
        value: grpc_api_types::settlement::SettlementServiceGetBatchDetailsRequest,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        Ok(Self {
            merchant_request_id: value.merchant_request_id,
            terminal_id: non_empty(value.terminal_id),
            connector_batch_id: non_empty(value.connector_batch_id),
        })
    }
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.trim().is_empty())
}

fn settlement_error(error: ErrorResponse) -> grpc_api_types::settlement::ErrorInfo {
    grpc_api_types::settlement::ErrorInfo {
        unified_details: None,
        connector_details: Some(grpc_api_types::settlement::ConnectorErrorDetails {
            code: Some(error.code),
            message: Some(error.message),
            reason: error.reason,
            connector_transaction_id: error.connector_transaction_id,
            status: None,
        }),
        issuer_details: None,
    }
}

/// A connector 5xx means the request may have reached the processor, so the
/// outcome of a close is unknown rather than failed.
fn settle_error_status(error: &ErrorResponse) -> BatchSettlementStatus {
    if error.status_code >= 500 {
        BatchSettlementStatus::Unknown
    } else {
        BatchSettlementStatus::Failed
    }
}

fn totals_to_proto(
    totals: SettlementTotals,
) -> Result<grpc_api_types::settlement::SettlementTotals, error_stack::Report<ConnectorError>> {
    let buckets = totals
        .buckets
        .into_iter()
        .map(|bucket| {
            let currency = bucket
                .currency
                .map(|currency| {
                    grpc_api_types::payments::Currency::foreign_try_from(currency).map(i32::from)
                })
                .transpose()?;
            Ok(grpc_api_types::settlement::SettlementTotalsBucket {
                currency,
                net_amount: bucket.net_amount,
                entries: bucket
                    .entries
                    .into_iter()
                    .map(|entry| grpc_api_types::settlement::SettlementTotalsEntry {
                        category: entry.category,
                        card_network: entry.card_network,
                        metric: entry.metric,
                        amount: entry.amount,
                        count: entry.count,
                    })
                    .collect(),
            })
        })
        .collect::<Result<Vec<_>, error_stack::Report<ConnectorError>>>()?;
    Ok(grpc_api_types::settlement::SettlementTotals { buckets })
}

pub fn generate_settle_batch_response(
    data: RouterDataV2<SettleBatch, SettlementFlowData, SettleBatchRequest, SettleBatchResponse>,
) -> Result<
    grpc_api_types::settlement::SettlementServiceSettleBatchResponse,
    error_stack::Report<ConnectorError>,
> {
    let reference = data.request.merchant_settlement_id.clone();
    match data.response {
        Ok(response) => Ok(
            grpc_api_types::settlement::SettlementServiceSettleBatchResponse {
                merchant_settlement_id: reference,
                status: grpc_api_types::settlement::BatchSettlementStatus::from(response.status)
                    .into(),
                connector_settlement_id: response.connector_settlement_id,
                connector_batch_id: response.connector_batch_id,
                settlement_date: response.settlement_date,
                totals: response.totals.map(totals_to_proto).transpose()?,
                status_code: 200,
                error: None,
            },
        ),
        Err(error) => Ok(
            grpc_api_types::settlement::SettlementServiceSettleBatchResponse {
                merchant_settlement_id: reference,
                status: grpc_api_types::settlement::BatchSettlementStatus::from(
                    settle_error_status(&error),
                )
                .into(),
                connector_settlement_id: None,
                connector_batch_id: None,
                settlement_date: None,
                totals: None,
                status_code: error.status_code.into(),
                error: Some(settlement_error(error)),
            },
        ),
    }
}

pub fn generate_get_batch_details_response(
    data: RouterDataV2<
        GetBatchDetails,
        SettlementFlowData,
        GetBatchDetailsRequest,
        GetBatchDetailsResponse,
    >,
) -> Result<
    grpc_api_types::settlement::SettlementServiceGetBatchDetailsResponse,
    error_stack::Report<ConnectorError>,
> {
    let reference = data.request.merchant_request_id.clone();
    match data.response {
        Ok(response) => Ok(
            grpc_api_types::settlement::SettlementServiceGetBatchDetailsResponse {
                merchant_request_id: reference,
                status: grpc_api_types::settlement::BatchSettlementStatus::from(response.status)
                    .into(),
                connector_batch_id: response.connector_batch_id,
                settlement_date: response.settlement_date,
                totals: response.totals.map(totals_to_proto).transpose()?,
                status_code: 200,
                error: None,
            },
        ),
        Err(error) => Ok(
            grpc_api_types::settlement::SettlementServiceGetBatchDetailsResponse {
                merchant_request_id: reference,
                status: grpc_api_types::settlement::BatchSettlementStatus::Failed.into(),
                connector_batch_id: None,
                settlement_date: None,
                totals: None,
                status_code: error.status_code.into(),
                error: Some(settlement_error(error)),
            },
        ),
    }
}
