use super::*;

// =============================================================================
// REPEAT PAYMENT REQUEST: merchant-initiated payment on the NTID
// =============================================================================

impl TryFrom<CardType> for WalletNetwork {
    type Error = Report<IntegrationError>;

    fn try_from(card_type: CardType) -> Result<Self, Self::Error> {
        match card_type {
            CardType::Visa => Ok(Self::Visa),
            CardType::MasterCard => Ok(Self::Mastercard),
            CardType::Amex => Ok(Self::Amex),
            CardType::Discover => Ok(Self::Discover),
            CardType::Jcb => Ok(Self::Jcb),
            CardType::Diners => Err(not_supported("Wallet card network Diners".to_string())),
        }
    }
}

impl From<TokenSource> for DigitalWalletProgram {
    fn from(source: TokenSource) -> Self {
        match source {
            TokenSource::ApplePay => Self::ApplePay,
            TokenSource::GooglePay => Self::GooglePay,
        }
    }
}

/// The card brand from the network Hyperswitch sent, else from the card number.
pub(super) fn repeat_payment_card_type(
    network: Option<CardNetwork>,
    issuer: impl FnOnce() -> Result<CardIssuer, Report<IntegrationError>>,
) -> Result<CardType, Report<IntegrationError>> {
    match network {
        Some(network) => CardType::try_from(network),
        None => issuer().and_then(CardType::try_from),
    }
}

/// The stored card or decrypted wallet token a RepeatPayment charges; neither has a CVV or cryptogram.
pub(super) struct RepeatPaymentMethod<'a, T: PaymentMethodDataTypes>(&'a PaymentMethodData<T>);

impl<T: PaymentMethodDataTypes> TryFrom<RepeatPaymentMethod<'_, T>> for PaymentSource {
    type Error = Report<IntegrationError>;

    fn try_from(payment_method: RepeatPaymentMethod<'_, T>) -> Result<Self, Self::Error> {
        match payment_method.0 {
            PaymentMethodData::CardDetailsForNetworkTransactionId(card) => {
                Ok(Self::Card(CardPayment {
                    card_type: repeat_payment_card_type(card.card_network.clone(), || {
                        card.get_card_issuer()
                    })?,
                    account_number: Some(Secret::new(card.card_number.peek().to_string())),
                    expiry_date: Some(card.get_expiry_date_as_yyyymm("")),
                    cvv: None,
                }))
            }
            PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(token) => {
                let card_type = repeat_payment_card_type(token.card_network.clone(), || {
                    token.get_card_issuer()
                })?;
                let account_number = Some(Secret::new(token.decrypted_token.peek().to_string()));
                let expiry_date = Some(token.get_expiry_date_as_yyyymm(""));
                // Without the wallet it came from, the token is charged like a card.
                match token.token_source.clone() {
                    Some(source) => Ok(Self::Wallet(WalletPayment {
                        program: source.into(),
                        network: WalletNetwork::try_from(card_type)?,
                        account_number,
                        expiry_date,
                        cryptogram: None,
                        eci: token.eci.clone(),
                        channel: WalletChannel::default(),
                    })),
                    None => Ok(Self::Card(CardPayment {
                        card_type,
                        account_number,
                        expiry_date,
                        cvv: None,
                    })),
                }
            }
            _ => Err(not_supported(
                "RepeatPayment with this payment method".to_string(),
            )),
        }
    }
}

impl PaymentSource {
    /// An MIT is channel encrypted, except Mastercard wallet tokens (07).
    pub(super) fn merchant_initiated_ecommerce_indicator(
        &self,
        plan: MerchantInitiatedPlan,
    ) -> Option<EcommerceIndicator> {
        let card_type = self.card_type();
        match (card_type, plan.bill_payment(card_type), self) {
            // UMF 19.1.1: not permitted with a Visa Recurring or Installment bill payment.
            (
                CardType::Visa,
                Some(BillPaymentIndicator::Recurring | BillPaymentIndicator::Installment),
                _,
            ) => None,
            (
                _,
                _,
                Self::Wallet(WalletPayment {
                    network: WalletNetwork::Mastercard,
                    ..
                }),
            ) => Some(EcommerceIndicator::MastercardDigitalEnablement),
            _ => Some(EcommerceIndicator::ChannelEncrypted),
        }
    }

