use super::*;

/// Orbital requires the **first 8 characters** of `orderID` to be unique per transaction,
/// so a reference may only travel verbatim when it is short enough that its first 8
/// characters are the whole thing. A longer reference is derived instead: `ORDER0000001`
/// and `ORDER0000002` are both charset-legal and both start `ORDER000`, which would
/// collide.
fn is_order_id_verbatim_safe(reference: &str) -> bool {
    !reference.is_empty()
        && reference.len() <= ORDER_ID_UNIQUE_PREFIX_LEN
        && !reference.starts_with(' ')
        && reference
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | ',' | '$' | '@' | '&' | ' '))
}

/// Render a digest in base-36 over [`ORDER_ID_DIGEST_ALPHABET`], most significant digit
/// first, to exactly `len` characters.
///
/// Base-36 rather than hex because only the leading 8 characters carry the uniqueness
/// requirement: hex gives those 8 characters 32 bits, base-36 gives them ~41.
fn encode_base36(bytes: &[u8], len: usize) -> String {
    let mut digits = vec![0_u8; len];
    for byte in bytes {
        let mut carry = usize::from(*byte);
        for digit in digits.iter_mut().rev() {
            let value = usize::from(*digit) * 256 + carry;
            *digit = u8::try_from(value % 36).unwrap_or(0);
            carry = value / 36;
        }
    }
    digits
        .into_iter()
        .map(|d| {
            ORDER_ID_DIGEST_ALPHABET
                .get(usize::from(d))
                .map_or('0', |b| char::from(*b))
        })
        .collect()
}

/// Orbital's `order.orderID` is at most 22 characters of `a-z A-Z 0-9 - , $ @ &` plus
/// space, may not start with a space, and its **first 8 characters must be unique per
/// transaction**. A UCS `connector_request_reference_id` is routinely longer than that and
/// carries `_`, which is outside the set.
///
/// Sanitising and truncating cannot satisfy the uniqueness rule, so this mirrors
/// `ilixium::derive_merchant_ref`: send the reference verbatim when it is short enough to
/// be unique on its own, otherwise derive a base-36 digest of it.
///
/// The derivation is deterministic, which is what lets PSync rebuild the same `orderID`
/// from the same reference without persisting a mapping. It is deliberately **not**
/// idempotent — a 22-character digest is longer than the verbatim limit, so re-deriving
/// from an already-derived value would hash it again. Nothing does that: both Authorize
/// and PSync derive from `connector_request_reference_id`, never from a previous output.
pub(super) fn build_order_id(
    reference: &str,
) -> Result<String, error_stack::Report<IntegrationError>> {
    if is_order_id_verbatim_safe(reference) {
        return Ok(reference.to_string());
    }

    if reference.trim().is_empty() {
        return Err(error_stack::report!(
            IntegrationError::MissingRequiredField {
                field_name: "connector_request_reference_id",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "JP Morgan Orbital requires a non-empty order.orderID".to_string(),
                    ),
                    ..Default::default()
                },
            }
        ));
    }

    Ok(encode_base36(
        &Sha256::digest(reference.as_bytes()),
        MAX_ORDER_ID_LEN,
    ))
}

/// Derive `order.retryTrace` from the attempt reference.
///
/// `retryTrace` is both the idempotency key and the only `/inquiry` lookup key, so a
/// collision inside Orbital's 48-hour window makes the gateway echo a different
/// payment's approval back as this payment's result. SHA-256 is used rather than a
/// short non-cryptographic hash because the modulo fold below keeps only the low bits,
/// which is exactly where a hash like FNV-1a is weakest.
///
/// The derivation must stay deterministic: PSync recomputes it from the same reference.
pub fn build_retry_trace(reference: &str) -> String {
    let digest = Sha256::digest(reference.as_bytes());
    // The digest is 32 bytes, so the first 8 always exist; fall back rather than panic.
    let leading = digest
        .get(..8)
        .and_then(|bytes| <[u8; 8]>::try_from(bytes).ok())
        .map_or(0_u64, u64::from_be_bytes);
    // Fold into [1e15, 1e16) so the value is numeric and exactly 16 characters.
    let trace = 1_000_000_000_000_000_u64 + (leading % 9_000_000_000_000_000_u64);
    trace.to_string()
}

/// Map UCS `capture_method` onto Orbital's `transType`.
pub(super) fn trans_type_for(
    capture_method: Option<CaptureMethod>,
) -> Result<&'static str, error_stack::Report<IntegrationError>> {
    match capture_method {
        // `SequentialAutomatic` is an auto-capture as far as this connector is
        // concerned; the framework groups it with `Automatic` in
        // `PaymentsSyncData::is_auto_capture`.
        None | Some(CaptureMethod::Automatic) | Some(CaptureMethod::SequentialAutomatic) => {
            Ok(TRANS_TYPE_AUTH_CAPTURE)
        }
        // Manual capture would send `transType: "A"`, holding funds at the issuer with
        // no way to settle or release them: Capture, Void and Refund are all
        // `not_implemented` for this connector. Refuse it rather than stranding an
        // authorization the caller cannot act on.
        Some(other) => Err(error_stack::report!(IntegrationError::NotSupported {
            message: format!("Capture method {other:?}"),
            connector: "jpmorganorbital",
            context: IntegrationErrorContext {
                suggested_action: Some(
                    "JP Morgan Orbital is integrated for one-time auto-capture card payments \
                     only. Use automatic capture."
                        .to_string(),
                ),
                ..Default::default()
            },
        })),
    }
}
