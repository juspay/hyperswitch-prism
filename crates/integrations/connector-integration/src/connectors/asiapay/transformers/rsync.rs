use super::*;

// ============================================================================
// RSYNC (Merchant API Query, `orderApi.jsp`, `actionType=Query` keyed by
// `payRef`; application/x-www-form-urlencoded request, XML response)
// ============================================================================

/// Merchant API Query request posted to `{base}/eng/merchant/api/orderApi.jsp`,
/// keyed by `payRef` — AsiaPay's Query accepts orderRef XOR payRef, and for a
/// refund sync payRef keys the precise payment the refund applies to. AsiaPay
/// issues no distinct refund identifier: the Refund response stores the
/// payment's payRef on `connector_refund_id`, so that carrier is the Query
/// key here.
#[derive(Debug, Serialize)]
pub struct AsiapayRSyncRequest {
    #[serde(rename = "merchantId")]
    pub merchant_id: Secret<String>,
    #[serde(rename = "loginId")]
    pub login_id: Secret<String>,
    #[serde(rename = "password")]
    pub password: Secret<String>,
    #[serde(rename = "actionType")]
    pub action_type: AsiapayActionType,
    #[serde(rename = "payRef")]
    pub pay_ref: String,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        AsiapayRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for AsiapayRSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: AsiapayRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = AsiapayAuthType::try_from(&router_data.connector_config)?;

        // payRef SOURCE RULE: the refund-sync Query is keyed ONLY by the
        // refund's own carrier — `RefundSyncData::connector_refund_id`, which
        // holds the payRef our Refund response published. Never re-derive or
        // synthesize a lookup key and never fall back to a re-computed id —
        // an empty carrier is a hard MissingRequiredField, not a silent
        // `payRef=`.
        let pay_ref = router_data.request.connector_refund_id.clone();
        if pay_ref.trim().is_empty() {
            return Err(error_stack::report!(
                IntegrationError::MissingRequiredField {
                    field_name: "connector_refund_id",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "asiapay RSync (Query by payRef) requires the connector_refund_id \
                             returned by the original Refund call (AsiaPay issues no distinct \
                             refund id, so the refund carrier holds the payment's payRef), \
                             which is empty for this refund sync request."
                                .to_string(),
                        ),
                        suggested_action: Some(
                            "Pass the connector_refund_id surfaced by the asiapay Refund \
                             response (the payment's payRef) into the refund sync request."
                                .to_string(),
                        ),
                        doc_url: None,
                    },
                }
            ));
        }

        Ok(Self {
            merchant_id: auth.merchant_id,
            login_id: auth.login_id,
            password: auth.password,
            action_type: AsiapayActionType::Query,
            pay_ref,
        })
    }
}

/// RSync-context mapping of AsiaPay's shared `orderStatus`. The payment mapper
/// answers whether the original payment is charged; this mapper answers whether
/// its refund is settled. `Accepted_Adj` denotes a completed transaction
/// partially refunded, so it is refund Success, not payment PartialCharged.
/// Exhaustive on purpose — no `_` arm — so a new `AsiapayOrderStatus` variant
/// breaks compilation here rather than being silently misclassified. An errored
/// Query cannot establish refund Success from a success-looking status; retain
/// the non-terminal error behavior except for an explicit Rejected status.
fn map_refund_sync_status(status: AsiapayOrderStatus, query_errored: bool) -> RefundStatus {
    if query_errored && !matches!(status, AsiapayOrderStatus::Rejected) {
        return RefundStatus::Pending;
    }

    match status {
        // Refund settled. `Accepted_Adj` specifically: the transaction
        // completed and was refunded partial — the adjusted (refunded)
        // portion is settled, so the refund succeeded.
        AsiapayOrderStatus::Refunded
        | AsiapayOrderStatus::PartialRefunded
        | AsiapayOrderStatus::AcceptedAdj => RefundStatus::Success,
        // This carries the same connector-local reversal-refund assumption as
        // map_refund_status; the official Query reference alone does not prove
        // that a RequestRefund operation produced either of these order states.
        AsiapayOrderStatus::Voided | AsiapayOrderStatus::ReversalAuth => RefundStatus::Success,
        // Refund request accepted and settling asynchronously, an adjacent
        // capture/void in flight on the same order, or a plain payment
        // pending state — the refund settlement is still pending.
        AsiapayOrderStatus::RequestRefund
        | AsiapayOrderStatus::RequestPartialRefund
        | AsiapayOrderStatus::Capturing
        | AsiapayOrderStatus::Voiding
        | AsiapayOrderStatus::Pending
        | AsiapayOrderStatus::PendingFeedback
        // A 3DS challenge on the underlying payment is still outstanding —
        // the refund cannot settle until the payment does.
        | AsiapayOrderStatus::Pending3d => RefundStatus::Pending,
        // The connector itself reports the refund rejected: a terminal,
        // refund-specific failure.
        AsiapayOrderStatus::Rejected => RefundStatus::Failure,
        // Payment statuses that OUTLIVE the refund ask (the payment sits in
        // a completed/authorized state while the refund request has not
        // surfaced as Refunded/PartialRefunded yet): the refund settlement is
        // still pending — stay non-terminal so a later RSync reconciles.
        AsiapayOrderStatus::Accepted
        | AsiapayOrderStatus::Captured
        | AsiapayOrderStatus::Authorized
        | AsiapayOrderStatus::AuthorizedAdj
        | AsiapayOrderStatus::ChargeBack
        | AsiapayOrderStatus::PartialChargeBack
        // Pending-safe: an unrecognised status is not proof of failure.
        | AsiapayOrderStatus::Unknown => RefundStatus::Pending,
    }
}

