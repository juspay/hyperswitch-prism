use super::*;

/// Connector id, reused in every `NotSupported` error.
pub(in crate::connectors::paynearme) const PAYNEARME: &str = "paynearme";

/// The API version this integration speaks. The value must match the version the
/// API key pair was issued for; a `3.0` key signs with SHA-256 (older 1.8 / 2.0
/// keys sign with MD5, which is deliberately not implemented).
pub(super) const PAYNEARME_API_VERSION: &str = "3.0";

/// Parameters that must never enter the signature input, per the reference
/// implementations on the Authentication page.
pub(super) const SIGNATURE_EXEMPT_FIELDS: [&str; 3] = ["format", "signature", "call"];

/// Parameters that must always be present in the signature input.
pub(super) const SIGNATURE_REQUIRED_FIELDS: [&str; 3] = ["site_identifier", "timestamp", "version"];
/// Hyperswitch persists `connector_mandate_id` in a `VARCHAR(128)` column. A
/// longer reference is refused rather than truncated: a truncated reference would
/// be stored as valid and fail on the first merchant-initiated charge.
pub(in crate::connectors::paynearme) const CONNECTOR_MANDATE_ID_MAX_LEN: usize = 128;
/// The only `payment_method_type` in scope. PayNearMe classifies credit vs debit
/// from the BIN and reports it back in `payment_type`.
const PAYMENT_METHOD_TYPE_CARD: &str = "card";
/// The only `site_channel` in scope, on Authorize and RepeatPayment alike: a
/// merchant-initiated charge stays on the same channel (and therefore the same
/// site-configured pricing schedule) as the payment that stored the card. The
/// `*_recurring` values are not used; whether a site has those schedules configured
/// is not documented.
pub(in crate::connectors::paynearme) const SITE_CHANNEL_CONSUMER: &str = "consumer";

/// `status` value of a successful response envelope.
pub(super) const ENVELOPE_STATUS_OK: &str = "ok";
/// `response_code` value meaning "Success".
pub(super) const RESPONSE_CODE_SUCCESS: &str = "0";

// =============================================================================
// AUTH
// =============================================================================

/// PayNearMe issues one key pair per site: a *Site/Key Identifier* (public, sent
/// as the `site_identifier` body field) and an *API Secret Key* (never
/// transmitted, used only as the HMAC key). There is no third credential, hence
/// `BodyKey` rather than `SignatureKey`.
#[derive(Debug, Clone)]
pub struct PaynearmeAuthType {
    /// PayNearMe **API Secret Key** — the HMAC-SHA256 key. Never serialised.
    pub api_secret_key: Secret<String>,
    /// PayNearMe **Site Identifier**, e.g. `"S2411573363"`.
    pub site_identifier: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for PaynearmeAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Paynearme { api_key, key1, .. } => Ok(Self {
                api_secret_key: api_key.to_owned(),
                site_identifier: key1.to_owned(),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType { context: context() }
            )),
        }
    }
}

/// The card and billing fields of `/create_payment_method`, shared by Authorize
/// (tokenise and charge) and SetupMandate (tokenise only). Both calls take the same
/// fields from the same sources, so they are built in one place. Flattened into
/// each request, they serialise, and therefore sign, exactly as separate fields
/// would.
///
/// The credit-card and debit-card `oneOf` variants of the endpoint are
/// field-identical (both `payment_method_type: "card"`); PayNearMe decides which it
/// is from the BIN.
#[derive(Debug, Serialize)]
pub struct PaynearmeCardPaymentMethod {
    pub payment_method_type: String,
    /// PAN, plain digits, no separators.
    pub payment_method_card_number_pii: Secret<String>,
    /// `MM/YYYY` per the field's normative description. (The docs' own examples
    /// show `MM/YY`; `accounts.expiration_date` in responses uses `MM/YYYY`.)
    pub payment_method_card_expiry_pii: Secret<String>,
    pub payment_method_cvv_pii: Secret<String>,
    pub payment_method_billing_name: Secret<String>,
    pub payment_method_billing_address: Secret<String>,
    pub payment_method_billing_zipcode: Secret<String>,
    pub payment_method_billing_phone: Secret<String>,
}

