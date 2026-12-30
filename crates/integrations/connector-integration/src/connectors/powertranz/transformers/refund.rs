use super::*;

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct PowertranzRefundRequest {
    #[serde(flatten)]
    pub base: PowertranzBaseRequest,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PowertranzRouterData<
            RouterDataV2<
                domain_types::connector_flow::Refund,
                RefundFlowData,
                RefundsData,
                RefundsResponseData,
            >,
            T,
        >,
    > for PowertranzRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: PowertranzRouterData<
            RouterDataV2<
                domain_types::connector_flow::Refund,
                RefundFlowData,
                RefundsData,
                RefundsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let request_data = &item.router_data.request;
        let amount = item
            .connector
            .amount_converter
            .convert(&request_data.refund_money)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: Default::default(),
            })?;

        Ok(Self {
            base: PowertranzBaseRequest {
                transaction_identifier: request_data.connector_transaction_id.clone(),
                total_amount: Some(amount),
                refund: Some(true),
            },
        })
    }
}

impl<F> TryFrom<ResponseRouterData<PowertranzRefundResponse, Self>>
    for RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PowertranzRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;
        // Determine approval status: use approved field if present, otherwise check ISO code
        let is_approved = response
            .approved
            .unwrap_or_else(|| ISO_SUCCESS_CODES.contains(&response.iso_response_code.as_str()));
        let refund_status = if is_approved {
            enums::RefundStatus::Success
        } else {
            enums::RefundStatus::Failure
        };

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: response.transaction_identifier.clone(),
                refund_status,
                status_code: http_code,
                acquirer_reference_number: None,
            }),
            ..router_data
        })
    }
}
