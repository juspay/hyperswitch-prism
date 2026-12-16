use super::*;

// ============================================================================
// REFUND FLOW - Request/Response
// ============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TsysReturnRequest {
    #[serde(rename = "deviceID")]
    device_id: Secret<String>,
    transaction_key: Secret<String>,
    transaction_amount: StringMinorUnit,
    #[serde(rename = "transactionID")]
    transaction_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct TsysRefundRequest {
    #[serde(rename = "Return")]
    return_request: TsysReturnRequest,
}

// TryFrom for macro compatibility - owned TsysRouterData
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        TsysRouterData<RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>, T>,
    > for TsysRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item_data: TsysRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let item = &item_data.router_data;
        let auth: TsysAuthType = TsysAuthType::try_from(&item.connector_config)?;

        let return_request = TsysReturnRequest {
            device_id: auth.device_id,
            transaction_key: auth.transaction_key,
            transaction_amount: item_data
                .connector
                .amount_converter
                .convert(&item.request.refund_money)
                .change_context(IntegrationError::AmountConversionFailed {
                    context: Default::default(),
                })?,
            transaction_id: item.request.connector_transaction_id.clone(),
        };

        Ok(Self { return_request })
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct RefundResponse {
    return_response: TsysResponseTypes,
}

impl TryFrom<ResponseRouterData<RefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<RefundResponse, Self>) -> Result<Self, Self::Error> {
        let response = match item.response.return_response {
            TsysResponseTypes::SuccessResponse(return_response) => Ok(RefundsResponseData {
                connector_refund_id: return_response.transaction_id,
                refund_status: common_enums::enums::RefundStatus::from(return_response.status),
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            TsysResponseTypes::ErrorResponse(error_response) => {
                Err(get_error_response(&error_response, item.http_code))
            }
        };

        Ok(Self {
            response,
            ..item.router_data
        })
    }
}
