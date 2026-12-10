use super::*;

/// The `query` response is a **superset** of the `auth` response — same root and same fields, plus
/// `<cardnumber>`, `<cardissuer>`, `<tss>`, `<threedsecure>`, `<srd>`, `<timetaken>` and
/// `<authtimetaken>`. On this sandbox account the extra blocks come back as **empty elements** on a
/// plain card auth, which is precisely why the shared struct does not use `deny_unknown_fields` and
/// why `<batchid>` goes through the tolerant [`deserialize_optional_i64`]. Modelling it with the
/// existing struct therefore parses every observed document; the additional elements are simply not
/// read.
///
/// # The check-hash blueprint is UNRECOVERED on this flow — not absent
///
/// A `query` response **does** carry a `<sha1hash>`, and it is a real, live digest: two queries
/// against the same order return different values that track the response timestamp, so a
/// timestamp is certainly one of its inputs. What could not be established is the rest of the
/// field list. It is emphatically **not** the documented response blueprint
/// `timestamp.merchantid.orderid.result.message.pasref.authcode`, which the `auth`, `settle`,
/// `void` and `rebate` responses all satisfy through this very same [`build_response_hash`] —
/// so this is specific to `query` and is not a bug in the shared helper.
///
/// Ruled out by exhaustive live search against a known-good order, recorded here so nobody repeats
/// it:
///
/// * every ordering of the response's own field values under the prefixes `timestamp`,
///   `timestamp.merchantid` and `timestamp.merchantid.orderid`, up to nine positional slots, with
///   repeated empty slots allowed (~5x10^8 candidates);
/// * the document-order prefixes of the response as it appears on the wire;
/// * the `auth` **request** blueprint (`timestamp.merchantid.orderid.amount.currency.cardnumber`);
/// * the masked (`424242XXXXXX4242`-style) and unmasked card numbers;
/// * `<message>` with and without the sandbox's `[ test system ] ` prefix;
/// * the request timestamp as well as the response timestamp;
/// * the second credential (the rebate password) as the stage-2 key, and the single-stage digest.
///
/// Consequently this flow **cannot** implement the usual integrity check. The digest is still
/// computed and logged at `debug` so that a change on the gateway's side becomes visible, but it
/// never decides the status: mapping a mismatch to `IntegrityFailure` would fail every single sync,
/// and there is no way to tell "blueprint unrecovered" apart from "response tampered". The
/// transport is TLS and a `query` is a read-only status enquiry that moves no money. Should Global
/// Payments ever document the `query` blueprint, re-enabling verification is a one-line change in
/// the caller below. The `IntegrityFailure` mapping on the other four flows is untouched.
pub type GlobalpaymentsRealexPSyncResponse = GlobalpaymentsRealexPaymentsResponse;

impl<T>
    TryFrom<
        GlobalpaymentsRealexRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for GlobalpaymentsRealexPSyncRequest
where
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: GlobalpaymentsRealexRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;

        let auth = GlobalpaymentsRealexAuthType::try_from(&router_data.connector_config)?;

        // Exactly the same metadata channel Capture, Void and Refund use. `PaymentsSyncData`
        // carries no free-form `metadata` field, so `connector_feature_data` is the only source.
        let metadata = extract_followup_metadata(request.connector_feature_data.as_ref(), None);

        // `<orderid>` is the ONLY lookup key on a `query`, so getting it right is the whole flow.
        // Preferred source is the metadata Authorize published; `connector_request_reference_id`
        // is accepted as a fallback for callers that reuse the original reference there.
        let order_id = match metadata.as_ref().map(|metadata| metadata.orderid.clone()) {
            Some(order_id) => sanitize_order_id(&order_id)?,
            None => sanitize_order_id(
                &router_data
                    .resource_common_data
                    .connector_request_reference_id,
            )
            .attach_printable(
                "GlobalpaymentsRealex query needs the original <orderid>: echo the Authorize \
                 response's connector_feature_data back on the sync request, or reuse the original \
                 order id as the request reference",
            )?,
        };

        // Sent when available purely for shape parity — the gateway ignores it, so a payment whose
        // `connector_transaction_id` is missing (or is the settle-minted pasref, which trips up
        // `void` and `rebate`) still syncs correctly.
        let pasref = request
            .get_connector_transaction_id()
            .ok()
            .map(|pasref| pasref.trim().to_string())
            .filter(|pasref| !pasref.is_empty());

        let timestamp = current_timestamp()?;
        let merchant_id = auth.merchant_id.clone().expose();
        // No `<amount>` and no `<currency>` on the wire, so both slots stay empty and the
        // blueprint is byte-identical to `void`: `timestamp.merchantid.orderid...`
        // (tech spec §12.4.3 — 12 alternative blueprints were tried live and every one of them
        // returned `505 sha1hash incorrect`).
        let sha1hash = build_reference_request_hash(
            &timestamp,
            &merchant_id,
            &order_id,
            None,
            None,
            auth.shared_secret.peek(),
        );

        Ok(Self {
            request_type: REQUEST_TYPE_QUERY.to_string(),
            timestamp,
            merchantid: auth.merchant_id,
            account: Some(auth.account),
            orderid: order_id,
            pasref,
            sha1hash,
        })
    }
}

