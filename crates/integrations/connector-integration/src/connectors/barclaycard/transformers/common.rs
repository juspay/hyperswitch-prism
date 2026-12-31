use super::*;

/// `processingInformation.commerceIndicator` — marks a standard e-commerce transaction.
/// Used for the initial customer-initiated flows (Authorize, SetupMandate) and for MITs
/// that reference a stored TMS payment instrument.
pub(super) const COMMERCE_INDICATOR_INTERNET: &str = "internet";

/// `paymentInformation.card.typeSelectionIndicator` — "1" tells Barclaycard that the
/// `type` field above refers to the primary card type (as opposed to a co-badged
/// secondary network). Barclaycard requires this for every card payment.
pub(super) const TYPE_SELECTION_INDICATOR_PRIMARY: &str = "1";
pub(super) const FIELD_PAYMENT_METHOD_DATA: &str = "payment_method_data";
pub(super) const FIELD_CURRENCY: &str = "currency";
pub(super) const FIELD_REDIRECT_RESPONSE: &str = "redirect_response";

pub(super) fn barclaycard_context(
    flow: &'static str,
    additional_context: impl Into<String>,
    suggested_action: impl Into<String>,
) -> IntegrationErrorContext {
    utils::integration_ctx(
        format!("{CONNECTOR_NAME} {flow}: {}", additional_context.into()),
        suggested_action,
    )
}

pub(super) fn missing_required_field_error(
    field_name: &'static str,
    flow: &'static str,
) -> IntegrationError {
    IntegrationError::MissingRequiredField {
        field_name,
        context: barclaycard_context(
            flow,
            format!("missing required field `{field_name}`"),
            format!("Provide `{field_name}` before invoking {CONNECTOR_NAME} {flow}."),
        ),
    }
}

fn payment_method_data_label<T: PaymentMethodDataTypes>(
    payment_method_data: &PaymentMethodData<T>,
) -> &'static str {
    match payment_method_data {
        PaymentMethodData::Card(_) => "card",
        PaymentMethodData::CardDetailsForNetworkTransactionId(_) => {
            "card_details_for_network_transaction_id"
        }
        PaymentMethodData::WalletProxy(_) => "wallet_proxy",
        PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_) => {
            "decrypted_wallet_token_details_for_network_transaction_id"
        }
        PaymentMethodData::CardRedirect(_) => "card_redirect",
        PaymentMethodData::Wallet(wallet_data) => wallet_data_label(wallet_data),
        PaymentMethodData::PayLater(_) => "pay_later",
        PaymentMethodData::BankRedirect(_) => "bank_redirect",
        PaymentMethodData::BankDebit(_) => "bank_debit",
        PaymentMethodData::BankTransfer(_) => "bank_transfer",
        PaymentMethodData::Crypto(_) => "crypto",
        PaymentMethodData::MandatePayment => "mandate_payment",
        PaymentMethodData::Reward => "reward",
        PaymentMethodData::RealTimePayment(_) => "real_time_payment",
        PaymentMethodData::Upi(_) => "upi",
        PaymentMethodData::Voucher(_) => "voucher",
        PaymentMethodData::GiftCard(_) => "gift_card",
        PaymentMethodData::PaymentMethodToken(_) => "payment_method_token",
        PaymentMethodData::OpenBanking(_) => "open_banking",
        PaymentMethodData::NetworkToken(_) => "network_token",
        PaymentMethodData::CardWithNoCvc(_) => "card_with_no_cvc",
        PaymentMethodData::MobilePayment(_) => "mobile_payment",
    }
}

