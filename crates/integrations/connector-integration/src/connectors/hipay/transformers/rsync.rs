use super::*;

// HiPay v3 Refund Sync Response - JSON structure matching v3 transaction API
// Same endpoint as PSync but for refund transactions
#[derive(Debug, Serialize, Deserialize)]
pub struct HipayRefundSyncJsonResponse {
    pub id: i64,
    pub status: i32,
}

// Type alias for backward compatibility
pub type HipayRefundSyncResponse = HipayRefundSyncJsonResponse;
pub type HipayRSyncResponse = HipayRefundSyncResponse;

// Refund Sync Response Implementation
// Uses HipayRefundSyncResponse JSON structure from v3 API
impl TryFrom<ResponseRouterData<HipayRSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<HipayRSyncResponse, Self>) -> Result<Self, Self::Error> {
        // Map numeric status codes to RefundStatus (matching Hyperswitch)
        // Status codes from HiPay API documentation:
        // 24 = Refund Requested (Pending)
        // 25 = Refunded (Success)
        // 26 = Partially Refunded (Success)
        // 65 = Refund Refused (Failure)
        let refund_status = match item.response.status {
            25 | 26 => RefundStatus::Success,
            65 => RefundStatus::Failure,
            24 => RefundStatus::Pending,
            _ => RefundStatus::Pending, // Default to Pending for unknown statuses
        };

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: item.response.id.to_string(),
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: crate::connectors::hipay::Hipay<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Hipay),
    flow: RSync,
    source: i32,
    mapping: |_status| {
        25 | 26 => success(Success),
        65 => failure(Failure),
        _ => non_terminal(Pending),
    },
    runtime: {
        request: RefundSyncData,
        response: HipayRSyncResponse,
        source: |_, _, response, _| {
            Ok(response.status)
        },
    },
}
