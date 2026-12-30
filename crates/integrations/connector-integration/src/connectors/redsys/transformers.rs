use std::{str::FromStr, sync::LazyLock};

use crate::{
    connectors::redsys::{RedsysAmountConvertor, RedsysRouterData},
    types::ResponseRouterData,
    utils,
};
use base64::Engine;
use common_enums::enums;
use common_utils::{
    consts::BASE64_ENGINE,
    crypto::{self, EncodeMessage, SignMessage},
    ext_traits::Encode,
};
use domain_types::{
    connector_flow::{
        Authenticate, Authorize, Capture, PSync, PreAuthenticate, RSync, Refund, Void,
    },
    connector_types::{
        self, PaymentFlowData, PaymentVoidData, PaymentsAuthenticateData, PaymentsAuthorizeData,
        PaymentsCaptureData, PaymentsPreAuthenticateData, PaymentsResponseData, PaymentsSyncData,
        RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData, ResponseId,
    },
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes},
    router_data::ConnectorSpecificConfig,
    router_data_v2::RouterDataV2,
    router_response_types,
};
use error_stack::{Report, ResultExt};
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use super::{requests, responses};
use domain_types::errors::ConnectorError;
use domain_types::errors::IntegrationError;

mod common;
mod psync;
mod refund;
mod rsync;
mod void;

pub use common::*;

static LWV_THRESHOLD: LazyLock<common_utils::types::MinorUnit> =
    LazyLock::new(|| common_utils::types::MinorUnit::new(3000)); // €30

// Specifies the type of transaction for XML requests
// Specifies the type of transaction for XML requests
pub mod transaction_type {
    pub const PAYMENT: &str = "0";
    pub const PREAUTHORIZATION: &str = "1";
    pub const CONFIRMATION: &str = "2";
    pub const REFUND: &str = "3";
    pub const CANCELLATION: &str = "9";
}

/// Signed transaction envelope sent to Redsys
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct RedsysTransaction {
    #[serde(rename = "Ds_SignatureVersion")]
    pub ds_signature_version: String,
    #[serde(rename = "Ds_MerchantParameters")]
    pub ds_merchant_parameters: Secret<String>,
    #[serde(rename = "Ds_Signature")]
    pub ds_signature: Secret<String>,
}

// Helper functions and impls

impl requests::RedsysEmvThreeDsRequestData {
    pub fn new(three_d_s_info: requests::RedsysThreeDsInfo) -> Self {
        Self {
            three_d_s_info,
            protocol_version: None,
            browser_accept_header: None,
            browser_user_agent: None,
            browser_java_enabled: None,
            browser_javascript_enabled: None,
            browser_language: None,
            browser_color_depth: None,
            browser_screen_height: None,
            browser_screen_width: None,
            browser_t_z: None,
            browser_i_p: None,
            three_d_s_server_trans_i_d: None,
            notification_u_r_l: None,
            three_d_s_comp_ind: None,
            cres: None,
            billing_data: None,
            shipping_data: None,
        }
    }

    pub fn add_browser_data(
        mut self,
        browser_info: domain_types::router_request_types::BrowserInformation,
    ) -> Result<Self, Error> {
        self.browser_accept_header = Some(browser_info.get_accept_header()?);
        self.browser_user_agent = Some(Secret::new(browser_info.get_user_agent()?));
        self.browser_java_enabled = Some(browser_info.get_java_enabled()?);
        self.browser_javascript_enabled = browser_info.get_java_script_enabled().ok();
        self.browser_language = Some(browser_info.get_language()?);
        self.browser_color_depth = Some(browser_info.get_color_depth()?.to_string());
        self.browser_screen_height = Some(browser_info.get_screen_height()?.to_string());
        self.browser_screen_width = Some(browser_info.get_screen_width()?.to_string());
        self.browser_t_z = Some(browser_info.get_time_zone()?.to_string());
        self.browser_i_p = Some(browser_info.get_ip_address()?);
        Ok(self)
    }

    pub fn set_three_d_s_server_trans_i_d(mut self, three_d_s_server_trans_i_d: String) -> Self {
        self.three_d_s_server_trans_i_d = Some(three_d_s_server_trans_i_d);
        self
    }

    pub fn set_protocol_version(mut self, protocol_version: String) -> Self {
        self.protocol_version = Some(protocol_version);
        self
    }

    pub fn set_notification_u_r_l(mut self, notification_u_r_l: url::Url) -> Self {
        self.notification_u_r_l = Some(notification_u_r_l.to_string());
        self
    }

    pub fn set_three_d_s_comp_ind(
        mut self,
        three_d_s_comp_ind: requests::RedsysThreeDSCompInd,
    ) -> Self {
        self.three_d_s_comp_ind = Some(three_d_s_comp_ind);
        self
    }

    pub fn set_three_d_s_cres(mut self, cres: String) -> Self {
        self.cres = Some(cres);
        self
    }

