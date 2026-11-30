use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    pii,
};

use crate::{connectors::cybersource::CybersourceRouterData, types::ResponseRouterData, utils};
use domain_types::{
    connector_flow::Authenticate,
    connector_types::{
        DeviceChannel, PaymentFlowData, PaymentsAuthenticateData, PaymentsResponseData,
    },
    errors::{ConnectorError, IntegrationError},
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes},
    router_data::ErrorResponse,
    router_data_v2::RouterDataV2,
    router_request_types,
    router_response_types::RedirectForm,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::Serialize;

use super::*;

/// Builds the `three_ds_data` JSON surfaced in `connector_feature_data` for the Authenticate flow.
///
/// Matches Hyperswitch, which serializes only the slim `CybersourceConsumerAuthValidateResponse`
/// subset (`ucafCollectionIndicator`, `cavv`, `ucafAuthenticationData`, `xid`,
/// `specificationVersion`, `directoryServerTransactionId`, `indicator`) into `three_ds_data`.
fn get_three_ds_data_for_authenticate_response(
    validate_response: &CybersourceConsumerAuthValidateResponse,
) -> serde_json::Value {
    serde_json::json!({
        "ucafCollectionIndicator": validate_response.ucaf_collection_indicator,
        "cavv": validate_response.cavv,
        "ucafAuthenticationData": validate_response.ucaf_authentication_data,
        "xid": validate_response.xid,
        "specificationVersion": validate_response.specification_version,
        "directoryServerTransactionId": validate_response.directory_server_transaction_id,
        "paresStatus": validate_response.pares_status,
        "veresEnrolled": validate_response.veres_enrolled,
        "indicator": validate_response.indicator,
        "ecommerceIndicator": validate_response.ecommerce_indicator,
    })
}

/// Builds the `AuthenticationData` for the Authenticate flow.
///
/// Matches Hyperswitch's `UcsAuthenticationData` mapping for cybersource: `eci` comes from
/// `indicator`, while `threeds_server_transaction_id`, `acs_transaction_id` and `trans_status`
/// are intentionally left empty (the richer values are carried in `connector_feature_data`).
fn get_authentication_data_for_authenticate_response(
    validate_response: &CybersourceConsumerAuthValidateResponse,
) -> router_request_types::AuthenticationData {
    router_request_types::AuthenticationData {
        eci: validate_response.indicator.clone(),
        cavv: validate_response.cavv.clone(),
        threeds_server_transaction_id: None,
        message_version: validate_response.specification_version.clone(),
        ds_trans_id: validate_response
            .directory_server_transaction_id
            .as_ref()
            .map(|id| id.clone().expose()),
        acs_transaction_id: None,
        trans_status: None,
        transaction_id: validate_response.xid.clone(),
        ucaf_collection_indicator: validate_response.ucaf_collection_indicator.clone(),
        exemption_indicator: None,
        network_params: None,
        created_at: None,
        challenge_code: None,
        challenge_cancel: None,
        challenge_code_reason: None,
        message_extension: None,
        authentication_type: None,
    }
}

/// `consumerAuthenticationInformation.deviceChannel` of the enrollment check: the
/// channel the cardholder is authenticated on (`Browser` or `SDK`; the documented
/// third value `3RI` is merchant-initiated and has no request input here).
#[derive(Debug, Clone, Serialize)]
pub enum CybersourceDeviceChannel {
    Browser,
    #[serde(rename = "SDK")]
    Sdk,
}

