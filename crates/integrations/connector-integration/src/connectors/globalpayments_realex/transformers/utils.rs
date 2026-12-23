use super::*;

// =============================================================================
// HASHING (tech spec §3)
// =============================================================================

/// The debugging context a response-phase failure should carry.
///
/// This gateway answers **HTTP 200 for everything** — success, decline, bad digest and malformed
/// document alike — so the transport status tells an operator nothing and `<result>` / `<message>`
/// are the only signal there is. A `ResponseHandlingFailed` with an empty context is therefore
/// close to undebuggable: it says a response could not be handled, on a connector where every
/// response looks identical from the outside.
///
/// The order id is included because it is the only key that ties the failure back to a payment;
/// `<pasref>`, `<authcode>` and the digest are deliberately **not**, since this string is
/// appended to an error message that travels.
pub(super) fn response_error_context(
    response: &GlobalpaymentsRealexPaymentsResponse,
    http_code: u16,
) -> ResponseTransformationErrorContext {
    ResponseTransformationErrorContext {
        http_status_code: Some(http_code),
        additional_context: Some(format!(
            "GlobalpaymentsRealex answered result {} ({}) for order id {}",
            response.result,
            response.message.as_deref().unwrap_or("<no message>"),
            response.orderid.as_deref().unwrap_or("<no order id>"),
        )),
    }
}

/// Lowercase hex SHA-1 of the UTF-8 bytes of `input`.
///
/// SHA-1 is dictated by the RealEx wire protocol; it is not used here as a security primitive
/// of our own choosing.
pub(super) fn sha1_hex(input: &str) -> String {
    hex::encode(ring::digest::digest(
        &ring::digest::SHA1_FOR_LEGACY_USE_ONLY,
        input.as_bytes(),
    ))
}

/// The two-stage RealEx digest:
///
/// ```text
/// stage1 = SHA1_hex(field1 "." field2 "." … "." fieldN)
/// digest = SHA1_hex(stage1 "." sharedSecret)
/// ```
///
/// `fields` are joined verbatim; an absent field contributes an empty string but still emits its
/// separator, because the dots are positional.
pub(super) fn realex_digest(fields: &[&str], shared_secret: &str) -> String {
    let stage1 = sha1_hex(&fields.join("."));
    sha1_hex(&format!("{stage1}.{shared_secret}"))
}

/// Digest for the request types that reference an existing transaction rather than a card —
/// `settle` (Capture), `void` (Void) and `rebate` (Refund).
///
/// The blueprint is the same six positional slots as `auth`
/// (`timestamp.merchantid.orderid.amount.currency.cardnumber`), and every slot must mirror the
/// body **exactly**. The card-number slot is always empty here (no card data is ever sent on a
/// reference request), leaving these three shapes:
///
/// | Flow | `<amount>` on the wire | Stage-1 string |
/// |---|---|---|
/// | `void` | absent | `timestamp.merchantid.orderid...` |
/// | `settle` | present, **no** `currency` attribute | `timestamp.merchantid.orderid.<amount>..` |
/// | `rebate` | present, **with** a `currency` attribute | `timestamp.merchantid.orderid.<amount>.<currency>.` |
///
/// The `settle` and `void` variants were **verified live** against the sandbox while implementing
/// those flows; the documentation's partial-settle worked example is a placeholder and could not be
/// used (tech spec §16 item 6). Filling the amount slot while omitting `<amount>` — or filling the
/// currency slot on a `settle` — is rejected with `505 sha1hash incorrect`.
///
/// `rebate` is the only reference request that carries a `currency`, and it *always* carries one,
/// so it always fills both the amount and the currency slot (tech spec §12.3). Verified live.
pub(super) fn build_reference_request_hash(
    timestamp: &str,
    merchant_id: &str,
    order_id: &str,
    amount: Option<&str>,
    currency: Option<&str>,
    shared_secret: &str,
) -> Secret<String> {
    Secret::new(realex_digest(
        &[
            timestamp,
            merchant_id,
            order_id,
            amount.unwrap_or_default(),
            // `settle` and `void` carry no currency attribute, so they pass `None` and the slot
            // stays empty; `rebate` fills it. No reference request ever carries a card number, so
            // the last slot is always empty — but its separator is still emitted.
            currency.unwrap_or_default(),
            "",
        ],
        shared_secret,
    ))
}

