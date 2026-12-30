use super::*;

pub type RapidconnectSetupMandateRequest = RapidconnectRequest<GmfCreditRequest>;
pub type RapidconnectSetupMandateResponse = DatawireResponse;

// =============================================================================
// SETUP MANDATE REQUEST: $0 Verification that creates the mandate
// =============================================================================

pub(super) const CARDHOLDER_NAME_PART: FieldFormat = FieldFormat {
    field_name: "cardholder name",
    length: 1..=35,
    allowed: AllowedCharacters::Any,
    rule: "at most 35 characters for each of the first, middle and last names",
};

/// Cardholder name split on spaces: first word, last word, and the words between as the middle name.
pub(in crate::connectors::rapidconnect) struct CardholderName {
    pub(in crate::connectors::rapidconnect) first: Secret<String>,
    pub(in crate::connectors::rapidconnect) middle: Option<Secret<String>>,
    pub(in crate::connectors::rapidconnect) last: Secret<String>,
}

impl CardholderName {
    /// Two words: first and last; more: the words between are the middle name; one word: None (UMF 20.1.3).
    pub(in crate::connectors::rapidconnect) fn split(
        full_name: &str,
    ) -> Result<Option<Self>, Report<IntegrationError>> {
        let words: Vec<&str> = full_name.split_whitespace().collect();
        let part =
            |words: &[&str]| CARDHOLDER_NAME_PART.checked_secret(Secret::new(words.join(" ")));
        match words.as_slice() {
            [first, middle @ .., last] => Ok(Some(Self {
                first: part(&[first])?,
                middle: (!middle.is_empty()).then(|| part(middle)).transpose()?,
                last: part(&[last])?,
            })),
            _ => Ok(None),
        }
    }
}

/// Name matching: card holder name, else the billing first and last name.
pub(super) fn cardholder_name<T: PaymentMethodDataTypes>(
    payment_method: &PaymentMethodData<T>,
    flow_data: &PaymentFlowData,
) -> Result<Option<CardholderName>, Report<IntegrationError>> {
    let card_holder_name = match payment_method {
        PaymentMethodData::Card(card) => card.get_optional_cardholder_name(),
        PaymentMethodData::CardWithNoCvc(card) => card.card_holder_name.clone(),
        PaymentMethodData::Wallet(_)
        | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
        | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
        | PaymentMethodData::WalletProxy(_)
        | PaymentMethodData::CardRedirect(_)
        | PaymentMethodData::PayLater(_)
        | PaymentMethodData::BankRedirect(_)
        | PaymentMethodData::BankDebit(_)
        | PaymentMethodData::BankTransfer(_)
        | PaymentMethodData::Crypto(_)
        | PaymentMethodData::MandatePayment
        | PaymentMethodData::Reward
        | PaymentMethodData::RealTimePayment(_)
        | PaymentMethodData::Upi(_)
        | PaymentMethodData::Voucher(_)
        | PaymentMethodData::GiftCard(_)
        | PaymentMethodData::PaymentMethodToken(_)
        | PaymentMethodData::OpenBanking(_)
        | PaymentMethodData::NetworkToken(_)
        | PaymentMethodData::MobilePayment(_) => None,
    };
    card_holder_name
        .or_else(|| flow_data.get_optional_billing_full_name())
        .map_or(Ok(None), |name| CardholderName::split(name.peek()))
}

/// UMF 20.1.3-20.1.8: Visa and Mastercard match names only on a Verification that carries AVS.
pub(in crate::connectors::rapidconnect) fn with_name_verification(
    customer_info: Option<CustomerInfoGroup>,
    card_type: CardType,
    name: Option<CardholderName>,
) -> Option<CustomerInfoGroup> {
    match (customer_info, card_type, name) {
        (Some(info), CardType::Visa | CardType::MasterCard, Some(name)) => {
            Some(CustomerInfoGroup {
                first_name: Some(name.first),
                middle_name: name.middle,
                last_name: Some(name.last),
                ..info
            })
        }
        (customer_info, _, _) => customer_info,
    }
}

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
        // A $0 Verification always stores the credential.
        let stored_credential = StoredCredentialUse::customer_initiated(
            request.is_stored_credential,
            true,
            request.mit_category.clone(),
        );
        let source = PaymentSource::try_from(&request.payment_method_data)?
            .with_channel(WalletChannel::from(request.client_platform))
            .for_stored_credential(stored_credential)?;
        let terminal = EcommerceTerminal::try_from(ChannelRequest {
            auth: &auth,
            payment_channel: request.payment_channel.as_ref(),
        })?;
        let reference = ReferenceNumber::from_str(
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
            Some(false) | None => customer_info,
        };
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
                    pos_entry_mode: profile.pos_entry_mode(),
                    pos_condition_code: PosConditionCode::Ecommerce,
                    terminal_category: profile.terminal_category(),
                    // E-commerce has no terminal, so UMF allows only these values for TermEntryCapablt, TermLocInd and CardCaptCap.
                    terminal_entry_capability: TerminalEntryCapability::TerminalNotUsed,
                    amount,
                    currency: money.currency(),
                    terminal_location: TerminalLocation::OffPremises,
                    card_capture_capability: CardCaptureCapability::NoCaptureCapability,
                    group_id: auth.group_id.clone(),
                    digital_wallet_indicator: profile.digital_wallet_indicator(),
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
                // UMF 32.1: EcommURL and CustSvcPhoneNumber are not allowed on a Verification; EcommURL returns RE008.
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

        match approved_message(&item.response, http_code, ExpectedMessage::Credit, |code| {
            approved_status(code, AuthorizationKind::Verification)
        })? {
            Err(failed) => Ok(failed_router_data(item.router_data, failed)),
            Ok(Approved {
                message: credit,
                status,
                ..
            }) => {
                let verified = approved_money(credit, http_code)?;
                let connector_response = credit
                    .connector_response(&router_data.request.payment_method_data)
                    .change_context(utils::response_handling_fail_for_connector(
                        http_code,
                        CONNECTOR_NAME,
                    ))?;
                let mut router_data = item.router_data;
                let common = &mut router_data.resource_common_data;
                common.status = status;
                common.connector_response = Some(connector_response);
                router_data.request.integrity_object = Some(SetupMandateIntegrityObject {
                    amount: Some(verified.amount()),
                    currency: verified.currency(),
                });
                // RepeatPayment runs on the brand NTID; Rapid Connect keeps no mandate id.
                router_data.response = Ok(PaymentsResponseData::TransactionResponse {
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
                });
                Ok(router_data)
            }
        }
    }
}