impl<T: PaymentMethodDataTypes> TryFrom<(&Card<T>, &PaymentFlowData)>
    for PaynearmeCardPaymentMethod
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from((card, common): (&Card<T>, &PaymentFlowData)) -> Result<Self, Self::Error> {
        Ok(Self {
            payment_method_type: PAYMENT_METHOD_TYPE_CARD.to_string(),
            payment_method_card_number_pii: Secret::new(card.card_number.peek().to_string()),
            payment_method_card_expiry_pii: card_expiry_mm_yyyy(card)?,
            payment_method_cvv_pii: card.card_cvc.clone(),
            // `payment_method_billing_name` is a required field on
            // `/create_payment_method`, so the billing full name is required here.
            // It is read straight off the billing address — no cardholder-name
            // fallback — so a caller that sends neither gets a precise
            // missing-field error instead of a gateway 400.
            payment_method_billing_name: common.get_billing_full_name()?,
            payment_method_billing_address: common.get_billing_line1()?,
            payment_method_billing_zipcode: common.get_billing_zip()?,
            // Documented as required. It can be made optional per site, but
            // surfacing the gap here beats a 400 from the gateway.
            //
            // The bare national number, **not** `get_billing_phone_number()`:
            // that helper prefixes the country code including the `+`
            // (`payment_address.rs:380`), producing `+14695555878`, while
            // PayNearMe's own worked example for this field is
            // `"469-555-5878"` (§8.2.1) — a US national number with no
            // country code. `PhoneDetails::get_number()`
            // (`payment_address.rs:375`) is the framework accessor for it.
            payment_method_billing_phone: common.get_billing_phone()?.get_number()?,
        })
    }
}

// =============================================================================
// PSYNC / RSYNC / VOID — payment-keyed requests
// =============================================================================

/// `/find_payment` (PSync and RSync) and `/cancel_payment` (Void) share the exact
/// same body: the envelope plus `pnm_payment_identifier`.
#[derive(Debug, Serialize)]
pub struct PaynearmePaymentLookupRequest {
    pub site_identifier: Secret<String>,
    pub timestamp: String,
    pub version: String,
    pub signature: Secret<String>,
    pub pnm_payment_identifier: String,
}

impl PaynearmePaymentLookupRequest {
    pub(super) fn build(
        auth: &PaynearmeAuthType,
        pnm_payment_identifier: String,
    ) -> Result<Self, error_stack::Report<IntegrationError>> {
        let mut request = Self {
            site_identifier: auth.site_identifier.clone(),
            timestamp: current_timestamp(),
            version: PAYNEARME_API_VERSION.to_string(),
            signature: Secret::new(String::new()),
            pnm_payment_identifier,
        };
        request.signature = paynearme_signature(&auth.api_secret_key, &request)?;
        Ok(request)
    }
}

/// `payment_type` — how the consumer actually paid, as classified by PayNearMe.
///
/// Output only: the request always sends `payment_method_type: "card"` and
/// PayNearMe decides `credit` vs `debit` from the BIN (spec §10.5). The
/// remaining variants belong to payment methods this integration does not offer
/// but which can still appear on a payment record read back by `/find_payment`,
/// so they are modelled rather than rejected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaynearmePaymentType {
    Ach,
    AchPush,
    Cash,
    CashApp,
    /// In scope — a credit card, classified from the BIN.
    Credit,
    /// In scope — a debit card, classified from the BIN.
    Debit,
    Paypal,
    #[serde(rename = "paypal-push")]
    PaypalPush,
    Pin4,
    #[serde(rename = "push-debit")]
    PushDebit,
    Venmo,
    #[serde(rename = "venmo-push")]
    VenmoPush,
    /// Anything PayNearMe adds later. Never fail a response over an
    /// informational field.
    #[serde(other)]
    Unknown,
}

