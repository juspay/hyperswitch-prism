pub mod transformers;

use common_enums::CurrencyUnit;
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    crypto::{constant_time_equal, GenerateDigest},
    errors::CustomResult,
    events,
    ext_traits::ByteSliceExt,
};
use std::fmt::Debug;

use domain_types::{
    connector_flow::{PSync, RSync, Refund, ServerAuthenticationToken},
    connector_types::*,
    errors,
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    payment_method_data::PaymentMethodDataTypes,
    router_data::ConnectorSpecificConfig,
    router_data_v2::RouterDataV2,
    router_response_types::Response,
    types::Connectors,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, Mask, Maskable};
use interfaces::{
    api::ConnectorCommon, connector_integration_v2::ConnectorIntegrationV2, decode::BodyDecoding,
    verification::ConnectorSourceVerificationSecrets,
};
use serde::Serialize;

use super::macros;
use crate::types::ResponseRouterData;
use base64::Engine;
use common_utils::types::StringMajorUnit;
use transformers::*;
pub const BASE64_ENGINE: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

use crate::with_error_response_body;
use domain_types::router_data::ErrorResponse;

pub(crate) mod headers {
    pub(crate) const AUTHORIZATION: &str = "Authorization";
    pub(crate) const CONTENT_TYPE: &str = "Content-Type";
}

