use super::*;

// =============================================================================
// CAPTURE / VOID / REFUND — POST /CreditDetail/DoAction
// (https://developers.ecpay.com.tw/?p=2885)
// =============================================================================

/// `Action`. ECPay also defines `E` (cancel a close), which no flow sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum EcpayDoAction {
    /// `C` (close): request the capture; the order is queued and sent to the bank in
    /// ECPay's nightly batch.
    #[serde(rename = "C")]
    Capture,
    /// `R` (refund): refund part or all of a captured order. `TotalAmount` is the amount
    /// refunded by this call (R 30 then R 20 left a −50 record, seen on stage).
    #[serde(rename = "R")]
    Refund,
    /// `N` (abandon): release an authorization that has not been captured, always in full.
    #[serde(rename = "N")]
    Abandon,
}

#[derive(Debug, Serialize)]
pub struct EcpayDoActionParams {
    #[serde(rename = "MerchantID")]
    merchant_id: Secret<String>,
    #[serde(rename = "MerchantTradeNo")]
    merchant_trade_no: String,
    /// Mandatory: an empty TradeNo is refused (`10200027`, seen on stage).
    #[serde(rename = "TradeNo")]
    trade_no: String,
    #[serde(rename = "Action")]
    action: EcpayDoAction,
    #[serde(rename = "TotalAmount")]
    total_amount: EcpayAmount,
}

// The flow macros derive one bridge type per request/response *name*, so each flow gets
// its own alias of the shared DoAction types.
pub type EcpayCaptureRequest = EcpaySigned<EcpayDoActionParams>;
pub type EcpayVoidRequest = EcpaySigned<EcpayDoActionParams>;
pub type EcpayRefundRequest = EcpaySigned<EcpayDoActionParams>;

/// The DoAction answer: an unsigned `name=value&…` body (DoAction documents no
/// CheckMacValue, and none is sent), re-encoded as a JSON object by
/// `preprocess_response_bytes`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EcpayDoActionResponse(pub EcpayFields);

pub type EcpayCaptureResponse = EcpayDoActionResponse;
pub type EcpayVoidResponse = EcpayDoActionResponse;
pub type EcpayRefundResponse = EcpayDoActionResponse;

#[derive(Debug, Clone, Deserialize)]
pub struct EcpayDoActionResult {
    #[serde(rename = "RtnCode")]
    pub rtn_code: String,
    #[serde(rename = "RtnMsg", default)]
    pub rtn_msg: String,
    #[serde(rename = "MerchantTradeNo", default)]
    pub merchant_trade_no: String,
}

/// `1` is success, every other code a failure (https://developers.ecpay.com.tw/?p=2885).
const RTN_CODE_SUCCEEDED: &str = "1";
/// Update failed: ECPay processed the action and refused it; the reason is the token in
/// parentheses at the end of `RtnMsg` (seen on stage).
const RTN_CODE_UPDATE_FAILED: &str = "10000002";

/// `error_close`: `C` on an order that is already closed — it has been captured (seen
/// on stage). ECPay technical support confirmed a repeated capture never charges
/// twice (written reply, 2026-12-08).
const REASON_ALREADY_CLOSED: &str = "error_close";
/// `error_nopay`: `C` or `N` on an order whose authorization was already released with `N`
/// (both seen on stage).
const REASON_NO_AUTHORIZATION: &str = "error_nopay";
/// `error_overDAY`: `C` more than 21 days after the authorization (seen on stage).
const REASON_CAPTURE_TOO_LATE: &str = "error_overDAY";
/// `error_closed`: `N` on an order already captured, queued or settled (both seen on stage).
const REASON_VOID_AFTER_CAPTURE: &str = "error_closed";
/// `error_amount_R`: a refund above the order amount, and also a refund on an
/// order that is only authorized, not captured yet.
const REASON_REFUND_AMOUNT: &str = "error_amount_R";

/// What a DoAction answer means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EcpayDoActionOutcome {
    Succeeded,
    /// RtnCode `10000002`: ECPay refused the action for the given reason.
    Refused {
        reason: Option<String>,
    },
    /// Any other RtnCode: the request was not acted on, e.g. `0` no such order (also returned
    /// for an order that exists but was never paid) or `10200027` TradeNo Error.
    Rejected,
}