impl From<&DeviceChannel> for CybersourceDeviceChannel {
    fn from(channel: &DeviceChannel) -> Self {
        match channel {
            DeviceChannel::Browser => Self::Browser,
            DeviceChannel::App => Self::Sdk,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceConsumerAuthInformationRequest {
    return_url: String,
    reference_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    device_channel: Option<CybersourceDeviceChannel>,
}

/// `deviceInformation` of the enrollment check: the browser data the directory
/// server needs to qualify a transaction for EMV 3-D Secure. Mirrors Hyperswitch.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceDeviceInformation {
    http_accept_content: String,
    http_browser_color_depth: String,
    http_browser_java_enabled: bool,
    http_browser_java_script_enabled: bool,
    http_browser_language: String,
    http_browser_screen_height: String,
    http_browser_screen_width: String,
    http_browser_time_difference: String,
    ip_address: Secret<String, pii::IpAddress>,
    user_agent_browser_value: String,
}

impl TryFrom<&router_request_types::BrowserInformation> for CybersourceDeviceInformation {
    type Error = error_stack::Report<IntegrationError>;

    /// All ten fields are required once browser information is supplied: a partial
    /// `deviceInformation` makes the directory server reject the EMV 3DS request, so
    /// a missing field is refused here (`browser_info.<field>`) instead of being sent.
    fn try_from(
        browser_info: &router_request_types::BrowserInformation,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            http_accept_content: browser_info.get_accept_header()?,
            http_browser_color_depth: browser_info.get_color_depth()?.to_string(),
            http_browser_java_enabled: browser_info.get_java_enabled()?,
            http_browser_java_script_enabled: browser_info.get_java_script_enabled()?,
            http_browser_language: browser_info.get_language()?,
            http_browser_screen_height: browser_info.get_screen_height()?.to_string(),
            http_browser_screen_width: browser_info.get_screen_width()?.to_string(),
            http_browser_time_difference: browser_info.get_time_zone()?.to_string(),
            ip_address: browser_info.get_ip_address()?,
            user_agent_browser_value: browser_info.get_user_agent()?,
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceAuthEnrollmentRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    payment_information: PaymentInformation<T>,
    client_reference_information: ClientReferenceInformation,
    consumer_authentication_information: CybersourceConsumerAuthInformationRequest,
    order_information: OrderInformationWithBill,
    #[serde(skip_serializing_if = "Option::is_none")]
    device_information: Option<CybersourceDeviceInformation>,
}

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<CybersourceAuthenticateResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsAuthenticateData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<CybersourceAuthenticateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        match item.response {
            CybersourceAuthenticateResponse::ClientAuthCheckInfo(info_response) => {
                let status = common_enums::AttemptStatus::from(info_response.status);
                let risk_info: Option<ClientRiskInformation> = None;
                if domain_types::utils::is_payment_failure(status) {
                    let response = Err(get_error_response(
                        &info_response.error_information,
                        &None,
                        &risk_info,
                        Some(status),
                        item.http_code,
                        info_response.id.clone(),
                    ));

                    Ok(Self {
                        resource_common_data: PaymentFlowData {
                            status,
                            ..item.router_data.resource_common_data
                        },
                        response,
                        ..item.router_data
                    })
                } else {
                    let connector_response_reference_id = Some(
                        info_response
                            .client_reference_information
                            .code
                            .unwrap_or(info_response.id.clone()),
                    );

                    let redirection_data = match (
                        info_response
                            .consumer_authentication_information
                            .access_token
                            .clone(),
                        info_response
                            .consumer_authentication_information
                            .step_up_url
                            .clone(),
                    ) {
                        (Some(token), Some(step_up_url)) => {
                            Some(RedirectForm::CybersourceConsumerAuth {
                                access_token: token,
                                step_up_url,
                            })
                        }
                        _ => None,
                    };

                    let validate_response = &info_response
                        .consumer_authentication_information
                        .validate_response;
                    let connector_feature_data = Some(serde_json::json!({
                        "three_ds_data":
                            get_three_ds_data_for_authenticate_response(validate_response)
                    }));
                    let authentication_data = Some(
                        get_authentication_data_for_authenticate_response(validate_response),
                    );

                    Ok(Self {
                        resource_common_data: PaymentFlowData {
                            status,
                            ..item.router_data.resource_common_data
                        },
                        response: Ok(PaymentsResponseData::AuthenticateResponse {
                            resource_id: None,
                            redirection_data: redirection_data.map(Box::new),
                            connector_response_reference_id,
                            authentication_data,
                            connector_feature_data,
                            status_code: item.http_code,
                            mandate_reference: None,
                            network_txn_id: None,
                            network_txn_link_id: None,
                        }),
                        ..item.router_data
                    })
                }
            }
            CybersourceAuthenticateResponse::ErrorInformation(error_response) => {
                let detailed_error_info =
                    error_response
                        .error_information
                        .details
                        .to_owned()
                        .map(|details| {
                            details
                                .iter()
                                .map(|details| format!("{} : {}", details.field, details.reason))
                                .collect::<Vec<_>>()
                                .join(", ")
                        });

                let reason = get_error_reason(
                    error_response.error_information.message,
                    detailed_error_info,
                    None,
                );
                let error_message = error_response.error_information.reason.to_owned();
                let response = Err(ErrorResponse {
                    code: error_message.clone().unwrap_or(NO_ERROR_CODE.to_string()),
                    message: error_message.unwrap_or(NO_ERROR_MESSAGE.to_string()),
                    reason,
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: Some(error_response.id.clone()),
                    network_advice_code: None,
                    network_decline_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                });
                Ok(Self {
                    response,
                    resource_common_data: PaymentFlowData {
                        status: common_enums::AttemptStatus::AuthenticationFailed,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                })
            }
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        CybersourceRouterData<
            RouterDataV2<
                Authenticate,
                PaymentFlowData,
                PaymentsAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for CybersourceAuthEnrollmentRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: CybersourceRouterData<
            RouterDataV2<
                Authenticate,
                PaymentFlowData,
                PaymentsAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let client_reference_information = ClientReferenceInformation {
            code: Some(
                item.router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
        };
        let payment_method_data = item.router_data.request.payment_method_data.clone().ok_or(
            IntegrationError::MissingRequiredField {
                field_name: "payment_method_data",
                context: Default::default(),
            },
        )?;
        let payment_information = match payment_method_data {
            PaymentMethodData::Card(ccard) => {
                let card_type = resolve_cybersource_card_type(
                    ccard.card_network.clone(),
                    ccard.card_number.peek(),
                );

                Ok(PaymentInformation::Cards(Box::new(
                    CardPaymentInformation {
                        card: Card {
                            number: ccard.card_number,
                            expiration_month: ccard.card_exp_month,
                            expiration_year: ccard.card_exp_year,
                            security_code: Some(ccard.card_cvc),
                            card_type,
                            type_selection_indicator: Some("1".to_owned()),
                        },
                    },
                )))
            }
            PaymentMethodData::Wallet(_)
            | PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::PayLater(_)
            | PaymentMethodData::BankRedirect(_)
            | PaymentMethodData::BankDebit(_)
            | PaymentMethodData::BankTransfer(_)
            | PaymentMethodData::Crypto(_)
            | PaymentMethodData::MandatePayment
            | PaymentMethodData::Reward
            | PaymentMethodData::RealTimePayment(_)
            | PaymentMethodData::CardWithNoCvc(_)
            | PaymentMethodData::MobilePayment(_)
            | PaymentMethodData::Upi(_)
            | PaymentMethodData::Voucher(_)
            | PaymentMethodData::GiftCard(_)
            | PaymentMethodData::OpenBanking(_)
            | PaymentMethodData::PaymentMethodToken(_)
            | PaymentMethodData::NetworkToken(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_) => {
                Err(IntegrationError::NotImplemented(
                    utils::get_unimplemented_payment_method_error_message("Cybersource"),
                    Default::default(),
                ))
            }
        }?;

        let redirect_response = item.router_data.request.redirect_response.clone().ok_or(
            IntegrationError::MissingRequiredField {
                field_name: "redirect_response",
                context: Default::default(),
            },
        )?;
        let total_amount = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;
        let amount_details = Amount {
            tax_amount: None,
            discount_amount: None,
            duty_amount: None,
            freight_amount: None,
            total_amount,
            currency: item.router_data.request.currency.ok_or(
                IntegrationError::MissingRequiredField {
                    field_name: "currency",
                    context: Default::default(),
                },
            )?,
        };

        let param = redirect_response
            .params
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "request.redirect_response.params",
                context: Default::default(),
            })?;

        let reference_id = param
            .clone()
            .peek()
            .split('=')
            .next_back()
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "request.redirect_response.params.reference_id",
                context: Default::default(),
            })?
            .to_string();
        let email = item
            .router_data
            .resource_common_data
            .get_billing_email()
            .or(item
                .router_data
                .request
                .email
                .clone()
                .ok_or_else(utils::missing_field_err("email")))?;
        let bill_to = build_bill_to(
            item.router_data.resource_common_data.get_optional_billing(),
            email,
        )?;
        let order_information = OrderInformationWithBill {
            amount_details,
            bill_to: Some(bill_to),
            ship_to: None,
            line_items: None,
            invoice_details: None,
        };
        // Absent browser information sends no deviceInformation; partial browser
        // information is refused (see CybersourceDeviceInformation).
        let device_information = item
            .router_data
            .request
            .browser_info
            .as_ref()
            .map(CybersourceDeviceInformation::try_from)
            .transpose()?;
        let device_channel = item
            .router_data
            .request
            .device_channel
            .as_ref()
            .map(CybersourceDeviceChannel::from);

        Ok(Self {
            payment_information,
            client_reference_information,
            consumer_authentication_information: CybersourceConsumerAuthInformationRequest {
                return_url: item
                    .router_data
                    .request
                    .continue_redirection_url
                    .clone()
                    .ok_or(IntegrationError::MissingRequiredField {
                        field_name: "continue_redirection_url",
                        context: Default::default(),
                    })?
                    .to_string(),
                reference_id,
                device_channel,
            },
            order_information,
            device_information,
        })
    }
}