/// Response digest blueprint: `timestamp.merchantid.orderid.result.message.pasref.authcode`,
/// computed from the values in the **response** — in particular the response's own `timestamp`,
/// which is server-local and routinely differs from the request's (tech spec §3.4).
pub(super) fn build_response_hash(
    response: &GlobalpaymentsRealexPaymentsResponse,
    shared_secret: &str,
) -> String {
    realex_digest(
        &[
            response.timestamp.as_deref().unwrap_or_default(),
            response.merchantid.as_deref().unwrap_or_default(),
            response.orderid.as_deref().unwrap_or_default(),
            response.result.as_str(),
            response.message.as_deref().unwrap_or_default(),
            response.pasref.as_deref().unwrap_or_default(),
            response.authcode.as_deref().unwrap_or_default(),
        ],
        shared_secret,
    )
}

pub(super) fn verify_response_hash(
    response: &GlobalpaymentsRealexPaymentsResponse,
    shared_secret: &str,
) -> HashVerification {
    match response.sha1hash.as_deref() {
        None => HashVerification::Skipped,
        Some(returned) => {
            let computed = build_response_hash(response, shared_secret);
            if computed.eq_ignore_ascii_case(returned) {
                HashVerification::Verified
            } else {
                HashVerification::Mismatch
            }
        }
    }
}

/// Build the value for the 3DS2 `Authorization: securehash …` header.
///
/// Deliberately shares only [`realex_digest`] with the XML flows — see [`Gp3ds2Digest`].
pub fn build_3ds2_securehash(digest: Gp3ds2Digest<'_>, shared_secret: &str) -> Secret<String> {
    let fields: Vec<&str> = match digest {
        Gp3ds2Digest::CheckVersion {
            timestamp,
            merchant_id,
            card_number,
        } => vec![timestamp, merchant_id, card_number],
        Gp3ds2Digest::InitiateAuthentication {
            timestamp,
            merchant_id,
            card_number,
            server_trans_id,
        } => vec![timestamp, merchant_id, card_number, server_trans_id],
        Gp3ds2Digest::ObtainAuthenticationData {
            timestamp,
            merchant_id,
            server_trans_id,
        } => vec![timestamp, merchant_id, server_trans_id],
    };

    Secret::new(realex_digest(&fields, shared_secret))
}

// =============================================================================
// FIELD FORMATTING HELPERS (tech spec §5)
// =============================================================================

/// `YYYYMMDDHHMMSS`, UTC, no separators. The gateway rejects anything more than 86400 s away from
/// its own clock. The same string is used for both the `@timestamp` attribute and the digest.
///
/// The clock is read through `common_utils::date_time` rather than `OffsetDateTime::now_utc`, so
/// every wall-clock read in connector code flows through one (record/replay-able) source; the
/// connector clippy.toml enforces this. [`DateFormat::YYYYMMDDHHmmss`] spells out the padding and
/// 24-hour defaults explicitly and renders byte-for-byte what this connector previously built by
/// hand — which matters because this string is hashed into the `sha1hash`, not merely sent.
pub(super) fn current_timestamp() -> Result<String, error_stack::Report<IntegrationError>> {
    date_time::format_date(date_time::now(), DateFormat::YYYYMMDDHHmmss).change_context(
        IntegrationError::RequestEncodingFailed {
            context: IntegrationErrorContext {
                additional_context: Some(
                    "Failed to format the current UTC time as YYYYMMDDHHMMSS for the \
                     GlobalpaymentsRealex request timestamp"
                        .to_string(),
                ),
                ..Default::default()
            },
        },
    )
}

