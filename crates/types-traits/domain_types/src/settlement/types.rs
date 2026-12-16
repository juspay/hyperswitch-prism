use crate::{
    connector_flow::{GetBatch, SettleBatch},
    errors::{ConnectorError, IntegrationError},
    router_data::ErrorResponse,
    router_data_v2::RouterDataV2,
    settlement::settlement_types::{
        BatchSettlementStatus, GetBatchRequest, GetBatchResponse, SettleBatchRequest,
        SettleBatchResponse, SettlementFlowData, SettlementTotals,
    },
    types::Connectors,
    utils::{
        extract_connector_request_reference_id, extract_merchant_id_from_metadata, ForeignFrom,
        ForeignTryFrom,
    },
};
use common_enums::Currency;
use common_utils::{metadata::MaskedMetadata, types::MinorUnit};

fn settlement_flow_data(
    connectors: Connectors,
    metadata: &MaskedMetadata,
) -> Result<SettlementFlowData, error_stack::Report<IntegrationError>> {
    Ok(SettlementFlowData {
        merchant_id: extract_merchant_id_from_metadata(metadata)?,
        // Settlement requests carry no caller reference; the connector reference
        // comes from request metadata (header), defaulting when absent.
        connector_request_reference_id: extract_connector_request_reference_id(&None),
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
        let _ = value;
        settlement_flow_data(connectors, metadata)
    }
}

impl
    ForeignTryFrom<(
        grpc_api_types::settlement::SettlementServiceGetBatchRequest,
        Connectors,
        &MaskedMetadata,
    )> for SettlementFlowData
{
    type Error = IntegrationError;
    fn foreign_try_from(
        (value, connectors, metadata): (
            grpc_api_types::settlement::SettlementServiceGetBatchRequest,
            Connectors,
            &MaskedMetadata,
        ),
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let _ = value;
        settlement_flow_data(connectors, metadata)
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
            terminal_id: non_empty(value.terminal_id),
            connector_batch_id: non_empty(value.connector_batch_id),
        })
    }
}

impl ForeignTryFrom<grpc_api_types::settlement::SettlementServiceGetBatchRequest>
    for GetBatchRequest
{
    type Error = IntegrationError;
    fn foreign_try_from(
        value: grpc_api_types::settlement::SettlementServiceGetBatchRequest,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        Ok(Self {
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

/// Bundle a minor-unit amount with its currency into a proto `Money`, the way
/// every other amount in the API is represented. A batch settles in one
/// currency, so all amounts in a totals response share it; `None` currency
/// means the connector reported no currency, and the amount is dropped rather
/// than emitted without one.
fn settlement_money(
    amount: MinorUnit,
    currency: Option<Currency>,
) -> Result<Option<grpc_api_types::settlement::Money>, error_stack::Report<ConnectorError>> {
    currency
        .map(|currency| {
            Ok(grpc_api_types::settlement::Money {
                minor_amount: amount.get_amount_as_i64(),
                currency: grpc_api_types::payments::Currency::foreign_try_from(currency)?.into(),
            })
        })
        .transpose()
}

impl ForeignTryFrom<SettlementTotals> for grpc_api_types::settlement::SettlementTotals {
    type Error = ConnectorError;

    fn foreign_try_from(
        totals: SettlementTotals,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        // The whole batch settles in one currency; it lives on the summary and
        // is shared by the breakdown lines.
        let currency = totals.summary.as_ref().and_then(|summary| summary.currency);
        let summary = totals
            .summary
            .map(|summary| {
                Ok::<_, error_stack::Report<ConnectorError>>(
                    grpc_api_types::settlement::BatchTotalsSummary {
                        gross_sales_amount: summary
                            .gross_sales_amount
                            .map(|amount| settlement_money(amount, currency))
                            .transpose()?
                            .flatten(),
                        gross_sales_count: summary.gross_sales_count,
                        gross_refund_amount: summary
                            .gross_refund_amount
                            .map(|amount| settlement_money(amount, currency))
                            .transpose()?
                            .flatten(),
                        gross_refund_count: summary.gross_refund_count,
                        net_amount: summary
                            .net_amount
                            .map(|amount| settlement_money(amount, currency))
                            .transpose()?
                            .flatten(),
                    },
                )
            })
            .transpose()?;
        let breakdown = totals
            .breakdown
            .into_iter()
            .map(|entry| {
                Ok::<_, error_stack::Report<ConnectorError>>(
                    grpc_api_types::settlement::SettlementTotalsEntry {
                        category: entry.category.map(|category| {
                            i32::from(grpc_api_types::payments::CardType::foreign_from(category))
                        }),
                        card_network: entry.card_network.map(|network| {
                            i32::from(grpc_api_types::payments::CardNetwork::foreign_from(network))
                        }),
                        entry_type: entry.entry_type,
                        total_amount: entry
                            .total_amount
                            .map(|amount| settlement_money(amount, currency))
                            .transpose()?
                            .flatten(),
                        transaction_count: entry.transaction_count,
                    },
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { summary, breakdown })
    }
}

pub fn generate_settle_batch_response(
    data: RouterDataV2<SettleBatch, SettlementFlowData, SettleBatchRequest, SettleBatchResponse>,
) -> Result<
    grpc_api_types::settlement::SettlementServiceSettleBatchResponse,
    error_stack::Report<ConnectorError>,
> {
    match data.response {
        Ok(response) => Ok(
            grpc_api_types::settlement::SettlementServiceSettleBatchResponse {
                status: grpc_api_types::settlement::BatchSettlementStatus::from(response.status)
                    .into(),
                connector_settlement_id: response.connector_settlement_id,
                connector_batch_id: response.connector_batch_id,
                settlement_date: response.settlement_date,
                totals: response
                    .totals
                    .map(grpc_api_types::settlement::SettlementTotals::foreign_try_from)
                    .transpose()?,
                status_code: 200,
                error: None,
            },
        ),
        Err(error) => Ok(
            grpc_api_types::settlement::SettlementServiceSettleBatchResponse {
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

pub fn generate_get_batch_response(
    data: RouterDataV2<GetBatch, SettlementFlowData, GetBatchRequest, GetBatchResponse>,
) -> Result<
    grpc_api_types::settlement::SettlementServiceGetBatchResponse,
    error_stack::Report<ConnectorError>,
> {
    match data.response {
        Ok(response) => Ok(
            grpc_api_types::settlement::SettlementServiceGetBatchResponse {
                status: grpc_api_types::settlement::BatchSettlementStatus::from(response.status)
                    .into(),
                connector_batch_id: response.connector_batch_id,
                settlement_date: response.settlement_date,
                totals: response
                    .totals
                    .map(grpc_api_types::settlement::SettlementTotals::foreign_try_from)
                    .transpose()?,
                status_code: 200,
                error: None,
            },
        ),
        Err(error) => Ok(
            grpc_api_types::settlement::SettlementServiceGetBatchResponse {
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
