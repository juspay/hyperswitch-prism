use super::*;

/// `ReversalAdviceReasonCd` values per the RAFT spec.
/// Use `NormalReversal` for merchant-initiated voids; `CustomerCancel` when
/// the cancellation_reason field is populated.
#[derive(Debug, Clone, Copy, Serialize)]
pub enum WorldpayraftReversalAdviceReasonCode {
    /// 000 — Normal Reversal (merchant void)
    #[serde(rename = "000")]
    NormalReversal,
    /// 006 — Customer Cancel
    #[serde(rename = "006")]
    CustomerCancel,
}

// =============================================================================
// VOID REQUEST
// =============================================================================
// A void is a reversal sent to the SAME endpoint as the original authorization:
//   - credit card auth   → POST /credit/authorization  (body key: "creditauth")
//   - debit card preauth → POST /debit/preauth          (body key: "debitpreauth")
// The reversal is distinguished from a normal auth by AuthorizationType: "RV".
// The original authorization is linked via ReferenceTraceNumbers.AuthorizationNumber.

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftVoidInner {
    pub misc_amounts_balances: WorldpayraftReversalAmounts,
    account_codes_and_data: WorldpayraftCreditAccountData,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_info: Option<WorldpayraftCardInfo<DefaultPCIHolder>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal_data: Option<WorldpayraftTerminalData>,
    #[serde(rename = "E-commerceData", skip_serializing_if = "Option::is_none")]
    pub ecommerce_data: Option<WorldpayraftEcommerceData>,
    pub authorization_type: WorldpayraftAuthorizationType,
    pub reversal_advice_reason_cd: WorldpayraftReversalAdviceReasonCode,
    pub reference_trace_numbers: WorldpayraftCaptureTraceNumbers,
    #[serde(rename = "WorldPayMerchantID")]
    pub world_pay_merchant_id: Secret<String>,
    #[serde(rename = "APITransactionID")]
    pub api_transaction_id: String,
    pub local_date_time: String,
    #[serde(rename = "STPData")]
    pub stp_data: WorldpayraftStpData,
}

/// Outer wrapper for void/reversal requests.
///
/// `{ "creditauth": { "AuthorizationType": "RV", ... } }` → POST /credit/authorization
#[derive(Debug, Serialize)]
pub struct WorldpayraftVoidRequest {
    pub creditauth: WorldpayraftVoidInner,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftReversalAmounts {
    transaction_amount: StringMajorUnit,
    #[serde(skip_serializing_if = "Option::is_none")]
    dispensed_amount: Option<StringMajorUnit>,
}

impl WorldpayraftReversalAmounts {
    pub(in super::super) fn new(
        reversal: &Money,
        original: Option<&Money>,
        converter: &dyn AmountConvertor<Output = StringMajorUnit>,
    ) -> Result<Self, error_stack::Report<errors::IntegrationError>> {
        if reversal.amount() < MinorUnit::zero()
            || original.is_some_and(|amount| {
                amount.amount() < MinorUnit::zero() || amount.currency() != reversal.currency()
            })
        {
            return Err(errors::IntegrationError::InvalidDataFormat {
                field_name: "amount",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT reversal and original authorization amounts must be non-negative and use the same currency".to_string(),
                    ),
                    ..Default::default()
                },
            }
            .into());
        }
        let convert = |amount: &Money| {
            converter.convert(amount).change_context(
                errors::IntegrationError::AmountConversionFailed {
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(
                            "Worldpay RAFT reversal amounts must be in major currency units"
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                },
            )
        };
        match original.filter(|amount| reversal.amount() < amount.amount()) {
            Some(original) => {
                let remaining = original
                    .checked_sub(reversal)
                    .ok_or(errors::IntegrationError::InvalidDataFormat {
                    field_name: "amount",
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(
                            "Worldpay RAFT could not calculate the remaining authorization amount"
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                })?;
                Ok(Self {
                    transaction_amount: convert(original)?,
                    dispensed_amount: Some(convert(&remaining)?),
                })
            }
            // Full reversals after incremental auth can exceed the initial amount.
            None => Ok(Self {
                transaction_amount: convert(reversal)?,
                dispensed_amount: None,
            }),
        }
    }
}

// =============================================================================
// VOID RESPONSE
// =============================================================================

/// Outer wrapper for void/reversal response.
#[derive(Debug, Serialize, Deserialize)]
pub struct WorldpayraftVoidResponse {
    pub creditauthresponse: WorldpayraftCardAuthResponseInner,
}

// =============================================================================
// TryFrom: RouterDataV2 → WorldpayraftVoidRequest
// =============================================================================

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayraftRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for WorldpayraftVoidRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: WorldpayraftRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = WorldpayraftAuthType::try_from(&router_data.connector_config)?;

