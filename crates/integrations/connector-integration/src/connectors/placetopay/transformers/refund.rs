use domain_types::connector_flow::Refund;

use super::*;

// REFUND TYPES
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacetopayRefundRequest {
    auth: PlacetopayAuth,
    internal_reference: u64,
    action: PlacetopayNextAction,
    authorization: Option<Secret<String>>,
}

impl<F, T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PlacetopayRouterData<RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>, T>,
    > for PlacetopayRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: PlacetopayRouterData<
            RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        if item.router_data.request.refund_money.amount()
            == item.router_data.request.payment_money.amount()
        {
            let auth = PlacetopayAuth::try_from(&item.router_data.connector_config)?;

            let internal_reference = item
                .router_data
                .request
                .connector_transaction_id
                .parse::<u64>()
                .change_context(IntegrationError::RequestEncodingFailed {
                    context: Default::default(),
                })?;
            let action = PlacetopayNextAction::Reverse;
            let authorization = match item.router_data.request.connector_feature_data.clone() {
                Some(metadata) => metadata.expose().as_str().map(|auth| auth.to_string()),
                None => None,
            };
            Ok(Self {
                auth,
                internal_reference,
                action,
                authorization: authorization.map(Secret::new),
            })
        } else {
            Err(IntegrationError::NotSupported {
                message: "Partial Refund".to_string(),
                connector: "placetopay",
                context: Default::default(),
            }
            .into())
        }
    }
}

impl<F> TryFrom<ResponseRouterData<PlacetopayRefundResponse, Self>>
    for RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>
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
    flow: Refund,
    source: PlacetopayRefundStatus,
    mapping: |_status| {
        PlacetopayRefundStatus::Ok | PlacetopayRefundStatus::Approved | PlacetopayRefundStatus::Refunded => success(Success),
        PlacetopayRefundStatus::Failed | PlacetopayRefundStatus::Rejected | PlacetopayRefundStatus::Error => failure(Failure),
        PlacetopayRefundStatus::Pending | PlacetopayRefundStatus::PendingProcess | PlacetopayRefundStatus::PendingValidation => non_terminal(Pending),
    },
    runtime: {
        request: RefundsData,
        response: PlacetopayRefundResponse,
        source: |_resource_common_data, _request, response, _http_status_code| {
            Ok(response.status.status.clone())
        },
    },
}
