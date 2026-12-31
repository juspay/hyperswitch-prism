use crate::{
    connectors::{
        fiserv::FiservRouterData, fiservcommercehub::transformers::FISERV_VAULT_ECI_MODIFIER,
    },
    types::ResponseRouterData,
};
use common_enums::enums;
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    request::{
        ProxyEncoding, ProxyMessagePart, ProxySerializeFormat, ProxySignEncoding, ProxySignScheme,
        ProxyTransformInstruction, ProxyTransformation,
    },
    types::{AmountConvertor, FloatMajorUnit, FloatMajorUnitForConnector},
};
use domain_types::{
    connector_flow::{Authorize, Capture, PSync, RSync, Refund, Void},
    connector_types::{
        PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData, PaymentsCaptureData,
        PaymentsResponseData, PaymentsSyncData, RefundFlowData, RefundSyncData, RefundsData,
        RefundsResponseData, ResponseId,
    },
    errors::{ConnectorError, IntegrationError},
    payment_method_data::{
        PaymentMethodData, PaymentMethodDataTypes, RawCardNumber, WalletProxyData,
    },
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    utils,
};
use error_stack::{report, ResultExt};
use hyperswitch_masking::{ExposeInterface, Secret};
use serde::{Deserialize, Serialize, Serializer};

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

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize> Serialize
    for FiservCheckoutChargesRequest<T>
{
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self {
            Self::Checkout(inner) => inner.serialize(serializer),
            Self::Charges(inner) => inner.serialize(serializer),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FiservPaymentsRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    amount: Amount,
    merchant_details: MerchantDetails,
    #[serde(flatten)]
    checkout_charges_request: FiservCheckoutChargesRequest<T>,
}

#[derive(Debug)]
pub enum FiservCheckoutChargesRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    Checkout(CheckoutPaymentsRequest),
    Charges(ChargesPaymentRequest<T>),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckoutPaymentsRequest {
    order: FiservOrder,
    payment_method: FiservPaymentMethod,
    interactions: FiservInteractions,
    transaction_details: TransactionDetails,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum FiservChannel {
    Web,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum FiservPaymentInitiator {
    Merchant,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FiservCustomerConfirmation {
    ReviewAndPay,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FiservInteractions {
    channel: FiservChannel,
    customer_confirmation: FiservCustomerConfirmation,
    payment_initiator: FiservPaymentInitiator,
    return_urls: FiservReturnUrls,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FiservReturnUrls {
    success_url: String,
    cancel_url: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FiservPaymentMethod {
    provider: FiservWallet,
    #[serde(rename = "type")]
    wallet_type: FiservWalletType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FiservOrder {
    intent: FiservIntent,
}

#[derive(Debug, Serialize, Clone, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum FiservIntent {
    Authorize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChargesPaymentRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    source: Source<T>,
    transaction_interaction: Option<TransactionInteraction>,
    transaction_details: TransactionDetails,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum FiservWallet {
    ApplePay,
    GooglePay,
    PayPal,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FiservWalletType {
    PaypalWallet,
}

#[derive(Debug, Serialize)]
#[serde(tag = "sourceType")]
pub enum Source<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize> {
    PaymentCard {
        card: CardData<T>,
    },
    #[allow(dead_code)]
    GooglePay {
        data: Secret<String>,
        signature: Secret<String>,
        version: String,
    },
    /// Apple Pay / Google Pay decrypted outside Fiserv, with the card data sent in the clear
    /// (no `encryptionData`).
    DecryptedWallet(DecryptedWalletDetails),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecryptedWalletDetails {
    card: DecryptedWalletCardData,
    /// The wallet's online payment cryptogram.
    cavv: Secret<String>,
    wallet_type: FiservDecryptedWalletType,
    account_type: FiservWalletAccountType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecryptedWalletCardData {
    card_data: Secret<String>,
    expiration_month: Secret<String>,
    expiration_year: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FiservDecryptedWalletType {
    ApplePay,
    GooglePay,
}

/// Apple Pay and Google Pay network tokens are device PANs, never the funding card number.
#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FiservWalletAccountType {
    Dpan,
}

/// A vault-held wallet: the DPAN, expiry and cryptogram are vault placeholders, filled in by the
/// vault before the request reaches Fiserv. The vault holds the expiry as MM and YYYY, as Fiserv
/// expects. The Apple Pay transaction identifier is not sent: Fiserv takes it only in the
/// encrypted Apple Pay source (`header.transactionId`), and `DecryptedWallet.xid` is a 3-D Secure
/// XID of at most 40 characters, which rejects Apple's 64-character identifier.
impl From<&WalletProxyData> for DecryptedWalletDetails {
    fn from(wallet_proxy: &WalletProxyData) -> Self {
        Self {
            card: DecryptedWalletCardData {
                card_data: wallet_proxy
                    .get_application_primary_account_number()
                    .clone(),
                expiration_month: wallet_proxy.get_expiry_month().clone(),
                expiration_year: wallet_proxy.get_expiry_year().clone(),
            },
            cavv: wallet_proxy.get_cryptogram().clone(),
            wallet_type: match wallet_proxy {
                WalletProxyData::ApplePay(_) => FiservDecryptedWalletType::ApplePay,
                WalletProxyData::GooglePay(_) => FiservDecryptedWalletType::GooglePay,
            },
            account_type: FiservWalletAccountType::Dpan,
        }
    }
}

/// Steps the Hyperswitch vault proxy runs on a vault request. The vault fills the body after it is
/// built here, so the proxy signs the body it sends with Fiserv's message (see
/// `Fiserv::generate_authorization_signature`), and the request is built without `Authorization`.
pub(super) fn vault_proxy_transformation<T: PaymentMethodDataTypes>(
    connector_config: &ConnectorSpecificConfig,
) -> Result<Option<ProxyTransformation>, error_stack::Report<IntegrationError>> {
    T::IS_VAULT_TOKEN
        .then(|| -> Result<_, error_stack::Report<IntegrationError>> {
            let auth = FiservAuthType::try_from(connector_config)?;
            Ok(ProxyTransformation {
                steps: vec![
                    ProxyTransformInstruction::Serialize {
                        format: ProxySerializeFormat::Json,
                    },
                    ProxyTransformInstruction::Sign {
                        message: vec![
                            ProxyMessagePart::Header(super::headers::API_KEY.to_owned()),
                            ProxyMessagePart::Header(super::headers::CLIENT_REQUEST_ID.to_owned()),
                            ProxyMessagePart::Header(super::headers::TIMESTAMP.to_owned()),
                            ProxyMessagePart::Body,
                        ],
                        scheme: ProxySignScheme::HmacSha256,
                        key: auth.api_secret,
                        encoding: ProxySignEncoding::Single(ProxyEncoding::Base64),
                        header: super::headers::AUTHORIZATION.to_owned(),
                    },
                ],
            })
        })
        .transpose()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardData<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
{
    pub card_data: RawCardNumber<T>,
    pub expiration_month: Secret<String>,
    pub expiration_year: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    security_code: Option<Secret<String>>,
}

#[derive(Default, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GooglePayToken {
    pub signature: Secret<String>,
    pub signed_message: Secret<String>,
    pub protocol_version: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransactionInteraction {
    pub origin: TransactionInteractionOrigin,
    pub eci_indicator: Option<TransactionInteractionEciIndicator>,
    pub pos_condition_code: TransactionInteractionPosConditionCode,
}

#[derive(Default, Debug, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum TransactionInteractionOrigin {
    #[default]
    Ecom,
}

#[derive(Default, Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TransactionInteractionEciIndicator {
    #[default]
    ChannelEncrypted,
    /// A vault-held wallet's ECI placeholder; the vault proxy fills it with Fiserv's value for
    /// the ECI it holds.
    #[serde(untagged)]
    VaultMapped(Secret<String>),
}

#[derive(Default, Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TransactionInteractionPosConditionCode {
    #[default]
    CardNotPresentEcom,
}
#[derive(Default, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FiservErrorResponse {
    pub details: Option<Vec<FiservErrorDetails>>,
    pub error: Option<Vec<FiservErrorDetails>>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FiservErrorDetails {
    #[serde(rename = "type")]
    pub error_type: String,
    pub code: Option<String>,
    pub message: String,
    pub field: Option<String>,
}

// Create a new response type for Capture that's a clone of the payments response
// This resolves the naming conflict in the macro framework
#[derive(Default, Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FiservCaptureResponse {
    pub gateway_response: GatewayResponse,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FiservCaptureRequest {
    pub amount: Amount,
    pub transaction_details: TransactionDetails,
    pub merchant_details: MerchantDetails,
    pub reference_transaction_details: ReferenceTransactionDetails,
    #[serde(skip_serializing_if = "Option::is_none")]
    order: Option<FiservOrderRequest>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FiservOrderRequest {
    order_id: Option<String>,
}

// Implementations for FiservRouterData - needed for the macro framework
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        FiservRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for FiservPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: FiservRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        if item.router_data.resource_common_data.is_three_ds() {
            Err(error_stack::report!(IntegrationError::NotImplemented(
                "Cards 3DS".to_string(),
                Default::default()
            )))?
        }

        let auth: FiservAuthType = FiservAuthType::try_from(&item.router_data.connector_config)?;
        let total = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;
        let amount = Amount {
            total,
            currency: item.router_data.request.currency.to_string(),
        };
        let merchant_details = MerchantDetails {
            merchant_id: auth.merchant_account,
            terminal_id: auth.terminal_id,
        };

        let transaction_details = TransactionDetails {
            capture_flag: Some(matches!(
                item.router_data.request.capture_method,
                Some(enums::CaptureMethod::Automatic)
                    | Some(enums::CaptureMethod::SequentialAutomatic)
                    | None
            )),
            reversal_reason_code: None,
            merchant_transaction_id: Some(
                item.router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
            operation_type: None,
        };

        let checkout_charges_request = match item.router_data.request.payment_method_data.clone() {
            PaymentMethodData::Card(ref ccard) => {
                Ok(FiservCheckoutChargesRequest::Charges(
                    ChargesPaymentRequest {
                        source: Source::PaymentCard {
                            card: CardData {
                                card_data: ccard.card_number.clone(),
                                expiration_month: ccard.card_exp_month.clone(),
                                expiration_year: ccard.get_expiry_year_4_digit(),
                                security_code: Some(ccard.card_cvc.clone()),
                            },
                        },
                        transaction_details,
                        transaction_interaction: Some(TransactionInteraction {
                            //Payment is being made in online mode, card not present
                            origin: TransactionInteractionOrigin::Ecom,
                            // transaction encryption such as SSL/TLS, but authentication was not performed
                            eci_indicator: Some(
                                TransactionInteractionEciIndicator::ChannelEncrypted,
                            ),
                            //card not present in online transaction
                            pos_condition_code:
                                TransactionInteractionPosConditionCode::CardNotPresentEcom,
                        }),
                    },
                ))
            }
            PaymentMethodData::WalletProxy(wallet_proxy) => {
                Ok(FiservCheckoutChargesRequest::Charges(
                    ChargesPaymentRequest {
                        source: Source::DecryptedWallet(DecryptedWalletDetails::from(
                            &wallet_proxy,
                        )),
                        transaction_details,
                        transaction_interaction: Some(TransactionInteraction {
                            origin: TransactionInteractionOrigin::Ecom,
                            // The ECI is in the encrypted wallet payload, so only the vault has
                            // it; the vault proxy writes Fiserv's value for it.
                            eci_indicator: wallet_proxy
                                .get_eci_indicator_with_modifier(FISERV_VAULT_ECI_MODIFIER)
                                .map(TransactionInteractionEciIndicator::VaultMapped),
                            pos_condition_code:
                                TransactionInteractionPosConditionCode::CardNotPresentEcom,
                        }),
                    },
                ))
            }
            PaymentMethodData::Wallet(_)
            | PaymentMethodData::PayLater(_)
            | PaymentMethodData::BankRedirect(_)
            | PaymentMethodData::BankDebit(_)
            | PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::BankTransfer(_)
            | PaymentMethodData::Crypto(_)
            | PaymentMethodData::MandatePayment
            | PaymentMethodData::Reward
            | PaymentMethodData::RealTimePayment(_)
            | PaymentMethodData::Upi(_)
            | PaymentMethodData::CardWithNoCvc(_)
            | PaymentMethodData::MobilePayment(_)
            | PaymentMethodData::Voucher(_)
            | PaymentMethodData::GiftCard(_)
            | PaymentMethodData::OpenBanking(_)
            | PaymentMethodData::PaymentMethodToken(_)
            | PaymentMethodData::NetworkToken(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_) => {
                Err(error_stack::report!(IntegrationError::NotImplemented(
                    utils::get_unimplemented_payment_method_error_message("fiserv"),
                    Default::default()
                )))
            }
        }?;

        Ok(Self {
            amount,
            checkout_charges_request,
            merchant_details,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        FiservRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for FiservCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: FiservRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;
        let auth: FiservAuthType = FiservAuthType::try_from(&router_data.connector_config)?;

        let merchant_details = MerchantDetails {
            merchant_id: auth.merchant_account.clone(),
            terminal_id: auth.terminal_id.clone(),
        };

        let total = item
            .connector
            .amount_converter
            .convert(&router_data.request.capture_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;
        let order_id = router_data.request.metadata.as_ref().and_then(|v| {
            let exposed = v.clone().expose();
            exposed
                .get("order_id")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        });

        Ok(Self {
            amount: Amount {
                total,
                currency: router_data.request.currency.to_string(),
            },
            order: Some(FiservOrderRequest { order_id }),
            transaction_details: TransactionDetails {
                capture_flag: Some(true),
                reversal_reason_code: None,
                merchant_transaction_id: Some(
                    router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                ),
                operation_type: Some(OperationType::Capture),
            },
            merchant_details,
            reference_transaction_details: ReferenceTransactionDetails {
                reference_transaction_id: router_data
                    .request
                    .connector_transaction_id
                    .get_connector_transaction_id()
                    .change_context(IntegrationError::MissingConnectorTransactionID {
                        context: Default::default(),
                    })?,
            },
        })
    }
}

// Response handling TryFrom implementations for macro framework

// Standard payment response handling for Authorize flow
impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<FiservPaymentsResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<FiservPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;

        let gateway_resp = &response.gateway_response;
        let status = enums::AttemptStatus::from(gateway_resp.transaction_state.clone());

        // Update the status in router_data
        let mut router_data_out = router_data;
        router_data_out.resource_common_data.status = status;

        let response_payload = PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(
                gateway_resp
                    .gateway_transaction_id
                    .clone()
                    .unwrap_or_else(|| {
                        gateway_resp
                            .transaction_processing_details
                            .transaction_id
                            .clone()
                    }),
            ),
            redirection_data: None,
            mandate_reference: None,
            connector_metadata: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: Some(
                gateway_resp.transaction_processing_details.order_id.clone(),
            ),
            incremental_authorization_allowed: None,
            status_code: item.http_code,
            splits: None,
            payment_account_reference: None,
        };

        if status == enums::AttemptStatus::Failure || status == enums::AttemptStatus::Voided {
            router_data_out.response = Err(ErrorResponse {
                code: gateway_resp
                    .transaction_processing_details
                    .transaction_id
                    .clone(),
                message: format!("Payment status: {:?}", gateway_resp.transaction_state),
                reason: None,
                status_code: http_code,
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: gateway_resp.gateway_transaction_id.clone(),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            });
        } else {
            router_data_out.response = Ok(response_payload);
        }

        Ok(router_data_out)
    }
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: crate::connectors::fiserv::Fiserv<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Fiserv),
    flow: Capture,
    source: FiservPaymentStatus,
    mapping: |_status| {
        FiservPaymentStatus::Captured | FiservPaymentStatus::Succeeded => success(Charged),
        FiservPaymentStatus::Voided => failure(CaptureFailed),
        FiservPaymentStatus::Declined | FiservPaymentStatus::Failed => failure(Failure),
        FiservPaymentStatus::Processing | FiservPaymentStatus::Created | FiservPaymentStatus::Authorized => non_terminal(Pending),
    },
    runtime: {
        request: PaymentsCaptureData,
        response: FiservCaptureResponse,
        source: |_, _, response, _| { Ok(response.gateway_response.transaction_state.clone()) },
    },
}

// Implementation for the Capture flow response
impl<F> TryFrom<ResponseRouterData<FiservCaptureResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<FiservCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;

        let gateway_resp = &response.gateway_response;
        let status = enums::AttemptStatus::from(gateway_resp.transaction_state.clone());

        // Update the status in router_data
        let mut router_data_out = router_data;
        router_data_out.resource_common_data.status = status;

        let response_payload = PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(
                gateway_resp
                    .gateway_transaction_id
                    .clone()
                    .unwrap_or_else(|| {
                        gateway_resp
                            .transaction_processing_details
                            .transaction_id
                            .clone()
                    }),
            ),
            redirection_data: None,
            mandate_reference: None,
            connector_metadata: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: Some(
                gateway_resp.transaction_processing_details.order_id.clone(),
            ),
            incremental_authorization_allowed: None,
            status_code: item.http_code,
            splits: None,
            payment_account_reference: None,
        };

        if status == enums::AttemptStatus::Failure || status == enums::AttemptStatus::Voided {
            router_data_out.response = Err(ErrorResponse {
                code: gateway_resp
                    .transaction_processing_details
                    .transaction_id
                    .clone(),
                message: format!("Payment status: {:?}", gateway_resp.transaction_state),
                reason: None,
                status_code: http_code,
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: gateway_resp.gateway_transaction_id.clone(),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            });
        } else {
            router_data_out.response = Ok(response_payload);
        }

        Ok(router_data_out)
    }
}

// Error response handling
impl<F, Req, Res> TryFrom<ResponseRouterData<FiservErrorResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, Req, Res>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<FiservErrorResponse, Self>) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;

        let error_details = response
            .error
            .as_ref()
            .or(response.details.as_ref())
            .and_then(|e| e.first());

        let message = error_details.map_or(NO_ERROR_MESSAGE.to_string(), |e| e.message.clone());
        let code = error_details
            .and_then(|e| e.code.clone())
            .unwrap_or_else(|| NO_ERROR_CODE.to_string());
        let reason = error_details.and_then(|e| e.field.clone());

        let mut router_data_out = router_data;
        router_data_out.response = Err(ErrorResponse {
            code,
            message,
            reason,
            status_code: http_code,
            attempt_status: None,
            connector_transaction_id: None,
            network_decline_code: None,
            network_advice_code: None,
            network_error_message: None,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        });

        Ok(router_data_out)
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod wallet_proxy_tests {
    use domain_types::{
        payment_method_data::{
            DefaultPCIHolder, VaultTokenHolder, WalletProxyApplePay, WalletProxyData,
            WalletProxyGooglePay,
        },
        router_data::ConnectorSpecificConfig,
    };
    use hyperswitch_masking::{PeekInterface, Secret};

    use super::{
        vault_proxy_transformation, DecryptedWalletDetails, ProxyEncoding, ProxyMessagePart,
        ProxySerializeFormat, ProxySignEncoding, ProxySignScheme, ProxyTransformInstruction,
        Source, TransactionInteraction, TransactionInteractionEciIndicator,
        TransactionInteractionOrigin, TransactionInteractionPosConditionCode,
        FISERV_VAULT_ECI_MODIFIER,
    };

    fn vault_wallet_interaction_json(wallet_proxy: &WalletProxyData) -> serde_json::Value {
        let interaction = TransactionInteraction {
            origin: TransactionInteractionOrigin::Ecom,
            eci_indicator: wallet_proxy
                .get_eci_indicator_with_modifier(FISERV_VAULT_ECI_MODIFIER)
                .map(TransactionInteractionEciIndicator::VaultMapped),
            pos_condition_code: TransactionInteractionPosConditionCode::CardNotPresentEcom,
        };
        serde_json::to_value(&interaction).expect("serialize transaction interaction")
    }

    /// The vault proxy maps the ECI it holds through this exact placeholder.
    #[test]
    fn vault_wallet_eci_is_a_mapped_vault_placeholder() {
        let wallet_proxy =
            WalletProxyData::GooglePay(WalletProxyGooglePay::new(true, true, None, None));
        let expected = serde_json::json!({
            "origin": "ECOM",
            "eciIndicator": format!("{{{{$eci | {FISERV_VAULT_ECI_MODIFIER}}}}}"),
            "posConditionCode": "CARD_NOT_PRESENT_ECOM"
        });
        assert_eq!(vault_wallet_interaction_json(&wallet_proxy), expected);
    }

    #[test]
    fn vault_wallet_without_eci_still_sends_ecom_origin() {
        let wallet_proxy =
            WalletProxyData::ApplePay(WalletProxyApplePay::new(false, false, None, None, None));
        let expected = serde_json::json!({
            "origin": "ECOM",
            "eciIndicator": null,
            "posConditionCode": "CARD_NOT_PRESENT_ECOM"
        });
        assert_eq!(vault_wallet_interaction_json(&wallet_proxy), expected);
    }

    fn source_json(wallet_proxy: &WalletProxyData) -> serde_json::Value {
        let source =
            Source::<VaultTokenHolder>::DecryptedWallet(DecryptedWalletDetails::from(wallet_proxy));
        serde_json::to_value(&source).expect("serialize decrypted wallet source")
    }

    /// The vault fills these exact placeholders, so the serialized source is the contract with
    /// `/v2/proxy`.
    #[test]
    fn vault_apple_pay_is_a_plain_decrypted_wallet_source() {
        let wallet_proxy = WalletProxyData::ApplePay(WalletProxyApplePay::new(
            false,
            false,
            Some("38eabb9325370e4e9067faceb86b1dd64100d4615c90adc7142d529018e3f776".to_string()),
            None,
            None,
        ));
        let expected = serde_json::json!({
            "sourceType": "DecryptedWallet",
            "card": {
                "cardData": "{{$application_primary_account_number}}",
                "expirationMonth": "{{$expiry_month}}",
                "expirationYear": "{{$expiry_year}}"
            },
            "cavv": "{{$cryptogram}}",
            "walletType": "APPLE_PAY",
            "accountType": "DPAN"
        });
        assert_eq!(source_json(&wallet_proxy), expected);
    }

    #[test]
    fn vault_google_pay_sets_google_pay_wallet_type() {
        let wallet_proxy =
            WalletProxyData::GooglePay(WalletProxyGooglePay::new(true, true, None, None));
        let expected = serde_json::json!({
            "sourceType": "DecryptedWallet",
            "card": {
                "cardData": "{{$application_primary_account_number}}",
                "expirationMonth": "{{$expiry_month}}",
                "expirationYear": "{{$expiry_year}}"
            },
            "cavv": "{{$cryptogram}}",
            "walletType": "GOOGLE_PAY",
            "accountType": "DPAN"
        });
        assert_eq!(source_json(&wallet_proxy), expected);
    }

    fn fiserv_config() -> ConnectorSpecificConfig {
        ConnectorSpecificConfig::Fiserv {
            api_key: Secret::new("api-key".to_string()),
            merchant_account: Secret::new("merchant".to_string()),
            api_secret: Secret::new("api-secret".to_string()),
            base_url: None,
            terminal_id: None,
        }
    }

    /// Fiserv rejects a signature over the placeholders, so through a vault the proxy signs the
    /// body it sends, over Fiserv's message in Fiserv's order.
    #[test]
    fn vault_request_is_signed_by_the_proxy() {
        let transformation = vault_proxy_transformation::<VaultTokenHolder>(&fiserv_config())
            .expect("build transformation")
            .expect("a vault request has proxy steps");
        let [ProxyTransformInstruction::Serialize {
            format: ProxySerializeFormat::Json,
        }, ProxyTransformInstruction::Sign {
            message,
            scheme: ProxySignScheme::HmacSha256,
            key,
            encoding: ProxySignEncoding::Single(ProxyEncoding::Base64),
            header,
        }] = transformation.steps.as_slice()
        else {
            panic!("expected a JSON serialize step then an HMAC sign step: {transformation:?}");
        };
        assert!(matches!(
            message.as_slice(),
            [ProxyMessagePart::Header(api_key), ProxyMessagePart::Header(request_id), ProxyMessagePart::Header(timestamp), ProxyMessagePart::Body]
                if api_key == "Api-Key" && request_id == "Client-Request-Id" && timestamp == "Timestamp"
        ));
        assert_eq!(key.peek(), "api-secret");
        assert_eq!(header, "Authorization");
    }

    #[test]
    fn direct_request_has_no_proxy_steps() {
        let transformation = vault_proxy_transformation::<DefaultPCIHolder>(&fiserv_config())
            .expect("build transformation");
        assert!(transformation.is_none());
    }
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: crate::connectors::fiserv::Fiserv<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Fiserv),
    flow: Authorize,
    source: FiservPaymentStatus,
    mapping: |_status| {
        FiservPaymentStatus::Captured | FiservPaymentStatus::Succeeded => success(Charged),
        FiservPaymentStatus::Declined | FiservPaymentStatus::Failed => failure(Failure),
        FiservPaymentStatus::Processing => non_terminal(Authorizing),
        FiservPaymentStatus::Voided => non_terminal(Voided),
        FiservPaymentStatus::Authorized => success(Authorized),
        FiservPaymentStatus::Created => non_terminal(AuthenticationPending),
    },
    runtime: {
        request: PaymentsAuthorizeData<T>,
        response: FiservPaymentsResponse,
        source: |_, _, response, _| { Ok(response.gateway_response.transaction_state.clone()) },
    },
}
