use super::*;

// =============================================================================
// VOID — `CreditVoid`
// =============================================================================

/// `<CreditVoid>` — no amount; voids are always full. Works on both an uncaptured
/// `CreditAuth` and a `CreditSale` still in the open batch, so no `CreditReversal` is
/// needed.
#[derive(Debug, Clone, Serialize)]
#[serde(rename = "CreditVoid")]
pub struct GlobalpaymentsHeartlandCreditVoid {
    #[serde(rename = "GatewayTxnId")]
    pub gateway_txn_id: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct GlobalpaymentsHeartlandVoidRequest {
    pub header: GlobalpaymentsHeartlandRequestHeader,
    pub transaction: GlobalpaymentsHeartlandCreditVoid,
}

impl super::super::super::macros::GetSoapXml for GlobalpaymentsHeartlandVoidRequest {
    fn to_soap_xml(&self) -> String {
        to_pos_request_envelope(&self.header, &self.transaction)
    }
}

type VoidRouterData = RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<GlobalpaymentsHeartlandRouterData<VoidRouterData, T>>
    for GlobalpaymentsHeartlandVoidRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: GlobalpaymentsHeartlandRouterData<VoidRouterData, T>,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = GlobalpaymentsHeartlandAuthType::try_from(&router_data.connector_config)?;
        let gateway_txn_id = router_data.request.connector_transaction_id.clone();

        if gateway_txn_id.is_empty() {
            return Err(error_stack::report!(
                IntegrationError::MissingRequiredField {
                    field_name: "connector_transaction_id",
                    context: IntegrationErrorContext::default(),
                }
            ));
        }

        Ok(Self {
            header: GlobalpaymentsHeartlandRequestHeader::new(auth.secret_api_key),
            transaction: GlobalpaymentsHeartlandCreditVoid { gateway_txn_id },
        })
    }
}

/// `<CreditVoid />` is empty — success is the gateway code alone.
pub type GlobalpaymentsHeartlandVoidResponse = GlobalpaymentsHeartlandAckEnvelope;

impl TryFrom<ResponseRouterData<GlobalpaymentsHeartlandVoidResponse, Self>> for VoidRouterData {
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<GlobalpaymentsHeartlandVoidResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let header = item.response.header();

        if !header.is_gateway_accepted() {
            let status = AttemptStatus::VoidFailed;
            return Ok(Self {
                response: Err(payment_error_response(
                    header,
                    header.error_code(),
                    header.error_message(),
                    item.http_code,
                    status,
                )),
                resource_common_data: PaymentFlowData {
                    status,
                    ..item.router_data.resource_common_data.clone()
                },
                ..item.router_data
            });
        }

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                // As with capture, the void's own id is a new leg and must not replace
                // the payment's id.
                resource_id: ResponseId::ConnectorTransactionId(
                    item.router_data.request.connector_transaction_id.clone(),
                ),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: header.gateway_txn_id.clone(),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status: AttemptStatus::Voided,
                ..item.router_data.resource_common_data.clone()
            },
            ..item.router_data
        })
    }
}
