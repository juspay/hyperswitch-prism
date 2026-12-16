use serde_json::Value;

use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE, REFUND_VOIDED},
    pii,
    types::StringMajorUnit,
};

mod client_authentication_token;
mod common;
mod incremental_authorization;
mod psync;
mod refund;
mod rsync;
mod three_ds;
mod void;

pub use client_authentication_token::*;
pub use common::*;
pub use incremental_authorization::*;
pub use psync::*;
pub use refund::*;
pub use rsync::*;
pub use three_ds::*;
pub use void::*;
pub const BASE64_ENGINE: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

use crate::{connectors::bankofamerica::BankofamericaRouterData, types::ResponseRouterData, utils};
use base64::Engine;
use cards;
use common_enums;
use domain_types::{
    connector_flow::{Authorize, Capture, Refund, RepeatPayment, SetupMandate, Void, VoidPC},
    connector_types::{
        MandateReference, MandateReferenceId, PaymentFlowData, PaymentVoidData,
        PaymentsAuthorizeData, PaymentsCancelPostCaptureData, PaymentsCaptureData,
        PaymentsResponseData, PaymentsSyncData, RecurringMandateData, RefundFlowData,
        RefundSyncData, RefundsData, RefundsResponseData, RepeatPaymentData, ResponseId,
        SetupMandateRequestData,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::{
        self, ApplePayDecryptedData, ApplePayWalletData, CardDetailsForNetworkTransactionId,
        GooglePayDecryptedData, GooglePayWalletData, NetworkTokenData, PaymentMethodData,
        PaymentMethodDataTypes, PaymentMethodToken, RawCardNumber, SamsungPayWalletData,
        WalletData,
    },
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus, PazeDecryptedData},
    router_data_v2::RouterDataV2,
    utils::{is_payment_failure, CardIssuer},
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, ExposeOptionInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        BankofamericaRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for BankofamericaPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: BankofamericaRouterData<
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
            PaymentMethodData::Card(ccard) => Self::try_from((item, ccard)),
            PaymentMethodData::Wallet(wallet_data) => match wallet_data {
                WalletData::ApplePay(apple_pay_data) => {
                    match apple_pay_data
                        .payment_data
                        .get_decrypted_apple_pay_payment_data_optional()
                    {
                        Some(decrypt_data) => {
                            Self::try_from((&item, Box::new(decrypt_data.clone()), *apple_pay_data))
                        }
                        None => {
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
                            let apple_pay_encrypted_data = apple_pay_data
                                .payment_data
                                .get_encrypted_apple_pay_payment_data_mandatory()
                                .change_context(IntegrationError::MissingRequiredField {
                                    field_name: "Apple pay encrypted data",
                                    context: IntegrationErrorContext {
                                        additional_context: Some(
                                            "Expected encrypted Apple Pay payment data in the wallet payload, but it was absent or could not be extracted. Ensure the Apple Pay session returns a valid encrypted payment token.".to_string(),
                                        ),
                                        suggested_action: Some(
                                            "Verify that the Apple Pay payment token contains the encrypted payment data field before submitting the authorization request.".to_string(),
                                        ),
                                        doc_url: None,
                                    },
                                })?;
                            let transaction_type =
                                if item.router_data.request.off_session == Some(true) {
                                    TransactionType::StoredCredentials
                                } else {
                                    TransactionType::InApp
                                };
                            let payment_information = PaymentInformation::ApplePayToken(Box::new(
                                ApplePayTokenPaymentInformation {
                                    fluid_data: FluidData {
                                        value: Secret::from(apple_pay_encrypted_data.clone()),
                                        descriptor: Some(FLUID_DATA_DESCRIPTOR.to_string()),
                                    },
                                    tokenized_card: ApplePayTokenizedCard { transaction_type },
                                },
                            ));
                            let merchant_defined_information = item
                                .router_data
                                .request
                                .metadata
                                .clone()
                                .expose_option()
                                .map(|m| {
                                    convert_metadata_to_merchant_defined_info(
                                        m,
                                        item.router_data.request.merchant_order_id.clone(),
                                    )
                                });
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
                                client_reference_information: ClientReferenceInformation {
                                    code: Some(
                                        item.router_data
                                            .resource_common_data
                                            .connector_request_reference_id
                                            .clone(),
                                    ),
                                },
                                merchant_defined_information,
                                consumer_authentication_information: Some(
                                    BankOfAmericaConsumerAuthInformation {
                                        ucaf_collection_indicator: ucaf_collection_indicator
                                            .map(Secret::new),
                                        cavv: None,
                                        ucaf_authentication_data: None,
                                        xid: None,
                                        directory_server_transaction_id: None,
                                        specification_version: None,
                                        pa_specification_version: None,
                                        pares_status: None,
                                        veres_enrolled: None,
                                        eci_raw: None,
                                    },
                                ),
                                merchant_information: build_merchant_information(
                                    item.router_data.request.billing_descriptor.as_ref(),
                                ),
                                token_information: None,
                            })
                        }
                    }
                }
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
                    Self::try_from((&item, *samsung_pay_data))
                }
                WalletData::Paze(paze_wallet_data) => {
                    let paze_decrypted_data = match *paze_wallet_data {
                        payment_method_data::PazeWalletData::Decrypted(paze_decrypted_data) => {
                            Ok(*paze_decrypted_data)
                        }
                        payment_method_data::PazeWalletData::CompleteResponse(
                            complete_response,
                        ) => serde_json::from_str::<PazeDecryptedData>(complete_response.peek())
                            .change_context(IntegrationError::InvalidWalletToken {
                                wallet_name: "Paze".to_string(),
                                context: Default::default(),
                            }),
                    }?;
                    Self::try_from((&item, Box::new(paze_decrypted_data)))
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
                | WalletData::Neteller(_) => Err(IntegrationError::NotImplemented(
                    domain_types::utils::get_unimplemented_payment_method_error_message(
                        "Bank of America",
                    ),
                    Default::default(),
                )
                .into()),
            },
            PaymentMethodData::NetworkToken(token_data) => Self::try_from((&item, token_data)),
            PaymentMethodData::PaymentMethodToken(token_data) => {
                Self::try_from((&item, token_data))
            }
            PaymentMethodData::BankDebit(bank_debit_data) => {
                Self::try_from((&item, bank_debit_data))
            }
            PaymentMethodData::MandatePayment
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
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_) => {
                Err(IntegrationError::NotImplemented(
                    domain_types::utils::get_unimplemented_payment_method_error_message(
                        "Bank of America",
                    ),
                    Default::default(),
                )
                .into())
            }
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        BankofamericaRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        payment_method_data::Card<T>,
    )> for BankofamericaPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, ccard): (
            BankofamericaRouterData<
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
            .request
            .get_email()
            .or(item.router_data.resource_common_data.get_billing_email())?;
        let bill_to = build_bill_to(
            item.router_data.resource_common_data.get_optional_billing(),
            email,
        )?;
        let order_information = OrderInformationWithBill::try_from((&item, Some(bill_to)))?;
        let card_network = ccard.card_network.clone();
        let resolved_card_type = match ccard.card_network.clone().and_then(get_boa_card_type) {
            Some(card_network) => Some(card_network.to_string()),
            None => domain_types::utils::get_card_issuer(ccard.card_number.peek())
                .ok()
                .map(card_issuer_to_string),
        };
        let mut processing_information = ProcessingInformation::try_from((&item, None, None))?;
        let payment_information = PaymentInformation::try_from((&item, ccard))?;
        let merchant_defined_information = item
            .router_data
            .request
            .metadata
            .clone()
            .expose_option()
            .map(|m| {
                convert_metadata_to_merchant_defined_info(
                    m,
                    item.router_data.request.merchant_order_id.clone(),
                )
            });

        // A payer authentication run through Bank of America (Authenticate /
        // PostAuthenticate) hands its result over in connector_feature_data. When
        // it is there, the authorization is built from it; otherwise an externally
        // authenticated card (request.authentication_data) is used.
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
            None => match item.router_data.request.authentication_data.as_ref() {
                Some(authn_data) => {
                    if let Some(eci) = authn_data.eci.clone() {
                        processing_information.commerce_indicator =
                            Some(get_commerce_indicator_for_authentication_result(
                                card_network.as_ref().map(ToString::to_string),
                                eci,
                                authn_data.trans_status.as_ref(),
                            ));
                    }
                    Some(build_boa_consumer_auth_information(
                        authn_data,
                        card_network.as_ref(),
                        resolved_card_type.as_deref(),
                    )?)
                }
                None => None,
            },
        };

        Ok(Self {
            processing_information,
            payment_information,
            order_information,
            client_reference_information: ClientReferenceInformation {
                code: Some(
                    item.router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                ),
            },
            merchant_defined_information,
            consumer_authentication_information,
            merchant_information: build_merchant_information(
                item.router_data.request.billing_descriptor.as_ref(),
            ),
            token_information: None,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &BankofamericaRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        GooglePayWalletData,
    )> for BankofamericaPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, gpay_data): (
            &BankofamericaRouterData<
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
        let payment_solution = PaymentSolution::GooglePay;
        let processing_information =
            ProcessingInformation::try_from((item, Some(payment_solution), None))?;
        let merchant_defined_information = item
            .router_data
            .request
            .metadata
            .clone()
            .expose_option()
            .map(|m| {
                convert_metadata_to_merchant_defined_info(
                    m,
                    item.router_data.request.merchant_order_id.clone(),
                )
            });

        let payment_information =
            if let payment_method_data::GpayTokenizationData::Encrypted(encrypted_data) =
                &gpay_data.tokenization_data
            {
                PaymentInformation::GooglePayToken(Box::new(GooglePayTokenPaymentInformation {
                    fluid_data: FluidData {
                        value: Secret::from(BASE64_ENGINE.encode(encrypted_data.token.clone())),
                        descriptor: None,
                    },
                    tokenized_card: GooglePayTokenizedCard {
                        transaction_type: TransactionType::InApp,
                    },
                }))
            } else {
                return Err(IntegrationError::NotImplemented(
                    "GooglePay decrypted data flow should use a different TryFrom".to_string(),
                    Default::default(),
                )
                .into());
            };

        Ok(Self {
            processing_information,
            payment_information,
            order_information,
            client_reference_information: ClientReferenceInformation {
                code: Some(
                    item.router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                ),
            },
            merchant_defined_information,
            consumer_authentication_information: None,
            merchant_information: build_merchant_information(
                item.router_data.request.billing_descriptor.as_ref(),
            ),
            token_information: None,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &BankofamericaRouterData<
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
    )> for BankofamericaPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, google_pay_data, google_pay_wallet_data): (
            &BankofamericaRouterData<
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
            Some(PaymentSolution::GooglePay),
            Some(google_pay_wallet_data.info.card_network.clone()),
        ))?;
        let (expiration_year, expiration_month) = (
            google_pay_data
                .get_four_digit_expiry_year()
                .change_context(IntegrationError::InvalidDataFormat {
                    field_name: "",
                    context: IntegrationErrorContext::default(),
                })?,
            google_pay_data.get_expiry_month().change_context(
                IntegrationError::InvalidDataFormat {
                    field_name: "",
                    context: IntegrationErrorContext::default(),
                },
            )?,
        );
        let transaction_type = if item.router_data.request.off_session == Some(true) {
            TransactionType::StoredCredentials
        } else {
            TransactionType::InApp
        };
        let payment_information =
            PaymentInformation::GooglePay(Box::new(GooglePayPaymentInformation {
                tokenized_card: TokenizedCard {
                    number: google_pay_data.application_primary_account_number.clone(),
                    cryptogram: google_pay_data.cryptogram.clone(),
                    transaction_type,
                    expiration_year,
                    expiration_month,
                },
            }));
        let merchant_defined_information = item
            .router_data
            .request
            .metadata
            .clone()
            .expose_option()
            .map(|m| {
                convert_metadata_to_merchant_defined_info(
                    m,
                    item.router_data.request.merchant_order_id.clone(),
                )
            });
        let ucaf_collection_indicator = match google_pay_wallet_data
            .info
            .card_network
            .to_lowercase()
            .as_str()
        {
            "mastercard" => Some(MASTERCARD_UCAF_COLLECTION_INDICATOR.to_string()),
            _ => None,
        };
        Ok(Self {
            processing_information,
            payment_information,
            order_information,
            client_reference_information: ClientReferenceInformation {
                code: Some(
                    item.router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                ),
            },
            merchant_defined_information,
            consumer_authentication_information: Some(BankOfAmericaConsumerAuthInformation {
                ucaf_collection_indicator: ucaf_collection_indicator.map(Secret::new),
                cavv: None,
                ucaf_authentication_data: None,
                xid: None,
                directory_server_transaction_id: None,
                specification_version: None,
                pa_specification_version: None,
                pares_status: None,
                veres_enrolled: None,
                eci_raw: None,
            }),
            merchant_information: build_merchant_information(
                item.router_data.request.billing_descriptor.as_ref(),
            ),
            token_information: None,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &BankofamericaRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        SamsungPayWalletData,
    )> for BankofamericaPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, samsung_pay_data): (
            &BankofamericaRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            SamsungPayWalletData,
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

        let processing_information = ProcessingInformation::try_from((
            item,
            Some(PaymentSolution::SamsungPay),
            Some(samsung_pay_data.payment_credential.card_brand.to_string()),
        ))?;
        let client_reference_information = ClientReferenceInformation {
            code: Some(
                item.router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
        };
        let merchant_defined_information = item
            .router_data
            .request
            .metadata
            .clone()
            .expose_option()
            .map(|m| {
                convert_metadata_to_merchant_defined_info(
                    m,
                    item.router_data.request.merchant_order_id.clone(),
                )
            });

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
        &BankofamericaRouterData<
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
    )> for BankofamericaPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        input: (
            &BankofamericaRouterData<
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
        let expiration_month = apple_pay_data.get_expiry_month();
        let expiration_year = apple_pay_data.get_four_digit_expiry_year();
        let transaction_type = if item.router_data.request.off_session == Some(true) {
            TransactionType::StoredCredentials
        } else {
            TransactionType::InApp
        };
        let payment_information =
            PaymentInformation::ApplePay(Box::new(ApplePayPaymentInformation {
                tokenized_card: TokenizedCard {
                    number: apple_pay_data.application_primary_account_number.clone(),
                    cryptogram: Some(
                        apple_pay_data
                            .payment_data
                            .online_payment_cryptogram
                            .clone(),
                    ),
                    transaction_type,
                    expiration_year,
                    expiration_month,
                },
            }));
        let merchant_defined_information = item
            .router_data
            .request
            .metadata
            .clone()
            .expose_option()
            .map(|m| {
                convert_metadata_to_merchant_defined_info(
                    m,
                    item.router_data.request.merchant_order_id.clone(),
                )
            });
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
            client_reference_information: ClientReferenceInformation {
                code: Some(
                    item.router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                ),
            },
            merchant_defined_information,
            consumer_authentication_information: Some(BankOfAmericaConsumerAuthInformation {
                ucaf_collection_indicator: ucaf_collection_indicator.map(Secret::new),
                cavv: None,
                ucaf_authentication_data: None,
                xid: None,
                directory_server_transaction_id: None,
                specification_version: None,
                pa_specification_version: None,
                pares_status: None,
                veres_enrolled: None,
                eci_raw: None,
            }),
            merchant_information: build_merchant_information(
                item.router_data.request.billing_descriptor.as_ref(),
            ),
            token_information: None,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &BankofamericaRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        NetworkTokenData,
    )> for BankofamericaPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, token_data): (
            &BankofamericaRouterData<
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

        let card_issuer = token_data.get_card_issuer();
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
        let client_reference_information = ClientReferenceInformation {
            code: Some(
                item.router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
        };
        let merchant_defined_information = item
            .router_data
            .request
            .metadata
            .clone()
            .expose_option()
            .map(|m| {
                convert_metadata_to_merchant_defined_info(
                    m,
                    item.router_data.request.merchant_order_id.clone(),
                )
            });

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
        &BankofamericaRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        Box<PazeDecryptedData>,
    )> for BankofamericaPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, paze_data): (
            &BankofamericaRouterData<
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
        let client_reference_information = ClientReferenceInformation {
            code: Some(
                item.router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
        };
        let merchant_defined_information = item
            .router_data
            .request
            .metadata
            .clone()
            .expose_option()
            .map(|m| {
                convert_metadata_to_merchant_defined_info(
                    m,
                    item.router_data.request.merchant_order_id.clone(),
                )
            });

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
        &BankofamericaRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        payment_method_data::BankDebitData,
    )> for BankofamericaPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, bank_debit_data): (
            &BankofamericaRouterData<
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
                    // the most common ACH usage and mirrors typical merchant input.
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
                                    "BankOfAmerica",
                                ),
                            connector: "BankOfAmerica",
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

                // ACH eCheck uses a minimal processingInformation; card-only fields
                // (authorizationOptions / actionList / actionTokenTypes / capture)
                // are not sent alongside paymentType.name = "check". secCode "WEB" is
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

                let client_reference_information = ClientReferenceInformation {
                    code: Some(
                        item.router_data
                            .resource_common_data
                            .connector_request_reference_id
                            .clone(),
                    ),
                };
                let merchant_defined_information = item
                    .router_data
                    .request
                    .metadata
                    .clone()
                    .expose_option()
                    .map(|m| {
                        convert_metadata_to_merchant_defined_info(
                            m,
                            item.router_data.request.merchant_order_id.clone(),
                        )
                    });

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
                        "BankOfAmerica",
                    ),
                    connector: "BankOfAmerica",
                    context: Default::default(),
                }))
            }
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &BankofamericaRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        PaymentMethodToken,
    )> for BankofamericaPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, token_data): (
            &BankofamericaRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            PaymentMethodToken,
        ),
    ) -> Result<Self, Self::Error> {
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
        let order_information = OrderInformationWithBill::try_from((item, Some(bill_to)))?;
        let processing_information = ProcessingInformation::try_from((item, None, None))?;
        let client_reference_information = ClientReferenceInformation {
            code: Some(
                item.router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
        };
        let merchant_defined_information = item
            .router_data
            .request
            .metadata
            .clone()
            .expose_option()
            .map(|m| {
                convert_metadata_to_merchant_defined_info(
                    m,
                    item.router_data.request.merchant_order_id.clone(),
                )
            });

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
            token_information: Some(BankOfAmericaTokenInformationRequest {
                transient_token_jwt: token,
            }),
        })
    }
}

