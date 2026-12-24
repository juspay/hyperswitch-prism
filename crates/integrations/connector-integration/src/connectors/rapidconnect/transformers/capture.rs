use super::*;

// =============================================================================
// CAPTURE REQUEST: Completion
// =============================================================================

/// UMF 3.2.4 / 3.2.7: the Authorization's AVS and CCV results, saved by Hyperswitch as payment checks.
pub(super) fn saved_payment_checks(
    card_info: Option<&AdditionalCardInfo>,
) -> Option<PaymentChecks> {
    card_info
        .and_then(|info| info.payment_checks.clone())
        .map(|checks| PaymentChecks {
            avs_result_code: checks.avs_result_code,
            cvv_result_code: checks.cvv_result_code.map(CvvResult::from),
        })
}

impl PaymentSource {
    /// Discover-network wallets repeat DiscAuthType 1 without the cryptogram; other wallets send none.
    pub(super) fn completion_discover_authentication(&self) -> Option<DiscoverAuthenticationType> {
        match self {
            Self::Wallet(WalletPayment {
                network: WalletNetwork::Discover | WalletNetwork::Jcb,
                ..
            }) => Some(DiscoverAuthenticationType::InAppCryptogram),
            Self::Card(_) | Self::Wallet(_) => None,
        }
    }
}