fn wallet_data_label(wallet_data: &WalletData) -> &'static str {
    match wallet_data {
        WalletData::AliPayQr(_) => "alipay_qr",
        WalletData::AliPayRedirect(_) => "alipay_redirect",
        WalletData::AliPayHkRedirect(_) => "alipay_hk_redirect",
        WalletData::AliPayHkQr(_) => "alipay_hk_qr",
        WalletData::BluecodeRedirect {} => "bluecode_redirect",
        WalletData::AmazonPayRedirect(_) => "amazon_pay_redirect",
        WalletData::MomoRedirect(_) => "momo_redirect",
        WalletData::KakaoPayRedirect(_) => "kakao_pay_redirect",
        WalletData::GoPayRedirect(_) => "gopay_redirect",
        WalletData::GcashRedirect(_) => "gcash_redirect",
        WalletData::ApplePay(_) => "apple_pay",
        WalletData::ApplePayRedirect(_) => "apple_pay_redirect",
        WalletData::ApplePayThirdPartySdk(_) => "apple_pay_third_party_sdk",
        WalletData::DanaRedirect {} => "dana_redirect",
        WalletData::LinePayRedirect {} => "line_pay_redirect",
        WalletData::GrabpayRedirect {} => "grabpay_redirect",
        WalletData::GooglePay(_) => "google_pay",
        WalletData::GooglePayRedirect(_) => "google_pay_redirect",
        WalletData::GooglePayThirdPartySdk(_) => "google_pay_third_party_sdk",
        WalletData::MbWayRedirect(_) => "mb_way_redirect",
        WalletData::MobilePayRedirect(_) => "mobile_pay_redirect",
        WalletData::PaypalRedirect(_) => "paypal_redirect",
        WalletData::PaypalSdk(_) => "paypal_sdk",
        WalletData::Paze(_) => "paze",
        WalletData::SamsungPay(_) => "samsung_pay",
        WalletData::TwintRedirect {} => "twint_redirect",
        WalletData::VippsRedirect {} => "vipps_redirect",
        WalletData::TouchNGoRedirect(_) => "touch_n_go_redirect",
        WalletData::WeChatPayRedirect(_) => "wechat_pay_redirect",
        WalletData::WeChatPayQr(_) => "wechat_pay_qr",
        WalletData::CashappQr(_) => "cashapp_qr",
        WalletData::SwishQr(_) => "swish_qr",
        WalletData::Mifinity(_) => "mifinity",
        WalletData::RevolutPay(_) => "revolut_pay",
        WalletData::MbWay(_) => "mb_way",
        WalletData::Satispay(_) => "satispay",
        WalletData::SatispayIntent(_) => "satispay_intent",
        WalletData::SatispayQr(_) => "satispay_qr",
        WalletData::Wero(_) => "wero",
        WalletData::LazyPayRedirect(_) => "lazy_pay_redirect",
        WalletData::Masterpass {} => "masterpass",
        WalletData::PhonePeRedirect(_) => "phone_pe_redirect",
        WalletData::BillDeskRedirect(_) => "billdesk_redirect",
        WalletData::CashfreeRedirect(_) => "cashfree_redirect",
        WalletData::PayURedirect(_) => "payu_redirect",
        WalletData::EaseBuzzRedirect(_) => "easebuzz_redirect",
        WalletData::QwikcilverWalletDirect(_) => "qwikcilver_wallet_direct",
        WalletData::Skrill(_) => "skrill",
        WalletData::Neteller(_) => "neteller",
        WalletData::PaypayRedirect(_) => "paypay",
        WalletData::NaverpayRedirect(_) => "naverpay",
        WalletData::TruemoneyWalletRedirect(_) | WalletData::TruemoneyWalletQr(_) => {
            "truemoney_wallet"
        }
        WalletData::RabbitLinePayRedirect(_) | WalletData::RabbitLinePayQr(_) => "rabbit_line_pay",
        WalletData::PaymayaRedirect(_) => "paymaya_redirect",
        WalletData::PayhereRedirect {} => "payhere_redirect",
        WalletData::BoostRedirect {} => "boost_redirect",
        WalletData::AliPayPlusRedirect {} => "ali_pay_plus_redirect",
    }
}

pub(super) fn unsupported_payment_method_error<T: PaymentMethodDataTypes>(
    payment_method_data: &PaymentMethodData<T>,
    flow: &'static str,
    supported_methods: &'static str,
) -> IntegrationError {
    let payment_method = payment_method_data_label(payment_method_data);
    IntegrationError::not_implemented(
        format!("Payment method `{payment_method}` is not supported for {CONNECTOR_NAME} {flow}"),
        barclaycard_context(
            flow,
            format!("unsupported payment method `{payment_method}`"),
            format!("Use one of the supported payment methods for this flow: {supported_methods}."),
        ),
    )
}

