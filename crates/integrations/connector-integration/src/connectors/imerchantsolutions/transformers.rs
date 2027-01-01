use common_enums::{self, AttemptStatus, CaptureMethod, CountryAlpha2, Currency, RefundStatus};
use common_utils::{consts, errors::ParsingError, pii, types::MinorUnit};
use domain_types::{
    connector_flow::{Authorize, Capture, RSync, Refund, RepeatPayment, Void},
    connector_types::{
        EventType, MandateReference, PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData,
        PaymentsCaptureData, PaymentsResponseData, PaymentsSyncData, RefundFlowData,
        RefundSyncData, RefundsData, RefundsResponseData, RepeatPaymentData, ResponseId,
    },
    errors,
    payment_method_data::{
        ApplePayPaymentData, GpayTokenizationData, PaymentMethodData, PaymentMethodDataTypes,
        RawCardNumber, WalletData,
    },
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_request_types::SyncRequestType,
    utils::is_payment_failure,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, ExposeOptionInterface, Secret};
use serde::{Deserialize, Serialize};

use crate::{
    connectors::{
        imerchantsolutions::ImerchantsolutionsRouterData, jpmorgan::JpmorganResourceData,
    },
    types::ResponseRouterData,
    utils::{self, is_manual_capture},
};

mod common;
mod psync;
mod refund;
mod rsync;
mod void;

pub use common::*;
pub use psync::*;
pub use refund::*;
pub use rsync::*;
pub use void::*;

