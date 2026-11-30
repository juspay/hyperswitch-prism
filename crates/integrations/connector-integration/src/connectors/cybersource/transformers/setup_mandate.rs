use base64::Engine;

use common_utils::types::StringMajorUnit;

use crate::{connectors::cybersource::CybersourceRouterData, types::ResponseRouterData};
use domain_types::{
    connector_flow::SetupMandate,
    connector_types::{
        MandateReference, PaymentFlowData, PaymentsResponseData, ResponseId,
        SetupMandateRequestData,
    },
    errors::{ConnectorError, IntegrationError},
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes, WalletData},
    router_data::AdditionalPaymentMethodConnectorResponse,
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, Secret};
use serde::Serialize;

use super::*;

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
                    | WalletData::AmazonPayRedirect(_)
                    | WalletData::BluecodeRedirect {}
                    | WalletData::MomoRedirect(_)
                    | WalletData::KakaoPayRedirect(_)
                    | WalletData::GoPayRedirect(_)
                    | WalletData::GcashRedirect(_)
                    | WalletData::ApplePayRedirect(_)
                    | WalletData::ApplePayThirdPartySdk(_)
                    | WalletData::DanaRedirect {}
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
                    | WalletData::Neteller(_) => {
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
                        .map(|payment_instrument| payment_instrument.id.expose()),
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

pub(super) fn get_commerce_indicator_for_external_authentication(
    card_network: Option<String>,
    eci: String,
) -> String {
    get_commerce_indicator_for_authentication_result(card_network, eci, None)
}
