use super::*;

pub(in crate::connectors::worldpayraft) fn psync_recovered_status(
    current_status: AttemptStatus,
    return_code: &str,
    response_code: &str,
    auto_capture: bool,
) -> Option<AttemptStatus> {
    let is_pre_authorization = matches!(
        current_status,
        AttemptStatus::Pending | AttemptStatus::Started | AttemptStatus::AuthenticationPending
    );
    (is_pre_authorization && map_payment_status(return_code, response_code))
        .then(|| payment_status(return_code, response_code, auto_capture))
}

// =============================================================================
// PAYMENT SYNC: REPLAY THE ORIGINAL CREDIT AUTHORIZATION OR PURCHASE
// =============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftSyncInner {
    misc_amounts_balances: WorldpayraftAmounts,
    #[serde(rename = "WorldPayMerchantID")]
    world_pay_merchant_id: Secret<String>,
    #[serde(rename = "APITransactionID")]
    api_transaction_id: String,
    local_date_time: String,
    #[serde(rename = "STPData")]
    stp_data: WorldpayraftStpData,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum WorldpayraftSyncRequest {
    Credit {
        creditauth: WorldpayraftSyncInner,
    },
    CreditPurchase {
        creditpurchase: WorldpayraftSyncInner,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WorldpayraftSyncResponse {
    Credit {
        creditauthresponse: WorldpayraftCardAuthResponseInner,
    },
    CreditPurchase {
        creditpurchaseresponse: WorldpayraftCardAuthResponseInner,
    },
}

pub(in crate::connectors::worldpayraft) fn sync_api_transaction_id(
    original_reference: &str,
) -> Result<String, error_stack::Report<errors::IntegrationError>> {
    if original_reference.trim().is_empty() {
        return Err(errors::IntegrationError::MissingRequiredField {
            field_name: "merchant_transaction_id",
            context: errors::IntegrationErrorContext {
                additional_context: Some(
                    "Worldpay RAFT payment sync requires the original merchant_transaction_id to reconstruct APITransactionID".to_string(),
                ),
                ..Default::default()
            },
        }
        .into());
    }
    // Use the same original merchant reference and truncation as Authorize and RepeatPayment.
    Ok(truncate_api_transaction_id(original_reference))
}

pub(in crate::connectors::worldpayraft) fn is_sync_debit(
    card_type: Option<&CardType>,
    transaction_type: Option<WorldpayraftTransactionType>,
) -> bool {
    matches!(card_type, Some(CardType::Debit))
        || transaction_type == Some(WorldpayraftTransactionType::Debit)
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayraftRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for WorldpayraftSyncRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: WorldpayraftRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let request = &item.router_data.request;
        let api_transaction_id = sync_api_transaction_id(
            &item
                .router_data
                .resource_common_data
                .connector_request_reference_id,
        )?;
        // The sync request carries the attempt's card type independently of response metadata,
        // so a timed-out debit authorization is rejected before a credit replay is constructed.
        let metadata =
            WorldpayraftConnectorMetadata::try_from(request.connector_feature_data.as_ref())?;
        let is_debit = is_sync_debit(request.card_type.as_ref(), metadata.transaction_type);
        if is_debit {
            return Err(errors::IntegrationError::NotSupported {
                message: "Payment sync for debit transactions is not supported".into(),
                connector: "worldpayraft",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT payment sync supports only credit authorization/purchase replay".into(),
                    ),
                    ..Default::default()
                },
            }
            .into());
        }
        let is_credit = matches!(request.card_type.as_ref(), Some(CardType::Credit))
            || metadata.transaction_type == Some(WorldpayraftTransactionType::Credit);
        if !is_credit {
            return Err(errors::IntegrationError::MissingRequiredField {
                field_name: "payment_method_type",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT cannot safely replay payment sync without knowing whether the original authorization was credit or debit".into(),
                    ),
                    ..Default::default()
                },
            }
            .into());
        }
        let auth = WorldpayraftAuthType::try_from(&item.router_data.connector_config)?;
        let transaction_amount = item
            .connector
            .amount_converter
            .convert(&request.money)
            .change_context(errors::IntegrationError::AmountConversionFailed {
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT payment sync requires the original transaction amount in major currency units".to_string(),
                    ),
                    ..Default::default()
                },
            })?;
        let inner = WorldpayraftSyncInner {
            misc_amounts_balances: WorldpayraftAmounts { transaction_amount },
            world_pay_merchant_id: auth.merchant_id,
            api_transaction_id,
            local_date_time: get_local_datetime(),
            stp_data: auth.stp_data,
        };
        Ok(match request.is_auto_capture() {
            true => Self::CreditPurchase {
                creditpurchase: inner,
            },
            false => Self::Credit { creditauth: inner },
        })
    }
}

