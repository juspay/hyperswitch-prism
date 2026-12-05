//! Kgp — Omise credit-card connector.
//!
//! Two hosts, two keys, form-urlencoded:
//!   - `vault.omise.co` + public key  → `POST /tokens`
//!   - `api.omise.co`   + secret key  → charges / capture / reverse / refunds
//!
//! Wire protocol: `grace/rulesbook/codegen/references/kgp/technical_specification.md`.

#[cfg(test)]
mod test;
pub mod transformers;

use std::fmt::Debug;

use base64::Engine;
use common_enums::{AttemptStatus, CurrencyUnit, RefundStatus};
use common_utils::types::MinorUnit;
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    crypto::SignMessage,
    errors::CustomResult,
    events,
    ext_traits::ByteSliceExt,
};
use domain_types::{
    connector_flow::{Authorize, Capture, PSync, PaymentMethodToken, RSync, Refund, Void},
    connector_types::{
        ConnectorWebhookSecrets, EventContext, EventType, PaymentFlowData,
        PaymentMethodTokenResponse, PaymentMethodTokenizationData, PaymentVoidData,
        PaymentsAuthorizeData, PaymentsCaptureData, PaymentsResponseData, PaymentsSyncData,
        RedirectDetailsResponse, RefundFlowData, RefundSyncData, RefundWebhookDetailsResponse,
        RefundsData, RefundsResponseData, RequestDetails, ResponseId, WebhookDetailsResponse,
        WebhookResourceReference,
    },
    errors::{self, IntegrationError},
    payment_method_data::PaymentMethodDataTypes,
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_response_types::Response,
    types::Connectors,
};
use error_stack::ResultExt;
use hyperswitch_masking::{Mask, Maskable, PeekInterface};
use interfaces::{
    api::ConnectorCommon, connector_integration_v2::ConnectorIntegrationV2, connector_types,
    decode::BodyDecoding,
};
use serde::Serialize;
use transformers::{
    self as kgp, KgpAuthorizeResponse, KgpCaptureRequest, KgpCaptureResponse, KgpPaymentsRequest,
    KgpRefundRequest, KgpRefundResponse, KgpRefundSyncResponse, KgpSyncResponse, KgpToken,
    KgpTokenRequest, KgpVoidRequest, KgpVoidResponse,
};

use crate::{connectors::macros, types::ResponseRouterData, with_error_response_body};

pub(crate) mod headers {
    pub(crate) const CONTENT_TYPE: &str = "Content-Type";
    pub(crate) const AUTHORIZATION: &str = "Authorization";
    pub(crate) const OMISE_SIGNATURE: &str = "Omise-Signature";
    pub(crate) const OMISE_SIGNATURE_TIMESTAMP: &str = "Omise-Signature-Timestamp";
}

const WEBHOOK_TIMESTAMP_TOLERANCE_SECS: u64 = 5 * 60;

pub const BASE64_ENGINE: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

// ============================================================================
// FOUNDATION SETUP — create_all_prerequisites!
// ============================================================================

