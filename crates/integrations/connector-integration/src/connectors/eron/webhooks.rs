use std::fmt::Debug;

use domain_types::{
    connector_types::{
        ConnectorWebhookSecrets, EventType, PayoutWebhookDetailsResponse, RequestDetails,
        WebhookResourceReference,
    },
    errors::WebhookError,
    payment_method_data::PaymentMethodDataTypes,
    router_data::ConnectorSpecificConfig,
};
use error_stack::Report;
use interfaces::webhooks::IncomingWebhook;
use serde::Serialize;

use super::Eron;
use crate::payout_connectors::EronPayouts;

// EventService resolves the shared Eron connector through the payment registry.
// Every delegated operation first validates the cashout notification shape:
// form data containing cashout_id and no deposit_id. JSON deposits and ambiguous
// external_id/control-only payloads are rejected before classifying a payout.
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> IncomingWebhook
    for Eron<T>
{
    fn verify_webhook_source(
        &self,
        request: RequestDetails,
        webhook_secret: Option<ConnectorWebhookSecrets>,
        config: Option<ConnectorSpecificConfig>,
    ) -> Result<bool, Report<WebhookError>> {
        EronPayouts::<T>::new().verify_webhook_source(request, webhook_secret, config)
    }

    fn get_event_type(&self, request: RequestDetails) -> Result<EventType, Report<WebhookError>> {
        EronPayouts::<T>::new().get_event_type(request)
    }

    fn get_webhook_event_reference(
        &self,
        request: RequestDetails,
    ) -> Result<Option<WebhookResourceReference>, Report<WebhookError>> {
        EronPayouts::<T>::new().get_webhook_event_reference(request)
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