pub type BankofamericaPaymentsResponseForCapture = BankofamericaPaymentsResponse;

pub type BankofamericaPaymentsRequestForSetupMandate<T> = BankofamericaPaymentsRequest<T>;
pub type BankOfAmericaPaymentsResponseForSetupMandate = BankofamericaPaymentsResponse;

pub type BankofamericaVoidPCRequestForVoidPC = BankofamericaVoidPCRequest;
pub type BankOfAmericaPaymentsResponseForVoidPC = BankofamericaPaymentsResponse;

impl<F> TryFrom<ResponseRouterData<BankofamericaPaymentsResponseForCapture, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<BankofamericaPaymentsResponseForCapture, Self>,
    ) -> Result<Self, Self::Error> {
        match item.response {
            BankofamericaPaymentsResponseForCapture::ClientReferenceInformation(info_response) => {
                let status = map_boa_attempt_status((
                    info_response
                        .status
                        .clone()
                        .unwrap_or(BankofamericaPaymentStatus::StatusNotReceived),
                    true,
                ));
                let response = get_payment_response((&info_response, status, item.http_code))
                    .map_err(|err| *err);
                Ok(Self {
                    response,
                    resource_common_data: PaymentFlowData {
                        status,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                })
            }
            BankofamericaPaymentsResponseForCapture::ErrorInformation(ref error_response) => {
                Ok(map_error_response(&error_response.clone(), item, None))
            }
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankOfAmericaStandardErrorResponse {
    pub error_information: Option<ErrorInformation>,
    pub status: Option<String>,
    pub message: Option<String>,
    pub reason: Option<String>,
    pub details: Option<Vec<Details>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankOfAmericaServerErrorResponse {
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
}

#[derive(Debug, Deserialize, Serialize)]
pub struct BankOfAmericaAuthenticationErrorResponse {
    pub response: AuthenticationErrorInformation,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum BankofamericaErrorResponse {
    AuthenticationError(BankOfAmericaAuthenticationErrorResponse),
    StandardError(BankOfAmericaStandardErrorResponse),
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct AuthenticationErrorInformation {
    pub rmsg: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankofamericaCaptureRequest {
    processing_information: ProcessingInformation,
    order_information: OrderInformation,
    client_reference_information: ClientReferenceInformation,
    #[serde(skip_serializing_if = "Option::is_none")]
    merchant_defined_information: Option<Vec<MerchantDefinedInformation>>,
}

pub struct BankOfAmericaAuthType {
    pub(super) api_key: Secret<String>,
    pub(super) merchant_account: Secret<String>,
    pub(super) api_secret: Secret<String>,
    pub(super) disable_avs: Option<bool>,
    pub(super) disable_cvn: Option<bool>,
}

pub struct BankOfAmericaRouterData<T> {
    pub amount: StringMajorUnit,
    pub router_data: T,
}

impl TryFrom<&ConnectorSpecificConfig> for BankOfAmericaAuthType {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        if let ConnectorSpecificConfig::BankOfAmerica {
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

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &BankofamericaRouterData<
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
            &BankofamericaRouterData<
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

        let auth = BankOfAmericaAuthType::try_from(&item.router_data.connector_config)?;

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
                true => (
                    None,
                    None,
                    Some(BankOfAmericaAuthorizationOptions {
                        initiator: Some(BankOfAmericaPaymentInitiator {
                            initiator_type: Some(BankOfAmericaPaymentInitiatorTypes::Customer),
                            credential_stored_on_file: Some(false),
                            stored_credential_used: None,
                        }),
                        merchant_initiated_transaction: None,
                        ignore_avs_result: auth.disable_avs,
                        ignore_cv_result: auth.disable_cvn,
                    }),
                ),
                false => get_boa_mandate_action_details(auth.disable_avs, auth.disable_cvn),
            }
        } else {
            (
                None,
                None,
                Some(BankOfAmericaAuthorizationOptions {
                    initiator: None,
                    merchant_initiated_transaction: None,
                    ignore_avs_result: auth.disable_avs,
                    ignore_cv_result: auth.disable_cvn,
                }),
            )
        };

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
            commerce_indicator,
            bank_transfer_options: None,
            // Level III is declared exactly when line items are sent.
            purchase_level: has_l2_l3_line_items(
                item.router_data.resource_common_data.l2_l3_data.as_deref(),
            )
            .then_some(BankOfAmericaPurchaseLevel::Three),
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &BankofamericaRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        payment_method_data::Card<T>,
    )> for PaymentInformation<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        (_item, ccard): (
            &BankofamericaRouterData<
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
        let card_type = match ccard.card_network.clone().and_then(get_boa_card_type) {
            Some(card_network) => Some(card_network.to_string()),
            None => domain_types::utils::get_card_issuer(ccard.card_number.peek())
                .ok()
                .map(card_issuer_to_string),
        };
        Ok(Self::Cards(Box::new(CardPaymentInformation {
            card: Card {
                number: ccard.card_number.clone(),
                expiration_month: ccard.card_exp_month.clone(),
                expiration_year: ccard.card_exp_year.clone(),
                security_code: Some(ccard.card_cvc),
                card_type,
                type_selection_indicator: Some("1".to_owned()),
            },
        })))
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<BankofamericaPaymentsResponse, Self>>
    for RouterDataV2<
        SetupMandate,
        PaymentFlowData,
        SetupMandateRequestData<T>,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<BankofamericaPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        match item.response {
            BankofamericaPaymentsResponse::ClientReferenceInformation(info_response) => {
                let is_auto_capture = matches!(
                    item.router_data.request.capture_method,
                    Some(common_enums::CaptureMethod::Automatic)
                        | Some(common_enums::CaptureMethod::SequentialAutomatic)
                        | None
                );
                let status = map_boa_attempt_status((
                    info_response
                        .status
                        .clone()
                        .unwrap_or(BankofamericaPaymentStatus::StatusNotReceived),
                    is_auto_capture,
                ));
                let response = get_payment_response((&info_response, status, item.http_code))
                    .map_err(|err| *err);
                Ok(Self {
                    response,
                    resource_common_data: PaymentFlowData {
                        status,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                })
            }
            BankofamericaPaymentsResponse::ErrorInformation(ref error_response) => {
                Ok(map_error_response(
                    &error_response.clone(),
                    item,
                    Some(common_enums::AttemptStatus::Failure),
                ))
            }
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        BankofamericaRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for BankofamericaPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: BankofamericaRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        match item.router_data.request.payment_method_data.clone() {
            PaymentMethodData::Card(card_data) => Self::try_from((&item, card_data)),
            PaymentMethodData::Wallet(wallet_data) => {
                let (payment_information, solution, network) =
                    build_boa_setup_mandate_wallet_payment_information::<T>(&wallet_data)?;
                let order_information = OrderInformationWithBill::try_from(&item)?;
                let processing_information =
                    ProcessingInformation::try_from((&item, solution, network))?;
                let merchant_defined_information = item
                    .router_data
                    .request
                    .metadata
                    .clone()
                    .expose_option()
                    .map(|m| {
                        convert_metadata_to_merchant_defined_info(
                            m,
                            item.router_data.request.merchant_order_id.clone(),
                        )
                    });
                Ok(Self {
                    processing_information,
                    payment_information,
                    order_information,
                    client_reference_information: ClientReferenceInformation {
                        code: Some(
                            item.router_data
                                .resource_common_data
                                .connector_request_reference_id
                                .clone(),
                        ),
                    },
                    consumer_authentication_information: None,
                    merchant_defined_information,
                    merchant_information: None,
                    token_information: None,
                })
            }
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
                Err(IntegrationError::NotImplemented(
                    utils::get_unimplemented_payment_method_error_message("BankOfAmerica"),
                    Default::default(),
                ))?
            }
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &BankofamericaRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        payment_method_data::Card<T>,
    )> for BankofamericaPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        (item, ccard): (
            &BankofamericaRouterData<
                RouterDataV2<
                    SetupMandate,
                    PaymentFlowData,
                    SetupMandateRequestData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            payment_method_data::Card<T>,
        ),
    ) -> Result<Self, Self::Error> {
        let order_information = OrderInformationWithBill::try_from(item)?;
        let merchant_defined_information = item
            .router_data
            .request
            .metadata
            .clone()
            .expose_option()
            .map(|m| {
                convert_metadata_to_merchant_defined_info(
                    m,
                    item.router_data.request.merchant_order_id.clone(),
                )
            });
        let card_network = ccard.card_network.clone();
        let resolved_card_type = match ccard.card_network.clone().and_then(get_boa_card_type) {
            Some(card_network) => Some(card_network.to_string()),
            None => domain_types::utils::get_card_issuer(ccard.card_number.peek())
                .ok()
                .map(card_issuer_to_string),
        };
        let payment_information = PaymentInformation::try_from(&ccard)?;
        let mut processing_information = ProcessingInformation::try_from((item, None, None))?;
        let consumer_authentication_information =
            match item.router_data.request.authentication_data.as_ref() {
                Some(authn_data) => {
                    if let Some(eci) = authn_data.eci.clone() {
                        processing_information.commerce_indicator =
                            Some(get_commerce_indicator_for_authentication_result(
                                card_network.as_ref().map(ToString::to_string),
                                eci,
                                authn_data.trans_status.as_ref(),
                            ));
                    }
                    Some(build_boa_consumer_auth_information(
                        authn_data,
                        card_network.as_ref(),
                        resolved_card_type.as_deref(),
                    )?)
                }
                None => None,
            };
        Ok(Self {
            processing_information,
            payment_information,
            order_information,
            client_reference_information: ClientReferenceInformation {
                code: Some(
                    item.router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                ),
            },
            consumer_authentication_information,
            merchant_defined_information,
            merchant_information: None,
            token_information: None,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &BankofamericaRouterData<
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
            &BankofamericaRouterData<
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

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        &BankofamericaRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for OrderInformationWithBill
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: &BankofamericaRouterData<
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
        Ok(Self {
            amount_details: Amount {
                total_amount: StringMajorUnit::zero(),
                currency: item.router_data.request.currency,
                tax_amount: None,
                discount_amount: None,
                duty_amount: None,
                freight_amount: None,
            },
            bill_to: Some(bill_to),
            ship_to: None,
            line_items: None,
            invoice_details: None,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &BankofamericaRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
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
            &BankofamericaRouterData<
                RouterDataV2<
                    SetupMandate,
                    PaymentFlowData,
                    SetupMandateRequestData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            Option<PaymentSolution>,
            Option<String>,
        ),
    ) -> Result<Self, Self::Error> {
        let auth = BankOfAmericaAuthType::try_from(&item.router_data.connector_config)?;
        let (action_list, action_token_types, authorization_options) =
            get_boa_mandate_action_details(auth.disable_avs, auth.disable_cvn);
        let commerce_indicator = get_commerce_indicator_for_wallet_payment(
            solution.as_ref(),
            &item.router_data.request.payment_method_data,
            item.router_data.resource_common_data.auth_type,
            network.as_deref(),
        );

        Ok(Self {
            capture: Some(false),
            capture_options: None,
            action_list,
            action_token_types,
            authorization_options,
            commerce_indicator,
            payment_solution: solution.map(String::from),
            bank_transfer_options: None,
            purchase_level: None,
        })
    }
}

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<BankofamericaPaymentsResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<BankofamericaPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;
        match response {
            BankofamericaPaymentsResponse::ClientReferenceInformation(info_response) => {
                let status = map_boa_attempt_status((
                    info_response
                        .status
                        .clone()
                        .unwrap_or(BankofamericaPaymentStatus::StatusNotReceived),
                    router_data.request.is_auto_capture(),
                ));
                let response =
                    get_payment_response((&info_response, status, http_code)).map_err(|err| *err);
                let connector_response = match router_data.resource_common_data.payment_method {
                    common_enums::PaymentMethod::Card => info_response
                        .processor_information
                        .as_ref()
                        .and_then(|processor_information| {
                            info_response
                                .consumer_authentication_information
                                .as_ref()
                                .map(|consumer_auth_information| {
                                    convert_to_additional_payment_method_connector_response(
                                        processor_information,
                                        consumer_auth_information,
                                    )
                                })
                        })
                        .map(domain_types::router_data::ConnectorResponseData::with_additional_payment_method_data),
                    common_enums::PaymentMethod::CardRedirect
                    | common_enums::PaymentMethod::PayLater
                    | common_enums::PaymentMethod::Wallet
                    | common_enums::PaymentMethod::BankRedirect
                    | common_enums::PaymentMethod::BankTransfer
                    | common_enums::PaymentMethod::Crypto
                    | common_enums::PaymentMethod::BankDebit
                    | common_enums::PaymentMethod::Reward
                    | common_enums::PaymentMethod::RealTimePayment
                    | common_enums::PaymentMethod::MobilePayment
                    | common_enums::PaymentMethod::Upi
                    | common_enums::PaymentMethod::Voucher
                    | common_enums::PaymentMethod::OpenBanking
                    | common_enums::PaymentMethod::NetworkToken
                    | common_enums::PaymentMethod::GiftCard => None
};

                Ok(Self {
                    response,
                    resource_common_data: PaymentFlowData {
                        status,
                        connector_response,
                        ..router_data.resource_common_data
                    },
                    ..router_data
                })
            }
            BankofamericaPaymentsResponse::ErrorInformation(ref error_response) => {
                Ok(map_error_response(
                    &error_response.clone(),
                    ResponseRouterData {
                        response: BankofamericaPaymentsResponse::ErrorInformation(
                            error_response.clone(),
                        ),
                        router_data,
                        http_code,
                    },
                    Some(common_enums::AttemptStatus::Failure),
                ))
            }
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        BankofamericaRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for BankofamericaCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: BankofamericaRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let merchant_defined_information =
            item.router_data.request.metadata.clone().map(|metadata| {
                convert_metadata_to_merchant_defined_info(
                    metadata.expose(),
                    item.router_data.request.merchant_order_id.clone(),
                )
            });
        let is_final = matches!(
            item.router_data.request.capture_method,
            Some(common_enums::CaptureMethod::Manual)
        )
        .then_some(true);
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
            order_information: OrderInformation {
                amount_details: Amount {
                    total_amount: item
                        .connector
                        .amount_converter
                        .convert(&item.router_data.request.capture_money)
                        .change_context(IntegrationError::AmountConversionFailed {
                            context: Default::default(),
                        })?,
                    currency: item.router_data.request.currency,
                    tax_amount: None,
                    discount_amount: None,
                    duty_amount: None,
                    freight_amount: None,
                },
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

// VoidPC (post-capture void) request — used with PaymentsCancelPostCaptureData.
// Uses the POST /pts/v2/captures/{capture_id}/voids endpoint which only requires
// clientReferenceInformation; it also accepts an optional orderInformation.amountDetails,
// sent when the caller provides an amount.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankofamericaVoidPCRequest {
    client_reference_information: ClientReferenceInformation,
    #[serde(skip_serializing_if = "Option::is_none")]
    order_information: Option<OrderInformation>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        BankofamericaRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for BankofamericaVoidPCRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: BankofamericaRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let order_information = item
            .router_data
            .request
            .money
            .as_ref()
            .map(|amount| {
                let total_amount = item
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
                        tax_amount: None,
                        discount_amount: None,
                        duty_amount: None,
                        freight_amount: None,
                    },
                })
            })
            .transpose()?;
        Ok(Self {
            order_information,
            client_reference_information: ClientReferenceInformation {
                code: Some(
                    item.router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                ),
            },
        })
    }
}

impl<F> TryFrom<ResponseRouterData<BankofamericaPaymentsResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<BankofamericaPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        match item.response {
            BankofamericaPaymentsResponse::ClientReferenceInformation(info_response) => {
                let post_capture_void_status = map_boa_void_pc_status(
                    info_response
                        .status
                        .clone()
                        .unwrap_or(BankofamericaPaymentStatus::StatusNotReceived),
                );
                let response = if post_capture_void_status.is_post_capture_void_failure() {
                    Err(get_error_response(
                        &info_response.error_information,
                        &info_response.processor_information,
                        &info_response.risk_information,
                        None,
                        item.http_code,
                        info_response.id.clone(),
                    ))
                } else {
                    Ok(PaymentsResponseData::PostCaptureVoidResponse {
                        post_capture_void_status,
                        connector_reference_id: Some(
                            info_response
                                .client_reference_information
                                .code
                                .clone()
                                .unwrap_or(info_response.id.clone()),
                        ),
                        status_code: item.http_code,
                    })
                };
                Ok(Self {
                    response,
                    ..item.router_data
                })
            }
            BankofamericaPaymentsResponse::ErrorInformation(ref error_response) => {
                let detailed_error_info =
                    error_response
                        .error_information
                        .details
                        .as_ref()
                        .map(|details| {
                            details
                                .iter()
                                .map(|detail| format!("{} : {}", detail.field, detail.reason))
                                .collect::<Vec<_>>()
                                .join(", ")
                        });
                let reason = get_error_reason(
                    error_response.error_information.message.clone(),
                    detailed_error_info,
                    None,
                );
                let error_message = error_response.error_information.reason.clone();
                Ok(Self {
                    response: Err(ErrorResponse {
                        code: error_message
                            .clone()
                            .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                        message: error_message.unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                        reason,
                        status_code: item.http_code,
                        attempt_status: None,
                        connector_transaction_id: Some(error_response.id.clone()),
                        network_decline_code: None,
                        network_advice_code: None,
                        network_error_message: None,
                        typed_connector_response: None,
                        raw_connector_response: None,
                        raw_connector_request: None,
                        typed_connector_request: None,
                    }),
                    ..item.router_data
                })
            }
        }
    }
}