pub(super) fn get_barclaycard_card_type(
    card_network: common_enums::CardNetwork,
) -> Option<&'static str> {
    match card_network {
        common_enums::CardNetwork::Visa => Some("001"),
        common_enums::CardNetwork::Mastercard => Some("002"),
        common_enums::CardNetwork::AmericanExpress => Some("003"),
        common_enums::CardNetwork::JCB => Some("007"),
        common_enums::CardNetwork::DinersClub => Some("005"),
        common_enums::CardNetwork::Discover => Some("004"),
        common_enums::CardNetwork::CartesBancaires => Some("006"),
        common_enums::CardNetwork::UnionPay => Some("062"),
        common_enums::CardNetwork::Maestro => Some("042"),
        common_enums::CardNetwork::Interac
        | common_enums::CardNetwork::RuPay
        | common_enums::CardNetwork::Star
        | common_enums::CardNetwork::Accel
        | common_enums::CardNetwork::Pulse
        | common_enums::CardNetwork::Nyce
        | common_enums::CardNetwork::Prop
        | common_enums::CardNetwork::PrivateLabel
        | common_enums::CardNetwork::Dinacard
        | common_enums::CardNetwork::MyDebit
        | common_enums::CardNetwork::AirPlus
        | common_enums::CardNetwork::Aurore
        | common_enums::CardNetwork::EftposAustralia
        | common_enums::CardNetwork::GeCapital
        | common_enums::CardNetwork::Elo
        | common_enums::CardNetwork::Uatp => None,
    }
}

/// Truncates a string to the specified maximum length
///
/// Barclaycard (Cybersource whitelabel) has a 20-character limit on the administrativeArea field.
/// Truncation prevents payment failures while maintaining address verification.
/// Most state names/codes are under 20 characters, so this rarely causes issues.
fn truncate_string(state: &Secret<String>, max_len: usize) -> Secret<String> {
    let exposed = state.clone().expose();
    let truncated = exposed.get(..max_len).unwrap_or(&exposed);
    Secret::new(truncated.to_string())
}

pub(super) fn build_bill_to(
    billing: &domain_types::payment_address::Address,
    email: common_utils::pii::Email,
) -> Result<requests::BillTo, error_stack::Report<IntegrationError>> {
    let address = billing
        .address
        .as_ref()
        .ok_or(IntegrationError::MissingRequiredField {
            field_name: "billing.address",
            context: Default::default(),
        })?;

    let administrative_area = address
        .to_state_code_as_optional()
        .unwrap_or_else(|_| {
            address
                .get_optional_state()
                .as_ref()
                .map(|state| truncate_string(state, 20)) // NOTE: Cybersource connector throws error if billing state exceeds 20 characters. Since Barclaycard is Cybersource just whitelisting, we truncate if state exceeds 20 characters, so truncation is done to avoid payment failure
        })
        .ok_or(IntegrationError::MissingRequiredField {
            field_name: "billing_address.state",
            context: Default::default(),
        })?;

    Ok(requests::BillTo {
        first_name: address.get_first_name()?.clone(),
        last_name: address.get_last_name()?.clone(),
        address1: address.get_line1()?.clone(),
        locality: address.get_city()?.clone().expose(),
        administrative_area,
        postal_code: address.get_zip()?.clone(),
        country: *address.get_country()?,
        email,
    })
}

pub(super) fn map_barclaycard_attempt_status(
    (status, auto_capture): (responses::BarclaycardPaymentStatus, bool),
) -> common_enums::AttemptStatus {
    match status {
        responses::BarclaycardPaymentStatus::Authorized
        | responses::BarclaycardPaymentStatus::AuthorizedPendingReview => {
            if auto_capture {
                // Because Barclaycard will return Payment Status as Authorized even in AutoCapture Payment
                common_enums::AttemptStatus::Charged
            } else {
                common_enums::AttemptStatus::Authorized
            }
        }
        responses::BarclaycardPaymentStatus::Pending => {
            if auto_capture {
                common_enums::AttemptStatus::Charged
            } else {
                common_enums::AttemptStatus::Pending
            }
        }
        responses::BarclaycardPaymentStatus::Succeeded
        | responses::BarclaycardPaymentStatus::Transmitted => common_enums::AttemptStatus::Charged,
        responses::BarclaycardPaymentStatus::Voided
        | responses::BarclaycardPaymentStatus::Reversed
        | responses::BarclaycardPaymentStatus::Cancelled => common_enums::AttemptStatus::Voided,
        responses::BarclaycardPaymentStatus::Failed
        | responses::BarclaycardPaymentStatus::Declined
        | responses::BarclaycardPaymentStatus::AuthorizedRiskDeclined
        | responses::BarclaycardPaymentStatus::InvalidRequest
        | responses::BarclaycardPaymentStatus::Rejected
        | responses::BarclaycardPaymentStatus::ServerError => common_enums::AttemptStatus::Failure,
        responses::BarclaycardPaymentStatus::PendingReview
        | responses::BarclaycardPaymentStatus::StatusNotReceived => {
            common_enums::AttemptStatus::Pending
        }
    }
}

