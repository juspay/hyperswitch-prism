use super::*;

/// Stage written after RSync has captured the refund transaction successfully.
pub const STAGE_REFUND_SETTLED: &str = "refund_settled";

// =============================================================================
// RSYNC — `Inquire` on the refund transaction
// =============================================================================

/// Byte-identical on the wire to the `Inquire` variant of [`SaferpayPSyncRequest`];
/// the only difference is that the id sent is the **refund** transaction id.
#[derive(Debug, Clone, Serialize)]
pub struct SaferpayRefundSyncRequest {
    #[serde(rename = "RequestHeader")]
    pub request_header: SaferpayRequestHeader,
    #[serde(rename = "TransactionReference")]
    pub transaction_reference: SaferpayTransactionReference,
}

type RefundSyncRouterData =
    RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>;

/// True when this sync must first *settle* the refund rather than just read it.
///
/// A Saferpay refund is a two-call operation: `POST /Transaction/Refund` only
/// creates the refund transaction in state `AUTHORIZED`, and it never settles on
/// its own — it stays `AUTHORIZED` indefinitely until an explicit
/// `POST /Transaction/Capture` is issued against the refund's own transaction id.
///
/// UCS has no dedicated "capture a refund" flow and the Refund flow itself is a
/// single request, so the settling Capture is issued from RSync. A persisted
/// metadata stage records that Capture succeeded; later syncs then use `Inquire`.
///
/// Without this, a Saferpay refund can never reach `Success` through the normal
/// refund lifecycle.
pub fn refund_needs_settlement(request: &RefundSyncData) -> bool {
    request
        .refund_connector_metadata
        .as_ref()
        .and_then(|metadata| {
            metadata
                .peek()
                .get(SAFERPAY_STAGE_METADATA_KEY)
                .and_then(serde_json::Value::as_str)
        })
        .is_none_or(|stage| stage != STAGE_REFUND_SETTLED)
}

fn settled_refund_metadata(request: &RefundSyncData) -> common_utils::pii::SecretSerdeValue {
    let mut metadata = request
        .refund_connector_metadata
        .clone()
        .map(ExposeInterface::expose)
        .and_then(|metadata| metadata.as_object().cloned())
        .unwrap_or_default();
    metadata.insert(
        SAFERPAY_STAGE_METADATA_KEY.to_string(),
        serde_json::Value::String(STAGE_REFUND_SETTLED.to_string()),
    );
    Secret::new(serde_json::Value::Object(metadata))
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<SaferpayRouterData<RefundSyncRouterData, T>> for SaferpayRefundSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(item: SaferpayRouterData<RefundSyncRouterData, T>) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = SaferpayAuthType::try_from(&router_data.connector_config)?;

        // Both `Capture` and `Inquire` take the same body shape, keyed on the
        // refund's own transaction id; only the endpoint differs (see `get_url`).
        Ok(Self {
            request_header: SaferpayRequestHeader::new(
                &auth,
                refund_request_id(&router_data.resource_common_data),
            ),
            transaction_reference: SaferpayTransactionReference {
                transaction_id: router_data.request.connector_refund_id.clone(),
            },
        })
    }
}

/// RSync answers with one of two different bodies depending on which endpoint it
/// hit (see `refund_needs_settlement`):
///
/// * `Capture`  -> `{"CaptureId": "...", "Status": "CAPTURED", ...}` — no
///   `Transaction` object at all.
/// * `Inquire`  -> `{"Transaction": {"Type": "REFUND", "Status": "...", ...}}`
///
/// `Settled` is listed first so serde tries the narrower shape before the
/// transaction-bearing one.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SaferpayRefundSyncResponse {
    /// Response to the settling `Capture`.
    Settled(SaferpayCaptureResponse),
    /// Response to a plain `Inquire`.
    Inquired(Box<SaferpayPaymentsResponse>),
}

impl TryFrom<ResponseRouterData<SaferpayRefundSyncResponse, Self>> for RefundSyncRouterData {
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<SaferpayRefundSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = match item.response {
            // The settling Capture succeeded: Saferpay returns only a CaptureId and
            // a status, so the refund id is the one we already hold.
            SaferpayRefundSyncResponse::Settled(capture) => {
                let refund_status =
                    match capture.status.unwrap_or(SaferpayTransactionStatus::Unknown) {
                        SaferpayTransactionStatus::Captured => RefundStatus::Success,
                        SaferpayTransactionStatus::Canceled => RefundStatus::Failure,
                        SaferpayTransactionStatus::Authorized
                        | SaferpayTransactionStatus::Pending
                        | SaferpayTransactionStatus::Unknown => RefundStatus::Pending,
                    };

                let mut router_data = item.router_data;
                if refund_status == RefundStatus::Success {
                    let refund_metadata = settled_refund_metadata(&router_data.request);
                    router_data.request.refund_connector_metadata = Some(refund_metadata);
                }

                return Ok(Self {
                    response: Ok(RefundsResponseData {
                        connector_refund_id: router_data.request.connector_refund_id.clone(),
                        refund_status,
                        status_code: item.http_code,
                        acquirer_reference_number: None,
                    }),
                    resource_common_data: RefundFlowData {
                        status: refund_status,
                        ..router_data.resource_common_data
                    },
                    ..router_data
                });
            }
            SaferpayRefundSyncResponse::Inquired(inquired) => inquired,
        };

        let transaction = response.transaction.as_ref().ok_or_else(|| {
            error_stack::report!(crate::utils::unexpected_response_fail(
                item.http_code,
                "saferpay: RSync response carried no Transaction object",
            ))
        })?;

        // Guard against being pointed at the payment leg: only a `Type: REFUND`
        // transaction may be reported as a refund state.
        if transaction.transaction_type == Some(SaferpayTransactionType::Payment) {
            return Err(error_stack::report!(
                crate::utils::unexpected_response_fail(
                    item.http_code,
                    "saferpay: RSync resolved a PAYMENT transaction, not a REFUND",
                )
            ));
        }

        let refund_status = transaction.refund_status();

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: transaction.id.clone(),
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: transaction.acquirer_reference.clone(),
            }),
            resource_common_data: RefundFlowData {
                status: refund_status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
