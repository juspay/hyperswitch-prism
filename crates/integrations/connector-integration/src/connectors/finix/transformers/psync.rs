use super::*;

// Aliases for backward compatibility during migration
pub type FinixPSyncResponse = FinixPaymentsResponse;

impl TryFrom<ResponseRouterData<FinixPSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<FinixPSyncResponse, Self>) -> Result<Self, Self::Error> {
        let response = &item.response;

        // Determine status based on ID type (AU* = Auth/Authorized, TR* = Transfer/Charged)
        // This follows the same pattern as Hyperswitch
        let finix_id = FinixId::from(response.id.clone());
        let status = match (&finix_id, &response.state) {
            (FinixId::Auth(_), FinixPaymentStatus::Succeeded) => AttemptStatus::Authorized,
            (FinixId::Auth(_), FinixPaymentStatus::Pending) => AttemptStatus::AuthenticationPending,
            (FinixId::Transfer(_), FinixPaymentStatus::Succeeded) => AttemptStatus::Charged,
            (FinixId::Transfer(_), FinixPaymentStatus::Pending) => AttemptStatus::Pending,
            (_, FinixPaymentStatus::Failed) => AttemptStatus::Failure,
            (_, FinixPaymentStatus::Canceled) => AttemptStatus::Voided,
            (_, FinixPaymentStatus::Unknown) => AttemptStatus::Pending,
        };

        // For transfers (TR...), use the transfer ID directly
        // For authorizations (AU...), use transfer ID if available for refunds
        let connector_transaction_id = response
            .transfer
            .clone()
            .unwrap_or_else(|| response.id.clone());

        // Surface the stored Payment Instrument (`source`) as the mandate reference and
        // propagate AVS / network details via `connector_response`.
        let mandate_reference = Some(Box::new(MandateReference {
            connector_mandate_id: response
                .source
                .as_ref()
                .map(|s| s.clone().expose())
                .map(Into::into),
            payment_method_id: None,
            connector_mandate_request_reference_id: None,
            mandate_metadata: None,
        }));
        let connector_response = build_finix_connector_response(response);

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(connector_transaction_id),
                redirection_data: None,
                mandate_reference,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(response.id.clone()),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status,
                connector_response,
                ..item.router_data.resource_common_data.clone()
            },
            ..item.router_data
        })
    }
}
