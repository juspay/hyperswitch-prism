pub mod transformers;
use super::macros;
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    crypto::{self, VerifySignature},
    errors::CustomResult,
    events,
    ext_traits::{ByteSliceExt, BytesExt},
    request::Method,
    types::StringMajorUnit,
};
use domain_types::router_data::ConnectorSpecificConfig;
use std::fmt::Debug;
pub const BASE64_ENGINE: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;
pub const BASE64_URL_SAFE_NO_PAD_ENGINE: base64::engine::GeneralPurpose =
    base64::engine::general_purpose::URL_SAFE_NO_PAD;
const UNAUTHORIZED_STATUS_CODE: u16 = 401;

use domain_types::{
    connector_flow::{
        Authenticate, Authorize, Capture, ClientAuthenticationToken, IncrementalAuthorization,
        MandateRevoke, PSync, PostAuthenticate, PreAuthenticate, RSync, Refund, RepeatPayment,
        SetupMandate, Void, VoidPC,
    },
    connector_types::{
        ClientAuthenticationTokenRequestData, ConnectorWebhookSecrets, EventContext, EventType,
        MandateRevokeRequestData, MandateRevokeResponseData, PaymentFlowData, PaymentVoidData,
        PaymentWebhookReference, PaymentsAuthenticateData, PaymentsAuthorizeData,
        PaymentsCancelPostCaptureData, PaymentsCaptureData, PaymentsIncrementalAuthorizationData,
        PaymentsPostAuthenticateData, PaymentsPreAuthenticateData, PaymentsResponseData,
        PaymentsSyncData, RefundFlowData, RefundSyncData, RefundWebhookDetailsResponse,
        RefundWebhookReference, RefundsData, RefundsResponseData, RepeatPaymentData,
        RequestDetails, ResponseId, SetupMandateRequestData, WebhookDetailsResponse,
        WebhookResourceReference,
    },
    errors::WebhookError,
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    payment_method_data::PaymentMethodDataTypes,
    router_data::{ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_response_types::Response,
    types::{Connectors, HasConnectors},
};

use base64::Engine;
use error_stack::{Report, ResultExt};
use ring::{digest, hmac};
use serde::Serialize;
use time::OffsetDateTime;

use hyperswitch_masking::{ExposeInterface, Mask, Maskable, PeekInterface};

use interfaces::{
    api::ConnectorCommon, connector_integration_v2::ConnectorIntegrationV2, connector_types,
    decode::BodyDecoding, verification::SourceVerification,
};

use crate::finalize_connector_response;
use crate::types::ResponseRouterData;
use domain_types::errors::ConnectorError;
use domain_types::errors::IntegrationError;
use transformers::{
    self as bankofamerica, BankOfAmericaAuthEnrollmentRequest, BankOfAmericaAuthSetupRequest,
    BankOfAmericaAuthSetupResponse, BankOfAmericaAuthType, BankOfAmericaAuthValidateRequest,
    BankOfAmericaAuthenticateResponse, BankOfAmericaPaymentsResponseForSetupMandate,
    BankOfAmericaPaymentsResponseForVoid, BankOfAmericaPaymentsResponseForVoidPC,
    BankOfAmericaPostAuthenticateResponse, BankOfAmericaRefundRequestForRefund,
    BankOfAmericaRefundResponseForRefund, BankOfAmericaRsyncResponseForRSync,
    BankOfAmericaTransactionResponse, BankofamericaCaptureRequest, BankofamericaClientAuthRequest,
    BankofamericaClientAuthResponse, BankofamericaErrorResponse,
    BankofamericaPaymentsIncrementalAuthorizationRequest,
    BankofamericaPaymentsIncrementalAuthorizationResponse, BankofamericaPaymentsRequest,
    BankofamericaPaymentsRequestForSetupMandate, BankofamericaPaymentsResponse,
    BankofamericaPaymentsResponse as BankofamericaRepeatPaymentResponse,
    BankofamericaPaymentsResponseForCapture, BankofamericaRepeatPaymentRequest,
    BankofamericaVoidPCRequestForVoidPC, BankofamericaVoidRequestForVoid,
};

pub(crate) mod headers {
    pub(crate) const CONTENT_TYPE: &str = "Content-Type";
    pub(crate) const ACCEPT: &str = "Accept";
    pub(crate) const CONNECTOR_UNAUTHORIZED_ERROR: &str = "Authentication Error from the connector";
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentAuthorizeV2<T> for Bankofamerica<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentSyncV2 for Bankofamerica<T>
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
    connector_types::PaymentVoidV2 for Bankofamerica<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RefundSyncV2 for Bankofamerica<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RefundV2 for Bankofamerica<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentCapture for Bankofamerica<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ValidationTrait for Bankofamerica<T>
{
    fn next_authentication_step(
        &self,
        auth_type: common_enums::AuthenticationType,
        payment_method: common_enums::PaymentMethod,
        redirect_state: connector_types::RedirectState,
        completed_step: Option<connector_types::AuthenticationStep>,
        _payment_method_data: Option<
            &domain_types::payment_method_data::PaymentMethodData<
                domain_types::payment_method_data::DefaultPCIHolder,
            >,
        >,
        _authentication_data: Option<&domain_types::router_request_types::AuthenticationData>,
    ) -> connector_types::AuthenticationStep {
        use connector_types::{AuthenticationStep, RedirectState};
        if auth_type == common_enums::AuthenticationType::ThreeDs
            && payment_method == common_enums::PaymentMethod::Card
        {
            match (redirect_state, completed_step) {
                (RedirectState::InitialRequest, _) => AuthenticationStep::PreAuthenticate,

                (RedirectState::RedirectWithParams, None) => AuthenticationStep::Authenticate,

                (RedirectState::RedirectWithParams, Some(AuthenticationStep::Authenticate)) => {
                    AuthenticationStep::Authorize
                }

                (RedirectState::RedirectWithoutParams, None) => {
                    AuthenticationStep::PostAuthenticate
                }

                (
                    RedirectState::RedirectWithoutParams,
                    Some(AuthenticationStep::PostAuthenticate),
                ) => AuthenticationStep::Authorize,

                _ => AuthenticationStep::Authorize,
            }
        } else {
            AuthenticationStep::Authorize
        }
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::SetupMandateV2<T> for Bankofamerica<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RepeatPaymentV2<T> for Bankofamerica<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentIncrementalAuthorization for Bankofamerica<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::MandateRevokeV2 for Bankofamerica<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ClientAuthentication for Bankofamerica<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentPreAuthenticateV2<T> for Bankofamerica<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentAuthenticateV2<T> for Bankofamerica<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentPostAuthenticateV2<T> for Bankofamerica<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::webhooks::IncomingWebhook for Bankofamerica<T>
{
    fn get_webhook_source_verification_signature(
        &self,
        request: &RequestDetails,
        _connector_webhook_secret: &ConnectorWebhookSecrets,
    ) -> Result<Vec<u8>, Report<WebhookError>> {
        let signature = get_bankofamerica_webhook_signature(request)?;

        BASE64_ENGINE
            .decode(signature.signature)
            .change_context(WebhookError::WebhookSignatureNotFound)
            .attach_printable("Bank of America webhook: `sig` is not valid Base64")
    }

    fn get_webhook_source_verification_message(
        &self,
        request: &RequestDetails,
        _connector_webhook_secret: &ConnectorWebhookSecrets,
    ) -> Result<Vec<u8>, Report<WebhookError>> {
        let signature = get_bankofamerica_webhook_signature(request)?;

        let mut message = signature.timestamp.into_bytes();
        message.push(b'.');
        message.extend_from_slice(&request.body);
        Ok(message)
    }

    fn verify_webhook_source(
        &self,
        request: RequestDetails,
        connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
    ) -> Result<bool, Report<WebhookError>> {
        let connector_webhook_secret = connector_webhook_secret
            .ok_or_else(|| Report::new(WebhookError::WebhookVerificationSecretNotFound))?;

        let key = BASE64_ENGINE
            .decode(&connector_webhook_secret.secret)
            .change_context(WebhookError::WebhookVerificationSecretInvalid)
            .attach_printable("Bank of America webhook: the webhook secret is not valid Base64")?;
        if key.is_empty() {
            return Err(Report::new(WebhookError::WebhookVerificationSecretInvalid))
                .attach_printable("Bank of America webhook: the webhook secret is empty");
        }

        let signature =
            self.get_webhook_source_verification_signature(&request, &connector_webhook_secret)?;
        let message =
            self.get_webhook_source_verification_message(&request, &connector_webhook_secret)?;

        crypto::HmacSha256
            .verify_signature(&key, &signature, &message)
            .change_context(WebhookError::WebhookSourceVerificationFailed)
    }

    fn get_event_type(&self, request: RequestDetails) -> Result<EventType, Report<WebhookError>> {
        let body = parse_bankofamerica_webhook_body(&request)?;

        EventType::try_from(body.event_type)
    }

    fn get_webhook_event_reference(
        &self,
        request: RequestDetails,
    ) -> Result<Option<WebhookResourceReference>, Report<WebhookError>> {
        let body = parse_bankofamerica_webhook_body(&request)?;
        let merchant_reference_id = body.merchant_reference_id();

        if body.event_type.is_payment_event() {
            Ok(Some(WebhookResourceReference::Payment(
                PaymentWebhookReference {
                    connector_transaction_id: Some(body.object_reference_id()?),
                    merchant_transaction_id: merchant_reference_id,
                    connector_preprocessing_id: None,
                },
            )))
        } else if body.event_type.refund_status().is_some() {
            Ok(Some(WebhookResourceReference::Refund(
                RefundWebhookReference {
                    connector_refund_id: Some(body.object_reference_id()?),
                    merchant_refund_id: merchant_reference_id,
                    connector_transaction_id: None,
                    merchant_transaction_id: None,
                },
            )))
        } else {
            Err(Report::new(WebhookError::WebhookEventTypeNotFound))
                .attach_printable("Bank of America webhook: unsupported eventType")
        }
    }

    fn process_payment_webhook(
        &self,
        request: RequestDetails,
        _connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
        event_context: Option<EventContext>,
    ) -> Result<WebhookDetailsResponse, Report<WebhookError>> {
        let body = parse_bankofamerica_webhook_body(&request)?;

        let status = body
            .event_type
            .payment_status(event_context.as_ref())
            .attach_printable(
                "Bank of America webhook: an accepted authorization is ambiguous without the \
                 payment context: AUTOMATIC (or omitted) capture means the payment was Charged, \
                 MANUAL means Authorized.",
            )?
            .ok_or_else(|| Report::new(WebhookError::WebhookEventTypeNotFound))
            .attach_printable("Bank of America webhook: eventType is not a payment event")?;
        let connector_transaction_id = body.object_reference_id()?;

        Ok(WebhookDetailsResponse {
            raw_connector_status: None,
            amount: None,
            resource_id: Some(ResponseId::ConnectorTransactionId(connector_transaction_id)),
            status,
            connector_response_reference_id: None,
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

    fn process_refund_webhook(
        &self,
        request: RequestDetails,
        _connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
    ) -> Result<RefundWebhookDetailsResponse, Report<WebhookError>> {
        let body = parse_bankofamerica_webhook_body(&request)?;

        let status = body
            .event_type
            .refund_status()
            .ok_or_else(|| Report::new(WebhookError::WebhookEventTypeNotFound))
            .attach_printable("Bank of America webhook: eventType is not a refund event")?;
        let connector_refund_id = body.object_reference_id()?;

        Ok(RefundWebhookDetailsResponse {
            raw_connector_status: None,
            connector_refund_id: Some(connector_refund_id),
            merchant_transaction_id: None,
            status,
            connector_response_reference_id: None,
            error_code: None,
            error_message: None,
            raw_connector_response: Some(String::from_utf8_lossy(&request.body).into_owned()),
            status_code: 200,
            response_headers: None,
        })
    }
}

fn parse_bankofamerica_webhook_body(
    request: &RequestDetails,
) -> Result<bankofamerica::BankOfAmericaWebhookBody, Report<WebhookError>> {
    request
        .body
        .parse_struct("BankOfAmericaWebhookBody")
        .change_context(WebhookError::WebhookBodyDecodingFailed)
}

fn get_bankofamerica_webhook_signature(
    request: &RequestDetails,
) -> Result<bankofamerica::BankOfAmericaWebhookSignature, Report<WebhookError>> {
    let header = request
        .headers
        .iter()
        .find(|(name, _)| {
            name.eq_ignore_ascii_case(bankofamerica::BANK_OF_AMERICA_WEBHOOK_SIGNATURE_HEADER)
        })
        .map(|(_, value)| value.as_str())
        .ok_or_else(|| Report::new(WebhookError::WebhookSignatureNotFound))
        .attach_printable("Bank of America webhook: v-c-signature header is missing")?;

    bankofamerica::parse_bankofamerica_webhook_signature(header)
}

/// `true` when the response is the 404 the Bank of America transaction search
/// (TSS, the Cybersource platform) returns for a transaction that exists but is
/// not yet indexed. The search index lags transaction creation by a few
/// seconds, so a sync that lands inside that window must be reported as
/// `Pending` rather than as a terminal connector failure.
fn is_tss_transaction_not_found(res: &Response) -> bool {
    res.status_code == 404
        && serde_json::from_slice::<serde_json::Value>(&res.response)
            .ok()
            .and_then(|body| {
                body.get("message")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
            })
            .is_some_and(|message| message == "The requested resource does not exist")
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::VerifyRedirectResponse for Bankofamerica<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> SourceVerification
    for Bankofamerica<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> BodyDecoding
    for Bankofamerica<T>
{
}
macros::macro_connector_payout_implementation!(
    connector: Bankofamerica,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize]
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ConnectorServiceTrait<T> for Bankofamerica<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentVoidPostCaptureV2 for Bankofamerica<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> ConnectorCommon
    for Bankofamerica<T>
{
    fn id(&self) -> &'static str {
        "bankofamerica"
    }

    fn get_currency_unit(&self) -> common_enums::CurrencyUnit {
        common_enums::CurrencyUnit::Base
    }

    fn common_get_content_type(&self) -> &'static str {
        "application/json;charset=utf-8"
    }

    fn base_url<'a>(&self, connectors: &'a Connectors) -> &'a str {
        connectors.bankofamerica.base_url.as_ref()
    }

    fn build_error_response(
        &self,
        res: Response,
        _event_builder: Option<&mut events::Event>,
        _connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, ConnectorError> {
        let response: Result<
            BankofamericaErrorResponse,
            Report<common_utils::errors::ParsingError>,
        > = res.response.parse_struct("Bankofamerica ErrorResponse");

        let error_message = if res.status_code == UNAUTHORIZED_STATUS_CODE {
            headers::CONNECTOR_UNAUTHORIZED_ERROR.to_string()
        } else {
            NO_ERROR_MESSAGE.to_string()
        };
        match response {
            Ok(BankofamericaErrorResponse::StandardError(response)) => {
                let typed = macros::serialize_typed_connector_payload(
                    &response,
                    "typed_connector_response",
                );
                let (code, message, reason) = match response.error_information {
                    Some(ref error_info) => {
                        let detailed_error_info = error_info.details.as_ref().map(|details| {
                            details
                                .iter()
                                .map(|det| format!("{} : {}", det.field, det.reason))
                                .collect::<Vec<_>>()
                                .join(", ")
                        });
                        (
                            error_info.reason.clone(),
                            error_info.reason.clone(),
                            transformers::get_error_reason(
                                Some(error_info.message.clone()),
                                detailed_error_info,
                                None,
                            ),
                        )
                    }
                    None => {
                        let detailed_error_info = response.details.map(|details| {
                            details
                                .iter()
                                .map(|det| format!("{} : {}", det.field, det.reason))
                                .collect::<Vec<_>>()
                                .join(", ")
                        });
                        (
                            response
                                .reason
                                .clone()
                                .map_or(NO_ERROR_CODE.to_string(), |reason| reason.to_string()),
                            response
                                .reason
                                .map_or(error_message.to_string(), |reason| reason.to_string()),
                            transformers::get_error_reason(
                                response.message,
                                detailed_error_info,
                                None,
                            ),
                        )
                    }
                };

                Ok(ErrorResponse {
                    status_code: res.status_code,
                    code,
                    message,
                    reason,
                    attempt_status: None,
                    connector_transaction_id: None,
                    network_advice_code: None,
                    network_decline_code: None,
                    network_error_message: None,
                    typed_connector_response: typed,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                })
            }
            Ok(BankofamericaErrorResponse::AuthenticationError(response)) => {
                let typed = macros::serialize_typed_connector_payload(
                    &response,
                    "typed_connector_response",
                );
                Ok(ErrorResponse {
                    status_code: res.status_code,
                    code: NO_ERROR_CODE.to_string(),
                    message: response.response.rmsg.clone(),
                    reason: Some(response.response.rmsg),
                    attempt_status: None,
                    connector_transaction_id: None,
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
                domain_types::utils::handle_json_response_deserialization_failure(
                    res,
                    "bankofamerica",
                )
            }
        }
    }
}

macros::create_all_prerequisites!(
    connector_name: Bankofamerica,
    generic_type: T,
    api: [
        (
            flow: Authorize,
            request_body: BankofamericaPaymentsRequest<T>,
            response_body: BankofamericaPaymentsResponse,
            router_data: RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ),
        (
            flow: PreAuthenticate,
            request_body: BankOfAmericaAuthSetupRequest<T>,
            response_body: BankOfAmericaAuthSetupResponse,
            router_data: RouterDataV2<PreAuthenticate, PaymentFlowData, PaymentsPreAuthenticateData<T>, PaymentsResponseData>,
        ),
        (
            flow: Authenticate,
            request_body: BankOfAmericaAuthEnrollmentRequest<T>,
            response_body: BankOfAmericaAuthenticateResponse,
            router_data: RouterDataV2<Authenticate, PaymentFlowData, PaymentsAuthenticateData<T>, PaymentsResponseData>,
        ),
        (
            flow: PostAuthenticate,
            request_body: BankOfAmericaAuthValidateRequest<T>,
            response_body: BankOfAmericaPostAuthenticateResponse,
            router_data: RouterDataV2<PostAuthenticate, PaymentFlowData, PaymentsPostAuthenticateData<T>, PaymentsResponseData>,
        ),
        (
            flow: Capture,
            request_body: BankofamericaCaptureRequest,
            response_body: BankofamericaPaymentsResponseForCapture,
            router_data: RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
        ),
        (
            flow: PSync,
            response_body: BankOfAmericaTransactionResponse,
            router_data: RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ),
        (
            flow: SetupMandate,
            request_body: BankofamericaPaymentsRequestForSetupMandate<T>,
            response_body: BankOfAmericaPaymentsResponseForSetupMandate,
            router_data: RouterDataV2<SetupMandate, PaymentFlowData, SetupMandateRequestData<T>, PaymentsResponseData>,
        ),
        (
            flow: Void,
            request_body: BankofamericaVoidRequestForVoid,
            response_body: BankOfAmericaPaymentsResponseForVoid,
            router_data: RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
        ),
        (
            flow: VoidPC,
            request_body: BankofamericaVoidPCRequestForVoidPC,
            response_body: BankOfAmericaPaymentsResponseForVoidPC,
            router_data: RouterDataV2<VoidPC, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>,
        ),
        (
            flow: Refund,
            request_body: BankOfAmericaRefundRequestForRefund,
            response_body: BankOfAmericaRefundResponseForRefund,
            router_data: RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ),
        (
            flow: RSync,
            response_body: BankOfAmericaRsyncResponseForRSync,
            router_data: RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
        ),
        (
            flow: RepeatPayment,
            request_body: BankofamericaRepeatPaymentRequest,
            response_body: BankofamericaRepeatPaymentResponse,
            router_data: RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>,
        ),
        (
            flow: ClientAuthenticationToken,
            request_body: BankofamericaClientAuthRequest,
            response_body: BankofamericaClientAuthResponse,
            router_data: RouterDataV2<ClientAuthenticationToken, MerchantAuthenticationFlowData, ClientAuthenticationTokenRequestData, PaymentsResponseData>,
        ),
        (
            flow: IncrementalAuthorization,
            request_body: BankofamericaPaymentsIncrementalAuthorizationRequest,
            response_body: BankofamericaPaymentsIncrementalAuthorizationResponse,
            router_data: RouterDataV2<IncrementalAuthorization, PaymentFlowData, PaymentsIncrementalAuthorizationData, PaymentsResponseData>,
        )
    ],
    amount_converters: [
        amount_converter: StringMajorUnit
    ],
    member_functions: {
        pub fn build_headers<F, FCD, Req, Res>(
            &self,
            req: &RouterDataV2<F, FCD, Req, Res>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError>
        where
            Self: ConnectorIntegrationV2<F, FCD, Req, Res>,
            FCD: HasConnectors,
        {
        let date = common_utils::date_time::now().assume_utc();
        let bankofamerica_req = self.get_request_body(req)?;
        let auth = BankOfAmericaAuthType::try_from(&req.connector_config)?;
        let merchant_account = auth.merchant_account.clone();
        let base_url = self.base_url(req.resource_common_data.connectors());
        let bankofamerica_host =
            url::Url::parse(base_url).change_context(IntegrationError::RequestEncodingFailed { context: Default::default() })?;
        let host = bankofamerica_host
            .host_str()
            .ok_or(IntegrationError::RequestEncodingFailed { context: Default::default() })?;
        let url = self.get_url(req)?;
        let skip_len = base_url.len().saturating_sub(1);
        if url.len() <= skip_len {
            return Err(
                IntegrationError::InvalidDataFormat {
                    field_name: "url",
                    context: Default::default()
}
                .into(),
            );
        }
        let path: String = url.chars().skip(skip_len).collect();
        let sha256 = self.generate_digest(
            bankofamerica_req
                .map(|req| req.content.get_inner_value().expose())
                .unwrap_or_default()
                .as_bytes()
        );
        let http_method = self.get_http_method();
        let signature = self.generate_signature(
            auth,
            host.to_string(),
            path.as_str(),
            &sha256,
            date,
            http_method,
        )?;

        let mut headers = vec![
            (
                headers::CONTENT_TYPE.to_string(),
                self.get_content_type().to_string().into(),
            ),
            (
                headers::ACCEPT.to_string(),
                "application/hal+json;charset=utf-8".to_string().into(),
            ),
            (
                "v-c-merchant-id".to_string(),
                merchant_account.into_masked(),
            ),
            ("Date".to_string(), date.to_string().into()),
            ("Host".to_string(), host.to_string().into()),
            ("Signature".to_string(), signature.into_masked()),
        ];
        if matches!(http_method, Method::Post | Method::Put | Method::Patch) {
            headers.push((
                "Digest".to_string(),
                format!("SHA-256={sha256}").into_masked(),
            ));
        }
        Ok(headers)
        }

        pub fn connector_base_url_payments<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, PaymentFlowData, Req, Res>,
        ) -> &'a str {
            &req.resource_common_data.connectors.bankofamerica.base_url
        }

        pub fn connector_base_url_refunds<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, RefundFlowData, Req, Res>,
        ) -> &'a str {
            &req.resource_common_data.connectors.bankofamerica.base_url
        }

        pub fn connector_base_url_merchant_auth<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, MerchantAuthenticationFlowData, Req, Res>,
        ) -> &'a str {
            &req.resource_common_data.connectors.bankofamerica.base_url
        }

        pub fn generate_digest(&self, payload: &[u8]) -> String {
        let payload_digest = digest::digest(&digest::SHA256, payload);
        BASE64_ENGINE.encode(payload_digest)
    }

    pub fn generate_signature(
        &self,
        auth: BankOfAmericaAuthType,
        host: String,
        resource: &str,
        payload: &String,
        date: OffsetDateTime,
        http_method: Method,
    ) -> CustomResult<String, IntegrationError> {
        let BankOfAmericaAuthType {
            api_key,
            merchant_account,
            api_secret,
            ..
} = auth;
        let is_post_method = matches!(http_method, Method::Post);
        let is_patch_method = matches!(http_method, Method::Patch);
        let is_delete_method = matches!(http_method, Method::Delete);
        let digest_str = if is_post_method || is_patch_method {
            "digest "
        } else {
            ""
        };
        let headers = format!("host date (request-target) {digest_str}v-c-merchant-id");
        let request_target = if is_post_method {
            format!("(request-target): post {resource}\ndigest: SHA-256={payload}\n")
        } else if is_patch_method {
            format!("(request-target): patch {resource}\ndigest: SHA-256={payload}\n")
        } else if is_delete_method {
            format!("(request-target): delete {resource}\n")
        } else {
            format!("(request-target): get {resource}\n")
        };
        let signature_string = format!(
            "host: {host}\ndate: {date}\n{request_target}v-c-merchant-id: {}",
            merchant_account.peek()
        );
        let key_value = BASE64_ENGINE
            .decode(api_secret.expose())
            .change_context(IntegrationError::InvalidConnectorConfig {
                config: "connector_account_details.api_secret",
                context: Default::default()
            })?;
        let key = hmac::Key::new(hmac::HMAC_SHA256, &key_value);
        let signature_value =
            BASE64_ENGINE.encode(hmac::sign(&key, signature_string.as_bytes()).as_ref());
        let signature_header = format!(
            r#"keyid="{}", algorithm="HmacSHA256", headers="{headers}", signature="{signature_value}""#,
            api_key.peek()
        );

        Ok(signature_header)
    }

    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Bankofamerica,
    curl_request: Json(BankofamericaPaymentsRequest<T>),
    curl_response: BankofamericaPaymentsResponse,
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
        Ok(format!(
            "{}pts/v2/payments/",
            self.connector_base_url_payments(req)
        ))
    }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Bankofamerica,
    curl_request: Json(BankOfAmericaAuthSetupRequest<T>),
    curl_response: BankOfAmericaAuthSetupResponse,
    flow_name: PreAuthenticate,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsPreAuthenticateData<T>,
    flow_response: PaymentsResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<PreAuthenticate, PaymentFlowData, PaymentsPreAuthenticateData<T>, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<PreAuthenticate, PaymentFlowData, PaymentsPreAuthenticateData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            Ok(format!(
                "{}risk/v1/authentication-setups",
                self.connector_base_url_payments(req)
            ))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Bankofamerica,
    curl_request: Json(BankOfAmericaAuthEnrollmentRequest<T>),
    curl_response: BankOfAmericaAuthenticateResponse,
    flow_name: Authenticate,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsAuthenticateData<T>,
    flow_response: PaymentsResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<Authenticate, PaymentFlowData, PaymentsAuthenticateData<T>, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<Authenticate, PaymentFlowData, PaymentsAuthenticateData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            Ok(format!(
                "{}risk/v1/authentications",
                self.connector_base_url_payments(req)
            ))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Bankofamerica,
    curl_request: Json(BankOfAmericaAuthValidateRequest<T>),
    curl_response: BankOfAmericaPostAuthenticateResponse,
    flow_name: PostAuthenticate,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsPostAuthenticateData<T>,
    flow_response: PaymentsResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<PostAuthenticate, PaymentFlowData, PaymentsPostAuthenticateData<T>, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<PostAuthenticate, PaymentFlowData, PaymentsPostAuthenticateData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            Ok(format!(
                "{}risk/v1/authentication-results",
                self.connector_base_url_payments(req)
            ))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type],
    connector: Bankofamerica,
    curl_response: BankOfAmericaTransactionResponse,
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
        let connector_payment_id = req
            .request
            .connector_transaction_id
            .get_connector_transaction_id()
            .change_context(IntegrationError::MissingConnectorTransactionID { context: Default::default() })?;
        Ok(format!(
            "{}tss/v2/transactions/{connector_payment_id}",
            self.connector_base_url_payments(req)
        ))
    }

    fn get_error_response_v2(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, ConnectorError> {
        let tss_lag = is_tss_transaction_not_found(&res);
        let mut error = self.build_error_response(res, event_builder, connector_config)?;
        if tss_lag {
            error.attempt_status = Some(FlowStatus::Payment(common_enums::AttemptStatus::Pending));
        }
        Ok(error)
    }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Bankofamerica,
    curl_request: Json(BankofamericaCaptureRequest),
    curl_response: BankofamericaPaymentsResponseForCapture,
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
        let connector_payment_id = req
                .request
                .connector_transaction_id
                .get_connector_transaction_id()
                .change_context(IntegrationError::MissingConnectorTransactionID { context: Default::default() })?;
        Ok(format!(
            "{}pts/v2/payments/{connector_payment_id}/captures",
            self.connector_base_url_payments(req)
        ))
    }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Bankofamerica,
    curl_request: Json(BankofamericaVoidRequestForVoid),
    curl_response: BankOfAmericaPaymentsResponseForVoid,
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
        let connector_payment_id = &req.request.connector_transaction_id;
        if connector_payment_id.is_empty() {
            return Err(IntegrationError::MissingConnectorTransactionID { context: Default::default() }.into());
        }
        Ok(format!(
            "{}pts/v2/payments/{connector_payment_id}/reversals",
            self.connector_base_url_payments(req)
        ))
    }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Bankofamerica,
    curl_request: Json(BankofamericaVoidPCRequestForVoidPC),
    curl_response: BankOfAmericaPaymentsResponseForVoidPC,
    flow_name: VoidPC,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsCancelPostCaptureData,
    flow_response: PaymentsResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
        &self,
        req: &RouterDataV2<VoidPC, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
        self.build_headers(req)
    }

    fn get_url(
        &self,
        req: &RouterDataV2<VoidPC, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>,
    ) -> CustomResult<String, IntegrationError> {
        let capture_id = &req.request.connector_transaction_id;
        if capture_id.is_empty() {
            return Err(IntegrationError::MissingConnectorTransactionID { context: Default::default() }.into());
        }
        Ok(format!(
            "{}pts/v2/captures/{capture_id}/voids",
            self.connector_base_url_payments(req)
        ))
    }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Bankofamerica,
    curl_request: Json(BankofamericaPaymentsRequestForSetupMandate<T>),
    curl_response: BankOfAmericaPaymentsResponseForSetupMandate,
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
        self.build_headers(req)
    }

    fn get_url(
        &self,
        _req: &RouterDataV2<SetupMandate, PaymentFlowData, SetupMandateRequestData<T>, PaymentsResponseData>,
    ) -> CustomResult<String, IntegrationError> {
        Ok(format!(
            "{}pts/v2/payments/",
            self.connector_base_url_payments(_req)
        ))
    }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Bankofamerica,
    curl_request: Json(BankOfAmericaRefundRequestForRefund),
    curl_response: BankOfAmericaRefundResponseForRefund,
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
        let connector_payment_id = &req.request.connector_transaction_id;
        if connector_payment_id.is_empty() {
            return Err(IntegrationError::MissingConnectorTransactionID { context: Default::default() }.into());
        }
        Ok(format!(
            "{}pts/v2/payments/{connector_payment_id}/refunds",
            self.connector_base_url_refunds(req)
        ))
    }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type],
    connector: Bankofamerica,
    curl_response: BankOfAmericaRsyncResponseForRSync,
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
        let refund_id = req.request.connector_refund_id.clone();
        Ok(format!(
            "{}tss/v2/transactions/{refund_id}",
            self.connector_base_url_refunds(req)
        ))
    }

    fn get_error_response_v2(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, ConnectorError> {
        let tss_lag = is_tss_transaction_not_found(&res);
        let mut error = self.build_error_response(res, event_builder, connector_config)?;
        if tss_lag {
            error.attempt_status = Some(FlowStatus::Refund(common_enums::RefundStatus::Pending));
        }
        Ok(error)
    }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Bankofamerica,
    curl_request: Json(BankofamericaRepeatPaymentRequest),
    curl_response: BankofamericaRepeatPaymentResponse,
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
            self.build_headers(req)
        }

        fn get_url(
            &self,
            req: &RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            Ok(format!(
                "{}pts/v2/payments/",
                self.connector_base_url_payments(req)
            ))
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Bankofamerica,
    curl_request: Json(BankofamericaPaymentsIncrementalAuthorizationRequest),
    curl_response: BankofamericaPaymentsIncrementalAuthorizationResponse,
    flow_name: IncrementalAuthorization,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsIncrementalAuthorizationData,
    flow_response: PaymentsResponseData,
    http_method: Patch,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<IncrementalAuthorization, PaymentFlowData, PaymentsIncrementalAuthorizationData, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<IncrementalAuthorization, PaymentFlowData, PaymentsIncrementalAuthorizationData, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            let connector_payment_id = req
                .request
                .connector_transaction_id
                .get_connector_transaction_id()
                .change_context(IntegrationError::MissingConnectorTransactionID { context: Default::default() })
                .attach_printable("Missing connector_transaction_id for incremental authorization")?;
            Ok(format!(
                "{}pts/v2/payments/{}",
                self.connector_base_url_payments(req),
                connector_payment_id
            ))
        }
    }
);

