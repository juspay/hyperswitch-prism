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

impl TryFrom<ResponseRouterData<PlacetopayVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PlacetopayVoidResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let error_code = item.response.0.status.reason.clone();
        let error_message = item.response.0.status.message.clone();
        let transaction_id = item.response.0.internal_reference;
        let mut result = Self::try_from(ResponseRouterData {
            response: item.response.0,
            router_data: item.router_data,
            http_code: item.http_code,
        })?;
        if result.resource_common_data.status == common_enums::AttemptStatus::Charged {
            let status = common_enums::AttemptStatus::VoidFailed;
            result.resource_common_data.status = status;
            result.response = Err(ErrorResponse {
                code: error_code
                    .clone()
                    .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string()),
                message: error_message
                    .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string()),
                reason: error_code,
                connector_transaction_id: Some(transaction_id.to_string()),
                status_code: item.http_code,
                attempt_status: Some(domain_types::router_data::FlowStatus::Payment(status)),
                ..Default::default()
            });
        }
        Ok(result)
    }
}
