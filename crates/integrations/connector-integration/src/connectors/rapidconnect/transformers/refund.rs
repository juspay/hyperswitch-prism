use super::*;

// =============================================================================
// REFUND REQUEST: standalone online credit
// =============================================================================

impl PaymentSource {
    pub(super) fn is_amex_wallet(&self) -> bool {
        matches!(
            self,
            Self::Wallet(WalletPayment {
                network: WalletNetwork::Amex,
                ..
            })
        )
    }

    /// An Amex wallet refund has no Token Block A, which POS 08 requires (staging RE0792), so it goes as keyed.
    pub(super) fn refund_pos_entry_mode(&self) -> PosEntryMode {
        match self.is_amex_wallet() {
            true => PosEntryMode::ManualKeyEntry,
            false => self.pos_entry_mode(),
        }
    }

    /// UMF 19.1.1: EcommTxnInd 05 needs POS 08, so the keyed Amex wallet refund sends 03.
    pub(super) fn refund_ecommerce_indicator(
        &self,
        metadata: &RapidconnectAuthMetadata,
    ) -> Option<WireValue<EcommerceIndicator>> {
        match self.is_amex_wallet() {
            true => Some(WireValue::Sent(EcommerceIndicator::ChannelEncrypted)),
            false => metadata.follow_up_ecommerce_indicator(),
        }
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        RapidconnectRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for RapidconnectRefundRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: RapidconnectRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        let auth = RapidconnectAuthType::try_from(&router_data.connector_config)?;
        let terminal = EcommerceTerminal::try_from(ChannelRequest {
            auth: &auth,
            payment_channel: None,
        })?;
        // RefNum and OrderNum are the refund's own reference id.
        let reference = ReferenceNumber::try_from(
            router_data
                .resource_common_data
                .connector_request_reference_id
                .as_str(),
        )?;
        let metadata = RapidconnectAuthMetadata::try_from(
            router_data
                .resource_common_data
                .connector_feature_data
                .as_ref(),
        )?;
        // A Rapid Connect Refund is a standalone credit, so it needs the card.
        let payment_method = request.payment_method_data.as_ref().ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "payment_method",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "rapidconnect needs the card number to capture, void or refund a payment"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })
        })?;
        // The Authorize's wallet channel decides POS entry mode and terminal category, as on Capture and Void.
        let source = PaymentSource::try_from(payment_method)?
            .with_channel(metadata.wallet_channel.unwrap_or_default());
        let account_number = source.required_account_number()?;
        // UMF 3.2.2: keyed transactions carry the expiry.
        let expiry_date = source.expiry_date().cloned().ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "payment_method card expiry",
                context: error_context("UMF 3.2.2: a keyed Refund must carry the card expiry"),
            })
        })?;
        let amount = wire_amount(&request.refund_money)?;
        let stan = Stan::random().0;
        let timestamps = TransactionTimestamps::now()?;

        let gmf = GmfCreditRequest {
            xmlns: requests::GMF_NAMESPACE,
            credit_request: CreditRequest {
                common: CommonGroup {
                    payment_type: PaymentType::Credit,
                    reversal_indicator: None,
                    transaction_type: TransactionType::Refund,
                    local_date_time: timestamps.local,
                    transmission_date_time: timestamps.transmission,
                    stan: stan.clone(),
                    reference_number: reference.0.clone(),
                    order_number: reference.0,
                    tpp_id: auth.tpp_id.clone(),
                    terminal_id: auth.terminal_id.clone(),
                    merchant_id: terminal.merchant_id.clone(),
                    merchant_category_code: auth.merchant_record.category_code()?,
                    pos_entry_mode: source.refund_pos_entry_mode(),
                    pos_condition_code: PosConditionCode::Ecommerce,
                    terminal_category: source.terminal_category(),
                    // E-commerce has no terminal, so UMF allows only these values for TermEntryCapablt, TermLocInd and CardCaptCap.
                    terminal_entry_capability: TerminalEntryCapability::TerminalNotUsed,
                    amount,
                    currency: request.refund_money.currency(),
                    terminal_location: TerminalLocation::OffPremises,
                    card_capture_capability: CardCaptureCapability::NoCaptureCapability,
                    group_id: auth.group_id.clone(),
                    // UMF 3.1.35 / 3.1.36: the wallet fields repeat on Refunds.
                    digital_wallet_indicator: source.digital_wallet_indicator(),
                    digital_wallet_program: source.digital_wallet_program(),
                    // Staging: TranInit on a Refund is RE3029.
                    transaction_initiation: None,
                    refund_type: Some(RefundType::Online),
                    transaction_link_id: None,
                },
                // UMF 4.1.x: merchant name and address must be present in refunds.
                bill_payment: None,
                merchant_override: auth.merchant_record.group()?,
                card: CardGroup {
                    account_number: Some(account_number),
                    expiry_date: Some(expiry_date),
                    card_type: source.card_type(),
                    avs_result: None,
                    cvv_indicator: None,
                    cvv: None,
                    cvv_result: None,
                },
                additional_amounts: Vec::new(),
                token: None,
                ecommerce: EcommerceGroup {
                    transaction_indicator: source.refund_ecommerce_indicator(&metadata),
                    customer_service_phone_number: auth
                        .merchant_record
                        .customer_service_phone_number()?,
                    website_url: Some(website_url(terminal.website_url, source.card_type())?),
                },
                secure_transaction: None,
                brand: None,
                customer_info: None,
                original_authorization: None,
            },
        };

        Ok(Self {
            xml: datawire_envelope(&auth, &terminal, &stan, &gmf)?,
            gmf,
        })
    }
}

