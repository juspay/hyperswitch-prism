use std::collections::HashMap;

use cards::CardNumber;
use common_utils::{
    ext_traits::OptionExt,
    pii,
    request::Method,
    types::{MinorUnit, StringMinorUnit},
};
use domain_types::{
    connector_flow::{
        self, Authorize, IncrementalAuthorization, PSync, RSync, RepeatPayment, SetupMandate, Void,
    },
    connector_types::{
        EventType, MandateReference, MandateReferenceId, PaymentFlowData, PaymentVoidData,
        PaymentsAuthorizeData, PaymentsCaptureData, PaymentsIncrementalAuthorizationData,
        PaymentsResponseData, PaymentsSyncData, RefundFlowData, RefundSyncData,
        RefundWebhookDetailsResponse, RefundsData, RefundsResponseData, RepeatPaymentData,
        ResponseId, SetupMandateRequestData, WebhookDetailsResponse,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext, WebhookError},
    payment_method_data::{
        ApplePayPaymentData, BankDebitData, GpayTokenizationData, PaymentMethodData,
        PaymentMethodDataTypes, RawCardNumber, WalletData as WalletDataPaymentMethod,
    },
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_response_types::RedirectForm,
    utils::{self, ForeignTryFrom},
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, Secret};
use serde::{Deserialize, Serialize};
use strum::Display;

use crate::{
    connectors::novalnet::{Novalnet, NovalnetRouterData},
    types::ResponseRouterData,
};

mod common;
mod psync;
mod refund;
mod rsync;
mod void;
mod webhooks;

