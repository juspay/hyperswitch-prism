use super::*;

// =============================================================================
// REFUND — `CreditReturn`
// =============================================================================

/// `CreditReturn` **does** nest its fields in `Block1` — unlike `CreditAddToBatch` and
/// `CreditVoid`. `Amt` is positive on the request; the gateway applies the sign.
#[derive(Debug, Clone, Serialize)]
#[serde(rename = "Block1")]
pub struct GlobalpaymentsHeartlandRefundBlock1 {
    // No `AllowDup` here, deliberately. Sending `Y` disables Portico's duplicate check, which
    // is the gateway-side guard against paying a refund out twice -- a retry after a timeout
    // would otherwise be accepted as a second, genuine refund. Omitting the element leaves the
    // check on: verified against the cert gateway, where a repeated identical `CreditReturn`
    // is rejected with "Transaction was rejected because it is a duplicate."
    //
    // Portico exposes no `ClientTxnId` on this Block1, so its duplicate check is the only
    // idempotency mechanism the refund flow has.
    #[serde(rename = "Amt")]
    pub amt: StringMajorUnit,
    #[serde(rename = "GatewayTxnId")]
    pub gateway_txn_id: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename = "CreditReturn")]
pub struct GlobalpaymentsHeartlandCreditReturn {
    #[serde(rename = "Block1")]
    pub block1: GlobalpaymentsHeartlandRefundBlock1,
}

#[derive(Debug, Clone, Serialize)]
pub struct GlobalpaymentsHeartlandRefundRequest {
    pub header: GlobalpaymentsHeartlandRequestHeader,
    pub transaction: GlobalpaymentsHeartlandCreditReturn,
}

impl super::super::super::macros::GetSoapXml for GlobalpaymentsHeartlandRefundRequest {
    fn to_soap_xml(&self) -> String {
        to_pos_request_envelope(&self.header, &self.transaction)
    }
}

type RefundRouterData = RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<GlobalpaymentsHeartlandRouterData<RefundRouterData, T>>
    for GlobalpaymentsHeartlandRefundRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: GlobalpaymentsHeartlandRouterData<RefundRouterData, T>,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = GlobalpaymentsHeartlandAuthType::try_from(&router_data.connector_config)?;

        let amt =
            GlobalpaymentsHeartlandAmountConvertor::convert(&router_data.request.refund_money)?;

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
            transaction: GlobalpaymentsHeartlandCreditReturn {
                block1: GlobalpaymentsHeartlandRefundBlock1 {
                    amt,
                    gateway_txn_id,
                },
            },
        })
    }
}

/// `<CreditReturn />` is empty — success is the gateway code alone.
pub type GlobalpaymentsHeartlandRefundResponse = GlobalpaymentsHeartlandAckEnvelope;

impl TryFrom<ResponseRouterData<GlobalpaymentsHeartlandRefundResponse, Self>> for RefundRouterData {
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<GlobalpaymentsHeartlandRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let header = item.response.header();

        if !header.is_gateway_accepted() {
            return Ok(Self {
                response: Err(refund_error_response(
                    header,
                    item.http_code,
                    RefundStatus::Failure,
                )),
                resource_common_data: RefundFlowData {
                    status: RefundStatus::Failure,
                    ..item.router_data.resource_common_data.clone()
                },
                ..item.router_data
            });
        }

        // Here the new leg id *is* the refund, and it is what RSync must query.
        let connector_refund_id = header.gateway_txn_id.clone().ok_or_else(|| {
            crate::utils::response_deserialization_fail(
                item.http_code,
                "globalpayments_heartland: CreditReturn response missing Header/GatewayTxnId; it is required as connector_refund_id.",
            )
        })?;

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id,
                refund_status: RefundStatus::Success,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            resource_common_data: RefundFlowData {
                status: RefundStatus::Success,
                ..item.router_data.resource_common_data.clone()
            },
            ..item.router_data
        })
    }
}
