use super::*;

/// Distinct type alias so the flow-implementation macro generates a
/// `MerchanteRefundSyncRequestTemplating` marker separate from PSync's
/// `MerchanteSyncRequestTemplating` — the shape is identical, only the
/// generated marker name has to differ.
pub type MerchanteRefundSyncRequest = MerchanteSyncRequest;

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        MerchanteRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for MerchanteSyncRequest
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: MerchanteRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;
        let auth = MerchanteAuthType::try_from(&router_data.connector_config)?;
        // Use the same connector_request_reference_id that was sent as retry_id
        // on the original Refund — Merchante's Inquiry looks up by that field.
        Ok(Self {
            profile_id: auth.profile_id,
            profile_key: auth.profile_key,
            transaction_type: MerchanteTransactionType::Inquiry,
            retry_id: truncate_retry_id(
                &router_data
                    .resource_common_data
                    .connector_request_reference_id,
            ),
        })
    }
}

impl TryFrom<ResponseRouterData<MerchantePaymentResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<MerchantePaymentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        if item.response.is_approved() {
            Ok(Self {
                response: Ok(RefundsResponseData {
                    connector_refund_id: item.response.transaction_id.clone(),
                    refund_status: RefundStatus::from(MerchantePaymentStatus::from(&item.response)),
                    status_code: item.http_code,
                    acquirer_reference_number: None,
                }),
                ..item.router_data
            })
        } else {
            Ok(Self {
                response: Err(item.response.to_error_response(item.http_code)),
                ..item.router_data
            })
        }
    }
}