pub use common::*;
pub use psync::*;
pub use refund::*;
pub use rsync::*;
pub use void::*;
pub use webhooks::*;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        NovalnetRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for NovalnetPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: NovalnetRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        // Novalnet runs 3DS itself (transaction.enforce_3d -> result.redirect_url) and documents
        // no field for merchant-performed authentication results (CAVV/ECI/DS transaction id).
        // Silently dropping them would re-run 3DS or charge without liability shift, so external
        // 3DS data is refused for every payment-method arm before the request is built.
        if item.router_data.request.authentication_data.is_some() {
            return Err(IntegrationError::NotSupported {
                message: "external 3DS authentication data".to_string(),
                connector: "Novalnet",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Omit authentication_data; Novalnet authenticates the shopper itself \
                         when auth_type is THREE_DS (transaction.enforce_3d)"
                            .to_string(),
                    ),
                    doc_url: Some(NOVALNET_API_DOC_URL.to_string()),
                    additional_context: Some(
                        "Novalnet has no request field for externally performed 3DS results \
                         (cavv, eci, ds_trans_id)"
                            .to_string(),
                    ),
                },
            }
            .into());
        }

        let auth = NovalnetAuthType::try_from(&item.router_data.connector_config)?;

        let merchant = NovalnetPaymentsRequestMerchant {
            signature: auth.product_activation_key,
            tariff: auth.tariff_id,
        };

        let enforce_3d = match item.router_data.resource_common_data.auth_type {
            common_enums::AuthenticationType::ThreeDs => Some(1),
            common_enums::AuthenticationType::NoThreeDs => None,
        };
        let test_mode = get_test_mode(item.router_data.resource_common_data.test_mode);

        let billing = NovalnetPaymentsRequestBilling {
            house_no: item
                .router_data
                .resource_common_data
                .get_optional_billing_line1(),
            street: item
                .router_data
                .resource_common_data
                .get_optional_billing_line2(),
            city: item
                .router_data
                .resource_common_data
                .get_optional_billing_city(),
            zip: item
                .router_data
                .resource_common_data
                .get_optional_billing_zip(),
            country_code: item
                .router_data
                .resource_common_data
                .get_optional_billing_country(),
        };

        let customer = NovalnetPaymentsRequestCustomer {
            first_name: item
                .router_data
                .resource_common_data
                .get_optional_billing_first_name(),
            last_name: item
                .router_data
                .resource_common_data
                .get_optional_billing_last_name(),
            email: item
                .router_data
                .resource_common_data
                .get_billing_email()
                .or(item.router_data.request.get_email())?,
            mobile: item
                .router_data
                .resource_common_data
                .get_optional_billing_phone_number(),
            billing: Some(billing),
            shipping: get_novalnet_shipping(&item.router_data.resource_common_data),
            // no_nc is used to indicate if minimal customer data is passed or not
            no_nc: MINIMAL_CUSTOMER_DATA_PASSED,
            // DOB should be populated in case of SepaGuaranteedBankDebit payments
            birth_date: None,
        };

        let lang = item
            .router_data
            .request
            .get_optional_language_from_browser_info()
            .unwrap_or(DEFAULT_LOCALE.to_string().to_string());
        let custom = NovalnetCustom { lang };
        let hook_url = item.router_data.request.get_webhook_url()?;
        let return_url = item.router_data.request.get_router_return_url()?;
        let create_token = if item.router_data.request.is_mandate_payment() {
            Some(CREATE_TOKEN_REQUIRED)
        } else {
            None
        };

        let amount = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;

        // Novalnet offers automatic (/v2/payment) and a single manual (/v2/authorize) capture
        // only, so multiple partial captures and scheduled captures are refused for every arm.
        validate_novalnet_capture_method(item.router_data.request.capture_method, "")?;

        match item.router_data.request.payment_method_data {
            PaymentMethodData::Card(ref req_card) => {
                let novalnet_card = NovalNetPaymentData::Card(NovalnetCard {
                    card_number: req_card.card_number.clone(),
                    card_expiry_month: req_card.card_exp_month.clone(),
                    card_expiry_year: req_card.card_exp_year.clone(),
                    card_cvc: req_card.card_cvc.clone(),
                    card_holder: item
                        .router_data
                        .resource_common_data
                        .get_billing_full_name()?,
                });

                let transaction = NovalnetPaymentsRequestTransaction {
                    test_mode,
                    payment_type: NovalNetPaymentTypes::CREDITCARD,
                    amount: NovalNetAmount::StringMinor(amount.clone()),
                    currency: item.router_data.request.currency,
                    order_no: item
                        .router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                    hook_url: Some(hook_url),
                    return_url: Some(return_url.clone()),
                    error_return_url: Some(return_url.clone()),
                    payment_data: Some(novalnet_card),
                    enforce_3d,
                    create_token,
                };

                Ok(Self {
                    merchant,
                    transaction,
                    customer,
                    custom,
                })
            }
            PaymentMethodData::Wallet(ref wallet_data) => match wallet_data {
                WalletDataPaymentMethod::GooglePay(ref req_wallet) => {
                    // Novalnet documents no transaction.payment_data field for a decrypted
                    // Google Pay DPAN/cryptogram, so decrypted data is refused before any call.
                    let encrypted_token = get_novalnet_gpay_encrypted_token(
                        &req_wallet.tokenization_data,
                        "Authorize",
                    )?;
                    let novalnet_google_pay: NovalNetPaymentData<T> =
                        NovalNetPaymentData::GooglePay(NovalnetGooglePay {
                            wallet_data: Secret::new(encrypted_token),
                        });

                    let transaction = NovalnetPaymentsRequestTransaction {
                        test_mode,
                        payment_type: NovalNetPaymentTypes::GOOGLEPAY,
                        amount: NovalNetAmount::StringMinor(amount.clone()),
                        currency: item.router_data.request.currency,
                        order_no: item
                            .router_data
                            .resource_common_data
                            .connector_request_reference_id
                            .clone(),
                        hook_url: Some(hook_url),
                        return_url: None,
                        error_return_url: None,
                        payment_data: Some(novalnet_google_pay),
                        enforce_3d,
                        create_token,
                    };

                    Ok(Self {
                        merchant,
                        transaction,
                        customer,
                        custom,
                    })
                }
                WalletDataPaymentMethod::ApplePay(payment_method_data) => {
                    // Novalnet documents no transaction.payment_data field for a decrypted
                    // Apple Pay DPAN/cryptogram, so decrypted data is refused before any call.
                    reject_novalnet_decrypted_apple_pay(
                        &payment_method_data.payment_data,
                        "Authorize",
                    )?;
                    let transaction = NovalnetPaymentsRequestTransaction {
                        test_mode,
                        payment_type: NovalNetPaymentTypes::APPLEPAY,
                        amount: NovalNetAmount::StringMinor(amount.clone()),
                        currency: item.router_data.request.currency,
                        order_no: item
                            .router_data
                            .resource_common_data
                            .connector_request_reference_id
                            .clone(),
                        hook_url: Some(hook_url),
                        return_url: None,
                        error_return_url: None,
                        payment_data: Some(NovalNetPaymentData::ApplePay(NovalnetApplePay {
                            wallet_data: payment_method_data.get_applepay_decoded_payment_data()?,
                        })),
                        enforce_3d: None,
                        create_token,
                    };

                    Ok(Self {
                        merchant,
                        transaction,
                        customer,
                        custom,
                    })
                }
                WalletDataPaymentMethod::PaypalRedirect(_) => {
                    let transaction = NovalnetPaymentsRequestTransaction {
                        test_mode,
                        payment_type: NovalNetPaymentTypes::PAYPAL,
                        amount: NovalNetAmount::StringMinor(amount.clone()),
                        currency: item.router_data.request.currency,
                        order_no: item
                            .router_data
                            .resource_common_data
                            .connector_request_reference_id
                            .clone(),
                        hook_url: Some(hook_url),
                        return_url: Some(return_url.clone()),
                        error_return_url: Some(return_url.clone()),
                        payment_data: None,
                        enforce_3d: None,
                        create_token,
                    };
                    Ok(Self {
                        merchant,
                        transaction,
                        customer,
                        custom,
                    })
                }
                WalletDataPaymentMethod::AliPayQr(_)
                | WalletDataPaymentMethod::BluecodeRedirect {}
                | WalletDataPaymentMethod::AliPayRedirect(_)
                | WalletDataPaymentMethod::AliPayHkRedirect(_)
                | WalletDataPaymentMethod::AliPayHkQr(_)
                | WalletDataPaymentMethod::AmazonPayRedirect(_)
                | WalletDataPaymentMethod::MomoRedirect(_)
                | WalletDataPaymentMethod::KakaoPayRedirect(_)
                | WalletDataPaymentMethod::GoPayRedirect(_)
                | WalletDataPaymentMethod::GcashRedirect(_)
                | WalletDataPaymentMethod::ApplePayRedirect(_)
                | WalletDataPaymentMethod::ApplePayThirdPartySdk(_)
                | WalletDataPaymentMethod::DanaRedirect {}
                | WalletDataPaymentMethod::LinePayRedirect {}
                | WalletDataPaymentMethod::GrabpayRedirect {}
                | WalletDataPaymentMethod::GooglePayRedirect(_)
                | WalletDataPaymentMethod::GooglePayThirdPartySdk(_)
                | WalletDataPaymentMethod::MbWayRedirect(_)
                | WalletDataPaymentMethod::MobilePayRedirect(_)
                | WalletDataPaymentMethod::RevolutPay(_)
                | WalletDataPaymentMethod::PaypalSdk(_)
                | WalletDataPaymentMethod::Paze(_)
                | WalletDataPaymentMethod::SamsungPay(_)
                | WalletDataPaymentMethod::TwintRedirect {}
                | WalletDataPaymentMethod::VippsRedirect {}
                | WalletDataPaymentMethod::TouchNGoRedirect(_)
                | WalletDataPaymentMethod::WeChatPayRedirect(_)
                | WalletDataPaymentMethod::CashappQr(_)
                | WalletDataPaymentMethod::SwishQr(_)
                | WalletDataPaymentMethod::WeChatPayQr(_)
                | WalletDataPaymentMethod::Mifinity(_)
                | WalletDataPaymentMethod::MbWay(_)
                | WalletDataPaymentMethod::Satispay(_)
                | WalletDataPaymentMethod::SatispayIntent(_)
                | WalletDataPaymentMethod::SatispayQr(_)
                | WalletDataPaymentMethod::Wero(_)
                | WalletDataPaymentMethod::LazyPayRedirect(_)
                | WalletDataPaymentMethod::PhonePeRedirect(_)
                | WalletDataPaymentMethod::BillDeskRedirect(_)
                | WalletDataPaymentMethod::CashfreeRedirect(_)
                | WalletDataPaymentMethod::PayURedirect(_)
                | WalletDataPaymentMethod::EaseBuzzRedirect(_)
                | WalletDataPaymentMethod::PaymayaRedirect(_)
                | WalletDataPaymentMethod::AliPayPlusRedirect {}
                | WalletDataPaymentMethod::BoostRedirect {}
                | WalletDataPaymentMethod::PayhereRedirect {}
                | WalletDataPaymentMethod::QwikcilverWalletDirect(_)
                | WalletDataPaymentMethod::Skrill(_)
                | WalletDataPaymentMethod::Neteller(_)
                | WalletDataPaymentMethod::PaypayRedirect(_)
                | WalletDataPaymentMethod::NaverpayRedirect(_)
                | WalletDataPaymentMethod::TruemoneyWalletRedirect(_)
                | WalletDataPaymentMethod::TruemoneyWalletQr(_)
                | WalletDataPaymentMethod::RabbitLinePayRedirect(_)
                | WalletDataPaymentMethod::RabbitLinePayQr(_) => {
                    Err(IntegrationError::NotImplemented(
                        utils::get_unimplemented_payment_method_error_message("novalnet"),
                        Default::default(),
                    )
                    .into())
                }
            },
            PaymentMethodData::BankDebit(ref bank_debit_data) => {
                let payment_type = NovalNetPaymentTypes::try_from(
                    &item.router_data.request.payment_method_type.ok_or(
                        IntegrationError::MissingPaymentMethodType {
                            context: Default::default(),
                        },
                    )?,
                )?;

                let transaction = match bank_debit_data {
                    BankDebitData::SepaBankDebit {
                        iban,
                        bank_account_holder_name,
                    } => {
                        let account_holder = match bank_account_holder_name {
                            Some(name) => name.clone(),
                            None => item
                                .router_data
                                .resource_common_data
                                .get_billing_full_name()?,
                        };
                        NovalnetPaymentsRequestTransaction {
                            test_mode,
                            payment_type,
                            amount: NovalNetAmount::StringMinor(amount.clone()),
                            currency: item.router_data.request.currency,
                            order_no: item
                                .router_data
                                .resource_common_data
                                .connector_request_reference_id
                                .clone(),
                            hook_url: Some(hook_url),
                            return_url: Some(return_url.clone()),
                            error_return_url: Some(return_url.clone()),
                            payment_data: Some(NovalNetPaymentData::Sepa(NovalnetSepaDebit {
                                account_holder: account_holder.clone(),
                                iban: iban.clone(),
                            })),
                            enforce_3d,
                            create_token,
                        }
                    }
                    BankDebitData::AchBankDebit {
                        account_number,
                        routing_number,
                        bank_account_holder_name,
                        ..
                    } => {
                        let account_holder = match bank_account_holder_name {
                            Some(name) => name.clone(),
                            None => item
                                .router_data
                                .resource_common_data
                                .get_billing_full_name()?,
                        };
                        NovalnetPaymentsRequestTransaction {
                            test_mode,
                            payment_type,
                            amount: NovalNetAmount::StringMinor(amount.clone()),
                            currency: item.router_data.request.currency,
                            order_no: item
                                .router_data
                                .resource_common_data
                                .connector_request_reference_id
                                .clone(),
                            hook_url: Some(hook_url),
                            return_url: Some(return_url.clone()),
                            error_return_url: Some(return_url.clone()),
                            payment_data: Some(NovalNetPaymentData::Ach(NovalnetAchDebit {
                                account_holder: account_holder.clone(),
                                account_number: account_number.clone(),
                                routing_number: routing_number.clone(),
                            })),
                            enforce_3d,
                            create_token,
                        }
                    }
                    BankDebitData::SepaGuaranteedBankDebit { .. }
                    | BankDebitData::BecsBankDebit { .. }
                    | BankDebitData::EftBankDebit { .. }
                    | BankDebitData::BacsBankDebit { .. } => {
                        return Err(IntegrationError::NotImplemented(
                            utils::get_unimplemented_payment_method_error_message("novalnet"),
                            Default::default(),
                        )
                        .into());
                    }
                };

                Ok(Self {
                    merchant,
                    transaction,
                    customer,
                    custom,
                })
            }
            _ => Err(IntegrationError::NotImplemented(
                utils::get_unimplemented_payment_method_error_message("novalnet"),
                Default::default(),
            )
            .into()),
        }
    }
}

