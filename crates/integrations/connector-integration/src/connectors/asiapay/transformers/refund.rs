use super::*;

// ============================================================================
// REFUND (Merchant API, `orderApi.jsp`, `actionType=RequestRefund`,
// application/x-www-form-urlencoded request AND response)
// ============================================================================

/// Merchant API Refund request posted to `{base}/eng/merchant/api/orderApi.jsp`.
/// Refunds (fully or partially) a settled payment, keyed by AsiaPay's `payRef`.
/// serde renames match the wire parameter names exactly (the body is
/// URL-encoded from this struct).
#[derive(Debug, Serialize)]
pub struct AsiapayRefundRequest {
    #[serde(rename = "merchantId")]
    pub merchant_id: Secret<String>,
    #[serde(rename = "loginId")]
    pub login_id: Secret<String>,
    #[serde(rename = "password")]
    pub password: Secret<String>,
    #[serde(rename = "actionType")]
    pub action_type: AsiapayActionType,
    #[serde(rename = "payRef")]
    pub pay_ref: String,
    /// Major-unit string ("80.00"), ≤ the captured amount (partial refunds are
    /// a first-class AsiaPay feature).
    pub amount: StringMajorUnit,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        AsiapayRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for AsiapayRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: AsiapayRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = AsiapayAuthType::try_from(&router_data.connector_config)?;

        // payRef SOURCE RULE: the Refund is keyed ONLY by the payment-gateway
        // reference AsiaPay issued at authorize time, carried into Refund on
        // `RefundsData::connector_transaction_id`. Never re-derive or
        // synthesize a reference — an empty carrier is a hard
        // MissingRequiredField, not a silent `payRef=`.
        let pay_ref = router_data.request.connector_transaction_id.clone();
        if pay_ref.trim().is_empty() {
            return Err(error_stack::report!(
                IntegrationError::MissingRequiredField {
                    field_name: "connector_transaction_id",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "asiapay Refund (RequestRefund) requires the payRef returned by the \
                             original payment, carried on connector_transaction_id, which is \
                             empty for this refund request."
                                .to_string(),
                        ),
                        suggested_action: Some(
                            "Pass the original payment's connector_transaction_id (AsiaPay \
                             payRef) into the refund request."
                                .to_string(),
                        ),
                        doc_url: None,
                    },
                }
            ));
        }

        // The amount being refunded NOW (`refund_money`), which may be below
        // the captured amount — partial refunds are allowed by the gateway.
        let amount = AsiapayAmountConvertor::convert(&router_data.request.refund_money)?;

        Ok(Self {
            merchant_id: auth.merchant_id,
            login_id: auth.login_id,
            password: auth.password,
            action_type: AsiapayActionType::RequestRefund,
            pay_ref,
            amount,
        })
    }
}

/// Wire response of the Merchant API Refund (RequestRefund). The body is
/// URL-encoded (`resultCode=0&orderStatus=RequestRefund&ref=...&payRef=...&amt
/// =...&cur=...`), parseable by `serde_urlencoded`; it reaches this struct as
/// JSON via the connector's `preprocess_response_bytes`. Every field is
/// `Option` on purpose: a failure body (`resultCode=-1&errMsg=...`) omits the
/// success keys and must still deserialize.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AsiapayRefundResponse {
    /// `0` = refund accepted; any other value (e.g. `-1`) = failed.
    #[serde(rename = "resultCode")]
    pub result_code: Option<String>,
    #[serde(rename = "orderStatus")]
    pub order_status: Option<AsiapayOrderStatus>,
    /// Echo of the merchant order reference (`orderRef`).
    #[serde(rename = "ref")]
    pub order_ref: Option<String>,
    /// Echo of AsiaPay's payment-gateway reference (the refunded `payRef`).
    #[serde(rename = "payRef")]
    pub pay_ref: Option<String>,
    /// Major-unit amount string being refunded (e.g. "80.00"); on a partial
    /// refund it is below the captured amount.
    pub amt: Option<StringMajorUnit>,
    /// Numeric ISO-4217 currency code (e.g. "344").
    pub cur: Option<String>,
    #[serde(rename = "errMsg")]
    pub err_msg: Option<String>,
}

