use super::*;

// ============================================================================
// REFUND (Merchant API, `onlineApi.jsp`, `actionType=OnlineReversal`,
// application/x-www-form-urlencoded request AND response)
// ============================================================================

/// Merchant API Refund request posted to `{base}/eng/merchant/api/onlineApi.jsp`.
/// Refunds (fully or partially) a payment, keyed by the original AsiaPay `payRef`
/// and a merchant-supplied unique `refundRef`. serde renames match the wire
/// parameter names exactly (the body is URL-encoded from this struct).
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
    /// Merchant-unique refund reference, required even though the provider field
    /// is optional, so UCS can identify this refund independently of the payment.
    #[serde(rename = "refundRef")]
    pub refund_ref: String,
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
                            "asiapay Refund (OnlineReversal) requires the payRef returned by the \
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

        // `refundRef` is the exact incoming merchant_refund_id. Trimming is used
        // only to reject blank input; the original value is neither normalized
        // nor replaced by payRef, transport request_id, or a generated fallback.
        let refund_ref = router_data.request.refund_id.clone();
        if refund_ref.trim().is_empty() {
            return Err(error_stack::report!(
                IntegrationError::MissingRequiredField {
                    field_name: "merchant_refund_id",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "asiapay Refund (OnlineReversal) requires a nonblank merchant_refund_id \
                             for its merchant-unique refundRef; the response payRef belongs to the \
                             original payment and cannot substitute for refund identity."
                                .to_string(),
                        ),
                        suggested_action: Some(
                            "Provide a unique, nonblank merchant_refund_id on the refund request \
                             and reuse the same value for this refund's identifier."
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
            action_type: AsiapayActionType::OnlineReversal,
            pay_ref,
            refund_ref,
            amount,
        })
    }
}

/// Wire response of the Merchant API OnlineReversal Refund. It reaches this
/// struct as JSON via the connector's `preprocess_response_bytes` after
/// URL-encoded parsing. Every field is `Option` on purpose: a failure body
/// (`resultCode=-1&errMsg=...`) can omit the success keys and must still
/// deserialize. Missing, malformed, and unrecognized fields never imply success.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AsiapayRefundResponse {
    /// `0` = synchronously succeeded; `-1` = failed; any other value is not success.
    #[serde(rename = "resultCode")]
    pub result_code: Option<String>,
    #[serde(rename = "orderStatus")]
    pub order_status: Option<AsiapayOrderStatus>,
    /// Echo of the merchant order reference (`orderRef`).
    #[serde(rename = "ref")]
    pub order_ref: Option<String>,
    /// Echo of the ORIGINAL payment gateway reference. This is never exposed as
    /// a refund-specific identifier; `connector_refund_id` uses request refundRef.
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

        // OnlineReversal is synchronous: resultCode=0 is Success regardless of
        // any unrelated order-level status, and -1 is terminal refund Failure.
        // Missing and other result codes retain the previous nonterminal
        // orderStatus behavior, including explicit Rejected -> Failure.
        let result_code = response.result_code.as_deref();
        let result_code_failed = result_code.is_some_and(|result_code| result_code != "0");
        let refund_status = match result_code {
            Some("0") => RefundStatus::Success,
            Some("-1") => RefundStatus::Failure,
            _ => response
                .order_status
                .map(|status| map_refund_status(status, true))
                .unwrap_or(RefundStatus::Pending),
        };

        // Keep the raw connector outcome for observability.
        let raw_connector_status = RawConnectorStatus {
            code: response.result_code.clone(),
            message: response.err_msg.clone(),
            reason: None,
        };

        // The request transformer proved this carrier non-empty; bind it
        // before the struct literals move `router_data`.
        let payment_pay_ref = router_data.request.connector_transaction_id.clone();

        // IN-BAND FAILURE: the merchant API answers HTTP 200 for failures too.
        // A present nonzero resultCode remains an error; -1 is terminal Failure
        // while other codes retain their mapped nonterminal status. A missing
        // resultCode alone is not failure, but explicit Rejected still is.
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
                    // OnlineReversal -1 is terminal Failure. Other nonzero codes
                    // remain nonterminal except for connector-reported Rejected,
                    // preserving the existing reconciliation behavior.
                    attempt_status: Some(FlowStatus::Refund(refund_status)),
                    connector_transaction_id: Some(payment_pay_ref),
                    ..Default::default()
                }),
                ..router_data
            });
        }

        // ---- success / pending ----
        // OnlineReversal's response payRef is the original payment reference, not
        // refund identity. The request transformer proved merchant_refund_id was
        // nonblank, so publish that exact request refundRef without modification
        // or dependence on an echoed refundRef (which may be absent).
        let connector_refund_id = router_data.request.refund_id.clone();

        // OnlineReversal's response `amt` can be the remaining/adjusted payment
        // amount, not the amount of this individual refund. It must not become
        // a RefundIntegrityObject: the generic integrity checker would compare
        // that payment-level amount with this refund's requested amount and turn
        // a genuine resultCode=0 success into a false ManualReview.
        //
        // Per-refund money, when supplied on RSync, is instead checked against
        // the exact matching refund record's signed amount and currency. Leaving
        // this optional response-integrity object absent skips only the
        // unsupported Refund comparison; it does not bypass status handling or
        // payment/PSync integrity. Retain the original request object unchanged
        // rather than mirroring the request amount to fake a passing check.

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
            request: router_data.request.clone(),
            ..router_data
        })
    }
}
