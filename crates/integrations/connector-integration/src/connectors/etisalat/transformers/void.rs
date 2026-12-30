use super::*;

// ----------------------------------------------------------------------------
// Void (Etisalat Reversal)
// ----------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct EtisalatReversalRequest {
    #[serde(rename = "Reversal")]
    pub reversal: EtisalatReversalPayload,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct EtisalatReversalPayload {
    customer: Secret<String>,
    #[serde(rename = "TransactionID")]
    transaction_id: String,
    user_name: Secret<String>,
    password: Secret<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EtisalatRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for EtisalatReversalRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: EtisalatRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = EtisalatAuthType::try_from(&item.router_data.connector_config)?;
        Ok(Self {
            reversal: EtisalatReversalPayload {
                customer: auth.customer,
                transaction_id: item.router_data.request.connector_transaction_id.clone(),
                user_name: auth.user_name,
                password: auth.password,
            },
        })
    }
}

// ----------------------------------------------------------------------------
// Void response
// ----------------------------------------------------------------------------

impl TryFrom<ResponseRouterData<EtisalatResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<EtisalatResponse, Self>) -> Result<Self, Self::Error> {
        let body = item.response.transaction;
        let status = map_attempt_status(&body, AttemptStatus::Voided, AttemptStatus::VoidFailed);

        let response = if body.is_success() {
            // Reversal responses do not include a fresh TransactionID; reuse
            // the original one supplied on the request.
            let txn_id = item.router_data.request.connector_transaction_id.clone();
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(txn_id.clone()),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: body.unique_id.clone().or(Some(txn_id)),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            })
        } else {
            Err(build_error_response(
                &body,
                item.http_code,
                Some(FlowStatus::Payment(status)),
            ))
        };

        let connector_response = body.approval_code.clone().and_then(|code| {
            item.router_data
                .resource_common_data
                .payment_method_type
                .map(|pmt| ConnectorResponseData::with_auth_code(code, pmt))
        });

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                connector_response,
                ..item.router_data.resource_common_data
            },
            response,
            ..item.router_data
        })
    }
}
