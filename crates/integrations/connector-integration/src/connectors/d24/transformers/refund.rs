use super::*;

// =============================================================================
// REFUND — POST /v3/refunds
// =============================================================================

/// `POST {base}/v3/refunds`.
///
/// `deposit_id` **and** `invoice_id` are both listed in the OpenAPI
/// `RefundRequest.required` — Directa24 binds a refund to a deposit by the pair,
/// not by the deposit id alone.
///
/// Two documented optional fields are deliberately absent:
///
/// * `notification_url` — not sent, for the same reason it is not sent on
///   `POST /v3/deposits`: `IncomingWebhook` is an empty impl, so supplying it
///   would make D24 POST refund notifications at an endpoint that cannot parse
///   them. Refund state is resolved by RSync instead.
/// * `bank_account` — documented as *"Required for refunds to bank accounts
///   (**not** for credit card refunds)"*. WebPay's D24 `payment_type` is
///   `CREDIT_CARD`, so the credit-card branch applies and no bank account
///   exists to send. This is the one assumption in this flow that could not be
///   confirmed from the documentation; if it is wrong D24 answers HTTP 400
///   `804 MISSING_BANK_ACCOUNT`, which is cheap and unambiguous. Guessing a
///   bank account instead would send money to the wrong place.
///
///   A local bank-transfer deposit (SPEI, Pix, ...) *does* need a bank account
///   to be refunded, and no UCS refund field carries one, so those refunds are
///   not supported. Hyperswitch rejects them before calling UCS (its D24
///   `local_bank_transfer` refunds are `NotSupported`); this flow rejects them
///   locally too — see the guard below. `RefundsData` carries no payment method
///   *type*, only an optional `payment_method_data`, so the guard fires only
///   when the caller populated `PaymentServiceRefundRequest.payment_method`.
///   Without it the refund is still attempted and D24 answers
///   `804 MISSING_BANK_ACCOUNT`.
#[derive(Debug, Serialize)]
pub struct D24RefundRequest {
    /// Typed `integer` by the OpenAPI, so it is serialised unquoted.
    pub deposit_id: i64,
    /// The `invoice_id` that was sent at deposit creation.
    pub invoice_id: String,
    /// ALWAYS sent, never omitted. Directa24 reads an absent `amount` as
    /// "refund the full deposit", and it supports multiple cumulative partial
    /// refunds — so omitting it after a first partial refund would attempt the
    /// full amount again and fail with `802 INVALID_AMOUNT_TO_REFUND`. No field
    /// on the refund request carries the *remaining* refundable amount
    /// (`minor_payment_amount` is the original deposit amount, not the
    /// residual), so the requested amount is the only correct value to send.
    pub amount: FloatMajorUnit,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comments: Option<String>,
}

