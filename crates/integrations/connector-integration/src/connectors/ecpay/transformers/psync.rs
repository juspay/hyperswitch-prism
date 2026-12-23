use time::PrimitiveDateTime;

use super::*;

// =============================================================================
// PSYNC — POST /Cashier/QueryTradeInfo/V5 (https://developers.ecpay.com.tw/?p=2890)
// =============================================================================

/// `PlatformID` is for platform merchants; a general merchant sends it empty
/// (https://developers.ecpay.com.tw/?p=2890).
const NO_PLATFORM_ID: &str = "";

/// How long an unpaid order stays pending before PSync reports it expired.
///
/// ECPay technical support (written reply, 2026-12-08): the payment page expires 10
/// minutes after the shopper reaches it, and an expired order keeps reporting
/// `TradeStatus=0` forever — ECPay never reports the failure itself. The docs also say a
/// card order shows `0` while the bank has not answered and suggest querying again after 10
/// or 40 minutes (https://developers.ecpay.com.tw/?p=2890), without giving a maximum.
///
/// The window is far longer than that because the two mistakes are not equal: expiring late
/// only keeps an abandoned order pending, while expiring early can lose a real payment —
/// Hyperswitch ignores a paid notification for a payment that has already expired. It is
/// measured from `TradeDate`, the time ECPay received the order from the shopper's browser
/// (seen on stage).
pub(crate) const UNPAID_ORDER_EXPIRY: time::Duration = time::Duration::hours(24);

/// Error code reported when an unpaid order outlives [`UNPAID_ORDER_EXPIRY`]. ECPay has no
/// code for it (the order keeps `TradeStatus=0`), so the connector names it.
pub(crate) const PAYMENT_PAGE_EXPIRED: &str = "PAYMENT_PAGE_EXPIRED";

#[derive(Debug, Serialize)]
pub struct EcpayQueryTradeInfoParams {
    #[serde(rename = "MerchantID")]
    merchant_id: Secret<String>,
    #[serde(rename = "MerchantTradeNo")]
    merchant_trade_no: String,
    /// Unix seconds; ECPay rejects a request outside a
    /// 3-minute window (`10200084`, seen on stage).
    #[serde(rename = "TimeStamp")]
    timestamp: i64,
    #[serde(rename = "PlatformID")]
    platform_id: &'static str,
}

pub type EcpayPSyncRequest = EcpaySigned<EcpayQueryTradeInfoParams>;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EcpayRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for EcpayPSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: EcpayRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = EcpayAuthType::try_from(&router_data.connector_config)?;
        // The MerchantTradeNo Authorize generated and returned as the connector transaction
        // id. It is random, so it can only be read back, never re-derived.
        let merchant_trade_no = router_data
            .request
            .connector_transaction_id
            .get_connector_transaction_id()
            .change_context(IntegrationError::MissingConnectorTransactionID {
                context: IntegrationErrorContext::default(),
            })?;

        Self::sign(
            EcpayQueryTradeInfoParams {
                merchant_id: auth.merchant_id.clone(),
                merchant_trade_no,
                timestamp: common_utils::date_time::now_unix_timestamp(),
                platform_id: NO_PLATFORM_ID,
            },
            &auth.signing_keys,
        )
    }
}

/// The QueryTradeInfo answer: a signed `name=value&…` body, re-encoded as a JSON object
/// by `preprocess_response_bytes` before it reaches this type.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EcpayPSyncResponse(pub EcpayFields);

/// `TradeStatus` (https://developers.ecpay.com.tw/?p=2890; codes the doc does not list were
/// seen on stage).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum EcpayTradeStatus {
    /// Order created, not paid — or paid while the bank has not answered.
    #[serde(rename = "0")]
    Unpaid,
    /// Order paid (on a card, authorized; see [`PAID_ATTEMPT_STATUS`]).
    #[serde(rename = "1")]
    Paid,
    /// Order not established: the shopper did not complete the payment, so it failed.
    #[serde(rename = "10200095")]
    NotEstablished,
    /// No such order: the shopper's browser has not submitted the form yet (seen on stage).
    #[serde(rename = "10200047")]
    OrderNotFound,
    /// The request's CheckMacValue was rejected (seen on stage).
    #[serde(rename = "10200073")]
    CheckMacValueError,
    /// The request's TimeStamp fell outside the 3-minute window (seen on stage).
    #[serde(rename = "10200084")]
    TimeStampExpired,
    /// ECPay adds codes without notice; an unclassified code must not fail deserialization.
    #[serde(other)]
    Unknown,
}

