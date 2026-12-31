use super::*;

pub const PAYMENT_DOC_URL: &str =
    "https://docs.betterpayment.de/docs/api-reference/api-reference-payment-api";

pub fn integration_error_context(
    doc_url: &str,
    suggested_action: &str,
    additional_context: &str,
) -> errors::IntegrationErrorContext {
    errors::IntegrationErrorContext {
        suggested_action: Some(suggested_action.to_owned()),
        doc_url: Some(doc_url.to_owned()),
        additional_context: Some(additional_context.to_owned()),
    }
}

#[derive(Debug, Clone)]
pub struct BetterpaymentAuthType {
    /// API key — used as the HTTP Basic Auth username.
    pub api_key: Secret<String>,
    /// API password — used as the HTTP Basic Auth password.
    pub api_password: Secret<String>,
    /// Outgoing key — used only for webhook signature verification.
    pub webhook_key: Option<Secret<String>>,
}

impl TryFrom<&ConnectorSpecificConfig> for BetterpaymentAuthType {
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Betterpayment {
                api_key,
                api_password,
                webhook_key,
                ..
            } => Ok(Self {
                api_key: api_key.to_owned(),
                api_password: api_password.to_owned(),
                webhook_key: webhook_key.to_owned(),
            }),
            _ => Err(error_stack::report!(
                errors::IntegrationError::FailedToObtainAuthType {
                    context: integration_error_context(
                        PAYMENT_DOC_URL,
                        "Configure Betterpayment api_key and api_password (API password).",
                        "Betterpayment requires its connector-specific credentials and uses HTTP Basic authentication.",
                    )
                }
            )),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BetterpaymentPaymentStatus {
    Started,
    Pending,
    Completed,
    Declined,
    Canceled,
    Error,
    #[default]
    #[serde(other)]
    Unknown,
}

impl From<BetterpaymentPaymentStatus> for AttemptStatus {
    fn from(status: BetterpaymentPaymentStatus) -> Self {
        match status {
            BetterpaymentPaymentStatus::Started => Self::AuthenticationPending,
            BetterpaymentPaymentStatus::Pending => Self::Pending,
            BetterpaymentPaymentStatus::Completed => Self::Charged,
            BetterpaymentPaymentStatus::Declined => Self::Failure,
            BetterpaymentPaymentStatus::Canceled => Self::Failure,
            BetterpaymentPaymentStatus::Error => Self::Failure,
            BetterpaymentPaymentStatus::Unknown => Self::Pending,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BetterpaymentRefundStatus {
    Started,
    Successful,
    Error,
    #[serde(other)]
    Unknown,
}

impl From<BetterpaymentRefundStatus> for common_enums::RefundStatus {
    fn from(status: BetterpaymentRefundStatus) -> Self {
        match status {
            BetterpaymentRefundStatus::Started => Self::Pending,
            BetterpaymentRefundStatus::Successful => Self::Success,
            BetterpaymentRefundStatus::Error => Self::Failure,
            BetterpaymentRefundStatus::Unknown => Self::Pending,
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct BetterpaymentRefundResponse {
    pub transaction_id: Option<String>,
    pub refund_id: Option<String>,
    pub status: BetterpaymentRefundStatus,
    pub error_code: Option<u64>,
    pub message: Option<String>,
}

impl<F, Req> TryFrom<ResponseRouterData<BetterpaymentRefundResponse, Self>>
    for RouterDataV2<F, RefundFlowData, Req, RefundsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<BetterpaymentRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response: refund,
            router_data,
            http_code,
        } = item;
        let refund_status = common_enums::RefundStatus::from(refund.status);

        let response = if matches!(refund_status, common_enums::RefundStatus::Failure) {
            Err(ErrorResponse {
                code: refund
                    .error_code
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                message: refund
                    .message
                    .clone()
                    .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                reason: refund.message,
                status_code: http_code,
                attempt_status: Some(FlowStatus::Refund(refund_status)),
                connector_transaction_id: refund.transaction_id,
                ..Default::default()
            })
        } else {
            let connector_refund_id =
                refund
                    .refund_id
                    .filter(|id| !id.is_empty())
                    .ok_or_else(|| {
                        error_stack::report!(errors::ConnectorError::UnexpectedResponseError {
                            context: errors::ResponseTransformationErrorContext {
                                http_status_code: Some(http_code),
                                additional_context: Some(format!(
                                    "Betterpayment refund response is missing a non-empty refund_id. See {REFUND_DOC_URL}#refund-api-response"
                                )),
                            },
                        })
                        .attach_printable("Missing Betterpayment refund_id")
                    })?;

            Ok(RefundsResponseData {
                connector_refund_id,
                refund_status,
                status_code: http_code,
                acquirer_reference_number: None,
            })
        };

        Ok(Self {
            resource_common_data: RefundFlowData {
                status: refund_status,
                ..router_data.resource_common_data
            },
            response,
            ..router_data
        })
    }
}
