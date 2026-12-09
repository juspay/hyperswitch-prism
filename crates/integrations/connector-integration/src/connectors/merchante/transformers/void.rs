use super::*;

// ============================================================================
// VOID (transaction_type = V)
// ============================================================================

#[derive(Debug, Serialize)]
pub struct MerchanteVoidRequest {
    pub profile_id: Secret<String>,
    pub profile_key: Secret<String>,
    pub transaction_type: MerchanteTransactionType,
    pub transaction_id: String,
    pub retry_id: String,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        MerchanteRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for MerchanteVoidRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: MerchanteRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;
        let auth = MerchanteAuthType::try_from(&router_data.connector_config)?;

        Ok(Self {
            profile_id: auth.profile_id,
            profile_key: auth.profile_key,
            transaction_type: MerchanteTransactionType::Void,
            transaction_id: router_data.request.connector_transaction_id.clone(),
            retry_id: truncate_retry_id(
                &router_data
                    .resource_common_data
                    .connector_request_reference_id,
            ),
        })
    }
}

impl TryFrom<ResponseRouterData<MerchantePaymentResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<MerchantePaymentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let status = if item.response.is_approved() {
            AttemptStatus::Voided
        } else {
            AttemptStatus::VoidFailed
        };

        if item.response.is_approved() {
            Ok(Self {
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(
                        item.response.transaction_id.clone(),
                    ),
                    redirection_data: None,
                    mandate_reference: None,
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: Some(item.response.transaction_id.clone()),
                    incremental_authorization_allowed: None,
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
        } else {
            Ok(Self {
                response: Err(item.response.to_error_response(item.http_code)),
                ..item.router_data
            })
        }
    }
}
