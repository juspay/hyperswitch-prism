use super::*;

/// `ReportTxnDetail` `ServiceName` values.
const SERVICE_NAME_CREDIT_AUTH: &str = "CreditAuth";
const SERVICE_NAME_CREDIT_SALE: &str = "CreditSale";
const SERVICE_NAME_CREDIT_VOID: &str = "CreditVoid";

/// PSync status derivation.
///
/// `ServiceName` alone is not enough and `TxnStatus` alone is not enough: an auth and a
/// sale both report `A` and they mean different UCS statuses, and both report `R` once
/// voided.
///
/// Observed live: `A` (active) and `R` (reversed/voided) on the original transaction, and
/// `I` on a `CreditVoid` record. A `ReportTxnDetail` fetched by a `CreditVoid` id *is* the
/// void record, so its mere existence proves the void — hence that arm matches any
/// `TxnStatus` rather than pinning one.
///
/// Genuinely unobserved values still fall through to `Pending`: a conservative `Pending` is
/// recoverable, a wrong `Charged`/`Failure` is not.
fn map_psync_status(body: Option<&GlobalpaymentsHeartlandReportBody>) -> AttemptStatus {
    let Some(body) = body else {
        return AttemptStatus::Pending;
    };
    let data = body.data.as_ref();
    let txn_status = data.and_then(|data| data.txn_status.as_deref());
    let service_name = body.service_name.as_deref();

    // An issuer decline is reported on an auth-bearing transaction with a non-approval
    // `Data/RspCode`. Without this the report's issuer result is deserialized and never read,
    // so a declined sale reports Charged and a declined auth sticks in Pending forever.
    //
    // Gated on the service name because a successful `CreditReturn` reports an **empty**
    // `RspCode` — verified live — which must not be read as a decline.
    if matches!(
        service_name,
        Some(SERVICE_NAME_CREDIT_AUTH) | Some(SERVICE_NAME_CREDIT_SALE)
    ) {
        if let Some(rsp_code) = data.and_then(|data| data.rsp_code.as_deref()) {
            if !rsp_code.is_empty()
                && !matches!(rsp_code, ISSUER_RSP_CODE_APPROVAL | ISSUER_RSP_CODE_CARD_OK)
            {
                return AttemptStatus::Failure;
            }
        }
    }

    match (service_name, txn_status) {
        // KNOWN LIMITATION: Portico reports a captured auth identically to an open one, so
        // this arm reports `Authorized` for both and a PSync after Capture walks the payment
        // back from `Charged`.
        //
        // This is not an oversight. `ReportTxnDetail` was diffed field by field either side of
        // a `CreditAddToBatch` (txn 200139928251): `ServiceName`, `TxnStatus`, `Amt`, `AuthAmt`
        // and `SettlementAmt` are all byte-identical. `SettlementAmt` is populated *before*
        // capture — it is the amount that would settle, not the amount that has. The only
        // delta is `ReversalAmtInfo` appearing as `0.00`, a zero-valued reversal field that
        // says nothing about capture.
        //
        // The framework cannot help either: `PaymentFlowData::status` is hard-coded to
        // `Pending` for every sync and `PaymentServiceGetRequest` carries no prior status, so
        // there is nothing to compare against. Closing this needs either a Portico batch query
        // (a second round trip per sync) or an optional prior-status field on the proto.
        (Some(SERVICE_NAME_CREDIT_AUTH), Some(TXN_STATUS_ACTIVE)) => AttemptStatus::Authorized,
        (Some(SERVICE_NAME_CREDIT_SALE), Some(TXN_STATUS_ACTIVE)) => AttemptStatus::Charged,
        // A voided auth/sale reports `R` on the ORIGINAL transaction. Without these two arms
        // a PSync after a successful Void reports `Pending` forever.
        (Some(SERVICE_NAME_CREDIT_AUTH), Some(TXN_STATUS_REVERSED))
        | (Some(SERVICE_NAME_CREDIT_SALE), Some(TXN_STATUS_REVERSED)) => AttemptStatus::Voided,
        // Syncing the void record itself. `I` is what the gateway reports here; matching any
        // status keeps this correct if other values surface.
        (Some(SERVICE_NAME_CREDIT_VOID), _) => AttemptStatus::Voided,
        // The underlying payment stays charged; the refund itself is tracked by RSync.
        (Some(SERVICE_NAME_CREDIT_RETURN), Some(TXN_STATUS_ACTIVE)) => AttemptStatus::Charged,
        _ => AttemptStatus::Pending,
    }
}

// -----------------------------------------------------------------------------
// PSYNC
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct GlobalpaymentsHeartlandPSyncRequest {
    pub header: GlobalpaymentsHeartlandRequestHeader,
    pub transaction: GlobalpaymentsHeartlandReportTxnDetail,
}

impl super::super::super::macros::GetSoapXml for GlobalpaymentsHeartlandPSyncRequest {
    fn to_soap_xml(&self) -> String {
        to_pos_request_envelope(&self.header, &self.transaction)
    }
}

type PSyncRouterData = RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<GlobalpaymentsHeartlandRouterData<PSyncRouterData, T>>
    for GlobalpaymentsHeartlandPSyncRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: GlobalpaymentsHeartlandRouterData<PSyncRouterData, T>,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = GlobalpaymentsHeartlandAuthType::try_from(&router_data.connector_config)?;

        Ok(Self {
            header: GlobalpaymentsHeartlandRequestHeader::new(auth.secret_api_key),
            transaction: GlobalpaymentsHeartlandReportTxnDetail {
                txn_id: router_data.request.get_connector_transaction_id()?,
            },
        })
    }
}

pub type GlobalpaymentsHeartlandPSyncResponse =
    GlobalpaymentsHeartlandEnvelope<GlobalpaymentsHeartlandReportTransaction>;

impl TryFrom<ResponseRouterData<GlobalpaymentsHeartlandPSyncResponse, Self>> for PSyncRouterData {
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<GlobalpaymentsHeartlandPSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        let header = response.header();

        if !header.is_gateway_accepted() {
            // The gateway rejected the ReportTxnDetail QUERY, not the payment. Hold the status
            // the sync started with and leave `resource_common_data` untouched — inventing a
            // terminal status from a failed lookup previously marked a perfectly good
            // authorization `Failure`.
            let held_status = item.router_data.resource_common_data.status;
            return Ok(Self {
                response: Err(payment_error_response(
                    header,
                    header.error_code(),
                    header.error_message(),
                    item.http_code,
                    held_status,
                )),
                ..item.router_data
            });
        }

        let body = response
            .transaction()
            .and_then(|txn| txn.report_txn_detail.as_ref());
        let status = map_psync_status(body);

        let resource_id = match body.and_then(|body| body.gateway_txn_id.clone()) {
            Some(txn_id) => ResponseId::ConnectorTransactionId(txn_id),
            None => item.router_data.request.connector_transaction_id.clone(),
        };
        let connector_response_reference_id = body
            .and_then(|body| body.data.as_ref())
            .and_then(|data| data.ref_nbr.clone());

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id,
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id,
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data.clone()
            },
            ..item.router_data
        })
    }
}
