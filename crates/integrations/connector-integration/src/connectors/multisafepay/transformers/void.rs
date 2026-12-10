use super::*;

// ===== CANCEL AUTHORIZED ORDER =====

#[derive(Debug, Serialize)]
pub struct MultisafepayVoidRequest {
    pub status: MultisafepayPaymentStatus,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        multisafepay::MultisafepayRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for MultisafepayVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        wrapper: multisafepay::MultisafepayRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let item = &wrapper.router_data;
        let reason = item
            .request
            .cancellation_reason
            .as_ref()
            .filter(|reason| !reason.trim().is_empty())
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "cancellation_reason",
                context: Default::default(),
            })?;
        Ok(Self {
            status: MultisafepayPaymentStatus::Cancelled,
            reason: reason.clone(),
            description: item.resource_common_data.description.clone(),
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum MultisafepayVoidResponse {
    Cancellation {
        success: bool,
        data: MultisafepayVoidResponseData,
        error_code: Option<i32>,
        error_info: Option<String>,
    },
    Error(MultisafepayErrorResponse),
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MultisafepayVoidResponseData {
    pub success: bool,
    pub order_id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_transaction_id")]
    pub transaction_id: Option<String>,
}

impl TryFrom<ResponseRouterData<MultisafepayVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<MultisafepayVoidResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let result = match item.response {
            MultisafepayVoidResponse::Cancellation {
                success: true,
                data,
                ..
            } if data.success => Ok(data),
            MultisafepayVoidResponse::Cancellation {
                error_code,
                error_info,
                ..
            } => Err(MultisafepayErrorResponse {
                success: false,
                data: None,
                error_code,
                error_info: error_info.or_else(|| Some("Cancellation was not successful".into())),
            }
            .into_error_response(item.http_code)),
            MultisafepayVoidResponse::Error(error) => {
                if error.success {
                    return Err(ConnectorError::response_handling_failed(item.http_code).into());
                }
                Err(error.into_error_response(item.http_code))
            }
        };
        let data = match result {
            Ok(data) => data,
            Err(mut error) => {
                error.attempt_status = Some(domain_types::router_data::FlowStatus::Payment(
                    AttemptStatus::VoidFailed,
                ));
                return Ok(Self {
                    response: Err(error),
                    resource_common_data: PaymentFlowData {
                        status: AttemptStatus::VoidFailed,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                });
            }
        };
        let transaction_id = data
            .transaction_id
            .filter(|id| !id.trim().is_empty())
            .or_else(|| data.order_id.clone().filter(|id| !id.trim().is_empty()))
            .ok_or_else(|| ConnectorError::response_handling_failed(item.http_code))?;
        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(transaction_id),
                connector_response_reference_id: data.order_id,
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status: AttemptStatus::Voided,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
