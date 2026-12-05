use common_enums::{self, AttemptStatus};
use common_utils::ext_traits::ValueExt;
use domain_types::{
    connector_flow::RepeatPayment,
    connector_types::{
        self, MandateReferenceId, PaymentFlowData, PaymentsResponseData, RepeatPaymentData,
        SplitPaymentsDetails,
    },
    payment_method_data::{
        DefaultPCIHolder, PaymentMethodData, PaymentMethodDataTypes, RawCardNumber,
    },
    router_data_v2::RouterDataV2,
};
use hyperswitch_masking::{ExposeInterface, Secret};
use serde::{Deserialize, Serialize};

use crate::connectors::adyen::AdyenRouterData;
use crate::{
    types::ResponseRouterData,
    utils::{self, is_manual_capture},
};
use domain_types::errors::ConnectorError;
use domain_types::errors::IntegrationError;

use super::*;

// Wrapper types for RepeatPayment to avoid duplicate templating structs in macro
#[derive(Debug, Serialize)]
#[serde(transparent)]
pub struct AdyenRepeatPaymentRequest(pub AdyenPaymentRequest<DefaultPCIHolder>);

#[derive(Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AdyenRepeatPaymentResponse(pub AdyenPaymentResponse);

// Response transformer for RepeatPayment - similar to Cybersource/other connectors pattern
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<AdyenRepeatPaymentResponse, AdyenRouterData<Self, T>>>
    for RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        value: ResponseRouterData<AdyenRepeatPaymentResponse, AdyenRouterData<Self, T>>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response: repeat_response,
            router_data,
            http_code,
        } = value;
        let connector = router_data.connector;
        let router_data = router_data.router_data;
        // Unwrap the response wrapper to get AdyenPaymentResponse
        let response = repeat_response.0;
        let is_manual_capture = is_manual_capture(router_data.request.capture_method);
        let pmt = router_data.request.payment_method_type;

        // Process response using existing helper functions (same as Authorize)
        let adyen_payments_response_data = match response {
            AdyenPaymentResponse::Response(response) => {
                get_adyen_response(*response, is_manual_capture, http_code, pmt)?
            }
            AdyenPaymentResponse::PresentToShopper(response) => {
                get_present_to_shopper_response(*response, is_manual_capture, http_code, pmt)?
            }
            AdyenPaymentResponse::QrCodeResponse(response) => {
                get_qr_code_response(*response, is_manual_capture, http_code, pmt)?
            }
            AdyenPaymentResponse::RedirectionResponse(response) => {
                get_redirection_response(*response, is_manual_capture, http_code, pmt)?
            }
            AdyenPaymentResponse::RedirectionErrorResponse(response) => {
                get_redirection_error_response(*response, is_manual_capture, http_code, pmt)?
            }
            AdyenPaymentResponse::WebhookResponse(response) => get_webhook_response(
                *response,
                is_manual_capture,
                false, // is_multiple_capture_psync_flow = false for repeat payment
                http_code,
            )?,
        };

        let amount_captured = match adyen_payments_response_data.status {
            AttemptStatus::Charged
            | AttemptStatus::PartialCharged
            | AttemptStatus::PartialChargedAndChargeable => adyen_payments_response_data.txn_amount,
            _ => None,
        }
        .map(|amount| {
            utils::response_amount_to_money(
                &connector,
                amount,
                router_data.request.currency,
                http_code,
                connector_types::ConnectorEnum::Adyen,
            )
        })
        .transpose()?;

        Ok(Self {
            response: adyen_payments_response_data.error.map_or_else(
                || Ok(adyen_payments_response_data.payments_response_data),
                Err,
            ),
            resource_common_data: PaymentFlowData {
                status: adyen_payments_response_data.status,
                captured_money: amount_captured,
                connector_response: adyen_payments_response_data.connector_response,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}

fn get_shopper_statement_for_repeat_payment<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    item: &RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>,
) -> Option<String> {
    item.request
        .billing_descriptor
        .as_ref()
        .and_then(|descriptor| descriptor.statement_descriptor.clone())
}

fn get_additional_data_for_repeat_payment<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    item: &RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>,
) -> Result<Option<AdditionalData>, Error> {
    let (authorisation_type, manual_capture) = match item.request.capture_method {
        Some(common_enums::CaptureMethod::Manual)
        | Some(common_enums::CaptureMethod::ManualMultiple) => {
            (Some(AuthType::PreAuth), Some("true".to_string()))
        }
        _ => (None, None),
    };
    let riskdata = item.request.metadata.clone().and_then(|m| {
        m.expose()
            .parse_value::<serde_json::Value>("metadata")
            .ok()
            .and_then(get_risk_data)
    });

    let execute_three_d = if matches!(
        item.resource_common_data.auth_type,
        common_enums::AuthenticationType::ThreeDs
    ) {
        Some("true".to_string())
    } else {
        Some("false".to_string())
    };

    let transaction_link_id = match &item.request.mandate_reference {
        MandateReferenceId::NetworkMandateId(ref_data) => ref_data.transaction_link_id.clone(),
        MandateReferenceId::NetworkTokenWithNTI(ref_data) => ref_data.transaction_link_id.clone(),
        MandateReferenceId::ConnectorMandateId(_) => None,
    };

    let capture_delay_hours =
        get_capture_delay_hours(&item.request.metadata, item.request.capture_method)?;

    Ok(Some(AdditionalData {
        authorisation_type,
        manual_capture,
        execute_three_d,
        capture_delay_hours,
        network_tx_reference: None,
        recurring_detail_reference: None,
        recurring_shopper_reference: None,
        recurring_processing_model: None,
        riskdata,
        sca_exemption: item.request.authentication_data.as_ref().and_then(|data| {
            data.exemption_indicator
                .as_ref()
                .and_then(to_adyen_exemption)
        }),
        transaction_link_id,
        ..AdditionalData::default()
    }))
}

