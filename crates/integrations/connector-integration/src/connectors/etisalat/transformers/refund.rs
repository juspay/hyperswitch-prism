use super::*;

// ----------------------------------------------------------------------------
// Refund
//
// ⚠ EPG's Refund flow charges the merchant account and credits the payer's
// card, so it only accepts amounts that have already **settled to the merchant
// account** (PDF §8). Auto-captured payments (`CPT:Y`) are captured at the API
// layer immediately but settle in a nightly batch — until then EPG rejects
// refunds with error code `6888 "Not enough captured amount"`.
//
// For same-day cancellation of an auto-captured or authorized-only payment,
// use the Void flow (EPG's Reversal endpoint) instead. Refund is the right
// call once the transaction has settled (typically T+1).
// ----------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct EtisalatRefundRequest {
    #[serde(rename = "Refund")]
    pub refund: EtisalatRefundPayload,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct EtisalatRefundPayload {
    customer: Secret<String>,
    #[serde(rename = "TransactionID")]
    transaction_id: String,
    amount: StringMajorUnit,
    currency: Currency,
    user_name: Secret<String>,
    password: Secret<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EtisalatRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for EtisalatRefundRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: EtisalatRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let request = &item.router_data.request;
        let auth = EtisalatAuthType::try_from(&item.router_data.connector_config)?;

        let amount = item
            .connector
            .amount_converter
            .convert(&request.refund_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: utils::amount_conversion_ctx(
                    "refund",
                    &request.refund_money.amount(),
                    &request.currency,
                ),
            })?;

        Ok(Self {
            refund: EtisalatRefundPayload {
                customer: auth.customer,
                transaction_id: request.connector_transaction_id.clone(),
                amount,
                currency: request.currency,
                user_name: auth.user_name,
                password: auth.password,
            },
        })
    }
}

// ----------------------------------------------------------------------------
// Refund response
// ----------------------------------------------------------------------------

impl TryFrom<ResponseRouterData<EtisalatResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<EtisalatResponse, Self>) -> Result<Self, Self::Error> {
        let body = item.response.transaction;

        // EPG mints no refund-specific id. UniqueID is the per-call UUID (unique per
        // refund attempt; absent = spec violation). Use it for success and pending;
        // fall back to TransactionID only when both are absent.
        let unique_id_err = || {
            Report::new(ConnectorError::ResponseDeserializationFailed {
                context: ResponseTransformationErrorContext {
                    http_status_code: Some(item.http_code),
                    additional_context: Some(
                        "Etisalat refund response did not include Transaction.UniqueID."
                            .to_string(),
                    ),
                },
            })
        };

        let response = if body.is_success() {
            let refund_id = body.unique_id.clone().ok_or_else(unique_id_err)?;
            Ok(RefundsResponseData {
                connector_refund_id: refund_id,
                refund_status: RefundStatus::Success,
                status_code: item.http_code,
                acquirer_reference_number: None,
            })
        } else if body.is_pending() {
            // Pending refunds also carry a UniqueID per spec §8.
            let refund_id = body
                .unique_id
                .clone()
                .or_else(|| body.transaction_id.clone())
                .ok_or_else(unique_id_err)?;
            Ok(RefundsResponseData {
                connector_refund_id: refund_id,
                refund_status: RefundStatus::Pending,
                status_code: item.http_code,
                acquirer_reference_number: None,
            })
        } else {
            Err(build_error_response(
                &body,
                item.http_code,
                Some(FlowStatus::Refund(RefundStatus::Failure)),
            ))
        };

        Ok(Self {
            response,
            ..item.router_data
        })
    }
}