    pub fn set_billing_data(
        mut self,
        address: Option<&domain_types::payment_address::Address>,
    ) -> Result<Self, Error> {
        self.billing_data = address
            .and_then(|address| {
                address.address.as_ref().map(|address_details| {
                    let state = address_details
                        .state
                        .as_ref()
                        .and_then(|state| state.code_or_name())
                        .map(|state| domain_types::utils::convert_spain_state_to_code(state.peek()))
                        .transpose();

                    match state {
                        Ok(bill_addr_state) => Ok(requests::RedsysBillingData {
                            bill_addr_city: address_details.city.clone(),
                            bill_addr_country: address_details.get_optional_country().map(
                                |country| {
                                    common_enums::CountryAlpha2::from_alpha2_to_alpha3(country)
                                        .to_string()
                                },
                            ),
                            bill_addr_line1: address_details.line1.clone(),
                            bill_addr_line2: address_details.line2.clone(),
                            bill_addr_line3: address_details.line3.clone(),
                            bill_addr_postal_code: address_details.zip.clone(),
                            bill_addr_state: bill_addr_state.map(Secret::new),
                        }),
                        Err(err) => Err(err),
                    }
                })
            })
            .transpose()?;
        Ok(self)
    }

    pub fn set_shipping_data(
        mut self,
        address: Option<&domain_types::payment_address::Address>,
    ) -> Result<Self, Error> {
        self.shipping_data = address
            .and_then(|address| {
                address.address.as_ref().map(|address_details| {
                    let state = address_details
                        .state
                        .as_ref()
                        .and_then(|state| state.code_or_name())
                        .map(|state| domain_types::utils::convert_spain_state_to_code(state.peek()))
                        .transpose();

                    match state {
                        Ok(ship_addr_state) => Ok(requests::RedsysShippingData {
                            ship_addr_city: address_details.city.clone(),
                            ship_addr_country: address_details.get_optional_country().map(
                                |country| {
                                    common_enums::CountryAlpha2::from_alpha2_to_alpha3(country)
                                        .to_string()
                                },
                            ),
                            ship_addr_line1: address_details.line1.clone(),
                            ship_addr_line2: address_details.line2.clone(),
                            ship_addr_line3: address_details.line3.clone(),
                            ship_addr_postal_code: address_details.zip.clone(),
                            ship_addr_state: ship_addr_state.map(Secret::new),
                        }),
                        Err(err) => Err(err),
                    }
                })
            })
            .transpose()?;
        Ok(self)
    }
}

impl<T> TryFrom<&Option<PaymentMethodData<T>>> for requests::RedsysCardData<T>
where
    T: PaymentMethodDataTypes,
{
    type Error = Error;
    fn try_from(payment_method_data: &Option<PaymentMethodData<T>>) -> Result<Self, Self::Error> {
        match payment_method_data {
            Some(PaymentMethodData::Card(card)) => {
                let year = card.get_card_expiry_year_2_digit()?.expose();
                let month = card.get_card_expiry_month_2_digit()?.expose();
                let expiry_date = Secret::new(format!("{year}{month}"));
                Ok(Self {
                    card_number: card.card_number.clone(),
                    cvv2: card.card_cvc.clone(),
                    expiry_date,
                })
            }
            Some(PaymentMethodData::Wallet(..))
            | Some(PaymentMethodData::PayLater(..))
            | Some(PaymentMethodData::BankDebit(..))
            | Some(PaymentMethodData::BankRedirect(..))
            | Some(PaymentMethodData::BankTransfer(..))
            | Some(PaymentMethodData::Crypto(..))
            | Some(PaymentMethodData::MandatePayment)
            | Some(PaymentMethodData::GiftCard(..))
            | Some(PaymentMethodData::Voucher(..))
            | Some(PaymentMethodData::CardRedirect(..))
            | Some(PaymentMethodData::Reward)
            | Some(PaymentMethodData::RealTimePayment(..))
            | Some(PaymentMethodData::MobilePayment(..))
            | Some(PaymentMethodData::Upi(..))
            | Some(PaymentMethodData::OpenBanking(_))
            | Some(PaymentMethodData::PaymentMethodToken(..))
            | Some(PaymentMethodData::NetworkToken(..))
            | Some(PaymentMethodData::CardDetailsForNetworkTransactionId(_))
            | Some(PaymentMethodData::WalletProxy(_))
            | Some(PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_))
            | Some(PaymentMethodData::CardWithNoCvc(_))
            | None => Err(IntegrationError::NotImplemented(
                domain_types::utils::get_unimplemented_payment_method_error_message("redsys"),
                Default::default(),
            )
            .into()),
        }
    }
}

/// Trait for types that can be used to calculate Redsys signatures
pub trait SignatureCalculationData {
    fn get_merchant_parameters(&self) -> Result<String, Error>;
    fn get_order_id(&self) -> String;
}

impl SignatureCalculationData for requests::RedsysPaymentRequest {
    fn get_merchant_parameters(&self) -> Result<String, Error> {
        self.encode_to_string_of_json()
            .change_context(IntegrationError::RequestEncodingFailed {
                context: Default::default(),
            })
    }

    fn get_order_id(&self) -> String {
        self.ds_merchant_order.clone()
    }
}

