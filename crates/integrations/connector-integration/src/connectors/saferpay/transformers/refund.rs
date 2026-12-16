use super::*;

/// Names a **capture**, which is what a referenced refund must point at since
/// SpecVersion 1.10 — passing a `TransactionId` here fails.
#[derive(Debug, Clone, Serialize)]
pub struct SaferpayCaptureReference {
    #[serde(rename = "CaptureId")]
    pub capture_id: String,
}

// =============================================================================
// REFUND
// =============================================================================

#[derive(Debug, Clone, Serialize)]
pub struct SaferpayRefundDetails {
    #[serde(rename = "Amount")]
    pub amount: SaferpayAmount,
    #[serde(rename = "OrderId", skip_serializing_if = "Option::is_none")]
    pub order_id: Option<String>,
}

/// `POST /Payment/v1/Transaction/Refund`.
///
/// Since SpecVersion 1.10 a referenced refund **must** name the capture
/// (`CaptureReference.CaptureId`); sending `TransactionReference.TransactionId`
/// fails. The `CaptureId` is produced by the Capture flow and reaches this flow
/// through `RefundsData::refund_connector_metadata`.
#[derive(Debug, Clone, Serialize)]
pub struct SaferpayRefundRequest {
    #[serde(rename = "RequestHeader")]
    pub request_header: SaferpayRequestHeader,
    #[serde(rename = "Refund")]
    pub refund: SaferpayRefundDetails,
    #[serde(rename = "CaptureReference")]
    pub capture_reference: SaferpayCaptureReference,
}

type RefundRouterData = RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>;

/// Pull the Saferpay `CaptureId` out of the metadata carriers the Capture flow
/// published it into.
fn extract_capture_id(request: &RefundsData) -> Option<String> {
    let read = |value: &common_utils::pii::SecretSerdeValue| -> Option<String> {
        value
            .clone()
            .expose()
            .get(CAPTURE_ID_METADATA_KEY)
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
    };

    request
        .refund_connector_metadata
        .as_ref()
        .and_then(read)
        .or_else(|| request.connector_feature_data.as_ref().and_then(read))
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<SaferpayRouterData<RefundRouterData, T>> for SaferpayRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(item: SaferpayRouterData<RefundRouterData, T>) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        let auth = SaferpayAuthType::try_from(&router_data.connector_config)?;

        // There is no way to derive the CaptureId from the transaction id, and the
        // one-HTTP-call-per-flow contract leaves no room for a preliminary Inquire,
        // so the caller must round-trip the Capture flow's `connector_metadata`.
        let capture_id = extract_capture_id(request)
            .ok_or_else(|| missing_field("refund_metadata.capture_id"))?;

        let amount = SaferpayAmountConvertor::convert(&request.refund_money)?;

        Ok(Self {
            request_header: SaferpayRequestHeader::new(
                &auth,
                refund_request_id(&router_data.resource_common_data),
            ),
            refund: SaferpayRefundDetails {
                amount: SaferpayAmount {
                    value: amount,
                    currency_code: request.currency,
                },
                order_id: truncate_order_id(&request.refund_id),
            },
            capture_reference: SaferpayCaptureReference { capture_id },
        })
    }
}

/// The Refund response is a `Transaction` with `Type: REFUND` and
/// `Status: AUTHORIZED` — the refund exists but no money has moved yet.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SaferpayRefundResponse(pub SaferpayPaymentsResponse);

impl TryFrom<ResponseRouterData<SaferpayRefundResponse, Self>> for RefundRouterData {
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<SaferpayRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response.0;

        let transaction = response.transaction.as_ref().ok_or_else(|| {
            error_stack::report!(crate::utils::unexpected_response_fail(
                item.http_code,
                "saferpay: Refund response carried no Transaction object",
            ))
        })?;

        // `AUTHORIZED` here maps to `Pending`, never `Success`: Saferpay only moves
        // the money once the refund transaction is itself captured.
        let refund_status = transaction.refund_status();

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: transaction.id.clone(),
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: transaction.acquirer_reference.clone(),
            }),
            resource_common_data: RefundFlowData {
                status: refund_status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