/// `payment_status`. The OpenAPI enum declares `canceled`; the `/cancel_payment`
/// example returns `cancelled`. Both spellings must deserialise.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PaynearmePaymentStatus {
    Approved,
    Authorized,
    #[serde(alias = "cancelled")]
    Canceled,
    Refunded,
    Rejected,
    #[serde(rename = "waiting for review")]
    WaitingForReview,
    #[serde(other)]
    Unknown,
}

impl PaynearmePaymentStatus {
    /// Never guess a terminal state: anything undocumented resolves to `Pending`
    /// and is settled by PSync.
    fn attempt_status(&self) -> AttemptStatus {
        match self {
            // Terminal success. PayNearMe card payments are sale / auto-capture.
            Self::Approved => AttemptStatus::Charged,
            // PayNearMe reports `authorized` on a payment it has not settled
            // yet. It is **not** mapped to `AttemptStatus::Authorized`: that
            // state expects a capture to move it on, and this connector has no
            // capture (`supported_capture_methods` is `[Automatic]` and the
            // Capture flow is `not_implemented` in `paynearme.rs` — the API has
            // no capture endpoint at all, §8.7). An `Authorized` attempt would
            // therefore be a dead end that nothing can ever advance or reap.
            // `Pending` keeps PSync polling until PayNearMe moves the payment
            // to `approved` (or `rejected`), which is the only way it resolves.
            //
            // This is a deliberate deviation from the spec's status table
            // (§10.1, "emit as-is"), which is self-defeating on a connector
            // with no capture: the spec's own note for the row says the payment
            // "will settle on its own or be resolved by PSync", and `Pending`
            // is the status that lets PSync do exactly that.
            Self::Authorized => AttemptStatus::Pending,
            Self::Canceled => AttemptStatus::Voided,
            // The *payment* succeeded; the refund is tracked as a RefundStatus.
            Self::Refunded => AttemptStatus::Charged,
            Self::Rejected => AttemptStatus::Failure,
            Self::WaitingForReview | Self::Unknown => AttemptStatus::Pending,
        }
    }
}

/// `refund.refund_status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PaynearmeRefundStatus {
    /// Accepted; funds take 5+ banking days to reach the consumer.
    Started,
    Completed,
    #[serde(other)]
    Unknown,
}

impl PaynearmeRefundStatus {
    pub(super) fn refund_status(&self) -> RefundStatus {
        match self {
            Self::Completed => RefundStatus::Success,
            Self::Started | Self::Unknown => RefundStatus::Pending,
        }
    }
}

/// The nested refund object. PayNearMe returns no refund identifier, so this is
/// the only refund state the API exposes and it hangs off the payment record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaynearmeRefundObject {
    pub refund_status: Option<PaynearmeRefundStatus>,
    #[serde(default, deserialize_with = "deserialize_optional_string_major_unit")]
    pub refund_amount: Option<StringMajorUnit>,
    #[serde(default, deserialize_with = "deserialize_optional_currency")]
    pub refund_currency: Option<Currency>,
}

/// The Payments object, returned by `/find_payment`, `/cancel_payment`,
/// `/refund_payment`, and nested inside the order of `/create_payment_method`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaynearmePayment {
    pub payment_status: Option<PaynearmePaymentStatus>,
    /// The connector transaction id — the key for PSync, Void, Refund and RSync.
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub pnm_payment_identifier: Option<String>,
    /// The PayNearMe token of the payment method this payment was made with. On a
    /// customer-initiated mandate payment it names the account the call stored (see
    /// `off_session_mandate_reference`). `/make_payment` charges this token, so it
    /// is a stored-credential secret: masked here (and so in
    /// `typed_connector_response`, which is serialised masked) and never copied into
    /// `connector_metadata`. The caller receives it only inside
    /// `connector_mandate_id`, on the flows that establish a mandate.
    #[serde(default, deserialize_with = "deserialize_optional_secret_string")]
    pub payment_method_identifier: Option<Secret<String>>,
    /// Total charged, **including** PayNearMe's convenience fee.
    #[serde(default, deserialize_with = "deserialize_optional_string_major_unit")]
    pub payment_amount: Option<StringMajorUnit>,
    /// Merchant settlement amount (payment minus fees) — not the captured amount.
    #[serde(default, deserialize_with = "deserialize_optional_string_major_unit")]
    pub net_payment_amount: Option<StringMajorUnit>,
    #[serde(default, deserialize_with = "deserialize_optional_payment_type")]
    pub payment_type: Option<PaynearmePaymentType>,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub site_payment_identifier: Option<String>,
    pub refund: Option<PaynearmeRefundObject>,
}

