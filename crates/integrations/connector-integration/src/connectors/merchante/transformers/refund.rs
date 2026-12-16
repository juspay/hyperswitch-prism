use super::*;

// ============================================================================
// REFUND (transaction_type = U — full or partial)
// ============================================================================

#[derive(Debug, Serialize)]
pub struct MerchanteRefundRequest {
    pub profile_id: Secret<String>,
    pub profile_key: Secret<String>,
    pub transaction_type: MerchanteTransactionType,
    pub transaction_id: String,
    /// Omit for full refund; include for partial.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transaction_amount: Option<StringMajorUnit>,
    pub retry_id: String,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        MerchanteRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for MerchanteRefundRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: MerchanteRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;
        let connector = item.connector;

        let auth = MerchanteAuthType::try_from(&router_data.connector_config)?;

        // Full refund when refund_amount == payment_amount; partial otherwise.
        let is_full_refund =
            router_data.request.refund_money.amount() == router_data.request.payment_money.amount();

        let amount = if is_full_refund {
            None
        } else {
            Some(
                connector
                    .amount_converter
                    .convert(&router_data.request.refund_money)
                    .change_context(IntegrationError::AmountConversionFailed {
                        context: IntegrationErrorContext {
                            suggested_action: Some(
                                "Confirm the refund currency matches the original payment and is \
                                 supported by StringMajorUnit conversion."
                                    .to_string(),
                            ),
                            doc_url: None,
                            additional_context: Some(
                                "Merchante Refund (transaction_type=U, partial): failed to convert \
                                 RefundsData.refund_amount.amount into Merchante's decimal-string \
                                 amount."
                                    .to_string(),
                            ),
                        },
                    })?,
            )
        };

        Ok(Self {
            profile_id: auth.profile_id,
            profile_key: auth.profile_key,
            transaction_type: MerchanteTransactionType::Refund,
            transaction_id: router_data.request.connector_transaction_id.clone(),
            transaction_amount: amount,
            // Use connector_request_reference_id (always populated) as the retry_id
            // seed; refund_id is Option and may not carry.
            retry_id: truncate_retry_id(
                &router_data
                    .resource_common_data
                    .connector_request_reference_id,
            ),
        })
    }
}

impl TryFrom<ResponseRouterData<MerchantePaymentResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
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
