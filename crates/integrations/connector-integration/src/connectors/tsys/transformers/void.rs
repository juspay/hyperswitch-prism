use super::*;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(transparent)]
pub struct TsysVoidResponse(pub TsysPaymentsResponse);

// TryFrom for Void flow
impl TryFrom<ResponseRouterData<TsysVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<TsysVoidResponse, Self>) -> Result<Self, Self::Error> {
        let TsysVoidResponse(response_data) = item.response;
        let (response, status) = match response_data {
            TsysPaymentsResponse::VoidResponse(resp) => match resp {
                TsysResponseTypes::SuccessResponse(void_response) => {
                    // Check if the status is actually PASS or FAIL
                    match void_response.status {
                        TsysPaymentStatus::Pass => (
                            Ok(get_payments_response(void_response, item.http_code)),
                            AttemptStatus::Voided,
                        ),
                        TsysPaymentStatus::Fail => {
                            let error_resp = TsysErrorResponse {
                                status: void_response.status,
                                response_code: void_response.response_code,
                                response_message: void_response.response_message,
                            };
                            (
                                Err(get_error_response(&error_resp, item.http_code)),
                                AttemptStatus::VoidFailed,
                            )
                        }
                    }
                }
                TsysResponseTypes::ErrorResponse(error_response) => (
                    Err(get_error_response(&error_response, item.http_code)),
                    AttemptStatus::VoidFailed,
                ),
            },
            _ => {
                let generic_error = TsysErrorResponse {
                    status: TsysPaymentStatus::Fail,
                    response_code: item.http_code.to_string(),
                    response_message: item.http_code.to_string(),
                };
                (
                    Err(get_error_response(&generic_error, item.http_code)),
                    AttemptStatus::VoidFailed,
                )
            }
        };

        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

// ============================================================================
// VOID FLOW - Request/Response
// ============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TsysCancelRequest {
    #[serde(rename = "deviceID")]
    device_id: Secret<String>,
    transaction_key: Secret<String>,
    #[serde(rename = "transactionID")]
    transaction_id: String,
    #[serde(rename = "developerID")]
    developer_id: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct TsysPaymentsCancelRequest {
    void: TsysCancelRequest,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        TsysRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for TsysPaymentsCancelRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item_data: TsysRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let item = &item_data.router_data;
        let auth: TsysAuthType = TsysAuthType::try_from(&item.connector_config)?;

        let void = TsysCancelRequest {
            device_id: auth.device_id,
            transaction_key: auth.transaction_key,
            transaction_id: item.request.connector_transaction_id.clone(),
            developer_id: auth.developer_id,
        };

        Ok(Self { void })
    }
}
