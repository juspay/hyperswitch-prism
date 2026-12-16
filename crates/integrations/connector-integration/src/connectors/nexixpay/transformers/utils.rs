use super::*;

/// Error context for a request-side refusal: what to change, where Nexi documents it,
/// and the connector-specific detail.
pub(in crate::connectors::nexixpay) fn nexi_ctx(
    suggested_action: &str,
    additional_context: impl Into<String>,
) -> IntegrationErrorContext {
    IntegrationErrorContext {
        suggested_action: Some(suggested_action.to_owned()),
        doc_url: Some(NEXI_PAYMENT_API_DOC.to_owned()),
        additional_context: Some(additional_context.into()),
    }
}

/// Derives Nexi `order.orderId` from the merchant reference.
///
/// Nexi accepts up to 27 characters but strongly recommends at most 18 for circuit
/// compatibility, so a reference longer than 18 characters cannot be sent verbatim.
///
/// It is not truncated either. Hyperswitch sends the attempt id, which is
/// `{payment_id}_{attempt_count}` over a 24-character payment id -- so `pay_<20>_1` is 26
/// characters and its first 18 drop the `_1` that distinguishes one attempt from the next.
/// Every retry of a payment would derive the same orderId and Nexi would reject it with
/// GW0024 ("Order with same ID already exists"), making retries fail by construction.
///
/// A too-long reference therefore keeps a readable prefix and ends in a digest of the whole
/// reference, which keeps distinct references distinct while staying inside 18 characters.
/// It stays deterministic, so PreAuthenticate (`/orders/3steps/init`) and Authorize
/// (`/orders/3steps/payment`) still derive the same orderId from the same reference.
///
/// `payment_id` is never used: it is the constant IRRELEVANT_PAYMENT_ID on the gRPC path.
pub(super) fn get_nexi_order_id(
    connector_request_reference_id: &str,
) -> CustomResult<String, IntegrationError> {
    if connector_request_reference_id.trim().is_empty() {
        return Err(error_stack::report!(IntegrationError::MissingRequiredField {
            field_name: "connector_request_reference_id",
            context: nexi_ctx(
                "Send a merchant reference (merchant_transaction_id / merchant_order_id) on the request.",
                "Nexi order.orderId is derived from the merchant reference; an empty reference cannot identify the order.",
            ),
        }));
    }
    let reference = connector_request_reference_id.trim();
    if reference.chars().count() <= MAX_ORDER_ID_LENGTH {
        return Ok(reference.to_string());
    }
    let digest = crypto::Sha256
        .generate_digest(reference.as_bytes())
        .change_context(IntegrationError::RequestEncodingFailed {
            context: nexi_ctx(
                "Retry the request.",
                "Failed to derive the Nexi order.orderId digest from the merchant reference.",
            ),
        })?;
    let digest = hex::encode(digest);
    let prefix: String = reference
        .chars()
        .take(MAX_ORDER_ID_LENGTH - ORDER_ID_DIGEST_LENGTH)
        .collect();
    Ok(format!(
        "{prefix}{}",
        digest
            .get(..ORDER_ID_DIGEST_LENGTH)
            .unwrap_or(digest.as_str())
    ))
}

/// Typed merge of `connector_feature_data`, mirroring Hyperswitch `update_nexi_meta_data`:
/// ids already present are kept, absent ids are filled from `update`, an auto-captured
/// payment records its authorization operation as the capture operation, and `psync_flow`
/// is overwritten whenever the caller supplies one.
pub fn update_nexi_meta_data(
    existing: Option<serde_json::Value>,
    update: UpdateNexixpayConnectorMetaData,
) -> Result<serde_json::Value, error_stack::Report<ConnectorError>> {
    let existing = existing
        .map(serde_json::from_value::<NexixpayConnectorMetaData>)
        .transpose()
        .change_context(ConnectorError::response_handling_failed_http_status_unknown_with_context(
            Some(
                "nexixpay: inbound connector_feature_data is not the Nexixpay metadata shape \
                 (camelCase authorizationOperationId / captureOperationId / cancelOperationId / psyncFlow)"
                    .to_owned(),
            ),
        ))?;
    let (
        three_d_s_auth_result,
        authorization_operation_id,
        capture_operation_id,
        cancel_operation_id,
        psync_flow,
    ) = match existing {
        Some(meta) => (
            meta.three_d_s_auth_result,
            meta.authorization_operation_id,
            meta.capture_operation_id,
            meta.cancel_operation_id,
            Some(meta.psync_flow),
        ),
        None => (None, None, None, None, None),
    };
    let authorization_operation_id =
        authorization_operation_id.or(update.authorization_operation_id);
    let capture_operation_id = capture_operation_id.or(if update.is_auto_capture {
        authorization_operation_id.clone()
    } else {
        update.capture_operation_id
    });
    let merged = NexixpayConnectorMetaData {
        three_d_s_auth_result: three_d_s_auth_result.or(update.three_d_s_auth_result),
        authorization_operation_id,
        capture_operation_id,
        cancel_operation_id: cancel_operation_id.or(update.cancel_operation_id),
        psync_flow: update
            .psync_flow
            .or(psync_flow)
            .unwrap_or(NexixpayPaymentIntent::Authorize),
    };
    serde_json::to_value(merged).change_context(
        ConnectorError::response_handling_failed_http_status_unknown_with_context(Some(
            "nexixpay: failed to serialize the merged connector_feature_data".to_owned(),
        )),
    )
}

