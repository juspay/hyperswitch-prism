use super::*;

// Type definition for RefundRequest
#[derive(Default, Debug, Serialize)]
pub struct NovalnetRefundTransaction {
    tid: String,
    amount: Option<StringMinorUnit>,
}

#[derive(Default, Debug, Serialize)]
pub struct NovalnetRefundRequest {
    pub transaction: NovalnetRefundTransaction,
    pub custom: NovalnetCustom,
}

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        NovalnetRouterData<RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>, T>,
    > for NovalnetRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: NovalnetRouterData<
            RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let amount = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.refund_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;

        let transaction = NovalnetRefundTransaction {
            tid: item.router_data.request.connector_transaction_id.clone(),
            amount: Some(amount.to_owned()),
        };

        let custom = NovalnetCustom {
            lang: item
                .router_data
                .request
                .get_optional_language_from_browser_info()
                .unwrap_or(DEFAULT_LOCALE.to_string().to_string()),
        };
        Ok(Self {
            transaction,
            custom,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NovalnetRefundResponse {
    pub customer: Option<NovalnetResponseCustomer>,
    pub merchant: Option<NovalnetResponseMerchant>,
    pub result: ResultData,
    pub transaction: Option<NovalnetRefundsTransactionData>,
}

impl<F> TryFrom<ResponseRouterData<NovalnetRefundResponse, Self>>
    for RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<NovalnetRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // Refund id is the child refund tid, falling back to the transaction tid (Hyperswitch parity).
        let refund_id = item.response.transaction.as_ref().and_then(|data| {
            data.refund
                .as_ref()
                .and_then(|refund| refund.tid)
                .or(data.tid)
                .map(|tid| tid.to_string())
        });

        match item.response.result.status {
            NovalnetAPIStatus::Success => {
                let refund_id = refund_id.ok_or(
                    crate::utils::response_handling_fail_for_connector(item.http_code, "novalnet"),
                )?;
                let transaction_status = item
                    .response
                    .transaction
                    .map(|transaction| transaction.status)
                    .unwrap_or(NovalnetTransactionStatus::Pending);

                Ok(Self {
                    response: Ok(RefundsResponseData {
                        connector_refund_id: refund_id,
                        refund_status: get_novalnet_refund_status(
                            transaction_status,
                            common_enums::RefundStatus::Pending,
                        ),
                        status_code: item.http_code,
                        acquirer_reference_number: None,
                    }),
                    ..item.router_data
                })
            }
            // spec: ## Status Mappings (result.status FAILURE -> refund failed)
            NovalnetAPIStatus::Failure => {
                let response = Err(get_error_response(
                    item.response.result,
                    item.http_code,
                    refund_id,
                    Some(FlowStatus::Refund(common_enums::RefundStatus::Failure)),
                ));
                Ok(Self {
                    response,
                    ..item.router_data
                })
            }
            // Undocumented result.status: error without a terminal refund status.
            NovalnetAPIStatus::Unknown => {
                let response = Err(get_error_response(
                    item.response.result,
                    item.http_code,
                    refund_id,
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