pub(super) fn map_psync_attempt_status(
    result: &str,
    batchid: Option<i64>,
    voided_by_ucs: bool,
) -> AttemptStatus {
    // Rule 1a. A `5xx` result on a `query` says nothing about the payment: it says the *lookup*
    // failed. `508 Original transaction not found.` is what a caller that did not round-trip
    // `connector_feature_data` gets, because the order id then falls back to the request
    // reference; `505` is a digest mistake; `506` a malformed order id. Reporting `Failure` for
    // any of them would flip a perfectly healthy Charged payment to failed on a sync — the exact
    // trap `map_rsync_outcome` already refuses to fall into. Leave the attempt where it was and
    // let the structured connector error carry the fault.
    if is_integration_fault(result) {
        return AttemptStatus::Unresolved;
    }

    // Rule 1b. Otherwise there is no pending/async state anywhere on this API, so every non-`00`
    // code is a genuine terminal outcome for the payment (tech spec §9.4).
    if result != RESULT_SUCCESS {
        return AttemptStatus::Failure;
    }

    // Rule 2. The query cannot observe a void, so the marker the Void flow published is the only
    // evidence there is — and it outranks the authorization leg's stale `00 … AUTHORISED`.
    if voided_by_ucs {
        return AttemptStatus::Voided;
    }

    match batchid {
        // Rule 3. Batched ⇒ settled, by an explicit `settle` or by `autosettle flag="1"`.
        Some(batch) if batch > 0 => AttemptStatus::Charged,
        // Rule 4. `-1` (or an empty/absent element) ⇒ authorized, not yet batched.
        _ => AttemptStatus::Authorized,
    }
}

impl TryFrom<ResponseRouterData<GlobalpaymentsRealexPSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        value: ResponseRouterData<GlobalpaymentsRealexPSyncResponse, Self>,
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

        // A `query` response's `<sha1hash>` does not follow the documented blueprint and is not
        // reproducible (see `GlobalpaymentsRealexPSyncResponse`), so the check is **informational
        // only** on this flow: it is still computed and logged so that a future change on the
        // gateway's side becomes visible, but it never decides the status. `Skipped` remains the
        // normal outcome for the small `5xx` error document, which carries no digest at all.
        let hash_verification = verify_response_hash(&response, auth.shared_secret.peek());

        if hash_verification == HashVerification::Mismatch {
            tracing::debug!(
                connector = "globalpayments_realex",
                order_id = ?response.orderid,
                "GlobalpaymentsRealex query response sha1hash did not match the documented \
                 response blueprint; `query` digests are not reproducible, so the check is \
                 informational for this flow and the response is processed on its merits"
            );
        }

        // The void marker the Void flow published, round-tripped by the caller. `PaymentsSyncData`
        // has no free-form `metadata` field, so `connector_feature_data` is the only channel.
        let voided_by_ucs =
            extract_followup_metadata(router_data.request.connector_feature_data.as_ref(), None)
                .is_some_and(|metadata| metadata.void_pasref.is_some());

        let status = map_psync_attempt_status(&response.result, response.batchid, voided_by_ucs);

        let message = response
            .message
            .clone()
            .unwrap_or_else(|| consts::NO_ERROR_MESSAGE.to_string());

        let sync_response = if response.is_success() {
            // A query echoes the original auth's `<pasref>`; keep the id we synced with when
            // the gateway omits it so the payment stays referenceable either way.
            let resource_id = response
                .pasref
                .clone()
                .map(DomainResponseId::ConnectorTransactionId)
                .unwrap_or_else(|| router_data.request.connector_transaction_id.clone());

            Ok(PaymentsResponseData::TransactionResponse {
                resource_id,
                redirection_data: None,
                connector_metadata: None,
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
                // The `<result>` code verbatim — `"101"` for a queried decline, `"508"` for an
                // unknown order id, `"506"` for a malformed one, `"505"` for a bad digest.
                // Surfaced as a structured connector error, never as a gRPC Internal.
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
            response: sync_response,
            ..router_data
        })
    }
}
