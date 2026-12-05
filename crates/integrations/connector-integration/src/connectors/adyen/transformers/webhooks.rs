use common_enums::{self, AttemptStatus, RefundStatus};
use common_utils::{ext_traits::ByteSliceExt, types::MinorUnit};
use domain_types::connector_types::{
    CardDetailUpdate, EventType, MandateReference, PaymentMethodUpdate,
};
use error_stack::ResultExt;
use hyperswitch_masking::{PeekInterface, Secret};
use serde::Deserialize;

use domain_types::errors::{IntegrationError, WebhookError};

use super::*;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenAdditionalDataWH {
    #[serde(rename = "hmacSignature")]
    pub hmac_signature: Option<String>,
    pub dispute_status: Option<DisputeStatus>,
    pub chargeback_reason_code: Option<String>,
    /// Enable recurring details in Adyen dashboard to receive this ID.
    #[serde(rename = "recurring.recurringDetailReference")]
    pub recurring_detail_reference: Option<Secret<String>>,
    #[serde(rename = "recurring.shopperReference")]
    pub recurring_shopper_reference: Option<String>,
    pub network_tx_reference: Option<Secret<String>>,
    pub refusal_reason_raw: Option<String>,
    pub refusal_code_raw: Option<String>,
    pub shopper_email: Option<Secret<String>>,
    pub shopper_reference: Option<String>,
    pub expiry_date: Option<Secret<String>>,
    pub card_summary: Option<Secret<String>>,
    pub card_issuing_country: Option<String>,
    pub card_issuing_bank: Option<String>,
    pub payment_method_variant: Option<Secret<String>>,
    pub card_holder_name: Option<Secret<String>>,
    pub defense_period_ends_at: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenNotificationRequestItemWH {
    pub original_reference: Option<String>,
    pub psp_reference: String,
    pub amount: AdyenAmountWH,
    pub event_code: WebhookEventCode,
    pub merchant_account_code: String,
    pub merchant_reference: String,
    pub success: String,
    pub reason: Option<String>,
    // Adyen omits `additionalData` on some notifications (e.g. CANCEL_OR_REFUND,
    // REFUND_FAILED, OFFER_CLOSED, or when no HMAC / extra data is configured).
    #[serde(default)]
    pub additional_data: AdyenAdditionalDataWH,
}

#[derive(Debug, Deserialize)]
pub struct AdyenAmountWH {
    pub value: MinorUnit,
    pub currency: common_enums::Currency,
}

pub(crate) fn get_adyen_mandate_reference_from_webhook(
    notif: &AdyenNotificationRequestItemWH,
) -> Option<Box<MandateReference>> {
    notif
        .additional_data
        .recurring_detail_reference
        .as_ref()
        .map(|mandate_id| {
            Box::new(MandateReference {
                connector_mandate_id: Some(mandate_id.peek().to_string()),
                payment_method_id: None,
                connector_mandate_request_reference_id: None,
                mandate_metadata: None,
            })
        })
}

pub(crate) fn get_adyen_network_txn_id_from_webhook(
    notif: &AdyenNotificationRequestItemWH,
) -> Option<String> {
    notif
        .additional_data
        .network_tx_reference
        .as_ref()
        .map(|network_tx_id| network_tx_id.peek().to_string())
}

pub(crate) fn get_adyen_payment_method_update_from_webhook(
    notif: &AdyenNotificationRequestItemWH,
) -> Option<PaymentMethodUpdate> {
    // Align with HS semantics: if Adyen provides an expiry date, it's a strong signal this
    // notification is meant to update stored card details (e.g., account updater).
    notif
        .additional_data
        .expiry_date
        .as_ref()
        .and_then(|expiry_date| {
            let expiry_date = expiry_date.peek().to_string();
            let (month, year) = expiry_date.split_once('/')?;
            Some((month.trim().to_string(), year.trim().to_string()))
        })
        .map(|(month, year)| {
            PaymentMethodUpdate::Card(CardDetailUpdate {
                card_exp_month: Some(month),
                card_exp_year: Some(year),
                last4_digits: notif
                    .additional_data
                    .card_summary
                    .as_ref()
                    .map(|last4| last4.peek().to_string()),
                issuer_country: notif.additional_data.card_issuing_country.clone(),
                card_issuer: notif.additional_data.card_issuing_bank.clone(),
                card_network: notif
                    .additional_data
                    .payment_method_variant
                    .as_ref()
                    .map(|network| network.peek().to_string()),
                card_holder_name: notif
                    .additional_data
                    .card_holder_name
                    .as_ref()
                    .map(|name| name.peek().to_string()),
            })
        })
}

fn is_success_scenario(is_success: &str) -> bool {
    is_success == "true"
}

pub(crate) fn get_adyen_payment_webhook_event(
    code: WebhookEventCode,
    is_success: String,
) -> Result<AttemptStatus, WebhookError> {
    match code {
        WebhookEventCode::Authorisation | WebhookEventCode::RecurringContract => {
            if is_success_scenario(&is_success) {
                Ok(AttemptStatus::Authorized)
            } else {
                Ok(AttemptStatus::Failure)
            }
        }
        WebhookEventCode::AuthorisationAdjustment => {
            if is_success_scenario(&is_success) {
                Ok(AttemptStatus::Authorized)
            } else {
                // The adjustment failed, but the original authorization is still valid.
                Ok(AttemptStatus::Authorized)
            }
        }
        WebhookEventCode::Cancellation => {
            if is_success_scenario(&is_success) {
                Ok(AttemptStatus::Voided)
            } else {
                Ok(AttemptStatus::VoidFailed)
            }
        }
        WebhookEventCode::Capture => {
            if is_success_scenario(&is_success) {
                Ok(AttemptStatus::Charged)
            } else {
                Ok(AttemptStatus::CaptureFailed)
            }
        }
        WebhookEventCode::CaptureFailed => Ok(AttemptStatus::CaptureFailed),
        WebhookEventCode::OfferClosed => Ok(AttemptStatus::Expired),
        _ => Err(WebhookError::WebhookProcessingFailed),
    }
}

pub(crate) struct AdyenPaymentWebhookReferences {
    pub resource_id: String,
    pub connector_response_reference_id: String,
    pub connector_request_reference_id: String,
}

pub(crate) fn get_adyen_payment_webhook_references(
    notif: &AdyenNotificationRequestItemWH,
) -> AdyenPaymentWebhookReferences {
    let resource_id = match notif.event_code {
        WebhookEventCode::Capture
        | WebhookEventCode::CaptureFailed
        | WebhookEventCode::Cancellation
        | WebhookEventCode::AuthorisationAdjustment => notif
            .original_reference
            .clone()
            .unwrap_or_else(|| notif.psp_reference.clone()),
        _ => notif.psp_reference.clone(),
    };

    AdyenPaymentWebhookReferences {
        resource_id,
        connector_response_reference_id: notif.psp_reference.clone(),
        connector_request_reference_id: notif.merchant_reference.clone(),
    }
}

pub(crate) fn get_adyen_refund_webhook_event(
    code: WebhookEventCode,
    is_success: String,
) -> Result<RefundStatus, WebhookError> {
    match code {
        WebhookEventCode::Refund | WebhookEventCode::CancelOrRefund => {
            if is_success_scenario(&is_success) {
                Ok(RefundStatus::Success)
            } else {
                Ok(RefundStatus::Failure)
            }
        }
        WebhookEventCode::RefundFailed | WebhookEventCode::RefundReversed => {
            Ok(RefundStatus::Failure)
        }
        _ => Err(WebhookError::WebhookProcessingFailed),
    }
}

pub(crate) fn get_adyen_webhook_event_type(
    code: WebhookEventCode,
    is_success: String,
    dispute_status: Option<DisputeStatus>,
) -> Result<EventType, WebhookError> {
    match code {
        // Adyen sends the same AUTHORISATION eventCode for both success and
        // failure, distinguished only by `success` -- mirrors
        // get_adyen_payment_webhook_event's Authorized/Failure split below.
        // Most Adyen integrations auto-capture, so a successful AUTHORISATION
        // is the final settlement signal, not just an intermediate auth step.
        WebhookEventCode::Authorisation | WebhookEventCode::RecurringContract => {
            if is_success_scenario(&is_success) {
                Ok(EventType::PaymentIntentSuccess)
            } else {
                Ok(EventType::PaymentIntentFailure)
            }
        }
        WebhookEventCode::AuthorisationAdjustment => {
            if is_success_scenario(&is_success) {
                Ok(EventType::PaymentIntentExtendAuthorizationSuccess)
            } else {
                Ok(EventType::PaymentIntentExtendAuthorizationFailure)
            }
        }
        WebhookEventCode::Cancellation => {
            if is_success_scenario(&is_success) {
                Ok(EventType::PaymentIntentCancelled)
            } else {
                Ok(EventType::PaymentIntentCancelFailure)
            }
        }
        WebhookEventCode::Capture => {
            if is_success_scenario(&is_success) {
                Ok(EventType::PaymentIntentCaptureSuccess)
            } else {
                Ok(EventType::PaymentIntentCaptureFailure)
            }
        }
        WebhookEventCode::CaptureFailed => Ok(EventType::PaymentIntentCaptureFailure),
        WebhookEventCode::OfferClosed => Ok(EventType::PaymentIntentExpired),
        WebhookEventCode::Refund | WebhookEventCode::CancelOrRefund => {
            if is_success_scenario(&is_success) {
                Ok(EventType::RefundSuccess)
            } else {
                Ok(EventType::RefundFailure)
            }
        }
        WebhookEventCode::RefundFailed => Ok(EventType::RefundFailure),
        WebhookEventCode::RefundReversed => Ok(EventType::RefundReview),
        WebhookEventCode::NotificationOfChargeback => Ok(EventType::DisputeOpened),
        WebhookEventCode::Chargeback => match dispute_status {
            Some(DisputeStatus::Won) => Ok(EventType::DisputeWon),
            Some(DisputeStatus::Lost) | None => Ok(EventType::DisputeLost),
            Some(DisputeStatus::Accepted) => Ok(EventType::DisputeAccepted),
            _ => Ok(EventType::DisputeOpened),
        },
        WebhookEventCode::RequestForInformation => match dispute_status {
            Some(DisputeStatus::Expired) => Ok(EventType::DisputeExpired),
            _ => Ok(EventType::DisputeOpened),
        },
        WebhookEventCode::InformationSupplied => match dispute_status {
            Some(DisputeStatus::Responded) => Ok(EventType::DisputeChallenged),
            _ => Ok(EventType::DisputeOpened),
        },
        WebhookEventCode::ChargebackReversed => match dispute_status {
            Some(DisputeStatus::Pending) => Ok(EventType::DisputeChallenged),
            _ => Ok(EventType::DisputeWon),
        },
        WebhookEventCode::PrearbitrationWon => Ok(EventType::DisputeWon),
        WebhookEventCode::SecondChargeback | WebhookEventCode::PrearbitrationLost => {
            Ok(EventType::DisputeLost)
        }
        WebhookEventCode::PrearbitrationOpen | WebhookEventCode::SchemeArbitration => {
            Ok(EventType::DisputeOpened)
        }
        WebhookEventCode::PrearbitrationAccepted => Ok(EventType::DisputeAccepted),
        WebhookEventCode::PrearbitrationDeclined => Ok(EventType::DisputeChallenged),
        WebhookEventCode::PrearbitrationIssuerWithdrawn
        | WebhookEventCode::SchemeArbitrationWon
        | WebhookEventCode::IssuerResponseTimeframeExpired => Ok(EventType::DisputeWon),
        WebhookEventCode::SchemeArbitrationLost => Ok(EventType::DisputeLost),
        WebhookEventCode::DisputeDefensePeriodEnded => match dispute_status {
            Some(DisputeStatus::Accepted) => Ok(EventType::DisputeAccepted),
            _ => Ok(EventType::DisputeLost),
        },
        WebhookEventCode::NotificationOfFraud | WebhookEventCode::IssuerComments => {
            Ok(EventType::IncomingWebhookEventUnspecified)
        }
        WebhookEventCode::Unknown => {
            tracing::warn!(
                "Received unknown Adyen webhook event code; acknowledging without processing"
            );
            Ok(EventType::IncomingWebhookEventUnspecified)
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AdyenItemObjectWH {
    pub notification_request_item: AdyenNotificationRequestItemWH,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenIncomingWebhook {
    pub notification_items: Vec<AdyenItemObjectWH>,
}

pub fn get_webhook_object_from_body(
    body: Vec<u8>,
) -> Result<AdyenNotificationRequestItemWH, error_stack::Report<IntegrationError>> {
    let mut webhook: AdyenIncomingWebhook = body
        .parse_struct("AdyenIncomingWebhook")
        .change_context(IntegrationError::NotImplemented(
            "webhook body decoding failed".to_string(),
            Default::default(),
        ))?;

    let item_object =
        webhook
            .notification_items
            .drain(..)
            .next()
            .ok_or(IntegrationError::NotImplemented(
                "webhook body decoding failed".to_string(),
                Default::default(),
            ))?;

    Ok(item_object.notification_request_item)
}

pub(crate) fn get_dispute_stage_and_status(
    code: WebhookEventCode,
    dispute_status: Option<DisputeStatus>,
) -> Result<
    (common_enums::DisputeStage, common_enums::DisputeStatus),
    error_stack::Report<WebhookError>,
> {
    use common_enums::{DisputeStage, DisputeStatus as HSDisputeStatus};

    // Stage and status mirror HS direct Adyen behavior:
    // - stage: `impl From<WebhookEventCode> for DisputeStage` in the
    //   hyperswitch Adyen connector (PreDispute is never produced there)
    // - status: the dispute event produced by `get_adyen_webhook_event`,
    //   which HS core converts 1:1 into `DisputeStatus`
    match code {
        // Stage::Dispute
        WebhookEventCode::NotificationOfChargeback => {
            Ok((DisputeStage::Dispute, HSDisputeStatus::DisputeOpened))
        }
        WebhookEventCode::Chargeback => {
            let status = match dispute_status {
                Some(DisputeStatus::Won) => HSDisputeStatus::DisputeWon,
                Some(DisputeStatus::Lost) | None => HSDisputeStatus::DisputeLost,
                Some(DisputeStatus::Accepted) => HSDisputeStatus::DisputeAccepted,
                Some(DisputeStatus::Unknown) => {
                    return Err(
                        error_stack::report!(WebhookError::WebhookBodyDecodingFailed)
                            .attach_printable(
                                "Received unknown Adyen dispute status in Chargeback event; \
                         cannot determine dispute state without a known status",
                            ),
                    );
                }
                Some(_) => HSDisputeStatus::DisputeOpened,
            };
            Ok((DisputeStage::Dispute, status))
        }
        WebhookEventCode::RequestForInformation => {
            let status = match dispute_status {
                Some(DisputeStatus::Expired) => HSDisputeStatus::DisputeExpired,
                _ => HSDisputeStatus::DisputeOpened,
            };
            Ok((DisputeStage::Dispute, status))
        }
        WebhookEventCode::InformationSupplied => {
            let status = match dispute_status {
                Some(DisputeStatus::Responded) => HSDisputeStatus::DisputeChallenged,
                _ => HSDisputeStatus::DisputeOpened,
            };
            Ok((DisputeStage::Dispute, status))
        }
        WebhookEventCode::ChargebackReversed => {
            if let Some(DisputeStatus::Unknown) = dispute_status {
                return Err(
                    error_stack::report!(WebhookError::WebhookBodyDecodingFailed).attach_printable(
                        "Received unknown Adyen dispute status in ChargebackReversed event",
                    ),
                );
            }
            let status = match dispute_status {
                Some(DisputeStatus::Pending) => HSDisputeStatus::DisputeChallenged,
                _ => HSDisputeStatus::DisputeWon,
            };
            Ok((DisputeStage::Dispute, status))
        }
        WebhookEventCode::DisputeDefensePeriodEnded => {
            let status = match dispute_status {
                Some(DisputeStatus::Accepted) => HSDisputeStatus::DisputeAccepted,
                _ => HSDisputeStatus::DisputeLost,
            };
            Ok((DisputeStage::Dispute, status))
        }
        WebhookEventCode::IssuerResponseTimeframeExpired => {
            Ok((DisputeStage::Dispute, HSDisputeStatus::DisputeWon))
        }
        // Stage::PreArbitration
        WebhookEventCode::SecondChargeback => {
            Ok((DisputeStage::PreArbitration, HSDisputeStatus::DisputeLost))
        }
        WebhookEventCode::PrearbitrationWon => {
            Ok((DisputeStage::PreArbitration, HSDisputeStatus::DisputeWon))
        }
        WebhookEventCode::PrearbitrationLost => {
            Ok((DisputeStage::PreArbitration, HSDisputeStatus::DisputeLost))
        }
        WebhookEventCode::PrearbitrationOpen | WebhookEventCode::SchemeArbitration => {
            Ok((DisputeStage::PreArbitration, HSDisputeStatus::DisputeOpened))
        }
        WebhookEventCode::PrearbitrationAccepted => Ok((
            DisputeStage::PreArbitration,
            HSDisputeStatus::DisputeAccepted,
        )),
        WebhookEventCode::PrearbitrationDeclined => Ok((
            DisputeStage::PreArbitration,
            HSDisputeStatus::DisputeChallenged,
        )),
        WebhookEventCode::PrearbitrationIssuerWithdrawn
        | WebhookEventCode::SchemeArbitrationWon => {
            Ok((DisputeStage::PreArbitration, HSDisputeStatus::DisputeWon))
        }
        WebhookEventCode::SchemeArbitrationLost => {
            Ok((DisputeStage::PreArbitration, HSDisputeStatus::DisputeLost))
        }
        // Dispute stage/status must only be resolved for dispute events;
        // refuse to guess for anything else.
        _ => Err(
            error_stack::report!(WebhookError::WebhookProcessingFailed).attach_printable(format!(
                "Received non-dispute Adyen webhook event code {code:?}; \
                 cannot resolve dispute stage and status"
            )),
        ),
    }
}
