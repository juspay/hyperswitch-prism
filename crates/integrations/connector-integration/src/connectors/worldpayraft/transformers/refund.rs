use super::*;

// =============================================================================
// TryFrom: RouterDataV2 → WorldpayraftRefundRequest
// =============================================================================

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayraftRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for WorldpayraftRefundRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: WorldpayraftRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        let auth = WorldpayraftAuthType::try_from(&router_data.connector_config)?;

        let transaction_amount = item
            .connector
            .amount_converter
            .convert(&router_data.request.refund_money)
            .change_context(errors::IntegrationError::AmountConversionFailed {
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT requires the refund amount in major currency units"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })?;

        let connector_txn_id = &router_data.request.connector_transaction_id;
        let (transaction_type, auth_num, retrieval_ref, sys_trace) =
            parse_connector_transaction_id(connector_txn_id)?;
        let is_debit = transaction_type.is_debit();

        if auth_num.is_empty() && retrieval_ref.is_empty() {
            return Err(error_stack::report!(
                errors::IntegrationError::InvalidDataFormat {
                    field_name: "connector_transaction_id",
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(format!(
                            "Expected format: [C|D]|AuthorizationNumber|RetrievalREFNumber|SystemTraceNumber, got: {connector_txn_id}"
                        )),
                        ..Default::default()
                    },
                }
            ));
        }

        let payment_method = router_data
            .request
            .payment_method_data
            .as_ref()
            .ok_or_else(missing_field_err("payment_method"))?;
        let card_details = card_fields_for_followup(payment_method)?;
        let wallet_metadata = if matches!(payment_method, PaymentMethodData::Wallet(_)) {
            Some(WorldpayraftConnectorMetadata::try_from(
                router_data.request.connector_feature_data.as_ref(),
            )?)
        } else {
            None
        };
        let pos = (!is_debit).then(|| {
            let is_wallet = wallet_metadata.is_some();
            WorldpayraftPosData {
                terminal_data: WorldpayraftTerminalData {
                    entry_mode: if is_wallet {
                        WorldpayraftEntryMode::Ecommerce
                    } else {
                        WorldpayraftEntryMode::Keyed
                    },
                    pos_condition_code: WorldpayraftPosConditionCode::Ecommerce,
                    terminal_entry_cap: WorldpayraftTerminalEntryCapability::Unspecified,
                    pos_environment: None,
                },
                ecommerce_data: Some(
                    wallet_metadata
                        .as_ref()
                        .and_then(|metadata| metadata.ecommerce_data.clone())
                        .unwrap_or(WorldpayraftEcommerceData {
                            ecommerce_indicator: WorldpayraftEcommerceIndicator::NonThreeDs,
                        }),
                ),
                proc_flags: None,
            }
        });
        let (terminal_data, ecommerce_data) = match pos {
            Some(pos) => (
                Some(pos.terminal_data),
                Some(WorldpayraftAuthorizeEcommerceData {
                    ecommerce_data: pos.ecommerce_data,
                    cryptogram: None,
                }),
            ),
            None => (None, None),
        };
        let api_transaction_id = truncate_api_transaction_id(&router_data.request.refund_id);
        let local_date_time = get_local_datetime();

        let inner = WorldpayraftRefundInner {
            misc_amounts_balances: WorldpayraftAmounts { transaction_amount },
            account_codes_and_data: (!is_debit).then_some(WorldpayraftRefundAccountData {
                to_account_selected: WorldpayraftAccountType::CreditCard,
            }),
            card_info: WorldpayraftCardInfo {
                pan: Some(card_details.pan),
                expiration_date: Some(card_details.expiration_date),
            },
            terminal_data,
            ecommerce_data,
            // A refund starts a new lifecycle and requests its own Mastercard TLID.
            proc_flags_indicators: (!is_debit
                && matches!(
                    card_details.network,
                    Some(CardNetwork::Mastercard | CardNetwork::Maestro)
                ))
            .then_some(WorldpayraftProcFlags {
                return_tran_link_id: Some(WorldpayraftReturnTranLinkId::M),
                ..Default::default()
            }),
            reference_trace_numbers: Some(WorldpayraftRefundTraceNumbers {
                authorization_number: auth_num.to_string(),
                retrieval_ref_number: retrieval_ref.to_string(),
                // Credit refund requests do not accept SystemTraceNumber.
                system_trace_number: is_debit.then(|| sys_trace.to_string()),
            }),
            authorization_type: None,
            world_pay_merchant_id: auth.merchant_id,
            api_transaction_id,
            local_date_time,
        };

        if is_debit {
            Ok(Self::Debit { debitrefund: inner })
        } else {
            Ok(Self::Credit {
                creditrefund: inner,
            })
        }
    }
}

// =============================================================================
// TryFrom: WorldpayraftRefundResponse → RouterDataV2
// =============================================================================

impl TryFrom<ResponseRouterData<WorldpayraftRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<WorldpayraftRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let inner = match &item.response {
            WorldpayraftRefundResponse::Credit {
                creditrefundresponse,
            } => creditrefundresponse,
            WorldpayraftRefundResponse::Debit {
                debitrefundresponse,
            } => debitrefundresponse,
        };

        let refund_status = if inner.return_code == RETURN_CODE_SUCCESS
            && inner.response_code == RESPONSE_CODE_SUCCESS
        {
            RefundStatus::Success
        } else {
            RefundStatus::Failure
        };

        // A subsequent RAFT refund reversal must reuse the refund's
        // APITransactionID. Keep that as connector_refund_id and fall back to
        // the request ID when the response omits it.
        let request_api_transaction_id =
            truncate_api_transaction_id(&item.router_data.request.refund_id);
        let connector_refund_id = inner
            .api_transaction_id
            .as_ref()
            .filter(|id| !id.trim().is_empty())
            .cloned()
            .or_else(|| {
                (!request_api_transaction_id.is_empty()).then_some(request_api_transaction_id)
            })
            .or_else(|| {
                inner
                    .reference_trace_numbers
                    .as_ref()
                    .and_then(|trace| trace.authorization_number.clone())
            })
            .unwrap_or_default();

        let response = match WorldpayraftErrorResponse::from(inner).error_response_if_failed(
            item.http_code,
            Some(FlowStatus::Refund(refund_status)),
            Some(item.router_data.request.connector_transaction_id.clone()),
        ) {
            Some(error) => Err(error),
            None => Ok(RefundsResponseData {
                connector_refund_id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
        };

        Ok(Self {
            response,
            resource_common_data: RefundFlowData {
                status: refund_status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
