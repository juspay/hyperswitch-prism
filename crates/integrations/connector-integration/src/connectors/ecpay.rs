//! ECPay — Taiwan payment gateway, AIO (All-In-One) hosted checkout, one-time card
//! payments. See `ecpay/transformers.rs` for the protocol overview.

#[cfg(test)]
mod test;
pub mod transformers;

use std::fmt::Debug;

use common_enums::{AttemptStatus, CurrencyUnit};
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    errors::CustomResult,
    events,
    types::MinorUnit,
};
use domain_types::{
    connector_flow::{Capture, PSync, RSync, Refund, Void},
    connector_types::{
        ConnectorWebhookSecrets, EventContext, EventType, PaymentFlowData, PaymentVoidData,
        PaymentWebhookReference, PaymentsAuthorizeData, PaymentsCaptureData, PaymentsResponseData,
        PaymentsSyncData, RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData,
        RequestDetails, WebhookDetailsResponse, WebhookResourceReference,
    },
    errors::{ConnectorError, IntegrationError, WebhookError},
    payment_method_data::PaymentMethodDataTypes,
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_response_types::Response,
    types::Connectors,
};
use error_stack::ResultExt;
use hyperswitch_masking::Maskable;
use interfaces::{
    api::ConnectorCommon, connector_integration_v2::ConnectorIntegrationV2, connector_types,
    decode::BodyDecoding, webhooks::IncomingWebhookFlowError,
};
use serde::Serialize;
use transformers::{
    self as ecpay, EcpayCaptureRequest, EcpayCaptureResponse, EcpayPSyncRequest,
    EcpayPSyncResponse, EcpayRefundRequest, EcpayRefundResponse, EcpayRefundSyncRequest,
    EcpayRefundSyncResponse, EcpayVoidRequest, EcpayVoidResponse,
};

use crate::{connectors::macros, types::ResponseRouterData, with_error_response_body};

pub(crate) mod headers {
    pub(crate) const CONTENT_TYPE: &str = "Content-Type";
}

/// ECPay's path for each API (identical on the stage and production hosts).
const QUERY_TRADE_INFO_PATH: &str = "/Cashier/QueryTradeInfo/V5";
const DO_ACTION_PATH: &str = "/CreditDetail/DoAction";
const QUERY_CREDIT_DETAIL_PATH: &str = "/CreditDetail/QueryTrade/V2";

/// ECPay answers HTTP 403 when its API is called too often, and asks the caller to slow
/// down and wait 30 minutes before calling again (https://developers.ecpay.com.tw/?p=2858).
const RATE_LIMITED_STATUS: u16 = 403;
/// The status the rate limit is reported as. Hyperswitch does not read the attempt status of a
/// non-2xx answer: it goes by the HTTP status, keeps a payment as it is when a capture answers
/// 429, and ends it as failed when a capture answers 403.
const TOO_MANY_REQUESTS_STATUS: u16 = 429;
/// ECPay documents only the HTTP status of its rate limit, so the connector names the error.
const RATE_LIMITED_CODE: &str = "CONNECTOR_RATE_LIMITED";
const RATE_LIMITED_MESSAGE: &str =
    "ECPay rate limit: API calls were too frequent; ECPay asks to wait 30 minutes";

// The shared converter yields the framework's minor units; `EcpayAmount` (in the
// transformers) turns them into ECPay's whole-TWD wire value.
macros::create_amount_converter_wrapper!(connector_name: Ecpay, amount_type: MinorUnit);