impl EcpayDoActionResult {
    pub fn outcome(&self) -> EcpayDoActionOutcome {
        match self.rtn_code.as_str() {
            RTN_CODE_SUCCEEDED => EcpayDoActionOutcome::Succeeded,
            RTN_CODE_UPDATE_FAILED => EcpayDoActionOutcome::Refused {
                reason: rtn_msg_reason(&self.rtn_msg).map(str::to_string),
            },
            // RtnCode is an open numeric set: every code other than 1 is a failure
            // (https://developers.ecpay.com.tw/?p=2885).
            _ => EcpayDoActionOutcome::Rejected,
        }
    }

    /// An explanation for refusals whose ECPay wording misleads.
    fn explanation(&self) -> Option<String> {
        let explanation = match rtn_msg_reason(&self.rtn_msg)? {
            REASON_CAPTURE_TOO_LATE => {
                "ECPay takes a capture request only within 21 days of the authorization; after \
                 that, the merchant has to ask ECPay to capture the order"
            }
            REASON_VOID_AFTER_CAPTURE => {
                "The order is already captured, by a Capture call or by the ECPay account's \
                 daily auto-close: sync the payment, then refund it"
            }
            REASON_REFUND_AMOUNT => {
                "ECPay refuses a refund above the captured amount, and any refund before the \
                 order is captured"
            }
            _ => return None,
        };
        Some(explanation.to_string())
    }

    fn error(
        &self,
        http_code: u16,
        attempt_status: Option<FlowStatus>,
        connector_transaction_id: Option<String>,
    ) -> ErrorResponse {
        in_band_error(
            Some(&self.rtn_code),
            Some(&self.rtn_msg),
            self.explanation(),
            http_code,
            attempt_status,
            connector_transaction_id,
        )
    }
}

fn do_action_result(
    fields: &EcpayFields,
    http_code: u16,
) -> Result<EcpayDoActionResult, error_stack::Report<ConnectorError>> {
    fields.to_typed().change_context(deserialization_failed(
        http_code,
        "ecpay: DoAction body lacks RtnCode",
    ))
}

fn do_action_request(
    config: &ConnectorSpecificConfig,
    merchant_trade_no: String,
    metadata: &EcpayConnectorMetadata,
    action: EcpayDoAction,
    total_amount: EcpayAmount,
) -> Result<EcpaySigned<EcpayDoActionParams>, error_stack::Report<IntegrationError>> {
    let auth = EcpayAuthType::try_from(config)?;
    EcpaySigned::sign(
        EcpayDoActionParams {
            merchant_id: auth.merchant_id.clone(),
            merchant_trade_no,
            trade_no: metadata.trade_no.clone(),
            action,
            total_amount,
        },
        &auth.signing_keys,
    )
}

// -----------------------------------------------------------------------------
// Capture (C)
// -----------------------------------------------------------------------------

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EcpayRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for EcpayCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: EcpayRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let merchant_trade_no = router_data
            .request
            .get_connector_transaction_id()
            .change_context(IntegrationError::MissingConnectorTransactionID {
                context: IntegrationErrorContext::default(),
            })?;
        let metadata = EcpayConnectorMetadata::from_feature_data(
            router_data.request.connector_feature_data.as_ref(),
        )?;
        let amount = EcpayAmount::from_money(&router_data.request.capture_money)?;
        // Whether `C` takes a smaller amount is not documented; only full captures are
        // sent.
        if amount.whole_twd() != metadata.trade_amt {
            return Err(report!(IntegrationError::NotSupported {
                message: "partial capture".to_string(),
                connector: ECPAY,
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Capture the full authorized amount; ECPay does not document partial \
                         captures"
                            .to_string(),
                    ),
                    doc_url: Some(DO_ACTION_DOC_URL.to_string()),
                    ..Default::default()
                },
            }));
        }
        do_action_request(
            &router_data.connector_config,
            merchant_trade_no,
            &metadata,
            EcpayDoAction::Capture,
            amount,
        )
    }
}

