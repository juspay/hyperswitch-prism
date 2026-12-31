use super::*;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacetopayRsyncRequest {
    auth: PlacetopayAuth,
    internal_reference: u64,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PlacetopayRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for PlacetopayRsyncRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: PlacetopayRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = PlacetopayAuth::try_from(&item.router_data.connector_config)?;
        let internal_reference = item
            .router_data
            .request
            .connector_transaction_id
            .parse::<u64>()
            .change_context(IntegrationError::RequestEncodingFailed {
                context: Default::default(),
            })?;
        Ok(Self {
            auth,
            internal_reference,
        })
    }
}

impl<F> TryFrom<ResponseRouterData<PlacetopayRefundResponse, Self>>
    for RouterDataV2<F, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PlacetopayRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: item.response.internal_reference.to_string(),
                refund_status: common_enums::RefundStatus::from(item.response.status.status),
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
}

domain_types::impl_refund_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    connector: Placetopay<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Placetopay),
    flow: RSync,
    source: PlacetopayRefundStatus,
    mapping: |_status| {
        PlacetopayRefundStatus::Ok | PlacetopayRefundStatus::Approved | PlacetopayRefundStatus::Refunded => success(Success),
        PlacetopayRefundStatus::Failed | PlacetopayRefundStatus::Rejected | PlacetopayRefundStatus::Error => failure(Failure),
        PlacetopayRefundStatus::Pending | PlacetopayRefundStatus::PendingProcess | PlacetopayRefundStatus::PendingValidation => non_terminal(Pending),
    },
    runtime: {
        request: RefundSyncData,
        response: PlacetopayRefundResponse,
        source: |_resource_common_data, _request, response, _http_status_code| {
            Ok(response.status.status.clone())
        },
    },
}
