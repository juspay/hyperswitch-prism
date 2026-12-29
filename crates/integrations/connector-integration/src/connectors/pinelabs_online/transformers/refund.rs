use super::*;

// ========== Refund Request ==========

#[derive(Debug, Serialize)]
pub struct PinelabsOnlineRefundRequest {
    pub merchant_order_reference: String,
    pub order_amount: PaymentAmount,
}

// ========== TryFrom: Refund Request ==========

impl<T: PaymentMethodDataTypes + Debug + Send + Sync + 'static + Serialize>
    TryFrom<
        PinelabsOnlineRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for PinelabsOnlineRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: PinelabsOnlineRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let amount = item.router_data.request.refund_money.amount().0;
        let currency = item.router_data.request.currency.to_string();

        Ok(Self {
            // Use the original payment's connector transaction ID as the merchant order reference.
            // `connector_transaction_id` is the order_id returned by PineLabs for the original
            // payment, which is required to associate the refund with the correct order.
            merchant_order_reference: item.router_data.request.connector_transaction_id.clone(),
            order_amount: PaymentAmount {
                value: amount,
                currency,
            },
        })
    }
}

// ========== TryFrom: Refund Response ==========

impl<F> TryFrom<ResponseRouterData<PinelabsOnlineRefundResponse, Self>>
    for RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PinelabsOnlineRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        match item.response {
            PinelabsOnlineRefundResponse::Success(response) => {
                let status_str = response.data.status.as_deref().unwrap_or("PENDING");
                let refund_status = get_refund_status(status_str);

                let connector_refund_id = response.data.order_id;

                let response = Ok(RefundsResponseData {
                    connector_refund_id: connector_refund_id.unwrap_or_default(),
                    refund_status,
                    status_code: item.http_code,
                    acquirer_reference_number: None,
                });

                Ok(Self {
                    response,
                    ..item.router_data
                })
            }
            PinelabsOnlineRefundResponse::Error(error) => {
                let response = Err(ErrorResponse {
                    status_code: item.http_code,
                    code: error.code.unwrap_or_else(|| "UNKNOWN".to_string()),
                    message: error.message.unwrap_or_else(|| "Unknown error".to_string()),
                    reason: None,
                    attempt_status: None,
                    connector_transaction_id: None,
                    network_advice_code: None,
                    network_decline_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                });

                Ok(Self {
                    response,
                    ..item.router_data
                })
            }
        }
    }
}