impl SignatureCalculationData for requests::RedsysOperationRequest {
    fn get_merchant_parameters(&self) -> Result<String, Error> {
        self.encode_to_string_of_json()
            .change_context(IntegrationError::RequestEncodingFailed {
                context: Default::default(),
            })
    }

    fn get_order_id(&self) -> String {
        self.ds_merchant_order.clone()
    }
}

impl<T> TryFrom<(&T, &RedsysAuthType)> for RedsysTransaction
where
    T: SignatureCalculationData,
{
    type Error = Error;
    fn try_from(data: (&T, &RedsysAuthType)) -> Result<Self, Self::Error> {
        let (request_data, auth) = data;
        let merchant_parameters = request_data.get_merchant_parameters()?;
        let ds_merchant_parameters = BASE64_ENGINE.encode(&merchant_parameters);
        let sha256_pwd = auth.sha256_pwd.clone().expose();
        let ds_merchant_order = request_data.get_order_id();
        let signature = get_signature(&ds_merchant_order, &ds_merchant_parameters, &sha256_pwd)?;
        Ok(Self {
            ds_signature_version: SIGNATURE_VERSION.to_string(),
            ds_merchant_parameters: Secret::new(ds_merchant_parameters),
            ds_signature: Secret::new(signature),
        })
    }
}

fn get_preauthenticate_response(
    response_data: &responses::RedsysPaymentsResponse,
    continue_redirection_url: Option<&url::Url>,
    existing_connector_meta: Option<Secret<serde_json::Value>>,
    http_status: u16,
) -> Result<responses::PreAuthenticateResponseData, ResponseError> {
    let emv3ds = match &response_data.ds_emv3ds {
        Some(emv3ds) => emv3ds,
        None => {
            return Ok(responses::PreAuthenticateResponseData {
                redirection_data: None,
                connector_meta_data: existing_connector_meta,
                response_ref_id: Some(response_data.ds_order.clone()),
                authentication_data: None,
            });
        }
    };

    let three_d_s_server_trans_i_d = emv3ds.three_d_s_server_trans_i_d.clone().ok_or(
        utils::response_deserialization_fail(http_status, "redsys: response body did not match the expected format; confirm API version and connector documentation."),
    )?;

    let message_version = &emv3ds.protocol_version;
    let semantic_version = common_utils::types::SemanticVersion::from_str(message_version)
        .change_context(
            utils::response_deserialization_fail(http_status, "redsys: response body did not match the expected format; confirm API version and connector documentation."),
        )
        .attach_printable("Failed to parse message_version as SemanticVersion")?;

    let authentication_data = Some(domain_types::router_request_types::AuthenticationData {
        threeds_server_transaction_id: Some(three_d_s_server_trans_i_d.clone()),
        message_version: Some(semantic_version.clone()),
        trans_status: None,
        eci: None,
        cavv: None,
        ucaf_collection_indicator: None,
        ds_trans_id: None,
        acs_transaction_id: None,
        transaction_id: None,
        exemption_indicator: None,
        network_params: None,
        created_at: None,
        challenge_code: None,
        challenge_cancel: None,
        challenge_code_reason: None,
        message_extension: None,
        authentication_type: None,
        acs_signed_content: None,
        acs_reference_number: None,
        directory_server_id: None,
        scheme_id: None,
        authentication_stage: None,
    });

    match &emv3ds.three_d_s_method_u_r_l {
        Some(three_ds_method_url) => build_threeds_invoke_response(
            response_data,
            &three_d_s_server_trans_i_d,
            three_ds_method_url,
            continue_redirection_url,
            semantic_version,
            http_status,
        ),
        None => build_threeds_exempt_response(response_data, authentication_data),
    }
}

fn build_threeds_invoke_response(
    response_data: &responses::RedsysPaymentsResponse,
    three_d_s_server_trans_i_d: &str,
    three_ds_method_url: &str,
    continue_redirection_url: Option<&url::Url>,
    protocol_version: common_utils::types::SemanticVersion,
    http_status: u16,
) -> Result<responses::PreAuthenticateResponseData, ResponseError> {
    let notification_url = continue_redirection_url
        .map(|url| url.to_string())
        .ok_or_else(|| {
            Report::new(ConnectorError::response_handling_failed_with_context(
                http_status,
                Some("continue_redirection_url missing for 3DS method URL".to_string()),
            ))
        })?;

    let threeds_invoke_request = requests::RedsysThreedsInvokeRequest {
        three_d_s_method_notification_u_r_l: notification_url,
        three_d_s_server_trans_i_d: three_d_s_server_trans_i_d.to_string(),
    };

    let three_ds_data_string = threeds_invoke_request
        .encode_to_string_of_json()
        .change_context(utils::response_handling_fail_for_connector(
            http_status,
            "redsys",
        ))?;

    let three_ds_method_data = BASE64_ENGINE.encode(&three_ds_data_string);

    let three_ds_invoke_data = requests::RedsysThreeDsInvokeData {
        message_version: protocol_version,
        three_ds_method_data: three_ds_method_data.clone(),
        three_ds_method_data_submission: true.to_string(),
        three_ds_method_url: three_ds_method_url.to_string(),
        three_d_s_server_trans_i_d: three_d_s_server_trans_i_d.to_string(),
    };

    // Serialize to JSON, then deserialize to HashMap<String, String>
    let json = serde_json::to_value(&three_ds_invoke_data).change_context(
        utils::response_handling_fail_for_connector(http_status, "redsys"),
    )?;
    let form_fields: std::collections::HashMap<String, String> =
        serde_json::from_value(json).change_context(
            utils::response_handling_fail_for_connector(http_status, "redsys"),
        )?;

    let redirect_form = Some(Box::new(router_response_types::RedirectForm::Form {
        endpoint: three_ds_method_url.to_string(),
        method: common_utils::request::Method::Post,
        form_fields,
    }));

    Ok(responses::PreAuthenticateResponseData {
        redirection_data: redirect_form,
        connector_meta_data: None,
        response_ref_id: Some(response_data.ds_order.clone()),
        authentication_data: None,
    })
}

