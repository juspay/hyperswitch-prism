//! Cybersource request/response transformers, split by flow.
//!
//! `common` holds the request/response types that more than one flow uses and
//! `utils` the helper functions they share; every other module holds one flow
//! (`webhooks` holds the incoming-webhook types and helpers). `authorize` is
//! split further by payment method under `authorize/`.

mod authenticate;
mod authorize;
mod capture;
mod client_authentication_token;
mod common;
mod incremental_authorization;
mod post_authenticate;
mod pre_authenticate;
mod psync;
mod refund;
mod repeat_payment;
mod rsync;
mod setup_mandate;
mod utils;
mod void;
mod void_pc;
mod webhooks;

pub use self::{
    authenticate::*, authorize::*, capture::*, client_authentication_token::*, common::*,
    incremental_authorization::*, post_authenticate::*, pre_authenticate::*, psync::*, refund::*,
    repeat_payment::*, rsync::*, setup_mandate::*, utils::*, void::*, void_pc::*, webhooks::*,
};

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::{
        get_commerce_indicator_for_external_authentication, CybersourceWebhookBody,
        CybersourceWebhookEventType,
    };

    /// Callers pass the Cybersource numeric card type on the Authorize and
    /// RepeatPayment paths, and the card-network name on SetupMandate. Both must
    /// resolve, otherwise an authenticated payment is sent as "internet" and the
    /// issuer declines it with responseCode 82.
    #[test]
    fn resolves_numeric_card_types() {
        assert_eq!(
            get_commerce_indicator_for_external_authentication(
                Some("001".to_string()),
                "05".to_string()
            ),
            "vbv"
        );
        assert_eq!(
            get_commerce_indicator_for_external_authentication(
                Some("002".to_string()),
                "02".to_string()
            ),
            "spa"
        );
    }

    #[test]
    fn resolves_card_network_names() {
        assert_eq!(
            get_commerce_indicator_for_external_authentication(
                Some("Visa".to_string()),
                "05".to_string()
            ),
            "vbv"
        );
        assert_eq!(
            get_commerce_indicator_for_external_authentication(
                Some("Mastercard".to_string()),
                "02".to_string()
            ),
            "spa"
        );
    }

    #[test]
    fn unknown_network_or_eci_falls_back_to_internet() {
        assert_eq!(
            get_commerce_indicator_for_external_authentication(None, "05".to_string()),
            "internet"
        );
        assert_eq!(
            get_commerce_indicator_for_external_authentication(
                Some("visa".to_string()),
                "99".to_string()
            ),
            "internet"
        );
    }

    #[test]
    fn webhook_merchant_reference_is_trimmed_when_present() {
        let body: CybersourceWebhookBody = serde_json::from_value(serde_json::json!({
            "eventType": "payments.capture.status.accepted",
            "payload": {
                "data": {
                    "id": "capture_123",
                    "clientReferenceInformation": { "code": " attempt_123 " }
                }
            }
        }))
        .expect("valid Cybersource webhook fixture");

        assert_eq!(body.merchant_reference_id().as_deref(), Some("attempt_123"));
        assert_eq!(
            body.object_reference_id()
                .expect("fixture carries a reference id"),
            "capture_123"
        );
    }

    #[test]
    fn sequential_automatic_authorization_is_not_a_sale() {
        let context = domain_types::connector_types::EventContext {
            capture_method: Some(common_enums::CaptureMethod::SequentialAutomatic),
        };

        assert_eq!(
            CybersourceWebhookEventType::AuthorizationAccepted
                .payment_status(Some(&context))
                .expect("capture method is supported"),
            Some(common_enums::AttemptStatus::Authorized)
        );
    }
}
