//! Elavon 3D Secure 2 through Elavon's own 3DS Server, server to server.
//!
//! Converge's XML API cannot authenticate a card itself: it takes the results of a 3DS run on
//! the payment (`ssl_eci_ind`, `ssl_3dsecure_value`, ...). Elavon runs that 3DS on its 3DS
//! Server (`secondary_base_url`), reached with the bearer token Converge issues for the
//! terminal through `EFSTOKEN`:
//!
//! 1. `ServerAuthenticationToken`: `EFSTOKEN` on `processxml.do` returns `ssl_3ds2_token`.
//! 2. `PreAuthenticate`: `POST /3ds2/authenticate`. `transStatus` Y or A is a frictionless
//!    result; C returns the ACS challenge (`acsURL` + `creq`) to post from the browser.
//! 3. `PostAuthenticate`: after the ACS posts `cres` back, `GET
//!    /3ds2/challenge_result/{threeDSServerTransID}` returns the challenge result.
//! 4. `Authorize` sends the result on `ccsale`/`ccauthonly`.
//!
//! <https://developer.elavon.com/products/xml-api/v1/3d-secure-2>
//! <https://developer.elavon.com/products/3dsecure2/v1/server-to-server-steps>

use std::collections::HashMap;

use base64::Engine;
use common_enums::{AttemptStatus, TransactionStatus};
use common_utils::types::SemanticVersion;
use domain_types::{
    connector_flow::{PostAuthenticate, PreAuthenticate, ServerAuthenticationToken},
    connector_types::{
        PaymentFlowData, PaymentsPostAuthenticateData, PaymentsPreAuthenticateData,
        PaymentsResponseData, ResponseId, ServerAuthenticationTokenRequestData,
        ServerAuthenticationTokenResponseData,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes, RawCardNumber},
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_request_types::AuthenticationData,
    router_response_types::RedirectForm,
};
use error_stack::{report, ResultExt};
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret, WithoutType};
use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

use super::{transformers::ElavonAuthType, ElavonRouterData};
use crate::types::ResponseRouterData;

/// Converge's 3DS2 server protocol range. `messageVersion` must not exceed the end version.
const CLIENT_START_PROTOCOL_VERSION: &str = "2.1.0";
const CLIENT_END_PROTOCOL_VERSION: &str = "2.2.0";
/// Browser-based payment authentication.
const DEVICE_CHANNEL_BROWSER: &str = "02";
const MESSAGE_CATEGORY_PAYMENT: &str = "01";
const TRANS_TYPE_GOODS_AND_SERVICES: &str = "01";
const AUTHENTICATION_IND_PAYMENT: &str = "01";
const CHALLENGE_IND_NO_PREFERENCE: &str = "01";
/// The 3DS Method (device fingerprint) was not run.
const THREE_DS_COMP_IND_UNAVAILABLE: &str = "U";
/// Used when Converge returns no expiry with the EFS token. The token lives about 10 minutes.
const DEFAULT_EFS_TOKEN_EXPIRY_SECONDS: i64 = 590;

// ---- ServerAuthenticationToken: EFSTOKEN ----

#[derive(Debug, Serialize)]
pub struct ElavonEfsTokenRequest {
    ssl_transaction_type: &'static str,
    ssl_account_id: Secret<String>,
    ssl_user_id: Secret<String>,
    ssl_pin: Secret<String>,
    ssl_vendor_id: Option<Secret<String>>,
}

#[derive(Debug, Serialize)]
pub struct XMLEfsTokenRequest(pub HashMap<String, Secret<String, WithoutType>>);

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<
            RouterDataV2<
                ServerAuthenticationToken,
                MerchantAuthenticationFlowData,
                ServerAuthenticationTokenRequestData,
                ServerAuthenticationTokenResponseData,
            >,
            T,
        >,
    > for XMLEfsTokenRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: ElavonRouterData<
            RouterDataV2<
                ServerAuthenticationToken,
                MerchantAuthenticationFlowData,
                ServerAuthenticationTokenRequestData,
                ServerAuthenticationTokenResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = ElavonAuthType::try_from(&item.router_data.connector_config)?;
        let request = ElavonEfsTokenRequest {
            ssl_transaction_type: "EFSTOKEN",
            ssl_account_id: auth.ssl_merchant_id,
            ssl_user_id: auth.ssl_user_id,
            ssl_pin: auth.ssl_pin,
            ssl_vendor_id: auth.ssl_vendor_id,
        };
        super::transformers::to_xmldata(&request, "EFSTOKEN").map(Self)
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ElavonEfsTokenResponse {
    #[serde(default)]
    pub ssl_3ds2_token: Option<Secret<String>>,
    #[serde(default)]
    pub ssl_3ds2_exp: Option<String>,
    #[serde(default)]
    pub ssl_3ds2_error: Option<String>,
}