// Specific implementations for Authorize flow
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<NovalnetPaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<NovalnetPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let (status, response) = build_novalnet_payments_response(
            item.response,
            item.http_code,
            item.router_data.resource_common_data.status,
        );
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

// Specific implementations for SetupMandate flow
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<NovalnetPaymentsResponse, Self>>
    for RouterDataV2<
        SetupMandate,
        PaymentFlowData,
        SetupMandateRequestData<T>,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<NovalnetPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let (status, response) = build_novalnet_payments_response(
            item.response,
            item.http_code,
            item.router_data.resource_common_data.status,
        );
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

// Specific implementations for RepeatPayment flow
impl<
        T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize + Serialize,
    > TryFrom<ResponseRouterData<NovalnetPaymentsResponse, Self>>
    for RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<NovalnetPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let (status, response) = build_novalnet_payments_response(
            item.response,
            item.http_code,
            item.router_data.resource_common_data.status,
        );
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

#[derive(Debug, Copy, Serialize, Default, Deserialize, Clone)]
pub enum CaptureType {
    #[default]
    Partial,
    Final,
}

#[derive(Default, Debug, Serialize)]
pub struct Capture {
    #[serde(rename = "type")]
    cap_type: CaptureType,
    reference: String,
}
#[derive(Default, Debug, Serialize)]
pub struct NovalnetTransaction {
    tid: String,
    amount: Option<StringMinorUnit>,
    capture: Capture,
}

