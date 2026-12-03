//! Directa24 payout connector registration and shared error handling.

#[cfg(test)]
mod test;
pub mod transformers;

use std::fmt::Debug;

use base64::Engine;
use common_enums::CurrencyUnit;
use common_utils::{
    consts::NO_ERROR_CODE,
    crypto::{self, SignMessage},
    errors::CustomResult,
    events,
    ext_traits::ByteSliceExt,
    types::FloatMajorUnit,
};
use domain_types::{
    connector_flow::{PayoutEligibility, PayoutGet, PayoutTransfer, PayoutVoid},
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::PaymentMethodDataTypes,
    payouts::payout_method_data::{Bank, PayoutMethodData},
    payouts::payouts_types::{
        PayoutEligibilityRequest, PayoutEligibilityResponse, PayoutFlowData, PayoutGetRequest,
        PayoutGetResponse, PayoutTransferRequest, PayoutTransferResponse, PayoutVoidRequest,
        PayoutVoidResponse,
    },
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_response_types::Response,
    types::Connectors,
};
use error_stack::ResultExt;
use hyperswitch_masking::{Mask, Maskable, PeekInterface};
use interfaces::{
    api::ConnectorCommon,
    connector_integration_v2::ConnectorIntegrationV2,
    connector_types::{
        PayoutEligibilityV2, PayoutGetV2, PayoutServiceTrait, PayoutTransferV2, PayoutVoidV2,
    },
};
use serde::Serialize;

use crate::{connectors::macros, types::ResponseRouterData, with_error_response_body};
use transformers::{
    D24EligibilityRequest, D24EligibilityResponse, D24PayoutErrorResponse, D24PayoutGetResponse,
    D24PayoutRequest, D24PayoutResponse, D24PayoutStatusRequest, D24PayoutVoidRequest,
    D24PayoutVoidResponse, D24ValidatorAuthType,
};

pub(crate) mod headers {
    pub(crate) const ACCEPT: &str = "Accept";
    pub(crate) const AUTHORIZATION: &str = "Authorization";
    pub(crate) const CONTENT_TYPE: &str = "Content-Type";
    pub(crate) const PAYLOAD_SIGNATURE: &str = "Payload-Signature";
    pub(crate) const USER_AGENT: &str = "User-Agent";
}