impl TryFrom<ResponseRouterData<ElavonEfsTokenResponse, Self>>
    for RouterDataV2<
        ServerAuthenticationToken,
        MerchantAuthenticationFlowData,
        ServerAuthenticationTokenRequestData,
        ServerAuthenticationTokenResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<ElavonEfsTokenResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        // Every Elavon card payment fetches this token, because the caller decides per payment
        // method rather than per 3DS payment. On a terminal without 3DS2, Converge answers with
        // `ssl_3ds2_error` and no token: that must not fail a payment that does not use 3DS, so
        // an empty token is cached instead. The 3DS legs refuse an empty token with a clear error.
        let token = response
            .ssl_3ds2_token
            .filter(|token| !token.peek().trim().is_empty());
        if token.is_none() {
            tracing::info!(
                ssl_3ds2_error = ?response.ssl_3ds2_error,
                "Elavon EFSTOKEN returned no token; 3DS2 is not available on this terminal"
            );
        }
        let expires_in = response
            .ssl_3ds2_exp
            .as_deref()
            .and_then(|exp| exp.trim().parse::<i64>().ok())
            .filter(|exp| *exp > 0)
            .unwrap_or(DEFAULT_EFS_TOKEN_EXPIRY_SECONDS);
        Ok(Self {
            response: Ok(ServerAuthenticationTokenResponseData {
                access_token: token.unwrap_or_else(|| Secret::new(String::new())),
                token_type: Some("Bearer".to_string()),
                expires_in: Some(expires_in),
            }),
            ..item.router_data
        })
    }
}

/// `Authorization: Bearer <EFS token>` for the 3DS Server.
pub(super) fn get_bearer_token(
    access_token: Option<&ServerAuthenticationTokenResponseData>,
) -> Result<String, error_stack::Report<IntegrationError>> {
    access_token
        .map(|token| token.access_token.peek().trim().to_string())
        .filter(|token| !token.is_empty())
        .map(|token| format!("Bearer {token}"))
        .ok_or_else(|| {
            report!(IntegrationError::FailedToObtainAuthType {
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Ask Elavon to enable 3D Secure 2 (Fraud Services) on the Converge \
                         terminal; until then EFSTOKEN returns no token."
                            .to_string(),
                    ),
                    additional_context: Some(
                        "Elavon 3DS needs the EFSTOKEN bearer token from the \
                         ServerAuthenticationToken flow, and none is available."
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })
        })
}

/// The 3DS Server's base URL (`secondary_base_url`).
pub(super) fn get_three_ds_base_url(
    connectors: &domain_types::types::Connectors,
) -> Result<String, error_stack::Report<IntegrationError>> {
    connectors
        .elavon
        .secondary_base_url
        .as_ref()
        .filter(|url| !url.is_empty())
        .map(|url| url.trim_end_matches('/').to_string())
        .ok_or_else(|| {
            report!(IntegrationError::FailedToObtainIntegrationUrl {
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Set connectors.elavon.secondary_base_url to Elavon's 3DS Server \
                         (https://uat.gw.fraud.eu.elavonaws.com for test, \
                         https://gw.fraud.elavon.com for production)."
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })
        })
}

// ---- PreAuthenticate: /3ds2/authenticate ----

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElavonThreeDsAuthenticateRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    message_id: String,
    client_start_protocol_version: &'static str,
    client_end_protocol_version: &'static str,
    #[serde(rename = "aReq")]
    a_req: ElavonAReq<T>,
}