    /// UMF 19.2.7: a Mastercard payment token MIT sends UCAFCollectInd 8.
    pub(super) fn merchant_initiated_ucaf_collection(&self) -> Option<UcafCollection> {
        match self {
            Self::Wallet(WalletPayment {
                network: WalletNetwork::Mastercard,
                ..
            }) => Some(UcafCollection::MerchantInitiated),
            Self::Card(_) | Self::Wallet(_) => None,
        }
    }
}

/// UMF Additional Amount Type: every Discover-network MIT must send the original approved amount as FirstAuthAmt.
pub(super) fn discover_first_authorization_amount(
    card_type: CardType,
    original_money: Option<&Money>,
) -> Result<Vec<AdditionalAmountGroup>, Report<IntegrationError>> {
    match card_type {
        CardType::Discover | CardType::Diners | CardType::Jcb => {
            let money = original_money.ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingRequiredField {
                    field_name: "recurring_mandate_payment_data.original_payment_authorized_amount",
                    context: error_context(
                        "UMF: a Discover merchant-initiated payment must send the original approved amount as FirstAuthAmt",
                    ),
                })
            })?;
            Ok(vec![AdditionalAmountGroup {
                amount: wire_amount(money)?,
                currency: money.currency(),
                amount_type: AdditionalAmountType::FirstAuthAmt,
            }])
        }
        CardType::Visa | CardType::MasterCard | CardType::Amex => Ok(Vec::new()),
    }
}