impl PaynearmePayment {
    pub(super) fn attempt_status(&self) -> AttemptStatus {
        self.payment_status
            .as_ref()
            .map(PaynearmePaymentStatus::attempt_status)
            .unwrap_or(AttemptStatus::Pending)
    }

    pub(super) fn resource_id(&self) -> Option<ResponseId> {
        self.pnm_payment_identifier
            .clone()
            .map(ResponseId::ConnectorTransactionId)
    }
}

/// `electronic_payments` — where the ACH example puts `payments[]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaynearmeElectronicPayments {
    #[serde(default)]
    pub payments: Option<Vec<PaynearmePayment>>,
}

/// The Orders object.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaynearmeOrder {
    /// The connector order id.
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub pnm_order_identifier: Option<String>,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub order_status: Option<String>,
    /// The card example nests the created payment here …
    #[serde(default)]
    pub payments: Option<Vec<PaynearmePayment>>,
    /// … while the ACH example nests it one level deeper.
    pub electronic_payments: Option<PaynearmeElectronicPayments>,
}

impl PaynearmeOrder {
    /// The payment this order carries, as read back from a `/create_order` or
    /// `/create_payment_method` response.
    ///
    /// **Which envelope it reads.** PayNearMe nests `payments[]` in two
    /// different places depending on the example: the card flow puts it directly
    /// on the order (`order.payments[]`), while the ACH flow puts it one level
    /// deeper, under `order.electronic_payments.payments[]`. Neither location is
    /// documented as canonical, so both are tried — `payments` first, then
    /// `electronic_payments.payments` — and the first **non-empty** array wins.
    /// The emptiness check matters: an order that serialises `"payments": []`
    /// alongside a populated `electronic_payments` would otherwise resolve to
    /// the empty array and report no payment at all.
    ///
    /// **Why `.last()`.** Authorize sends `last_pmt_only: "true"`
    /// ([`LAST_PMT_ONLY_TRUE`]), so the array is expected to hold exactly the
    /// one payment the call just created and `.last()` is simply "that one".
    /// Should PayNearMe ignore the flag, or should the order already carry
    /// earlier attempts, the array is in chronological order and the most recent
    /// entry is the one this request produced — taking `.first()` there would
    /// report the status of an older, unrelated attempt.
    ///
    /// **When it returns `None`.** No `payments` key and no
    /// `electronic_payments.payments` key; or both present but empty. That is
    /// the "tokenised but not charged" shape, and the Authorize response handler
    /// maps it to `Pending` with the order id as the resource id (see
    /// [`payment_outcome`]) rather than claiming `Charged`.
    pub(in crate::connectors::paynearme) fn last_payment(&self) -> Option<&PaynearmePayment> {
        self.payments
            .as_ref()
            .filter(|payments| !payments.is_empty())
            .or_else(|| {
                self.electronic_payments
                    .as_ref()
                    .and_then(|electronic| electronic.payments.as_ref())
                    .filter(|payments| !payments.is_empty())
            })
            .and_then(|payments| payments.last())
    }
}

/// An `errors[]` entry is either a plain string or an object with a
/// `description` field; both shapes are documented.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PaynearmeErrorItem {
    Message(String),
    Detailed { description: String },
}

