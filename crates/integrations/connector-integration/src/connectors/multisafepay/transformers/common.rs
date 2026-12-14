use super::*;

// ===== STATUS ENUMS =====

/// MultiSafepay payment status enum
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum MultisafepayPaymentStatus {
    Completed,
    Declined,
    #[default]
    Initialized,
    Void,
    Cancelled,
    Uncleared,
    Expired,
}

impl From<MultisafepayPaymentStatus> for AttemptStatus {
    fn from(status: MultisafepayPaymentStatus) -> Self {
        match status {
            MultisafepayPaymentStatus::Completed => Self::Charged,
            MultisafepayPaymentStatus::Declined => Self::Failure,
            MultisafepayPaymentStatus::Initialized => Self::AuthenticationPending,
            MultisafepayPaymentStatus::Uncleared => Self::Pending,
            MultisafepayPaymentStatus::Void | MultisafepayPaymentStatus::Cancelled => Self::Voided,
            MultisafepayPaymentStatus::Expired => Self::Expired,
        }
    }
}

/// MultiSafepay refund status enum
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub enum MultisafepayRefundStatus {
    Succeeded,
    Failed,
    #[default]
    Processing,
}

impl From<MultisafepayRefundStatus> for RefundStatus {
    fn from(status: MultisafepayRefundStatus) -> Self {
        match status {
            MultisafepayRefundStatus::Succeeded => Self::Success,
            MultisafepayRefundStatus::Failed => Self::Failure,
            MultisafepayRefundStatus::Processing => Self::Pending,
        }
    }
}

#[derive(Debug, Clone)]
pub struct MultisafepayAuthType {
    pub api_key: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for MultisafepayAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Multisafepay { api_key, .. } => Ok(Self {
                api_key: api_key.to_owned(),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: Default::default()
                }
            )),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum MultisafepayPaymentsResponse {
    Success(MultisafepaySuccessResponse),
    Error(MultisafepayErrorResponse),
}

impl<'de> Deserialize<'de> for MultisafepayPaymentsResponse {
    // The API uses a boolean `success` discriminator while success and error
    // payloads have different `data` shapes. Serde's untagged matching can
    // otherwise silently deserialize a successful response as the error variant.
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = serde_json::Value::deserialize(deserializer)?;
        let success = value
            .get("success")
            .and_then(serde_json::Value::as_bool)
            .ok_or_else(|| serde::de::Error::custom("expected a boolean success field"))?;

        if success {
            serde_json::from_value(value)
                .map(Self::Success)
                .map_err(serde::de::Error::custom)
        } else {
            serde_json::from_value(value)
                .map(Self::Error)
                .map_err(serde::de::Error::custom)
        }
    }
}

impl MultisafepayPaymentsResponse {
    pub(super) fn into_result(
        self,
        status_code: u16,
    ) -> Result<MultisafepayResponseData, ErrorResponse> {
        match self {
            Self::Success(response) => Ok(response.data),
            Self::Error(error) => Err(error.into_error_response(status_code)),
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MultisafepayResponseData {
    pub order_id: Option<String>,
    pub payment_url: Option<String>,
    // transaction_id can be either a string or integer in different responses
    #[serde(deserialize_with = "deserialize_transaction_id", default)]
    pub transaction_id: Option<String>,
    #[serde(default)]
    pub status: MultisafepayPaymentStatus,
    pub financial_status: Option<String>,
    pub amount: Option<MinorUnit>,
    pub currency: Option<common_enums::Currency>,
}

impl MultisafepayResponseData {
    pub(super) fn connector_id(&self) -> Option<String> {
        self.transaction_id
            .clone()
            .filter(|id| !id.trim().is_empty())
            .or_else(|| self.order_id.clone().filter(|id| !id.trim().is_empty()))
    }

    pub(super) fn attempt_status(
        &self,
        capture_method: Option<common_enums::CaptureMethod>,
    ) -> AttemptStatus {
        if matches!(self.status, MultisafepayPaymentStatus::Completed)
            && matches!(capture_method, Some(common_enums::CaptureMethod::Manual))
            && self.financial_status.as_deref() != Some("completed")
        {
            AttemptStatus::Authorized
        } else {
            self.status.clone().into()
        }
    }

    pub(super) fn redirection_data(
        &self,
        http_code: u16,
    ) -> Result<
        Option<Box<domain_types::router_response_types::RedirectForm>>,
        error_stack::Report<ConnectorError>,
    > {
        if matches!(self.status, MultisafepayPaymentStatus::Initialized) {
            self.payment_url
                .as_ref()
                .filter(|url| !url.is_empty())
                .map(|url| {
                    let url = url::Url::parse(url)
                        .change_context(ConnectorError::response_handling_failed(http_code))?;
                    Ok(Box::new(
                        domain_types::router_response_types::RedirectForm::from((
                            url,
                            common_utils::Method::Get,
                        )),
                    ))
                })
                .transpose()
        } else {
            Ok(None)
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MultisafepayRefundResponse {
    pub success: bool,
    pub data: MultisafepayRefundData,
}

#[derive(Debug, Deserialize, Serialize, Default, Clone)]
pub struct MultisafepayRefundData {
    pub transaction_id: i64,
    pub refund_id: i64,
    pub order_id: Option<String>,
    pub error_code: Option<i32>,
    pub error_info: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MultisafepaySuccessResponse {
    pub success: bool,
    pub data: MultisafepayResponseData,
}
