use super::*;

const CANCEL_DOC_URL: &str = "https://developers.ecommpay.com/en/en_platform_dms_model.html";

// =============================================================================
// Void
// =============================================================================

/// The cancel acceptance is the same `GateSuccessResponse` as every payment-processing call;
/// the alias gives the Void flow its own name in the connector macros.
pub type EcommpayVoidResponse = EcommpayAcceptanceResponse;

/// `POST /v2/payment/{card|applepay|googlepay}/cancel` body: `general` only, which releases
/// the whole hold.
///
/// `payment.amount` is never sent: on a cancel it does not void the payment, it
/// creates a decremental operation that only lowers the hold.
#[derive(Debug, Clone, Serialize)]
pub struct EcommpayVoidRequest {
    pub general: EcommpayGeneral,
}

impl<T: PaymentMethodDataTypes + fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EcommpayRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for EcommpayVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: EcommpayRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let request = &item.router_data.request;
        // The hold being released, addressed by the original payment's
        // general.payment_id (the connector transaction id Authorize returned).
        let payment_id =
            non_empty(Some(request.connector_transaction_id.clone())).ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingConnectorTransactionID {
                    context: context(
                        Some(
                            "Pass the connector_transaction_id returned by Authorize (the \
                             Ecommpay general.payment_id).",
                        ),
                        CANCEL_DOC_URL,
                        "Ecommpay cancel addresses the authorised payment by \
                         general.payment_id; no connector transaction id was supplied"
                            .to_string(),
                    ),
                })
            })?;
        // A supplied amount is not sent — the cancel always releases the full hold.
        if request.money.is_some() {
            tracing::warn!(
                connector = CONNECTOR_NAME,
                "Ecommpay void ignores the requested amount: the cancel releases the full hold \
                 (payment.amount would create a decremental operation, not a void)"
            );
        }
        let auth = EcommpayAuthType::try_from(&item.router_data.connector_config)?;
        let mut body = Self {
            general: EcommpayGeneral {
                project_id: auth.project_id.clone(),
                payment_id,
                signature: None,
                merchant_callback_url: None,
            },
        };
        body.general.signature = Some(sign_request(&body, &auth.secret_key)?);
        Ok(body)
    }
}

impl TryFrom<ResponseRouterData<EcommpayVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(item: ResponseRouterData<EcommpayVoidResponse, Self>) -> Result<Self, Self::Error> {
        let response = item.response;
        // Identifier integrity: the acceptance echoes the general.payment_id the cancel was
        // sent for; a different value would bind this void to another payment.
        if response.payment_id != item.router_data.request.connector_transaction_id {
            return Err(error_stack::report!(utils::response_deserialization_fail(
                item.http_code,
                "Ecommpay cancel acceptance payment_id does not match the general.payment_id sent",
            )));
        }
        // An acceptance only, never Voided: the cancel result (payment `canceled`, or a
        // declined cancel leaving it `awaiting capture`) is read by PSync or delivered by
        // callback, so the attempt stays Pending here.
        let status = acceptance_status(response.status);
        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(response.payment_id.clone()),
                redirection_data: None,
                connector_metadata: None,
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(response.payment_id),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
