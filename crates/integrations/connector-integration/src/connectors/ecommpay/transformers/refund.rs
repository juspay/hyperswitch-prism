use super::*;

const REFUND_DOC_URL: &str = "https://developers.ecommpay.com/en/en_Gate_Refund.html";
/// `payment.description` sent when Hyperswitch supplies no refund `reason`.
const REFUND_DESCRIPTION: &str = "Refund";

// =============================================================================
// Refund
// =============================================================================

/// The refund acceptance is the same `GateSuccessResponse` as every payment-processing call;
/// the alias gives the Refund flow its own name in the connector macros.
pub type EcommpayRefundResponse = EcommpayAcceptanceResponse;

/// `payment` object of a refund.
#[derive(Debug, Clone, Serialize)]
pub struct EcommpayRefundPayment {
    pub description: String,
    pub amount: MinorUnit,
    pub currency: Currency,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merchant_refund_id: Option<String>,
}

/// `POST /v2/payment/{card|applepay|googlepay}/refund` body.
///
/// `general.payment_id` is the **original purchase**, never a refund id. `payment.amount` is
/// always sent: the Gate treats an amount equal to the refundable balance as a full refund and a
/// smaller one as a partial refund, so one body shape covers both, and each partial refund is
/// its own operation with its own `request_id`.
#[derive(Debug, Clone, Serialize)]
pub struct EcommpayRefundRequest {
    pub general: EcommpayGeneral,
    pub payment: EcommpayRefundPayment,
}

impl<T: PaymentMethodDataTypes + fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EcommpayRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for EcommpayRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: EcommpayRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let request = &item.router_data.request;
        // The purchase being refunded, addressed by its general.payment_id (the
        // connector transaction id Authorize returned).
        let payment_id =
            non_empty(Some(request.connector_transaction_id.clone())).ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingConnectorTransactionID {
                    context: context(
                        Some(
                            "Pass the connector_transaction_id returned by Authorize (the \
                             Ecommpay general.payment_id of the original purchase).",
                        ),
                        REFUND_DOC_URL,
                        "Ecommpay refund addresses the original purchase by general.payment_id; \
                         no connector transaction id was supplied"
                            .to_string(),
                    ),
                })
            })?;
        // A zero or negative refund is refused here instead of being sent.
        let refund_amount = request.refund_money.amount();
        if refund_amount <= MinorUnit::zero() {
            return Err(error_stack::report!(IntegrationError::InvalidDataFormat {
                field_name: "refund_amount",
                context: context(
                    Some("Send a positive refund_amount in minor units."),
                    REFUND_DOC_URL,
                    format!(
                        "Ecommpay payment.amount must be a positive integer in minor units; \
                         received {}",
                        refund_amount.get_amount_as_i64()
                    ),
                ),
            }));
        }
        // payment.merchant_refund_id is 1-255 characters; never truncated.
        let merchant_refund_id = non_empty(Some(request.refund_id.clone()));
        if let Some(refund_id) = &merchant_refund_id {
            let length = refund_id.chars().count();
            if length > MAX_ID_LENGTH {
                return Err(too_long("merchant_refund_id", MAX_ID_LENGTH, length));
            }
        }
        // payment.description is required by the Gate (RefundPaymentInfo): without it the sandbox
        // accepts the call but never registers the refund. Hyperswitch `reason` is optional, so
        // omitting it must not fail the refund either -- fall back to a fixed label, which is a
        // description of the operation rather than invented transaction data. A reason over the
        // 255-character limit is still refused rather than truncated.
        let description =
            non_empty(request.reason.clone()).unwrap_or_else(|| REFUND_DESCRIPTION.to_string());
        let description_length = description.chars().count();
        if description_length > MAX_ID_LENGTH {
            return Err(too_long("reason", MAX_ID_LENGTH, description_length));
        }
        let currency = request.refund_money.currency();
        let amount = item
            .connector
            .amount_converter
            .convert(&request.refund_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: context(
                    None,
                    REFUND_DOC_URL,
                    "Failed to convert the refund amount into Ecommpay minor units".to_string(),
                ),
            })?;
        let auth = EcommpayAuthType::try_from(&item.router_data.connector_config)?;
        let mut body = Self {
            general: EcommpayGeneral {
                project_id: auth.project_id.clone(),
                payment_id,
                signature: None,
                merchant_callback_url: None,
            },
            payment: EcommpayRefundPayment {
                description,
                amount,
                currency,
                merchant_refund_id,
            },
        };
        body.general.signature = Some(sign_request(&body, &auth.secret_key)?);
        Ok(body)
    }
}

/// A refund acceptance is never a refund result: both rows of the status map are `Pending`.
fn refund_acceptance_status(status: EcommpayAcceptanceStatus) -> RefundStatus {
    match status {
        EcommpayAcceptanceStatus::Success => RefundStatus::Pending,
        EcommpayAcceptanceStatus::Unknown => RefundStatus::Pending,
    }
}

impl TryFrom<ResponseRouterData<EcommpayRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<EcommpayRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        // Identifier integrity: the acceptance echoes the general.payment_id the refund was
        // sent for; a different value would bind this refund to another payment.
        if response.payment_id != item.router_data.request.connector_transaction_id {
            return Err(error_stack::report!(utils::response_deserialization_fail(
                item.http_code,
                "Ecommpay refund acceptance payment_id does not match the general.payment_id sent",
            )));
        }
        // An acceptance only: the refund result (operation refund/reversal success or decline)
        // is read by RSync or delivered by callback. The refund is identified by this
        // request_id, which RSync matches against operations[].request_id.
        let refund_status = refund_acceptance_status(response.status);
        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: response.request_id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            resource_common_data: RefundFlowData {
                status: refund_status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