/// Parses the inbound `connector_feature_data` into the typed metadata shape.
/// Absent -> `Ok(None)`; present but not the Nexixpay shape -> `InvalidDataFormat`.
pub(super) fn parse_nexi_meta_data(
    connector_feature_data: Option<&Secret<serde_json::Value>>,
) -> CustomResult<Option<NexixpayConnectorMetaData>, IntegrationError> {
    connector_feature_data
        .map(|data| serde_json::from_value::<NexixpayConnectorMetaData>(data.peek().clone()))
        .transpose()
        .change_context(IntegrationError::InvalidDataFormat {
            field_name: "connector_feature_data",
            context: nexi_ctx(
                "Pass back the connector_feature_data returned by the previous Nexixpay call unchanged.",
                "Expected the Nexixpay metadata shape (camelCase authorizationOperationId, captureOperationId, cancelOperationId, psyncFlow).",
            ),
        })
}

pub fn get_payment_id(
    metadata: Option<serde_json::Value>,
    payment_intent: Option<NexixpayPaymentIntent>,
) -> CustomResult<String, IntegrationError> {
    const SUGGESTED_ACTION: &str = "Pass back the connector_feature_data returned by the previous Nexixpay call unchanged; it carries the Nexi operationIds.";
    let connector_metadata = metadata.ok_or_else(|| IntegrationError::MissingRequiredField {
        field_name: "connector_feature_data",
        context: nexi_ctx(
            SUGGESTED_ACTION,
            "Nexi addresses GET /operations/{operationId} and the post-operations by operationId, which only connector_feature_data carries.",
        ),
    })?;
    let nexixpay_meta_data = serde_json::from_value::<NexixpayConnectorMetaData>(
        connector_metadata,
    )
    .change_context(IntegrationError::MissingRequiredField {
        field_name: "connector_feature_data",
        context: nexi_ctx(
            SUGGESTED_ACTION,
            "connector_feature_data is not the Nexixpay metadata shape (camelCase authorizationOperationId, captureOperationId, cancelOperationId, psyncFlow), so no operationId can be selected.",
        ),
    })?;
    let payment_flow = payment_intent.unwrap_or(nexixpay_meta_data.psync_flow);
    let (payment_id, field_name) = match payment_flow {
        NexixpayPaymentIntent::Cancel => (
            nexixpay_meta_data.cancel_operation_id,
            "connector_feature_data.cancelOperationId",
        ),
        NexixpayPaymentIntent::Capture => (
            nexixpay_meta_data.capture_operation_id,
            "connector_feature_data.captureOperationId",
        ),
        NexixpayPaymentIntent::Authorize => (
            nexixpay_meta_data.authorization_operation_id,
            "connector_feature_data.authorizationOperationId",
        ),
    };
    payment_id
        .filter(|operation_id| !operation_id.trim().is_empty())
        .ok_or_else(|| {
            IntegrationError::MissingRequiredField {
                field_name,
                context: nexi_ctx(
                    SUGGESTED_ACTION,
                    format!("The {payment_flow} intent selects {field_name}, which connector_feature_data does not carry."),
                ),
            }
            .into()
        })
}

