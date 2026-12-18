use super::*;

// ============================================================================
// RSYNC (Merchant API Query, `orderApi.jsp`, `actionType=Query` keyed by the
// original merchant `orderRef`; application/x-www-form-urlencoded request,
// XML response)
// ============================================================================

/// Merchant API Query request posted to `{base}/eng/merchant/api/orderApi.jsp`.
/// RSync queries the original merchant `orderRef` so AsiaPay returns every
/// payment/refund record under that order. The exact refund is selected from
/// the response by its lowercase `refundref`; `payRef` is deliberately absent
/// from this request because it would narrow the Query to one payment record.
#[derive(Debug, Serialize)]
pub struct AsiapayRSyncRequest {
    #[serde(rename = "merchantId")]
    pub merchant_id: Secret<String>,
    #[serde(rename = "loginId")]
    pub login_id: Secret<String>,
    #[serde(rename = "password")]
    pub password: Secret<String>,
    #[serde(rename = "actionType")]
    pub action_type: AsiapayActionType,
    #[serde(rename = "orderRef")]
    pub order_ref: String,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        AsiapayRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for AsiapayRSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: AsiapayRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = AsiapayAuthType::try_from(&router_data.connector_config)?;

        // Query by the original Authorize merchant_transaction_id/orderRef,
        // carried directly on RefundSyncData. No refund or gateway payment ID
        // is a valid substitute for this lookup key. Trim only for validation;
        // the opaque merchant reference sent on the wire is unchanged.
        let order_ref = router_data
            .request
            .connector_order_id
            .clone()
            .filter(|order_ref| !order_ref.trim().is_empty())
            .ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingRequiredField {
                    field_name: "connector_order_id",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "asiapay RSync (Query by orderRef) requires the original Authorize \
                             merchant_transaction_id/orderRef on connector_order_id. Neither \
                             merchant_refund_id nor connector_transaction_id (payment payRef) \
                             can replace it."
                                .to_string(),
                        ),
                        suggested_action: Some(
                            "Pass the original Authorize merchant_transaction_id/orderRef as \
                             connector_order_id on every asiapay RSync request."
                                .to_string(),
                        ),
                        doc_url: None,
                    },
                })
            })?;

        // merchant_refund_id arrives here on connector_request_reference_id,
        // not RefundFlowData.refund_id. It is the only authoritative correlation
        // key for <refundref>. request.connector_refund_id may instead contain a
        // resolved gateway refund payRef, so it is never the matching fallback.
        let target_refund_ref = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();
        if target_refund_ref.trim().is_empty() {
            return Err(error_stack::report!(
                IntegrationError::MissingRequiredField {
                    field_name: "connector_request_reference_id",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "asiapay RSync requires a nonblank original merchant_refund_id, \
                             carried on connector_request_reference_id, to select the exact \
                             <refundref> from all records returned for the order."
                                .to_string(),
                        ),
                        suggested_action: Some(
                            "Provide the original nonblank merchant_refund_id and reuse that same \
                             value on every RSync call, including after a resolved sync returns a \
                             refund-specific gateway payRef."
                                .to_string(),
                        ),
                        doc_url: None,
                    },
                }
            ));
        }

        // The original payment payRef is retained independently for response
        // errors and integrity identity. Never replace it with the merchant
        // orderRef, the target refundRef, or a refund record's own payRef.
        let payment_pay_ref = router_data.request.connector_transaction_id.clone();
        if payment_pay_ref.trim().is_empty() {
            return Err(error_stack::report!(
                IntegrationError::MissingRequiredField {
                    field_name: "connector_transaction_id",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "asiapay RSync requires the original payment gateway payRef on \
                             connector_transaction_id for payment identity in errors and the \
                             RefundSyncIntegrityObject; it is blank for this refund sync request."
                                .to_string(),
                        ),
                        suggested_action: Some(
                            "Preserve and pass the original payment's connector_transaction_id \
                             (AsiaPay payRef) on every RSync request."
                                .to_string(),
                        ),
                        doc_url: None,
                    },
                }
            ));
        }

        Ok(Self {
            merchant_id: auth.merchant_id,
            login_id: auth.login_id,
            password: auth.password,
            action_type: AsiapayActionType::Query,
            order_ref,
        })
    }
}

