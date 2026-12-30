use super::*;

// ===== VOID FLOW STRUCTURES =====
// CRITICAL: NexiXPay does NOT have a dedicated /cancels endpoint
// Void is implemented via POST /operations/{operationId}/refunds with full authorized amount
// This is a "refund before capture" which voids the authorization

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NexixpayVoidRequest {
    pub amount: StringMinorUnit,
    pub currency: common_enums::Currency,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        NexixpayRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for NexixpayVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        value: NexixpayRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let item = &value.router_data;

        // A Nexi void reverses the authorization in full: the amount must equal the
        // authorized amount (PS0082), so amount and currency are required and there is
        // no default (Hyperswitch MissingRequiredField parity).
        let void_amount =
            item.request
                .money
                .as_ref()
                .ok_or_else(|| IntegrationError::MissingRequiredField {
                    field_name: "amount",
                    context: nexi_ctx(
                        "Send the full authorized amount on the Void request.",
                        "Nexi voids via POST /operations/{operationId}/refunds with the full authorized amount; a different amount is rejected with PS0082.",
                    ),
                })?;

        let currency = item
            .request
            .currency
            .ok_or_else(|| IntegrationError::MissingRequiredField {
                field_name: "currency",
                context: nexi_ctx(
                    "Send the currency of the authorization on the Void request.",
                    "Nexi voids via POST /operations/{operationId}/refunds, whose body requires the authorization currency.",
                ),
            })?;

        let void_amount_string = StringMinorUnitForConnector
            .convert(void_amount)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: nexi_ctx(
                    "Send a void amount representable in minor units of the given currency.",
                    format!("Failed to convert the void amount to Nexi minor units for currency {currency}."),
                ),
            })?;

        Ok(Self {
            amount: void_amount_string,
            currency,
            description: item.request.cancellation_reason.clone(),
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NexixpayVoidResponse {
    pub operation_id: String,
    pub operation_time: String,
}

impl TryFrom<ResponseRouterData<NexixpayVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<NexixpayVoidResponse, Self>) -> Result<Self, Self::Error> {
        // spec: Status Mappings - the Void POST response carries only operationId and
        // operationTime, no status, so the attempt stays Pending until PSync reads the
        // cancel operation and reports VOIDED (Hyperswitch parity).
        //
        // connector_feature_data: record the cancel operationId and move psyncFlow to
        // Cancel (overwrite), so a later PSync reads the cancel operation rather than
        // the authorization.
        let connector_metadata = update_nexi_meta_data(
            item.router_data
                .resource_common_data
                .connector_feature_data
                .as_ref()
                .map(|meta| meta.peek().clone()),
            UpdateNexixpayConnectorMetaData {
                three_d_s_auth_result: None,
                authorization_operation_id: None,
                capture_operation_id: None,
                cancel_operation_id: Some(item.response.operation_id.clone()),
                psync_flow: Some(NexixpayPaymentIntent::Cancel),
                is_auto_capture: false,
            },
        )?;

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                // connector_transaction_id stays the Nexi orderId on every payment flow;
                // the cancel operationId rides connector_feature_data.
                resource_id: ResponseId::ConnectorTransactionId(
                    item.router_data.request.connector_transaction_id.clone(),
                ),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: Some(connector_metadata.clone()),
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: None,
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status: AttemptStatus::Pending,
                connector_feature_data: Some(Secret::new(connector_metadata)),
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
