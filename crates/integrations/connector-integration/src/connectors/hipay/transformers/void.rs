use super::*;

pub type HipayVoidResponse = HipayMaintenanceResponse<HipayPaymentStatus>;

// Void Request Structure
#[derive(Debug, Serialize, Deserialize)]
pub struct HipayVoidRequest {
    pub operation: HipayOperation,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<common_enums::Currency>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount: Option<StringMajorUnit>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        HipayRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for HipayVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: HipayRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            operation: HipayOperation::Cancel,
            currency: item.router_data.request.currency,
            amount: None, // None for void requests
        })
    }
}

// Void Response Implementation
// Uses HipayMaintenanceResponse<HipayPaymentStatus> with direct enum conversion
impl TryFrom<ResponseRouterData<HipayVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<HipayVoidResponse, Self>) -> Result<Self, Self::Error> {
        // Convert HipayPaymentStatus enum directly to AttemptStatus using From trait
        let status = AttemptStatus::from(item.response.status.clone());

        // Check if status indicates void failure
        let response = if status == AttemptStatus::Failure || status == AttemptStatus::VoidFailed {
            Err(domain_types::router_data::ErrorResponse {
                code: "VOID_FAILED".to_string(),
                message: item.response.message.clone(),
                reason: Some(item.response.message.clone()),
                status_code: item.http_code,
                attempt_status: None,
                connector_transaction_id: Some(item.response.transaction_reference.clone()),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        } else {
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(
                    item.response.transaction_reference.clone(),
                ),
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
            response,
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: crate::connectors::hipay::Hipay<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Hipay),
    flow: Void,
    source: HipayPaymentStatus,
    mapping: |_status| {
        HipayPaymentStatus::Blocked
        | HipayPaymentStatus::Denied
        | HipayPaymentStatus::Refused
        | HipayPaymentStatus::Expired
        | HipayPaymentStatus::ChargedBack
        | HipayPaymentStatus::SoftDeclined
        | HipayPaymentStatus::AcquirerNotFound
        | HipayPaymentStatus::AuthorizationRefused
        | HipayPaymentStatus::AuthenticationFailed
        | HipayPaymentStatus::UnableToAuthenticate
        | HipayPaymentStatus::CouldNotAuthenticate
        | HipayPaymentStatus::CaptureRefused
        | HipayPaymentStatus::Captured
        | HipayPaymentStatus::Collected
        | HipayPaymentStatus::PartiallyCollected
        | HipayPaymentStatus::Settled
        | HipayPaymentStatus::PartiallySettled
        | HipayPaymentStatus::PartiallyCaptured => failure(VoidFailed),
        HipayPaymentStatus::Cancelled => success(Voided),
        HipayPaymentStatus::AuthorizedAndPending
        | HipayPaymentStatus::AwaitingTerminal
        | HipayPaymentStatus::PendingPayment
        | HipayPaymentStatus::CardholderAuthenticated
        | HipayPaymentStatus::RiskAccepted
        | HipayPaymentStatus::ChallengeRequested
        | HipayPaymentStatus::AuthenticationAttempted
        | HipayPaymentStatus::AuthenticationRequested
        | HipayPaymentStatus::Authorized
        | HipayPaymentStatus::CaptureRequested
        | HipayPaymentStatus::AuthorizationCancellationRequested
        | HipayPaymentStatus::Created
        | HipayPaymentStatus::Authenticated => non_terminal(Pending),
    },
    runtime: {
        request: PaymentVoidData,
        response: HipayVoidResponse,
        source: |_, _, response, _| {
            Ok(response.status.clone())
        },
    },
}

// GetFormData implementation for HipayVoidRequest
impl GetFormData for HipayVoidRequest {
    fn get_form_data(&self) -> MultipartData {
        build_form_from_struct(self).unwrap_or_else(|_| MultipartData::new())
    }
}
