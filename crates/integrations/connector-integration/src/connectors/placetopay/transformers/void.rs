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

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    connector: Placetopay<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Placetopay),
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
        response: PlacetopayPaymentsResponse,
        source: |_, _, response, _| Ok(response.status.status.clone()),
    },
}