impl PaynearmeErrorItem {
    pub(super) fn render(&self) -> String {
        match self {
            Self::Message(message) => message.clone(),
            Self::Detailed { description } => description.clone(),
        }
    }
}

// =============================================================================
// CREATE ORDER RESPONSE
// =============================================================================

/// `/create_order` answers with the top-level key `orders` (plural), while
/// `/create_payment_method` answers with `order` (singular). Alias so one struct
/// covers both.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaynearmeOrderEnvelope {
    pub status: Option<String>,
    pub response_code: Option<String>,
    /// With `return_minimal_info="true"`, which CreateOrder sends, `/create_order`
    /// answers `{status, pnm_order_identifier, pnm_customer_identifier}`: the
    /// order id sits at the top level and there is no `orders` object at all.
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub pnm_order_identifier: Option<String>,
    #[serde(alias = "order")]
    pub orders: Option<PaynearmeOrder>,
    #[serde(default)]
    pub errors: Vec<PaynearmeErrorItem>,
}

impl PaynearmeOrderEnvelope {
    pub(in crate::connectors::paynearme) fn is_ok(&self) -> bool {
        envelope_is_ok(self.status.as_deref(), self.response_code.as_deref())
    }
}

// =============================================================================
// SETUP MANDATE RESPONSE
// =============================================================================

/// What `connector_mandate_id` carries for a card stored at PayNearMe.
///
/// A merchant-initiated charge (`/make_payment`, the RepeatPayment flow) needs two
/// PayNearMe identifiers: the card token (`payment_method_identifier`) and an order
/// to charge it against (`pnm_order_identifier`, the standing order the card was
/// stored on). The RecurringCharge request carries no connector order id
/// (`PaymentFlowData.connector_order_id` is `None` on that path), so both have to
/// travel inside the mandate reference. They travel together in
/// `connector_mandate_id` because:
/// * it is the mandate field every caller persists and sends back, and what
///   RepeatPayment reads through `get_connector_mandate_id()`;
///   `connector_mandate_request_reference_id` means something else (a
///   merchant-side request reference) and is not guaranteed to be round-tripped;
/// * a token without its order cannot be charged, so splitting the two across
///   fields only adds a way to receive one without the other.
///
/// The keys are three letters so the JSON stays well inside
/// [`CONNECTOR_MANDATE_ID_MAX_LEN`]: with the documented id shapes (a 13-character
/// token, an 11-digit order) it is 44 characters.
///
/// Nothing in it is card-specific: any payment method `/create_payment_method`
/// tokenises (`card`, `ach`, `paypal` or `venmo`) yields a
/// `payment_method_identifier` that `/make_payment` charges the same way, so
/// another tokenised method could reuse this reference unchanged. Apple Pay and
/// Google Pay cannot be tokenised there (see [`apple_pay_not_supported`] and
/// [`google_pay_not_supported`]). It never carries a PAN, CVV, DPAN or cryptogram.
#[derive(Debug, Serialize, Deserialize)]
pub struct PaynearmeMandateReference {
    #[serde(rename = "pmi")]
    pub payment_method_identifier: Secret<String>,
    #[serde(rename = "oid")]
    pub pnm_order_identifier: String,
}

impl PaynearmeMandateReference {
    /// Serialises the reference, refusing (never truncating) one that would not fit
    /// Hyperswitch's `connector_mandate_id` column.
    pub(in crate::connectors::paynearme) fn to_connector_mandate_id(
        &self,
    ) -> Result<String, String> {
        let encoded = serde_json::to_string(self).map_err(|error| {
            format!("the PayNearMe mandate reference could not be encoded: {error}")
        })?;
        if encoded.len() > CONNECTOR_MANDATE_ID_MAX_LEN {
            return Err(format!(
                "the PayNearMe mandate reference is {} characters, but \
                 connector_mandate_id holds at most {CONNECTOR_MANDATE_ID_MAX_LEN}",
                encoded.len()
            ));
        }
        Ok(encoded)
    }

