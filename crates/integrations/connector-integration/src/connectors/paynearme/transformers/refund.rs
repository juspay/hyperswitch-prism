use super::*;

// =============================================================================
// REFUND — `POST /refund_payment`
// =============================================================================

/// Refund request. `refund_amount` / `refund_currency` "should only be included
/// for partial-amount refunds", so a full refund omits both.
#[derive(Debug, Serialize)]
pub struct PaynearmeRefundRequest {
    pub site_identifier: Secret<String>,
    pub timestamp: String,
    pub version: String,
    pub signature: Secret<String>,
    pub pnm_payment_identifier: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refund_amount: Option<FloatMajorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refund_currency: Option<Currency>,
}

type RefundRouterData = RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<PaynearmeRouterData<RefundRouterData, T>> for PaynearmeRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(item: PaynearmeRouterData<RefundRouterData, T>) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        let auth = PaynearmeAuthType::try_from(&router_data.connector_config)?;

        let currency = require_usd(request.currency)?;
        let (refund_amount, refund_currency) =
            if request.refund_money.amount() == request.payment_money.amount() {
                (None, None)
            } else {
                (
                    Some(
                        item.connector
                            .refund_amount_converter
                            .convert(&request.refund_money)
                            .change_context(IntegrationError::AmountConversionFailed {
                                context: IntegrationErrorContext {
                                    additional_context: Some(
                                        "PayNearMe Refund amount conversion failed.".to_string(),
                                    ),
                                    ..Default::default()
                                },
                            })?,
                    ),
                    Some(currency),
                )
            };

        let mut built = Self {
            site_identifier: auth.site_identifier,
            timestamp: current_timestamp(),
            version: PAYNEARME_API_VERSION.to_string(),
            signature: Secret::new(String::new()),
            pnm_payment_identifier: request.connector_transaction_id.clone(),
            refund_amount,
            refund_currency,
        };
        built.signature = paynearme_signature(&auth.api_secret_key, &built)?;
        Ok(built)
    }
}

/// Refund response — `POST /refund_payment`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PaynearmeRefundResponse(pub PaynearmePaymentEnvelope);

impl TryFrom<ResponseRouterData<PaynearmeRefundResponse, Self>> for RefundRouterData {
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PaynearmeRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response.0;

        let payment = match (response.is_ok(), response.payment.as_ref()) {
            (true, Some(payment)) => payment,
            // PayNearMe declared an error on a 2xx body — `status: "error"` or a
            // non-zero `response_code` (§11.2 / §11.3). Note that transport
            // failures never reach here: a non-2xx response is routed to
            // `get_error_response_v2` / `get_5xx_error_response` instead
            // (`external-services/src/service.rs:484-494`), so this arm is
            // exactly "PayNearMe read the request and refused it".
            //
            // That refusal means **no refund was created**, so nothing will ever
            // appear under `payment.refund` for RSync to read — reporting
            // `Pending` here (as this arm used to, lumped in with the ambiguous
            // case below) left the refund polling a refund that does not exist,
            // for ever. It is a terminal failure.
            (false, _) => {
                return Ok(Self {
                    response: Err(build_error_response(
                        item.http_code,
                        Some(FlowStatus::Refund(RefundStatus::Failure)),
                        response.response_code.as_deref(),
                        &response.errors,
                        response.transaction_id(),
                    )),
                    resource_common_data: RefundFlowData {
                        status: RefundStatus::Failure,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                })
            }
            // Genuinely ambiguous: PayNearMe accepted the call (`status: "ok"`)
            // but returned no `payment` object. The refund may well have been
            // created, so this must **not** be failed — a false failure invites
            // the merchant to refund a second time. `Pending`, resolved by
            // RSync, is the safe reading.
            (true, None) => {
                return Ok(Self {
                    response: Err(build_error_response(
                        item.http_code,
                        Some(FlowStatus::Refund(RefundStatus::Pending)),
                        response.response_code.as_deref(),
                        &response.errors,
                        response.transaction_id(),
                    )),
                    resource_common_data: RefundFlowData {
                        status: RefundStatus::Pending,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                })
            }
        };

        // PayNearMe mints no refund identifier, so the payment id doubles as
        // `connector_refund_id` — which is exactly what RSync needs to key on.
        let connector_refund_id = payment
            .pnm_payment_identifier
            .clone()
            .unwrap_or_else(|| item.router_data.request.connector_transaction_id.clone());

        // `refund` absent on an ok response means the refund was accepted but is
        // not visible yet; report Pending and let RSync resolve it.
        let refund_status = payment
            .refund
            .as_ref()
            .and_then(|refund| refund.refund_status.as_ref())
            .map(PaynearmeRefundStatus::refund_status)
            .unwrap_or(RefundStatus::Pending);

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id,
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
