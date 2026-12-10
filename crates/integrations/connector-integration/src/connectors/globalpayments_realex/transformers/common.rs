use super::*;

/// Root element `type` attribute for the PSync flow. A `query` reads back the state of an existing
/// transaction; it is undocumented but verified live, and it is the only status-enquiry operation
/// this API exposes (tech spec §12.4).
pub const REQUEST_TYPE_QUERY: &str = "query";
/// `<orderid>` maximum length accepted by the gateway.
pub(super) const ORDER_ID_MAX_LEN: usize = 50;

/// The longest order id this connector will ever **mint**.
///
/// `<orderid>` itself accepts [`ORDER_ID_MAX_LEN`] characters, but a refund can only ever be read
/// back under `_rebate_<orderid>` (see [`REBATE_LEG_ORDER_ID_PREFIX`]), and that synthetic id has
/// to fit in the same 50. Minting anything longer produces a payment that authorizes, captures and
/// refunds perfectly and is then **unsyncable** — every RSync on it fails the length check at the
/// far end of the flow, long after the order id could have been chosen differently.
///
/// So the prefix is paid for up front, at the one place the id is chosen. Order ids that arrive
/// from stored metadata are still round-tripped at full length by [`sanitize_order_id`]: truncating
/// those would change an id the gateway has already accepted.
pub(super) const MINTED_ORDER_ID_MAX_LEN: usize =
    ORDER_ID_MAX_LEN - REBATE_LEG_ORDER_ID_PREFIX.len();
/// Success result code. Every other value is a decline or an error (tech spec §9).
pub(super) const RESULT_SUCCESS: &str = "00";

// =============================================================================
// AUTH
// =============================================================================

