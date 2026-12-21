use super::*;

// ============================================================================
// WEBHOOK (AsiaPay "Data Feed" — inbound gateway → UCS notification, POST
// application/x-www-form-urlencoded; tech spec §7)
// ============================================================================

/// AsiaPay "Data Feed" notification body — the server-to-server POST AsiaPay
/// makes to the merchant's registered Data Feed URL with the transaction
/// result. The body is URL-encoded (`k=v&...`), so it is parsed with
/// `serde_urlencoded`, consistent with this connector's other URL-encoded
/// surfaces. EVERY field is `Option` on purpose: the feed also carries large
/// optional blocks the integration ignores (card info `panFirst4`/`panLast4`,
/// MPS, SchedulePay/MemberPay VAS, eWallet, promo, installment, rewards,
/// `threeDSVersion` — unknown keys are skipped by the deserializer), and a
/// degraded feed must still parse so the stateless ParseEvent phase can answer
/// "who is this about" — `verify_webhook_source` is where missing signature
/// fields become errors.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AsiapayWebhookBody {
    /// `0` = succeeded, `1` = failure, `2` = pending.
    #[serde(rename = "successcode", alias = "SuccessCode")]
    pub success_code: Option<String>,
    /// Payment result code (bank outcome) — the error-code carrier on failure.
    pub prc: Option<String>,
    /// System result code (component that produced the outcome).
    pub src: Option<String>,
    #[serde(rename = "Ord")]
    pub ord: Option<String>,
    #[serde(rename = "Holder")]
    pub holder: Option<String>,
    /// Echo of the merchant order reference (the `orderRef` sent on Authorize).
    #[serde(rename = "Ref", alias = "ref", alias = "orderRef")]
    pub order_ref: Option<String>,
    /// AsiaPay's payment-gateway reference — the `connector_transaction_id`.
    #[serde(rename = "PayRef", alias = "payRef")]
    pub pay_ref: Option<String>,
    /// Major-unit amount string (e.g. "80.00").
    #[serde(rename = "Amt", alias = "amt")]
    pub amt: Option<String>,
    /// Numeric ISO-4217 currency code (e.g. "344").
    #[serde(rename = "Cur", alias = "cur")]
    pub cur: Option<String>,
    /// Human-readable result remark — the error-message carrier on failure.
    pub remark: Option<String>,
    /// Acquirer authorization id.
    #[serde(rename = "AuthId", alias = "authId")]
    pub auth_id: Option<String>,
    pub eci: Option<String>,
    /// 3-D Secure payer-authentication result (Y/N/P/A/U; with 3DS 2.0 also
    /// C/R). Part of the `secureHash` signing string.
    #[serde(rename = "payerAuth")]
    pub payer_auth: Option<String>,
    #[serde(rename = "sourceIp")]
    pub source_ip: Option<String>,
    #[serde(rename = "ipCountry")]
    pub ip_country: Option<String>,
    #[serde(rename = "payMethod")]
    pub pay_method: Option<String>,
    #[serde(rename = "cardIssuingCountry")]
    pub card_issuing_country: Option<String>,
    /// Channel the transaction came through (`DPC`).
    #[serde(rename = "channelType")]
    pub channel_type: Option<String>,
    /// The signature: hex digest of
    /// `src|prc|successcode|Ref|PayRef|Cur|Amt|payerAuth|<secure hash secret>`.
    #[serde(rename = "secureHash")]
    pub secure_hash: Option<String>,
    #[serde(rename = "AlertCode", alias = "alertCode")]
    pub alert_code: Option<String>,
    /// Merchant id the feed was issued for — cross-checked against the
    /// configured credentials during source verification.
    #[serde(rename = "MerchantId", alias = "merchantId")]
    pub merchant_id: Option<String>,
    /// AsiaPay transaction timestamp (`yyyy-MM-dd HH:mm:ss.S`). There is no
    /// transaction-time carrier on `WebhookDetailsResponse`, so it surfaces
    /// only inside `raw_connector_response`.
    #[serde(rename = "TxTime", alias = "txTime")]
    pub tx_time: Option<String>,
    /// Optional compatibility field retained during deserialization. It is not
    /// part of the documented Data Feed Output contract, so event typing and
    /// payment processing deliberately ignore it. Query reconciles orderStatus.
    #[serde(rename = "orderStatus")]
    pub order_status: Option<String>,
}

/// Parse the URL-encoded data-feed body. Shared by every `IncomingWebhook`
/// member (each receives the raw bytes independently and must tolerate the
/// same degraded shapes).
pub fn parse_asiapay_webhook_body(
    bytes: &[u8],
) -> Result<AsiapayWebhookBody, error_stack::Report<WebhookError>> {
    serde_urlencoded::from_bytes(bytes)
        .map_err(|_| error_stack::report!(WebhookError::WebhookBodyDecodingFailed))
        .attach_printable(
            "asiapay: data-feed webhook body was not a valid \
         application/x-www-form-urlencoded payload",
        )
}