/// RSync-context mapping of AsiaPay's shared `orderStatus`, applied only to the
/// single record selected by exact `refundref` equality. Generic payment records
/// and positive PartialRefunded system records without that exact reference are
/// never candidates. An errored Query cannot establish refund Success from a
/// success-looking status; retain non-terminal behavior except when the matched
/// target itself is explicitly Rejected. Exhaustive on purpose — no `_` arm.
fn map_refund_sync_status(status: AsiapayOrderStatus, query_errored: bool) -> RefundStatus {
    if query_errored && !matches!(status, AsiapayOrderStatus::Rejected) {
        return RefundStatus::Pending;
    }

    match status {
        // Refund settled. On the matched target these states describe the
        // requested refund; unrelated order-level records never reach this map.
        AsiapayOrderStatus::Refunded
        | AsiapayOrderStatus::PartialRefunded
        | AsiapayOrderStatus::AcceptedAdj => RefundStatus::Success,
        // Preserve the existing connector-local reversal-refund assumption,
        // now scoped strictly to the exact matched target record.
        AsiapayOrderStatus::Voided | AsiapayOrderStatus::ReversalAuth => RefundStatus::Success,
        // Refund request accepted and settling asynchronously, an adjacent
        // capture/void in flight on the same order, or a plain payment pending
        // state on the matched target: settlement remains pending.
        AsiapayOrderStatus::RequestRefund
        | AsiapayOrderStatus::RequestPartialRefund
        | AsiapayOrderStatus::Capturing
        | AsiapayOrderStatus::Voiding
        | AsiapayOrderStatus::Pending
        | AsiapayOrderStatus::PendingFeedback
        | AsiapayOrderStatus::Pending3d => RefundStatus::Pending,
        // Only this matched target's explicit rejection is terminal failure.
        AsiapayOrderStatus::Rejected => RefundStatus::Failure,
        // All other states do not prove that the requested refund settled.
        AsiapayOrderStatus::Accepted
        | AsiapayOrderStatus::Captured
        | AsiapayOrderStatus::Authorized
        | AsiapayOrderStatus::AuthorizedAdj
        | AsiapayOrderStatus::ChargeBack
        | AsiapayOrderStatus::PartialChargeBack
        // Pending-safe: an unrecognised status is not proof of failure.
        | AsiapayOrderStatus::Unknown => RefundStatus::Pending,
    }
}

/// Wire response of the Merchant API Query when polled from RSync. AsiaPay may
/// repeat `<record>` for the original payment, each partial refund, and system
/// adjustment records under `<records>`. A Vec preserves all of them, while
/// `default` represents both `<records></records>` and an omitted `record` tag.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AsiapayRSyncResponse {
    #[serde(default)]
    pub record: Vec<AsiapayRSyncRecord>,
}

/// The result tags carried inside `<record>`; unrelated card-info / MPS / VAS
/// blocks are ignored. Legacy records may omit `refundref`; that omission never
/// makes such a record the requested refund.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AsiapayRSyncRecord {
    #[serde(rename = "merchantId")]
    pub merchant_id: Option<String>,
    #[serde(rename = "errMsg")]
    pub err_msg: Option<String>,
    #[serde(rename = "orderStatus")]
    pub order_status: Option<AsiapayOrderStatus>,
    /// Echo of the merchant order reference (`orderRef`).
    #[serde(rename = "ref")]
    pub order_ref: Option<String>,
    /// This record's own gateway payRef. For a matched refund record it is the
    /// refund-specific identity, never a substitute for the original payment ID.
    #[serde(rename = "payRef")]
    pub pay_ref: Option<String>,
    /// Exact merchant refundRef sent by Refund. The wire name is lowercase.
    #[serde(rename = "refundref")]
    pub refund_ref: Option<String>,
    #[serde(rename = "mpsMode")]
    pub mps_mode: Option<String>,
    /// Major-unit amount string (e.g. "80.00").
    pub amt: Option<StringMajorUnit>,
    /// Numeric ISO-4217 currency code (e.g. "344").
    pub cur: Option<String>,
    pub prc: Option<String>,
    pub src: Option<String>,
    pub ord: Option<String>,
    pub holder: Option<String>,
    #[serde(rename = "authId")]
    pub auth_id: Option<String>,
    #[serde(rename = "txTime")]
    pub tx_time: Option<String>,
    pub eci: Option<String>,
    #[serde(rename = "channelType")]
    pub channel_type: Option<String>,
    #[serde(rename = "alertCode")]
    pub alert_code: Option<String>,
}

