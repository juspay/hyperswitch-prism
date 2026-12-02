use super::*;

// ============ Response Transformations ============

impl
    ForeignTryFrom<(
        RazorpayV2RefundResponse,
        Self,
        u16,
        Vec<u8>, // raw_response
    )> for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = ConnectorError;

    fn foreign_try_from(
        (response, data, _status_code, _raw_response): (
            RazorpayV2RefundResponse,
            Self,
            u16,
            Vec<u8>,
        ),
    ) -> Result<Self, Self::Error> {
        // Map Razorpay refund status to internal status
        let status = match response.status.as_str() {
            "processed" => RefundStatus::Success,
            "pending" | "created" => RefundStatus::Pending,
            "failed" => RefundStatus::Failure,
            _ => RefundStatus::Pending,
        };

        let refunds_response_data = RefundsResponseData {
            connector_refund_id: response.id,
            refund_status: status,
            status_code: _status_code,
            acquirer_reference_number: None,
        };

        Ok(Self {
            response: Ok(refunds_response_data),
            resource_common_data: RefundFlowData {
                status,
                ..data.resource_common_data.clone()
            },
            ..data
        })
    }
}
