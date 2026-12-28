use super::*;

pub type RapidconnectRefundRequest = RapidconnectRequest<GmfCreditRequest>;
pub type RapidconnectRefundResponse = DatawireResponse;

// =============================================================================
// REFUND REQUEST: standalone online credit
// =============================================================================

/// Who started the refunded payment.
#[derive(Debug, Clone, Copy)]
pub(super) enum RefundOrigin {
    CustomerInitiated,
    MerchantInitiated,
}

impl RefundOrigin {
    /// An MIT refund carries an NTID card or wallet token, or its original_authorization_data says off-session.
    pub(super) fn new(
        payment_method: Option<&PaymentMethodData<DefaultPCIHolder>>,
        original: Option<StoredCredentialUse>,
    ) -> Self {
        match (
            payment_method.map(Self::from),
            original.and_then(StoredCredentialUse::merchant_initiated_plan),
        ) {
            (Some(Self::MerchantInitiated), _) | (_, Some(_)) => Self::MerchantInitiated,
            (Some(Self::CustomerInitiated) | None, None) => Self::CustomerInitiated,
        }
    }

    /// A refund of a stored-credential payment goes as a COF refund; others stay keyed (D46).
    pub(super) fn card_on_file_refund(
        self,
        original: Option<StoredCredentialUse>,
    ) -> Option<StoredCredentialUse> {
        match (self, original) {
            (Self::MerchantInitiated, _) | (Self::CustomerInitiated, Some(_)) => {
                Some(CARD_ON_FILE_REFUND)
            }
            (Self::CustomerInitiated, None) => None,
        }
    }
}

/// Every cert COF refund is a merchant-initiated, unscheduled, subsequent use (UMF 15.1.17: M101 on refunds).
const CARD_ON_FILE_REFUND: StoredCredentialUse =
    StoredCredentialUse::MerchantInitiated(MerchantInitiatedPlan::Unscheduled);

impl From<&PaymentMethodData<DefaultPCIHolder>> for RefundOrigin {
    fn from(payment_method: &PaymentMethodData<DefaultPCIHolder>) -> Self {
        match payment_method {
            PaymentMethodData::CardDetailsForNetworkTransactionId(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_) => {
                Self::MerchantInitiated
            }
            PaymentMethodData::Card(_)
            | PaymentMethodData::CardWithNoCvc(_)
            | PaymentMethodData::WalletProxy(_)
            | PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::Wallet(_)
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
            | PaymentMethodData::MobilePayment(_) => Self::CustomerInitiated,
        }
    }
}

impl PaymentSource {
    /// UMF 3.1.16 (lines 3051-3058): 00, since a refund has no Secure Transaction or Tokenization Group for Visa/MC 07.
    /// UMF 3.1.36 (lines 3762-3767): a Discover in-app refund repeats DigWltProgType, and with it TermCatCode must be 09.
    pub(super) fn refund_terminal_category(&self) -> TerminalCategory {
        match self {
            Self::Wallet(WalletPayment {
                network: WalletNetwork::Discover,
                channel: WalletChannel::InApp,
                ..
            }) => TerminalCategory::MobilePos,
            Self::Wallet(_) | Self::Card(_) => TerminalCategory::Unspecified,
        }
    }

    /// UMF 3.1.35: DigWltInd repeats the original's value, and an MIT sent none.
    pub(super) fn refund_digital_wallet_indicator(
        &self,
        origin: RefundOrigin,
    ) -> Option<DigitalWalletIndicator> {
        match origin {
            RefundOrigin::MerchantInitiated => None,
            RefundOrigin::CustomerInitiated => self.digital_wallet_indicator(),
        }
    }

    pub(super) fn is_amex_wallet(&self) -> bool {
        matches!(
            self,
            Self::Wallet(WalletPayment {
                network: WalletNetwork::Amex,
                ..
            })
        )
    }

    /// UMF 3.1.14: a COF refund is POS 10; an Amex wallet refund has no Token Block A for POS 08 (staging RE0792), so it goes keyed.
    pub(super) fn refund_pos_entry_mode(
        &self,
        card_on_file: Option<StoredCredentialUse>,
    ) -> PosEntryMode {
        match (card_on_file, self.is_amex_wallet()) {
            (Some(_), _) => PosEntryMode::CredentialOnFile,
            (None, true) => PosEntryMode::ManualKeyEntry,
            (None, false) => self.pos_entry_mode(),
        }
    }