/// Directa24 caps `comments` at 200 characters. It is free text carrying no
/// identity and no routing meaning, so an over-long reason is truncated rather
/// than rejected — truncation cannot misdirect money, while failing the refund
/// locally over a merchant's prose would.
const D24_REFUND_COMMENTS_MAX_LEN: usize = 200;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        D24RouterData<RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>, T>,
    > for D24RefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: D24RouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;

        // --- Guard: local bank-transfer deposits ------------------------------
        // Directa24 refunds a bank-transfer deposit to a bank account and needs
        // `bank_account` to do it; no UCS refund field carries one, so the call
        // can only come back as `804 MISSING_BANK_ACCOUNT`. Hyperswitch already
        // blocks these upstream — this is the independent UCS-side guard, for
        // any other caller and for the day that upstream rule changes.
        //
        // `payment_method` is optional on `PaymentServiceRefundRequest`, so a
        // caller that omits it is not blocked here and still gets D24's `804`.
        // Refusing every refund that omits it would break WebPay refunds, which
        // are supported.
        if let Some(PaymentMethodData::BankTransfer(bank_transfer_data)) =
            request.payment_method_data.as_ref()
        {
            if matches!(
                bank_transfer_data.deref(),
                BankTransferData::LocalBankTransfer { .. }
            ) {
                return Err(error_stack::report!(IntegrationError::NotSupported {
                    message: "refunding a LocalBankTransfer deposit (Directa24 returns it to a \
                              bank account and requires bank_account, which no UCS refund field \
                              carries)"
                        .to_string(),
                    connector: "d24",
                    context: IntegrationErrorContext {
                        suggested_action: Some(
                            "Refund a Directa24 local bank transfer out of band, through the \
                             Directa24 dashboard or support, where the payer's bank account can \
                             be supplied."
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                }));
            }
        }

        // `connector_transaction_id` holds exactly what Authorize wrote into
        // `ResponseId::ConnectorTransactionId` — `deposit_id.to_string()`. The
        // OpenAPI types `deposit_id` as an integer, so it is parsed back rather
        // than forwarded as a string: a quoted id would be rejected by D24's
        // bean validation as an opaque field error.
        let deposit_id = request
            .connector_transaction_id
            .parse::<i64>()
            .map_err(|_| {
                error_stack::report!(IntegrationError::InvalidDataFormat {
                    field_name: "connector_transaction_id",
                    context: IntegrationErrorContext {
                        suggested_action: Some(
                            "Directa24's deposit_id is an integer. Set connector_transaction_id \
                             on the refund request to the deposit_id returned by \
                             POST /v3/deposits."
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                })
            })?;

        // `invoice_id` is the *payment's* reference, not the refund's.
        // `RefundsData::connector_order_id` is documented as "connector-side
        // identifier for the original payment that this refund targets" and is
        // populated from the same `payment_attempt.connector_request_reference_id`
        // that Authorize turned into `invoice_id`. Running it back through
        // `sanitize_invoice_id` — which is idempotent on its own output —
        // reproduces the stored value byte for byte.
        //
        // NOT `RefundFlowData::connector_request_reference_id` and NOT
        // `RefundsData::refund_id`: both are the merchant refund id, which
        // identifies the refund rather than the payment.
        let invoice_id = sanitize_invoice_id(&request.get_connector_order_id().map_err(|_| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "connector_order_id",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Set connector_order_id on the refund request to the original payment's \
                         connector_request_reference_id — the value Directa24 stored as the \
                         deposit's invoice_id. POST /v3/refunds requires invoice_id alongside \
                         deposit_id and there is no other field on the refund request that \
                         carries the payment's reference."
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })
        })?);

        // An empty result means the original `invoice_id` was empty too, in
        // which case Directa24 autogenerated one (`merchant_invoice_id`) that is
        // not reachable from the refund context. Refuse locally rather than send
        // `invoice_id: ""` and have D24 refund against the wrong deposit or
        // reject the call opaquely.
        if invoice_id.is_empty() {
            return Err(error_stack::report!(
                IntegrationError::MissingRequiredField {
                    field_name: "connector_order_id",
                    context: IntegrationErrorContext {
                        suggested_action: Some(
                            "connector_order_id contains no character Directa24 accepts in an \
                             invoice_id (^[A-Za-z0-9-_]*$), so the value the deposit was created \
                             with cannot be reconstructed."
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                }
            ));
        }

        let amount = utils::convert_amount(item.connector.amount_converter, &request.refund_money)?;

        let comments = request.reason.as_ref().and_then(|reason| {
            let trimmed: String = reason.chars().take(D24_REFUND_COMMENTS_MAX_LEN).collect();
            (!trimmed.is_empty()).then_some(trimmed)
        });

        Ok(Self {
            deposit_id,
            invoice_id,
            amount,
            comments,
        })
    }
}

// =============================================================================
// REFUND RESPONSE
// =============================================================================

/// Directa24 types `refund_id` as a `string` in the OpenAPI while noting it
/// "might be an integer or a string depending on the refund method"; the create
/// example quotes it and the webhook example emits it bare. Both must parse.
///
/// `Text` is listed first because `#[serde(untagged)]` tries the variants in
/// order, and `serde_json::Number` is used rather than `i64` so that an
/// unexpectedly large or fractional id still deserialises. Its `Display` renders
/// `80000001` without a `.0` suffix, so the id round-trips into the RSync URL
/// unchanged.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum D24RefundId {
    Text(String),
    Number(serde_json::Number),
}

impl std::fmt::Display for D24RefundId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text(value) => f.write_str(value),
            Self::Number(value) => write!(f, "{value}"),
        }
    }
}