pub(super) fn map_barclaycard_refund_status(
    status: responses::BarclaycardRefundStatus,
    error_reason: Option<String>,
) -> common_enums::RefundStatus {
    match status {
        responses::BarclaycardRefundStatus::Succeeded
        | responses::BarclaycardRefundStatus::Transmitted => common_enums::RefundStatus::Success,
        responses::BarclaycardRefundStatus::Cancelled
        | responses::BarclaycardRefundStatus::Failed
        | responses::BarclaycardRefundStatus::Voided => common_enums::RefundStatus::Failure,
        responses::BarclaycardRefundStatus::Pending => common_enums::RefundStatus::Pending,
        responses::BarclaycardRefundStatus::TwoZeroOne => {
            if error_reason == Some("PROCESSOR_DECLINED".to_string()) {
                common_enums::RefundStatus::Failure
            } else {
                common_enums::RefundStatus::Pending
            }
        }
    }
}

/// Flatten Barclaycard's per-field error details into a single formatted string.
///
/// Barclaycard returns structured error details as a list of `{field, reason}` pairs.
/// This helper formats them into `"field1 : reason1, field2 : reason2"` for populating
/// the `reason` field of the UCS `ErrorResponse`.
pub(super) fn format_error_details(details: Option<&Vec<responses::Details>>) -> Option<String> {
    details.map(|details| {
        details
            .iter()
            .map(|d| format!("{} : {}", d.field, d.reason))
            .collect::<Vec<_>>()
            .join(", ")
    })
}

pub(super) fn get_error_reason(
    error_info: Option<String>,
    detailed_error_info: Option<String>,
    avs_error_info: Option<String>,
) -> Option<String> {
    match (error_info, detailed_error_info, avs_error_info) {
        (Some(message), Some(details), Some(avs_message)) => Some(format!(
            "{message}, detailed_error_information: {details}, avs_message: {avs_message}",
        )),
        (Some(message), Some(details), None) => {
            Some(format!("{message}, detailed_error_information: {details}"))
        }
        (Some(message), None, Some(avs_message)) => {
            Some(format!("{message}, avs_message: {avs_message}"))
        }
        (None, Some(details), Some(avs_message)) => {
            Some(format!("{details}, avs_message: {avs_message}"))
        }
        (Some(message), None, None) => Some(message),
        (None, Some(details), None) => Some(details),
        (None, None, Some(avs_message)) => Some(avs_message),
        (None, None, None) => None,
    }
}

/// Common response transformer for Authorize, Capture, and Void flows
///
/// This helper consolidates the shared logic for processing Barclaycard payment responses
/// across different payment flows. The only variation is the auto_capture flag which affects
/// status mapping.
pub(super) fn transform_payment_response<F, Req>(
    item: ResponseRouterData<
        responses::BarclaycardPaymentsResponse,
        RouterDataV2<F, PaymentFlowData, Req, PaymentsResponseData>,
    >,
    auto_capture: bool,
) -> RouterDataV2<F, PaymentFlowData, Req, PaymentsResponseData> {
    match item.response {
        responses::BarclaycardPaymentsResponse::ClientReferenceInformation(info_response) => {
            let status = map_barclaycard_attempt_status((
                info_response
                    .status
                    .clone()
                    .unwrap_or(responses::BarclaycardPaymentStatus::StatusNotReceived),
                auto_capture,
            ));

            let response = if domain_types::utils::is_payment_failure(status) {
                Err(get_error_response(
                    &info_response.error_information,
                    &info_response.processor_information,
                    &info_response.risk_information,
                    Some(status),
                    item.http_code,
                    info_response.id.clone(),
                ))
            } else {
                Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(info_response.id.clone()),
                    redirection_data: None,
                    mandate_reference: None,
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: Some(
                        info_response
                            .client_reference_information
                            .code
                            .unwrap_or(info_response.id.clone()),
                    ),
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: None,
                })
            };

            RouterDataV2 {
                response,
                resource_common_data: PaymentFlowData {
                    status,
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            }
        }
        responses::BarclaycardPaymentsResponse::ErrorInformation(error_response) => {
            let detailed_error_info =
                format_error_details(error_response.error_information.details.as_ref());

            let reason = get_error_reason(
                error_response.error_information.message.clone(),
                detailed_error_info,
                None,
            );

            RouterDataV2 {
                response: Err(ErrorResponse {
                    code: error_response
                        .error_information
                        .reason
                        .clone()
                        .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string()),
                    message: error_response
                        .error_information
                        .reason
                        .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string()),
                    reason,
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: Some(error_response.id),
                    network_advice_code: None,
                    network_decline_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                resource_common_data: PaymentFlowData {
                    status: common_enums::AttemptStatus::Failure,
                    ..item.router_data.resource_common_data
                },
                ..item.router_data
            }
        }
    }
}

