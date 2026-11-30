use base64::Engine;

use crate::connectors::cybersource::CybersourceRouterData;
use domain_types::{
    connector_flow::Authorize,
    connector_types::{PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData},
    errors::IntegrationError,
    payment_method_data::{
        self, ApplePayDecryptedData, ApplePayWalletData, GooglePayDecryptedData,
        GooglePayWalletData, PaymentMethodDataTypes, SamsungPayWalletData, WalletData,
    },
    router_data::PazeDecryptedData,
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::Serialize;

use super::*;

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
        WalletData,
    )> for CybersourcePaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, wallet_data): (
            &CybersourceRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            WalletData,
        ),
    ) -> Result<Self, Self::Error> {
        match wallet_data {
            WalletData::ApplePay(apple_pay_data) => match apple_pay_data
                .payment_data
                .get_decrypted_apple_pay_payment_data_optional()
            {
                Some(decrypt_data) => {
                    Self::try_from((item, Box::new(decrypt_data.clone()), *apple_pay_data))
                }
                None => {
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
                    let order_information =
                        OrderInformationWithBill::try_from((item, Some(bill_to)))?;
                    let processing_information = ProcessingInformation::try_from((
                        item,
                        Some(PaymentSolution::ApplePay),
                        Some(apple_pay_data.payment_method.network.clone()),
                    ))?;
                    let client_reference_information = ClientReferenceInformation::from(item);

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
                    let merchant_defined_information = convert_metadata_to_merchant_defined_info(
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
            WalletData::GooglePay(google_pay_data) => match &google_pay_data.tokenization_data {
                payment_method_data::GpayTokenizationData::Decrypted(decrypt_data) => {
                    Self::try_from((item, Box::new(decrypt_data.clone()), *google_pay_data))
                }
                payment_method_data::GpayTokenizationData::Encrypted(_) => {
                    Self::try_from((item, *google_pay_data))
                }
            },
            WalletData::SamsungPay(samsung_pay_data) => Self::try_from((item, samsung_pay_data)),
            WalletData::Paze(paze_wallet_data) => {
                let paze_decrypted_data = match *paze_wallet_data {
                    payment_method_data::PazeWalletData::Decrypted(paze_decrypted_data) => {
                        Ok(*paze_decrypted_data)
                    }
                    payment_method_data::PazeWalletData::CompleteResponse(complete_response) => {
                        // TODO: This needs to be tested.
                        serde_json::from_str::<PazeDecryptedData>(complete_response.peek())
                            .change_context(IntegrationError::InvalidWalletToken {
                                wallet_name: "Paze".to_string(),
                                context: Default::default(),
                            })
                    }
                }?;
                Self::try_from((item, Box::new(paze_decrypted_data)))
            }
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
