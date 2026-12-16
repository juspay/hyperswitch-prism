use super::*;

impl<F> TryFrom<ResponseRouterData<HelcimPaymentsResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<HelcimPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        match item.router_data.request.sync_type {
            SyncRequestType::SinglePaymentSync => {
                let status = common_enums::AttemptStatus::from(item.response.clone());

                Ok(Self {
                    response: Ok(PaymentsResponseData::TransactionResponse {
                        resource_id: ResponseId::ConnectorTransactionId(
                            item.response.transaction_id.to_string(),
                        ),
                        redirection_data: None,
                        connector_metadata: None,
                        network_txn_id: None,
                        network_txn_link_id: None,
                        connector_response_reference_id: item.response.invoice_number.clone(),
                        incremental_authorization_allowed: None,
                        mandate_reference: None,
                        status_code: item.http_code,
                        splits: None,
                        payment_account_reference: None,
                    }),
                    resource_common_data: PaymentFlowData {
                        status,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                })
            }
            SyncRequestType::MultipleCaptureSync => {
                Err(Report::new(
                    ConnectorError::unexpected_response_error_with_context(
                        item.http_code,
                        Some("manual multiple capture sync not supported".to_string()),
                    ),
                ))
                // let capture_sync_response_list =
                //     utils::construct_captures_response_hashmap(vec![item.response]);
                // Ok(Self {
                //     response: Ok(PaymentsResponseData::MultipleCaptureResponse {
                //         capture_sync_response_list,
                //     }),
                //     ..item.router_data
                // })
            }
        }
    }
}

// Type aliases for different flow responses to avoid duplicate struct generation
pub type HelcimPaymentsSyncResponse = HelcimPaymentsResponse;
