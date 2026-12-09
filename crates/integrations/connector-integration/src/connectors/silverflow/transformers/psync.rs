use super::*;

// PSync flow structures
// Reuse SilverflowPaymentsResponse for sync response since GET /charges/{chargeKey} returns the same structure
pub type SilverflowSyncResponse = SilverflowPaymentsResponse;

// PSync Response Transformation
impl TryFrom<ResponseRouterData<SilverflowSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<SilverflowSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // Map status based on Silverflow's status fields
        // This follows the multi-dimensional status mapping pattern as per best practices
        let status = match (
            &item.response.status.authorization,
            &item.response.status.clearing,
        ) {
            // Approved authorization - check clearing status for final determination
            (SilverflowAuthorizationStatus::Approved, SilverflowClearingStatus::Cleared) => {
                AttemptStatus::Charged
            }
            (SilverflowAuthorizationStatus::Approved, SilverflowClearingStatus::Settled) => {
                AttemptStatus::Charged
            }
            (SilverflowAuthorizationStatus::Approved, SilverflowClearingStatus::Pending) => {
                AttemptStatus::Authorized
            }
            (SilverflowAuthorizationStatus::Approved, SilverflowClearingStatus::Failed) => {
                AttemptStatus::Failure
            }
            (SilverflowAuthorizationStatus::Approved, SilverflowClearingStatus::Unknown) => {
                AttemptStatus::Authorized
            }
            // Failed or declined authorization
            (SilverflowAuthorizationStatus::Declined, _) => AttemptStatus::Failure,
            (SilverflowAuthorizationStatus::Failed, _) => AttemptStatus::Failure,
            // Pending authorization
            (SilverflowAuthorizationStatus::Pending, _) => AttemptStatus::Pending,
            // Unknown authorization status
            (SilverflowAuthorizationStatus::Unknown, _) => AttemptStatus::Pending,
        };

        // Extract network transaction ID from authorization ISO fields
        let network_txn_id = item
            .response
            .authorization_iso_fields
            .as_ref()
            .and_then(|iso| iso.network_specific_fields.as_ref())
            .and_then(|nsf| nsf.transaction_identifier.clone());

        // Extract authorization code for connector response reference
        let connector_response_reference_id = item
            .response
            .authorization_iso_fields
            .as_ref()
            .map(|iso| iso.authorization_code.clone());

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(item.response.key),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id,
                network_txn_link_id: None,
                connector_response_reference_id,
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
    }
}
