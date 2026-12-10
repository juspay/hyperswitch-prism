use super::*;

// HELPER FUNCTIONS

/// Convert CardIssuer to CyberSource card type code
/// This is a local implementation for Wells Fargo only to avoid
/// affecting other connectors when new card types are added to the shared CardIssuer enum
fn card_issuer_to_string(card_issuer: CardIssuer) -> String {
    let card_type = match card_issuer {
        CardIssuer::AmericanExpress => "003",
        CardIssuer::Master => "002",
        CardIssuer::Maestro => "042",
        CardIssuer::Visa => "001",
        CardIssuer::Discover => "004",
        CardIssuer::DinersClub => "005",
        CardIssuer::CarteBlanche => "006",
        CardIssuer::JCB => "007",
        CardIssuer::CartesBancaires => "036",
        CardIssuer::UnionPay => "062",
    };
    card_type.to_string()
}

/// Get card type code.
/// - If BIN detection succeeds (real card number), use the card issuer code.
/// - If BIN detection fails (e.g. vault token placeholder), fall back to card_network.
pub(super) fn get_card_type_code(
    card_data: &DomainCard<impl PaymentMethodDataTypes>,
) -> Result<String, Report<IntegrationError>> {
    match get_card_issuer(card_data.card_number.peek()) {
        Ok(card_issuer) => Ok(card_issuer_to_string(card_issuer)),
        Err(_) => match card_data
            .card_network
            .as_ref()
            .and_then(|network| network.type_code())
        {
            Some(code) => Ok(code.to_string()),
            None => Err(IntegrationError::MissingRequiredField {
                field_name: "card_type",
                context: Default::default(),
            })
            .attach_printable(
                "Unable to determine card type: BIN detection failed and no card_network provided",
            ),
        },
    }
}

/// Helper function to build error response from Wellsfargo response
/// Used across all response transformations to avoid code duplication
pub(super) fn build_error_response(
    response: &WellsfargoPaymentsResponse,
    http_code: u16,
    status: Option<AttemptStatus>,
    default_error_message: &str,
) -> ErrorResponse {
    let error_message = response
        .error_information
        .as_ref()
        .and_then(|info| info.message.clone())
        .or_else(|| {
            response
                .error_information
                .as_ref()
                .and_then(|info| info.reason.clone())
        })
        .unwrap_or_else(|| default_error_message.to_string());

    let error_code = response
        .error_information
        .as_ref()
        .and_then(|info| info.reason.clone());

    ErrorResponse {
        code: error_code.unwrap_or_else(|| consts::NO_ERROR_CODE.to_string()),
        message: error_message.clone(),
        reason: Some(error_message),
        status_code: http_code,
        attempt_status: status.map(FlowStatus::Payment),
        connector_transaction_id: Some(response.id.clone()),
        network_decline_code: response
            .processor_information
            .as_ref()
            .and_then(|info| info.response_code.clone()),
        network_advice_code: None,
        network_error_message: None,
        typed_connector_response: None,
        raw_connector_response: None,
        raw_connector_request: None,
        typed_connector_request: None,
    }
}

pub(super) fn is_payment_successful(
    status: &Option<WellsfargoPaymentStatus>,
    status_info: &Option<StatusInformation>,
) -> bool {
    // Check if status field indicates success
    let status_success = matches!(
        status,
        Some(WellsfargoPaymentStatus::Authorized)
            | Some(WellsfargoPaymentStatus::AuthorizedPendingReview)
            | Some(WellsfargoPaymentStatus::PartialAuthorized)
            | Some(WellsfargoPaymentStatus::Pending) // Capture operations return PENDING status
            | Some(WellsfargoPaymentStatus::Voided) // Void operations may return VOIDED status
            | Some(WellsfargoPaymentStatus::Reversed) // Void operations return REVERSED status
    );

    // For refund sync operations, check status_information.reason for "Success"
    let status_info_success = status_info
        .as_ref()
        .and_then(|info| info.reason.as_deref())
        .map(|reason| reason.eq_ignore_ascii_case("success"))
        .unwrap_or(false);

    status_success || status_info_success
}

/// Maps Wells Fargo payment status to AttemptStatus
/// The capture flag affects interpretation: Authorized+capture=true → Charged
pub(super) fn map_attempt_status(
    status: &Option<WellsfargoPaymentStatus>,
    capture: bool,
    error_info: &Option<WellsfargoErrorInformation>,
) -> AttemptStatus {
    match status {
        Some(WellsfargoPaymentStatus::Authorized)
        | Some(WellsfargoPaymentStatus::AuthorizedPendingReview) => {
            if capture {
                AttemptStatus::Charged
            } else {
                AttemptStatus::Authorized
            }
        }
        Some(WellsfargoPaymentStatus::Pending) => {
            if capture {
                AttemptStatus::Charged
            } else {
                AttemptStatus::Pending
            }
        }
        Some(WellsfargoPaymentStatus::Transmitted) => AttemptStatus::Charged,
        Some(WellsfargoPaymentStatus::Voided) | Some(WellsfargoPaymentStatus::Reversed) => {
            AttemptStatus::Voided
        }
        Some(WellsfargoPaymentStatus::Declined)
        | Some(WellsfargoPaymentStatus::AuthorizedRiskDeclined)
        | Some(WellsfargoPaymentStatus::InvalidRequest) => AttemptStatus::Failure,
        Some(WellsfargoPaymentStatus::PendingAuthentication) => {
            AttemptStatus::AuthenticationPending
        }
        Some(WellsfargoPaymentStatus::PendingReview) => AttemptStatus::Pending,
        Some(WellsfargoPaymentStatus::PartialAuthorized) => {
            if capture {
                AttemptStatus::PartialCharged
            } else {
                AttemptStatus::Authorized
            }
        }
        None => {
            if error_info.is_some() {
                AttemptStatus::Failure
            } else {
                AttemptStatus::Pending
            }
        }
    }
}
