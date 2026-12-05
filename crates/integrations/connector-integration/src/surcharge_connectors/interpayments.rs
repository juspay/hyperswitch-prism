pub mod transformers;

use crate::{
    common_macros, finalize_connector_response, types::ResponseRouterData, with_error_response_body,
};
use common_utils::{
    consts::NO_ERROR_MESSAGE,
    errors::CustomResult,
    events,
    ext_traits::ByteSliceExt,
    request::{Method, RequestBuilder},
};
use domain_types::{
    connector_flow::{
        SurchargeCalculate, SurchargePaymentSucceeded, SurchargeRefundComplete,
        SurchargeRefundInit, SurchargeRefundSucceeded,
    },
    errors::{ConnectorError, IntegrationError, ResponseTransformationErrorContext},
    router_data::{ConnectorSpecificConfig, ErrorResponse},
    router_data_v2::RouterDataV2,
    router_response_types::Response,
    surcharge::surcharge_types::{
        SurchargeCalculateRequest, SurchargeCalculateResponse, SurchargeFlowData,
        SurchargePaymentSucceededRequest, SurchargePaymentSucceededResponse,
        SurchargeRefundCompleteRequest, SurchargeRefundCompleteResponse,
        SurchargeRefundInitRequest, SurchargeRefundInitResponse, SurchargeRefundSucceededRequest,
        SurchargeRefundSucceededResponse,
    },
    types::Connectors,
};
use error_stack::ResultExt;
use hyperswitch_masking::{Mask, Maskable, PeekInterface};
use interfaces::{
    api::ConnectorCommon,
    connector_integration_v2::ConnectorIntegrationV2,
    connector_types::{
        SurchargeCalculateV2, SurchargePaymentSucceededV2, SurchargeRefundCompleteV2,
        SurchargeRefundInitV2, SurchargeRefundSucceededV2, SurchargeServiceTrait, ValidationTrait,
    },
};
use transformers::{
    InterPaymentsSurchargeRequest, InterPaymentsSurchargeResponse, InterpaymentsAuthType,
    InterpaymentsErrorResponse,
};

pub(crate) mod headers {
    pub(crate) const CONTENT_TYPE: &str = "Content-Type";
    pub(crate) const AUTHORIZATION: &str = "Authorization";
    pub(crate) const ACCEPT: &str = "Accept";
}
pub struct InterPayments;

impl InterPayments {
    pub const fn new() -> &'static Self {
        &Self
    }
}

