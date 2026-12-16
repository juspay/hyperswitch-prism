use super::*;

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        MerchanteRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for MerchanteSyncRequest
{
    type Error = Report<IntegrationError>;
    fn try_from(
        item: MerchanteRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;
        let auth = MerchanteAuthType::try_from(&router_data.connector_config)?;

        // Merchante's Inquiry endpoint only accepts retry_id (the merchant-supplied
        // reference sent on the original transaction); it has no transaction_id input.
        // connector_request_reference_id carries that reference — if absent the
        // Inquiry posts retry_id= and resolves nothing.
        let retry_id = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();
        if retry_id.is_empty() {
            return Err(Report::new(IntegrationError::MissingRequiredField {
                field_name: "connector_request_reference_id",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Merchante Inquiry (PSync) requires the retry_id sent on the original \
                         transaction, sourced from connector_request_reference_id, which is \
                         empty for this request."
                            .to_string(),
                    ),
                    suggested_action: Some(
                        "Ensure the payment request included a non-empty \
                         connector_request_reference_id so PSync can look it up via Inquiry."
                            .to_string(),
                    ),
                    doc_url: None,
                },
            }));
        }

        Ok(Self {
            profile_id: auth.profile_id,
            profile_key: auth.profile_key,
            transaction_type: MerchanteTransactionType::Inquiry,
            retry_id: truncate_retry_id(&retry_id),
        })
    }
}

impl TryFrom<ResponseRouterData<MerchantePaymentResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<MerchantePaymentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let status = MerchantePaymentStatus::from(&item.response)
            .to_attempt_status(item.router_data.request.is_auto_capture());

        if item.response.is_approved() {
            Ok(Self {
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(
                        item.response.transaction_id.clone(),
                    ),
                    redirection_data: None,
                    mandate_reference: None,
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: Some(item.response.transaction_id.clone()),
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: item.response.payment_account_reference.clone(),
                }),
                resource_common_data: PaymentFlowData {
                    status,
                    ..item.router_data.resource_common_data
                },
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