#[skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElavonAReq<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    message_version: &'static str,
    device_channel: &'static str,
    message_category: &'static str,
    trans_type: &'static str,
    #[serde(rename = "threeDSRequestorAuthenticationInd")]
    three_ds_requestor_authentication_ind: &'static str,
    #[serde(rename = "threeDSRequestorChallengeInd")]
    three_ds_requestor_challenge_ind: &'static str,
    #[serde(rename = "threeDSCompInd")]
    three_ds_comp_ind: &'static str,
    acct_number: RawCardNumber<T>,
    card_expiry_date: Secret<String>,
    cardholder_name: Secret<String>,
    purchase_amount: String,
    purchase_currency: String,
    purchase_exponent: String,
    purchase_date: String,
    email: Option<common_utils::pii::Email>,
    bill_addr_line1: Option<Secret<String>>,
    bill_addr_line2: Option<Secret<String>>,
    bill_addr_city: Option<Secret<String>>,
    bill_addr_post_code: Option<Secret<String>>,
    bill_addr_country: Option<String>,
    #[serde(rename = "notificationURL")]
    notification_url: String,
    browser_accept_header: String,
    #[serde(rename = "browserIP")]
    browser_ip: Secret<String, common_utils::pii::IpAddress>,
    browser_java_enabled: bool,
    browser_javascript_enabled: bool,
    browser_language: String,
    browser_color_depth: String,
    browser_screen_height: String,
    browser_screen_width: String,
    #[serde(rename = "browserTZ")]
    browser_tz: String,
    browser_user_agent: String,
}

fn missing_field(field_name: &'static str, action: &str) -> error_stack::Report<IntegrationError> {
    report!(IntegrationError::MissingRequiredField {
        field_name,
        context: IntegrationErrorContext {
            suggested_action: Some(action.to_string()),
            ..Default::default()
        },
    })
}

/// EMV 3DS `purchaseDate`: UTC, `YYYYMMDDHHMMSS`.
fn get_purchase_date() -> Result<String, error_stack::Report<IntegrationError>> {
    common_utils::date_time::format_date(
        common_utils::date_time::now(),
        common_utils::date_time::DateFormat::YYYYMMDDHHmmss,
    )
    .change_context(IntegrationError::RequestEncodingFailed {
        context: Default::default(),
    })
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ElavonRouterData<
            RouterDataV2<
                PreAuthenticate,
                PaymentFlowData,
                PaymentsPreAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for ElavonThreeDsAuthenticateRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: ElavonRouterData<
            RouterDataV2<
                PreAuthenticate,
                PaymentFlowData,
                PaymentsPreAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let request = &item.router_data.request;
        let common = &item.router_data.resource_common_data;

        let card = match request.payment_method_data.as_ref() {
            Some(PaymentMethodData::Card(card)) => card,
            _ => {
                return Err(report!(IntegrationError::NotImplemented(
                    "Elavon 3DS authenticates card payments only".to_string(),
                    Default::default()
                )))
            }
        };

        // Visa's ACS rejects an AReq without a cardholder name.
        let cardholder_name = card
            .card_holder_name
            .clone()
            .or_else(|| common.get_optional_billing_full_name())
            .ok_or_else(|| {
                missing_field(
                    "card.card_holder_name",
                    "Elavon 3DS needs the cardholder name: send card_holder_name or a \
                     billing first name.",
                )
            })?;

        let exp_year = card.get_card_expiry_year_2_digit()?;
        let card_expiry_date = Secret::new(format!(
            "{}{:0>2}",
            exp_year.peek(),
            card.card_exp_month.peek()
        ));

        let browser_info = request.browser_info.as_ref().ok_or_else(|| {
            missing_field(
                "browser_info",
                "Elavon 3DS is a browser flow: send the shopper's browser_info.",
            )
        })?;

        let notification_url = request
            .continue_redirection_url
            .as_ref()
            .map(|url| url.to_string())
            .ok_or_else(|| {
                missing_field(
                    "continue_redirection_url",
                    "Elavon 3DS posts the challenge result (cres) to this URL.",
                )
            })?;

        let currency = request.money.currency();
        let billing = common
            .address
            .get_payment_billing()
            .as_ref()
            .and_then(|billing| billing.address.as_ref());

        Ok(Self {
            message_id: common_utils::fp_utils::generate_uuid_v4(),
            client_start_protocol_version: CLIENT_START_PROTOCOL_VERSION,
            client_end_protocol_version: CLIENT_END_PROTOCOL_VERSION,
            a_req: ElavonAReq {
                message_version: CLIENT_END_PROTOCOL_VERSION,
                device_channel: DEVICE_CHANNEL_BROWSER,
                message_category: MESSAGE_CATEGORY_PAYMENT,
                trans_type: TRANS_TYPE_GOODS_AND_SERVICES,
                three_ds_requestor_authentication_ind: AUTHENTICATION_IND_PAYMENT,
                three_ds_requestor_challenge_ind: CHALLENGE_IND_NO_PREFERENCE,
                three_ds_comp_ind: THREE_DS_COMP_IND_UNAVAILABLE,
                acct_number: card.card_number.clone(),
                card_expiry_date,
                cardholder_name,
                purchase_amount: request.money.amount().get_amount_as_i64().to_string(),
                purchase_currency: currency.iso_4217().to_string(),
                purchase_exponent: currency
                    .number_of_digits_after_decimal_point()
                    .change_context(IntegrationError::InvalidDataFormat {
                        field_name: "currency",
                        context: Default::default(),
                    })?
                    .to_string(),
                purchase_date: get_purchase_date()?,
                email: request
                    .email
                    .clone()
                    .or_else(|| common.get_optional_billing_email()),
                bill_addr_line1: billing.and_then(|b| b.line1.clone()),
                bill_addr_line2: billing.and_then(|b| b.line2.clone()),
                bill_addr_city: billing.and_then(|b| b.city.clone()),
                bill_addr_post_code: billing.and_then(|b| b.zip.clone()),
                bill_addr_country: billing.and_then(|b| b.country).map(|country| {
                    format!("{:03}", common_enums::CountryAlpha2::to_numeric(country))
                }),
                notification_url,
                browser_accept_header: browser_info.get_accept_header()?,
                browser_ip: browser_info.get_ip_address()?,
                browser_java_enabled: browser_info.get_java_enabled()?,
                browser_javascript_enabled: browser_info.get_java_script_enabled()?,
                browser_language: browser_info.get_language()?,
                browser_color_depth: browser_info.get_color_depth()?.to_string(),
                browser_screen_height: browser_info.get_screen_height()?.to_string(),
                browser_screen_width: browser_info.get_screen_width()?.to_string(),
                browser_tz: browser_info.get_time_zone()?.to_string(),
                browser_user_agent: browser_info.get_user_agent()?,
            },
        })
    }
}