// Manual implementation for ClientAuthenticationToken: Bank of America's Flex
// microform v2 sessions API returns the capture context as JSON (or a raw JWT),
// not the standard JSON body the macro expects.
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    ConnectorIntegrationV2<
        ClientAuthenticationToken,
        MerchantAuthenticationFlowData,
        ClientAuthenticationTokenRequestData,
        PaymentsResponseData,
    > for Bankofamerica<T>
{
    fn get_http_method(&self) -> Method {
        Method::Post
    }
    fn get_content_type(&self) -> &'static str {
        self.common_get_content_type()
    }
    fn get_headers(
        &self,
        req: &RouterDataV2<
            ClientAuthenticationToken,
            MerchantAuthenticationFlowData,
            ClientAuthenticationTokenRequestData,
            PaymentsResponseData,
        >,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
        self.build_headers(req)
    }
    fn get_url(
        &self,
        req: &RouterDataV2<
            ClientAuthenticationToken,
            MerchantAuthenticationFlowData,
            ClientAuthenticationTokenRequestData,
            PaymentsResponseData,
        >,
    ) -> CustomResult<String, IntegrationError> {
        Ok(format!(
            "{}microform/v2/sessions",
            self.connector_base_url_merchant_auth(req)
        ))
    }
    fn get_request_body(
        &self,
        req: &RouterDataV2<
            ClientAuthenticationToken,
            MerchantAuthenticationFlowData,
            ClientAuthenticationTokenRequestData,
            PaymentsResponseData,
        >,
    ) -> CustomResult<Option<common_utils::request::ConnectorRequestData>, IntegrationError> {
        let bridge = self.client_authentication_token;
        let input_data = BankofamericaRouterData {
            connector: self.to_owned(),
            router_data: req.clone(),
        };
        let request = bridge.request_body(input_data)?;
        let typed =
            events::MaskedSerdeValue::from_masked_optional(&request, "typed_connector_request");
        Ok(Some(common_utils::request::ConnectorRequestData::new(
            common_utils::request::RequestContent::Json(Box::new(request)),
            typed,
        )))
    }
    fn handle_response_v2(
        &self,
        data: &RouterDataV2<
            ClientAuthenticationToken,
            MerchantAuthenticationFlowData,
            ClientAuthenticationTokenRequestData,
            PaymentsResponseData,
        >,
        event_builder: Option<&mut events::Event>,
        res: Response,
    ) -> CustomResult<
        RouterDataV2<
            ClientAuthenticationToken,
            MerchantAuthenticationFlowData,
            ClientAuthenticationTokenRequestData,
            PaymentsResponseData,
        >,
        ConnectorError,
    > {
        let response_bytes = res.response.to_vec();
        let response_str = String::from_utf8(response_bytes.clone())
            .map_err(|_| ConnectorError::response_handling_failed(res.status_code))?;

        // Cybersource Microform v2 sessions API returns JSON with captureContext field
        // Flex v2 sessions API returns a raw JWT string (content-type: application/jwt)
        let capture_context_jwt =
            if let Ok(json) = serde_json::from_str::<serde_json::Value>(&response_str) {
                json.get("captureContext")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .unwrap_or(response_str)
            } else {
                response_str
            };

        // Decode JWT payload to extract client library info
        let parts: Vec<&str> = capture_context_jwt.split('.').collect();
        if parts.len() < 2 {
            return Err(Report::new(ConnectorError::response_handling_failed(
                res.status_code,
            )));
        }

        let payload = parts.get(1).ok_or_else(|| {
            Report::new(ConnectorError::response_handling_failed(res.status_code))
        })?;
        // Flex capture-context JWT segments are base64url WITHOUT padding
        // (RFC 7515); STANDARD base64 fails for ~3/4 of payloads depending on
        // length (varies with targetOrigins, e.g. long tunnel domains).
        let decoded_bytes = Engine::decode(&BASE64_URL_SAFE_NO_PAD_ENGINE, payload)
            .map_err(|_| ConnectorError::response_handling_failed(res.status_code))?;
        let decoded_str = String::from_utf8(decoded_bytes)
            .map_err(|_| ConnectorError::response_handling_failed(res.status_code))?;
        let decoded: serde_json::Value = serde_json::from_str(&decoded_str)
            .map_err(|_| ConnectorError::response_handling_failed(res.status_code))?;

        let client_library = decoded
            .get("ctx")
            .and_then(|ctx| ctx.as_array())
            .and_then(|arr| arr.first())
            .and_then(|item| item.get("data"))
            .and_then(|data| data.get("clientLibrary"))
            .and_then(|val| val.as_str())
            .unwrap_or_default()
            .to_string();
        let client_library_integrity = decoded
            .get("ctx")
            .and_then(|ctx| ctx.as_array())
            .and_then(|arr| arr.first())
            .and_then(|item| item.get("data"))
            .and_then(|data| data.get("clientLibraryIntegrity"))
            .and_then(|val| val.as_str())
            .unwrap_or_default()
            .to_string();

        let response_body = BankofamericaClientAuthResponse {
            capture_context: capture_context_jwt,
            client_library,
            client_library_integrity,
        };
        finalize_connector_response!(event_builder, response_body, data, res.status_code)
    }
    fn get_error_response_v2(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, ConnectorError> {
        self.build_error_response(res, event_builder, connector_config)
    }
}

