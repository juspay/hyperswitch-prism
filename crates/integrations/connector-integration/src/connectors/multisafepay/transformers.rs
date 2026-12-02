use crate::{types::ResponseRouterData, utils};
use common_enums::{AttemptStatus, RefundStatus};
use common_utils::consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE};
use common_utils::{pii::Email, types::MinorUnit};
use domain_types::errors::{ConnectorError, IntegrationError};
use domain_types::{
    connector_flow::{
        Authorize, Capture as CaptureFlow, ClientAuthenticationToken, PSync, RSync, Void,
    },
    connector_types::{
        ClientAuthenticationTokenData, ClientAuthenticationTokenRequestData,
        ConnectorSpecificClientAuthenticationResponse,
        MultisafepayClientAuthenticationResponse as MultisafepayClientAuthenticationResponseDomain,
        PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData, PaymentsCaptureData,
        PaymentsResponseData, PaymentsSyncData, RefundFlowData, RefundSyncData, RefundsData,
        RefundsResponseData, ResponseId,
    },
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    payment_method_data::{PaymentMethodDataTypes, RawCardNumber},
    router_data::{ConnectorSpecificConfig, ErrorResponse},
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, Secret};
use serde::{Deserialize, Serialize};

// ===== ENUMS =====

/// MultiSafepay order type
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Type {
    Direct,
    Redirect,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Capture {
    Manual,
}

/// MultiSafepay gateway identifiers
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Gateway {
    Visa,
    Mastercard,
    Amex,
    Maestro,
    #[serde(rename = "DINER")]
    DinersClub,
    Discover,
    #[serde(rename = "CREDITCARD")]
    CreditCard,
    #[serde(rename = "IDEAL")]
    Ideal,
    #[serde(rename = "PAYPAL")]
    PayPal,
    #[serde(rename = "GOOGLEPAY")]
    GooglePay,
    #[serde(rename = "ALIPAY")]
    AliPay,
    #[serde(rename = "WECHATPAY")]
    WeChatPay,
    #[serde(rename = "TRUSTLY")]
    Trustly,
    #[serde(rename = "GIROPAY")]
    Giropay,
    #[serde(rename = "SOFORT")]
    Sofort,
    #[serde(rename = "EPS")]
    Eps,
    #[serde(rename = "DIRECTBANK")]
    DirectBank,
    #[serde(rename = "MBWAY")]
    MbWay,
    #[serde(rename = "DIRDEB")]
    DirectDebit,
}

// ===== HELPER FUNCTIONS =====

/// Determines the order type based on payment method
/// Cards and certain payment methods use direct flow, others use redirect flow
fn get_order_type_from_payment_method<T: PaymentMethodDataTypes>(
    payment_method_data: &domain_types::payment_method_data::PaymentMethodData<T>,
) -> Result<Type, error_stack::Report<IntegrationError>> {
    use domain_types::payment_method_data::{BankRedirectData, PaymentMethodData, WalletData};

    let payment_type = match payment_method_data {
        PaymentMethodData::Card(_) => Type::Direct,
        PaymentMethodData::MandatePayment => Type::Direct,
        PaymentMethodData::Wallet(ref wallet_data) => match wallet_data {
            WalletData::GooglePay(_) => Type::Direct,
            WalletData::PaypalRedirect(_) => Type::Redirect,
            WalletData::AliPayRedirect(_) => Type::Redirect,
            WalletData::WeChatPayRedirect(_) => Type::Redirect,
            WalletData::MbWayRedirect(_) => Type::Redirect,
            WalletData::AliPayQr(_)
            | WalletData::AliPayHkRedirect(_)
            | WalletData::AmazonPayRedirect(_)
            | WalletData::BluecodeRedirect {}
            | WalletData::MomoRedirect(_)
            | WalletData::KakaoPayRedirect(_)
            | WalletData::GoPayRedirect(_)
            | WalletData::GcashRedirect(_)
            | WalletData::ApplePay(_)
            | WalletData::ApplePayRedirect(_)
            | WalletData::ApplePayThirdPartySdk(_)
            | WalletData::DanaRedirect {}
            | WalletData::GrabpayRedirect {}
            | WalletData::GooglePayRedirect(_)
            | WalletData::GooglePayThirdPartySdk(_)
            | WalletData::MobilePayRedirect(_)
            | WalletData::PaypalSdk(_)
            | WalletData::Paze(_)
            | WalletData::SamsungPay(_)
            | WalletData::TwintRedirect {}
            | WalletData::VippsRedirect {}
            | WalletData::TouchNGoRedirect(_)
            | WalletData::WeChatPayQr(_)
            | WalletData::CashappQr(_)
            | WalletData::SwishQr(_)
            | WalletData::Mifinity(_)
            | WalletData::RevolutPay(_)
            | WalletData::MbWay(_)
            | WalletData::Satispay(_)
            | WalletData::SatispayIntent(_)
            | WalletData::SatispayQr(_)
            | WalletData::Wero(_)
            | WalletData::LazyPayRedirect(_)
            | WalletData::PhonePeRedirect(_)
            | WalletData::BillDeskRedirect(_)
            | WalletData::CashfreeRedirect(_)
            | WalletData::PayURedirect(_)
            | WalletData::EaseBuzzRedirect(_)
            | WalletData::PaymayaRedirect(_)
            | WalletData::AliPayPlusRedirect {}
            | WalletData::BoostRedirect {}
            | WalletData::PayhereRedirect {}
            | WalletData::QwikcilverWalletDirect(_)
            | WalletData::Skrill(_)
            | WalletData::Neteller(_) => Err(IntegrationError::NotImplemented(
                utils::get_unimplemented_payment_method_error_message("multisafepay"),
                Default::default(),
            ))
            .attach_printable("Wallet payment method not supported")?,
        },
        PaymentMethodData::BankRedirect(ref bank_data) => match bank_data {
            BankRedirectData::Giropay { .. } => Type::Redirect,
            BankRedirectData::Ideal { .. } => Type::Direct,
            BankRedirectData::Trustly { .. } => Type::Redirect,
            BankRedirectData::Eps { .. } => Type::Redirect,
            BankRedirectData::Sofort { .. } => Type::Redirect,
            BankRedirectData::BancontactCard { .. }
            | BankRedirectData::BancontactIntent { .. }
            | BankRedirectData::BancontactQr { .. }
            | BankRedirectData::Bizum { .. }
            | BankRedirectData::Blik { .. }
            | BankRedirectData::Eft { .. }
            | BankRedirectData::Interac { .. }
            | BankRedirectData::OnlineBankingCzechRepublic { .. }
            | BankRedirectData::OnlineBankingFinland { .. }
            | BankRedirectData::OnlineBankingPoland { .. }
            | BankRedirectData::OnlineBankingSlovakia { .. }
            | BankRedirectData::OpenBankingUk { .. }
            | BankRedirectData::Przelewy24 { .. }
            | BankRedirectData::OnlineBankingFpx { .. }
            | BankRedirectData::OnlineBankingThailand { .. }
            | BankRedirectData::LocalBankRedirect {}
            | BankRedirectData::OpenBanking { .. }
            | BankRedirectData::Netbanking { .. } => Err(IntegrationError::NotImplemented(
                utils::get_unimplemented_payment_method_error_message("multisafepay"),
                Default::default(),
            ))
            .attach_printable("Bank redirect payment method not supported")?,
        },
        PaymentMethodData::PayLater(_) => Type::Redirect,
        PaymentMethodData::BankDebit(_) => Type::Direct,
        PaymentMethodData::BankTransfer(_)
        | PaymentMethodData::CardRedirect(_)
        | PaymentMethodData::Crypto(_)
        | PaymentMethodData::Reward
        | PaymentMethodData::RealTimePayment(_)
        | PaymentMethodData::CardWithNoCvc(_)
        | PaymentMethodData::MobilePayment(_)
        | PaymentMethodData::Upi(_)
        | PaymentMethodData::Voucher(_)
        | PaymentMethodData::GiftCard(_)
        | PaymentMethodData::OpenBanking(_)
        | PaymentMethodData::PaymentMethodToken(_)
        | PaymentMethodData::NetworkToken(_)
        | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
        | PaymentMethodData::CardDetailsForNetworkTransactionId(_) => {
            Err(IntegrationError::NotImplemented(
                utils::get_unimplemented_payment_method_error_message("multisafepay"),
                Default::default(),
            ))
            .attach_printable("Payment method not supported")?
        }
    };

    Ok(payment_type)
}

/// Maps CardNetwork enum to MultiSafepay gateway identifier
/// Returns None for unrecognized networks to trigger fallback to card number detection
fn card_network_to_gateway(network: &common_enums::CardNetwork) -> Option<Gateway> {
    match network {
        common_enums::CardNetwork::Visa => Some(Gateway::Visa),
        common_enums::CardNetwork::Mastercard => Some(Gateway::Mastercard),
        common_enums::CardNetwork::AmericanExpress => Some(Gateway::Amex),
        common_enums::CardNetwork::Maestro => Some(Gateway::Maestro),
        common_enums::CardNetwork::DinersClub => Some(Gateway::DinersClub),
        common_enums::CardNetwork::Discover => Some(Gateway::Discover),
        // Unknown card networks will fall through to card number detection
        common_enums::CardNetwork::Interac
        | common_enums::CardNetwork::JCB
        | common_enums::CardNetwork::UnionPay
        | common_enums::CardNetwork::RuPay
        | common_enums::CardNetwork::CartesBancaires
        | common_enums::CardNetwork::Star
        | common_enums::CardNetwork::Pulse
        | common_enums::CardNetwork::Accel
        | common_enums::CardNetwork::Nyce
        | common_enums::CardNetwork::Prop
        | common_enums::CardNetwork::PrivateLabel
        | common_enums::CardNetwork::Dinacard
        | common_enums::CardNetwork::MyDebit
        | common_enums::CardNetwork::AirPlus
        | common_enums::CardNetwork::Aurore
        | common_enums::CardNetwork::EftposAustralia
        | common_enums::CardNetwork::GeCapital
        | common_enums::CardNetwork::Uatp => None,
    }
}

/// Maps CardIssuer (from card number analysis) to MultiSafepay gateway identifier
/// Returns None for unsupported card types to trigger CREDITCARD fallback
fn card_issuer_to_gateway(issuer: domain_types::utils::CardIssuer) -> Option<Gateway> {
    match issuer {
        domain_types::utils::CardIssuer::Visa => Some(Gateway::Visa),
        domain_types::utils::CardIssuer::Master => Some(Gateway::Mastercard),
        domain_types::utils::CardIssuer::AmericanExpress => Some(Gateway::Amex),
        domain_types::utils::CardIssuer::Maestro => Some(Gateway::Maestro),
        domain_types::utils::CardIssuer::DinersClub => Some(Gateway::DinersClub),
        domain_types::utils::CardIssuer::Discover => Some(Gateway::Discover),
        // Unsupported card types will use CREDITCARD fallback
        domain_types::utils::CardIssuer::JCB
        | domain_types::utils::CardIssuer::CarteBlanche
        | domain_types::utils::CardIssuer::UnionPay
        | domain_types::utils::CardIssuer::CartesBancaires => None,
    }
}

/// Maps payment method data to MultiSafepay gateway identifier
/// Uses three-tier detection for cards: card_network metadata -> card number analysis -> CREDITCARD fallback
fn get_gateway_from_payment_method<T: PaymentMethodDataTypes>(
    payment_method_data: &domain_types::payment_method_data::PaymentMethodData<T>,
) -> Result<Gateway, error_stack::Report<IntegrationError>> {
    use domain_types::payment_method_data::{BankRedirectData, PaymentMethodData, WalletData};

    let gateway = match payment_method_data {
        PaymentMethodData::Card(card_data) => {
            // Tier 1: Try to use card_network metadata (fast path)
            if let Some(ref network) = card_data.card_network {
                if let Some(gateway) = card_network_to_gateway(network) {
                    return Ok(gateway);
                }
            }

            // Tier 2: Try to detect from card number (more reliable)
            if let Ok(card_number_str) = get_card_number_string(&card_data.card_number) {
                if let Ok(issuer) = domain_types::utils::get_card_issuer(&card_number_str) {
                    if let Some(gateway) = card_issuer_to_gateway(issuer) {
                        return Ok(gateway);
                    }
                }
            }

            // Tier 3: Final fallback for unsupported or undetectable card types
            Gateway::CreditCard
        }
        PaymentMethodData::BankRedirect(ref bank_data) => match bank_data {
            BankRedirectData::Ideal { .. } => Gateway::Ideal,
            BankRedirectData::Giropay { .. } => Gateway::Giropay,
            BankRedirectData::Trustly { .. } => Gateway::Trustly,
            BankRedirectData::Eps { .. } => Gateway::Eps,
            BankRedirectData::Sofort { .. } => Gateway::Sofort,
            BankRedirectData::BancontactCard { .. }
            | BankRedirectData::BancontactIntent { .. }
            | BankRedirectData::BancontactQr { .. }
            | BankRedirectData::Bizum { .. }
            | BankRedirectData::Blik { .. }
            | BankRedirectData::Eft { .. }
            | BankRedirectData::Interac { .. }
            | BankRedirectData::OnlineBankingCzechRepublic { .. }
            | BankRedirectData::OnlineBankingFinland { .. }
            | BankRedirectData::OnlineBankingPoland { .. }
            | BankRedirectData::OnlineBankingSlovakia { .. }
            | BankRedirectData::OpenBankingUk { .. }
            | BankRedirectData::Przelewy24 { .. }
            | BankRedirectData::OnlineBankingFpx { .. }
            | BankRedirectData::OnlineBankingThailand { .. }
            | BankRedirectData::LocalBankRedirect {}
            | BankRedirectData::OpenBanking { .. }
            | BankRedirectData::Netbanking { .. } => Err(IntegrationError::NotImplemented(
                utils::get_unimplemented_payment_method_error_message("multisafepay"),
                Default::default(),
            ))
            .attach_printable("Bank redirect payment method not supported")?,
        },
        PaymentMethodData::Wallet(ref wallet_data) => match wallet_data {
            WalletData::GooglePay(_) => Gateway::GooglePay,
            WalletData::PaypalRedirect(_) => Gateway::PayPal,
            WalletData::AliPayRedirect(_) => Gateway::AliPay,
            WalletData::WeChatPayRedirect(_) => Gateway::WeChatPay,
            WalletData::MbWayRedirect(_) => Gateway::MbWay,
            WalletData::AliPayQr(_)
            | WalletData::AliPayHkRedirect(_)
            | WalletData::AmazonPayRedirect(_)
            | WalletData::BluecodeRedirect {}
            | WalletData::MomoRedirect(_)
            | WalletData::KakaoPayRedirect(_)
            | WalletData::GoPayRedirect(_)
            | WalletData::GcashRedirect(_)
            | WalletData::ApplePay(_)
            | WalletData::ApplePayRedirect(_)
            | WalletData::ApplePayThirdPartySdk(_)
            | WalletData::DanaRedirect {}
            | WalletData::GrabpayRedirect {}
            | WalletData::GooglePayRedirect(_)
            | WalletData::GooglePayThirdPartySdk(_)
            | WalletData::MobilePayRedirect(_)
            | WalletData::PaypalSdk(_)
            | WalletData::Paze(_)
            | WalletData::SamsungPay(_)
            | WalletData::TwintRedirect {}
            | WalletData::VippsRedirect {}
            | WalletData::TouchNGoRedirect(_)
            | WalletData::WeChatPayQr(_)
            | WalletData::CashappQr(_)
            | WalletData::SwishQr(_)
            | WalletData::Mifinity(_)
            | WalletData::RevolutPay(_)
            | WalletData::MbWay(_)
            | WalletData::Satispay(_)
            | WalletData::SatispayIntent(_)
            | WalletData::SatispayQr(_)
            | WalletData::Wero(_)
            | WalletData::LazyPayRedirect(_)
            | WalletData::PhonePeRedirect(_)
            | WalletData::BillDeskRedirect(_)
            | WalletData::CashfreeRedirect(_)
            | WalletData::PayURedirect(_)
            | WalletData::EaseBuzzRedirect(_)
            | WalletData::PaymayaRedirect(_)
            | WalletData::AliPayPlusRedirect {}
            | WalletData::BoostRedirect {}
            | WalletData::PayhereRedirect {}
            | WalletData::QwikcilverWalletDirect(_)
            | WalletData::Skrill(_)
            | WalletData::Neteller(_) => Err(IntegrationError::NotImplemented(
                utils::get_unimplemented_payment_method_error_message("multisafepay"),
                Default::default(),
            ))
            .attach_printable("Wallet payment method not supported")?,
        },
        PaymentMethodData::BankDebit(ref bank_debit_data) => {
            use domain_types::payment_method_data::BankDebitData;
            match bank_debit_data {
                BankDebitData::SepaBankDebit { .. } => Gateway::DirectDebit,
                BankDebitData::AchBankDebit { .. }
                | BankDebitData::BecsBankDebit { .. }
                | BankDebitData::EftBankDebit { .. }
                | BankDebitData::BacsBankDebit { .. }
                | BankDebitData::SepaGuaranteedBankDebit { .. } => {
                    Err(IntegrationError::NotImplemented(
                        utils::get_unimplemented_payment_method_error_message("multisafepay"),
                        Default::default(),
                    ))
                    .attach_printable("Only SEPA bank debit is supported by MultiSafepay")?
                }
            }
        }
        PaymentMethodData::MandatePayment
        | PaymentMethodData::CardRedirect(_)
        | PaymentMethodData::PayLater(_)
        | PaymentMethodData::BankTransfer(_)
        | PaymentMethodData::Crypto(_)
        | PaymentMethodData::Reward
        | PaymentMethodData::RealTimePayment(_)
        | PaymentMethodData::CardWithNoCvc(_)
        | PaymentMethodData::MobilePayment(_)
        | PaymentMethodData::Upi(_)
        | PaymentMethodData::Voucher(_)
        | PaymentMethodData::GiftCard(_)
        | PaymentMethodData::OpenBanking(_)
        | PaymentMethodData::PaymentMethodToken(_)
        | PaymentMethodData::NetworkToken(_)
        | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
        | PaymentMethodData::CardDetailsForNetworkTransactionId(_) => {
            Err(IntegrationError::NotImplemented(
                utils::get_unimplemented_payment_method_error_message("multisafepay"),
                Default::default(),
            ))
            .attach_printable("Payment method not supported")?
        }
    };

    Ok(gateway)
}

/// Helper function to extract card number as string from RawCardNumber
/// For direct transactions, we need actual PCI data (DefaultPCIHolder), not vault tokens
fn get_card_number_string<T: PaymentMethodDataTypes>(
    card_number: &RawCardNumber<T>,
) -> Result<String, error_stack::Report<IntegrationError>> {
    // Serialize the card number and extract the string value
    // This works for both DefaultPCIHolder (cards::CardNumber) and VaultTokenHolder (String)
    let serialized = serde_json::to_value(card_number)
        .change_context(IntegrationError::RequestEncodingFailed {
            context: Default::default(),
        })
        .attach_printable("Failed to serialize card number")?;

    // Extract the string from the JSON value
    serialized
        .as_str()
        .map(|s| s.to_string())
        .ok_or(IntegrationError::RequestEncodingFailed {
            context: Default::default(),
        })
        .attach_printable("Card number is not a valid string")
}

/// Builds the gateway_info field based on the payment method type
/// For card payments: populates card details (card_number, expiry, cvc)
/// For SEPA direct debit: populates IBAN and account holder name
fn build_gateway_info<T: PaymentMethodDataTypes>(
    order_type: &Type,
    payment_method_data: &domain_types::payment_method_data::PaymentMethodData<T>,
    moto: bool,
    is_three_ds: bool,
    return_url: Option<&str>,
) -> Result<Option<MultisafepayGatewayInfo<T>>, error_stack::Report<IntegrationError>> {
    use common_utils::fp_utils::when;
    use domain_types::payment_method_data::{
        BankDebitData, GpayTokenizationData, PaymentMethodData, WalletData,
    };

    match (order_type, payment_method_data) {
        (Type::Direct, PaymentMethodData::Wallet(WalletData::GooglePay(wallet))) => {
            if matches!(wallet.tokenization_data, GpayTokenizationData::Decrypted(_)) {
                return Err(error_stack::report!(IntegrationError::NotImplemented(
                    utils::get_unimplemented_payment_method_error_message("multisafepay"),
                    Default::default(),
                ))
                .attach_printable(
                    "MultiSafepay direct Google Pay orders require the encrypted gateway token",
                ));
            }
            let token = wallet
                .tokenization_data
                .get_encrypted_google_pay_payment_data_mandatory()
                .change_context(IntegrationError::InvalidWalletToken {
                    wallet_name: "Google Pay".into(),
                    context: domain_types::errors::IntegrationErrorContext {
                        additional_context: Some(
                            "MultiSafepay requires an encrypted Google Pay gateway token"
                                .to_owned(),
                        ),
                        ..Default::default()
                    },
                })?;
            if token.token.trim().is_empty() || token.token_type != "PAYMENT_GATEWAY" {
                return Err(IntegrationError::InvalidWalletToken {
                    wallet_name: "Google Pay".into(),
                    context: domain_types::errors::IntegrationErrorContext {
                        additional_context: Some(
                            "MultiSafepay requires an encrypted Google Pay gateway token"
                                .to_owned(),
                        ),
                        ..Default::default()
                    },
                }
                .into());
            }
            Ok(Some(MultisafepayGatewayInfo::GooglePay(
                GooglePayGatewayInfo {
                    payment_token: Secret::new(token.token.clone()),
                },
            )))
        }
        (Type::Direct, PaymentMethodData::Card(card_data)) => {
            // Build gateway_info with card details
            // Format card expiry as YYMM (2-digit year + 2-digit month)
            let card_expiry_secret = card_data
                .get_card_expiry_year_month_2_digit_with_delimiter(String::new())
                .change_context(IntegrationError::RequestEncodingFailed {
                    context: Default::default(),
                })?;
            let card_expiry_str = card_expiry_secret.expose();

            // Vault token placeholders (e.g. "{{$card_exp_month}}") cannot be parsed as i64.
            // Multisafepay requires a numeric YYMM value, so proxy flows are not supported.
            when(card_expiry_str.contains("{{"), || {
                Err(error_stack::report!(IntegrationError::NotSupported {
                    message: "Multisafepay requires a numeric YYMM expiry value; vault token placeholders are not supported for proxy flows".to_string(),
                    connector: "Multisafepay",
                    context: Default::default(),
                }))
            })?;

            let card_expiry_date = card_expiry_str.parse::<i64>().change_context(
                IntegrationError::RequestEncodingFailed {
                    context: Default::default(),
                },
            )?;

            Ok(Some(MultisafepayGatewayInfo::Card(GatewayInfo {
                card_number: card_data.card_number.clone(),
                card_expiry_date,
                card_cvc: card_data.card_cvc.clone(),
                card_holder_name: card_data.card_holder_name.clone(),
                flexible_3d: Some(is_three_ds),
                moto,
                term_url: if is_three_ds {
                    return_url.map(str::to_owned)
                } else {
                    None
                },
            })))
        }
        (Type::Direct, PaymentMethodData::BankDebit(bank_debit_data)) => match bank_debit_data {
            BankDebitData::SepaBankDebit {
                iban,
                bank_account_holder_name,
            } => {
                let account_holder = bank_account_holder_name
                    .clone()
                    .ok_or(IntegrationError::MissingRequiredField {
                        field_name: "bank_account_holder_name",
                        context: Default::default(),
                    })
                    .attach_printable("Account holder name is required for SEPA direct debit")?;

                Ok(Some(MultisafepayGatewayInfo::DirectDebit(
                    DirectDebitGatewayInfo {
                        account_id: iban.clone(),
                        account_holder_name: account_holder,
                        account_holder_iban: Some(iban.clone()),
                        emandate: None,
                    },
                )))
            }
            _ => Err(IntegrationError::NotImplemented(
                utils::get_unimplemented_payment_method_error_message("multisafepay"),
                Default::default(),
            ))
            .attach_printable("Payment method not supported")?,
        },
        _ => Ok(None),
    }
}

// ===== STATUS ENUMS =====

/// MultiSafepay payment status enum
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum MultisafepayPaymentStatus {
    Completed,
    Declined,
    #[default]
    Initialized,
    Void,
    Cancelled,
    Uncleared,
    Expired,
}

impl From<MultisafepayPaymentStatus> for AttemptStatus {
    fn from(status: MultisafepayPaymentStatus) -> Self {
        match status {
            MultisafepayPaymentStatus::Completed => Self::Charged,
            MultisafepayPaymentStatus::Declined => Self::Failure,
            MultisafepayPaymentStatus::Initialized => Self::AuthenticationPending,
            MultisafepayPaymentStatus::Uncleared => Self::Pending,
            MultisafepayPaymentStatus::Void | MultisafepayPaymentStatus::Cancelled => Self::Voided,
            MultisafepayPaymentStatus::Expired => Self::Expired,
        }
    }
}

/// MultiSafepay refund status enum
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub enum MultisafepayRefundStatus {
    Succeeded,
    Failed,
    #[default]
    Processing,
}

impl From<MultisafepayRefundStatus> for RefundStatus {
    fn from(status: MultisafepayRefundStatus) -> Self {
        match status {
            MultisafepayRefundStatus::Succeeded => Self::Success,
            MultisafepayRefundStatus::Failed => Self::Failure,
            MultisafepayRefundStatus::Processing => Self::Pending,
        }
    }
}

#[derive(Debug, Clone)]
pub struct MultisafepayAuthType {
    pub api_key: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for MultisafepayAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Multisafepay { api_key, .. } => Ok(Self {
                api_key: api_key.to_owned(),
            }),
            _ => Err(error_stack::report!(
                IntegrationError::FailedToObtainAuthType {
                    context: Default::default()
                }
            )),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultisafepayErrorResponse {
    pub success: bool,
    pub data: Option<serde_json::Value>,
    pub error_code: Option<i32>,
    pub error_info: Option<String>,
}

impl MultisafepayErrorResponse {
    pub fn into_error_response(self, status_code: u16) -> ErrorResponse {
        ErrorResponse {
            status_code,
            code: self
                .error_code
                .map(|code| code.to_string())
                .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
            message: self
                .error_info
                .clone()
                .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
            reason: self.error_info,
            attempt_status: Some(domain_types::router_data::FlowStatus::Payment(
                AttemptStatus::Failure,
            )),
            ..Default::default()
        }
    }
}

// ===== DIRECT TRANSACTION STRUCTURES =====

#[derive(Debug, Serialize)]
pub struct PaymentOptions {
    pub redirect_url: String,
    pub cancel_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notification_url: Option<String>,
}

#[derive(Debug, Default, Serialize)]
pub struct CustomerInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ip_address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<Email>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser: Option<CustomerBrowserInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address1: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address2: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zip_code: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub city: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<common_enums::CountryAlpha2>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub referrer: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct CustomerBrowserInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ip_address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub javascript_enabled: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub java_enabled: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen_color_depth: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen_height: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen_width: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accept_header: Option<String>,
}

impl From<&domain_types::router_request_types::BrowserInformation> for CustomerBrowserInfo {
    fn from(browser: &domain_types::router_request_types::BrowserInformation) -> Self {
        Self {
            ip_address: browser.ip_address.map(|ip| ip.to_string()),
            javascript_enabled: browser.java_script_enabled.map(u8::from),
            java_enabled: browser.java_enabled.map(u8::from),
            language: browser.language.clone(),
            screen_color_depth: browser.color_depth.map(|value| value.to_string()),
            screen_height: browser.screen_height.map(|value| value.to_string()),
            screen_width: browser.screen_width.map(|value| value.to_string()),
            time_zone: browser.time_zone.map(|value| value.to_string()),
            user_agent: browser.user_agent.clone(),
            accept_header: browser.accept_header.clone(),
        }
    }
}

impl CustomerBrowserInfo {
    fn for_authentication(
        browser: &domain_types::router_request_types::BrowserInformation,
    ) -> Result<Self, error_stack::Report<IntegrationError>> {
        browser.get_java_script_enabled()?;
        browser.get_java_enabled()?;
        browser.get_language()?;
        browser.get_color_depth()?;
        browser.get_screen_height()?;
        browser.get_screen_width()?;
        browser.get_time_zone()?;
        browser.get_user_agent()?;
        Ok(Self::from(browser))
    }
}

#[derive(Debug, Serialize)]
pub struct GatewayInfo<T: PaymentMethodDataTypes> {
    pub card_number: RawCardNumber<T>,
    pub card_expiry_date: i64, // Format: YYMM as integer
    pub card_cvc: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_holder_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flexible_3d: Option<bool>,
    pub moto: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub term_url: Option<String>,
}

/// Gateway info for SEPA Direct Debit transactions
#[derive(Debug, Serialize)]
pub struct DirectDebitGatewayInfo {
    pub account_id: Secret<String>,
    pub account_holder_name: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_holder_iban: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emandate: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct DeliveryObject {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address1: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub house_number: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zip_code: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub city: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<common_enums::CountryAlpha2>,
}

impl From<&domain_types::payment_address::AddressDetails> for DeliveryObject {
    fn from(address: &domain_types::payment_address::AddressDetails) -> Self {
        Self {
            first_name: address.get_optional_first_name(),
            last_name: address.get_optional_last_name(),
            address1: address.line1.clone(),
            house_number: address.get_optional_line2(),
            zip_code: address.zip.clone(),
            city: address.city.clone(),
            country: address.get_optional_country(),
        }
    }
}

// ===== PAYMENT REQUEST STRUCTURES =====

#[derive(Debug, Serialize)]
pub struct GooglePayGatewayInfo {
    pub payment_token: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum MultisafepayGatewayInfo<T: PaymentMethodDataTypes> {
    Card(GatewayInfo<T>),
    DirectDebit(DirectDebitGatewayInfo),
    GooglePay(GooglePayGatewayInfo),
}

#[derive(Debug, Serialize)]
pub struct MultisafepayPaymentsRequest<T: PaymentMethodDataTypes> {
    #[serde(rename = "type")]
    pub order_type: Type,
    pub order_id: String,
    pub gateway: Gateway,
    pub currency: common_enums::Currency,
    pub amount: MinorUnit,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capture: Option<Capture>,
    // Required fields for direct transactions
    pub payment_options: PaymentOptions,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub customer: Option<CustomerInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gateway_info: Option<MultisafepayGatewayInfo<T>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<DeliveryObject>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub days_active: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds_active: Option<i32>,
}

// The connector macro constructs `MultisafepayRouterData`; keep this adapter
// so the generated request path can reuse the canonical `&RouterDataV2` mapper.
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        crate::connectors::multisafepay::MultisafepayRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for MultisafepayPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        wrapper: crate::connectors::multisafepay::MultisafepayRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::try_from(&wrapper.router_data)
    }
}

// Keep the original implementation for backwards compatibility
impl<T: PaymentMethodDataTypes>
    TryFrom<
        &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
    > for MultisafepayPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<
            Authorize,
            PaymentFlowData,
            PaymentsAuthorizeData<T>,
            PaymentsResponseData,
        >,
    ) -> Result<Self, Self::Error> {
        let order_type = get_order_type_from_payment_method(&item.request.payment_method_data)?;
        let gateway = get_gateway_from_payment_method(&item.request.payment_method_data)?;

        let moto = matches!(
            item.request.payment_channel,
            Some(
                common_enums::PaymentChannel::MailOrder
                    | common_enums::PaymentChannel::TelephoneOrder
            )
        );

        // Build gateway_info based on payment method type
        let gateway_info = build_gateway_info(
            &order_type,
            &item.request.payment_method_data,
            moto,
            item.resource_common_data.is_three_ds(),
            item.request.router_return_url.as_deref(),
        )?;

        let capture = match item.request.capture_method {
            Some(common_enums::CaptureMethod::Manual) => Some(Capture::Manual),
            None
            | Some(
                common_enums::CaptureMethod::Automatic
                | common_enums::CaptureMethod::SequentialAutomatic,
            ) => None,
            Some(
                common_enums::CaptureMethod::ManualMultiple
                | common_enums::CaptureMethod::Scheduled,
            ) => {
                return Err(IntegrationError::CaptureMethodNotSupported {
                    context: domain_types::errors::IntegrationErrorContext {
                        additional_context: Some(
                            "MultiSafepay supports automatic or single manual capture only"
                                .to_owned(),
                        ),
                        ..Default::default()
                    },
                }
                .into());
            }
        };

        let is_google_pay_direct = matches!(
            item.request.payment_method_data,
            domain_types::payment_method_data::PaymentMethodData::Wallet(
                domain_types::payment_method_data::WalletData::GooglePay(_)
            )
        );
        let requires_browser = (matches!(
            item.request.payment_method_data,
            domain_types::payment_method_data::PaymentMethodData::Card(_)
        ) && !moto)
            || (is_google_pay_direct && item.resource_common_data.is_three_ds());
        let browser = if requires_browser {
            Some(CustomerBrowserInfo::for_authentication(
                item.request.browser_info.as_ref().ok_or(
                    IntegrationError::MissingRequiredField {
                        field_name: "browser_info",
                        context: Default::default(),
                    },
                )?,
            )?)
        } else if is_google_pay_direct {
            item.request
                .browser_info
                .as_ref()
                .map(CustomerBrowserInfo::from)
        } else {
            None
        };

        let customer_data = item.request.customer.as_ref();
        let billing = item.resource_common_data.get_optional_billing();
        let billing_address = billing.and_then(|billing| billing.address.as_ref());
        let browser_info = item.request.browser_info.as_ref();
        let email = item
            .request
            .email
            .clone()
            .or_else(|| customer_data.and_then(|customer| customer.customer_email.clone()))
            .or_else(|| billing.and_then(|billing| billing.email.clone()));
        let customer = CustomerInfo {
            locale: item.request.locale.clone(),
            ip_address: browser_info
                .and_then(|browser| browser.ip_address)
                .map(|ip| ip.to_string()),
            browser,
            first_name: customer_data
                .and_then(|customer| customer.first_name.clone())
                .or_else(|| billing_address.and_then(|address| address.first_name.clone())),
            last_name: customer_data
                .and_then(|customer| customer.last_name.clone())
                .or_else(|| billing_address.and_then(|address| address.last_name.clone())),
            address1: billing_address.and_then(|address| address.line1.clone()),
            address2: billing_address.and_then(|address| address.line2.clone()),
            zip_code: billing_address.and_then(|address| address.zip.clone()),
            city: billing_address.and_then(|address| address.city.clone()),
            state: billing_address
                .map(|address| address.to_state_code_as_optional())
                .transpose()?
                .flatten(),
            country: billing_address.and_then(|address| address.country),
            phone: customer_data
                .and_then(|customer| customer.get_e123_phone_number())
                .or_else(|| billing.and_then(|billing| billing.get_e123_phone_number())),
            user_agent: browser_info.and_then(|browser| browser.user_agent.clone()),
            referrer: browser_info.and_then(|browser| browser.referer.clone()),
            reference: item
                .request
                .customer_id
                .as_ref()
                .or_else(|| customer_data.and_then(|customer| customer.customer_id.as_ref()))
                .or(item.resource_common_data.customer_id.as_ref())
                .map(|id| id.get_string_repr().to_string()),
            email,
        };

        // Build payment_options
        let payment_options = PaymentOptions {
            notification_url: item.request.webhook_url.clone(),
            redirect_url: item
                .request
                .router_return_url
                .clone()
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: "router_return_url",
                    context: Default::default(),
                })
                .attach_printable("Missing return URL for transaction")?,
            cancel_url: item
                .request
                .router_return_url
                .clone()
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: "router_return_url",
                    context: Default::default(),
                })
                .attach_printable("Missing cancel URL for transaction")?,
        };

        let delivery = item
            .resource_common_data
            .get_optional_shipping()
            .and_then(|shipping| shipping.address.as_ref())
            .map(DeliveryObject::from);

        Ok(Self {
            order_type,
            order_id: item
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            gateway,
            currency: item.request.currency,
            amount: item.request.money.amount(),
            capture,
            description: item.resource_common_data.get_description()?,
            payment_options,
            customer: Some(customer),
            gateway_info,
            delivery,
            days_active: None,
            seconds_active: None,
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum MultisafepayPaymentsResponse {
    Success(MultisafepaySuccessResponse),
    Error(MultisafepayErrorResponse),
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MultisafepaySuccessResponse {
    pub success: bool,
    pub data: MultisafepayResponseData,
}

impl<'de> Deserialize<'de> for MultisafepayPaymentsResponse {
    // The API uses a boolean `success` discriminator while success and error
    // payloads have different `data` shapes. Serde's untagged matching can
    // otherwise silently deserialize a successful response as the error variant.
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = serde_json::Value::deserialize(deserializer)?;
        let success = value
            .get("success")
            .and_then(serde_json::Value::as_bool)
            .ok_or_else(|| serde::de::Error::custom("expected a boolean success field"))?;

        if success {
            serde_json::from_value(value)
                .map(Self::Success)
                .map_err(serde::de::Error::custom)
        } else {
            serde_json::from_value(value)
                .map(Self::Error)
                .map_err(serde::de::Error::custom)
        }
    }
}

impl MultisafepayPaymentsResponse {
    fn into_result(self, status_code: u16) -> Result<MultisafepayResponseData, ErrorResponse> {
        match self {
            Self::Success(response) => Ok(response.data),
            Self::Error(error) => Err(error.into_error_response(status_code)),
        }
    }
}

// Type aliases for different flows to avoid duplicate templating structs in macros
pub type MultisafepayPaymentsSyncResponse = MultisafepayPaymentsResponse;
pub type MultisafepayCaptureResponse = MultisafepayPaymentsResponse;
pub type MultisafepayRefundSyncResponse = MultisafepayRefundResponse;

#[derive(Debug, Deserialize, Serialize)]
pub struct MultisafepayResponseData {
    pub order_id: Option<String>,
    pub payment_url: Option<String>,
    // transaction_id can be either a string or integer in different responses
    #[serde(deserialize_with = "deserialize_transaction_id", default)]
    pub transaction_id: Option<String>,
    #[serde(default)]
    pub status: MultisafepayPaymentStatus,
    pub financial_status: Option<String>,
    pub amount: Option<MinorUnit>,
    pub currency: Option<common_enums::Currency>,
}

impl MultisafepayResponseData {
    fn connector_id(&self) -> Option<String> {
        self.transaction_id
            .clone()
            .filter(|id| !id.trim().is_empty())
            .or_else(|| self.order_id.clone().filter(|id| !id.trim().is_empty()))
    }

    fn attempt_status(&self, capture_method: Option<common_enums::CaptureMethod>) -> AttemptStatus {
        if matches!(self.status, MultisafepayPaymentStatus::Completed)
            && matches!(capture_method, Some(common_enums::CaptureMethod::Manual))
            && self.financial_status.as_deref() != Some("completed")
        {
            AttemptStatus::Authorized
        } else {
            self.status.clone().into()
        }
    }

    fn redirection_data(
        &self,
        http_code: u16,
    ) -> Result<
        Option<Box<domain_types::router_response_types::RedirectForm>>,
        error_stack::Report<ConnectorError>,
    > {
        if matches!(self.status, MultisafepayPaymentStatus::Initialized) {
            self.payment_url
                .as_ref()
                .filter(|url| !url.is_empty())
                .map(|url| {
                    let url = url::Url::parse(url)
                        .change_context(ConnectorError::response_handling_failed(http_code))?;
                    Ok(Box::new(
                        domain_types::router_response_types::RedirectForm::from((
                            url,
                            common_utils::Method::Get,
                        )),
                    ))
                })
                .transpose()
        } else {
            Ok(None)
        }
    }
}

// Custom deserializer to handle transaction_id as either string or integer
fn deserialize_transaction_id<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize;
    let value: Option<serde_json::Value> = Option::deserialize(deserializer)?;
    match value {
        None => Ok(None),
        Some(serde_json::Value::String(id)) => Ok(Some(id)),
        Some(serde_json::Value::Number(id)) if id.is_u64() => Ok(Some(id.to_string())),
        _ => Err(serde::de::Error::custom(
            "expected transaction_id to be an unsigned integer or string",
        )),
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<MultisafepayPaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<MultisafepayPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response_data = match item.response.into_result(item.http_code) {
            Ok(data) => data,
            Err(error) => {
                return Ok(Self {
                    response: Err(error),
                    resource_common_data: PaymentFlowData {
                        status: AttemptStatus::Failure,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                });
            }
        };

        let status = response_data.attempt_status(item.router_data.request.capture_method);

        let redirection_data = response_data.redirection_data(item.http_code)?;

        let transaction_id = response_data.connector_id().unwrap_or_else(|| {
            item.router_data
                .resource_common_data
                .connector_request_reference_id
                .clone()
        });

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(transaction_id),
                redirection_data,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: response_data.order_id.clone(),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

// PSync Response Transformer - Reuses MultisafepayPaymentsResponse structure
impl TryFrom<ResponseRouterData<MultisafepayPaymentsResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<MultisafepayPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response_data = match item.response.into_result(item.http_code) {
            Ok(data) => data,
            Err(error) => {
                return Ok(Self {
                    response: Err(error),
                    resource_common_data: PaymentFlowData {
                        status: AttemptStatus::Failure,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                });
            }
        };

        let status = response_data.attempt_status(item.router_data.request.capture_method);
        let redirection_data = response_data.redirection_data(item.http_code)?;

        let transaction_id = response_data
            .connector_id()
            .or_else(|| {
                item.router_data
                    .request
                    .connector_transaction_id
                    .get_connector_transaction_id()
                    .ok()
            })
            .ok_or_else(|| ConnectorError::response_handling_failed(item.http_code))?;

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(transaction_id),
                redirection_data,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: response_data.order_id.clone(),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

// ===== CAPTURE FLOW =====

#[derive(Debug, Serialize)]
pub struct MultisafepayCaptureRequest {
    pub amount: MinorUnit,
    pub new_order_status: MultisafepayPaymentStatus,
}

impl TryFrom<&RouterDataV2<CaptureFlow, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>>
    for MultisafepayCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<
            CaptureFlow,
            PaymentFlowData,
            PaymentsCaptureData,
            PaymentsResponseData,
        >,
    ) -> Result<Self, Self::Error> {
        if item.request.capture_money.amount().get_amount_as_i64() < 0 {
            return Err(IntegrationError::InvalidDataFormat {
                field_name: "amount_to_capture",
                context: Default::default(),
            }
            .into());
        }

        Ok(Self {
            amount: item.request.capture_money.amount(),
            new_order_status: MultisafepayPaymentStatus::Completed,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        crate::connectors::multisafepay::MultisafepayRouterData<
            RouterDataV2<CaptureFlow, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for MultisafepayCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        wrapper: crate::connectors::multisafepay::MultisafepayRouterData<
            RouterDataV2<CaptureFlow, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::try_from(&wrapper.router_data)
    }
}

impl TryFrom<ResponseRouterData<MultisafepayCaptureResponse, Self>>
    for RouterDataV2<CaptureFlow, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<MultisafepayCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let data = match item.response.into_result(item.http_code) {
            Ok(data) => data,
            Err(mut error) => {
                error.attempt_status = Some(domain_types::router_data::FlowStatus::Payment(
                    AttemptStatus::CaptureFailed,
                ));
                return Ok(Self {
                    response: Err(error),
                    resource_common_data: PaymentFlowData {
                        status: AttemptStatus::CaptureFailed,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                });
            }
        };
        let capture_id = data
            .connector_id()
            .ok_or_else(|| ConnectorError::response_handling_failed(item.http_code))?;
        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(capture_id),
                connector_response_reference_id: data.order_id,
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status: AttemptStatus::Charged,
                captured_money: Some(item.router_data.request.capture_money.clone()),
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

// ===== CANCEL AUTHORIZED ORDER =====

#[derive(Debug, Serialize)]
pub struct MultisafepayVoidRequest {
    pub status: MultisafepayPaymentStatus,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl TryFrom<&RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>>
    for MultisafepayVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
    ) -> Result<Self, Self::Error> {
        let reason = item
            .request
            .cancellation_reason
            .as_ref()
            .filter(|reason| !reason.trim().is_empty())
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "cancellation_reason",
                context: Default::default(),
            })?;
        Ok(Self {
            status: MultisafepayPaymentStatus::Cancelled,
            reason: reason.clone(),
            description: item.resource_common_data.description.clone(),
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        crate::connectors::multisafepay::MultisafepayRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for MultisafepayVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        wrapper: crate::connectors::multisafepay::MultisafepayRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::try_from(&wrapper.router_data)
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum MultisafepayVoidResponse {
    Cancellation {
        success: bool,
        data: MultisafepayVoidResponseData,
        error_code: Option<i32>,
        error_info: Option<String>,
    },
    Error(MultisafepayErrorResponse),
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MultisafepayVoidResponseData {
    pub success: bool,
    pub order_id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_transaction_id")]
    pub transaction_id: Option<String>,
}

impl TryFrom<ResponseRouterData<MultisafepayVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<MultisafepayVoidResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let result = match item.response {
            MultisafepayVoidResponse::Cancellation {
                success: true,
                data,
                ..
            } if data.success => Ok(data),
            MultisafepayVoidResponse::Cancellation {
                error_code,
                error_info,
                ..
            } => Err(MultisafepayErrorResponse {
                success: false,
                data: None,
                error_code,
                error_info: error_info.or_else(|| Some("Cancellation was not successful".into())),
            }
            .into_error_response(item.http_code)),
            MultisafepayVoidResponse::Error(error) => {
                if error.success {
                    return Err(ConnectorError::response_handling_failed(item.http_code).into());
                }
                Err(error.into_error_response(item.http_code))
            }
        };
        let data = match result {
            Ok(data) => data,
            Err(mut error) => {
                error.attempt_status = Some(domain_types::router_data::FlowStatus::Payment(
                    AttemptStatus::VoidFailed,
                ));
                return Ok(Self {
                    response: Err(error),
                    resource_common_data: PaymentFlowData {
                        status: AttemptStatus::VoidFailed,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                });
            }
        };
        let transaction_id = data
            .transaction_id
            .filter(|id| !id.trim().is_empty())
            .or_else(|| data.order_id.clone().filter(|id| !id.trim().is_empty()))
            .ok_or_else(|| ConnectorError::response_handling_failed(item.http_code))?;
        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(transaction_id),
                connector_response_reference_id: data.order_id,
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status: AttemptStatus::Voided,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

// ===== REFUND FLOW STRUCTURES =====

#[derive(Debug, Serialize)]
pub struct MultisafepayRefundRequest {
    pub currency: common_enums::Currency,
    pub amount: MinorUnit,
}

// Implementation for macro-generated wrapper type
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        crate::connectors::multisafepay::MultisafepayRouterData<
            RouterDataV2<
                domain_types::connector_flow::Refund,
                RefundFlowData,
                RefundsData,
                RefundsResponseData,
            >,
            T,
        >,
    > for MultisafepayRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        wrapper: crate::connectors::multisafepay::MultisafepayRouterData<
            RouterDataV2<
                domain_types::connector_flow::Refund,
                RefundFlowData,
                RefundsData,
                RefundsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let item = &wrapper.router_data;
        Ok(Self {
            currency: item.request.currency,
            amount: item.request.refund_money.amount(),
        })
    }
}

// Keep the original implementation for backwards compatibility
impl<F> TryFrom<&RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>>
    for MultisafepayRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            currency: item.request.currency,
            amount: item.request.refund_money.amount(),
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MultisafepayRefundResponse {
    pub success: bool,
    pub data: MultisafepayRefundData,
}

#[derive(Debug, Deserialize, Serialize, Default, Clone)]
pub struct MultisafepayRefundData {
    pub transaction_id: i64,
    pub refund_id: i64,
    pub order_id: Option<String>,
    pub error_code: Option<i32>,
    pub error_info: Option<String>,
}

impl<F> TryFrom<ResponseRouterData<MultisafepayRefundResponse, Self>>
    for RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<MultisafepayRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let refund_status = if item.response.success {
            MultisafepayRefundStatus::Succeeded
        } else {
            MultisafepayRefundStatus::Failed
        };

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: item.response.data.refund_id.to_string(),
                refund_status: refund_status.into(),
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
}

// Refund Sync Response - Uses MultisafepayRefundResponse
impl TryFrom<ResponseRouterData<MultisafepayRefundResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<MultisafepayRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let refund_status = if item.response.success {
            MultisafepayRefundStatus::Succeeded
        } else {
            MultisafepayRefundStatus::Failed
        };

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id: item.response.data.refund_id.to_string(),
                refund_status: refund_status.into(),
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data
        })
    }
}

// ===== CLIENT AUTHENTICATION TOKEN FLOW STRUCTURES =====

/// Response from the /auth/api_token endpoint for client-side Payment Components.
/// The API token is used to encrypt sensitive payment details from a customer's device.
/// Tokens are active for 600 seconds.
#[derive(Debug, Deserialize, Serialize)]
pub struct MultisafepayClientAuthResponse {
    pub success: bool,
    pub data: MultisafepayClientAuthData,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MultisafepayClientAuthData {
    pub api_token: Secret<String>,
}

impl TryFrom<ResponseRouterData<MultisafepayClientAuthResponse, Self>>
    for RouterDataV2<
        ClientAuthenticationToken,
        MerchantAuthenticationFlowData,
        ClientAuthenticationTokenRequestData,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<MultisafepayClientAuthResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;

        let session_data = ClientAuthenticationTokenData::ConnectorSpecific(Box::new(
            ConnectorSpecificClientAuthenticationResponse::Multisafepay(
                MultisafepayClientAuthenticationResponseDomain {
                    api_token: response.data.api_token,
                },
            ),
        ));

        Ok(Self {
            response: Ok(PaymentsResponseData::ClientAuthenticationTokenResponse {
                session_data,
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}

// ===== VOID FLOW STRUCTURES =====
// Void flow not implemented - MultiSafepay doesn't support void
// (requires manual capture support which MultiSafepay doesn't provide)
