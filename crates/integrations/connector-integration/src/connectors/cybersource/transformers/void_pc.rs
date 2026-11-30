use crate::{connectors::cybersource::CybersourceRouterData, types::ResponseRouterData};
use domain_types::{
    connector_flow::VoidPC,
    connector_types::{PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData},
    errors::{ConnectorError, IntegrationError},
    payment_method_data::PaymentMethodDataTypes,
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use serde::Serialize;

use super::*;

// VoidPC (post-capture void) request — used with PaymentsCancelPostCaptureData.
//
// This targets the CyberSource capture-void endpoint:
//   POST /pts/v2/captures/{capture_id}/voids
//
// This is distinct from the authorization-reversal endpoint
// (/pts/v2/payments/{id}/reversals) which requires reversalInformation.amountDetails.
// The capture-void endpoint requires only clientReferenceInformation.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceVoidPCRequest {
    client_reference_information: ClientReferenceInformation,
    #[serde(skip_serializing_if = "Option::is_none")]
    order_information: Option<OrderInformation>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        CybersourceRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for CybersourceVoidPCRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        value: CybersourceRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let order_information = value
            .router_data
            .request
            .money
            .as_ref()
            .map(|amount| {
                let total_amount = value
                    .connector
                    .amount_converter
                    .convert(amount)
                    .change_context(IntegrationError::AmountConversionFailed {
                        context: Default::default(),
                    })?;
                Ok::<_, Self::Error>(OrderInformation {
                    amount_details: Amount {
                        total_amount,
                        currency: amount.currency(),
                        discount_amount: None,
                        duty_amount: None,
                        freight_amount: None,
                        tax_amount: None,
                    },
                })
            })
            .transpose()?;
        Ok(Self {
            order_information,
            client_reference_information: ClientReferenceInformation {
                code: Some(
                    value
                        .router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                ),
            },
        })
    }
}

fn map_cybersource_void_pc_status(
    status: CybersourcePaymentStatus,
) -> common_enums::PostCaptureVoidStatus {
    match status {
        CybersourcePaymentStatus::Voided
        | CybersourcePaymentStatus::Reversed
        | CybersourcePaymentStatus::Cancelled => common_enums::PostCaptureVoidStatus::Succeeded,
        CybersourcePaymentStatus::Failed
        | CybersourcePaymentStatus::Declined
        | CybersourcePaymentStatus::AuthorizedRiskDeclined
        | CybersourcePaymentStatus::Rejected
        | CybersourcePaymentStatus::InvalidRequest
        | CybersourcePaymentStatus::ServerError => common_enums::PostCaptureVoidStatus::Failed,
        CybersourcePaymentStatus::Authorized
        | CybersourcePaymentStatus::Succeeded
        | CybersourcePaymentStatus::Transmitted
        | CybersourcePaymentStatus::Pending
        | CybersourcePaymentStatus::Challenge
        | CybersourcePaymentStatus::AuthorizedPendingReview
        | CybersourcePaymentStatus::PendingAuthentication
        | CybersourcePaymentStatus::PendingReview
        | CybersourcePaymentStatus::Accepted
        | CybersourcePaymentStatus::StatusNotReceived
        | CybersourcePaymentStatus::PartialAuthorized
        | CybersourcePaymentStatus::Unknown => common_enums::PostCaptureVoidStatus::Pending,
    }
}

impl<F> TryFrom<ResponseRouterData<CybersourcePaymentsResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<CybersourcePaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let post_capture_void_status = map_cybersource_void_pc_status(
            item.response
                .status
                .clone()
                .unwrap_or(CybersourcePaymentStatus::StatusNotReceived),
        );
        let response = if post_capture_void_status.is_post_capture_void_failure() {
            Err(get_error_response(
                &item.response.error_information,
                &item.response.processor_information,
                &item.response.risk_information,
                None,
                item.http_code,
                item.response.id.clone(),
            ))
        } else {
            Ok(PaymentsResponseData::PostCaptureVoidResponse {
                post_capture_void_status,
                connector_reference_id: Some(item.response.id.clone()),
                status_code: item.http_code,
            })
        };
        Ok(Self {
            response,
            ..item.router_data
        })
    }
}
