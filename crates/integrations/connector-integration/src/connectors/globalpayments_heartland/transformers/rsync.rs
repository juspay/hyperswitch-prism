use super::*;

/// RSync status derivation.
///
/// Gated on `ServiceName == "CreditReturn"` first, which deliberately skips the issuer
/// code check: a successful return reports an **empty** `RspCode`, and reading that as a
/// decline is the RSync equivalent of the empty-element trap.
fn map_rsync_status(body: Option<&GlobalpaymentsHeartlandReportBody>) -> RefundStatus {
    let Some(body) = body else {
        return RefundStatus::Pending;
    };
    let txn_status = body
        .data
        .as_ref()
        .and_then(|data| data.txn_status.as_deref());

    // A `CreditReturn` that the issuer rejected carries a non-approval `Data/RspCode`. A
    // SUCCESSFUL return reports an empty `RspCode`, so only a non-empty non-approval value is
    // a failure — otherwise every good refund would be marked failed.
    if body.service_name.as_deref() == Some(SERVICE_NAME_CREDIT_RETURN) {
        if let Some(rsp_code) = body.data.as_ref().and_then(|data| data.rsp_code.as_deref()) {
            if !rsp_code.is_empty()
                && !matches!(rsp_code, ISSUER_RSP_CODE_APPROVAL | ISSUER_RSP_CODE_CARD_OK)
            {
                return RefundStatus::Failure;
            }
        }
    }

    match (body.service_name.as_deref(), txn_status) {
        (Some(SERVICE_NAME_CREDIT_RETURN), Some(TXN_STATUS_ACTIVE)) => RefundStatus::Success,
        // A reversed return is a refund that did not stand.
        (Some(SERVICE_NAME_CREDIT_RETURN), Some(TXN_STATUS_REVERSED)) => RefundStatus::Failure,
        _ => RefundStatus::Pending,
    }
}

// -----------------------------------------------------------------------------
// RSYNC
// -----------------------------------------------------------------------------

/// Byte-identical on the wire to the PSync request — the only difference is that `TxnId`
/// is the **refund's own** `GatewayTxnId`, not the sale's.
#[derive(Debug, Clone, Serialize)]
pub struct GlobalpaymentsHeartlandRSyncRequest {
    pub header: GlobalpaymentsHeartlandRequestHeader,
    pub transaction: GlobalpaymentsHeartlandReportTxnDetail,
}

impl super::super::super::macros::GetSoapXml for GlobalpaymentsHeartlandRSyncRequest {
    fn to_soap_xml(&self) -> String {
        to_pos_request_envelope(&self.header, &self.transaction)
    }
}

type RSyncRouterData = RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<GlobalpaymentsHeartlandRouterData<RSyncRouterData, T>>
    for GlobalpaymentsHeartlandRSyncRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: GlobalpaymentsHeartlandRouterData<RSyncRouterData, T>,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = GlobalpaymentsHeartlandAuthType::try_from(&router_data.connector_config)?;

        let txn_id = router_data.request.connector_refund_id.clone();
        if txn_id.is_empty() {
            return Err(error_stack::report!(
                IntegrationError::MissingRequiredField {
                    field_name: "connector_refund_id",
                    context: IntegrationErrorContext::default(),
                }
            ));
        }

        Ok(Self {
            header: GlobalpaymentsHeartlandRequestHeader::new(auth.secret_api_key),
            transaction: GlobalpaymentsHeartlandReportTxnDetail { txn_id },
        })
    }
}

pub type GlobalpaymentsHeartlandRSyncResponse =
    GlobalpaymentsHeartlandEnvelope<GlobalpaymentsHeartlandReportTransaction>;

impl TryFrom<ResponseRouterData<GlobalpaymentsHeartlandRSyncResponse, Self>> for RSyncRouterData {
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<GlobalpaymentsHeartlandRSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        let header = response.header();

        if !header.is_gateway_accepted() {
            // The gateway rejected the ReportTxnDetail QUERY — an unqueryable id, reporting
            // disabled on the MID, throttling. That says nothing about the refund, so the
            // status is held and `resource_common_data` is left untouched. Writing `Failure`
            // here made a failed lookup indistinguishable from an issuer-rejected refund.
            let held_status = item.router_data.resource_common_data.status;
            return Ok(Self {
                response: Err(refund_error_response(header, item.http_code, held_status)),
                ..item.router_data
            });
        }

        let body = response
            .transaction()
            .and_then(|txn| txn.report_txn_detail.as_ref());
        let refund_status = map_rsync_status(body);

        let connector_refund_id = body
            .and_then(|body| body.gateway_txn_id.clone())
            .unwrap_or_else(|| item.router_data.request.connector_refund_id.clone());

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            resource_common_data: RefundFlowData {
                status: refund_status,
                ..item.router_data.resource_common_data.clone()
            },
            ..item.router_data
        })
    }
}
