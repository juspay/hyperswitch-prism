use super::*;

// =============================================================================
// REFUND — POST {base}/refunds
// =============================================================================

#[derive(Debug, Clone, Serialize)]
pub struct PeachpaymentsV2RefundRequest {
    pub payment_id: String,
    pub merchant_id: String,
    pub amount: MinorUnit,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

fn unsupported_refund(message: impl Into<String>) -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::NotSupported {
        message: message.into(),
        connector: "peachpayments_v2",
        context: IntegrationErrorContext {
            additional_context: Some(
                "Refund support depends on the original payment rail and whether the refund is \
                 full or partial; bank transfers are unsupported and Masterpass / Scan to Pay \
                 allows full refunds only"
                    .to_string(),
            ),
            ..Default::default()
        },
    })
}

fn validate_refund_payment_method(
    router_data: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
) -> Result<(), error_stack::Report<IntegrationError>> {
    let request = &router_data.request;
    let is_partial = request.refund_money.amount() < request.payment_money.amount();

    // With no full payload, broad metadata is the only rail information left:
    // retain the metadata-less Card/PayLater/full-wallet paths. Explicit payload
    // variants are checked independently below so unsupported carriers stay rejected.
    match router_data.resource_common_data.payment_method {
        None | Some(PaymentMethodCategory::PayLater) | Some(PaymentMethodCategory::Card) => {}
        Some(PaymentMethodCategory::Wallet) if !is_partial => {}
        Some(PaymentMethodCategory::Wallet) => {
            return Err(unsupported_refund(
                "Masterpass / Scan to Pay supports full refunds only",
            ));
        }
        Some(PaymentMethodCategory::BankTransfer) => {
            return Err(unsupported_refund(
                "PeachEFT and other bank-transfer refunds are not supported by PeachpaymentsV2",
            ));
        }
        Some(_) => {
            return Err(unsupported_refund(
                "The selected payment method is not supported for PeachpaymentsV2 refunds",
            ));
        }
    }

    match &request.payment_method_data {
        Some(PaymentMethodData::Card(_)) => Ok(()),
        Some(PaymentMethodData::BankTransfer(_)) => Err(unsupported_refund(
            "PeachEFT and other bank-transfer refunds are not supported by PeachpaymentsV2",
        )),
        Some(PaymentMethodData::Wallet(WalletData::Masterpass {})) if is_partial => Err(
            unsupported_refund("Masterpass / Scan to Pay supports full refunds only"),
        ),
        Some(PaymentMethodData::Wallet(WalletData::Masterpass {})) => Ok(()),
        Some(PaymentMethodData::Wallet(_)) => Err(unsupported_refund(
            "Only the Masterpass / Scan to Pay wallet rail is supported for refunds",
        )),
        Some(PaymentMethodData::PayLater(
            PayLaterData::FloatRedirect {}
            | PayLaterData::PayflexRedirect {}
            | PayLaterData::HappyPayRedirect {}
            | PayLaterData::PayjustnowRedirect {},
        ))
        | None => Ok(()),
        Some(_) => Err(unsupported_refund(
            "The selected payment method is not supported for PeachpaymentsV2 refunds",
        )),
    }
}

