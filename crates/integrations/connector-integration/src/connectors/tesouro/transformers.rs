use std::fmt::Debug;

use common_enums::{AttemptStatus, AuthorizationStatus, CaptureMethod, Currency, RefundStatus};
use common_utils::{
    consts::NO_ERROR_CODE, consts::NO_ERROR_MESSAGE, pii::SecretSerdeValue, types::FloatMajorUnit,
};
use domain_types::{
    connector_flow::{
        Authorize, Capture, IncrementalAuthorization, PSync, RSync, Refund, RepeatPayment,
        ServerAuthenticationToken, SetupMandate, Void,
    },
    connector_types::{
        ConnectorMandateReferenceId, MandateReference, MandateReferenceId, PaymentFlowData,
        PaymentVoidData, PaymentsAuthorizeData, PaymentsCaptureData,
        PaymentsIncrementalAuthorizationData, PaymentsResponseData, PaymentsSyncData,
        RawConnectorStatus, RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData,
        RepeatPaymentData, ResponseId, ServerAuthenticationTokenRequestData,
        ServerAuthenticationTokenResponseData, SetupMandateRequestData,
    },
    errors::{ConnectorError, IntegrationError},
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    payment_method_data::{
        ApplePayPaymentData, ApplePayWalletData, Card, GooglePayWalletData, GpayTokenizationData,
        NetworkTokenData, PaymentMethodData, PaymentMethodDataTypes, RawCardNumber, TokenSource,
        WalletData,
    },
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use super::{TesouroAmountConvertor, TesouroRouterData};
use crate::{
    types::ResponseRouterData,
    utils::{integration_ctx, to_connector_meta_from_secret},
};

type Error = error_stack::Report<IntegrationError>;
type ResponseError = error_stack::Report<ConnectorError>;
type PaymentOutcome = (AttemptStatus, Result<PaymentsResponseData, ErrorResponse>);

pub const MAX_PAYMENT_REFERENCE_ID_LENGTH: usize = 28;

/// GraphQL query/mutation documents for the Tesouro connector, kept in a dedicated module
/// (mirrors the Hyperswitch `tesouro_queries` layout).
pub mod tesouro_queries;

#[cfg(test)]
mod tests;

// =============================================================================
// Auth
// =============================================================================

pub struct TesouroAuthType {
    pub client_id: Secret<String>,
    pub client_secret: Secret<String>,
    pub acceptor_id: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for TesouroAuthType {
    type Error = Error;
    fn try_from(config: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match config {
            ConnectorSpecificConfig::Tesouro {
                api_key,
                key1,
                api_secret,
                ..
            } => Ok(Self {
                client_id: api_key.clone(),
                client_secret: api_secret.clone(),
                acceptor_id: key1.clone(),
            }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            }
            .into()),
        }
    }
}

// =============================================================================
// Shared request structures
// =============================================================================

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TesouroPaymentEntryMode {
    Keyed,
    OnFile,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TesouroStorageIntent {
    StoreOnFile,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TesouroAutomaticCapture {
    Never,
    OnApproval,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TesouroAuthorizationIntent {
    FinalAuthorization,
    PreAuthorization,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TesouroOmissionReason {
    VerificationNotRequested,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TesouroWalletType {
    ApplePay,
    GooglePay,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum TesouroSecurityCode {
    Value {
        value: Secret<String>,
    },
    #[serde(rename_all = "camelCase")]
    OmissionReason {
        omission_reason: TesouroOmissionReason,
    },
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TesouroCardWithPanDetails<T: PaymentMethodDataTypes> {
    pub expiration_month: Secret<String>,
    pub expiration_year: Secret<String>,
    pub account_number: RawCardNumber<T>,
    pub payment_entry_mode: TesouroPaymentEntryMode,
    pub security_code: TesouroSecurityCode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storage_intent: Option<TesouroStorageIntent>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TesouroAcquirerTokenDetails {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expiration_month: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expiration_year: Option<Secret<String>>,
    pub token: Secret<String>,
    pub security_code: TesouroSecurityCode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wallet_type: Option<TesouroWalletType>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TesouroNetworkTokenPassThroughDetails {
    pub cryptogram: Secret<String>,
    pub expiration_month: Secret<String>,
    pub expiration_year: Secret<String>,
    pub token_value: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wallet_type: Option<TesouroWalletType>,
    pub ecommerce_indicator: Option<String>,
}

/// Externally-tagged payment method details for CIT/verifyAccount.
/// Variant name is the JSON key; `camelCase` yields `cardWithPanDetails` /
/// `networkTokenPassThroughDetails`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TesouroPaymentMethodDetails<T: PaymentMethodDataTypes> {
    AcquirerTokenDetails(TesouroAcquirerTokenDetails),
    CardWithPanDetails(TesouroCardWithPanDetails<T>),
    NetworkTokenPassThroughDetails(TesouroNetworkTokenPassThroughDetails),
}

/// Externally-tagged payment method details for recurring/MIT (acquirer token).
/// Variant name is the JSON key; `camelCase` yields `acquirerTokenDetails`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TesouroRecurringPaymentMethodDetails<T: PaymentMethodDataTypes> {
    AcquirerTokenDetails(TesouroAcquirerTokenDetails),
    CardWithPanDetails(TesouroCardWithPanDetails<T>),
    NetworkTokenPassThroughDetails(TesouroRecurringNetworkToken),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransactionAmountDetails {
    pub total_amount: FloatMajorUnit,
    pub currency: Currency,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BillToAddress {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address1: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address2: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address3: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub city: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country_code: Option<common_enums::CountryAlpha3>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub postal_code: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<Secret<String>>,
}

impl BillToAddress {
    fn from_payment_flow(data: &PaymentFlowData) -> Self {
        Self {
            address1: data.get_optional_billing_line1(),
            address2: data.get_optional_billing_line2(),
            address3: data.get_optional_billing_line3(),
            city: data.get_optional_billing_city(),
            country_code: data
                .get_optional_billing_country()
                .map(common_enums::CountryAlpha2::from_alpha2_to_alpha3),
            first_name: data.get_optional_billing_first_name(),
            last_name: data.get_optional_billing_last_name(),
            postal_code: data.get_optional_billing_zip(),
            state: data.get_optional_billing_state(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CitReference {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cit_payment_id: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mit_pass_through: Option<TesouroMitPassThrough>,
}

// -------- helpers --------

fn get_valid_transaction_id(id: String) -> Result<String, Error> {
    if id.trim().is_empty() {
        return Err(IntegrationError::MissingRequiredField {
            field_name: "connector_request_reference_id",
            context: integration_ctx("Tesouro requires a stable operation reference for idempotency", "Use a non-empty reference, unique for each operation and unchanged for its retries"),
        }.into());
    }
    if id.len() <= MAX_PAYMENT_REFERENCE_ID_LENGTH {
        Ok(id)
    } else {
        Err(IntegrationError::MaxFieldLengthViolated {
            connector: "Tesouro".to_string(),
            field_name: "transaction_reference".to_string(),
            max_length: MAX_PAYMENT_REFERENCE_ID_LENGTH,
            received_length: id.len(),
            context: integration_ctx(
                "Tesouro reserves space in transactionReference for operation prefixes",
                "Use a connector_request_reference_id of at most 28 bytes and reuse it when retrying the same operation",
            ),
        }
        .into())
    }
}

fn get_card_payment_method<T: PaymentMethodDataTypes>(
    card: &Card<T>,
    is_mandate_payment: bool,
    is_stored_credential: bool,
    auth_type: common_enums::AuthenticationType,
) -> Result<TesouroPaymentMethodDetails<T>, Error> {
    if auth_type == common_enums::AuthenticationType::ThreeDs {
        return Err(IntegrationError::NotSupported {
            message: "Cards 3DS".to_string(),
            connector: "Tesouro",
            context: integration_ctx("Tesouro card authentication is not implemented", "Use NoThreeDs; no authentication result can be forwarded without a provider contract"),
        }
        .into());
    }
    let card_data = TesouroCardWithPanDetails {
        expiration_month: card.get_card_expiry_month_2_digit().change_context(
            IntegrationError::RequestEncodingFailed {
                context: integration_ctx(
                    "Tesouro requires a valid two-digit expiration month",
                    "Supply a card expiry month between 01 and 12",
                ),
            },
        )?,
        expiration_year: card.get_expiry_year_4_digit(),
        account_number: card.card_number.clone(),
        payment_entry_mode: if is_stored_credential {
            TesouroPaymentEntryMode::OnFile
        } else {
            TesouroPaymentEntryMode::Keyed
        },
        security_code: if card.card_cvc.peek().is_empty() {
            TesouroSecurityCode::OmissionReason {
                omission_reason: TesouroOmissionReason::VerificationNotRequested,
            }
        } else {
            TesouroSecurityCode::Value {
                value: card.card_cvc.clone(),
            }
        },
        storage_intent: if is_mandate_payment {
            Some(TesouroStorageIntent::StoreOnFile)
        } else {
            None
        },
    };
    Ok(TesouroPaymentMethodDetails::CardWithPanDetails(card_data))
}

/// Build wallet (Apple Pay) network-token pass-through details from PREDECRYPT data.
/// Used by both the Authorize (CIT) and SetupMandate (verifyAccount) flows.
fn get_apple_pay_payment_method<T: PaymentMethodDataTypes>(
    apple_pay: &ApplePayWalletData,
) -> Result<TesouroPaymentMethodDetails<T>, Error> {
    let apple_pay_data = match &apple_pay.payment_data {
        ApplePayPaymentData::Decrypted(decrypted) => decrypted,
        ApplePayPaymentData::Encrypted(_) => {
            return Err(IntegrationError::NotSupported {
                message: "Encrypted Apple Pay payload".to_string(),
                connector: "Tesouro",
                context: integration_ctx("Tesouro accepts decrypted Apple Pay network tokens", "Decrypt the wallet through Hyperswitch or the merchant before calling Prism; connector decryption is not supported"),
            }
            .into())
        }
    };

    let (expiration_month, expiration_year) = normalize_expiry(
        Some(apple_pay_data.application_expiration_month.clone()),
        Some(apple_pay_data.application_expiration_year.clone()),
    )?;
    let network_token_details = TesouroNetworkTokenPassThroughDetails {
        cryptogram: required_network_token_cryptogram(Some(
            apple_pay_data
                .payment_data
                .online_payment_cryptogram
                .clone(),
        ))?,
        expiration_month,
        expiration_year,
        token_value: apple_pay_data
            .application_primary_account_number
            .get_card_no()
            .into(),
        wallet_type: Some(TesouroWalletType::ApplePay),
        ecommerce_indicator: apple_pay_data.payment_data.eci_indicator.clone(),
    };

    Ok(TesouroPaymentMethodDetails::NetworkTokenPassThroughDetails(
        network_token_details,
    ))
}

/// Build wallet (Google Pay) network-token pass-through details from PREDECRYPT data.
/// Used by both the Authorize (CIT) and SetupMandate (verifyAccount) flows.
fn get_google_pay_payment_method<T: PaymentMethodDataTypes>(
    google_pay: &GooglePayWalletData,
) -> Result<TesouroPaymentMethodDetails<T>, Error> {
    let google_pay_data = match &google_pay.tokenization_data {
        GpayTokenizationData::Decrypted(decrypted) => decrypted,
        GpayTokenizationData::Encrypted(_) => {
            return Err(IntegrationError::NotSupported {
                message: "Encrypted Google Pay payload".to_string(),
                connector: "Tesouro",
                context: integration_ctx("Tesouro accepts decrypted Google Pay network tokens", "Decrypt the wallet through Hyperswitch or the merchant before calling Prism; connector decryption is not supported"),
            }
            .into())
        }
    };

    let (expiration_month, expiration_year) = normalize_expiry(
        Some(google_pay_data.card_exp_month.clone()),
        Some(google_pay_data.card_exp_year.clone()),
    )?;
    let network_token_details = TesouroNetworkTokenPassThroughDetails {
        cryptogram: required_network_token_cryptogram(google_pay_data.cryptogram.clone())?,
        expiration_month,
        expiration_year,
        token_value: google_pay_data
            .application_primary_account_number
            .get_card_no()
            .into(),
        wallet_type: Some(TesouroWalletType::GooglePay),
        ecommerce_indicator: google_pay_data.eci_indicator.clone(),
    };

    Ok(TesouroPaymentMethodDetails::NetworkTokenPassThroughDetails(
        network_token_details,
    ))
}

// =============================================================================
// AccessToken (ServerAuthenticationToken) flow — OAuth2 client_credentials
// =============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct TesouroTokenRequest {
    grant_type: String,
    client_id: Secret<String>,
    client_secret: Secret<String>,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        TesouroRouterData<
            RouterDataV2<
                ServerAuthenticationToken,
                MerchantAuthenticationFlowData,
                ServerAuthenticationTokenRequestData,
                ServerAuthenticationTokenResponseData,
            >,
            T,
        >,
    > for TesouroTokenRequest
{
    type Error = Error;
    fn try_from(
        item: TesouroRouterData<
            RouterDataV2<
                ServerAuthenticationToken,
                MerchantAuthenticationFlowData,
                ServerAuthenticationTokenRequestData,
                ServerAuthenticationTokenResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = TesouroAuthType::try_from(&item.router_data.connector_config)?;
        Ok(Self {
            grant_type: "client_credentials".to_string(),
            client_id: auth.client_id,
            client_secret: auth.client_secret,
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct TesouroAccessTokenResponse {
    access_token: Secret<String>,
    token_type: Option<String>,
    expires_in: Option<i64>,
}

impl<F> TryFrom<ResponseRouterData<TesouroAccessTokenResponse, Self>>
    for RouterDataV2<
        F,
        MerchantAuthenticationFlowData,
        ServerAuthenticationTokenRequestData,
        ServerAuthenticationTokenResponseData,
    >
{
    type Error = ResponseError;
    fn try_from(
        item: ResponseRouterData<TesouroAccessTokenResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            response: Ok(ServerAuthenticationTokenResponseData {
                access_token: item.response.access_token,
                token_type: item.response.token_type,
                expires_in: item.response.expires_in,
            }),
            ..item.router_data
        })
    }
}

// =============================================================================
// SetupMandate (verifyAccount) flow
// =============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TesouroVerifyAccountInput<T: PaymentMethodDataTypes> {
    pub acceptor_id: Secret<String>,
    pub transaction_reference: String,
    pub bill_to_address: BillToAddress,
    pub payment_method_details: TesouroPaymentMethodDetails<T>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TesouroVerifyAccountVariables<T: PaymentMethodDataTypes> {
    pub verify_account_input: TesouroVerifyAccountInput<T>,
}

#[derive(Debug, Serialize)]
pub struct TesouroSetupMandateRequest<T: PaymentMethodDataTypes> {
    query: String,
    variables: TesouroVerifyAccountVariables<T>,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        TesouroRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for TesouroSetupMandateRequest<T>
{
    type Error = Error;
    fn try_from(
        item: TesouroRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        validate_external_authentication(router_data.request.authentication_data.is_some())?;
        validate_partial_authorization(router_data.request.enable_partial_authorization)?;
        let auth = TesouroAuthType::try_from(&router_data.connector_config)?;
        let transaction_reference = get_valid_transaction_id(
            router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
        )?;
        let bill_to_address = BillToAddress::from_payment_flow(&router_data.resource_common_data);
        let payment_method_details = match &router_data.request.payment_method_data {
            PaymentMethodData::Card(card) => get_card_payment_method(
                card,
                true,
                router_data.request.is_stored_credential == Some(true),
                router_data.resource_common_data.auth_type,
            )?,
            PaymentMethodData::Wallet(WalletData::ApplePay(apple_pay)) => {
                get_apple_pay_payment_method(apple_pay)?
            }
            PaymentMethodData::Wallet(WalletData::GooglePay(google_pay)) => {
                get_google_pay_payment_method(google_pay)?
            }
            PaymentMethodData::NetworkToken(token) => {
                TesouroPaymentMethodDetails::NetworkTokenPassThroughDetails(token.try_into()?)
            }
            _ => {
                return Err(IntegrationError::NotImplemented(
                    "Only Card, Apple Pay, Google Pay and NetworkToken payment methods are supported for Tesouro SetupMandate"
                        .to_string(),
                    integration_ctx(
                        "Tesouro account verification requires card or network-token credentials",
                        "Supply card details, a decrypted wallet, or a network token with a fresh cryptogram",
                    ),
                )
                .into())
            }
        };
        Ok(Self {
            query: tesouro_queries::SETUP_MANDATE.to_string(),
            variables: TesouroVerifyAccountVariables {
                verify_account_input: TesouroVerifyAccountInput {
                    acceptor_id: auth.acceptor_id,
                    transaction_reference,
                    bill_to_address,
                    payment_method_details,
                },
            },
        })
    }
}

// =============================================================================
// Authorize (customer-initiated) flow
// =============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthorizeCustomerInitiatedTransactionInput<T: PaymentMethodDataTypes> {
    pub acceptor_id: Secret<String>,
    pub transaction_reference: String,
    pub payment_method_details: TesouroPaymentMethodDetails<T>,
    pub transaction_amount_details: TransactionAmountDetails,
    pub automatic_capture: TesouroAutomaticCapture,
    pub authorization_intent: TesouroAuthorizationIntent,
    pub bill_to_address: BillToAddress,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TesouroAuthorizeVariables<T: PaymentMethodDataTypes> {
    pub authorize_customer_initiated_transaction_input:
        AuthorizeCustomerInitiatedTransactionInput<T>,
}

#[derive(Debug, Serialize)]
pub struct TesouroAuthorizeRequest<T: PaymentMethodDataTypes> {
    query: String,
    variables: TesouroAuthorizeVariables<T>,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        TesouroRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for TesouroAuthorizeRequest<T>
{
    type Error = Error;
    fn try_from(
        item: TesouroRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = TesouroAuthType::try_from(&router_data.connector_config)?;
        let transaction_reference = get_valid_transaction_id(
            router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
        )?;
        validate_external_authentication(router_data.request.authentication_data.is_some())?;
        validate_partial_authorization(router_data.request.enable_partial_authorization)?;
        if router_data.request.enable_overcapture == Some(true) {
            return Err(IntegrationError::NotSupported {
                message: "Direct overcapture".to_string(),
                connector: "Tesouro",
                context: integration_ctx(
                    "Tesouro rejects capture above the authorized balance",
                    "Increment the authorization before capturing a higher amount",
                ),
            }
            .into());
        }
        let auto_capture = router_data.request.is_auto_capture();
        if !auto_capture && router_data.request.capture_method != Some(CaptureMethod::Manual) {
            return Err(IntegrationError::CaptureMethodNotSupported {
                context: integration_ctx(
                    "Tesouro supports automatic or single manual capture for cards, wallets and network tokens",
                    "Use Automatic or Manual; Scheduled and ManualMultiple are not implemented",
                ),
            }
            .into());
        }
        let is_mandate = router_data.request.is_customer_initiated_mandate_payment();

        let saved_reference = router_data
            .request
            .mandate_id
            .as_ref()
            .and_then(|ids| ids.mandate_reference_id.as_ref())
            .and_then(|reference| match reference {
                MandateReferenceId::ConnectorMandateId(reference) => Some(reference),
                _ => None,
            });
        let payment_method_details = if let Some(reference) = saved_reference {
            get_saved_payment_method(
                reference,
                &router_data.request.payment_method_data,
                router_data.request.payment_method_type,
                router_data.resource_common_data.auth_type,
            )?
        } else {
            match &router_data.request.payment_method_data {
            PaymentMethodData::Card(card) => get_card_payment_method(
                card,
                is_mandate,
                router_data.request.is_stored_credential == Some(true),
                router_data.resource_common_data.auth_type,
            )?,
            PaymentMethodData::Wallet(WalletData::ApplePay(apple_pay)) => {
                get_apple_pay_payment_method(apple_pay)?
            }
            PaymentMethodData::Wallet(WalletData::GooglePay(google_pay)) => {
                get_google_pay_payment_method(google_pay)?
            }
            PaymentMethodData::NetworkToken(token) => {
                TesouroPaymentMethodDetails::NetworkTokenPassThroughDetails(token.try_into()?)
            }
            _ => {
                return Err(IntegrationError::NotImplemented(
                    "Only Card, Apple Pay, Google Pay and NetworkToken payment methods are supported for Tesouro Authorize"
                        .to_string(),
                    integration_ctx(
                        "Tesouro authorization requires card or network-token credentials",
                        "Supply card details, a decrypted wallet, or a network token with a fresh cryptogram",
                    ),
                )
                .into())
            }
            }
        };

        let amount = TesouroAmountConvertor::convert(&router_data.request.money)?;

        Ok(Self {
            query: tesouro_queries::AUTHORIZE_TRANSACTION.to_string(),
            variables: TesouroAuthorizeVariables {
                authorize_customer_initiated_transaction_input:
                    AuthorizeCustomerInitiatedTransactionInput {
                        acceptor_id: auth.acceptor_id,
                        transaction_reference,
                        payment_method_details,
                        transaction_amount_details: TransactionAmountDetails {
                            total_amount: amount,
                            currency: router_data.request.money.currency(),
                        },
                        automatic_capture: if auto_capture {
                            TesouroAutomaticCapture::OnApproval
                        } else {
                            TesouroAutomaticCapture::Never
                        },
                        authorization_intent: if auto_capture {
                            TesouroAuthorizationIntent::FinalAuthorization
                        } else {
                            TesouroAuthorizationIntent::PreAuthorization
                        },
                        bill_to_address: BillToAddress::from_payment_flow(
                            &router_data.resource_common_data,
                        ),
                    },
            },
        })
    }
}

// =============================================================================
// RepeatPayment (authorizeRecurring / MIT) flow
// =============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthorizeRecurringTransactionInput<T: PaymentMethodDataTypes> {
    pub acceptor_id: Secret<String>,
    pub transaction_reference: String,
    pub payment_method_details: TesouroRecurringPaymentMethodDetails<T>,
    pub transaction_amount_details: TransactionAmountDetails,
    pub automatic_capture: TesouroAutomaticCapture,
    pub bill_to_address: BillToAddress,
    pub cit_reference: CitReference,
    pub original_purchase_date: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TesouroRecurringVariables<T: PaymentMethodDataTypes> {
    pub authorize_recurring_input: AuthorizeRecurringTransactionInput<T>,
}

#[derive(Debug, Serialize)]
pub struct TesouroRepeatPaymentRequest<T: PaymentMethodDataTypes> {
    query: String,
    variables: TesouroRepeatPaymentVariables<T>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
enum TesouroRepeatPaymentVariables<T: PaymentMethodDataTypes> {
    CustomerInitiated(TesouroAuthorizeVariables<T>),
    MerchantInitiated(TesouroRecurringVariables<T>),
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TesouroMandateMetadata {
    /// CIT `activityDate`, replayed as `originalPurchaseDate` on the MIT. Optional because the
    /// Authorize response carries it as `Option<String>`; the expiry below must survive a
    /// response that omits it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(alias = "originalPurchaseDate")]
    pub activity_date: Option<String>,
    /// Expiry of the credential backing the acquirer token, captured at CIT/SetupMandate time.
    /// Tesouro's `authorizeRecurring` requires `expirationMonth`/`expirationYear`, and a
    /// wallet-backed MIT cannot recover them from `additional_payment_data` (card-only), so the
    /// mandate metadata is the only carrier. Optional so metadata stored before this field
    /// existed still deserializes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expiration_month: Option<Secret<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expiration_year: Option<Secret<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wallet_type: Option<TesouroWalletType>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TesouroOriginalPurchaseDate {
    #[serde(alias = "originalPurchaseDate")]
    activity_date: Option<String>,
}

fn recurring_mandate_metadata<T: PaymentMethodDataTypes>(
    request: &RepeatPaymentData<T>,
) -> Result<TesouroMandateMetadata, Error> {
    let stored_metadata = match &request.mandate_reference {
        MandateReferenceId::ConnectorMandateId(reference) => reference.get_mandate_metadata(),
        _ => request
            .recurring_mandate_payment_data
            .as_ref()
            .and_then(|data| data.mandate_metadata.clone()),
    };
    let mut metadata = stored_metadata
        .map(|source| to_connector_meta_from_secret::<TesouroMandateMetadata>(Some(source)))
        .transpose()
        .change_context(IntegrationError::InvalidConnectorConfig {
            config: "mandate_metadata",
            context: integration_ctx(
                "Tesouro mandate metadata could not be read",
                "Use the metadata returned by the original CIT or verification for the stored credential",
            ),
        })?
        .unwrap_or_default();
    for source in [
        request.connector_feature_data.as_ref(),
        request.metadata.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        if metadata.activity_date.is_some() {
            break;
        }
        let fallback: TesouroOriginalPurchaseDate = to_connector_meta_from_secret(Some(source.clone()))
            .change_context(IntegrationError::InvalidDataFormat {
                field_name: "original_purchase_date",
                context: integration_ctx(
                    "Tesouro recurring charges require the original CIT date",
                    "Supply activityDate or originalPurchaseDate as a YYYY-MM-DD string in connector_feature_data or request metadata",
                ),
            })?;
        metadata.activity_date = fallback.activity_date;
    }
    Ok(metadata)
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        TesouroRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for TesouroRepeatPaymentRequest<T>
{
    type Error = Error;
    fn try_from(
        item: TesouroRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        validate_external_authentication(router_data.request.authentication_data.is_some())?;
        validate_partial_authorization(router_data.request.enable_partial_authorization)?;
        let auth = TesouroAuthType::try_from(&router_data.connector_config)?;
        let transaction_reference = get_valid_transaction_id(
            router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
        )?;

        let request = &router_data.request;
        if !request.is_auto_capture() && request.capture_method != Some(CaptureMethod::Manual) {
            return Err(IntegrationError::CaptureMethodNotSupported {
                context: integration_ctx(
                    "Tesouro recurring card and wallet payments support automatic or single manual capture",
                    "Use Automatic or Manual; Scheduled and ManualMultiple are not supported",
                ),
            }
            .into());
        }
        if request.off_session == Some(false) {
            let reference = match &request.mandate_reference {
                MandateReferenceId::ConnectorMandateId(reference) => reference,
                _ => return Err(IntegrationError::NotSupported {
                    message: "On-session network-reference charge".to_string(), connector: "Tesouro",
                    context: integration_ctx("A network reference describes an MIT; fresh card or wallet customer-initiated payments use Authorize", "Use Authorize with card or decrypted wallet data, or supply a connector mandate for an on-session token charge"),
                }.into()),
            };
            return Ok(Self {
                query: tesouro_queries::AUTHORIZE_TRANSACTION.to_string(),
                variables: TesouroRepeatPaymentVariables::CustomerInitiated(
                    TesouroAuthorizeVariables {
                        authorize_customer_initiated_transaction_input:
                            AuthorizeCustomerInitiatedTransactionInput {
                                acceptor_id: auth.acceptor_id,
                                transaction_reference,
                                payment_method_details: get_saved_payment_method(
                                    reference,
                                    &request.payment_method_data,
                                    request.payment_method_type,
                                    router_data.resource_common_data.auth_type,
                                )?,
                                transaction_amount_details: TransactionAmountDetails {
                                    total_amount: TesouroAmountConvertor::convert(&request.money)?,
                                    currency: request.money.currency(),
                                },
                                automatic_capture: if request.is_auto_capture() {
                                    TesouroAutomaticCapture::OnApproval
                                } else {
                                    TesouroAutomaticCapture::Never
                                },
                                authorization_intent: if request.is_auto_capture() {
                                    TesouroAuthorizationIntent::FinalAuthorization
                                } else {
                                    TesouroAuthorizationIntent::PreAuthorization
                                },
                                bill_to_address: BillToAddress::from_payment_flow(
                                    &router_data.resource_common_data,
                                ),
                            },
                    },
                ),
            });
        }
        let metadata = recurring_mandate_metadata(request)?;
        let original_purchase_date = get_original_purchase_date(&metadata)?;
        let wallet_type =
            get_wallet_type(&request.payment_method_data, request.payment_method_type)
                .or(metadata.wallet_type);
        let (payment_method_details, cit_reference) = match &request.mandate_reference {
            MandateReferenceId::ConnectorMandateId(reference) => {
                let token =
                    required_text(reference.get_connector_mandate_id(), "connector_mandate_id")?;
                let cit_payment_id = required_text(
                    reference.get_connector_mandate_request_reference_id(),
                    "connector_mandate_request_reference_id",
                )?;
                let (mut month, mut year) = get_credential_expiry(&request.payment_method_data);
                if let Some(domain_types::types::AdditionalPaymentData::Card(card)) =
                    &request.additional_payment_data
                {
                    month = month.or_else(|| card.card_exp_month.clone());
                    year = year.or_else(|| card.card_exp_year.clone());
                }
                let (expiration_month, expiration_year) = normalize_expiry(
                    month.or_else(|| metadata.expiration_month.clone()),
                    year.or_else(|| metadata.expiration_year.clone()),
                )?;
                (
                    TesouroRecurringPaymentMethodDetails::AcquirerTokenDetails(
                        TesouroAcquirerTokenDetails {
                            expiration_month: Some(expiration_month),
                            expiration_year: Some(expiration_year),
                            token: token.into(),
                            security_code: TesouroSecurityCode::OmissionReason {
                                omission_reason: TesouroOmissionReason::VerificationNotRequested,
                            },
                            wallet_type,
                        },
                    ),
                    CitReference {
                        cit_payment_id: Some(cit_payment_id.into()),
                        mit_pass_through: None,
                    },
                )
            }
            MandateReferenceId::NetworkMandateId(reference)
                if matches!(
                    request.payment_method_data,
                    PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
                        | PaymentMethodData::NetworkToken(_)
                ) =>
            {
                (
                    TesouroRecurringPaymentMethodDetails::NetworkTokenPassThroughDetails(
                        get_recurring_network_token(&request.payment_method_data, wallet_type)?,
                    ),
                    network_cit_reference(&reference.network_transaction_id)?,
                )
            }
            MandateReferenceId::NetworkMandateId(reference) => {
                let (account_number, month, year) =
                    match &request.payment_method_data {
                        PaymentMethodData::Card(card) => (
                            card.card_number.clone(),
                            card.card_exp_month.clone(),
                            card.card_exp_year.clone(),
                        ),
                        PaymentMethodData::CardDetailsForNetworkTransactionId(card) => (
                            card.card_number.clone(),
                            card.card_exp_month.clone(),
                            card.card_exp_year.clone(),
                        ),
                        _ => return Err(IntegrationError::MissingRequiredField {
                            field_name: "payment_method_data.card",
                            context: integration_ctx(
                                "A network transaction ID is a reference, not a payment credential",
                                "Supply the saved card with NetworkMandateId",
                            ),
                        }
                        .into()),
                    };
                let (expiration_month, expiration_year) =
                    normalize_expiry(Some(month), Some(year))?;
                (
                    TesouroRecurringPaymentMethodDetails::CardWithPanDetails(
                        TesouroCardWithPanDetails {
                            account_number,
                            expiration_month,
                            expiration_year,
                            payment_entry_mode: TesouroPaymentEntryMode::OnFile,
                            security_code: TesouroSecurityCode::OmissionReason {
                                omission_reason: TesouroOmissionReason::VerificationNotRequested,
                            },
                            storage_intent: None,
                        },
                    ),
                    network_cit_reference(&reference.network_transaction_id)?,
                )
            }
            MandateReferenceId::NetworkTokenWithNTI(reference) => (
                TesouroRecurringPaymentMethodDetails::NetworkTokenPassThroughDetails(
                    get_recurring_network_token(&request.payment_method_data, wallet_type)?,
                ),
                network_cit_reference(&reference.network_transaction_id)?,
            ),
        };
        Ok(Self {
            query: tesouro_queries::AUTHORIZE_RECURRING.to_string(),
            variables: TesouroRepeatPaymentVariables::MerchantInitiated(
                TesouroRecurringVariables {
                    authorize_recurring_input: AuthorizeRecurringTransactionInput {
                        acceptor_id: auth.acceptor_id,
                        transaction_reference,
                        payment_method_details,
                        transaction_amount_details: TransactionAmountDetails {
                            total_amount: TesouroAmountConvertor::convert(&request.money)?,
                            currency: request.money.currency(),
                        },
                        automatic_capture: if request.is_auto_capture() {
                            TesouroAutomaticCapture::OnApproval
                        } else {
                            TesouroAutomaticCapture::Never
                        },
                        bill_to_address: BillToAddress::from_payment_flow(
                            &router_data.resource_common_data,
                        ),
                        cit_reference,
                        original_purchase_date,
                    },
                },
            ),
        })
    }
}

// =============================================================================
// PSync (paymentTransaction) flow
// =============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TesouroSyncVariables {
    pub payment_transaction_id: String,
}

#[derive(Debug, Serialize)]
pub struct TesouroSyncRequest {
    query: String,
    variables: TesouroSyncVariables,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        TesouroRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for TesouroSyncRequest
{
    type Error = Error;
    fn try_from(
        item: TesouroRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let payment_transaction_id = item
            .router_data
            .request
            .connector_transaction_id
            .get_connector_transaction_id()
            .change_context(IntegrationError::MissingConnectorTransactionID {
                context: Default::default(),
            })?;
        Ok(Self {
            query: tesouro_queries::SYNC_TRANSACTION.to_string(),
            variables: TesouroSyncVariables {
                payment_transaction_id,
            },
        })
    }
}

// =============================================================================
// Response types (shared)
// =============================================================================

#[derive(Debug, Deserialize, Serialize)]
pub struct TesouroApiErrorResponse {
    errors: Vec<TesouroApiErrorData>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct TesouroApiErrorData {
    message: String,
    /// Machine-readable `code` / `reason`, same shape as [`TesouroGraphQlError`]. GraphQL APIs
    /// conventionally return errors with HTTP 200, so this — not `build_error_response`, which
    /// only runs on a non-2xx status — is the path that fires in practice; without it every
    /// in-band error would surface as `NO_ERROR_CODE`.
    extensions: Option<TesouroGraphQlErrorExtensions>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct TesouroTokenDetails {
    token: Option<Secret<String>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TesouroTransactionErrorData {
    pub message: String,
    pub processor_response_code: Option<String>,
    pub transaction_id: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TesouroTransactionMetadata {
    pub payment_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity_date: Option<String>,
}

// ---- error response for HTTP/build_error_response path ----

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TesouroGraphQlErrorResponse {
    pub errors: Vec<TesouroGraphQlError>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TesouroGraphQlError {
    pub message: String,
    pub extensions: Option<TesouroGraphQlErrorExtensions>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TesouroGraphQlErrorExtensions {
    pub code: Option<String>,
    pub reason: Option<String>,
}

// ---- helpers to build responses ----

/// Expiry of the card/wallet credential in the request, when the flow carries one in the clear.
/// Persisted into the mandate metadata so a later MIT can populate Tesouro's required
/// `expirationMonth`/`expirationYear` even when the MIT request itself has no credential data.
fn get_credential_expiry<T: PaymentMethodDataTypes>(
    payment_method_data: &PaymentMethodData<T>,
) -> (Option<Secret<String>>, Option<Secret<String>>) {
    match payment_method_data {
        PaymentMethodData::Card(card) => (
            // Not propagated: the request transformers already derive this month and fail the
            // call if it is malformed, so by the time a response is being mapped the card has
            // been accepted by Tesouro. Failing here would orphan a token the connector has
            // already stored. Logged so a dropped expiry is never silent.
            card.get_card_expiry_month_2_digit()
                .inspect_err(|error| {
                    tracing::warn!(
                        ?error,
                        "Tesouro: could not derive 2-digit card expiry month for mandate \
                         metadata; the stored mandate will carry no expiry"
                    );
                })
                .ok(),
            Some(card.get_expiry_year_4_digit()),
        ),
        PaymentMethodData::CardDetailsForNetworkTransactionId(card) => (
            Some(card.card_exp_month.clone()),
            Some(card.card_exp_year.clone()),
        ),
        PaymentMethodData::NetworkToken(token) => (
            Some(token.token_exp_month.clone()),
            Some(token.token_exp_year.clone()),
        ),
        PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(token) => (
            Some(token.token_exp_month.clone()),
            Some(token.token_exp_year.clone()),
        ),
        PaymentMethodData::Wallet(WalletData::ApplePay(apple_pay)) => {
            match &apple_pay.payment_data {
                ApplePayPaymentData::Decrypted(decrypted) => (
                    Some(decrypted.get_expiry_month()),
                    Some(decrypted.get_four_digit_expiry_year()),
                ),
                ApplePayPaymentData::Encrypted(_) => (None, None),
            }
        }
        PaymentMethodData::Wallet(WalletData::GooglePay(google_pay)) => {
            match &google_pay.tokenization_data {
                GpayTokenizationData::Decrypted(decrypted) => (
                    Some(decrypted.card_exp_month.clone()),
                    decrypted
                        .get_four_digit_expiry_year()
                        .inspect_err(|error| {
                            tracing::warn!(
                                ?error,
                                "Tesouro: could not expand Google Pay expiry year for mandate \
                                 metadata; the stored mandate will carry no expiry"
                            );
                        })
                        .ok(),
                ),
                GpayTokenizationData::Encrypted(_) => (None, None),
            }
        }
        _ => (None, None),
    }
}

/// Credential expiry to persist when a *RepeatPayment* response re-emits a mandate.
///
/// An MIT's `payment_method_data` is `MandatePayment`, so [`get_credential_expiry`] yields
/// `(None, None)` for it. Re-emitting the mandate from that would replace the stored
/// `{activityDate, expirationMonth, expirationYear}` with `{activityDate}` alone — and the
/// *next* MIT would then find no expiry in the metadata and, for a wallet mandate, none in
/// `additional_payment_data` either (it is card-only), so `authorizeRecurring` would reject it
/// with `Field "expirationMonth" of required type "NumericMonth!" was not provided`.
///
/// Carry the inbound mandate metadata's expiry forward instead, falling back to the request's
/// own credential for an MIT that does carry one in the clear.
fn repeat_payment_credential_expiry<T: PaymentMethodDataTypes>(
    request: &RepeatPaymentData<T>,
) -> (Option<Secret<String>>, Option<Secret<String>>) {
    let (stored_month, stored_year) = match &request.mandate_reference {
        MandateReferenceId::ConnectorMandateId(mandate_ref) => mandate_ref
            .get_mandate_metadata()
            .and_then(|metadata| {
                to_connector_meta_from_secret::<TesouroMandateMetadata>(Some(metadata)).ok()
            })
            .map_or((None, None), |metadata| {
                (metadata.expiration_month, metadata.expiration_year)
            }),
        _ => (None, None),
    };
    let (request_month, request_year) = get_credential_expiry(&request.payment_method_data);
    (stored_month.or(request_month), stored_year.or(request_year))
}

fn build_mandate_reference(
    token_details: Option<TesouroTokenDetails>,
    payment_id: Option<String>,
    activity_date: Option<String>,
    credential_expiry: (Option<Secret<String>>, Option<Secret<String>>),
    wallet_type: Option<TesouroWalletType>,
) -> Option<MandateReference> {
    // Only surface a mandate when the connector actually returned a token to store; a
    // MandateReference with a `None` connector_mandate_id is unusable for later MITs.
    let connector_mandate_id = token_details
        .and_then(|token_details| token_details.token)
        .map(|token| token.expose());
    connector_mandate_id.map(|connector_mandate_id| {
        let (expiration_month, expiration_year) = credential_expiry;
        // Store the metadata whenever *any* of the three values is available. Gating the whole
        // object on `activity_date` would drop the credential expiry on an approval where
        // Tesouro omits `activityDate` (it is optional on the Authorize response), and the
        // later MIT would then fail Tesouro's required `expirationMonth`/`expirationYear`.
        let mandate_metadata = (activity_date.is_some()
            || expiration_month.is_some()
            || expiration_year.is_some()
            || wallet_type.is_some())
        .then(|| {
            SecretSerdeValue::new(serde_json::json!(TesouroMandateMetadata {
                activity_date,
                expiration_month,
                expiration_year,
                wallet_type,
            }))
        });
        MandateReference {
            connector_mandate_id: Some(connector_mandate_id.into()),
            payment_method_id: None,
            connector_mandate_request_reference_id: payment_id.map(Into::into),
            mandate_metadata,
        }
    })
}

fn in_band_error<R>(
    errors: &[TesouroTransactionErrorData],
    http_code: u16,
    attempt_status: Option<FlowStatus>,
) -> Result<R, ErrorResponse> {
    let error = errors.first();
    let message = error
        .map(|e| e.message.clone())
        .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string());
    Err(ErrorResponse {
        code: error
            .and_then(|e| e.processor_response_code.clone())
            .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
        message: message.clone(),
        reason: Some(message),
        status_code: http_code,
        attempt_status,
        connector_transaction_id: error.and_then(|e| e.transaction_id.clone()),
        network_advice_code: None,
        network_decline_code: None,
        network_error_message: None,
        typed_connector_response: None,
        raw_connector_response: None,
        raw_connector_request: None,
        typed_connector_request: None,
    })
}

fn top_level_error<R>(
    error_response: &TesouroApiErrorResponse,
    http_code: u16,
    attempt_status: Option<FlowStatus>,
) -> Result<R, ErrorResponse> {
    let message = error_response
        .errors
        .iter()
        .map(|error| error.message.clone())
        .collect::<Vec<String>>()
        .join(" ");
    let message = if message.is_empty() {
        NO_ERROR_MESSAGE.to_string()
    } else {
        message
    };
    let extensions = error_response
        .errors
        .first()
        .and_then(|error| error.extensions.clone());
    Err(ErrorResponse {
        code: extensions
            .as_ref()
            .and_then(|ext| ext.code.clone())
            .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
        message: message.clone(),
        reason: extensions
            .as_ref()
            .and_then(|ext| ext.reason.clone())
            .or(Some(message)),
        status_code: http_code,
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

fn success_transaction_response(
    transaction_id: String,
    payment_id: Option<String>,
    activity_date: Option<String>,
    mandate_reference: Option<MandateReference>,
    http_code: u16,
) -> PaymentsResponseData {
    let connector_metadata = payment_id.map(|payment_id| {
        serde_json::json!(TesouroTransactionMetadata {
            payment_id,
            activity_date,
        })
    });
    PaymentsResponseData::TransactionResponse {
        resource_id: ResponseId::ConnectorTransactionId(transaction_id),
        redirection_data: None,
        mandate_reference: mandate_reference.map(Box::new),
        connector_metadata,
        network_txn_id: None,
        network_txn_link_id: None,
        connector_response_reference_id: None,
        incremental_authorization_allowed: None,
        status_code: http_code,
        splits: None,
        payment_account_reference: None,
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TesouroVerifyAccountData {
    verify_account: TesouroOperationPayload,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TesouroAuthorizeData {
    #[serde(alias = "authorizeRecurring")]
    authorize_customer_initiated_transaction: TesouroOperationPayload,
}

pub type TesouroSetupMandateResponse = TesouroApiResponse<TesouroVerifyAccountData>;
pub type TesouroAuthorizeResponse = TesouroApiResponse<TesouroAuthorizeData>;
pub type TesouroRepeatPaymentResponse = TesouroAuthorizeResponse;

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<TesouroSetupMandateResponse, Self>>
    for RouterDataV2<
        SetupMandate,
        PaymentFlowData,
        SetupMandateRequestData<T>,
        PaymentsResponseData,
    >
{
    type Error = ResponseError;
    fn try_from(
        item: ResponseRouterData<TesouroSetupMandateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let (transaction, errors) = item
            .response
            .data
            .map(|data| (data.verify_account.transaction, data.verify_account.errors))
            .unwrap_or_default();
        let result = resolve_transaction(
            transaction,
            errors,
            item.response.errors,
            item.http_code,
            TesouroResponseKind::Verification,
        )?;
        let (status, response) = result.into_payment_outcome(
            TesouroLifecycleFlow::Verification,
            get_credential_expiry(&item.router_data.request.payment_method_data),
            get_wallet_type(
                &item.router_data.request.payment_method_data,
                item.router_data.request.payment_method_type,
            ),
            item.http_code,
        );
        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<TesouroAuthorizeResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = ResponseError;
    fn try_from(
        item: ResponseRouterData<TesouroAuthorizeResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let auto_capture = item.router_data.request.is_auto_capture();
        let (transaction, errors) = item
            .response
            .data
            .map(|data| {
                (
                    data.authorize_customer_initiated_transaction.transaction,
                    data.authorize_customer_initiated_transaction.errors,
                )
            })
            .unwrap_or_default();
        let result = resolve_transaction(
            transaction,
            errors,
            item.response.errors,
            item.http_code,
            TesouroResponseKind::Authorization,
        )?;
        let (status, mut response) = result.into_payment_outcome(
            TesouroLifecycleFlow::Authorize { auto_capture },
            authorize_credential_expiry(&item.router_data.request),
            get_wallet_type(
                &item.router_data.request.payment_method_data,
                item.router_data.request.payment_method_type,
            )
            .or_else(|| {
                item.router_data
                    .request
                    .mandate_id
                    .as_ref()
                    .and_then(|ids| ids.mandate_reference_id.as_ref())
                    .and_then(mandate_wallet_type)
            }),
            item.http_code,
        );
        if let Ok(PaymentsResponseData::TransactionResponse {
            incremental_authorization_allowed,
            ..
        }) = &mut response
        {
            *incremental_authorization_allowed = Some(!auto_capture);
        }
        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<TesouroRepeatPaymentResponse, Self>>
    for RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = ResponseError;
    fn try_from(
        item: ResponseRouterData<TesouroRepeatPaymentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let auto_capture = item.router_data.request.is_auto_capture();
        let (transaction, errors) = item
            .response
            .data
            .map(|data| {
                (
                    data.authorize_customer_initiated_transaction.transaction,
                    data.authorize_customer_initiated_transaction.errors,
                )
            })
            .unwrap_or_default();
        let result = resolve_transaction(
            transaction,
            errors,
            item.response.errors,
            item.http_code,
            TesouroResponseKind::Authorization,
        )?;
        let (status, mut response) = result.into_payment_outcome(
            TesouroLifecycleFlow::Authorize { auto_capture },
            repeat_payment_credential_expiry(&item.router_data.request),
            get_wallet_type(
                &item.router_data.request.payment_method_data,
                item.router_data.request.payment_method_type,
            )
            .or_else(|| mandate_wallet_type(&item.router_data.request.mandate_reference)),
            item.http_code,
        );
        if let Ok(PaymentsResponseData::TransactionResponse {
            incremental_authorization_allowed,
            ..
        }) = &mut response
        {
            *incremental_authorization_allowed = Some(!auto_capture);
        }
        let is_customer_initiated = item.router_data.request.off_session == Some(false);
        if !is_customer_initiated {
            if let (
                MandateReferenceId::ConnectorMandateId(reference),
                Ok(PaymentsResponseData::TransactionResponse {
                    mandate_reference: Some(mandate),
                    ..
                }),
            ) = (&item.router_data.request.mandate_reference, &mut response)
            {
                mandate.connector_mandate_request_reference_id = reference
                    .get_connector_mandate_request_reference_id()
                    .map(Secret::new);
                mandate.mandate_metadata = reference.get_mandate_metadata();
            }
        }
        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

// =============================================================================
// PSync response
// =============================================================================

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TesouroSyncData {
    payment_transaction: Option<TesouroPaymentTransactionResponse>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TesouroPaymentTransactionResponse {
    pub id: String,
    pub payment_id: Option<String>,
    #[serde(rename = "__typename")]
    #[serde(default)]
    pub typename: TesouroSyncStatus,
    pub transaction_type: Option<String>,
    pub processor_response_code: Option<String>,
    pub processor_response_message: Option<String>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub enum TesouroSyncStatus {
    AcceptedSale,
    ApprovedAuthorization,
    ApprovedCapture,
    ApprovedReversal,
    DeclinedAuthorization,
    DeclinedCapture,
    DeclinedReversal,
    GenericPaymentTransaction,
    Authorization,
    Capture,
    Reversal,
    Sale,
    #[default]
    #[serde(other)]
    Unknown,
}

pub type TesouroSyncResponse = TesouroApiResponse<TesouroSyncData>;

fn map_sync_status(
    status: &TesouroSyncStatus,
    auto_capture: bool,
    previous_status: AttemptStatus,
) -> AttemptStatus {
    match status {
        TesouroSyncStatus::AcceptedSale
        | TesouroSyncStatus::ApprovedCapture
        | TesouroSyncStatus::Sale => AttemptStatus::Charged,
        TesouroSyncStatus::ApprovedAuthorization => {
            if auto_capture {
                AttemptStatus::Charged
            } else {
                AttemptStatus::Authorized
            }
        }
        TesouroSyncStatus::DeclinedAuthorization => {
            // Mirror the Authorize-flow decline mapping: an auto-capture (sale) decline is a
            // terminal payment `Failure`, while an auth-only decline is `AuthorizationFailed`.
            if auto_capture {
                AttemptStatus::Failure
            } else {
                AttemptStatus::AuthorizationFailed
            }
        }
        TesouroSyncStatus::ApprovedReversal => AttemptStatus::Voided,
        TesouroSyncStatus::DeclinedCapture => AttemptStatus::CaptureFailed,
        TesouroSyncStatus::DeclinedReversal => AttemptStatus::VoidFailed,
        TesouroSyncStatus::GenericPaymentTransaction => previous_status,
        TesouroSyncStatus::Authorization => AttemptStatus::Authorizing,
        TesouroSyncStatus::Capture => AttemptStatus::CaptureInitiated,
        TesouroSyncStatus::Reversal => AttemptStatus::VoidInitiated,
        TesouroSyncStatus::Unknown => {
            tracing::warn!(
                "Tesouro PSync returned an unmapped paymentTransaction __typename; holding the \
                 previous attempt status"
            );
            previous_status
        }
    }
}

impl TryFrom<ResponseRouterData<TesouroSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = ResponseError;
    fn try_from(item: ResponseRouterData<TesouroSyncResponse, Self>) -> Result<Self, Self::Error> {
        let previous_status = item.router_data.resource_common_data.status;
        let auto_capture = item.router_data.request.is_auto_capture();
        let transaction = item.response.data.and_then(|data| data.payment_transaction);
        let (status, response) = if let Some(errors) =
            item.response.errors.filter(|errors| !errors.is_empty())
        {
            (
                previous_status,
                top_level_error(
                    &TesouroApiErrorResponse { errors },
                    item.http_code,
                    Some(FlowStatus::Payment(previous_status)),
                ),
            )
        } else if let Some(transaction) = transaction {
            let status = transaction.payment_status(auto_capture, previous_status);
            let response = if domain_types::utils::is_payment_failure(status)
                || transaction.processor_response_code.as_deref() == Some("A0001")
            {
                in_band_error(
                    &[TesouroTransactionErrorData {
                        message: transaction
                            .processor_response_message
                            .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                        processor_response_code: transaction.processor_response_code,
                        transaction_id: Some(transaction.id),
                    }],
                    item.http_code,
                    Some(FlowStatus::Payment(status)),
                )
            } else {
                Ok(success_transaction_response(
                    transaction.id,
                    transaction.payment_id,
                    None,
                    None,
                    item.http_code,
                ))
            };
            (status, response)
        } else {
            return Err(ConnectorError::unexpected_response_error_with_context(
                item.http_code, Some("Tesouro paymentTransaction lookup returned no transaction; retain the prior status and reconcile using the operation ID".to_string()),
            ).into());
        };
        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

#[derive(Debug, Serialize)]
pub struct TesouroCaptureRequest {
    query: &'static str,
    variables: TesouroCaptureVariables,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TesouroCaptureVariables {
    capture_authorization_input: TesouroPaymentAmountInput,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TesouroPaymentAmountInput {
    acceptor_id: Secret<String>,
    payment_id: String,
    transaction_reference: String,
    transaction_amount_details: TransactionAmountDetails,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        TesouroRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for TesouroCaptureRequest
{
    type Error = Error;

    fn try_from(
        item: TesouroRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;
        if router_data.request.is_multiple_capture()
            || router_data.request.capture_method == Some(CaptureMethod::ManualMultiple)
        {
            return Err(IntegrationError::CaptureMethodNotSupported {
                context: integration_ctx(
                    "Tesouro multiple captures require totalCaptureCount, which is not implemented",
                    "Send a single capture without multiple_capture_data; do not use ManualMultiple",
                ),
            }.into());
        }
        let auth = TesouroAuthType::try_from(&router_data.connector_config)?;
        let payment_id = get_payment_id(router_data.request.connector_feature_data)?;
        let reference = get_valid_transaction_id(
            router_data
                .resource_common_data
                .connector_request_reference_id,
        )?;
        Ok(Self {
            query: tesouro_queries::CAPTURE_TRANSACTION,
            variables: TesouroCaptureVariables {
                capture_authorization_input: TesouroPaymentAmountInput {
                    acceptor_id: auth.acceptor_id,
                    payment_id,
                    transaction_reference: format!("capture_{reference}"),
                    transaction_amount_details: TransactionAmountDetails {
                        total_amount: TesouroAmountConvertor::convert(
                            &router_data.request.capture_money,
                        ).change_context(IntegrationError::AmountConversionFailed {
                            context: integration_ctx(
                                "Tesouro capture amount could not be converted to major currency units",
                                "Provide capture_money in the currency's minor units and use a supported currency",
                            ),
                        })?,
                        currency: router_data.request.capture_money.currency(),
                    },
                },
            },
        })
    }
}

#[derive(Debug, Serialize)]
pub struct TesouroVoidRequest {
    query: &'static str,
    variables: TesouroVoidVariables,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TesouroVoidVariables {
    reverse_transaction_input: ReverseTransactionInput,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReverseTransactionInput {
    acceptor_id: Secret<String>,
    transaction_id: String,
    transaction_reference: String,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        TesouroRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for TesouroVoidRequest
{
    type Error = Error;

    fn try_from(
        item: TesouroRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = item.router_data;
        let auth = TesouroAuthType::try_from(&router_data.connector_config)?;
        if router_data.request.connector_transaction_id.is_empty() {
            return Err(IntegrationError::MissingConnectorTransactionID {
                context: integration_ctx(
                    "Tesouro void requires the authorization transactionId",
                    "Pass the authorization's connector_transaction_id; do not pass its paymentId",
                ),
            }
            .into());
        }
        let reference = get_valid_transaction_id(
            router_data
                .resource_common_data
                .connector_request_reference_id,
        )?;
        Ok(Self {
            query: tesouro_queries::VOID_TRANSACTION,
            variables: TesouroVoidVariables {
                reverse_transaction_input: ReverseTransactionInput {
                    acceptor_id: auth.acceptor_id,
                    transaction_id: router_data.request.connector_transaction_id,
                    transaction_reference: format!("rev_{reference}"),
                },
            },
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct TesouroApiResponse<T> {
    data: Option<T>,
    errors: Option<Vec<TesouroApiErrorData>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TesouroCaptureResponseData {
    capture_authorization: TesouroCapturePayload,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct TesouroCapturePayload {
    capture_authorization_response: Option<TesouroTransactionResponse>,
    errors: Option<Vec<TesouroTransactionErrorData>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TesouroVoidResponseData {
    reverse_transaction: TesouroVoidPayload,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct TesouroVoidPayload {
    reverse_transaction_response: Option<TesouroTransactionResponse>,
    errors: Option<Vec<TesouroTransactionErrorData>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct TesouroTransactionResponse {
    transaction_id: String,
    payment_id: String,
    processor_response_code: String,
    message: String,
    network_response_details: Option<TesouroNetworkResponseDetails>,
    token_details: Option<TesouroTokenDetails>,
    activity_date: Option<String>,
    network_transaction_id: Option<String>,
    advice: Option<TesouroAdvice>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct TesouroNetworkResponseDetails {
    network_response_code: Option<String>,
}

pub type TesouroCaptureResponse = TesouroApiResponse<TesouroCaptureResponseData>;
pub type TesouroVoidResponse = TesouroApiResponse<TesouroVoidResponseData>;

#[derive(Clone, Copy)]
enum TesouroLifecycleFlow {
    Authorize { auto_capture: bool },
    Verification,
    Capture,
    Void,
}

impl TesouroLifecycleFlow {
    fn success_status(self) -> AttemptStatus {
        match self {
            Self::Authorize { auto_capture: true } | Self::Verification | Self::Capture => {
                AttemptStatus::Charged
            }
            Self::Authorize {
                auto_capture: false,
            } => AttemptStatus::Authorized,
            Self::Void => AttemptStatus::Voided,
        }
    }

    fn pending_status(self) -> AttemptStatus {
        match self {
            Self::Authorize { .. } | Self::Verification => AttemptStatus::Pending,
            Self::Capture => AttemptStatus::CaptureInitiated,
            Self::Void => AttemptStatus::VoidInitiated,
        }
    }

    fn failure_status(self) -> AttemptStatus {
        match self {
            Self::Authorize { auto_capture: true } | Self::Verification => AttemptStatus::Failure,
            Self::Authorize {
                auto_capture: false,
            } => AttemptStatus::AuthorizationFailed,
            Self::Capture => AttemptStatus::CaptureFailed,
            Self::Void => AttemptStatus::VoidFailed,
        }
    }

    fn handle_response(
        self,
        transaction: Option<TesouroTransactionResponse>,
        errors: Option<Vec<TesouroTransactionErrorData>>,
        root_errors: Option<Vec<TesouroApiErrorData>>,
        http_code: u16,
    ) -> Result<PaymentOutcome, ResponseError> {
        let result = resolve_transaction(
            transaction,
            errors,
            root_errors,
            http_code,
            match self {
                Self::Capture => TesouroResponseKind::Capture,
                _ => TesouroResponseKind::Payment,
            },
        )?;
        Ok(result.into_payment_outcome(self, (None, None), None, http_code))
    }
}

impl TryFrom<ResponseRouterData<TesouroCaptureResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = ResponseError;

    fn try_from(
        item: ResponseRouterData<TesouroCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let (transaction, errors) = item
            .response
            .data
            .map(|data| {
                (
                    data.capture_authorization.capture_authorization_response,
                    data.capture_authorization.errors,
                )
            })
            .unwrap_or_default();
        let (status, response) = TesouroLifecycleFlow::Capture.handle_response(
            transaction,
            errors,
            item.response.errors,
            item.http_code,
        )?;
        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

impl TryFrom<ResponseRouterData<TesouroVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = ResponseError;

    fn try_from(item: ResponseRouterData<TesouroVoidResponse, Self>) -> Result<Self, Self::Error> {
        let (transaction, errors) = item
            .response
            .data
            .map(|data| {
                (
                    data.reverse_transaction.reverse_transaction_response,
                    data.reverse_transaction.errors,
                )
            })
            .unwrap_or_default();
        let (status, response) = TesouroLifecycleFlow::Void.handle_response(
            transaction,
            errors,
            item.response.errors,
            item.http_code,
        )?;
        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

fn get_payment_id(metadata: Option<SecretSerdeValue>) -> Result<String, Error> {
    let context = integration_ctx(
        "Tesouro capture, increment and refund require the original paymentId",
        "Pass the authorization response metadata as connector_feature_data with a non-empty paymentId; transactionId is not a substitute",
    );
    let metadata = metadata.ok_or(IntegrationError::MissingRequiredField {
        field_name: "connector_feature_data.paymentId",
        context: context.clone(),
    })?;
    let metadata: TesouroTransactionMetadata = to_connector_meta_from_secret(Some(metadata))
        .change_context(IntegrationError::InvalidConnectorConfig {
            config: "connector_feature_data.paymentId",
            context: context.clone(),
        })?;
    if metadata.payment_id.trim().is_empty() {
        return Err(IntegrationError::MissingRequiredField {
            field_name: "connector_feature_data.paymentId",
            context,
        }
        .into());
    }
    Ok(metadata.payment_id)
}

#[derive(Debug, Serialize)]
pub struct TesouroRefundRequest {
    query: &'static str,
    variables: TesouroRefundVariables,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TesouroRefundVariables {
    refund_previous_payment_input: TesouroPaymentAmountInput,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        TesouroRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for TesouroRefundRequest
{
    type Error = Error;
    fn try_from(
        item: TesouroRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let data = item.router_data;
        let auth = TesouroAuthType::try_from(&data.connector_config)?;
        let reference =
            get_valid_transaction_id(data.resource_common_data.connector_request_reference_id)?;
        Ok(Self {
            query: tesouro_queries::REFUND_TRANSACTION,
            variables: TesouroRefundVariables {
                refund_previous_payment_input: TesouroPaymentAmountInput {
                    acceptor_id: auth.acceptor_id,
                    payment_id: get_payment_id(data.request.connector_feature_data)?,
                    transaction_reference: format!("refund_{reference}"),
                    transaction_amount_details: TransactionAmountDetails {
                        total_amount: TesouroAmountConvertor::convert(&data.request.refund_money)?,
                        currency: data.request.refund_money.currency(),
                    },
                },
            },
        })
    }
}

#[derive(Debug, Serialize)]
pub struct TesouroIncrementRequest {
    query: &'static str,
    variables: TesouroIncrementVariables,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TesouroIncrementVariables {
    increment_authorization_input: TesouroPaymentAmountInput,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        TesouroRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for TesouroIncrementRequest
{
    type Error = Error;
    fn try_from(
        item: TesouroRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let data = item.router_data;
        let auth = TesouroAuthType::try_from(&data.connector_config)?;
        let additional_money = data.request.additional_money.as_ref().ok_or(IntegrationError::MissingRequiredField {
            field_name: "additional_money",
            context: integration_ctx(
                "Tesouro requires the increment amount, not the new authorized total",
                "Provide additional_money as the positive increase in the original payment currency",
            ),
        })?;
        if additional_money.currency() != data.request.currency
            || data.request.money.currency() != data.request.currency
            || additional_money.amount() > data.request.money.amount()
            || additional_money.amount().get_amount_as_i64() <= 0
        {
            return Err(IntegrationError::InvalidDataFormat {
                field_name: "additional_money",
                context: integration_ctx(
                    "Tesouro authorization increases must be positive and use the original currency",
                    "Supply the incremental amount in minor units with the same currency as the payment",
                ),
            }.into());
        }
        let reference =
            get_valid_transaction_id(data.resource_common_data.connector_request_reference_id)?;
        Ok(Self {
            query: tesouro_queries::INCREMENT_AUTHORIZATION,
            variables: TesouroIncrementVariables {
                increment_authorization_input: TesouroPaymentAmountInput {
                    acceptor_id: auth.acceptor_id,
                    payment_id: get_payment_id(data.request.connector_feature_data)?,
                    transaction_reference: format!("incr_{reference}"),
                    transaction_amount_details: TransactionAmountDetails {
                        total_amount: TesouroAmountConvertor::convert(additional_money)?,
                        currency: additional_money.currency(),
                    },
                },
            },
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TesouroRefundResponseData {
    refund_previous_payment: TesouroOperationPayload,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TesouroIncrementResponseData {
    increment_authorization: TesouroOperationPayload,
}

#[derive(Debug, Deserialize, Serialize)]
struct TesouroOperationPayload {
    #[serde(
        alias = "refundPreviousPaymentResponse",
        alias = "incrementAuthorizationResponse",
        alias = "authorizationResponse",
        alias = "verifyAccountResponse"
    )]
    transaction: Option<TesouroTransactionResponse>,
    errors: Option<Vec<TesouroTransactionErrorData>>,
}

pub type TesouroRefundResponse = TesouroApiResponse<TesouroRefundResponseData>;
pub type TesouroIncrementResponse = TesouroApiResponse<TesouroIncrementResponseData>;

#[derive(Clone, Copy, PartialEq)]
enum TesouroProcessingStatus {
    Approved,
    Failed,
    Pending,
}

impl From<Option<&str>> for TesouroProcessingStatus {
    fn from(code: Option<&str>) -> Self {
        match code {
            // A0002 approves the purchase but not cashback; Tesouro requests here carry no cashback.
            Some("A0000" | "A0002") => Self::Approved,
            // The approved amount is unavailable; reconcile before treating a partial approval as success.
            Some("A0001") => Self::Pending,
            Some("E1001" | "E1002" | "E1006") | None => Self::Pending,
            // https://docs.tesouro.com/acquiring/reference/graphql/types/processor-response-code
            Some("E1003" | "E1004" | "E1005" | "E1007" | "E1008" | "E1009" | "E1010" | "E1011") => {
                Self::Failed
            }
            Some(code) if code.starts_with('D') => Self::Failed,
            _ => Self::Pending,
        }
    }
}

struct TesouroTransactionResult {
    status: TesouroProcessingStatus,
    response: Result<TesouroTransactionResponse, ErrorResponse>,
}

fn resolve_transaction(
    transaction: Option<TesouroTransactionResponse>,
    errors: Option<Vec<TesouroTransactionErrorData>>,
    root_errors: Option<Vec<TesouroApiErrorData>>,
    http_code: u16,
    response_kind: TesouroResponseKind,
) -> Result<TesouroTransactionResult, ResponseError> {
    let (status, response) = match (
        root_errors.filter(|errors| !errors.is_empty()),
        errors.filter(|errors| !errors.is_empty()),
        transaction,
    ) {
        (Some(errors), _, transaction) => {
            let transaction_id = transaction.map(|response| response.transaction_id);
            let status = if transaction_id.is_some() {
                TesouroProcessingStatus::Pending
            } else {
                TesouroProcessingStatus::Failed
            };
            let response = top_level_error(&TesouroApiErrorResponse { errors }, http_code, None)
                .map_err(|mut error| {
                    error.connector_transaction_id = transaction_id;
                    error
                });
            (status, response)
        }
        (None, Some(errors), transaction) => {
            let status = if transaction.is_some() {
                TesouroProcessingStatus::Pending
            } else {
                match TesouroProcessingStatus::from(
                    errors
                        .first()
                        .and_then(|error| error.processor_response_code.as_deref()),
                ) {
                    TesouroProcessingStatus::Approved => TesouroProcessingStatus::Pending,
                    status => status,
                }
            };
            let response = in_band_error(&errors, http_code, None).map_err(|mut error| {
                error.connector_transaction_id = error
                    .connector_transaction_id
                    .or_else(|| transaction.map(|value| value.transaction_id));
                error
            });
            (status, response)
        }
        (None, None, Some(transaction)) => {
            let status = match (response_kind, transaction.processor_response_code.as_str()) {
                (TesouroResponseKind::Verification, "A0004") => TesouroProcessingStatus::Approved,
                (
                    TesouroResponseKind::Payment | TesouroResponseKind::Verification,
                    "A0001" | "A0002",
                ) => TesouroProcessingStatus::Pending,
                (_, code) => TesouroProcessingStatus::from(Some(code)),
            };
            if status == TesouroProcessingStatus::Approved {
                (status, Ok(transaction))
            } else {
                let error = TesouroTransactionErrorData {
                    message: transaction.message,
                    processor_response_code: Some(transaction.processor_response_code),
                    transaction_id: Some(transaction.transaction_id),
                };
                let response = in_band_error(&[error], http_code, None).map_err(|mut error| {
                    error.network_decline_code = transaction
                        .network_response_details
                        .and_then(|details| details.network_response_code);
                    error
                });
                (status, response)
            }
        }
        (None, None, None) => {
            return Err(ConnectorError::unexpected_response_error_with_context(
                http_code,
                Some("Tesouro returned neither a transaction response nor errors".to_string()),
            )
            .into())
        }
    };
    Ok(TesouroTransactionResult { status, response })
}

impl From<TesouroProcessingStatus> for RefundStatus {
    fn from(status: TesouroProcessingStatus) -> Self {
        match status {
            TesouroProcessingStatus::Approved => Self::Success,
            TesouroProcessingStatus::Failed => Self::Failure,
            TesouroProcessingStatus::Pending => Self::Pending,
        }
    }
}

impl From<TesouroProcessingStatus> for AuthorizationStatus {
    fn from(status: TesouroProcessingStatus) -> Self {
        match status {
            TesouroProcessingStatus::Approved => Self::Success,
            TesouroProcessingStatus::Failed => Self::Failure,
            TesouroProcessingStatus::Pending => Self::Unresolved,
        }
    }
}

impl TryFrom<ResponseRouterData<TesouroRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = ResponseError;
    fn try_from(
        item: ResponseRouterData<TesouroRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let (transaction, errors) = item
            .response
            .data
            .map(|data| {
                (
                    data.refund_previous_payment.transaction,
                    data.refund_previous_payment.errors,
                )
            })
            .unwrap_or_default();
        let result = resolve_transaction(
            transaction,
            errors,
            item.response.errors,
            item.http_code,
            TesouroResponseKind::Payment,
        )?;
        let status = RefundStatus::from(result.status);
        let raw_connector_status = result.response.as_ref().err().map(raw_error_status);
        let response = match result.response {
            Ok(transaction) => Ok(RefundsResponseData {
                connector_refund_id: transaction.transaction_id,
                refund_status: status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            Err(error)
                if status == RefundStatus::Pending && error.connector_transaction_id.is_some() =>
            {
                Ok(RefundsResponseData {
                    connector_refund_id: error.connector_transaction_id.unwrap_or_default(),
                    refund_status: status,
                    status_code: item.http_code,
                    acquirer_reference_number: None,
                })
            }
            Err(mut error) => {
                error.attempt_status = Some(FlowStatus::Refund(status));
                Err(error)
            }
        };
        Ok(Self {
            response,
            resource_common_data: RefundFlowData {
                status,
                raw_connector_status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

impl TryFrom<ResponseRouterData<TesouroIncrementResponse, Self>>
    for RouterDataV2<
        IncrementalAuthorization,
        PaymentFlowData,
        PaymentsIncrementalAuthorizationData,
        PaymentsResponseData,
    >
{
    type Error = ResponseError;
    fn try_from(
        item: ResponseRouterData<TesouroIncrementResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let (transaction, errors) = item
            .response
            .data
            .map(|data| {
                (
                    data.increment_authorization.transaction,
                    data.increment_authorization.errors,
                )
            })
            .unwrap_or_default();
        let result = resolve_transaction(
            transaction,
            errors,
            item.response.errors,
            item.http_code,
            TesouroResponseKind::Payment,
        )?;
        let raw_connector_status = result.response.as_ref().err().map(raw_error_status);
        let response = match result.response {
            Ok(transaction) => Ok(PaymentsResponseData::IncrementalAuthorizationResponse {
                status: AuthorizationStatus::from(result.status),
                connector_authorization_id: Some(transaction.transaction_id),
                status_code: item.http_code,
            }),
            Err(error) if result.status == TesouroProcessingStatus::Pending => {
                Ok(PaymentsResponseData::IncrementalAuthorizationResponse {
                    status: AuthorizationStatus::Unresolved,
                    connector_authorization_id: error.connector_transaction_id,
                    status_code: item.http_code,
                })
            }
            Err(error) => Err(error),
        };
        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                raw_connector_status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

impl TesouroPaymentTransactionResponse {
    fn payment_status(&self, auto_capture: bool, previous_status: AttemptStatus) -> AttemptStatus {
        if self.processor_response_code.as_deref() == Some("A0001") {
            return match (self.transaction_type.as_deref(), &self.typename) {
                (Some("AUTHORIZATION"), _)
                | (
                    None,
                    TesouroSyncStatus::Authorization | TesouroSyncStatus::ApprovedAuthorization,
                ) => AttemptStatus::Authorizing,
                (Some("CAPTURE"), _)
                | (None, TesouroSyncStatus::Capture | TesouroSyncStatus::ApprovedCapture) => {
                    AttemptStatus::CaptureInitiated
                }
                (Some("REVERSAL"), _)
                | (None, TesouroSyncStatus::Reversal | TesouroSyncStatus::ApprovedReversal) => {
                    AttemptStatus::VoidInitiated
                }
                _ => AttemptStatus::Pending,
            };
        }
        let processing_status =
            TesouroProcessingStatus::from(self.processor_response_code.as_deref());
        match (self.transaction_type.as_deref(), processing_status) {
            (Some("AUTHORIZATION"), TesouroProcessingStatus::Approved) => {
                if auto_capture {
                    AttemptStatus::Charged
                } else {
                    AttemptStatus::Authorized
                }
            }
            (Some("AUTHORIZATION"), TesouroProcessingStatus::Failed) => {
                if auto_capture {
                    AttemptStatus::Failure
                } else {
                    AttemptStatus::AuthorizationFailed
                }
            }
            (Some("AUTHORIZATION"), _) => AttemptStatus::Authorizing,
            (Some("CAPTURE" | "SALE"), TesouroProcessingStatus::Approved) => AttemptStatus::Charged,
            (Some("CAPTURE"), TesouroProcessingStatus::Failed) => AttemptStatus::CaptureFailed,
            (Some("SALE"), TesouroProcessingStatus::Failed) => AttemptStatus::Failure,
            (Some("CAPTURE"), _) => AttemptStatus::CaptureInitiated,
            (Some("SALE"), _) => AttemptStatus::Pending,
            (Some("REVERSAL"), TesouroProcessingStatus::Approved) => AttemptStatus::Voided,
            (Some("REVERSAL"), TesouroProcessingStatus::Failed) => AttemptStatus::VoidFailed,
            (Some("REVERSAL"), _) => AttemptStatus::VoidInitiated,
            (Some(_), _) => previous_status,
            (None, _) => map_sync_status(&self.typename, auto_capture, previous_status),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct TesouroRefundSyncRequest {
    query: &'static str,
    variables: TesouroSyncVariables,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        TesouroRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for TesouroRefundSyncRequest
{
    type Error = Error;
    fn try_from(
        item: TesouroRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        if item
            .router_data
            .request
            .connector_refund_id
            .trim()
            .is_empty()
        {
            return Err(IntegrationError::MissingRequiredField {
                field_name: "connector_refund_id",
                context: integration_ctx("Tesouro refund sync requires the refund transactionId", "Use the connector_refund_id returned by Refund, not the original paymentId or authorization transactionId"),
            }.into());
        }
        Ok(Self {
            query: tesouro_queries::SYNC_TRANSACTION,
            variables: TesouroSyncVariables {
                payment_transaction_id: item.router_data.request.connector_refund_id,
            },
        })
    }
}

pub type TesouroRefundSyncResponse = TesouroApiResponse<TesouroSyncData>;

impl TryFrom<ResponseRouterData<TesouroRefundSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = ResponseError;
    fn try_from(
        item: ResponseRouterData<TesouroRefundSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let previous_status = item.router_data.resource_common_data.status;
        let transaction = item.response.data.and_then(|data| data.payment_transaction);
        let (status, response) = if let Some(errors) =
            item.response.errors.filter(|errors| !errors.is_empty())
        {
            (
                previous_status,
                top_level_error(&TesouroApiErrorResponse { errors }, item.http_code, None),
            )
        } else if let Some(transaction) = transaction {
            if transaction.id != item.router_data.request.connector_refund_id
                || transaction.transaction_type.as_deref() != Some("REFUND")
            {
                return Err(ConnectorError::unexpected_response_error_with_context(item.http_code,
                    Some("Tesouro refund lookup returned a different transaction ID or a non-refund transaction".to_string())).into());
            }
            let status = RefundStatus::from(TesouroProcessingStatus::from(
                transaction.processor_response_code.as_deref(),
            ));
            let response = if status == RefundStatus::Failure {
                in_band_error(
                    &[TesouroTransactionErrorData {
                        message: transaction
                            .processor_response_message
                            .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                        processor_response_code: transaction.processor_response_code,
                        transaction_id: Some(transaction.id),
                    }],
                    item.http_code,
                    None,
                )
            } else {
                Ok(RefundsResponseData {
                    connector_refund_id: transaction.id,
                    refund_status: status,
                    status_code: item.http_code,
                    acquirer_reference_number: None,
                })
            };
            (status, response)
        } else {
            return Err(ConnectorError::unexpected_response_error_with_context(item.http_code,
                Some("Tesouro refund lookup returned no transaction; retain the prior refund status and reconcile".to_string())).into());
        };
        let response = response.map_err(|mut error| {
            error.attempt_status = Some(FlowStatus::Refund(status));
            error
        });
        Ok(Self {
            response,
            resource_common_data: RefundFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TesouroMitPassThrough {
    cit_network_transaction_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TesouroRecurringNetworkToken {
    #[serde(skip_serializing_if = "Option::is_none")]
    wallet_type: Option<TesouroWalletType>,
    token_value: cards::NetworkToken,
    expiration_month: Secret<String>,
    expiration_year: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ecommerce_indicator: Option<String>,
}

fn required_text(value: Option<String>, field_name: &'static str) -> Result<String, Error> {
    value.filter(|value| !value.trim().is_empty()).ok_or_else(|| IntegrationError::MissingRequiredField {
        field_name,
        context: integration_ctx("Tesouro requires a non-empty stored credential or original transaction reference", "Pass the original credential/reference in its documented field; do not substitute a payment ID for a network transaction ID"),
    }.into())
}

fn network_cit_reference(network_transaction_id: &str) -> Result<CitReference, Error> {
    Ok(CitReference {
        cit_payment_id: None,
        mit_pass_through: Some(TesouroMitPassThrough {
            cit_network_transaction_id: required_text(
                Some(network_transaction_id.to_string()),
                "network_transaction_id",
            )?,
        }),
    })
}

fn normalize_expiry(
    month: Option<Secret<String>>,
    year: Option<Secret<String>>,
) -> Result<(Secret<String>, Secret<String>), Error> {
    let context = integration_ctx(
        "Tesouro requires a valid credential expiry",
        "Supply expirationMonth (01-12) and expirationYear (YYYY) from the saved credential",
    );
    let month = month.ok_or(IntegrationError::MissingRequiredField {
        field_name: "expiration_month",
        context: context.clone(),
    })?;
    let year = year.ok_or(IntegrationError::MissingRequiredField {
        field_name: "expiration_year",
        context: context.clone(),
    })?;
    let month = if month.peek().contains("{{") {
        month
    } else {
        let normalized = month
            .peek()
            .parse::<u8>()
            .ok()
            .and_then(|value| cards::validate::CardExpirationMonth::try_from(value).ok())
            .ok_or(IntegrationError::InvalidDataFormat {
                field_name: "expiration_month",
                context: context.clone(),
            })?;
        Secret::new(normalized.two_digits())
    };
    let year = domain_types::utils::expand_expiry_year_to_four_digits(&year);
    if !year.peek().contains("{{")
        && (year.peek().len() != 4 || !year.peek().bytes().all(|value| value.is_ascii_digit()))
    {
        return Err(IntegrationError::InvalidDataFormat {
            field_name: "expiration_year",
            context,
        }
        .into());
    }
    Ok((month, year))
}

fn get_original_purchase_date(metadata: &TesouroMandateMetadata) -> Result<String, Error> {
    let context = integration_ctx("Tesouro requires the actual original CIT or verification date", "Persist activityDate from the initial response; for an external CIT supply originalPurchaseDate in YYYY-MM-DD format");
    let date = metadata
        .activity_date
        .as_ref()
        .ok_or(IntegrationError::MissingRequiredField {
            field_name: "original_purchase_date",
            context: context.clone(),
        })?;
    time::Date::parse(
        date,
        time::macros::format_description!("[year]-[month]-[day]"),
    )
    .change_context(IntegrationError::InvalidDataFormat {
        field_name: "original_purchase_date",
        context,
    })?;
    Ok(date.clone())
}

#[derive(Clone, Copy)]
enum TesouroResponseKind {
    Payment,
    Authorization,
    Capture,
    Verification,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct TesouroAdvice {
    network_advice_code: Option<String>,
}

impl TesouroTransactionResult {
    fn into_payment_outcome(
        self,
        flow: TesouroLifecycleFlow,
        credential_expiry: (Option<Secret<String>>, Option<Secret<String>>),
        wallet_type: Option<TesouroWalletType>,
        http_code: u16,
    ) -> PaymentOutcome {
        let status = match self.status {
            TesouroProcessingStatus::Approved => flow.success_status(),
            TesouroProcessingStatus::Failed => flow.failure_status(),
            TesouroProcessingStatus::Pending => flow.pending_status(),
        };
        let response = self
            .response
            .map(|transaction| {
                let mandate_reference = build_mandate_reference(
                    transaction.token_details,
                    Some(transaction.payment_id.clone()),
                    transaction.activity_date.clone(),
                    credential_expiry,
                    wallet_type,
                );
                let mut response = success_transaction_response(
                    transaction.transaction_id,
                    Some(transaction.payment_id),
                    transaction.activity_date,
                    mandate_reference,
                    http_code,
                );
                if let PaymentsResponseData::TransactionResponse { network_txn_id, .. } =
                    &mut response
                {
                    *network_txn_id = transaction.network_transaction_id;
                }
                response
            })
            .map_err(|mut error| {
                error.attempt_status = Some(FlowStatus::Payment(status));
                error
            });
        (status, response)
    }
}

fn raw_error_status(error: &ErrorResponse) -> RawConnectorStatus {
    RawConnectorStatus {
        code: Some(error.code.clone()),
        message: Some(error.message.clone()),
        reason: error.reason.clone(),
    }
}

fn authorize_credential_expiry<T: PaymentMethodDataTypes>(
    request: &PaymentsAuthorizeData<T>,
) -> (Option<Secret<String>>, Option<Secret<String>>) {
    let (month, year) = get_credential_expiry(&request.payment_method_data);
    let metadata = request
        .mandate_id
        .as_ref()
        .and_then(|ids| ids.mandate_reference_id.as_ref())
        .and_then(|reference| match reference {
            MandateReferenceId::ConnectorMandateId(reference) => reference.get_mandate_metadata(),
            _ => None,
        })
        .and_then(|metadata| {
            to_connector_meta_from_secret::<TesouroMandateMetadata>(Some(metadata)).ok()
        });
    (
        month.or_else(|| {
            metadata
                .as_ref()
                .and_then(|metadata| metadata.expiration_month.clone())
        }),
        year.or_else(|| metadata.and_then(|metadata| metadata.expiration_year)),
    )
}

fn validate_partial_authorization(enabled: Option<bool>) -> Result<(), Error> {
    if enabled == Some(true) {
        return Err(IntegrationError::NotSupported {
            message: "Partial authorization".to_string(),
            connector: "Tesouro",
            context: integration_ctx(
                "Tesouro partial authorization cannot be requested or mapped with an approved amount by this integration",
                "Omit enable_partial_authorization or set it to false",
            ),
        }.into());
    }
    Ok(())
}

fn validate_external_authentication(has_authentication_data: bool) -> Result<(), Error> {
    if has_authentication_data {
        return Err(IntegrationError::NotSupported {
            message: "External card authentication".to_string(), connector: "Tesouro",
            context: integration_ctx("Tesouro external 3DS fields are not defined in the acquiring API contract", "Use a supported NoThreeDs flow; do not send authentication data that cannot be forwarded"),
        }.into());
    }
    Ok(())
}

fn get_saved_payment_method<T: PaymentMethodDataTypes>(
    reference: &ConnectorMandateReferenceId,
    payment_method: &PaymentMethodData<T>,
    payment_method_type: Option<common_enums::PaymentMethodType>,
    auth_type: common_enums::AuthenticationType,
) -> Result<TesouroPaymentMethodDetails<T>, Error> {
    if auth_type == common_enums::AuthenticationType::ThreeDs {
        return Err(IntegrationError::NotSupported {
            message: "Cards 3DS".to_string(),
            connector: "Tesouro",
            context: integration_ctx(
                "Tesouro card authentication is not implemented",
                "Use NoThreeDs for a supported saved-credential CIT",
            ),
        }
        .into());
    }
    let metadata = reference
        .get_mandate_metadata()
        .map(|metadata| to_connector_meta_from_secret::<TesouroMandateMetadata>(Some(metadata)))
        .transpose()?;
    let (month, year) = get_credential_expiry(payment_method);
    let (expiration_month, expiration_year) = normalize_expiry(
        month.or_else(|| {
            metadata
                .as_ref()
                .and_then(|metadata| metadata.expiration_month.clone())
        }),
        year.or_else(|| {
            metadata
                .as_ref()
                .and_then(|metadata| metadata.expiration_year.clone())
        }),
    )?;
    let security_code = match payment_method {
        PaymentMethodData::Card(card) if !card.card_cvc.peek().is_empty() => {
            TesouroSecurityCode::Value {
                value: card.card_cvc.clone(),
            }
        }
        _ => TesouroSecurityCode::OmissionReason {
            omission_reason: TesouroOmissionReason::VerificationNotRequested,
        },
    };
    Ok(TesouroPaymentMethodDetails::AcquirerTokenDetails(
        TesouroAcquirerTokenDetails {
            token: required_text(reference.get_connector_mandate_id(), "connector_mandate_id")?
                .into(),
            expiration_month: Some(expiration_month),
            expiration_year: Some(expiration_year),
            security_code,
            wallet_type: get_wallet_type(payment_method, payment_method_type)
                .or_else(|| metadata.and_then(|metadata| metadata.wallet_type)),
        },
    ))
}

fn get_wallet_type<T: PaymentMethodDataTypes>(
    payment_method: &PaymentMethodData<T>,
    payment_method_type: Option<common_enums::PaymentMethodType>,
) -> Option<TesouroWalletType> {
    let credential_wallet_type = match payment_method {
        PaymentMethodData::Wallet(WalletData::ApplePay(_)) => Some(TesouroWalletType::ApplePay),
        PaymentMethodData::Wallet(WalletData::GooglePay(_)) => Some(TesouroWalletType::GooglePay),
        PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(token) => {
            match token.token_source {
                Some(TokenSource::ApplePay) => Some(TesouroWalletType::ApplePay),
                Some(TokenSource::GooglePay) => Some(TesouroWalletType::GooglePay),
                None => None,
            }
        }
        _ => None,
    };
    credential_wallet_type.or(match payment_method_type {
        Some(common_enums::PaymentMethodType::ApplePay) => Some(TesouroWalletType::ApplePay),
        Some(common_enums::PaymentMethodType::GooglePay) => Some(TesouroWalletType::GooglePay),
        _ => None,
    })
}

fn mandate_wallet_type(reference: &MandateReferenceId) -> Option<TesouroWalletType> {
    match reference {
        MandateReferenceId::ConnectorMandateId(reference) => reference
            .get_mandate_metadata()
            .and_then(|metadata| {
                to_connector_meta_from_secret::<TesouroMandateMetadata>(Some(metadata)).ok()
            })
            .and_then(|metadata| metadata.wallet_type),
        _ => None,
    }
}

fn required_network_token_cryptogram(
    cryptogram: Option<Secret<String>>,
) -> Result<Secret<String>, Error> {
    cryptogram
        .filter(|value| !value.peek().trim().is_empty())
        .ok_or_else(|| {
            IntegrationError::MissingRequiredField {
                field_name: "cryptogram",
                context: integration_ctx(
                    "Tesouro network-token authorization and verification require a fresh cryptogram",
                    "Supply a token-provider cryptogram with the network token, or decrypted Apple Pay or Google Pay CRYPTOGRAM_3DS data",
                ),
            }
            .into()
        })
}

impl TryFrom<&NetworkTokenData> for TesouroNetworkTokenPassThroughDetails {
    type Error = Error;

    fn try_from(token: &NetworkTokenData) -> Result<Self, Self::Error> {
        let cryptogram = required_network_token_cryptogram(token.get_cryptogram())?;
        let (expiration_month, expiration_year) = normalize_expiry(
            Some(token.get_network_token_expiry_month()),
            Some(token.get_network_token_expiry_year()),
        )?;

        Ok(Self {
            cryptogram,
            expiration_month,
            expiration_year,
            token_value: token.token_number.get_card_no().into(),
            wallet_type: None,
            ecommerce_indicator: token.eci.clone(),
        })
    }
}

fn get_recurring_network_token<T: PaymentMethodDataTypes>(
    payment_method: &PaymentMethodData<T>,
    wallet_type: Option<TesouroWalletType>,
) -> Result<TesouroRecurringNetworkToken, Error> {
    let (token_value, month, year, ecommerce_indicator) = match payment_method {
        PaymentMethodData::NetworkToken(token) => (
            token.token_number.clone(),
            token.token_exp_month.clone(),
            token.token_exp_year.clone(),
            token.eci.clone(),
        ),
        PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(token) => {
            if wallet_type.is_none() {
                return Err(IntegrationError::MissingRequiredField {
                    field_name: "token_source",
                    context: integration_ctx(
                        "Tesouro needs the provider of a saved wallet token",
                        "Supply ApplePay or GooglePay in token_source, payment_method_type or stored walletType metadata",
                    ),
                }
                .into());
            }
            (
                token.decrypted_token.clone(),
                token.token_exp_month.clone(),
                token.token_exp_year.clone(),
                token.eci.clone(),
            )
        }
        _ => {
            return Err(IntegrationError::MissingRequiredField {
                field_name: "payment_method_data.network_token",
                context: integration_ctx(
                    "Tesouro network-token recurring payments require the saved token credential",
                    "Supply NetworkToken or DecryptedWalletTokenDetailsForNetworkTransactionId with the original network transaction reference",
                ),
            }
            .into())
        }
    };
    let (expiration_month, expiration_year) = normalize_expiry(Some(month), Some(year))?;
    Ok(TesouroRecurringNetworkToken {
        token_value,
        expiration_month,
        expiration_year,
        ecommerce_indicator,
        wallet_type,
    })
}