/// Rapid Connect charges an MIT on the brand NTID; it keeps no mandate of its own.
pub(super) fn network_mandate(
    reference: &MandateReferenceId,
) -> Result<&NetworkMandateIdRef, Report<IntegrationError>> {
    match reference {
        MandateReferenceId::NetworkMandateId(network) => Ok(network),
        MandateReferenceId::ConnectorMandateId(_) | MandateReferenceId::NetworkTokenWithNTI(_) => {
            Err(not_supported(
                "RepeatPayment without a network transaction id".to_string(),
            ))
        }
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        RapidconnectRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for RapidconnectRepeatPaymentRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: RapidconnectRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        let auth = RapidconnectAuthType::try_from(&router_data.connector_config)?;
        let source = PaymentSource::try_from(RepeatPaymentMethod(&request.payment_method_data))?;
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
        let mandate = network_mandate(&request.mandate_reference)?;
        let card_type = source.card_type();
        // Manual capture sends an Authorization, automatic a Sale.
        let authorization_kind = AuthorizationKind::try_from(request.capture_method)?;
        let plan = MerchantInitiatedPlan::try_from(request.mit_category.clone())?;
        let stored_credential = Some(StoredCredentialUse::MerchantInitiated(plan));
        let profile = PaymentProfile {
            source: &source,
            stored_credential,
        };
        let amount = wire_amount(&request.money)?;
        let stan = Stan::random().0;
        let timestamps = TransactionTimestamps::now()?;

        let gmf = GmfCreditRequest {
            xmlns: requests::GMF_NAMESPACE,
            credit_request: CreditRequest {
                common: CommonGroup {
                    payment_type: PaymentType::Credit,
                    reversal_indicator: None,
                    transaction_type: authorization_kind.into(),
                    local_date_time: timestamps.local,
                    transmission_date_time: timestamps.transmission,
                    stan: stan.clone(),
                    reference_number: reference.0.clone(),
                    order_number: reference.0.clone(),
                    tpp_id: auth.tpp_id.clone(),
                    terminal_id: auth.terminal_id.clone(),
                    merchant_id: terminal.merchant_id.clone(),
                    merchant_category_code: auth.merchant_record.category_code()?,
                    pos_entry_mode: profile.pos_entry_mode(),
                    pos_condition_code: profile.pos_condition_code(),
                    terminal_category: profile.terminal_category(),
                    // E-commerce has no terminal, so UMF allows only these values for TermEntryCapablt, TermLocInd and CardCaptCap.
                    terminal_entry_capability: TerminalEntryCapability::TerminalNotUsed,
                    amount,
                    currency: request.money.currency(),
                    terminal_location: TerminalLocation::OffPremises,
                    card_capture_capability: CardCaptureCapability::NoCaptureCapability,
                    group_id: auth.group_id.clone(),
                    digital_wallet_indicator: profile.digital_wallet_indicator(),
                    // Every wallet MIT names its wallet.
                    digital_wallet_program: source.digital_wallet_program(),
                    transaction_initiation: profile.transaction_initiation(),
                    refund_type: None,
                    // UMF 3.1.69: the Mastercard TxnLinkID of the customer-initiated payment.
                    transaction_link_id: mandate.transaction_link_id.clone(),
                },
                bill_payment: profile.bill_payment_group(),
                merchant_override: auth.merchant_record.group()?,
                card: source.card_group(),
                additional_amounts: discover_first_authorization_amount(
                    card_type,
                    request
                        .recurring_mandate_payment_data
                        .as_ref()
                        .and_then(|data| data.original_payment_authorized_money.as_ref()),
                )?,
                token: None,
                ecommerce: EcommerceGroup {
                    transaction_indicator: source
                        .merchant_initiated_ecommerce_indicator(plan)
                        .map(WireValue::Sent),
                    customer_service_phone_number: auth
                        .merchant_record
                        .customer_service_phone_number()?,
                    website_url: Some(website_url(terminal.website_url, card_type)?),
                },
                secure_transaction: source.merchant_initiated_ucaf_collection().map(|ucaf| {
                    SecureTransactionGroup {
                        ucaf_collection: Some(WireValue::Sent(ucaf)),
                        ..Default::default()
                    }
                }),
                brand: Option::<BrandGroup>::from(&BrandGroupInput {
                    card_type,
                    authorization_kind,
                    stored_credential,
                    network_transaction_id: Some(mandate.network_transaction_id.clone()),
                    original: None,
                }),
                customer_info: customer_info_group(&router_data.resource_common_data)?,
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
// REPEAT PAYMENT RESPONSE: like Authorize, so Capture and Void can follow it
// =============================================================================

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<RapidconnectRepeatPaymentResponse, Self>>
    for RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<RapidconnectRepeatPaymentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let http_code = item.http_code;
        let router_data = &item.router_data;
        let request = &router_data.request;
        let reference_id = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();
        let handling_failed =
            utils::response_handling_fail_for_connector(http_code, CONNECTOR_NAME);
        let request_failed =
            |error: Report<IntegrationError>| error.change_context(handling_failed.clone());
        let authorization_kind =
            AuthorizationKind::try_from(request.capture_method).map_err(request_failed)?;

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
                    "rapidconnect: ReversalResponse to a RepeatPayment",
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
                match approved_status(response_code, authorization_kind) {
                    Some(status) => {
                        let source = PaymentSource::try_from(RepeatPaymentMethod(
                            &request.payment_method_data,
                        ))
                        .map_err(request_failed)?;
                        let plan = MerchantInitiatedPlan::try_from(request.mit_category.clone())
                            .map_err(request_failed)?;
                        let mandate =
                            network_mandate(&request.mandate_reference).map_err(request_failed)?;
                        let metadata = credit.authorization_metadata(
                            response_code,
                            SentAuthorizationValues {
                                ecomm_txn_ind: source.merchant_initiated_ecommerce_indicator(plan),
                                ucaf_collection: source.merchant_initiated_ucaf_collection(),
                                wallet_channel: None,
                            },
                            http_code,
                        )?;
                        let metadata = serde_json::to_value(metadata)
                            .change_context(handling_failed.clone())?;
                        let connector_response = credit
                            .connector_response(&request.payment_method_data)
                            .change_context(handling_failed)?;
                        let approved = approved_money(credit, http_code)?;
                        let (captured_money, capturable_money) = match authorization_kind {
                            AuthorizationKind::Sale => (Some(approved.clone()), None),
                            AuthorizationKind::Authorization => (None, Some(approved.clone())),
                            AuthorizationKind::Verification => (None, None),
                        };
                        Ok(Self {
                            resource_common_data: PaymentFlowData {
                                status,
                                captured_money,
                                capturable_money,
                                connector_response: Some(connector_response),
                                ..router_data.resource_common_data.clone()
                            },
                            request: RepeatPaymentData {
                                integrity_object: Some(RepeatPaymentIntegrityObject {
                                    amount: approved.amount(),
                                    currency: approved.currency(),
                                    mandate_reference: mandate.network_transaction_id.clone(),
                                }),
                                ..request.clone()
                            },
                            response: Ok(PaymentsResponseData::TransactionResponse {
                                resource_id: ResponseId::ConnectorTransactionId(reference_id),
                                redirection_data: None,
                                connector_metadata: Some(metadata),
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