/// RealEx credentials, sourced from the `MultiAuthKey` connector auth type.
///
/// | UCS field    | RealEx name                | Used by                          |
/// |--------------|----------------------------|----------------------------------|
/// | `api_key`    | Shared Secret              | every request/response digest    |
/// | `key1`       | Merchant ID                | `<merchantid>` + digest          |
/// | `key2`       | Account (sub-account)      | `<account>`                      |
/// | `api_secret` | Refund / Rebate password   | `<refundhash>` on `rebate` only  |
#[derive(Debug, Clone)]
pub struct GlobalpaymentsRealexAuthType {
    pub shared_secret: Secret<String>,
    pub merchant_id: Secret<String>,
    pub account: Secret<String>,
    /// The **Rebate** password. Consumed by the Refund flow alone, as the sole input to
    /// `<refundhash>` (see [`build_refund_password_hash`]) — never by `<sha1hash>`, which is
    /// always keyed on `shared_secret`.
    pub refund_password: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for GlobalpaymentsRealexAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::GlobalpaymentsRealex {
                shared_secret,
                merchant_id,
                account,
                refund_password,
                ..
            } => Ok(Self {
                shared_secret: shared_secret.clone(),
                merchant_id: merchant_id.clone(),
                account: account.clone(),
                refund_password: refund_password.clone(),
            }),
            _ => Err(report!(IntegrationError::FailedToObtainAuthType {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Expected ConnectorSpecificConfig::GlobalpaymentsRealex containing \
                         shared_secret, merchant_id, account and refund_password"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })),
        }
    }
}

// =============================================================================
// CONNECTOR METADATA (carried from Authorize to the follow-up flows)
// =============================================================================

/// The values a follow-up `settle` / `void` / `rebate` / `query` needs that are **not** carried by
/// any standard UCS field.
///
/// RealEx requires the **original** `<orderid>` — and, for `rebate`, the original `<authcode>` —
/// verbatim, and it requires the pasref the original `auth` minted for `void` and `rebate`. None of
/// them can be regenerated at capture time (a fresh timestamp-derived order id is rejected), so
/// Authorize publishes them as `connector_metadata`, which the gRPC layer surfaces as
/// `connector_feature_data` on the Authorize response and accepts back on every follow-up request.
///
/// The auth pasref is carried here rather than read from `connector_transaction_id` because that
/// field stops being the auth pasref the moment a manual capture happens: a `settle` mints a **new**
/// pasref, which becomes the Capture response's `connector_transaction_id`, and a `void` / `rebate`
/// sent with it answers `508 Original transaction not found.` (see [`Self::auth_pasref`]).
///
/// Tech spec §14.5 ("what to persist").
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GlobalpaymentsRealexPaymentMetadata {
    /// The `<orderid>` **we sent** on the original `auth` (not the gateway's echo, which is
    /// prefixed with `_settle_` on some error documents).
    pub orderid: String,
    /// `<authcode>` from the original `auth` response. Optional because a `5xx` auth carries none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authcode: Option<String>,
    /// The `<pasref>` a successful `void` minted, republished by the Void flow.
    ///
    /// **This is the only way PSync can tell that a payment was voided.** A `query` echoes the
    /// authorization leg forever and is completely blind to a void (tech spec §12.4.5), so without
    /// this marker a voided payment syncs as `Authorized` / `Charged`. See
    /// [`map_psync_attempt_status`].
    ///
    /// It carries the void leg's gateway reference rather than a bare boolean because that
    /// reference is independently useful — it is the id of the `_void_<orderid>` transaction the
    /// gateway stores (tech spec §12.4.6) — and costs nothing extra to persist.
    ///
    /// Additive and optional on purpose: metadata written by the already-shipped Authorize,
    /// Capture and Refund flows carries no such field and must keep deserializing unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub void_pasref: Option<String>,
    /// The `<pasref>` the **original `auth`** minted — the only pasref `void` and `rebate` accept.
    ///
    /// `connector_transaction_id` cannot be trusted for this after a manual capture: a `settle`
    /// mints its own pasref, UCS surfaces *that* one as the Capture response's transaction id, and
    /// a caller that persists it then sends it back on the reversal. Verified live: `void` and
    /// `rebate` both answer `508 Original transaction not found.` for the settle-minted pasref and
    /// `00` for this one (tech spec §12.2, §12.3). With auto-capture there is no separate settle,
    /// so the two values coincide and nothing was ever wrong there — which is why only the
    /// manual-capture path was broken.
    ///
    /// Additive and optional on purpose: metadata written before this field existed carries no
    /// `auth_pasref`, and those payments must keep working through the
    /// `connector_transaction_id` fallback in [`resolve_reference_pasref`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_pasref: Option<String>,
}

/// Outcome of verifying `<sha1hash>` on a response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HashVerification {
    /// The response carried a `<sha1hash>` and it matched.
    Verified,
    /// The response carried no `<sha1hash>` — this is normal for `5xx` error documents, which are
    /// a smaller shape with no digest (tech spec §10.2). Verification is *skipped*, not failed.
    Skipped,
    /// A digest was present and did not match what we computed.
    Mismatch,
}

// -----------------------------------------------------------------------------
// 3DS2 JSON API digests (separate API — see the 3DS2 section below)
// -----------------------------------------------------------------------------

/// The `Authorization: securehash <digest>` blueprints of the Global Payments **3DS2 JSON API**.
///
/// The JSON API reuses the XML API's two-stage SHA-1 primitive ([`realex_digest`]) and the same
/// Shared Secret, but **nothing else**: different field lists, a different timestamp format
/// ([`current_3ds2_timestamp`]) and a different card-scheme vocabulary
/// (`MASTERCARD`, not the XML `MC` — see [`map_card_type`] and
/// [`map_3ds2_scheme`]).
///
/// Blueprints (source: `sources/source_2_3d_secure_two.md` § "Generate hash"):
///
/// | Call | Stage-1 string |
/// |---|---|
/// | `POST /3ds2/protocol-versions` | `request_timestamp.merchant_id.cardnumber` |
/// | `POST /3ds2/authentications` | `request_timestamp.merchant_id.cardnumber.server_trans_id` |
/// | `GET  /3ds2/authentications/{sid}` | `request_timestamp.merchant_id.server_trans_id` |
///
/// The `request_timestamp` slot must be **byte-identical** to the one the request body (or query
/// string) carries; see the blocking comments on each flow's `build_request_v2`.
#[derive(Debug, Clone, Copy)]
pub enum Gp3ds2Digest<'a> {
    /// *Check version* — `POST /3ds2/protocol-versions`.
    CheckVersion {
        timestamp: &'a str,
        merchant_id: &'a str,
        card_number: &'a str,
    },
    /// *Initiate authentication* — `POST /3ds2/authentications`.
    InitiateAuthentication {
        timestamp: &'a str,
        merchant_id: &'a str,
        card_number: &'a str,
        server_trans_id: &'a str,
    },
    /// *Obtain authentication data* — `GET /3ds2/authentications/{server_trans_id}`.
    ObtainAuthenticationData {
        timestamp: &'a str,
        merchant_id: &'a str,
        server_trans_id: &'a str,
    },
}