pub struct ImerchantsolutionsAuthType {
    pub(super) api_key: Secret<String>,
    pub(super) merchant_id: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImerchantsolutionsErrorResponse {
    pub error: String,
    pub message: Option<String>,
    pub code: Option<String>,
    pub suggestion: Option<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for ImerchantsolutionsAuthType {
    type Error = error_stack::Report<errors::IntegrationError>;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Imerchantsolutions {
                api_key,
                merchant_id,
                ..
            } => {
                let is_platform_key = api_key.clone().expose().starts_with("pk_");
                if is_platform_key {
                    if merchant_id.is_none() {
                        return Err(errors::IntegrationError::FailedToObtainAuthType {
                            context: errors::IntegrationErrorContext {
                                suggested_action: Some("Provide `merchant_id` when using a platform API key (prefix `pk_`).".to_string()),
                                doc_url: Some("https://imerchantsolutions.com/docs/partners#authentication".to_string()),
                                additional_context: Some("Received platform API key (prefix: `pk_`) but `merchant_id` was None.".to_string()),
                            },
                        }
                        .into());
                    } else {
                        return Ok(Self {
                            api_key: api_key.to_owned(),
                            merchant_id: merchant_id.clone(),
                        });
                    }
                }
                Ok(Self {
                    api_key: api_key.to_owned(),
                    merchant_id: None,
                })
            }
            _ => Err(errors::IntegrationError::FailedToObtainAuthType {
                context: errors::IntegrationErrorContext {
                    suggested_action: Some("Provide AuthType as HeaderKey".to_string()),
                    doc_url: Some("https://imerchantsolutions.com/docs#authentication".to_string()),
                    additional_context: Some(
                        "Provided AuthType is incorrect. AuthType should be HeaderKey.".to_string(),
                    ),
                },
            }
            .into()),
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ImerchantsolutionsRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for ImerchantsolutionsPaymentsRequestData<T>
{
    type Error = error_stack::Report<errors::IntegrationError>;
    fn try_from(
        item: ImerchantsolutionsRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let shopper_email = item
            .router_data
            .resource_common_data
            .get_optional_billing_email()
            .or_else(|| item.router_data.request.get_optional_email());

        let shopper_name = Some(ShopperName {
            first_name: item
                .router_data
                .resource_common_data
                .get_optional_billing_first_name(),
            last_name: item
                .router_data
                .resource_common_data
                .get_optional_billing_last_name(),
        });

        let billing = Some(AddressDetails {
            address: item
                .router_data
                .resource_common_data
                .get_optional_billing_line1(),
            city: item
                .router_data
                .resource_common_data
                .get_optional_billing_city(),
            state: item
                .router_data
                .resource_common_data
                .get_optional_billing_state(),
            postal_code: item
                .router_data
                .resource_common_data
                .get_optional_billing_zip(),
            country: item
                .router_data
                .resource_common_data
                .get_optional_billing_country(),
        });

        let delivery_address = Some(AddressDetails {
            address: item
                .router_data
                .resource_common_data
                .get_optional_shipping_line1(),
            city: item
                .router_data
                .resource_common_data
                .get_optional_shipping_city(),
            state: item
                .router_data
                .resource_common_data
                .get_optional_shipping_state(),
            postal_code: item
                .router_data
                .resource_common_data
                .get_optional_shipping_zip(),
            country: item
                .router_data
                .resource_common_data
                .get_optional_shipping_country(),
        });

        let imerchantsolutions_metadata = get_imerchantsolutions_metadata(
            item.router_data.request.metadata.clone().expose_option(),
        )?;

        let capture_delay_hours = get_imerchantsolutions_capture_delay_hours(
            imerchantsolutions_metadata,
            item.router_data.request.is_auto_capture(),
        )?;

        let shopper_reference = match item.router_data.request.get_customer_id() {
            Ok(customer_id) => Some(customer_id.get_string_repr().to_string()),
            Err(err) => {
                if item
                    .router_data
                    .request
                    .is_customer_initiated_mandate_payment()
                {
                    return Err(err);
                } else {
                    None
                }
            }
        };

        let store_payment_method = item
            .router_data
            .request
            .is_customer_initiated_mandate_payment();

        let recurring_processing_model = if item.router_data.request.setup_future_usage
            == Some(common_enums::FutureUsage::OffSession)
        {
            Some(RecurringProcessingModel::CardOnFile)
        } else {
            None
        };

        match &item.router_data.request.payment_method_data {
            PaymentMethodData::Card(ref card_data) => {
                let card = Some(CardDetails {
                    number: card_data.card_number.clone(),
                    cvv: card_data.card_cvc.clone(),
                    expiry_month: card_data.get_card_expiry_month_2_digit()?,
                    expiry_year: card_data.get_expiry_year_4_digit(),
                    holder: card_data.get_optional_cardholder_name(),
                });
                Ok(Self {
                    amount: item.router_data.request.money.amount(),
                    currency: item.router_data.request.currency,
                    reference: item
                        .router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                    card,
                    shopper_email,
                    shopper_name,
                    telephone_number: item
                        .router_data
                        .resource_common_data
                        .get_optional_billing_phone_number(),
                    billing,
                    delivery_address,
                    manual_capture: is_manual_capture(item.router_data.request.capture_method),
                    capture_delay_hours,
                    shopper_reference,
                    store_payment_method,
                    shopper_interaction: None,
                    stored_payment_method_id: None,
                    recurring_processing_model,
                    scheme_transaction_id: None,
                    wallet_token: None,
                })
            }
            PaymentMethodData::Wallet(wallet_data) => match wallet_data {
                WalletData::GooglePay(google_pay_wallet_data) => {
                    let wallet_token = match &google_pay_wallet_data.tokenization_data {
                        GpayTokenizationData::Decrypted(google_pay_decrypt_data) => {
                            let expiry_month = google_pay_decrypt_data
                                .get_expiry_month()
                                .change_context(errors::IntegrationError::InvalidDataFormat {
                                    field_name: "expiry_month",
                                    context: errors::IntegrationErrorContext {
                                        suggested_action: Some("Verify that the Google Pay token contains a valid card expiry month before processing the payment.".to_string()),
                                        doc_url: Some("https://imerchantsolutions.com/docs/partners#wallet-tokens".to_string()),
                                        additional_context: Some("Failed while extracting expiry_month from Google Pay decrypted payment data.".to_string()),
                                    },
                                })?;

                            let expiry_year = google_pay_decrypt_data
                                .get_four_digit_expiry_year()
                                .change_context(errors::IntegrationError::InvalidDataFormat {
                                    field_name: "expiry_year",
                                    context: errors::IntegrationErrorContext {
                                        suggested_action: Some("Ensure the expiry year is provided in YY or YYYY format.".to_string()),
                                        doc_url: Some("https://imerchantsolutions.com/docs/partners#wallet-tokens".to_string()),
                                        additional_context: Some("Google Pay decrypted card data contained an invalid expiry_year value.".to_string()),
                                    },
                                })?;

                            let (nonce, eci) = match (
                                google_pay_decrypt_data.cryptogram.clone(),
                                google_pay_decrypt_data.eci_indicator.clone(),
                            ) {
                                (Some(cryptogram), Some(eci)) => (Some(cryptogram), Some(eci)),
                                _ => (None, None),
                            };

                            Ok(Some(WalletToken {
                                wallet_type: WalletType::Googlepay,
                                number: google_pay_decrypt_data
                                    .application_primary_account_number
                                    .clone(),
                                expiry_month,
                                expiry_year,
                                nonce,
                                eci,
                            }))
                        }
                        GpayTokenizationData::Encrypted(_) => {
                            Err(errors::IntegrationError::MissingRequiredField {
                                field_name: "google_pay_decrypted_data",
                                context: errors::IntegrationErrorContext {
                                    suggested_action: Some("Ensure that the decrypted Google Pay payment data is provided in the payment request.".to_string()),
                                    doc_url: Some("https://imerchantsolutions.com/docs/partners#wallet-tokens".to_string()),
                                    additional_context: Some("Missing 'google_pay_decrypted_data' in the request. Decrypted Google Pay card and authentication details are required for payment processing.".to_string()),
                                },
                            })
                        }
                    }?;
                    Ok(Self {
                        amount: item.router_data.request.money.amount(),
                        currency: item.router_data.request.currency,
                        reference: item
                            .router_data
                            .resource_common_data
                            .connector_request_reference_id
                            .clone(),
                        card: None,
                        shopper_email,
                        shopper_name,
                        telephone_number: item
                            .router_data
                            .resource_common_data
                            .get_optional_billing_phone_number(),
                        billing,
                        delivery_address,
                        manual_capture: is_manual_capture(item.router_data.request.capture_method),
                        capture_delay_hours,
                        shopper_reference,
                        store_payment_method,
                        shopper_interaction: None,
                        stored_payment_method_id: None,
                        recurring_processing_model,
                        scheme_transaction_id: None,
                        wallet_token,
                    })
                }
                WalletData::ApplePay(apple_pay_wallet_data) => {
                    let wallet_token = match &apple_pay_wallet_data.payment_data {
                        ApplePayPaymentData::Decrypted(decrypt_data) => {
                            let expiry_month = decrypt_data.get_expiry_month();
                            let expiry_year = decrypt_data.get_four_digit_expiry_year();

                            Ok(Some(WalletToken {
                                wallet_type: WalletType::Applepay,
                                number: decrypt_data.application_primary_account_number.clone(),
                                expiry_month,
                                expiry_year,
                                nonce: Some(decrypt_data.payment_data.online_payment_cryptogram.clone()),
                                eci: decrypt_data.payment_data.eci_indicator.clone(),
                            }))
                        }
                        ApplePayPaymentData::Encrypted(_) => {
                            Err(errors::IntegrationError::MissingRequiredField {
                                field_name: "apple_pay_decrypted_data",
                                context: errors::IntegrationErrorContext {
                                    suggested_action: Some("Ensure that the decrypted Apple Pay payment data is provided in the payment request.".to_string()),
                                    doc_url: Some("https://imerchantsolutions.com/docs/partners#wallet-tokens".to_string()),
                                    additional_context: Some("Missing 'apple_pay_decrypted_data' in the request. Decrypted Apple Pay card and authentication details are required for payment processing.".to_string()),
                                },
                            })
                        }
                    }?;
                    Ok(Self {
                        amount: item.router_data.request.money.amount(),
                        currency: item.router_data.request.currency,
                        reference: item
                            .router_data
                            .resource_common_data
                            .connector_request_reference_id
                            .clone(),
                        card: None,
                        shopper_email,
                        shopper_name,
                        telephone_number: item
                            .router_data
                            .resource_common_data
                            .get_optional_billing_phone_number(),
                        billing,
                        delivery_address,
                        manual_capture: is_manual_capture(item.router_data.request.capture_method),
                        capture_delay_hours,
                        shopper_reference,
                        store_payment_method,
                        shopper_interaction: None,
                        stored_payment_method_id: None,
                        recurring_processing_model,
                        scheme_transaction_id: None,
                        wallet_token,
                    })
                }
                WalletData::AliPayRedirect(_)
                | WalletData::AliPayHkRedirect(_)
            | WalletData::AliPayHkQr(_)
                | WalletData::DanaRedirect {} | WalletData::GrabpayRedirect {}
                | WalletData::LinePayRedirect {}
                | WalletData::GcashRedirect(_)
                | WalletData::GoPayRedirect(_)
                | WalletData::KakaoPayRedirect(_)
                | WalletData::MbWayRedirect(_)
                | WalletData::MobilePayRedirect(_)
                | WalletData::MomoRedirect(_)
                | WalletData::TouchNGoRedirect(_)
                | WalletData::WeChatPayRedirect(_)
                | WalletData::TwintRedirect {}
                | WalletData::VippsRedirect {}
                | WalletData::SwishQr(_)
                | WalletData::PaypalRedirect(_)
                | WalletData::AmazonPayRedirect(_)
                | WalletData::Paze(_)
                | WalletData::RevolutPay(_)
                | WalletData::SamsungPay(_)
                | WalletData::AliPayQr(_)
                | WalletData::ApplePayRedirect(_)
                | WalletData::ApplePayThirdPartySdk(_)
                | WalletData::GooglePayRedirect(_)
                | WalletData::GooglePayThirdPartySdk(_)
                | WalletData::PaypalSdk(_)
                | WalletData::WeChatPayQr(_)
                | WalletData::CashappQr(_)
                | WalletData::Mifinity(_)
                | WalletData::BluecodeRedirect {}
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
                | WalletData::QwikcilverWalletDirect(_)
                | WalletData::Skrill(_)
                | WalletData::Neteller(_)
                | WalletData::PaypayRedirect(_)
                | WalletData::NaverpayRedirect(_)
                | WalletData::TruemoneyWalletRedirect(_) | WalletData::TruemoneyWalletQr(_)
                | WalletData::RabbitLinePayRedirect(_) | WalletData::RabbitLinePayQr(_)
                | WalletData::PaymayaRedirect(_)
                | WalletData::AliPayPlusRedirect {}
                | WalletData::BoostRedirect {}
                | WalletData::PayhereRedirect {} => {
                    Err(errors::IntegrationError::NotImplemented(
                        utils::get_unimplemented_payment_method_error_message("Imerchantsolutions"),
                        errors::IntegrationErrorContext {
                            suggested_action: Some("Use a payment method supported by the Imerchantsolutions connector or choose a different connector that supports the requested wallet.".to_string()),
                            doc_url: None,
                            additional_context: Some("The requested wallet payment method is not currently supported by the Imerchantsolutions connector implementation.".to_string()),
                        }
                    )
                    .into())
                }
            },
            PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::BankRedirect(_)
            | PaymentMethodData::BankTransfer(_)
            | PaymentMethodData::BankDebit(_)
            | PaymentMethodData::GiftCard(_)
            | PaymentMethodData::Voucher(_)
            | PaymentMethodData::PayLater(_)
            | PaymentMethodData::Crypto(_)
            | PaymentMethodData::MandatePayment
            | PaymentMethodData::Reward
            | PaymentMethodData::RealTimePayment(_)
            | PaymentMethodData::Upi(_)
            | PaymentMethodData::OpenBanking(_)
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
            | PaymentMethodData::NetworkToken(_)
            | PaymentMethodData::CardWithNoCvc(_)
            | PaymentMethodData::MobilePayment(_)
            | PaymentMethodData::PaymentMethodToken(_)
            | PaymentMethodData::WalletProxy(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_) => {
                Err(errors::IntegrationError::NotImplemented(
                    utils::get_unimplemented_payment_method_error_message("Imerchantsolutions"),
                    errors::IntegrationErrorContext {
                        suggested_action: Some("Use a payment method supported by the Imerchantsolutions connector or choose a different connector that supports the requested payment method.".to_string()),
                        doc_url: None,
                        additional_context: Some("The requested payment method is not currently supported by the Imerchantsolutions connector implementation.".to_string()),
                    }
                ))?
            }
        }
    }
}

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ResponseRouterData<
            ImerchantsolutionsPaymentsResponseData,
            ImerchantsolutionsRouterData<Self, T>,
        >,
    > for RouterDataV2<F, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;
    fn try_from(
        item: ResponseRouterData<
            ImerchantsolutionsPaymentsResponseData,
            ImerchantsolutionsRouterData<Self, T>,
        >,
    ) -> Result<Self, Self::Error> {
        let connector = item.router_data.connector;
        let item = ResponseRouterData {
            response: item.response,
            router_data: item.router_data.router_data,
            http_code: item.http_code,
        };
        let status = item.response.status.clone().into();

        if is_payment_failure(status) {
            let error_response = ErrorResponse {
                code: consts::NO_ERROR_CODE.to_string(),
                message: consts::NO_ERROR_MESSAGE.to_string(),
                reason: None,
                status_code: item.http_code,
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: Some(item.response.psp_reference),
                network_advice_code: None,
                network_decline_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            };

            Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    ..item.router_data.resource_common_data
                },
                response: Err(error_response),
                ..item.router_data
            })
        } else {
            let additional_data = item.response.additional_data.as_ref();

            let connector_mandate_id = additional_data
                .and_then(|data| data.stored_payment_method_id.clone())
                .or(item.response.stored_payment_method_id);

            let connector_mandate_request_reference_id = additional_data.and_then(|data| {
                data.recurring_detail_reference
                    .as_ref()
                    .map(|id| id.clone().expose())
            });

            let mandate_reference = connector_mandate_id
                .map(|mandate_id| MandateReference {
                    connector_mandate_id: Some(mandate_id),
                    payment_method_id: None,
                    connector_mandate_request_reference_id: connector_mandate_request_reference_id
                        .map(Into::into),
                    mandate_metadata: None,
                })
                .unwrap_or(MandateReference {
                    connector_mandate_id: None,
                    payment_method_id: None,
                    connector_mandate_request_reference_id: None,
                    mandate_metadata: None,
                });
            Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    capturable_money: Some(utils::response_amount_to_money(
                        &connector,
                        item.response.amount.value,
                        item.router_data.request.currency,
                        item.http_code,
                        domain_types::connector_types::ConnectorEnum::Imerchantsolutions,
                    )?),
                    ..item.router_data.resource_common_data
                },
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(
                        item.response.psp_reference.clone(),
                    ),
                    redirection_data: None,
                    mandate_reference: Some(Box::new(mandate_reference)),
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: Some(item.response.payment_id.clone()),
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: None,
                }),
                ..item.router_data
            })
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ImerchantsolutionsRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for ImerchantsolutionsPaymentsRequestData<T>
{
    type Error = error_stack::Report<errors::IntegrationError>;
    fn try_from(
        item: ImerchantsolutionsRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let amount = item.router_data.request.money.amount();
        let currency = item.router_data.request.currency;
        let reference = item
            .router_data
            .resource_common_data
            .connector_request_reference_id();
        let shopper_email = item
            .router_data
            .resource_common_data
            .get_optional_billing_email()
            .or_else(|| item.router_data.request.get_optional_email());
        let shopper_name = Some(ShopperName {
            first_name: item
                .router_data
                .resource_common_data
                .get_optional_billing_first_name(),
            last_name: item
                .router_data
                .resource_common_data
                .get_optional_billing_last_name(),
        });
        let telephone_number = item
            .router_data
            .resource_common_data
            .get_optional_billing_phone_number();
        let billing = Some(AddressDetails {
            address: item
                .router_data
                .resource_common_data
                .get_optional_billing_line1(),
            city: item
                .router_data
                .resource_common_data
                .get_optional_billing_city(),
            state: item
                .router_data
                .resource_common_data
                .get_optional_billing_state(),
            postal_code: item
                .router_data
                .resource_common_data
                .get_optional_billing_zip(),
            country: item
                .router_data
                .resource_common_data
                .get_optional_billing_country(),
        });
        let delivery_address = Some(AddressDetails {
            address: item
                .router_data
                .resource_common_data
                .get_optional_shipping_line1(),
            city: item
                .router_data
                .resource_common_data
                .get_optional_shipping_city(),
            state: item
                .router_data
                .resource_common_data
                .get_optional_shipping_state(),
            postal_code: item
                .router_data
                .resource_common_data
                .get_optional_shipping_zip(),
            country: item
                .router_data
                .resource_common_data
                .get_optional_shipping_country(),
        });
        let imerchantsolutions_metadata = get_imerchantsolutions_metadata(
            item.router_data.request.metadata.clone().expose_option(),
        )?;
        let capture_delay_hours = get_imerchantsolutions_capture_delay_hours(
            imerchantsolutions_metadata,
            item.router_data.request.is_auto_capture(),
        )?;
        let shopper_reference = {
            let customer_id = item.router_data.resource_common_data.get_customer_id()?;
            Some(customer_id.get_string_repr().to_string())
        };
        let stored_payment_method_id =
            item.router_data
                .request
                .connector_mandate_id()
                .ok_or_else(|| {
                    errors::IntegrationError::MissingRequiredField {
                    field_name: "connector_mandate_id",
                    context: errors::IntegrationErrorContext {
                        suggested_action: Some(
                            "Pass a valid `connector_mandate_id` for recurring or mandate payments."
                                .to_string(),
                        ),
                        doc_url: Some(
                            "https://imerchantsolutions.com/docs/api#post--payments"
                                .to_string(),
                        ),
                        additional_context: Some(
                            "Expected connector mandate ID not found".to_string(),
                        ),
                    },
                }
                })?;
        Ok(Self {
            amount,
            currency,
            reference,
            card: None,
            shopper_email,
            shopper_name,
            telephone_number,
            billing,
            delivery_address,
            manual_capture: is_manual_capture(item.router_data.request.capture_method),
            capture_delay_hours,
            shopper_reference,
            store_payment_method: false,
            shopper_interaction: Some(ShopperInteraction::ContinuedAuthentication),
            stored_payment_method_id: Some(Secret::new(stored_payment_method_id)),
            recurring_processing_model: Some(RecurringProcessingModel::UnscheduledCardOnFile),
            scheme_transaction_id: None,
            wallet_token: None,
        })
    }
}

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ResponseRouterData<
            ImerchantsolutionsPaymentsResponseData,
            ImerchantsolutionsRouterData<Self, T>,
        >,
    > for RouterDataV2<F, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;
    fn try_from(
        item: ResponseRouterData<
            ImerchantsolutionsPaymentsResponseData,
            ImerchantsolutionsRouterData<Self, T>,
        >,
    ) -> Result<Self, Self::Error> {
        let connector = item.router_data.connector;
        let item = ResponseRouterData {
            response: item.response,
            router_data: item.router_data.router_data,
            http_code: item.http_code,
        };
        let status = item.response.status.clone().into();

        if is_payment_failure(status) {
            let error_response = ErrorResponse {
                code: consts::NO_ERROR_CODE.to_string(),
                message: consts::NO_ERROR_MESSAGE.to_string(),
                reason: None,
                status_code: item.http_code,
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: Some(item.response.psp_reference),
                network_advice_code: None,
                network_decline_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            };

            Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    ..item.router_data.resource_common_data
                },
                response: Err(error_response),
                ..item.router_data
            })
        } else {
            Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    capturable_money: Some(utils::response_amount_to_money(
                        &connector,
                        item.response.amount.value,
                        item.router_data.request.currency,
                        item.http_code,
                        domain_types::connector_types::ConnectorEnum::Imerchantsolutions,
                    )?),
                    ..item.router_data.resource_common_data
                },
                response: Ok(PaymentsResponseData::TransactionResponse {
                    resource_id: ResponseId::ConnectorTransactionId(
                        item.response.psp_reference.clone(),
                    ),
                    redirection_data: None,
                    mandate_reference: None,
                    connector_metadata: None,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: Some(item.response.payment_id.clone()),
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: None,
                }),
                ..item.router_data
            })
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImerchantsolutionsCaptureRequestData {
    psp_reference: String,
    amount: MinorUnit,
    currency: Currency,
    #[serde(rename = "final")]
    final_capture: bool,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ImerchantsolutionsRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for ImerchantsolutionsCaptureRequestData
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: ImerchantsolutionsRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let psp_reference = item
            .router_data
            .request
            .connector_transaction_id
            .get_connector_transaction_id()
            .change_context(errors::IntegrationError::MissingConnectorTransactionID {
                context: errors::IntegrationErrorContext {
                    suggested_action: None,
                    doc_url: Some(
                        "https://imerchantsolutions.com/docs/api#post--payments-capture"
                            .to_string(),
                    ),
                    additional_context: Some(
                        "Expected connector transaction ID not found".to_string(),
                    ),
                },
            })?;

        let final_capture = matches!(
            item.router_data.request.capture_method.unwrap_or_default(),
            CaptureMethod::Manual
        );

        Ok(Self {
            psp_reference,
            amount: item.router_data.request.capture_money.amount(),
            currency: item.router_data.request.currency,
            final_capture,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImerchantsolutionsCaptureResponseData {
    success: bool,
    psp_reference: String,
    original_reference: String,
    captured_amount: Option<MinorUnit>,
    total_captured: Option<MinorUnit>,
    currency: Currency,
    status: ImerchantsolutionsCaptureStatus,
    capture_closed: Option<bool>,
    final_capture: Option<bool>,
    remainder_released: Option<RemainderReleased>,
    message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum ImerchantsolutionsCaptureStatus {
    Received,
    PartiallyCaptured,
    Captured,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum RemainderReleased {
    Attempted,
    Mock,
    Skipped,
}

impl TryFrom<ResponseRouterData<ImerchantsolutionsCaptureResponseData, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<ImerchantsolutionsCaptureResponseData, Self>,
    ) -> Result<Self, Self::Error> {
        let status = item.response.status.into();

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(
                    item.response.original_reference.clone(),
                ),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(item.response.psp_reference.clone()),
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

pub trait ForeignTryFrom<F>: Sized {
    type Error;

    fn foreign_try_from(from: F) -> Result<Self, Self::Error>;
}

impl From<ImerchantsolutionsCaptureStatus> for AttemptStatus {
    fn from(capture_status: ImerchantsolutionsCaptureStatus) -> Self {
        match capture_status {
            ImerchantsolutionsCaptureStatus::Received => Self::CaptureInitiated,

            ImerchantsolutionsCaptureStatus::PartiallyCaptured => Self::PartialCharged,

            ImerchantsolutionsCaptureStatus::Captured => Self::Charged,
        }
    }
}

impl
    ForeignTryFrom<(
        ImerchantsolutionsWebhookEventType,
        ImerchantsolutionsWebhookStatus,
    )> for EventType
{
    type Error = error_stack::Report<errors::WebhookError>;

    fn foreign_try_from(
        (event_type, status): (
            ImerchantsolutionsWebhookEventType,
            ImerchantsolutionsWebhookStatus,
        ),
    ) -> Result<Self, Self::Error> {
        match event_type {
            ImerchantsolutionsWebhookEventType::PaymentCompleted => match status {
                ImerchantsolutionsWebhookStatus::Authorized => {
                    Ok(Self::PaymentIntentAuthorizationSuccess)
                }
                ImerchantsolutionsWebhookStatus::PartiallyCaptured => {
                    Ok(Self::PaymentIntentPartiallyFunded)
                }
                ImerchantsolutionsWebhookStatus::Captured => Ok(Self::PaymentIntentCaptureSuccess),
                ImerchantsolutionsWebhookStatus::Cancelled
                | ImerchantsolutionsWebhookStatus::Failed
                | ImerchantsolutionsWebhookStatus::Refused
                | ImerchantsolutionsWebhookStatus::PartiallyRefunded
                | ImerchantsolutionsWebhookStatus::Refunded => {
                    Err(errors::WebhookError::WebhookBodyDecodingFailed.into())
                }
            },
            ImerchantsolutionsWebhookEventType::PaymentCancelled => {
                Ok(Self::PaymentIntentCancelled)
            }
            ImerchantsolutionsWebhookEventType::PaymentFailed => Ok(Self::PaymentIntentFailure),
            ImerchantsolutionsWebhookEventType::PaymentRefunded => Ok(Self::RefundSuccess),
        }
    }
}
