use super::*;

/// `POST /v1/refunds`. `charge` is the only required member and must be a `chrg_` id.
#[derive(Debug, Serialize)]
pub struct PaydotcomRefundRequest {
    pub charge: String,
    /// Minor units as a **JSON string** (see the module docs).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount_to_refund: Option<StringMinorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaydotcomRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for PaydotcomRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        value: PaydotcomRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let item = &value.router_data;
        let charge = item.request.connector_transaction_id.clone();

        // A Hold holds no money yet, so Pay.com has nothing to refund; the caller must
        // capture (which mints a `chrg_` id) or cancel instead.
        if charge.starts_with(HOLD_ID_PREFIX) {
            return Err(error_stack::report!(IntegrationError::NotImplemented(
                "Refunding an uncaptured Pay.com Hold".to_string(),
                IntegrationErrorContext {
                    additional_context: Some(format!(
                        "POST /v1/refunds requires a captured Charge id (^chrg_); got `{charge}`"
                    )),
                    suggested_action: Some(
                        "Capture the hold first (the Capture response carries the new chrg_ id) \
                         or cancel it with a Void"
                            .to_string(),
                    ),
                    doc_url: None,
                },
            )));
        }

        let amount_to_refund = value
            .connector
            .string_amount_converter
            .convert(&item.request.refund_money)
            .change_context(amount_conversion_error(
                "Failed to convert refund amount to StringMinorUnit for the Pay.com \
                 POST /v1/refunds request",
            ))?;

        Ok(Self {
            charge,
            amount_to_refund: Some(amount_to_refund),
            reference: Some(item.request.refund_id.clone()),
        })
    }
}

impl TryFrom<ResponseRouterData<PaydotcomRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PaydotcomRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let refund_status = RefundStatus::from(item.response.status);
        let response = match refund_status {
            RefundStatus::Failure => Err(item.response.in_band_error(item.http_code)),
            _ => Ok(RefundsResponseData {
                connector_refund_id: item.response.id.clone(),
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
        };

        Ok(Self {
            response,
            ..item.router_data
        })
    }
}