/// Verify a matched refund's money only when the caller supplies refund_money
/// on RSync. The generic RefundSyncIntegrityObject contains identities, not
/// money, so this comparison belongs here before a successful refund is emitted.
/// Never use a payment/system/other-refund record for this check.
///
/// Query results report a successful partial refund with a negative amount;
/// compare its positive magnitude using checked arithmetic. Missing or unusable
/// money on a matched target cannot be silently treated as verified money.
fn validate_matched_refund_money(
    record: &AsiapayRSyncRecord,
    request_money: Option<&Money>,
    http_code: u16,
) -> Option<(&'static str, String)> {
    let Some(expected_money) = request_money else {
        return None;
    };

    let unverified = || {
        (
            "ASIAPAY_REFUND_MONEY_UNVERIFIED",
            "AsiaPay matched the expected refundRef, but refund_amount was supplied and the \
             target record's amount/currency is missing, empty, or unsupported. Exact-refund \
             money verification could not be completed; manual review is required."
                .to_string(),
        )
    };

    let Some(amount) = record.amt.as_ref() else {
        return Some(unverified());
    };
    let Some(response_currency) = record.cur.as_deref() else {
        return Some(unverified());
    };
    let Some(currency) = crate::utils::currency_from_iso_4217_numeric(response_currency.trim())
    else {
        return Some(unverified());
    };

    let amount = match parse_echoed_amount(amount, currency, http_code) {
        Ok(amount) => amount,
        Err(_) => return Some(unverified()),
    };
    let Some(magnitude) = amount.get_amount_as_i64().checked_abs() else {
        return Some(unverified());
    };

    if MinorUnit::new(magnitude) != expected_money.amount() || currency != expected_money.currency()
    {
        return Some((
            "ASIAPAY_REFUND_MONEY_MISMATCH",
            "AsiaPay matched the expected refundRef, but the target record's amount or currency \
             differs from the supplied refund_amount. Manual review is required."
                .to_string(),
        ));
    }

    None
}