impl TryFrom<ResponseRouterData<EcpayCaptureResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<EcpayCaptureResponse, Self>) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response: EcpayDoActionResponse(fields),
            router_data,
            http_code,
        } = item;
        let result = do_action_result(&fields, http_code)?;
        let merchant_trade_no = router_data
            .request
            .get_connector_transaction_id()
            .change_context(handling_failed(
                Some(http_code),
                "ecpay: Capture has no connector transaction id",
            ))?;

        let (status, response) = match result.outcome() {
            EcpayDoActionOutcome::Succeeded => (
                AttemptStatus::Charged,
                Ok(transaction_response(&merchant_trade_no, http_code)),
            ),
            EcpayDoActionOutcome::Refused { reason }
                if reason.as_deref() == Some(REASON_ALREADY_CLOSED) =>
            {
                (
                    AttemptStatus::Charged,
                    Ok(transaction_response(&merchant_trade_no, http_code)),
                )
            }
            EcpayDoActionOutcome::Refused { reason }
                if reason.as_deref() == Some(REASON_NO_AUTHORIZATION) =>
            {
                (
                    AttemptStatus::CaptureFailed,
                    Err(result.error(
                        http_code,
                        Some(FlowStatus::Payment(AttemptStatus::CaptureFailed)),
                        Some(merchant_trade_no.clone()),
                    )),
                )
            }
            // Not captured, and the authorization still stands: the capture can be retried or
            // the payment voided.
            EcpayDoActionOutcome::Refused { .. } | EcpayDoActionOutcome::Rejected => (
                AttemptStatus::Authorized,
                Err(result.error(
                    http_code,
                    Some(FlowStatus::Payment(AttemptStatus::Authorized)),
                    Some(merchant_trade_no.clone()),
                )),
            ),
        };

        // DoAction echoes no amount: the integrity object mirrors the request.
        let integrity_object = Some(CaptureIntegrityObject {
            amount_to_capture: router_data.request.capture_money.amount(),
            currency: router_data.request.currency,
        });

        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data
            },
            request: PaymentsCaptureData {
                integrity_object,
                ..router_data.request
            },
            ..router_data
        })
    }
}

// -----------------------------------------------------------------------------
// Void (N)
// -----------------------------------------------------------------------------

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EcpayRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for EcpayVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: EcpayRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        // TradeNo and gwsr are recorded once ECPay reports the order paid. Without them the
        // shopper has usually not paid, and ECPay holds nothing to release. Cancelling
        // locally is not safe: the shopper can still pay on the open payment page.
        if router_data.request.connector_feature_data.is_none() {
            return Err(report!(IntegrationError::NotSupported {
                message: "voiding an ECPay order with no recorded payment (unpaid)".to_string(),
                connector: ECPAY,
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Sync the payment first. If ECPay reports it paid, void it again. If \
                         the shopper has not paid, there is nothing to release: ECPay never \
                         charges an unpaid order. A payment sync marks it expired a day after \
                         the shopper reached ECPay's payment page; if the checkout form was \
                         never submitted, ECPay has no order and the payment stays pending, \
                         but it can only be paid if the shopper opens the checkout page again"
                            .to_string(),
                    ),
                    doc_url: Some(DO_ACTION_DOC_URL.to_string()),
                    ..Default::default()
                },
            }));
        }
        let metadata = EcpayConnectorMetadata::from_feature_data(
            router_data.request.connector_feature_data.as_ref(),
        )?;
        // N always releases the whole order amount, the one ECPay reported for the order.
        do_action_request(
            &router_data.connector_config,
            router_data.request.connector_transaction_id.clone(),
            &metadata,
            EcpayDoAction::Abandon,
            EcpayAmount::from_whole_twd(metadata.trade_amt),
        )
    }
}

impl TryFrom<ResponseRouterData<EcpayVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<EcpayVoidResponse, Self>) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response: EcpayDoActionResponse(fields),
            router_data,
            http_code,
        } = item;
        let result = do_action_result(&fields, http_code)?;
        let merchant_trade_no = router_data.request.connector_transaction_id.clone();

        let (status, response) = match result.outcome() {
            EcpayDoActionOutcome::Succeeded => (
                AttemptStatus::Voided,
                Ok(transaction_response(&merchant_trade_no, http_code)),
            ),
            // Nothing is authorized any more, for example because an earlier void went through
            // and its answer was lost.
            EcpayDoActionOutcome::Refused { reason }
                if reason.as_deref() == Some(REASON_NO_AUTHORIZATION) =>
            {
                (
                    AttemptStatus::Voided,
                    Ok(transaction_response(&merchant_trade_no, http_code)),
                )
            }
            // Not released, so the payment is not over: `VoidFailed` would end it. Not
            // `Charged` for a captured order either: a void answer carries no captured
            // amount. The next payment sync reads the capture.
            EcpayDoActionOutcome::Refused { .. } | EcpayDoActionOutcome::Rejected => (
                AttemptStatus::Authorized,
                Err(result.error(
                    http_code,
                    Some(FlowStatus::Payment(AttemptStatus::Authorized)),
                    Some(merchant_trade_no.clone()),
                )),
            ),
        };

        // DoAction echoes the MerchantTradeNo it acted on; the echo is empty only when ECPay
        // refused the request before looking the order up, and then the request's
        // own id is mirrored.
        let integrity_object = Some(PaymentVoidIntegrityObject {
            connector_transaction_id: Some(result.merchant_trade_no.clone())
                .filter(|echoed| !echoed.is_empty())
                .unwrap_or(merchant_trade_no),
        });

        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data
            },
            request: PaymentVoidData {
                integrity_object,
                ..router_data.request
            },
            ..router_data
        })
    }
}