/// The QueryTradeInfo fields PSync reads.
#[derive(Debug, Clone, Deserialize)]
pub struct EcpayTradeInfo {
    #[serde(rename = "MerchantTradeNo")]
    pub merchant_trade_no: String,
    #[serde(rename = "TradeStatus")]
    pub trade_status: EcpayTradeStatus,
    /// Empty while the order does not exist at ECPay.
    #[serde(rename = "TradeNo", default)]
    pub trade_no: String,
    /// Whole TWD, as a string.
    #[serde(rename = "TradeAmt", default)]
    pub trade_amt: String,
    /// When ECPay received the order, Taiwan time; empty while the order does not exist.
    #[serde(rename = "TradeDate", default)]
    pub trade_date: String,
    /// The card authorization serial: only with `NeedExtraPaidInfo=Y`, once paid.
    #[serde(default)]
    pub gwsr: String,
}

/// What a QueryTradeInfo answer means for the payment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EcpayTradeOutcome {
    Paid,
    /// The shopper has not paid (yet): the page is open, or the browser has not reached
    /// ECPay, or the bank has not answered.
    AwaitingShopper,
    /// Unpaid for longer than [`UNPAID_ORDER_EXPIRY`].
    Expired,
    /// ECPay reports the order as not established.
    Failed,
    /// The query proves nothing about the payment (a request-level error or an unknown
    /// code): leave its status as it is.
    Inconclusive,
}

impl EcpayTradeOutcome {
    pub fn attempt_status(self) -> Option<AttemptStatus> {
        match self {
            Self::Paid => Some(PAID_ATTEMPT_STATUS),
            Self::AwaitingShopper => Some(AttemptStatus::AuthenticationPending),
            Self::Expired => Some(AttemptStatus::Expired),
            Self::Failed => Some(AttemptStatus::Failure),
            Self::Inconclusive => None,
        }
    }
}

/// Classifies a QueryTradeInfo answer. `now` is injected so the expiry rule is testable.
pub fn trade_outcome(
    status: EcpayTradeStatus,
    trade_date: Option<PrimitiveDateTime>,
    now: PrimitiveDateTime,
) -> EcpayTradeOutcome {
    match status {
        EcpayTradeStatus::Paid => EcpayTradeOutcome::Paid,
        EcpayTradeStatus::Unpaid => match trade_date {
            Some(created) if now - created > UNPAID_ORDER_EXPIRY => EcpayTradeOutcome::Expired,
            Some(_) => EcpayTradeOutcome::AwaitingShopper,
            // An unpaid order always carries TradeDate; without one the expiry rule cannot
            // be applied, so nothing is concluded.
            None => EcpayTradeOutcome::Inconclusive,
        },
        EcpayTradeStatus::NotEstablished => EcpayTradeOutcome::Failed,
        EcpayTradeStatus::OrderNotFound => EcpayTradeOutcome::AwaitingShopper,
        EcpayTradeStatus::CheckMacValueError
        | EcpayTradeStatus::TimeStampExpired
        | EcpayTradeStatus::Unknown => EcpayTradeOutcome::Inconclusive,
    }
}