/// The 3DS2 JSON API's `request_timestamp`: `yyyy-MM-ddTHH:mm:ss.SSSSSS`, UTC, **no** trailing
/// `Z` and no offset (the documented format is `yyyy-MM-ddTHH:mm:ss.SSS` with 3–6 fractional
/// digits; every worked example in the vendor docs uses 6).
///
/// Completely unrelated to the XML API's [`current_timestamp`] (`YYYYMMDDHHMMSS`). The two APIs
/// are never called with the same string, and this value additionally appears verbatim inside the
/// `securehash` — see [`Gp3ds2Digest`].
pub fn current_3ds2_timestamp() -> Result<String, error_stack::Report<IntegrationError>> {
    let format = time::macros::format_description!(
        "[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:6]"
    );
    date_time::now()
        .format(&format)
        .change_context(IntegrationError::RequestEncodingFailed {
            context: IntegrationErrorContext {
                additional_context: Some(
                    "Failed to format the current UTC time as yyyy-MM-ddTHH:mm:ss.SSSSSS for the \
                     GlobalpaymentsRealex 3DS2 request_timestamp"
                        .to_string(),
                ),
                ..Default::default()
            },
        })
}

/// `<orderid>` accepts `[a-zA-Z0-9_-]` only, 1–50 characters, and must be unique per attempt
/// (a reuse returns `501 … already been processed`). Anything outside the charset is replaced
/// with `-`, then the value is truncated.
pub fn sanitize_order_id(reference: &str) -> Result<String, error_stack::Report<IntegrationError>> {
    let sanitized: String = reference
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '-'
            }
        })
        .take(ORDER_ID_MAX_LEN)
        .collect();

    if sanitized.is_empty() {
        return Err(report!(IntegrationError::InvalidDataFormat {
            field_name: "connector_request_reference_id",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "GlobalpaymentsRealex <orderid> cannot be empty; it must be 1-50 characters \
                     of [a-zA-Z0-9_-]"
                        .to_string(),
                ),
                ..Default::default()
            },
        }));
    }

    Ok(sanitized)
}

/// Mints the `<orderid>` for a **new** payment: [`sanitize_order_id`] plus the
/// [`MINTED_ORDER_ID_MAX_LEN`] cap that keeps the refund leg addressable.
///
/// Every site that derives an order id from `connector_request_reference_id` goes through here, so
/// the Authorize request, the metadata the Authorize response publishes and the 3DS2 AReq all agree
/// byte for byte.
pub(super) fn mint_order_id(
    reference: &str,
) -> Result<String, error_stack::Report<IntegrationError>> {
    let sanitized = sanitize_order_id(reference)?;
    Ok(sanitized.chars().take(MINTED_ORDER_ID_MAX_LEN).collect())
}

/// RealEx expects the integer amount in the smallest unit of the currency, with no leading zeros,
/// no decimal point and no separators.
///
/// One documented exception: **JPY amounts must be multiplied by 100 before submission**, unlike
/// every other zero-exponent currency (tech spec §5.4). This could not be exercised against the
/// sandbox account, so it is implemented from the documentation and flagged here.
pub fn format_amount(
    amount: MinorUnit,
    currency: common_enums::Currency,
) -> Result<String, error_stack::Report<IntegrationError>> {
    let raw = amount.get_amount_as_i64();

    let adjusted = if currency == common_enums::Currency::JPY {
        raw.checked_mul(100).ok_or_else(|| {
            report!(IntegrationError::AmountConversionFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Overflow while applying the GlobalpaymentsRealex JPY x100 rule"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })
        })?
    } else {
        raw
    };

    if adjusted <= 0 {
        return Err(report!(IntegrationError::InvalidDataFormat {
            field_name: "amount",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "GlobalpaymentsRealex rejects zero or negative amounts (508 Zero, negative or \
                     insufficient amount specified)"
                        .to_string(),
                ),
                ..Default::default()
            },
        }));
    }

    Ok(adjusted.to_string())
}

