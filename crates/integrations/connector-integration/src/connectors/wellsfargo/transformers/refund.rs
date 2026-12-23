use super::*;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderInformationAmount {
    amount_details: Amount,
    #[serde(skip_serializing_if = "Option::is_none")]
    bill_to: Option<BillTo>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WellsfargoRefundRequest {
    order_information: OrderInformationAmount,
    client_reference_information: ClientReferenceInformation,
}

// REFUND REQUEST CONVERSION - TryFrom RouterDataV2 to WellsfargoRefundRequest

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WellsFargoRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for WellsfargoRefundRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: WellsFargoRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;

        // Amount information
        let currency = request.currency;

        // Convert amount using the framework's amount converter
        let total_amount = item
            .connector
            .amount_converter
            .convert(&request.refund_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })
            .attach_printable("Failed to convert amount for Wells Fargo payment")?;

        let amount_details = Amount {
            total_amount,
            currency,
        };

        let order_information = OrderInformationAmount {
            amount_details,
            bill_to: None, // Refund doesn't need bill_to
        };

        // Client reference - use refund_id from request
        let client_reference_information = ClientReferenceInformation {
            code: Some(request.refund_id.clone()),
        };

        Ok(Self {
            order_information,
            client_reference_information,
        })
    }
}

// Refund Response Conversion - Reuses same response structure as Authorize/Capture/Void
impl TryFrom<ResponseRouterData<WellsfargoPaymentsResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<WellsfargoPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        let status = get_refund_status(&response.status, &response.error_information);

        // Check if the refund was successful
        let response_data = if is_payment_successful(&response.status, &response.status_information)
        {
            Ok(RefundsResponseData {
                connector_refund_id: response.id.clone(),
                refund_status: status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            })
        } else {
            // Build error response using helper function
            Err(build_error_response(
                response,
                item.http_code,
                None,
                "Refund failed",
            ))
        };

        Ok(Self {
            response: response_data,
            resource_common_data: RefundFlowData {
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

/// Maps Wells Fargo payment status to RefundStatus
fn get_refund_status(
    status: &Option<WellsfargoPaymentStatus>,
    error_info: &Option<WellsfargoErrorInformation>,
) -> RefundStatus {
    match status {
        Some(WellsfargoPaymentStatus::Pending) => RefundStatus::Pending,
        Some(WellsfargoPaymentStatus::Transmitted) => RefundStatus::Pending,
        Some(WellsfargoPaymentStatus::Declined) => RefundStatus::Failure,
        Some(WellsfargoPaymentStatus::InvalidRequest) => RefundStatus::Failure,
        None => {
            if error_info.is_some() {
                RefundStatus::Failure
            } else {
                RefundStatus::Pending
            }
        }
        _ => RefundStatus::Success,
    }
}
