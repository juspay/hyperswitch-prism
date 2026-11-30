use crate::types::ResponseRouterData;
use domain_types::{
    connector_types::{PaymentFlowData, PaymentsResponseData, PaymentsSyncData, ResponseId},
    errors::ConnectorError,
    router_data_v2::RouterDataV2,
};
use serde::{Deserialize, Serialize};

use super::*;

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceTransactionResponse {
    id: String,
    application_information: ApplicationInformation,
    processor_information: Option<ClientProcessorInformation>,
    client_reference_information: Option<ClientReferenceInformation>,
    error_information: Option<CybersourceErrorInformation>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplicationInformation {
    status: Option<CybersourcePaymentStatus>,
    reason_code: Option<TssResultCode>,
    applications: Option<Vec<TssApplication>>,
}

/// One entry of Transaction Search `applicationInformation.applications[]`: the
/// result of a single service (`ics_auth`, `ics_bill`, ...) run for the request.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TssApplication {
    name: Option<String>,
    r_code: Option<TssResultCode>,
    reason_code: Option<TssResultCode>,
}

/// A Transaction Search result code. `applicationInformation.reasonCode` is sent as
/// a JSON number while `applications[].rCode` / `reasonCode` are sent as strings, so
/// both encodings are accepted instead of failing the whole sync response.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum TssResultCode {
    Number(i64),
    Text(String),
}

impl TssResultCode {
    fn is(&self, expected: i64) -> bool {
        match self {
            Self::Number(code) => *code == expected,
            Self::Text(code) => code.trim().parse::<i64>().ok() == Some(expected),
        }
    }
}

/// Transaction Search service names in `applicationInformation.applications[].name`.
const TSS_APPLICATION_AUTH: &str = "ics_auth";
const TSS_APPLICATION_BILL: &str = "ics_bill";
/// Transaction Search result codes: `reasonCode` 100 = success, `rCode` 1 = successful
/// (0 = declined, -1 = error).
const TSS_REASON_CODE_SUCCESS: i64 = 100;
const TSS_R_CODE_SUCCESS: i64 = 1;

impl ApplicationInformation {
    /// Transaction Search omits `applicationInformation.status` for an authorization
    /// that has not been captured. The response still proves the authorization when
    /// the request-level `reasonCode` is 100, the `ics_auth` service succeeded
    /// (`rCode` 1) and no `ics_bill` (capture) service ran. The services are looked up
    /// by name: their position in `applications[]` is not part of the contract.
    fn is_uncaptured_successful_authorization(&self) -> bool {
        let request_succeeded = self
            .reason_code
            .as_ref()
            .is_some_and(|code| code.is(TSS_REASON_CODE_SUCCESS));
        let auth_succeeded = self.applications.iter().flatten().any(|application| {
            application.name.as_deref() == Some(TSS_APPLICATION_AUTH)
                && application
                    .r_code
                    .as_ref()
                    .is_some_and(|code| code.is(TSS_R_CODE_SUCCESS))
        });
        // A capture that was attempted and declined (`rCode` 0 / -1) leaves the
        // authorization standing, so it must not suppress it. A capture with no `rCode`
        // yet is still in flight and does count.
        let capture_ran = self.applications.iter().flatten().any(|application| {
            application.name.as_deref() == Some(TSS_APPLICATION_BILL)
                && application
                    .r_code
                    .as_ref()
                    .is_none_or(|code| code.is(TSS_R_CODE_SUCCESS))
        });
        request_succeeded && auth_succeeded && !capture_ran
    }
}

impl<F> TryFrom<ResponseRouterData<CybersourceTransactionResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<CybersourceTransactionResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // One reference id on every path: the merchant reference Transaction Search
        // echoes back, falling back to the transaction id when it carries none.
        let connector_response_reference_id = item
            .response
            .client_reference_information
            .as_ref()
            .and_then(|cref| cref.code.clone())
            .or_else(|| Some(item.response.id.clone()));
        match item.response.application_information.status.clone() {
            Some(status) => {
                let status = map_cybersource_attempt_status(
                    status,
                    item.router_data.request.is_auto_capture(),
                );
                let incremental_authorization_allowed =
                    Some(status == common_enums::AttemptStatus::Authorized);
                let risk_info: Option<ClientRiskInformation> = None;
                if domain_types::utils::is_payment_failure(status) {
                    Ok(Self {
                        response: Err(get_error_response(
                            &item.response.error_information,
                            &item.response.processor_information,
                            &risk_info,
                            Some(status),
                            item.http_code,
                            item.response.id.clone(),
                        )),
                        resource_common_data: PaymentFlowData {
                            status: common_enums::AttemptStatus::Failure,
                            ..item.router_data.resource_common_data
                        },
                        ..item.router_data
                    })
                } else {
                    Ok(Self {
                        resource_common_data: PaymentFlowData {
                            status,
                            ..item.router_data.resource_common_data
                        },
                        response: Ok(PaymentsResponseData::TransactionResponse {
                            resource_id: ResponseId::ConnectorTransactionId(
                                item.response.id.clone(),
                            ),
                            redirection_data: None,
                            mandate_reference: None,
                            connector_metadata: None,
                            network_txn_id: None,
                            network_txn_link_id: None,
                            connector_response_reference_id,
                            incremental_authorization_allowed,
                            status_code: item.http_code,
                            splits: None,
                            payment_account_reference: None,
                        }),
                        ..item.router_data
                    })
                }
            }
            None => {
                // No `applicationInformation.status`: only a response that itself
                // proves the authorization is given a status. Anything else is
                // inconclusive and keeps the status the request came in with, as
                // Hyperswitch does; `Unspecified` is never reported from here.
                let status = if item
                    .response
                    .application_information
                    .is_uncaptured_successful_authorization()
                {
                    common_enums::AttemptStatus::Authorized
                } else {
                    match item.router_data.resource_common_data.status {
                        // the gRPC surface seeds PSync with `Unknown`
                        common_enums::AttemptStatus::Unspecified
                        | common_enums::AttemptStatus::Unknown => {
                            common_enums::AttemptStatus::Pending
                        }
                        current_status => current_status,
                    }
                };
                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status,
                        ..item.router_data.resource_common_data
                    },
                    response: Ok(PaymentsResponseData::TransactionResponse {
                        resource_id: ResponseId::ConnectorTransactionId(item.response.id.clone()),
                        redirection_data: None,
                        mandate_reference: None,
                        connector_metadata: None,
                        network_txn_id: None,
                        network_txn_link_id: None,
                        connector_response_reference_id,
                        incremental_authorization_allowed: (status
                            == common_enums::AttemptStatus::Authorized)
                            .then_some(true),
                        status_code: item.http_code,
                        splits: None,
                        payment_account_reference: None,
                    }),
                    ..item.router_data
                })
            }
        }
    }
}
