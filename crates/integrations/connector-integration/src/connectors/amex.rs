pub mod transformers;

use std::fmt::Debug;

use common_enums::CurrencyUnit;
use common_utils::{
    consts::NO_ERROR_CODE,
    errors::CustomResult,
    events,
    ext_traits::XmlExt,
    request::{ConnectorRequestData, Method, RequestContent},
};
use domain_types::{
    connector_flow::Authorize, connector_types::*, errors,
    payment_method_data::PaymentMethodDataTypes, router_data::ConnectorSpecificConfig,
    router_data_v2::RouterDataV2, router_response_types::Response, types::Connectors,
};
use error_stack::ResultExt;
use hyperswitch_masking::Maskable;
use interfaces::{
    api::ConnectorCommon, connector_integration_v2::ConnectorIntegrationV2, connector_types,
    decode::BodyDecoding,
};
use serde::Serialize;
use transformers as amex;

use crate::{
    connectors::macros, finalize_connector_response, types::ResponseRouterData, utils,
    with_response_body,
};

const CARD_AUTH_PATH: &str = "/IPPayments/inter/CardAuthorization.do";
const REQUEST_PARAMETER: &str = "AuthorizationRequestParam=";
const CONTENT_TYPE: &str = "text/plain";
const ACCEPT: &str = "*/*";
const USER_AGENT: &str = "Hyperswitch-UCS/1.0";
const GCAG_MESSAGE: &str = "XML GCAG";

fn build_request_body<R: Serialize>(
    request: &R,
) -> CustomResult<Option<ConnectorRequestData>, errors::IntegrationError> {
    let xml = utils::serialize_to_xml_string_with_root("CardTransaction", request)?;
    let body = format!("{REQUEST_PARAMETER}{xml}");
    let typed = events::MaskedSerdeValue::from_masked_optional(request, "typed_connector_request");
    Ok(Some(ConnectorRequestData::new(
        RequestContent::RawBytes(body.into_bytes()),
        typed,
    )))
}

pub(crate) mod headers {
    pub(crate) const ORIGIN: &str = "origin";
    pub(crate) const COUNTRY: &str = "country";
    pub(crate) const REGION: &str = "region";
    pub(crate) const MESSAGE: &str = "message";
    pub(crate) const MERCH_NBR: &str = "MerchNbr";
    pub(crate) const RT_IND: &str = "RtInd";
    pub(crate) const CONTENT_TYPE: &str = "Content-Type";
    pub(crate) const ACCEPT: &str = "Accept";
    pub(crate) const USER_AGENT: &str = "User-Agent";
    pub(crate) const EXPECT: &str = "Expect";
}

#[derive(Debug, Clone)]
pub struct Amex<T: PaymentMethodDataTypes> {
    payment_method_type: std::marker::PhantomData<T>,
}

impl<T: PaymentMethodDataTypes> Amex<T> {
    pub const fn new() -> &'static Self {
        &Self {
            payment_method_type: std::marker::PhantomData,
        }
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> ConnectorCommon
    for Amex<T>
{
    fn id(&self) -> &'static str {
        "amex"
    }

    // GCAG's TransAmt is the integer minor-unit value in the verified card curl.
    fn get_currency_unit(&self) -> CurrencyUnit {
        CurrencyUnit::Minor
    }