/// Recovers the `<orderid>` / `<authcode>` that Authorize published as `connector_metadata`.
///
/// The gRPC layer hands the same JSON back on either `connector_feature_data` (where the Authorize
/// response emits it) or `metadata`, so both are accepted, in that order. This is the **single**
/// metadata channel for every follow-up flow — Capture and Void both go through here.
pub(super) fn extract_followup_metadata(
    connector_feature_data: Option<&SecretSerdeValue>,
    metadata: Option<&SecretSerdeValue>,
) -> Option<GlobalpaymentsRealexPaymentMetadata> {
    connector_feature_data.or(metadata).and_then(|value| {
        match serde_json::from_value::<GlobalpaymentsRealexPaymentMetadata>(value.peek().clone()) {
            Ok(metadata) => Some(metadata),
            Err(error) => {
                // Not fatal: the caller may be passing unrelated metadata, in which case the
                // order id falls back to the flow's own merchant reference below.
                tracing::warn!(
                    connector = "globalpayments_realex",
                    ?error,
                    "GlobalpaymentsRealex follow-up metadata did not contain an <orderid>; \
                     falling back to the request reference"
                );
                None
            }
        }
    })
}

/// Resolves the `<pasref>` a `void` or `rebate` must address.
///
/// The ladder is deliberate:
///
/// 1. [`GlobalpaymentsRealexPaymentMetadata::auth_pasref`] — the pasref the original `auth` minted,
///    which is the only one the gateway accepts on a reversal.
/// 2. `connector_transaction_id` — correct for auto-captured payments (no `settle` ever ran, so the
///    transaction id *is* the auth pasref) and for payments authorized before `auth_pasref` was
///    published, which must keep working.
/// 3. Neither — an actionable error naming the field, rather than a request guaranteed to `508`.
///
/// When both are present and disagree the metadata wins, because it is literally the `<pasref>` the
/// `auth` returned, whereas `connector_transaction_id` is whatever the caller last persisted — the
/// settle-minted pasref for a manually captured payment. The divergence is logged loudly: it is the
/// signature of exactly the bug this ladder exists to absorb.
pub(super) fn resolve_reference_pasref(
    metadata: Option<&GlobalpaymentsRealexPaymentMetadata>,
    connector_transaction_id: Option<&str>,
    request_type: &str,
) -> Result<String, error_stack::Report<IntegrationError>> {
    let metadata_pasref = metadata
        .and_then(|metadata| metadata.auth_pasref.as_deref())
        .map(str::trim)
        .filter(|pasref| !pasref.is_empty());
    let transaction_id = connector_transaction_id
        .map(str::trim)
        .filter(|pasref| !pasref.is_empty());

    if let (Some(metadata_pasref), Some(transaction_id)) = (metadata_pasref, transaction_id) {
        if metadata_pasref != transaction_id {
            tracing::warn!(
                connector = "globalpayments_realex",
                request_type = %request_type,
                metadata_pasref = %metadata_pasref,
                connector_transaction_id = %transaction_id,
                "GlobalpaymentsRealex was given two different pasrefs for the same payment; using \
                 the one from connector_feature_data, which is the <pasref> the original auth \
                 returned — the transaction id is most likely the pasref a settle minted, which the \
                 gateway rejects with 508 Original transaction not found."
            );
        }
    }

    metadata_pasref
        .or(transaction_id)
        .map(str::to_string)
        .ok_or_else(|| {
            report!(IntegrationError::MissingRequiredField {
                field_name: "connector_feature_data.auth_pasref",
                context: IntegrationErrorContext {
                    additional_context: Some(format!(
                        "GlobalpaymentsRealex {request_type} needs the <pasref> the original auth \
                         minted: echo the Authorize response's connector_feature_data back on the \
                         request, or set the connector_transaction_id to the authorization's pasref"
                    )),
                    ..Default::default()
                },
            })
        })
}