    /// Reads back a `connector_mandate_id` issued by [`Self::to_connector_mandate_id`].
    ///
    /// Refused, with a reason that never echoes the value (it holds the card
    /// token): anything longer than [`CONNECTOR_MANDATE_ID_MAX_LEN`], which no
    /// reference this connector issued can be; anything that is not JSON; JSON
    /// without string `pmi` and `oid` fields; and an empty `pmi` or `oid`, which
    /// `/make_payment` could only reject.
    pub(in crate::connectors::paynearme) fn from_connector_mandate_id(
        raw: &str,
    ) -> Result<Self, String> {
        if raw.len() > CONNECTOR_MANDATE_ID_MAX_LEN {
            return Err(format!(
                "connector_mandate_id is {} characters, longer than any PayNearMe mandate \
                 reference ({CONNECTOR_MANDATE_ID_MAX_LEN} at most)",
                raw.len()
            ));
        }
        let not_a_reference = || {
            "connector_mandate_id is JSON but not a PayNearMe mandate reference: it must be an \
             object with the string fields \"pmi\" and \"oid\""
                .to_string()
        };
        let value: serde_json::Value = serde_json::from_str(raw).map_err(|_| {
            "connector_mandate_id is not JSON; a PayNearMe mandate reference is \
             {\"pmi\": \"<payment_method_identifier>\", \"oid\": \"<pnm_order_identifier>\"}"
                .to_string()
        })?;
        // Only the object form this connector issues: a derived `Deserialize` would
        // also accept a positional array such as `["<pmi>", "<oid>"]`.
        if !value.is_object() {
            return Err(not_a_reference());
        }
        let reference: Self = serde_json::from_value(value).map_err(|_| not_a_reference())?;
        if reference.payment_method_identifier.peek().is_empty()
            || reference.pnm_order_identifier.is_empty()
        {
            return Err(
                "connector_mandate_id has an empty \"pmi\" or \"oid\"; both identifiers are \
                 required to charge the stored payment method"
                    .to_string(),
            );
        }
        Ok(reference)
    }
}

/// The stored credential a RepeatPayment charges, per `MandateReferenceId` variant:
///
/// | Variant               | Result |
/// |-----------------------|--------|
/// | `ConnectorMandateId`  | Supported: `connector_mandate_id` decoded as a [`PaynearmeMandateReference`] |
/// | `NetworkMandateId`    | `NotSupported`: `/make_payment` takes no network transaction id, and PayNearMe returns none to store |
/// | `NetworkTokenWithNTI` | `NotSupported`: same reason; PayNearMe also has no network-token field |
impl TryFrom<&MandateReferenceId> for PaynearmeMandateReference {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(mandate_reference: &MandateReferenceId) -> Result<Self, Self::Error> {
        match mandate_reference {
            MandateReferenceId::ConnectorMandateId(connector_mandate) => {
                let raw = connector_mandate
                    .get_connector_mandate_id()
                    .ok_or_else(|| {
                        error_stack::report!(IntegrationError::MissingRequiredField {
                            field_name: "connector_mandate_id",
                            context: IntegrationErrorContext {
                                suggested_action: Some(
                                    "Send the connector_mandate_id returned by the PayNearMe \
                                 SetupRecurring or customer-initiated Authorize that stored the card"
                                        .to_string(),
                                ),
                                doc_url: None,
                                additional_context: None,
                            },
                        })
                    })?;
                Self::from_connector_mandate_id(&raw).map_err(|reason| {
                    error_stack::report!(IntegrationError::InvalidDataFormat {
                        field_name: "connector_mandate_id",
                        context: IntegrationErrorContext {
                            suggested_action: Some(
                                "Send the connector_mandate_id exactly as the PayNearMe \
                                 SetupRecurring or customer-initiated Authorize returned it"
                                    .to_string(),
                            ),
                            doc_url: None,
                            additional_context: Some(reason),
                        },
                    })
                })
            }
            MandateReferenceId::NetworkMandateId(_) => Err(not_supported(
                "Merchant-initiated payments by network transaction id (use the \
                 connector_mandate_id PayNearMe issued)",
            )),
            MandateReferenceId::NetworkTokenWithNTI(_) => Err(not_supported(
                "Merchant-initiated payments by network token with network transaction id \
                 (use the connector_mandate_id PayNearMe issued)",
            )),
        }
    }
}