macros::create_all_prerequisites!(
    connector_name: Kgp,
    generic_type: T,
    api: [
        (
            flow: PaymentMethodToken,
            request_body: KgpTokenRequest<T>,
            response_body: KgpToken,
            router_data: RouterDataV2<PaymentMethodToken, PaymentFlowData, PaymentMethodTokenizationData<T>, PaymentMethodTokenResponse>,
        ),
        (
            flow: Authorize,
            request_body: KgpPaymentsRequest,
            response_body: KgpAuthorizeResponse,
            router_data: RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ),
        (
            flow: PSync,
            response_body: KgpSyncResponse,
            router_data: RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ),
        (
            flow: Capture,
            request_body: KgpCaptureRequest,
            response_body: KgpCaptureResponse,
            router_data: RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
        ),
        (
            flow: Void,
            request_body: KgpVoidRequest,
            response_body: KgpVoidResponse,
            router_data: RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
        ),
        (
            flow: Refund,
            request_body: KgpRefundRequest,
            response_body: KgpRefundResponse,
            router_data: RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ),
        (
            flow: RSync,
            response_body: KgpRefundSyncResponse,
            router_data: RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
        )
    ],
    amount_converters: [
        amount_converter: MinorUnit
    ],
    member_functions: {
        /// Basic auth with the Omise **secret** key (api.omise.co).
        pub fn build_headers<F, FCD, Req, Res>(
            &self,
            req: &RouterDataV2<F, FCD, Req, Res>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError>
        where
            Self: ConnectorIntegrationV2<F, FCD, Req, Res>,
        {
            let mut header = vec![(
                headers::CONTENT_TYPE.to_string(),
                self.get_content_type().to_string().into(),
            )];
            let mut auth = self
                .get_auth_header(&req.connector_config)
                .change_context(IntegrationError::FailedToObtainAuthType {
                    context: errors::IntegrationErrorContext {
                        suggested_action: Some(
                            "Configure the KGP api_key with the Omise secret key.".to_string(),
                        ),
                        doc_url: Some("https://docs.omise.co/api-authentication".to_string()),
                        additional_context: Some(
                            "KGP payment APIs authenticate with HTTP Basic using the secret key."
                                .to_string(),
                        ),
                    },
                })?;
            header.append(&mut auth);
            Ok(header)
        }

        /// Basic auth with the Omise **public** key (vault.omise.co tokens).
        pub fn build_vault_headers<F, FCD, Req, Res>(
            &self,
            req: &RouterDataV2<F, FCD, Req, Res>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError>
        where
            Self: ConnectorIntegrationV2<F, FCD, Req, Res>,
        {
            let auth = kgp::KgpAuthType::try_from(&req.connector_config).change_context(
                IntegrationError::FailedToObtainAuthType {
                    context: errors::IntegrationErrorContext {
                        suggested_action: Some(
                            "Configure KGP with both api_key and public_key credentials."
                                .to_string(),
                        ),
                        doc_url: Some("https://docs.omise.co/api-authentication".to_string()),
                        additional_context: Some(
                            "KGP tokenization uses the Omise public key against the vault host."
                                .to_string(),
                        ),
                    },
                },
            )?;
            let public_key = auth.public_key.ok_or_else(|| {
                IntegrationError::FailedToObtainAuthType {
                    context: errors::IntegrationErrorContext {
                        suggested_action: Some(
                            "Add the Omise public key to the KGP connector configuration."
                                .to_string(),
                        ),
                        doc_url: Some("https://docs.omise.co/api-authentication".to_string()),
                        additional_context: Some(
                            "public_key is required for POST /tokens on the Omise vault host."
                                .to_string(),
                        ),
                    },
                }
            })?;
            let encoded = BASE64_ENGINE.encode(format!("{}:", public_key.peek()));
            Ok(vec![
                (
                    headers::CONTENT_TYPE.to_string(),
                    self.get_content_type().to_string().into(),
                ),
                (
                    headers::AUTHORIZATION.to_string(),
                    format!("Basic {encoded}").into_masked(),
                ),
            ])
        }

        pub fn connector_base_url_payments<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, PaymentFlowData, Req, Res>,
        ) -> &'a str {
            &req.resource_common_data.connectors.kgp.base_url
        }

        pub fn connector_base_url<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, RefundFlowData, Req, Res>,
        ) -> &'a str {
            &req.resource_common_data.connectors.kgp.base_url
        }

        /// vault.omise.co — tokenization host.
        pub fn connector_base_url_vault<F, Req, Res>(
            &self,
            req: &RouterDataV2<F, PaymentFlowData, Req, Res>,
        ) -> CustomResult<String, IntegrationError> {
            req.resource_common_data
                .connectors
                .kgp
                .secondary_base_url
                .clone()
                .ok_or_else(|| IntegrationError::FailedToObtainIntegrationUrl {
                    context: errors::IntegrationErrorContext {
                        suggested_action: Some(
                            "Configure kgp.secondary_base_url with the Omise vault API URL."
                                .to_string(),
                        ),
                        doc_url: Some("https://docs.omise.co/tokens-api".to_string()),
                        additional_context: Some(
                            "KGP card tokenization requires a separately configured vault host."
                                .to_string(),
                        ),
                    },
                }.into())
        }
    }
);