impl RapidconnectAuthMetadata {
    /// UMF 19.2.7: DiscAuthType for Discover-network wallets, and a returned UCAFCollectInd.
    pub(super) fn completion_secure_transaction_group(
        &self,
        source: &PaymentSource,
    ) -> Option<SecureTransactionGroup> {
        let group = SecureTransactionGroup {
            discover_authentication_type: source.completion_discover_authentication(),
            ..self
                .follow_up_secure_transaction_group()
                .unwrap_or_default()
        };
        let is_empty =
            group.discover_authentication_type.is_none() && group.ucaf_collection.is_none();
        (!is_empty).then_some(group)
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        RapidconnectRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for RapidconnectCaptureRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: RapidconnectRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        // One Capture per payment; no multiple clearing.
        if request.multiple_capture_data.is_some() {
            return Err(not_supported("Multiple captures".to_string()));
        }
        let auth = RapidconnectAuthType::try_from(&router_data.connector_config)?;
        let terminal = EcommerceTerminal::try_from(ChannelRequest {
            auth: &auth,
            payment_channel: None,
        })?;
        let original_reference = request
            .connector_transaction_id
            .get_connector_transaction_id()
            .change_context(IntegrationError::MissingRequiredField {
                field_name: "connector_transaction_id",
                context: error_context(
                    "a Completion needs the reference number of the authorization it captures",
                ),
            })?;
        let reference = ReferenceNumber::try_from(original_reference.as_str())?;
        let metadata = RapidconnectAuthMetadata::try_from(
            router_data
                .resource_common_data
                .connector_feature_data
                .as_ref(),
        )?;
        let original_payment = OriginalPayment::from(request);
        let saved = original_payment.additional_payment_data;
        let card_info = saved.and_then(saved_card_info);
        let source = PaymentSource::try_from(FollowUpPaymentMethod {
            payment_method: request.payment_method_data.as_ref(),
            saved,
        })?
        .with_channel(metadata.wallet_channel.unwrap_or_default());
        // OrigAuthID is mandatory on a Completion (matrix M).
        let auth_id = card_info
            .and_then(|info| info.auth_code.clone())
            .ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingRequiredField {
                    field_name: "additional_payment_data.auth_code",
                    context: error_context("UMF: OrigAuthID (the authorization's approval code) is mandatory on a Completion"),
                })
            })?;
        let account_number = source.required_account_number()?;
        let payment_checks = saved_payment_checks(card_info);
        // FirstAuthAmt and TotalAuthAmt (UMF 3.3.3) are the authorized amount; revisit with incremental auth.
        let authorized_money = request.total_authorized_money.as_ref().ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "total_authorized_amount",
                context: error_context(
                    "a Completion sends the authorized amount as FirstAuthAmt and TotalAuthAmt"
                ),
            })
        })?;
        let authorized_amount = wire_amount(authorized_money)?;
        let amount = wire_amount(&request.capture_money)?;
        let authorized_amount_group = |amount_type| AdditionalAmountGroup {
            amount: authorized_amount.clone(),
            currency: authorized_money.currency(),
            amount_type,
        };
        let profile = PaymentProfile {
            source: &source,
            stored_credential: original_payment.stored_credential_use()?,
        };
        let original_message = metadata.authorization();
        let stan = Stan::random().0;
        let timestamps = TransactionTimestamps::now()?;

        let gmf = GmfCreditRequest {
            xmlns: requests::GMF_NAMESPACE,
            credit_request: CreditRequest {
                common: CommonGroup {
                    payment_type: PaymentType::Credit,
                    reversal_indicator: None,
                    transaction_type: TransactionType::Completion,
                    local_date_time: timestamps.local,
                    transmission_date_time: timestamps.transmission,
                    stan: stan.clone(),
                    // UMF 3.1.7 / 3.1.8: the Authorization's RefNum and OrderNum.
                    reference_number: reference.0.clone(),
                    order_number: reference.0,
                    tpp_id: auth.tpp_id.clone(),
                    terminal_id: auth.terminal_id.clone(),
                    merchant_id: terminal.merchant_id.clone(),
                    // UMF 3.1.13: MerchCatCode repeats what the Authorize sent.
                    merchant_category_code: auth.merchant_record.category_code()?,
                    pos_entry_mode: profile.pos_entry_mode(),
                    pos_condition_code: profile.pos_condition_code(),
                    terminal_category: profile.terminal_category(),
                    // E-commerce has no terminal, so UMF allows only these values for TermEntryCapablt, TermLocInd and CardCaptCap.
                    terminal_entry_capability: TerminalEntryCapability::TerminalNotUsed,
                    amount,
                    currency: request.capture_money.currency(),
                    terminal_location: TerminalLocation::OffPremises,
                    card_capture_capability: CardCaptureCapability::NoCaptureCapability,
                    group_id: auth.group_id.clone(),
                    digital_wallet_indicator: profile.digital_wallet_indicator(),
                    digital_wallet_program: source.digital_wallet_program(),
                    transaction_initiation: profile.transaction_initiation(),
                    refund_type: None,
                    // UMF 3.1.69: repeat the TxnLinkID the Authorize returned.
                    transaction_link_id: original_payment.network_transaction_link_id.cloned(),
                },
                bill_payment: profile.bill_payment_group(),
                // UMF 4.1.1: merchant name and address repeat what the Authorize sent.
                merchant_override: auth.merchant_record.group()?,
                // The expiry is "should" on a Completion, so it is sent when known.
                card: CardGroup {
                    account_number: Some(account_number),
                    expiry_date: source.expiry_date().cloned(),
                    card_type: source.card_type(),
                    avs_result: payment_checks
                        .as_ref()
                        .and_then(|checks| checks.avs_result_code.clone()),
                    cvv_indicator: None,
                    cvv: None,
                    cvv_result: payment_checks.and_then(|checks| checks.cvv_result_code),
                },
                additional_amounts: vec![
                    authorized_amount_group(AdditionalAmountType::FirstAuthAmt),
                    authorized_amount_group(AdditionalAmountType::TotalAuthAmt),
                ],
                // UMF 1.1.4: no Token Block A on a Completion.
                token: None,
                // UMF 19.1.3: EcommURL is required on an ecommerce Completion.
                ecommerce: EcommerceGroup {
                    transaction_indicator: metadata.follow_up_ecommerce_indicator(),
                    customer_service_phone_number: auth
                        .merchant_record
                        .customer_service_phone_number()?,
                    website_url: Some(website_url(terminal.website_url, source.card_type())?),
                },
                secure_transaction: metadata.completion_secure_transaction_group(&source),
                brand: Option::<BrandGroup>::from(&BrandGroupInput {
                    card_type: source.card_type(),
                    authorization_kind: AuthorizationKind::Authorization,
                    stored_credential: profile.stored_credential,
                    network_transaction_id: original_payment.network_transaction_id.cloned(),
                    original: Some(OriginalAuthorizationValues {
                        returned: &metadata.returned,
                        message: FollowUpMessage::Completion,
                    }),
                }),
                customer_info: None,
                original_authorization: Some(OriginalAuthorizationGroup {
                    auth_id: Some(auth_id),
                    local_date_time: original_message.local_date_time,
                    transmission_date_time: original_message.transmission_date_time,
                    stan: original_message.stan,
                    // Sent on a Completion as the Authorize stored it.
                    response_code: String::from(original_message.response_code),
                }),
            },
        };

        Ok(Self {
            xml: datawire_envelope(&auth, &terminal, &stan, &gmf)?,
            gmf,
        })
    }
}

