use common_utils::SecretSerdeValue;
use grpc_api_types::payments::WebhookSecrets;
use hyperswitch_masking::PeekInterface;

use crate::sanity::{ConnectorSanity, ConnectorSanityRequest};

/// Moves a webhook signing secret from the merchant's raw connector config
/// into the request's `webhook_secrets`, so callers can configure it once in
/// X-Connector-Config instead of sending it on every HandleEvent request.
///
/// Connector-agnostic: the secret is read from the `webhook_secret` key of
/// whichever connector's config entry the request is for. Connectors opt in
/// via `WEBHOOK_SECRET_FROM_RAW_CONFIG` in `crate::sanity`.
pub struct RawConfigWebhookSecret;

/// Key in the raw connector config that holds the webhook signing secret. It
/// is deliberately not a typed `*Config` proto field: this sanity step moves
/// it into `webhook_secrets`.
const WEBHOOK_SECRET_CONFIG_KEY: &str = "webhook_secret";

pub static RAW_CONFIG_WEBHOOK_SECRET: RawConfigWebhookSecret = RawConfigWebhookSecret;

impl ConnectorSanity for RawConfigWebhookSecret {
    fn populate_webhook_secrets(
        &self,
        raw_config: Option<&SecretSerdeValue>,
        req: &mut dyn ConnectorSanityRequest,
    ) {
        let Some(secret) = raw_config
            .and_then(|config| {
                config
                    .peek()
                    .get(WEBHOOK_SECRET_CONFIG_KEY)
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
            })
            .filter(|secret| !secret.is_empty())
        else {
            return;
        };

        tracing::debug!("populating webhook_secrets from raw connector config");

        req.populate_webhook_secrets(WebhookSecrets {
            secret,
            additional_secret: None,
        });
    }
}

#[cfg(test)]
mod tests {
    use grpc_api_types::payments::{EventServiceHandleRequest, WebhookSecrets};
    use serde_json::json;

    use super::*;

    fn apply(raw_config: Option<serde_json::Value>, req: &mut EventServiceHandleRequest) {
        RAW_CONFIG_WEBHOOK_SECRET.apply(raw_config.map(SecretSerdeValue::new), req);
    }

    #[test]
    fn webhook_secret_in_raw_config_fills_webhook_secrets() {
        let mut req = EventServiceHandleRequest::default();
        apply(Some(json!({ "webhook_secret": "whsec" })), &mut req);
        assert_eq!(
            req.webhook_secrets,
            Some(WebhookSecrets {
                secret: "whsec".to_string(),
                additional_secret: None,
            })
        );
    }

    #[test]
    fn missing_or_empty_webhook_secret_leaves_request_untouched() {
        let sent = Some(WebhookSecrets {
            secret: "from-request".to_string(),
            additional_secret: None,
        });
        for raw_config in [
            None,
            Some(json!({})),
            Some(json!({ "webhook_secret": "" })),
            Some(json!({ "webhook_secret": 42 })),
        ] {
            let mut req = EventServiceHandleRequest {
                webhook_secrets: sent.clone(),
                ..Default::default()
            };
            apply(raw_config, &mut req);
            assert_eq!(req.webhook_secrets, sent);
        }
    }
}
