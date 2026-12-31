use super::*;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacetopayPsyncRequest {
    auth: PlacetopayAuth,
    internal_reference: u64,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PlacetopayRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for PlacetopayPsyncRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: PlacetopayRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = PlacetopayAuth::try_from(&item.router_data.connector_config)?;

        let internal_reference = item
            .router_data
            .request
            .get_connector_transaction_id()?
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

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    connector: Placetopay<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Placetopay),
    flow: PSync,
    source: PlacetopayTransactionStatus,
    mapping: |_status| {
        PlacetopayTransactionStatus::Approved | PlacetopayTransactionStatus::Ok => success(Charged),
        PlacetopayTransactionStatus::Failed
        | PlacetopayTransactionStatus::Rejected
        | PlacetopayTransactionStatus::Error => failure(Failure),
        PlacetopayTransactionStatus::Pending
        | PlacetopayTransactionStatus::PendingValidation
        | PlacetopayTransactionStatus::PendingProcess => non_terminal(Pending),
    },
    runtime: {
        request: PaymentsSyncData,
        response: PlacetopayPaymentsResponse,
        source: |_common_data, _request, response, _http_code| { Ok(response.status.status.clone()) },
    },
}
