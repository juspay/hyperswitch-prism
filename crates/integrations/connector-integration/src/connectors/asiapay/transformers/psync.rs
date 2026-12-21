use super::*;

// ============================================================================
// PSYNC (Merchant API Query, `orderApi.jsp`, application/x-www-form-urlencoded
// request, XML response)
// ============================================================================

/// Merchant API Query request posted to `{base}/eng/merchant/api/orderApi.jsp`.
/// Keyed by gateway-assigned `payRef` when available, otherwise by the merchant
/// `orderRef` sent on the original Authorize. Exactly one lookup key is sent.
#[derive(Debug, Serialize)]
pub struct AsiapayPSyncRequest {
    #[serde(rename = "merchantId")]
    pub merchant_id: Secret<String>,
    #[serde(rename = "loginId")]
    pub login_id: Secret<String>,
    #[serde(rename = "password")]
    pub password: Secret<String>,
    #[serde(rename = "actionType")]
    pub action_type: AsiapayActionType,
    #[serde(rename = "payRef", skip_serializing_if = "Option::is_none")]
    pub pay_ref: Option<String>,
    #[serde(rename = "orderRef", skip_serializing_if = "Option::is_none")]
    pub order_ref: Option<String>,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        AsiapayRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for AsiapayPSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: AsiapayRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = AsiapayAuthType::try_from(&router_data.connector_config)?;

        // Prefer the gateway's PayRef to identify one payment. Before gateway
        // completion no such ID exists, so use the original merchant orderRef
        // instead. Never synthesize an ID or send both lookup keys.
        let pay_ref = router_data
            .request
            .get_connector_transaction_id()
            .ok()
            .filter(|id| !id.trim().is_empty());
        let order_ref = {
            let reference = &router_data
                .resource_common_data
                .connector_request_reference_id;
            (!reference.trim().is_empty()).then(|| reference.clone())
        };
        if pay_ref.is_none() && order_ref.is_none() {
            return Err(error_stack::report!(
                IntegrationError::MissingRequiredField {
                    field_name: "connector_request_reference_id",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "asiapay PSync (Query) requires either a non-empty \
                             connector_transaction_id (payRef) or the original \
                             connector_request_reference_id (orderRef); both are empty \
                             for this sync request."
                                .to_string(),
                        ),
                        suggested_action: Some(
                            "Provide the gateway payRef when available, or preserve the \
                             original connector_request_reference_id for an orderRef query."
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
            order_ref: pay_ref.is_none().then_some(order_ref).flatten(),
            pay_ref,
        })
    }
}

/// Wire response of the Merchant API Query, deserialized directly by
/// quick-xml via the `response_format: xml` prerequisite in asiapay.rs.
/// AsiaPay answers an ENVELOPE — `<records><record>…flat result tags…</record></records>`
/// — so the response type models the envelope itself; the flow's result tags
/// live one level down on `record`. A query without a result returns an empty
/// `<records></records>` envelope, which carries no authoritative payment
/// state and must not fail XML deserialization.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AsiapayPSyncResponse {
    pub record: Option<AsiapayPSyncRecord>,
}

/// The result tags carried inside `<record>`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AsiapayPSyncRecord {
    #[serde(rename = "merchantId")]
    pub merchant_id: Option<String>,
    #[serde(rename = "errMsg")]
    pub err_msg: Option<String>,
    #[serde(rename = "orderStatus")]
    pub order_status: Option<AsiapayOrderStatus>,
    /// Echo of the `orderRef` we queried by (AsiaPay's `ref`).
    #[serde(rename = "ref")]
    pub order_ref: Option<String>,
    /// AsiaPay's payment-gateway reference — the `connector_transaction_id`.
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

impl AsiapayPSyncRecord {
    fn status_or_pending(&self) -> AttemptStatus {
        // An empty Query result, a record without orderStatus, and an
        // unrecognised status are all non-authoritative. None proves failure;
        // a later Query or verified Data Feed can resolve the payment.
        let status = self
            .order_status
            .map(AttemptStatus::from)
            .unwrap_or(AttemptStatus::Pending);

        // An errored Query cannot establish completion from a success-looking
        // orderStatus. Preserve explicit Rejected as a terminal payment failure;
        // keep every other error non-terminal so a later Query can reconcile.
        if is_query_err_msg(self.err_msg.as_deref())
            && !matches!(self.order_status, Some(AsiapayOrderStatus::Rejected))
        {
            AttemptStatus::Pending
        } else {
            status
        }
    }
}

/// An empty Query result does not provide a new `payRef`. Preserve the caller's
/// original resource identity so downstream consumers can correlate the
/// pending response with the payment being synced. This does not claim a new
/// connector-assigned ID, and `NoResponseId` is retained when no identity is
/// available.
fn psync_resource_id(pay_ref: Option<String>, original_resource_id: &ResponseId) -> ResponseId {
    pay_ref
        .filter(|id| !id.trim().is_empty())
        .map(ResponseId::ConnectorTransactionId)
        .unwrap_or_else(|| original_resource_id.clone())
}