/// `<amount currency="EUR">1001</amount>` — text content plus a currency attribute.
///
/// `currency` is the [`common_enums::Currency`] enum: it serialises `UPPERCASE`, which is
/// byte-identical to the `to_string()` that feeds the SHA-1 digest, so the wire form and the hash
/// input cannot drift apart.
///
/// `value` is deliberately a pre-rendered `String` rather than a [`MinorUnit`]. It is built by
/// [`format_amount`], which is not a plain integer rendering: it applies the documented JPY x100
/// rule and refuses zero/negative amounts. Letting serde render a `MinorUnit` here would silently
/// drop both — a JPY payment would go out at a hundredth of its intended value — and would also
/// break the rule that every digest input is byte-identical to what ends up on the wire.
#[derive(Debug, Serialize)]
pub struct GlobalpaymentsRealexAmount {
    #[serde(rename = "@currency")]
    pub currency: common_enums::Currency,
    #[serde(rename = "$text")]
    pub value: String,
}

// =============================================================================
// RESPONSE (tech spec §8, §10)
// =============================================================================

/// The single response shape for **every** outcome.
///
/// The gateway always answers HTTP 200 — success, decline, bad digest and malformed XML alike —
/// and `5xx` result codes come back as a *smaller* document carrying only `timestamp`, `result`,
/// `message` and `orderid`. Every field except `result` is therefore optional.
///
/// `deny_unknown_fields` is deliberately **not** used: the live sandbox returns an undocumented
/// `<fraudresponse>` element and a `<cardissuer>` whose children differ from the documentation.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GlobalpaymentsRealexPaymentsResponse {
    #[serde(rename = "@timestamp")]
    pub timestamp: Option<String>,
    /// The outcome code — `00` is success. Kept as a string because the leading zero is
    /// significant to the response digest and to `error_code`.
    pub result: String,
    pub message: Option<String>,
    pub orderid: Option<String>,
    pub merchantid: Option<String>,
    pub account: Option<String>,
    /// The gateway transaction reference — this is the `connector_transaction_id`, and every
    /// follow-up operation (`settle` / `void` / `rebate` / `query`) needs it.
    pub pasref: Option<String>,
    /// Issuer authorization code. Required by a later `rebate`.
    pub authcode: Option<String>,
    /// Settlement batch id. Can be negative (`-1` from `query` when not yet batched), is `0` on a
    /// successful `void`, and comes back as an **empty element** on declines, hence the tolerant
    /// deserializer.
    #[serde(default, deserialize_with = "deserialize_optional_i64")]
    pub batchid: Option<i64>,
    pub cvnresult: Option<String>,
    pub avspostcoderesponse: Option<String>,
    pub avsaddressresponse: Option<String>,
    /// Scheme Reference Data — the scheme transaction id, needed by any future MIT / COF work.
    pub srd: Option<String>,
    pub cardissuer: Option<GlobalpaymentsRealexCardIssuer>,
    /// Absent on `5xx` error documents; verification is skipped in that case.
    pub sha1hash: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GlobalpaymentsRealexCardIssuer {
    pub bank: Option<String>,
    pub country: Option<String>,
    pub countrycode: Option<String>,
    /// Documented but not returned by the live sandbox.
    pub region: Option<String>,
    /// Returned live but undocumented.
    pub commercial: Option<String>,
    /// Returned live but undocumented.
    pub cardtype: Option<String>,
}

