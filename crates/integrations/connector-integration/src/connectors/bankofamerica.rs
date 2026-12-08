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
const UNAUTHORIZED_STATUS_CODE: u16 = 401;

use domain_types::{
    connector_flow::{
        Authorize, Capture, PSync, RSync, Refund, RepeatPayment, SetupMandate, Void, VoidPC,
    },
    connector_types::{
        ConnectorWebhookSecrets, EventContext, EventType, PaymentFlowData, PaymentVoidData,
        PaymentWebhookReference, PaymentsAuthorizeData, PaymentsCancelPostCaptureData,
        PaymentsCaptureData, PaymentsResponseData, PaymentsSyncData, RefundFlowData,
        RefundSyncData, RefundWebhookDetailsResponse, RefundWebhookReference, RefundsData,
        RefundsResponseData, RepeatPaymentData, RequestDetails, ResponseId,
        SetupMandateRequestData, WebhookDetailsResponse, WebhookResourceReference,
    },
    errors::WebhookError,
    payment_method_data::PaymentMethodDataTypes,
    router_data::ErrorResponse,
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

use crate::types::ResponseRouterData;
use domain_types::errors::ConnectorError;
use domain_types::errors::IntegrationError;
use transformers::{
    self as bankofamerica, BankOfAmericaAuthType, BankOfAmericaPaymentsResponseForSetupMandate,
    BankOfAmericaPaymentsResponseForVoid, BankOfAmericaPaymentsResponseForVoidPC,
    BankOfAmericaRefundRequestForRefund, BankOfAmericaRefundResponseForRefund,
    BankOfAmericaRsyncResponseForRSync, BankOfAmericaTransactionResponse,
    BankofamericaCaptureRequest, BankofamericaErrorResponse, BankofamericaPaymentsRequest,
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
            api_secret
} = auth;
        let is_post_method = matches!(http_method, Method::Post);
        let digest_str = if is_post_method { "digest " } else { "" };
        let headers = format!("host date (request-target) {digest_str}v-c-merchant-id");
        let request_target = if is_post_method {
            format!("(request-target): post {resource}\ndigest: SHA-256={payload}\n")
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
    connector_default_implementations: [get_content_type, get_error_response_v2],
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

macros::macro_connector_flow_status_impls!(
    connector: Bankofamerica,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    not_implemented: [
        IncrementalAuthorization,
        CreateOrder,
        SubmitEvidence,
        DefendDispute,
        Accept,
        ServerSessionAuthenticationToken,
        ServerAuthenticationToken,
        PaymentMethodToken,
        CreateConnectorCustomer,
        GetConnectorCustomer,
        PreAuthenticate,
        Authenticate,
        PostAuthenticate,
        ClientAuthenticationToken,
        MandateRevoke,
    ],
    not_supported: [
        VoidPostRefund,
    ],
);
