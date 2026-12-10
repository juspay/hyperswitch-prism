use super::*;

// Void/Reversal status structure (simpler than charge status)
#[derive(Debug, Deserialize, Serialize)]
pub struct SilverflowVoidStatus {
    pub authorization: SilverflowAuthorizationStatus,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SilverflowVoidRequest {
    pub replacement_amount: Option<MinorUnit>,
    pub reference: Option<String>,
}

// Void response structure based on Silverflow reverse API
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SilverflowVoidResponse {
    #[serde(rename = "type")]
    pub action_type: String, // Should be "reversal"
    pub key: String, // Action key (act-...)
    pub charge_key: String,
    pub reference: Option<String>,
    pub replacement_amount: Option<SilverflowAmountResponse>,
    pub status: SilverflowVoidStatus, // Reversal has different status structure
    pub authorization_response: Option<SilverflowAuthorizationResponse>,
    pub created: Option<String>,
    pub last_modified: Option<String>,
    pub version: Option<i32>,
}

// Void Request Transformation
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::super::SilverflowRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for SilverflowVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::super::SilverflowRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        // Get connector transaction ID string for reference
        let reference = Some(router_data.request.connector_transaction_id.clone());

        Ok(Self {
            replacement_amount: Some(MinorUnit::zero()), // 0 means full reversal according to Silverflow docs
            reference,
        })
    }
}

// Void Response Transformation
impl TryFrom<ResponseRouterData<SilverflowVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<SilverflowVoidResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // Map status based on Silverflow's authorization status for void operations
        let status = match item.response.status.authorization {
            SilverflowAuthorizationStatus::Approved => AttemptStatus::Voided,
            SilverflowAuthorizationStatus::Declined => AttemptStatus::VoidFailed,
            SilverflowAuthorizationStatus::Failed => AttemptStatus::VoidFailed,
            SilverflowAuthorizationStatus::Pending => AttemptStatus::Pending,
            SilverflowAuthorizationStatus::Unknown => AttemptStatus::Pending,
        };

        // Extract network transaction ID from authorization response (if available)
        let network_txn_id = item
            .response
            .authorization_response
            .as_ref()
            .and_then(|auth| auth.network.clone());

        // Extract authorization code for connector response reference
        let connector_response_reference_id = item
            .response
            .authorization_response
            .as_ref()
            .and_then(|auth| auth.response_code.clone());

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