#[derive(Default, Debug, Serialize)]
pub struct NovalnetCaptureRequest {
    pub transaction: NovalnetTransaction,
    pub custom: NovalnetCustom,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        NovalnetRouterData<
            RouterDataV2<
                connector_flow::Capture,
                PaymentFlowData,
                PaymentsCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for NovalnetCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: NovalnetRouterData<
            RouterDataV2<
                connector_flow::Capture,
                PaymentFlowData,
                PaymentsCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let capture_type = CaptureType::Final;
        let reference = item
            .router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();
        let capture = Capture {
            cap_type: capture_type,
            reference,
        };

        let amount = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.capture_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;

        let transaction = NovalnetTransaction {
            tid: item
                .router_data
                .request
                .get_connector_transaction_id()
                .change_context(IntegrationError::MissingConnectorTransactionID {
                    context: Default::default(),
                })?,
            capture,
            amount: Some(amount.to_owned()),
        };

        let custom = NovalnetCustom {
            lang: item
                .router_data
                .request
                .get_optional_language_from_browser_info()
                .unwrap_or(DEFAULT_LOCALE.to_string()),
        };
        Ok(Self {
            transaction,
            custom,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NovalnetCaptureResponse {
    pub result: ResultData,
    pub transaction: Option<NovalnetCaptureTransactionData>,
}

impl<F> TryFrom<ResponseRouterData<NovalnetCaptureResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<NovalnetCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let transaction_id = item
            .response
            .transaction
            .as_ref()
            .and_then(|data| data.tid)
            .map(|tid| tid.to_string());

        match item.response.result.status {
            NovalnetAPIStatus::Success => {
                let transaction_status_code = item
                    .response
                    .transaction
                    .as_ref()
                    .and_then(|transaction_data| transaction_data.status_code);
                let transaction_status = item
                    .response
                    .transaction
                    .and_then(|transaction_data| transaction_data.status)
                    // spec: ## Status Mappings (transaction or its status absent -> Pending)
                    .unwrap_or(NovalnetTransactionStatus::Pending);

                let status = match transaction_status {
                    // spec: ## Status Mappings — a SUCCESS envelope can still carry a failed
                    // capture. A rejected capture leaves the authorization intact, so it is
                    // CaptureFailed, not a failed payment.
                    NovalnetTransactionStatus::Failure
                    | NovalnetTransactionStatus::Error
                    | NovalnetTransactionStatus::Deactivated => {
                        return Ok(Self {
                            resource_common_data: PaymentFlowData {
                                status: common_enums::AttemptStatus::CaptureFailed,
                                ..item.router_data.resource_common_data
                            },
                            response: Err(get_transaction_decline_error_response(
                                item.response.result,
                                transaction_status_code,
                                transaction_status,
                                item.http_code,
                                transaction_id,
                                Some(FlowStatus::Payment(
                                    common_enums::AttemptStatus::CaptureFailed,
                                )),
                            )),
                            ..item.router_data
                        });
                    }
                    // spec: ## Status Mappings (CONFIRMED / SUCCESS -> Charged, ON_HOLD ->
                    // Authorized, PENDING -> Pending, PROGRESS -> AuthenticationPending,
                    // unknown -> current status retained)
                    NovalnetTransactionStatus::Confirmed
                    | NovalnetTransactionStatus::Success
                    | NovalnetTransactionStatus::OnHold
                    | NovalnetTransactionStatus::Pending
                    | NovalnetTransactionStatus::Progress
                    | NovalnetTransactionStatus::Unknown => get_novalnet_attempt_status(
                        transaction_status,
                        item.router_data.resource_common_data.status,
                    ),
                };

                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status,
                        ..item.router_data.resource_common_data
                    },
                    response: Ok(PaymentsResponseData::TransactionResponse {
                        resource_id: transaction_id
                            .clone()
                            .map(ResponseId::ConnectorTransactionId)
                            .unwrap_or(ResponseId::NoResponseId),
                        redirection_data: None,
                        mandate_reference: None,
                        connector_metadata: None,
                        network_txn_id: None,
                        network_txn_link_id: None,
                        connector_response_reference_id: transaction_id.clone(),
                        incremental_authorization_allowed: None,
                        status_code: item.http_code,
                        splits: None,
                        payment_account_reference: None,
                    }),
                    ..item.router_data
                })
            }
            // spec: ## HTTP Codes and Errors — result.status FAILURE rejects the capture; the
            // authorization survives, so the attempt is CaptureFailed.
            NovalnetAPIStatus::Failure => Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: common_enums::AttemptStatus::CaptureFailed,
                    ..item.router_data.resource_common_data
                },
                response: Err(get_error_response(
                    item.response.result,
                    item.http_code,
                    transaction_id,
                    Some(FlowStatus::Payment(
                        common_enums::AttemptStatus::CaptureFailed,
                    )),
                )),
                ..item.router_data
            }),
            // An undocumented API status is not a decline: surface the error, keep the status.
            NovalnetAPIStatus::Unknown => Ok(Self {
                response: Err(get_error_response(
                    item.response.result,
                    item.http_code,
                    transaction_id,
                    None,
                )),
                ..item.router_data
            }),
        }
    }
}