impl TryFrom<ResponseRouterData<AsiapayRSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<AsiapayRSyncResponse, Self>) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;
        let records = response.record;

        let target_refund_ref = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();
        let request_refund_id = router_data.request.connector_refund_id.clone();
        let payment_pay_ref = router_data.request.connector_transaction_id.clone();

        // The request transformer validates both identities. Keep response
        // conversion fail-closed too, so direct invocation cannot correlate a
        // blank target or emit an invented/empty original payment identity.
        if target_refund_ref.trim().is_empty() {
            return Err(error_stack::report!(
                ConnectorError::response_handling_failed_with_context(
                    http_code,
                    Some(
                        "asiapay RSync cannot select a refund because the original \
                         merchant_refund_id carrier (connector_request_reference_id) is blank"
                            .to_string(),
                    ),
                )
            ));
        }
        if payment_pay_ref.trim().is_empty() {
            return Err(error_stack::report!(
                ConnectorError::response_handling_failed_with_context(
                    http_code,
                    Some(
                        "asiapay RSync cannot preserve payment identity because the original \
                         connector_transaction_id (payment payRef) is blank"
                            .to_string(),
                    ),
                )
            ));
        }

        // Exact, case-sensitive opaque equality is the ONLY refund selector.
        // Do not trim either side for comparison, and never use amount, time,
        // orderStatus, payment payRef, generic PartialRefunded, first, or last.
        let mut matching_records = records
            .iter()
            .filter(|record| record.refund_ref.as_deref() == Some(target_refund_ref.as_str()));
        let matched_record = matching_records.next();
        let multiple_matches = matching_records.next().is_some();

        let (response, target_matched) = match (matched_record, multiple_matches) {
            (Some(_), true) => {
                return Ok(Self {
                    resource_common_data: RefundFlowData {
                        status: RefundStatus::Pending,
                        raw_connector_status: None,
                        ..router_data.resource_common_data.clone()
                    },
                    response: Err(ErrorResponse {
                        code: "ASIAPAY_AMBIGUOUS_REFUND_REF".to_string(),
                        message: format!(
                            "AsiaPay Query returned multiple records with refundref exactly \
                             matching `{target_refund_ref}`; no record was selected and the \
                             refund remains Pending."
                        ),
                        reason: Some(
                            "Duplicate refundref records are ambiguous. Investigate the duplicate \
                             merchant_refund_id at AsiaPay, then retry RSync with the same \
                             original merchant_refund_id after the provider data is unambiguous."
                                .to_string(),
                        ),
                        status_code: http_code,
                        attempt_status: Some(FlowStatus::Refund(RefundStatus::Pending)),
                        connector_transaction_id: Some(payment_pay_ref.clone()),
                        ..Default::default()
                    }),
                    ..router_data
                });
            }
            (Some(record), false) => (record, true),
            (None, _) => match records.as_slice() {
                // Preserve a genuine single-record Query error even though it
                // has no refundref. Its raw errMsg (including "Last refund ref
                // in process") and codes stay attached; it is not refund truth.
                [record] if is_query_err_msg(record.err_msg.as_deref()) => (record, false),
                _ => {
                    return Ok(Self {
                        resource_common_data: RefundFlowData {
                            status: RefundStatus::Pending,
                            raw_connector_status: None,
                            ..router_data.resource_common_data.clone()
                        },
                        response: Err(ErrorResponse {
                            code: "ASIAPAY_REFUND_RECORD_NOT_FOUND".to_string(),
                            message: format!(
                                "AsiaPay Query returned no record with refundref exactly matching \
                                 `{target_refund_ref}`."
                            ),
                            reason: Some(
                                "Retry RSync later with the same original merchant_refund_id and \
                                 original payment orderRef. Do not substitute an accepted payment, \
                                 PartialRefunded system record, or another refund's record."
                                    .to_string(),
                            ),
                            status_code: http_code,
                            attempt_status: Some(FlowStatus::Refund(RefundStatus::Pending)),
                            connector_transaction_id: Some(payment_pay_ref.clone()),
                            ..Default::default()
                        }),
                        ..router_data
                    });
                }
            },
        };

        // A Query-level error record with no exact target match says nothing
        // about this refund's orderStatus. Keep it Pending while preserving its
        // genuine Query error. Only an exact target's Rejected can be terminal.
        let query_errored = is_query_err_msg(response.err_msg.as_deref());
        let refund_status = if target_matched {
            response
                .order_status
                .map(|status| map_refund_sync_status(status, query_errored))
                .unwrap_or(RefundStatus::Pending)
        } else {
            RefundStatus::Pending
        };

        // Only the selected record contributes raw outcome fields. For a lone
        // genuine Query error this preserves prc/src/errMsg without borrowing
        // success/failure evidence from any unrelated successful record.
        let raw_connector_status = RawConnectorStatus {
            code: response.prc.clone(),
            message: response.src.clone().or_else(|| response.prc.clone()),
            reason: response.err_msg.clone(),
        };

        // Validate actual refund money only for a genuine matched, non-errored,
        // nonterminal-failure target. Rejected/query-error paths keep their
        // original diagnostic priority. Missing request refund_money means no
        // comparison is claimed; selection still depends solely on refundRef.
        let money_validation_error = if target_matched
            && !query_errored
            && !crate::utils::is_refund_failure(refund_status)
        {
            validate_matched_refund_money(
                response,
                router_data.request.refund_money.as_ref(),
                http_code,
            )
        } else {
            None
        };

        if let Some((code, message)) = money_validation_error {
            return Ok(Self {
                resource_common_data: RefundFlowData {
                    status: RefundStatus::ManualReview,
                    raw_connector_status: Some(raw_connector_status),
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    code: code.to_string(),
                    message,
                    reason: Some(
                        "Verify the exact refundRef record and its amount/currency with AsiaPay \
                         before retrying Refund. Do not substitute another refund's record."
                            .to_string(),
                    ),
                    status_code: http_code,
                    attempt_status: Some(FlowStatus::Refund(RefundStatus::ManualReview)),
                    connector_transaction_id: Some(payment_pay_ref.clone()),
                    ..Default::default()
                }),
                ..router_data
            });
        }

        // IN-BAND FAILURE: Query answers HTTP 200 for Query errors and rejected
        // refunds. Preserve existing error handling, scoped to this selection.
        if query_errored || crate::utils::is_refund_failure(refund_status) {
            // An errored Query keeps its genuine errMsg. A Rejected target from
            // a successful Query reports its raw prc/src pair instead of the
            // Query success sentinel. No retry of Refund is initiated here.
            let message = if query_errored {
                response
                    .err_msg
                    .clone()
                    .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string())
            } else {
                failed_with_codes_message(response.prc.as_deref(), response.src.as_deref())
            };
            return Ok(Self {
                resource_common_data: RefundFlowData {
                    status: refund_status,
                    raw_connector_status: Some(raw_connector_status),
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    code: response
                        .prc
                        .clone()
                        .or_else(|| response.src.clone())
                        .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                    message,
                    reason: response.err_msg.clone(),
                    status_code: http_code,
                    // Query errors stay Pending; only the exact target's
                    // Rejected mapping reaches terminal Failure.
                    attempt_status: Some(FlowStatus::Refund(refund_status)),
                    // Always the ORIGINAL payment payRef, never the selected
                    // refund record's own payRef or the merchant orderRef.
                    connector_transaction_id: Some(payment_pay_ref.clone()),
                    ..Default::default()
                }),
                ..router_data
            });
        }

        // ---- success / pending ----
        // A resolved matched refund publishes its own nonblank payRef. Until it
        // exists, preserve the request-side refund carrier when usable, or the
        // validated original merchant refund reference. Never use payment payRef.
        let connector_refund_id = response
            .pay_ref
            .clone()
            .filter(|pay_ref| !pay_ref.trim().is_empty())
            .or_else(|| (!request_refund_id.trim().is_empty()).then(|| request_refund_id.clone()))
            .unwrap_or_else(|| target_refund_ref.clone());

        Ok(Self {
            resource_common_data: RefundFlowData {
                status: refund_status,
                raw_connector_status: Some(raw_connector_status),
                ..router_data.resource_common_data.clone()
            },
            // `RefundsResponseData` is a plain struct of four fields — every
            // one is listed (no functional-update syntax).
            response: Ok(RefundsResponseData {
                connector_refund_id,
                refund_status,
                status_code: http_code,
                // AsiaPay's merchant API echoes no acquirer reference number.
                acquirer_reference_number: None,
            }),
            request: RefundSyncData {
                // Integrity preserves REQUEST identities exactly: the original
                // payment payRef and the incoming request carrier. In particular,
                // do not replace either with response.pay_ref or orderRef.
                integrity_object: Some(RefundSyncIntegrityObject {
                    connector_transaction_id: payment_pay_ref,
                    connector_refund_id: request_refund_id,
                }),
                ..router_data.request.clone()
            },
            ..router_data
        })
    }
}
