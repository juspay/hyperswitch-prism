use super::*;

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Payhound<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Payhound),
    flow: PSync,
    source: PayhoundInvoiceStatus,
    mapping: |_status| {
        PayhoundInvoiceStatus::Completed | PayhoundInvoiceStatus::Overpaid => success(Charged),
        PayhoundInvoiceStatus::Pending => non_terminal(AuthenticationPending),
        PayhoundInvoiceStatus::Underpaid | PayhoundInvoiceStatus::Unknown => non_terminal(Pending),
        PayhoundInvoiceStatus::Aborted | PayhoundInvoiceStatus::Timeout => failure(Failure),
    },
    runtime: {
        request: PaymentsSyncData,
        response: PayhoundInvoiceResponse,
        source: |_common, _request, response, _http_status_code| Ok(response.status),
    },
}

impl<F> TryFrom<ResponseRouterData<PayhoundInvoiceResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PayhoundInvoiceResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response: payhound_response,
            router_data,
            http_code,
        } = item;

        let outcome = payhound_invoice_outcome(
            &payhound_response,
            http_code,
            Some(router_data.request.money.currency()),
        )?;
        // PSync surfaces the redirect when Payhound still provides one — useful for a shopper
        // resuming a `pending` invoice — but, unlike Authorize, its absence does not fail the sync:
        // a terminal invoice legitimately has nothing left to redirect to.
        let response = payhound_payments_response(
            &payhound_response,
            &outcome,
            http_code,
            PayhoundRedirectRequirement::Optional,
        )?;

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status: outcome.status,
                captured_money: outcome.amount_captured,
                ..router_data.resource_common_data
            },
            response,
            ..router_data
        })
    }
}
