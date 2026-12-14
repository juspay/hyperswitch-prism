use super::*;

pub(super) fn is_auto_capture<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    data: &PaymentsAuthorizeData<T>,
) -> Result<bool, IntegrationError> {
    match data.capture_method {
        Some(common_enums::CaptureMethod::Automatic) | None => Ok(true),
        Some(common_enums::CaptureMethod::Manual) => Ok(false),
        Some(_) => Err(IntegrationError::CaptureMethodNotSupported {
            context: Default::default(),
        }),
    }
}

pub(super) fn map_payment_response_to_attempt_status(
    response: XenditPaymentResponse,
    is_auto_capture: bool,
) -> common_enums::AttemptStatus {
    match response.status {
        PaymentStatus::Failed => common_enums::AttemptStatus::Failure,
        PaymentStatus::Succeeded | PaymentStatus::Verified => {
            if is_auto_capture {
                common_enums::AttemptStatus::Charged
            } else {
                common_enums::AttemptStatus::Authorized
            }
        }
        PaymentStatus::Pending => common_enums::AttemptStatus::Pending,
        PaymentStatus::RequiresAction => common_enums::AttemptStatus::AuthenticationPending,
        PaymentStatus::AwaitingCapture => common_enums::AttemptStatus::Authorized,
    }
}
