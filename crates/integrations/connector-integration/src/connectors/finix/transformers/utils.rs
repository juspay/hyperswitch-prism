use super::*;

pub(crate) fn convert_to_additional_payment_method_connector_response(
    finix_payments_response: &FinixAuthorizeResponse,
) -> Option<AdditionalPaymentMethodConnectorResponse> {
    let address_verification_check = finix_payments_response.address_verification.as_ref();
    let network_details = finix_payments_response.network_details.as_ref();

    if address_verification_check.is_none() && network_details.is_none() {
        return None;
    }

    let mut payment_checks = serde_json::Map::new();
    if let Some(code) = address_verification_check {
        payment_checks.insert("avs_result".to_string(), serde_json::json!(code));
    }

    let card_network = network_details.and_then(|details| details.brand.clone());
    let auth_code = network_details.and_then(|details| details.authorization_code.clone());

    Some(AdditionalPaymentMethodConnectorResponse::Card {
        authentication_data: None,
        payment_checks: (!payment_checks.is_empty())
            .then(|| serde_json::Value::Object(payment_checks)),
        card_network,
        domestic_network: None,
        auth_code,
        processor_card_network: None,
        card_subtype: None,
        card_segment_type: None,
        funding_source: None,
        card_type: None,
        issuer_name: None,
        issuer_country: None,
    })
}

pub(super) fn get_finix_three_d_secure(
    authentication_data: Option<&domain_types::router_request_types::AuthenticationData>,
) -> Result<Option<FinixPaymentThreeDSecure>, error_stack::Report<IntegrationError>> {
    authentication_data
        .map(|auth_data| {
            Ok(FinixPaymentThreeDSecure {
                cardholder_authentication: auth_data.cavv.clone().ok_or(
                    IntegrationError::MissingRequiredField {
                        field_name: "authentication_data.cavv",
                        context: IntegrationErrorContext::default(),
                    },
                )?,
                electronic_commerce_indicator: auth_data.eci.clone().ok_or(
                    IntegrationError::MissingRequiredField {
                        field_name: "authentication_data.eci",
                        context: IntegrationErrorContext::default(),
                    },
                )?,
                transaction_id: auth_data.threeds_server_transaction_id.clone(),
            })
        })
        .transpose()
}

pub(super) fn get_finix_fraud_session_id(
    connector_feature_data: Option<&SecretSerdeValue>,
) -> Option<String> {
    connector_feature_data.and_then(|feature_data| {
        feature_data
            .peek()
            .get("finix_additional_details")
            .and_then(|details| details.get("fraud_session_id"))
            .and_then(|value| value.as_str())
            .map(ToOwned::to_owned)
    })
}

// Build the additional-payment-method `connector_response` from Finix AVS / network
// details, mirroring Hyperswitch's `convert_to_additional_payment_method_connector_response`.
pub(super) fn build_finix_connector_response(
    response: &FinixPaymentsResponse,
) -> Option<ConnectorResponseData> {
    if response.address_verification.is_none() && response.network_details.is_none() {
        return None;
    }

    let mut payment_checks = serde_json::Map::new();
    if let Some(code) = response.address_verification.as_ref() {
        payment_checks.insert("avs_result".to_string(), serde_json::json!(code));
    }

    let card_network = response
        .network_details
        .as_ref()
        .and_then(|details| details.brand.clone());
    let auth_code = response
        .network_details
        .as_ref()
        .and_then(|details| details.authorization_code.clone());

    let additional = AdditionalPaymentMethodConnectorResponse::Card {
        authentication_data: None,
        payment_checks: (!payment_checks.is_empty())
            .then(|| serde_json::Value::Object(payment_checks)),
        card_network,
        domestic_network: None,
        auth_code,
        processor_card_network: None,
        card_subtype: None,
        card_segment_type: None,
        funding_source: None,
        card_type: None,
        issuer_name: None,
        issuer_country: None,
    };

    Some(ConnectorResponseData::with_additional_payment_method_data(
        additional,
    ))
}

pub(super) fn get_billing_address_as_finix_address(
    resource_common_data: &PaymentFlowData,
) -> Option<FinixAddress> {
    resource_common_data
        .get_optional_billing()
        .and_then(|address| {
            let billing = address.address.as_ref();
            billing.map(|billing_address| FinixAddress {
                line1: billing_address.line1.clone(),
                line2: billing_address.line2.clone(),
                city: billing_address.city.clone().map(|s| s.expose()),
                region: billing_address.to_state_code_as_optional().ok().flatten(),
                postal_code: billing_address.get_optional_zip(),
                country: billing_address
                    .get_optional_country()
                    .map(CountryAlpha2::from_alpha2_to_alpha3),
            })
        })
}

// Treat a 2xx that omits `id` or returns `enabled: false` as a payment failure.
// Surfaces `disabled_code` / `disabled_message` so the caller can act on it.
pub(super) fn disabled_instrument_error(
    response: &FinixInstrumentResponse,
    status_code: u16,
) -> ErrorResponse {
    let code = response
        .disabled_code
        .clone()
        .unwrap_or_else(|| consts::NO_ERROR_CODE.to_string());
    let message = response
        .disabled_message
        .clone()
        .unwrap_or_else(|| consts::NO_ERROR_MESSAGE.to_string());
    ErrorResponse {
        code,
        message: message.clone(),
        reason: Some(message),
        status_code,
        attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
        connector_transaction_id: response.id.clone(),
        network_decline_code: None,
        network_advice_code: None,
        network_error_message: None,
        typed_connector_response: None,
        raw_connector_response: None,
        raw_connector_request: None,
        typed_connector_request: None,
    }
}