pub(super) fn get_error_response(
    error_data: &Option<responses::BarclaycardErrorInformation>,
    processor_information: &Option<responses::ClientProcessorInformation>,
    risk_information: &Option<responses::ClientRiskInformation>,
    attempt_status: Option<common_enums::AttemptStatus>,
    status_code: u16,
    transaction_id: String,
) -> ErrorResponse {
    let avs_message = risk_information
        .clone()
        .and_then(|client_risk_information| {
            client_risk_information.rules.map(|rules| {
                rules
                    .iter()
                    .map(|risk_info| {
                        risk_info.name.clone().map_or("".to_string(), |name| {
                            format!(" , {}", name.clone().expose())
                        })
                    })
                    .collect::<Vec<String>>()
                    .join("")
            })
        });

    let detailed_error_info = error_data
        .as_ref()
        .and_then(|error_info| format_error_details(error_info.details.as_ref()));

    let network_decline_code = processor_information
        .as_ref()
        .and_then(|info| info.response_code.clone());
    let network_advice_code = processor_information.as_ref().and_then(|info| {
        info.merchant_advice
            .as_ref()
            .and_then(|merchant_advice| merchant_advice.code_raw.clone())
    });

    let reason = get_error_reason(
        error_data
            .clone()
            .and_then(|error_details| error_details.message),
        detailed_error_info,
        avs_message,
    );
    let error_message = error_data
        .clone()
        .and_then(|error_details| error_details.reason);

    ErrorResponse {
        code: error_message
            .clone()
            .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string()),
        message: error_message
            .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string()),
        reason,
        status_code,
        attempt_status: attempt_status.map(FlowStatus::Payment),
        connector_transaction_id: Some(transaction_id),
        network_advice_code,
        network_decline_code,
        network_error_message: None,
        typed_connector_response: None,
        raw_connector_response: None,
        raw_connector_request: None,
        typed_connector_request: None,
    }
}

// --- 3DS External Authentication (PreAuthenticate / Authenticate / PostAuthenticate) ---

/// Build the card `PaymentInformation` block shared by the three external-authentication
/// request builders. Mirrors the Card branch of the Authorize builder; only card payments
/// are supported for 3DS external authentication.
pub(super) fn build_auth_card_payment_information<T>(
    ccard: &domain_types::payment_method_data::Card<T>,
) -> requests::PaymentInformation<T>
where
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
{
    // Derive the Cybersource card-type code from the card network, falling back to the
    // card-number issuer when the network is absent (the 3DS external-authentication cards
    // arrive without an enriched network). Mirrors the HS-Direct Barclaycard connector so the
    // PreAuthenticate / Authenticate requests match in shadow mode.
    let card_type = match ccard
        .card_network
        .clone()
        .and_then(get_barclaycard_card_type)
    {
        Some(code) => Some(code.to_string()),
        None => domain_types::utils::get_card_issuer(ccard.card_number.peek())
            .ok()
            .and_then(|issuer| issuer.type_code())
            .map(|s| s.to_string()),
    };

    requests::PaymentInformation::Cards(Box::new(requests::CardPaymentInformation {
        card: requests::Card {
            number: ccard.card_number.clone(),
            expiration_month: ccard.card_exp_month.clone(),
            // HS-Direct passes the raw (2-digit) exp year through; match it for byte-parity.
            expiration_year: ccard.card_exp_year.clone(),
            security_code: ccard.card_cvc.clone(),
            card_type,
            type_selection_indicator: Some(TYPE_SELECTION_INDICATOR_PRIMARY.to_owned()),
        },
    }))
}

pub(super) fn build_auth_error_response(
    error_response: responses::BarclaycardErrorInformationResponse,
    http_code: u16,
) -> ErrorResponse {
    let detailed_error_info =
        format_error_details(error_response.error_information.details.as_ref());
    let reason = get_error_reason(
        error_response.error_information.message.clone(),
        detailed_error_info,
        None,
    );
    let error_message = error_response.error_information.reason;
    ErrorResponse {
        code: error_message
            .clone()
            .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string()),
        message: error_message
            .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string()),
        reason,
        status_code: http_code,
        attempt_status: None,
        connector_transaction_id: Some(error_response.id),
        network_advice_code: None,
        network_decline_code: None,
        network_error_message: None,
        typed_connector_response: None,
        raw_connector_response: None,
        raw_connector_request: None,
        typed_connector_request: None,
    }
}