macros::create_all_prerequisites!(
    connector_name: Payhere,
    generic_type: T,
    api: [
        (
            flow: ServerAuthenticationToken,
            request_body: PayhereServerAuthenticationTokenRequest,
            response_body: PayhereServerAuthenticationTokenResponse,
            router_data: RouterDataV2<ServerAuthenticationToken, MerchantAuthenticationFlowData, ServerAuthenticationTokenRequestData, ServerAuthenticationTokenResponseData>,
        ),
        (
            flow: PSync,
            response_body: PayhereSyncResponse,
            router_data: RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ),
        (
            flow: Refund,
            request_body: PayhereRefundRequest,
            response_body: PayhereRefundResponse,
            router_data: RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ),
        (
            flow: RSync,
            response_body: PayhereRsyncResponse,
            router_data: RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
        )
    ],
    amount_converters: [
        amount_converter: StringMajorUnit
    ],
    member_functions: {}
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> ConnectorCommon
    for Payhere<T>
{
    fn id(&self) -> &'static str {
        "payhere"
    }

    fn get_currency_unit(&self) -> CurrencyUnit {
        CurrencyUnit::Minor
    }

    fn common_get_content_type(&self) -> &'static str {
        "application/json"
    }

    fn base_url<'a>(&self, connectors: &'a Connectors) -> &'a str {
        connectors.payhere.base_url.as_ref()
    }

    fn build_error_response(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        _connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, errors::ConnectorError> {
        let http_status_code = res.status_code;
        let response: PayhereErrorResponse = res
            .response
            .parse_struct("PayhereErrorResponse")
            .change_context(errors::ConnectorError::ResponseDeserializationFailed {
                context: errors::ResponseTransformationErrorContext {
                    http_status_code: Some(http_status_code),
                    additional_context: Some(
                        "Failed to deserialize PayHere error response body as PayhereErrorResponse"
                            .to_string(),
                    ),
                },
            })?;

        with_error_response_body!(event_builder, response);
        let typed =
            macros::serialize_typed_connector_payload(&response, "typed_connector_response");

        // Prefer the business-envelope pair; fall back to the OAuth pair.
        let code = response
            .status
            .map(|status| status.to_string())
            .or(response.error)
            .unwrap_or_else(|| NO_ERROR_CODE.to_string());
        let message = response
            .msg
            .or(response.error_description)
            .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string());

        Ok(ErrorResponse {
            status_code: res.status_code,
            code,
            reason: Some(message.clone()),
            message,
            attempt_status: None,
            connector_transaction_id: None,
            network_decline_code: None,
            network_advice_code: None,
            network_error_message: None,
            typed_connector_response: typed,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::connector_types::ValidationTrait for Payhere<T>
{
    fn should_do_access_token(&self, _payment_method: Option<common_enums::PaymentMethod>) -> bool {
        true
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::webhooks::IncomingWebhook for Payhere<T>
{
    fn verify_webhook_source(
        &self,
        request: RequestDetails,
        _connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        connector_account_details: Option<ConnectorSpecificConfig>,
    ) -> Result<bool, error_stack::Report<errors::WebhookError>> {
        // Euler never sends `connector_webhook_secret` — source the merchant
        // secret from the connector account config (merchant_secret) instead,
        // same pattern as grabpay.
        let connector_account_details = connector_account_details.ok_or_else(|| {
            error_stack::report!(errors::WebhookError::WebhookVerificationSecretNotFound)
        })?;
        let auth = PayhereAuthType::try_from(&connector_account_details)
            .change_context(errors::WebhookError::WebhookVerificationSecretInvalid)?;
        let merchant_secret = auth.merchant_secret.expose();
        if merchant_secret.is_empty() {
            return Err(errors::WebhookError::WebhookVerificationSecretInvalid.into());
        }
        let payload: PayhereWebhookPayload =
            serde_urlencoded::from_bytes::<PayhereWebhookPayload>(&request.body).map_err(|_| {
                error_stack::report!(errors::WebhookError::WebhookSourceVerificationFailed)
            })?;

        let hash_secret = common_utils::crypto::Md5
            .generate_digest(merchant_secret.as_bytes())
            .map_err(|_| {
                error_stack::report!(errors::WebhookError::WebhookSourceVerificationFailed)
            })?;
        let hash_secret_upper = hex::encode(hash_secret).to_uppercase();

        let message = format!(
            "{}{}{}{}{}{}",
            payload.merchant_id,
            payload.order_id,
            payload.payhere_amount,
            payload.payhere_currency,
            payload.status_code,
            hash_secret_upper
        );

        let signature = hex::decode(&payload.md5sig)
            .change_context(errors::WebhookError::WebhookSourceVerificationFailed)?;

        let expected_digest = common_utils::crypto::Md5
            .generate_digest(message.as_bytes())
            .change_context(errors::WebhookError::WebhookSourceVerificationFailed)?;
        Ok(constant_time_equal(&expected_digest, &signature))
    }

    fn get_event_type(
        &self,
        request: RequestDetails,
    ) -> Result<EventType, error_stack::Report<errors::WebhookError>> {
        let payload: PayhereWebhookPayload =
            serde_urlencoded::from_bytes::<PayhereWebhookPayload>(&request.body).map_err(|_| {
                error_stack::report!(errors::WebhookError::WebhookEventTypeNotFound)
            })?;

        match payload.status_code {
            2 => Ok(EventType::PaymentIntentSuccess),
            0 => Ok(EventType::PaymentIntentProcessing),
            -1 | -2 => Ok(EventType::PaymentIntentFailure),
            _ => Ok(EventType::IncomingWebhookEventUnspecified),
        }
    }

    fn process_payment_webhook(
        &self,
        request: RequestDetails,
        _connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
        _event_context: Option<EventContext>,
    ) -> Result<WebhookDetailsResponse, error_stack::Report<errors::WebhookError>> {
        let payload: PayhereWebhookPayload =
            serde_urlencoded::from_bytes::<PayhereWebhookPayload>(&request.body).map_err(|_| {
                error_stack::report!(errors::WebhookError::WebhookEventTypeNotFound)
            })?;

        Ok(WebhookDetailsResponse {
            raw_connector_status: None,
            amount: None,
            resource_id: payload
                .payment_id
                .map(|id| ResponseId::ConnectorTransactionId(id.to_string())),
            status: get_status_from_code(payload.status_code),
            connector_response_reference_id: None,
            connector_request_reference_id: Some(payload.order_id),
            mandate_reference: None,
            error_code: None,
            error_message: None,
            error_reason: None,
            raw_connector_response: None,
            status_code: 200,
            response_headers: None,
            captured_money: None,
            network_txn_id: None,
            payment_method_update: None,
            sender_payment_instrument_id: None,
            connector_returned_payment_method_details: None,
        })
    }
}

macros::macro_connector_payout_implementation!(
    connector: Payhere,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize]
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Payhere,
    curl_request: FormUrlEncoded(PayhereServerAuthenticationTokenRequest),
    curl_response: PayhereServerAuthenticationTokenResponse,
    flow_name: ServerAuthenticationToken,
    resource_common_data: MerchantAuthenticationFlowData,
    flow_request: ServerAuthenticationTokenRequestData,
    flow_response: ServerAuthenticationTokenResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<ServerAuthenticationToken, MerchantAuthenticationFlowData, ServerAuthenticationTokenRequestData, ServerAuthenticationTokenResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            let auth = PayhereAuthType::try_from(&req.connector_config).map_err(|err| {
                errors::IntegrationError::FailedToObtainAuthType {
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(format!(
                            "payhere: invalid connector config for OAuth Basic auth on /merchant/v1/oauth/token ({err})"
                        )),
                        suggested_action: Some(
                            "Check that connector config carries app_id and app_secret for PAYHERE"
                                .to_string(),
                        ),
                        doc_url: Some(
                            "https://support.payhere.lk/api-&-mobile-sdk/merchant-api"
                                .to_string(),
                        ),
                    },
                }
            })?;
            let basic_auth = format!("{}:{}", auth.app_id.expose(), auth.app_secret.expose());
            let encoded = BASE64_ENGINE.encode(basic_auth.as_bytes());
            Ok(vec![
                (
                    headers::CONTENT_TYPE.to_string(),
                    "application/x-www-form-urlencoded".to_string().into(),
                ),
                (
                    headers::AUTHORIZATION.to_string(),
                    format!("Basic {}", encoded).into_masked(),
                ),
            ])
        }
        fn get_url(
            &self,
            req: &RouterDataV2<ServerAuthenticationToken, MerchantAuthenticationFlowData, ServerAuthenticationTokenRequestData, ServerAuthenticationTokenResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            Ok(format!("{}/merchant/v1/oauth/token", self.base_url(&req.resource_common_data.connectors)))
        }
    }
);

// PayHere hosted-checkout Authorize is a purely LOCAL flow: no HTTP request
// is dispatched to any gateway. The whole request — 16 fields with their MD5
// request hash — is assembled by `handle_authorize_response` in transformers
// and handed back as `RedirectForm::Form`; the payer's browser performs the
// actual POST (checkout sessions must live in the browser). The macro below
// deliberately has no `http_method`, `curl_request` or `curl_response`.
macros::macro_connector_local_flow_implementation!(
    connector: Payhere,
    flow_name: Authorize,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsAuthorizeData<T>,
    flow_response: PaymentsResponseData,
    handle_response: handle_authorize_response,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
);
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Payhere,
    curl_response: PayhereSyncResponse,
    flow_name: PSync,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsSyncData,
    flow_response: PaymentsResponseData,
    http_method: Get,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_url(
            &self,
            req: &RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            Ok(format!(
                "{}/merchant/v1/payment/search?order_id={}",
                self.base_url(&req.resource_common_data.connectors),
                req.resource_common_data.connector_request_reference_id.clone()
            ))
        }
        fn get_headers(
            &self,
            req: &RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            let access_token = req.resource_common_data.get_access_token().map_err(|err| {
                errors::IntegrationError::FailedToObtainAuthType {
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(format!(
                            "payhere: PSync needs an access token from CreateServerAuthenticationToken ({err})"
                        )),
                        suggested_action: Some(
                            "Verify the PayHere app_id/app_secret credentials are valid; the OAuth call to /merchant/v1/oauth/token must succeed before PSync"
                                .to_string(),
                        ),
                        doc_url: Some(
                            "https://support.payhere.lk/api-&-mobile-sdk/merchant-api"
                                .to_string(),
                        ),
                    },
                }
            })?;
            Ok(vec![
                (
                    headers::CONTENT_TYPE.to_string(),
                    "application/json".to_string().into(),
                ),
                (
                    headers::AUTHORIZATION.to_string(),
                    format!("Bearer {}", access_token).into_masked(),
                ),
            ])
        }
    }
);

