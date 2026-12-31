use super::*;

pub type BraintreePSyncRequest = GenericBraintreeRequest<PSyncInput>;
pub type BraintreePSyncResponse = GenericBraintreeResponse<PSyncResponse>;
pub type PSyncInput = GenericVariableInput<TransactionSearchInput>;

#[derive(Debug, Clone, Serialize)]
pub struct TransactionSearchInput {
    id: IdFilter,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        BraintreeRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for BraintreePSyncRequest
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: BraintreeRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let transaction_id = item
            .router_data
            .request
            .connector_transaction_id
            .get_connector_transaction_id()
            .change_context(IntegrationError::MissingConnectorTransactionID {
                context: Default::default(),
            })?;
        Ok(Self {
            query: constants::TRANSACTION_QUERY.to_string(),
            variables: PSyncInput {
                input: TransactionSearchInput {
                    id: IdFilter { is: transaction_id },
                },
            },
        })
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct NodeData {
    id: String,
    status: BraintreePaymentStatus,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct EdgeData {
    node: NodeData,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TransactionData {
    edges: Vec<EdgeData>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SearchData {
    transactions: TransactionData,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PSyncResponseData {
    search: SearchData,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PSyncResponse {
    data: PSyncResponseData,
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: crate::connectors::braintree::Braintree<T>,
    connector_id: connector_types::ConnectorVariant::Payment(connector_types::ConnectorEnum::Braintree),
    flow: PSync,
    source: Option<BraintreePaymentStatus>,
    mapping: |_status| {
        Some(BraintreePaymentStatus::Settling | BraintreePaymentStatus::Settled
            | BraintreePaymentStatus::SettlementConfirmed | BraintreePaymentStatus::SubmittedForSettlement
            | BraintreePaymentStatus::SettlementPending) => success(Charged),
        Some(BraintreePaymentStatus::Authorizing) => non_terminal(Authorizing),
        Some(BraintreePaymentStatus::AuthorizedExpired) => failure(AuthorizationFailed),
        Some(BraintreePaymentStatus::Failed | BraintreePaymentStatus::GatewayRejected
            | BraintreePaymentStatus::ProcessorDeclined | BraintreePaymentStatus::SettlementDeclined) => failure(Failure),
        Some(BraintreePaymentStatus::Authorized) => non_terminal(Authorized),
        Some(BraintreePaymentStatus::Voided) => success(Voided),
        None => non_terminal(Unknown),
    },
    runtime: {
        request: PaymentsSyncData,
        response: BraintreePSyncResponse,
        source: |_, _, response, http_code| {
            match response {
                BraintreePSyncResponse::ErrorResponse(_) => Ok(None),
                BraintreePSyncResponse::SuccessResponse(response) => response
                    .data
                    .search
                    .transactions
                    .edges
                    .first()
                    .map(|edge| Some(edge.node.status.clone()))
                    .ok_or_else(|| ConnectorError::response_handling_failed_with_context(
                        http_code,
                        Some("Braintree PSync: no transaction in search results".to_string()),
                    )),
            }
        },
    },
}

impl<F> TryFrom<ResponseRouterData<BraintreePSyncResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<BraintreePSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        match item.response {
            BraintreePSyncResponse::ErrorResponse(error_response) => Ok(Self {
                response: build_error_response(&error_response.errors, item.http_code)
                    .map_err(|err| *err),
                ..item.router_data
            }),
            BraintreePSyncResponse::SuccessResponse(psync_response) => {
                let edge_data = psync_response
                    .data
                    .search
                    .transactions
                    .edges
                    .first()
                    .ok_or_else(|| {
                        Report::new(ConnectorError::response_handling_failed_with_context(
                            item.http_code,
                            Some("Braintree PSync: no transaction in search results".to_string()),
                        ))
                    })?;
                let status = enums::AttemptStatus::from(edge_data.node.status.clone());
                let response = if domain_types::utils::is_payment_failure(status) {
                    Err(create_failure_error_response(
                        edge_data.node.status.clone(),
                        None,
                        item.http_code,
                    ))
                } else {
                    Ok(PaymentsResponseData::TransactionResponse {
                        resource_id: ResponseId::ConnectorTransactionId(edge_data.node.id.clone()),
                        redirection_data: None,
                        mandate_reference: None,
                        connector_metadata: None,
                        network_txn_id: None,
                        network_txn_link_id: None,
                        connector_response_reference_id: None,
                        incremental_authorization_allowed: None,
                        status_code: item.http_code,
                        splits: None,
                        payment_account_reference: None,
                    })
                };
                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status,
                        ..item.router_data.resource_common_data
                    },
                    response,
                    ..item.router_data
                })
            }
        }
    }
}
