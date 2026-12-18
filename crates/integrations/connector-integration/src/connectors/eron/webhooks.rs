use std::fmt::Debug;

use common_enums::AttemptStatus;
use domain_types::{
    connector_types::{
        ConnectorWebhookSecrets, EventContext, EventType, PaymentWebhookReference,
        PayoutWebhookDetailsResponse, RequestDetails, ResponseId, WebhookDetailsResponse,
        WebhookResourceReference,
    },
    errors::WebhookError,
    payment_method_data::PaymentMethodDataTypes,
    router_data::ConnectorSpecificConfig,
};
use error_stack::Report;
use interfaces::webhooks::IncomingWebhook;
use serde::{Deserialize, Serialize};

use super::Eron;
use crate::payout_connectors::EronPayouts;

/// Deposit notification: Eron sends JSON carrying only the deposit ID, while
/// cashout notifications are form-encoded, so a body that parses as this is a
/// deposit and anything else goes to the payout parser.
#[derive(Debug, Deserialize)]
struct EronDepositNotification {
    deposit_id: u64,
}

impl EronDepositNotification {
    fn parse(request: &RequestDetails) -> Option<Self> {
        serde_json::from_slice(&request.body).ok()
    }
}

// EventService resolves the shared Eron connector through the payment registry,
// so this impl serves both notification kinds: JSON deposit notifications are
// handled here, and everything else goes to the payouts parser, which accepts
// only form-encoded cashout notifications (cashout_id, no deposit_id).
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> IncomingWebhook
    for Eron<T>
{
    fn verify_webhook_source(
        &self,
        request: RequestDetails,
        webhook_secret: Option<ConnectorWebhookSecrets>,
        config: Option<ConnectorSpecificConfig>,
    ) -> Result<bool, Report<WebhookError>> {
        // Deposit notifications carry no status and Eron does not document how
        // their `Authorization` value is computed, so they stay unverified. That
        // makes the caller PSync the deposit with a request we sign, which is
        // where the status comes from; a forged notification can only trigger a
        // re-check of a real deposit.
        if EronDepositNotification::parse(&request).is_some() {
            return Ok(false);
        }
        EronPayouts::<T>::new().verify_webhook_source(request, webhook_secret, config)
    }

    fn get_event_type(&self, request: RequestDetails) -> Result<EventType, Report<WebhookError>> {
        if EronDepositNotification::parse(&request).is_some() {
            return Ok(EventType::PaymentIntentProcessing);
        }
        EronPayouts::<T>::new().get_event_type(request)
    }

    fn get_webhook_event_reference(
        &self,
        request: RequestDetails,
    ) -> Result<Option<WebhookResourceReference>, Report<WebhookError>> {
        if let Some(notification) = EronDepositNotification::parse(&request) {
            return Ok(Some(WebhookResourceReference::Payment(
                PaymentWebhookReference {
                    connector_transaction_id: Some(notification.deposit_id.to_string()),
                    merchant_transaction_id: None,
                    connector_preprocessing_id: None,
                },
            )));
        }
        EronPayouts::<T>::new().get_webhook_event_reference(request)
    }

    fn process_payment_webhook(
        &self,
        request: RequestDetails,
        _webhook_secret: Option<ConnectorWebhookSecrets>,
        _config: Option<ConnectorSpecificConfig>,
        _event_context: Option<EventContext>,
    ) -> Result<WebhookDetailsResponse, Report<WebhookError>> {
        let notification = EronDepositNotification::parse(&request)
            .ok_or(WebhookError::WebhookBodyDecodingFailed)?;
        let deposit_id = notification.deposit_id.to_string();
        Ok(WebhookDetailsResponse {
            raw_connector_status: None,
            amount: None,
            resource_id: Some(ResponseId::ConnectorTransactionId(deposit_id.clone())),
            // The notification only says the deposit changed, so it carries no
            // status: `Unspecified` leaves the stored status untouched, and the
            // PSync triggered by the unverified source gets the real one.
            status: AttemptStatus::Unspecified,
            connector_response_reference_id: Some(deposit_id),
            connector_request_reference_id: None,
            mandate_reference: None,
            error_code: None,
            error_message: None,
            error_reason: None,
            raw_connector_response: Some(String::from_utf8_lossy(&request.body).into_owned()),
            status_code: 200,
            response_headers: None,
            captured_money: None,
            network_txn_id: None,
            payment_method_update: None,
            sender_payment_instrument_id: None,
            connector_returned_payment_method_details: None,
        })
    }

    fn process_payout_webhook(
        &self,
        request: RequestDetails,
        webhook_secret: Option<ConnectorWebhookSecrets>,
        config: Option<ConnectorSpecificConfig>,
    ) -> Result<PayoutWebhookDetailsResponse, Report<WebhookError>> {
        EronPayouts::<T>::new().process_payout_webhook(request, webhook_secret, config)
    }
}
