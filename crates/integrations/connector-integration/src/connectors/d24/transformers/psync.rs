use super::*;

// =============================================================================
// PSYNC — GET /v3/deposits/{deposit_id}
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, strum::Display)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
pub enum D24DepositStatus {
    Completed,
    Pending,
    Created,
    Declined,
    Cancelled,
    Expired,
    EarlyReleased,
    ForReview,
    /// Directa24 may add deposit statuses without notice. Without this arm an
    /// unannounced value fails the whole PSync deserialization and strands the
    /// payment at its previous status. Degrading to `Pending` keeps the poll
    /// alive and never invents a terminal state — the same rule the refund
    /// enums below follow.
    #[serde(other)]
    Unknown,
}

impl From<D24DepositStatus> for AttemptStatus {
    fn from(status: D24DepositStatus) -> Self {
        match status {
            D24DepositStatus::Completed => Self::Charged,
            // The customer opened the checkout but has not finished paying.
            // Ambiguous, not terminal — never map this to Failure.
            D24DepositStatus::Pending => Self::Pending,
            // Deposit exists, the customer has not opened the link yet: still
            // redirect-awaited.
            D24DepositStatus::Created => Self::AuthenticationPending,
            // "No transaction will change its status from DECLINED."
            D24DepositStatus::Declined => Self::Failure,
            // NOTE: Directa24 documents that EXPIRED and CANCELLED deposits can
            // be moved back to COMPLETED by D24 support after manual
            // intervention. Hyperswitch treats both as terminal and stops
            // polling, so such a reversal is reconciled out of band rather than
            // picked up by PSync. Accepted deliberately.
            D24DepositStatus::Cancelled => Self::Voided,
            D24DepositStatus::Expired => Self::Expired,
            // TRAP: reads terminal, is not. Early release credits the MERCHANT's
            // balance ahead of settlement while, per D24, "the customer hasn't
            // paid yet and the money won't be credited". Mapping it to Charged
            // books unpaid revenue. Only reachable when `early_release: true`
            // was sent — which this integration never does — but handled anyway.
            D24DepositStatus::EarlyReleased => Self::Pending,
            // TRAP: a transient anti-fraud hold that resolves to COMPLETED or
            // DECLINED on its own. NOT Unresolved (Hyperswitch reads that as
            // needing merchant action) and NOT Failure (it may still succeed).
            D24DepositStatus::ForReview => Self::Pending,
            // An undocumented status. Keep polling rather than guessing a
            // terminal outcome in either direction.
            D24DepositStatus::Unknown => Self::Pending,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct D24SyncResponse {
    pub deposit_id: i64,
    pub status: D24DepositStatus,
    /// `THIRD_PARTY_PAYER` or `AMOUNT_MISMATCH` — documented as "relevant for
    /// bank transfers paid from another account / wrong amount". Surfaced as
    /// the raw connector status reason; the amount comparison below does not
    /// depend on it, because the figures are authoritative and this field is
    /// nullable.
    pub status_reason: Option<String>,
    pub invoice_id: Option<String>,
    pub user_id: Option<Secret<String>>,
    pub country: Option<String>,
    pub currency: Option<Currency>,
    pub local_amount: Option<FloatMajorUnit>,
    pub usd_amount: Option<FloatMajorUnit>,
    pub amount: Option<FloatMajorUnit>,
    pub payment_method: Option<String>,
    pub payment_type: Option<String>,
}

/// The settled amount from a deposit sync, expressed in the currency the caller
/// asked about — or `None` when it cannot be pinned to that currency.
///
/// `amount` and `local_amount` are both documented as "amount in local
/// currency", i.e. the currency in `currency`; `usd_amount` is the USD
/// equivalent. A Directa24 deposit may be created in the local currency **or**
/// in USD (Authorize guard 3), so only one of the two is comparable with
/// `PaymentsSyncData::amount`. Anything else returns `None` rather than a guess:
/// comparing a MXN figure against a USD request would report every such deposit
/// as underpaid.
fn d24_settled_amount(response: &D24SyncResponse, requested: Currency) -> Option<FloatMajorUnit> {
    match response.currency {
        Some(currency) if currency == requested => response.amount.or(response.local_amount),
        _ if requested == Currency::USD => response.usd_amount,
        _ => None,
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<D24SyncResponse, D24RouterData<Self, T>>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<D24SyncResponse, D24RouterData<Self, T>>,
    ) -> Result<Self, Self::Error> {
        let connector = item.router_data.connector;
        let item = ResponseRouterData {
            response: item.response,
            router_data: item.router_data.router_data,
            http_code: item.http_code,
        };
        let response = item.response;
        let raw_status = response.status.to_string();

        // A COMPLETED deposit is not necessarily a fully paid one. WebPay
        // settles a card for the exact amount requested, but a local bank
        // transfer is pushed by the payer, who controls what actually arrives:
        // Directa24 completes the deposit for the amount received and flags the
        // difference with `status_reason: AMOUNT_MISMATCH`. Mapping COMPLETED
        // straight to `Charged` would book the full requested amount as
        // settled, so compare the two first.
        //
        // The status is only ever downgraded (`Charged` -> `PartialCharged`),
        // never upgraded: an overpaid deposit is still fully charged, and the
        // surplus is reconciled out of band. When the settled amount is unknown
        // — no comparable figure, or a conversion that fails — the mapping
        // falls back to the connector's own status rather than inventing a
        // partial payment or stranding the poll.
        let requested_currency = item.router_data.request.money.currency();
        let settled_amount = d24_settled_amount(&response, requested_currency)
            .and_then(|amount| connector.convert_back(amount, requested_currency).ok());

        let mut status = AttemptStatus::from(response.status);
        if status == AttemptStatus::Charged
            && settled_amount
                .as_ref()
                .is_some_and(|settled| settled.amount() < item.router_data.request.money.amount())
        {
            status = AttemptStatus::PartialCharged;
        }

        // Report the figure alongside the status, so the caller reconciles
        // against what was really paid. Only once money has settled: before
        // that `amount` is the amount D24 is waiting for, not a receipt.
        let amount_captured = matches!(
            status,
            AttemptStatus::Charged | AttemptStatus::PartialCharged
        )
        .then_some(settled_amount)
        .flatten();

        // A DECLINED deposit is reported through `status`, not by returning an
        // Err: the UCS PSync convention is that the sync response carries the
        // attempt status and the flow itself succeeded.
        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                captured_money: amount_captured,
                raw_connector_status: Some(RawConnectorStatus {
                    code: Some(raw_status.clone()),
                    message: Some(raw_status),
                    reason: response.status_reason.clone(),
                }),
                ..item.router_data.resource_common_data
            },
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(response.deposit_id.to_string()),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: response.invoice_id.clone(),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            ..item.router_data
        })
    }
}