// ============================================================================
// CONNECTOR COMMON
// ============================================================================

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> ConnectorCommon
    for Kgp<T>
{
    fn id(&self) -> &'static str {
        "kgp"
    }

    // Omise amounts are integer minor units on the wire.
    fn get_currency_unit(&self) -> CurrencyUnit {
        CurrencyUnit::Minor
    }

    // Omise speaks form-urlencoded, not JSON.
    fn common_get_content_type(&self) -> &'static str {
        "application/x-www-form-urlencoded"
    }

    fn base_url<'a>(&self, connectors: &'a Connectors) -> &'a str {
        &connectors.kgp.base_url
    }

    fn get_auth_header(
        &self,
        auth_type: &ConnectorSpecificConfig,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
        let context = errors::IntegrationErrorContext {
            suggested_action: Some(
                "Configure KGP with an Omise secret key in api_key and a public key in public_key."
                    .to_string(),
            ),
            doc_url: Some("https://docs.omise.co/api-authentication".to_string()),
            additional_context: Some(
                "KGP charge, capture, void, and refund requests use the secret key for HTTP \
                 Basic authentication."
                    .to_string(),
            ),
        };
        let auth = kgp::KgpAuthType::try_from(auth_type)
            .change_context(IntegrationError::FailedToObtainAuthType { context })?;
        // HTTP Basic with empty password: base64("<secret_key>:")
        let encoded = BASE64_ENGINE.encode(format!("{}:", auth.secret_key.peek()));
        Ok(vec![(
            headers::AUTHORIZATION.to_string(),
            format!("Basic {encoded}").into_masked(),
        )])
    }

    fn build_error_response(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        _connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, errors::ConnectorError> {
        let response: kgp::KgpErrorResponse = res
            .response
            .parse_struct("KgpErrorResponse")
            .change_context(crate::utils::response_deserialization_fail(
                res.status_code,
                "kgp: error body did not match the documented error shape",
            ))?;

        with_error_response_body!(event_builder, response);

        // Omise error codes are request-level (invalid_charge, etc.), not
        // terminal payment declines — leave attempt_status as None so the
        // router does not freeze a live payment as Failure on a PSync 4xx.
        let attempt_status: Option<FlowStatus> = None;

        Ok(ErrorResponse {
            status_code: res.status_code,
            code: response
                .code
                .clone()
                .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
            message: response
                .message
                .clone()
                .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
            reason: response.message.clone(),
            attempt_status,
            typed_connector_response: macros::serialize_typed_connector_payload(
                &response,
                "typed_connector_response",
            ),
            ..Default::default()
        })
    }
}