/// Wire response of the Merchant API Query when polled from RSync — the SAME
/// Same `<records><record>…</record></records>` envelope as PSync,
/// deserialized directly by quick-xml via the `response_format: xml`
/// prerequisite in asiapay.rs. A dedicated struct per the repo's connector-
/// named response-type rule (NOT a type alias of `AsiapayPSyncResponse`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AsiapayRSyncResponse {
    pub record: Option<AsiapayRSyncRecord>,
}

/// The result tags carried inside `<record>`; only the tags the integration
/// needs are modelled and AsiaPay's card-info / MPS / VAS blocks are ignored.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AsiapayRSyncRecord {
    #[serde(rename = "merchantId")]
    pub merchant_id: Option<String>,
    #[serde(rename = "errMsg")]
    pub err_msg: Option<String>,
    #[serde(rename = "orderStatus")]
    pub order_status: Option<AsiapayOrderStatus>,
    /// Echo of the merchant order reference (`orderRef`).
    #[serde(rename = "ref")]
    pub order_ref: Option<String>,
    /// AsiaPay's payment-gateway reference — the payRef the refund applies to
    /// (and, for this connector, the refund carrier itself).
    #[serde(rename = "payRef")]
    pub pay_ref: Option<String>,
    #[serde(rename = "mpsMode")]
    pub mps_mode: Option<String>,
    /// Major-unit amount string (e.g. "80.00").
    pub amt: Option<StringMajorUnit>,
    /// Numeric ISO-4217 currency code (e.g. "344").
    pub cur: Option<String>,
    pub prc: Option<String>,
    pub src: Option<String>,
    pub ord: Option<String>,
    pub holder: Option<String>,
    #[serde(rename = "authId")]
    pub auth_id: Option<String>,
    #[serde(rename = "txTime")]
    pub tx_time: Option<String>,
    pub eci: Option<String>,
    #[serde(rename = "channelType")]
    pub channel_type: Option<String>,
    #[serde(rename = "alertCode")]
    pub alert_code: Option<String>,
}

impl TryFrom<ResponseRouterData<AsiapayRSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<AsiapayRSyncResponse, Self>) -> Result<Self, Self::Error> {
        // An empty envelope is a non-authoritative Query result. Surface a
        // specific connector error instead of returning a successful Pending sync.
        let empty_response = item.response.record.is_none();
        let mut response = item.response.record.unwrap_or_default();
        if empty_response {
            response.err_msg = Some(ASIAPAY_EMPTY_SYNC_RESPONSE_MESSAGE.to_string());
        }
        let router_data = item.router_data;
        let http_code = item.http_code;

        // No orderStatus at all → the Query itself failed in-band (only
        // merchantId+errMsg come back); keep it non-terminal. An errored Query
        // likewise cannot turn an included payment status into refund Success.
        let query_errored = is_query_err_msg(response.err_msg.as_deref());
        let refund_status = response
            .order_status
            .map(|status| map_refund_sync_status(status, query_errored))
            .unwrap_or(RefundStatus::Pending);