/// Keep the original Query key when an empty result has no echoed `orderRef`.
/// This identifies the attempted payment; it is not a new connector reference.
fn psync_response_reference_id(
    order_ref: Option<String>,
    original_order_ref: &str,
) -> Option<String> {
    order_ref
        .filter(|id| !id.trim().is_empty())
        .or_else(|| (!original_order_ref.trim().is_empty()).then(|| original_order_ref.to_string()))
}

impl TryFrom<ResponseRouterData<AsiapayPSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<AsiapayPSyncResponse, Self>) -> Result<Self, Self::Error> {
        // `<records></records>` means the Query returned no payment result.
        // Surface a specific connector error through the normal in-band error
        // path while keeping Pending as the non-terminal flow status.
        let empty_response = item.response.record.is_none();
        let mut response = item.response.record.unwrap_or_default();
        if empty_response {
            response.err_msg = Some(ASIAPAY_EMPTY_SYNC_RESPONSE_MESSAGE.to_string());
        }
        let router_data = item.router_data;
        let http_code = item.http_code;

        let status = response.status_or_pending();

        // Keep the raw connector outcome for observability. `message` falls
        // back to prc when src is absent (the feed can carry prc alone), so
        // the downstream status-map key is always a code pair, never free
        // text from the connectorDetails fallback.
        let raw_connector_status = RawConnectorStatus {
            code: response.prc.clone(),
            message: response.src.clone().or_else(|| response.prc.clone()),
            reason: response.err_msg.clone(),
        };
        let pay_ref = response.pay_ref.clone();

        // IN-BAND FAILURE: the Query endpoint answers HTTP 200 for "order not
        // found", bad credentials, and declined payments alike. Failure =
        // explicit errMsg other than the success sentinel, or a status the
        // connector itself reports as Rejected (mapped above to Failure).
        let query_errored = is_query_err_msg(response.err_msg.as_deref());
        if query_errored || domain_types::utils::is_payment_failure(status) {
            // errMsg reports the Query operation's outcome, not the payment's:
            // an errored Query keeps its genuine errMsg, but a Rejected
            // payment observed via a SUCCESSFUL Query must not surface the
            // query success sentinel as the payment error message — report
            // the raw prc/src pair instead.
            let message = if query_errored {
                response
                    .err_msg
                    .clone()
                    .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string())
            } else {
                failed_with_codes_message(response.prc.as_deref(), response.src.as_deref())
            };
            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    raw_connector_status: Some(raw_connector_status),
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    // prc identifies the bank/payment outcome; src the system
                    // component. Never `.unwrap_or_default()`.
                    code: response
                        .prc
                        .clone()
                        .or_else(|| response.src.clone())
                        .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                    message,
                    status_code: http_code,
                    // Preserve the provider's original message in `message` and
                    // retain the Query identifiers/codes needed to investigate
                    // this error; these fields also reach the framework's
                    // additional-context and gRPC error-description mappings.
                    reason: Some(format!(
                        "AsiaPay Query error: orderRef={:?}, prc={:?}, src={:?}, \
                         orderStatus={:?}",
                        response.order_ref, response.prc, response.src, response.order_status
                    )),
                    // Flow-aware: PSync reports a payment status, so the tag is
                    // FlowStatus::Payment. Rejected maps to Failure; an errored
                    // Query with any other orderStatus stays Pending, leaving a
                    // later sync able to resolve it.
                    attempt_status: Some(FlowStatus::Payment(status)),
                    connector_transaction_id: pay_ref,
                    ..Default::default()
                }),
                ..router_data
            });
        }

        // ---- success / pending ----
        // Integrity: prefer the connector-echoed Amt/Cur (major-unit string →
        // MinorUnit via the connector's own converter, same as Authorize). If
        // `cur` is a code outside the supported table, fall back to the
        // request currency so a new market does not hard-fail bookkeeping; if
        // `amt` is absent (contract violation), mirror the request amount.
        let currency = response
            .cur
            .as_deref()
            .and_then(crate::utils::currency_from_iso_4217_numeric)
            .unwrap_or(router_data.request.money.currency());
        let amount = match response.amt.as_ref() {
            Some(amt) => parse_echoed_amount(amt, currency, http_code)?,
            None => router_data.request.money.amount(),
        };

        // Identifier carrier chain: re-publish the connector feature data the
        // Authorize response handed back (None on this connector today, but do
        // not sever the chain if that changes).
        let connector_metadata = router_data
            .request
            .connector_feature_data
            .clone()
            .map(|meta| meta.expose());

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                raw_connector_status: Some(raw_connector_status),
                ..router_data.resource_common_data.clone()
            },
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: psync_resource_id(
                    pay_ref,
                    &router_data.request.connector_transaction_id,
                ),
                redirection_data: None,
                connector_metadata,
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: psync_response_reference_id(
                    response.order_ref.clone(),
                    &router_data
                        .resource_common_data
                        .connector_request_reference_id,
                ),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: http_code,
                payment_account_reference: None,
            }),
            request: PaymentsSyncData {
                integrity_object: Some(PaymentSynIntegrityObject { amount, currency }),
                ..router_data.request.clone()
            },
            ..router_data
        })
    }
}
