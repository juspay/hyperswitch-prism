use super::*;

// =============================================================================
// WEBHOOK — payment-result notification sent to ReturnURL
// (https://developers.ecpay.com.tw/?p=2878)
// =============================================================================

/// The only reply ECPay accepts as an acknowledgement: the plain string `1|OK`, no
/// parameter name. Anything else — `"1|OK"`, `1|ok`, an empty body — makes ECPay resend
/// the notification every 5–15 minutes, four times that day.
pub const NOTIFICATION_ACK_BODY: &[u8] = b"1|OK";

/// The notification fields the connector reads. Every field ECPay sends is covered by its
/// `CheckMacValue`, so all of them are inside the signed preimage.
#[derive(Debug, Clone, Deserialize)]
pub struct EcpayPaymentNotification {
    #[serde(rename = "MerchantTradeNo")]
    pub merchant_trade_no: String,
    #[serde(rename = "RtnCode")]
    pub rtn_code: String,
    /// Informational only: it is a Chinese success message on the first delivery and `paid`
    /// on a resend of the same result (seen on stage), so no state is derived from it.
    #[serde(rename = "RtnMsg", default)]
    pub rtn_msg: String,
    #[serde(rename = "TradeNo", default)]
    pub trade_no: String,
    #[serde(rename = "TradeAmt", default)]
    pub trade_amt: String,
    #[serde(rename = "SimulatePaid", default)]
    pub simulate_paid: String,
    /// The card authorization serial: only with `NeedExtraPaidInfo=Y`, once paid.
    #[serde(default)]
    pub gwsr: String,
}

/// `1`: the payment succeeded (https://developers.ecpay.com.tw/?p=2878).
const NOTIFICATION_RTN_CODE_PAID: &str = "1";
/// The result is still being confirmed — do not ship
/// (https://developers.ecpay.com.tw/?p=2878). ECPay support's reply that every code other
/// than 1 is a failure (2026-12-08) is read as not covering this documented pending state.
const NOTIFICATION_RTN_CODE_PENDING: &str = "10300066";
/// `SimulatePaid=1`: a payment simulated from ECPay's back office: no
/// money moved and the order is unchanged
/// (https://developers.ecpay.com.tw/?p=2856).
const SIMULATE_PAID_YES: &str = "1";

/// What a notification means for the payment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EcpayNotificationOutcome {
    Paid,
    Pending,
    Failed,
    /// A simulated payment: acknowledged and ignored.
    Simulated,
}

impl EcpayPaymentNotification {
    pub fn outcome(&self) -> EcpayNotificationOutcome {
        if self.simulate_paid == SIMULATE_PAID_YES {
            return EcpayNotificationOutcome::Simulated;
        }
        match self.rtn_code.as_str() {
            NOTIFICATION_RTN_CODE_PAID => EcpayNotificationOutcome::Paid,
            NOTIFICATION_RTN_CODE_PENDING => EcpayNotificationOutcome::Pending,
            // Every other code is a failed transaction
            // (https://developers.ecpay.com.tw/?p=2878; ECPay support, 2026-12-08).
            _ => EcpayNotificationOutcome::Failed,
        }
    }
}

impl EcpayNotificationOutcome {
    pub fn event_type(self) -> EventType {
        match self {
            Self::Paid => PAID_EVENT_TYPE,
            Self::Pending => EventType::PaymentIntentProcessing,
            Self::Failed => EventType::PaymentIntentFailure,
            Self::Simulated => EventType::IncomingWebhookEventUnspecified,
        }
    }

    /// The payment status the notification reports. A simulated payment reports nothing
    /// new: its event type routes it to an acknowledgement only.
    pub fn attempt_status(self) -> AttemptStatus {
        match self {
            Self::Paid => PAID_ATTEMPT_STATUS,
            Self::Pending | Self::Simulated => AttemptStatus::Pending,
            Self::Failed => AttemptStatus::Failure,
        }
    }
}

/// Parses a notification body into all of its fields (for the signature) and the typed
/// view (for everything else).
pub fn parse_notification(
    body: &[u8],
) -> Result<(EcpayFields, EcpayPaymentNotification), error_stack::Report<WebhookError>> {
    let fields = EcpayFields::from_form_body(body);
    let notification = fields
        .to_typed()
        .change_context(WebhookError::WebhookBodyDecodingFailed)?;
    Ok((fields, notification))
}