// PayHere Refund API — POST /merchant/v1/payment/refund. Header/URL idioms are
// identical to PSync: the chained ServerAuthenticationToken leg has already
// deposited a Bearer access token on the flow data by the time this runs.
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Payhere,
    curl_request: Json(PayhereRefundRequest),
    curl_response: PayhereRefundResponse,
    flow_name: Refund,
    resource_common_data: RefundFlowData,
    flow_request: RefundsData,
    flow_response: RefundsResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_url(
            &self,
            req: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            Ok(format!(
                "{}/merchant/v1/payment/refund",
                self.base_url(&req.resource_common_data.connectors)
            ))
        }
        fn get_headers(
            &self,
            req: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            let access_token = req.resource_common_data.get_access_token().map_err(|err| {
                errors::IntegrationError::FailedToObtainAuthType {
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(format!(
                            "payhere: Refund needs an access token from CreateServerAuthenticationToken ({err})"
                        )),
                        suggested_action: Some(
                            "Verify the PayHere app_id/app_secret credentials are valid; the OAuth call to /merchant/v1/oauth/token must succeed before Refund"
                                .to_string(),
                        ),
                        doc_url: Some(
                            "https://support.payhere.lk/api-&-mobile-sdk/merchant-api"
                                .to_string(),
                        ),
                    },
                }
            })?;
            Ok(vec![
                (
                    headers::CONTENT_TYPE.to_string(),
                    "application/json".to_string().into(),
                ),
                (
                    headers::AUTHORIZATION.to_string(),
                    format!("Bearer {}", access_token).into_masked(),
                ),
            ])
        }
    }
);