impl TryFrom<ResponseRouterData<AsiapayRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<AsiapayRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let router_data = item.router_data;
        let http_code = item.http_code;

        // A missing orderStatus or resultCode makes the outcome unknown, not
        // automatically Failed or Successful. Only explicit Rejected remains
        // Failure without resultCode; other missing-field outcomes stay Pending
        // so RSync can reconcile. A present nonzero resultCode remains the
        // primary failure signal and cannot be overridden by an orderStatus.
        let result_code_failed = response
            .result_code
            .as_deref()
            .is_some_and(|result_code| result_code != "0");
        let refund_status = response
            .order_status
            .map(|status| map_refund_status(status, response.result_code.as_deref() != Some("0")))
            .unwrap_or(RefundStatus::Pending);

        // Keep the raw connector outcome for observability.
        let raw_connector_status = RawConnectorStatus {
            code: response.result_code.clone(),
            message: response.err_msg.clone(),
            reason: None,
        };

        // The request transformer proved this carrier non-empty; bind it
        // before the struct literals move `router_data`.
        let payment_pay_ref = router_data.request.connector_transaction_id.clone();

        // IN-BAND FAILURE: the merchant API answers HTTP 200 for failures
        // too; a PRESENT, non-`0` `resultCode` is the authoritative failure
        // signal. A MISSING `resultCode` is NOT failure on its own (sandbox
        // quirks drop keys) — the refund then stays Pending and RSync
        // reconciles. A refund the connector itself reports Rejected maps to
        // RefundStatus::Failure above and is caught by is_refund_failure.
        let refund_failed = result_code_failed || crate::utils::is_refund_failure(refund_status);
        if refund_failed {
            return Ok(Self {
                resource_common_data: RefundFlowData {
                    status: refund_status,
                    raw_connector_status: Some(raw_connector_status),
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    // Never `.unwrap_or_default()`: the NO_ERROR_* sentinels
                    // keep a missing code/message distinguishable from "".
                    code: response
                        .result_code
                        .clone()
                        .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                    message: response
                        .err_msg
                        .clone()
                        .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                    reason: response.err_msg.clone(),
                    status_code: http_code,
                    // Flow-aware, non-terminal by default: a RequestRefund
                    // rejection does not prove the refund can never be
                    // submitted, so this carries the MAPPED status — Pending
                    // for a plain resultCode failure; only a
                    // connector-reported Rejected terminals the refund.
                    attempt_status: Some(FlowStatus::Refund(refund_status)),
                    connector_transaction_id: Some(payment_pay_ref),
                    ..Default::default()
                }),
                ..router_data
            });
        }

        // ---- success / pending ----
        // REFUND ID CHOICE: AsiaPay issues no distinct refund identifier —
        // the RequestRefund response echoes only the PAYMENT's `payRef`.
        // `connector_refund_id` therefore carries that echoed payRef (falling
        // back to the request's carrier); RSync keys the refund by the same
        // payRef, so the id chain does not break. The `ref` echo is the
        // merchant's own orderRef — already known to UCS as
        // `connector_request_reference_id` — and `RefundsResponseData` has no
        // connector_response_reference_id carrier, so it is not surfaced.
        let connector_refund_id = response.pay_ref.clone().unwrap_or(payment_pay_ref);

        // Integrity: prefer the connector-echoed amt/cur (major → minor via
        // the connector's converter). On a partial refund the echoed `amt` is
        // the amount ACTUALLY refunded, which is exactly what the integrity
        // object must record. Fallbacks mirror Authorize/PSync: unknown
        // cur-code → request currency; absent amt → the requested
        // refund amount.
        let currency = response
            .cur
            .as_deref()
            .and_then(crate::utils::currency_from_iso_4217_numeric)
            .unwrap_or(router_data.request.refund_money.currency());
        let refund_amount = match response.amt.as_ref() {
            Some(amt) => parse_echoed_amount(amt, currency, http_code)?,
            None => router_data.request.refund_money.amount(),
        };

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
            request: RefundsData {
                integrity_object: Some(RefundIntegrityObject {
                    refund_amount,
                    currency,
                }),
                ..router_data.request.clone()
            },
            ..router_data
        })
    }
}
