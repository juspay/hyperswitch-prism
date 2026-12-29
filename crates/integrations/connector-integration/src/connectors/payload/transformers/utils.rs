use super::*;

// Helper function to check if capture method is manual
pub(super) fn is_manual_capture(capture_method: Option<enums::CaptureMethod>) -> bool {
    matches!(capture_method, Some(enums::CaptureMethod::Manual))
}

pub(super) fn get_processing_account_id_from_metadata(
    metadata: Option<&serde_json::Value>,
) -> Option<Secret<String>> {
    metadata
        .and_then(|m| m.get("processing_account_id"))
        .and_then(|v| v.as_str())
        .map(|s| Secret::new(s.to_string()))
}

/// Strip the connector-internal `processing_account_id` key from the merchant
/// metadata before it is echoed back to Payload as `attrs` (mirrors hyperswitch).
pub(super) fn get_filtered_metadata(
    metadata: Option<&serde_json::Value>,
) -> Option<serde_json::Value> {
    metadata.and_then(|m| match m {
        serde_json::Value::Object(map) => {
            let mut filtered = map.clone();
            filtered.remove("processing_account_id");
            if filtered.is_empty() {
                None
            } else {
                Some(serde_json::Value::Object(filtered))
            }
        }
        _ => None,
    })
}