        let amount = router_data.request.money.as_ref().ok_or_else(|| {
            error_stack::report!(errors::IntegrationError::MissingRequiredField {
                field_name: "amount",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT void requires the amount to reverse".to_string(),
                    ),
                    ..Default::default()
                },
            })
        })?;
        router_data.request.currency.ok_or_else(|| {
            error_stack::report!(errors::IntegrationError::MissingRequiredField {
                field_name: "currency",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT void requires currency to convert the amount".to_string(),
                    ),
                    ..Default::default()
                },
            })
        })?;

        let metadata = WorldpayraftConnectorMetadata::try_from(
            router_data.request.connector_feature_data.as_ref(),
        )?;
        let misc_amounts_balances = WorldpayraftReversalAmounts::new(
            amount,
            metadata.original_authorized_amount.as_ref(),
            item.connector.amount_converter,
        )?;
        let trace = metadata.trace_numbers()?;
        let (auth_num, retrieval_ref) = (&trace.authorization_number, &trace.retrieval_ref_number);
        if auth_num.trim().is_empty() {
            return Err(missing_field_err(
                "connector_feature_data.reference_trace_numbers.authorization_number",
            )());
        }
        let card_info = router_data
            .request
            .payment_method_data
            .as_ref()
            .map(card_fields_for_followup)
            .transpose()?
            .map(|card| WorldpayraftCardInfo {
                pan: Some(card.pan),
                expiration_date: Some(card.expiration_date),
            });

        let reversal_advice_reason_cd = if router_data.request.cancellation_reason.is_some() {
            WorldpayraftReversalAdviceReasonCode::CustomerCancel
        } else {
            WorldpayraftReversalAdviceReasonCode::NormalReversal
        };

        let api_transaction_id = truncate_api_transaction_id(
            &router_data
                .resource_common_data
                .connector_request_reference_id,
        );
        let local_date_time = get_local_datetime();

        Ok(Self {
            creditauth: WorldpayraftVoidInner {
                misc_amounts_balances,
                account_codes_and_data: WorldpayraftCreditAccountData {
                    from_account_selected: WorldpayraftAccountType::CreditCard,
                },
                card_info,
                terminal_data: metadata.terminal_data,
                ecommerce_data: metadata.ecommerce_data,
                authorization_type: WorldpayraftAuthorizationType::Reversal,
                reversal_advice_reason_cd,
                reference_trace_numbers: WorldpayraftCaptureTraceNumbers {
                    authorization_number: auth_num.to_string(),
                    retrieval_ref_number: retrieval_ref.to_string(),
                    // Credit authorization requests do not accept SystemTraceNumber.
                    system_trace_number: None,
                    transaction_link_id: metadata.transaction_link_id,
                },
                world_pay_merchant_id: auth.merchant_id,
                api_transaction_id,
                local_date_time,
                stp_data: auth.stp_data,
            },
        })
    }
}

// =============================================================================
// TryFrom: WorldpayraftVoidResponse → RouterDataV2
// =============================================================================

impl TryFrom<ResponseRouterData<WorldpayraftVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<WorldpayraftVoidResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let inner = &item.response.creditauthresponse;

        let status = if map_payment_status(&inner.return_code, &inner.response_code) {
            AttemptStatus::Voided
        } else {
            AttemptStatus::VoidFailed
        };

        let connector_transaction_id = item.router_data.request.connector_transaction_id.clone();
        let response = match WorldpayraftErrorResponse::from(inner).error_response_if_failed(
            item.http_code,
            Some(FlowStatus::Payment(status)),
            Some(connector_transaction_id.clone()),
        ) {
            Some(error) => Err(error),
            None => Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(connector_transaction_id),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: inner.api_transaction_id.clone(),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            }),
        };

        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}