/// The keys that verify a notification.
///
/// ECPay signs notifications with the merchant's HashKey and HashIV, the same pair that
/// signs requests; it has no separate webhook secret. The connector config is therefore
/// the source, as `connectors/payhound` (#2173) and `connectors/nuvei` (#2662) do for the
/// same situation; webhook secrets configured with the same pair (`secret` = HashKey,
/// `additional_secret` = HashIV) are honoured when no config is given.
pub fn notification_signing_keys(
    connector_account_details: Option<&ConnectorSpecificConfig>,
    connector_webhook_secrets: Option<&domain_types::connector_types::ConnectorWebhookSecrets>,
) -> Result<EcpaySigningKeys, error_stack::Report<WebhookError>> {
    if let Some(config @ ConnectorSpecificConfig::Ecpay { .. }) = connector_account_details {
        return EcpayAuthType::try_from(config)
            .map(|auth| auth.signing_keys)
            .change_context(WebhookError::WebhookVerificationSecretInvalid);
    }
    let secrets = connector_webhook_secrets
        .ok_or_else(|| report!(WebhookError::WebhookVerificationSecretNotFound))?;
    let hash_key = String::from_utf8(secrets.secret.clone())
        .change_context(WebhookError::WebhookVerificationSecretInvalid)?;
    let hash_iv = secrets
        .additional_secret
        .as_ref()
        .map(|secret| secret.peek().clone())
        .ok_or_else(|| report!(WebhookError::WebhookVerificationSecretInvalid))?;
    if hash_key.is_empty() || hash_iv.is_empty() {
        return Err(report!(WebhookError::WebhookVerificationSecretInvalid));
    }
    Ok(EcpaySigningKeys {
        hash_key: Secret::new(hash_key),
        hash_iv: Secret::new(hash_iv),
    })
}

/// The metadata a paid notification carries for Capture, Void and Refund: the same
/// `{trade_no, gwsr, trade_amt}` PSync records. ECPay sends the notification and the
/// browser redirect in no fixed order
/// (https://developers.ecpay.com.tw/?p=2878). When the notification arrives first, the
/// caller applies it without syncing, so the notification is where it learns the TradeNo.
pub fn notification_metadata(
    notification: &EcpayPaymentNotification,
) -> Option<EcpayConnectorMetadata> {
    match notification.outcome() {
        EcpayNotificationOutcome::Paid => EcpayConnectorMetadata::for_paid_order(
            &notification.trade_no,
            &notification.gwsr,
            EcpayAmount::from_wire(&notification.trade_amt),
        ),
        EcpayNotificationOutcome::Pending
        | EcpayNotificationOutcome::Failed
        | EcpayNotificationOutcome::Simulated => None,
    }
}

/// The payment update a verified notification carries.
pub fn notification_details(
    notification: &EcpayPaymentNotification,
) -> domain_types::connector_types::WebhookDetailsResponse {
    let outcome = notification.outcome();
    let failed = outcome == EcpayNotificationOutcome::Failed;
    domain_types::connector_types::WebhookDetailsResponse {
        raw_connector_status: None,
        amount: EcpayAmount::from_wire(&notification.trade_amt).and_then(EcpayAmount::to_money),
        resource_id: Some(ResponseId::ConnectorTransactionId(
            notification.merchant_trade_no.clone(),
        )),
        status: outcome.attempt_status(),
        connector_response_reference_id: Some(notification.trade_no.clone())
            .filter(|trade_no| !trade_no.is_empty()),
        connector_request_reference_id: None,
        mandate_reference: None,
        error_code: failed.then(|| notification.rtn_code.clone()),
        error_message: failed.then(|| notification.rtn_msg.clone()),
        error_reason: None,
        raw_connector_response: None,
        status_code: 200,
        response_headers: None,
        captured_money: None,
        network_txn_id: None,
        payment_method_update: None,
        sender_payment_instrument_id: None,
        connector_returned_payment_method_details: None,
    }
}
