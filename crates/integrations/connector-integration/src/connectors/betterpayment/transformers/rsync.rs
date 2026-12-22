use super::*;

#[derive(Debug, Deserialize, Serialize)]
#[serde(transparent)]
pub struct BetterpaymentRSyncResponse(pub Vec<BetterpaymentRefundResponse>);

impl BetterpaymentRSyncResponse {
    fn into_refund(
        self,
        refund_id: &str,
        http_code: u16,
    ) -> Result<BetterpaymentRefundResponse, error_stack::Report<errors::ConnectorError>> {
        self.0
            .into_iter()
            .find(|refund| refund.refund_id.as_deref() == Some(refund_id) && !refund_id.is_empty())
            .ok_or_else(|| {
                error_stack::report!(errors::ConnectorError::UnexpectedResponseError {
                    context: errors::ResponseTransformationErrorContext {
                        http_status_code: Some(http_code),
                        additional_context: Some(format!(
                            "Requested refund was absent from Betterpayment's refund list. Verify the connector refund ID. See {REFUND_DOC_URL}"
                        )),
                    },
                })
                .attach_printable("Requested refund was absent from Betterpayment's refund list")
            })
    }
}

impl TryFrom<ResponseRouterData<BetterpaymentRSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<BetterpaymentRSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;
        let refund = response.into_refund(&router_data.request.connector_refund_id, http_code)?;
        Self::try_from(ResponseRouterData {
            response: refund,
            router_data,
            http_code,
        })
    }
}
