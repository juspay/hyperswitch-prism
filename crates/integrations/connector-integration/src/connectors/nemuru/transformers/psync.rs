use crate::types::ResponseRouterData;
use common_enums::{AttemptStatus, Currency};
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    types::MinorUnit,
};
use domain_types::{
    connector_flow::PSync,
    connector_types::{PaymentFlowData, PaymentsResponseData, PaymentsSyncData, ResponseId},
    errors,
    router_data::{ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_request_types::PaymentSynIntegrityObject,
};
use hyperswitch_masking::ExposeInterface;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum NemuruEnvelopeStatus {
    Ok,
    Ko,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum NemuruCheckoutStatus {
    Initial,
    Challenge,
    Confirmed,
    Desisted,
    Cancelled,
    Expired,
    Denied,
    #[serde(other)]
    Unknown,
}

impl From<NemuruCheckoutStatus> for AttemptStatus {
    fn from(status: NemuruCheckoutStatus) -> Self {
        match status {
            NemuruCheckoutStatus::Initial | NemuruCheckoutStatus::Challenge => {
                Self::AuthenticationPending
            }
            NemuruCheckoutStatus::Confirmed => Self::Charged,
            NemuruCheckoutStatus::Desisted => Self::Failure,
            NemuruCheckoutStatus::Denied => Self::AuthorizationFailed,
            NemuruCheckoutStatus::Cancelled => Self::Voided,
            NemuruCheckoutStatus::Expired => Self::Expired,
            NemuruCheckoutStatus::Unknown => Self::Pending,
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct NemuruSyncResponse {
    status: NemuruEnvelopeStatus,
    payload: NemuruSyncPayload,
    identifier: String,
}

#[derive(Debug, Deserialize, Serialize)]
struct NemuruSyncPayload {
    id: String,
    status: NemuruCheckoutStatus,
    cart: NemuruSyncCart,
}

#[derive(Debug, Deserialize, Serialize)]
struct NemuruSyncCart {
    total_price_with_tax: i64,
    currency: Currency,
}

impl TryFrom<ResponseRouterData<NemuruSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(item: ResponseRouterData<NemuruSyncResponse, Self>) -> Result<Self, Self::Error> {
        let response = item.response;
        let router_data = item.router_data;

        if !matches!(response.status, NemuruEnvelopeStatus::Ok) {
            return Err(error_stack::report!(
                errors::ConnectorError::ResponseHandlingFailed {
                    context: errors::ResponseTransformationErrorContext {
                        http_status_code: Some(item.http_code),
                        additional_context: Some(
                            "Nemuru PSync returned a non-ok response wrapper".to_string(),
                        ),
                    },
                }
            ));
        }
        if response.payload.id.trim().is_empty() {
            return Err(error_stack::report!(
                errors::ConnectorError::ResponseHandlingFailed {
                    context: errors::ResponseTransformationErrorContext {
                        http_status_code: Some(item.http_code),
                        additional_context: Some(
                            "Nemuru PSync returned an empty checkout session id".to_string(),
                        ),
                    },
                }
            ));
        }
        if response.identifier.trim().is_empty() {
            return Err(error_stack::report!(
                errors::ConnectorError::ResponseHandlingFailed {
                    context: errors::ResponseTransformationErrorContext {
                        http_status_code: Some(item.http_code),
                        additional_context: Some(
                            "Nemuru PSync returned an empty response identifier".to_string(),
                        ),
                    },
                }
            ));
        }
        if response.payload.cart.total_price_with_tax <= 0 {
            return Err(error_stack::report!(
                errors::ConnectorError::ResponseHandlingFailed {
                    context: errors::ResponseTransformationErrorContext {
                        http_status_code: Some(item.http_code),
                        additional_context: Some(
                            "Nemuru PSync returned a non-positive cart.total_price_with_tax"
                                .to_string(),
                        ),
                    },
                }
            ));
        }

        let checkout_session_id = response.payload.id;
        let status = AttemptStatus::from(response.payload.status);
        let request = PaymentsSyncData {
            integrity_object: Some(PaymentSynIntegrityObject {
                amount: MinorUnit::new(response.payload.cart.total_price_with_tax),
                currency: response.payload.cart.currency,
            }),
            ..router_data.request.clone()
        };

        let connector_metadata = router_data
            .request
            .connector_feature_data
            .clone()
            .map(ExposeInterface::expose);

        let payment_response = if domain_types::utils::is_payment_failure(status) {
            Err(ErrorResponse {
                code: NO_ERROR_CODE.to_string(),
                message: NO_ERROR_MESSAGE.to_string(),
                reason: None,
                status_code: item.http_code,
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: Some(checkout_session_id.clone()),
                ..Default::default()
            })
        } else {
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(checkout_session_id.clone()),
                redirection_data: None,
                connector_metadata,
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(checkout_session_id.clone()),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            })
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data.clone()
            },
            request,
            response: payment_response,
            ..router_data
        })
    }
}
