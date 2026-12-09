use super::*;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum ImerchantsolutionsRefundSyncResponse {
    ImerchantsolutionsRsyncResponse(ImerchantsolutionsRsyncResponseData),
    ImerchantsolutionsWebhookResponse(Box<ImerchantsolutionsWebhookData>),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImerchantsolutionsRsyncResponseData {
    payment_id: String,
    psp_reference: String,
    merchant_reference: Option<String>,
    payment_amount: Option<MinorUnit>,
    total_captured: Option<MinorUnit>,
    total_refunded: Option<MinorUnit>,
    remaining_amount: Option<MinorUnit>,
    currency: Currency,
    status: ImerchantsolutionsRefundStatus,
    can_refund: bool,
    refunds: Vec<Refunds>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Refunds {
    psp_reference: String,
    amount: MinorUnit,
    currency: Currency,
    reason: Option<String>,
    created_at: Option<String>,
}

impl TryFrom<ResponseRouterData<ImerchantsolutionsRefundSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;
    fn try_from(
        item: ResponseRouterData<ImerchantsolutionsRefundSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;

        let connector_refund_id = router_data.request.connector_refund_id.clone();

        match response {
            ImerchantsolutionsRefundSyncResponse::ImerchantsolutionsRsyncResponse(response) => {
                let refund_status = response.status.clone().into();

                Ok(Self {
                    response: Ok(RefundsResponseData {
                        connector_refund_id,
                        refund_status,
                        status_code: http_code,
                        acquirer_reference_number: None,
                    }),
                    ..router_data
                })
            }
            ImerchantsolutionsRefundSyncResponse::ImerchantsolutionsWebhookResponse(response) => {
                let refund_status =
                    RefundStatus::try_from(response.status.clone()).map_err(|err| {
                        err.change_context(utils::response_handling_fail_for_connector(
                            http_code,
                            IMERCHANTSOLUTIONS,
                        ))
                        .attach_printable(format!("Invalid refund status: {:?}", response.status))
                    })?;

                if utils::is_refund_failure(refund_status) {
                    let error_response = Err(ErrorResponse {
                        status_code: http_code,
                        code: consts::NO_ERROR_CODE.to_string(),
                        message: response
                            .reason
                            .clone()
                            .unwrap_or_else(|| consts::NO_ERROR_MESSAGE.to_string()),
                        reason: response.reason,
                        attempt_status: None,
                        connector_transaction_id: response.original_reference,
                        network_advice_code: None,
                        network_decline_code: None,
                        network_error_message: None,
                        typed_connector_response: None,
                        raw_connector_response: None,
                        raw_connector_request: None,
                        typed_connector_request: None,
                    });

                    Ok(Self {
                        response: error_response,
                        ..router_data
                    })
                } else {
                    Ok(Self {
                        response: Ok(RefundsResponseData {
                            connector_refund_id,
                            refund_status,
                            status_code: http_code,
                            acquirer_reference_number: None,
                        }),
                        ..router_data
                    })
                }
            }
        }
    }
}