/// `accounts[].status` of a stored payment method.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PaynearmeAccountStatus {
    Active,
    /// Deactivated through `/update_payment_method`: permanently unusable.
    Inactive,
    #[serde(other)]
    Unknown,
}

/// `electronic_payments.payment_methods[].type`, the bucket stored accounts are
/// listed under.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaynearmeStoredMethodType {
    Ach,
    AchPush,
    ApplePayCredit,
    ApplePayDebit,
    CashApp,
    Credit,
    Debit,
    Gpay,
    Paypal,
    PaypalPush,
    PushDebit,
    Venmo,
    VenmoPush,
    #[serde(other)]
    Unknown,
}

impl PaynearmeStoredMethodType {
    /// A card sent to `/create_payment_method` is listed under `credit` or `debit`,
    /// as PayNearMe classifies it from the BIN.
    fn holds_cards(&self) -> bool {
        match self {
            Self::Credit | Self::Debit => true,
            Self::Ach
            | Self::AchPush
            | Self::ApplePayCredit
            | Self::ApplePayDebit
            | Self::CashApp
            | Self::Gpay
            | Self::Paypal
            | Self::PaypalPush
            | Self::PushDebit
            | Self::Venmo
            | Self::VenmoPush
            | Self::Unknown => false,
        }
    }
}

