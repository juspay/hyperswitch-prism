pub mod transformers;

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod test;

use std::fmt::Debug;

use common_enums::EventClass;
use common_utils::{
    consts, crypto, errors::CustomResult, events, ext_traits::ByteSliceExt,
    types::StringMinorUnitForConnector,
};
use domain_types::{
    connector_flow::{
        Accept, Authorize, Capture, DefendDispute, PSync, PaymentMethodToken, RSync, Refund,
        RepeatPayment, SetupMandate, SubmitEvidence, Void,
    },
    connector_types::{
        AcceptDisputeData, ConnectorSpecifications, ConnectorWebhookSecrets, DisputeDefendData,
        DisputeFlowData, DisputeResponseData, DisputeWebhookDetailsResponse,
        DisputeWebhookReference, EventContext, EventType, PaymentFlowData,
        PaymentMethodTokenResponse, PaymentMethodTokenizationData, PaymentVoidData,
        PaymentWebhookReference, PaymentsAuthorizeData, PaymentsCaptureData, PaymentsResponseData,
        PaymentsSyncData, PayoutWebhookDetailsResponse, PayoutWebhookReference, RefundFlowData,
        RefundSyncData, RefundWebhookDetailsResponse, RefundWebhookReference, RefundsData,
        RefundsResponseData, RepeatPaymentData, RequestDetails, ResponseId,
        SetupMandateRequestData, SubmitEvidenceData, WebhookDetailsResponse,
        WebhookResourceReference,
    },
    payment_method_data::PaymentMethodDataTypes,
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_request_types::SyncRequestType,
    router_response_types::Response,
    types::Connectors,
    utils::convert_amount_for_webhook,
};
use error_stack::ResultExt;
use hyperswitch_masking::{Mask, Maskable, PeekInterface, Secret};
use interfaces::{
    api::ConnectorCommon, connector_integration_v2::ConnectorIntegrationV2, connector_types,
    decode::BodyDecoding, verification::SourceVerification,
};
use serde::Serialize;
use transformers::{
    is_chargeback_event, is_payout_webhook, is_refund_event, CheckoutDisputeActionResponse,
    CheckoutDisputeActionResponse as CheckoutEvidenceResponse,
    CheckoutDisputeActionResponse as CheckoutDefendDisputeResponse, CheckoutDisputeEmptyRequest,
    CheckoutDisputeEmptyRequest as CheckoutDefendDisputeRequest, CheckoutDisputeWebhookBody,
    CheckoutErrorResponse, CheckoutEvidenceRequest, CheckoutTokenRequest, CheckoutTokenResponse,
    CheckoutWebhookBody, CheckoutWebhookEventTypeBody, PaymentCaptureRequest,
    PaymentCaptureResponse, PaymentVoidRequest, PaymentVoidResponse, PaymentsRequest,
    PaymentsRequest as SetupMandateRequest, PaymentsRequest as RepeatPaymentRequest,
    PaymentsResponse, PaymentsResponse as SetupMandateResponse,
    PaymentsResponse as RepeatPaymentResponse, PaymentsResponseEnum as PSyncResponse,
    RSyncResponse, RefundRequest, RefundResponse,
};

use super::macros;
use crate::{
    types::ResponseRouterData,
    utils::{
        get_error_code_error_message_based_on_priority, ConnectorErrorType,
        ConnectorErrorTypeMapping,
    },
    with_error_response_body,
};
use domain_types::errors::{ConnectorError, IntegrationError};

pub(crate) mod headers {
    pub(crate) const CONTENT_TYPE: &str = "Content-Type";
    pub(crate) const AUTHORIZATION: &str = "Authorization";
    pub(crate) const CKO_IDEMPOTENCY_KEY: &str = "Cko-Idempotency-Key";
}

const CHECKOUT_API_DOC_URL: &str = "https://api-reference.checkout.com/";
const CHECKOUT_API_ENDPOINTS_DOC_URL: &str =
    "https://www.checkout.com/docs/developer-resources/api/api-endpoints";

/// Checkout's own `error_type` for a rejected secret key; a `401` arrives with an empty body.
const CHECKOUT_INVALID_API_KEY_ERROR_TYPE: &str = "invalid_api_key";
const CHECKOUT_INVALID_API_KEY_MESSAGE: &str = "Invalid api key";

/// The money-moving flow a non-2xx response belongs to. The shared
/// [`ConnectorCommon::build_error_response`] has no flow context, so each of these flows'
/// `get_error_response_v2` names its own and gets an `attempt_status` that means the right thing
/// for it. Sync, refund and dispute flows keep `None` so the caller preserves the prior status.
#[derive(Debug, Clone, Copy)]
pub enum CheckoutErrorFlow {
    /// Authorize, SetupMandate and RepeatPayment (`POST /payments`).
    Payment,
    /// `POST /payments/{id}/captures`.
    Capture,
    /// `POST /payments/{id}/voids`.
    Void,
}

/// `attempt_status` for a non-2xx Checkout response.
///
/// `409` is "conflict with another request being processed" for the same `Cko-Idempotency-Key`:
/// the original request is still in flight and may succeed, so it is never terminal; on a capture
/// or void it reports the operation as initiated rather than moving the attempt backwards. A `429`
/// is a rate limit, not a refusal, so it is left to the caller (`None`) on every flow. Any other
/// `4xx` is a refusal of this request. A `5xx` leaves the outcome unknown: a payment stays
/// `Pending`; a capture or void is left to the caller (`None`) so an authorised payment is not
/// stamped failed.
fn checkout_error_attempt_status(
    flow: CheckoutErrorFlow,
    status_code: u16,
) -> Option<common_enums::AttemptStatus> {
    match flow {
        CheckoutErrorFlow::Payment => match status_code {
            409 => Some(common_enums::AttemptStatus::Pending),
            429 => None,
            400..=499 => Some(common_enums::AttemptStatus::Failure),
            500..=599 => Some(common_enums::AttemptStatus::Pending),
            _ => None,
        },
        CheckoutErrorFlow::Capture => match status_code {
            409 => Some(common_enums::AttemptStatus::CaptureInitiated),
            429 => None,
            400..=499 => Some(common_enums::AttemptStatus::CaptureFailed),
            _ => None,
        },
        CheckoutErrorFlow::Void => match status_code {
            409 => Some(common_enums::AttemptStatus::VoidInitiated),
            429 => None,
            400..=499 => Some(common_enums::AttemptStatus::VoidFailed),
            _ => None,
        },
    }
}

pub const OPTIONAL_CLIENT_ID: &str = "{{optional_client_id}}";

pub fn resolve_checkout_base_url(configured_base_url: &str, optional_client_id: &str) -> String {
    configured_base_url.replace(OPTIONAL_CLIENT_ID, optional_client_id)
}