/// `refund_info.result` on the **create** response.
///
/// Unlike [`D24DepositStatus`] this enum carries a catch-all. The difference is
/// deliberate: by the time this field is read Directa24 has already accepted the
/// refund and the body carries the `refund_id`. Refusing to deserialise over an
/// unannounced result would throw away the only handle on a refund that is now
/// being processed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, strum::Display)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
pub enum D24RefundResult {
    Success,
    InProgress,
    Rejected,
    #[serde(other)]
    Unknown,
}

impl From<D24RefundResult> for common_enums::RefundStatus {
    fn from(result: D24RefundResult) -> Self {
        match result {
            D24RefundResult::Success => Self::Success,
            D24RefundResult::InProgress => Self::Pending,
            // Reported through the status, NOT by returning an Err: the HTTP
            // response is a 200 and it carries a `refund_id`. An Err would
            // discard `connector_refund_id`, leaving a refund Directa24 knows
            // about that Hyperswitch can never poll or reconcile.
            D24RefundResult::Rejected => Self::Failure,
            // Never invent a terminal state for a value the API did not
            // announce — RSync resolves it.
            D24RefundResult::Unknown => Self::Pending,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct D24RefundInfo {
    #[serde(rename = "type")]
    pub refund_type: Option<String>,
    pub result: Option<D24RefundResult>,
    pub reason: Option<String>,
    /// Documented inconsistently (integer in one example, string in another).
    pub reason_code: Option<serde_json::Value>,
    pub payment_method: Option<String>,
    pub payment_method_name: Option<String>,
    pub amount: Option<FloatMajorUnit>,
    pub currency: Option<Currency>,
    pub created_at: Option<String>,
}

/// `200` from `POST /v3/refunds`.
///
/// Directa24 publishes a single `RefundSuccessResponse` schema, not two. It
/// carries `refund_id` plus three members the schema annotates as "Returned for
/// synchronously processed credit card refunds": `deposit_id`,
/// `merchant_invoice_id` and `refund_info`. So the two shapes people describe —
/// the synchronous card one and the bank/APM `{"refund_id": ...}` one — differ
/// only by the *presence* of those three, and `refund_id` is common to both.
/// WebPay (a card method) therefore returns `refund_id` as well; a single
/// all-optional struct covers both shapes. An `#[serde(untagged)]` enum would be
/// strictly worse: a merely missing field would silently select the wrong arm.
///
/// `refund_id` is nonetheless the one field kept required, and that is a
/// deliberate strictness beyond the schema — `RefundSuccessResponse` declares no
/// `required` array at all. `RefundsResponseData::connector_refund_id` is a
/// non-optional `String`, so an absent id could only be papered over by writing
/// the merchant refund id there, producing a refund that 404s on every
/// subsequent poll, for ever. A hard deserialisation failure is the better
/// outcome, and the raw body is still preserved on the error path.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct D24RefundResponse {
    pub refund_id: D24RefundId,
    pub deposit_id: Option<i64>,
    pub merchant_invoice_id: Option<String>,
    pub refund_info: Option<D24RefundInfo>,
}

impl TryFrom<ResponseRouterData<D24RefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<D24RefundResponse, Self>) -> Result<Self, Self::Error> {
        let response = item.response;

        let result = response.refund_info.as_ref().and_then(|info| info.result);

        // No `refund_info` at all is the documented bank/APM shape, which
        // carries no result field. Directa24 has acknowledged the refund but has
        // not said it settled — defaulting to Success there would book every
        // such refund as complete on acknowledgement alone.
        let refund_status = result.map_or(common_enums::RefundStatus::Pending, Into::into);

        let raw_status = result.map(|result| result.to_string());
        let raw_reason = response
            .refund_info
            .as_ref()
            .and_then(|info| info.reason.clone());

        Ok(Self {
            resource_common_data: RefundFlowData {
                status: refund_status,
                raw_connector_status: Some(RawConnectorStatus {
                    code: raw_status.clone(),
                    message: raw_status,
                    reason: raw_reason,
                }),
                ..item.router_data.resource_common_data
            },
            response: Ok(RefundsResponseData {
                connector_refund_id: response.refund_id.to_string(),
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
}