impl GlobalpaymentsRealexPaymentsResponse {
    pub(super) fn is_success(&self) -> bool {
        self.result == RESULT_SUCCESS
    }
}

// =============================================================================
// PSYNC — `type="query"` (tech spec §12.4)
// =============================================================================

/// The `query` request.
///
/// Same envelope and same single endpoint as every other flow; only the `type` attribute and the
/// body elements change. A `query` carries **no `<amount>`** and no card data.
///
/// **`query` keys on `<orderid>` only** (tech spec §12.4.2, verified live). This is the one place
/// on this connector where `<pasref>` is *not* the lookup key: the gateway ignores it completely —
/// garbage, an empty element, a pasref belonging to a different order, or omitting the element
/// altogether all return the same transaction, while an unknown `<orderid>` returns
/// `508 Original transaction not found.` even when a perfectly valid `<pasref>` accompanies it.
/// It is still sent when we have one, because it costs nothing and keeps the request shape uniform
/// with `settle` / `void` / `rebate` — but nothing may ever depend on it.
///
/// The corollary is that PSync is entirely dependent on the **original** `<orderid>`, the one we
/// sent on the `auth`. It comes from the same `connector_metadata` → `connector_feature_data`
/// channel Authorize publishes and Capture / Void / Refund already consume. It must never be taken
/// from a gateway echo, which is prefixed on the follow-up legs (`_settle_…`, `_void_…`,
/// `_rebate_…`).
#[derive(Debug, Serialize)]
#[serde(rename = "request")]
pub struct GlobalpaymentsRealexPSyncRequest {
    #[serde(rename = "@type")]
    pub request_type: String,
    #[serde(rename = "@timestamp")]
    pub timestamp: String,
    pub merchantid: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<Secret<String>>,
    /// The sole lookup key: the `<orderid>` of the original `auth`.
    pub orderid: String,
    /// Accepted but **ignored** by the gateway (tech spec §12.4.2). Omitted when we have no
    /// gateway reference to hand, which changes nothing about the result.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pasref: Option<String>,
    pub sha1hash: Secret<String>,
}

impl GetSoapXml for GlobalpaymentsRealexPSyncRequest {
    fn to_soap_xml(&self) -> String {
        // Mirrors the other flows: a serialization failure emits a minimal well-formed document
        // that the gateway answers with `502 Mandatory Fields missing`, rather than panicking.
        quick_xml::se::to_string_with_root("request", self).unwrap_or_else(|error| {
            tracing::error!(
                connector = "globalpayments_realex",
                ?error,
                "Failed to serialize the GlobalpaymentsRealex query request to XML"
            );
            "<request/>".to_string()
        })
    }
}

// =============================================================================
// RSYNC — `type="query"` on the `_rebate_` leg (tech spec §12.6)
// =============================================================================

/// The synthetic order-id prefix under which the gateway stores a **successful** `rebate`.
///
/// A `rebate` does not merely mutate the payment it refunds: the gateway records it as its own
/// transaction, keyed by the original order id with this prefix, and that transaction is readable
/// with an ordinary `type="query"` (tech spec §12.4.6 / §12.6). It is the **only** gateway-side
/// evidence of a refund's state, and therefore the whole basis of this flow.
///
/// Lowercase, no separator beyond the underscores, no numbering and no suffix. Eight alternative
/// spellings (`_rebate__rebate_…`, `_rebate_1_…`, `…_1`, `_rebate2_…`, …) were tried live and every
/// one returned `508 Original transaction not found.` The lookup happens to be case-insensitive on
/// the prefix, but the gateway echoes it back lowercased, so lowercase is what we always emit.
pub(super) const REBATE_LEG_ORDER_ID_PREFIX: &str = "_rebate_";

