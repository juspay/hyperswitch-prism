use super::*;

pub type BankofamericaVoidRequestForVoid = BankofamericaVoidRequest;
pub type BankOfAmericaPaymentsResponseForVoid = BankofamericaPaymentsResponse;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankofamericaVoidRequest {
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

impl<F> TryFrom<ResponseRouterData<BankofamericaPaymentsResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<BankofamericaPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        match item.response {
            BankofamericaPaymentsResponse::ClientReferenceInformation(info_response) => {
                let status = map_boa_attempt_status((
                    info_response
                        .status
                        .clone()
                        .unwrap_or(BankofamericaPaymentStatus::StatusNotReceived),
                    false,
                ));
                let response = get_payment_response((&info_response, status, item.http_code))
                    .map_err(|err| *err);
                Ok(Self {
                    response,
                    resource_common_data: PaymentFlowData {
                        status,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                })
            }
            BankofamericaPaymentsResponse::ErrorInformation(ref error_response) => {
                Ok(map_error_response(&error_response.clone(), item, None))
            }
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        BankofamericaRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for BankofamericaVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: BankofamericaRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let merchant_defined_information =
            item.router_data.request.metadata.clone().map(|metadata| {
                convert_metadata_to_merchant_defined_info(
                    metadata.expose(),
                    item.router_data.request.merchant_order_id.clone(),
                )
            });

        let amount =
            item.router_data
                .request
                .money
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: "Amount",
                    context: Default::default(),
                })?;

        let currency =
            item.router_data
                .request
                .currency
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: "Currency",
                    context: Default::default(),
                })?;

        Ok(Self {
            client_reference_information: ClientReferenceInformation {
                code: Some(
                    item.router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                ),
            },

            reversal_information: ReversalInformation {
                amount_details: Amount {
                    total_amount: item
                        .connector
                        .amount_converter
                        .convert(&amount)
                        .change_context(IntegrationError::AmountConversionFailed {
                            context: Default::default(),
                        })?,
                    currency,
                    tax_amount: None,
                    discount_amount: None,
                    duty_amount: None,
                    freight_amount: None,
                },
                reason: item.router_data.request.cancellation_reason.clone().ok_or(
                    IntegrationError::MissingRequiredField {
                        field_name: "Cancellation Reason",
                        context: Default::default(),
                    },
                )?,
            },
            merchant_defined_information,
        })
    }
}
