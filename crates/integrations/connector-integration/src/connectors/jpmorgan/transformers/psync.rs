use super::*;

impl<F> TryFrom<ResponseRouterData<responses::JpmorganPSyncResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = ResponseError;
    fn try_from(
        item: ResponseRouterData<responses::JpmorganPSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let resource = requests::JpmorganSyncResource::from_request(&item.router_data.request)
            .change_context(requests::JpmorganSyncResource::response_context(
                item.http_code,
            ))?;
        let (amount_captured, amount_capturable, amount_authorized) = match &item.response {
            responses::JpmorganPSyncResponse::Payment(payment) => {
                get_partial_authorization_amounts(
                    payment,
                    item.router_data.request.capture_method,
                    payment.partial_authorization,
                    item.router_data.request.money.currency(),
                    item.http_code,
                )?
            }
            responses::JpmorganPSyncResponse::Verification(_) => (None, None, None),
        };
        let connector_response = match &item.response {
            responses::JpmorganPSyncResponse::Payment(payment) => {
                payment.payment_method_type.as_ref().and_then(|method| {
                    method.connector_response(
                        item.router_data.resource_common_data.payment_method_type,
                    )
                })
            }
            responses::JpmorganPSyncResponse::Verification(verification) => verification
                .payment_method_type
                .connector_response(item.router_data.resource_common_data.payment_method_type),
        };
        let (status, response) = match (resource, item.response) {
            (
                requests::JpmorganSyncResource::Payment(_),
                responses::JpmorganPSyncResponse::Payment(payment),
            ) => {
                let payment = *payment;
                let status = AttemptStatus::try_from(&payment)?;
                let response = build_payments_response_result(&payment, item.http_code, status)?;
                (status, response)
            }
            (
                requests::JpmorganSyncResource::Verification(id),
                responses::JpmorganPSyncResponse::Verification(verification),
            ) => {
                let verification = *verification;
                if verification.transaction_id != id {
                    return Err(requests::JpmorganSyncResource::response_error(
                        item.http_code,
                    ));
                }
                let status = verification.status(item.http_code)?;
                (status, verification.into_payment_response(item.http_code)?)
            }
            _ => {
                return Err(requests::JpmorganSyncResource::response_error(
                    item.http_code,
                ));
            }
        };

        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                connector_response,
                captured_money: amount_captured,
                capturable_money: amount_capturable,
                authorized_money: amount_authorized,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
