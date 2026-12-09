use super::*;

/// Root element `type` attribute for the Void flow. Same endpoint and envelope again — a `void`
/// reverses an authorization that has not been settled yet (tech spec §12.2).
pub const REQUEST_TYPE_VOID: &str = "void";

// =============================================================================
// VOID — `type="void"` (tech spec §12.2)
// =============================================================================

/// The documented `<reasoncode>` enum. RealEx defaults to `NOTGIVEN` when the element is absent, so
/// an unrecognised free-text cancellation reason is dropped rather than guessed at — sending an
/// unknown value is rejected by the schema.
const VOID_REASON_CODES: [&str; 6] = [
    "FRAUD",
    "OUTOFSTOCK",
    "DUPLICATE",
    "MISTAKE",
    "OTHER",
    "NOTGIVEN",
];

/// Maps `cancellation_reason` onto `<reasoncode>` when — and only when — it is one of the six
/// documented values (case-insensitively). Anything else yields `None` and the element is omitted.
///
/// Verified live: sending `<reasoncode>FRAUD</reasoncode>` does not change the digest — the
/// blueprint stays `timestamp.merchantid.orderid...` and the void still returns `00`.
fn map_void_reason_code(cancellation_reason: Option<&str>) -> Option<&'static str> {
    let reason = cancellation_reason?.trim();
    VOID_REASON_CODES
        .into_iter()
        .find(|code| code.eq_ignore_ascii_case(reason))
}

/// The `void` request.
///
/// Reuses the shared envelope and, like `settle`, references an existing authorization by its
/// original `<orderid>` plus the gateway's `<pasref>`. It carries **no `<amount>`** — a void always
/// reverses the full authorization — and no card data.
///
/// `<authcode>` is documented as optional for `void` and is deliberately not sent; the sandbox
/// accepts the request without it (verified live).
///
/// **`<pasref>` must be the pasref minted by the original `auth`.** A `settle` mints a *new*
/// pasref, and voiding with that one returns `508 Original transaction not found.` — verified live.
/// UCS surfaces the settle pasref as the Capture response's `connector_transaction_id`, so this is
/// **not** left to the caller: the auth pasref is read from
/// [`GlobalpaymentsRealexPaymentMetadata::auth_pasref`], which Authorize publishes and Capture
/// carries forward, and `connector_transaction_id` is only the fallback for payments that never had
/// a separate settle (see [`resolve_reference_pasref`]).
#[derive(Debug, Serialize)]
#[serde(rename = "request")]
pub struct GlobalpaymentsRealexVoidRequest {
    #[serde(rename = "@type")]
    pub request_type: String,
    #[serde(rename = "@timestamp")]
    pub timestamp: String,
    pub merchantid: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<Secret<String>>,
    /// The `<orderid>` of the transaction being voided, not a new one.
    pub orderid: String,
    /// The gateway reference returned by the original `auth`.
    pub pasref: String,
    /// One of the six documented reason codes; omitted entirely when the caller supplied none, in
    /// which case the gateway applies its `NOTGIVEN` default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoncode: Option<String>,
    pub sha1hash: Secret<String>,
}

impl GetSoapXml for GlobalpaymentsRealexVoidRequest {
    fn to_soap_xml(&self) -> String {
        // Mirrors the other flows: a serialization failure emits a minimal well-formed document
        // that the gateway answers with `502 Mandatory Fields missing`, rather than panicking.
        quick_xml::se::to_string_with_root("request", self).unwrap_or_else(|error| {
            tracing::error!(
                connector = "globalpayments_realex",
                ?error,
                "Failed to serialize the GlobalpaymentsRealex void request to XML"
            );
            "<request/>".to_string()
        })
    }
}

/// The `void` response is the **same document shape** as every other response on this API, so it
/// reuses the one response struct — including the tolerant `<batchid>` deserializer, which matters
/// here because a successful void returns `<batchid>0</batchid>` while a failure returns the small
/// error document with no `<batchid>` at all.
pub type GlobalpaymentsRealexVoidResponse = GlobalpaymentsRealexPaymentsResponse;

impl<T>
    TryFrom<
        GlobalpaymentsRealexRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for GlobalpaymentsRealexVoidRequest