fn get_recurring_processing_model_for_repeat_payment<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    item: &RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>,
) -> Result<RecurringDetails, error_stack::Report<IntegrationError>> {
    let shopper_reference = item.resource_common_data.get_connector_customer_id().ok();

    match item.request.off_session {
        // Shopper-initiated stored-card payments use CardOnFile.
        Some(false) => Ok((
            Some(AdyenRecurringModel::CardOnFile),
            None,
            shopper_reference,
        )),
        // RepeatPayment is a merchant-initiated charge by default. Without a
        // shopper-provided CVC, Adyen requires UnscheduledCardOnFile.
        _ => {
            let shopper_reference =
                shopper_reference.ok_or(IntegrationError::MissingRequiredField {
                    field_name: "connector_customer_id",
                    context: Default::default(),
                })?;
            Ok((
                Some(AdyenRecurringModel::UnscheduledCardOnFile),
                None,
                Some(shopper_reference),
            ))
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        AdyenRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for AdyenRepeatPaymentRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: AdyenRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let mandate_ref_id = item.router_data.request.mandate_reference.clone();
        let amount = Amount {
            currency: item.router_data.request.currency,
            value: item.router_data.request.money.amount(),
        };
        let auth_type = AdyenAuthType::try_from(&item.router_data.connector_config)?;
        // Like the recurring model, an unset off_session is treated as merchant-initiated.
        let shopper_interaction = shopper_interaction(
            item.router_data.request.off_session.or(Some(true)),
            &item.router_data.request.payment_channel,
        );
        let (recurring_processing_model, store_payment_method, shopper_reference) =
            get_recurring_processing_model_for_repeat_payment(&item.router_data)?;
        let browser_info = None;
        let additional_data = get_additional_data_for_repeat_payment(&item.router_data)?;
        let return_url = item.router_data.request.router_return_url.clone().ok_or(
            IntegrationError::MissingRequiredField {
                field_name: "return_url",
                context: Default::default(),
            },
        )?;
        let payment_method_type = item.router_data.request.payment_method_type;
        let testing_data = item
            .router_data
            .request
            .get_connector_testing_data()
            .map(AdyenTestingData::try_from)
            .transpose()?;
        let test_holder_name = testing_data.and_then(|test_data| test_data.holder_name);
        let payment_method = match mandate_ref_id {
            MandateReferenceId::ConnectorMandateId(connector_mandate_ids) => {
                let adyen_mandate = AdyenMandate {
                    payment_type: match payment_method_type {
                        Some(pm_type) => PaymentType::try_from(&pm_type)?,
                        None => PaymentType::Scheme,
                    },
                    stored_payment_method_id: Secret::new(
                        connector_mandate_ids.get_connector_mandate_id().ok_or(
                            IntegrationError::MissingRequiredField {
                                field_name: "connector_mandate_id",
                                context: Default::default(),
                            },
                        )?,
                    ),
                    holder_name: test_holder_name,
                };
                PaymentMethod::AdyenMandatePaymentMethod(Box::new(adyen_mandate))
            }
            MandateReferenceId::NetworkMandateId(network_mandate_id) => {
                match &item.router_data.request.payment_method_data {
                    PaymentMethodData::CardDetailsForNetworkTransactionId(
                        ref card_details_for_network_transaction_id,
                    ) => {
                        let brand = match card_details_for_network_transaction_id
                            .card_network
                            .clone()
                            .and_then(get_adyen_card_network)
                        {
                            Some(card_network) => card_network,
                            None => CardBrand::try_from(
                                &card_details_for_network_transaction_id.get_card_issuer()?,
                            )?,
                        };
                        let card_holder_name = item
                            .router_data
                            .resource_common_data
                            .get_optional_billing_full_name();
                        let raw_card_number = RawCardNumber(
                            card_details_for_network_transaction_id
                                .card_number
                                .try_card_number("Adyen")?,
                        );
                        let adyen_card = AdyenCard {
                            number: raw_card_number,
                            expiry_month: card_details_for_network_transaction_id
                                .card_exp_month
                                .clone(),
                            expiry_year: card_details_for_network_transaction_id
                                .get_expiry_year_4_digit()
                                .clone(),
                            cvc: None,
                            holder_name: test_holder_name.or(card_holder_name),
                            brand: Some(brand),
                            network_payment_reference: Some(Secret::new(
                                network_mandate_id.network_transaction_id.clone(),
                            )),
                        };
                        PaymentMethod::AdyenPaymentMethod(Box::new(AdyenPaymentMethod::AdyenCard(
                            Box::new(adyen_card),
                        )))
                    }
                    _ => {
                        return Err(error_stack::report!(IntegrationError::NotSupported {
                            message: "Network tokenization for payment method".to_string(),
                            connector: "Adyen",
                            context: Default::default()
                        }))
                    }
                }
            }
            MandateReferenceId::NetworkTokenWithNTI(network_mandate_id) => {
                match &item.router_data.request.payment_method_data {
                    PaymentMethodData::NetworkToken(ref token_data) => {
                        let card_issuer = token_data.get_card_issuer()?;
                        let brand = CardBrand::try_from(&card_issuer)?;
                        let card_holder_name = item
                            .router_data
                            .resource_common_data
                            .get_optional_billing_full_name();
                        let adyen_network_token = AdyenNetworkTokenData {
                            number: token_data.get_network_token(),
                            expiry_month: token_data.get_network_token_expiry_month(),
                            expiry_year: token_data.get_expiry_year_4_digit(),
                            holder_name: test_holder_name.or(card_holder_name),
                            brand: Some(brand),
                            network_payment_reference: Some(Secret::new(
                                network_mandate_id.network_transaction_id.clone(),
                            )),
                        };
                        PaymentMethod::AdyenPaymentMethod(Box::new(
                            AdyenPaymentMethod::NetworkToken(Box::new(adyen_network_token)),
                        ))
                    }
                    _ => {
                        return Err(error_stack::report!(IntegrationError::NotSupported {
                            message: "Network tokenization for payment method".to_string(),
                            connector: "Adyen",
                            context: Default::default()
                        }))
                    }
                }
            }
        };

        let adyen_metadata = get_adyen_metadata(
            item.router_data
                .request
                .metadata
                .clone()
                .map(|m| m.expose()),
        );

        let (store, splits) = match item.router_data.request.split_payments.as_ref() {
            Some(SplitPaymentsDetails::AdyenSplitPayment(adyen_split_payment)) => {
                get_adyen_split_request(adyen_split_payment, item.router_data.request.currency)
            }
            _ => (adyen_metadata.store.clone(), None),
        };
        let device_fingerprint = adyen_metadata.device_fingerprint.clone();
        let platform_chargeback_logic = adyen_metadata.platform_chargeback_logic.clone();

        let billing_address =
            get_address_info(item.router_data.resource_common_data.get_optional_billing())
                .and_then(Result::ok);
        let delivery_address = get_address_info(
            item.router_data
                .resource_common_data
                .get_optional_shipping(),
        )
        .and_then(Result::ok);
        let telephone_number = item
            .router_data
            .resource_common_data
            .get_optional_billing_phone_number();

        let (billing_state_code, delivery_state_code) =
            checkout_v72_state_codes(&item.router_data.resource_common_data)?;
        let mut payment = AdyenPaymentRequest {
            amount,
            merchant_account: auth_type.merchant_account,
            payment_method,
            mpi_data: None,
            reference: item
                .router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            return_url,
            browser_info,
            shopper_interaction,
            recurring_processing_model: recurring_processing_model.clone(),
            additional_data,
            shopper_reference: shopper_reference.clone(),
            store_payment_method,
            shopper_ip: item.router_data.request.get_ip_address_as_optional(),
            shopper_name: None,
            shopper_locale: item.router_data.request.locale.clone(),
            shopper_email: None,
            shopper_statement: get_shopper_statement_for_repeat_payment(&item.router_data),
            social_security_number: None,
            telephone_number,
            billing_address,
            delivery_address,
            country_code: None,
            line_items: None,
            channel: None,
            merchant_order_reference: item.router_data.request.merchant_order_id.clone(),
            splits,
            store,
            device_fingerprint,
            metadata: item
                .router_data
                .request
                .metadata
                .clone()
                .map(|value| Secret::new(filter_adyen_metadata(value.expose()))),
            platform_chargeback_logic,
            session_validity: None,
            application_info: get_application_info(
                item.router_data
                    .request
                    .partner_merchant_identifier_details
                    .as_ref(),
            ),
        };
        payment.prepare_checkout_v72_addresses(billing_state_code, delivery_state_code)?;
        payment.validate_checkout_v72_fields()?;
        Ok(Self(payment))
    }
}