/// Resolves the Checkout base URL shared by payment and payout requests.
///
/// When the configured URL contains `{{optional_client_id}}`, the first eight characters after
/// `cli_` form the account-specific subdomain. Without a client ID, the placeholder is removed to
/// preserve the shared host; a malformed ID returns an error instead of silently selecting another
/// host. URLs without the placeholder keep their configured host. The returned URL has no trailing
/// slash so callers can consistently append `/payments` and other paths.
///
/// See [Checkout's API endpoint documentation](https://www.checkout.com/docs/developer-resources/api/api-endpoints).
pub fn get_checkout_base_url(
    configured_base_url: &str,
    client_id: Option<&Secret<String>>,
) -> CustomResult<String, IntegrationError> {
    let resolved_base_url = if configured_base_url.contains(OPTIONAL_CLIENT_ID) {
        let optional_client_id = client_id
            .map(|client_id| {
                client_id
                    .peek()
                    .strip_prefix("cli_")
                    .and_then(|value| value.get(..8))
                    .filter(|value| value.bytes().all(|byte| byte.is_ascii_alphanumeric()))
                    .map(|prefix| format!("{prefix}."))
                    .ok_or_else(|| {
                        error_stack::report!(IntegrationError::InvalidDataFormat {
                            field_name: "checkout.connector_config.connector_client_id",
                            context: domain_types::errors::IntegrationErrorContext {
                                suggested_action: Some(
                                    "Provide the complete Checkout client ID (`cli_...`) in the connector configuration"
                                        .to_owned(),
                                ),
                                additional_context: Some(
                                    "Client ID must look like `cli_<id>`; its eight-character \
                                     account prefix forms the Checkout API subdomain"
                                        .to_owned(),
                                ),
                                doc_url: Some(CHECKOUT_API_ENDPOINTS_DOC_URL.to_owned()),
                            },
                        })
                    })
            })
            .transpose()?
            .unwrap_or_default();

        resolve_checkout_base_url(configured_base_url, &optional_client_id)
    } else {
        configured_base_url.to_string()
    };

    Ok(resolved_base_url.trim_end_matches('/').to_string())
}

fn get_checkout_client_id(connector_config: &ConnectorSpecificConfig) -> Option<&Secret<String>> {
    match connector_config {
        ConnectorSpecificConfig::Checkout {
            connector_client_id,
            ..
        } => connector_client_id.as_ref(),
        _ => None,
    }
}

// Type alias for non-generic trait implementations

// https://www.checkout.com/docs/payments/accept-payments/format-the-amount-value
pub(super) const AMOUNT_CONVERTER: common_utils::money::ProcessorMinorUnitConverter =
    common_utils::money::ProcessorMinorUnitConverter::new(|currency| {
        use common_enums::Currency;
        match currency {
            Currency::CLP => Some(2),
            Currency::ISK => Some(0),
            _ => None,
        }
    });

#[cfg(test)]
mod amount_conversion_tests {
    use common_enums::Currency;
    use common_utils::types::{AmountConvertor, MinorUnit, Money};

    use super::AMOUNT_CONVERTER;

    #[test]
    fn processor_minor_units_round_trip() {
        for (currency, domain, wire) in [
            (Currency::CLP, 50000, 5000000),
            (Currency::ISK, 50000, 500),
            (Currency::USD, 1234, 1234),
        ] {
            let converted = AMOUNT_CONVERTER
                .convert(&Money::from_minor_unit(MinorUnit::new(domain), currency))
                .expect("encode processor amount");
            assert_eq!(
                serde_json::to_value(converted).expect("serialize amount"),
                wire
            );
            let decoded = AMOUNT_CONVERTER
                .convert_back(converted, currency)
                .expect("decode processor amount");
            assert_eq!(decoded.amount(), MinorUnit::new(domain));
        }
    }

    #[test]
    fn rejects_precision_loss() {
        assert!(AMOUNT_CONVERTER
            .convert(&Money::from_minor_unit(MinorUnit::new(123), Currency::ISK))
            .is_err());
    }
}

macros::create_amount_converter_wrapper!(connector_name: Checkout, amount_type: MinorUnit);