/// Maps the requested capture method onto Nexi `captureType` (Hyperswitch
/// `get_nexixpay_capture_type`): Manual -> EXPLICIT; Automatic, SequentialAutomatic or
/// unset -> IMPLICIT. Nexi has no multi-capture or scheduled-capture mode, so those are
/// refused before any HTTP call rather than silently auto-captured.
pub fn get_nexixpay_capture_type(
    capture_method: Option<common_enums::CaptureMethod>,
) -> CustomResult<NexixpayCaptureType, IntegrationError> {
    match capture_method {
        Some(common_enums::CaptureMethod::Manual) => Ok(NexixpayCaptureType::Explicit),
        Some(common_enums::CaptureMethod::Automatic)
        | Some(common_enums::CaptureMethod::SequentialAutomatic)
        | None => Ok(NexixpayCaptureType::Implicit),
        Some(
            unsupported @ (common_enums::CaptureMethod::ManualMultiple
            | common_enums::CaptureMethod::Scheduled),
        ) => Err(error_stack::report!(IntegrationError::NotSupported {
            message: format!("capture_method {unsupported}"),
            connector: NEXI_CONNECTOR,
            context: nexi_ctx(
                "Use capture_method MANUAL (captureType EXPLICIT) or AUTOMATIC (captureType IMPLICIT).",
                format!("Nexi captureType supports only IMPLICIT and EXPLICIT; {unsupported} has no Nexi equivalent."),
            ),
        })),
    }
}

/// Maps Nexi `operationResult` onto the attempt status (Hyperswitch
/// `get_payment_attempt_status`). An unknown value retains the previous status.
pub fn get_payment_attempt_status(
    status: NexixpayPaymentStatus,
    prev_status: AttemptStatus,
) -> AttemptStatus {
    match status {
        // spec: ## Status Mappings (AUTHORIZED Payment authorized)
        NexixpayPaymentStatus::Authorized => AttemptStatus::Authorized,
        // spec: ## Status Mappings (EXECUTED Payment confirmed)
        NexixpayPaymentStatus::Executed => AttemptStatus::Charged,
        // spec: ## Status Mappings (DECLINED Declined by issuer)
        NexixpayPaymentStatus::Declined => AttemptStatus::Failure,
        // spec: ## Status Mappings (DENIED_BY_RISK Risk analysis negative)
        NexixpayPaymentStatus::DeniedByRisk => AttemptStatus::Failure,
        // spec: ## Status Mappings (THREEDS_VALIDATED 3DS OK or skipped)
        NexixpayPaymentStatus::ThreedsValidated => AttemptStatus::AuthenticationSuccessful,
        // spec: ## Status Mappings (THREEDS_FAILED 3DS failed / cancelled)
        NexixpayPaymentStatus::ThreedsFailed => AttemptStatus::Failure,
        // spec: ## Status Mappings (PENDING, used in authorization calls only)
        NexixpayPaymentStatus::Pending => AttemptStatus::AuthenticationPending,
        // spec: ## Status Mappings (CANCELED Canceled by cardholder)
        NexixpayPaymentStatus::Canceled => AttemptStatus::Voided,
        // spec: ## Status Mappings (VOIDED Full online reversal)
        NexixpayPaymentStatus::Voided => AttemptStatus::Voided,
        // spec: ## Status Mappings (REFUNDED Full or partial refunded)
        NexixpayPaymentStatus::Refunded => AttemptStatus::AutoRefunded,
        // spec: ## Status Mappings (FAILED Technical failure)
        NexixpayPaymentStatus::Failed => AttemptStatus::Failure,
        // spec: ## Status Mappings ((unknown) retain previous status)
        NexixpayPaymentStatus::Unknown => prev_status,
    }
}

/// Error response for a 2xx whose `operationResult` is a failure (Hyperswitch
/// `get_error_response`): code NO_ERROR_CODE, message and reason = the operationResult
/// wire name. The issuer response code Nexi reports in
/// `additionalData.authorizationStatus` (ISO code, e.g. "101") is surfaced as the
/// network decline code.
pub fn nexixpay_failure_response(
    operation: &NexixpayOperation,
    http_code: u16,
    attempt_status: AttemptStatus,
) -> ErrorResponse {
    nexixpay_operation_failure_response(
        &operation.operation_result,
        &operation.order_id,
        operation.additional_data.as_ref(),
        http_code,
        attempt_status,
    )
}

/// Field-level body of [`nexixpay_failure_response`], shared with the PSync mapper whose
/// `GET /operations/{operationId}` response is read into the minimal [`NexixpaySyncResponse`].
pub(super) fn nexixpay_operation_failure_response(
    operation_result: &NexixpayPaymentStatus,
    order_id: &str,
    additional_data: Option<&NexixpayAdditionalData>,
    http_code: u16,
    attempt_status: AttemptStatus,
) -> ErrorResponse {
    let result = operation_result.to_string();
    ErrorResponse {
        code: common_utils::consts::NO_ERROR_CODE.to_string(),
        message: result.clone(),
        reason: Some(result),
        status_code: http_code,
        attempt_status: Some(FlowStatus::Payment(attempt_status)),
        connector_transaction_id: Some(order_id.to_owned()),
        network_decline_code: additional_data.and_then(|data| data.authorization_status.clone()),
        network_advice_code: None,
        network_error_message: None,
        typed_connector_response: None,
        raw_connector_response: None,
        raw_connector_request: None,
        typed_connector_request: None,
    }
}