macros::create_all_prerequisites!(
    connector_name: Ecpay,
    generic_type: T,
    api: [
        (
            flow: PSync,
            request_body: EcpayPSyncRequest,
            response_body: EcpayPSyncResponse,
            router_data: RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ),
        (
            flow: Capture,
            request_body: EcpayCaptureRequest,
            response_body: EcpayCaptureResponse,
            router_data: RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
        ),
        (
            flow: Void,
            request_body: EcpayVoidRequest,
            response_body: EcpayVoidResponse,
            router_data: RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
        ),
        (
            flow: Refund,
            request_body: EcpayRefundRequest,
            response_body: EcpayRefundResponse,
            router_data: RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ),
        (
            flow: RSync,
            request_body: EcpayRefundSyncRequest,
            response_body: EcpayRefundSyncResponse,
            router_data: RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
        )
    ],
    amount_converters: [
        amount_converter: MinorUnit
    ],
    member_functions: {
        pub fn build_headers<F, FCD, Req, Res>(
            &self,
            _req: &RouterDataV2<F, FCD, Req, Res>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError>
        where
            Self: ConnectorIntegrationV2<F, FCD, Req, Res>,
        {
            // No auth header: each request is signed in its body (CheckMacValue).
            Ok(vec![(
                headers::CONTENT_TYPE.to_string(),
                self.get_content_type().to_string().into(),
            )])
        }

        /// QueryTradeInfo and DoAction answer with a `name=value&…` body, not JSON. It is
        /// re-encoded as a JSON object of strings so the response types deserialize with
        /// serde; the values are kept exactly as ECPay signed them. PSync also gets the JSON
        /// of QueryTrade/V2, which is passed on as it is.
        pub fn preprocess_response_bytes<F, FCD, Req, Res>(
            &self,
            _req: &RouterDataV2<F, FCD, Req, Res>,
            bytes: bytes::Bytes,
            status_code: u16,
        ) -> CustomResult<bytes::Bytes, ConnectorError> {
            if bytes.trim_ascii_start().starts_with(b"{") {
                return Ok(bytes);
            }
            serde_json::to_vec(&ecpay::EcpayFields::from_api_response(&bytes))
                .map(bytes::Bytes::from)
                .change_context(crate::utils::response_deserialization_fail(
                    status_code,
                    "ecpay: failed to re-encode the name=value response body",
                ))
        }
    }
);

// =============================================================================
// CONNECTOR COMMON
// =============================================================================

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> ConnectorCommon
    for Ecpay<T>
{
    fn id(&self) -> &'static str {
        "ecpay"
    }

    // ECPay amounts are whole TWD. `EcpayAmount::from_money` converts the framework's
    // minor-unit `Money` to that wire value in the transformers, so the unit here is
    // `Minor`.
    fn get_currency_unit(&self) -> CurrencyUnit {
        CurrencyUnit::Minor
    }

    // Every ECPay API takes `application/x-www-form-urlencoded`
    // (https://developers.ecpay.com.tw/?p=2858).
    fn common_get_content_type(&self) -> &'static str {
        "application/x-www-form-urlencoded"
    }

    fn base_url<'a>(&self, connectors: &'a Connectors) -> &'a str {
        connectors.ecpay.base_url.as_ref()
    }

    // No HTTP auth header: every request is signed in its body with `CheckMacValue`
    // (https://developers.ecpay.com.tw/?p=2902). This only checks that the ECPay
    // credentials are configured, so a misconfigured account fails before any call.
    fn get_auth_header(
        &self,
        auth_type: &ConnectorSpecificConfig,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
        ecpay::EcpayAuthType::try_from(auth_type)?;
        Ok(vec![])
    }

    fn build_error_response(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        _connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, ConnectorError> {
        let response = ecpay::EcpayErrorResponse::from_body(&res.response);
        with_error_response_body!(event_builder, response);

        // ECPay answers business outcomes in-band with HTTP 200, so a non-2xx answer is a
        // transport or request-level fault — a bad request signature (HTTP 500 with
        // `TradeStatus=10200073`) or the rate limit (HTTP 403). It proves nothing about the
        // payment or refund, and this path is shared by every flow: no attempt status.
        let rate_limited = res.status_code == RATE_LIMITED_STATUS;
        let code = response
            .code
            .clone()
            .or_else(|| rate_limited.then(|| RATE_LIMITED_CODE.to_string()));
        let message = response
            .message
            .clone()
            .or_else(|| rate_limited.then(|| RATE_LIMITED_MESSAGE.to_string()));
        Ok(ErrorResponse {
            status_code: if rate_limited {
                TOO_MANY_REQUESTS_STATUS
            } else {
                res.status_code
            },
            code: code.unwrap_or_else(|| NO_ERROR_CODE.to_string()),
            message: message
                .clone()
                .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
            reason: message,
            attempt_status: None,
            typed_connector_response: macros::serialize_typed_connector_payload(
                &response,
                "typed_connector_response",
            ),
            ..Default::default()
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> Ecpay<T> {
    /// The error of a Capture or Void call. Over the rate limit ECPay does not act on the
    /// call, so the payment is still authorized and the call can be made again later.
    fn build_authorized_payment_error(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, ConnectorError> {
        let mut error = self.build_error_response(res, event_builder, connector_config)?;
        if error.status_code == TOO_MANY_REQUESTS_STATUS {
            error.attempt_status = Some(FlowStatus::Payment(AttemptStatus::Authorized));
        }
        Ok(error)
    }
}

// =============================================================================
// AUTHORIZE — local: the signed checkout form is returned as a redirect; nothing is sent
// to ECPay (the shopper's browser submits it).
// =============================================================================

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentAuthorizeV2<T> for Ecpay<T>
{
}

macros::macro_connector_local_flow_implementation!(
    connector: Ecpay,
    flow_name: Authorize,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsAuthorizeData<T>,
    flow_response: PaymentsResponseData,
    handle_response: ecpay::handle_authorize_response,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        validate_request: ecpay::validate_authorize_request,
    }
);

// =============================================================================
// PSYNC — QueryTradeInfo, then QueryTrade/V2 (JSON) once the order is known to be paid
// =============================================================================

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentSyncV2 for Ecpay<T>
{
    fn validate_psync_reference_id(
        &self,
        data: &PaymentsSyncData,
        _payment_flow_data: &PaymentFlowData,
    ) -> CustomResult<(), IntegrationError> {
        // QueryTradeInfo is keyed by the MerchantTradeNo Authorize returned.
        connector_types::validate_psync_connector_transaction_id(data)
    }
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Ecpay,
    curl_request: FormUrlEncoded(EcpayPSyncRequest),
    curl_response: EcpayPSyncResponse,
    flow_name: PSync,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsSyncData,
    flow_response: PaymentsResponseData,
    http_method: Post,
    preprocess_response: true,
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
            let path = match ecpay::EcpayPSyncQuery::for_payment(&req.request) {
                ecpay::EcpayPSyncQuery::TradeInfo => QUERY_TRADE_INFO_PATH,
                ecpay::EcpayPSyncQuery::CreditDetail(_) => QUERY_CREDIT_DETAIL_PATH,
            };
            Ok(format!(
                "{}{path}",
                self.base_url(&req.resource_common_data.connectors)
            ))
        }
    }
);

// =============================================================================
// CAPTURE / VOID / REFUND — DoAction
// =============================================================================

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentCapture for Ecpay<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type],
    connector: Ecpay,
    curl_request: FormUrlEncoded(EcpayCaptureRequest),
    curl_response: EcpayCaptureResponse,
    flow_name: Capture,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsCaptureData,
    flow_response: PaymentsResponseData,
    http_method: Post,
    preprocess_response: true,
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
            Ok(format!(
                "{}{DO_ACTION_PATH}",
                self.base_url(&req.resource_common_data.connectors)
            ))
        }

        fn get_error_response_v2(
            &self,
            res: Response,
            event_builder: Option<&mut events::Event>,
            connector_config: &ConnectorSpecificConfig,
        ) -> CustomResult<ErrorResponse, ConnectorError> {
            self.build_authorized_payment_error(res, event_builder, connector_config)
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentVoidV2 for Ecpay<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type],
    connector: Ecpay,
    curl_request: FormUrlEncoded(EcpayVoidRequest),
    curl_response: EcpayVoidResponse,
    flow_name: Void,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentVoidData,
    flow_response: PaymentsResponseData,
    http_method: Post,
    preprocess_response: true,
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
            Ok(format!(
                "{}{DO_ACTION_PATH}",
                self.base_url(&req.resource_common_data.connectors)
            ))
        }

        fn get_error_response_v2(
            &self,
            res: Response,
            event_builder: Option<&mut events::Event>,
            connector_config: &ConnectorSpecificConfig,
        ) -> CustomResult<ErrorResponse, ConnectorError> {
            self.build_authorized_payment_error(res, event_builder, connector_config)
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RefundV2 for Ecpay<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Ecpay,
    curl_request: FormUrlEncoded(EcpayRefundRequest),
    curl_response: EcpayRefundResponse,
    flow_name: Refund,
    resource_common_data: RefundFlowData,
    flow_request: RefundsData,
    flow_response: RefundsResponseData,
    http_method: Post,
    preprocess_response: true,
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
            Ok(format!(
                "{}{DO_ACTION_PATH}",
                self.base_url(&req.resource_common_data.connectors)
            ))
        }
    }
);

