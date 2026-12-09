use super::*;

const REVERSE: &str = "reverse";

// REFUND :
#[derive(Default, Debug, Serialize)]
pub struct ForteRefundRequest {
    action: String,
    authorization_amount: FloatMajorUnit,
    original_transaction_id: String,
    authorization_code: String,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ForteRouterData<RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>, T>,
    > for ForteRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: ForteRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let trn_id = match item
            .router_data
            .request
            .connector_feature_data
            .clone()
            .expose_option()
        {
            Some(metadata) => metadata.as_str().map(|id| id.to_string()),
            None => None,
        }
        .ok_or(HsInterfacesConnectorRequestError::NoConnectorMetaData {
            context: Default::default(),
        })?;
        let connector_auth_id: ForteMeta = ForteMeta::try_from(
            &item
                .router_data
                .request
                .connector_feature_data
                .as_ref()
                .map(|s| s.peek().clone()),
        )?;
        let auth_code = connector_auth_id.auth_id;
        let authorization_amount = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.refund_money)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: Default::default(),
            })?;
        Ok(Self {
            action: REVERSE.to_string(),
            authorization_amount,
            original_transaction_id: trn_id,
            authorization_code: auth_code,
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct RefundResponse {
    pub transaction_id: String,
    pub original_transaction_id: String,
    pub action: String,
    pub authorization_amount: Option<FloatMajorUnit>,
    pub authorization_code: String,
    pub response: ResponseStatus,
}

impl<F> TryFrom<ResponseRouterData<RefundResponse, Self>>
    for RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(item: ResponseRouterData<RefundResponse, Self>) -> Result<Self, Self::Error> {
        Ok(Self {
            resource_common_data: RefundFlowData {
                status: enums::RefundStatus::from(item.response.response.response_code.clone()),
                ..item.router_data.resource_common_data
            },
            response: Ok(RefundsResponseData {
                connector_refund_id: item.response.transaction_id,
                refund_status: enums::RefundStatus::from(item.response.response.response_code),
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
}