/// An EMV 3DS error message, which the 3DS Server returns with HTTP 200.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElavonThreeDsError {
    pub error_code: Option<String>,
    pub error_component: Option<String>,
    pub error_description: Option<String>,
    pub error_detail: Option<String>,
    #[serde(rename = "threeDSServerTransID")]
    pub three_ds_server_trans_id: Option<String>,
}

impl ElavonThreeDsError {
    fn into_error_response(self, status_code: u16) -> ErrorResponse {
        ErrorResponse {
            status_code,
            code: self
                .error_code
                .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string()),
            message: self
                .error_description
                .unwrap_or_else(|| "Elavon 3DS error".to_string()),
            reason: self.error_detail,
            attempt_status: Some(FlowStatus::Payment(AttemptStatus::AuthenticationFailed)),
            connector_transaction_id: self.three_ds_server_trans_id,
            network_decline_code: None,
            network_advice_code: None,
            network_error_message: None,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        }
    }
}

/// The authentication result fields shared by the ARes and the RReq.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElavonThreeDsResult {
    pub message_version: Option<String>,
    #[serde(rename = "threeDSServerTransID")]
    pub three_ds_server_trans_id: String,
    #[serde(rename = "dsTransID")]
    pub ds_trans_id: Option<String>,
    #[serde(rename = "acsTransID")]
    pub acs_trans_id: Option<String>,
    pub trans_status: TransactionStatus,
    pub trans_status_reason: Option<String>,
    pub authentication_value: Option<Secret<String>>,
    pub eci: Option<String>,
    #[serde(rename = "acsURL")]
    pub acs_url: Option<String>,
    pub acs_reference_number: Option<String>,
}