fn build_threeds_exempt_response(
    response_data: &responses::RedsysPaymentsResponse,
    authentication_data: Option<domain_types::router_request_types::AuthenticationData>,
) -> Result<responses::PreAuthenticateResponseData, ResponseError> {
    Ok(responses::PreAuthenticateResponseData {
        redirection_data: None,
        connector_meta_data: None,
        response_ref_id: Some(response_data.ds_order.clone()),
        authentication_data,
    })
}

impl From<connector_types::ThreeDsCompletionIndicator> for requests::RedsysThreeDSCompInd {
    fn from(value: connector_types::ThreeDsCompletionIndicator) -> Self {
        match value {
            connector_types::ThreeDsCompletionIndicator::Success => Self::Y,
            connector_types::ThreeDsCompletionIndicator::Failure => Self::N,
            connector_types::ThreeDsCompletionIndicator::NotAvailable => Self::U,
        }
    }
}

// PreAuthenticate

impl<T>
    TryFrom<
        RedsysRouterData<
            RouterDataV2<
                PreAuthenticate,
                PaymentFlowData,
                PaymentsPreAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for requests::RedsysPreAuthenticateRequest
where
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
    T::Inner: Clone,
{
    type Error = Error;

    fn try_from(
        item: RedsysRouterData<
            RouterDataV2<
                PreAuthenticate,
                PaymentFlowData,
                PaymentsPreAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        let auth = RedsysAuthType::try_from(&router_data.connector_config)?;
        let card_data =
            requests::RedsysCardData::try_from(&router_data.request.payment_method_data.clone())?;
        let is_auto_capture = router_data.request.is_auto_capture()?;
        let amount = RedsysAmountConvertor::convert(&router_data.request.money)?;

        let ds_merchant_emv3ds = Some(requests::RedsysEmvThreeDsRequestData::new(
            requests::RedsysThreeDsInfo::CardData,
        ));
        let ds_merchant_transactiontype = if is_auto_capture {
            requests::RedsysTransactionType::Payment
        } else {
            requests::RedsysTransactionType::Preauthorization
        };

        let connector_request_reference_id = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        let ds_merchant_order = get_ds_merchant_order(connector_request_reference_id, None)?;

        let payment_request = requests::RedsysPaymentRequest {
            ds_merchant_amount: amount,
            ds_merchant_currency: router_data
                .request
                .currency
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: "currency",
                    context: Default::default(),
                })?
                .iso_4217()
                .to_owned(),
            ds_merchant_cvv2: card_data.cvv2,
            ds_merchant_emv3ds,
            ds_merchant_expirydate: card_data.expiry_date,
            ds_merchant_merchantcode: auth.merchant_id.clone(),
            ds_merchant_order,
            ds_merchant_pan: cards::CardNumber::try_from(card_data.card_number.peek().to_string())
                .change_context(IntegrationError::RequestEncodingFailed {
                    context: Default::default(),
                })
                .attach_printable("Invalid card number")?,
            ds_merchant_terminal: auth.terminal_id.clone(),
            ds_merchant_transactiontype,
            ds_merchant_excep_sca: None,
            ds_merchant_directpayment: None,
        };

        let transaction = Self::try_from((&payment_request, &auth))?;
        Ok(transaction)
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<responses::RedsysResponse, Self>>
    for RouterDataV2<
        PreAuthenticate,
        PaymentFlowData,
        PaymentsPreAuthenticateData<T>,
        PaymentsResponseData,
    >
{
    type Error = ResponseError;

    fn try_from(
        item: ResponseRouterData<responses::RedsysResponse, Self>,
    ) -> Result<Self, Self::Error> {
        match item.response {
            responses::RedsysResponse::RedsysResponse(ref transaction) => {
                let response_data: responses::RedsysPaymentsResponse = to_connector_response_data(
                    &transaction.ds_merchant_parameters.clone().expose(),
                    item.http_code,
                )?;

                let responses::PreAuthenticateResponseData {
                    redirection_data,
                    connector_meta_data,
                    response_ref_id,
                    authentication_data,
                } = get_preauthenticate_response(
                    &response_data,
                    item.router_data.request.continue_redirection_url.as_ref(),
                    item.router_data
                        .resource_common_data
                        .connector_feature_data
                        .clone(),
                    item.http_code,
                )?;

                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status: common_enums::AttemptStatus::AuthenticationPending,
                        connector_feature_data: connector_meta_data,
                        reference_id: response_ref_id.clone(),
                        ..item.router_data.resource_common_data
                    },
                    response: Ok(PaymentsResponseData::PreAuthenticateResponse {
                        resource_id: response_ref_id
                            .clone()
                            .map(ResponseId::ConnectorTransactionId),
                        redirection_data,
                        connector_response_reference_id: response_ref_id,
                        status_code: item.http_code,
                        authentication_data,
                    }),
                    ..item.router_data
                })
            }
            responses::RedsysResponse::RedsysErrorResponse(ref err) => Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: common_enums::AttemptStatus::Failure,
                    ..item.router_data.resource_common_data
                },
                response: Err(domain_types::router_data::ErrorResponse {
                    code: err.error_code.clone(),
                    message: err
                        .error_code_description
                        .clone()
                        .unwrap_or_else(|| err.error_code.clone()),
                    reason: Some(
                        err.error_code_description
                            .clone()
                            .unwrap_or_else(|| err.error_code.clone()),
                    ),
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: None,
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..item.router_data
            }),
        }
    }
}