// ============================================================================
// BASE (NON-FLOW) TRAIT IMPLEMENTATIONS
// ============================================================================

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> BodyDecoding
    for Kgp<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ConnectorServiceTrait<T> for Kgp<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ValidationTrait for Kgp<T>
{
    fn should_create_connector_customer(&self) -> bool {
        false
    }

    fn should_do_payment_method_token(
        &self,
        payment_method: common_enums::PaymentMethod,
        payment_method_type: Option<common_enums::PaymentMethodType>,
        _is_wallet_decrypted_network_token: bool,
        _payment_method_data: Option<
            &domain_types::payment_method_data::PaymentMethodData<
                domain_types::payment_method_data::DefaultPCIHolder,
            >,
        >,
    ) -> bool {
        payment_method == common_enums::PaymentMethod::Card
            && payment_method_type == Some(common_enums::PaymentMethodType::Card)
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::webhooks::IncomingWebhook for Kgp<T>
{
    fn verify_webhook_source(
        &self,
        request: RequestDetails,
        connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
    ) -> Result<bool, error_stack::Report<errors::WebhookError>> {
        let secrets = connector_webhook_secret.ok_or_else(|| {
            error_stack::report!(errors::WebhookError::WebhookVerificationSecretNotFound)
        })?;

        // Header lookup is case-insensitive — HashMap key casing varies by
        // caller (same approach as grabpay's get_webhook_header).
        let signatures = request
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(headers::OMISE_SIGNATURE))
            .map(|(_, value)| value.peek().as_str())
            .and_then(kgp::parse_kgp_signatures)
            .ok_or_else(|| error_stack::report!(errors::WebhookError::WebhookSignatureNotFound))?;

        let timestamp = request
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(headers::OMISE_SIGNATURE_TIMESTAMP))
            .map(|(_, value)| value.peek().as_str())
            .ok_or_else(|| error_stack::report!(errors::WebhookError::WebhookSignatureNotFound))?;
        let timestamp_secs = timestamp
            .parse::<i64>()
            .change_context(errors::WebhookError::WebhookSourceVerificationFailed)?;
        let now_secs = common_utils::date_time::now_unix_timestamp();
        if now_secs.abs_diff(timestamp_secs) > WEBHOOK_TIMESTAMP_TOLERANCE_SECS {
            return Ok(false);
        }

        // Omise signs "{timestamp}.{raw body}" with HMAC-SHA256, hex-encoded.
        let message = format!(
            "{}.{}",
            timestamp,
            String::from_utf8_lossy(request.body.peek())
        )
        .into_bytes();

        let decoded_secret = BASE64_ENGINE
            .decode(secrets.secret.peek())
            .change_context(errors::WebhookError::WebhookVerificationSecretInvalid)?;
        let signed = common_utils::crypto::HmacSha256
            .sign_message(&decoded_secret, &message)
            .change_context(errors::WebhookError::WebhookSourceVerificationFailed)?;

        Ok(signatures
            .iter()
            .any(|signature| common_utils::crypto::constant_time_equal(&signed, signature)))
    }

    fn get_event_type(
        &self,
        request: RequestDetails,
    ) -> Result<EventType, error_stack::Report<errors::WebhookError>> {
        let event: kgp::KgpWebhookEvent = serde_json::from_slice(request.body.peek())
            .change_context(errors::WebhookError::WebhookBodyDecodingFailed)?;

        let key = event.key.unwrap_or_default();
        let status = event.data.as_ref().and_then(|data| data.status.as_ref());

        // Omise keys: charge.create | charge.complete | charge.capture |
        // charge.expire | charge.fail | refund.create | refund.close | refund.fail.
        if key.starts_with("charge.create") || key.starts_with("charge.complete") {
            match status {
                Some(kgp::KgpWebhookStatus::Successful) => Ok(EventType::PaymentIntentSuccess),
                Some(kgp::KgpWebhookStatus::Failed | kgp::KgpWebhookStatus::Expired) => {
                    Ok(EventType::PaymentIntentFailure)
                }
                Some(kgp::KgpWebhookStatus::Reversed) => Ok(EventType::PaymentIntentCancelled),
                Some(
                    kgp::KgpWebhookStatus::Closed
                    | kgp::KgpWebhookStatus::Pending
                    | kgp::KgpWebhookStatus::Unknown(_),
                )
                | None => Ok(EventType::PaymentIntentProcessing),
            }
        } else if key.starts_with("charge.capture") {
            Ok(EventType::PaymentIntentCaptureSuccess)
        } else if key.starts_with("charge.expire") {
            Ok(EventType::PaymentIntentExpired)
        } else if key.starts_with("charge.fail") {
            Ok(EventType::PaymentIntentFailure)
        } else if key.starts_with("refund.create") {
            Ok(EventType::RefundProcessing)
        } else if key.starts_with("refund.close") {
            Ok(EventType::RefundSuccess)
        } else if key.starts_with("refund.fail") {
            Ok(EventType::RefundFailure)
        } else {
            Ok(EventType::IncomingWebhookEventUnspecified)
        }
    }

    fn get_webhook_event_reference(
        &self,
        request: RequestDetails,
    ) -> Result<Option<WebhookResourceReference>, error_stack::Report<errors::WebhookError>> {
        let event: kgp::KgpWebhookEvent = serde_json::from_slice(request.body.peek())
            .change_context(errors::WebhookError::WebhookBodyDecodingFailed)?;
        Ok(kgp::kgp_webhook_reference(&event))
    }

    fn process_payment_webhook(
        &self,
        request: RequestDetails,
        _connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
        _event_context: Option<EventContext>,
    ) -> Result<WebhookDetailsResponse, error_stack::Report<errors::WebhookError>> {
        let event: kgp::KgpWebhookEvent = serde_json::from_slice(&request.body)
            .change_context(errors::WebhookError::WebhookBodyDecodingFailed)?;
        let data = event
            .data
            .ok_or_else(|| error_stack::report!(errors::WebhookError::WebhookBodyDecodingFailed))?;
        let status = match data.status {
            Some(kgp::KgpWebhookStatus::Successful) if data.paid.unwrap_or(false) => {
                AttemptStatus::Charged
            }
            Some(kgp::KgpWebhookStatus::Successful) if data.authorized.unwrap_or(false) => {
                AttemptStatus::Authorized
            }
            Some(kgp::KgpWebhookStatus::Failed | kgp::KgpWebhookStatus::Expired) => {
                AttemptStatus::Failure
            }
            Some(kgp::KgpWebhookStatus::Reversed) => AttemptStatus::Voided,
            Some(
                kgp::KgpWebhookStatus::Successful
                | kgp::KgpWebhookStatus::Closed
                | kgp::KgpWebhookStatus::Pending
                | kgp::KgpWebhookStatus::Unknown(_),
            )
            | None => AttemptStatus::Pending,
        };
        let money = data
            .amount
            .zip(data.currency)
            .map(|(amount, currency)| {
                domain_types::utils::convert_back_amount_to_money_for_webhook(
                    &common_utils::types::MinorUnitForConnector,
                    amount,
                    currency,
                )
            })
            .transpose()?;
        let connector_transaction_id = data.id.clone();
        let connector_request_reference_id = data
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.get("txn_id").cloned());

        Ok(WebhookDetailsResponse {
            raw_connector_status: None,
            amount: money.clone(),
            resource_id: connector_transaction_id
                .clone()
                .map(ResponseId::ConnectorTransactionId),
            status,
            connector_response_reference_id: connector_transaction_id,
            connector_request_reference_id,
            mandate_reference: None,
            error_code: data.failure_code,
            error_message: data.failure_message,
            error_reason: None,
            raw_connector_response: Some(String::from_utf8_lossy(&request.body).into_owned()),
            status_code: 200,
            response_headers: None,
            captured_money: if status == AttemptStatus::Charged {
                money
            } else {
                None
            },
            network_txn_id: None,
            payment_method_update: None,
            sender_payment_instrument_id: None,
            connector_returned_payment_method_details: None,
        })
    }

    fn process_refund_webhook(
        &self,
        request: RequestDetails,
        _connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
    ) -> Result<RefundWebhookDetailsResponse, error_stack::Report<errors::WebhookError>> {
        let event: kgp::KgpWebhookEvent = serde_json::from_slice(&request.body)
            .change_context(errors::WebhookError::WebhookBodyDecodingFailed)?;
        let data = event
            .data
            .ok_or_else(|| error_stack::report!(errors::WebhookError::WebhookBodyDecodingFailed))?;
        let status = match data.status {
            Some(kgp::KgpWebhookStatus::Closed) => RefundStatus::Success,
            Some(kgp::KgpWebhookStatus::Failed) => RefundStatus::Failure,
            Some(
                kgp::KgpWebhookStatus::Successful
                | kgp::KgpWebhookStatus::Expired
                | kgp::KgpWebhookStatus::Reversed
                | kgp::KgpWebhookStatus::Pending
                | kgp::KgpWebhookStatus::Unknown(_),
            )
            | None => RefundStatus::Pending,
        };

        Ok(RefundWebhookDetailsResponse {
            raw_connector_status: None,
            connector_refund_id: data.id,
            merchant_transaction_id: data
                .metadata
                .as_ref()
                .and_then(|metadata| metadata.get("refund_id").cloned()),
            status,
            connector_response_reference_id: data.charge,
            error_code: data.failure_code,
            error_message: data.failure_message,
            raw_connector_response: Some(String::from_utf8_lossy(&request.body).into_owned()),
            status_code: 200,
            response_headers: None,
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::VerifyRedirectResponse for Kgp<T>
{
    fn decode_redirect_response_body(
        &self,
        request: &RequestDetails,
        _secrets: Option<interfaces::verification::ConnectorSourceVerificationSecrets>,
    ) -> CustomResult<Vec<u8>, IntegrationError> {
        // Omise returns the browser to return_uri without an encoded or signed body.
        Ok(request.body.peek().clone())
    }

    fn verify_redirect_response_source(
        &self,
        _request: &RequestDetails,
        _secrets: Option<interfaces::verification::ConnectorSourceVerificationSecrets>,
    ) -> CustomResult<bool, IntegrationError> {
        // The browser return is unsigned. Final payment state must be obtained from PSync.
        Ok(false)
    }

    fn process_redirect_response(
        &self,
        request: &RequestDetails,
        _connector_feature_data: Option<&hyperswitch_masking::Secret<String>>,
    ) -> CustomResult<RedirectDetailsResponse, IntegrationError> {
        // Omise does not guarantee a structured payload when it returns the browser to
        // `return_uri`. Preserve any callback body or query string for diagnostics; the charge
        // ID saved during authorization remains the authoritative PSync lookup key.
        let raw_connector_response = if request.body.peek().is_empty() {
            request
                .query_params
                .as_ref()
                .map(|query_params| query_params.peek().clone())
        } else {
            Some(String::from_utf8_lossy(request.body.peek()).into_owned())
        };
        Ok(RedirectDetailsResponse {
            resource_id: None,
            status: None,
            response_money: None,
            connector_response_reference_id: None,
            error_code: None,
            error_message: None,
            error_reason: None,
            raw_connector_response,
            connector_feature_data: None,
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::verification::SourceVerification for Kgp<T>
{
}

// ===== PAYOUT TRAIT IMPLEMENTATIONS =====
crate::connectors::macros::macro_connector_payout_implementation!(
    connector: Kgp,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize]
);

// ===== FLOW STATUS IMPLEMENTATIONS =====
// The implemented flows (PaymentMethodToken, Authorize, PSync, Capture, Void,
// Refund, RSync) are removed from
// `not_implemented` below and have real `macro_connector_implementation!` blocks.
// Everything else stays stubbed.
crate::connectors::macros::macro_connector_flow_status_impls!(
    connector: Kgp,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    not_implemented: [
        Accept,
        ClientAuthenticationToken,
        CreateConnectorCustomer,
        DefendDispute,
        GetConnectorCustomer,
        MandateRevoke,
        Authenticate,
        IncrementalAuthorization,
        CreateOrder,
        PostAuthenticate,
        PreAuthenticate,
        RepeatPayment,
        VoidPC,
        VoidPostRefund,
        ServerAuthenticationToken,
        ServerSessionAuthenticationToken,
        SetupMandate,
        SubmitEvidence
    ],
    not_supported: [
        // Omise has no native incremental-auth / mandate / dispute defend surface
        // in this connector scope.
    ],
);

// ============================================================================
// FLOW IMPLEMENTATIONS
// ============================================================================

// ----- PaymentMethodToken: POST {vault}/tokens (public key) -----
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentTokenV2<T> for Kgp<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Kgp,
    curl_request: FormUrlEncoded(KgpTokenRequest),
    curl_response: KgpToken,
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
            self.build_vault_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<PaymentMethodToken, PaymentFlowData, PaymentMethodTokenizationData<T>, PaymentMethodTokenResponse>,
        ) -> CustomResult<String, IntegrationError> {
            Ok(format!("{}tokens", self.connector_base_url_vault(req)?))
        }
    }
);

// ----- Authorize: POST {api}/charges -----
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentAuthorizeV2<T> for Kgp<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Kgp,
    curl_request: FormUrlEncoded(KgpPaymentsRequest),
    curl_response: KgpAuthorizeResponse,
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
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            Ok(format!("{}charges", self.connector_base_url_payments(req)))
        }
    }
);