impl ConnectorCommon for InterPayments {
    fn id(&self) -> &'static str {
        "interpayments"
    }

    fn get_currency_unit(&self) -> common_enums::CurrencyUnit {
        common_enums::CurrencyUnit::Base
    }

    fn base_url<'a>(&self, connectors: &'a Connectors) -> &'a str {
        &connectors.interpayments.base_url
    }

    fn get_auth_header(
        &self,
        auth_type: &ConnectorSpecificConfig,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
        let auth = InterpaymentsAuthType::try_from(auth_type).change_context(
            IntegrationError::FailedToObtainAuthType {
                context: domain_types::errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Failed to obtain InterPayments authentication credentials".to_string(),
                    ),
                    suggested_action: None,
                    doc_url: None,
                },
            },
        )?;
        Ok(vec![(
            headers::AUTHORIZATION.to_string(),
            format!("Bearer {}", auth.api_key.peek()).into_masked(),
        )])
    }

    fn build_error_response(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        _connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, ConnectorError> {
        let response: InterpaymentsErrorResponse = res
            .response
            .parse_struct("InterpaymentsErrorResponse")
            .change_context(
                crate::utils::response_deserialization_fail(
                    res.status_code,
                    "interpayments: response body did not match the expected format; confirm API version and connector documentation.",
                ),
            )?;

        with_error_response_body!(event_builder, response);

        let typed = crate::connectors::macros::serialize_typed_connector_payload(
            &response,
            "typed_connector_response",
        );
        let (code, message, reason) = match response {
            InterpaymentsErrorResponse::Api(error) => (
                error.reason_code,
                error.message.unwrap_or(NO_ERROR_MESSAGE.to_string()),
                error.reason,
            ),
            InterpaymentsErrorResponse::Validation(error) => {
                let message = error
                    .error
                    .into_iter()
                    .flat_map(|(field, messages)| {
                        messages
                            .into_iter()
                            .map(move |message| format!("{field}: {message}"))
                    })
                    .collect::<Vec<_>>()
                    .join("; ");
                let message = if message.is_empty() {
                    NO_ERROR_MESSAGE.to_string()
                } else {
                    message
                };
                (
                    "VALIDATION_ERROR".to_string(),
                    message.clone(),
                    Some(message),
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
}

common_macros::create_amount_converter_wrapper!(connector_name: InterPayments, amount_type: FloatMajorUnit);

impl ValidationTrait for InterPayments {}
impl SurchargeServiceTrait for InterPayments {}
impl SurchargeCalculateV2 for InterPayments {}
impl SurchargePaymentSucceededV2 for InterPayments {}
impl SurchargeRefundSucceededV2 for InterPayments {}
impl SurchargeRefundInitV2 for InterPayments {}
impl SurchargeRefundCompleteV2 for InterPayments {}

impl InterPayments {
    pub fn connector_base_url_payments<'a, F, Req, Res>(
        &self,
        req: &'a RouterDataV2<F, SurchargeFlowData, Req, Res>,
    ) -> &'a str {
        &req.resource_common_data.connectors.interpayments.base_url
    }
}

macro_rules! impl_surcharge_refund_flow {
    ($flow:ty, $request:ty, $response:ty, $wire_request:ty, $wire_response:ty, $path:literal) => {
        impl ConnectorIntegrationV2<$flow, SurchargeFlowData, $request, $response>
            for InterPayments
        {
            fn get_url(
                &self,
                req: &RouterDataV2<$flow, SurchargeFlowData, $request, $response>,
            ) -> CustomResult<String, IntegrationError> {
                Ok(format!(
                    "{}{}",
                    self.connector_base_url_payments(req),
                    $path
                ))
            }

            fn get_headers(
                &self,
                req: &RouterDataV2<$flow, SurchargeFlowData, $request, $response>,
            ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
                let mut headers = vec![
                    (
                        headers::CONTENT_TYPE.to_string(),
                        "application/json".to_string().into(),
                    ),
                    (
                        headers::ACCEPT.to_string(),
                        "application/json".to_string().into(),
                    ),
                ];
                headers.append(&mut self.get_auth_header(&req.connector_config)?);
                Ok(headers)
            }

            fn get_content_type(&self) -> &'static str {
                "application/json"
            }

            fn get_request_body(
                &self,
                req: &RouterDataV2<$flow, SurchargeFlowData, $request, $response>,
            ) -> CustomResult<Option<common_utils::request::ConnectorRequestData>, IntegrationError>
            {
                let request: $wire_request = req.try_into()?;
                let typed = events::MaskedSerdeValue::from_masked_optional(
                    &request,
                    "typed_connector_request",
                );
                Ok(Some(common_utils::request::ConnectorRequestData::new(
                    common_utils::request::RequestContent::Json(Box::new(request)),
                    typed,
                )))
            }

            fn build_request_v2(
                &self,
                req: &RouterDataV2<$flow, SurchargeFlowData, $request, $response>,
            ) -> CustomResult<Option<common_utils::request::Request>, IntegrationError> {
                let request_data = self.get_request_body(req)?;
                let (body, typed_request_value) = match request_data {
                    Some(data) => (
                        Some(data.content),
                        data.typed_request.map(|value| value.inner().clone()),
                    ),
                    None => (None, None),
                };
                Ok(Some(
                    RequestBuilder::new()
                        .method(Method::Post)
                        .url(self.get_url(req)?.as_str())
                        .attach_default_headers()
                        .headers(self.get_headers(req)?)
                        .set_optional_body(body)
                        .set_typed_connector_request(typed_request_value)
                        .build(),
                ))
            }

            fn handle_response_v2(
                &self,
                data: &RouterDataV2<$flow, SurchargeFlowData, $request, $response>,
                event_builder: Option<&mut events::Event>,
                res: Response,
            ) -> CustomResult<
                RouterDataV2<$flow, SurchargeFlowData, $request, $response>,
                ConnectorError,
            > {
                let response: $wire_response = res
                    .response
                    .parse_struct(stringify!($wire_response))
                    .change_context(ConnectorError::ResponseDeserializationFailed {
                        context: ResponseTransformationErrorContext {
                            http_status_code: Some(res.status_code),
                            additional_context: Some(format!(
                                "Failed to parse InterPayments {} response",
                                stringify!($flow)
                            )),
                        },
                    })?;
                finalize_connector_response!(event_builder, response, data, res.status_code)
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
    };
}

impl_surcharge_refund_flow!(
    SurchargeRefundInit,
    SurchargeRefundInitRequest,
    SurchargeRefundInitResponse,
    transformers::InterPaymentsSurchargeRefundInitRequest,
    transformers::InterPaymentsSurchargeRefundInitResponse,
    "/ch/refund/init"
);
impl_surcharge_refund_flow!(
    SurchargeRefundComplete,
    SurchargeRefundCompleteRequest,
    SurchargeRefundCompleteResponse,
    transformers::InterPaymentsSurchargeRefundCompleteRequest,
    transformers::InterPaymentsSurchargeRefundCompleteResponse,
    "/ch/refund/complete"
);

impl
    ConnectorIntegrationV2<
        SurchargeCalculate,
        SurchargeFlowData,
        SurchargeCalculateRequest,
        SurchargeCalculateResponse,
    > for InterPayments
{
    fn get_headers(
        &self,
        req: &RouterDataV2<
            SurchargeCalculate,
            SurchargeFlowData,
            SurchargeCalculateRequest,
            SurchargeCalculateResponse,
        >,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
        let mut headers = vec![(
            headers::CONTENT_TYPE.to_string(),
            ConnectorIntegrationV2::<
                SurchargeCalculate,
                SurchargeFlowData,
                SurchargeCalculateRequest,
                SurchargeCalculateResponse,
            >::get_content_type(self)
            .to_string()
            .into(),
        )];

        let mut auth_header = self.get_auth_header(&req.connector_config)?;
        headers.append(&mut auth_header);
        Ok(headers)
    }

    fn get_content_type(&self) -> &'static str {
        "application/json"
    }

    fn get_url(
        &self,
        req: &RouterDataV2<
            SurchargeCalculate,
            SurchargeFlowData,
            SurchargeCalculateRequest,
            SurchargeCalculateResponse,
        >,
    ) -> CustomResult<String, IntegrationError> {
        Ok(format!("{}/ch", self.connector_base_url_payments(req)))
    }

    fn get_request_body(
        &self,
        req: &RouterDataV2<
            SurchargeCalculate,
            SurchargeFlowData,
            SurchargeCalculateRequest,
            SurchargeCalculateResponse,
        >,
    ) -> CustomResult<Option<common_utils::request::ConnectorRequestData>, IntegrationError> {
        let request = InterPaymentsSurchargeRequest::try_from(req)?;
        let typed =
            events::MaskedSerdeValue::from_masked_optional(&request, "typed_connector_request");
        Ok(Some(common_utils::request::ConnectorRequestData::new(
            common_utils::request::RequestContent::Json(Box::new(request)),
            typed,
        )))
    }

    fn build_request_v2(
        &self,
        req: &RouterDataV2<
            SurchargeCalculate,
            SurchargeFlowData,
            SurchargeCalculateRequest,
            SurchargeCalculateResponse,
        >,
    ) -> CustomResult<Option<common_utils::request::Request>, IntegrationError> {
        let request_data = self.get_request_body(req)?;
        let (body, typed_request_value) = match request_data {
            Some(data) => (
                Some(data.content),
                data.typed_request.map(|msv| msv.inner().clone()),
            ),
            None => (None, None),
        };
        Ok(Some(
            RequestBuilder::new()
                .method(Method::Post)
                .url(self.get_url(req)?.as_str())
                .attach_default_headers()
                .headers(self.get_headers(req)?)
                .set_optional_body(body)
                .set_typed_connector_request(typed_request_value)
                .build(),
        ))
    }

    fn handle_response_v2(
        &self,
        data: &RouterDataV2<
            SurchargeCalculate,
            SurchargeFlowData,
            SurchargeCalculateRequest,
            SurchargeCalculateResponse,
        >,
        event_builder: Option<&mut events::Event>,
        res: Response,
    ) -> CustomResult<
        RouterDataV2<
            SurchargeCalculate,
            SurchargeFlowData,
            SurchargeCalculateRequest,
            SurchargeCalculateResponse,
        >,
        ConnectorError,
    > {
        let response: InterPaymentsSurchargeResponse = res
            .response
            .parse_struct("InterPaymentsSurchargeResponse")
            .change_context(ConnectorError::ResponseDeserializationFailed {
                context: ResponseTransformationErrorContext {
                    http_status_code: Some(res.status_code),
                    additional_context: Some("Failed to parse interpayments calculate surcharge response; expected JSON with status and data fields".to_string()),
                },
            })?;

        finalize_connector_response!(event_builder, response, data, res.status_code)
    }
    fn get_error_response_v2(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        _connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, ConnectorError> {
        self.build_error_response(res, event_builder, _connector_config)
    }
}

impl
    ConnectorIntegrationV2<
        SurchargePaymentSucceeded,
        SurchargeFlowData,
        SurchargePaymentSucceededRequest,
        SurchargePaymentSucceededResponse,
    > for InterPayments
{
    fn get_url(
        &self,
        req: &RouterDataV2<
            SurchargePaymentSucceeded,
            SurchargeFlowData,
            SurchargePaymentSucceededRequest,
            SurchargePaymentSucceededResponse,
        >,
    ) -> CustomResult<String, IntegrationError> {
        Ok(format!("{}/ch/sale", self.connector_base_url_payments(req)))
    }

    fn get_headers(
        &self,
        req: &RouterDataV2<
            SurchargePaymentSucceeded,
            SurchargeFlowData,
            SurchargePaymentSucceededRequest,
            SurchargePaymentSucceededResponse,
        >,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
        let mut headers = vec![(
            headers::CONTENT_TYPE.to_string(),
            ConnectorIntegrationV2::<
                SurchargePaymentSucceeded,
                SurchargeFlowData,
                SurchargePaymentSucceededRequest,
                SurchargePaymentSucceededResponse,
            >::get_content_type(self)
            .to_string()
            .into(),
        )];

        let mut auth_header = self.get_auth_header(&req.connector_config)?;
        headers.append(&mut auth_header);
        Ok(headers)
    }

    fn get_content_type(&self) -> &'static str {
        "application/json"
    }

    fn build_request_v2(
        &self,
        req: &RouterDataV2<
            SurchargePaymentSucceeded,
            SurchargeFlowData,
            SurchargePaymentSucceededRequest,
            SurchargePaymentSucceededResponse,
        >,
    ) -> CustomResult<Option<common_utils::request::Request>, IntegrationError> {
        let request_data = self.get_request_body(req)?;
        let (body, typed_request_value) = match request_data {
            Some(data) => (
                Some(data.content),
                data.typed_request.map(|msv| msv.inner().clone()),
            ),
            None => (None, None),
        };
        Ok(Some(
            RequestBuilder::new()
                .method(Method::Post)
                .url(self.get_url(req)?.as_str())
                .attach_default_headers()
                .headers(self.get_headers(req)?)
                .set_optional_body(body)
                .set_typed_connector_request(typed_request_value)
                .build(),
        ))
    }

    fn get_request_body(
        &self,
        req: &RouterDataV2<
            SurchargePaymentSucceeded,
            SurchargeFlowData,
            SurchargePaymentSucceededRequest,
            SurchargePaymentSucceededResponse,
        >,
    ) -> CustomResult<Option<common_utils::request::ConnectorRequestData>, IntegrationError> {
        let request = transformers::InterPaymentsPaymentSucceededRequest::from(req);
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
            SurchargePaymentSucceeded,
            SurchargeFlowData,
            SurchargePaymentSucceededRequest,
            SurchargePaymentSucceededResponse,
        >,
        event_builder: Option<&mut events::Event>,
        res: Response,
    ) -> CustomResult<
        RouterDataV2<
            SurchargePaymentSucceeded,
            SurchargeFlowData,
            SurchargePaymentSucceededRequest,
            SurchargePaymentSucceededResponse,
        >,
        ConnectorError,
    > {
        let response: transformers::InterPaymentsPaymentSucceededResponse = res
            .response
            .parse_struct("InterPaymentsPaymentSucceededResponse")
            .change_context(ConnectorError::ResponseDeserializationFailed {
                context: ResponseTransformationErrorContext {
                    http_status_code: Some(res.status_code),
                    additional_context: Some(
                        "Failed to parse interpayments payment succeeded response".to_string(),
                    ),
                },
            })?;

        use domain_types::connector_types::RawConnectorRequestResponse;
        let masked =
            events::MaskedSerdeValue::from_masked_optional(&response, "connector_response");
        let typed_response = masked.clone().and_then(|msv| {
            events::TypedConnectorResponse::from_masked(msv, &response, "typed_connector_response")
        });
        if let Some(ref msv) = masked {
            if let Some(evt) = event_builder {
                evt.response_data = Some(msv.clone());
            }
        }

        let response_data = SurchargePaymentSucceededResponse {
            status_code: res.status_code,
        };

        let mut data = data.clone();
        data.response = Ok(response_data);
        data.resource_common_data
            .set_typed_connector_response(typed_response);
        Ok(data)
    }

    fn get_error_response_v2(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        _connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, ConnectorError> {
        self.build_error_response(res, event_builder, _connector_config)
    }
}

impl
    ConnectorIntegrationV2<
        SurchargeRefundSucceeded,
        SurchargeFlowData,
        SurchargeRefundSucceededRequest,
        SurchargeRefundSucceededResponse,
    > for InterPayments
{
    fn get_url(
        &self,
        req: &RouterDataV2<
            SurchargeRefundSucceeded,
            SurchargeFlowData,
            SurchargeRefundSucceededRequest,
            SurchargeRefundSucceededResponse,
        >,
    ) -> CustomResult<String, IntegrationError> {
        Ok(format!(
            "{}/ch/refund",
            self.connector_base_url_payments(req)
        ))
    }

    fn get_headers(
        &self,
        req: &RouterDataV2<
            SurchargeRefundSucceeded,
            SurchargeFlowData,
            SurchargeRefundSucceededRequest,
            SurchargeRefundSucceededResponse,
        >,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
        let mut headers = vec![(
            headers::CONTENT_TYPE.to_string(),
            ConnectorIntegrationV2::<
                SurchargeRefundSucceeded,
                SurchargeFlowData,
                SurchargeRefundSucceededRequest,
                SurchargeRefundSucceededResponse,
            >::get_content_type(self)
            .to_string()
            .into(),
        )];

        let mut auth_header = self.get_auth_header(&req.connector_config)?;
        headers.append(&mut auth_header);
        Ok(headers)
    }

    fn get_content_type(&self) -> &'static str {
        "application/json"
    }

    fn build_request_v2(
        &self,
        req: &RouterDataV2<
            SurchargeRefundSucceeded,
            SurchargeFlowData,
            SurchargeRefundSucceededRequest,
            SurchargeRefundSucceededResponse,
        >,
    ) -> CustomResult<Option<common_utils::request::Request>, IntegrationError> {
        let request_data = self.get_request_body(req)?;
        let (body, typed_request_value) = match request_data {
            Some(data) => (
                Some(data.content),
                data.typed_request.map(|msv| msv.inner().clone()),
            ),
            None => (None, None),
        };
        Ok(Some(
            RequestBuilder::new()
                .method(Method::Post)
                .url(self.get_url(req)?.as_str())
                .attach_default_headers()
                .headers(self.get_headers(req)?)
                .set_optional_body(body)
                .set_typed_connector_request(typed_request_value)
                .build(),
        ))
    }

    fn get_request_body(
        &self,
        req: &RouterDataV2<
            SurchargeRefundSucceeded,
            SurchargeFlowData,
            SurchargeRefundSucceededRequest,
            SurchargeRefundSucceededResponse,
        >,
    ) -> CustomResult<Option<common_utils::request::ConnectorRequestData>, IntegrationError> {
        let request = transformers::InterPaymentsRefundSucceededRequest::from(req);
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
            SurchargeRefundSucceeded,
            SurchargeFlowData,
            SurchargeRefundSucceededRequest,
            SurchargeRefundSucceededResponse,
        >,
        event_builder: Option<&mut events::Event>,
        res: Response,
    ) -> CustomResult<
        RouterDataV2<
            SurchargeRefundSucceeded,
            SurchargeFlowData,
            SurchargeRefundSucceededRequest,
            SurchargeRefundSucceededResponse,
        >,
        ConnectorError,
    > {
        let response: transformers::InterPaymentsRefundSucceededResponse = res
            .response
            .parse_struct("InterPaymentsRefundSucceededResponse")
            .change_context(ConnectorError::ResponseDeserializationFailed {
                context: ResponseTransformationErrorContext {
                    http_status_code: Some(res.status_code),
                    additional_context: Some(
                        "Failed to parse interpayments refund succeeded response".to_string(),
                    ),
                },
            })?;

        use domain_types::connector_types::RawConnectorRequestResponse;
        let masked =
            events::MaskedSerdeValue::from_masked_optional(&response, "connector_response");
        let typed_response = masked.clone().and_then(|msv| {
            events::TypedConnectorResponse::from_masked(msv, &response, "typed_connector_response")
        });
        if let Some(ref msv) = masked {
            if let Some(evt) = event_builder {
                evt.response_data = Some(msv.clone());
            }
        }

        let response_data = SurchargeRefundSucceededResponse {
            status_code: res.status_code,
        };

        let mut data = data.clone();
        data.response = Ok(response_data);
        data.resource_common_data
            .set_typed_connector_response(typed_response);
        Ok(data)
    }

    fn get_error_response_v2(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        _connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, ConnectorError> {
        self.build_error_response(res, event_builder, _connector_config)
    }
}
