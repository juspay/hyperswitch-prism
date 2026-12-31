use super::*;
use domain_types::connector_flow::PSync;

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<CryptopayPaymentsResponse, CryptopayRouterData<Self, T>>>
    for RouterDataV2<F, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<CryptopayPaymentsResponse, CryptopayRouterData<Self, T>>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response: cryptopay_response,
            router_data,
            http_code,
        } = item;
        let connector = router_data.connector;
        let router_data = router_data.router_data;
        let status = common_enums::AttemptStatus::from(cryptopay_response.data.status.clone());
        let response = if is_payment_failure(status) {
            let payment_response = &cryptopay_response.data;
            Err(ErrorResponse {
                code: payment_response
                    .name
                    .clone()
                    .unwrap_or(consts::NO_ERROR_CODE.to_string()),
                message: payment_response
                    .status_context
                    .clone()
                    .unwrap_or(consts::NO_ERROR_MESSAGE.to_string()),
                reason: payment_response.status_context.clone(),
                status_code: item.http_code,
                attempt_status: None,
                connector_transaction_id: Some(payment_response.id.clone()),
                network_advice_code: None,
                network_decline_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        } else {
            let redirection_data = cryptopay_response
                .data
                .hosted_page_url
                .map(|x| RedirectForm::from((x, common_utils::request::Method::Get)));
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(cryptopay_response.data.id.clone()),
                redirection_data: redirection_data.map(Box::new),
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: cryptopay_response
                    .data
                    .custom_id
                    .or(Some(cryptopay_response.data.id)),
                incremental_authorization_allowed: None,
                status_code: http_code,
                splits: None,
                payment_account_reference: None,
            })
        };
        let amount_captured = match cryptopay_response.data.price_amount {
            Some(ref amount) => Some(
                connector
                    .convert_back(amount.clone(), router_data.request.money.currency())
                    .change_context(crate::utils::response_handling_fail_for_connector(
                        http_code,
                        "cryptopay",
                    ))?,
            ),
            None => None,
        };
        match (amount_captured.is_some(), status) {
            (true, common_enums::AttemptStatus::Charged) => Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    captured_money: amount_captured,
                    ..router_data.resource_common_data
                },
                response,
                ..router_data
            }),
            _ => Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    ..router_data.resource_common_data
                },
                response,
                ..router_data
            }),
        }
    }
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Cryptopay<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Cryptopay),
    flow: PSync,
    source: CryptopayPaymentStatus,
    mapping: |status| {
        CryptopayPaymentStatus::New => non_terminal(AuthenticationPending),
        CryptopayPaymentStatus::Completed => success(Charged),
        CryptopayPaymentStatus::Unresolved | CryptopayPaymentStatus::Refunded => non_terminal(Unresolved),
        CryptopayPaymentStatus::Cancelled => failure(Failure),
    },
    runtime: {
        request: PaymentsSyncData,
        response: CryptopayPaymentsResponse,
        source: |_common_data, _request, response, _http_status_code| Ok(response.data.status.clone()),
    },
}
