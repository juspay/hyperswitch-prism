use super::*;

// Refund request
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PayloadRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for PayloadRefundRequest
{
    type Error = Error;

    fn try_from(
        item: PayloadRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let connector_transaction_id = router_data.request.connector_transaction_id.clone();

        // Convert amount using PayloadAmountConvertor
        let amount = PayloadAmountConvertor::convert(&router_data.request.refund_money)?;

        Ok(Self {
            transaction_type: requests::TransactionTypes::Refund,
            amount,
            ledger: vec![requests::PayloadRefundLedgerEntry {
                assoc_transaction_id: connector_transaction_id,
            }],
        })
    }
}

domain_types::impl_refund_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Payload<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Payload),
    flow: Refund,
    source: responses::RefundStatus,
    mapping: |_status| {
        responses::RefundStatus::Declined => failure(Failure),
        responses::RefundStatus::Processed => success(Success),
        responses::RefundStatus::Processing => non_terminal(Pending),
        responses::RefundStatus::Rejected => failure(Failure),
    },
    runtime: {
        request: RefundsData,
        response: PayloadRefundResponse,
        source: |_resource_common_data, _request, response, _http_status_code| {
            Ok(response.status)
        },
    },
}

// Refund response
impl TryFrom<ResponseRouterData<PayloadRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = ResponseError;

    fn try_from(
        item: ResponseRouterData<PayloadRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: item.response.transaction_id.to_string(),
                refund_status: enums::RefundStatus::from(item.response.status),
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
}
