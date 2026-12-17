use super::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NovalnetPSyncResponse {
    pub customer: Option<NovalnetResponseCustomer>,
    pub merchant: Option<NovalnetResponseMerchant>,
    pub result: ResultData,
    pub transaction: Option<NovalnetSyncResponseTransactionData>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct NovalnetRedirectionResponse {
    status: NovalnetTransactionStatus,
    tid: Option<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        NovalnetRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for NovalnetSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: NovalnetRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let transaction = if item
            .router_data
            .request
            .encoded_data
            .clone()
            .get_required_value("encoded_data")
            .is_ok()
        {
            let encoded_data = item
                .router_data
                .request
                .encoded_data
                .clone()
                .get_required_value("encoded_data")
                .change_context(IntegrationError::RequestEncodingFailed {
                    context: Default::default(),
                })?;
            let novalnet_redirection_response =
                serde_urlencoded::from_str::<NovalnetRedirectionResponse>(encoded_data.as_str())
                    .change_context(IntegrationError::InvalidDataFormat {
                        field_name: "encoded_data",
                        context: Default::default(),
                    })?;
            let tid = novalnet_redirection_response.tid.ok_or(
                IntegrationError::MissingRequiredField {
                    field_name: "tid",
                    context: Default::default(),
                },
            )?;
            NovalnetSyncTransaction { tid }
        } else {
            NovalnetSyncTransaction {
                tid: item
                    .router_data
                    .request
                    .get_connector_transaction_id()
                    .change_context(IntegrationError::MissingConnectorTransactionID {
                        context: Default::default(),
                    })?,
            }
        };

        let custom = NovalnetCustom {
            lang: DEFAULT_LOCALE.to_string().to_string(),
        };
        Ok(Self {
            transaction,
            custom,
        })
    }
}

impl<F> TryFrom<ResponseRouterData<NovalnetPSyncResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<NovalnetPSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let transaction_id = item
            .response
            .transaction
            .clone()
            .and_then(|data| data.tid)
            .map(|tid| tid.to_string());

        match item.response.result.status {
            NovalnetAPIStatus::Success => {
                let transaction_status = item
                    .response
                    .transaction
                    .clone()
                    .map(|transaction_data| transaction_data.status)
                    // spec: ## Status Mappings (transaction absent -> Pending)
                    .unwrap_or(NovalnetTransactionStatus::Pending);

                // A SUCCESS envelope can still carry a failed transaction: report it as an
                // error with a terminal Failure, as the payment-creating flows do.
                if matches!(
                    transaction_status,
                    NovalnetTransactionStatus::Failure | NovalnetTransactionStatus::Error
                ) {
                    let transaction_status_code = item
                        .response
                        .transaction
                        .as_ref()
                        .and_then(|transaction_data| transaction_data.status_code);
                    return Ok(Self {
                        resource_common_data: PaymentFlowData {
                            status: common_enums::AttemptStatus::Failure,
                            ..item.router_data.resource_common_data
                        },
                        response: Err(get_transaction_decline_error_response(
                            item.response.result,
                            transaction_status_code,
                            transaction_status,
                            item.http_code,
                            transaction_id,
                            Some(FlowStatus::Payment(common_enums::AttemptStatus::Failure)),
                        )),
                        ..item.router_data
                    });
                }

                let mandate_reference_id = NovalnetSyncResponseTransactionData::get_token(
                    item.response.transaction.as_ref(),
                );

                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status: get_novalnet_attempt_status(
                            transaction_status,
                            item.router_data.resource_common_data.status,
                        ),
                        ..item.router_data.resource_common_data
                    },
                    response: Ok(PaymentsResponseData::TransactionResponse {
                        resource_id: transaction_id
                            .clone()
                            .map(ResponseId::ConnectorTransactionId)
                            .unwrap_or(ResponseId::NoResponseId),
                        redirection_data: None,
                        mandate_reference: mandate_reference_id
                            .as_ref()
                            .map(|id| MandateReference {
                                connector_mandate_id: Some(id.clone().into()),
                                payment_method_id: None,
                                connector_mandate_request_reference_id: None,
                                mandate_metadata: None,
                            })
                            .map(Box::new),
                        connector_metadata: None,
                        network_txn_id: item.response.transaction.and_then(|data| {
                            data.payment_data
                                .and_then(|payment_data| match payment_data {
                                    NovalnetResponsePaymentData::Card(card) => {
                                        card.scheme_tid.map(|tid| tid.expose())
                                    }
                                    NovalnetResponsePaymentData::Paypal(_) => None,
                                })
                        }),
                        network_txn_link_id: None,
                        connector_response_reference_id: transaction_id.clone(),
                        incremental_authorization_allowed: None,
                        status_code: item.http_code,
                        splits: None,
                        payment_account_reference: None,
                    }),
                    ..item.router_data
                })
            }
            NovalnetAPIStatus::Failure | NovalnetAPIStatus::Unknown => {
                let response = Err(get_error_response(
                    item.response.result,
                    item.http_code,
                    transaction_id,
                    None,
                ));
                Ok(Self {
                    response,
                    ..item.router_data
                })
            }
        }
    }
}
