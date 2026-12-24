use serde_with::skip_serializing_none;

use super::*;

// =============================================================================
// VOID AND VOID POST CAPTURE REQUEST
// =============================================================================

#[derive(Debug, Serialize)]
#[serde(rename = "GMF", rename_all = "PascalCase")]
pub struct GmfReversalRequest {
    #[serde(rename = "@xmlns")]
    pub xmlns: &'static str,
    pub reversal_request: ReversalRequest,
}

/// Void/Full Reversal; groups in VoidTOReversalRequestDetails order.
#[skip_serializing_none]
#[derive(Debug, Serialize)]
pub struct ReversalRequest {
    #[serde(rename = "CommonGrp")]
    pub common: CommonGroup,
    #[serde(rename = "BillPayGrp")]
    pub bill_payment: Option<BillPaymentGroup>,
    #[serde(rename = "AltMerchNameAndAddrGrp")]
    pub merchant_override: Option<MerchantOverrideGroup>,
    #[serde(rename = "CardGrp")]
    pub card: CardGroup,
    #[serde(rename = "AddtlAmtGrp")]
    pub additional_amounts: Vec<AdditionalAmountGroup>,
    #[serde(rename = "EcommGrp")]
    pub ecommerce: EcommerceGroup,
    #[serde(rename = "SecrTxnGrp")]
    pub secure_transaction: Option<SecureTransactionGroup>,
    #[serde(rename = "$value")]
    pub brand: Option<BrandGroup>,
    #[serde(rename = "OrigAuthGrp")]
    pub original_authorization: OriginalAuthorizationGroup,
}

/// The message a Void reverses (UMF 3.1.3: TxnType is the original's).
#[derive(Debug, Clone, Copy)]
pub(super) enum VoidedMessage {
    Authorization,
    Sale,
    Completion,
}

impl From<VoidedMessage> for TransactionType {
    fn from(voided: VoidedMessage) -> Self {
        match voided {
            VoidedMessage::Authorization => Self::Authorization,
            VoidedMessage::Sale => Self::Sale,
            VoidedMessage::Completion => Self::Completion,
        }
    }
}

/// The Authorize message behind the one voided; a Completion settles an Authorization.
impl From<VoidedMessage> for AuthorizationKind {
    fn from(voided: VoidedMessage) -> Self {
        match voided {
            VoidedMessage::Authorization | VoidedMessage::Completion => Self::Authorization,
            VoidedMessage::Sale => Self::Sale,
        }
    }
}

/// VoidPostCapture reverses the Sale of an automatic capture or the Completion of a manual one.
impl TryFrom<Option<CaptureMethod>> for VoidedMessage {
    type Error = Report<IntegrationError>;

    fn try_from(capture_method: Option<CaptureMethod>) -> Result<Self, Self::Error> {
        match capture_method {
            None | Some(CaptureMethod::Automatic | CaptureMethod::SequentialAutomatic) => {
                Ok(Self::Sale)
            }
            Some(CaptureMethod::Manual) => Ok(Self::Completion),
            Some(method @ (CaptureMethod::ManualMultiple | CaptureMethod::Scheduled)) => {
                Err(not_supported(format!("Capture method {method}")))
            }
        }
    }
}

/// Inputs shared by Void and VoidPostCapture.
pub(super) struct VoidInput<'a> {
    pub(super) connector_config: &'a ConnectorSpecificConfig,
    /// The original payment's reference id, repeated as RefNum and OrderNum.
    pub(super) reference_id: &'a str,
    pub(super) money: Option<&'a Money>,
    pub(super) payment_method: Option<&'a PaymentMethodData<DefaultPCIHolder>>,
    pub(super) original_payment: OriginalPayment<'a>,
    pub(super) feature_data: Option<&'a SecretSerdeValue>,
    pub(super) voided: VoidedMessage,
}