// Authenticate

impl<T>
    TryFrom<
        RedsysRouterData<
            RouterDataV2<
                Authenticate,
                PaymentFlowData,
                PaymentsAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for requests::RedsysAuthenticateRequest
where
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
    T::Inner: Clone,
{
    type Error = Error;

    fn try_from(
        item: RedsysRouterData<
            RouterDataV2<
                Authenticate,
                PaymentFlowData,
                PaymentsAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = RedsysAuthType::try_from(&router_data.connector_config)?;

        let is_auto_capture = router_data.request.is_auto_capture()?;

        let ds_merchant_transactiontype = if is_auto_capture {
            requests::RedsysTransactionType::Payment
        } else {
            requests::RedsysTransactionType::Preauthorization
        };

        let card_data = requests::RedsysCardData::try_from(
            &item.router_data.request.payment_method_data.clone(),
        )?;

        let ds_merchant_order = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        let auth_data = router_data.request.authentication_data.as_ref();

        let three_d_s_server_trans_i_d = auth_data
            .and_then(|auth| auth.threeds_server_transaction_id.clone())
            .or_else(|| router_data.resource_common_data.reference_id.clone())
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "authentication_data.threeds_server_transaction_id",
                context: Default::default(),
            })?;

        let message_version = auth_data
            .and_then(|auth| auth.message_version.as_ref().map(|v| v.to_string()))
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "authentication_data.message_version",
                context: Default::default(),
            })?;

        let emv3ds_data = requests::RedsysEmvThreeDsRequestData::new(
            requests::RedsysThreeDsInfo::AuthenticationData,
        )
        .set_three_d_s_server_trans_i_d(three_d_s_server_trans_i_d)
        .set_protocol_version(message_version)
        .set_notification_u_r_l(router_data.request.get_continue_redirection_url()?)
        .add_browser_data(router_data.request.get_browser_info()?)?
        .set_three_d_s_comp_ind(requests::RedsysThreeDSCompInd::N)
        .set_billing_data(router_data.resource_common_data.get_optional_billing())?
        .set_shipping_data(router_data.resource_common_data.get_optional_shipping())?;

        let payment_request = requests::RedsysPaymentRequest {
            ds_merchant_amount: RedsysAmountConvertor::convert(&router_data.request.money)?,
            ds_merchant_currency: router_data
                .request
                .currency
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: "currency",
                    context: Default::default(),
                })?
                .iso_4217()
                .to_owned(),
            ds_merchant_cvv2: card_data.cvv2,
            ds_merchant_emv3ds: Some(emv3ds_data),
            ds_merchant_expirydate: card_data.expiry_date,
            ds_merchant_merchantcode: auth.merchant_id.clone(),
            ds_merchant_order,
            ds_merchant_pan: cards::CardNumber::try_from(card_data.card_number.peek().to_string())
                .change_context(IntegrationError::RequestEncodingFailed {
                    context: Default::default(),
                })
                .attach_printable("Invalid card number")?,
            ds_merchant_terminal: auth.terminal_id.clone(),
            ds_merchant_transactiontype,
            ds_merchant_excep_sca: None,
            ds_merchant_directpayment: None,
        };

        let transaction = Self::try_from((&payment_request, &auth))?;
        Ok(transaction)
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<responses::RedsysResponse, Self>>
    for RouterDataV2<
        Authenticate,
        PaymentFlowData,
        PaymentsAuthenticateData<T>,
        PaymentsResponseData,
    >
{
    type Error = ResponseError;

    fn try_from(
        item: ResponseRouterData<responses::RedsysResponse, Self>,
    ) -> Result<Self, Self::Error> {
        match item.response {
            responses::RedsysResponse::RedsysResponse(ref transaction) => {
                let response_data: responses::RedsysPaymentsResponse = to_connector_response_data(
                    &transaction.ds_merchant_parameters.clone().expose(),
                    item.http_code,
                )?;

                let auth_data = item.router_data.request.authentication_data.clone();
                let is_three_ds = item.router_data.resource_common_data.is_three_ds();

                let (authenticate_response, status, ds_order) = get_payments_response(
                    response_data,
                    item.router_data.request.capture_method,
                    auth_data,
                    is_three_ds,
                    item.http_code,
                    false,
                )?;

                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status,
                        connector_feature_data: item
                            .router_data
                            .resource_common_data
                            .connector_feature_data,
                        reference_id: Some(ds_order),

                        ..item.router_data.resource_common_data
                    },
                    response: authenticate_response,
                    ..item.router_data
                })
            }
            responses::RedsysResponse::RedsysErrorResponse(ref err) => Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: common_enums::AttemptStatus::Failure,
                    ..item.router_data.resource_common_data
                },
                response: Err(domain_types::router_data::ErrorResponse {
                    code: err.error_code.clone(),
                    message: err
                        .error_code_description
                        .clone()
                        .unwrap_or_else(|| err.error_code.clone()),
                    reason: Some(
                        err.error_code_description
                            .clone()
                            .unwrap_or_else(|| err.error_code.clone()),
                    ),
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: None,
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..item.router_data
            }),
        }
    }
}