fn check_nexi_field_length(
    field_name: String,
    received_length: usize,
    max_length: usize,
) -> CustomResult<(), IntegrationError> {
    if received_length > max_length {
        return Err(error_stack::report!(
            IntegrationError::MaxFieldLengthViolated {
                connector: NEXI_CONNECTOR.to_string(),
                context: nexi_ctx(
                    "Shorten the address field to the Nexi limit before retrying.",
                    format!("Nexi customerInfo limits {field_name} to {max_length} characters."),
                ),
                field_name,
                max_length,
                received_length,
            }
        ));
    }
    Ok(())
}

/// Mirrors Hyperswitch `get_validated_address_details_generic`: the address object is
/// sent whenever the payment carries one, name = full name, street = `line1, line2`,
/// country alpha-3, and every field over its Nexi limit is refused before any HTTP call.
fn validate_nexi_address(
    kind: &str,
    address: Option<&Address>,
) -> CustomResult<Option<ValidatedNexiAddress>, IntegrationError> {
    let Some(address) = address else {
        return Ok(None);
    };
    let details = address.address.as_ref();
    let full_name = address.get_optional_full_name();
    let street = match (
        details.and_then(|d| d.line1.clone()),
        details.and_then(|d| d.line2.clone()),
    ) {
        (Some(l1), Some(l2)) => Some(Secret::new(format!("{}, {}", l1.peek(), l2.peek()))),
        (Some(l1), None) => Some(l1),
        (None, Some(l2)) => Some(l2),
        (None, None) => None,
    };
    let city = details
        .and_then(|d| d.city.clone())
        .map(|city| city.expose());
    let post_code = details.and_then(|d| d.zip.clone());
    if let Some(name) = &full_name {
        check_nexi_field_length(
            format!("{kind}.address.first_name & {kind}.address.last_name"),
            name.peek().len(),
            MAX_ADDRESS_NAME_LENGTH,
        )?;
    }
    if let Some(street) = &street {
        check_nexi_field_length(
            format!("{kind}.address.line1 & {kind}.address.line2"),
            street.peek().len(),
            MAX_ADDRESS_STREET_LENGTH,
        )?;
    }
    if let Some(city) = &city {
        check_nexi_field_length(
            format!("{kind}.address.city"),
            city.len(),
            MAX_ADDRESS_CITY_LENGTH,
        )?;
    }
    if let Some(post_code) = &post_code {
        check_nexi_field_length(
            format!("{kind}.address.zip"),
            post_code.peek().len(),
            MAX_ADDRESS_POST_CODE_LENGTH,
        )?;
    }
    Ok(Some(ValidatedNexiAddress {
        name: full_name,
        street,
        city,
        post_code,
        country: details
            .and_then(|d| d.country)
            .map(common_enums::CountryAlpha2::from_alpha2_to_alpha3),
    }))
}

/// Builds Nexi `order.customerInfo` for every order-creating flow (Authorize,
/// PreAuthenticate, SetupMandate, RepeatPayment).
///
/// `cardHolderName` is the billing full name only (Hyperswitch parity, single source),
/// required whenever customerInfo is sent and at most 255 characters.
pub(super) fn build_customer_info(
    flow_data: &PaymentFlowData,
) -> CustomResult<NexixpayCustomerInfo, IntegrationError> {
    let card_holder_name = flow_data
        .get_optional_billing_full_name()
        .ok_or(IntegrationError::MissingRequiredField {
        field_name: "billing.full_name",
        context: nexi_ctx(
            "Send the billing address first_name / last_name; Nexi uses it as the cardholder name.",
            "Nexi customerInfo.cardHolderName is required whenever customerInfo is sent.",
        ),
    })?;
    check_nexi_field_length(
        "billing.address.first_name & billing.address.last_name".to_string(),
        card_holder_name.peek().len(),
        MAX_CARD_HOLDER_LENGTH,
    )?;
    let billing_address =
        validate_nexi_address("billing", flow_data.get_optional_billing())?.map(|address| {
            NexixpayBillingAddress {
                name: address.name,
                street: address.street,
                city: address.city,
                post_code: address.post_code,
                country: address.country,
            }
        });
    let shipping_address = validate_nexi_address("shipping", flow_data.get_optional_shipping())?
        .map(|address| NexixpayShippingAddress {
            name: address.name,
            street: address.street,
            city: address.city,
            post_code: address.post_code,
            country: address.country,
        });
    Ok(NexixpayCustomerInfo {
        card_holder_name,
        billing_address,
        shipping_address,
    })
}