impl TryFrom<ResponseRouterData<WorldpayraftSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<WorldpayraftSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let (auto_capture, inner) = match item.response {
            WorldpayraftSyncResponse::Credit { creditauthresponse } => (false, creditauthresponse),
            WorldpayraftSyncResponse::CreditPurchase {
                creditpurchaseresponse,
            } => (true, creditpurchaseresponse),
        };
        let mut router_data = item.router_data;
        let recovered_status = psync_recovered_status(
            router_data.resource_common_data.status,
            &inner.return_code,
            &inner.response_code,
            auto_capture,
        );
        let existing_connector_transaction_id = match &router_data.request.connector_transaction_id
        {
            ResponseId::ConnectorTransactionId(id) if !id.trim().is_empty() => Some(id.clone()),
            _ => None,
        };
        let Some(status) = recovered_status else {
            let metadata = WorldpayraftConnectorMetadata::try_from(
                router_data.request.connector_feature_data.as_ref(),
            )
            .change_context(errors::ConnectorError::response_handling_failed(
                item.http_code,
            ))?;
            let connector_metadata = router_data
                .request
                .connector_feature_data
                .as_ref()
                .map(|_| metadata.encode_to_value())
                .transpose()
                .change_context(errors::ConnectorError::response_handling_failed(
                    item.http_code,
                ))?;
            router_data.response = Ok(PaymentsResponseData::TransactionResponse {
                resource_id: existing_connector_transaction_id
                    .map(ResponseId::ConnectorTransactionId)
                    .unwrap_or(ResponseId::NoResponseId),
                redirection_data: None,
                connector_metadata,
                mandate_reference: router_data.request.mandate_reference.clone().map(Box::new),
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: None,
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            });
            return Ok(router_data);
        };
        let connector_transaction_id = existing_connector_transaction_id.or_else(|| {
            inner
                .reference_trace_numbers
                .as_ref()
                .and_then(WorldpayraftResponseTraceNumbers::connector_transaction_id)
        });
        router_data.resource_common_data.status = status;
        if let Some(error) = WorldpayraftErrorResponse::from(&inner).error_response_if_failed(
            item.http_code,
            Some(FlowStatus::Payment(status)),
            connector_transaction_id.clone(),
        ) {
            router_data.response = Err(error);
            return Ok(router_data);
        }

        let request = &router_data.request;
        let mut metadata =
            WorldpayraftConnectorMetadata::try_from(request.connector_feature_data.as_ref())
                .change_context(errors::ConnectorError::response_handling_failed(
                    item.http_code,
                ))?;
        let network_txn_id = inner
            .brand_specific_data
            .network_transaction_id()
            .filter(|id| !id.trim().is_empty());
        let network_txn_link_id = inner
            .reference_trace_numbers
            .as_ref()
            .and_then(|trace| trace.transaction_link_id.clone())
            .or_else(|| metadata.transaction_link_id.clone());

        // Keep only typed follow-up context; raw payloads, credentials and card
        // or token data never enter connector metadata.
        metadata.transaction_type = Some(WorldpayraftTransactionType::Credit);
        if let Some(trace) = inner
            .reference_trace_numbers
            .as_ref()
            .and_then(WorldpayraftResponseTraceNumbers::stored_trace_numbers)
        {
            metadata.reference_trace_numbers = Some(trace);
        }
        metadata
            .original_authorized_amount
            .get_or_insert_with(|| request.money.clone());
        metadata.transaction_link_id = metadata
            .transaction_link_id
            .or_else(|| network_txn_link_id.clone());
        if metadata.brand_specific_data.is_none() && network_txn_id.is_some() {
            metadata.brand_specific_data = Some(inner.brand_specific_data);
        }
        let connector_metadata = metadata.encode_to_value().change_context(
            errors::ConnectorError::response_handling_failed(item.http_code),
        )?;
        router_data.response = Ok(PaymentsResponseData::TransactionResponse {
            resource_id: connector_transaction_id
                .map(ResponseId::ConnectorTransactionId)
                .unwrap_or(ResponseId::NoResponseId),
            redirection_data: None,
            mandate_reference: inner
                .encryption_token_data
                .and_then(|data| data.tokenized_pan)
                .map(connector_mandate_reference),
            connector_metadata: Some(connector_metadata),
            network_txn_id,
            network_txn_link_id,
            connector_response_reference_id: inner.api_transaction_id,
            incremental_authorization_allowed: None,
            splits: None,
            status_code: item.http_code,
            payment_account_reference: None,
        });
        Ok(router_data)
    }
}