// Manual implementation for MandateRevoke: DELETE on the stored payment
// instrument; a successful revoke returns HTTP 204 with no body.
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    ConnectorIntegrationV2<
        MandateRevoke,
        PaymentFlowData,
        MandateRevokeRequestData,
        MandateRevokeResponseData,
    > for Bankofamerica<T>
{
    fn get_headers(
        &self,
        req: &RouterDataV2<
            MandateRevoke,
            PaymentFlowData,
            MandateRevokeRequestData,
            MandateRevokeResponseData,
        >,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
        self.build_headers(req)
    }
    fn get_http_method(&self) -> Method {
        Method::Delete
    }
    fn get_content_type(&self) -> &'static str {
        self.common_get_content_type()
    }
    fn get_url(
        &self,
        req: &RouterDataV2<
            MandateRevoke,
            PaymentFlowData,
            MandateRevokeRequestData,
            MandateRevokeResponseData,
        >,
    ) -> CustomResult<String, IntegrationError> {
        let connector_mandate_id = req
            .request
            .connector_mandate_id
            .clone()
            .ok_or_else(crate::utils::missing_field_err("connector_mandate_id"))?;
        Ok(format!(
            "{}tms/v1/paymentinstruments/{}",
            self.connector_base_url_payments(req),
            connector_mandate_id.expose(),
        ))
    }
    fn get_request_body(
        &self,
        _req: &RouterDataV2<
            MandateRevoke,
            PaymentFlowData,
            MandateRevokeRequestData,
            MandateRevokeResponseData,
        >,
    ) -> CustomResult<Option<common_utils::request::ConnectorRequestData>, IntegrationError> {
        Ok(None)
    }
    fn handle_response_v2(
        &self,
        data: &RouterDataV2<
            MandateRevoke,
            PaymentFlowData,
            MandateRevokeRequestData,
            MandateRevokeResponseData,
        >,
        event_builder: Option<&mut events::Event>,
        res: Response,
    ) -> CustomResult<
        RouterDataV2<
            MandateRevoke,
            PaymentFlowData,
            MandateRevokeRequestData,
            MandateRevokeResponseData,
        >,
        ConnectorError,
    > {
        use domain_types::connector_types::RawConnectorRequestResponse;

        if res.status_code == 204 {
            let synthetic_response = serde_json::json!({"mandate_status": common_enums::MandateStatus::Revoked.to_string()});
            let masked = events::MaskedSerdeValue::from_masked_optional(
                &synthetic_response,
                "connector_response",
            );
            if let Some(ref msv) = masked {
                if let Some(evt) = event_builder {
                    evt.response_data = Some(msv.clone());
                }
            }
            let mut result = RouterDataV2 {
                response: Ok(MandateRevokeResponseData {
                    mandate_status: common_enums::MandateStatus::Revoked,
                    status_code: res.status_code,
                }),
                ..data.clone()
            };
            result
                .resource_common_data
                .set_typed_connector_response(masked.as_ref().map(|m| m.inner().to_string()));
            Ok(result)
        } else {
            let response_value: serde_json::Value = serde_json::from_slice(&res.response)
                .change_context(crate::utils::response_handling_fail_for_connector(
                    res.status_code,
                    "bankofamerica",
                ))?;
            let response_string = response_value.to_string();

            let synthetic_response =
                serde_json::json!({"response_string": response_string.clone()});
            let masked = events::MaskedSerdeValue::from_masked_optional(
                &synthetic_response,
                "connector_response",
            );
            if let Some(ref msv) = masked {
                if let Some(evt) = event_builder {
                    evt.response_data = Some(msv.clone());
                }
            }
            tracing::info!(connector_response=?response_string);

            let mut result = RouterDataV2 {
                response: Err(ErrorResponse {
                    code: NO_ERROR_CODE.to_string(),
                    message: response_string.clone(),
                    reason: Some(response_string),
                    status_code: res.status_code,
                    attempt_status: None,
                    connector_transaction_id: None,
                    network_advice_code: None,
                    network_decline_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..data.clone()
            };
            result
                .resource_common_data
                .set_typed_connector_response(masked.as_ref().map(|m| m.inner().to_string()));
            Ok(result)
        }
    }
    fn get_error_response_v2(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, ConnectorError> {
        self.build_error_response(res, event_builder, connector_config)
    }
}

macros::macro_connector_flow_status_impls!(
    connector: Bankofamerica,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    not_implemented: [
        CreateOrder,
        ServerSessionAuthenticationToken,
        PaymentMethodToken,
        ServerAuthenticationToken,
        CreateConnectorCustomer,
        GetConnectorCustomer,
    ],
    not_supported: [
        VoidPostRefund,
        SubmitEvidence,
        DefendDispute,
        Accept,
    ],
);