// ----- PSync: GET {api}/charges/{id} -----
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentSyncV2 for Kgp<T>
{
    fn validate_psync_reference_id(
        &self,
        data: &PaymentsSyncData,
        _payment_flow_data: &PaymentFlowData,
    ) -> CustomResult<(), IntegrationError> {
        connector_types::validate_psync_connector_transaction_id(data)
    }
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Kgp,
    curl_response: KgpSyncResponse,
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
            // Pre-Flight Gate §15: never re-derive a lookup key we could have
            // read. A missing connector_transaction_id carrier is a hard
            // MissingRequiredField, not a default / unwrap_or.
            let connector_payment_id = req.request.get_connector_transaction_id()?;
            Ok(format!(
                "{}charges/{connector_payment_id}",
                self.connector_base_url_payments(req)
            ))
        }
    }
);

// ----- Capture: POST {api}/charges/{id}/capture -----
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentCapture for Kgp<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Kgp,
    curl_request: FormUrlEncoded(KgpCaptureRequest),
    curl_response: KgpCaptureResponse,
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
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            let id = req.request.get_connector_transaction_id()?;
            Ok(format!(
                "{}charges/{id}/capture",
                self.connector_base_url_payments(req)
            ))
        }
    }
);

// ----- Void: POST {api}/charges/{id}/reverse (uncaptured only) -----
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentVoidV2 for Kgp<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Kgp,
    curl_request: FormUrlEncoded(KgpVoidRequest),
    curl_response: KgpVoidResponse,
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
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            let id = req.request.connector_transaction_id.clone();
            Ok(format!(
                "{}charges/{id}/reverse",
                self.connector_base_url_payments(req)
            ))
        }
    }
);

// ----- Refund: POST {api}/charges/{id}/refunds -----
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RefundV2 for Kgp<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Kgp,
    curl_request: FormUrlEncoded(KgpRefundRequest),
    curl_response: KgpRefundResponse,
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
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            let id = req.request.connector_transaction_id.clone();
            Ok(format!(
                "{}charges/{id}/refunds",
                self.connector_base_url(req)
            ))
        }
    }
);

// ----- RSync: GET {api}/charges/{charge_id}/refunds/{refund_id} -----
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RefundSyncV2 for Kgp<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Kgp,
    curl_response: KgpRefundSyncResponse,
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
            // Nested refund resource. Flat GET {api}/refunds/{id} 404s on Omise.
            Ok(format!(
                "{}charges/{}/refunds/{}",
                self.connector_base_url(req),
                req.request.connector_transaction_id,
                req.request.connector_refund_id,
            ))
        }
    }
);