impl TryFrom<ResponseRouterData<EcpayPSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<EcpayPSyncResponse, Self>) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response: EcpayPSyncResponse(fields),
            router_data,
            http_code,
        } = item;

        // ECPay requires this check: the answer is trusted only if its CheckMacValue matches.
        let auth = auth_for_response(&router_data.connector_config, http_code)?;
        if !fields.has_valid_check_mac_value(&auth.signing_keys) {
            return Err(report!(handling_failed(
                Some(http_code),
                "ecpay: QueryTradeInfo CheckMacValue does not match; the response is not trusted",
            )));
        }
        let info: EcpayTradeInfo = fields.to_typed().change_context(deserialization_failed(
            http_code,
            "ecpay: QueryTradeInfo body lacks MerchantTradeNo or TradeStatus",
        ))?;

        // The answer must be about the order that was queried.
        let queried = router_data
            .request
            .connector_transaction_id
            .get_connector_transaction_id()
            .change_context(handling_failed(
                Some(http_code),
                "ecpay: PSync has no connector transaction id to match the answer against",
            ))?;
        if info.merchant_trade_no != queried {
            return Err(report!(handling_failed(
                Some(http_code),
                "ecpay: QueryTradeInfo answered for a different MerchantTradeNo",
            )));
        }

        let trade_status_code = fields.get("TradeStatus");
        let trade_amount = EcpayAmount::from_wire(&info.trade_amt);
        let outcome = trade_outcome(
            info.trade_status,
            from_ecpay_date_time(&info.trade_date),
            common_utils::date_time::now(),
        );

        let response = match outcome {
            EcpayTradeOutcome::Paid | EcpayTradeOutcome::AwaitingShopper => {
                let metadata = (outcome == EcpayTradeOutcome::Paid)
                    .then(|| paid_order_metadata(&info, trade_amount))
                    .flatten()
                    .as_ref()
                    .map(EcpayConnectorMetadata::to_value)
                    .transpose()
                    .change_context(handling_failed(
                        Some(http_code),
                        "ecpay: failed to record TradeNo and gwsr as connector metadata",
                    ))?;
                Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(queried.clone()),
                    redirection_data: None,
                    connector_metadata: metadata,
                    mandate_reference: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: Some(info.trade_no.clone())
                        .filter(|trade_no| !trade_no.is_empty()),
                    incremental_authorization_allowed: None,
                    splits: None,
                    status_code: http_code,
                    payment_account_reference: None,
                })
            }
            EcpayTradeOutcome::Expired => Err(in_band_error(
                Some(PAYMENT_PAGE_EXPIRED),
                Some(
                    "ECPay payment page expired: the order is still unpaid a day after the \
                     shopper reached it",
                ),
                None,
                http_code,
                Some(FlowStatus::Payment(AttemptStatus::Expired)),
                Some(queried.clone()),
            )),
            EcpayTradeOutcome::Failed => Err(in_band_error(
                trade_status_code,
                Some("Order not established: the shopper did not complete the ECPay payment"),
                None,
                http_code,
                Some(FlowStatus::Payment(AttemptStatus::Failure)),
                Some(queried.clone()),
            )),
            EcpayTradeOutcome::Inconclusive => Err(in_band_error(
                trade_status_code,
                Some("ECPay QueryTradeInfo did not return a payment result"),
                None,
                http_code,
                None,
                Some(queried.clone()),
            )),
        };

        // Inconclusive answers keep the payment's current status.
        let status = outcome
            .attempt_status()
            .unwrap_or(router_data.resource_common_data.status);

        // Only an answer about an order ECPay holds echoes its amount. "No such order" and
        // request-level errors (stale TimeStamp, CheckMacValue error) echo TradeAmt=0 (seen
        // on stage), and the server compares amounts on every answer, error or not, so
        // comparing them would mark the payment IntegrityFailure.
        let integrity_object = if outcome == EcpayTradeOutcome::Inconclusive
            || info.trade_status == EcpayTradeStatus::OrderNotFound
        {
            None
        } else {
            trade_amount
                .and_then(EcpayAmount::to_money)
                .map(|money| PaymentSynIntegrityObject {
                    amount: money.amount(),
                    currency: money.currency(),
                })
        };

        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data
            },
            request: PaymentsSyncData {
                integrity_object,
                ..router_data.request
            },
            ..router_data
        })
    }
}

/// The metadata later flows need, once the order is paid and carries all three values.
fn paid_order_metadata(
    info: &EcpayTradeInfo,
    trade_amount: Option<EcpayAmount>,
) -> Option<EcpayConnectorMetadata> {
    EcpayConnectorMetadata::for_paid_order(&info.trade_no, &info.gwsr, trade_amount)
}