// =============================================================================
// 3DS2 — Global Payments 3D Secure 2 JSON API (merchant-driven authentication)
// =============================================================================
//
// Global Payments **3D Secure 2 JSON API** — the merchant-driven authentication legs.
//
// This section speaks the 3DS2 JSON API; everything above it speaks the legacy
// *RealEx* **XML** API. The two products share exactly one thing: the two-stage SHA-1 digest
// primitive (`realex_digest`) and the Shared Secret it is keyed on. Everything else differs:
//
// | | XML API (above) | 3DS2 JSON API (this section) |
// |---|---|---|
// | Host | `api[.sandbox].realexpayments.com` (`base_url`) | `api[.sandbox].globalpay-ecommerce.com` (`secondary_base_url`) |
// | Encoding | XML | JSON |
// | Auth | `<sha1hash>` **element in the body** | `Authorization: securehash …` **header** |
// | Timestamp | `YYYYMMDDHHMMSS` | `yyyy-MM-ddTHH:mm:ss.SSSSSS` |
// | Mastercard | `MC` | `MASTERCARD` |
// | Failure | always HTTP 200, `<result>` carries the outcome | real HTTP 4xx/5xx |
//
// **The `MC` / `MASTERCARD` divergence is the reason these two type sets stay distinct even in
// one file.** Keeping the two mappers apart makes an accidental "let's unify the card-type
// mapper" refactor visibly wrong rather than subtly wrong.
// [`tests::the_two_scheme_mappers_disagree_on_mastercard`] guards it.
//
// Flow mapping (vendor doc `sources/source_2_3d_secure_two.md`):
//
// | # | Call | UCS flow | Side |
// |---|---|---|---|
// | 1 | `POST /3ds2/protocol-versions` | `PreAuthenticate` | server |
// | 2 | `POST {method_url}` (`threeDSMethodData`) | *(redirect emitted by 1)* | browser |
// | 3 | `POST /3ds2/authentications` | `Authenticate` | server |
// | 4 | `POST {challenge_request_url}` (`creq`) | *(redirect emitted by 3)* | browser |
// | 5 | `GET /3ds2/authentications/{sid}` | `PostAuthenticate` | server |
// | 6 | XML `auth` with `<mpi>` | `Authorize` (already built) | server |
//
// A frictionless authentication skips 4 and 5 — call 3 already returns `eci`,
// `authentication_value` and `ds_trans_id`.

// =============================================================================
// CONSTANTS
// =============================================================================

/// `X-GP-VERSION` — the 3DS2 protocol version this integration speaks. Global Payments
/// recommends `2.2.0` for all merchants; the value also determines which request and response
/// fields the API will accept and return.
pub const GP_3DS2_VERSION: &str = "2.2.0";

/// `POST` — *Initiate authentication*; also the `GET` prefix for *Obtain authentication data*.
pub const PATH_AUTHENTICATIONS: &str = "3ds2/authentications";

/// Form field the ACS (and our synthesised no-DDC self-POST) carries the encoded method data in.
pub const FIELD_THREE_DS_METHOD_DATA: &str = "threeDSMethodData";

/// Form field the ACS carries the base64 CRes in after a challenge.
pub const FIELD_CRES: &str = "cres";

/// Form field our synthesised no-DDC self-POST carries so the `Authenticate` leg knows the 3DS
/// Method never ran. Present ⇒ `UNAVAILABLE`; absent ⇒ the ACS really did complete the method.
pub const FIELD_THREE_DS_METHOD_COMPLETION: &str = "threeDSMethodCompletion";

/// `error_code` surfaced when the authentication resolved to a non-liability-shifting status.
pub const ERROR_CODE_AUTHENTICATION_REJECTED: &str = "GP3DS2_AUTHENTICATION_REJECTED";

// =============================================================================
// SMALL TOLERANT WIRE TYPES
// =============================================================================

/// A field the API documents as a boolean but has been observed to send as the strings
/// `"true"` / `"false"` on some responses.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Gp3ds2Bool {
    Bool(bool),
    Str(String),
}

impl Gp3ds2Bool {
    pub fn is_true(&self) -> bool {
        match self {
            Self::Bool(value) => *value,
            Self::Str(value) => value.eq_ignore_ascii_case("true"),
        }
    }
}

/// `error_code` is documented as an integer and sent as a JSON string in the vendor's own worked
/// example, so accept either.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Gp3ds2Scalar {
    Str(String),
    Int(i64),
}

impl std::fmt::Display for Gp3ds2Scalar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Str(value) => f.write_str(value),
            Self::Int(value) => write!(f, "{value}"),
        }
    }
}

