use super::*;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WellsfargoVoidRequest {
    client_reference_information: ClientReferenceInformation,
    reversal_information: ReversalInformation,
    #[serde(skip_serializing_if = "Option::is_none")]
    merchant_defined_information: Option<Vec<MerchantDefinedInformation>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReversalInformation {
    amount_details: Amount,
    reason: String,
}

// VOID REQUEST CONVERSION - TryFrom RouterDataV2 to WellsfargoVoidRequest

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WellsFargoRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for WellsfargoVoidRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: WellsFargoRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let common_data = &router_data.resource_common_data;
        let request = &router_data.request;

        // Amount information - must be provided in the request
        let amount = request
            .money
            .as_ref()
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "amount",
                context: Default::default(),
            })?;
        let currency = request
            .currency
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "currency",
                context: Default::default(),
            })?;

        // Convert amount using the framework's amount converter
        let total_amount = item
            .connector
            .amount_converter
            .convert(amount)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })
            .attach_printable("Failed to convert amount for Wells Fargo payment")?;

        let amount_details = Amount {
            total_amount,
            currency,
        };

        // Reversal information with amount and reason
        let reversal_information = ReversalInformation {
            amount_details,
            reason: request
                .cancellation_reason
                .clone()
                .unwrap_or_else(|| "Cancellation requested".to_string()),
        };

        let client_reference_information = ClientReferenceInformation {
            code: Some(common_data.connector_request_reference_id.clone()),
        };

        // Merchant defined information from metadata
        let merchant_defined_information = request
            .metadata
            .clone()
            .map(|m| convert_metadata_to_merchant_defined_info(m.expose()));

        Ok(Self {
            client_reference_information,
            reversal_information,
            merchant_defined_information,
        })
    }
}

// Void Response Conversion - Reuses same response structure as Authorize/Capture
impl TryFrom<ResponseRouterData<WellsfargoPaymentsResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<WellsfargoPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        // For Void flow, capture=false
        let status = map_attempt_status(&response.status, false, &response.error_information);

        // Check if the void was successful
        let response_data = if is_payment_successful(&response.status, &response.status_information)
        {
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(response.id.clone()),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: response
                    .processor_information
                    .as_ref()
                    .and_then(|info| info.network_transaction_id.clone()),
                network_txn_link_id: None,
                connector_response_reference_id: response
                    .client_reference_information
                    .as_ref()
                    .and_then(|info| info.code.clone()),
                incremental_authorization_allowed: Some(status == AttemptStatus::Authorized),
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            })
        } else {
            // Build error response using helper function
            Err(build_error_response(
                response,
                item.http_code,
                Some(status),
                consts::NO_ERROR_MESSAGE,
            ))
        };

        Ok(Self {
            response: response_data,
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