// PayHere documents no dedicated refund-retrieval endpoint: RSync piggybacks
// on the same Retrieval API as PSync — GET /merchant/v1/payment/search — whose
// response adds the refund wire status (and optional `refund` block) on the
// payment entry. URL/headers/access-token chaining are identical to PSync.
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Payhere,
    curl_response: PayhereRsyncResponse,
    flow_name: RSync,
    resource_common_data: RefundFlowData,
    flow_request: RefundSyncData,
    flow_response: RefundsResponseData,
    http_method: Get,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_url(
            &self,
            req: &RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            Ok(format!(
                "{}/merchant/v1/payment/search?order_id={}",
                self.base_url(&req.resource_common_data.connectors),
                req.resource_common_data.connector_request_reference_id.clone()
            ))
        }
        fn get_headers(
            &self,
            req: &RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            let access_token = req.resource_common_data.get_access_token().map_err(|err| {
                errors::IntegrationError::FailedToObtainAuthType {
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(format!(
                            "payhere: RSync needs an access token from CreateServerAuthenticationToken ({err})"
                        )),
                        suggested_action: Some(
                            "Verify the PayHere app_id/app_secret credentials are valid; the OAuth call to /merchant/v1/oauth/token must succeed before RSync"
                                .to_string(),
                        ),
                        doc_url: Some(
                            "https://support.payhere.lk/api-&-mobile-sdk/merchant-api"
                                .to_string(),
                        ),
                    },
                }
            })?;
            Ok(vec![
                (
                    headers::CONTENT_TYPE.to_string(),
                    "application/json".to_string().into(),
                ),
                (
                    headers::AUTHORIZATION.to_string(),
                    format!("Bearer {}", access_token).into_masked(),
                ),
            ])
        }
    }
);