/// Map a parsed data-feed body to the UCS payment attempt status.
/// AsiaPay's Data Feed Output documents `successcode` as its outcome: `0` is
/// succeeded, `1` is failure, and `2` is pending. An unrecognised or missing
/// code is also non-terminal; PSync or a later verified feed must reconcile it.
/// The documented output has no `orderStatus`, so an undeclared extra field
/// cannot refine a successful notification into Authorized or PartialCharged.
/// Exhaustive over the named AsiapaySuccessCode variants on purpose — no `_`
/// arm. The body's success_code stays a raw String because the exact bytes are
/// re-signed for secureHash verification; typed classification is done here.
pub fn map_asiapay_payment_webhook_status(body: &AsiapayWebhookBody) -> AttemptStatus {
    match body
        .success_code
        .as_deref()
        .map(AsiapaySuccessCode::from_wire)
    {
        Some(AsiapaySuccessCode::Succeeded) => AttemptStatus::Charged,
        Some(AsiapaySuccessCode::Failed) => AttemptStatus::Failure,
        Some(AsiapaySuccessCode::Pending) | Some(AsiapaySuccessCode::Other) | None => {
            AttemptStatus::Pending
        }
    }
}

/// Map a parsed data-feed body to the UCS `EventType`, independently of secrets.
/// Succeeded is a payment success and failed is a payment failure. This feed
/// produces no refund events; refund outcomes are reconciled through RSync.
/// Pending, an unrecognised value, and a missing `successcode` are not
/// UCS-modelled events. Infallible on purpose — ParseEvent degrades an
/// unclassifiable feed instead of rejecting it before HandleEvent can verify it.
pub fn map_asiapay_webhook_event_type(body: &AsiapayWebhookBody) -> EventType {
    match body
        .success_code
        .as_deref()
        .map(AsiapaySuccessCode::from_wire)
    {
        Some(AsiapaySuccessCode::Succeeded) => EventType::PaymentIntentSuccess,
        Some(AsiapaySuccessCode::Failed) => EventType::PaymentIntentFailure,
        Some(AsiapaySuccessCode::Pending) | Some(AsiapaySuccessCode::Other) | None => {
            EventType::IncomingWebhookEventUnspecified
        }
    }
}

/// Recompute the data-feed `secureHash` for source verification.
///
/// Signing string (tech spec §7, "Data Feed Validation"):
/// `src|prc|successcode|Ref|PayRef|Cur|Amt|payerAuth|<Secure Hash Secret>`,
/// digested with the same `AsiapaySecureHashAlgorithm` the Authorize request
/// signing uses (`sign_payment_request`) — both sides come from the
/// `secure_hash_algorithm` credential and must match the merchant admin
/// panel's Secure Hash setting (SHA-1 is the gateway default). Returns
/// `WebhookError::WebhookSourceVerificationFailed` when any signing-string
/// field is absent — a feed missing a signed field cannot be verified, only
/// rejected.
pub fn compute_asiapay_webhook_secure_hash(
    body: &AsiapayWebhookBody,
    secure_hash_secret: &str,
    secure_hash_algorithm: AsiapaySecureHashAlgorithm,
) -> Result<String, error_stack::Report<WebhookError>> {
    let required = |value: &Option<String>, field_name: &'static str| {
        value
            .clone()
            .ok_or_else(|| error_stack::report!(WebhookError::WebhookSourceVerificationFailed))
            .attach_printable_lazy(|| {
                format!(
                    "asiapay: data-feed body is missing `{field_name}`, which is part of the \
                     secureHash signing string; cannot verify the webhook source"
                )
            })
    };

    let src = required(&body.src, "src")?;
    let prc = required(&body.prc, "prc")?;
    let success_code = required(&body.success_code, "successcode")?;
    let order_ref = required(&body.order_ref, "Ref")?;
    let pay_ref = required(&body.pay_ref, "PayRef")?;
    let cur = required(&body.cur, "Cur")?;
    let amt = required(&body.amt, "Amt")?;
    let payer_auth = required(&body.payer_auth, "payerAuth")?;

    let signing_string = format!(
        "{src}|{prc}|{success_code}|{order_ref}|{pay_ref}|{cur}|{amt}|{payer_auth}|{secure_hash_secret}"
    );
    secure_hash_digest(secure_hash_algorithm, &signing_string)
        .change_context(WebhookError::WebhookSourceVerificationFailed)
}

/// Resolve the data feed's `Amt`/`Cur` pair into `Money` (major-unit string →
/// `MinorUnit` via the connector's own StringMajorUnit converter — the same
/// inverse direction `parse_echoed_amount` uses for the flow responses).
/// `Ok(None)` when a key is absent, or when `Cur` is a code outside the
/// supported currency table: a webhook feed must never hard-fail amount
/// bookkeeping, and PSync stays the amount authority. An `Amt` that IS present
/// (with a known currency) but unparsable is genuinely corrupt →
/// `WebhookAmountConversionFailed`.
pub fn parse_asiapay_webhook_amount(
    amt: Option<&str>,
    cur: Option<&str>,
) -> Result<Option<Money>, error_stack::Report<WebhookError>> {
    let currency = match cur.and_then(crate::utils::currency_from_iso_4217_numeric) {
        Some(currency) => currency,
        None => return Ok(None),
    };
    let amt = match amt {
        Some(amt) => amt,
        None => return Ok(None),
    };
    let echoed: StringMajorUnit =
        serde_json::from_value(serde_json::Value::String(amt.to_string())).map_err(|_| {
            error_stack::report!(WebhookError::WebhookAmountConversionFailed {
                reason: format!(
                    "asiapay: data-feed Amt `{amt}` is not a valid {currency:?} major-unit \
                     amount string"
                ),
            })
        })?;
    AsiapayAmountConvertor::convert_back(echoed, currency)
        .map(Some)
        .map_err(|conversion_error| {
            error_stack::report!(WebhookError::WebhookAmountConversionFailed {
                reason: format!(
                    "asiapay: could not convert data-feed Amt `{amt}` ({conversion_error:?})"
                ),
            })
        })
}