/// `query` result + `<batchid>` + the void marker in `connector_feature_data` → `AttemptStatus`
/// (tech spec §12.4.7).
///
/// The difficulty of this flow is that **a `query` echoes the original `auth` leg forever**:
/// `result`, `message`, `authcode` and `pasref` never change no matter what happens to the payment
/// afterwards. The only field that moves is `<batchid>`, which goes from `-1` (never batched) to a
/// positive batch id the moment the transaction is settled — by an explicit `settle` *or* by
/// `autosettle flag="1"` at auth time. Both were verified live.
///
/// Consequently a **void is invisible to the gateway response**: a voided authorization still
/// reads `00 … AUTHORISED` with the same batch id it had before, whether it was voided before or
/// after settlement. The gateway does store the void as its own transaction under a synthetic
/// `_void_<orderid>` order id (tech spec §12.4.6), but reading it would need a *second* HTTP
/// request, which the one-request-per-invocation `ConnectorIntegrationV2` PSync contract does not
/// allow.
///
/// Rule 2 closes that gap without a second request: when UCS performs the void itself, the Void
/// flow republishes [`GlobalpaymentsRealexPaymentMetadata::void_pasref`] as `connector_metadata`,
/// which the caller returns on the sync request as `connector_feature_data`. A `00` on the
/// authorization leg is **not** evidence that the payment is live, so the marker wins.
///
/// | # | Condition | Result |
/// |---|---|---|
/// | 1 | `result != "00"` | `Failure` |
/// | 2 | `00` and the void marker is present in `connector_feature_data` | `Voided` |
/// | 3 | `00` and `batchid > 0` | `Charged` |
/// | 4 | `00` and `batchid` is `-1`, `0` or absent | `Authorized` |
///
/// A response-digest mismatch does **not** map to `IntegrityFailure` on this flow — unlike
/// Authorize, Capture, Void and Refund, whose mapping is untouched. See
/// [`GlobalpaymentsRealexPSyncResponse`] for why the `query` blueprint could not be recovered.
///
/// Refund state is deliberately not derived here: a rebate is likewise invisible to a query, and in
/// UCS a refunded payment's attempt status stays `Charged` — refund state lives on the refund
/// object, not on the payment attempt.
///
/// # Residual limitation — an out-of-band void is still undetectable
///
/// Rule 2 only fires for a void **UCS itself performed**, and only when the caller round-trips
/// `connector_feature_data` from the Void response into the sync request. That round-trip is
/// already a hard requirement on this connector — Capture, Void and Refund all depend on the same
/// channel for the original `<orderid>` — so it is not a new obligation, but it is a real one: a
/// caller that drops the metadata gets `Authorized` / `Charged` back.
///
/// A void performed **out of band** — through the merchant portal, or by a different integration —
/// leaves no trace UCS can see. The only gateway-side evidence is the `_void_<orderid>` leg, and
/// reading it needs a second request this flow will not make. Such a payment keeps syncing as
/// `Authorized` / `Charged`. This is inherent to the API and is documented in tech spec §12.4.8.
///
/// # Why the attempt status UCS already holds is not an input
///
/// An earlier revision guarded on `RouterDataV2::resource_common_data`
/// (`PaymentFlowData::status`) instead of the metadata marker. That guard can never fire on the
/// gRPC surface: `PaymentServiceGetRequest`
/// (`crates/types-traits/grpc-api-types/proto/payment.proto`) carries no attempt status, and
/// `impl ForeignTryFrom<(PaymentServiceGetRequest, ..)> for PaymentFlowData`
/// (`crates/types-traits/domain_types/src/types.rs`) hard-codes `status: AttemptStatus::Pending`.
/// Dead guards that read as safety are worse than no guard, so it was removed rather than left in
/// place. Carrying the current attempt status on the sync request is the proper long-term fix, but
/// it is a proto and shared-domain change and therefore out of scope for this connector.
/// Result codes that describe **our request**, not the transaction it was about.
///
/// The `5xx` family on this API is the integration-error family: `502` mandatory field missing,
/// `503` request type not allowed for this merchant, `505` bad `sha1hash` *or* bad rebate password,
/// `506` malformed element, `508` no such transaction. Every one of them means the gateway refused
/// to act on the request — none is a statement about the payment or the refund.
///
/// Two flows read this, for the same reason. On `query` it prevents a sync from overwriting a known
/// status. On `rebate` it prevents a **credential misconfiguration** from being recorded as a
/// permanently failed refund: `505 The refund password you entered was incorrect.` is a wrong
/// `api_secret`, and burning the refund to a terminal `Failure` leaves an operator with a record
/// that cannot be retried once the credential is fixed.
pub(super) fn is_integration_fault(result: &str) -> bool {
    matches!(result, "502" | "503" | "505" | "506" | "508")
}