/// Map the statement descriptor to Payload's `descriptor`, capped at 32 chars
/// (card-brand limit). Mirrors hyperswitch, including its bytes-length check /
/// chars-truncation quirk.
pub(super) fn get_description_from_billing_descriptor(
    billing_descriptor: Option<&BillingDescriptor>,
) -> Option<String> {
    billing_descriptor
        .and_then(|descriptor| descriptor.statement_descriptor.as_ref())
        .map(|desc| {
            if desc.len() > 32 {
                desc.chars().take(32).collect()
            } else {
                desc.clone()
            }
        })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_payload_card_request_data<T: PaymentMethodDataTypes>(
    payment_method_data: &PaymentMethodData<T>,
    connector_config: &ConnectorSpecificConfig,
    currency: enums::Currency,
    amount: StringMajorUnit,
    resource_common_data: &PaymentFlowData,
    capture_method: Option<enums::CaptureMethod>,
    is_mandate: bool,
    metadata: Option<&serde_json::Value>,
    billing_descriptor: Option<&BillingDescriptor>,
) -> Result<PayloadCardsRequestData<T>, Error> {
    if let PaymentMethodData::Card(req_card) = payment_method_data {
        let payload_auth = PayloadAuth::try_from((connector_config, currency))?;

        let card = requests::PayloadCard {
            card: requests::PayloadCardData {
                card_number: req_card.card_number.clone(),
                expiry: req_card
                    .get_card_expiry_month_year_2_digit_with_delimiter("/".to_string())?,
                card_code: req_card.card_cvc.clone(),
            },
        };

        let billing_addr = resource_common_data.get_billing_address()?;

        let billing_address = Some(requests::BillingAddress {
            city: resource_common_data.get_billing_city()?,
            country_code: resource_common_data.get_billing_country()?,
            postal_code: billing_addr.zip.clone().ok_or(
                IntegrationError::MissingRequiredField {
                    field_name: "billing.address.zip",
                    context: Default::default(),
                },
            )?,
            state_province: billing_addr.get_optional_state().ok_or(
                IntegrationError::MissingRequiredField {
                    field_name: "billing.address.state",
                    context: Default::default(),
                },
            )?,
            street_address: resource_common_data.get_billing_line1()?,
        });

        let status = if is_manual_capture(capture_method) {
            Some(responses::PayloadPaymentStatus::Authorized)
        } else {
            None
        };

        Ok(PayloadCardsRequestData {
            amount,
            payment_method: requests::PayloadPaymentMethod {
                method: requests::PayloadPaymentMethods::Card(card),
                billing_address,
                keep_active: is_mandate,
            },
            transaction_types: requests::TransactionTypes::Payment,
            status,
            processing_id: get_processing_account_id_from_metadata(metadata)
                .or(payload_auth.processing_account_id),
            customer_id: resource_common_data.connector_customer.clone(),
            description: resource_common_data.description.clone(),
            descriptor: get_description_from_billing_descriptor(billing_descriptor),
            attrs: get_filtered_metadata(metadata),
        })
    } else {
        Err(IntegrationError::NotSupported {
            message: "Payment method".to_string(),
            connector: "Payload",
            context: Default::default(),
        }
        .into())
    }
}

// Common function to handle PayloadPaymentsResponse
pub(super) fn handle_payment_response<F, T>(
    response: PayloadPaymentsResponse,
    router_data: RouterDataV2<F, PaymentFlowData, T, PaymentsResponseData>,
    http_code: u16,
    is_mandate_payment: bool,
) -> RouterDataV2<F, PaymentFlowData, T, PaymentsResponseData> {
    let PayloadPaymentsResponse::PayloadCardsResponse(ref card_response) = response;
    let status = common_enums::AttemptStatus::from(card_response.status);
    handle_payment_response_with_status(
        response,
        router_data,
        http_code,
        is_mandate_payment,
        status,
    )
}

pub(super) fn handle_payment_response_with_status<F, T>(
    response: PayloadPaymentsResponse,
    router_data: RouterDataV2<F, PaymentFlowData, T, PaymentsResponseData>,
    http_code: u16,
    is_mandate_payment: bool,
    status: common_enums::AttemptStatus,
) -> RouterDataV2<F, PaymentFlowData, T, PaymentsResponseData> {
    match response {
        PayloadPaymentsResponse::PayloadCardsResponse(card_response) => {
            let mandate_reference = if is_mandate_payment {
                let connector_payment_method_id = card_response
                    .connector_payment_method_id
                    .clone()
                    .expose_option();
                connector_payment_method_id.map(|id| MandateReference {
                    connector_mandate_id: Some(id),
                    payment_method_id: None,
                    connector_mandate_request_reference_id: None,
                    mandate_metadata: None,
                })
            } else {
                None
            };

            let connector_response = card_response
                .avs
                .map(|avs_response| {
                    let payment_checks = serde_json::json!({
                        "avs_result": avs_response
                    });
                    AdditionalPaymentMethodConnectorResponse::Card {
                        authentication_data: None,
                        payment_checks: Some(payment_checks),
                        card_network: None,
                        domestic_network: None,
                        auth_code: None,
                        processor_card_network: None,
                        card_subtype: None,
                        card_segment_type: None,
                        funding_source: None,
                        card_type: None,
                        issuer_name: None,
                        issuer_country: None,
                    }
                })
                .map(ConnectorResponseData::with_additional_payment_method_data);

            let response_result = if matches!(
                status,
                common_enums::AttemptStatus::Failure
                    | common_enums::AttemptStatus::CaptureFailed
                    | common_enums::AttemptStatus::VoidFailed
            ) {
                Err(ErrorResponse {
                    attempt_status: None,
                    code: card_response
                        .status_code
                        .clone()
                        .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                    message: card_response
                        .status_message
                        .clone()
                        .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                    reason: card_response.status_message,
                    status_code: http_code,
                    connector_transaction_id: Some(card_response.transaction_id.clone()),
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                })
            } else {
                Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(card_response.transaction_id),
                    redirection_data: None,
                    mandate_reference: mandate_reference.map(Box::new),
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: card_response.ref_number,
                    incremental_authorization_allowed: None,
                    status_code: http_code,
                    splits: None,
                    payment_account_reference: None,
                })
            };

            // Create a mutable copy to set the status
            let mut router_data_with_status = router_data;
            router_data_with_status
                .resource_common_data
                .set_status(status);

            RouterDataV2 {
                resource_common_data: PaymentFlowData {
                    connector_response,
                    ..router_data_with_status.resource_common_data
                },
                response: response_result,
                ..router_data_with_status
            }
        }
    }
}