macros::macro_connector_payout_implementation!(
    connector: Checkout,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize]
);
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ConnectorServiceTrait<T> for Checkout<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentAuthorizeV2<T> for Checkout<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentSyncV2 for Checkout<T>
{
    fn validate_psync_reference_id(
        &self,
        data: &PaymentsSyncData,
        _payment_flow_data: &PaymentFlowData,
    ) -> CustomResult<(), IntegrationError> {
        connector_types::validate_psync_connector_transaction_id(data)
    }
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentVoidV2 for Checkout<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RefundSyncV2 for Checkout<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RefundV2 for Checkout<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentCapture for Checkout<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ValidationTrait for Checkout<T>
{
    /// An Apple Pay / Google Pay payload that is still encrypted is decrypted by Checkout only
    /// through `POST /tokens` (PaymentMethodService/Tokenize, public key), whose `tok_...` the
    /// payment then spends. Asking for that pre-call lets the composite Authorize run both steps;
    /// a wallet already decrypted into a network token goes straight to `POST /payments`.
    fn should_do_payment_method_token(
        &self,
        payment_method: common_enums::PaymentMethod,
        payment_method_type: Option<common_enums::PaymentMethodType>,
        is_wallet_decrypted_network_token: bool,
        _payment_method_data: Option<
            &domain_types::payment_method_data::PaymentMethodData<
                domain_types::payment_method_data::DefaultPCIHolder,
            >,
        >,
    ) -> bool {
        matches!(payment_method, common_enums::PaymentMethod::Wallet)
            && matches!(
                payment_method_type,
                Some(
                    common_enums::PaymentMethodType::ApplePay
                        | common_enums::PaymentMethodType::GooglePay
                )
            )
            && !is_wallet_decrypted_network_token
    }
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::SetupMandateV2<T> for Checkout<T>
{
}
/// Checkout.com webhooks are authenticated by the `cko-signature` header only.
///
/// Replay decision: no timestamp window is enforced. Checkout.com sends no
/// signed timestamp header and documents no replay window, so a tolerance check
/// would have nothing authenticated to compare against. Delivery is
/// at-least-once; replay protection stays with the caller's de-duplication on
/// the event `id` (`evt_...`).
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::webhooks::IncomingWebhook for Checkout<T>
{
    fn sample_webhook_body(&self) -> &'static [u8] {
        br#"{"id":"evt_dj6tpkmbhew3bnl4n7sxzrfmsi","type":"payment_captured","version":"1.0.6","created_on":"2020-08-17T14:12:59Z","data":{"id":"pay_y3oqhf46pyzuxjbcn2giaqnb44","action_id":"act_y3oqhf46pyzuxjbcn2giaqnb44","amount":999,"currency":"USD","approved":true,"status":"Captured","auth_code":"956084","response_code":"10000","response_summary":"Approved","reference":"ORD-5023-4E89","payment_id":"pay_y3oqhf46pyzuxjbcn2giaqnb44","action_type":"Capture","processed_on":"2020-08-17T14:12:59Z","processing":{"acquirer_transaction_id":"866461431360025","acquirer_reference_number":"00260971375618446482438"}},"_links":{"self":{"href":"https://api.sandbox.checkout.com/workflows/events/evt_dj6tpkmbhew3bnl4n7sxzrfmsi"}}}"#
    }

    fn get_webhook_source_verification_signature(
        &self,
        request: &RequestDetails,
        _connector_webhook_secrets: &ConnectorWebhookSecrets,
    ) -> Result<Vec<u8>, error_stack::Report<domain_types::errors::WebhookError>> {
        let signature = request
            .headers
            .get("cko-signature")
            .ok_or_else(|| {
                error_stack::report!(domain_types::errors::WebhookError::WebhookSignatureNotFound)
            })
            .attach_printable("Missing cko-signature header in Checkout webhook")?;

        hex::decode(signature)
            .change_context(domain_types::errors::WebhookError::WebhookSignatureNotFound)
            .attach_printable("Failed to hex-decode cko-signature header")
    }

    fn get_webhook_source_verification_message(
        &self,
        request: &RequestDetails,
        _connector_webhook_secrets: &ConnectorWebhookSecrets,
    ) -> Result<Vec<u8>, error_stack::Report<domain_types::errors::WebhookError>> {
        Ok(request.body.clone())
    }

    fn verify_webhook_source(
        &self,
        request: RequestDetails,
        connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
    ) -> Result<bool, error_stack::Report<domain_types::errors::WebhookError>> {
        // An empty HMAC key would verify a signature anyone can compute, so a
        // missing and an empty secret are refused alike.
        let connector_webhook_secrets = match connector_webhook_secret {
            Some(secrets) if !secrets.secret.is_empty() => secrets,
            _ => {
                return Err(error_stack::report!(
                    domain_types::errors::WebhookError::WebhookVerificationSecretNotFound
                ))
                .attach_printable("Checkout webhook signature key is missing or empty");
            }
        };

        // HMAC-SHA256 over the raw body bytes, compared in constant time against
        // the hex-decoded `cko-signature` header (Checkout sends a single value).
        let signature =
            self.get_webhook_source_verification_signature(&request, &connector_webhook_secrets)?;
        let message =
            self.get_webhook_source_verification_message(&request, &connector_webhook_secrets)?;

        use common_utils::crypto::VerifySignature;
        crypto::HmacSha256
            .verify_signature(&connector_webhook_secrets.secret, &signature, &message)
            .change_context(domain_types::errors::WebhookError::WebhookSourceVerificationFailed)
    }

    fn get_event_type(
        &self,
        request: RequestDetails,
    ) -> Result<EventType, error_stack::Report<domain_types::errors::WebhookError>> {
        if request.body.is_empty() {
            return Ok(EventType::EndpointVerification);
        }

        let body: CheckoutWebhookEventTypeBody = request
            .body
            .parse_struct("CheckoutWebhookEventTypeBody")
            .change_context(domain_types::errors::WebhookError::WebhookBodyDecodingFailed)?;

        Ok(EventType::from(body))
    }

    fn get_webhook_event_reference(
        &self,
        request: RequestDetails,
    ) -> Result<
        Option<WebhookResourceReference>,
        error_stack::Report<domain_types::errors::WebhookError>,
    > {
        if request.body.is_empty() {
            return Ok(None);
        }

        // Peek at only the event type first to branch on the body shape.
        let type_body: CheckoutWebhookEventTypeBody = request
            .body
            .parse_struct("CheckoutWebhookEventTypeBody")
            .change_context(domain_types::errors::WebhookError::WebhookBodyDecodingFailed)?;

        if is_chargeback_event(&type_body.transaction_type) {
            let body: CheckoutDisputeWebhookBody = request
                .body
                .parse_struct("CheckoutDisputeWebhookBody")
                .change_context(domain_types::errors::WebhookError::WebhookBodyDecodingFailed)?;

            return Ok(Some(WebhookResourceReference::Dispute(
                DisputeWebhookReference {
                    connector_dispute_id: Some(body.data.id),
                    connector_transaction_id: body.data.payment_id,
                },
            )));
        }

        let body: CheckoutWebhookBody = request
            .body
            .parse_struct("CheckoutWebhookBody")
            .change_context(domain_types::errors::WebhookError::WebhookBodyDecodingFailed)?;

        if is_payout_webhook(&body) {
            if body.data.id.trim().is_empty() {
                return Err(error_stack::report!(
                    domain_types::errors::WebhookError::WebhookMissingRequiredField {
                        field: "data.id",
                    }
                ));
            }

            return Ok(Some(WebhookResourceReference::Payout(
                PayoutWebhookReference {
                    connector_payout_id: Some(body.data.id),
                    merchant_payout_id: None,
                },
            )));
        }

        if is_refund_event(&type_body.transaction_type) {
            return Ok(Some(WebhookResourceReference::Refund(
                RefundWebhookReference {
                    // Checkout uses action_id as the refund identifier
                    connector_refund_id: body.data.action_id,
                    // The `reference` field echoes the merchant-assigned refund ID
                    merchant_refund_id: body.data.reference,
                    connector_transaction_id: body.data.payment_id,
                    merchant_transaction_id: None,
                },
            )));
        }

        // Payment event — the canonical payment ID is `payment_id`; `id` may be an action ID
        let connector_transaction_id = body.data.payment_id.or(Some(body.data.id));

        // Void references can contain the Checkout payment ID rather than the HS attempt ID.
        // Omit them so HS looks up the payment by its connector transaction ID.
        let merchant_transaction_id = match type_body.transaction_type {
            transformers::CheckoutWebhookEventType::PaymentVoided
            | transformers::CheckoutWebhookEventType::PaymentVoidDeclined => None,
            _ => body.data.reference,
        };

        Ok(Some(WebhookResourceReference::Payment(
            PaymentWebhookReference {
                connector_transaction_id,
                merchant_transaction_id,
                connector_preprocessing_id: None,
            },
        )))
    }

    fn process_payment_webhook(
        &self,
        request: RequestDetails,
        _connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
        _event_context: Option<EventContext>,
    ) -> Result<WebhookDetailsResponse, error_stack::Report<domain_types::errors::WebhookError>>
    {
        let body: CheckoutWebhookBody = request
            .body
            .parse_struct("CheckoutWebhookBody")
            .change_context(domain_types::errors::WebhookError::WebhookBodyDecodingFailed)?;

        let status = common_enums::AttemptStatus::try_from(body.transaction_type)
            .change_context(domain_types::errors::WebhookError::WebhookEventTypeNotFound)
            .attach_printable(
                "Checkout payment webhook: unrecognized event type for payment status mapping",
            )?;

        let resource_id = Some(ResponseId::ConnectorTransactionId(
            body.data.payment_id.unwrap_or(body.data.id),
        ));

        let (error_code, error_message, error_reason) = if status
            == common_enums::AttemptStatus::Failure
            || status == common_enums::AttemptStatus::AuthenticationFailed
        {
            (
                body.data.response_code,
                body.data.response_summary.clone(),
                body.data.response_summary,
            )
        } else {
            (None, None, None)
        };

        Ok(WebhookDetailsResponse {
            raw_connector_status: None,
            amount: None,
            connector_returned_payment_method_details: None,
            resource_id,
            status,
            connector_response_reference_id: body.data.reference,
            connector_request_reference_id: None,
            mandate_reference: None,
            error_code,
            error_message,
            error_reason,
            raw_connector_response: Some(String::from_utf8_lossy(&request.body).to_string()),
            status_code: 200,
            response_headers: None,
            captured_money: None,
            network_txn_id: body.data.scheme_id,
            payment_method_update: None,
            sender_payment_instrument_id: None,
        })
    }

    fn process_refund_webhook(
        &self,
        request: RequestDetails,
        _connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
    ) -> Result<RefundWebhookDetailsResponse, error_stack::Report<domain_types::errors::WebhookError>>
    {
        let body: CheckoutWebhookBody = request
            .body
            .parse_struct("CheckoutWebhookBody")
            .change_context(domain_types::errors::WebhookError::WebhookBodyDecodingFailed)?;

        let status = common_enums::RefundStatus::try_from(body.transaction_type)
            .change_context(domain_types::errors::WebhookError::WebhookEventTypeNotFound)
            .attach_printable(
                "Checkout refund webhook: unrecognized event type for refund status mapping",
            )?;

        // Refund events carry the refund action's response_code / response_summary;
        // they describe an error only when the refund was declined.
        let (error_code, error_message) = if status == common_enums::RefundStatus::Failure {
            (body.data.response_code, body.data.response_summary)
        } else {
            (None, None)
        };

        Ok(RefundWebhookDetailsResponse {
            raw_connector_status: None,
            // action_id is the refund's PSP identifier
            connector_refund_id: body.data.action_id,
            merchant_transaction_id: None,
            status,
            connector_response_reference_id: body.data.reference,
            error_code,
            error_message,
            raw_connector_response: Some(String::from_utf8_lossy(&request.body).to_string()),
            status_code: 200,
            response_headers: None,
        })
    }

    fn process_payout_webhook(
        &self,
        request: RequestDetails,
        _connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
    ) -> Result<PayoutWebhookDetailsResponse, error_stack::Report<domain_types::errors::WebhookError>>
    {
        let body: CheckoutWebhookBody = request
            .body
            .parse_struct("CheckoutWebhookBody")
            .change_context(domain_types::errors::WebhookError::WebhookBodyDecodingFailed)?;

        let event_body = CheckoutWebhookEventTypeBody {
            transaction_type: body.transaction_type,
            data: Some(transformers::CheckoutWebhookEventTypeData {
                destination: body.data.destination,
            }),
        };
        let (status, error_code, error_message) = match EventType::from(event_body) {
            EventType::PayoutSuccess => (common_enums::PayoutStatus::Success, None, None),
            EventType::PayoutFailure => (
                common_enums::PayoutStatus::Failure,
                body.data.response_code,
                body.data.response_summary,
            ),
            _ => {
                return Err(error_stack::report!(
                    domain_types::errors::WebhookError::WebhookEventTypeNotFound
                ))
            }
        };

        Ok(PayoutWebhookDetailsResponse {
            connector_payout_id: Some(body.data.id),
            merchant_payout_id: None,
            status,
            error_code,
            error_message,
            status_code: 200,
        })
    }

    fn process_dispute_webhook(
        &self,
        request: RequestDetails,
        _connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
    ) -> Result<
        DisputeWebhookDetailsResponse,
        error_stack::Report<domain_types::errors::WebhookError>,
    > {
        let body: CheckoutDisputeWebhookBody = request
            .body
            .parse_struct("CheckoutDisputeWebhookBody")
            .change_context(domain_types::errors::WebhookError::WebhookBodyDecodingFailed)?;

        let (status, stage) =
            <(common_enums::DisputeStatus, common_enums::DisputeStage)>::try_from(
                body.transaction_type,
            )?;

        let currency = body.data.currency.ok_or_else(|| {
            error_stack::report!(
                domain_types::errors::WebhookError::WebhookMissingRequiredField {
                    field: "data.currency",
                }
            )
        })?;

        let dispute_amount = body.data.amount.ok_or_else(|| {
            error_stack::report!(
                domain_types::errors::WebhookError::WebhookMissingRequiredField {
                    field: "data.amount",
                }
            )
        })?;

        let amount = convert_amount_for_webhook(
            &StringMinorUnitForConnector,
            &domain_types::utils::convert_back_amount_to_money_for_webhook(
                &AMOUNT_CONVERTER,
                dispute_amount,
                currency,
            )?,
        )?;

        Ok(DisputeWebhookDetailsResponse {
            amount,
            currency,
            dispute_id: body.data.id,
            status,
            stage,
            connector_response_reference_id: body.data.payment_id,
            dispute_message: body.data.category,
            connector_reason_code: body.data.reason_code,
            additional_details: None,
            raw_connector_response: Some(String::from_utf8_lossy(&request.body).to_string()),
            status_code: 200,
            response_headers: None,
        })
    }
}

static CHECKOUT_SUPPORTED_WEBHOOK_FLOWS: &[EventClass] = &[
    EventClass::Payments,
    EventClass::Refunds,
    EventClass::Disputes,
    EventClass::Payouts,
];

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> ConnectorSpecifications
    for Checkout<T>
{
    fn get_supported_webhook_flows(&self) -> Option<&'static [EventClass]> {
        Some(CHECKOUT_SUPPORTED_WEBHOOK_FLOWS)
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::VerifyRedirectResponse for Checkout<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> SourceVerification
    for Checkout<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> BodyDecoding
    for Checkout<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RepeatPaymentV2<T> for Checkout<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentTokenV2<T> for Checkout<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::AcceptDispute for Checkout<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::SubmitEvidenceV2 for Checkout<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::DisputeDefend for Checkout<T>
{
}
macros::create_all_prerequisites!(
    connector_name: Checkout,
    generic_type: T,
    api: [
        (
            flow: Authorize,
            request_body: PaymentsRequest<T>,
            response_body: PaymentsResponse,
            response_router_data: connector,
            router_data: RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ),
        (
            flow: PSync,
            response_body: PSyncResponse,
            router_data: RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ),
        (
            flow: Capture,
            request_body: PaymentCaptureRequest,
            response_body: PaymentCaptureResponse,
            router_data: RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
        ),
        (
            flow: Void,
            request_body: PaymentVoidRequest,
            response_body: PaymentVoidResponse,
            router_data: RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
        ),
        (
            flow: SetupMandate,
            request_body: SetupMandateRequest<T>,
            response_body: SetupMandateResponse,
            router_data: RouterDataV2<SetupMandate, PaymentFlowData, SetupMandateRequestData<T>, PaymentsResponseData>,
        ),
        (
            flow: RepeatPayment,
            request_body: RepeatPaymentRequest<T>,
            response_body: RepeatPaymentResponse,
            response_router_data: connector,
            router_data: RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>,
        ),
        (
            flow: Refund,
            request_body: RefundRequest,
            response_body: RefundResponse,
            router_data: RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ),
        (
            flow: RSync,
            response_body: RSyncResponse,
            router_data: RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
        ),
        (
            flow: PaymentMethodToken,
            request_body: CheckoutTokenRequest<T>,
            response_body: CheckoutTokenResponse,
            router_data: RouterDataV2<PaymentMethodToken, PaymentFlowData, PaymentMethodTokenizationData<T>, PaymentMethodTokenResponse>,
        ),
        (
            flow: Accept,
            request_body: CheckoutDisputeEmptyRequest,
            response_body: CheckoutDisputeActionResponse,
            router_data: RouterDataV2<Accept, DisputeFlowData, AcceptDisputeData, DisputeResponseData>,
        ),
        (
            flow: SubmitEvidence,
            request_body: CheckoutEvidenceRequest,
            response_body: CheckoutEvidenceResponse,
            router_data: RouterDataV2<SubmitEvidence, DisputeFlowData, SubmitEvidenceData, DisputeResponseData>,
        ),
        (
            flow: DefendDispute,
            request_body: CheckoutDefendDisputeRequest,
            response_body: CheckoutDefendDisputeResponse,
            router_data: RouterDataV2<DefendDispute, DisputeFlowData, DisputeDefendData, DisputeResponseData>,
        )
    ],
    amount_converters: [],
    member_functions: {
        pub fn build_headers<F, FCD, Req, Res>(
            &self,
            req: &RouterDataV2<F, FCD, Req, Res>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            let mut header = vec![(
                headers::CONTENT_TYPE.to_string(),
                self.common_get_content_type().to_string().into(),
            )];
            let mut auth_header = self.get_auth_header(&req.connector_config)?;
            header.append(&mut auth_header);
            Ok(header)
        }

        /// [`Self::build_headers`] plus `Cko-Idempotency-Key` for a money-moving `POST`.
        ///
        /// The key is `<scope>_<reference>` (see [`transformers::CheckoutIdempotencyScope`]) so a
        /// retry of the same request replays Checkout's cached `2xx` instead of moving money
        /// twice. It is omitted when the reference is empty — never sent empty, never a fresh
        /// UUID, since a fresh UUID would defeat retry safety.
        ///
        /// `merchant_request_id` is the caller's own per-request token and wins when set — the
        /// same precedence `shift4` uses. `connector_request_reference_id` is only the fallback,
        /// and is not always attempt-unique: it is the attempt id for most merchants, but the
        /// *payment* id for merchants configured to send one, and payment-level by default in v2.
        /// For those, keying on it alone would give two attempts on one payment the same key, and
        /// Checkout would replay the first attempt's response for the second attempt's card or
        /// amount.
        pub fn build_headers_with_idempotency<F, FCD, Req, Res>(
            &self,
            req: &RouterDataV2<F, FCD, Req, Res>,
            scope: transformers::CheckoutIdempotencyScope,
            merchant_request_id: Option<&str>,
            connector_request_reference_id: &str,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            let mut header = self.build_headers(req)?;
            let reference = merchant_request_id
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .unwrap_or(connector_request_reference_id);
            if let Some(key) = scope.idempotency_key(reference) {
                header.push((headers::CKO_IDEMPOTENCY_KEY.to_string(), key.into()));
            }
            Ok(header)
        }

        /// Headers for Checkout's `POST /tokens`.
        ///
        /// Tokenization is the one Checkout endpoint that is authenticated with the account's
        /// **public** key, which — counter-intuitively — lives in `api_key`, while the secret
        /// key every other endpoint uses lives in `api_secret`. See the note on
        /// [`transformers::CheckoutAuthType`]. Verified against the sandbox: `Bearer sk_...`
        /// on `/tokens` returns 403, and `Bearer pk_...` on `/payments` returns 401. This is
        /// why the flow cannot reuse [`Self::build_headers`].
        pub fn build_tokenization_headers<F, FCD, Req, Res>(
            &self,
            req: &RouterDataV2<F, FCD, Req, Res>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            let auth = transformers::CheckoutAuthType::try_from(&req.connector_config)?;
            Ok(vec![
                (
                    headers::CONTENT_TYPE.to_string(),
                    self.common_get_content_type().to_string().into(),
                ),
                (
                    headers::AUTHORIZATION.to_string(),
                    format!("Bearer {}", auth.api_key.peek()).into_masked(),
                ),
            ])
        }

        /// [`ConnectorCommon::build_error_response`] plus the `attempt_status` the given
        /// money-moving flow implies for the HTTP status (see [`checkout_error_attempt_status`]).
        pub fn build_flow_error_response(
            &self,
            res: Response,
            event_builder: Option<&mut events::Event>,
            connector_config: &ConnectorSpecificConfig,
            error_flow: CheckoutErrorFlow,
        ) -> CustomResult<ErrorResponse, ConnectorError> {
            let mut error = self.build_error_response(res, event_builder, connector_config)?;
            error.attempt_status = checkout_error_attempt_status(error_flow, error.status_code)
                .map(FlowStatus::Payment);
            Ok(error)
        }

        pub fn connector_base_url_payments<F, Req, Res>(
            &self,
            req: &RouterDataV2<F, PaymentFlowData, Req, Res>,
        ) -> CustomResult<String, IntegrationError> {
            get_checkout_base_url(
                &req.resource_common_data.connectors.checkout.base_url,
                get_checkout_client_id(&req.connector_config),
            )
        }

        pub fn connector_base_url_refunds<F, Req, Res>(
            &self,
            req: &RouterDataV2<F, RefundFlowData, Req, Res>,
        ) -> CustomResult<String, IntegrationError> {
            get_checkout_base_url(
                &req.resource_common_data.connectors.checkout.base_url,
                get_checkout_client_id(&req.connector_config),
            )
        }

        pub fn connector_base_url_disputes<F, Req, Res>(
            &self,
            req: &RouterDataV2<F, DisputeFlowData, Req, Res>,
        ) -> CustomResult<String, IntegrationError> {
            get_checkout_base_url(
                &req.resource_common_data.connectors.checkout.base_url,
                get_checkout_client_id(&req.connector_config),
            )
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> ConnectorCommon
    for Checkout<T>
{
    fn id(&self) -> &'static str {
        "checkout"
    }

    fn common_get_content_type(&self) -> &'static str {
        "application/json"
    }

    fn get_auth_header(
        &self,
        auth_type: &ConnectorSpecificConfig,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
        let auth =
            transformers::CheckoutAuthType::try_from(auth_type)
                .change_context(IntegrationError::FailedToObtainAuthType {
                context: domain_types::errors::IntegrationErrorContext {
                    suggested_action: Some(
                        "Configure the Checkout connector with api_key (public key), api_secret \
                         (secret key) and processing_channel_id"
                            .to_owned(),
                    ),
                    additional_context: None,
                    doc_url: Some(CHECKOUT_API_DOC_URL.to_owned()),
                },
            })?;
        // `api_secret` holds the **secret** key (`sk_...`) — used by every endpoint except
        // `POST /tokens`, which takes the public key from `api_key`. See the note on
        // [`transformers::CheckoutAuthType`]; the naming is inherited, not descriptive.
        Ok(vec![(
            headers::AUTHORIZATION.to_string(),
            format!("Bearer {}", auth.api_secret.peek()).into_masked(),
        )])
    }

    /// Returns the configured URL **unresolved** — it may still contain the
    /// `{{optional_client_id}}` placeholder. The `ConnectorCommon` trait returns `&str`, so
    /// resolution cannot happen here (it allocates). Payment and payout requests resolve this
    /// value through [`get_checkout_base_url`] with the optional connector client ID. Never use
    /// this raw value to build a request URL directly.
    fn base_url<'a>(&self, connectors: &'a Connectors) -> &'a str {
        connectors.checkout.base_url.as_ref()
    }

    fn build_error_response(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        _connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, ConnectorError> {
        if res.response.is_empty() {
            // Checkout answers some failures with no body at all (notably 401 for a bad or
            // wrong-environment secret key). Never surface a null code/message: a 401 carries
            // Checkout's own `error_type` for it, every other status is described by its HTTP
            // reason phrase. `attempt_status` is set per flow by `build_flow_error_response`.
            let (code, message, reason, response) = if res.status_code == 401 {
                (
                    CHECKOUT_INVALID_API_KEY_ERROR_TYPE.to_string(),
                    CHECKOUT_INVALID_API_KEY_MESSAGE.to_string(),
                    CHECKOUT_INVALID_API_KEY_MESSAGE.to_string(),
                    CheckoutErrorResponse {
                        request_id: None,
                        error_codes: Some(vec![CHECKOUT_INVALID_API_KEY_MESSAGE.to_string()]),
                        error_type: Some(CHECKOUT_INVALID_API_KEY_ERROR_TYPE.to_string()),
                    },
                )
            } else {
                (
                    consts::NO_ERROR_CODE.to_string(),
                    reqwest::StatusCode::from_u16(res.status_code)
                        .ok()
                        .and_then(|status| status.canonical_reason())
                        .unwrap_or(consts::NO_ERROR_MESSAGE)
                        .to_string(),
                    format!(
                        "Checkout returned HTTP {} with an empty body",
                        res.status_code
                    ),
                    CheckoutErrorResponse {
                        request_id: None,
                        error_codes: None,
                        error_type: None,
                    },
                )
            };
            with_error_response_body!(event_builder, response);
            let typed =
                macros::serialize_typed_connector_payload(&response, "typed_connector_response");
            return Ok(ErrorResponse {
                status_code: res.status_code,
                code,
                message,
                reason: Some(reason),
                attempt_status: None,
                connector_transaction_id: None,
                network_advice_code: None,
                network_decline_code: None,
                network_error_message: None,
                typed_connector_response: typed,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            });
        }

        let response: Result<
            CheckoutErrorResponse,
            error_stack::Report<common_utils::errors::ParsingError>,
        > = res.response.parse_struct("ErrorResponse");

        match response {
            Ok(response) => {
                with_error_response_body!(event_builder, response);

                let errors_list = response.error_codes.clone().unwrap_or_default();
                let option_error_code_message = get_error_code_error_message_based_on_priority(
                    self.clone(),
                    errors_list
                        .into_iter()
                        .map(|errors| errors.into())
                        .collect(),
                );
                let typed = macros::serialize_typed_connector_payload(
                    &response,
                    "typed_connector_response",
                );
                Ok(ErrorResponse {
                    status_code: res.status_code,
                    code: option_error_code_message
                        .clone()
                        .map(|error_code_message| error_code_message.error_code)
                        .unwrap_or(consts::NO_ERROR_CODE.to_string()),
                    message: option_error_code_message
                        .map(|error_code_message| error_code_message.error_message)
                        .unwrap_or(consts::NO_ERROR_MESSAGE.to_string()),
                    reason: response
                        .error_codes
                        .map(|errors| errors.join(" & "))
                        .or(response.error_type),
                    attempt_status: None,
                    connector_transaction_id: response.request_id,
                    network_advice_code: None,
                    network_decline_code: None,
                    network_error_message: None,
                    typed_connector_response: typed,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                })
            }
            Err(error_msg) => {
                tracing::error!(deserialization_error =? error_msg);
                crate::utils::handle_json_response_deserialization_failure(res, "checkout")
            }
        }
    }
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type],
    connector: Checkout,
    curl_request: Json(PaymentsRequest),
    curl_response: PaymentsResponse,
    flow_name: Authorize,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsAuthorizeData<T>,
    flow_response: PaymentsResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers_with_idempotency(
                req,
                transformers::CheckoutIdempotencyScope::Payment,
                req.resource_common_data.merchant_request_id.as_deref(),
                &req.resource_common_data.connector_request_reference_id,
            )
        }
        fn get_url(
            &self,
            req: &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            Ok(format!("{}/payments", self.connector_base_url_payments(req)?))
        }
        fn get_error_response_v2(
            &self,
            res: Response,
            event_builder: Option<&mut events::Event>,
            connector_config: &ConnectorSpecificConfig,
        ) -> CustomResult<ErrorResponse, ConnectorError> {
            self.build_flow_error_response(res, event_builder, connector_config, CheckoutErrorFlow::Payment)
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type],
    connector: Checkout,
    curl_request: Json(RepeatPaymentRequest),
    curl_response: PaymentsResponse,
    flow_name: RepeatPayment,
    resource_common_data: PaymentFlowData,
    flow_request: RepeatPaymentData<T>,
    flow_response: PaymentsResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers_with_idempotency(
                req,
                transformers::CheckoutIdempotencyScope::Payment,
                req.resource_common_data.merchant_request_id.as_deref(),
                &req.resource_common_data.connector_request_reference_id,
            )
        }
        fn get_url(
            &self,
            req: &RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            Ok(format!("{}/payments", self.connector_base_url_payments(req)?))
        }
        fn get_error_response_v2(
            &self,
            res: Response,
            event_builder: Option<&mut events::Event>,
            connector_config: &ConnectorSpecificConfig,
        ) -> CustomResult<ErrorResponse, ConnectorError> {
            self.build_flow_error_response(res, event_builder, connector_config, CheckoutErrorFlow::Payment)
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Checkout,
    curl_response: PSyncResponse,
    flow_name: PSync,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsSyncData,
    flow_response: PaymentsResponseData,
    http_method: Get,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            let suffix = match req.request.sync_type {
                SyncRequestType::MultipleCaptureSync => "/actions",
                SyncRequestType::SinglePaymentSync => ""
};
            Ok(format!(
                "{}/payments/{}{}",
                self.connector_base_url_payments(req)?,
                req.request
                    .connector_transaction_id
                    .get_connector_transaction_id()
                    .change_context(IntegrationError::MissingConnectorTransactionID {
                        context: domain_types::errors::IntegrationErrorContext {
                            suggested_action: Some(
                                "Send the Checkout payment id (pay_...) returned by Authorize as connector_transaction_id".to_owned(),
                            ),
                            additional_context: None,
                            doc_url: Some(CHECKOUT_API_DOC_URL.to_owned()),
                        },
                    })?,
                suffix
            ))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type],
    connector: Checkout,
    curl_request: Json(PaymentCaptureRequest),
    curl_response: PaymentCaptureResponse,
    flow_name: Capture,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsCaptureData,
    flow_response: PaymentsResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            // connector_request_reference_id is the caller's merchant_capture_id, which
            // Hyperswitch sets to one attempt-level id for every capture of a payment. For one
            // of several captures the per-capture id is multiple_capture_data.capture_reference;
            // keying on it keeps capture #2 from replaying capture #1's cached 2xx.
            let reference = req
                .request
                .multiple_capture_data
                .as_ref()
                .map(|data| data.capture_reference.as_str())
                .filter(|reference| !reference.trim().is_empty())
                .unwrap_or(&req.resource_common_data.connector_request_reference_id);
            self.build_headers_with_idempotency(
                req,
                transformers::CheckoutIdempotencyScope::Capture,
                req.resource_common_data.merchant_request_id.as_deref(),
                reference,
            )
        }
        fn get_url(
            &self,
            req: &RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            let connector_tx_id = match &req.request.connector_transaction_id {
                ResponseId::ConnectorTransactionId(id) => id.clone(),
                _ => return Err(IntegrationError::MissingConnectorTransactionID {
                    context: domain_types::errors::IntegrationErrorContext {
                        suggested_action: Some(
                            "Send the Checkout payment id (pay_...) returned by Authorize as connector_transaction_id".to_owned(),
                        ),
                        additional_context: None,
                        doc_url: Some(CHECKOUT_API_DOC_URL.to_owned()),
                    },
                }.into())
};
            Ok(format!("{}/payments/{}/captures", self.connector_base_url_payments(req)?, connector_tx_id))
        }
        fn get_error_response_v2(
            &self,
            res: Response,
            event_builder: Option<&mut events::Event>,
            connector_config: &ConnectorSpecificConfig,
        ) -> CustomResult<ErrorResponse, ConnectorError> {
            self.build_flow_error_response(res, event_builder, connector_config, CheckoutErrorFlow::Capture)
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Checkout,
    curl_request: Json(RefundRequest),
    curl_response: RefundResponse,
    flow_name: Refund,
    resource_common_data: RefundFlowData,
    flow_request: RefundsData,
    flow_response: RefundsResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            // For Refund, connector_request_reference_id is the caller's merchant_refund_id.
            self.build_headers_with_idempotency(
                req,
                transformers::CheckoutIdempotencyScope::Refund,
                req.resource_common_data.merchant_request_id.as_deref(),
                &req.resource_common_data.connector_request_reference_id,
            )
        }
        fn get_url(
            &self,
            req: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            let connector_tx_id = &req.request.connector_transaction_id;
            Ok(format!("{}/payments/{}/refunds", self.connector_base_url_refunds(req)?, connector_tx_id))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Checkout,
    curl_response: RSyncResponse,
    flow_name: RSync,
    resource_common_data: RefundFlowData,
    flow_request: RefundSyncData,
    flow_response: RefundsResponseData,
    http_method: Get,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            let connector_tx_id = &req.request.connector_transaction_id;
            Ok(format!(
                "{}/payments/{}/actions",
                self.connector_base_url_refunds(req)?,
                connector_tx_id
            ))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type],
    connector: Checkout,
    curl_request: Json(PaymentVoidRequest),
    curl_response: PaymentVoidResponse,
    flow_name: Void,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentVoidData,
    flow_response: PaymentsResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            // For Void, connector_request_reference_id is the caller's merchant_void_id.
            self.build_headers_with_idempotency(
                req,
                transformers::CheckoutIdempotencyScope::Void,
                req.resource_common_data.merchant_request_id.as_deref(),
                &req.resource_common_data.connector_request_reference_id,
            )
        }
        fn get_url(
            &self,
            req: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            let connector_tx_id = req.request.connector_transaction_id.clone();
            Ok(format!("{}/payments/{}/voids", self.connector_base_url_payments(req)?, connector_tx_id))
        }
        fn get_error_response_v2(
            &self,
            res: Response,
            event_builder: Option<&mut events::Event>,
            connector_config: &ConnectorSpecificConfig,
        ) -> CustomResult<ErrorResponse, ConnectorError> {
            self.build_flow_error_response(res, event_builder, connector_config, CheckoutErrorFlow::Void)
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type],
    connector: Checkout,
    curl_request: Json(SetupMandateRequest),
    curl_response: SetupMandateResponse,
    flow_name: SetupMandate,
    resource_common_data: PaymentFlowData,
    flow_request: SetupMandateRequestData<T>,
    flow_response: PaymentsResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<SetupMandate, PaymentFlowData, SetupMandateRequestData<T>, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            // A $0 verification is still a POST /payments: same `payment_` key scope as Authorize.
            self.build_headers_with_idempotency(
                req,
                transformers::CheckoutIdempotencyScope::Payment,
                req.resource_common_data.merchant_request_id.as_deref(),
                &req.resource_common_data.connector_request_reference_id,
            )
        }
        fn get_url(
            &self,
            req: &RouterDataV2<SetupMandate, PaymentFlowData, SetupMandateRequestData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            Ok(format!("{}/payments", self.connector_base_url_payments(req)?))
        }
        fn get_error_response_v2(
            &self,
            res: Response,
            event_builder: Option<&mut events::Event>,
            connector_config: &ConnectorSpecificConfig,
        ) -> CustomResult<ErrorResponse, ConnectorError> {
            self.build_flow_error_response(res, event_builder, connector_config, CheckoutErrorFlow::Payment)
        }
    }
);

