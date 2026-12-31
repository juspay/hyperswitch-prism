use crate::connectors::noon::Noon;

use super::*;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        NoonRouterData<RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>, T>,
    > for NoonPaymentsActionRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        data: NoonRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let item = &data.router_data;
        let refund_amount = data
            .connector
            .amount_converter
            .convert(&data.router_data.request.refund_money);
        let order = NoonActionOrder {
            id: item.request.connector_transaction_id.clone(),
        };
        let transaction = NoonActionTransaction {
            amount: refund_amount.change_context(IntegrationError::RequestEncodingFailed {
                context: Default::default(),
            })?,
            currency: item.request.refund_money.currency(),
            transaction_reference: Some(item.request.refund_id.clone()),
        };
        Ok(Self {
            api_operation: NoonApiOperations::Refund,
            order,
            transaction,
        })
    }
}

#[derive(Default, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonPaymentsTransactionResponse {
    id: String,
    status: RefundStatus,
}

#[derive(Default, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonRefundResponseResult {
    transaction: NoonPaymentsTransactionResponse,
}

#[derive(Default, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefundResponse {
    result: NoonRefundResponseResult,
    result_code: u32,
    class_description: Option<String>,
    message: String,
    raw_external_message: Option<String>,
}

impl<F> TryFrom<ResponseRouterData<RefundResponse, Self>>
    for RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<RefundResponse, Self>) -> Result<Self, Self::Error> {
        let response = &item.response;
        let refund_status =
            enums::RefundStatus::from(response.result.transaction.status.to_owned());
        let response = if utils::is_refund_failure(refund_status) {
            Err(ErrorResponse {
                status_code: item.http_code,
                code: response.result_code.to_string(),
                message: response.message.clone(),
                reason: Some(response.message.clone()),
                attempt_status: None,
                connector_transaction_id: Some(response.result.transaction.id.clone()),
                network_advice_code: None,
                network_decline_code: None,
                network_error_message: response.raw_external_message.clone(),
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        } else {
            Ok(RefundsResponseData {
                connector_refund_id: item.response.result.transaction.id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            })
        };
        Ok(Self {
            response,
            ..item.router_data
        })
    }
}

domain_types::impl_refund_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Noon<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(ConnectorEnum::Noon),
    flow: Refund,
    source: RefundStatus,
    mapping: |_status| {
        RefundStatus::Success => success(Success),
        RefundStatus::Failed | RefundStatus::Failure => failure(Failure),
        RefundStatus::Pending | RefundStatus::Unknown => non_terminal(Pending),
    },
    runtime: {
        request: RefundsData,
        response: RefundResponse,
        source: |_resource_common_data, _request, response, _http_status_code| {
            Ok(response.result.transaction.status.clone())
        },
    },
}
