use super::*;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum ImerchantsolutionsPaymentSyncResponse {
    ImerchantsolutionsPSyncResponse(ImerchantsolutionsPSyncResponseData),
    ImerchantsolutionsWebhookResponse(Box<ImerchantsolutionsWebhookData>),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImerchantsolutionsPSyncResponseData {
    payment_id: String,
    psp_reference: String,
    merchant_reference: Option<String>,
    authorized_amount: Option<MinorUnit>,
    total_captured: Option<MinorUnit>,
    remaining_amount: Option<MinorUnit>,
    capture_closed: Option<bool>,
    captures: Vec<Captures>,
    pub currency: Currency,
    status: ImerchantsolutionsPaymentStatus,
    capture_mode: CaptureMode,
    captured_at: Option<String>,
    can_capture: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Captures {
    amount: MinorUnit,
    currency: Currency,
    psp_reference: String,
    captured_at: Option<String>,
    #[serde(rename = "final")]
    final_capture: Option<bool>,
}

#[derive(Clone, Debug)]
struct CaptureWithStatus<'a> {
    capture: &'a Captures,
    status: &'a ImerchantsolutionsPaymentStatus,
    psp_reference: &'a String,
}

enum CaptureStatus {
    Pending,
    CaptureFailed,
    Charged,
}

impl<'a> utils::MultipleCaptureSyncResponse for CaptureWithStatus<'a> {
    fn get_connector_capture_id(&self) -> String {
        self.capture.psp_reference.clone()
    }

    // Connector does not provide per-capture status.
    // We derive capture status from overall payment status.
    // This assumes uniform outcome across all captures.
    fn get_capture_attempt_status(&self) -> AttemptStatus {
        let capture_status: CaptureStatus = self.status.clone().into();
        capture_status.into()
    }

    fn is_capture_response(&self) -> bool {
        true
    }

    fn get_connector_reference_id(&self) -> Option<String> {
        Some(self.psp_reference.clone())
    }

    fn get_amount_captured(&self) -> Result<Option<MinorUnit>, error_stack::Report<ParsingError>> {
        Ok(Some(self.capture.amount))
    }
}

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ResponseRouterData<
            ImerchantsolutionsPaymentSyncResponse,
            ImerchantsolutionsRouterData<Self, T>,
        >,
    > for RouterDataV2<F, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;
    fn try_from(
        item: ResponseRouterData<
            ImerchantsolutionsPaymentSyncResponse,
            ImerchantsolutionsRouterData<Self, T>,
        >,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;
        let connector = router_data.connector;
        let router_data = router_data.router_data;

        let is_multiple_capture_psync_flow = match router_data.request.sync_type {
            SyncRequestType::MultipleCaptureSync => true,
            SyncRequestType::SinglePaymentSync => false,
        };

        match response {
            ImerchantsolutionsPaymentSyncResponse::ImerchantsolutionsPSyncResponse(response) => {
                let status = response.status.clone().into();

                if is_payment_failure(status) {
                    let error_response = ErrorResponse {
                        code: consts::NO_ERROR_CODE.to_string(),
                        message: consts::NO_ERROR_MESSAGE.to_string(),
                        reason: None,
                        status_code: http_code,
                        attempt_status: Some(FlowStatus::Payment(status)),
                        connector_transaction_id: Some(response.psp_reference),
                        network_advice_code: None,
                        network_decline_code: None,
                        network_error_message: None,
                        typed_connector_response: None,
                        raw_connector_response: None,
                        raw_connector_request: None,
                        typed_connector_request: None,
                    };

                    Ok(Self {
                        resource_common_data: PaymentFlowData {
                            status,
                            ..router_data.resource_common_data
                        },
                        response: Err(error_response),
                        ..router_data
                    })
                } else if is_multiple_capture_psync_flow {
                    let wrapped_captures: Vec<CaptureWithStatus<'_>> = response
                        .captures
                        .iter()
                        .map(|c| CaptureWithStatus {
                            capture: c,
                            status: &response.status,
                            psp_reference: &response.psp_reference,
                        })
                        .collect();

                    let capture_sync_response_list =
                        utils::construct_captures_response_hashmap(wrapped_captures)
                            .change_context(utils::response_handling_fail_for_connector(
                                http_code,
                                IMERCHANTSOLUTIONS,
                            ))?;

                    Ok(Self {
                        resource_common_data: PaymentFlowData {
                            status: response.status.clone().into(),
                            captured_money: response
                                .total_captured
                                .map(|amount| {
                                    utils::response_amount_to_money(
                                        &connector,
                                        amount,
                                        router_data.request.money.currency(),
                                        http_code,
                                        domain_types::connector_types::ConnectorEnum::Imerchantsolutions,
                                    )
                                })
                                .transpose()?,
                            capturable_money: response
                                .remaining_amount
                                .map(|amount| {
                                    utils::response_amount_to_money(
                                        &connector,
                                        amount,
                                        router_data.request.money.currency(),
                                        http_code,
                                        domain_types::connector_types::ConnectorEnum::Imerchantsolutions,
                                    )
                                })
                                .transpose()?,
                            ..router_data.resource_common_data
                        },
                        response: Ok(PaymentsResponseData::MultipleCaptureResponse {
                            capture_sync_response_list,
                            status_code: http_code,
                        }),
                        ..router_data
                    })
                } else {
                    Ok(Self {
                        resource_common_data: PaymentFlowData {
                            status,
                            captured_money: response
                                .total_captured
                                .map(|amount| {
                                    utils::response_amount_to_money(
                                        &connector,
                                        amount,
                                        router_data.request.money.currency(),
                                        http_code,
                                        domain_types::connector_types::ConnectorEnum::Imerchantsolutions,
                                    )
                                })
                                .transpose()?,
                            capturable_money: response
                                .remaining_amount
                                .map(|amount| {
                                    utils::response_amount_to_money(
                                        &connector,
                                        amount,
                                        router_data.request.money.currency(),
                                        http_code,
                                        domain_types::connector_types::ConnectorEnum::Imerchantsolutions,
                                    )
                                })
                                .transpose()?,
                            ..router_data.resource_common_data
                        },
                        response: Ok(PaymentsResponseData::TransactionResponse {
                            resource_id: ResponseId::ConnectorTransactionId(
                                response.psp_reference.clone(),
                            ),
                            redirection_data: None,
                            mandate_reference: None,
                            connector_metadata: None,
                            network_txn_id: None,
                            network_txn_link_id: None,
                            connector_response_reference_id: Some(response.payment_id.clone()),
                            incremental_authorization_allowed: None,
                            status_code: http_code,
                            splits: None,
                            payment_account_reference: None,
                        }),
                        ..router_data
                    })
                }
            }
            ImerchantsolutionsPaymentSyncResponse::ImerchantsolutionsWebhookResponse(response) => {
                let status = response.status.clone().into();

                if is_payment_failure(status) {
                    let error_response = ErrorResponse {
                        code: consts::NO_ERROR_CODE.to_string(),
                        message: response
                            .error
                            .unwrap_or_else(|| consts::NO_ERROR_MESSAGE.to_string()),
                        reason: response.reason,
                        status_code: http_code,
                        attempt_status: Some(FlowStatus::Payment(status)),
                        connector_transaction_id: Some(response.psp_reference),
                        network_advice_code: None,
                        network_decline_code: None,
                        network_error_message: None,
                        typed_connector_response: None,
                        raw_connector_response: None,
                        raw_connector_request: None,
                        typed_connector_request: None,
                    };

                    Ok(Self {
                        resource_common_data: PaymentFlowData {
                            status,
                            ..router_data.resource_common_data
                        },
                        response: Err(error_response),
                        ..router_data
                    })
                } else {
                    let (amount_captured, amount_capturable) = match status {
                        AttemptStatus::Authorized => (None, response.amount),
                        AttemptStatus::Charged => (response.amount, None),
                        AttemptStatus::PartialCharged => {
                            let captured = response.total_captured;

                            let capturable = response
                                .amount
                                .zip(captured)
                                .map(|(total, captured)| total - captured);

                            (captured, capturable)
                        }
                        _ => (None, None),
                    };
                    let amount_captured = amount_captured
                        .map(|amount| {
                            utils::response_amount_to_money(
                                &connector,
                                amount,
                                router_data.request.money.currency(),
                                http_code,
                                domain_types::connector_types::ConnectorEnum::Imerchantsolutions,
                            )
                        })
                        .transpose()?;
                    let amount_capturable = amount_capturable
                        .map(|amount| {
                            utils::response_amount_to_money(
                                &connector,
                                amount,
                                router_data.request.money.currency(),
                                http_code,
                                domain_types::connector_types::ConnectorEnum::Imerchantsolutions,
                            )
                        })
                        .transpose()?;

                    Ok(Self {
                        resource_common_data: PaymentFlowData {
                            status,
                            captured_money: amount_captured,
                            capturable_money: amount_capturable,
                            ..router_data.resource_common_data
                        },
                        response: Ok(PaymentsResponseData::TransactionResponse {
                            resource_id: ResponseId::ConnectorTransactionId(
                                response.psp_reference.clone(),
                            ),
                            redirection_data: None,
                            mandate_reference: None,
                            connector_metadata: None,
                            network_txn_id: None,
                            network_txn_link_id: None,
                            connector_response_reference_id: Some(response.payment_id.clone()),
                            incremental_authorization_allowed: None,
                            status_code: http_code,
                            splits: None,
                            payment_account_reference: None,
                        }),
                        ..router_data
                    })
                }
            }
        }
    }
}

