use super::*;

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PlacetopayRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for PlacetopayNextActionRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: PlacetopayRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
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
        let action = PlacetopayNextAction::Void;
        Ok(Self {
            auth,
            internal_reference,
            action,
            authorization: None,
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(transparent)]
pub struct PlacetopayVoidResponse(PlacetopayPaymentsResponse);

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    connector: Placetopay<T>,
    flow: Void,
    source: PlacetopayTransactionStatus,
    mapping: |_status| {
        PlacetopayTransactionStatus::Approved | PlacetopayTransactionStatus::Ok => success(Voided),
        PlacetopayTransactionStatus::Failed
        | PlacetopayTransactionStatus::Rejected
        | PlacetopayTransactionStatus::Error => failure(Failure),
        PlacetopayTransactionStatus::Pending
        | PlacetopayTransactionStatus::PendingValidation
        | PlacetopayTransactionStatus::PendingProcess => non_terminal(Pending),
    },
    runtime: {
        request: PaymentVoidData,
        response: PlacetopayVoidResponse,
        source: |_common, _request, response, _http_code| Ok(response.0.status.status.clone()),
    },
}

impl TryFrom<ResponseRouterData<PlacetopayVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PlacetopayVoidResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let status = item.router_data.resource_common_data.status;
        let mut result = Self::try_from(ResponseRouterData {
            response: item.response.0,
            router_data: item.router_data,
            http_code: item.http_code,
        })?;
        result.resource_common_data.status = status;
        Ok(result)
    }
}