impl TryFrom<VoidInput<'_>> for RapidconnectRequest<GmfReversalRequest> {
    type Error = Report<IntegrationError>;

    fn try_from(input: VoidInput<'_>) -> Result<Self, Self::Error> {
        let auth = RapidconnectAuthType::try_from(input.connector_config)?;
        let terminal = EcommerceTerminal::try_from(ChannelRequest {
            auth: &auth,
            payment_channel: None,
        })?;
        let reference = ReferenceNumber::try_from(input.reference_id)?;
        let metadata = RapidconnectAuthMetadata::try_from(input.feature_data)?;
        let original_message = match input.voided {
            VoidedMessage::Authorization | VoidedMessage::Sale => metadata.authorization(),
            VoidedMessage::Completion => metadata.completion.clone().ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingRequiredField {
                    field_name: "connector_feature_data.completion",
                    context: error_context("voiding a captured payment needs the Completion's details from its connector_feature_data"),
                })
            })?,
        };
        let saved = input.original_payment.additional_payment_data;
        let source = PaymentSource::try_from(FollowUpPaymentMethod {
            payment_method: input.payment_method,
            saved,
        })?
        .with_channel(metadata.wallet_channel.unwrap_or_default());
        let account_number = source.required_account_number()?;
        // UMF 3.2.2, the expiry must be on a Void when the original had one (ours always does).
        let expiry_date = source.expiry_date().cloned().ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "payment_method card expiry or additional_payment_data.card_exp_month/card_exp_year",
                context: error_context("UMF 3.2.2: a Void must carry the expiry the original payment sent"),
            })
        })?;
        // TxnAmt and TotalAuthAmt are both the request amount; sort out when incremental auth support is added.
        let money = input.money.ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "amount",
                context: error_context(
                    "a Void sends the authorized amount as TxnAmt and TotalAuthAmt"
                ),
            })
        })?;
        let amount = wire_amount(money)?;
        let profile = PaymentProfile {
            source: &source,
            stored_credential: input.original_payment.stored_credential_use()?,
        };
        // Staging RE3864: a Discover recurring or installment Void needs FirstAuthAmt, the voided amount.
        let first_authorization_amount = match profile.bill_payment_group() {
            Some(_) => discover_first_authorization_amount(source.card_type(), Some(money))?,
            None => Vec::new(),
        };
        let stan = Stan::random().0;
        let timestamps = TransactionTimestamps::now()?;

        let gmf = GmfReversalRequest {
            xmlns: requests::GMF_NAMESPACE,
            reversal_request: ReversalRequest {
                common: CommonGroup {
                    payment_type: PaymentType::Credit,
                    reversal_indicator: Some(ReversalIndicator::Void),
                    transaction_type: input.voided.into(),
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
                    pos_condition_code: profile.pos_condition_code(),
                    terminal_category: profile.terminal_category(),
                    // E-commerce has no terminal, so UMF allows only these values for TermEntryCapablt, TermLocInd and CardCaptCap.
                    terminal_entry_capability: TerminalEntryCapability::TerminalNotUsed,
                    amount: amount.clone(),
                    currency: money.currency(),
                    terminal_location: TerminalLocation::OffPremises,
                    card_capture_capability: CardCaptureCapability::NoCaptureCapability,
                    group_id: auth.group_id.clone(),
                    digital_wallet_indicator: profile.digital_wallet_indicator(),
                    digital_wallet_program: source.digital_wallet_program(),
                    transaction_initiation: profile.transaction_initiation(),
                    refund_type: None,
                    // UMF 3.1.69: repeat the TxnLinkID the Authorize returned.
                    transaction_link_id: input
                        .original_payment
                        .network_transaction_link_id
                        .cloned(),
                },
                bill_payment: profile.bill_payment_group(),
                // UMF 4.1.1: merchant name and address repeat what the Authorize sent.
                merchant_override: auth.merchant_record.group()?,
                // UMF matrix: no CVV or AVS/CCV results on a Void.
                card: CardGroup {
                    account_number: Some(account_number),
                    expiry_date: Some(expiry_date),
                    card_type: source.card_type(),
                    avs_result: None,
                    cvv_indicator: None,
                    cvv: None,
                    cvv_result: None,
                },
                additional_amounts: first_authorization_amount
                    .into_iter()
                    .chain([AdditionalAmountGroup {
                        amount,
                        currency: money.currency(),
                        amount_type: AdditionalAmountType::TotalAuthAmt,
                    }])
                    .collect(),
                // UMF 19.1.1: EcommTxnInd needs a phone number, URL or email beside it.
                ecommerce: EcommerceGroup {
                    transaction_indicator: metadata.follow_up_ecommerce_indicator(),
                    customer_service_phone_number: auth
                        .merchant_record
                        .customer_service_phone_number()?,
                    website_url: Some(website_url(terminal.website_url, source.card_type())?),
                },
                // Staging: no wallet cryptogram or DiscAuthType on a Void (RE008 Field Not Allowed).
                secure_transaction: metadata.follow_up_secure_transaction_group(),
                brand: Option::<BrandGroup>::from(&BrandGroupInput {
                    card_type: source.card_type(),
                    authorization_kind: input.voided.into(),
                    stored_credential: profile.stored_credential,
                    network_transaction_id: input.original_payment.network_transaction_id.cloned(),
                    original: Some(OriginalAuthorizationValues {
                        returned: &metadata.returned,
                        message: FollowUpMessage::Void,
                    }),
                }),
                original_authorization: OriginalAuthorizationGroup {
                    // UMF 7.1.1 "should"; sent when Hyperswitch saved the auth code.
                    auth_id: saved
                        .and_then(saved_card_info)
                        .and_then(|info| info.auth_code.clone()),
                    local_date_time: original_message.local_date_time,
                    transmission_date_time: original_message.transmission_date_time,
                    stan: original_message.stan,
                    // Mandatory on a Void (matrix M; staging RE005 without it).
                    response_code: String::from(original_message.response_code),
                },
            },
        };

        Ok(Self {
            xml: datawire_envelope(&auth, &terminal, &stan, &gmf)?,
            gmf,
        })
    }
}

impl PaymentSource {
    pub(super) fn account_number(&self) -> Option<Secret<String>> {
        match self {
            Self::Card(card) => card.account_number.clone(),
            Self::Wallet(wallet) => wallet.account_number.clone(),
        }
    }