    fn common_get_content_type(&self) -> &'static str {
        CONTENT_TYPE
    }

    fn base_url<'a>(&self, connectors: &'a Connectors) -> &'a str {
        connectors.amex.base_url.as_ref()
    }

    fn get_auth_header(
        &self,
        auth_type: &ConnectorSpecificConfig,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
        let auth = amex::AmexAuthType::try_from(auth_type).change_context(
            errors::IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            },
        )?;
        Ok(vec![
            (
                headers::MESSAGE.to_string(),
                GCAG_MESSAGE.to_string().into(),
            ),
            (headers::MERCH_NBR.to_string(), auth.merchant_id.into()),
            (headers::RT_IND.to_string(), auth.routing_indicator.into()),
        ])
    }

    fn build_error_response(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        _connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<domain_types::router_data::ErrorResponse, errors::ConnectorError> {
        if let Ok(body) = std::str::from_utf8(&res.response) {
            if let Ok(response) = body.trim().parse_xml::<amex::AmexAuthorizeResponse>() {
                with_response_body!(event_builder, response);
                let message = amex::action_code_message(&response.trans_act_cd).to_string();
                return Ok(domain_types::router_data::ErrorResponse {
                    status_code: res.status_code,
                    code: response.trans_act_cd.clone(),
                    message: message.clone(),
                    reason: Some(message),
                    connector_transaction_id: response.trans_id.clone(),
                    typed_connector_response: macros::serialize_typed_connector_payload(
                        &response,
                        "typed_connector_response",
                    ),
                    ..Default::default()
                });
            }
        }
        // GCAG may echo CardNbr in an XML error; never surface unparsed body text.
        let message = "Amex returned an unparseable error response";
        Ok(domain_types::router_data::ErrorResponse {
            status_code: res.status_code,
            code: NO_ERROR_CODE.to_string(),
            message: message.to_string(),
            reason: Some(message.to_string()),
            ..Default::default()
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> BodyDecoding
    for Amex<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentAuthorizeV2<T> for Amex<T>
{
}

// GCAG requires `AuthorizationRequestParam=` before the XML. The shared SoapXml
// macro validates the whole body as XML and rejects that required prefix.
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    ConnectorIntegrationV2<
        Authorize,
        PaymentFlowData,
        PaymentsAuthorizeData<T>,
        PaymentsResponseData,
    > for Amex<T>
{
    fn get_headers(
        &self,
        req: &RouterDataV2<
            Authorize,
            PaymentFlowData,
            PaymentsAuthorizeData<T>,
            PaymentsResponseData,
        >,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
        let auth = amex::AmexAuthType::try_from(&req.connector_config)?;
        let connection = &req.resource_common_data.connectors.amex;
        for (field_name, value) in [
            ("amex.origin", connection.origin.as_str()),
            ("amex.country", connection.country.as_str()),
            ("amex.region", connection.region.as_str()),
        ] {
            if value.trim().is_empty() {
                return Err(errors::IntegrationError::MissingRequiredField {
                    field_name,
                    context: Default::default(),
                }
                .into());
            }
        }
        if connection.country.len() != 3 || !connection.country.bytes().all(|c| c.is_ascii_digit())
        {
            return Err(errors::IntegrationError::InvalidDataFormat {
                field_name: "amex.country",
                context: Default::default(),
            }
            .into());
        }
        Ok(vec![
            (
                headers::CONTENT_TYPE.to_string(),
                CONTENT_TYPE.to_string().into(),
            ),
            (headers::ACCEPT.to_string(), ACCEPT.to_string().into()),
            (
                headers::USER_AGENT.to_string(),
                USER_AGENT.to_string().into(),
            ),
            (headers::EXPECT.to_string(), String::new().into()),
            (
                headers::ORIGIN.to_string(),
                connection.origin.clone().into(),
            ),
            (
                headers::COUNTRY.to_string(),
                connection.country.clone().into(),
            ),
            (
                headers::REGION.to_string(),
                connection.region.clone().into(),
            ),
            (
                headers::MESSAGE.to_string(),
                GCAG_MESSAGE.to_string().into(),
            ),
            (headers::MERCH_NBR.to_string(), auth.merchant_id.into()),
            (headers::RT_IND.to_string(), auth.routing_indicator.into()),
        ])
    }

    fn get_content_type(&self) -> &'static str {
        CONTENT_TYPE
    }
    fn get_http_method(&self) -> Method {
        Method::Post
    }

    fn get_url(
        &self,
        req: &RouterDataV2<
            Authorize,
            PaymentFlowData,
            PaymentsAuthorizeData<T>,
            PaymentsResponseData,
        >,
    ) -> CustomResult<String, errors::IntegrationError> {
        let base: &str = req.resource_common_data.connectors.amex.base_url.as_ref();
        Ok(format!("{}{}", base.trim_end_matches('/'), CARD_AUTH_PATH))
    }

    fn get_request_body(
        &self,
        req: &RouterDataV2<
            Authorize,
            PaymentFlowData,
            PaymentsAuthorizeData<T>,
            PaymentsResponseData,
        >,
    ) -> CustomResult<Option<ConnectorRequestData>, errors::IntegrationError> {
        build_request_body(&amex::AmexAuthorizeRequest::try_from(req)?)
    }

    fn handle_response_v2(
        &self,
        data: &RouterDataV2<
            Authorize,
            PaymentFlowData,
            PaymentsAuthorizeData<T>,
            PaymentsResponseData,
        >,
        event_builder: Option<&mut events::Event>,
        res: Response,
    ) -> CustomResult<
        RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        errors::ConnectorError,
    > {
        let xml = std::str::from_utf8(&res.response).change_context(
            utils::response_deserialization_fail(res.status_code, "amex: invalid UTF-8 response"),
        )?;
        let response: amex::AmexAuthorizeResponse =
            xml.parse_xml()
                .change_context(utils::response_handling_fail_for_connector(
                    res.status_code,
                    "amex",
                ))?;
        finalize_connector_response!(event_builder, response, data, res.status_code)
    }

    fn get_error_response_v2(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<domain_types::router_data::ErrorResponse, errors::ConnectorError> {
        self.build_error_response(res, event_builder, connector_config)
    }
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ConnectorServiceTrait<T> for Amex<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ValidationTrait for Amex<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::webhooks::IncomingWebhook for Amex<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::VerifyRedirectResponse for Amex<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::verification::SourceVerification for Amex<T>
{
}

crate::connectors::macros::macro_connector_payout_implementation!(
    connector: Amex,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize]
);

crate::connectors::macros::macro_connector_flow_status_impls!(
    connector: Amex,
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
        Capture,
        IncrementalAuthorization,
        CreateOrder,
        PostAuthenticate,
        PreAuthenticate,
        PSync,
        PaymentMethodToken,
        VoidPC,
        Void,
        RSync,
        Refund,
        VoidPostRefund,
        RepeatPayment,
        ServerAuthenticationToken,
        ServerSessionAuthenticationToken,
        SetupMandate,
        SubmitEvidence
    ],
);