// =============================================================================
// RSYNC — QueryTrade/V2 (JSON)
// =============================================================================

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RefundSyncV2 for Ecpay<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Ecpay,
    curl_request: FormUrlEncoded(EcpayRefundSyncRequest),
    curl_response: EcpayRefundSyncResponse,
    flow_name: RSync,
    resource_common_data: RefundFlowData,
    flow_request: RefundSyncData,
    flow_response: RefundsResponseData,
    http_method: Post,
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
            Ok(format!(
                "{}{QUERY_CREDIT_DETAIL_PATH}",
                self.base_url(&req.resource_common_data.connectors)
            ))
        }
    }
);

// =============================================================================
// WEBHOOK — payment-result notification (ReturnURL)
// =============================================================================

/// A real stage notification (2026-11-30), used by the field-probe. This is ECPay's resend,
/// because its `RtnMsg` is ASCII (`paid`). The docs generator escapes the Chinese text of a
/// first delivery in a way that is not valid in the Rust example.
const SAMPLE_NOTIFICATION: &[u8] = b"\
AlipayID=&AlipayTradeNo=&amount=100&ATMAccBank=&ATMAccNo=&auth_code=777777&card4no=2222&\
card6no=431195&\
CheckMacValue=49B86FB26DB0DB69AB722DB4CD0692773A7A57A9A8236CBF624A8F3C545882C2&\
CustomField1=&CustomField2=&CustomField3=&CustomField4=&eci=0&ExecTimes=&Frequency=&\
gwsr=14810657&MerchantID=3002607&MerchantTradeNo=HSQrazoWHG6taAwta9Td&PayFrom=&\
PaymentDate=2026/11/30 23:13:12&PaymentNo=&PaymentType=Credit_CreditCard&\
PaymentTypeChargeFee=3&PeriodAmount=&PeriodType=&process_date=2026/11/30 23:13:12&\
red_dan=0&red_de_amt=0&red_ok_amt=0&red_yet=0&RtnCode=1&RtnMsg=paid&SimulatePaid=0&\
staed=0&stage=0&stast=0&StoreID=&TenpayTradeNo=&TotalSuccessAmount=&TotalSuccessTimes=&\
TradeAmt=100&TradeDate=2026/11/30 23:12:40&TradeNo=2611302312405648&WebATMAccBank=&\
WebATMAccNo=&WebATMBankName=";

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::webhooks::IncomingWebhook for Ecpay<T>
{
    fn verify_webhook_source(
        &self,
        request: RequestDetails,
        connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        connector_account_details: Option<ConnectorSpecificConfig>,
    ) -> Result<bool, error_stack::Report<WebhookError>> {
        let keys = ecpay::notification_signing_keys(
            connector_account_details.as_ref(),
            connector_webhook_secret.as_ref(),
        )?;
        // ECPay requires this check. Every received field is signed except CheckMacValue.
        // A missing or wrong CheckMacValue is unverified, never an error-shaped success.
        let (fields, _) = ecpay::parse_notification(&request.body)?;
        Ok(fields.has_valid_check_mac_value(&keys))
    }

    fn get_event_type(
        &self,
        request: RequestDetails,
    ) -> Result<EventType, error_stack::Report<WebhookError>> {
        let (_, notification) = ecpay::parse_notification(&request.body)?;
        Ok(notification.outcome().event_type())
    }

    fn get_webhook_event_reference(
        &self,
        request: RequestDetails,
    ) -> Result<Option<WebhookResourceReference>, error_stack::Report<WebhookError>> {
        let (_, notification) = ecpay::parse_notification(&request.body)?;
        Ok(Some(WebhookResourceReference::Payment(
            PaymentWebhookReference {
                // The MerchantTradeNo is the connector transaction id of every flow.
                connector_transaction_id: Some(notification.merchant_trade_no),
                merchant_transaction_id: None,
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
    ) -> Result<WebhookDetailsResponse, error_stack::Report<WebhookError>> {
        let (_, notification) = ecpay::parse_notification(&request.body)?;
        Ok(ecpay::notification_details(&notification))
    }

    fn get_webhook_connector_feature_data(
        &self,
        request: &RequestDetails,
    ) -> Result<Option<serde_json::Value>, error_stack::Report<WebhookError>> {
        let (_, notification) = ecpay::parse_notification(&request.body)?;
        ecpay::notification_metadata(&notification)
            .as_ref()
            .map(ecpay::EcpayConnectorMetadata::to_value)
            .transpose()
            .change_context(WebhookError::WebhookProcessingFailed)
    }

    fn sample_webhook_body(&self) -> &'static [u8] {
        SAMPLE_NOTIFICATION
    }

    /// ECPay counts a notification as delivered only on the exact body `1|OK`.
    fn get_webhook_api_response(
        &self,
        _request: RequestDetails,
        error_kind: Option<IncomingWebhookFlowError>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
    ) -> Result<interfaces::api::EventAckResponse, error_stack::Report<WebhookError>> {
        Ok(match error_kind {
            None => interfaces::api::EventAckResponse {
                status_code: 200,
                headers: vec![],
                body: Some(ecpay::NOTIFICATION_ACK_BODY.to_vec()),
            },
            // Not acknowledged, so ECPay delivers the notification again.
            Some(IncomingWebhookFlowError::ResourceNotFound)
            | Some(IncomingWebhookFlowError::InternalError) => interfaces::api::EventAckResponse {
                status_code: 500,
                headers: vec![],
                body: None,
            },
        })
    }
}

// =============================================================================
// REMAINING TRAITS
// =============================================================================

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> BodyDecoding
    for Ecpay<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ConnectorServiceTrait<T> for Ecpay<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ValidationTrait for Ecpay<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::VerifyRedirectResponse for Ecpay<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::verification::SourceVerification for Ecpay<T>
{
}

macros::macro_connector_payout_implementation!(
    connector: Ecpay,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize]
);

macros::macro_connector_flow_status_impls!(
    connector: Ecpay,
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
        PaymentMethodToken,
        VoidPC,
        VoidPostRefund,
        RepeatPayment,
        ServerAuthenticationToken,
        ServerSessionAuthenticationToken,
        SetupMandate,
        SubmitEvidence
    ],
);