impl ElavonThreeDsResult {
    fn authentication_data(&self) -> AuthenticationData {
        let authentication_stage = match self.trans_status {
            TransactionStatus::ChallengeRequired => {
                common_enums::AuthenticationStage::ChallengePending
            }
            _ if self.is_authenticated() => common_enums::AuthenticationStage::ReadyToAuthorize,
            _ => common_enums::AuthenticationStage::Failed,
        };
        AuthenticationData {
            authentication_stage: Some(authentication_stage),
            acs_signed_content: None,
            acs_reference_number: self.acs_reference_number.clone(),
            directory_server_id: None,
            scheme_id: None,
            trans_status: Some(self.trans_status.clone()),
            eci: self.eci.clone(),
            cavv: self.authentication_value.clone(),
            threeds_server_transaction_id: Some(self.three_ds_server_trans_id.clone()),
            message_version: self
                .message_version
                .as_deref()
                .and_then(|version| version.parse::<SemanticVersion>().ok()),
            ds_trans_id: self.ds_trans_id.clone(),
            acs_transaction_id: self.acs_trans_id.clone(),
            ucaf_collection_indicator: None,
            transaction_id: None,
            network_params: None,
            exemption_indicator: None,
            created_at: None,
            challenge_code: None,
            challenge_cancel: None,
            challenge_code_reason: None,
            message_extension: None,
            authentication_type: None,
        }
    }

    /// Y and A carry a CAVV the payment can use; N, R, U and the rest do not.
    fn is_authenticated(&self) -> bool {
        matches!(
            self.trans_status,
            TransactionStatus::Success | TransactionStatus::NotVerified
        )
    }

    fn failure(&self, status_code: u16) -> ErrorResponse {
        ErrorResponse {
            status_code,
            code: serde_json::to_value(&self.trans_status)
                .ok()
                .and_then(|value| value.as_str().map(str::to_string))
                .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string()),
            message: "3DS authentication failed".to_string(),
            reason: self
                .trans_status_reason
                .as_ref()
                .map(|reason| format!("transStatusReason {reason}")),
            attempt_status: Some(FlowStatus::Payment(AttemptStatus::AuthenticationFailed)),
            connector_transaction_id: Some(self.three_ds_server_trans_id.clone()),
            network_decline_code: None,
            network_advice_code: None,
            network_error_message: None,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum ElavonThreeDsAuthenticateResponse {
    Result {
        #[serde(rename = "aRes")]
        a_res: ElavonThreeDsResult,
        creq: Option<String>,
    },
    Error {
        error: ElavonThreeDsError,
    },
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<ElavonThreeDsAuthenticateResponse, Self>>
    for RouterDataV2<
        PreAuthenticate,
        PaymentFlowData,
        PaymentsPreAuthenticateData<T>,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<ElavonThreeDsAuthenticateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let http_code = item.http_code;
        let (status, response) = match item.response {
            ElavonThreeDsAuthenticateResponse::Error { error } => (
                AttemptStatus::AuthenticationFailed,
                Err(error.into_error_response(http_code)),
            ),
            ElavonThreeDsAuthenticateResponse::Result { a_res, creq } => {
                let resource_id = Some(ResponseId::ConnectorTransactionId(
                    a_res.three_ds_server_trans_id.clone(),
                ));
                let reference_id = Some(a_res.three_ds_server_trans_id.clone());
                match (&a_res.trans_status, a_res.acs_url.clone(), creq) {
                    (TransactionStatus::ChallengeRequired, Some(acs_url), Some(creq)) => (
                        AttemptStatus::AuthenticationPending,
                        Ok(PaymentsResponseData::PreAuthenticateResponse {
                            resource_id,
                            authentication_data: Some(a_res.authentication_data()),
                            redirection_data: Some(Box::new(RedirectForm::Form {
                                endpoint: acs_url,
                                method: common_utils::request::Method::Post,
                                form_fields: HashMap::from([("creq".to_string(), creq)]),
                            })),
                            connector_response_reference_id: reference_id,
                            status_code: http_code,
                        }),
                    ),
                    (TransactionStatus::ChallengeRequired, _, _) => {
                        return Err(report!(ConnectorError::ResponseDeserializationFailed {
                            context: domain_types::errors::ResponseTransformationErrorContext {
                                http_status_code: Some(http_code),
                                additional_context: Some(
                                    "Elavon returned transStatus C without acsURL and creq"
                                        .to_string(),
                                ),
                            },
                        }))
                    }
                    _ if a_res.is_authenticated() => (
                        AttemptStatus::AuthenticationSuccessful,
                        Ok(PaymentsResponseData::PreAuthenticateResponse {
                            resource_id,
                            authentication_data: Some(a_res.authentication_data()),
                            redirection_data: None,
                            connector_response_reference_id: reference_id,
                            status_code: http_code,
                        }),
                    ),
                    _ => (
                        AttemptStatus::AuthenticationFailed,
                        Err(a_res.failure(http_code)),
                    ),
                }
            }
        };
        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            response,
            ..item.router_data
        })
    }
}

