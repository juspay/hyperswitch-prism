use super::*;

pub type PaydotcomVoidResponse = PaydotcomPaymentsResponse;

impl TryFrom<ResponseRouterData<PaydotcomPaymentsResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PaydotcomPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let status = item.response.attempt_status();
        let response = match status {
            AttemptStatus::Failure => Err(item.response.in_band_error(item.http_code, status)),
            _ => Ok(item.response.transaction_response(item.http_code)),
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

/// `cancel` exists only on Holds; Pay.com has no charge-void (that is a Refund).
pub fn hold_cancel_path(
    connector_transaction_id: &str,
) -> Result<String, error_stack::Report<IntegrationError>> {
    if connector_transaction_id.starts_with(HOLD_ID_PREFIX) {
        Ok(format!("/v1/holds/{connector_transaction_id}/cancel"))
    } else {
        Err(error_stack::report!(IntegrationError::NotImplemented(
            "Voiding a captured Pay.com Charge".to_string(),
            IntegrationErrorContext {
                additional_context: Some(format!(
                    "Only a Hold (^hld_) can be cancelled; got `{connector_transaction_id}`"
                )),
                suggested_action: Some("Refund the charge instead of voiding it".to_string()),
                doc_url: None,
            },
        )))
    }
}
