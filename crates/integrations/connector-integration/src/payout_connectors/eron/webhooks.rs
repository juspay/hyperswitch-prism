use std::fmt::Debug;

use domain_types::{
    connector_types::{
        ConnectorWebhookSecrets, EventType, PayoutWebhookDetailsResponse, PayoutWebhookReference,
        RequestDetails, WebhookResourceReference,
    },
    errors::WebhookError,
    payment_method_data::PaymentMethodDataTypes,
    router_data::ConnectorSpecificConfig,
};
use error_stack::{Report, ResultExt};
use hyperswitch_masking::{PeekInterface, Secret};
use interfaces::webhooks::IncomingWebhook;
use serde::{Deserialize, Serialize};

use super::EronPayouts;

#[derive(Debug, Deserialize, Serialize)]
struct EronNotification {
    external_id: String,
    control: Secret<String>,
    // Cashouts use form data with cashout_id; deposits use deposit_id. These
    // unsigned fields identify the payload shape, never the lookup reference.
    cashout_id: Secret<String>,
    deposit_id: Option<Secret<String>>,
}

impl TryFrom<&RequestDetails> for EronNotification {
    type Error = Report<WebhookError>;

    fn try_from(request: &RequestDetails) -> Result<Self, Self::Error> {
        // Serde rejects duplicate known fields, including percent-encoded names.
        let notification: Self = serde_urlencoded::from_bytes(&request.body)
            .change_context(WebhookError::WebhookBodyDecodingFailed)?;
        if notification.deposit_id.is_some() || notification.cashout_id.peek().trim().is_empty() {
            return Err(WebhookError::WebhookEventTypeNotFound.into());
        }
        super::common::validate_external_id(&notification.external_id, "external_id")
            .change_context(WebhookError::WebhookReferenceIdNotFound)?;
        Ok(notification)
    }
}

impl<T: PaymentMethodDataTypes + Debug + Send + Sync + 'static + Serialize> IncomingWebhook
    for EronPayouts<T>
{
    fn verify_webhook_source(
        &self,
        request: RequestDetails,
        webhook_secret: Option<ConnectorWebhookSecrets>,
        config: Option<ConnectorSpecificConfig>,
    ) -> Result<bool, Report<WebhookError>> {
        let notification = EronNotification::try_from(&request)?;
        let secret = match config {
            Some(ConnectorSpecificConfig::Eron { api_secret, .. }) => {
                api_secret.peek().as_bytes().to_vec()
            }
            _ => {
                webhook_secret
                    .ok_or(WebhookError::WebhookVerificationSecretNotFound)?
                    .secret
            }
        };
        if secret.is_empty() {
            return Err(WebhookError::WebhookVerificationSecretInvalid.into());
        }
        let control = notification.control.peek();
        if control.len() != 64 || !control.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(false);
        }
        let Ok(signature) = hex::decode(control) else {
            return Ok(false);
        };
        let message = format!("Be4{}Bo7", notification.external_id);
        let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, &secret);
        // The signature authenticates external_id; it does not sign payout status.
        Ok(ring::hmac::verify(&key, message.as_bytes(), &signature).is_ok())
    }

    fn get_event_type(&self, request: RequestDetails) -> Result<EventType, Report<WebhookError>> {
        EronNotification::try_from(&request)?;
        Ok(EventType::PayoutProcessing)
    }

    fn get_webhook_event_reference(
        &self,
        request: RequestDetails,
    ) -> Result<Option<WebhookResourceReference>, Report<WebhookError>> {
        let notification = EronNotification::try_from(&request)?;
        Ok(Some(WebhookResourceReference::Payout(
            PayoutWebhookReference {
                connector_payout_id: None,
                // Echo the attempt reference supplied through merchant_request_id;
                // Hyperswitch resolves this event reference as PayoutAttemptId.
                merchant_payout_id: Some(notification.external_id),
            },
        )))
    }

    fn process_payout_webhook(
        &self,
        request: RequestDetails,
        _webhook_secret: Option<ConnectorWebhookSecrets>,
        _config: Option<ConnectorSpecificConfig>,
    ) -> Result<PayoutWebhookDetailsResponse, Report<WebhookError>> {
        let notification = EronNotification::try_from(&request)?;
        Ok(PayoutWebhookDetailsResponse {
            connector_payout_id: None,
            merchant_payout_id: Some(notification.external_id),
            // Notifications do not establish the payout outcome. Get is required
            // to obtain the authoritative status, even when the source is verified.
            status: common_enums::PayoutStatus::Pending,
            error_code: None,
            error_message: None,
            status_code: 200,
        })
    }
}