macros::create_all_prerequisites!(
    connector_name: D24Payouts,
    generic_type: T,
    api: [
        (
            flow: PayoutTransfer,
            request_body: D24PayoutRequest,
            response_body: D24PayoutResponse,
            router_data: RouterDataV2<PayoutTransfer, PayoutFlowData, PayoutTransferRequest<T>, PayoutTransferResponse>,
        ),
        (
            flow: PayoutGet,
            request_body: D24PayoutStatusRequest,
            response_body: D24PayoutGetResponse,
            router_data: RouterDataV2<PayoutGet, PayoutFlowData, PayoutGetRequest, PayoutGetResponse>,
        ),
        (
            flow: PayoutVoid,
            request_body: D24PayoutVoidRequest,
            response_body: D24PayoutVoidResponse,
            router_data: RouterDataV2<PayoutVoid, PayoutFlowData, PayoutVoidRequest, PayoutVoidResponse>,
        ),
        (
            flow: PayoutEligibility,
            request_body: D24EligibilityRequest,
            response_body: D24EligibilityResponse,
            router_data: RouterDataV2<PayoutEligibility, PayoutFlowData, PayoutEligibilityRequest<T>, PayoutEligibilityResponse>,
        )
    ],
    amount_converters: [amount_converter: FloatMajorUnit],
    member_functions: {
        pub fn build_headers<F, Req, Res>(
            &self,
            req: &RouterDataV2<F, PayoutFlowData, Req, Res>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError>
        where
            Self: ConnectorIntegrationV2<F, PayoutFlowData, Req, Res>,
        {
            let auth = transformers::D24PayoutAuthType::try_from(&req.connector_config)?;
            let body = self.get_request_body(req)?.ok_or_else(|| {
                IntegrationError::RequestEncodingFailed {
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "D24 cashout request body was unavailable while building the payload signature"
                                .to_owned(),
                        ),
                        suggested_action: Some(
                            "Ensure the local bank transfer request can be serialized before sending it"
                                .to_owned(),
                        ),
                        doc_url: None,
                    },
                }
            })?;
            let payload = body.content.get_inner_value();
            let signature = crypto::HmacSha256::sign_message(
                &crypto::HmacSha256,
                auth.signature.peek().as_bytes(),
                payload.peek().as_bytes(),
            )
            .change_context(IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "D24 cashout payload signature generation failed".to_owned(),
                    ),
                    suggested_action: Some(
                        "Verify the configured D24 cashout signature and request payload encoding"
                            .to_owned(),
                    ),
                    doc_url: Some(
                        "https://docs.d24.com/api-reference/cashouts-api/security-aspects/calculating-the-payload-signature"
                            .to_owned(),
                    ),
                },
            })?;

            let basic_credentials = format!("{}:{}", auth.login.peek(), auth.pass.peek());
            Ok(vec![
                (
                    headers::CONTENT_TYPE.to_owned(),
                    self.common_get_content_type().to_owned().into(),
                ),
                (headers::ACCEPT.to_owned(), "*/*".to_owned().into()),
                (
                    headers::AUTHORIZATION.to_owned(),
                    format!(
                        "Basic {}",
                        common_utils::consts::BASE64_ENGINE.encode(basic_credentials)
                    )
                    .into_masked(),
                ),
                (
                    headers::PAYLOAD_SIGNATURE.to_owned(),
                    hex::encode(signature).into_masked(),
                ),
                (headers::USER_AGENT.to_owned(), "HyperSwitchPrism".to_owned().into()),
            ])
        }

        pub fn build_validator_headers<F, Req, Res>(
            &self,
            req: &RouterDataV2<F, PayoutFlowData, Req, Res>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError>
        where
            Self: ConnectorIntegrationV2<F, PayoutFlowData, Req, Res>,
        {
            let auth = D24ValidatorAuthType::try_from(&req.connector_config)?;
            let body = self.get_request_body(req)?.ok_or_else(|| IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    additional_context: Some("D24 eligibility body was unavailable while signing the request".to_owned()),
                    suggested_action: Some("Ensure the local bank eligibility request can be serialized".to_owned()),
                    doc_url: None,
                },
            })?;
            let date = common_utils::date_time::now().assume_utc().format(time::macros::format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]Z")).change_context(IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext { additional_context: Some("D24 eligibility timestamp formatting failed".to_owned()), ..Default::default() },
            })?;
            let payload = body.content.get_inner_value();
            let message = transformers::validator_signature_message(
                &date,
                auth.login.peek(),
                payload.peek(),
            );
            let signature = crypto::HmacSha256::sign_message(
                &crypto::HmacSha256,
                auth.signature.peek().as_bytes(),
                message.as_bytes(),
            ).change_context(IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    additional_context: Some("D24 eligibility request signature generation failed".to_owned()),
                    suggested_action: Some("Verify D24 validator credentials and payload serialization".to_owned()),
                    doc_url: Some("https://docs.d24.com/api-reference/cashouts-api/validate-bank-accounts/security-aspects/calculating-the-signature".to_owned()),
                },
            })?;
            Ok(vec![
                (headers::CONTENT_TYPE.to_owned(), self.common_get_content_type().to_owned().into()),
                (headers::ACCEPT.to_owned(), "*/*".to_owned().into()),
                ("X-Date".to_owned(), date.into()),
                ("X-Login".to_owned(), auth.login.peek().clone().into_masked()),
                (headers::AUTHORIZATION.to_owned(), format!("D24 {}", hex::encode(signature)).into_masked()),
            ])
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> ConnectorCommon
    for D24Payouts<T>
{
    fn id(&self) -> &'static str {
        "d24"
    }

    fn get_currency_unit(&self) -> CurrencyUnit {
        CurrencyUnit::Base
    }

    fn common_get_content_type(&self) -> &'static str {
        "application/json"
    }

    fn base_url<'a>(&self, connectors: &'a Connectors) -> &'a str {
        &connectors.d24.base_url
    }

    fn build_error_response(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        _connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, ConnectorError> {
        let response: D24PayoutErrorResponse = res
            .response
            .parse_struct("D24PayoutErrorResponse")
            .change_context(crate::utils::response_deserialization_fail(
                res.status_code,
                "d24 payouts: response body did not match a documented error shape",
            ))?;

        with_error_response_body!(event_builder, response);

        let body = response.body();
        let message = body
            .message
            .clone()
            .or_else(|| body.description.clone())
            .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string());
        let code = body
            .code
            .as_ref()
            .or(body.reason_code.as_ref())
            .and_then(transformers::json_value_to_string)
            .unwrap_or_else(|| NO_ERROR_CODE.to_string());
        let reason = body
            .reason
            .clone()
            .or_else(|| {
                body.reason_code
                    .as_ref()
                    .and_then(transformers::json_value_to_string)
            })
            .or_else(|| {
                body.details
                    .as_ref()
                    .and_then(transformers::json_value_to_string)
            })
            .or_else(|| Some(message.clone()));

        Ok(ErrorResponse {
            status_code: res.status_code,
            code,
            message,
            reason,
            attempt_status: match res.status_code {
                408 | 409 | 425 | 429 => None,
                400..=499 => Some(FlowStatus::Payout(common_enums::PayoutStatus::Failure)),
                _ => Some(FlowStatus::Payout(common_enums::PayoutStatus::Pending)),
            },
            connector_transaction_id: None,
            network_decline_code: None,
            network_advice_code: None,
            network_error_message: None,
            typed_connector_response: macros::serialize_typed_connector_payload(
                &response,
                "typed_connector_response",
            ),
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> PayoutServiceTrait<T>
    for D24Payouts<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> PayoutTransferV2<T>
    for D24Payouts<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> PayoutGetV2
    for D24Payouts<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> PayoutVoidV2
    for D24Payouts<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> PayoutEligibilityV2<T>
    for D24Payouts<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: D24Payouts,
    curl_request: Json(D24EligibilityRequest),
    curl_response: D24EligibilityResponse,
    flow_name: PayoutEligibility,
    resource_common_data: PayoutFlowData,
    flow_request: PayoutEligibilityRequest<T>,
    flow_response: PayoutEligibilityResponse,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_url(
            &self,
            req: &RouterDataV2<PayoutEligibility, PayoutFlowData, PayoutEligibilityRequest<T>, PayoutEligibilityResponse>,
        ) -> CustomResult<String, IntegrationError> {
            let is_pix_key = matches!(
                req.request.payout_method_data.as_ref(),
                Some(PayoutMethodData::Bank(Bank::LocalBankTransfer(bank)))
                    if bank.bank_code.as_deref().and_then(|code| code.parse::<u32>().ok()).is_some_and(|code| (10000..=10003).contains(&code))
            );
            let path = if is_pix_key {
                "/v5/account/pix_key/validate"
            } else {
                "/v5/account/validate"
            };
            Ok(format!("{}{path}", self.base_url(&req.resource_common_data.connectors).trim_end_matches('/')))
        }

        fn get_headers(
            &self,
            req: &RouterDataV2<PayoutEligibility, PayoutFlowData, PayoutEligibilityRequest<T>, PayoutEligibilityResponse>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_validator_headers(req)
        }

    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: D24Payouts,
    curl_request: Json(D24PayoutRequest),
    curl_response: D24PayoutResponse,
    flow_name: PayoutTransfer,
    resource_common_data: PayoutFlowData,
    flow_request: PayoutTransferRequest<T>,
    flow_response: PayoutTransferResponse,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_url(
            &self,
            req: &RouterDataV2<
                PayoutTransfer,
                PayoutFlowData,
                PayoutTransferRequest<T>,
                PayoutTransferResponse,
            >,
        ) -> CustomResult<String, IntegrationError> {
            Ok(format!(
                "{}/v3/cashout",
                self.base_url(&req.resource_common_data.connectors)
                    .trim_end_matches('/')
            ))
        }

        fn get_headers(
            &self,
            req: &RouterDataV2<
                PayoutTransfer,
                PayoutFlowData,
                PayoutTransferRequest<T>,
                PayoutTransferResponse,
            >,
        ) -> CustomResult<
            Vec<(String, Maskable<String>)>,
            IntegrationError,
        >
        where
            Self: ConnectorIntegrationV2<
                PayoutTransfer,
                PayoutFlowData,
                PayoutTransferRequest<T>,
                PayoutTransferResponse,
            >,
        {
            self.build_headers(req)
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: D24Payouts,
    curl_request: Json(D24PayoutVoidRequest),
    curl_response: D24PayoutVoidResponse,
    flow_name: PayoutVoid,
    resource_common_data: PayoutFlowData,
    flow_request: PayoutVoidRequest,
    flow_response: PayoutVoidResponse,
    http_method: Delete,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_url(
            &self,
            req: &RouterDataV2<PayoutVoid, PayoutFlowData, PayoutVoidRequest, PayoutVoidResponse>,
        ) -> CustomResult<String, IntegrationError> {
            Ok(format!(
                "{}/v3/cashout/cancel",
                self.base_url(&req.resource_common_data.connectors)
                    .trim_end_matches('/')
            ))
        }

        fn get_headers(
            &self,
            req: &RouterDataV2<PayoutVoid, PayoutFlowData, PayoutVoidRequest, PayoutVoidResponse>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers(req)
        }
    }
);

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: D24Payouts,
    curl_request: Json(D24PayoutStatusRequest),
    curl_response: D24PayoutGetResponse,
    flow_name: PayoutGet,
    resource_common_data: PayoutFlowData,
    flow_request: PayoutGetRequest,
    flow_response: PayoutGetResponse,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_url(
            &self,
            req: &RouterDataV2<PayoutGet, PayoutFlowData, PayoutGetRequest, PayoutGetResponse>,
        ) -> CustomResult<String, IntegrationError> {
            Ok(format!(
                "{}/v3/cashout/status",
                self.base_url(&req.resource_common_data.connectors)
                    .trim_end_matches('/')
            ))
        }

        fn get_headers(
            &self,
            req: &RouterDataV2<PayoutGet, PayoutFlowData, PayoutGetRequest, PayoutGetResponse>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            self.build_headers(req)
        }
    }
);

macros::macro_connector_payout_implementation!(
    connector: D24Payouts,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    payout_flows: [
        PayoutCreate,
        PayoutStage,
        PayoutCreateLink,
        PayoutCreateRecipient,
        PayoutEnrollDisburseAccount
    ]
);

macros::macro_connector_flow_status_impls!(
    connector: D24Payouts,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    not_implemented: [ServerAuthenticationToken]
);
