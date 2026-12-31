use super::*;

// PSync Response Transformer - Reuses MolliePaymentsResponse
impl TryFrom<ResponseRouterData<MolliePaymentsResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<MolliePaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // Map status from Mollie response - NEVER HARDCODE
        let status = item.response.status.to_attempt_status();

        // Extract redirection URL if available
        let redirection_data = item.response.links.checkout.as_ref().and_then(|checkout| {
            url::Url::parse(&checkout.href).ok().map(|url| {
                Box::new(RedirectForm::from((
                    url,
                    common_utils::request::Method::Get,
                )))
            })
        });

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(item.response.id.clone()),
                redirection_data,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(item.response.id),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
pub type MolliePSyncResponse = MolliePaymentsResponse;

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Mollie<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Mollie),
    flow: PSync,
    source: MolliePaymentStatus,
    mapping: |_status| {
        MolliePaymentStatus::Authorized => non_terminal(Authorized),
        MolliePaymentStatus::Failed | MolliePaymentStatus::Expired => failure(Failure),
        MolliePaymentStatus::Open => non_terminal(AuthenticationPending),
        MolliePaymentStatus::Pending => non_terminal(Pending),
        MolliePaymentStatus::Paid => success(Charged),
        MolliePaymentStatus::Canceled => success(Voided),
    },
    runtime: {
        request: PaymentsSyncData,
        response: MolliePaymentsResponse,
        source: |_common, _request, response, _http_status_code| Ok(response.status.clone()),
    },
}
