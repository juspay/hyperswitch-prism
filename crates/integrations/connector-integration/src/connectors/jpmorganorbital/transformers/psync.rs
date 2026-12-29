use super::*;

// =============================================================================
// REQUEST — POST /inquiry (PSync)
// =============================================================================

#[derive(Debug, Clone, Serialize)]
pub struct JpmorganOrbitalInquiryOrder {
    #[serde(rename = "orderID", skip_serializing_if = "Option::is_none")]
    pub order_id: Option<String>,
    /// **The `retryTrace` of the original `/payments` request.** Not a counter, not
    /// the `txRefNum` — Orbital has no "get transaction by txRefNum" endpoint.
    #[serde(rename = "inquiryRetryNumber")]
    pub inquiry_retry_number: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct JpmorganOrbitalInquiryRequest {
    pub version: String,
    pub merchant: JpmorganOrbitalMerchant,
    pub order: JpmorganOrbitalInquiryOrder,
}

/// Read a string out of the `connector_metadata` the Authorize response persisted, which
/// the caller echoes back as `connector_feature_data`.
///
/// Orbital has no "get transaction by `txRefNum`" endpoint, so `/inquiry` can only be
/// keyed on `orderID` / `inquiryRetryNumber`, both derived from
/// `connector_request_reference_id`. That field is supplied independently on the Get
/// request, so a sync that passes a different value derives different keys, finds no
/// record, and reports a charged payment as failed. Preferring the echoed value keys the
/// inquiry off what Authorize actually sent, and callers that echo nothing keep the
/// derivation they have today.
fn persisted_str(feature_data: Option<&SecretSerdeValue>, key: &str) -> Option<String> {
    feature_data
        .and_then(|data| data.peek().get(key))
        .and_then(|value| value.as_str())
        .map(str::to_string)
        .filter(|value| !value.trim().is_empty())
}

type SyncRouterData = RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<JpmorganOrbitalRouterData<SyncRouterData, T>> for JpmorganOrbitalInquiryRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(item: JpmorganOrbitalRouterData<SyncRouterData, T>) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = JpmorganOrbitalAuthType::try_from(&router_data.connector_config)?;
        let reference = &router_data
            .resource_common_data
            .connector_request_reference_id;
        let persisted = router_data
            .resource_common_data
            .connector_feature_data
            .as_ref();

        Ok(Self {
            version: ORBITAL_VERSION.to_string(),
            merchant: JpmorganOrbitalMerchant {
                bin: auth.bin.clone(),
                merchant_id: auth.merchant_id.clone(),
                terminal_id: auth.terminal_id.clone(),
            },
            order: JpmorganOrbitalInquiryOrder {
                order_id: Some(match persisted_str(persisted, "order_id") {
                    Some(order_id) => order_id,
                    None => build_order_id(reference)?,
                }),
                inquiry_retry_number: persisted_str(persisted, "retry_trace")
                    .unwrap_or_else(|| build_retry_trace(reference)),
            },
        })
    }
}

/// `/inquiry` answers with the same envelope; the newtype only gives the macro
/// framework a distinct response type per flow.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JpmorganOrbitalInquiryResponse(pub JpmorganOrbitalPaymentsResponse);

impl TryFrom<ResponseRouterData<JpmorganOrbitalInquiryResponse, Self>> for SyncRouterData {
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<JpmorganOrbitalInquiryResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response.0;
        // Echo the trace the inquiry was actually keyed on. Re-deriving here would
        // overwrite a correctly-echoed trace with one built from a mismatched reference.
        let retry_trace = persisted_str(
            item.router_data
                .resource_common_data
                .connector_feature_data
                .as_ref(),
            "retry_trace",
        )
        .unwrap_or_else(|| {
            build_retry_trace(
                &item
                    .router_data
                    .resource_common_data
                    .connector_request_reference_id,
            )
        });

        if !response.is_success() {
            let status = response.inquiry_failure_status();
            return Ok(Self {
                response: Err(response.error_response_with_status(item.http_code, status)),
                resource_common_data: PaymentFlowData {
                    status,
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            });
        }

        // On `/inquiry` the echoed `transType` comes from the stored original request,
        // so it *is* authoritative here (unlike on `/payments`). When it is absent, fall
        // back to what this payment must have been sent as rather than assuming
        // authorize-only — guessing "A" would report a settled payment as merely
        // `Authorized` and tell the merchant funds were never captured.
        let sent_trans_type = trans_type_for(item.router_data.request.capture_method)
            .unwrap_or(TRANS_TYPE_AUTH_CAPTURE);
        let echoed_trans_type = response
            .trans_type
            .as_deref()
            .unwrap_or(sent_trans_type)
            .trim();

        let resource_id = match response.connector_transaction_id() {
            Some(tx_ref_num) => ResponseId::ConnectorTransactionId(tx_ref_num),
            None => item.router_data.request.connector_transaction_id.clone(),
        };

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id,
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: response.connector_metadata(&retry_trace),
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: response.order_id(),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status: JpmorganOrbitalPaymentsResponse::success_status(echoed_trans_type),
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
