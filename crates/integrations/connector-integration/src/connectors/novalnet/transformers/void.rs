use super::*;

#[derive(Default, Debug, Serialize)]
pub struct NovalnetCancelTransaction {
    tid: String,
}

#[derive(Default, Debug, Serialize)]
pub struct NovalnetCancelRequest {
    pub transaction: NovalnetCancelTransaction,
    pub custom: NovalnetCustom,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        NovalnetRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for NovalnetCancelRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: NovalnetRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let transaction = NovalnetCancelTransaction {
            tid: item.router_data.request.connector_transaction_id.clone(),
        };

        let custom = NovalnetCustom {
            lang: item
                .router_data
                .request
                .get_optional_language_from_browser_info()
                .unwrap_or(DEFAULT_LOCALE.to_string().to_string()),
        };
        Ok(Self {
            transaction,
            custom,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NovalnetCancelResponse {
    result: ResultData,
    transaction: Option<NovalnetPaymentsResponseTransactionData>,
}

impl<F> TryFrom<ResponseRouterData<NovalnetCancelResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<NovalnetCancelResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let transaction_id = item
            .response
            .transaction
            .clone()
            .and_then(|data| data.tid.map(|tid| tid.to_string()));

        match item.response.result.status {
            NovalnetAPIStatus::Success => {
                let status = match item
                    .response
                    .transaction
                    .and_then(|transaction_data| transaction_data.status)
                {
                    // spec: ## Status Mappings (DEACTIVATED -> Voided: the hold was released)
                    Some(NovalnetTransactionStatus::Deactivated) => {
                        common_enums::AttemptStatus::Voided
                    }
                    // spec: ## Status Mappings (any other documented status after a cancel
                    // call means the transaction was not deactivated -> VoidFailed)
                    Some(
                        NovalnetTransactionStatus::Confirmed
                        | NovalnetTransactionStatus::Success
                        | NovalnetTransactionStatus::OnHold
                        | NovalnetTransactionStatus::Pending
                        | NovalnetTransactionStatus::Progress
                        | NovalnetTransactionStatus::Failure
                        | NovalnetTransactionStatus::Error,
                    ) => common_enums::AttemptStatus::VoidFailed,
                    // spec: ## Status Mappings ((unknown) -> previous status retained)
                    Some(NovalnetTransactionStatus::Unknown) => {
                        item.router_data.resource_common_data.status
                    }
                    // No transaction status in a SUCCESS envelope: the cancel is unconfirmed,
                    // so the void is not reported as done (Hyperswitch parity -> VoidFailed).
                    None => common_enums::AttemptStatus::VoidFailed,
                };
                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status,
                        ..item.router_data.resource_common_data
                    },

                    response: Ok(PaymentsResponseData::TransactionResponse {
                        resource_id: transaction_id
                            .clone()
                            .map(ResponseId::ConnectorTransactionId)
                            .unwrap_or(ResponseId::NoResponseId),
                        redirection_data: None,
                        mandate_reference: None,
                        connector_metadata: None,
                        network_txn_id: None,
                        network_txn_link_id: None,
                        connector_response_reference_id: transaction_id.clone(),
                        incremental_authorization_allowed: None,
                        status_code: item.http_code,
                        splits: None,
                        payment_account_reference: None,
                    }),
                    ..item.router_data
                })
            }
            // spec: ## HTTP Codes and Errors — result.status FAILURE rejects the cancel; the
            // authorization survives, so the attempt is VoidFailed, not Failure.
            NovalnetAPIStatus::Failure => Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: common_enums::AttemptStatus::VoidFailed,
                    ..item.router_data.resource_common_data
                },
                response: Err(get_error_response(
                    item.response.result,
                    item.http_code,
                    transaction_id,
                    Some(FlowStatus::Payment(common_enums::AttemptStatus::VoidFailed)),
                )),
                ..item.router_data
            }),
            // An undocumented API status is not a decline: surface the error, keep the status.
            NovalnetAPIStatus::Unknown => Ok(Self {
                response: Err(get_error_response(
                    item.response.result,
                    item.http_code,
                    transaction_id,
                    None,
                )),
                ..item.router_data
            }),
        }
    }
}