//TODO: Fill the struct with respective fields
#[derive(Default, Debug, Serialize, Deserialize)]
pub struct NovalnetErrorResponse {
    pub status_code: u64,
    pub code: String,
    pub message: String,
    pub reason: Option<String>,
}

pub fn is_refund_event(event_code: &WebhookEventType) -> bool {
    matches!(event_code, WebhookEventType::TransactionRefund)
}

pub fn option_to_result<T>(opt: Option<T>) -> Result<T, IntegrationError> {
    opt.ok_or(IntegrationError::NotImplemented(
        "webhook body decoding failed".to_string(),
        Default::default(),
    ))
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        NovalnetRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for NovalnetPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: NovalnetRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, error_stack::Report<IntegrationError>> {
        let auth = NovalnetAuthType::try_from(&item.router_data.connector_config)?;

        let merchant = NovalnetPaymentsRequestMerchant {
            signature: auth.product_activation_key,
            tariff: auth.tariff_id,
        };

        let enforce_3d = match item.router_data.resource_common_data.auth_type {
            common_enums::AuthenticationType::ThreeDs => Some(1),
            common_enums::AuthenticationType::NoThreeDs => None,
        };
        let test_mode = get_test_mode(item.router_data.resource_common_data.test_mode);
        let req_address = item.router_data.resource_common_data.get_optional_billing();

        let billing = NovalnetPaymentsRequestBilling {
            house_no: item
                .router_data
                .resource_common_data
                .get_optional_billing_line1(),
            street: item
                .router_data
                .resource_common_data
                .get_optional_billing_line2(),
            city: item
                .router_data
                .resource_common_data
                .get_optional_billing_city(),
            zip: item
                .router_data
                .resource_common_data
                .get_optional_billing_zip(),
            country_code: item
                .router_data
                .resource_common_data
                .get_optional_billing_country(),
        };

        let email = item
            .router_data
            .resource_common_data
            .get_billing_email()
            .or(item.router_data.request.get_email())?;

        let customer = NovalnetPaymentsRequestCustomer {
            first_name: req_address.and_then(|addr| addr.get_optional_first_name()),
            last_name: req_address.and_then(|addr| addr.get_optional_last_name()),
            email,
            mobile: item
                .router_data
                .resource_common_data
                .get_optional_billing_phone_number(),
            billing: Some(billing),
            shipping: get_novalnet_shipping(&item.router_data.resource_common_data),
            // no_nc is used to indicate if minimal customer data is passed or not
            no_nc: MINIMAL_CUSTOMER_DATA_PASSED,
            // DOB should be populated in case of SepaGuaranteedBankDebit payments
            birth_date: None,
        };

        let lang = item
            .router_data
            .request
            .get_optional_language_from_browser_info()
            .unwrap_or(DEFAULT_LOCALE.to_string().to_string());

        let custom = NovalnetCustom { lang };
        let hook_url = item.router_data.request.get_webhook_url()?;
        let return_url = item.router_data.request.get_router_return_url()?;
        let create_token = Some(CREATE_TOKEN_REQUIRED);

        match item.router_data.request.payment_method_data {
            PaymentMethodData::Card(ref req_card) => {
                let novalnet_card = NovalNetPaymentData::Card(NovalnetCard {
                    card_number: req_card.card_number.clone(),
                    card_expiry_month: req_card.card_exp_month.clone(),
                    card_expiry_year: req_card.card_exp_year.clone(),
                    card_cvc: req_card.card_cvc.clone(),
                    card_holder: item
                        .router_data
                        .resource_common_data
                        .get_billing_address()?
                        .get_full_name()?,
                });

                let transaction = NovalnetPaymentsRequestTransaction {
                    test_mode,
                    payment_type: NovalNetPaymentTypes::CREDITCARD,
                    amount: NovalNetAmount::Int(0),
                    currency: item.router_data.request.currency,
                    order_no: item
                        .router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                    hook_url: Some(hook_url),
                    return_url: Some(return_url.clone()),
                    error_return_url: Some(return_url.clone()),
                    payment_data: Some(novalnet_card),
                    enforce_3d,
                    create_token,
                };

                Ok(Self {
                    merchant,
                    transaction,
                    customer,
                    custom,
                })
            }

            PaymentMethodData::Wallet(ref wallet_data) => match wallet_data {
                WalletDataPaymentMethod::GooglePay(ref req_wallet) => {
                    // Novalnet documents no transaction.payment_data field for a decrypted
                    // Google Pay DPAN/cryptogram, so decrypted data is refused before any call.
                    let encrypted_token = get_novalnet_gpay_encrypted_token(
                        &req_wallet.tokenization_data,
                        "SetupMandate",
                    )?;
                    let novalnet_google_pay: NovalNetPaymentData<T> =
                        NovalNetPaymentData::GooglePay(NovalnetGooglePay {
                            wallet_data: Secret::new(encrypted_token),
                        });

                    let transaction = NovalnetPaymentsRequestTransaction {
                        test_mode,
                        payment_type: NovalNetPaymentTypes::GOOGLEPAY,
                        amount: NovalNetAmount::Int(0),
                        currency: item.router_data.request.currency,
                        order_no: item
                            .router_data
                            .resource_common_data
                            .connector_request_reference_id
                            .clone(),
                        hook_url: Some(hook_url),
                        return_url: None,
                        error_return_url: None,
                        payment_data: Some(novalnet_google_pay),
                        enforce_3d,
                        create_token,
                    };

                    Ok(Self {
                        merchant,
                        transaction,
                        customer,
                        custom,
                    })
                }
                WalletDataPaymentMethod::ApplePay(payment_method_data) => {
                    // Novalnet documents no transaction.payment_data field for a decrypted
                    // Apple Pay DPAN/cryptogram, so decrypted data is refused before any call.
                    reject_novalnet_decrypted_apple_pay(
                        &payment_method_data.payment_data,
                        "SetupMandate",
                    )?;
                    let transaction = NovalnetPaymentsRequestTransaction {
                        test_mode,
                        payment_type: NovalNetPaymentTypes::APPLEPAY,
                        amount: NovalNetAmount::Int(0),
                        currency: item.router_data.request.currency,
                        order_no: item
                            .router_data
                            .resource_common_data
                            .connector_request_reference_id
                            .clone(),
                        hook_url: Some(hook_url),
                        return_url: None,
                        error_return_url: None,
                        payment_data: Some(NovalNetPaymentData::ApplePay(NovalnetApplePay {
                            wallet_data: payment_method_data.get_applepay_decoded_payment_data()?,
                        })),
                        enforce_3d: None,
                        create_token,
                    };

                    Ok(Self {
                        merchant,
                        transaction,
                        customer,
                        custom,
                    })
                }
                WalletDataPaymentMethod::AliPayQr(_)
                | WalletDataPaymentMethod::BluecodeRedirect { .. }
                | WalletDataPaymentMethod::AliPayRedirect(_)
                | WalletDataPaymentMethod::AliPayHkRedirect(_)
                | WalletDataPaymentMethod::AliPayHkQr(_)
                | WalletDataPaymentMethod::AmazonPayRedirect(_)
                | WalletDataPaymentMethod::MomoRedirect(_)
                | WalletDataPaymentMethod::KakaoPayRedirect(_)
                | WalletDataPaymentMethod::GoPayRedirect(_)
                | WalletDataPaymentMethod::GcashRedirect(_)
                | WalletDataPaymentMethod::ApplePayRedirect(_)
                | WalletDataPaymentMethod::ApplePayThirdPartySdk(_)
                | WalletDataPaymentMethod::DanaRedirect {}
                | WalletDataPaymentMethod::LinePayRedirect {}
                | WalletDataPaymentMethod::GrabpayRedirect {}
                | WalletDataPaymentMethod::GooglePayRedirect(_)
                | WalletDataPaymentMethod::GooglePayThirdPartySdk(_)
                | WalletDataPaymentMethod::MbWayRedirect(_)
                | WalletDataPaymentMethod::MobilePayRedirect(_)
                | WalletDataPaymentMethod::RevolutPay(_) => Err(IntegrationError::NotImplemented(
                    utils::get_unimplemented_payment_method_error_message("novalnet"),
                    Default::default(),
                ))?,
                WalletDataPaymentMethod::PaypalRedirect(_) => {
                    let transaction = NovalnetPaymentsRequestTransaction {
                        test_mode,
                        payment_type: NovalNetPaymentTypes::PAYPAL,
                        amount: NovalNetAmount::Int(0),
                        currency: item.router_data.request.currency,
                        order_no: item
                            .router_data
                            .resource_common_data
                            .connector_request_reference_id
                            .clone(),
                        hook_url: Some(hook_url),
                        return_url: Some(return_url.clone()),
                        error_return_url: Some(return_url.clone()),
                        payment_data: None,
                        enforce_3d: None,
                        create_token,
                    };

                    Ok(Self {
                        merchant,
                        transaction,
                        customer,
                        custom,
                    })
                }
                WalletDataPaymentMethod::PaypalSdk(_)
                | WalletDataPaymentMethod::Paze(_)
                | WalletDataPaymentMethod::SamsungPay(_)
                | WalletDataPaymentMethod::TwintRedirect {}
                | WalletDataPaymentMethod::VippsRedirect {}
                | WalletDataPaymentMethod::TouchNGoRedirect(_)
                | WalletDataPaymentMethod::WeChatPayRedirect(_)
                | WalletDataPaymentMethod::CashappQr(_)
                | WalletDataPaymentMethod::SwishQr(_)
                | WalletDataPaymentMethod::WeChatPayQr(_)
                | WalletDataPaymentMethod::Mifinity(_)
                | WalletDataPaymentMethod::MbWay(_)
                | WalletDataPaymentMethod::Satispay(_)
                | WalletDataPaymentMethod::SatispayIntent(_)
                | WalletDataPaymentMethod::SatispayQr(_)
                | WalletDataPaymentMethod::Wero(_)
                | WalletDataPaymentMethod::LazyPayRedirect(_)
                | WalletDataPaymentMethod::PhonePeRedirect(_)
                | WalletDataPaymentMethod::BillDeskRedirect(_)
                | WalletDataPaymentMethod::CashfreeRedirect(_)
                | WalletDataPaymentMethod::PayURedirect(_)
                | WalletDataPaymentMethod::EaseBuzzRedirect(_)
                | WalletDataPaymentMethod::PaymayaRedirect(_)
                | WalletDataPaymentMethod::AliPayPlusRedirect {}
                | WalletDataPaymentMethod::BoostRedirect {}
                | WalletDataPaymentMethod::PayhereRedirect {}
                | WalletDataPaymentMethod::QwikcilverWalletDirect(_)
                | WalletDataPaymentMethod::Skrill(_)
                | WalletDataPaymentMethod::Neteller(_)
                | WalletDataPaymentMethod::PaypayRedirect(_)
                | WalletDataPaymentMethod::NaverpayRedirect(_)
                | WalletDataPaymentMethod::TruemoneyWalletRedirect(_)
                | WalletDataPaymentMethod::TruemoneyWalletQr(_)
                | WalletDataPaymentMethod::RabbitLinePayRedirect(_)
                | WalletDataPaymentMethod::RabbitLinePayQr(_) => {
                    Err(IntegrationError::NotImplemented(
                        utils::get_unimplemented_payment_method_error_message("novalnet"),
                        Default::default(),
                    ))?
                }
            },
            _ => Err(IntegrationError::NotImplemented(
                utils::get_unimplemented_payment_method_error_message("novalnet"),
                Default::default(),
            ))?,
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        NovalnetRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for NovalnetPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: NovalnetRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = NovalnetAuthType::try_from(&item.router_data.connector_config)?;

        let merchant = NovalnetPaymentsRequestMerchant {
            signature: auth.product_activation_key,
            tariff: auth.tariff_id,
        };

        let enforce_3d = match item.router_data.resource_common_data.auth_type {
            common_enums::AuthenticationType::ThreeDs => Some(1),
            common_enums::AuthenticationType::NoThreeDs => None,
        };
        let test_mode = get_test_mode(item.router_data.resource_common_data.test_mode);

        let billing = NovalnetPaymentsRequestBilling {
            house_no: item
                .router_data
                .resource_common_data
                .get_optional_billing_line1(),
            street: item
                .router_data
                .resource_common_data
                .get_optional_billing_line2(),
            city: item
                .router_data
                .resource_common_data
                .get_optional_billing_city(),
            zip: item
                .router_data
                .resource_common_data
                .get_optional_billing_zip(),
            country_code: item
                .router_data
                .resource_common_data
                .get_optional_billing_country(),
        };

        let customer = NovalnetPaymentsRequestCustomer {
            first_name: item
                .router_data
                .resource_common_data
                .get_optional_billing_first_name(),
            last_name: item
                .router_data
                .resource_common_data
                .get_optional_billing_last_name(),
            email: item
                .router_data
                .resource_common_data
                .get_billing_email()
                .or(item.router_data.request.get_email())?,
            mobile: item
                .router_data
                .resource_common_data
                .get_optional_billing_phone_number(),
            billing: Some(billing),
            shipping: get_novalnet_shipping(&item.router_data.resource_common_data),
            // no_nc is used to indicate if minimal customer data is passed or not
            no_nc: MINIMAL_CUSTOMER_DATA_PASSED,
            // DOB should be populated in case of SepaGuaranteedBankDebit payments
            birth_date: None,
        };

        let lang = item
            .router_data
            .request
            .get_optional_language_from_browser_info()
            .unwrap_or(DEFAULT_LOCALE.to_string().to_string());
        let custom = NovalnetCustom { lang };
        let hook_url = item.router_data.request.get_webhook_url()?;
        // A recurring token MIT never sends return_url (techspec Field Dependency Analysis,
        // RepeatPayment), so it is optional here: only the NTI arm forwards it when present.
        // A blank or whitespace-only router_return_url is treated as absent, never forwarded.
        let return_url = item
            .router_data
            .request
            .router_return_url
            .clone()
            .filter(|url| !url.trim().is_empty());

        let amount = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;

        // Novalnet offers automatic (/v2/payment) and a single manual (/v2/authorize) capture
        // only, so multiple partial captures and scheduled captures are refused for every arm.
        validate_novalnet_capture_method(
            item.router_data.request.capture_method,
            " for recurring payments",
        )?;

        match item.router_data.request.mandate_reference {
            MandateReferenceId::ConnectorMandateId(mandate_data) => {
                let connector_mandate_id = mandate_data.get_connector_mandate_id().ok_or(
                    IntegrationError::MissingRequiredField {
                        field_name: "connector_mandate_id",
                        context: Default::default(),
                    },
                )?;

                let novalnet_mandate_data = NovalNetPaymentData::MandatePayment(NovalnetMandate {
                    token: Secret::new(connector_mandate_id),
                });

                let payment_type = match item.router_data.request.payment_method_type {
                    Some(pm_type) => NovalNetPaymentTypes::try_from(&pm_type)?,
                    None => NovalNetPaymentTypes::CREDITCARD,
                };

                let transaction = NovalnetPaymentsRequestTransaction {
                    test_mode,
                    payment_type,
                    amount: NovalNetAmount::StringMinor(amount.clone()),
                    currency: item.router_data.request.currency,
                    order_no: item
                        .router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                    hook_url: Some(hook_url),
                    return_url: None,
                    error_return_url: None,
                    payment_data: Some(novalnet_mandate_data),
                    enforce_3d,
                    create_token: None,
                };

                Ok(Self {
                    merchant,
                    transaction,
                    customer,
                    custom,
                })
            }
            MandateReferenceId::NetworkMandateId(network_transaction_id) => {
                match item.router_data.request.payment_method_data {
                    PaymentMethodData::CardDetailsForNetworkTransactionId(ref raw_card_details) => {
                        let novalnet_card =
                            NovalNetPaymentData::RawCardForNTI(NovalnetRawCardDetails {
                                card_number: raw_card_details
                                    .card_number
                                    .try_card_number("Novalnet")?,
                                card_expiry_month: raw_card_details.card_exp_month.clone(),
                                card_expiry_year: raw_card_details.card_exp_year.clone(),
                                scheme_tid: network_transaction_id.network_transaction_id.into(),
                            });

                        let transaction = NovalnetPaymentsRequestTransaction {
                            test_mode,
                            payment_type: NovalNetPaymentTypes::CREDITCARD,
                            amount: NovalNetAmount::StringMinor(amount.clone()),
                            currency: item.router_data.request.currency,
                            order_no: item
                                .router_data
                                .resource_common_data
                                .connector_request_reference_id
                                .clone(),
                            hook_url: Some(hook_url),
                            return_url: return_url.clone(),
                            error_return_url: return_url,
                            payment_data: Some(novalnet_card),
                            enforce_3d,
                            create_token: Some(CREATE_TOKEN_REQUIRED),
                        };

                        Ok(Self {
                            merchant,
                            transaction,
                            customer,
                            custom,
                        })
                    }
                    _ => Err(IntegrationError::NotImplemented(
                        utils::get_unimplemented_payment_method_error_message("novalnet"),
                        Default::default(),
                    )
                    .into()),
                }
            }
            _ => Err(IntegrationError::NotImplemented(
                utils::get_unimplemented_payment_method_error_message("novalnet"),
                Default::default(),
            )
            .into()),
        }
    }
}

// =============================================================================
// Incremental Authorization
//
// Novalnet exposes incremental authorization through its transaction amount
// update endpoint: POST https://payport.novalnet.de/v2/transaction/update
// The endpoint allows a merchant to update the authorized amount of an
// existing on-hold / pending transaction (primarily supported for Direct
// Debit SEPA, Direct Debit ACH, Invoice, Prepayment & Barzahlen/viacash).
// The response envelope is the same `{ result, transaction }` shape used by
// capture/void — we reuse the shared `ResultData` type here.
// =============================================================================

#[derive(Debug, Serialize)]
pub struct NovalnetIncrementalAuthTransaction {
    pub tid: String,
    pub amount: StringMinorUnit,
}

#[derive(Debug, Serialize)]
pub struct NovalnetIncrementalAuthRequest {
    pub transaction: NovalnetIncrementalAuthTransaction,
    pub custom: NovalnetCustom,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        NovalnetRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for NovalnetIncrementalAuthRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: NovalnetRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let tid = item
            .router_data
            .request
            .connector_transaction_id
            .get_connector_transaction_id()
            .change_context(IntegrationError::MissingConnectorTransactionID {
                context: Default::default(),
            })?;

        let amount = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;

        let transaction = NovalnetIncrementalAuthTransaction { tid, amount };

        let custom = NovalnetCustom {
            lang: DEFAULT_LOCALE.to_string(),
        };

        Ok(Self {
            transaction,
            custom,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NovalnetIncrementalAuthTransactionData {
    pub amount: Option<MinorUnit>,
    pub currency: Option<common_enums::Currency>,
    pub order_no: Option<String>,
    pub payment_type: Option<String>,
    pub status: Option<NovalnetTransactionStatus>,
    pub status_code: Option<u64>,
    pub test_mode: Option<u8>,
    pub tid: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NovalnetIncrementalAuthResponse {
    pub result: ResultData,
    pub transaction: Option<NovalnetIncrementalAuthTransactionData>,
}

// The increment has its own authorization outcome. Even a rejected increment
// leaves the original payment attempt available at its existing amount.
domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Novalnet<T>,
    flow: IncrementalAuthorization,
    source: (),
    mapping: |_status| {
        () => no_attempt_status_update(),
    },
    runtime: {
        request: PaymentsIncrementalAuthorizationData,
        response: NovalnetIncrementalAuthResponse,
        source: |_common_data, _request, _response, _http_code| { Ok(()) },
    },
}

impl TryFrom<ResponseRouterData<NovalnetIncrementalAuthResponse, Self>>
    for RouterDataV2<
        IncrementalAuthorization,
        PaymentFlowData,
        PaymentsIncrementalAuthorizationData,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<NovalnetIncrementalAuthResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let transaction_id = item
            .response
            .transaction
            .as_ref()
            .and_then(|data| data.tid.map(|tid| tid.to_string()));

        let transaction_status = item
            .response
            .transaction
            .as_ref()
            .and_then(|data| data.status);

        match item.response.result.status {
            NovalnetAPIStatus::Success => {
                // Novalnet can return a SUCCESS envelope with a transaction-level
                // status that still indicates the increment was not honoured
                // (Failure/Deactivated). Route those back through the error path
                // rather than falsely reporting AuthorizationStatus::Success.
                let authorization_status = match transaction_status {
                    Some(NovalnetTransactionStatus::Success)
                    | Some(NovalnetTransactionStatus::Confirmed)
                    | Some(NovalnetTransactionStatus::OnHold) => {
                        // OnHold = authorization still held after a successful
                        // amount update (Novalnet keeps the auth in ON_HOLD
                        // until a subsequent capture/void).
                        common_enums::AuthorizationStatus::Success
                    }
                    Some(NovalnetTransactionStatus::Pending)
                    | Some(NovalnetTransactionStatus::Progress)
                    | Some(NovalnetTransactionStatus::Unknown)
                    | None => {
                        // Missing transaction / no definitive signal — let the
                        // caller re-sync rather than optimistically marking
                        // success.
                        common_enums::AuthorizationStatus::Processing
                    }
                    Some(NovalnetTransactionStatus::Failure)
                    | Some(NovalnetTransactionStatus::Error)
                    | Some(NovalnetTransactionStatus::Deactivated) => {
                        common_enums::AuthorizationStatus::Failure
                    }
                };

                if matches!(
                    authorization_status,
                    common_enums::AuthorizationStatus::Failure
                ) {
                    // Incremental-auth failure does not invalidate the
                    // original authorization — leave the attempt status
                    // untouched so the initial auth remains capturable at
                    // its existing amount.
                    return Ok(Self {
                        response: Err(get_error_response(
                            item.response.result,
                            item.http_code,
                            transaction_id,
                            None,
                        )),
                        ..item.router_data
                    });
                }

                Ok(Self {
                    response: Ok(PaymentsResponseData::IncrementalAuthorizationResponse {
                        status: authorization_status,
                        connector_authorization_id: transaction_id,
                        status_code: item.http_code,
                    }),
                    ..item.router_data
                })
            }
            NovalnetAPIStatus::Failure | NovalnetAPIStatus::Unknown => {
                // Incremental-auth failure does not invalidate the original
                // authorization — surface the error but keep the attempt
                // status so the initial auth remains valid.
                Ok(Self {
                    response: Err(get_error_response(
                        item.response.result,
                        item.http_code,
                        transaction_id,
                        None,
                    )),
                    ..item.router_data
                })
            }
        }
    }
}