// Authorize

fn determine_exemption<T: PaymentMethodDataTypes>(
    router_data: &RouterDataV2<
        Authorize,
        PaymentFlowData,
        PaymentsAuthorizeData<T>,
        PaymentsResponseData,
    >,
) -> Result<requests::RedsysStrongCustomerAuthenticationException, Error> {
    let request = &router_data.request;
    // 1. Explicit exemption requested
    if let Some(indicator) = request
        .authentication_data
        .as_ref()
        .and_then(|auth| auth.exemption_indicator.as_ref())
    {
        return Ok(map_exemption_indicator(
            indicator,
            request.money.amount() <= *LWV_THRESHOLD,
        ));
    }
    // 2. Auto-detect: MIT for stored credential payments
    let is_connector_mandate = request.connector_mandate_id().is_some();
    let is_off_session = request.off_session.unwrap_or(false);
    let is_setup_future = request.setup_future_usage == Some(common_enums::FutureUsage::OffSession);
    if is_connector_mandate || (is_off_session && !is_setup_future) {
        return Ok(requests::RedsysStrongCustomerAuthenticationException::Mit);
    }
    // 3. First payment in recurring series
    if is_setup_future {
        return Ok(requests::RedsysStrongCustomerAuthenticationException::Tra);
    }
    // 4. Default: amount-based
    // For Redsys, both LWV and TRA are capped at €30
    if request.money.amount() <= *LWV_THRESHOLD {
        Ok(requests::RedsysStrongCustomerAuthenticationException::Lwv)
    } else {
        Ok(requests::RedsysStrongCustomerAuthenticationException::Tra)
    }
}
fn map_exemption_indicator(
    indicator: &common_enums::ExemptionIndicator,
    is_low_value: bool,
) -> requests::RedsysStrongCustomerAuthenticationException {
    match indicator {
        common_enums::ExemptionIndicator::LowValue => {
            requests::RedsysStrongCustomerAuthenticationException::Lwv
        }
        common_enums::ExemptionIndicator::SecureCorporatePayment => {
            requests::RedsysStrongCustomerAuthenticationException::Cor
        }
        common_enums::ExemptionIndicator::ScaDelegation => {
            requests::RedsysStrongCustomerAuthenticationException::Atd
        }
        common_enums::ExemptionIndicator::TransactionRiskAssessment => {
            requests::RedsysStrongCustomerAuthenticationException::Tra
        }
        common_enums::ExemptionIndicator::RecurringOperation => {
            requests::RedsysStrongCustomerAuthenticationException::Mit
        }
        // Unmapped: fall back to amount-based
        _ if is_low_value => requests::RedsysStrongCustomerAuthenticationException::Lwv,
        _ => requests::RedsysStrongCustomerAuthenticationException::Tra,
    }
}

impl<T>
    TryFrom<
        RedsysRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for requests::RedsysAuthorizeRequest