    /// Only the COF fields the cert COF refunds name; no ACI, network ids, FinAuthInd or bill payment data.
    pub(super) fn refund_brand_group(
        &self,
        card_on_file: Option<StoredCredentialUse>,
    ) -> Option<BrandGroup> {
        card_on_file.map(|usage| match self.card_type() {
            CardType::Visa => BrandGroup::Visa(VisaGroup {
                auth_indicator: Some(VisaAuthIndicator::CardOnFile),
                stored_credential: Some(usage.stored_credential()),
                card_on_file_schedule: Some(usage.schedule()),
                ..Default::default()
            }),
            CardType::MasterCard => BrandGroup::Mastercard(MastercardGroup {
                auth_indicator: Some(MastercardAuthIndicator::CardOnFile),
                stored_credential: Some(usage.stored_credential()),
                card_on_file_schedule: Some(usage.schedule()),
                cit_mit_framework: Some(usage.mastercard_framework()),
                ..Default::default()
            }),
            CardType::Amex => BrandGroup::Amex(AmexGroup {
                auth_indicator: Some(AmexAuthIndicator::CardOnFile),
                stored_credential: Some(usage.stored_credential()),
                ..Default::default()
            }),
            CardType::Discover | CardType::Diners | CardType::Jcb => {
                BrandGroup::Discover(DiscoverGroup {
                    auth_indicator: Some(DiscoverAuthIndicator::CardOnFile),
                    stored_credential: Some(usage.stored_credential()),
                    card_on_file_schedule: Some(usage.schedule()),
                    ..Default::default()
                })
            }
        })
    }

    /// UMF 19.1.1: EcommTxnInd 05 needs POS 08, so the keyed Amex wallet refund sends 03.
    /// A refund has no bill payment indicator, so it needs one even after a Visa recurring MIT sent none (cert 100130630010: 03).
    pub(super) fn refund_ecommerce_indicator(
        &self,
        metadata: &RapidconnectAuthMetadata,
    ) -> Option<WireValue<EcommerceIndicator>> {
        let channel_encrypted = WireValue::Sent(EcommerceIndicator::ChannelEncrypted);
        match self.is_amex_wallet() {
            true => Some(channel_encrypted),
            false => metadata
                .follow_up_ecommerce_indicator()
                .or(Some(channel_encrypted)),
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
        // A Refund is a standalone credit, so it needs the card; after an NTID MIT that is the MIT's card or token.
        let payment_method = request.payment_method_data.as_ref();
        let original = OriginalPayment::from(request).stored_credential_use()?;
        let source = PaymentSource::try_from(FollowUpPaymentMethod(payment_method))?
            .for_follow_up(original, metadata.wallet_channel);
        let origin = RefundOrigin::new(payment_method, original);
        let card_on_file = origin.card_on_file_refund(original);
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
                    pos_entry_mode: source.refund_pos_entry_mode(card_on_file),
                    pos_condition_code: PosConditionCode::Ecommerce,
                    // No UMF rule repeats TermCatCode, so it comes from the refund itself (Discover in-app 09, else 00).
                    terminal_category: source.refund_terminal_category(),
                    // E-commerce has no terminal, so UMF allows only these values for TermEntryCapablt, TermLocInd and CardCaptCap.
                    terminal_entry_capability: TerminalEntryCapability::TerminalNotUsed,
                    amount,
                    currency: request.refund_money.currency(),
                    terminal_location: TerminalLocation::OffPremises,
                    card_capture_capability: CardCaptureCapability::NoCaptureCapability,
                    group_id: auth.group_id.clone(),
                    // UMF 3.1.35 / 3.1.36: the wallet fields repeat on Refunds.
                    digital_wallet_indicator: source.refund_digital_wallet_indicator(origin),
                    digital_wallet_program: source.digital_wallet_program(),
                    // UMF 3.1.37: TranInit goes with the COF fields.
                    transaction_initiation: card_on_file
                        .map(StoredCredentialUse::transaction_initiation),
                    refund_type: Some(RefundType::Online),
                    transaction_link_id: None,
                },
                bill_payment: None,
                // UMF 4.1.x: merchant name and address must be present in refunds.
                merchant_override: auth.merchant_record.group()?,
                card: CardGroup {
                    account_number: source.account_number(),
                    // UMF 3.2.2: keyed transactions carry the expiry.
                    expiry_date: source.expiry_date(),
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
                brand: source.refund_brand_group(card_on_file),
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
pub(in crate::connectors::rapidconnect) fn approved_refund_status(
    response_code: &ResponseCode,
) -> Option<RefundStatus> {
    match response_code {
        ResponseCode::Approved | ResponseCode::ApprovedVip => Some(RefundStatus::Success),
        // Special case for Refund: UMF 23.1 says 785 on an Online Refund is an approval.
        ResponseCode::NoReasonToDecline => Some(RefundStatus::Success),
        // A refund is never partially approved; Prism has no partial refund status.
        ResponseCode::PartiallyApproved
        | ResponseCode::RequestInProgress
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

        match approved_message(
            &item.response,
            http_code,
            ExpectedMessage::Credit,
            approved_refund_status,
        )? {
            // 911, 923 and Datawire timeouts may have refunded (UMF 25.2): a Pending response, since Hyperswitch fails a refund error at HTTP 2xx.
            Err(FailedOutcome {
                kind: FailureKind::Unknown,
                ..
            }) => Ok(Self {
                resource_common_data: RefundFlowData {
                    status: RefundStatus::Pending,
                    ..router_data.resource_common_data.clone()
                },
                response: Ok(RefundsResponseData {
                    connector_refund_id: reference_id,
                    refund_status: RefundStatus::Pending,
                    status_code: http_code,
                    acquirer_reference_number: None,
                }),
                ..item.router_data
            }),
            Err(failed) => Ok(failed_router_data(item.router_data, failed)),
            Ok(Approved {
                message: credit,
                status: refund_status,
                ..
            }) => {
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
        }
    }
}