// ---- PostAuthenticate: /3ds2/challenge_result/{threeDSServerTransID} ----

#[derive(Debug, Deserialize)]
struct ElavonCRes {
    #[serde(rename = "threeDSServerTransID")]
    three_ds_server_trans_id: String,
}

/// Reads `threeDSServerTransID` from the `cres` the ACS posted back: a base64url JSON CRes.
pub(super) fn get_three_ds_server_trans_id<T: PaymentMethodDataTypes>(
    request: &PaymentsPostAuthenticateData<T>,
) -> Result<String, error_stack::Report<IntegrationError>> {
    let missing_cres = || {
        missing_field(
            "redirect_response",
            "Send the cres the ACS posted back in redirect_response.payload.",
        )
    };
    let payload = request
        .get_redirect_response_payload()
        .map_err(|_| missing_cres())?;
    let payload = payload.expose();
    let cres = payload
        .as_str()
        .or_else(|| payload.get("cres").and_then(|value| value.as_str()))
        .ok_or_else(missing_cres)?;
    get_three_ds_server_trans_id_from_cres(cres)
}

pub(super) fn get_three_ds_server_trans_id_from_cres(
    cres: &str,
) -> Result<String, error_stack::Report<IntegrationError>> {
    let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(cres.trim().trim_end_matches('='))
        .change_context(IntegrationError::InvalidDataFormat {
            field_name: "redirect_response.payload.cres",
            context: IntegrationErrorContext {
                additional_context: Some("cres is not base64url".to_string()),
                ..Default::default()
            },
        })?;
    serde_json::from_slice::<ElavonCRes>(&decoded)
        .map(|cres| cres.three_ds_server_trans_id)
        .change_context(IntegrationError::InvalidDataFormat {
            field_name: "redirect_response.payload.cres",
            context: IntegrationErrorContext {
                additional_context: Some("cres carries no threeDSServerTransID".to_string()),
                ..Default::default()
            },
        })
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum ElavonThreeDsChallengeResultResponse {
    Result(ElavonThreeDsResult),
    Error { error: ElavonThreeDsError },
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<ElavonThreeDsChallengeResultResponse, Self>>
    for RouterDataV2<
        PostAuthenticate,
        PaymentFlowData,
        PaymentsPostAuthenticateData<T>,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<ElavonThreeDsChallengeResultResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let http_code = item.http_code;
        let (status, response) = match item.response {
            ElavonThreeDsChallengeResultResponse::Error { error } => (
                AttemptStatus::AuthenticationFailed,
                Err(error.into_error_response(http_code)),
            ),
            ElavonThreeDsChallengeResultResponse::Result(result) if result.is_authenticated() => (
                AttemptStatus::AuthenticationSuccessful,
                Ok(PaymentsResponseData::PostAuthenticateResponse {
                    authentication_data: Some(result.authentication_data()),
                    connector_response_reference_id: Some(result.three_ds_server_trans_id),
                    status_code: http_code,
                }),
            ),
            ElavonThreeDsChallengeResultResponse::Result(result) => (
                AttemptStatus::AuthenticationFailed,
                Err(result.failure(http_code)),
            ),
        };
        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            response,
            ..item.router_data
        })
    }
}

/// Error body for a non-2xx answer from the 3DS Server (bad or expired token, bad request).
pub(super) fn build_three_ds_error_response(
    res: &domain_types::router_response_types::Response,
    _connector_config: &ConnectorSpecificConfig,
) -> ErrorResponse {
    #[derive(Deserialize)]
    struct Body {
        error: ElavonThreeDsError,
    }
    match serde_json::from_slice::<Body>(&res.response) {
        Ok(body) => body.error.into_error_response(res.status_code),
        Err(_) => ErrorResponse {
            status_code: res.status_code,
            code: common_utils::consts::NO_ERROR_CODE.to_string(),
            message: "Elavon 3DS Server error".to_string(),
            reason: Some(String::from_utf8_lossy(&res.response).into_owned()),
            attempt_status: Some(FlowStatus::Payment(AttemptStatus::AuthenticationFailed)),
            connector_transaction_id: None,
            network_decline_code: None,
            network_advice_code: None,
            network_error_message: None,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        },
    }
}