// -----------------------------------------------------------------------------
// Refund (R)
// -----------------------------------------------------------------------------

/// ECPay issues no refund id, and refunds of one order made before the previous one is
/// settled share a single refund record (seen on stage). The connector refund
/// id therefore carries what RSync needs — the order's `gwsr`, the key of QueryTrade/V2 — followed by the
/// Hyperswitch refund id that keeps it unique: `{gwsr}-{refund_id}`.
pub struct EcpayConnectorRefundId;

impl EcpayConnectorRefundId {
    pub fn build(gwsr: &str, refund_id: &str) -> String {
        format!("{gwsr}-{refund_id}")
    }

    /// The `gwsr` part; `None` if the id is not one this connector built.
    pub fn gwsr(connector_refund_id: &str) -> Option<&str> {
        connector_refund_id
            .split_once('-')
            .map(|(gwsr, _)| gwsr)
            .filter(|gwsr| !gwsr.is_empty() && gwsr.bytes().all(|byte| byte.is_ascii_digit()))
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EcpayRouterData<RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>, T>,
    > for EcpayRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: EcpayRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let metadata = EcpayConnectorMetadata::from_feature_data(
            router_data.request.connector_feature_data.as_ref(),
        )?;
        do_action_request(
            &router_data.connector_config,
            router_data.request.connector_transaction_id.clone(),
            &metadata,
            EcpayDoAction::Refund,
            EcpayAmount::from_money(&router_data.request.refund_money)?,
        )
    }
}

impl TryFrom<ResponseRouterData<EcpayRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<EcpayRefundResponse, Self>) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response: EcpayDoActionResponse(fields),
            router_data,
            http_code,
        } = item;
        let result = do_action_result(&fields, http_code)?;

        let (refund_status, response) = match result.outcome() {
            // Accepted: the refund record stays queued until ECPay's nightly batch sends it to
            // the bank, about a day later (seen on stage). RSync follows it.
            EcpayDoActionOutcome::Succeeded => {
                let metadata = EcpayConnectorMetadata::from_feature_data(
                    router_data.request.connector_feature_data.as_ref(),
                )
                .change_context(handling_failed(
                    Some(http_code),
                    "ecpay: the refund was accepted but its gwsr is unknown",
                ))?;
                (
                    RefundStatus::Pending,
                    Ok(RefundsResponseData {
                        connector_refund_id: EcpayConnectorRefundId::build(
                            &metadata.gwsr,
                            &router_data.request.refund_id,
                        ),
                        refund_status: RefundStatus::Pending,
                        status_code: http_code,
                        acquirer_reference_number: None,
                    }),
                )
            }
            // Any other RtnCode: ECPay did not execute the refund, so no money moved.
            EcpayDoActionOutcome::Refused { .. } | EcpayDoActionOutcome::Rejected => (
                RefundStatus::Failure,
                Err(result.error(
                    http_code,
                    Some(FlowStatus::Refund(RefundStatus::Failure)),
                    Some(router_data.request.connector_transaction_id.clone()),
                )),
            ),
        };

        // DoAction echoes no amount: the integrity object mirrors the request.
        let integrity_object = Some(RefundIntegrityObject {
            refund_amount: router_data.request.refund_money.amount(),
            currency: router_data.request.currency,
        });

        Ok(Self {
            response,
            resource_common_data: RefundFlowData {
                status: refund_status,
                ..router_data.resource_common_data
            },
            request: RefundsData {
                integrity_object,
                ..router_data.request
            },
            ..router_data
        })
    }
}

fn transaction_response(merchant_trade_no: &str, http_code: u16) -> PaymentsResponseData {
    PaymentsResponseData::TransactionResponse {
        resource_id: ResponseId::ConnectorTransactionId(merchant_trade_no.to_string()),
        redirection_data: None,
        connector_metadata: None,
        mandate_reference: None,
        network_txn_id: None,
        network_txn_link_id: None,
        connector_response_reference_id: None,
        incremental_authorization_allowed: None,
        splits: None,
        status_code: http_code,
        payment_account_reference: None,
    }
}