/// One stored account, reduced to what identifies a card.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaynearmeStoredAccount {
    /// The token `/make_payment` charges.
    #[serde(default, deserialize_with = "deserialize_optional_secret_string")]
    pub payment_method_identifier: Option<Secret<String>>,
    pub status: Option<PaynearmeAccountStatus>,
    /// The card's last four digits.
    #[serde(default, deserialize_with = "deserialize_optional_secret_string")]
    pub number: Option<Secret<String>>,
    /// `MM/YYYY`.
    #[serde(default, deserialize_with = "deserialize_optional_secret_string")]
    pub expiration_date: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaynearmeStoredPaymentMethods {
    #[serde(rename = "type")]
    pub method_type: Option<PaynearmeStoredMethodType>,
    #[serde(default)]
    pub accounts: Option<Vec<PaynearmeStoredAccount>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaynearmeStoredElectronicPayments {
    #[serde(default)]
    pub payment_methods: Option<Vec<PaynearmeStoredPaymentMethods>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaynearmeOrderCustomer {
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub site_customer_identifier: Option<String>,
}

/// The `order` of a `/create_payment_method` response, reduced to what SetupMandate
/// reads. Kept apart from [`PaynearmeOrder`] so stored-account parsing cannot put
/// the Authorize and CreateOrder responses at risk.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaynearmeStoredCredentialOrder {
    #[serde(default, deserialize_with = "deserialize_optional_bool")]
    pub order_is_standing: Option<bool>,
    pub customer: Option<PaynearmeOrderCustomer>,
    pub electronic_payments: Option<PaynearmeStoredElectronicPayments>,
}

impl PaynearmeStoredCredentialOrder {
    /// Picks the token `/create_payment_method` just created.
    ///
    /// The response lists every stored account visible on the order ("Payment
    /// methods created for one order appear in other orders with the same Customer
    /// ID"), not only the new one, and nothing in it marks which account this call
    /// created. So the card is found by what identifies it: an `active` account
    /// under `credit` or `debit` whose last four digits and `MM/YYYY` expiry equal
    /// the card that was sent.
    ///
    /// Tokenise only (SetupMandate, `charged_token: None`): exactly one distinct
    /// token must match. None means the card was not stored, or not as `active`.
    /// More than one means the customer already holds a card with the same last
    /// four and expiry, and guessing between them could point every future charge
    /// at the wrong card. Both are errors.
    ///
    /// Tokenise and charge (customer-initiated Authorize): the payment the call created
    /// names the token it charged (`payments[].payment_method_identifier`; in the
    /// documented "Create a Payment Method and Make a Payment" example it equals the
    /// new account's token), which tells apart two stored cards with the same last
    /// four and expiry. That token must still be one of the matching active card
    /// accounts: a token that is not the card that was sent is never trusted on its
    /// own.
    pub(in crate::connectors::paynearme) fn identify_card_token(
        &self,
        last4: &str,
        expiry_mm_yyyy: &str,
        charged_token: Option<&Secret<String>>,
    ) -> Result<Secret<String>, String> {
        let matches = self.card_account_tokens(last4, expiry_mm_yyyy);
        if let Some(charged_token) = charged_token {
            return matches
                .into_iter()
                .find(|token| token.peek() == charged_token.peek())
                .cloned()
                .ok_or_else(|| {
                    "the payment PayNearMe created was made with a payment method that is not \
                     an active credit or debit account matching the card's last four digits \
                     and expiry"
                        .to_string()
                });
        }
        match matches.as_slice() {
            [token] => Ok((*token).clone()),
            [] => Err(
                "PayNearMe reported success but lists no active credit or debit account \
                 matching the card's last four digits and expiry"
                    .to_string(),
            ),
            several => Err(format!(
                "PayNearMe lists {} active accounts matching the card's last four digits and \
                 expiry, so the card just stored cannot be told apart",
                several.len()
            )),
        }
    }

    /// Distinct tokens of the `active` `credit` / `debit` accounts whose last four
    /// digits and `MM/YYYY` expiry equal the card that was sent.
    fn card_account_tokens(&self, last4: &str, expiry_mm_yyyy: &str) -> Vec<&Secret<String>> {
        let mut matches: Vec<&Secret<String>> = Vec::new();
        let card_buckets = self
            .electronic_payments
            .iter()
            .flat_map(|electronic| electronic.payment_methods.iter().flatten())
            .filter(|bucket| {
                bucket
                    .method_type
                    .as_ref()
                    .is_some_and(PaynearmeStoredMethodType::holds_cards)
            });
        for account in card_buckets.flat_map(|bucket| bucket.accounts.iter().flatten()) {
            let same_card = account.status == Some(PaynearmeAccountStatus::Active)
                && account
                    .number
                    .as_ref()
                    .is_some_and(|number| number.peek() == last4)
                && account
                    .expiration_date
                    .as_ref()
                    .is_some_and(|expiry| expiry.peek() == expiry_mm_yyyy);
            if let (true, Some(token)) = (same_card, account.payment_method_identifier.as_ref()) {
                if !matches.iter().any(|known| known.peek() == token.peek()) {
                    matches.push(token);
                }
            }
        }
        matches
    }
}

// =============================================================================
// PAYMENT-ENVELOPE RESPONSES (PSync, Void, Refund, RSync)
// =============================================================================

/// The `{"status": "...", "payment": { … }}` envelope returned by
/// `/find_payment`, `/cancel_payment` and `/refund_payment`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaynearmePaymentEnvelope {
    pub status: Option<String>,
    pub response_code: Option<String>,
    pub payment: Option<PaynearmePayment>,
    #[serde(default)]
    pub errors: Vec<PaynearmeErrorItem>,
}

impl PaynearmePaymentEnvelope {
    pub(super) fn is_ok(&self) -> bool {
        envelope_is_ok(self.status.as_deref(), self.response_code.as_deref())
    }

    pub(super) fn transaction_id(&self) -> Option<String> {
        self.payment
            .as_ref()
            .and_then(|payment| payment.pnm_payment_identifier.clone())
    }
}