// =============================================================================
// REFUND RESPONSE
// =============================================================================

/// Refund status for an approved response code; any other code is a failed or unknown outcome.
pub(super) fn approved_refund_status(response_code: &ResponseCode) -> Option<RefundStatus> {
    match response_code {
        ResponseCode::Approved | ResponseCode::ApprovedVip => Some(RefundStatus::Success),
        // A refund is never partially approved; Prism has no partial refund status.
        ResponseCode::PartiallyApproved
        | ResponseCode::IssuerTimedOut
        | ResponseCode::Unrecognized(_) => None,
    }
}

impl TryFrom<ResponseRouterData<RapidconnectRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<RapidconnectRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let http_code = item.http_code;
        let router_data = &item.router_data;
        let reference_id = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        // 911 and Datawire timeouts leave the refund Pending (UMF 25.2).
        let failed_router_data = |mut router_data: Self, failed: FailedOutcome| {
            let refund_status = failed.kind.refund_status();
            router_data.resource_common_data.status = refund_status;
            router_data.response = Err(failed.into_flow_error_response(
                http_code,
                &reference_id,
                FlowStatus::Refund(refund_status),
            ));
            router_data
        };

        match gmf_message(&item.response, http_code)? {
            Err(not_answered) => Ok(failed_router_data(item.router_data, not_answered)),
            Ok(GmfMessage::Reversal(_)) => {
                Err(error_stack::report!(utils::response_deserialization_fail(
                    http_code,
                    "rapidconnect: ReversalResponse to a Refund",
                )))
            }
            Ok(GmfMessage::Reject(reject)) => Ok(failed_router_data(
                item.router_data,
                declined(
                    FailureKind::Failed,
                    reject.response.as_ref(),
                    None,
                    "RejectResponse without RespGrp",
                ),
            )),
            Ok(GmfMessage::Credit(credit)) => {
                let response_code = credit
                    .response
                    .as_ref()
                    .and_then(|group| group.response_code.as_ref())
                    .ok_or_else(|| {
                        error_stack::report!(utils::response_deserialization_fail(
                            http_code,
                            "rapidconnect: CreditResponse without RespGrp/RespCode",
                        ))
                    })?;
                match approved_refund_status(response_code) {
                    Some(refund_status) => {
                        let refunded = approved_money(credit, http_code)?;
                        Ok(Self {
                            resource_common_data: RefundFlowData {
                                status: refund_status,
                                ..router_data.resource_common_data.clone()
                            },
                            request: RefundsData {
                                integrity_object: Some(RefundIntegrityObject {
                                    refund_amount: refunded.amount(),
                                    currency: refunded.currency(),
                                }),
                                ..router_data.request.clone()
                            },
                            response: Ok(RefundsResponseData {
                                connector_refund_id: reference_id,
                                refund_status,
                                status_code: http_code,
                                acquirer_reference_number: None,
                            }),
                            ..item.router_data
                        })
                    }
                    None => Ok(failed_router_data(
                        item.router_data,
                        declined(
                            failure_kind(response_code),
                            credit.response.as_ref(),
                            credit.merchant_advice_code(),
                            "CreditResponse without RespGrp",
                        ),
                    )),
                }
            }
        }
    }
}
