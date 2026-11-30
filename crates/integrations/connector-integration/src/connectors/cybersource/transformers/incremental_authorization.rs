use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    types::StringMajorUnit,
};

use crate::{connectors::cybersource::CybersourceRouterData, types::ResponseRouterData};
use domain_types::{
    connector_flow::IncrementalAuthorization,
    connector_types::{
        PaymentFlowData, PaymentsIncrementalAuthorizationData, PaymentsResponseData,
    },
    errors::{ConnectorError, IntegrationError},
    payment_method_data::PaymentMethodDataTypes,
    router_data::ErrorResponse,
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use serde::{Deserialize, Serialize};

use super::*;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderInformationIncrementalAuthorization {
    amount_details: AdditionalAmount,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdditionalAmount {
    additional_amount: StringMajorUnit,
    currency: String,
}

// CyberSource's PATCH /pts/v2/payments/{id} endpoint rejects requests that include
// `clientReferenceInformation` at the top level (400: "One or more fields in the
// request contains invalid data"). The merchant reference from the parent payment
// is preserved by CyberSource and echoed back in the incremental auth response.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourcePaymentsIncrementalAuthorizationRequest {
    processing_information: ProcessingInformation,
    order_information: OrderInformationIncrementalAuthorization,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AuthorizationStatus {
    Success,
    Failure,
    Processing,
    Unresolved,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CybersourceIncrementalAuthorizationStatus {
    Authorized,
    Declined,
    AuthorizedPendingReview,
}
impl From<CybersourceIncrementalAuthorizationStatus> for AuthorizationStatus {
    fn from(item: CybersourceIncrementalAuthorizationStatus) -> Self {
        match item {
            CybersourceIncrementalAuthorizationStatus::Authorized => Self::Success,
            CybersourceIncrementalAuthorizationStatus::AuthorizedPendingReview => Self::Processing,
            CybersourceIncrementalAuthorizationStatus::Declined => Self::Failure,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourcePaymentsIncrementalAuthorizationResponse {
    pub id: String,
    pub status: CybersourceIncrementalAuthorizationStatus,
    pub client_reference_information: Option<ClientReferenceInformation>,
    pub error_information: Option<CybersourceErrorInformation>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        CybersourceRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for CybersourcePaymentsIncrementalAuthorizationRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: CybersourceRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;

        // Convert the incremental (additional) amount to the connector's expected
        // StringMajorUnit format (e.g. "10.00").
        let additional_amount = item
            .connector
            .amount_converter
            .convert(&request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })
            .attach_printable(
                "Failed to convert additional_amount for CyberSource incremental authorization",
            )?;

        // storedCredentialUsed=true is set unconditionally for both sandbox and production:
        // incremental authorization only applies to an already-authorized (stored-credential)
        // payment, so the flag is always true here. This mirrors the hyperswitch reference
        // implementation, which has been production-validated.
        let processing_information = ProcessingInformation {
            action_list: None,
            action_token_types: None,
            authorization_options: Some(CybersourceAuthorizationOptions {
                initiator: Some(CybersourcePaymentInitiator {
                    initiator_type: None,
                    credential_stored_on_file: None,
                    stored_credential_used: Some(true),
                }),
                merchant_initiated_transaction: None,
                ignore_avs_result: None,
                ignore_cv_result: None,
            }),
            commerce_indicator: Some(CybersourceCommerceIndicator::Internet.to_string()),
            capture: None,
            capture_options: None,
            payment_solution: None,
            bank_transfer_options: None,
            purchase_level: None,
        };

        let order_information = OrderInformationIncrementalAuthorization {
            amount_details: AdditionalAmount {
                additional_amount,
                currency: request.currency.to_string(),
            },
        };

        Ok(Self {
            processing_information,
            order_information,
        })
    }
}

// Map the CyberSource incremental authorization response into RouterDataV2.
// On success, CyberSource returns HTTP 201 with a status of "AUTHORIZED" /
// "AUTHORIZED_PENDING_REVIEW" / "DECLINED". We mirror this into
// common_enums::AuthorizationStatus and preserve the `id` as the
// connector_authorization_id.
impl TryFrom<ResponseRouterData<CybersourcePaymentsIncrementalAuthorizationResponse, Self>>
    for RouterDataV2<
        IncrementalAuthorization,
        PaymentFlowData,
        PaymentsIncrementalAuthorizationData,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<CybersourcePaymentsIncrementalAuthorizationResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let http_code = item.http_code;

        // If the connector returned error_information, surface it as a failure response.
        if let Some(error_info) = response.error_information.as_ref() {
            let detailed_error_info = error_info.details.as_ref().map(|details| {
                details
                    .iter()
                    .map(|det| format!("{} : {}", det.field, det.reason))
                    .collect::<Vec<_>>()
                    .join(", ")
            });
            let reason = get_error_reason(error_info.message.clone(), detailed_error_info, None);
            return Ok(Self {
                response: Err(ErrorResponse {
                    status_code: http_code,
                    code: error_info
                        .reason
                        .clone()
                        .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                    message: error_info
                        .message
                        .clone()
                        .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                    reason,
                    attempt_status: None,
                    connector_transaction_id: Some(response.id.clone()),
                    network_advice_code: None,
                    network_decline_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..item.router_data
            });
        }

        // Map CyberSource's incremental-authorization status to common_enums::AuthorizationStatus.
        // Match is exhaustive on purpose — any new status variant added upstream will fail to
        // compile here so it cannot be silently ignored.
        let authorization_status: common_enums::AuthorizationStatus = match response.status {
            CybersourceIncrementalAuthorizationStatus::Authorized => {
                common_enums::AuthorizationStatus::Success
            }
            CybersourceIncrementalAuthorizationStatus::AuthorizedPendingReview => {
                common_enums::AuthorizationStatus::Processing
            }
            CybersourceIncrementalAuthorizationStatus::Declined => {
                common_enums::AuthorizationStatus::Failure
            }
        };

        Ok(Self {
            response: Ok(PaymentsResponseData::IncrementalAuthorizationResponse {
                status: authorization_status,
                connector_authorization_id: Some(response.id),
                status_code: http_code,
            }),
            ..item.router_data
        })
    }
}
