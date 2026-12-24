use super::*;

// =============================================================================
// SETUP MANDATE REQUEST: $0 Verification that creates the mandate
// =============================================================================

/// UMF 3.1.18: a Verification is always $0, so any other amount is refused.
pub(super) fn verification_money(
    money: Option<&Money>,
    currency: Currency,
) -> Result<Money, Report<IntegrationError>> {
    match money {
        Some(money) if money.amount() != Money::zero(money.currency()).amount() => {
            Err(error_stack::report!(IntegrationError::InvalidDataFormat {
                field_name: "amount",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "rapidconnect SetupMandate only supports a $0 Verification".to_string(),
                    ),
                    ..Default::default()
                },
            }))
        }
        Some(money) => Ok(Money::zero(money.currency())),
        None => Ok(Money::zero(currency)),
    }
}

/// Discover (staging 902 TC005) and Amex (UMF: address or postal code) Verifications need the billing address.
pub(super) fn required_verification_address(
    card_type: CardType,
    customer_info: Option<CustomerInfoGroup>,
) -> Result<Option<CustomerInfoGroup>, Report<IntegrationError>> {
    match (card_type, customer_info) {
        (CardType::Discover | CardType::Amex, None) => {
            Err(error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "billing_address.line1 and billing_address.zip",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "rapidconnect needs the billing street and postal code to set up a Discover or Amex mandate"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            }))
        }
        (_, customer_info) => Ok(customer_info),
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        RapidconnectRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for RapidconnectSetupMandateRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: RapidconnectRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        let auth = RapidconnectAuthType::try_from(&router_data.connector_config)?;
        reject_card_three_ds(
            &request.payment_method_data,
            router_data.resource_common_data.is_three_ds() || request.authentication_data.is_some(),
        )?;
        let source = PaymentSource::try_from(&request.payment_method_data)?
            .with_channel(WalletChannel::from(request.client_platform));
        let terminal = EcommerceTerminal::try_from(ChannelRequest {
            auth: &auth,
            payment_channel: request.payment_channel.as_ref(),
        })?;
        let reference = ReferenceNumber::try_from(
            router_data
                .resource_common_data
                .connector_request_reference_id
                .as_str(),
        )?;
        let money = verification_money(request.money.as_ref(), request.currency)?;
        let amount = wire_amount(&money)?;
        let customer_info = required_verification_address(
            source.card_type(),
            customer_info_group(&router_data.resource_common_data)?,
        )?;
        let customer_info = match request.enable_account_name_verification {
            Some(true) => with_name_verification(
                customer_info,
                source.card_type(),
                cardholder_name(
                    &request.payment_method_data,
                    &router_data.resource_common_data,
                )?,
            ),
            _ => customer_info,
        };
        // Every SetupMandate stores the card, so the initial CIT flags always go.
        let stored_credential = Some(StoredCredentialUse::CustomerInitiatedSetup(
            CardOnFileSchedule::from(request.mit_category.clone()),
        ));
        let profile = PaymentProfile {
            source: &source,
            stored_credential,
        };
        let stan = Stan::random().0;
        let timestamps = TransactionTimestamps::now()?;

        let gmf = GmfCreditRequest {
            xmlns: requests::GMF_NAMESPACE,
            credit_request: CreditRequest {
                common: CommonGroup {
                    payment_type: PaymentType::Credit,
                    reversal_indicator: None,
                    transaction_type: AuthorizationKind::Verification.into(),
                    local_date_time: timestamps.local,
                    transmission_date_time: timestamps.transmission,
                    stan: stan.clone(),
                    reference_number: reference.0.clone(),
                    order_number: reference.0,
                    tpp_id: auth.tpp_id.clone(),
                    terminal_id: auth.terminal_id.clone(),
                    merchant_id: terminal.merchant_id.clone(),
                    merchant_category_code: auth.merchant_record.category_code()?,
                    pos_entry_mode: source.pos_entry_mode(),
                    pos_condition_code: PosConditionCode::Ecommerce,
                    terminal_category: source.terminal_category(),
                    // E-commerce has no terminal, so UMF allows only these values for TermEntryCapablt, TermLocInd and CardCaptCap.
                    terminal_entry_capability: TerminalEntryCapability::TerminalNotUsed,
                    amount,
                    currency: money.currency(),
                    terminal_location: TerminalLocation::OffPremises,
                    card_capture_capability: CardCaptureCapability::NoCaptureCapability,
                    group_id: auth.group_id.clone(),
                    digital_wallet_indicator: source.digital_wallet_indicator(),
                    digital_wallet_program: source.digital_wallet_program(),
                    transaction_initiation: profile.transaction_initiation(),
                    refund_type: None,
                    transaction_link_id: None,
                },
                bill_payment: profile.bill_payment_group(),
                merchant_override: auth.merchant_record.group()?,
                card: source.card_group(),
                additional_amounts: Vec::new(),
                token: source.token_group()?,
                // EcommURL and CustSvcPhoneNumber are only allowed on a Verification, otherwise they return a RE008 Field Not Allowed error.
                ecommerce: EcommerceGroup {
                    transaction_indicator: Some(WireValue::Sent(source.ecommerce_indicator())),
                    customer_service_phone_number: None,
                    website_url: None,
                },
                secure_transaction: source.secure_transaction_group()?,
                brand: Option::<BrandGroup>::from(&BrandGroupInput {
                    card_type: source.card_type(),
                    authorization_kind: AuthorizationKind::Verification,
                    stored_credential,
                    network_transaction_id: None,
                    original: None,
                }),
                customer_info,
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
// SETUP MANDATE RESPONSE
// =============================================================================

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<RapidconnectSetupMandateResponse, Self>>
    for RouterDataV2<
        SetupMandate,
        PaymentFlowData,
        SetupMandateRequestData<T>,
        PaymentsResponseData,
    >
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<RapidconnectSetupMandateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let http_code = item.http_code;
        let router_data = &item.router_data;
        let reference_id = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        // 911 is Pending, since a Verification cannot be reversed (UMF 25.2).
        let failed_router_data = |mut router_data: Self, failed: FailedOutcome| {
            let status = failed.kind.status(AttemptStatus::Failure);
            router_data.resource_common_data.status = status;
            router_data.response =
                Err(failed.into_error_response(http_code, &reference_id, status));
            router_data
        };

        match gmf_message(&item.response, http_code)? {
            Err(not_answered) => Ok(failed_router_data(item.router_data, not_answered)),
            Ok(GmfMessage::Reversal(_)) => {
                Err(error_stack::report!(utils::response_deserialization_fail(
                    http_code,
                    "rapidconnect: ReversalResponse to a Verification",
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
                match approved_status(response_code, AuthorizationKind::Verification) {
                    Some(status) => {
                        let verified = approved_money(credit, http_code)?;
                        let connector_response = credit
                            .connector_response(&router_data.request.payment_method_data)
                            .change_context(utils::response_handling_fail_for_connector(
                                http_code,
                                CONNECTOR_NAME,
                            ))?;
                        Ok(Self {
                            resource_common_data: PaymentFlowData {
                                status,
                                connector_response: Some(connector_response),
                                ..router_data.resource_common_data.clone()
                            },
                            request: SetupMandateRequestData {
                                integrity_object: Some(SetupMandateIntegrityObject {
                                    amount: Some(verified.amount()),
                                    currency: verified.currency(),
                                }),
                                ..router_data.request.clone()
                            },
                            // RepeatPayment runs on the brand NTID; Rapid Connect keeps no mandate id.
                            response: Ok(PaymentsResponseData::TransactionResponse {
                                resource_id: ResponseId::ConnectorTransactionId(reference_id),
                                redirection_data: None,
                                connector_metadata: None,
                                mandate_reference: None,
                                network_txn_id: credit.network_transaction_id(),
                                network_txn_link_id: credit.network_transaction_link_id(),
                                connector_response_reference_id: None,
                                incremental_authorization_allowed: None,
                                splits: None,
                                status_code: http_code,
                                payment_account_reference: None,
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
