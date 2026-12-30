use super::*;
use common_enums::AttemptStatus;
use domain_types::router_data::FlowStatus;

#[derive(Debug, Clone)]
pub struct BillwerkAuthType {
    pub api_key: Secret<String>,
    pub public_api_key: Secret<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum BillwerkPaymentState {
    Created,
    Authorized,
    Pending,
    Settled,
    Failed,
    Cancelled,
}

#[derive(Debug, Serialize)]
pub struct BillwerkCustomerObject {
    pub(super) handle: Option<common_utils::id_type::CustomerId>,
    pub(super) email: Option<Email>,
    pub(super) address: Option<Secret<String>>,
    pub(super) address2: Option<Secret<String>>,
    pub(super) city: Option<Secret<String>>,
    pub(super) country: Option<common_enums::CountryAlpha2>,
    pub(super) first_name: Option<Secret<String>>,
    pub(super) last_name: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BillwerkPaymentsResponse {
    pub(super) state: BillwerkPaymentState,
    handle: String,
    error: Option<String>,
    error_state: Option<String>,
    recurring_payment_method: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RefundState {
    Refunded,
    Failed,
    Processing,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RefundResponse {
    pub(super) id: String,
    pub(super) state: RefundState,
}

trait BillwerkPaymentFlow {
    fn correction(_status: AttemptStatus) -> Option<AttemptStatus> {
        None
    }
}

impl BillwerkPaymentFlow for Authorize {}
impl BillwerkPaymentFlow for PSync {}
impl BillwerkPaymentFlow for RepeatPayment {}

impl BillwerkPaymentFlow for Capture {
    fn correction(status: AttemptStatus) -> Option<AttemptStatus> {
        (status == AttemptStatus::Voided).then_some(AttemptStatus::CaptureFailed)
    }
}

impl BillwerkPaymentFlow for Void {
    fn correction(status: AttemptStatus) -> Option<AttemptStatus> {
        match status {
            AttemptStatus::Authorized => Some(AttemptStatus::Pending),
            AttemptStatus::Charged => Some(AttemptStatus::VoidFailed),
            _ => None,
        }
    }
}

impl BillwerkPaymentFlow for SetupMandate {
    fn correction(status: AttemptStatus) -> Option<AttemptStatus> {
        match status {
            AttemptStatus::Authorized => Some(AttemptStatus::Pending),
            AttemptStatus::Voided => Some(AttemptStatus::Failure),
            _ => None,
        }
    }
}

impl<F: BillwerkPaymentFlow, T> TryFrom<ResponseRouterData<BillwerkPaymentsResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, T, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<BillwerkPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;
        let original_status = AttemptStatus::from(response.state);
        let correction = F::correction(original_status);
        let status = correction.unwrap_or(original_status);
        let corrected_failure =
            correction.filter(|status| domain_types::utils::is_payment_failure(*status));
        let error_response = if corrected_failure.is_some()
            || response.error.is_some()
            || response.error_state.is_some()
        {
            Some(ErrorResponse {
                code: response
                    .error_state
                    .clone()
                    .unwrap_or(NO_ERROR_CODE.to_string()),
                message: response.error.clone().unwrap_or_else(|| {
                    corrected_failure.map_or_else(
                        || NO_ERROR_MESSAGE.to_string(),
                        |_| format!("Unexpected Billwerk payment status: {original_status:?}"),
                    )
                }),
                reason: response.error,
                status_code: http_code,
                attempt_status: correction.map(FlowStatus::Payment),
                connector_transaction_id: Some(response.handle.clone()),
                network_advice_code: None,
                network_decline_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        } else {
            None
        };
        let mandate_reference = response.recurring_payment_method.as_ref().map(|rpm| {
            Box::new(MandateReference {
                connector_mandate_id: Some(rpm.clone()),
                payment_method_id: None,
                connector_mandate_request_reference_id: None,
                mandate_metadata: None,
            })
        });
        let payments_response = PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(response.handle.clone()),
            redirection_data: None,
            mandate_reference,
            connector_metadata: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: Some(response.handle),
            incremental_authorization_allowed: None,
            status_code: http_code,
            splits: None,
            payment_account_reference: None,
        };
        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data
            },
            response: error_response.map_or_else(|| Ok(payments_response), Err),
            ..router_data
        })
    }
}

impl From<BillwerkPaymentState> for AttemptStatus {
    fn from(item: BillwerkPaymentState) -> Self {
        match item {
            BillwerkPaymentState::Created | BillwerkPaymentState::Pending => Self::Pending,
            BillwerkPaymentState::Authorized => Self::Authorized,
            BillwerkPaymentState::Settled => Self::Charged,
            BillwerkPaymentState::Failed => Self::Failure,
            BillwerkPaymentState::Cancelled => Self::Voided,
        }
    }
}

impl TryFrom<&ConnectorSpecificConfig> for BillwerkAuthType {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Billwerk {
                api_key,
                public_api_key,
                ..
            } => Ok(Self {
                api_key: api_key.to_owned(),
                public_api_key: public_api_key.to_owned(),
            }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            }
            .into()),
        }
    }
}

impl From<RefundState> for common_enums::RefundStatus {
    fn from(item: RefundState) -> Self {
        match item {
            RefundState::Refunded => Self::Success,
            RefundState::Failed => Self::Failure,
            RefundState::Processing => Self::Pending,
        }
    }
}
