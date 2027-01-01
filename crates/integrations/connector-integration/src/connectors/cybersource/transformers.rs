use base64::Engine;
use josekit::jwt;

use common_utils::{
    consts,
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    ext_traits::{BytesExt, OptionExt, ValueExt},
    pii,
    types::{SemanticVersion, StringMajorUnit},
};

use crate::{connectors::cybersource::CybersourceRouterData, types::ResponseRouterData, utils};
use cards;
use domain_types::{
    connector_flow::{
        Authenticate, Authorize, Capture, ClientAuthenticationToken, IncrementalAuthorization,
        PostAuthenticate, PreAuthenticate, RepeatPayment, SetupMandate, Void, VoidPC,
    },
    connector_types::{
        BillingDescriptor, ClientAuthenticationTokenData, ClientAuthenticationTokenRequestData,
        ConnectorSpecificClientAuthenticationResponse,
        CybersourceClientAuthenticationResponse as CybersourceClientAuthenticationResponseDomain,
        DeviceChannel, L2L3Data, MandateReference, MandateReferenceId, PaymentFlowData,
        PaymentVoidData, PaymentsAuthenticateData, PaymentsAuthorizeData,
        PaymentsCancelPostCaptureData, PaymentsCaptureData, PaymentsIncrementalAuthorizationData,
        PaymentsPostAuthenticateData, PaymentsPreAuthenticateData, PaymentsResponseData,
        PaymentsSyncData, RecurringMandateData, RefundFlowData, RefundSyncData, RefundsData,
        RefundsResponseData, RepeatPaymentData, ResponseId, SetupMandateRequestData,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    payment_address::Address,
    payment_method_data::{
        self, ApplePayDecryptedData, ApplePayWalletData, CardDetailsForNetworkTransactionId,
        GooglePayDecryptedData, GooglePayWalletData, NetworkTokenData, PaymentMethodData,
        PaymentMethodDataTypes, RawCardNumber, SamsungPayWalletData, WalletData,
    },
    router_data::{
        AdditionalPaymentMethodConnectorResponse, ConnectorSpecificConfig, ErrorResponse,
        FlowStatus, PazeDecryptedData,
    },
    router_data_v2::RouterDataV2,
    router_request_types,
    router_response_types::{RedirectForm, Response},
    utils::{to_currency_base_unit, CardIssuer},
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};
pub const BASE64_ENGINE: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;
/// Cybersource Flex Microform client version. The legacy "0.11" is rejected with
/// "Invalid Client Version"; "v2.0" is the current value.
pub const FLEX_MICROFORM_CLIENT_VERSION: &str = "v2.0";
pub const REFUND_VOIDED: &str = "Refund request has been voided.";
const CYBERSOURCE_STATE_MAX_LENGTH: usize = 20;

fn card_issuer_to_string(card_issuer: CardIssuer) -> String {
    let card_type = match card_issuer {
        CardIssuer::AmericanExpress => "003",
        CardIssuer::Master => "002",
        //"042" is the type code for Masetro Cards(International). For Maestro Cards(UK-Domestic) the mapping should be "024"
        CardIssuer::Maestro => "042",
        CardIssuer::Visa => "001",
        CardIssuer::Discover => "004",
        CardIssuer::DinersClub => "005",
        CardIssuer::CarteBlanche => "006",
        CardIssuer::JCB => "007",
        CardIssuer::CartesBancaires => "036",
        CardIssuer::UnionPay => "062",
    };
    card_type.to_string()
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct CybersourceConnectorMetadataObject {
    pub disable_avs: Option<bool>,
    pub disable_cvn: Option<bool>,
}

impl TryFrom<&Option<pii::SecretSerdeValue>> for CybersourceConnectorMetadataObject {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(meta_data: &Option<pii::SecretSerdeValue>) -> Result<Self, Self::Error> {
        // Cybersource metadata is optional (all fields are optional), so treat an absent
        // metadata object as the default rather than a missing required field.
        match meta_data {
            Some(_) => utils::to_connector_meta_from_secret::<Self>(meta_data.clone())
                .change_context(IntegrationError::InvalidConnectorConfig {
                    config: "metadata",
                    context: Default::default(),
                }),
            None => Ok(Self::default()),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceZeroMandateRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    processing_information: ProcessingInformation,
    payment_information: PaymentInformation<T>,
    order_information: OrderInformationWithBill,
    client_reference_information: ClientReferenceInformation,
    #[serde(skip_serializing_if = "Option::is_none")]
    consumer_authentication_information: Option<CybersourceConsumerAuthInformation>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        CybersourceRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for CybersourceZeroMandateRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: CybersourceRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let email = item
            .router_data
            .resource_common_data
            .get_billing_email()
            .or(item.router_data.request.get_email())?;
        let bill_to = build_bill_to(
            item.router_data.resource_common_data.get_optional_billing(),
            email,
        )?;

        let order_information = OrderInformationWithBill {
            amount_details: Amount {
                tax_amount: None,
                discount_amount: None,
                duty_amount: None,
                freight_amount: None,
                total_amount: StringMajorUnit::zero(),
                currency: item.router_data.request.currency,
            },
            bill_to: Some(bill_to),
            ship_to: None,
            line_items: None,
            invoice_details: None,
        };
        let connector_merchant_config = CybersourceConnectorMetadataObject::try_from(
            &item.router_data.request.metadata.clone(),
        )?;

        let (action_list, action_token_types, authorization_options) = (
            Some(vec![CybersourceActionsList::TokenCreate]),
            Some(vec![
                CybersourceActionsTokenType::PaymentInstrument,
                CybersourceActionsTokenType::Customer,
            ]),
            Some(CybersourceAuthorizationOptions {
                initiator: Some(CybersourcePaymentInitiator {
                    initiator_type: Some(CybersourcePaymentInitiatorTypes::Customer),
                    credential_stored_on_file: Some(true),
                    stored_credential_used: None,
                }),
                merchant_initiated_transaction: None,
                ignore_avs_result: connector_merchant_config.disable_avs,
                ignore_cv_result: connector_merchant_config.disable_cvn,
            }),
        );

        let client_reference_information = ClientReferenceInformation {
            code: Some(
                item.router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
        };

        let (payment_information, solution) =
            match item.router_data.request.payment_method_data.clone() {
                PaymentMethodData::Card(ccard) => {
                    let card_type = match ccard
                        .card_network
                        .clone()
                        .and_then(get_cybersource_card_type)
                    {
                        Some(card_network) => Some(card_network.to_string()),
                        None => domain_types::utils::get_card_issuer(ccard.card_number.peek())
                            .ok()
                            .map(card_issuer_to_string),
                    };

                    (
                        PaymentInformation::Cards(Box::new(CardPaymentInformation {
                            card: Card {
                                number: ccard.card_number,
                                expiration_month: ccard.card_exp_month,
                                expiration_year: ccard.card_exp_year,
                                security_code: Some(ccard.card_cvc),
                                card_type,
                                type_selection_indicator: Some("1".to_owned()),
                            },
                        })),
                        None,
                    )
                }

                PaymentMethodData::Wallet(wallet_data) => match wallet_data {
                    WalletData::ApplePay(apple_pay_data) => match apple_pay_data
                        .payment_data
                        .get_decrypted_apple_pay_payment_data_optional()
                    {
                        Some(decrypt_data) => (
                            PaymentInformation::ApplePay(Box::new(ApplePayPaymentInformation {
                                tokenized_card: TokenizedCard {
                                    number: decrypt_data.clone().application_primary_account_number,
                                    cryptogram: Some(
                                        decrypt_data.clone().payment_data.online_payment_cryptogram,
                                    ),
                                    transaction_type: TransactionType::InApp,
                                    expiration_year: decrypt_data.get_four_digit_expiry_year(),
                                    expiration_month: decrypt_data.get_expiry_month(),
                                },
                            })),
                            Some(PaymentSolution::ApplePay),
                        ),
                        None => {
                            let apple_pay_encrypted_data = apple_pay_data
                                .payment_data
                                .get_encrypted_apple_pay_payment_data_mandatory()
                                .change_context(IntegrationError::MissingRequiredField {
                                    field_name: "Apple pay encrypted data",
                                    context: Default::default(),
                                })?;
                            (
                                PaymentInformation::ApplePayToken(Box::new(
                                    ApplePayTokenPaymentInformation {
                                        fluid_data: FluidData {
                                            value: Secret::from(apple_pay_encrypted_data.clone()),
                                            descriptor: Some(FLUID_DATA_DESCRIPTOR.to_string()),
                                        },
                                        tokenized_card: ApplePayTokenizedCard {
                                            transaction_type: TransactionType::InApp,
                                        },
                                    },
                                )),
                                Some(PaymentSolution::ApplePay),
                            )
                        }
                    },
                    WalletData::GooglePay(google_pay_data) => (
                        PaymentInformation::GooglePayToken(Box::new(
                            GooglePayTokenPaymentInformation {
                                fluid_data: FluidData {
                                    value: Secret::from(
                                        BASE64_ENGINE.encode(
                                            google_pay_data
                                                .tokenization_data
                                                .get_encrypted_google_pay_token()
                                                .change_context(
                                                    IntegrationError::MissingRequiredField {
                                                        field_name: "gpay wallet_token",
                                                        context: Default::default(),
                                                    },
                                                )?,
                                        ),
                                    ),
                                    descriptor: None,
                                },
                                tokenized_card: GooglePayTokenizedCard {
                                    transaction_type: TransactionType::InApp,
                                },
                            },
                        )),
                        Some(PaymentSolution::GooglePay),
                    ),
                    WalletData::SamsungPay(samsung_pay_data) => (
                        (get_samsung_pay_payment_information(&samsung_pay_data)
                            .attach_printable("Failed to get samsung pay payment information")?),
                        Some(PaymentSolution::SamsungPay),
                    ),
                    WalletData::AliPayQr(_)
                    | WalletData::AliPayRedirect(_)
                    | WalletData::AliPayHkRedirect(_)
                    | WalletData::AliPayHkQr(_)
                    | WalletData::AmazonPayRedirect(_)
                    | WalletData::BluecodeRedirect {}
                    | WalletData::MomoRedirect(_)
                    | WalletData::KakaoPayRedirect(_)
                    | WalletData::GoPayRedirect(_)
                    | WalletData::GcashRedirect(_)
                    | WalletData::ApplePayRedirect(_)
                    | WalletData::ApplePayThirdPartySdk(_)
                    | WalletData::DanaRedirect {}
                    | WalletData::LinePayRedirect {}
                    | WalletData::GrabpayRedirect {}
                    | WalletData::GooglePayRedirect(_)
                    | WalletData::GooglePayThirdPartySdk(_)
                    | WalletData::MbWayRedirect(_)
                    | WalletData::MobilePayRedirect(_)
                    | WalletData::PaypalRedirect(_)
                    | WalletData::PaypalSdk(_)
                    | WalletData::Paze(_)
                    | WalletData::TwintRedirect {}
                    | WalletData::VippsRedirect {}
                    | WalletData::TouchNGoRedirect(_)
                    | WalletData::WeChatPayRedirect(_)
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
                    | WalletData::Masterpass {}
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
                    | WalletData::Neteller(_)
                    | WalletData::PaypayRedirect(_)
                    | WalletData::NaverpayRedirect(_)
                    | WalletData::TruemoneyWalletRedirect(_)
                    | WalletData::TruemoneyWalletQr(_)
                    | WalletData::RabbitLinePayRedirect(_)
                    | WalletData::RabbitLinePayQr(_) => {
                        Err(error_stack::report!(IntegrationError::NotSupported {
                            message:
                                domain_types::utils::get_unimplemented_payment_method_error_message(
                                    "Cybersource"
                                ),
                            connector: "Cybersource",
                            context: Default::default(),
                        }))?
                    }
                },
                PaymentMethodData::CardRedirect(_)
                | PaymentMethodData::PayLater(_)
                | PaymentMethodData::BankRedirect(_)
                | PaymentMethodData::BankDebit(_)
                | PaymentMethodData::BankTransfer(_)
                | PaymentMethodData::Crypto(_)
                | PaymentMethodData::MandatePayment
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
                | PaymentMethodData::WalletProxy(_)
                | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
                | PaymentMethodData::CardDetailsForNetworkTransactionId(_) => {
                    Err(error_stack::report!(IntegrationError::NotSupported {
                        message:
                            domain_types::utils::get_unimplemented_payment_method_error_message(
                                "Cybersource"
                            ),
                        connector: "Cybersource",
                        context: Default::default(),
                    }))?
                }
            };

        // When external 3DS authentication data is present the request carries a
        // cryptogram, so `commerceIndicator` must declare the authenticated
        // network-specific value (`vbv`, `spa`, ...). Leaving it at "internet"
        // contradicts the cryptogram and the issuer declines with a Mastercard
        // "Policy" response (processorInformation.responseCode 82).
        let commerce_indicator_for_external_authentication =
            match &item.router_data.request.payment_method_data {
                PaymentMethodData::Card(ccard) => item
                    .router_data
                    .request
                    .authentication_data
                    .as_ref()
                    .and_then(|authn_data| {
                        authn_data.eci.clone().map(|eci| {
                            get_commerce_indicator_for_external_authentication(
                                ccard
                                    .card_network
                                    .as_ref()
                                    .map(|network| network.to_string()),
                                eci,
                            )
                        })
                    }),
                _ => None,
            };

        let processing_information = ProcessingInformation {
            capture: Some(false),
            capture_options: None,
            action_list,
            action_token_types,
            authorization_options,
            commerce_indicator: commerce_indicator_for_external_authentication.or_else(|| {
                get_commerce_indicator_for_wallet_payment(
                    solution.as_ref(),
                    &item.router_data.request.payment_method_data,
                    item.router_data.resource_common_data.auth_type,
                    None,
                )
            }),
            payment_solution: solution.map(String::from),
            bank_transfer_options: None,
            purchase_level: None,
        };

        // Mirror Hyperswitch's cybersource zero-mandate builder: when external 3DS
        // authentication data is present on a card payment, populate
        // consumerAuthenticationInformation so the UCS request matches HS.
        let consumer_authentication_information =
            match &item.router_data.request.payment_method_data {
                PaymentMethodData::Card(ccard) => item
                    .router_data
                    .request
                    .authentication_data
                    .as_ref()
                    .map(|authn_data| {
                        build_consumer_auth_information(
                            authn_data,
                            ccard.card_network.as_ref(),
                            resolve_cybersource_card_type(
                                ccard.card_network.clone(),
                                ccard.card_number.peek(),
                            )
                            .as_deref(),
                        )
                    })
                    .transpose()?,
                _ => None,
            };

        Ok(Self {
            processing_information,
            payment_information,
            order_information,
            client_reference_information,
            consumer_authentication_information,
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourcePaymentsRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    processing_information: ProcessingInformation,
    payment_information: PaymentInformation<T>,
    order_information: OrderInformationWithBill,
    client_reference_information: ClientReferenceInformation,
    #[serde(skip_serializing_if = "Option::is_none")]
    consumer_authentication_information: Option<CybersourceConsumerAuthInformation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    merchant_defined_information: Option<Vec<utils::MerchantDefinedInformation>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    merchant_information: Option<MerchantInformation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    token_information: Option<CybersourceTokenInformationRequest>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MerchantInformation {
    merchant_descriptor: MerchantDescriptor,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MerchantDescriptor {
    name: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceTokenInformationRequest {
    transient_token_jwt: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessingInformation {
    action_list: Option<Vec<CybersourceActionsList>>,
    action_token_types: Option<Vec<CybersourceActionsTokenType>>,
    authorization_options: Option<CybersourceAuthorizationOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    commerce_indicator: Option<String>,
    capture: Option<bool>,
    capture_options: Option<CaptureOptions>,
    payment_solution: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bank_transfer_options: Option<BankTransferOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    purchase_level: Option<CybersourcePurchaseLevel>,
}

/// `processingInformation.purchaseLevel`.
#[derive(Debug, Clone, Copy, Serialize)]
pub enum CybersourcePurchaseLevel {
    #[serde(rename = "3")]
    Three,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankTransferOptions {
    sec_code: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub enum CybersourceParesStatus {
    #[serde(rename = "C")]
    CardChallenged,
    #[serde(rename = "R")]
    AuthenticationRejected,
    #[serde(rename = "Y")]
    AuthenticationSuccessful,
    #[serde(rename = "A")]
    AuthenticationAttempted,
    #[serde(rename = "N")]
    AuthenticationFailed,
    #[serde(rename = "U")]
    AuthenticationNotCompleted,
}

/// `consumerAuthenticationInformation.veresEnrolled` of the enrollment check.
/// https://raw.githubusercontent.com/CyberSource/cybersource-rest-client-java/master/docs/RiskV1DecisionsPost201ResponseConsumerAuthenticationInformation.md
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, strum::Display)]
pub enum CybersourceVeresEnrolled {
    /// Card enrolled; the outcome is in `paresStatus`.
    #[serde(rename = "Y")]
    #[strum(serialize = "Y")]
    Enrolled,
    /// Card not enrolled or cardholder not participating.
    #[serde(rename = "N")]
    #[strum(serialize = "N")]
    NotEnrolled,
    /// Unable to authenticate (not available on lookup, enrollment error, time out).
    #[serde(rename = "U")]
    #[strum(serialize = "U")]
    Unavailable,
    /// Authentication bypassed.
    #[serde(rename = "B")]
    #[strum(serialize = "B")]
    Bypassed,
    /// Any value this connector does not list.
    #[serde(other)]
    Unknown,
}

impl From<CybersourceParesStatus> for common_enums::TransactionStatus {
    fn from(status: CybersourceParesStatus) -> Self {
        match status {
            CybersourceParesStatus::AuthenticationSuccessful => Self::Success,
            CybersourceParesStatus::AuthenticationAttempted => Self::NotVerified,
            CybersourceParesStatus::AuthenticationFailed => Self::Failure,
            CybersourceParesStatus::AuthenticationNotCompleted => Self::VerificationNotPerformed,
            CybersourceParesStatus::CardChallenged => Self::ChallengeRequired,
            CybersourceParesStatus::AuthenticationRejected => Self::Rejected,
        }
    }
}

impl From<common_enums::TransactionStatus> for CybersourceParesStatus {
    fn from(status: common_enums::TransactionStatus) -> Self {
        match status {
            common_enums::TransactionStatus::Success => Self::AuthenticationSuccessful,
            common_enums::TransactionStatus::Failure => Self::AuthenticationFailed,
            common_enums::TransactionStatus::VerificationNotPerformed => {
                Self::AuthenticationNotCompleted
            }
            common_enums::TransactionStatus::NotVerified => Self::AuthenticationAttempted,
            common_enums::TransactionStatus::Rejected => Self::AuthenticationRejected,
            common_enums::TransactionStatus::ChallengeRequired => Self::CardChallenged,
            common_enums::TransactionStatus::ChallengeRequiredDecoupledAuthentication => {
                Self::CardChallenged
            }
            common_enums::TransactionStatus::SecurePaymentConfirmationRequired => {
                Self::CardChallenged
            }
            common_enums::TransactionStatus::InformationOnly => Self::AuthenticationNotCompleted,
        }
    }
}

fn get_authentication_data_for_validation_response(
    response: CybersourceConsumerAuthInformationEnrollmentResponse,
) -> router_request_types::AuthenticationData {
    let trans_status = response
        .validate_response
        .pares_status
        .map(common_enums::TransactionStatus::from);
    // CAVV is populated from UCAF data if available(for mastercard), else from CAVV field
    let cavv = response
        .validate_response
        .ucaf_authentication_data
        .or(response.validate_response.cavv);
    let eci = response.validate_response.indicator;
    let ucaf_collection_indicator = response.validate_response.ucaf_collection_indicator.clone();
    let ds_trans_id = response
        .validate_response
        .directory_server_transaction_id
        .map(|id| id.expose());
    router_request_types::AuthenticationData {
        ucaf_collection_indicator,
        eci,
        cavv,
        threeds_server_transaction_id: response.validate_response.three_d_s_server_transaction_id,
        message_version: response.validate_response.specification_version,
        trans_status,
        ds_trans_id,
        acs_transaction_id: response.validate_response.acs_transaction_id,
        transaction_id: response.validate_response.xid,
        exemption_indicator: None,
        network_params: None,
        created_at: None,
        challenge_code: None,
        challenge_cancel: None,
        challenge_code_reason: None,
        message_extension: None,
        authentication_type: None,
        acs_signed_content: None,
        acs_reference_number: None,
        directory_server_id: None,
        scheme_id: None,
        authentication_stage: None,
    }
}

/// Builds the `three_ds_data` JSON surfaced in `connector_feature_data` for the Authenticate flow.
///
/// Matches Hyperswitch, which serializes only the slim `CybersourceConsumerAuthValidateResponse`
/// subset (`ucafCollectionIndicator`, `cavv`, `ucafAuthenticationData`, `xid`,
/// `specificationVersion`, `directoryServerTransactionId`, `indicator`) into `three_ds_data`.
fn get_three_ds_data_for_authenticate_response(
    validate_response: &CybersourceConsumerAuthValidateResponse,
) -> serde_json::Value {
    serde_json::json!({
        "ucafCollectionIndicator": validate_response.ucaf_collection_indicator,
        "cavv": validate_response.cavv,
        "ucafAuthenticationData": validate_response.ucaf_authentication_data,
        "xid": validate_response.xid,
        "specificationVersion": validate_response.specification_version,
        "directoryServerTransactionId": validate_response.directory_server_transaction_id,
        "paresStatus": validate_response.pares_status,
        "veresEnrolled": validate_response.veres_enrolled,
        "indicator": validate_response.indicator,
        "ecommerceIndicator": validate_response.ecommerce_indicator,
    })
}

/// `connector_feature_data` key under which the Authenticate / PostAuthenticate legs
/// hand their result to Authorize.
const THREE_DS_DATA_KEY: &str = "three_ds_data";

/// Reads the result of a Cybersource-run payer authentication from the Authorize
/// request's `connector_feature_data`.
///
/// Returns `None` when the value is absent or is any object without a `three_ds_data`
/// key (the same carrier also holds unrelated merchant settings). A `three_ds_data`
/// that is present but unreadable is refused: authorizing without the authentication
/// values would silently downgrade an authenticated payment.
fn get_three_ds_data_for_authorize(
    connector_feature_data: Option<&pii::SecretSerdeValue>,
) -> Result<Option<CybersourceConsumerAuthValidateResponse>, error_stack::Report<IntegrationError>>
{
    let has_three_ds_data = connector_feature_data
        .is_some_and(|feature_data| feature_data.peek().get(THREE_DS_DATA_KEY).is_some());
    if !has_three_ds_data {
        return Ok(None);
    }
    connector_feature_data
        .map(|feature_data| {
            // The carrier may contain unrelated merchant settings alongside `three_ds_data`;
            // `CybersourceThreeDSMetadata` intentionally allows those unknown top-level keys.
            serde_json::from_value::<CybersourceThreeDSMetadata>(feature_data.peek().clone())
                .map(|metadata| metadata.three_ds_data)
                .change_context(IntegrationError::InvalidDataFormat {
                    field_name: "connector_feature_data.three_ds_data",
                    context: utils::integration_ctx(
                        "connector_feature_data carries a three_ds_data object that is not a Cybersource payer-authentication result",
                        "Forward the connector_feature_data returned by the Authenticate or PostAuthenticate call unchanged",
                    ),
                })
        })
        .transpose()
}

/// Commerce indicator of an authorization that follows a Cybersource-run payer
/// authentication: the validation response's `indicator` (Hyperswitch), else the
/// frictionless enrollment response's `ecommerceIndicator` (Cybersource "Authorization
/// after authentication" field mapping), else `internet`.
fn get_commerce_indicator_for_three_ds_data(
    three_ds_data: &CybersourceConsumerAuthValidateResponse,
) -> String {
    three_ds_data
        .indicator
        .clone()
        .or_else(|| three_ds_data.ecommerce_indicator.clone())
        .unwrap_or_else(|| CybersourceCommerceIndicator::Internet.to_string())
}

/// Builds `consumerAuthenticationInformation` of the authorization from the
/// authentication leg's `three_ds_data`.
///
/// `paresStatus` is the outcome Cybersource returned for the enrollment or the
/// validation, never a constant. Refused here, before any connector call:
/// an authentication that failed (`N`), was rejected (`R`) or stopped at an
/// unvalidated challenge (`C`), and a `three_ds_data` that states no outcome at all
/// (no `paresStatus`, no authentication value, no enrollment answer).
///
/// Everything else is sent, because Cybersource documents "submit your authorization
/// request" for it: attempted (`A`), unavailable (`U`), and an enrollment check that
/// answered without authenticating - `veresEnrolled` `U` (authentication not available
/// on lookup, enrollment error, time out), `B` (bypassed) or `N` (card not enrolled).
/// Those carry no `paresStatus` and no CAVV; the authorization goes out with the
/// enrollment's own `ecommerceIndicator` and no liability shift is claimed.
/// https://developer.cybersource.com/docs/cybs/en-us/payer-authentication/developer/all/rest/payer-auth/pa-testing-intro/pa-testing-3ds-2x-intro/pa-testing-3ds-2x-auth-not-available-lookup.md
/// https://developer.cybersource.com/docs/cybs/en-us/payer-authentication/developer/all/rest/payer-auth/pa-testing-intro/pa-testing-3ds-2x-intro/pa-testing-3ds-2x-bypassed-auth.md
fn build_consumer_auth_information_from_three_ds_data(
    three_ds_data: CybersourceConsumerAuthValidateResponse,
) -> Result<CybersourceConsumerAuthInformation, error_stack::Report<IntegrationError>> {
    let has_authentication_value =
        three_ds_data.cavv.is_some() || three_ds_data.ucaf_authentication_data.is_some();
    let enrollment_answered_without_authentication = matches!(
        three_ds_data.veres_enrolled,
        Some(CybersourceVeresEnrolled::Unavailable)
            | Some(CybersourceVeresEnrolled::Bypassed)
            | Some(CybersourceVeresEnrolled::NotEnrolled)
    );
    // An unrecognized enrollment value is not evidence that Cybersource told us to proceed.
    // Keep it fail-closed until its semantics are known instead of treating every future value
    // like U / B / N and silently authorizing without authentication or liability shift.
    let refused = match three_ds_data.pares_status {
        // failed, rejected, or a challenge that was never validated
        Some(CybersourceParesStatus::AuthenticationFailed)
        | Some(CybersourceParesStatus::AuthenticationRejected)
        | Some(CybersourceParesStatus::CardChallenged) => true,
        Some(CybersourceParesStatus::AuthenticationSuccessful)
        | Some(CybersourceParesStatus::AuthenticationAttempted)
        | Some(CybersourceParesStatus::AuthenticationNotCompleted) => false,
        // no paresStatus: acceptable with an authentication value, or when the
        // enrollment check itself says no authentication took place
        None => !has_authentication_value && !enrollment_answered_without_authentication,
    };
    if refused {
        return Err(IntegrationError::InvalidDataFormat {
            field_name: "connector_feature_data.three_ds_data.paresStatus",
            context: utils::integration_ctx(
                "the payer authentication forwarded in three_ds_data failed, was rejected, stopped at an unfinished challenge, or states no outcome at all (no paresStatus, no authentication value, no veresEnrolled U / B / N)",
                "Do not authorize after a failed authentication; complete the challenge (PostAuthenticate) or send the payment without three_ds_data",
            ),
        }
        .into());
    }
    Ok(CybersourceConsumerAuthInformation {
        // The outcome Cybersource returned (Y / A / U), never a constant; absent when
        // the enrollment check returned none.
        pares_status: three_ds_data.pares_status,
        ucaf_collection_indicator: three_ds_data.ucaf_collection_indicator,
        cavv: three_ds_data.cavv,
        ucaf_authentication_data: three_ds_data.ucaf_authentication_data,
        xid: three_ds_data.xid,
        directory_server_transaction_id: three_ds_data.directory_server_transaction_id,
        specification_version: three_ds_data.specification_version.clone(),
        pa_specification_version: three_ds_data.specification_version,
        // "Authorization after authentication" field mapping: the enrollment's
        // veresEnrolled is copied; a value this connector does not list is not.
        veres_enrolled: three_ds_data
            .veres_enrolled
            .filter(|veres_enrolled| !matches!(veres_enrolled, CybersourceVeresEnrolled::Unknown))
            .map(|veres_enrolled| veres_enrolled.to_string()),
        eci_raw: None,
        authentication_date: None,
        effective_authentication_type: None,
        challenge_code: None,
        signed_pares_status_reason: None,
        challenge_cancel_code: None,
        network_score: None,
        acs_transaction_id: None,
        cavv_algorithm: None,
    })
}

/// Builds the `AuthenticationData` for the Authenticate flow.
///
/// Matches Hyperswitch's `UcsAuthenticationData` mapping for cybersource: `eci` comes from
/// `indicator`, while `threeds_server_transaction_id`, `acs_transaction_id` and `trans_status`
/// are intentionally left empty (the richer values are carried in `connector_feature_data`).
fn get_authentication_data_for_authenticate_response(
    validate_response: &CybersourceConsumerAuthValidateResponse,
) -> router_request_types::AuthenticationData {
    router_request_types::AuthenticationData {
        eci: validate_response.indicator.clone(),
        cavv: validate_response.cavv.clone(),
        threeds_server_transaction_id: None,
        message_version: validate_response.specification_version.clone(),
        ds_trans_id: validate_response
            .directory_server_transaction_id
            .as_ref()
            .map(|id| id.clone().expose()),
        acs_transaction_id: None,
        trans_status: None,
        transaction_id: validate_response.xid.clone(),
        ucaf_collection_indicator: validate_response.ucaf_collection_indicator.clone(),
        exemption_indicator: None,
        network_params: None,
        created_at: None,
        challenge_code: None,
        challenge_cancel: None,
        challenge_code_reason: None,
        message_extension: None,
        authentication_type: None,
        acs_signed_content: None,
        acs_reference_number: None,
        directory_server_id: None,
        scheme_id: None,
        authentication_stage: None,
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceConsumerAuthInformation {
    ucaf_collection_indicator: Option<String>,
    cavv: Option<Secret<String>>,
    ucaf_authentication_data: Option<Secret<String>>,
    xid: Option<String>,
    directory_server_transaction_id: Option<Secret<String>>,
    specification_version: Option<SemanticVersion>,
    /// This field specifies the 3ds version
    pa_specification_version: Option<SemanticVersion>,
    /// Verification response enrollment status.
    ///
    /// This field is supported only on Asia, Middle East, and Africa Gateway.
    ///
    /// For external authentication, this field will always be "Y"
    veres_enrolled: Option<String>,
    /// Raw electronic commerce indicator (ECI)
    eci_raw: Option<String>,
    /// This field is supported only on Asia, Middle East, and Africa Gateway
    /// Also needed for Credit Mutuel-CIC in France and Mastercard Identity Check transactions
    /// This field is only applicable for Mastercard and Visa Transactions
    pares_status: Option<CybersourceParesStatus>,
    //This field is used to send the authentication date in yyyyMMDDHHMMSS format
    authentication_date: Option<String>,
    /// This field indicates the 3D Secure transaction flow. It is only supported for secure transactions in France.
    /// The possible values are - CH (Challenge), FD (Frictionless with delegation), FR (Frictionless)
    effective_authentication_type: Option<EffectiveAuthenticationType>,
    /// This field indicates the authentication type or challenge presented to the cardholder at checkout.
    challenge_code: Option<String>,
    /// This field indicates the reason for payer authentication response status. It is only supported for secure transactions in France.
    signed_pares_status_reason: Option<String>,
    /// This field indicates the reason why strong authentication was cancelled. It is only supported for secure transactions in France.
    challenge_cancel_code: Option<String>,
    /// This field indicates the score calculated by the 3D Securing platform. It is only supported for secure transactions in France.
    network_score: Option<u32>,
    /// This is the transaction ID generated by the access control server. This field is supported only for secure transactions in France.
    acs_transaction_id: Option<String>,
    /// This is the algorithm for generating a cardholder authentication verification value (CAVV) or universal cardholder authentication field (UCAF) data.
    cavv_algorithm: Option<String>,
}

#[derive(Debug, Serialize)]
pub enum EffectiveAuthenticationType {
    CH,
    FR,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CybersourceActionsList {
    TokenCreate,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CybersourceActionsTokenType {
    Customer,
    PaymentInstrument,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceAuthorizationOptions {
    initiator: Option<CybersourcePaymentInitiator>,
    merchant_initiated_transaction: Option<MerchantInitiatedTransaction>,
    ignore_avs_result: Option<bool>,
    ignore_cv_result: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MerchantInitiatedTransaction {
    reason: Option<String>,
    previous_transaction_id: Option<Secret<String>>,
    //Required for recurring mandates payment
    original_authorized_amount: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourcePaymentInitiator {
    #[serde(rename = "type")]
    initiator_type: Option<CybersourcePaymentInitiatorTypes>,
    credential_stored_on_file: Option<bool>,
    stored_credential_used: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CybersourcePaymentInitiatorTypes {
    Customer,
    Merchant,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureOptions {
    capture_sequence_number: u32,
    total_capture_count: u32,
    is_final: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkTokenizedCard {
    number: cards::NetworkToken,
    expiration_month: Secret<String>,
    expiration_year: Secret<String>,
    cryptogram: Option<Secret<String>>,
    transaction_type: TransactionType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkTokenPaymentInformation {
    tokenized_card: NetworkTokenizedCard,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardPaymentInformation<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    card: Card<T>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenizedCard {
    number: cards::CardNumber,
    expiration_month: Secret<String>,
    expiration_year: Secret<String>,
    cryptogram: Option<Secret<String>>,
    transaction_type: TransactionType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplePayTokenizedCard {
    transaction_type: TransactionType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplePayTokenPaymentInformation {
    fluid_data: FluidData,
    tokenized_card: ApplePayTokenizedCard,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplePayPaymentInformation {
    tokenized_card: TokenizedCard,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MandatePaymentTokenizedCard {
    transaction_type: TransactionType,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MandateCard {
    type_selection_indicator: Option<String>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MandatePaymentInformation {
    payment_instrument: CybersoucrePaymentInstrument,
    #[serde(skip_serializing_if = "Option::is_none")]
    tokenized_card: Option<MandatePaymentTokenizedCard>,
    card: Option<MandateCard>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardWithNtiPaymentInformation {
    card: CardWithNti,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardWithNti {
    number: cards::CardNumber,
    expiration_month: Secret<String>,
    expiration_year: Secret<String>,
    security_code: Option<Secret<String>>,
    #[serde(rename = "type")]
    card_type: Option<String>,
    type_selection_indicator: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FluidData {
    value: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    descriptor: Option<String>,
}

pub const FLUID_DATA_DESCRIPTOR: &str = "RklEPUNPTU1PTi5BUFBMRS5JTkFQUC5QQVlNRU5U";

pub const FLUID_DATA_DESCRIPTOR_FOR_SAMSUNG_PAY: &str = "FID=COMMON.SAMSUNG.INAPP.PAYMENT";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GooglePayTokenPaymentInformation {
    fluid_data: FluidData,
    tokenized_card: GooglePayTokenizedCard,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GooglePayTokenizedCard {
    transaction_type: TransactionType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GooglePayPaymentInformation {
    tokenized_card: TokenizedCard,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SamsungPayTokenizedCard {
    transaction_type: TransactionType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SamsungPayPaymentInformation {
    fluid_data: FluidData,
    tokenized_card: SamsungPayTokenizedCard,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SamsungPayFluidDataValue {
    public_key_hash: Secret<String>,
    version: String,
    data: Secret<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct MessageExtensionAttribute {
    pub id: String,
    pub name: String,
    pub criticality_indicator: bool,
    pub data: serde_json::Value,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum PaymentInformation<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    Cards(Box<CardPaymentInformation<T>>),
    GooglePayToken(Box<GooglePayTokenPaymentInformation>),
    GooglePay(Box<GooglePayPaymentInformation>),
    ApplePay(Box<ApplePayPaymentInformation>),
    ApplePayToken(Box<ApplePayTokenPaymentInformation>),
    MandatePayment(Box<MandatePaymentInformation>),
    SamsungPay(Box<SamsungPayPaymentInformation>),
    NetworkToken(Box<NetworkTokenPaymentInformation>),
    /// Used when payment info comes from tokenInformation.transientTokenJwt
    CardToken(Box<CardTokenPaymentInformation>),
    ECheck(Box<ECheckPaymentInformation>),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ECheckPaymentInformation {
    bank: ECheckBank,
    payment_type: ECheckPaymentType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ECheckBank {
    account: ECheckBankAccount,
    routing_number: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ECheckBankAccount {
    number: Secret<String>,
    #[serde(rename = "type")]
    account_type: ECheckAccountType,
}

#[derive(Debug, Serialize)]
pub enum ECheckAccountType {
    #[serde(rename = "C")]
    Checking,
    #[serde(rename = "S")]
    Savings,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ECheckPaymentType {
    name: Secret<String>,
}

/// Empty payment information used when a transient token JWT is provided
/// via token_information. The token contains all card details.
#[derive(Debug, Serialize)]
pub struct CardTokenPaymentInformation {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CybersoucrePaymentInstrument {
    id: Secret<String>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Card<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize> {
    number: RawCardNumber<T>,
    expiration_month: Secret<String>,
    expiration_year: Secret<String>,
    security_code: Option<Secret<String>>,
    #[serde(rename = "type")]
    card_type: Option<String>,
    type_selection_indicator: Option<String>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderInformationWithBill {
    amount_details: Amount,
    bill_to: Option<BillTo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ship_to: Option<ShipTo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    line_items: Option<Vec<LineItem>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    invoice_details: Option<InvoiceDetails>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShipTo {
    #[serde(skip_serializing_if = "Option::is_none")]
    first_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    address1: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    address2: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    locality: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    administrative_area: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    postal_code: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    country: Option<common_enums::CountryAlpha2>,
    #[serde(skip_serializing_if = "Option::is_none")]
    phone_number: Option<Secret<String>>,
}

/// One `orderInformation.lineItems[]` entry (Level II / III data).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineItem {
    product_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    product_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    product_sku: Option<String>,
    quantity: u16,
    unit_price: StringMajorUnit,
    #[serde(skip_serializing_if = "Option::is_none")]
    tax_amount: Option<StringMajorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    unit_of_measure: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    commodity_code: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InvoiceDetails {
    #[serde(skip_serializing_if = "Option::is_none")]
    purchase_order_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    taxable: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderInformationIncrementalAuthorization {
    amount_details: AdditionalAmount,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderInformation {
    amount_details: Amount,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Amount {
    total_amount: StringMajorUnit,
    currency: common_enums::Currency,
    #[serde(skip_serializing_if = "Option::is_none")]
    tax_amount: Option<StringMajorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    discount_amount: Option<StringMajorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    duty_amount: Option<StringMajorUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    freight_amount: Option<StringMajorUnit>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdditionalAmount {
    additional_amount: StringMajorUnit,
    currency: String,
}

#[derive(Debug, Clone, Copy, strum::Display)]
#[strum(serialize_all = "lowercase")]
pub enum CybersourceCommerceIndicator {
    Internet,
}

#[derive(Debug, Serialize)]
pub enum PaymentSolution {
    ApplePay,
    GooglePay,
    SamsungPay,
}

#[derive(Debug, Serialize)]
pub enum TransactionType {
    #[serde(rename = "1")]
    InApp,
    #[serde(rename = "2")]
    ContactlessNFC,
    #[serde(rename = "3")]
    StoredCredentials,
}

impl From<PaymentSolution> for String {
    fn from(solution: PaymentSolution) -> Self {
        let payment_solution = match solution {
            PaymentSolution::ApplePay => "001",
            PaymentSolution::GooglePay => "012",
            PaymentSolution::SamsungPay => "008",
        };
        payment_solution.to_string()
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BillTo {
    first_name: Option<Secret<String>>,
    last_name: Option<Secret<String>>,
    address1: Option<Secret<String>>,
    locality: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    administrative_area: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    postal_code: Option<Secret<String>>,
    country: Option<common_enums::CountryAlpha2>,
    email: pii::Email,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    From<
        &CybersourceRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for ClientReferenceInformation
{
    fn from(
        item: &CybersourceRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Self {
        Self {
            code: Some(
                item.router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    From<
        &CybersourceRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for ClientReferenceInformation
{
    fn from(
        item: &CybersourceRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Self {
        Self {
            code: Some(
                item.router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    From<
        &CybersourceRouterData<
            RouterDataV2<
                PreAuthenticate,
                PaymentFlowData,
                PaymentsPreAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for ClientReferenceInformation
{
    fn from(
        item: &CybersourceRouterData<
            RouterDataV2<
                PreAuthenticate,
                PaymentFlowData,
                PaymentsPreAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Self {
        Self {
            code: Some(
                item.router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &CybersourceRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        Option<PaymentSolution>,
        Option<String>,
    )> for ProcessingInformation
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, solution, network): (
            &CybersourceRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            Option<PaymentSolution>,
            Option<String>,
        ),
    ) -> Result<Self, Self::Error> {
        let commerce_indicator = get_commerce_indicator_for_wallet_payment(
            solution.as_ref(),
            &item.router_data.request.payment_method_data,
            item.router_data.resource_common_data.auth_type,
            network.as_deref(),
        );

        let auth = CybersourceAuthType::try_from(&item.router_data.connector_config)?;
        let connector_merchant_config = CybersourceConnectorMetadataObject {
            disable_avs: auth.disable_avs,
            disable_cvn: auth.disable_cvn,
        };

        let (action_list, action_token_types, authorization_options) = if item
            .router_data
            .request
            .setup_future_usage
            == Some(common_enums::FutureUsage::OffSession)
            && (item.router_data.request.customer_acceptance.is_some()
                || item
                    .router_data
                    .request
                    .setup_mandate_details
                    .clone()
                    .is_some_and(|mandate_details| mandate_details.customer_acceptance.is_some()))
        {
            let skip_psp_tokenization = matches!(
                item.router_data.request.tokenization,
                Some(common_enums::Tokenization::SkipPsp)
            );
            match skip_psp_tokenization {
                true => {
                    // COMPLETELY SKIP TOKENIZATION - don't send any tokenization fields
                    (
                        None,
                        None,
                        Some(CybersourceAuthorizationOptions {
                            initiator: Some(CybersourcePaymentInitiator {
                                initiator_type: Some(CybersourcePaymentInitiatorTypes::Customer),
                                credential_stored_on_file: Some(false),
                                stored_credential_used: None,
                            }),
                            ignore_avs_result: connector_merchant_config.disable_avs,
                            ignore_cv_result: connector_merchant_config.disable_cvn,
                            merchant_initiated_transaction: None,
                        }),
                    )
                }
                false => (
                    Some(vec![CybersourceActionsList::TokenCreate]),
                    Some(vec![
                        CybersourceActionsTokenType::PaymentInstrument,
                        CybersourceActionsTokenType::Customer,
                    ]),
                    Some(CybersourceAuthorizationOptions {
                        initiator: Some(CybersourcePaymentInitiator {
                            initiator_type: Some(CybersourcePaymentInitiatorTypes::Customer),
                            credential_stored_on_file: Some(true),
                            stored_credential_used: None,
                        }),
                        ignore_avs_result: connector_merchant_config.disable_avs,
                        ignore_cv_result: connector_merchant_config.disable_cvn,
                        merchant_initiated_transaction: None,
                    }),
                ),
            }
        } else {
            (
                None,
                None,
                Some(CybersourceAuthorizationOptions {
                    initiator: None,
                    merchant_initiated_transaction: None,
                    ignore_avs_result: connector_merchant_config.disable_avs,
                    ignore_cv_result: connector_merchant_config.disable_cvn,
                }),
            )
        };
        // this logic is for external authenticated card
        let commerce_indicator_for_external_authentication = item
            .router_data
            .request
            .authentication_data
            .as_ref()
            .and_then(|authn_data| {
                authn_data.eci.clone().map(|eci| {
                    get_commerce_indicator_for_authentication_result(
                        network,
                        eci,
                        authn_data.trans_status.as_ref(),
                    )
                })
            });

        Ok(Self {
            capture: Some(matches!(
                item.router_data.request.capture_method,
                Some(common_enums::CaptureMethod::Automatic) | None
            )),
            payment_solution: solution.map(String::from),
            action_list,
            action_token_types,
            authorization_options,
            capture_options: None,
            commerce_indicator: commerce_indicator_for_external_authentication
                .or(commerce_indicator),
            bank_transfer_options: None,
            // Level III is declared exactly when line items are sent.
            purchase_level: has_l2_l3_line_items(
                item.router_data.resource_common_data.l2_l3_data.as_deref(),
            )
            .then_some(CybersourcePurchaseLevel::Three),
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &CybersourceRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        Option<BillTo>,
    )> for OrderInformationWithBill
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        (item, bill_to): (
            &CybersourceRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            Option<BillTo>,
        ),
    ) -> Result<Self, Self::Error> {
        let total_amount = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;
        let level_data = build_l2_l3_order_data(item)?;
        Ok(Self {
            amount_details: Amount {
                total_amount,
                currency: item.router_data.request.currency,
                tax_amount: level_data.tax_amount,
                discount_amount: level_data.discount_amount,
                duty_amount: level_data.duty_amount,
                freight_amount: level_data.freight_amount,
            },
            bill_to,
            ship_to: build_ship_to(
                item.router_data
                    .resource_common_data
                    .get_optional_shipping(),
            ),
            line_items: level_data.line_items,
            invoice_details: level_data.invoice_details,
        })
    }
}

/// Level II / III order data of an Authorize request, already in wire units.
struct L2L3OrderData {
    line_items: Option<Vec<LineItem>>,
    invoice_details: Option<InvoiceDetails>,
    tax_amount: Option<StringMajorUnit>,
    discount_amount: Option<StringMajorUnit>,
    duty_amount: Option<StringMajorUnit>,
    freight_amount: Option<StringMajorUnit>,
}

/// True when the request carries at least one Level II / III line item.
fn has_l2_l3_line_items(l2_l3_data: Option<&L2L3Data>) -> bool {
    l2_l3_data
        .and_then(|data| data.order_info.as_ref())
        .and_then(|order_info| order_info.order_details.as_ref())
        .is_some_and(|order_details| !order_details.is_empty())
}

/// Maps `l2_l3_data` onto `orderInformation.lineItems[]`, `invoiceDetails` and the
/// tax / discount / duty / freight members of `amountDetails`. Every member stays
/// `None` when the request carries no Level II / III data, and every amount goes
/// through the connector's amount converter. Sent on sale and authorization-only
/// requests alike: the capture request has no carrier for this data.
fn build_l2_l3_order_data<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    item: &CybersourceRouterData<
        RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        T,
    >,
) -> Result<L2L3OrderData, error_stack::Report<IntegrationError>> {
    let convert = |money: &common_utils::types::Money, field: &str| {
        item.connector
            .amount_converter
            .convert(money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(format!(
                        "Failed to convert l2_l3_data {field} to the major-unit amount Cybersource expects."
                    )),
                    ..Default::default()
                },
            })
    };
    let l2_l3_data = item.router_data.resource_common_data.l2_l3_data.as_deref();

    let line_items = l2_l3_data
        .and_then(L2L3Data::get_order_details)
        .filter(|order_details| !order_details.is_empty())
        .map(|order_details| {
            order_details
                .into_iter()
                .map(|detail| {
                    let unit_money = detail.get_unit_money(&item.router_data.request.money);
                    let tax_money = detail.get_total_tax_money(&item.router_data.request.money);
                    Ok(LineItem {
                        product_name: detail.product_name,
                        // Cybersource's productCode is a product category (it
                        // defaults to `default`), so it is fed from `category`.
                        product_code: detail.category,
                        product_sku: detail.sku,
                        quantity: detail.quantity,
                        unit_price: convert(&unit_money, "order_details.amount")?,
                        tax_amount: tax_money
                            .as_ref()
                            .map(|tax| convert(tax, "order_details.total_tax_amount"))
                            .transpose()?,
                        unit_of_measure: detail.unit_of_measure,
                        commodity_code: detail.commodity_code,
                    })
                })
                .collect::<Result<Vec<_>, error_stack::Report<IntegrationError>>>()
        })
        .transpose()?;

    let order_tax_amount = l2_l3_data
        .and_then(|data| data.tax_info.as_ref())
        .and_then(|tax| tax.get_order_tax_money(&item.router_data.request.money));
    let purchase_order_number = l2_l3_data.and_then(L2L3Data::get_merchant_order_reference_id);
    // `taxable` is required by Cybersource when tax is charged on the order.
    let taxable = order_tax_amount
        .as_ref()
        .map(|tax| tax.amount().get_amount_as_i64() > 0);
    let invoice_details =
        (purchase_order_number.is_some() || taxable.is_some()).then_some(InvoiceDetails {
            purchase_order_number,
            taxable,
        });

    Ok(L2L3OrderData {
        line_items,
        invoice_details,
        tax_amount: order_tax_amount
            .as_ref()
            .map(|tax| convert(tax, "tax_info.order_tax_amount"))
            .transpose()?,
        discount_amount: l2_l3_data
            .and_then(|data| data.order_info.as_ref())
            .and_then(|order| order.get_discount_money(&item.router_data.request.money))
            .as_ref()
            .map(|discount| convert(discount, "order_info.discount_amount"))
            .transpose()?,
        duty_amount: l2_l3_data
            .and_then(|data| data.order_info.as_ref())
            .and_then(|order| order.get_duty_money(&item.router_data.request.money))
            .as_ref()
            .map(|duty| convert(duty, "order_info.duty_amount"))
            .transpose()?,
        freight_amount: l2_l3_data
            .and_then(|data| data.order_info.as_ref())
            .and_then(|order| order.get_shipping_money(&item.router_data.request.money))
            .as_ref()
            .map(|freight| convert(freight, "order_info.shipping_cost"))
            .transpose()?,
    })
}

/// Builds `orderInformation.shipTo` from the shipping address, with the same
/// new-line handling as `billTo`. `None` when the request carries no shipping
/// address detail at all.
fn build_ship_to(shipping: Option<&Address>) -> Option<ShipTo> {
    let shipping = shipping?;
    let address = shipping.address.as_ref();
    // A known state resolves to its code. Anything else is passed through only
    // while it fits Cybersource's administrativeArea limit: shipping is optional
    // data and must not fail the payment the way the mandatory billing state does.
    let administrative_area = address.and_then(|addr| match addr.to_state_code_as_optional() {
        Ok(state) => state,
        Err(_) => addr
            .get_optional_state()
            .remove_new_line()
            .filter(|state| state.peek().len() <= CYBERSOURCE_STATE_MAX_LENGTH),
    });
    let ship_to = ShipTo {
        first_name: address.and_then(|addr| addr.first_name.remove_new_line()),
        last_name: address.and_then(|addr| addr.last_name.remove_new_line()),
        address1: address.and_then(|addr| addr.line1.remove_new_line()),
        address2: address.and_then(|addr| addr.line2.remove_new_line()),
        locality: address.and_then(|addr| addr.city.remove_new_line()),
        administrative_area,
        postal_code: address.and_then(|addr| addr.zip.remove_new_line()),
        country: address.and_then(|addr| addr.country),
        // Cybersource exposes one `phoneNumber` field, so include the country calling code when
        // the caller supplies it. The helper falls back to the local number when it is absent.
        phone_number: shipping
            .phone
            .as_ref()
            .and_then(|phone| phone.get_e123_phone_number())
            .remove_new_line(),
    };
    let has_value = ship_to.country.is_some()
        || [
            &ship_to.first_name,
            &ship_to.last_name,
            &ship_to.address1,
            &ship_to.address2,
            &ship_to.locality,
            &ship_to.administrative_area,
            &ship_to.postal_code,
            &ship_to.phone_number,
        ]
        .iter()
        .any(|field| field.is_some());
    has_value.then_some(ship_to)
}

/// Builds `merchantInformation.merchantDescriptor` (dynamic descriptor) from the
/// request's billing descriptor: its `name`, else its `statement_descriptor`.
fn build_merchant_information(
    billing_descriptor: Option<&BillingDescriptor>,
) -> Option<MerchantInformation> {
    billing_descriptor
        .and_then(|descriptor| {
            descriptor
                .name
                .clone()
                .or_else(|| descriptor.statement_descriptor.clone().map(Secret::new))
        })
        .map(|name| MerchantInformation {
            merchant_descriptor: MerchantDescriptor { name },
        })
}

fn build_bill_to(
    address_details: Option<&Address>,
    email: pii::Email,
) -> Result<BillTo, error_stack::Report<IntegrationError>> {
    let default_address = BillTo {
        first_name: None,
        last_name: None,
        address1: None,
        locality: None,
        administrative_area: None,
        postal_code: None,
        country: None,
        email: email.clone(),
    };
    match address_details.and_then(|addr| addr.address.as_ref()) {
        Some(addr) => {
            let administrative_area = match addr.to_state_code_as_optional() {
                Ok(state) => state,
                Err(_) => addr
                    .get_optional_state()
                    .remove_new_line()
                    .map(|state| {
                        let received_length = state.peek().len();
                        if received_length > CYBERSOURCE_STATE_MAX_LENGTH {
                            Err(error_stack::Report::from(
                                IntegrationError::MaxFieldLengthViolated {
                                    field_name: "billing.address.state".to_string(),
                                    connector: "Cybersource".to_string(),
                                    max_length: CYBERSOURCE_STATE_MAX_LENGTH,
                                    received_length,
                                    context: IntegrationErrorContext {
                                        additional_context: Some(format!(
                                            "Billing state must be at most {CYBERSOURCE_STATE_MAX_LENGTH} characters, got {received_length}."
                                        )),
                                        ..Default::default()
                                    },
                                },
                            ))
                        } else {
                            Ok(state)
                        }
                    })
                    .transpose()?,
            };
            Ok(BillTo {
                first_name: addr.first_name.remove_new_line(),
                last_name: addr.last_name.remove_new_line(),
                address1: addr.line1.remove_new_line(),
                locality: addr.city.remove_new_line(),
                administrative_area,
                postal_code: addr.zip.remove_new_line(),
                country: addr.country,
                email,
            })
        }
        None => Ok(default_address),
    }
}

fn extract_score_id(message_extensions: &[MessageExtensionAttribute]) -> Option<u32> {
    message_extensions.iter().find_map(|attr| {
        attr.id
            .ends_with("CB-SCORE")
            .then(|| {
                attr.id
                    .split('_')
                    .next()
                    .and_then(|p| p.strip_prefix('A'))
                    .and_then(|s| {
                        s.parse::<u32>().map(Some).unwrap_or_else(|err| {
                            tracing::error!("Failed to parse score_id from '{}': {}", s, err);
                            None
                        })
                    })
                    .or_else(|| {
                        tracing::error!("Unexpected prefix format in id: {}", attr.id);
                        None
                    })
            })
            .flatten()
    })
}

/// UCAF collection indicator "2" — Mastercard fully-authenticated transaction
/// (UCAF data collected and populated).
const MASTERCARD_UCAF_COLLECTION_INDICATOR: &str = "2";
/// Verification response enrollment status "Y" — cardholder authenticated. For
/// external authentication this is always "Y" (mirrors Hyperswitch).
const VERES_ENROLLED_AUTHENTICATED: &str = "Y";
/// CAVV algorithm "2" — CVV with Authentication Transaction Number (ATN), the most
/// common algorithm for 3DS 2.0 (Visa, Mastercard). Used as the default because the
/// 3DS Server might not include `cavvAlgorithm` in the challenge response (mirrors
/// Hyperswitch).
const DEFAULT_CAVV_ALGORITHM: &str = "2";
/// Cybersource card type code of Mastercard (`paymentInformation.card.type`).
const CYBERSOURCE_MASTERCARD_CARD_TYPE: &str = "002";

/// Builds the Cybersource `consumerAuthenticationInformation` block from external 3DS
/// authentication data, mirroring Hyperswitch's construction at every call site: the
/// card-network-aware ucaf/cavv split (Mastercard), `authenticationDate` formatted from
/// `created_at`, and the Cartes Bancaires `networkScore` extracted from `message_extension`.
///
/// `card_type` is the resolved Cybersource card type code. Mastercard is recognised
/// from either input, so a request without `card_network` still sends the UCAF pair
/// instead of `cavv`.
///
/// An authentication with no usable outcome is refused here, before any connector call,
/// so every caller is covered: failed (`N`), rejected (`R`), and a challenge that was
/// started but never validated. `ChallengeRequired`,
/// `ChallengeRequiredDecoupledAuthentication` and `SecurePaymentConfirmationRequired` all
/// map to `paresStatus` `C`, which is the value the internal path
/// (`build_consumer_auth_information_from_three_ds_data`) already refuses - the two paths
/// must not disagree on an unfinished challenge.
fn build_consumer_auth_information(
    authn_data: &router_request_types::AuthenticationData,
    card_network: Option<&common_enums::CardNetwork>,
    card_type: Option<&str>,
) -> Result<CybersourceConsumerAuthInformation, error_stack::Report<IntegrationError>> {
    if matches!(
        authn_data.trans_status,
        Some(common_enums::TransactionStatus::Failure)
            | Some(common_enums::TransactionStatus::Rejected)
            | Some(common_enums::TransactionStatus::ChallengeRequired)
            | Some(common_enums::TransactionStatus::ChallengeRequiredDecoupledAuthentication)
            | Some(common_enums::TransactionStatus::SecurePaymentConfirmationRequired)
    ) {
        return Err(error_stack::Report::from(
            IntegrationError::InvalidDataFormat {
                field_name: "authentication_data.trans_status",
                context: utils::integration_ctx(
                    "the external 3DS authentication failed, was rejected, or stopped at a challenge that was never validated",
                    "Do not authorize after a failed authentication; complete the challenge before authorizing",
                ),
            },
        ));
    }
    let effective_authentication_type = authn_data.authentication_type.as_ref().map(Into::into);
    let (ucaf_authentication_data, cavv, ucaf_collection_indicator) = if card_network
        == Some(&common_enums::CardNetwork::Mastercard)
        || card_type == Some(CYBERSOURCE_MASTERCARD_CARD_TYPE)
    {
        (
            authn_data.cavv.clone(),
            None,
            Some(MASTERCARD_UCAF_COLLECTION_INDICATOR.to_string()),
        )
    } else {
        (None, authn_data.cavv.clone(), None)
    };
    let network_score = (card_network == Some(&common_enums::CardNetwork::CartesBancaires))
        .then_some(authn_data.message_extension.as_ref())
        .flatten()
        .map(|secret| secret.clone().expose())
        .and_then(|exposed| {
            serde_json::from_value::<Vec<MessageExtensionAttribute>>(exposed)
                .map_err(|err| {
                    tracing::error!("Failed to deserialize message_extension: {:?}", err);
                })
                .ok()
                .and_then(|exts| extract_score_id(&exts))
        });
    Ok(CybersourceConsumerAuthInformation {
        // The result the external authentication produced; omitted when the caller states none.
        pares_status: authn_data
            .trans_status
            .clone()
            .map(CybersourceParesStatus::from),
        ucaf_collection_indicator,
        cavv,
        ucaf_authentication_data,
        xid: None,
        directory_server_transaction_id: authn_data.ds_trans_id.clone().map(Secret::new),
        specification_version: authn_data.message_version.clone(),
        pa_specification_version: authn_data.message_version.clone(),
        veres_enrolled: Some(VERES_ENROLLED_AUTHENTICATED.to_string()),
        eci_raw: authn_data.eci.clone(),
        authentication_date: authn_data.created_at.and_then(|created_at| {
            common_utils::date_time::format_date(
                created_at,
                common_utils::date_time::DateFormat::YYYYMMDDHHmmss,
            )
            .ok()
        }),
        effective_authentication_type,
        challenge_code: authn_data.challenge_code.clone(),
        signed_pares_status_reason: authn_data.challenge_code_reason.clone(),
        challenge_cancel_code: authn_data.challenge_cancel.clone(),
        network_score,
        acs_transaction_id: authn_data.acs_transaction_id.clone(),
        cavv_algorithm: Some(DEFAULT_CAVV_ALGORITHM.to_string()),
    })
}

impl From<&common_enums::DecoupledAuthenticationType> for EffectiveAuthenticationType {
    fn from(auth_type: &common_enums::DecoupledAuthenticationType) -> Self {
        match auth_type {
            common_enums::DecoupledAuthenticationType::Challenge => Self::CH,
            common_enums::DecoupledAuthenticationType::Frictionless => Self::FR,
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &CybersourceRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        payment_method_data::Card<T>,
    )> for CybersourcePaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, ccard): (
            &CybersourceRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            payment_method_data::Card<T>,
        ),
    ) -> Result<Self, Self::Error> {
        let email = item
            .router_data
            .resource_common_data
            .get_billing_email()
            .or(item.router_data.request.get_email())?;
        let bill_to = build_bill_to(
            item.router_data.resource_common_data.get_optional_billing(),
            email,
        )?;
        let order_information = OrderInformationWithBill::try_from((item, Some(bill_to)))?;

        let card_network = ccard.card_network.clone();

        let card_type =
            resolve_cybersource_card_type(card_network.clone(), ccard.card_number.peek());

        let payment_information = PaymentInformation::Cards(Box::new(CardPaymentInformation {
            card: Card {
                number: ccard.card_number,
                expiration_month: ccard.card_exp_month,
                expiration_year: ccard.card_exp_year,
                security_code: Some(ccard.card_cvc),
                card_type: card_type.clone(),
                type_selection_indicator: Some("1".to_owned()),
            },
        }));

        // The resolved card type, not the optional card_network, selects the
        // network-specific commerceIndicator of an externally authenticated payment
        // (`vbv`, `spa`, ...): a request without card_network would otherwise go out
        // as `internet` next to its cryptogram.
        let mut processing_information =
            ProcessingInformation::try_from((item, None, card_type.clone()))?;
        let client_reference_information = ClientReferenceInformation::from(item);
        let merchant_defined_information = convert_metadata_to_merchant_defined_info(
            item.router_data
                .request
                .metadata
                .clone()
                .map(|metadata| metadata.expose()),
            item.router_data.request.merchant_order_id.clone(),
        );

        // A payer authentication run through Cybersource (Authenticate /
        // PostAuthenticate) hands its result over in connector_feature_data. When it
        // is there, the authorization is built from it; otherwise the external-3DS
        // path below (request.authentication_data) applies unchanged.
        let three_ds_data = get_three_ds_data_for_authorize(
            item.router_data
                .resource_common_data
                .connector_feature_data
                .as_ref(),
        )?;
        let consumer_authentication_information = match three_ds_data {
            Some(three_ds_data) => {
                processing_information.commerce_indicator =
                    Some(get_commerce_indicator_for_three_ds_data(&three_ds_data));
                Some(build_consumer_auth_information_from_three_ds_data(
                    three_ds_data,
                )?)
            }
            // Mirror Hyperswitch's cybersource authorize builder: when external 3DS
            // authentication data is present on a card payment, populate
            // consumerAuthenticationInformation so the UCS request matches HS.
            None => item
                .router_data
                .request
                .authentication_data
                .as_ref()
                .map(|authn_data| {
                    build_consumer_auth_information(
                        authn_data,
                        card_network.as_ref(),
                        card_type.as_deref(),
                    )
                })
                .transpose()?,
        };
        Ok(Self {
            processing_information,
            payment_information,
            order_information,
            client_reference_information,
            consumer_authentication_information,
            merchant_defined_information,
            merchant_information: build_merchant_information(
                item.router_data.request.billing_descriptor.as_ref(),
            ),
            token_information: None,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &CybersourceRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        NetworkTokenData,
    )> for CybersourcePaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, token_data): (
            &CybersourceRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            NetworkTokenData,
        ),
    ) -> Result<Self, Self::Error> {
        let transaction_type = if item.router_data.request.off_session == Some(true) {
            TransactionType::StoredCredentials
        } else {
            TransactionType::InApp
        };

        let email = item.router_data.request.get_email()?;
        let bill_to = build_bill_to(
            item.router_data.resource_common_data.get_optional_billing(),
            email,
        )?;
        let order_information = OrderInformationWithBill::try_from((item, Some(bill_to)))?;

        let card_issuer =
            domain_types::utils::get_card_issuer(token_data.get_network_token().peek());
        let card_type = match card_issuer {
            Ok(issuer) => Some(card_issuer_to_string(issuer)),
            Err(_) => None,
        };

        let payment_information =
            PaymentInformation::NetworkToken(Box::new(NetworkTokenPaymentInformation {
                tokenized_card: NetworkTokenizedCard {
                    number: token_data.get_network_token(),
                    expiration_month: token_data.get_network_token_expiry_month(),
                    expiration_year: token_data.get_network_token_expiry_year(),
                    cryptogram: token_data.get_cryptogram().clone(),
                    transaction_type,
                },
            }));

        let processing_information = ProcessingInformation::try_from((item, None, card_type))?;
        let client_reference_information = ClientReferenceInformation::from(item);
        let merchant_defined_information = convert_metadata_to_merchant_defined_info(
            item.router_data
                .request
                .metadata
                .clone()
                .map(|metadata| metadata.expose()),
            item.router_data.request.merchant_order_id.clone(),
        );

        Ok(Self {
            processing_information,
            payment_information,
            order_information,
            client_reference_information,
            consumer_authentication_information: None,
            merchant_defined_information,
            merchant_information: build_merchant_information(
                item.router_data.request.billing_descriptor.as_ref(),
            ),
            token_information: None,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &CybersourceRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        Box<PazeDecryptedData>,
    )> for CybersourcePaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, paze_data): (
            &CybersourceRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            Box<PazeDecryptedData>,
        ),
    ) -> Result<Self, Self::Error> {
        let transaction_type = if item.router_data.request.off_session == Some(true) {
            TransactionType::StoredCredentials
        } else {
            TransactionType::InApp
        };

        let email = item.router_data.request.get_email()?;
        let (first_name, last_name) = match paze_data.billing_address.name {
            Some(name) => {
                let (first_name, last_name) = name
                    .peek()
                    .split_once(' ')
                    .map(|(first, last)| (first.to_string(), last.to_string()))
                    .ok_or(IntegrationError::MissingRequiredField {
                        field_name: "billing_address.name",
                        context: Default::default(),
                    })?;
                (Secret::from(first_name), Secret::from(last_name))
            }
            None => (
                item.router_data
                    .resource_common_data
                    .get_billing_first_name()?,
                item.router_data
                    .resource_common_data
                    .get_billing_last_name()?,
            ),
        };
        let bill_to = BillTo {
            first_name: Some(first_name),
            last_name: Some(last_name),
            address1: paze_data.billing_address.line1,
            locality: paze_data.billing_address.city,
            administrative_area: Some(Secret::from(
                //Paze wallet is currently supported in US only
                domain_types::utils::convert_us_state_to_code(
                    paze_data
                        .billing_address
                        .state
                        .ok_or(IntegrationError::MissingRequiredField {
                            field_name: "billing_address.state",
                            context: Default::default(),
                        })?
                        .peek(),
                ),
            )),
            postal_code: paze_data.billing_address.zip,
            country: paze_data.billing_address.country_code,
            email,
        };
        let order_information = OrderInformationWithBill::try_from((item, Some(bill_to)))?;

        let payment_information =
            PaymentInformation::NetworkToken(Box::new(NetworkTokenPaymentInformation {
                tokenized_card: NetworkTokenizedCard {
                    number: paze_data.token.payment_token,
                    expiration_month: paze_data.token.token_expiration_month,
                    expiration_year: paze_data.token.token_expiration_year,
                    cryptogram: Some(paze_data.token.payment_account_reference),
                    transaction_type,
                },
            }));

        let processing_information = ProcessingInformation::try_from((item, None, None))?;
        let client_reference_information = ClientReferenceInformation::from(item);
        let merchant_defined_information = convert_metadata_to_merchant_defined_info(
            item.router_data
                .request
                .metadata
                .clone()
                .map(|metadata| metadata.expose()),
            item.router_data.request.merchant_order_id.clone(),
        );

        Ok(Self {
            processing_information,
            payment_information,
            order_information,
            client_reference_information,
            consumer_authentication_information: None,
            merchant_defined_information,
            merchant_information: build_merchant_information(
                item.router_data.request.billing_descriptor.as_ref(),
            ),
            token_information: None,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &CybersourceRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        Box<ApplePayDecryptedData>,
        ApplePayWalletData,
    )> for CybersourcePaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        input: (
            &CybersourceRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            Box<ApplePayDecryptedData>,
            ApplePayWalletData,
        ),
    ) -> Result<Self, Self::Error> {
        let (item, apple_pay_data, apple_pay_wallet_data) = input;
        let transaction_type = if item.router_data.request.off_session == Some(true) {
            TransactionType::StoredCredentials
        } else {
            TransactionType::InApp
        };

        let email = item
            .router_data
            .resource_common_data
            .get_billing_email()
            .or(item.router_data.request.get_email())?;
        let bill_to = build_bill_to(
            item.router_data.resource_common_data.get_optional_billing(),
            email,
        )?;
        let order_information = OrderInformationWithBill::try_from((item, Some(bill_to)))?;
        let processing_information = ProcessingInformation::try_from((
            item,
            Some(PaymentSolution::ApplePay),
            Some(apple_pay_wallet_data.payment_method.network.clone()),
        ))?;
        let client_reference_information = ClientReferenceInformation::from(item);
        let expiration_month = apple_pay_data.get_expiry_month();

        if let Err(parse_err) = expiration_month.peek().parse::<u8>() {
            tracing::warn!(
                "Invalid expiration month format in Apple Pay data: {}. Error: {}",
                expiration_month.peek(),
                parse_err
            );
        }
        let expiration_year = apple_pay_data.get_four_digit_expiry_year();
        let payment_information =
            PaymentInformation::ApplePay(Box::new(ApplePayPaymentInformation {
                tokenized_card: TokenizedCard {
                    number: apple_pay_data.application_primary_account_number,
                    cryptogram: Some(apple_pay_data.payment_data.online_payment_cryptogram),
                    transaction_type,
                    expiration_year,
                    expiration_month,
                },
            }));
        let merchant_defined_information = convert_metadata_to_merchant_defined_info(
            item.router_data
                .request
                .metadata
                .clone()
                .map(|metadata| metadata.expose()),
            item.router_data.request.merchant_order_id.clone(),
        );
        let ucaf_collection_indicator = match apple_pay_wallet_data
            .payment_method
            .network
            .to_lowercase()
            .as_str()
        {
            "mastercard" => Some("2".to_string()),
            _ => None,
        };
        Ok(Self {
            processing_information,
            payment_information,
            order_information,
            client_reference_information,
            consumer_authentication_information: Some(CybersourceConsumerAuthInformation {
                pares_status: None,
                ucaf_collection_indicator,
                cavv: None,
                ucaf_authentication_data: None,
                xid: None,
                directory_server_transaction_id: None,
                specification_version: None,
                pa_specification_version: None,
                veres_enrolled: None,
                eci_raw: None,
                authentication_date: None,
                effective_authentication_type: None,
                challenge_code: None,
                signed_pares_status_reason: None,
                challenge_cancel_code: None,
                network_score: None,
                acs_transaction_id: None,
                cavv_algorithm: None,
            }),
            merchant_defined_information,
            merchant_information: build_merchant_information(
                item.router_data.request.billing_descriptor.as_ref(),
            ),
            token_information: None,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &CybersourceRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        GooglePayWalletData,
    )> for CybersourcePaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, google_pay_data): (
            &CybersourceRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            GooglePayWalletData,
        ),
    ) -> Result<Self, Self::Error> {
        let email = item
            .router_data
            .resource_common_data
            .get_billing_email()
            .or(item.router_data.request.get_email())?;
        let bill_to = build_bill_to(
            item.router_data.resource_common_data.get_optional_billing(),
            email,
        )?;
        let order_information = OrderInformationWithBill::try_from((item, Some(bill_to)))?;

        let payment_information =
            PaymentInformation::GooglePayToken(Box::new(GooglePayTokenPaymentInformation {
                fluid_data: FluidData {
                    value: Secret::from(
                        BASE64_ENGINE.encode(
                            google_pay_data
                                .tokenization_data
                                .get_encrypted_google_pay_token()
                                .change_context(IntegrationError::MissingRequiredField {
                                    field_name: "gpay wallet_token",
                                    context: Default::default(),
                                })?,
                        ),
                    ),
                    descriptor: None,
                },
                tokenized_card: GooglePayTokenizedCard {
                    transaction_type: TransactionType::InApp,
                },
            }));
        let processing_information =
            ProcessingInformation::try_from((item, Some(PaymentSolution::GooglePay), None))?;
        let client_reference_information = ClientReferenceInformation::from(item);
        let merchant_defined_information = convert_metadata_to_merchant_defined_info(
            item.router_data
                .request
                .metadata
                .clone()
                .map(|metadata| metadata.expose()),
            item.router_data.request.merchant_order_id.clone(),
        );

        Ok(Self {
            processing_information,
            payment_information,
            order_information,
            client_reference_information,
            consumer_authentication_information: None,
            merchant_defined_information,
            merchant_information: build_merchant_information(
                item.router_data.request.billing_descriptor.as_ref(),
            ),
            token_information: None,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &CybersourceRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        Box<GooglePayDecryptedData>,
        GooglePayWalletData,
    )> for CybersourcePaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, google_pay_decrypted_data, google_pay_data): (
            &CybersourceRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            Box<GooglePayDecryptedData>,
            GooglePayWalletData,
        ),
    ) -> Result<Self, Self::Error> {
        let transaction_type = if item.router_data.request.off_session == Some(true) {
            TransactionType::StoredCredentials
        } else {
            TransactionType::InApp
        };
        let email = item
            .router_data
            .resource_common_data
            .get_billing_email()
            .or(item.router_data.request.get_email())?;
        let bill_to = build_bill_to(
            item.router_data.resource_common_data.get_optional_billing(),
            email,
        )?;
        let order_information = OrderInformationWithBill::try_from((item, Some(bill_to)))?;

        let expiration_month = google_pay_decrypted_data
            .get_expiry_month()
            .change_context(IntegrationError::InvalidDataFormat {
                field_name: "google_pay_decrypted_data.card_exp_month",
                context: Default::default(),
            })?;
        let expiration_year = google_pay_decrypted_data
            .get_four_digit_expiry_year()
            .change_context(IntegrationError::InvalidDataFormat {
                field_name: "google_pay_decrypted_data.card_exp_year",
                context: Default::default(),
            })?;
        let payment_information =
            PaymentInformation::GooglePay(Box::new(GooglePayPaymentInformation {
                tokenized_card: TokenizedCard {
                    number: google_pay_decrypted_data
                        .application_primary_account_number
                        .clone(),
                    cryptogram: google_pay_decrypted_data.cryptogram.clone(),
                    transaction_type,
                    expiration_year,
                    expiration_month,
                },
            }));
        let processing_information = ProcessingInformation::try_from((
            item,
            Some(PaymentSolution::GooglePay),
            Some(google_pay_data.info.card_network.clone()),
        ))?;
        let client_reference_information = ClientReferenceInformation::from(item);
        let merchant_defined_information = convert_metadata_to_merchant_defined_info(
            item.router_data
                .request
                .metadata
                .clone()
                .map(|metadata| metadata.expose()),
            item.router_data.request.merchant_order_id.clone(),
        );

        let ucaf_collection_indicator =
            match google_pay_data.info.card_network.to_lowercase().as_str() {
                "mastercard" => Some("2".to_string()),
                _ => None,
            };

        Ok(Self {
            processing_information,
            payment_information,
            order_information,
            client_reference_information,
            consumer_authentication_information: Some(CybersourceConsumerAuthInformation {
                pares_status: None,
                ucaf_collection_indicator,
                cavv: None,
                ucaf_authentication_data: None,
                xid: None,
                directory_server_transaction_id: None,
                specification_version: None,
                pa_specification_version: None,
                veres_enrolled: None,
                eci_raw: None,
                authentication_date: None,
                effective_authentication_type: None,
                challenge_code: None,
                signed_pares_status_reason: None,
                challenge_cancel_code: None,
                network_score: None,
                acs_transaction_id: None,
                cavv_algorithm: None,
            }),
            merchant_defined_information,
            merchant_information: build_merchant_information(
                item.router_data.request.billing_descriptor.as_ref(),
            ),
            token_information: None,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &CybersourceRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        Box<SamsungPayWalletData>,
    )> for CybersourcePaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, samsung_pay_data): (
            &CybersourceRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            Box<SamsungPayWalletData>,
        ),
    ) -> Result<Self, Self::Error> {
        let email = item
            .router_data
            .resource_common_data
            .get_billing_email()
            .or(item.router_data.request.get_email())?;
        let bill_to = build_bill_to(
            item.router_data.resource_common_data.get_optional_billing(),
            email,
        )?;
        let order_information = OrderInformationWithBill::try_from((item, Some(bill_to)))?;

        let payment_information = get_samsung_pay_payment_information(&samsung_pay_data)
            .attach_printable("Failed to get samsung pay payment information")?;

        let processing_information = ProcessingInformation::try_from((
            item,
            Some(PaymentSolution::SamsungPay),
            Some(samsung_pay_data.payment_credential.card_brand.to_string()),
        ))?;
        let client_reference_information = ClientReferenceInformation::from(item);
        let merchant_defined_information = convert_metadata_to_merchant_defined_info(
            item.router_data
                .request
                .metadata
                .clone()
                .map(|metadata| metadata.expose()),
            item.router_data.request.merchant_order_id.clone(),
        );

        Ok(Self {
            processing_information,
            payment_information,
            order_information,
            client_reference_information,
            consumer_authentication_information: None,
            merchant_defined_information,
            merchant_information: build_merchant_information(
                item.router_data.request.billing_descriptor.as_ref(),
            ),
            token_information: None,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &CybersourceRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        payment_method_data::BankDebitData,
    )> for CybersourcePaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, bank_debit_data): (
            &CybersourceRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            payment_method_data::BankDebitData,
        ),
    ) -> Result<Self, Self::Error> {
        match bank_debit_data {
            payment_method_data::BankDebitData::AchBankDebit {
                account_number,
                routing_number,
                bank_type,
                ..
            } => {
                let email = item
                    .router_data
                    .resource_common_data
                    .get_billing_email()
                    .or(item.router_data.request.get_email())?;
                let bill_to = build_bill_to(
                    item.router_data.resource_common_data.get_optional_billing(),
                    email,
                )?;
                let order_information = OrderInformationWithBill::try_from((item, Some(bill_to)))?;

                let account_type = match bank_type {
                    Some(common_enums::BankType::Savings) => ECheckAccountType::Savings,
                    // Default to Checking when bank_type is unspecified — matches
                    // Cybersource's most common ACH usage and mirrors typical merchant input.
                    Some(common_enums::BankType::Checking) | None => ECheckAccountType::Checking,
                    Some(common_enums::BankType::Transmission)
                    | Some(common_enums::BankType::Current)
                    | Some(common_enums::BankType::Bond)
                    | Some(common_enums::BankType::SubscriptionShare)
                    | Some(common_enums::BankType::Salary)
                    | Some(common_enums::BankType::Payment) => {
                        return Err(error_stack::report!(IntegrationError::NotSupported {
                            message:
                                domain_types::utils::get_unimplemented_payment_method_error_message(
                                    "Cybersource",
                                ),
                            connector: "Cybersource",
                            context: Default::default(),
                        }));
                    }
                };

                let payment_information =
                    PaymentInformation::ECheck(Box::new(ECheckPaymentInformation {
                        bank: ECheckBank {
                            account: ECheckBankAccount {
                                number: account_number,
                                account_type,
                            },
                            routing_number,
                        },
                        payment_type: ECheckPaymentType {
                            name: Secret::new("check".to_string()),
                        },
                    }));

                // ACH eCheck uses a minimal processingInformation; Cybersource's
                // pts/v2/payments returns SERVER_ERROR if card-only fields
                // (authorizationOptions / actionList / actionTokenTypes / capture)
                // are sent alongside paymentType.name = "check". secCode "WEB" is
                // the standard online-consumer-initiated SEC code for ACH debits.
                let processing_information = ProcessingInformation {
                    action_list: None,
                    action_token_types: None,
                    authorization_options: None,
                    commerce_indicator: Some(String::from("internet")),
                    capture: None,
                    capture_options: None,
                    payment_solution: None,
                    bank_transfer_options: Some(BankTransferOptions {
                        sec_code: String::from("WEB"),
                    }),
                    // purchaseLevel is card data and is not declared on an eCheck; the line
                    // items and level amounts of orderInformation are still sent.
                    purchase_level: None,
                };

                let client_reference_information = ClientReferenceInformation::from(item);
                let merchant_defined_information = convert_metadata_to_merchant_defined_info(
                    item.router_data
                        .request
                        .metadata
                        .clone()
                        .map(|metadata| metadata.expose()),
                    item.router_data.request.merchant_order_id.clone(),
                );

                Ok(Self {
                    processing_information,
                    payment_information,
                    order_information,
                    client_reference_information,
                    consumer_authentication_information: None,
                    merchant_defined_information,
                    merchant_information: build_merchant_information(
                        item.router_data.request.billing_descriptor.as_ref(),
                    ),
                    token_information: None,
                })
            }
            payment_method_data::BankDebitData::SepaBankDebit { .. }
            | payment_method_data::BankDebitData::SepaGuaranteedBankDebit { .. }
            | payment_method_data::BankDebitData::BecsBankDebit { .. }
            | payment_method_data::BankDebitData::BacsBankDebit { .. }
            | payment_method_data::BankDebitData::EftBankDebit { .. } => {
                Err(error_stack::report!(IntegrationError::NotSupported {
                    message: domain_types::utils::get_unimplemented_payment_method_error_message(
                        "Cybersource",
                    ),
                    connector: "Cybersource",
                    context: Default::default(),
                }))
            }
        }
    }
}

fn get_samsung_pay_payment_information<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    samsung_pay_data: &SamsungPayWalletData,
) -> Result<PaymentInformation<T>, error_stack::Report<IntegrationError>> {
    let samsung_pay_fluid_data_value =
        get_samsung_pay_fluid_data_value(&samsung_pay_data.payment_credential.token_data)?;

    let samsung_pay_fluid_data_str = serde_json::to_string(&samsung_pay_fluid_data_value)
        .change_context(IntegrationError::RequestEncodingFailed {
            context: Default::default(),
        })
        .attach_printable("Failed to serialize samsung pay fluid data")?;

    let payment_information =
        PaymentInformation::SamsungPay(Box::new(SamsungPayPaymentInformation {
            fluid_data: FluidData {
                value: Secret::new(BASE64_ENGINE.encode(samsung_pay_fluid_data_str)),
                descriptor: Some(BASE64_ENGINE.encode(FLUID_DATA_DESCRIPTOR_FOR_SAMSUNG_PAY)),
            },
            tokenized_card: SamsungPayTokenizedCard {
                transaction_type: TransactionType::InApp,
            },
        }));

    Ok(payment_information)
}

fn get_samsung_pay_fluid_data_value(
    samsung_pay_token_data: &payment_method_data::SamsungPayTokenData,
) -> Result<SamsungPayFluidDataValue, error_stack::Report<IntegrationError>> {
    let samsung_pay_header = jwt::decode_header(samsung_pay_token_data.data.peek())
        .change_context(IntegrationError::RequestEncodingFailed {
            context: Default::default(),
        })
        .attach_printable("Failed to decode samsung pay header")?;

    let samsung_pay_kid_optional = samsung_pay_header.claim("kid").and_then(|kid| kid.as_str());

    let public_key_hash = samsung_pay_kid_optional
        .get_required_value("samsung pay public_key_hash")
        .change_context(IntegrationError::RequestEncodingFailed {
            context: Default::default(),
        })?;

    let samsung_pay_fluid_data_value = SamsungPayFluidDataValue {
        public_key_hash: Secret::new(public_key_hash.to_string()),
        version: samsung_pay_token_data.version.clone(),
        data: Secret::new(consts::BASE64_ENGINE.encode(samsung_pay_token_data.data.peek())),
    };
    Ok(samsung_pay_fluid_data_value)
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        CybersourceRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for CybersourcePaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: CybersourceRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        match item.router_data.request.payment_method_data.clone() {
            PaymentMethodData::Card(ccard) => Self::try_from((&item, ccard)),
            PaymentMethodData::Wallet(wallet_data) => match wallet_data {
                WalletData::ApplePay(apple_pay_data) => match apple_pay_data
                    .payment_data
                    .get_decrypted_apple_pay_payment_data_optional()
                {
                    Some(decrypt_data) => {
                        Self::try_from((&item, Box::new(decrypt_data.clone()), *apple_pay_data))
                    }
                    None => {
                        let transaction_type = if item.router_data.request.off_session == Some(true)
                        {
                            TransactionType::StoredCredentials
                        } else {
                            TransactionType::InApp
                        };
                        let email = item
                            .router_data
                            .resource_common_data
                            .get_billing_email()
                            .or(item.router_data.request.get_email())?;
                        let bill_to = build_bill_to(
                            item.router_data.resource_common_data.get_optional_billing(),
                            email,
                        )?;
                        let order_information =
                            OrderInformationWithBill::try_from((&item, Some(bill_to)))?;
                        let processing_information = ProcessingInformation::try_from((
                            &item,
                            Some(PaymentSolution::ApplePay),
                            Some(apple_pay_data.payment_method.network.clone()),
                        ))?;
                        let client_reference_information = ClientReferenceInformation::from(&item);

                        let apple_pay_encrypted_data = apple_pay_data
                            .payment_data
                            .get_encrypted_apple_pay_payment_data_mandatory()
                            .change_context(IntegrationError::MissingRequiredField {
                                field_name: "Apple pay encrypted data",
                                context: Default::default(),
                            })?;
                        let payment_information = PaymentInformation::ApplePayToken(Box::new(
                            ApplePayTokenPaymentInformation {
                                fluid_data: FluidData {
                                    value: Secret::from(apple_pay_encrypted_data.clone()),
                                    descriptor: Some(FLUID_DATA_DESCRIPTOR.to_string()),
                                },
                                tokenized_card: ApplePayTokenizedCard { transaction_type },
                            },
                        ));
                        let merchant_defined_information =
                            convert_metadata_to_merchant_defined_info(
                                item.router_data
                                    .request
                                    .metadata
                                    .clone()
                                    .map(|metadata| metadata.expose()),
                                item.router_data.request.merchant_order_id.clone(),
                            );
                        let ucaf_collection_indicator = match apple_pay_data
                            .payment_method
                            .network
                            .to_lowercase()
                            .as_str()
                        {
                            "mastercard" => Some("2".to_string()),
                            _ => None,
                        };
                        Ok(Self {
                            processing_information,
                            payment_information,
                            order_information,
                            client_reference_information,
                            merchant_defined_information,
                            consumer_authentication_information: Some(
                                CybersourceConsumerAuthInformation {
                                    pares_status: None,
                                    ucaf_collection_indicator,
                                    cavv: None,
                                    ucaf_authentication_data: None,
                                    xid: None,
                                    directory_server_transaction_id: None,
                                    specification_version: None,
                                    pa_specification_version: None,
                                    veres_enrolled: None,
                                    eci_raw: None,
                                    authentication_date: None,
                                    effective_authentication_type: None,
                                    challenge_code: None,
                                    signed_pares_status_reason: None,
                                    challenge_cancel_code: None,
                                    network_score: None,
                                    acs_transaction_id: None,
                                    cavv_algorithm: None,
                                },
                            ),
                            merchant_information: build_merchant_information(
                                item.router_data.request.billing_descriptor.as_ref(),
                            ),
                            token_information: None,
                        })
                    }
                },
                WalletData::GooglePay(google_pay_data) => {
                    match &google_pay_data.tokenization_data {
                        payment_method_data::GpayTokenizationData::Decrypted(decrypt_data) => {
                            Self::try_from((
                                &item,
                                Box::new(decrypt_data.clone()),
                                *google_pay_data,
                            ))
                        }
                        payment_method_data::GpayTokenizationData::Encrypted(_) => {
                            Self::try_from((&item, *google_pay_data))
                        }
                    }
                }
                WalletData::SamsungPay(samsung_pay_data) => {
                    Self::try_from((&item, samsung_pay_data))
                }
                WalletData::Paze(paze_wallet_data) => {
                    let paze_decrypted_data = match *paze_wallet_data {
                        payment_method_data::PazeWalletData::Decrypted(paze_decrypted_data) => {
                            Ok(*paze_decrypted_data)
                        }
                        payment_method_data::PazeWalletData::CompleteResponse(
                            complete_response,
                        ) => {
                            // TODO: This needs to be tested.
                            serde_json::from_str::<PazeDecryptedData>(complete_response.peek())
                                .change_context(IntegrationError::InvalidWalletToken {
                                    wallet_name: "Paze".to_string(),
                                    context: Default::default(),
                                })
                        }
                    }?;
                    Self::try_from((&item, Box::new(paze_decrypted_data)))
                }
                WalletData::AliPayQr(_)
                | WalletData::AliPayRedirect(_)
                | WalletData::AliPayHkRedirect(_)
                | WalletData::AliPayHkQr(_)
                | WalletData::AmazonPayRedirect(_)
                | WalletData::BluecodeRedirect {}
                | WalletData::MomoRedirect(_)
                | WalletData::KakaoPayRedirect(_)
                | WalletData::GoPayRedirect(_)
                | WalletData::GcashRedirect(_)
                | WalletData::ApplePayRedirect(_)
                | WalletData::ApplePayThirdPartySdk(_)
                | WalletData::DanaRedirect {}
                | WalletData::LinePayRedirect {}
                | WalletData::GrabpayRedirect {}
                | WalletData::GooglePayRedirect(_)
                | WalletData::GooglePayThirdPartySdk(_)
                | WalletData::MbWayRedirect(_)
                | WalletData::MobilePayRedirect(_)
                | WalletData::PaypalRedirect(_)
                | WalletData::PaypalSdk(_)
                | WalletData::TwintRedirect {}
                | WalletData::VippsRedirect {}
                | WalletData::TouchNGoRedirect(_)
                | WalletData::WeChatPayRedirect(_)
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
                | WalletData::Masterpass {}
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
                | WalletData::Neteller(_)
                | WalletData::PaypayRedirect(_)
                | WalletData::NaverpayRedirect(_)
                | WalletData::TruemoneyWalletRedirect(_)
                | WalletData::TruemoneyWalletQr(_)
                | WalletData::RabbitLinePayRedirect(_)
                | WalletData::RabbitLinePayQr(_) => {
                    Err(error_stack::report!(IntegrationError::NotSupported {
                        message:
                            domain_types::utils::get_unimplemented_payment_method_error_message(
                                "Cybersource",
                            ),
                        connector: "Cybersource",
                        context: Default::default(),
                    }))
                }
            },
            PaymentMethodData::NetworkToken(token_data) => Self::try_from((&item, token_data)),
            PaymentMethodData::PaymentMethodToken(token_data) => {
                let token = token_data.token.clone();

                let email = item
                    .router_data
                    .resource_common_data
                    .get_billing_email()
                    .or(item.router_data.request.get_email())?;
                let bill_to = build_bill_to(
                    item.router_data.resource_common_data.get_optional_billing(),
                    email,
                )?;
                let order_information = OrderInformationWithBill::try_from((&item, Some(bill_to)))?;
                let processing_information = ProcessingInformation::try_from((&item, None, None))?;
                let client_reference_information = ClientReferenceInformation::from(&item);
                let merchant_defined_information = convert_metadata_to_merchant_defined_info(
                    item.router_data
                        .request
                        .metadata
                        .clone()
                        .map(|metadata| metadata.expose()),
                    item.router_data.request.merchant_order_id.clone(),
                );

                Ok(Self {
                    processing_information,
                    payment_information: PaymentInformation::CardToken(Box::new(
                        CardTokenPaymentInformation {},
                    )),
                    order_information,
                    client_reference_information,
                    consumer_authentication_information: None,
                    merchant_defined_information,
                    merchant_information: build_merchant_information(
                        item.router_data.request.billing_descriptor.as_ref(),
                    ),
                    token_information: Some(CybersourceTokenInformationRequest {
                        transient_token_jwt: token,
                    }),
                })
            }
            PaymentMethodData::BankDebit(bank_debit_data) => {
                Self::try_from((&item, bank_debit_data))
            }
            PaymentMethodData::MandatePayment
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
            | PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::PayLater(_)
            | PaymentMethodData::BankRedirect(_)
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
            | PaymentMethodData::WalletProxy(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_) => {
                Err(error_stack::report!(IntegrationError::NotSupported {
                    message: domain_types::utils::get_unimplemented_payment_method_error_message(
                        "Cybersource",
                    ),
                    connector: "Cybersource",
                    context: Default::default(),
                }))
            }
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceAuthSetupRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    payment_information: PaymentInformation<T>,
    client_reference_information: ClientReferenceInformation,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        CybersourceRouterData<
            RouterDataV2<
                PreAuthenticate,
                PaymentFlowData,
                PaymentsPreAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for CybersourceAuthSetupRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: CybersourceRouterData<
            RouterDataV2<
                PreAuthenticate,
                PaymentFlowData,
                PaymentsPreAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let payment_method_data = item
            .router_data
            .request
            .payment_method_data
            .as_ref()
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "payment_method_data",
                context: Default::default(),
            })?;

        match payment_method_data.clone() {
            PaymentMethodData::Card(ccard) => {
                let card_type = resolve_cybersource_card_type(
                    ccard.card_network.clone(),
                    ccard.card_number.peek(),
                );

                let payment_information =
                    PaymentInformation::Cards(Box::new(CardPaymentInformation {
                        card: Card {
                            number: ccard.card_number,
                            expiration_month: ccard.card_exp_month,
                            expiration_year: ccard.card_exp_year,
                            security_code: Some(ccard.card_cvc),
                            card_type,
                            type_selection_indicator: Some("1".to_owned()),
                        },
                    }));
                let client_reference_information = ClientReferenceInformation::from(&item);
                Ok(Self {
                    payment_information,
                    client_reference_information,
                })
            }
            PaymentMethodData::Wallet(_)
            | PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::PayLater(_)
            | PaymentMethodData::BankRedirect(_)
            | PaymentMethodData::BankDebit(_)
            | PaymentMethodData::BankTransfer(_)
            | PaymentMethodData::Crypto(_)
            | PaymentMethodData::MandatePayment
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
            | PaymentMethodData::WalletProxy(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_) => {
                Err(error_stack::report!(IntegrationError::NotSupported {
                    message: utils::get_unimplemented_payment_method_error_message("Cybersource"),
                    connector: "Cybersource",
                    context: Default::default(),
                }))
            }
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourcePaymentsCaptureRequest {
    processing_information: ProcessingInformation,
    order_information: OrderInformationWithBill,
    client_reference_information: ClientReferenceInformation,
    #[serde(skip_serializing_if = "Option::is_none")]
    merchant_defined_information: Option<Vec<utils::MerchantDefinedInformation>>,
}

// CyberSource's PATCH /pts/v2/payments/{id} endpoint rejects requests that include
// `clientReferenceInformation` at the top level (400: "One or more fields in the
// request contains invalid data"). The merchant reference from the parent payment
// is preserved by CyberSource and echoed back in the incremental auth response.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourcePaymentsIncrementalAuthorizationRequest {
    processing_information: ProcessingInformation,
    order_information: OrderInformationIncrementalAuthorization,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        CybersourceRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for CybersourcePaymentsCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: CybersourceRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let merchant_defined_information = convert_metadata_to_merchant_defined_info(
            item.router_data
                .request
                .metadata
                .clone()
                .map(|metadata| metadata.expose()),
            item.router_data.request.merchant_order_id.clone(),
        );

        let is_final = matches!(
            item.router_data.request.capture_method,
            Some(common_enums::CaptureMethod::Manual)
        )
        .then_some(true);
        let total_amount = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.capture_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;
        Ok(Self {
            processing_information: ProcessingInformation {
                capture_options: Some(CaptureOptions {
                    capture_sequence_number: 1,
                    total_capture_count: 1,
                    is_final,
                }),
                action_list: None,
                action_token_types: None,
                authorization_options: None,
                capture: None,
                commerce_indicator: Some(String::from("internet")),
                payment_solution: None,
                bank_transfer_options: None,
                purchase_level: None,
            },
            order_information: OrderInformationWithBill {
                amount_details: Amount {
                    tax_amount: None,
                    discount_amount: None,
                    duty_amount: None,
                    freight_amount: None,
                    total_amount,
                    currency: item.router_data.request.currency,
                },
                bill_to: None,
                ship_to: None,
                line_items: None,
                invoice_details: None,
            },
            client_reference_information: ClientReferenceInformation {
                code: Some(
                    item.router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                ),
            },
            merchant_defined_information,
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceVoidRequest {
    client_reference_information: ClientReferenceInformation,
    reversal_information: ReversalInformation,
    #[serde(skip_serializing_if = "Option::is_none")]
    merchant_defined_information: Option<Vec<utils::MerchantDefinedInformation>>,
    // The connector documentation does not mention the merchantDefinedInformation field for Void requests. But this has been still added because it works!
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReversalInformation {
    amount_details: Amount,
    reason: String,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        CybersourceRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for CybersourceVoidRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        value: CybersourceRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let merchant_defined_information = convert_metadata_to_merchant_defined_info(
            value
                .router_data
                .request
                .metadata
                .clone()
                .map(|metadata| metadata.expose()),
            value.router_data.request.merchant_order_id.clone(),
        );

        let currency =
            value
                .router_data
                .request
                .currency
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: "currency",
                    context: Default::default(),
                })?;
        let amount =
            value
                .router_data
                .request
                .money
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: "amount",
                    context: Default::default(),
                })?;
        let total_amount = value
            .connector
            .amount_converter
            .convert(&amount)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;
        Ok(Self {
            client_reference_information: ClientReferenceInformation {
                code: Some(
                    value
                        .router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                ),
            },
            reversal_information: ReversalInformation {
                amount_details: Amount {
                    tax_amount: None,
                    discount_amount: None,
                    duty_amount: None,
                    freight_amount: None,
                    total_amount,
                    currency,
                },
                reason: value
                    .router_data
                    .request
                    .cancellation_reason
                    .clone()
                    .ok_or(IntegrationError::MissingRequiredField {
                        field_name: "Cancellation Reason",
                        context: Default::default(),
                    })?,
            },
            merchant_defined_information,
        })
    }
}

// VoidPC (post-capture void) request — used with PaymentsCancelPostCaptureData.
//
// This targets the CyberSource capture-void endpoint:
//   POST /pts/v2/captures/{capture_id}/voids
//
// This is distinct from the authorization-reversal endpoint
// (/pts/v2/payments/{id}/reversals) which requires reversalInformation.amountDetails.
// The capture-void endpoint requires only clientReferenceInformation.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceVoidPCRequest {
    client_reference_information: ClientReferenceInformation,
    #[serde(skip_serializing_if = "Option::is_none")]
    order_information: Option<OrderInformation>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        CybersourceRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for CybersourceVoidPCRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        value: CybersourceRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let order_information = value
            .router_data
            .request
            .money
            .as_ref()
            .map(|amount| {
                let total_amount = value
                    .connector
                    .amount_converter
                    .convert(amount)
                    .change_context(IntegrationError::AmountConversionFailed {
                        context: Default::default(),
                    })?;
                Ok::<_, Self::Error>(OrderInformation {
                    amount_details: Amount {
                        total_amount,
                        currency: amount.currency(),
                        discount_amount: None,
                        duty_amount: None,
                        freight_amount: None,
                        tax_amount: None,
                    },
                })
            })
            .transpose()?;
        Ok(Self {
            order_information,
            client_reference_information: ClientReferenceInformation {
                code: Some(
                    value
                        .router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                ),
            },
        })
    }
}

fn map_cybersource_void_pc_status(
    status: CybersourcePaymentStatus,
) -> common_enums::PostCaptureVoidStatus {
    match status {
        CybersourcePaymentStatus::Voided
        | CybersourcePaymentStatus::Reversed
        | CybersourcePaymentStatus::Cancelled => common_enums::PostCaptureVoidStatus::Succeeded,
        CybersourcePaymentStatus::Failed
        | CybersourcePaymentStatus::Declined
        | CybersourcePaymentStatus::AuthorizedRiskDeclined
        | CybersourcePaymentStatus::Rejected
        | CybersourcePaymentStatus::InvalidRequest
        | CybersourcePaymentStatus::ServerError => common_enums::PostCaptureVoidStatus::Failed,
        CybersourcePaymentStatus::Authorized
        | CybersourcePaymentStatus::Succeeded
        | CybersourcePaymentStatus::Transmitted
        | CybersourcePaymentStatus::Pending
        | CybersourcePaymentStatus::Challenge
        | CybersourcePaymentStatus::AuthorizedPendingReview
        | CybersourcePaymentStatus::PendingAuthentication
        | CybersourcePaymentStatus::PendingReview
        | CybersourcePaymentStatus::Accepted
        | CybersourcePaymentStatus::StatusNotReceived
        | CybersourcePaymentStatus::PartialAuthorized
        | CybersourcePaymentStatus::Unknown => common_enums::PostCaptureVoidStatus::Pending,
    }
}

impl<F> TryFrom<ResponseRouterData<CybersourcePaymentsResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<CybersourcePaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let post_capture_void_status = map_cybersource_void_pc_status(
            item.response
                .status
                .clone()
                .unwrap_or(CybersourcePaymentStatus::StatusNotReceived),
        );
        let response = if post_capture_void_status.is_post_capture_void_failure() {
            Err(get_error_response(
                &item.response.error_information,
                &item.response.processor_information,
                &item.response.risk_information,
                None,
                item.http_code,
                item.response.id.clone(),
            ))
        } else {
            Ok(PaymentsResponseData::PostCaptureVoidResponse {
                post_capture_void_status,
                connector_reference_id: Some(item.response.id.clone()),
                status_code: item.http_code,
            })
        };
        Ok(Self {
            response,
            ..item.router_data
        })
    }
}

pub struct CybersourceAuthType {
    pub(super) api_key: Secret<String>,
    pub(super) merchant_account: Secret<String>,
    pub(super) api_secret: Secret<String>,
    pub(super) disable_avs: Option<bool>,
    pub(super) disable_cvn: Option<bool>,
}

impl TryFrom<&ConnectorSpecificConfig> for CybersourceAuthType {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        if let ConnectorSpecificConfig::Cybersource {
            api_key,
            merchant_account,
            api_secret,
            disable_avs,
            disable_cvn,
            ..
        } = auth_type
        {
            Ok(Self {
                api_key: api_key.to_owned(),
                merchant_account: merchant_account.to_owned(),
                api_secret: api_secret.to_owned(),
                disable_avs: *disable_avs,
                disable_cvn: *disable_cvn,
            })
        } else {
            Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            })?
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AuthorizationStatus {
    Success,
    Failure,
    Processing,
    Unresolved,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CybersourcePaymentStatus {
    Authorized,
    Succeeded,
    Failed,
    Voided,
    Reversed,
    Pending,
    Declined,
    Rejected,
    Challenge,
    AuthorizedPendingReview,
    AuthorizedRiskDeclined,
    Transmitted,
    InvalidRequest,
    ServerError,
    PendingAuthentication,
    PendingReview,
    Accepted,
    Cancelled,
    StatusNotReceived,
    PartialAuthorized,
    /// Any status this connector does not list. It parses instead of failing the
    /// whole payment / sync response, and is never mapped to a terminal status.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CybersourceIncrementalAuthorizationStatus {
    Authorized,
    Declined,
    AuthorizedPendingReview,
}

pub fn map_cybersource_attempt_status(
    status: CybersourcePaymentStatus,
    capture: bool,
) -> common_enums::AttemptStatus {
    match status {
        CybersourcePaymentStatus::Authorized => {
            if capture {
                // Because Cybersource will return Payment Status as Authorized even in AutoCapture Payment
                common_enums::AttemptStatus::Charged
            } else {
                common_enums::AttemptStatus::Authorized
            }
        }
        CybersourcePaymentStatus::Succeeded | CybersourcePaymentStatus::Transmitted => {
            common_enums::AttemptStatus::Charged
        }
        CybersourcePaymentStatus::Voided
        | CybersourcePaymentStatus::Reversed
        | CybersourcePaymentStatus::Cancelled => common_enums::AttemptStatus::Voided,
        CybersourcePaymentStatus::Failed
        | CybersourcePaymentStatus::Declined
        | CybersourcePaymentStatus::AuthorizedRiskDeclined
        | CybersourcePaymentStatus::Rejected
        | CybersourcePaymentStatus::InvalidRequest
        | CybersourcePaymentStatus::ServerError => common_enums::AttemptStatus::Failure,
        CybersourcePaymentStatus::PendingAuthentication => {
            common_enums::AttemptStatus::AuthenticationPending
        }
        CybersourcePaymentStatus::PendingReview
        | CybersourcePaymentStatus::StatusNotReceived
        | CybersourcePaymentStatus::Challenge
        | CybersourcePaymentStatus::Accepted
        | CybersourcePaymentStatus::Pending
        | CybersourcePaymentStatus::AuthorizedPendingReview => common_enums::AttemptStatus::Pending,
        // A partial approval is not a completed authorization and an unlisted status
        // proves nothing either way: both stay non-terminal, as Hyperswitch keeps the
        // previous status for them.
        CybersourcePaymentStatus::PartialAuthorized | CybersourcePaymentStatus::Unknown => {
            common_enums::AttemptStatus::Pending
        }
    }
}
impl From<CybersourceIncrementalAuthorizationStatus> for AuthorizationStatus {
    fn from(item: CybersourceIncrementalAuthorizationStatus) -> Self {
        match item {
            CybersourceIncrementalAuthorizationStatus::Authorized => Self::Success,
            CybersourceIncrementalAuthorizationStatus::AuthorizedPendingReview => Self::Processing,
            CybersourceIncrementalAuthorizationStatus::Declined => Self::Failure,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourcePaymentsResponse {
    id: String,
    status: Option<CybersourcePaymentStatus>,
    client_reference_information: Option<ClientReferenceInformation>,
    processor_information: Option<ClientProcessorInformation>,
    risk_information: Option<ClientRiskInformation>,
    token_information: Option<CybersourceTokenInformation>,
    error_information: Option<CybersourceErrorInformation>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceErrorInformationResponse {
    id: String,
    error_information: CybersourceErrorInformation,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceConsumerAuthInformationResponse {
    access_token: Secret<String>,
    device_data_collection_url: String,
    reference_id: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientAuthSetupInfoResponse {
    id: String,
    client_reference_information: ClientReferenceInformation,
    consumer_authentication_information: CybersourceConsumerAuthInformationResponse,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum CybersourceAuthSetupResponse {
    ClientAuthSetupInfo(Box<ClientAuthSetupInfoResponse>),
    ErrorInformation(Box<CybersourceErrorInformationResponse>),
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourcePaymentsIncrementalAuthorizationResponse {
    pub id: String,
    pub status: CybersourceIncrementalAuthorizationStatus,
    pub client_reference_information: Option<ClientReferenceInformation>,
    pub error_information: Option<CybersourceErrorInformation>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        CybersourceRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for CybersourcePaymentsIncrementalAuthorizationRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: CybersourceRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;

        // Convert the incremental (additional) amount to the connector's expected
        // StringMajorUnit format (e.g. "10.00").
        let additional_amount = item
            .connector
            .amount_converter
            .convert(&request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })
            .attach_printable(
                "Failed to convert additional_amount for CyberSource incremental authorization",
            )?;

        // storedCredentialUsed=true is set unconditionally for both sandbox and production:
        // incremental authorization only applies to an already-authorized (stored-credential)
        // payment, so the flag is always true here. This mirrors the hyperswitch reference
        // implementation, which has been production-validated.
        let processing_information = ProcessingInformation {
            action_list: None,
            action_token_types: None,
            authorization_options: Some(CybersourceAuthorizationOptions {
                initiator: Some(CybersourcePaymentInitiator {
                    initiator_type: None,
                    credential_stored_on_file: None,
                    stored_credential_used: Some(true),
                }),
                merchant_initiated_transaction: None,
                ignore_avs_result: None,
                ignore_cv_result: None,
            }),
            commerce_indicator: Some(CybersourceCommerceIndicator::Internet.to_string()),
            capture: None,
            capture_options: None,
            payment_solution: None,
            bank_transfer_options: None,
            purchase_level: None,
        };

        let order_information = OrderInformationIncrementalAuthorization {
            amount_details: AdditionalAmount {
                additional_amount,
                currency: request.currency.to_string(),
            },
        };

        Ok(Self {
            processing_information,
            order_information,
        })
    }
}

// Map the CyberSource incremental authorization response into RouterDataV2.
// On success, CyberSource returns HTTP 201 with a status of "AUTHORIZED" /
// "AUTHORIZED_PENDING_REVIEW" / "DECLINED". We mirror this into
// common_enums::AuthorizationStatus and preserve the `id` as the
// connector_authorization_id.
impl TryFrom<ResponseRouterData<CybersourcePaymentsIncrementalAuthorizationResponse, Self>>
    for RouterDataV2<
        IncrementalAuthorization,
        PaymentFlowData,
        PaymentsIncrementalAuthorizationData,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<CybersourcePaymentsIncrementalAuthorizationResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let http_code = item.http_code;

        // If the connector returned error_information, surface it as a failure response.
        if let Some(error_info) = response.error_information.as_ref() {
            let detailed_error_info = error_info.details.as_ref().map(|details| {
                details
                    .iter()
                    .map(|det| format!("{} : {}", det.field, det.reason))
                    .collect::<Vec<_>>()
                    .join(", ")
            });
            let reason = get_error_reason(error_info.message.clone(), detailed_error_info, None);
            return Ok(Self {
                response: Err(ErrorResponse {
                    status_code: http_code,
                    code: error_info
                        .reason
                        .clone()
                        .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                    message: error_info
                        .message
                        .clone()
                        .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                    reason,
                    attempt_status: None,
                    connector_transaction_id: Some(response.id.clone()),
                    network_advice_code: None,
                    network_decline_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..item.router_data
            });
        }

        // Map CyberSource's incremental-authorization status to common_enums::AuthorizationStatus.
        // Match is exhaustive on purpose — any new status variant added upstream will fail to
        // compile here so it cannot be silently ignored.
        let authorization_status: common_enums::AuthorizationStatus = match response.status {
            CybersourceIncrementalAuthorizationStatus::Authorized => {
                common_enums::AuthorizationStatus::Success
            }
            CybersourceIncrementalAuthorizationStatus::AuthorizedPendingReview => {
                common_enums::AuthorizationStatus::Processing
            }
            CybersourceIncrementalAuthorizationStatus::Declined => {
                common_enums::AuthorizationStatus::Failure
            }
        };

        Ok(Self {
            response: Ok(PaymentsResponseData::IncrementalAuthorizationResponse {
                status: authorization_status,
                connector_authorization_id: Some(response.id),
                status_code: http_code,
            }),
            ..item.router_data
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientReferenceInformation {
    code: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientProcessorInformation {
    network_transaction_id: Option<String>,
    avs: Option<Avs>,
    card_verification: Option<CardVerification>,
    merchant_advice: Option<MerchantAdvice>,
    response_code: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MerchantAdvice {
    code: Option<String>,
    code_raw: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardVerification {
    result_code: Option<String>,
    result_code_raw: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Avs {
    code: Option<String>,
    code_raw: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientRiskInformation {
    rules: Option<Vec<ClientRiskInformationRules>>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ClientRiskInformationRules {
    name: Option<Secret<String>>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceTokenInformation {
    payment_instrument: Option<CybersoucrePaymentInstrument>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CybersourceErrorInformation {
    reason: Option<String>,
    message: Option<String>,
    details: Option<Vec<Details>>,
}

fn get_error_response_if_failure(
    (info_response, status, http_code): (
        &CybersourcePaymentsResponse,
        common_enums::AttemptStatus,
        u16,
    ),
) -> Option<ErrorResponse> {
    if domain_types::utils::is_payment_failure(status) {
        Some(get_error_response(
            &info_response.error_information,
            &info_response.processor_information,
            &info_response.risk_information,
            Some(status),
            http_code,
            info_response.id.clone(),
        ))
    } else {
        None
    }
}

fn get_payment_response(
    (info_response, status, http_code): (
        &CybersourcePaymentsResponse,
        common_enums::AttemptStatus,
        u16,
    ),
) -> Result<PaymentsResponseData, Box<ErrorResponse>> {
    let error_response = get_error_response_if_failure((info_response, status, http_code));
    match error_response {
        Some(error) => Err(Box::new(error)),
        None => {
            let incremental_authorization_allowed =
                Some(status == common_enums::AttemptStatus::Authorized);
            let mandate_reference =
                info_response
                    .token_information
                    .clone()
                    .map(|token_info| MandateReference {
                        connector_mandate_id: token_info
                            .payment_instrument
                            .map(|payment_instrument| payment_instrument.id.expose())
                            .map(Into::into),
                        payment_method_id: None,
                        connector_mandate_request_reference_id: None,
                        mandate_metadata: None,
                    });

            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(info_response.id.clone()),
                redirection_data: None,
                mandate_reference: mandate_reference.map(Box::new),
                connector_metadata: None,
                network_txn_id: info_response.processor_information.as_ref().and_then(
                    |processor_information| processor_information.network_transaction_id.clone(),
                ),
                network_txn_link_id: None,
                connector_response_reference_id: Some(
                    info_response
                        .client_reference_information
                        .clone()
                        .and_then(|client_reference_information| client_reference_information.code)
                        .unwrap_or(info_response.id.clone()),
                ),
                incremental_authorization_allowed,
                status_code: http_code,
                splits: None,
                payment_account_reference: None,
            })
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<CybersourcePaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<CybersourcePaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let status = map_cybersource_attempt_status(
            item.response
                .status
                .clone()
                .unwrap_or(CybersourcePaymentStatus::StatusNotReceived),
            item.router_data.request.is_auto_capture(),
        );
        let response =
            get_payment_response((&item.response, status, item.http_code)).map_err(|err| *err);
        let connector_response = item
            .response
            .processor_information
            .as_ref()
            .map(AdditionalPaymentMethodConnectorResponse::from)
            .map(domain_types::router_data::ConnectorResponseData::with_additional_payment_method_data);
        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                connector_response,
                ..item.router_data.resource_common_data
            },
            response,
            ..item.router_data
        })
    }
}

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<CybersourceAuthSetupResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsPreAuthenticateData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<CybersourceAuthSetupResponse, Self>,
    ) -> Result<Self, Self::Error> {
        match item.response {
            CybersourceAuthSetupResponse::ClientAuthSetupInfo(info_response) => Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: common_enums::AttemptStatus::AuthenticationPending,
                    ..item.router_data.resource_common_data
                },
                response: Ok(PaymentsResponseData::PreAuthenticateResponse {
                    resource_id: None,
                    redirection_data: Some(Box::new(RedirectForm::CybersourceAuthSetup {
                        access_token: info_response
                            .consumer_authentication_information
                            .access_token,
                        ddc_url: info_response
                            .consumer_authentication_information
                            .device_data_collection_url,
                        reference_id: info_response
                            .consumer_authentication_information
                            .reference_id,
                    })),
                    connector_response_reference_id: Some(
                        info_response
                            .client_reference_information
                            .code
                            .unwrap_or(info_response.id.clone()),
                    ),
                    status_code: item.http_code,
                    authentication_data: None,
                }),
                ..item.router_data
            }),
            CybersourceAuthSetupResponse::ErrorInformation(error_response) => {
                let detailed_error_info =
                    error_response
                        .error_information
                        .details
                        .to_owned()
                        .map(|details| {
                            details
                                .iter()
                                .map(|details| format!("{} : {}", details.field, details.reason))
                                .collect::<Vec<_>>()
                                .join(", ")
                        });

                let reason = get_error_reason(
                    error_response.error_information.message,
                    detailed_error_info,
                    None,
                );
                let error_message = error_response.error_information.reason;
                Ok(Self {
                    response: Err(ErrorResponse {
                        code: error_message.clone().unwrap_or(NO_ERROR_CODE.to_string()),
                        message: error_message.unwrap_or(NO_ERROR_MESSAGE.to_string()),
                        reason,
                        status_code: item.http_code,
                        attempt_status: None,
                        connector_transaction_id: Some(error_response.id.clone()),
                        network_advice_code: None,
                        network_decline_code: None,
                        network_error_message: None,
                        typed_connector_response: None,
                        raw_connector_response: None,
                        raw_connector_request: None,
                        typed_connector_request: None,
                    }),
                    resource_common_data: PaymentFlowData {
                        status: common_enums::AttemptStatus::AuthenticationFailed,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                })
            }
        }
    }
}

/// `consumerAuthenticationInformation.deviceChannel` of the enrollment check: the
/// channel the cardholder is authenticated on (`Browser` or `SDK`; the documented
/// third value `3RI` is merchant-initiated and has no request input here).
#[derive(Debug, Clone, Serialize)]
pub enum CybersourceDeviceChannel {
    Browser,
    #[serde(rename = "SDK")]
    Sdk,
}

impl TryFrom<&DeviceChannel> for CybersourceDeviceChannel {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(channel: &DeviceChannel) -> Result<Self, Self::Error> {
        match channel {
            DeviceChannel::Browser => Ok(Self::Browser),
            DeviceChannel::App => Ok(Self::Sdk),
            DeviceChannel::ThreeRi => Err(IntegrationError::NotSupported {
                message: "3DS Requestor Initiated authentication".to_string(),
                connector: "Cybersource",
                context: Default::default(),
            }
            .into()),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceConsumerAuthInformationRequest {
    return_url: String,
    reference_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    device_channel: Option<CybersourceDeviceChannel>,
}

/// `deviceInformation` of the enrollment check: the browser data the directory
/// server needs to qualify a transaction for EMV 3-D Secure. Mirrors Hyperswitch.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceDeviceInformation {
    http_accept_content: String,
    http_browser_color_depth: String,
    http_browser_java_enabled: bool,
    http_browser_java_script_enabled: bool,
    http_browser_language: String,
    http_browser_screen_height: String,
    http_browser_screen_width: String,
    http_browser_time_difference: String,
    ip_address: Secret<String, pii::IpAddress>,
    user_agent_browser_value: String,
}

impl TryFrom<&router_request_types::BrowserInformation> for CybersourceDeviceInformation {
    type Error = error_stack::Report<IntegrationError>;

    /// All ten fields are required once browser information is supplied: a partial
    /// `deviceInformation` makes the directory server reject the EMV 3DS request, so
    /// a missing field is refused here (`browser_info.<field>`) instead of being sent.
    fn try_from(
        browser_info: &router_request_types::BrowserInformation,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            http_accept_content: browser_info.get_accept_header()?,
            http_browser_color_depth: browser_info.get_color_depth()?.to_string(),
            http_browser_java_enabled: browser_info.get_java_enabled()?,
            http_browser_java_script_enabled: browser_info.get_java_script_enabled()?,
            http_browser_language: browser_info.get_language()?,
            http_browser_screen_height: browser_info.get_screen_height()?.to_string(),
            http_browser_screen_width: browser_info.get_screen_width()?.to_string(),
            http_browser_time_difference: browser_info.get_time_zone()?.to_string(),
            ip_address: browser_info.get_ip_address()?,
            user_agent_browser_value: browser_info.get_user_agent()?,
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceAuthEnrollmentRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    payment_information: PaymentInformation<T>,
    client_reference_information: ClientReferenceInformation,
    consumer_authentication_information: CybersourceConsumerAuthInformationRequest,
    order_information: OrderInformationWithBill,
    #[serde(skip_serializing_if = "Option::is_none")]
    device_information: Option<CybersourceDeviceInformation>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct CybersourceRedirectionAuthResponse {
    pub transaction_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceConsumerAuthInformationValidateRequest {
    authentication_transaction_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceAuthValidateRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    payment_information: PaymentInformation<T>,
    client_reference_information: ClientReferenceInformation,
    consumer_authentication_information: CybersourceConsumerAuthInformationValidateRequest,
    order_information: OrderInformation,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        CybersourceRouterData<
            RouterDataV2<
                PostAuthenticate,
                PaymentFlowData,
                PaymentsPostAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for CybersourceAuthValidateRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: CybersourceRouterData<
            RouterDataV2<
                PostAuthenticate,
                PaymentFlowData,
                PaymentsPostAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let client_reference_information = ClientReferenceInformation {
            code: Some(
                item.router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
        };
        let payment_method_data = item.router_data.request.payment_method_data.clone().ok_or(
            IntegrationError::MissingRequiredField {
                field_name: "payment_method_data",
                context: Default::default(),
            },
        )?;
        let payment_information = match payment_method_data {
            PaymentMethodData::Card(ccard) => {
                let card_type = resolve_cybersource_card_type(
                    ccard.card_network.clone(),
                    ccard.card_number.peek(),
                );

                Ok(PaymentInformation::Cards(Box::new(
                    CardPaymentInformation {
                        card: Card {
                            number: ccard.card_number,
                            expiration_month: ccard.card_exp_month,
                            expiration_year: ccard.card_exp_year,
                            security_code: Some(ccard.card_cvc),
                            card_type,
                            type_selection_indicator: Some("1".to_owned()),
                        },
                    },
                )))
            }
            PaymentMethodData::Wallet(_)
            | PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::PayLater(_)
            | PaymentMethodData::BankRedirect(_)
            | PaymentMethodData::BankDebit(_)
            | PaymentMethodData::BankTransfer(_)
            | PaymentMethodData::Crypto(_)
            | PaymentMethodData::MandatePayment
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
            | PaymentMethodData::WalletProxy(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_) => {
                Err(IntegrationError::NotImplemented(
                    utils::get_unimplemented_payment_method_error_message("Cybersource"),
                    Default::default(),
                ))
            }
        }?;

        let redirect_response = item.router_data.request.redirect_response.clone().ok_or(
            IntegrationError::MissingRequiredField {
                field_name: "redirect_response",
                context: Default::default(),
            },
        )?;
        let total_amount = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;
        let amount_details = Amount {
            tax_amount: None,
            discount_amount: None,
            duty_amount: None,
            freight_amount: None,
            total_amount,
            currency: item.router_data.request.currency.ok_or(
                IntegrationError::MissingRequiredField {
                    field_name: "currency",
                    context: Default::default(),
                },
            )?,
        };

        let redirection_response: CybersourceRedirectionAuthResponse = redirect_response
            .payload
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "request.redirect_response.payload",
                context: Default::default(),
            })?
            .expose()
            .parse_value("CybersourceRedirectionAuthResponse")
            .change_context(IntegrationError::InvalidDataFormat {
                field_name: "CybersourceRedirectionAuthResponse",
                context: Default::default(),
            })?;
        let order_information = OrderInformation { amount_details };

        Ok(Self {
            payment_information,
            client_reference_information,
            consumer_authentication_information:
                CybersourceConsumerAuthInformationValidateRequest {
                    authentication_transaction_id: redirection_response.transaction_id,
                },
            order_information,
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum CybersourceAuthenticateResponse {
    ClientAuthCheckInfo(Box<ClientAuthCheckInfoResponse>),
    ErrorInformation(Box<CybersourceErrorInformationResponse>),
}

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<CybersourceAuthenticateResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsAuthenticateData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<CybersourceAuthenticateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        match item.response {
            CybersourceAuthenticateResponse::ClientAuthCheckInfo(info_response) => {
                let status = common_enums::AttemptStatus::from(info_response.status);
                let risk_info: Option<ClientRiskInformation> = None;
                if domain_types::utils::is_payment_failure(status) {
                    let response = Err(get_error_response(
                        &info_response.error_information,
                        &None,
                        &risk_info,
                        Some(status),
                        item.http_code,
                        info_response.id.clone(),
                    ));

                    Ok(Self {
                        resource_common_data: PaymentFlowData {
                            status,
                            ..item.router_data.resource_common_data
                        },
                        response,
                        ..item.router_data
                    })
                } else {
                    let connector_response_reference_id = Some(
                        info_response
                            .client_reference_information
                            .code
                            .unwrap_or(info_response.id.clone()),
                    );

                    let redirection_data = match (
                        info_response
                            .consumer_authentication_information
                            .access_token
                            .clone(),
                        info_response
                            .consumer_authentication_information
                            .step_up_url
                            .clone(),
                    ) {
                        (Some(token), Some(step_up_url)) => {
                            Some(RedirectForm::CybersourceConsumerAuth {
                                access_token: token,
                                step_up_url,
                            })
                        }
                        _ => None,
                    };

                    let validate_response = &info_response
                        .consumer_authentication_information
                        .validate_response;
                    let connector_feature_data = Some(serde_json::json!({
                        "three_ds_data":
                            get_three_ds_data_for_authenticate_response(validate_response)
                    }));
                    let authentication_data = Some(
                        get_authentication_data_for_authenticate_response(validate_response),
                    );

                    Ok(Self {
                        resource_common_data: PaymentFlowData {
                            status,
                            ..item.router_data.resource_common_data
                        },
                        response: Ok(PaymentsResponseData::AuthenticateResponse {
                            resource_id: None,
                            redirection_data: redirection_data.map(Box::new),
                            connector_response_reference_id,
                            authentication_data,
                            connector_feature_data,
                            status_code: item.http_code,
                            mandate_reference: None,
                            network_txn_id: None,
                            network_txn_link_id: None,
                        }),
                        ..item.router_data
                    })
                }
            }
            CybersourceAuthenticateResponse::ErrorInformation(error_response) => {
                let detailed_error_info =
                    error_response
                        .error_information
                        .details
                        .to_owned()
                        .map(|details| {
                            details
                                .iter()
                                .map(|details| format!("{} : {}", details.field, details.reason))
                                .collect::<Vec<_>>()
                                .join(", ")
                        });

                let reason = get_error_reason(
                    error_response.error_information.message,
                    detailed_error_info,
                    None,
                );
                let error_message = error_response.error_information.reason.to_owned();
                let response = Err(ErrorResponse {
                    code: error_message.clone().unwrap_or(NO_ERROR_CODE.to_string()),
                    message: error_message.unwrap_or(NO_ERROR_MESSAGE.to_string()),
                    reason,
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: Some(error_response.id.clone()),
                    network_advice_code: None,
                    network_decline_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                });
                Ok(Self {
                    response,
                    resource_common_data: PaymentFlowData {
                        status: common_enums::AttemptStatus::AuthenticationFailed,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                })
            }
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        CybersourceRouterData<
            RouterDataV2<
                Authenticate,
                PaymentFlowData,
                PaymentsAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for CybersourceAuthEnrollmentRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: CybersourceRouterData<
            RouterDataV2<
                Authenticate,
                PaymentFlowData,
                PaymentsAuthenticateData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let client_reference_information = ClientReferenceInformation {
            code: Some(
                item.router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
        };
        let payment_method_data = item.router_data.request.payment_method_data.clone().ok_or(
            IntegrationError::MissingRequiredField {
                field_name: "payment_method_data",
                context: Default::default(),
            },
        )?;
        let payment_information = match payment_method_data {
            PaymentMethodData::Card(ccard) => {
                let card_type = resolve_cybersource_card_type(
                    ccard.card_network.clone(),
                    ccard.card_number.peek(),
                );

                Ok(PaymentInformation::Cards(Box::new(
                    CardPaymentInformation {
                        card: Card {
                            number: ccard.card_number,
                            expiration_month: ccard.card_exp_month,
                            expiration_year: ccard.card_exp_year,
                            security_code: Some(ccard.card_cvc),
                            card_type,
                            type_selection_indicator: Some("1".to_owned()),
                        },
                    },
                )))
            }
            PaymentMethodData::Wallet(_)
            | PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::PayLater(_)
            | PaymentMethodData::BankRedirect(_)
            | PaymentMethodData::BankDebit(_)
            | PaymentMethodData::BankTransfer(_)
            | PaymentMethodData::Crypto(_)
            | PaymentMethodData::MandatePayment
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
            | PaymentMethodData::WalletProxy(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_) => {
                Err(IntegrationError::NotImplemented(
                    utils::get_unimplemented_payment_method_error_message("Cybersource"),
                    Default::default(),
                ))
            }
        }?;

        let redirect_response = item.router_data.request.redirect_response.clone().ok_or(
            IntegrationError::MissingRequiredField {
                field_name: "redirect_response",
                context: Default::default(),
            },
        )?;
        let total_amount = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;
        let amount_details = Amount {
            tax_amount: None,
            discount_amount: None,
            duty_amount: None,
            freight_amount: None,
            total_amount,
            currency: item.router_data.request.currency.ok_or(
                IntegrationError::MissingRequiredField {
                    field_name: "currency",
                    context: Default::default(),
                },
            )?,
        };

        let param = redirect_response
            .params
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "request.redirect_response.params",
                context: Default::default(),
            })?;

        let reference_id = param
            .clone()
            .peek()
            .split('=')
            .next_back()
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "request.redirect_response.params.reference_id",
                context: Default::default(),
            })?
            .to_string();
        let email = item
            .router_data
            .resource_common_data
            .get_billing_email()
            .or(item
                .router_data
                .request
                .email
                .clone()
                .ok_or_else(utils::missing_field_err("email")))?;
        let bill_to = build_bill_to(
            item.router_data.resource_common_data.get_optional_billing(),
            email,
        )?;
        let order_information = OrderInformationWithBill {
            amount_details,
            bill_to: Some(bill_to),
            ship_to: None,
            line_items: None,
            invoice_details: None,
        };
        // Absent browser information sends no deviceInformation; partial browser
        // information is refused (see CybersourceDeviceInformation).
        let device_information = item
            .router_data
            .request
            .browser_info
            .as_ref()
            .map(CybersourceDeviceInformation::try_from)
            .transpose()?;
        let device_channel = item
            .router_data
            .request
            .device_channel
            .as_ref()
            .map(CybersourceDeviceChannel::try_from)
            .transpose()?;

        Ok(Self {
            payment_information,
            client_reference_information,
            consumer_authentication_information: CybersourceConsumerAuthInformationRequest {
                return_url: item
                    .router_data
                    .request
                    .continue_redirection_url
                    .clone()
                    .ok_or(IntegrationError::MissingRequiredField {
                        field_name: "continue_redirection_url",
                        context: Default::default(),
                    })?
                    .to_string(),
                reference_id,
                device_channel,
            },
            order_information,
            device_information,
        })
    }
}

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<CybersourceAuthenticateResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsPostAuthenticateData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<CybersourceAuthenticateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        match item.response {
            CybersourceAuthenticateResponse::ClientAuthCheckInfo(info_response) => {
                let status = common_enums::AttemptStatus::from(info_response.status);
                let risk_info: Option<ClientRiskInformation> = None;
                if domain_types::utils::is_payment_failure(status) {
                    let response = Err(get_error_response(
                        &info_response.error_information,
                        &None,
                        &risk_info,
                        Some(status),
                        item.http_code,
                        info_response.id.clone(),
                    ));

                    Ok(Self {
                        resource_common_data: PaymentFlowData {
                            status,
                            ..item.router_data.resource_common_data
                        },
                        response,
                        ..item.router_data
                    })
                } else {
                    let connector_response_reference_id = Some(
                        info_response
                            .client_reference_information
                            .code
                            .unwrap_or(info_response.id.clone()),
                    );

                    let validate_response = &info_response
                        .consumer_authentication_information
                        .validate_response;
                    let three_ds_data = serde_json::to_value(validate_response)
                        .change_context(ConnectorError::response_handling_failed(item.http_code))?;
                    let connector_feature_data = Some(Secret::new(serde_json::json!({
                        "three_ds_data": three_ds_data
                    })));

                    Ok(Self {
                        resource_common_data: PaymentFlowData {
                            status,
                            connector_feature_data,
                            ..item.router_data.resource_common_data
                        },
                        response: Ok(PaymentsResponseData::PostAuthenticateResponse {
                            authentication_data: Some(
                                get_authentication_data_for_validation_response(
                                    info_response.consumer_authentication_information,
                                ),
                            ),
                            connector_response_reference_id,
                            status_code: item.http_code,
                        }),
                        ..item.router_data
                    })
                }
            }
            CybersourceAuthenticateResponse::ErrorInformation(error_response) => {
                let detailed_error_info =
                    error_response
                        .error_information
                        .details
                        .to_owned()
                        .map(|details| {
                            details
                                .iter()
                                .map(|details| format!("{} : {}", details.field, details.reason))
                                .collect::<Vec<_>>()
                                .join(", ")
                        });

                let reason = get_error_reason(
                    error_response.error_information.message,
                    detailed_error_info,
                    None,
                );
                let error_message = error_response.error_information.reason.to_owned();
                let response = Err(ErrorResponse {
                    code: error_message.clone().unwrap_or(NO_ERROR_CODE.to_string()),
                    message: error_message.unwrap_or(NO_ERROR_MESSAGE.to_string()),
                    reason,
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: Some(error_response.id.clone()),
                    network_advice_code: None,
                    network_decline_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                });
                Ok(Self {
                    response,
                    resource_common_data: PaymentFlowData {
                        status: common_enums::AttemptStatus::AuthenticationFailed,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                })
            }
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CybersourceAuthEnrollmentStatus {
    PendingAuthentication,
    AuthenticationSuccessful,
    AuthenticationFailed,
    /// Any payer-authentication status this connector does not list.
    #[serde(other)]
    Unknown,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceConsumerAuthValidateResponse {
    /// This field is supported only on Asia, Middle East, and Africa Gateway
    /// Also needed for Credit Mutuel-CIC in France and Mastercard Identity Check transactions
    /// This field is only applicable for Mastercard and Visa Transactions
    pares_status: Option<CybersourceParesStatus>,
    /// Answer of the enrollment check. It is meaningful only when this shared response shape was
    /// populated by the Authenticate (enrollment) leg and is absent on PostAuthenticate.
    veres_enrolled: Option<CybersourceVeresEnrolled>,
    ucaf_collection_indicator: Option<String>,
    cavv: Option<Secret<String>>,
    ucaf_authentication_data: Option<Secret<String>>,
    xid: Option<String>,
    specification_version: Option<SemanticVersion>,
    directory_server_transaction_id: Option<Secret<String>>,
    acs_transaction_id: Option<String>,
    three_d_s_server_transaction_id: Option<String>,
    indicator: Option<String>,
    ecommerce_indicator: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CybersourceThreeDSMetadata {
    three_ds_data: CybersourceConsumerAuthValidateResponse,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceConsumerAuthInformationEnrollmentResponse {
    access_token: Option<Secret<String>>,
    step_up_url: Option<String>,
    authentication_transaction_id: Option<String>,
    //Added to segregate the three_ds_data in a separate struct
    #[serde(flatten)]
    validate_response: CybersourceConsumerAuthValidateResponse,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientAuthCheckInfoResponse {
    id: String,
    client_reference_information: ClientReferenceInformation,
    consumer_authentication_information: CybersourceConsumerAuthInformationEnrollmentResponse,
    status: CybersourceAuthEnrollmentStatus,
    error_information: Option<CybersourceErrorInformation>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum CybersourcePreProcessingResponse {
    ClientAuthCheckInfo(Box<ClientAuthCheckInfoResponse>),
    ErrorInformation(Box<CybersourceErrorInformationResponse>),
}

impl From<CybersourceAuthEnrollmentStatus> for common_enums::AttemptStatus {
    fn from(item: CybersourceAuthEnrollmentStatus) -> Self {
        match item {
            CybersourceAuthEnrollmentStatus::PendingAuthentication => Self::AuthenticationPending,
            CybersourceAuthEnrollmentStatus::AuthenticationSuccessful => {
                Self::AuthenticationSuccessful
            }
            CybersourceAuthEnrollmentStatus::AuthenticationFailed => Self::AuthenticationFailed,
            // An unlisted status is not an outcome: the leg stays pending and no
            // authorization follows (Hyperswitch keeps the non-terminal status too).
            CybersourceAuthEnrollmentStatus::Unknown => Self::AuthenticationPending,
        }
    }
}

impl From<&ClientProcessorInformation> for AdditionalPaymentMethodConnectorResponse {
    fn from(processor_information: &ClientProcessorInformation) -> Self {
        let payment_checks = Some(
            serde_json::json!({"avs_response": processor_information.avs, "card_verification": processor_information.card_verification}),
        );

        Self::Card {
            authentication_data: None,
            payment_checks,
            card_network: None,
            domestic_network: None,
            auth_code: None,
            processor_card_network: None,
            card_subtype: None,
            card_segment_type: None,
            funding_source: None,
            card_type: None,
            issuer_name: None,
            issuer_country: None,
        }
    }
}

impl<F> TryFrom<ResponseRouterData<CybersourcePaymentsResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<CybersourcePaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let status = map_cybersource_attempt_status(
            item.response
                .status
                .clone()
                .unwrap_or(CybersourcePaymentStatus::StatusNotReceived),
            true,
        );
        let response =
            get_payment_response((&item.response, status, item.http_code)).map_err(|err| *err);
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

impl<F> TryFrom<ResponseRouterData<CybersourcePaymentsResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<CybersourcePaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let status = map_cybersource_attempt_status(
            item.response
                .status
                .clone()
                .unwrap_or(CybersourcePaymentStatus::StatusNotReceived),
            false,
        );
        let response =
            get_payment_response((&item.response, status, item.http_code)).map_err(|err| *err);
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

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<CybersourcePaymentsResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<CybersourcePaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let status = map_cybersource_attempt_status(
            item.response
                .status
                .clone()
                .unwrap_or(CybersourcePaymentStatus::StatusNotReceived),
            item.router_data.request.is_auto_capture(),
        );
        let response =
            get_payment_response((&item.response, status, item.http_code)).map_err(|err| *err);

        let connector_response = item
            .response
            .processor_information
            .as_ref()
            .map(AdditionalPaymentMethodConnectorResponse::from)
            .map(domain_types::router_data::ConnectorResponseData::with_additional_payment_method_data);

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                connector_response,
                ..item.router_data.resource_common_data
            },
            response,
            ..item.router_data
        })
    }
}

// zero dollar response
impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<CybersourcePaymentsResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, SetupMandateRequestData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<CybersourcePaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let mandate_reference =
            item.response
                .token_information
                .clone()
                .map(|token_info| MandateReference {
                    connector_mandate_id: token_info
                        .payment_instrument
                        .map(|payment_instrument| payment_instrument.id.expose())
                        .map(Into::into),
                    payment_method_id: None,
                    connector_mandate_request_reference_id: None,
                    mandate_metadata: None,
                });
        let mut mandate_status = map_cybersource_attempt_status(
            item.response
                .status
                .clone()
                .unwrap_or(CybersourcePaymentStatus::StatusNotReceived),
            false,
        );
        if matches!(mandate_status, common_enums::AttemptStatus::Authorized) {
            //In case of zero auth mandates we want to make the payment reach the terminal status so we are converting the authorized status to charged as well.
            mandate_status = common_enums::AttemptStatus::Charged
        }
        let error_response =
            get_error_response_if_failure((&item.response, mandate_status, item.http_code));

        let connector_response = item
            .response
            .processor_information
            .as_ref()
            .map(AdditionalPaymentMethodConnectorResponse::from)
            .map(domain_types::router_data::ConnectorResponseData::with_additional_payment_method_data);

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status: mandate_status,
                connector_response,
                ..item.router_data.resource_common_data
            },
            response: match error_response {
                Some(error) => Err(error),
                None => Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(item.response.id.clone()),
                    redirection_data: None,
                    mandate_reference: mandate_reference.map(Box::new),
                    connector_metadata: None,
                    network_txn_id: item.response.processor_information.as_ref().and_then(
                        |processor_information| {
                            processor_information.network_transaction_id.clone()
                        },
                    ),
                    network_txn_link_id: None,
                    connector_response_reference_id: Some(
                        item.response
                            .client_reference_information
                            .and_then(|client_reference_information| {
                                client_reference_information.code.clone()
                            })
                            .unwrap_or(item.response.id),
                    ),
                    incremental_authorization_allowed: Some(
                        mandate_status == common_enums::AttemptStatus::Authorized,
                    ),
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: None,
                }),
            },
            ..item.router_data
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceTransactionResponse {
    id: String,
    application_information: ApplicationInformation,
    processor_information: Option<ClientProcessorInformation>,
    client_reference_information: Option<ClientReferenceInformation>,
    error_information: Option<CybersourceErrorInformation>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplicationInformation {
    status: Option<CybersourcePaymentStatus>,
    reason_code: Option<TssResultCode>,
    applications: Option<Vec<TssApplication>>,
}

/// One entry of Transaction Search `applicationInformation.applications[]`: the
/// result of a single service (`ics_auth`, `ics_bill`, ...) run for the request.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TssApplication {
    name: Option<String>,
    r_code: Option<TssResultCode>,
    reason_code: Option<TssResultCode>,
}

/// A Transaction Search result code. `applicationInformation.reasonCode` is sent as
/// a JSON number while `applications[].rCode` / `reasonCode` are sent as strings, so
/// both encodings are accepted instead of failing the whole sync response.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum TssResultCode {
    Number(i64),
    Text(String),
}

impl TssResultCode {
    fn is(&self, expected: i64) -> bool {
        match self {
            Self::Number(code) => *code == expected,
            Self::Text(code) => code.trim().parse::<i64>().ok() == Some(expected),
        }
    }
}

/// Transaction Search service names in `applicationInformation.applications[].name`.
const TSS_APPLICATION_AUTH: &str = "ics_auth";
const TSS_APPLICATION_BILL: &str = "ics_bill";
/// Transaction Search result codes: `reasonCode` 100 = success, `rCode` 1 = successful
/// (0 = declined, -1 = error).
const TSS_REASON_CODE_SUCCESS: i64 = 100;
const TSS_R_CODE_SUCCESS: i64 = 1;

impl ApplicationInformation {
    /// Transaction Search omits `applicationInformation.status` for an authorization
    /// that has not been captured. The response still proves the authorization when
    /// the request-level `reasonCode` is 100, the `ics_auth` service succeeded
    /// (`rCode` 1) and no `ics_bill` (capture) service ran. The services are looked up
    /// by name: their position in `applications[]` is not part of the contract.
    fn is_uncaptured_successful_authorization(&self) -> bool {
        let request_succeeded = self
            .reason_code
            .as_ref()
            .is_some_and(|code| code.is(TSS_REASON_CODE_SUCCESS));
        let auth_succeeded = self.applications.iter().flatten().any(|application| {
            application.name.as_deref() == Some(TSS_APPLICATION_AUTH)
                && application
                    .r_code
                    .as_ref()
                    .is_some_and(|code| code.is(TSS_R_CODE_SUCCESS))
        });
        // A capture that was attempted and declined (`rCode` 0 / -1) leaves the
        // authorization standing, so it must not suppress it. A capture with no `rCode`
        // yet is still in flight and does count.
        let capture_ran = self.applications.iter().flatten().any(|application| {
            application.name.as_deref() == Some(TSS_APPLICATION_BILL)
                && application
                    .r_code
                    .as_ref()
                    .is_none_or(|code| code.is(TSS_R_CODE_SUCCESS))
        });
        request_succeeded && auth_succeeded && !capture_ran
    }
}

impl<F> TryFrom<ResponseRouterData<CybersourceTransactionResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<CybersourceTransactionResponse, Self>,
    ) -> Result<Self, Self::Error> {
        // One reference id on every path: the merchant reference Transaction Search
        // echoes back, falling back to the transaction id when it carries none.
        let connector_response_reference_id = item
            .response
            .client_reference_information
            .as_ref()
            .and_then(|cref| cref.code.clone())
            .or_else(|| Some(item.response.id.clone()));
        match item.response.application_information.status.clone() {
            Some(status) => {
                let status = map_cybersource_attempt_status(
                    status,
                    item.router_data.request.is_auto_capture(),
                );
                let incremental_authorization_allowed =
                    Some(status == common_enums::AttemptStatus::Authorized);
                let risk_info: Option<ClientRiskInformation> = None;
                if domain_types::utils::is_payment_failure(status) {
                    Ok(Self {
                        response: Err(get_error_response(
                            &item.response.error_information,
                            &item.response.processor_information,
                            &risk_info,
                            Some(status),
                            item.http_code,
                            item.response.id.clone(),
                        )),
                        resource_common_data: PaymentFlowData {
                            status: common_enums::AttemptStatus::Failure,
                            ..item.router_data.resource_common_data
                        },
                        ..item.router_data
                    })
                } else {
                    Ok(Self {
                        resource_common_data: PaymentFlowData {
                            status,
                            ..item.router_data.resource_common_data
                        },
                        response: Ok(PaymentsResponseData::TransactionResponse {
                            resource_id: ResponseId::ConnectorTransactionId(
                                item.response.id.clone(),
                            ),
                            redirection_data: None,
                            mandate_reference: None,
                            connector_metadata: None,
                            network_txn_id: None,
                            network_txn_link_id: None,
                            connector_response_reference_id,
                            incremental_authorization_allowed,
                            status_code: item.http_code,
                            splits: None,
                            payment_account_reference: None,
                        }),
                        ..item.router_data
                    })
                }
            }
            None => {
                // No `applicationInformation.status`: only a response that itself
                // proves the authorization is given a status. Anything else is
                // inconclusive and keeps the status the request came in with, as
                // Hyperswitch does; `Unspecified` is never reported from here.
                let status = if item
                    .response
                    .application_information
                    .is_uncaptured_successful_authorization()
                {
                    common_enums::AttemptStatus::Authorized
                } else {
                    match item.router_data.resource_common_data.status {
                        // the gRPC surface seeds PSync with `Unknown`
                        common_enums::AttemptStatus::Unspecified
                        | common_enums::AttemptStatus::Unknown => {
                            common_enums::AttemptStatus::Pending
                        }
                        current_status => current_status,
                    }
                };
                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status,
                        ..item.router_data.resource_common_data
                    },
                    response: Ok(PaymentsResponseData::TransactionResponse {
                        resource_id: ResponseId::ConnectorTransactionId(item.response.id.clone()),
                        redirection_data: None,
                        mandate_reference: None,
                        connector_metadata: None,
                        network_txn_id: None,
                        network_txn_link_id: None,
                        connector_response_reference_id,
                        incremental_authorization_allowed: (status
                            == common_enums::AttemptStatus::Authorized)
                            .then_some(true),
                        status_code: item.http_code,
                        splits: None,
                        payment_account_reference: None,
                    }),
                    ..item.router_data
                })
            }
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceRefundRequest {
    order_information: OrderInformation,
    client_reference_information: ClientReferenceInformation,
}

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        CybersourceRouterData<RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>, T>,
    > for CybersourceRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: CybersourceRouterData<
            RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let total_amount = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.refund_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;
        Ok(Self {
            order_information: OrderInformation {
                amount_details: Amount {
                    tax_amount: None,
                    discount_amount: None,
                    duty_amount: None,
                    freight_amount: None,
                    total_amount,
                    currency: item.router_data.request.currency,
                },
            },
            client_reference_information: ClientReferenceInformation {
                code: Some(item.router_data.request.refund_id.clone()),
            },
        })
    }
}

impl From<CybersourceRefundStatus> for common_enums::RefundStatus {
    fn from(item: CybersourceRefundStatus) -> Self {
        match item {
            CybersourceRefundStatus::Succeeded | CybersourceRefundStatus::Transmitted => {
                Self::Success
            }
            CybersourceRefundStatus::Cancelled
            | CybersourceRefundStatus::Failed
            | CybersourceRefundStatus::Voided
            | CybersourceRefundStatus::Declined
            | CybersourceRefundStatus::InvalidRequest => Self::Failure,
            // An unlisted status is not evidence that the refund failed.
            CybersourceRefundStatus::Pending | CybersourceRefundStatus::Unknown => Self::Pending,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CybersourceRefundStatus {
    Succeeded,
    Transmitted,
    Failed,
    Pending,
    Voided,
    Cancelled,
    Declined,
    InvalidRequest,
    /// Any status this connector does not list; parses instead of failing the response.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceRefundResponse {
    id: String,
    status: CybersourceRefundStatus,
    error_information: Option<CybersourceErrorInformation>,
}

impl<F> TryFrom<ResponseRouterData<CybersourceRefundResponse, Self>>
    for RouterDataV2<F, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<CybersourceRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let refund_status = common_enums::RefundStatus::from(item.response.status.clone());
        let response = if utils::is_refund_failure(refund_status) {
            Err(get_error_response(
                &item.response.error_information,
                &None,
                &None,
                None,
                item.http_code,
                item.response.id.clone(),
            ))
        } else {
            Ok(RefundsResponseData {
                connector_refund_id: item.response.id,
                refund_status: common_enums::RefundStatus::from(item.response.status),
                status_code: item.http_code,
                acquirer_reference_number: None,
            })
        };

        Ok(Self {
            response,
            ..item.router_data
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RsyncApplicationInformation {
    status: Option<CybersourceRefundStatus>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceRsyncResponse {
    id: String,
    application_information: Option<RsyncApplicationInformation>,
    error_information: Option<CybersourceErrorInformation>,
}

impl<F> TryFrom<ResponseRouterData<CybersourceRsyncResponse, Self>>
    for RouterDataV2<F, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<CybersourceRsyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = match item
            .response
            .application_information
            .and_then(|application_information| application_information.status)
        {
            Some(status) => {
                let refund_status = common_enums::RefundStatus::from(status.clone());
                if utils::is_refund_failure(refund_status) {
                    if status == CybersourceRefundStatus::Voided {
                        Err(get_error_response(
                            &Some(CybersourceErrorInformation {
                                message: Some(REFUND_VOIDED.to_string()),
                                reason: Some(REFUND_VOIDED.to_string()),
                                details: None,
                            }),
                            &None,
                            &None,
                            None,
                            item.http_code,
                            item.response.id.clone(),
                        ))
                    } else {
                        Err(get_error_response(
                            &item.response.error_information,
                            &None,
                            &None,
                            None,
                            item.http_code,
                            item.response.id.clone(),
                        ))
                    }
                } else {
                    Ok(RefundsResponseData {
                        connector_refund_id: item.response.id,
                        refund_status,
                        status_code: item.http_code,
                        acquirer_reference_number: None,
                    })
                }
            }

            None => Ok(RefundsResponseData {
                connector_refund_id: item.response.id.clone(),
                refund_status: match item.router_data.response {
                    Ok(response) => response.refund_status,
                    Err(_) => common_enums::RefundStatus::Pending,
                },
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
        };

        Ok(Self {
            response,
            ..item.router_data
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceStandardErrorResponse {
    pub error_information: Option<ErrorInformation>,
    pub status: Option<String>,
    pub message: Option<String>,
    pub reason: Option<String>,
    pub details: Option<Vec<Details>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceNotAvailableErrorResponse {
    pub errors: Vec<CybersourceNotAvailableErrorObject>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceNotAvailableErrorObject {
    #[serde(rename = "type")]
    pub error_type: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceServerErrorResponse {
    pub status: Option<String>,
    pub message: Option<String>,
    pub reason: Option<Reason>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Reason {
    SystemError,
    ServerTimeout,
    ServiceTimeout,
    #[serde(other)]
    Unknown,
}

/// std `TryFrom<&Response>` can't be implemented for the foreign `ErrorResponse`
/// (orphan rule), so this crate-local trait carries the whole HTTP `Response`,
/// giving the conversion both the parsed body and the status code.
pub trait ForeignTryFrom<T>: Sized {
    type Error;
    fn foreign_try_from(value: T) -> Result<Self, Self::Error>;
}

impl ForeignTryFrom<&Response> for ErrorResponse {
    type Error = error_stack::Report<ConnectorError>;

    fn foreign_try_from(res: &Response) -> Result<Self, Self::Error> {
        // Cybersource returns a structured body on 5xx (e.g. HTTP 502
        // `{"status":"SERVER_ERROR","reason":"SYSTEM_ERROR","message":"..."}`).
        // Map `status` -> code/reason and `message` -> message, mirroring the Direct
        // gateway so the shadow UCS `response.Err.*` match instead of the generic
        // `bad_gateway` / HTTP-status discriminator.
        let response: CybersourceServerErrorResponse = res
            .response
            .parse_struct("CybersourceServerErrorResponse")
            .change_context(utils::response_deserialization_fail(
                res.status_code,
                "cybersource: 5xx response body did not match the expected server-error format.",
            ))?;
        // A 5xx is a processing fault: the authorization may or may not exist at Cybersource,
        // so the outcome is left unknown (like the timeouts) rather than terminally failed,
        // which would invite a retry and a possible double charge.
        let attempt_status: Option<FlowStatus> = match response.reason {
            Some(Reason::SystemError)
            | Some(Reason::ServerTimeout)
            | Some(Reason::ServiceTimeout)
            | Some(Reason::Unknown)
            | None => None,
        };
        Ok(Self {
            status_code: res.status_code,
            reason: response.status.clone(),
            code: response.status.unwrap_or_else(|| NO_ERROR_CODE.to_string()),
            message: response
                .message
                .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
            attempt_status,
            connector_transaction_id: None,
            network_advice_code: None,
            network_decline_code: None,
            network_error_message: None,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CybersourceAuthenticationErrorResponse {
    pub response: AuthenticationErrorInformation,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum CybersourceErrorResponse {
    AuthenticationError(Box<CybersourceAuthenticationErrorResponse>),
    //If the request resource is not available/exists in cybersource
    NotAvailableError(Box<CybersourceNotAvailableErrorResponse>),
    StandardError(Box<CybersourceStandardErrorResponse>),
}

#[derive(Debug, Deserialize, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Details {
    pub field: String,
    pub reason: String,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct ErrorInformation {
    pub message: String,
    pub reason: String,
    pub details: Option<Vec<Details>>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct AuthenticationErrorInformation {
    pub rmsg: String,
}

pub fn get_error_response(
    error_data: &Option<CybersourceErrorInformation>,
    processor_information: &Option<ClientProcessorInformation>,
    risk_information: &Option<ClientRiskInformation>,
    attempt_status: Option<common_enums::AttemptStatus>,
    status_code: u16,
    transaction_id: String,
) -> ErrorResponse {
    let avs_message = risk_information
        .clone()
        .and_then(|client_risk_information| {
            client_risk_information.rules.and_then(|rules| {
                let message = rules
                    .iter()
                    .filter_map(|risk_info| {
                        risk_info
                            .name
                            .as_ref()
                            .map(|name| format!(" , {}", name.clone().expose()))
                    })
                    .collect::<Vec<String>>()
                    .join("");
                (!message.is_empty()).then_some(message)
            })
        });

    let detailed_error_info = error_data.as_ref().and_then(|error_data| {
        error_data.details.as_ref().map(|details| {
            details
                .iter()
                .map(|detail| format!("{} : {}", detail.field, detail.reason))
                .collect::<Vec<_>>()
                .join(", ")
        })
    });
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
            .as_ref()
            .and_then(|error_info| error_info.message.clone()),
        detailed_error_info,
        avs_message,
    );

    let error_message = error_data
        .as_ref()
        .and_then(|error_info| error_info.reason.clone());

    ErrorResponse {
        code: error_message
            .clone()
            .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
        message: error_message.unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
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

pub fn get_error_reason(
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

fn get_cybersource_card_type(card_network: common_enums::CardNetwork) -> Option<&'static str> {
    match card_network {
        common_enums::CardNetwork::Visa => Some("001"),
        common_enums::CardNetwork::Mastercard => Some("002"),
        common_enums::CardNetwork::AmericanExpress => Some("003"),
        common_enums::CardNetwork::JCB => Some("007"),
        common_enums::CardNetwork::DinersClub => Some("005"),
        common_enums::CardNetwork::Discover => Some("004"),
        common_enums::CardNetwork::CartesBancaires => Some("036"),
        common_enums::CardNetwork::UnionPay => Some("062"),
        //"042" is the type code for Masetro Cards(International). For Maestro Cards(UK-Domestic) the mapping should be "024"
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

/// Resolves the Cybersource card type code (`001` Visa, `002` Mastercard, ...) for a
/// card: from the card network when the request carries one that Cybersource has a
/// code for, otherwise from the card number's issuer range.
fn resolve_cybersource_card_type(
    card_network: Option<common_enums::CardNetwork>,
    card_number: &str,
) -> Option<String> {
    match card_network.and_then(get_cybersource_card_type) {
        Some(card_type) => Some(card_type.to_string()),
        None => domain_types::utils::get_card_issuer(card_number)
            .ok()
            .map(card_issuer_to_string),
    }
}

pub trait RemoveNewLine {
    fn remove_new_line(&self) -> Self;
}

impl RemoveNewLine for Option<Secret<String>> {
    fn remove_new_line(&self) -> Self {
        self.clone().map(|masked_value| {
            let new_string = masked_value.expose().replace("\n", " ");
            Secret::new(new_string)
        })
    }
}

impl RemoveNewLine for Option<String> {
    fn remove_new_line(&self) -> Self {
        self.clone().map(|value| value.replace("\n", " "))
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceRepeatPaymentRequest {
    processing_information: ProcessingInformation,
    payment_information: RepeatPaymentInformation,
    order_information: OrderInformationWithBill,
    client_reference_information: ClientReferenceInformation,
    #[serde(skip_serializing_if = "Option::is_none")]
    consumer_authentication_information: Option<CybersourceConsumerAuthInformation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    merchant_defined_information: Option<Vec<utils::MerchantDefinedInformation>>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum RepeatPaymentInformation {
    MandatePayment(Box<MandatePaymentInformation>),
    Cards(Box<CardWithNtiPaymentInformation>),
    NetworkToken(Box<NetworkTokenPaymentInformation>),
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        CybersourceRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for CybersourceRepeatPaymentRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: CybersourceRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        match item.router_data.request.connector_mandate_id() {
            Some(connector_mandate_id) => Self::try_from((&item, connector_mandate_id)),
            None => match &item.router_data.request.payment_method_data {
                PaymentMethodData::MandatePayment => {
                    let connector_mandate_id =
                        item.router_data.request.connector_mandate_id().ok_or(
                            IntegrationError::MissingRequiredField {
                                field_name: "connector_mandate_id",
                                context: Default::default(),
                            },
                        )?;
                    Self::try_from((&item, connector_mandate_id))
                }
                PaymentMethodData::CardDetailsForNetworkTransactionId(card) => {
                    Self::try_from((&item, card))
                }
                PaymentMethodData::NetworkToken(token_data) => Self::try_from((&item, token_data)),
                PaymentMethodData::CardRedirect(_)
                | PaymentMethodData::PayLater(_)
                | PaymentMethodData::Wallet(_)
                | PaymentMethodData::Card(_)
                | PaymentMethodData::BankRedirect(_)
                | PaymentMethodData::BankDebit(_)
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
                | PaymentMethodData::WalletProxy(_)
                | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
                | PaymentMethodData::PaymentMethodToken(_) => {
                    Err(IntegrationError::NotImplemented(
                        utils::get_unimplemented_payment_method_error_message("Cybersource"),
                        Default::default(),
                    ))?
                }
            },
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &CybersourceRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        String,
    )> for CybersourceRepeatPaymentRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, connector_mandate_id): (
            &CybersourceRouterData<
                RouterDataV2<
                    RepeatPayment,
                    PaymentFlowData,
                    RepeatPaymentData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            String,
        ),
    ) -> Result<Self, Self::Error> {
        let processing_information = ProcessingInformation::try_from((item, None, None))?;
        let payment_instrument = CybersoucrePaymentInstrument {
            id: connector_mandate_id.into(),
        };
        let mandate_card_information = match item.router_data.request.payment_method_type {
            Some(common_enums::PaymentMethodType::Card) => Some(MandateCard {
                type_selection_indicator: Some("1".to_owned()),
            }),
            _ => None,
        };

        let tokenized_card = match item.router_data.request.payment_method_type {
            Some(common_enums::PaymentMethodType::GooglePay)
            | Some(common_enums::PaymentMethodType::ApplePay)
            | Some(common_enums::PaymentMethodType::SamsungPay) => {
                Some(MandatePaymentTokenizedCard {
                    transaction_type: TransactionType::StoredCredentials,
                })
            }
            _ => None,
        };

        let bill_to = item
            .router_data
            .resource_common_data
            .get_optional_billing_email()
            .or(item.router_data.request.get_optional_email())
            .and_then(|email| {
                build_bill_to(
                    item.router_data.resource_common_data.get_optional_billing(),
                    email,
                )
                .ok()
            });
        let order_information = OrderInformationWithBill::try_from((item, bill_to))?;
        let payment_information =
            RepeatPaymentInformation::MandatePayment(Box::new(MandatePaymentInformation {
                payment_instrument,
                tokenized_card,
                card: mandate_card_information,
            }));
        let client_reference_information = ClientReferenceInformation::from(item);
        let merchant_defined_information = convert_metadata_to_merchant_defined_info(
            item.router_data
                .request
                .metadata
                .clone()
                .map(|metadata| metadata.expose()),
            item.router_data.request.merchant_order_id.clone(),
        );

        Ok(Self {
            processing_information,
            payment_information,
            order_information,
            client_reference_information,
            merchant_defined_information,
            consumer_authentication_information: None,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &CybersourceRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        &CardDetailsForNetworkTransactionId<T>,
    )> for CybersourceRepeatPaymentRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, ccard): (
            &CybersourceRouterData<
                RouterDataV2<
                    RepeatPayment,
                    PaymentFlowData,
                    RepeatPaymentData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            &CardDetailsForNetworkTransactionId<T>,
        ),
    ) -> Result<Self, Self::Error> {
        let email = item
            .router_data
            .resource_common_data
            .get_billing_email()
            .or(item.router_data.request.get_email())?;
        let bill_to = build_bill_to(
            item.router_data.resource_common_data.get_optional_billing(),
            email,
        )?;
        let order_information = OrderInformationWithBill::try_from((item, Some(bill_to)))?;

        let card_issuer = ccard.get_card_issuer();
        let card_type = match card_issuer {
            Ok(issuer) => Some(card_issuer_to_string(issuer)),
            Err(_) => None,
        };

        let payment_information =
            RepeatPaymentInformation::Cards(Box::new(CardWithNtiPaymentInformation {
                card: CardWithNti {
                    number: ccard.card_number.try_card_number("Cybersource")?,
                    expiration_month: ccard.card_exp_month.clone(),
                    expiration_year: ccard.card_exp_year.clone(),
                    security_code: None,
                    card_type: card_type.clone(),
                    type_selection_indicator: Some("1".to_owned()),
                },
            }));

        let processing_information =
            ProcessingInformation::try_from((item, None, card_type.clone()))?;
        let client_reference_information = ClientReferenceInformation::from(item);
        let merchant_defined_information = convert_metadata_to_merchant_defined_info(
            item.router_data
                .request
                .metadata
                .clone()
                .map(|metadata| metadata.expose()),
            item.router_data.request.merchant_order_id.clone(),
        );

        let consumer_authentication_information = item
            .router_data
            .request
            .authentication_data
            .as_ref()
            .map(|authn_data| {
                build_consumer_auth_information(
                    authn_data,
                    ccard.card_network.as_ref(),
                    card_type.as_deref(),
                )
            })
            .transpose()?;

        Ok(Self {
            processing_information,
            payment_information,
            order_information,
            client_reference_information,
            consumer_authentication_information,
            merchant_defined_information,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &CybersourceRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        &NetworkTokenData,
    )> for CybersourceRepeatPaymentRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, token_data): (
            &CybersourceRouterData<
                RouterDataV2<
                    RepeatPayment,
                    PaymentFlowData,
                    RepeatPaymentData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            &NetworkTokenData,
        ),
    ) -> Result<Self, Self::Error> {
        let transaction_type = if item.router_data.request.off_session == Some(true) {
            TransactionType::StoredCredentials
        } else {
            TransactionType::InApp
        };

        let email = item.router_data.request.get_email()?;
        let bill_to = build_bill_to(
            item.router_data.resource_common_data.get_optional_billing(),
            email,
        )?;
        let order_information = OrderInformationWithBill::try_from((item, Some(bill_to)))?;

        let card_issuer = token_data.get_card_issuer();
        let card_type = match card_issuer {
            Ok(issuer) => Some(card_issuer_to_string(issuer)),
            Err(_) => None,
        };

        let payment_information =
            RepeatPaymentInformation::NetworkToken(Box::new(NetworkTokenPaymentInformation {
                tokenized_card: NetworkTokenizedCard {
                    number: token_data.get_network_token(),
                    expiration_month: token_data.get_network_token_expiry_month(),
                    expiration_year: token_data.get_network_token_expiry_year(),
                    cryptogram: token_data.get_cryptogram().clone(),
                    transaction_type,
                },
            }));

        let processing_information =
            ProcessingInformation::try_from((item, None, card_type.clone()))?;
        let client_reference_information = ClientReferenceInformation::from(item);
        let merchant_defined_information = convert_metadata_to_merchant_defined_info(
            item.router_data
                .request
                .metadata
                .clone()
                .map(|metadata| metadata.expose()),
            item.router_data.request.merchant_order_id.clone(),
        );

        let consumer_authentication_information = item
            .router_data
            .request
            .authentication_data
            .as_ref()
            .map(|authn_data| {
                build_consumer_auth_information(
                    authn_data,
                    token_data.card_network.as_ref(),
                    card_type.as_deref(),
                )
            })
            .transpose()?;

        Ok(Self {
            processing_information,
            payment_information,
            order_information,
            client_reference_information,
            consumer_authentication_information,
            merchant_defined_information,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &CybersourceRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        Option<BillTo>,
    )> for OrderInformationWithBill
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        (item, bill_to): (
            &CybersourceRouterData<
                RouterDataV2<
                    RepeatPayment,
                    PaymentFlowData,
                    RepeatPaymentData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            Option<BillTo>,
        ),
    ) -> Result<Self, Self::Error> {
        let total_amount = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;
        Ok(Self {
            amount_details: Amount {
                total_amount,
                currency: item.router_data.request.currency,
                tax_amount: None,
                discount_amount: None,
                duty_amount: None,
                freight_amount: None,
            },
            bill_to,
            ship_to: None,
            line_items: None,
            invoice_details: None,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &CybersourceRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        Option<PaymentSolution>,
        Option<String>,
    )> for ProcessingInformation
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, solution, network): (
            &CybersourceRouterData<
                RouterDataV2<
                    RepeatPayment,
                    PaymentFlowData,
                    RepeatPaymentData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            Option<PaymentSolution>,
            Option<String>,
        ),
    ) -> Result<Self, Self::Error> {
        let mut commerce_indicator = solution
            .as_ref()
            .map(|pm_solution| match pm_solution {
                PaymentSolution::ApplePay | PaymentSolution::SamsungPay => network
                    .as_ref()
                    .map(|card_network| match card_network.to_lowercase().as_str() {
                        "mastercard" => "spa",
                        _ => "internet",
                    })
                    .unwrap_or("internet"),
                PaymentSolution::GooglePay => "internet",
            })
            .unwrap_or("internet")
            .to_string();

        let connector_merchant_config =
            CybersourceAuthType::try_from(&item.router_data.connector_config)?;

        let (action_list, action_token_types, authorization_options) =
            match item.router_data.request.mandate_reference.clone() {
                MandateReferenceId::ConnectorMandateId(_) => {
                    let original_authorized_amount = item
                        .router_data
                        .request
                        .recurring_mandate_payment_data
                        .as_ref()
                        .and_then(|recurring_mandate_payment_data| {
                            recurring_mandate_payment_data
                                .original_payment_authorized_money
                                .clone()
                        })
                        .map(|original_amount| {
                            (original_amount.amount(), original_amount.currency())
                        });

                    let original_authorized_amount = match original_authorized_amount {
                        Some((original_amount, original_currency)) => {
                            Some(domain_types::utils::get_amount_as_string(
                                &common_enums::CurrencyUnit::Base,
                                original_amount,
                                original_currency,
                            )?)
                        }
                        None => None,
                    };
                    (
                        None,
                        None,
                        Some(CybersourceAuthorizationOptions {
                            initiator: Some(CybersourcePaymentInitiator {
                                initiator_type: Some(CybersourcePaymentInitiatorTypes::Merchant),
                                credential_stored_on_file: None,
                                stored_credential_used: Some(true),
                            }),
                            merchant_initiated_transaction: Some(MerchantInitiatedTransaction {
                                reason: None,
                                original_authorized_amount,
                                previous_transaction_id: None,
                            }),
                            ignore_avs_result: connector_merchant_config.disable_avs,
                            ignore_cv_result: connector_merchant_config.disable_cvn,
                        }),
                    )
                }
                MandateReferenceId::NetworkMandateId(network_transaction_id) => {
                    let (original_amount, original_currency) = match network
                        .clone()
                        .map(|network| network.to_lowercase())
                        .as_deref()
                    {
                        //This is to make original_authorized_amount mandatory for discover card networks in NetworkMandateId flow
                        Some("004") => {
                            let original_amount = Some(
                                item.router_data
                                    .resource_common_data
                                    .get_recurring_mandate_payment_data()?
                                    .get_original_payment_amount()?,
                            );
                            let original_currency = Some(
                                item.router_data
                                    .resource_common_data
                                    .get_recurring_mandate_payment_data()?
                                    .get_original_payment_currency()?,
                            );
                            (original_amount, original_currency)
                        }
                        _ => {
                            let original_amount = item
                                .router_data
                                .resource_common_data
                                .recurring_mandate_payment_data
                                .as_ref()
                                .and_then(|recurring_mandate_payment_data| {
                                    recurring_mandate_payment_data
                                        .original_payment_authorized_money
                                        .as_ref()
                                        .map(|money| money.amount())
                                });

                            let original_currency = item
                                .router_data
                                .resource_common_data
                                .recurring_mandate_payment_data
                                .as_ref()
                                .and_then(|recurring_mandate_payment_data| {
                                    recurring_mandate_payment_data
                                        .original_payment_authorized_money
                                        .as_ref()
                                        .map(|money| money.currency())
                                });

                            (original_amount, original_currency)
                        }
                    };
                    let original_authorized_amount = match original_amount.zip(original_currency) {
                        Some((original_amount, original_currency)) => {
                            Some(to_currency_base_unit(original_amount, original_currency)?)
                        }
                        None => None,
                    };
                    commerce_indicator = "recurring".to_string();
                    (
                        None,
                        None,
                        Some(CybersourceAuthorizationOptions {
                            initiator: Some(CybersourcePaymentInitiator {
                                initiator_type: Some(CybersourcePaymentInitiatorTypes::Merchant),
                                credential_stored_on_file: None,
                                stored_credential_used: Some(true),
                            }),
                            merchant_initiated_transaction: Some(MerchantInitiatedTransaction {
                                reason: Some("7".to_string()),
                                original_authorized_amount,
                                previous_transaction_id: Some(Secret::new(
                                    network_transaction_id.network_transaction_id,
                                )),
                            }),
                            ignore_avs_result: connector_merchant_config.disable_avs,
                            ignore_cv_result: connector_merchant_config.disable_cvn,
                        }),
                    )
                }
                MandateReferenceId::NetworkTokenWithNTI(mandate_data) => {
                    let (original_amount, original_currency) = match network
                        .clone()
                        .map(|network| network.to_lowercase())
                        .as_deref()
                    {
                        //This is to make original_authorized_amount mandatory for discover card networks in NetworkMandateId flow
                        Some("004") => {
                            let original_amount = Some(
                                item.router_data
                                    .resource_common_data
                                    .get_recurring_mandate_payment_data()?
                                    .get_original_payment_amount()?,
                            );
                            let original_currency = Some(
                                item.router_data
                                    .resource_common_data
                                    .get_recurring_mandate_payment_data()?
                                    .get_original_payment_currency()?,
                            );
                            (original_amount, original_currency)
                        }
                        _ => {
                            let original_amount = item
                                .router_data
                                .resource_common_data
                                .recurring_mandate_payment_data
                                .as_ref()
                                .and_then(|recurring_mandate_payment_data| {
                                    recurring_mandate_payment_data
                                        .original_payment_authorized_money
                                        .as_ref()
                                        .map(|money| money.amount())
                                });

                            let original_currency = item
                                .router_data
                                .resource_common_data
                                .recurring_mandate_payment_data
                                .as_ref()
                                .and_then(|recurring_mandate_payment_data| {
                                    recurring_mandate_payment_data
                                        .original_payment_authorized_money
                                        .as_ref()
                                        .map(|money| money.currency())
                                });

                            (original_amount, original_currency)
                        }
                    };
                    let original_authorized_amount = match original_amount.zip(original_currency) {
                        Some((original_amount, original_currency)) => {
                            Some(to_currency_base_unit(original_amount, original_currency)?)
                        }
                        None => None,
                    };
                    commerce_indicator = "recurring".to_string();
                    (
                        None,
                        None,
                        Some(CybersourceAuthorizationOptions {
                            initiator: Some(CybersourcePaymentInitiator {
                                initiator_type: Some(CybersourcePaymentInitiatorTypes::Merchant),
                                credential_stored_on_file: None,
                                stored_credential_used: Some(true),
                            }),
                            merchant_initiated_transaction: Some(MerchantInitiatedTransaction {
                                reason: Some("7".to_string()), // 7 is for MIT using NTI
                                original_authorized_amount,
                                previous_transaction_id: Some(Secret::new(
                                    mandate_data.network_transaction_id,
                                )),
                            }),
                            ignore_avs_result: connector_merchant_config.disable_avs,
                            ignore_cv_result: connector_merchant_config.disable_cvn,
                        }),
                    )
                }
            };

        // this logic is for external authenticated card
        let commerce_indicator_for_external_authentication = item
            .router_data
            .request
            .authentication_data
            .as_ref()
            .and_then(|authn_data| {
                authn_data.eci.clone().map(|eci| {
                    get_commerce_indicator_for_authentication_result(
                        network,
                        eci,
                        authn_data.trans_status.as_ref(),
                    )
                })
            });

        Ok(Self {
            capture: Some(matches!(
                item.router_data.request.capture_method,
                Some(common_enums::CaptureMethod::Automatic) | None
            )),
            payment_solution: solution.map(String::from),
            action_list,
            action_token_types,
            authorization_options,
            capture_options: None,
            commerce_indicator: Some(
                commerce_indicator_for_external_authentication.unwrap_or(commerce_indicator),
            ),
            bank_transfer_options: None,
            purchase_level: None,
        })
    }
}

/// Normalise a card network to the lowercase names the commerce-indicator mapping
/// matches on. Callers pass either a Cybersource numeric card type (`"001"`) or a
/// network name (`"Visa"`), depending on the flow, so both forms are accepted.
fn normalize_cybersource_card_network(card_network: Option<&str>) -> Option<&'static str> {
    card_network.and_then(|network| match network.to_lowercase().as_str() {
        "001" | "visa" => Some("visa"),
        "002" | "mastercard" => Some("mastercard"),
        "024" | "042" | "maestro" => Some("maestro"),
        "003" | "amex" | "americanexpress" => Some("amex"),
        "004" | "discover" => Some("discover"),
        "005" | "diners" | "dinersclub" => Some("diners"),
        "007" | "jcb" => Some("jcb"),
        "036" | "cartesbancaires" => Some("cartesbancaires"),
        "rupay" => Some("rupay"),
        "062" | "unionpay" | "upi" => Some("unionpay"),
        _ => None,
    })
}

fn get_commerce_indicator_for_wallet_payment<T: PaymentMethodDataTypes>(
    payment_solution: Option<&PaymentSolution>,
    payment_method_data: &PaymentMethodData<T>,
    authentication_type: common_enums::AuthenticationType,
    card_network: Option<&str>,
) -> Option<String> {
    match payment_solution {
        Some(PaymentSolution::GooglePay) => {
            let is_pan_only = matches!(
                payment_method_data,
                PaymentMethodData::Wallet(WalletData::GooglePay(data))
                    if data
                        .info
                        .assurance_details
                        .as_ref()
                        .is_some_and(|details| !details.card_holder_authenticated)
            );

            if is_pan_only {
                Some(
                    if authentication_type == common_enums::AuthenticationType::ThreeDs {
                        match normalize_cybersource_card_network(card_network) {
                            Some("diners") => "pb",
                            Some("mastercard") | Some("maestro") => "spa",
                            Some("visa") => "vbv",
                            Some("amex") => "aesk",
                            Some("discover") => "dipb",
                            Some("jcb") => "js",
                            _ => "internet",
                        }
                    } else {
                        "internet"
                    }
                    .to_string(),
                )
            } else {
                // CRYPTOGRAM_3DS tokens already carry their cryptogram and ECI,
                // so direct Hyperswitch omits commerceIndicator.
                None
            }
        }
        Some(PaymentSolution::ApplePay) | Some(PaymentSolution::SamsungPay) => Some(
            card_network
                .map(|network| match network.to_lowercase().as_str() {
                    "mastercard" => "spa",
                    _ => "internet",
                })
                .unwrap_or("internet")
                .to_string(),
        ),
        None => Some(String::from("internet")),
    }
}

fn get_commerce_indicator_for_external_authentication(
    card_network: Option<String>,
    eci: String,
) -> String {
    get_commerce_indicator_for_authentication_result(card_network, eci, None)
}

/// Same mapping, additionally reading the 3DS transaction status: a Mastercard /
/// Maestro Identity Check that failed or was rejected is `spa_failure` whatever the
/// ECI says (mirrors Hyperswitch).
fn get_commerce_indicator_for_authentication_result(
    card_network: Option<String>,
    eci: String,
    trans_status: Option<&common_enums::TransactionStatus>,
) -> String {
    let card_network = normalize_cybersource_card_network(card_network.as_deref());
    let mastercard_identity_check_failed =
        matches!(card_network, Some("mastercard") | Some("maestro"))
            && matches!(
                trans_status,
                Some(common_enums::TransactionStatus::Failure)
                    | Some(common_enums::TransactionStatus::Rejected)
            );
    if mastercard_identity_check_failed {
        return "spa_failure".to_string();
    }
    match eci.as_str() {
        // Mastercard/Maestro only: 00 = not authenticated, 01 = attempted,
        // 02 = authenticated. Cybersource expects `spa` for all three.
        "00" | "01" | "02" => match card_network {
            Some("mastercard") | Some("maestro") => "spa",
            _ => "internet",
        },
        // 05 = successful 3DS authentication.
        "05" => match card_network {
            Some("amex") => "aesk",
            Some("discover") => "dipb",
            Some("diners") => "pb",
            Some("unionpay") => "up3ds",
            Some("visa") => "vbv",
            Some("jcb") => "js",
            Some("rupay") => "oci",
            _ => "internet",
        },
        // 06 = attempted authentication. Cybersource documents ECI 06 for
        // Mastercard/Maestro as an exemption or a network token without 3DS,
        // which maps to `spa`.
        "06" => match card_network {
            Some("amex") => "aesk_attempted",
            Some("discover") => "dipb_attempted",
            Some("diners") => "pb_attempted",
            Some("unionpay") => "up3ds_attempted",
            Some("visa") => "vbv_attempted",
            Some("jcb") => "js_attempted",
            Some("rupay") => "oci_attempted",
            Some("mastercard") | Some("maestro") => "spa",
            _ => "internet",
        },
        // 07 = failed / not authenticated for most networks. Cybersource maps
        // ECI 07 for Mastercard/Maestro to an authenticated MIT (`spa`).
        "07" => match card_network {
            Some("unionpay") => "up3ds_failure",
            Some("visa") => "vbv_failure",
            Some("jcb") => "js_failure",
            Some("rupay") => "oci_failure",
            Some("mastercard") | Some("maestro") => "spa",
            _ => "internet",
        },
        _ => "internet",
    }
    .to_string()
}

fn convert_metadata_to_merchant_defined_info(
    metadata: Option<serde_json::Value>,
    merchant_order_id: Option<String>,
) -> Option<Vec<utils::MerchantDefinedInformation>> {
    let mut iter = 1;

    // Sort metadata keys to match the Direct (hyperswitch) gateway, which deserializes
    // metadata into a `BTreeMap` (alphabetical key order). Without this the UCS leg preserves
    // the raw JSON insertion order (serde_json `preserve_order` is enabled in this crate),
    // producing a merchantDefinedInformation array whose element ordering diverges from Direct.
    let mut result: Vec<utils::MerchantDefinedInformation> = metadata
        .and_then(|value| {
            serde_json::from_value::<std::collections::BTreeMap<String, serde_json::Value>>(value)
                .map_err(|error| {
                    tracing::warn!(
                        ?error,
                        "Failed to deserialize cybersource metadata into a BTreeMap; \
                         skipping merchantDefinedInformation for this payment"
                    );
                })
                .ok()
        })
        .map(|map| {
            map.into_iter()
                .map(|(key, value)| {
                    let mdi = utils::MerchantDefinedInformation {
                        key: iter,
                        value: format!("{key}={value}"),
                    };
                    iter += 1;
                    mdi
                })
                .collect()
        })
        .unwrap_or_default();

    if let Some(merchant_ref_id) = merchant_order_id {
        result.push(utils::MerchantDefinedInformation {
            key: iter,
            value: format!("merchant_order_reference_id={merchant_ref_id}"),
        });
    }

    (!result.is_empty()).then_some(result)
}

// ---- ClientAuthenticationToken flow types ----

#[derive(Debug, Serialize)]
pub enum CybersourceFlexCardNetwork {
    #[serde(rename = "VISA")]
    Visa,
    #[serde(rename = "MASTERCARD")]
    Mastercard,
    #[serde(rename = "AMEX")]
    AmericanExpress,
    #[serde(rename = "DISCOVER")]
    Discover,
}

/// Creates a Cybersource Flex Microform session for client-side tokenization.
/// The capture_context JWT is returned to the frontend for Flex Microform SDK initialization.
#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceClientAuthRequest {
    pub target_origins: Vec<String>,
    pub client_version: String,
    pub allowed_card_networks: Option<Vec<CybersourceFlexCardNetwork>>,
    pub fields: serde_json::Value,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        CybersourceRouterData<
            RouterDataV2<
                ClientAuthenticationToken,
                MerchantAuthenticationFlowData,
                ClientAuthenticationTokenRequestData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for CybersourceClientAuthRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: CybersourceRouterData<
            RouterDataV2<
                ClientAuthenticationToken,
                MerchantAuthenticationFlowData,
                ClientAuthenticationTokenRequestData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;

        let return_url = router_data
            .resource_common_data
            .return_url
            .clone()
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "return_url",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Cybersource Flex Microform requires a return_url to set target_origins for the session"
                            .to_string(),
                    ),
                    doc_url: Some(
                        "https://developer.cybersource.com/docs/cybs/en-us/digital-accept-flex/developer/all/rest/digital-accept-flex/microform-integ-v2.html"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })?;

        // Extract the full origin from the return_url for target_origins.
        // Flex Microform enforces this via CSP frame-ancestors, so a local dev
        // origin such as http://localhost:5173 must retain the explicit port.
        let target_origin = url::Url::parse(&return_url)
            .map(|u| u.origin().ascii_serialization())
            .unwrap_or(return_url);

        Ok(Self {
            target_origins: vec![target_origin],
            client_version: FLEX_MICROFORM_CLIENT_VERSION.to_string(),
            allowed_card_networks: Some(vec![
                CybersourceFlexCardNetwork::Visa,
                CybersourceFlexCardNetwork::Mastercard,
                CybersourceFlexCardNetwork::AmericanExpress,
                CybersourceFlexCardNetwork::Discover,
            ]),
            fields: serde_json::json!({
                "paymentInformation": {
                    "card": {
                        "number": {},
                        "securityCode": {}
                    }
                }
            }),
        })
    }
}

/// Cybersource Flex session response — the capture context JWT for SDK initialization.
/// The Flex v2 sessions endpoint returns a raw JWT string with content-type application/jwt,
/// so we implement a custom Deserialize that handles both raw strings and JSON objects.
#[derive(Debug, Serialize)]
pub struct CybersourceClientAuthResponse {
    pub capture_context: String,
    pub client_library: String,
    pub client_library_integrity: String,
}

impl<'de> Deserialize<'de> for CybersourceClientAuthResponse {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        // Try to deserialize as a raw string first (JWT response from /flex/v2/sessions)
        // If that fails, try as a JSON object with a keyId field
        struct CybersourceClientAuthVisitor;

        impl<'de> serde::de::Visitor<'de> for CybersourceClientAuthVisitor {
            type Value = CybersourceClientAuthResponse;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a JWT string or a JSON object with keyId")
            }

            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(CybersourceClientAuthResponse {
                    capture_context: v.to_string(),
                    client_library: String::new(),
                    client_library_integrity: String::new(),
                })
            }

            fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(CybersourceClientAuthResponse {
                    capture_context: v,
                    client_library: String::new(),
                    client_library_integrity: String::new(),
                })
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut key_id = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "keyId" => key_id = Some(map.next_value()?),
                        _ => {
                            let _: serde_json::Value = map.next_value()?;
                        }
                    }
                }
                let capture_context =
                    key_id.ok_or_else(|| serde::de::Error::missing_field("keyId"))?;
                Ok(CybersourceClientAuthResponse {
                    capture_context,
                    client_library: String::new(),
                    client_library_integrity: String::new(),
                })
            }
        }

        deserializer.deserialize_any(CybersourceClientAuthVisitor)
    }
}

impl TryFrom<ResponseRouterData<CybersourceClientAuthResponse, Self>>
    for RouterDataV2<
        ClientAuthenticationToken,
        MerchantAuthenticationFlowData,
        ClientAuthenticationTokenRequestData,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<CybersourceClientAuthResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;

        let capture_context = Secret::new(response.capture_context);
        let client_library = response.client_library;
        let client_library_integrity = response.client_library_integrity;

        let session_data = ClientAuthenticationTokenData::ConnectorSpecific(Box::new(
            ConnectorSpecificClientAuthenticationResponse::Cybersource(
                CybersourceClientAuthenticationResponseDomain {
                    capture_context,
                    client_library,
                    client_library_integrity,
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

// ---- Webhook types ----
//
// Cybersource webhook notifications (product `payments`).
// Envelope: https://developer.cybersource.com/docs/cybs/en-us/webhooks/implementation/all/rest/webhooks/wh-fg-notification-format.html
// Event list: https://developer.cybersource.com/docs/cybs/en-us/webhooks/implementation/all/rest/webhooks/wh-fg-intro/wh-fg-product-event-types.html
// Signature scheme: https://developer.cybersource.com/docs/cybs/en-us/webhooks/implementation/all/rest/webhooks/wh-fg-key-dig-sig-intro.html

/// Name of the header that carries the notification signature.
pub const CYBERSOURCE_WEBHOOK_SIGNATURE_HEADER: &str = "v-c-signature";

/// `eventType` of a notification. Only the `payments` product events that describe a payment
/// or a refund are mapped; every other value (credits, token management, Decision Manager, ...)
/// deserializes to `Unknown` and is refused.
/// https://developer.cybersource.com/docs/cybs/en-us/webhooks/implementation/all/rest/webhooks/wh-fg-intro/wh-fg-product-event-types.html
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum CybersourceWebhookEventType {
    #[serde(rename = "payments.authorization.status.accepted")]
    AuthorizationAccepted,
    #[serde(rename = "payments.authorization.status.rejected")]
    AuthorizationRejected,
    #[serde(rename = "payments.authorization.status.reviewed")]
    AuthorizationReviewed,
    #[serde(rename = "payments.authorization.status.partiallyApproved")]
    AuthorizationPartiallyApproved,
    #[serde(rename = "payments.capture.status.accepted")]
    CaptureAccepted,
    #[serde(rename = "payments.capture.status.updated")]
    CaptureUpdated,
    #[serde(rename = "payments.void.status.accepted")]
    VoidAccepted,
    #[serde(rename = "payments.void.status.rejected")]
    VoidRejected,
    #[serde(rename = "payments.reversal.status.accepted")]
    ReversalAccepted,
    #[serde(rename = "payments.reversal.status.rejected")]
    ReversalRejected,
    #[serde(rename = "payments.refund.status.accepted")]
    RefundAccepted,
    #[serde(rename = "payments.refund.status.updated")]
    RefundUpdated,
    #[serde(other)]
    Unknown,
}

impl CybersourceWebhookEventType {
    /// Whether the event describes an authorization, capture, void, or reversal. Refunds and
    /// unknown product events are not payment events. Needs no payment context, so the stateless
    /// `ParseEvent` path classifies an event with it.
    /// https://developer.cybersource.com/docs/cybs/en-us/webhooks/implementation/all/rest/webhooks/wh-fg-intro/wh-fg-product-event-types.html
    pub fn is_payment_event(self) -> bool {
        match self {
            Self::AuthorizationAccepted
            | Self::AuthorizationRejected
            | Self::AuthorizationReviewed
            | Self::AuthorizationPartiallyApproved
            | Self::CaptureAccepted
            | Self::CaptureUpdated
            | Self::VoidAccepted
            | Self::VoidRejected
            | Self::ReversalAccepted
            | Self::ReversalRejected => true,
            Self::RefundAccepted | Self::RefundUpdated | Self::Unknown => false,
        }
    }

    /// Payment status carried by the event; `None` for refund events and unsupported events.
    /// An accepted authorization is `Authorized`, `Charged` for a sale; an accepted capture is
    /// `PENDING` at Cybersource whatever the capture method, and becomes `Charged` only with
    /// `payments.capture.status.updated` (`PENDING` to `BATCHED`). A partial approval stays
    /// `Pending`, as `PARTIAL_AUTHORIZED` does on the payment responses.
    /// https://developer.cybersource.com/docs/cybs/en-us/webhooks/implementation/all/rest/webhooks/wh-fg-intro/wh-fg-product-event-types.html
    ///
    /// `payments.authorization.status.accepted` does not say whether the payment was a sale
    /// (capture bundled with the authorization) or an authorization only, so it is read together
    /// with the payment's capture method, exactly as `map_cybersource_attempt_status` reads
    /// `AUTHORIZED` on Authorize / PSync: a payment context without a capture method is a sale,
    /// because that is what the Authorize request sent for it (`capture: true` when the capture
    /// method is absent). With no payment context at all the event is refused. Every other
    /// event has one status and needs no context.
    pub fn payment_status(
        self,
        event_context: Option<&domain_types::connector_types::EventContext>,
    ) -> Result<
        Option<common_enums::AttemptStatus>,
        error_stack::Report<domain_types::errors::WebhookError>,
    > {
        // `true` = the payment is a sale (capture bundled with the authorization).
        let is_sale = || match event_context.map(|context| context.capture_method) {
            Some(Some(common_enums::CaptureMethod::Automatic) | None) => Ok(true),
            Some(Some(
                common_enums::CaptureMethod::Manual
                | common_enums::CaptureMethod::ManualMultiple
                | common_enums::CaptureMethod::Scheduled
                | common_enums::CaptureMethod::SequentialAutomatic,
            )) => Ok(false),
            None => Err(error_stack::report!(
                domain_types::errors::WebhookError::WebhookMissingRequiredContext {
                    field: "capture_method",
                    origin: "payment authorize",
                }
            )),
        };
        Ok(match self {
            Self::AuthorizationAccepted => Some(if is_sale()? {
                common_enums::AttemptStatus::Charged
            } else {
                common_enums::AttemptStatus::Authorized
            }),
            Self::AuthorizationRejected => Some(common_enums::AttemptStatus::Failure),
            Self::AuthorizationReviewed
            | Self::AuthorizationPartiallyApproved
            | Self::CaptureAccepted => Some(common_enums::AttemptStatus::Pending),
            Self::CaptureUpdated => Some(common_enums::AttemptStatus::Charged),
            Self::VoidAccepted | Self::ReversalAccepted => {
                Some(common_enums::AttemptStatus::Voided)
            }
            Self::VoidRejected | Self::ReversalRejected => {
                Some(common_enums::AttemptStatus::VoidFailed)
            }
            Self::RefundAccepted | Self::RefundUpdated | Self::Unknown => None,
        })
    }

    /// Refund status carried by the event; `None` for payment events and unsupported events.
    /// `payments.refund.status.accepted` is `PENDING`, `payments.refund.status.updated` is the
    /// move to `BATCHED`.
    /// https://developer.cybersource.com/docs/cybs/en-us/webhooks/implementation/all/rest/webhooks/wh-fg-intro/wh-fg-product-event-types.html
    pub fn refund_status(self) -> Option<common_enums::RefundStatus> {
        match self {
            Self::RefundAccepted => Some(common_enums::RefundStatus::Pending),
            Self::RefundUpdated => Some(common_enums::RefundStatus::Success),
            Self::AuthorizationAccepted
            | Self::AuthorizationRejected
            | Self::AuthorizationReviewed
            | Self::AuthorizationPartiallyApproved
            | Self::CaptureAccepted
            | Self::CaptureUpdated
            | Self::VoidAccepted
            | Self::VoidRejected
            | Self::ReversalAccepted
            | Self::ReversalRejected
            | Self::Unknown => None,
        }
    }
}

impl TryFrom<CybersourceWebhookEventType> for domain_types::connector_types::EventType {
    type Error = error_stack::Report<domain_types::errors::WebhookError>;

    /// https://developer.cybersource.com/docs/cybs/en-us/webhooks/implementation/all/rest/webhooks/wh-fg-intro/wh-fg-product-event-types.html
    fn try_from(event_type: CybersourceWebhookEventType) -> Result<Self, Self::Error> {
        match event_type {
            CybersourceWebhookEventType::AuthorizationAccepted => {
                Ok(Self::PaymentIntentAuthorizationSuccess)
            }
            CybersourceWebhookEventType::AuthorizationRejected => Ok(Self::PaymentIntentFailure),
            CybersourceWebhookEventType::AuthorizationReviewed
            | CybersourceWebhookEventType::AuthorizationPartiallyApproved
            | CybersourceWebhookEventType::CaptureAccepted => Ok(Self::PaymentIntentProcessing),
            CybersourceWebhookEventType::CaptureUpdated => Ok(Self::PaymentIntentCaptureSuccess),
            CybersourceWebhookEventType::VoidAccepted
            | CybersourceWebhookEventType::ReversalAccepted => Ok(Self::PaymentIntentCancelled),
            CybersourceWebhookEventType::VoidRejected
            | CybersourceWebhookEventType::ReversalRejected => Ok(Self::PaymentIntentCancelFailure),
            CybersourceWebhookEventType::RefundAccepted => Ok(Self::RefundProcessing),
            CybersourceWebhookEventType::RefundUpdated => Ok(Self::RefundSuccess),
            // No status is derived from an event this connector does not map.
            CybersourceWebhookEventType::Unknown => Err(error_stack::report!(
                domain_types::errors::WebhookError::WebhookEventTypeNotFound
            ))
            .attach_printable("Cybersource webhook: unsupported eventType"),
        }
    }
}

/// Notification envelope. Only a plaintext JSON body is readable: a message-level encrypted
/// (JWE) notification does not deserialize into this shape and is refused.
/// LIMITATION: Cybersource documents payments.* notifications as message-level encrypted;
/// until decryption is implemented (plan UD-01 / C-01) such a notification is refused, never parsed.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceWebhookBody {
    pub event_type: CybersourceWebhookEventType,
    pub payload: Option<CybersourceWebhookPayload>,
    pub webhook_id: Option<String>,
    pub organization_id: Option<Secret<String>>,
    pub transaction_trace_id: Option<String>,
    pub event_date: Option<String>,
    pub retry_number: Option<i32>,
    pub request_type: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceWebhookPayload {
    pub data: Option<CybersourceWebhookPayloadData>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceWebhookPayloadData {
    pub id: Option<String>,
    pub client_reference_information: Option<ClientReferenceInformation>,
}

impl CybersourceWebhookBody {
    /// The object the notification is about: `payload.data.id`, the only payload shape the
    /// documentation publishes (the `payments.*` payload schema itself is undocumented).
    /// The plaintext fixtures assume every mapped authorization, capture, void, reversal, and
    /// refund event carries this field; live encrypted notifications have not verified that
    /// assumption. An absent or empty id is an error, never a default.
    pub fn object_reference_id(
        &self,
    ) -> Result<String, error_stack::Report<domain_types::errors::WebhookError>> {
        self.payload
            .as_ref()
            .and_then(|payload| payload.data.as_ref())
            .and_then(|data| data.id.as_ref())
            .map(|id| id.trim().to_owned())
            .filter(|id| !id.is_empty())
            .ok_or_else(|| {
                error_stack::report!(domain_types::errors::WebhookError::WebhookReferenceIdNotFound)
            })
            .attach_printable("Cybersource webhook: payload.data.id is absent or empty")
    }

    /// Caller-assigned payment-attempt or refund id, when Cybersource echoes the request's
    /// `clientReferenceInformation.code` in the event data. A blank value is treated as absent.
    pub fn merchant_reference_id(&self) -> Option<String> {
        self.payload
            .as_ref()
            .and_then(|payload| payload.data.as_ref())
            .and_then(|data| data.client_reference_information.as_ref())
            .and_then(|reference| reference.code.as_deref())
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
    }
}

/// Parsed `v-c-signature` header: `t=<timestamp>;keyId=<key id>;sig=<Base64 HMAC-SHA256>`.
#[derive(Debug)]
pub struct CybersourceWebhookSignature {
    pub timestamp: String,
    /// Parsed for completeness. UCS accepts one configured webhook key and has no key registry,
    /// so verification uses that key rather than selecting a secret by this untrusted header.
    pub key_id: Option<String>,
    pub signature: String,
}

/// Splits the `v-c-signature` header on `;` into its `t`, `keyId` and `sig` parameters.
/// Each parameter is split on its first `=` only, because the Base64 `sig` may end in `=`.
/// https://developer.cybersource.com/docs/cybs/en-us/webhooks/implementation/all/rest/webhooks/wh-fg-key-dig-sig-intro.html
pub fn parse_cybersource_webhook_signature(
    header: &str,
) -> Result<CybersourceWebhookSignature, error_stack::Report<domain_types::errors::WebhookError>> {
    let mut timestamp = None;
    let mut key_id = None;
    let mut signature = None;

    for parameter in header.split(';') {
        if let Some((name, value)) = parameter.trim().split_once('=') {
            let value = value.trim();
            if value.is_empty() {
                continue;
            }
            match name.trim() {
                "t" => timestamp = Some(value.to_string()),
                "keyId" => key_id = Some(value.to_string()),
                "sig" => signature = Some(value.to_string()),
                // Parameters this connector does not use are ignored.
                _ => {}
            }
        }
    }

    match (timestamp, signature) {
        (Some(timestamp), Some(signature)) => Ok(CybersourceWebhookSignature {
            timestamp,
            key_id,
            signature,
        }),
        (None, _) | (_, None) => Err(error_stack::report!(
            domain_types::errors::WebhookError::WebhookSignatureNotFound
        ))
        .attach_printable("Cybersource webhook: v-c-signature header has no `t` or no `sig`"),
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::{
        get_commerce_indicator_for_external_authentication, CybersourceWebhookBody,
        CybersourceWebhookEventType,
    };

    /// Callers pass the Cybersource numeric card type on the Authorize and
    /// RepeatPayment paths, and the card-network name on SetupMandate. Both must
    /// resolve, otherwise an authenticated payment is sent as "internet" and the
    /// issuer declines it with responseCode 82.
    #[test]
    fn resolves_numeric_card_types() {
        assert_eq!(
            get_commerce_indicator_for_external_authentication(
                Some("001".to_string()),
                "05".to_string()
            ),
            "vbv"
        );
        assert_eq!(
            get_commerce_indicator_for_external_authentication(
                Some("002".to_string()),
                "02".to_string()
            ),
            "spa"
        );
    }

    #[test]
    fn resolves_card_network_names() {
        assert_eq!(
            get_commerce_indicator_for_external_authentication(
                Some("Visa".to_string()),
                "05".to_string()
            ),
            "vbv"
        );
        assert_eq!(
            get_commerce_indicator_for_external_authentication(
                Some("Mastercard".to_string()),
                "02".to_string()
            ),
            "spa"
        );
    }

    #[test]
    fn unknown_network_or_eci_falls_back_to_internet() {
        assert_eq!(
            get_commerce_indicator_for_external_authentication(None, "05".to_string()),
            "internet"
        );
        assert_eq!(
            get_commerce_indicator_for_external_authentication(
                Some("visa".to_string()),
                "99".to_string()
            ),
            "internet"
        );
    }

    #[test]
    fn webhook_merchant_reference_is_trimmed_when_present() {
        let body: CybersourceWebhookBody = serde_json::from_value(serde_json::json!({
            "eventType": "payments.capture.status.accepted",
            "payload": {
                "data": {
                    "id": "capture_123",
                    "clientReferenceInformation": { "code": " attempt_123 " }
                }
            }
        }))
        .expect("valid Cybersource webhook fixture");

        assert_eq!(body.merchant_reference_id().as_deref(), Some("attempt_123"));
        assert_eq!(
            body.object_reference_id()
                .expect("fixture carries a reference id"),
            "capture_123"
        );
    }

    #[test]
    fn sequential_automatic_authorization_is_not_a_sale() {
        let context = domain_types::connector_types::EventContext {
            capture_method: Some(common_enums::CaptureMethod::SequentialAutomatic),
        };

        assert_eq!(
            CybersourceWebhookEventType::AuthorizationAccepted
                .payment_status(Some(&context))
                .expect("capture method is supported"),
            Some(common_enums::AttemptStatus::Authorized)
        );
    }
}