macros::macro_connector_flow_status_impls!(
    connector: Payhere,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    not_implemented: [
        Accept,
        ClientAuthenticationToken,
        CreateConnectorCustomer,
        GetConnectorCustomer,
        DefendDispute,
        MandateRevoke,
        Authenticate,
        Capture,
        IncrementalAuthorization,
        CreateOrder,
        VoidPostRefund,
        PaymentMethodEligibility,
        PostAuthenticate,
        PreAuthenticate,
        PaymentMethodToken,
        VoidPC,
        Void,
                RepeatPayment,
        ServerSessionAuthenticationToken,
        SetupMandate,
        SubmitEvidence
    ],
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> BodyDecoding
    for Payhere<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::connector_types::ConnectorServiceTrait<T> for Payhere<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::verification::SourceVerification for Payhere<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::connector_types::PaymentAuthorizeV2<T> for Payhere<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::connector_types::PaymentSyncV2 for Payhere<T>
{
    fn validate_psync_reference_id(
        &self,
        _data: &PaymentsSyncData,
        _payment_flow_data: &PaymentFlowData,
    ) -> CustomResult<(), errors::IntegrationError> {
        // Defer reference validation to PSync request construction and the connector.
        Ok(())
    }
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::connector_types::RefundV2 for Payhere<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::connector_types::RefundSyncV2 for Payhere<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::connector_types::ServerAuthentication for Payhere<T>
{
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::connector_types::VerifyRedirectResponse for Payhere<T>
{
    fn verify_redirect_response_source(
        &self,
        _request: &RequestDetails,
        _secrets: Option<ConnectorSourceVerificationSecrets>,
    ) -> CustomResult<bool, errors::IntegrationError> {
        // PayHere's return_url carries only an unsigned `order_id` — no
        // status, no amount, nothing authoritative. Declaring the redirect
        // response "verified" would make euler run tracker integrity checks
        // on a dataless payload (mandatory amount check fails: "" vs stored
        // amount → AUTHORIZATION_FAILED) and key status off nothing. Same
        // situation as revolut: always unverified so that the caller performs
        // a mandatory PSync — where amount/currency/txn-id checks run on the
        // Retrieval API's real data instead.
        Ok(false)
    }

    fn process_redirect_response(
        &self,
        request: &RequestDetails,
        _connector_feature_data: Option<&hyperswitch_masking::Secret<String>>,
    ) -> CustomResult<RedirectDetailsResponse, errors::IntegrationError> {
        // PayHere's return_url carries only an unsigned order_id — no status
        // params, no amount. Return the reference id alone; combined with
        // verify_redirect_response_source = false, the caller uses this just
        // as a routing handle before doing a mandatory PSync (Retrieval API),
        // which supplies the authoritative status and keeps tracker integrity
        // checks on the real data.
        let order_id = get_query_param(request, "order_id");
        Ok(RedirectDetailsResponse {
            resource_id: order_id.clone().map(ResponseId::ConnectorTransactionId),
            status: None,
            response_money: None,
            connector_response_reference_id: order_id,
            error_code: None,
            error_message: None,
            error_reason: None,
            raw_connector_response: None,
            connector_feature_data: None,
        })
    }
}

fn get_query_param(request: &RequestDetails, param_name: &str) -> Option<String> {
    request.query_params.as_ref().and_then(|query_params| {
        serde_json::from_str::<serde_json::Value>(query_params)
            .ok()
            .and_then(|value| {
                value
                    .as_object()
                    .and_then(|object| object.get(param_name))
                    .and_then(|value| value.as_str())
                    .map(str::to_owned)
            })
            .or_else(|| {
                url::form_urlencoded::parse(query_params.as_bytes())
                    .find(|(key, _)| key == param_name)
                    .map(|(_, value)| value.into_owned())
            })
    })
}

#[cfg(test)]
mod webhook_tests {
    use super::Payhere;
    use domain_types::{
        connector_types::{HttpMethod, RequestDetails},
        errors::WebhookError,
        payment_method_data::DefaultPCIHolder,
        router_data::ConnectorSpecificConfig,
    };
    use hyperswitch_masking::Secret;
    use interfaces::webhooks::IncomingWebhook;

    #[test]
    fn webhook_verification_requires_configured_merchant_secret() {
        let connector = Payhere::<DefaultPCIHolder>::new();
        let request = RequestDetails {
            method: HttpMethod::Post,
            uri: None,
            headers: Default::default(),
            body: b"merchant_id=demo-merchant&order_id=demo-order&payhere_amount=10.00&payhere_currency=LKR&status_code=2&md5sig=F9FF7A8434E2E7FAFD5BE8AF198DC27B".to_vec(),
            query_params: None,
        };
        let config = |value: &str| ConnectorSpecificConfig::Payhere {
            app_id: Secret::new("fixture-app".to_string()),
            merchant_id: Secret::new("demo-merchant".to_string()),
            app_secret: Secret::new("fixture-app-value".to_string()),
            merchant_secret: Secret::new(value.to_string()),
            base_url: None,
        };

        assert!(matches!(
            connector.verify_webhook_source(
                request.clone(),
                None,
                Some(config("fixture-credential"))
            ),
            Ok(true)
        ));
        assert!(matches!(
            connector.verify_webhook_source(request.clone(), None, Some(config("different-value"))),
            Ok(false)
        ));
        assert!(matches!(
            connector.verify_webhook_source(request.clone(), None, Some(config(""))),
            Err(error) if matches!(error.current_context(), WebhookError::WebhookVerificationSecretInvalid)
        ));
        assert!(matches!(
            connector.verify_webhook_source(request, None, None),
            Err(error) if matches!(error.current_context(), WebhookError::WebhookVerificationSecretNotFound)
        ));
    }
}
