use super::*;

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        BarclaycardRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for requests::BarclaycardVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        value: BarclaycardRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &value.router_data;
        let currency =
            router_data
                .request
                .currency
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: "currency",
                    context: Default::default(),
                })?;
        let amount =
            BarclaycardAmountConvertor::convert(router_data.request.money.as_ref().ok_or(
                IntegrationError::MissingRequiredField {
                    field_name: "amount",
                    context: Default::default(),
                },
            )?)?;

        let merchant_defined_information =
            router_data.request.metadata.clone().map(|metadata| {
                utils::convert_metadata_to_merchant_defined_info(metadata.expose())
            });

        Ok(Self {
            client_reference_information: requests::ClientReferenceInformation {
                code: Some(
                    router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                ),
            },
            reversal_information: requests::ReversalInformation {
                amount_details: requests::Amount {
                    total_amount: amount,
                    currency,
                },
                reason: router_data.request.cancellation_reason.clone().ok_or(
                    IntegrationError::MissingRequiredField {
                        field_name: "cancellation_reason",
                        context: Default::default(),
                    },
                )?,
            },
            merchant_defined_information,
        })
    }
}

impl TryFrom<ResponseRouterData<responses::BarclaycardPaymentsResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<responses::BarclaycardPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Ok(transform_payment_response(item, false))
    }
}
