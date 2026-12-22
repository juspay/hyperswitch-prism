use super::*;

/// Path key for RSync's `GET payment/v1/order/getbyreference/{reference}`: the payment's
/// merchant reference (`order.reference`). Hyperswitch sends it as `connector_order_id`;
/// gRPC/SDK callers carry it back from Authorize via `connector_feature_data.order_reference`.
///
/// `request_reference_id` is the last fallback, and the reason refunds of payments created
/// before `connector_order_id` existed can still be synced: Authorize sets `order.reference`
/// from `connector_request_reference_id`, so it is the same value by construction.
/// The refund's own id is never a valid key (Noon answers 19001 for it).
pub fn get_refund_sync_order_reference(
    request: &RefundSyncData,
    request_reference_id: &str,
) -> Result<String, error_stack::Report<IntegrationError>> {
    request
        .connector_order_id
        .as_ref()
        .filter(|reference| !reference.is_empty())
        .cloned()
        .or_else(|| {
            request.connector_feature_data.as_ref().and_then(|data| {
                serde_json::from_value::<NoonConnectorMetadata>(data.peek().clone())
                    .ok()
                    .map(|metadata| metadata.order_reference)
                    .filter(|reference| !reference.is_empty())
            })
        })
        .or_else(|| {
            Some(request_reference_id)
                .filter(|reference| !reference.is_empty())
                .map(str::to_owned)
        })
        .ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "connector_order_id",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Pass the payment's merchant reference (Noon order.reference) as \
                         connector_order_id, or pass back the connector_feature_data returned \
                         by Authorize (it carries order_reference)"
                            .to_string(),
                    ),
                    doc_url: Some(NOON_DOCS_URL.to_string()),
                    additional_context: Some(
                        "Noon looks refunds up through the payment order, not the refund id"
                            .to_string(),
                    ),
                },
            })
        })
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonRefundResponseTransactions {
    id: String,
    #[serde(rename = "type")]
    transaction_type: Option<NoonTransactionType>,
    status: RefundStatus,
    transaction_reference: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoonRefundSyncResponseResult {
    transactions: Vec<NoonRefundResponseTransactions>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefundSyncResponse {
    result: NoonRefundSyncResponseResult,
    result_code: Option<u32>,
    class_description: Option<String>,
    message: Option<String>,
}

impl<F> TryFrom<ResponseRouterData<RefundSyncResponse, Self>>
    for RouterDataV2<F, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<RefundSyncResponse, Self>) -> Result<Self, Self::Error> {
        // The order holds every transaction (SALE, CAPTURE, each REFUND). Select this refund:
        // by Noon's transaction id when known, else the REFUND whose transactionReference is
        // our merchant refund id. No match is an error -- never fall back to another element.
        let transactions = &item.response.result.transactions;
        let connector_refund_id = item.router_data.request.connector_refund_id.as_str();
        let merchant_refund_id = item
            .router_data
            .resource_common_data
            .connector_request_reference_id
            .as_str();
        let noon_transaction: &NoonRefundResponseTransactions = transactions
            .iter()
            .find(|transaction| {
                !connector_refund_id.is_empty() && transaction.id == connector_refund_id
            })
            .or_else(|| {
                transactions.iter().find(|transaction| {
                    matches!(
                        transaction.transaction_type,
                        Some(NoonTransactionType::Refund)
                    ) && transaction.transaction_reference.as_deref() == Some(merchant_refund_id)
                })
            })
            .ok_or(utils::response_handling_fail_for_connector(
                item.http_code,
                "noon",
            ))?;

        let refund_status = enums::RefundStatus::from(noon_transaction.status.to_owned());
        let response = if utils::is_refund_failure(refund_status) {
            let response = &item.response;
            let message = response
                .message
                .clone()
                .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string());
            Err(ErrorResponse {
                status_code: item.http_code,
                code: response
                    .result_code
                    .map(|code| code.to_string())
                    .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                message: message.clone(),
                reason: Some(message),
                attempt_status: None,
                connector_transaction_id: Some(noon_transaction.id.clone()),
                network_advice_code: None,
                network_decline_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        } else {
            Ok(RefundsResponseData {
                connector_refund_id: noon_transaction.id.to_owned(),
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