// Connector-decryption head: hand Checkout the raw Apple Pay / Google Pay payload and get a
// single-use `tok_...` back. The Authorize / SetupMandate tail then spends that token as
// `source.type = "token"` (see `WalletSource::new` in transformers.rs).
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Checkout,
    curl_request: Json(CheckoutTokenRequest),
    curl_response: CheckoutTokenResponse,
    flow_name: PaymentMethodToken,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentMethodTokenizationData<T>,
    flow_response: PaymentMethodTokenResponse,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<PaymentMethodToken, PaymentFlowData, PaymentMethodTokenizationData<T>, PaymentMethodTokenResponse>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_tokenization_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<PaymentMethodToken, PaymentFlowData, PaymentMethodTokenizationData<T>, PaymentMethodTokenResponse>,
        ) -> CustomResult<String, IntegrationError> {
            Ok(format!("{}/tokens", self.connector_base_url_payments(req)?))
        }
    }
);

// Accept a dispute: `POST /disputes/{dispute_id}/accept` with an empty JSON body, answered by
// `204 No Content`. Secret-key auth, like every non-`/tokens` endpoint. Not money-moving, so no
// idempotency key.
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Checkout,
    curl_request: Json(CheckoutDisputeEmptyRequest),
    curl_response: CheckoutDisputeActionResponse,
    flow_name: Accept,
    resource_common_data: DisputeFlowData,
    flow_request: AcceptDisputeData,
    flow_response: DisputeResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<Accept, DisputeFlowData, AcceptDisputeData, DisputeResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<Accept, DisputeFlowData, AcceptDisputeData, DisputeResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            Ok(format!(
                "{}/disputes/{}/accept",
                self.connector_base_url_disputes(req)?,
                req.request.connector_dispute_id
            ))
        }
    }
);

