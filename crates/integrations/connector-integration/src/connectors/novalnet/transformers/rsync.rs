use super::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NovalnetRefundSyncResponse {
    result: ResultData,
    transaction: Option<NovalnetSyncResponseTransactionData>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        NovalnetRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for NovalnetSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: NovalnetRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let transaction = NovalnetSyncTransaction {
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

impl<F> TryFrom<ResponseRouterData<NovalnetRefundSyncResponse, Self>>
    for RouterDataV2<F, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<NovalnetRefundSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // The lookup is keyed by the parent payment tid, so `transaction.tid` in the response is
        // the payment's tid, not the refund's: echo the refund id the caller already holds.
        let refund_id = item.router_data.request.connector_refund_id.clone();
        // An undocumented transaction status retains the refund's current status (HS parity).
        let prev_refund_status = item.router_data.request.refund_status;

        match item.response.result.status {
            NovalnetAPIStatus::Success => {
                let transaction_status = item
                    .response
                    .transaction
                    .map(|transaction_data| transaction_data.status)
                    .unwrap_or(NovalnetTransactionStatus::Pending);

                Ok(Self {
                    response: Ok(RefundsResponseData {
                        connector_refund_id: refund_id,
                        refund_status: get_novalnet_refund_status(
                            transaction_status,
                            prev_refund_status,
                        ),
                        status_code: item.http_code,
                        acquirer_reference_number: None,
                    }),
                    ..item.router_data
                })
            }
            // spec: ## HTTP Codes and Errors - a failed lookup says nothing about the refund itself,
            // so the error carries no attempt status.
            NovalnetAPIStatus::Failure | NovalnetAPIStatus::Unknown => {
                let response = Err(get_error_response(
                    item.response.result,
                    item.http_code,
                    Some(refund_id),
                    None,
                ));
                Ok(Self {
                    response,
                    ..item.router_data
                })
            }
        }
    }
}