// =============================================================================
// CARD SCHEME (the `MASTERCARD` half of the divergence)
// =============================================================================

/// Card scheme vocabulary of the **3DS2 JSON API**.
///
/// Mastercard is `MASTERCARD` here and `MC` on the XML API
/// ([`super::transformers::map_card_type`]). Both are correct for their own API and **must not**
/// be unified — a single payment sends both values, one per leg.
pub fn map_3ds2_scheme<T>(
    card: &Card<T>,
) -> Result<&'static str, error_stack::Report<IntegrationError>>
where
    T: PaymentMethodDataTypes,
{
    // Prefer the network the caller supplied; fall back to BIN detection. Never guess a brand —
    // the 3DS2 API cross-validates `scheme` against the PAN and answers `501 Not Implemented`
    // for a scheme it does not support.
    if let Some(network) = card.card_network.as_ref() {
        return match network {
            CardNetwork::Visa => Ok("VISA"),
            CardNetwork::Mastercard => Ok("MASTERCARD"),
            CardNetwork::AmericanExpress => Ok("AMEX"),
            CardNetwork::DinersClub => Ok("DINERS"),
            CardNetwork::Discover => Ok("DISCOVER"),
            CardNetwork::JCB => Ok("JCB"),
            unsupported => Err(report!(IntegrationError::NotImplemented(
                format!(
                    "Card network {unsupported:?} is not supported by the GlobalpaymentsRealex \
                     3DS2 API"
                ),
                IntegrationErrorContext::default(),
            ))),
        };
    }

    match get_card_issuer(card.card_number.peek())? {
        CardIssuer::Visa => Ok("VISA"),
        CardIssuer::Master => Ok("MASTERCARD"),
        CardIssuer::AmericanExpress => Ok("AMEX"),
        CardIssuer::DinersClub => Ok("DINERS"),
        CardIssuer::Discover => Ok("DISCOVER"),
        CardIssuer::JCB => Ok("JCB"),
        unsupported => Err(report!(IntegrationError::NotImplemented(
            format!(
                "Card issuer {unsupported} is not supported by the GlobalpaymentsRealex 3DS2 API"
            ),
            IntegrationErrorContext::default(),
        ))),
    }
}

// =============================================================================
// BASE64 (the ACS is inconsistent about which alphabet it uses)
// =============================================================================

/// Decode a base64 payload that may be standard or URL-safe, padded or not.
///
/// Global Payments emits `threeDSMethodData` as **base64url, unpadded**, while an ACS `cres` is
/// typically **standard** base64 and is sometimes padded. Rather than guessing per field, try
/// every engine — the four alphabets are mutually compatible on well-formed input, so the first
/// one that decodes is the right one.
pub fn decode_base64_tolerant(input: &str) -> Option<Vec<u8>> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    consts::BASE64_ENGINE_URL_SAFE_NO_PAD
        .decode(trimmed)
        .or_else(|_| consts::BASE64_ENGINE_URL_SAFE.decode(trimmed))
        .or_else(|_| consts::BASE64_ENGINE_STD_NO_PAD.decode(trimmed))
        .or_else(|_| consts::BASE64_ENGINE.decode(trimmed))
        .ok()
}

/// Decode a base64 payload and read `threeDSServerTransID` out of the JSON it wraps.
///
/// Serves both browser returns: the ACS echo of `threeDSMethodData` after device profiling and
/// the `cres` it posts after a challenge. Both are base64 JSON objects carrying that key.
pub fn server_trans_id_from_encoded(encoded: &str) -> Option<String> {
    let decoded = decode_base64_tolerant(encoded)?;
    let value: serde_json::Value = serde_json::from_slice(&decoded).ok()?;
    value
        .get("threeDSServerTransID")
        .and_then(|id| id.as_str())
        .map(str::to_owned)
}