impl From<ImerchantsolutionsPaymentStatus> for CaptureStatus {
    fn from(status: ImerchantsolutionsPaymentStatus) -> Self {
        match status {
            ImerchantsolutionsPaymentStatus::Authorised
            | ImerchantsolutionsPaymentStatus::Authorized
            | ImerchantsolutionsPaymentStatus::PendingCapture
            | ImerchantsolutionsPaymentStatus::Pending3ds
            | ImerchantsolutionsPaymentStatus::Pending => Self::Pending,

            ImerchantsolutionsPaymentStatus::Cancelled
            | ImerchantsolutionsPaymentStatus::Refused
            | ImerchantsolutionsPaymentStatus::Failed => Self::CaptureFailed,

            ImerchantsolutionsPaymentStatus::PartiallyCaptured
            | ImerchantsolutionsPaymentStatus::Captured
            | ImerchantsolutionsPaymentStatus::PartiallyRefunded
            | ImerchantsolutionsPaymentStatus::Refunded => Self::Charged,
        }
    }
}

impl From<CaptureStatus> for AttemptStatus {
    fn from(status: CaptureStatus) -> Self {
        match status {
            CaptureStatus::Pending => Self::Pending,

            CaptureStatus::CaptureFailed => Self::CaptureFailed,

            CaptureStatus::Charged => Self::Charged,
        }
    }
}