impl PeachpaymentsV2RefundRequest {
    fn from_router_data(
        router_data: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        converter: &'static (dyn common_utils::types::AmountConvertor<Output = MinorUnit> + Sync),
    ) -> Result<Self, error_stack::Report<IntegrationError>> {
        let request = &router_data.request;
        let payment_id = &request.connector_transaction_id;
        if payment_id.trim().is_empty() {
            return Err(error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "connector_transaction_id",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Pass the original Peach payment_id returned by Authorize as connector_transaction_id"
                            .to_string(),
                    ),
                    additional_context: Some(
                        "PeachpaymentsV2 Refund cannot use a merchant reference or downstream processor ID in place of payment_id"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            }));
        }
        validate_refund_payment_method(router_data)?;

        let amount = domain_types::utils::convert_amount(converter, &request.refund_money)?;
        let payment_amount =
            domain_types::utils::convert_amount(converter, &request.payment_money)?;
        if amount.get_amount_as_i64() < 100 {
            return Err(error_stack::report!(IntegrationError::InvalidDataFormat {
                field_name: "refund_amount",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Supply at least 100 in the currency's minor unit".to_string(),
                    ),
                    additional_context: Some(
                        "Peach Payments sets minimum 100 when RefundRequest.amount is supplied"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            }));
        }
        if amount > payment_amount {
            return Err(error_stack::report!(IntegrationError::InvalidDataFormat {
                field_name: "refund_amount",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Use refund_amount no greater than payment_amount".to_string(),
                    ),
                    additional_context: Some(
                        "A Peach refund cannot exceed the original payment amount".to_string(),
                    ),
                    ..Default::default()
                },
            }));
        }

        if request
            .reason
            .as_ref()
            .is_some_and(|reason| reason.chars().count() > 255)
        {
            return Err(error_stack::report!(IntegrationError::InvalidDataFormat {
                field_name: "reason",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Provide a refund reason of at most 255 characters".to_string(),
                    ),
                    additional_context: Some(
                        "PeachpaymentsV2 rejects over-length reasons instead of truncating them"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            }));
        }

        let auth = PeachpaymentsV2AuthType::try_from(&router_data.connector_config)?;
        let merchant_id = auth.merchant_id.expose();
        if merchant_id.trim().is_empty() {
            return Err(error_stack::report!(
                IntegrationError::MissingRequiredField {
                    field_name: "merchant_id",
                    context: IntegrationErrorContext {
                        suggested_action: Some(
                            "Configure a nonblank merchant_id for PeachpaymentsV2".to_string(),
                        ),
                        additional_context: Some(
                            "Peach Refund requires merchant_id in the request body".to_string(),
                        ),
                        ..Default::default()
                    },
                }
            ));
        }

        // `refund_id` and `profile_id` deliberately do not exist on this DTO.
        // `refund_type` is also omitted: current UCS refund requests carry no
        // typed instant/scheduled field, so a positional metadata convention
        // would be unsafe to invent.
        Ok(Self {
            payment_id: payment_id.clone(),
            merchant_id,
            amount,
            reason: request.reason.clone(),
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PeachpaymentsV2RouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for PeachpaymentsV2RefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: PeachpaymentsV2RouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::from_router_data(&item.router_data, item.connector.amount_converter)
    }
}

impl TryFrom<ResponseRouterData<PeachpaymentsV2RefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PeachpaymentsV2RefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let response_snapshot = PeachpaymentsV2RefundResponseSnapshot::from(&response);
        let refund_id = required_refund_response_id(
            "refund_id",
            &response_snapshot.refund_id,
            item.http_code,
        )?;
        let payment_id = required_refund_response_id(
            "payment_id",
            &response_snapshot.payment_id,
            item.http_code,
        )?;
        let refund_status = RefundStatus::from(response_snapshot.status);
        let (error_code, error_message) = refund_error_details(&response);
        let connector_metadata = serde_json::to_value(&response_snapshot).change_context(
            crate::utils::response_handling_fail(
                item.http_code,
                "peachpayments_v2: failed to serialize refund response metadata",
            ),
        )?;
        let typed_connector_response = crate::connectors::macros::serialize_typed_connector_payload(
            &response,
            "typed_connector_response",
        );
        let integrity_object = Some(RefundIntegrityObject {
            refund_amount: response_snapshot.amount,
            currency: response_snapshot.currency,
        });
        let raw_connector_status = Some(RawConnectorStatus {
            code: error_code.clone(),
            message: error_message.clone(),
            reason: None,
        });
        let router_data = item.router_data;

        let response_data = if refund_status == RefundStatus::Failure {
            Err(ErrorResponse {
                status_code: item.http_code,
                code: error_code.unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                message: error_message
                    .clone()
                    .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                reason: error_message,
                attempt_status: Some(FlowStatus::Refund(RefundStatus::Failure)),
                connector_transaction_id: Some(payment_id),
                typed_connector_response,
                ..Default::default()
            })
        } else {
            Ok(RefundsResponseData {
                connector_refund_id: refund_id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            })
        };

        Ok(Self {
            response: response_data,
            request: RefundsData {
                integrity_object,
                refund_connector_metadata: Some(Secret::new(connector_metadata)),
                ..router_data.request
            },
            resource_common_data: RefundFlowData {
                status: refund_status,
                raw_connector_status,
                ..router_data.resource_common_data
            },
            ..router_data
        })
    }
}
