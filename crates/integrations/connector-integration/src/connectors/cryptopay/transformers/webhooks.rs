use super::*;

#[derive(Debug, Serialize, Deserialize)]
pub struct CryptopayWebhookDetails {
    #[serde(rename = "type")]
    pub service_type: String,
    pub event: WebhookEvent,
    pub data: CryptopayPaymentResponseData,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebhookEvent {
    TransactionCreated,
    TransactionConfirmed,
    StatusChanged,
}

impl TryFrom<CryptopayWebhookDetails> for WebhookDetailsResponse {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(notif: CryptopayWebhookDetails) -> Result<Self, Self::Error> {
        let status = common_enums::AttemptStatus::from(notif.data.status.clone());
        if is_payment_failure(status) {
            Ok(Self {
                raw_connector_status: None,
                amount: None,
                connector_returned_payment_method_details: None,
                error_code: Some(
                    notif
                        .data
                        .name
                        .clone()
                        .unwrap_or(consts::NO_ERROR_CODE.to_string()),
                ),
                error_message: Some(
                    notif
                        .data
                        .status_context
                        .clone()
                        .unwrap_or(consts::NO_ERROR_MESSAGE.to_string()),
                ),
                error_reason: notif.data.status_context.clone(),
                status_code: 200,
                status: common_enums::AttemptStatus::Unknown,
                resource_id: Some(ResponseId::ConnectorTransactionId(notif.data.id.clone())),
                connector_response_reference_id: None,
                connector_request_reference_id: None,
                mandate_reference: None,
                raw_connector_response: None,
                response_headers: None,
                captured_money: None,
                network_txn_id: None,
                payment_method_update: None,
                sender_payment_instrument_id: None,
            })
        } else {
            let amount_captured = match (notif.data.price_amount, notif.data.price_currency) {
                (Some(amount), Some(currency)) => Some(
                    CryptopayAmountConvertor::convert_back(amount, currency).change_context(
                        IntegrationError::AmountConversionFailed {
                            context: Default::default(),
                        },
                    )?,
                ),
                _ => None,
            };
            match (amount_captured.is_some(), status) {
                (true, common_enums::AttemptStatus::Charged) => Ok(Self {
                    raw_connector_status: None,
                    amount: None,
                    connector_returned_payment_method_details: None,
                    captured_money: amount_captured,
                    status,
                    resource_id: Some(ResponseId::ConnectorTransactionId(notif.data.id.clone())),
                    error_reason: None,
                    mandate_reference: None,
                    status_code: 200,
                    connector_response_reference_id: notif
                        .data
                        .custom_id
                        .clone()
                        .or_else(|| Some(notif.data.id.clone())),
                    connector_request_reference_id: notif.data.custom_id.or(Some(notif.data.id)),
                    error_code: None,
                    error_message: None,
                    raw_connector_response: None,
                    response_headers: None,
                    network_txn_id: None,
                    payment_method_update: None,
                    sender_payment_instrument_id: None,
                }),
                _ => Ok(Self {
                    raw_connector_status: None,
                    amount: None,
                    connector_returned_payment_method_details: None,
                    status,
                    resource_id: Some(ResponseId::ConnectorTransactionId(notif.data.id.clone())),
                    mandate_reference: None,
                    status_code: 200,
                    connector_response_reference_id: notif
                        .data
                        .custom_id
                        .clone()
                        .or_else(|| Some(notif.data.id.clone())),
                    connector_request_reference_id: notif.data.custom_id.or(Some(notif.data.id)),
                    error_code: None,
                    error_message: None,
                    raw_connector_response: None,
                    response_headers: None,
                    captured_money: None,
                    error_reason: None,
                    network_txn_id: None,
                    payment_method_update: None,
                    sender_payment_instrument_id: None,
                }),
            }
        }
    }
}