        // Keep the raw connector outcome for observability. `message` falls
        // back to prc when src is absent (same contract as PSync).
        let raw_connector_status = RawConnectorStatus {
            code: response.prc.clone(),
            message: response.src.clone().or_else(|| response.prc.clone()),
            reason: response.err_msg.clone(),
        };

        // The request transformer proved this carrier non-empty; bind it
        // (and the payment-side id) before the struct literals move
        // `router_data`.
        let sent_pay_ref = router_data.request.connector_refund_id.clone();
        let payment_pay_ref = {
            let transaction_id = router_data.request.connector_transaction_id.clone();
            if transaction_id.trim().is_empty() {
                sent_pay_ref.clone()
            } else {
                transaction_id
            }
        };

        // IN-BAND FAILURE: the Query endpoint answers HTTP 200 for "order not
        // found", bad credentials, and rejected refunds alike. Failure = an
        // explicit errMsg other than the success sentinel, or a status the
        // connector itself reports as Rejected (mapped above to Failure).
        if query_errored || crate::utils::is_refund_failure(refund_status) {
            // errMsg reports the Query operation's outcome, not the refund's:
            // an errored Query keeps its genuine errMsg, but a Rejected refund
            // observed via a SUCCESSFUL Query must not surface the query
            // success sentinel as the refund error message — report the raw
            // prc/src pair instead.
            let message = if query_errored {
                response
                    .err_msg
                    .clone()
                    .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string())
            } else {
                failed_with_codes_message(response.prc.as_deref(), response.src.as_deref())
            };
            return Ok(Self {
                resource_common_data: RefundFlowData {
                    status: refund_status,
                    raw_connector_status: Some(raw_connector_status),
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    // prc identifies the bank/payment outcome; src the system
                    // component. Never `.unwrap_or_default()`: the NO_ERROR_*
                    // sentinels keep a missing code/message distinguishable
                    // from "".
                    code: response
                        .prc
                        .clone()
                        .or_else(|| response.src.clone())
                        .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                    message,
                    reason: response.err_msg.clone(),
                    status_code: http_code,
                    // Flow-aware: RSync reports a refund status, so the tag is
                    // FlowStatus::Refund (never FlowStatus::Payment); the value
                    // comes from the orderStatus and Query outcome — terminal
                    // ONLY for Rejected → Failure. Other query errors stay
                    // Pending, never an orderStatus-derived Success, so a
                    // later RSync can still resolve the refund.
                    attempt_status: Some(FlowStatus::Refund(refund_status)),
                    connector_transaction_id: Some(
                        // Echoed payRef wins; the sent carrier is the proven
                        // non-empty fallback, so this is never an empty id.
                        response.pay_ref.clone().unwrap_or(sent_pay_ref),
                    ),
                    ..Default::default()
                }),
                ..router_data
            });
        }

        // ---- success / pending ----
        // REFUND ID CHAIN: prefer the connector-echoed payRef; fall back to
        // the carrier we sent (proven non-empty by the request transformer)
        // so the id chain never breaks. AsiaPay echoes no amount/currency
        // carrier on RefundsResponseData, so the echoed amt/cur are surfaced
        // only through the raw status / integrity ids.
        let connector_refund_id = response.pay_ref.clone().unwrap_or(sent_pay_ref);

        Ok(Self {
            resource_common_data: RefundFlowData {
                status: refund_status,
                raw_connector_status: Some(raw_connector_status),
                ..router_data.resource_common_data.clone()
            },
            // `RefundsResponseData` is a plain struct of four fields — every
            // one is listed (no functional-update syntax).
            response: Ok(RefundsResponseData {
                connector_refund_id: connector_refund_id.clone(),
                refund_status,
                status_code: http_code,
                // AsiaPay's merchant API echoes no acquirer reference number.
                acquirer_reference_number: None,
            }),
            request: RefundSyncData {
                // Integrity: the Query response's identity anchors. AsiaPay
                // issues no distinct refund id — the refund carrier IS the
                // payment's payRef — so both ids prefer the echoed payRef and
                // fall back to the ids the sync request carried.
                integrity_object: Some(RefundSyncIntegrityObject {
                    connector_transaction_id: response.pay_ref.clone().unwrap_or(payment_pay_ref),
                    connector_refund_id,
                }),
                ..router_data.request.clone()
            },
            ..router_data
        })
    }
}