// Provide (attach) dispute evidence: `PUT /disputes/{dispute_id}/evidence`, answered by
// `204 No Content`. This overwrites the evidence attached so far; it does not submit it to the
// scheme (`POST /disputes/{dispute_id}/evidence` is the separate DefendDispute step). Secret-key
// auth, like every non-`/tokens` endpoint. Not money-moving, so no idempotency key.
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Checkout,
    curl_request: Json(CheckoutEvidenceRequest),
    curl_response: CheckoutEvidenceResponse,
    flow_name: SubmitEvidence,
    resource_common_data: DisputeFlowData,
    flow_request: SubmitEvidenceData,
    flow_response: DisputeResponseData,
    http_method: Put,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<SubmitEvidence, DisputeFlowData, SubmitEvidenceData, DisputeResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<SubmitEvidence, DisputeFlowData, SubmitEvidenceData, DisputeResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            Ok(format!(
                "{}/disputes/{}/evidence",
                self.connector_base_url_disputes(req)?,
                req.request.connector_dispute_id
            ))
        }
    }
);

// Defend a dispute: `POST /disputes/{dispute_id}/evidence` submits the evidence attached so far
// (by SubmitEvidence's `PUT` to the same path) to the card scheme; it is not amendable afterwards.
// The endpoint takes no body fields, so `defense_reason_code` is not sent. Answered by
// `204 No Content`. Secret-key auth (plan UD-04 a; the OpenAPI document lists OAuth only for this
// operation, so secret-key access is unverified until a live call). Not money-moving, so no
// idempotency key.
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Checkout,
    curl_request: Json(CheckoutDefendDisputeRequest),
    curl_response: CheckoutDefendDisputeResponse,
    flow_name: DefendDispute,
    resource_common_data: DisputeFlowData,
    flow_request: DisputeDefendData,
    flow_response: DisputeResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<DefendDispute, DisputeFlowData, DisputeDefendData, DisputeResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<DefendDispute, DisputeFlowData, DisputeDefendData, DisputeResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            Ok(format!(
                "{}/disputes/{}/evidence",
                self.connector_base_url_disputes(req)?,
                req.request.connector_dispute_id
            ))
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    ConnectorErrorTypeMapping for Checkout<T>
{
    fn get_connector_error_type(
        &self,
        error_code: String,
        _error_message: String,
    ) -> ConnectorErrorType {
        match error_code.as_str() {
            "action_failure_limit_exceeded" => ConnectorErrorType::BusinessError,
            "address_invalid" => ConnectorErrorType::UserError,
            "amount_exceeds_balance" => ConnectorErrorType::BusinessError,
            "amount_invalid" => ConnectorErrorType::UserError,
            "api_calls_quota_exceeded" => ConnectorErrorType::TechnicalError,
            "billing_descriptor_city_invalid" => ConnectorErrorType::UserError,
            "billing_descriptor_city_required" => ConnectorErrorType::UserError,
            "billing_descriptor_name_invalid" => ConnectorErrorType::UserError,
            "billing_descriptor_name_required" => ConnectorErrorType::UserError,
            "business_invalid" => ConnectorErrorType::BusinessError,
            "business_settings_missing" => ConnectorErrorType::BusinessError,
            "capture_value_greater_than_authorized" => ConnectorErrorType::BusinessError,
            "capture_value_greater_than_remaining_authorized" => ConnectorErrorType::BusinessError,
            "card_authorization_failed" => ConnectorErrorType::UserError,
            "card_disabled" => ConnectorErrorType::UserError,
            "card_expired" => ConnectorErrorType::UserError,
            "card_expiry_month_invalid" => ConnectorErrorType::UserError,
            "card_expiry_month_required" => ConnectorErrorType::UserError,
            "card_expiry_year_invalid" => ConnectorErrorType::UserError,
            "card_expiry_year_required" => ConnectorErrorType::UserError,
            "card_holder_invalid" => ConnectorErrorType::UserError,
            "card_not_found" => ConnectorErrorType::UserError,
            "card_number_invalid" => ConnectorErrorType::UserError,
            "card_number_required" => ConnectorErrorType::UserError,
            "channel_details_invalid" => ConnectorErrorType::BusinessError,
            "channel_url_missing" => ConnectorErrorType::BusinessError,
            "charge_details_invalid" => ConnectorErrorType::BusinessError,
            "city_invalid" => ConnectorErrorType::BusinessError,
            "country_address_invalid" => ConnectorErrorType::UserError,
            "country_invalid" => ConnectorErrorType::UserError,
            "country_phone_code_invalid" => ConnectorErrorType::UserError,
            "country_phone_code_length_invalid" => ConnectorErrorType::UserError,
            "currency_invalid" => ConnectorErrorType::UserError,
            "currency_required" => ConnectorErrorType::UserError,
            "customer_already_exists" => ConnectorErrorType::BusinessError,
            "customer_email_invalid" => ConnectorErrorType::UserError,
            "customer_id_invalid" => ConnectorErrorType::BusinessError,
            "customer_not_found" => ConnectorErrorType::BusinessError,
            "customer_number_invalid" => ConnectorErrorType::UserError,
            "customer_plan_edit_failed" => ConnectorErrorType::BusinessError,
            "customer_plan_id_invalid" => ConnectorErrorType::BusinessError,
            "cvv_invalid" => ConnectorErrorType::UserError,
            "email_in_use" => ConnectorErrorType::BusinessError,
            "email_invalid" => ConnectorErrorType::UserError,
            "email_required" => ConnectorErrorType::UserError,
            "endpoint_invalid" => ConnectorErrorType::TechnicalError,
            "expiry_date_format_invalid" => ConnectorErrorType::UserError,
            "fail_url_invalid" => ConnectorErrorType::TechnicalError,
            "first_name_required" => ConnectorErrorType::UserError,
            "last_name_required" => ConnectorErrorType::UserError,
            "ip_address_invalid" => ConnectorErrorType::UserError,
            "issuer_network_unavailable" => ConnectorErrorType::TechnicalError,
            "metadata_key_invalid" => ConnectorErrorType::BusinessError,
            "parameter_invalid" => ConnectorErrorType::UserError,
            "password_invalid" => ConnectorErrorType::UserError,
            "payment_expired" => ConnectorErrorType::BusinessError,
            "payment_invalid" => ConnectorErrorType::BusinessError,
            "payment_method_invalid" => ConnectorErrorType::UserError,
            "payment_source_required" => ConnectorErrorType::UserError,
            "payment_type_invalid" => ConnectorErrorType::UserError,
            "phone_number_invalid" => ConnectorErrorType::UserError,
            "phone_number_length_invalid" => ConnectorErrorType::UserError,
            "previous_payment_id_invalid" => ConnectorErrorType::BusinessError,
            "recipient_account_number_invalid" => ConnectorErrorType::BusinessError,
            "recipient_account_number_required" => ConnectorErrorType::UserError,
            "recipient_dob_required" => ConnectorErrorType::UserError,
            "recipient_last_name_required" => ConnectorErrorType::UserError,
            "recipient_zip_invalid" => ConnectorErrorType::UserError,
            "recipient_zip_required" => ConnectorErrorType::UserError,
            "recurring_plan_exists" => ConnectorErrorType::BusinessError,
            "recurring_plan_not_exist" => ConnectorErrorType::BusinessError,
            "recurring_plan_removal_failed" => ConnectorErrorType::BusinessError,
            "request_invalid" => ConnectorErrorType::UserError,
            "request_json_invalid" => ConnectorErrorType::UserError,
            "risk_enabled_required" => ConnectorErrorType::BusinessError,
            "server_api_not_allowed" => ConnectorErrorType::TechnicalError,
            "source_email_invalid" => ConnectorErrorType::UserError,
            "source_email_required" => ConnectorErrorType::UserError,
            "source_id_invalid" => ConnectorErrorType::BusinessError,
            "source_id_or_email_required" => ConnectorErrorType::UserError,
            "source_id_required" => ConnectorErrorType::UserError,
            "source_id_unknown" => ConnectorErrorType::BusinessError,
            "source_invalid" => ConnectorErrorType::BusinessError,
            "source_or_destination_required" => ConnectorErrorType::BusinessError,
            "source_token_invalid" => ConnectorErrorType::BusinessError,
            "source_token_required" => ConnectorErrorType::UserError,
            "source_token_type_required" => ConnectorErrorType::UserError,
            "source_token_type_invalid" => ConnectorErrorType::BusinessError,
            "source_type_required" => ConnectorErrorType::UserError,
            "sub_entities_count_invalid" => ConnectorErrorType::BusinessError,
            "success_url_invalid" => ConnectorErrorType::BusinessError,
            "3ds_malfunction" => ConnectorErrorType::TechnicalError,
            "3ds_not_configured" => ConnectorErrorType::BusinessError,
            "3ds_not_enabled_for_card" => ConnectorErrorType::BusinessError,
            "3ds_not_supported" => ConnectorErrorType::BusinessError,
            "3ds_payment_required" => ConnectorErrorType::BusinessError,
            "token_expired" => ConnectorErrorType::BusinessError,
            "token_in_use" => ConnectorErrorType::BusinessError,
            "token_invalid" => ConnectorErrorType::BusinessError,
            "token_required" => ConnectorErrorType::UserError,
            "token_type_required" => ConnectorErrorType::UserError,
            "token_used" => ConnectorErrorType::BusinessError,
            "void_amount_invalid" => ConnectorErrorType::BusinessError,
            "wallet_id_invalid" => ConnectorErrorType::BusinessError,
            "zip_invalid" => ConnectorErrorType::UserError,
            "processing_key_required" => ConnectorErrorType::BusinessError,
            "processing_value_required" => ConnectorErrorType::BusinessError,
            "3ds_version_invalid" => ConnectorErrorType::BusinessError,
            "3ds_version_not_supported" => ConnectorErrorType::BusinessError,
            "processing_error" => ConnectorErrorType::TechnicalError,
            "service_unavailable" => ConnectorErrorType::TechnicalError,
            "token_type_invalid" => ConnectorErrorType::UserError,
            "token_data_invalid" => ConnectorErrorType::UserError,
            _ => ConnectorErrorType::UnknownError,
        }
    }
}

macros::macro_connector_flow_status_impls!(
    connector: Checkout,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    // Checkout 3DS is N=0 legs: POST /payments (3ds.enabled) returns the redirect and charges;
    // the browser return is read by PSync, so the three authentication markers stay unimplemented.
    not_implemented: [
        IncrementalAuthorization,
        ServerSessionAuthenticationToken,
        ServerAuthenticationToken,
        CreateConnectorCustomer,
        GetConnectorCustomer,
        CreateOrder,
        PreAuthenticate,
        Authenticate,
        PostAuthenticate,
        ClientAuthenticationToken,
    ],
    not_supported: [
        VoidPostRefund,
        MandateRevoke,
        VoidPC,
    ],
);