where
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
    T::Inner: Clone,
{
    type Error = Error;

    fn try_from(
        item: RedsysRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        let card_data = requests::RedsysCardData::try_from(&Some(
            item.router_data.request.payment_method_data.clone(),
        ))?;
        let auth = RedsysAuthType::try_from(&router_data.connector_config)?;

        let billing_data = router_data.resource_common_data.get_optional_billing();
        let shipping_data = router_data.resource_common_data.get_optional_shipping();

        let (ds_merchant_excep_sca, ds_merchant_directpayment, ds_merchant_emv3ds) =
                    // Redsys does not really support no 3ds flow. The exemptions requested in the requests in which the
                    // EMV3DS data have not been reported, will be marked in the authorization. If this exemption is not
                    // accepted by the issuer, a denial will be made with Ds_Response = 0195 ("soft-decline" requires SCA).
                    // In this case, the merchant can decide to start the operation again with EMV3DS data (3DS transaction),
                    // but a new request must be sent.
                    if !item.router_data.resource_common_data.is_three_ds() {
                        let exemption = determine_exemption(router_data)?;

                        (Some(exemption), Some(true), None)
                    } else {
                        // Get authentication data from the request
                        let auth_data = router_data.request.authentication_data.as_ref().ok_or(
                            IntegrationError::MissingRequiredField {
                                field_name: "authentication_data",
                                context: Default::default(),
                            },
                        )?;

                        let three_d_s_server_trans_i_d = auth_data
                            .threeds_server_transaction_id
                            .clone()
                            .ok_or(IntegrationError::MissingRequiredField {
                                field_name: "authentication_data.threeds_server_transaction_id",
                                context: Default::default(),
                            })?;
                        let message_version = auth_data
                                            .message_version
                                            .as_ref()
                                            .map(|v| v.to_string())
                                            .ok_or(IntegrationError::MissingRequiredField {
                                                field_name: "authentication_data.message_version",
                                                context: Default::default(),
                                            })?;

                                        // Determine if this is invoke case based on threeds_completion_indicator:
                                        // - Success/Failure means 3DS method was invoked (invoke case)
                                        // - NotAvailable means no 3DS method URL was present (exempt case)
                                        let threeds_completion_indicator =
                                            router_data.request.threeds_method_comp_ind.clone();

                                        let redirect_response = router_data.request.redirect_response.as_ref().ok_or(
                                            IntegrationError::MissingRequiredField {
                                                field_name: "redirect_response",
                                                context: Default::default(),
                                            },
                                        )?;

                                        let redirect_payload_value: Option<responses::RedsysThreedsChallengeResponse> =
                                            redirect_response.payload.as_ref().and_then(|secret| {
                                                let payload_data = secret.peek();
                                                serde_json::from_value::<responses::RedsysThreedsChallengeResponse>(
                                                                            payload_data.clone(),
                                                                        )
                                                                        .ok()
                                                                    });

                                                                let emv3ds_data = match redirect_payload_value {
                                                                    Some(payload) => requests::RedsysEmvThreeDsRequestData::new(
                                                                        requests::RedsysThreeDsInfo::ChallengeResponse,
                                                                    )
                                                                    .set_protocol_version(message_version)
                                                                    .set_three_d_s_cres(payload.cres)
                                                                    .set_billing_data(billing_data)?
                                                                    .set_shipping_data(shipping_data)?,
                                                                    None => match threeds_completion_indicator {
                                                                        Some(comp_ind) => {
                                                                                                    let three_d_s_comp_ind = requests::RedsysThreeDSCompInd::from(comp_ind);
                                                                                                    let browser_info = router_data.request.browser_info.clone().ok_or(
                                                                                                        IntegrationError::MissingRequiredField {
                                                                                                            field_name: "browser_info",
                                                                                                            context: Default::default(),
                                                                                                        },
                                                                                                    )?;
                                                                                                    let continue_redirection_url = router_data
                                                                                                        .request
                                                                                                        .continue_redirection_url
                                                                                                        .as_ref()
                                                                                                        .ok_or(IntegrationError::MissingRequiredField {
                                                                                                            field_name: "continue_redirection_url",
                                                                                                            context: Default::default(),
                                                                                                        })?;

                                                                                                    requests::RedsysEmvThreeDsRequestData::new(
                                                                                                        requests::RedsysThreeDsInfo::AuthenticationData,
                                                                                                    )
                                                                                                    .set_three_d_s_server_trans_i_d(three_d_s_server_trans_i_d)
                                                                                                    .set_protocol_version(message_version)
                                                                                                    .set_three_d_s_comp_ind(three_d_s_comp_ind)
                                                                                                    .add_browser_data(browser_info)?
                                                                                                    .set_notification_u_r_l(continue_redirection_url.clone())
                                                                                                    .set_billing_data(billing_data)?
                                                                                                    .set_shipping_data(shipping_data)?
                                                                                                }
                                                                                                None => {
                                                                                                    return Err(IntegrationError::MissingRequiredField {
                                                                                                        field_name: "threeds_completion_indicator",
                                                                                                        context: Default::default(),
                                                                                                    })?;
                                                                                                }
                                                                                            },
                                                                                        };

                                                                                        (None, None, Some(emv3ds_data))
                                                                                    };

        let is_auto_capture = router_data.request.is_auto_capture();
        let ds_merchant_transactiontype = if is_auto_capture {
            requests::RedsysTransactionType::Payment
        } else {
            requests::RedsysTransactionType::Preauthorization
        };

        let ds_merchant_order = get_ds_merchant_order(
            router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            router_data.request.metadata.as_ref(),
        )?;

        let payment_request = requests::RedsysPaymentRequest {
            ds_merchant_amount: RedsysAmountConvertor::convert(&router_data.request.money)?,
            ds_merchant_currency: router_data.request.currency.iso_4217().to_owned(),
            ds_merchant_cvv2: card_data.cvv2,
            ds_merchant_emv3ds,
            ds_merchant_expirydate: card_data.expiry_date,
            ds_merchant_merchantcode: auth.merchant_id.clone(),
            ds_merchant_order,
            ds_merchant_pan: cards::CardNumber::try_from(card_data.card_number.peek().to_string())
                .change_context(IntegrationError::RequestEncodingFailed {
                    context: Default::default(),
                })
                .attach_printable("Invalid card number")?,
            ds_merchant_terminal: auth.terminal_id.clone(),
            ds_merchant_transactiontype,
            ds_merchant_directpayment,
            ds_merchant_excep_sca,
        };

        let transaction = Self::try_from((&payment_request, &auth))?;
        Ok(transaction)
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<responses::RedsysResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = ResponseError;

    fn try_from(
        item: ResponseRouterData<responses::RedsysResponse, Self>,
    ) -> Result<Self, Self::Error> {
        match item.response {
            responses::RedsysResponse::RedsysResponse(ref transaction) => {
                let response_data: responses::RedsysPaymentsResponse = to_connector_response_data(
                    &transaction.ds_merchant_parameters.clone().expose(),
                    item.http_code,
                )?;

                let auth_data = item.router_data.request.authentication_data.clone();
                let is_three_ds = item.router_data.resource_common_data.is_three_ds();

                let (authenticate_response, status, ds_order) = get_payments_response(
                    response_data,
                    item.router_data.request.capture_method,
                    auth_data,
                    is_three_ds,
                    item.http_code,
                    true,
                )?;

                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status,
                        connector_feature_data: item
                            .router_data
                            .resource_common_data
                            .connector_feature_data,
                        reference_id: Some(ds_order),

                        ..item.router_data.resource_common_data
                    },
                    response: authenticate_response,
                    ..item.router_data
                })
            }
            responses::RedsysResponse::RedsysErrorResponse(ref err) => Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: common_enums::AttemptStatus::Failure,
                    ..item.router_data.resource_common_data
                },
                response: Err(domain_types::router_data::ErrorResponse {
                    code: err.error_code.clone(),
                    message: err
                        .error_code_description
                        .clone()
                        .unwrap_or_else(|| err.error_code.clone()),
                    reason: err.error_code_description.clone(),
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: None,
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..item.router_data
            }),
        }
    }
}

