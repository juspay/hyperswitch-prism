use super::*;

pub const REFUND_DOC_URL: &str =
    "https://docs.betterpayment.de/docs/api-reference/api-reference-refund-api";

#[derive(Debug, Serialize)]
pub struct BetterpaymentRefundRequest {
    pub transaction_id: String,
    pub amount: StringMajorUnit,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        BetterpaymentRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for BetterpaymentRefundRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: BetterpaymentRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let amount = utils::convert_amount(
            item.connector.amount_converter,
            &item.router_data.request.refund_money,
        )
        .change_context(errors::IntegrationError::AmountConversionFailed {
            context: integration_error_context(
                REFUND_DOC_URL,
                "Provide a valid refund amount in minor units and its currency.",
                "Betterpayment expects the refund amount in major units.",
            ),
        })?;

        Ok(Self {
            transaction_id: item.router_data.request.connector_transaction_id.clone(),
            amount,
        })
    }
}

domain_types::impl_refund_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: super::super::Betterpayment<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Betterpayment),
    flow: Refund,
    source: BetterpaymentRefundStatus,
    mapping: |_status| {
        BetterpaymentRefundStatus::Started => non_terminal(Pending),
        BetterpaymentRefundStatus::Successful => success(Success),
        BetterpaymentRefundStatus::Error => failure(Failure),
        BetterpaymentRefundStatus::Unknown => non_terminal(Pending),
    },
    runtime: {
        request: RefundsData,
        response: BetterpaymentRefundResponse,
        source: |_resource_common_data, _request, response, _http_status_code| { Ok(response.status) },
    },
}