where
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: GlobalpaymentsRealexRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;

        let auth = GlobalpaymentsRealexAuthType::try_from(&router_data.connector_config)?;

        // Exactly the same metadata channel Capture uses: Authorize publishes the original
        // `<orderid>` as `connector_metadata`, which comes back on `connector_feature_data`.
        let metadata = extract_followup_metadata(
            request.connector_feature_data.as_ref(),
            request.metadata.as_ref(),
        );

        // `<orderid>` must be the reference we originally sent — never the gateway echo, which is
        // prefixed (`_void_…` / `_settle_…`) on error documents. `merchant_void_id` (surfaced as
        // `connector_request_reference_id`) is accepted as a fallback for callers that echo the
        // original reference there.
        let order_id = match metadata.as_ref().map(|metadata| metadata.orderid.clone()) {
            Some(order_id) => sanitize_order_id(&order_id)?,
            None => sanitize_order_id(
                &router_data
                    .resource_common_data
                    .connector_request_reference_id,
            )
            .attach_printable(
                "GlobalpaymentsRealex void needs the original <orderid>: echo the Authorize \
                 response's connector_feature_data back on the void request, or set \
                 merchant_void_id to the original order id",
            )?,
        };

        // `<pasref>` must be the one the original `auth` minted, never the settle-minted pasref a
        // captured payment carries as its `connector_transaction_id` — see the struct doc.
        let pasref = resolve_reference_pasref(
            metadata.as_ref(),
            Some(request.connector_transaction_id.as_str()),
            REQUEST_TYPE_VOID,
        )?;

        let timestamp = current_timestamp()?;
        let merchant_id = auth.merchant_id.clone().expose();
        // No `<amount>` on the wire, so the amount and currency slots of the digest both stay
        // empty: `timestamp.merchantid.orderid...` (tech spec §12.2).
        let sha1hash = build_reference_request_hash(
            &timestamp,
            &merchant_id,
            &order_id,
            None,
            None,
            auth.shared_secret.peek(),
        );

        Ok(Self {
            request_type: REQUEST_TYPE_VOID.to_string(),
            timestamp,
            merchantid: auth.merchant_id,
            account: Some(auth.account),
            orderid: order_id,
            pasref,
            reasoncode: map_void_reason_code(request.cancellation_reason.as_deref())
                .map(str::to_string),
            sha1hash,
        })
    }
}

/// `result` → `AttemptStatus` for `void` (tech spec §9.4).
///
/// As with `auth` and `settle` there is no asynchronous state: a void either succeeds
/// (`00 Voided Successfully`) or fails outright, so `Pending` is never correct here. Every non-`00`
/// code is a plain `VoidFailed` carrying the gateway's own code and message — never a
/// transport-level error and never silently mapped to success.
///
/// Failure codes observed live, all as the small error document (HTTP 200, no `<sha1hash>`,
/// no `<batchid>`):
///
/// | Scenario | `result` | `message` |
/// |---|---|---|
/// | Voiding an already-voided transaction | `508` | `That transaction has already been voided.` |
/// | Voiding with the pasref a `settle` minted | `508` | `Original transaction not found.` |
/// | Unparsable `<pasref>` | `506` | `… does not conform to the schema` |
///
/// The documented `513 Can't void a settled transaction` could **not** be reproduced: an
/// `auth` + `settle` pair is still voidable through its *original* pasref (`00 Voided
/// Successfully`) because `settle` only queues the transaction into the open batch. `513` presumably
/// only appears once that batch has actually been closed, which a merchant cannot trigger on
/// demand. Either way it lands in the same `VoidFailed` branch as the codes above.
pub(super) fn map_void_attempt_status(result: &str) -> AttemptStatus {
    if result == RESULT_SUCCESS {
        AttemptStatus::Voided
    } else {
        AttemptStatus::VoidFailed
    }
}

