use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    ext_traits::ValueExt,
};

use crate::{connectors::cybersource::CybersourceRouterData, types::ResponseRouterData, utils};
use domain_types::{
    connector_flow::PostAuthenticate,
    connector_types::{PaymentFlowData, PaymentsPostAuthenticateData, PaymentsResponseData},
    errors::{ConnectorError, IntegrationError},
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes},
    router_data::ErrorResponse,
    router_data_v2::RouterDataV2,
    router_request_types,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, Secret};
use serde::{Deserialize, Serialize};

use super::*;

fn get_authentication_data_for_validation_response(
    response: CybersourceConsumerAuthInformationEnrollmentResponse,
) -> router_request_types::AuthenticationData {
    let trans_status = response
        .validate_response
        .pares_status
        .map(common_enums::TransactionStatus::from);
    // CAVV is populated from UCAF data if available(for mastercard), else from CAVV field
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
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct CybersourceRedirectionAuthResponse {
    pub transaction_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceConsumerAuthInformationValidateRequest {
    authentication_transaction_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceAuthValidateRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    payment_information: PaymentInformation<T>,
    client_reference_information: ClientReferenceInformation,
    consumer_authentication_information: CybersourceConsumerAuthInformationValidateRequest,
    order_information: OrderInformation,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        CybersourceRouterData<
            RouterDataV2<
                PostAuthenticate,
                PaymentFlowData,
                PaymentsPostAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for CybersourceAuthValidateRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: CybersourceRouterData<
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

        let redirection_response: CybersourceRedirectionAuthResponse = redirect_response
            .payload
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "request.redirect_response.payload",
                context: Default::default(),
            })?
            .expose()
            .parse_value("CybersourceRedirectionAuthResponse")
            .change_context(IntegrationError::InvalidDataFormat {
                field_name: "CybersourceRedirectionAuthResponse",
                context: Default::default(),
            })?;
        let order_information = OrderInformation { amount_details };

        Ok(Self {
            payment_information,
            client_reference_information,
            consumer_authentication_information:
                CybersourceConsumerAuthInformationValidateRequest {
                    authentication_transaction_id: redirection_response.transaction_id,
                },
            order_information,
        })
    }
}

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<CybersourceAuthenticateResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsPostAuthenticateData<T>, PaymentsResponseData>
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