// =============================================================================
// TRANSACTION STATUS
// =============================================================================

/// The 3DS2 API's `status` field.
///
/// Note the wire values carry an `AUTHENTICATION_` prefix that the EMVCo names do not
/// (`AUTHENTICATION_FAILED`, not `FAILED`). The mapping onto UCS's [`TransactionStatus`] is 1:1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum Gp3ds2Status {
    /// EMVCo `Y`.
    #[serde(rename = "AUTHENTICATION_SUCCESSFUL")]
    AuthenticationSuccessful,
    /// EMVCo `A` — "attempts processing performed". **This is a success**: liability still shifts
    /// (ECI 06 on Visa, 01 on Mastercard) and the XML `auth` must still be sent.
    #[serde(rename = "AUTHENTICATION_ATTEMPTED_BUT_NOT_SUCCESSFUL")]
    AuthenticationAttemptedButNotSuccessful,
    /// EMVCo `N`.
    #[serde(rename = "AUTHENTICATION_FAILED")]
    AuthenticationFailed,
    /// EMVCo `U`.
    #[serde(rename = "AUTHENTICATION_COULD_NOT_BE_PERFORMED")]
    AuthenticationCouldNotBePerformed,
    /// EMVCo `R`.
    #[serde(rename = "AUTHENTICATION_ISSUER_REJECTED")]
    AuthenticationIssuerRejected,
    /// EMVCo `C`.
    #[serde(rename = "CHALLENGE_REQUIRED")]
    ChallengeRequired,
    /// EMVCo `D`.
    #[serde(rename = "DECOUPLED_AUTHENTICATION_CONFIRMED")]
    DecoupledAuthenticationConfirmed,
    /// EMVCo `I`.
    #[serde(rename = "CHALLENGE_PREFERENCE_ACKNOWLEDGED_INFORMATIONAL_ONLY")]
    ChallengePreferenceAcknowledgedInformationalOnly,
    /// Any status value added to the API after this integration was written. Deserialising into a
    /// catch-all rather than failing keeps an unknown status a *business* outcome we decline
    /// rather than a parse error that loses the whole response.
    #[serde(other)]
    Unknown,
}

impl Gp3ds2Status {
    /// The EMVCo transaction status this maps onto.
    pub fn to_transaction_status(self) -> TransactionStatus {
        match self {
            Self::AuthenticationSuccessful => TransactionStatus::Success,
            Self::AuthenticationAttemptedButNotSuccessful => TransactionStatus::NotVerified,
            Self::AuthenticationFailed => TransactionStatus::Failure,
            // No "not performed" distinction beyond `U`; `Unknown` is treated the same way so an
            // unrecognised status can never masquerade as an authenticated one.
            Self::AuthenticationCouldNotBePerformed | Self::Unknown => {
                TransactionStatus::VerificationNotPerformed
            }
            Self::AuthenticationIssuerRejected => TransactionStatus::Rejected,
            Self::ChallengeRequired => TransactionStatus::ChallengeRequired,
            Self::DecoupledAuthenticationConfirmed => {
                TransactionStatus::ChallengeRequiredDecoupledAuthentication
            }
            Self::ChallengePreferenceAcknowledgedInformationalOnly => {
                TransactionStatus::InformationOnly
            }
        }
    }

    /// Whether the browser must be sent to the ACS.
    ///
    /// Branch on the **status**, never on the presence of `challenge_request_url` /
    /// `encoded_creq`: an ACS can return `CHALLENGE_REQUIRED` without `challenge_mandated`, and a
    /// field-presence test would silently treat that payment as frictionless.
    pub fn is_challenge(self) -> bool {
        matches!(
            self,
            Self::ChallengeRequired | Self::DecoupledAuthenticationConfirmed
        )
    }

    /// Whether the payment may proceed to the XML `auth`.
    ///
    /// `ATTEMPTED_BUT_NOT_SUCCESSFUL` counts: liability shifts on an attempt. `FAILED`,
    /// `ISSUER_REJECTED`, `COULD_NOT_BE_PERFORMED`, the informational-only status and any
    /// unrecognised value do not.
    pub fn is_authorisable(self) -> bool {
        matches!(
            self,
            Self::AuthenticationSuccessful | Self::AuthenticationAttemptedButNotSuccessful
        )
    }
}

