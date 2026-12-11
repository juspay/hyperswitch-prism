use super::*;

// ============================================================================
// Refund — V3 POST /pg/orders/:orderid/refunds
// ============================================================================

/// Cashfree V3 refund create request body — `CashfreeV2RefundReq`
#[derive(Debug, Serialize)]
pub struct CashfreeRefundRequest {
    pub refund_id: String,
    pub refund_amount: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refund_note: Option<String>,
}

// TryFrom for macro-generated CashfreeRouterData → CashfreeRefundRequest
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        crate::connectors::cashfree::CashfreeRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for CashfreeRefundRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        wrapper: crate::connectors::cashfree::CashfreeRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &wrapper.router_data;
        let converter = common_utils::types::FloatMajorUnitForConnector;
        let amount = converter
            .convert(&router_data.request.refund_money)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Failed to convert refund amount to major unit for Cashfree API"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })?;
        let refund_amount = format!("{:.2}", amount.0);

        Ok(Self {
            refund_id: router_data.request.refund_id.clone(),
            refund_amount,
            refund_note: router_data.request.reason.clone(),
        })
    }
}

// TryFrom for CashfreeRefundResponse → RouterDataV2 (response parsing)
impl TryFrom<ResponseRouterData<CashfreeRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<CashfreeRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let router_data = item.router_data;

        let refund_status = map_refund_status(&response.refund_status);

        Ok(Self {
            response: Ok(RefundsResponseData {
                // Use merchant refund_id (not cf_refund_id) as connector_refund_id
                // because the RSync URL uses this value: pg/orders/{order_id}/refunds/{refund_id}
                // and Cashfree expects the merchant-provided refund_id in the URL
                connector_refund_id: response.refund_id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            resource_common_data: RefundFlowData {
                status: refund_status,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}