impl TryFrom<ResponseRouterData<GlobalpaymentsRealexVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        value: ResponseRouterData<GlobalpaymentsRealexVoidResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = value;

        let auth = GlobalpaymentsRealexAuthType::try_from(&router_data.connector_config)
            .change_context(ConnectorError::ResponseHandlingFailed {
                context: response_error_context(&response, http_code),
            })?;

        // Same check-hash blueprint as `auth` and `settle`, and the same "no <sha1hash> on the
        // small 5xx error document" rule.
        let hash_verification = verify_response_hash(&response, auth.shared_secret.peek());

        let status = match hash_verification {
            HashVerification::Mismatch => AttemptStatus::IntegrityFailure,
            HashVerification::Verified | HashVerification::Skipped => {
                map_void_attempt_status(&response.result)
            }
        };

        if hash_verification == HashVerification::Mismatch {
            tracing::warn!(
                connector = "globalpayments_realex",
                order_id = ?response.orderid,
                "GlobalpaymentsRealex void response sha1hash did not match the computed digest"
            );
        }

        let message = response
            .message
            .clone()
            .unwrap_or_else(|| consts::NO_ERROR_MESSAGE.to_string());

        let void_response = if response.is_success()
            && hash_verification != HashVerification::Mismatch
        {
            // Keep the payment referenceable: a void response echoes a `<pasref>`, but fall back to
            // the one we sent if the gateway omits it.
            let void_pasref = response
                .pasref
                .clone()
                .unwrap_or_else(|| router_data.request.connector_transaction_id.clone());
            let resource_id = DomainResponseId::ConnectorTransactionId(void_pasref.clone());

            // Republish the follow-up metadata with the void marker set, so that a later PSync
            // can report `Voided` — a `query` is blind to voids and would otherwise keep
            // reporting the authorization leg (tech spec §12.4.5, and `map_psync_attempt_status`).
            //
            // `orderid` and `authcode` are carried over from the metadata the caller sent us,
            // falling back to the gateway echo and then to the request reference, so that a
            // caller which *replaces* its stored `connector_feature_data` with this block does
            // not lose the order id every follow-up flow depends on.
            let previous = extract_followup_metadata(
                router_data.request.connector_feature_data.as_ref(),
                router_data.request.metadata.as_ref(),
            );
            let order_id = previous
                .as_ref()
                .map(|metadata| metadata.orderid.clone())
                .or_else(|| response.orderid.clone())
                .unwrap_or_else(|| {
                    router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone()
                });
            let connector_metadata = serde_json::to_value(GlobalpaymentsRealexPaymentMetadata {
                orderid: order_id,
                // The ORIGINAL auth's authcode. A void response carries its own
                // (`000000`), which a later `rebate` must not use, so it is never read
                // from the response here.
                authcode: previous
                    .as_ref()
                    .and_then(|metadata| metadata.authcode.clone()),
                void_pasref: Some(void_pasref),
                // Likewise the ORIGINAL auth's pasref: a void mints its own, and republishing that
                // as `auth_pasref` would poison a later reversal. Falls back to the pasref this
                // request actually addressed, which the ladder already resolved to the auth one.
                auth_pasref: previous
                    .and_then(|metadata| metadata.auth_pasref)
                    .or_else(|| {
                        Some(router_data.request.connector_transaction_id.clone())
                            .map(|pasref| pasref.trim().to_string())
                            .filter(|pasref| !pasref.is_empty())
                    }),
            })
            .change_context(ConnectorError::ResponseHandlingFailed {
                context: Default::default(),
            })
            .attach_printable(
                "Failed to serialize the GlobalpaymentsRealex follow-up metadata \
                         (orderid / authcode / void_pasref / auth_pasref) on the void response",
            )?;

            Ok(PaymentsResponseData::TransactionResponse {
                resource_id,
                redirection_data: None,
                connector_metadata: Some(connector_metadata),
                mandate_reference: None,
                network_txn_id: response.srd.clone(),
                network_txn_link_id: None,
                connector_response_reference_id: response.orderid.clone(),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: http_code,
                payment_account_reference: None,
            })
        } else {
            Err(ErrorResponse {
                status_code: http_code,
                // The `<result>` code verbatim — e.g. `"513"` for an already-settled transaction.
                code: response.result.clone(),
                message: message.clone(),
                reason: response.message.clone(),
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: response.pasref.clone(),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data
            },
            response: void_response,
            ..router_data
        })
    }
}
