use super::*;
use common_utils::{ext_traits::ValueExt, types::SemanticVersion};
use domain_types::{
    connector_flow::{Authenticate, PostAuthenticate, PreAuthenticate},
    connector_types::{
        DeviceChannel, PaymentsAuthenticateData, PaymentsPostAuthenticateData,
        PaymentsPreAuthenticateData,
    },
    router_request_types,
    router_response_types::RedirectForm,
};
use hyperswitch_masking::PeekInterface;

// ---------------------------------------------------------------------------
// PreAuthenticate (risk/v1/authentication-setups) — device data collection
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankOfAmericaConsumerAuthInformationResponse {
    access_token: Secret<String>,
    device_data_collection_url: String,
    reference_id: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankOfAmericaClientAuthSetupInfoResponse {
    id: String,
    client_reference_information: ClientReferenceInformation,
    consumer_authentication_information: BankOfAmericaConsumerAuthInformationResponse,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum BankOfAmericaAuthSetupResponse {
    ClientAuthSetupInfo(Box<BankOfAmericaClientAuthSetupInfoResponse>),
    ErrorInformation(Box<BankOfAmericaErrorInformationResponse>),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankOfAmericaAuthSetupRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    payment_information: PaymentInformation<T>,
    client_reference_information: ClientReferenceInformation,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        BankofamericaRouterData<
            RouterDataV2<
                PreAuthenticate,
                PaymentFlowData,
                PaymentsPreAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for BankOfAmericaAuthSetupRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: BankofamericaRouterData<
            RouterDataV2<
                PreAuthenticate,
                PaymentFlowData,
                PaymentsPreAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let payment_method_data = item
            .router_data
            .request
            .payment_method_data
            .as_ref()
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "payment_method_data",
                context: Default::default(),
            })?;

        match payment_method_data.clone() {
            PaymentMethodData::Card(ccard) => {
                let payment_information =
                    PaymentInformation::Cards(Box::new(CardPaymentInformation {
                        card: build_boa_card(ccard),
                    }));
                let client_reference_information = ClientReferenceInformation {
                    code: Some(
                        item.router_data
                            .resource_common_data
                            .connector_request_reference_id
                            .clone(),
                    ),
                };
                Ok(Self {
                    payment_information,
                    client_reference_information,
                })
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
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
            | PaymentMethodData::WalletProxy(_) => {
                Err(error_stack::report!(IntegrationError::NotSupported {
                    message: utils::get_unimplemented_payment_method_error_message(
                        "Bank of America"
                    ),
                    connector: "Bank of America",
                    context: Default::default(),
                }))
            }
        }
    }
}

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<BankOfAmericaAuthSetupResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsPreAuthenticateData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<BankOfAmericaAuthSetupResponse, Self>,
    ) -> Result<Self, Self::Error> {
        match item.response {
            BankOfAmericaAuthSetupResponse::ClientAuthSetupInfo(info_response) => Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: common_enums::AttemptStatus::AuthenticationPending,
                    ..item.router_data.resource_common_data
                },
                response: Ok(PaymentsResponseData::PreAuthenticateResponse {
                    resource_id: None,
                    redirection_data: Some(Box::new(RedirectForm::CybersourceAuthSetup {
                        access_token: info_response
                            .consumer_authentication_information
                            .access_token,
                        ddc_url: info_response
                            .consumer_authentication_information
                            .device_data_collection_url,
                        reference_id: info_response
                            .consumer_authentication_information
                            .reference_id,
                    })),
                    connector_response_reference_id: Some(
                        info_response
                            .client_reference_information
                            .code
                            .unwrap_or(info_response.id.clone()),
                    ),
                    status_code: item.http_code,
                    authentication_data: None,
                }),
                ..item.router_data
            }),
            BankOfAmericaAuthSetupResponse::ErrorInformation(error_response) => {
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
                let error_message = error_response.error_information.reason;
                Ok(Self {
                    response: Err(ErrorResponse {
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
                    }),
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

// ---------------------------------------------------------------------------
// Authenticate (risk/v1/authentications) — enrollment check
// ---------------------------------------------------------------------------

/// `consumerAuthenticationInformation.deviceChannel` of the enrollment check.
#[derive(Debug, Clone, Serialize)]
pub enum BankOfAmericaDeviceChannel {
    Browser,
    #[serde(rename = "SDK")]
    Sdk,
}

impl TryFrom<&DeviceChannel> for BankOfAmericaDeviceChannel {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(channel: &DeviceChannel) -> Result<Self, Self::Error> {
        match channel {
            DeviceChannel::Browser => Ok(Self::Browser),
            DeviceChannel::App => Ok(Self::Sdk),
            DeviceChannel::ThreeRi => Err(IntegrationError::NotSupported {
                message: "3DS Requestor Initiated authentication".to_string(),
                connector: "Bank of America",
                context: Default::default(),
            }
            .into()),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankOfAmericaConsumerAuthInformationRequest {
    return_url: String,
    reference_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    device_channel: Option<BankOfAmericaDeviceChannel>,
}

/// `deviceInformation` of the enrollment check.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankOfAmericaDeviceInformation {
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

impl TryFrom<&router_request_types::BrowserInformation> for BankOfAmericaDeviceInformation {
    type Error = error_stack::Report<IntegrationError>;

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
pub struct BankOfAmericaAuthEnrollmentRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    payment_information: PaymentInformation<T>,
    client_reference_information: ClientReferenceInformation,
    consumer_authentication_information: BankOfAmericaConsumerAuthInformationRequest,
    order_information: OrderInformationWithBill,
    #[serde(skip_serializing_if = "Option::is_none")]
    device_information: Option<BankOfAmericaDeviceInformation>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        BankofamericaRouterData<
            RouterDataV2<
                Authenticate,
                PaymentFlowData,
                PaymentsAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for BankOfAmericaAuthEnrollmentRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: BankofamericaRouterData<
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
            PaymentMethodData::Card(ccard) => Ok(PaymentInformation::Cards(Box::new(
                CardPaymentInformation {
                    card: build_boa_card(ccard),
                },
            ))),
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
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
            | PaymentMethodData::WalletProxy(_) => {
                Err(IntegrationError::NotImplemented(
                    utils::get_unimplemented_payment_method_error_message("Bank of America"),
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
            total_amount,
            currency: item.router_data.request.currency.ok_or(
                IntegrationError::MissingRequiredField {
                    field_name: "currency",
                    context: Default::default(),
                },
            )?,
            tax_amount: None,
            discount_amount: None,
            duty_amount: None,
            freight_amount: None,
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
        let device_information = item
            .router_data
            .request
            .browser_info
            .as_ref()
            .map(BankOfAmericaDeviceInformation::try_from)
            .transpose()?;
        let device_channel = item
            .router_data
            .request
            .device_channel
            .as_ref()
            .map(BankOfAmericaDeviceChannel::try_from)
            .transpose()?;

        Ok(Self {
            payment_information,
            client_reference_information,
            consumer_authentication_information: BankOfAmericaConsumerAuthInformationRequest {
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

// ---------------------------------------------------------------------------
// Authenticate response
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum BankOfAmericaAuthenticateResponse {
    ClientAuthCheckInfo(Box<BankOfAmericaClientAuthCheckInfoResponse>),
    ErrorInformation(Box<BankOfAmericaErrorInformationResponse>),
}

/// Type alias used so the `create_all_prerequisites!` macro generates a distinct
/// response-templating type for the PostAuthenticate leg (it shares the wire shape
/// with Authenticate).
pub type BankOfAmericaPostAuthenticateResponse = BankOfAmericaAuthenticateResponse;

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<BankOfAmericaAuthenticateResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsAuthenticateData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<BankOfAmericaAuthenticateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        match item.response {
            BankOfAmericaAuthenticateResponse::ClientAuthCheckInfo(info_response) => {
                let status = common_enums::AttemptStatus::from(info_response.status);
                let risk_info: Option<ClientRiskInformation> = None;
                if is_payment_failure(status) {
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
            BankOfAmericaAuthenticateResponse::ErrorInformation(error_response) => {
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

// ---------------------------------------------------------------------------
// PostAuthenticate (risk/v1/authentication-results) — validation
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct BankOfAmericaRedirectionAuthResponse {
    #[serde(alias = "transaction_id", alias = "transactionId")]
    pub transaction_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankOfAmericaConsumerAuthInformationValidateRequest {
    authentication_transaction_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankOfAmericaAuthValidateRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    payment_information: PaymentInformation<T>,
    client_reference_information: ClientReferenceInformation,
    consumer_authentication_information: BankOfAmericaConsumerAuthInformationValidateRequest,
    order_information: OrderInformation,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        BankofamericaRouterData<
            RouterDataV2<
                PostAuthenticate,
                PaymentFlowData,
                PaymentsPostAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for BankOfAmericaAuthValidateRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: BankofamericaRouterData<
            RouterDataV2<
                PostAuthenticate,
                PaymentFlowData,
                PaymentsPostAuthenticateData<T>,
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
            PaymentMethodData::Card(ccard) => Ok(PaymentInformation::Cards(Box::new(
                CardPaymentInformation {
                    card: build_boa_card(ccard),
                },
            ))),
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
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
            | PaymentMethodData::WalletProxy(_) => {
                Err(IntegrationError::NotImplemented(
                    utils::get_unimplemented_payment_method_error_message("Bank of America"),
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
            total_amount,
            currency: item.router_data.request.currency.ok_or(
                IntegrationError::MissingRequiredField {
                    field_name: "currency",
                    context: Default::default(),
                },
            )?,
            tax_amount: None,
            discount_amount: None,
            duty_amount: None,
            freight_amount: None,
        };

        let redirection_response: BankOfAmericaRedirectionAuthResponse = redirect_response
            .payload
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "request.redirect_response.payload",
                context: Default::default(),
            })?
            .expose()
            .parse_value("BankOfAmericaRedirectionAuthResponse")
            .change_context(IntegrationError::InvalidDataFormat {
                field_name: "BankOfAmericaRedirectionAuthResponse",
                context: Default::default(),
            })?;
        let order_information = OrderInformation { amount_details };

        Ok(Self {
            payment_information,
            client_reference_information,
            consumer_authentication_information:
                BankOfAmericaConsumerAuthInformationValidateRequest {
                    authentication_transaction_id: redirection_response.transaction_id,
                },
            order_information,
        })
    }
}

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<BankOfAmericaAuthenticateResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsPostAuthenticateData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<BankOfAmericaAuthenticateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        match item.response {
            BankOfAmericaAuthenticateResponse::ClientAuthCheckInfo(info_response) => {
                let status = common_enums::AttemptStatus::from(info_response.status);
                let risk_info: Option<ClientRiskInformation> = None;
                if is_payment_failure(status) {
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

                    let validate_response = &info_response
                        .consumer_authentication_information
                        .validate_response;
                    let three_ds_data = serde_json::to_value(validate_response)
                        .change_context(ConnectorError::response_handling_failed(item.http_code))?;
                    let connector_feature_data = Some(Secret::new(serde_json::json!({
                        "three_ds_data": three_ds_data
                    })));

                    Ok(Self {
                        resource_common_data: PaymentFlowData {
                            status,
                            connector_feature_data,
                            ..item.router_data.resource_common_data
                        },
                        response: Ok(PaymentsResponseData::PostAuthenticateResponse {
                            authentication_data: Some(
                                get_authentication_data_for_validation_response(
                                    info_response.consumer_authentication_information,
                                ),
                            ),
                            connector_response_reference_id,
                            status_code: item.http_code,
                        }),
                        ..item.router_data
                    })
                }
            }
            BankOfAmericaAuthenticateResponse::ErrorInformation(error_response) => {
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

// ---------------------------------------------------------------------------
// Enrollment status
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BankOfAmericaAuthEnrollmentStatus {
    PendingAuthentication,
    AuthenticationSuccessful,
    AuthenticationFailed,
    /// Any payer-authentication status this connector does not list.
    #[serde(other)]
    Unknown,
}

impl From<BankOfAmericaAuthEnrollmentStatus> for common_enums::AttemptStatus {
    fn from(item: BankOfAmericaAuthEnrollmentStatus) -> Self {
        match item {
            BankOfAmericaAuthEnrollmentStatus::PendingAuthentication => Self::AuthenticationPending,
            BankOfAmericaAuthEnrollmentStatus::AuthenticationSuccessful => {
                Self::AuthenticationSuccessful
            }
            BankOfAmericaAuthEnrollmentStatus::AuthenticationFailed => Self::AuthenticationFailed,
            BankOfAmericaAuthEnrollmentStatus::Unknown => Self::AuthenticationPending,
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankOfAmericaConsumerAuthValidateResponse {
    pares_status: Option<BankOfAmericaParesStatus>,
    veres_enrolled: Option<BankOfAmericaVeresEnrolled>,
    ucaf_collection_indicator: Option<String>,
    cavv: Option<Secret<String>>,
    ucaf_authentication_data: Option<Secret<String>>,
    xid: Option<String>,
    specification_version: Option<SemanticVersion>,
    directory_server_transaction_id: Option<Secret<String>>,
    acs_transaction_id: Option<String>,
    three_d_s_server_transaction_id: Option<String>,
    indicator: Option<String>,
    ecommerce_indicator: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct BankOfAmericaThreeDSMetadata {
    three_ds_data: BankOfAmericaConsumerAuthValidateResponse,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankOfAmericaConsumerAuthInformationEnrollmentResponse {
    access_token: Option<Secret<String>>,
    step_up_url: Option<String>,
    authentication_transaction_id: Option<String>,
    #[serde(flatten)]
    validate_response: BankOfAmericaConsumerAuthValidateResponse,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankOfAmericaClientAuthCheckInfoResponse {
    id: String,
    client_reference_information: ClientReferenceInformation,
    consumer_authentication_information: BankOfAmericaConsumerAuthInformationEnrollmentResponse,
    status: BankOfAmericaAuthEnrollmentStatus,
    error_information: Option<BankOfAmericaErrorInformation>,
}

// ---------------------------------------------------------------------------
// Helpers shared by the 3DS legs and Authorize
// ---------------------------------------------------------------------------

fn build_boa_card<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    ccard: payment_method_data::Card<T>,
) -> Card<T> {
    let card_type = match ccard.card_network.clone().and_then(get_boa_card_type) {
        Some(card_network) => Some(card_network.to_string()),
        None => domain_types::utils::get_card_issuer(ccard.card_number.peek())
            .ok()
            .map(card_issuer_to_string),
    };
    Card {
        number: ccard.card_number,
        expiration_month: ccard.card_exp_month,
        expiration_year: ccard.card_exp_year,
        security_code: Some(ccard.card_cvc),
        card_type,
        type_selection_indicator: Some("1".to_owned()),
    }
}

fn get_authentication_data_for_validation_response(
    response: BankOfAmericaConsumerAuthInformationEnrollmentResponse,
) -> router_request_types::AuthenticationData {
    let trans_status = response
        .validate_response
        .pares_status
        .map(common_enums::TransactionStatus::from);
    let cavv = response
        .validate_response
        .ucaf_authentication_data
        .or(response.validate_response.cavv);
    let eci = response.validate_response.indicator;
    let ucaf_collection_indicator = response.validate_response.ucaf_collection_indicator.clone();
    let ds_trans_id = response
        .validate_response
        .directory_server_transaction_id
        .map(|id| id.expose());
    router_request_types::AuthenticationData {
        ucaf_collection_indicator,
        eci,
        cavv,
        threeds_server_transaction_id: response.validate_response.three_d_s_server_transaction_id,
        message_version: response.validate_response.specification_version,
        trans_status,
        ds_trans_id,
        acs_transaction_id: response.validate_response.acs_transaction_id,
        transaction_id: response.validate_response.xid,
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
    }
}

/// Builds the `three_ds_data` JSON surfaced in `connector_feature_data` for the Authenticate flow.
fn get_three_ds_data_for_authenticate_response(
    validate_response: &BankOfAmericaConsumerAuthValidateResponse,
) -> Value {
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

/// `connector_feature_data` key under which the Authenticate / PostAuthenticate legs
/// hand their result to Authorize.
const THREE_DS_DATA_KEY: &str = "three_ds_data";

/// Reads the result of a Bank of America-run payer authentication from the Authorize
/// request's `connector_feature_data`.
pub(crate) fn get_three_ds_data_for_authorize(
    connector_feature_data: Option<&pii::SecretSerdeValue>,
) -> Result<Option<BankOfAmericaConsumerAuthValidateResponse>, error_stack::Report<IntegrationError>>
{
    let has_three_ds_data = connector_feature_data
        .is_some_and(|feature_data| feature_data.peek().get(THREE_DS_DATA_KEY).is_some());
    if !has_three_ds_data {
        return Ok(None);
    }
    connector_feature_data
        .map(|feature_data| {
            serde_json::from_value::<BankOfAmericaThreeDSMetadata>(feature_data.peek().clone())
                .map(|metadata| metadata.three_ds_data)
                .change_context(IntegrationError::InvalidDataFormat {
                    field_name: "connector_feature_data.three_ds_data",
                    context: utils::integration_ctx(
                        "connector_feature_data carries a three_ds_data object that is not a Bank of America payer-authentication result",
                        "Forward the connector_feature_data returned by the Authenticate or PostAuthenticate call unchanged",
                    ),
                })
        })
        .transpose()
}

/// Commerce indicator of an authorization that follows a Bank of America-run payer
/// authentication.
pub(crate) fn get_commerce_indicator_for_three_ds_data(
    three_ds_data: &BankOfAmericaConsumerAuthValidateResponse,
) -> String {
    three_ds_data
        .indicator
        .clone()
        .or_else(|| three_ds_data.ecommerce_indicator.clone())
        .unwrap_or_else(|| String::from("internet"))
}

/// Builds `consumerAuthenticationInformation` of the authorization from the
/// authentication leg's `three_ds_data`. Fails closed on a failed/rejected/incomplete
/// authentication or a `three_ds_data` that states no outcome at all.
pub(crate) fn build_consumer_auth_information_from_three_ds_data(
    three_ds_data: BankOfAmericaConsumerAuthValidateResponse,
) -> Result<BankOfAmericaConsumerAuthInformation, error_stack::Report<IntegrationError>> {
    let has_authentication_value =
        three_ds_data.cavv.is_some() || three_ds_data.ucaf_authentication_data.is_some();
    let enrollment_answered_without_authentication = matches!(
        three_ds_data.veres_enrolled,
        Some(BankOfAmericaVeresEnrolled::Unavailable)
            | Some(BankOfAmericaVeresEnrolled::Bypassed)
            | Some(BankOfAmericaVeresEnrolled::NotEnrolled)
    );
    let refused = match three_ds_data.pares_status {
        Some(BankOfAmericaParesStatus::AuthenticationFailed)
        | Some(BankOfAmericaParesStatus::AuthenticationRejected)
        | Some(BankOfAmericaParesStatus::CardChallenged) => true,
        Some(BankOfAmericaParesStatus::AuthenticationSuccessful)
        | Some(BankOfAmericaParesStatus::AuthenticationAttempted)
        | Some(BankOfAmericaParesStatus::AuthenticationNotCompleted) => false,
        None => !has_authentication_value && !enrollment_answered_without_authentication,
    };
    if refused {
        return Err(IntegrationError::InvalidDataFormat {
            field_name: "connector_feature_data.three_ds_data.paresStatus",
            context: utils::integration_ctx(
                "the payer authentication forwarded in three_ds_data failed, was rejected, stopped at an unfinished challenge, or states no outcome at all",
                "Do not authorize after a failed authentication; complete the challenge (PostAuthenticate) or send the payment without three_ds_data",
            ),
        }
        .into());
    }
    let specification_version = three_ds_data.specification_version;
    Ok(BankOfAmericaConsumerAuthInformation {
        ucaf_collection_indicator: three_ds_data.ucaf_collection_indicator.map(Secret::new),
        cavv: three_ds_data.cavv,
        ucaf_authentication_data: three_ds_data.ucaf_authentication_data,
        xid: three_ds_data.xid.map(Secret::new),
        directory_server_transaction_id: three_ds_data.directory_server_transaction_id,
        pa_specification_version: specification_version
            .clone()
            .map(|v| Secret::new(v.to_string())),
        pares_status: three_ds_data.pares_status,
        veres_enrolled: three_ds_data
            .veres_enrolled
            .filter(|v| !matches!(v, BankOfAmericaVeresEnrolled::Unknown))
            .map(|v| v.as_code().to_string()),
        eci_raw: None,
        specification_version: specification_version.map(|v| Secret::new(v.to_string())),
    })
}

/// Builds the `AuthenticationData` for the Authenticate flow.
fn get_authentication_data_for_authenticate_response(
    validate_response: &BankOfAmericaConsumerAuthValidateResponse,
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
        acs_signed_content: None,
        acs_reference_number: None,
        directory_server_id: None,
        scheme_id: None,
        authentication_stage: None,
    }
}