// Capture

impl<T>
    TryFrom<
        RedsysRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for requests::RedsysCaptureRequest
where
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
{
    type Error = Error;

    fn try_from(
        item: RedsysRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = RedsysAuthType::try_from(&router_data.connector_config)?;
        let connector_transaction_id = match &router_data.request.connector_transaction_id {
            ResponseId::ConnectorTransactionId(id) => Ok(id.clone()),
            _ => Err(IntegrationError::MissingConnectorTransactionID {
                context: Default::default(),
            }),
        }?;

        let capture_request = requests::RedsysOperationRequest {
            ds_merchant_amount: RedsysAmountConvertor::convert(&router_data.request.capture_money)?,
            ds_merchant_currency: router_data.request.currency.iso_4217().to_owned(),
            ds_merchant_merchantcode: auth.merchant_id.clone(),
            ds_merchant_order: connector_transaction_id,
            ds_merchant_terminal: auth.terminal_id.clone(),
            ds_merchant_transactiontype: requests::RedsysTransactionType::Confirmation,
        };

        let transaction = Self::try_from((&capture_request, &auth))?;
        Ok(transaction)
    }
}

impl TryFrom<ResponseRouterData<responses::RedsysResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = ResponseError;

    fn try_from(
        item: ResponseRouterData<responses::RedsysResponse, Self>,
    ) -> Result<Self, Self::Error> {
        match item.response {
            responses::RedsysResponse::RedsysResponse(ref transaction) => {
                let response_data: responses::RedsysOperationsResponse =
                    to_connector_response_data(
                        &transaction.ds_merchant_parameters.clone().expose(),
                        item.http_code,
                    )?;

                let attempt_status = get_redsys_attempt_status(
                    response_data.ds_response.clone(),
                    item.router_data.request.capture_method,
                    false,
                    item.http_code,
                )?;

                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status: attempt_status,
                        ..item.router_data.resource_common_data
                    },
                    response: Ok(PaymentsResponseData::TransactionResponse {
                        resource_id: ResponseId::ConnectorTransactionId(
                            response_data.ds_order.clone(),
                        ),
                        redirection_data: None,
                        mandate_reference: None,
                        connector_metadata: None,
                        network_txn_id: None,
                        network_txn_link_id: None,
                        connector_response_reference_id: Some(response_data.ds_order),
                        incremental_authorization_allowed: None,
                        status_code: item.http_code,
                        splits: None,
                        payment_account_reference: None,
                    }),
                    ..item.router_data
                })
            }
            responses::RedsysResponse::RedsysErrorResponse(ref err) => Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: common_enums::AttemptStatus::Failure,
                    ..item.router_data.resource_common_data
                },
                response: Err(domain_types::router_data::ErrorResponse {
                    code: err.error_code.clone(),
                    message: err
                        .error_code_description
                        .clone()
                        .unwrap_or_else(|| err.error_code.clone()),
                    reason: err.error_code_description.clone(),
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: None,
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..item.router_data
            }),
        }
    }
}