// =============================================================================
// THE SHARED AUTHENTICATION RESPONSE (calls 3 and 5)
// =============================================================================

/// The response body of both `POST /3ds2/authentications` and
/// `GET /3ds2/authentications/{server_trans_id}`.
///
/// Every field is optional: the challenge shape, the frictionless shape and the results shape are
/// one document with different subsets populated.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Gp3ds2AuthenticationResponse {
    pub server_trans_id: Option<String>,
    pub acs_trans_id: Option<String>,
    pub ds_trans_id: Option<String>,
    pub authentication_type: Option<String>,
    /// The CAVV / AAV — the proof of authentication the XML `<mpi>` block carries.
    pub authentication_value: Option<Secret<String>>,
    pub eci: Option<String>,
    pub status: Option<Gp3ds2Status>,
    pub status_reason: Option<String>,
    pub challenge_mandated: Option<Gp3ds2Bool>,
    /// The ACS URL to POST `encoded_creq` to. Only meaningful on `CHALLENGE_REQUIRED`.
    pub challenge_request_url: Option<String>,
    /// Base64url CReq. Only meaningful on `CHALLENGE_REQUIRED`.
    pub encoded_creq: Option<String>,
    pub message_version: Option<String>,
    pub message_category: Option<String>,
    pub authentication_source: Option<String>,
    /// Text the issuer wants shown to a shopper whose frictionless authentication failed.
    pub cardholder_response_info: Option<String>,
    pub acs_reference_number: Option<String>,
    pub challenge_interaction_counter: Option<Gp3ds2Scalar>,
    pub decoupled_response_indicator: Option<String>,
    pub whitelist_status: Option<String>,
}

impl Gp3ds2AuthenticationResponse {
    pub(super) fn status(&self) -> Gp3ds2Status {
        // A response with no status at all cannot be treated as authenticated.
        self.status.unwrap_or(Gp3ds2Status::Unknown)
    }

    /// The `AuthenticationData` the XML `auth` leg's `build_mpi` consumes verbatim.
    pub(super) fn authentication_data(&self) -> AuthenticationData {
        AuthenticationData {
            trans_status: Some(self.status().to_transaction_status()),
            eci: self.eci.clone(),
            cavv: self.authentication_value.clone(),
            ucaf_collection_indicator: None,
            threeds_server_transaction_id: self.server_trans_id.clone(),
            message_version: self
                .message_version
                .as_deref()
                .and_then(|version| SemanticVersion::from_str(version).ok()),
            ds_trans_id: self.ds_trans_id.clone(),
            acs_transaction_id: self.acs_trans_id.clone(),
            transaction_id: None,
            network_params: None,
            exemption_indicator: None,
            created_at: None,
            challenge_code: None,
            challenge_cancel: None,
            challenge_code_reason: None,
            message_extension: None,
            authentication_type: None,
            acs_signed_content: None,
            acs_reference_number: None,
            directory_server_id: None,
            scheme_id: None,
            authentication_stage: None,
        }
    }

    /// The declined-authentication error surfaced to the caller. Carries
    /// `attempt_status: AuthenticationFailed` so hyperswitch's `should_continue` guards suppress
    /// the XML `auth` that would otherwise follow.
    pub(super) fn rejection_error(&self, http_code: u16) -> ErrorResponse {
        let status = self.status();
        ErrorResponse {
            status_code: http_code,
            code: ERROR_CODE_AUTHENTICATION_REJECTED.to_string(),
            message: format!(
                "GlobalpaymentsRealex 3DS2 authentication was not successful: {status:?}"
            ),
            reason: self
                .cardholder_response_info
                .clone()
                .or_else(|| self.status_reason.clone()),
            attempt_status: Some(FlowStatus::Payment(AttemptStatus::AuthenticationFailed)),
            connector_transaction_id: self.server_trans_id.clone(),
            network_decline_code: None,
            network_advice_code: None,
            network_error_message: None,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        }
    }
}