// =============================================================================
// CAPTURE RESPONSE
// =============================================================================

/// Completion status for an approved response code; any other code is a failed or unknown outcome.
pub(super) fn approved_capture_status(response_code: &ResponseCode) -> Option<AttemptStatus> {
    match response_code {
        ResponseCode::Approved | ResponseCode::ApprovedVip => Some(AttemptStatus::Charged),
        // Never requested; the integrity check catches the lower amount.
        ResponseCode::PartiallyApproved => Some(AttemptStatus::PartialCharged),
        ResponseCode::IssuerTimedOut | ResponseCode::Unrecognized(_) => None,
    }
}

impl CreditResponse {
    /// The Completion a VoidPostCapture after a manual capture reverses.
    pub(in crate::connectors::rapidconnect) fn completion_message(
        &self,
        response_code: &ResponseCode,
        http_code: u16,
    ) -> Result<OriginalMessage, Report<ConnectorError>> {
        self.original_message(response_code, http_code, "Completion")
    }
}

impl TryFrom<ResponseRouterData<RapidconnectCaptureResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<RapidconnectCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let http_code = item.http_code;
        let router_data = &item.router_data;
        let request_failed = |error: Report<IntegrationError>| {
            error.change_context(utils::response_handling_fail_for_connector(
                http_code,
                CONNECTOR_NAME,
            ))
        };
        let reference_id = router_data
            .request
            .connector_transaction_id
            .get_connector_transaction_id()
            .change_context(utils::response_handling_fail_for_connector(
                http_code,
                CONNECTOR_NAME,
            ))?;

        // A declined Completion is CaptureFailed; an unknown outcome is Pending.
        let failed_router_data = |mut router_data: Self, failed: FailedOutcome| {
            let status = failed.kind.status(AttemptStatus::CaptureFailed);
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
                    "rapidconnect: ReversalResponse to a Completion",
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
                match approved_capture_status(response_code) {
                    Some(status) => {
                        // The Authorize data unchanged, plus the Completion.
                        let metadata = RapidconnectAuthMetadata {
                            completion: Some(credit.completion_message(response_code, http_code)?),
                            ..RapidconnectAuthMetadata::try_from(
                                router_data
                                    .resource_common_data
                                    .connector_feature_data
                                    .as_ref(),
                            )
                            .map_err(request_failed)?
                        };
                        let metadata = serde_json::to_value(metadata).change_context(
                            utils::response_handling_fail_for_connector(http_code, CONNECTOR_NAME),
                        )?;
                        let captured = approved_money(credit, http_code)?;
                        Ok(Self {
                            resource_common_data: PaymentFlowData {
                                status,
                                captured_money: Some(captured.clone()),
                                ..router_data.resource_common_data.clone()
                            },
                            request: PaymentsCaptureData {
                                integrity_object: Some(CaptureIntegrityObject {
                                    amount_to_capture: captured.amount(),
                                    currency: captured.currency(),
                                }),
                                ..router_data.request.clone()
                            },
                            response: Ok(PaymentsResponseData::TransactionResponse {
                                resource_id: ResponseId::ConnectorTransactionId(reference_id),
                                redirection_data: None,
                                connector_metadata: Some(metadata),
                                mandate_reference: None,
                                network_txn_id: None,
                                network_txn_link_id: None,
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