    /// Staging declines a Completion or Void without the card number (902 RE0441), so require it.
    pub(super) fn required_account_number(
        &self,
    ) -> Result<Secret<String>, Report<IntegrationError>> {
        self.account_number().ok_or_else(|| {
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
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        RapidconnectRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for RapidconnectVoidRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: RapidconnectRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        Self::try_from(VoidInput {
            connector_config: &router_data.connector_config,
            reference_id: &request.connector_transaction_id,
            money: request.money.as_ref(),
            payment_method: request.payment_method_data.as_ref(),
            original_payment: OriginalPayment::from(request),
            feature_data: router_data
                .resource_common_data
                .connector_feature_data
                .as_ref(),
            voided: VoidedMessage::Authorization,
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        RapidconnectRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for RapidconnectVoidPostCaptureRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: RapidconnectRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        Self::try_from(VoidInput {
            connector_config: &router_data.connector_config,
            reference_id: &request.connector_transaction_id,
            money: request.money.as_ref(),
            payment_method: request.payment_method_data.as_ref(),
            original_payment: OriginalPayment::from(request),
            feature_data: router_data
                .resource_common_data
                .connector_feature_data
                .as_ref(),
            voided: VoidedMessage::try_from(request.capture_method)?,
        })
    }
}

// =============================================================================
// VOID AND VOID POST CAPTURE RESPONSE
// =============================================================================

/// Whether Fiserv approved the reversal; any other answer is a failed or unknown outcome.
pub(super) fn reversal_outcome(
    response: &DatawireResponse,
    http_code: u16,
) -> Result<Result<(), FailedOutcome>, Report<ConnectorError>> {
    match gmf_message(response, http_code)? {
        Err(not_answered) => Ok(Err(not_answered)),
        Ok(GmfMessage::Reject(reject)) => Ok(Err(declined(
            FailureKind::Failed,
            reject.response.as_ref(),
            None,
            "RejectResponse without RespGrp",
        ))),
        Ok(GmfMessage::Credit(_)) => {
            Err(error_stack::report!(utils::response_deserialization_fail(
                http_code,
                "rapidconnect: CreditResponse to a ReversalRequest",
            )))
        }
        Ok(GmfMessage::Reversal(reversal)) => {
            let response_code = reversal
                .response
                .as_ref()
                .and_then(|group| group.response_code.as_ref())
                .ok_or_else(|| {
                    error_stack::report!(utils::response_deserialization_fail(
                        http_code,
                        "rapidconnect: ReversalResponse without RespGrp/RespCode",
                    ))
                })?;
            match response_code {
                ResponseCode::Approved | ResponseCode::ApprovedVip => Ok(Ok(())),
                // 002 is never asked for on a Void.
                ResponseCode::PartiallyApproved
                | ResponseCode::IssuerTimedOut
                | ResponseCode::Unrecognized(_) => Ok(Err(declined(
                    failure_kind(response_code),
                    reversal.response.as_ref(),
                    reversal.merchant_advice_code(),
                    "ReversalResponse without RespGrp",
                ))),
            }
        }
    }
}

impl TryFrom<ResponseRouterData<RapidconnectVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<RapidconnectVoidResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let http_code = item.http_code;
        let reference_id = item.router_data.request.connector_transaction_id.clone();
        let (status, response) = match reversal_outcome(&item.response, http_code)? {
            Ok(()) => (
                AttemptStatus::Voided,
                Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(reference_id),
                    redirection_data: None,
                    connector_metadata: None,
                    mandate_reference: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: None,
                    incremental_authorization_allowed: None,
                    splits: None,
                    status_code: http_code,
                    payment_account_reference: None,
                }),
            ),
            Err(failed) => {
                let status = failed.kind.status(AttemptStatus::VoidFailed);
                (
                    status,
                    Err(failed.into_error_response(http_code, &reference_id, status)),
                )
            }
        };
        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            response,
            ..item.router_data
        })
    }
}

impl TryFrom<ResponseRouterData<RapidconnectVoidPostCaptureResponse, Self>>
    for RouterDataV2<VoidPC, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<RapidconnectVoidPostCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let http_code = item.http_code;
        let reference_id = item.router_data.request.connector_transaction_id.clone();
        let void_status =
            |post_capture_void_status| PaymentsResponseData::PostCaptureVoidResponse {
                post_capture_void_status,
                connector_reference_id: None,
                status_code: http_code,
            };
        // An unknown outcome is a Pending response; an error at HTTP 2xx would read as Failed.
        let response = match reversal_outcome(&item.response, http_code)? {
            Ok(()) => Ok(void_status(PostCaptureVoidStatus::Succeeded)),
            Err(FailedOutcome {
                kind: FailureKind::Unknown,
                ..
            }) => Ok(void_status(PostCaptureVoidStatus::Pending)),
            Err(failed) => {
                Err(failed.into_error_response(http_code, &reference_id, AttemptStatus::VoidFailed))
            }
        };
        Ok(Self {
            response,
            ..item.router_data
        })
    }
}