/// Pull a string field out of the form body hyperswitch forwarded on
/// `redirect_response.payload`.
///
/// The payload is the ACS's `application/x-www-form-urlencoded` POST decoded into a JSON object,
/// so every value arrives as a string.
pub(super) fn payload_field(payload: &serde_json::Value, field: &str) -> Option<String> {
    payload
        .get(field)
        .and_then(|value| value.as_str())
        .map(str::to_owned)
        .filter(|value| !value.is_empty())
}

// =============================================================================
// SHARED REQUEST-BUILDING HELPERS
// =============================================================================

pub(super) fn missing(field_name: &'static str) -> error_stack::Report<IntegrationError> {
    report!(IntegrationError::MissingRequiredField {
        field_name,
        context: IntegrationErrorContext::default(),
    })
}

/// Extract the raw card, rejecting every other payment method.
pub(super) fn require_card<
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
>(
    payment_method_data: &Option<PaymentMethodData<T>>,
) -> Result<Card<T>, error_stack::Report<IntegrationError>> {
    match payment_method_data {
        Some(PaymentMethodData::Card(card)) => Ok(card.clone()),
        Some(_) => Err(report!(IntegrationError::NotSupported {
            message: "3DS2 authentication is only supported for cards".to_string(),
            connector: "globalpayments_realex",
            context: IntegrationErrorContext::default(),
        })),
        None => Err(missing("payment_method_data")),
    }
}

/// The notification URL both browser returns are built from.
///
/// `router_return_url` is unusable here: it is absent on the `Authenticate` leg and it routes to
/// `PaymentRedirectSync` rather than to the completion handler. If `continue_redirection_url` is
/// absent we fail fast rather than sending a placeholder the ACS can never come back through —
/// the shopper would sit on the ACS page forever and the payment would never resolve.
pub(super) fn require_continue_redirection_url(
    continue_redirection_url: Option<&url::Url>,
) -> Result<url::Url, error_stack::Report<IntegrationError>> {
    continue_redirection_url
        .cloned()
        .ok_or_else(|| missing("continue_redirection_url"))
}

/// Rejects anything that is not a syntactically valid 3DS Server transaction id.
///
/// This value arrives inside a base64 blob the **browser** posts back, and it is then interpolated
/// into the results URL — `{base}/3ds2/authentications/{sid}?merchant_id=…&request_timestamp=…` —
/// and hashed into the `securehash`. It cannot be percent-encoded on the way in, because the
/// gateway hashes and matches the unencoded value, so the only safe handling is to refuse anything
/// that is not the shape EMVCo defines: a UUID.
///
/// Without this, a `/`, `?`, `#` or `&` in the field rewrites the request — a `?` alone drops the
/// digest-covered `request_timestamp` into the previous component and turns a valid call into one
/// the gateway rejects, while `../` walks to a different endpoint entirely.
///
/// **Residual risk this does *not* close:** a well-formed id belonging to a *different* payment is
/// still accepted, because `PaymentsPostAuthenticateData` carries no server-side copy of the id to
/// compare against (no `authentication_data`, no metadata channel) and the results document echoes
/// no merchant reference either. Binding the id to the payment needs the caller to carry it from
/// the `Authenticate` leg into the `PostAuthenticate` request; that is a contract change, tracked
/// separately, not something this connector can enforce alone.
pub(super) fn validate_server_trans_id(
    server_trans_id: &str,
) -> Result<(), error_stack::Report<IntegrationError>> {
    let is_uuid_shaped = server_trans_id.len() == 36
        && server_trans_id.as_bytes().iter().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                *b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        });

    if is_uuid_shaped {
        return Ok(());
    }

    Err(report!(IntegrationError::InvalidDataFormat {
        field_name: "redirect_response.payload.cres.threeDSServerTransID",
        context: IntegrationErrorContext {
            additional_context: Some(
                "threeDSServerTransID is not a well-formed UUID; it is interpolated into the \
                 results URL and hashed into the securehash, so a malformed value is refused \
                 rather than sent"
                    .to_string(),
            ),
            ..Default::default()
        },
    }))
}
