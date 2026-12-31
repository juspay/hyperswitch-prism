use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    pii::Email,
    types::MinorUnit,
};

use crate::{connectors::billwerk::BillwerkRouterData, types::ResponseRouterData, utils};

use domain_types::{
    connector_flow::{
        Authorize, Capture, ClientAuthenticationToken, PSync, PaymentMethodToken, RSync,
        RepeatPayment, SetupMandate, Void,
    },
    connector_types::{
        BillwerkClientAuthenticationResponse as BillwerkClientAuthenticationResponseDomain,
        ClientAuthenticationTokenData, ClientAuthenticationTokenRequestData,
        ConnectorSpecificClientAuthenticationResponse, MandateReference, MandateReferenceId,
        PaymentFlowData, PaymentMethodTokenResponse, PaymentMethodTokenizationData,
        PaymentVoidData, PaymentsAuthorizeData, PaymentsCaptureData, PaymentsResponseData,
        PaymentsSyncData, RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData,
        RepeatPaymentData, ResponseId, SetupMandateRequestData,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes, RawCardNumber},
    router_data::{ConnectorSpecificConfig, ErrorResponse},
    router_data_v2::RouterDataV2,
};

use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BillwerkErrorResponse {
    pub code: Option<i32>,
    pub error: String,
    pub message: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BillwerkTokenRequestIntent {
    ChargeAndStore,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BillwerkStrongAuthRule {
    UseScaIfAvailableAuth,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BillwerkTokenRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    number: RawCardNumber<T>,
    month: Secret<String>,
    year: Secret<String>,
    cvv: Secret<String>,
    pkey: Secret<String>,
    recurring: Option<bool>,
    intent: Option<BillwerkTokenRequestIntent>,
    strong_authentication_rule: Option<BillwerkStrongAuthRule>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct BillwerkTokenResponse {
    pub id: Secret<String>,
    pub recurring: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct BillwerkPaymentsRequest {
    handle: String,
    amount: MinorUnit,
    source: Secret<String>,
    currency: common_enums::Currency,
    customer: BillwerkCustomerObject,
    metadata: Option<common_utils::pii::SecretSerdeValue>,
    settle: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    recurring: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct BillwerkRepeatPaymentRequest {
    handle: String,
    amount: MinorUnit,
    source: Secret<String>,
    currency: common_enums::Currency,
    #[serde(skip_serializing_if = "Option::is_none")]
    customer_handle: Option<String>,
    settle: bool,
}

#[derive(Debug, Serialize)]
pub struct BillwerkSetupMandateRequest {
    handle: String,
    amount: MinorUnit,
    source: Secret<String>,
    currency: common_enums::Currency,
    customer: BillwerkCustomerObject,
    settle: bool,
    recurring: bool,
}

pub type BillwerkSetupMandateResponse = BillwerkPaymentsResponse;

#[derive(Debug, Serialize)]
pub struct BillwerkCaptureRequest {
    amount: MinorUnit,
}

pub type BillwerkRepeatPaymentResponse = BillwerkPaymentsResponse;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        BillwerkRouterData<
            RouterDataV2<
                PaymentMethodToken,
                PaymentFlowData,
                PaymentMethodTokenizationData<T>,
                PaymentMethodTokenResponse,
            >,
            T,
        >,
    > for BillwerkTokenRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: BillwerkRouterData<
            RouterDataV2<
                PaymentMethodToken,
                PaymentFlowData,
                PaymentMethodTokenizationData<T>,
                PaymentMethodTokenResponse,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        match item.router_data.request.payment_method_data.clone() {
            PaymentMethodData::Card(ccard) => {
                let connector_auth = &item.router_data.connector_config;
                let auth_type = BillwerkAuthType::try_from(connector_auth)?;
                Ok(Self {
                    number: ccard.card_number.clone(),
                    month: ccard.card_exp_month.clone(),
                    year: ccard.get_card_expiry_year_2_digit()?,
                    cvv: ccard.card_cvc,
                    pkey: auth_type.public_api_key,
                    recurring: None,
                    intent: None,
                    strong_authentication_rule: None,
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
                Err(IntegrationError::NotImplemented(
                    utils::get_unimplemented_payment_method_error_message("billwerk"),
                    Default::default(),
                )
                .into())
            }
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        BillwerkRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for BillwerkPaymentsRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: BillwerkRouterData<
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
            return Err(IntegrationError::NotImplemented(
                "Three_ds payments through Billwerk".to_string(),
                Default::default(),
            )
            .into());
        };
        let source = match &item.router_data.request.payment_method_data {
            PaymentMethodData::PaymentMethodToken(t) => t.token.clone(),
            _ => {
                return Err(IntegrationError::NotSupported {
                    message: "Billwerk authorize only accepts a tokenized payment source (ct_ or ca_ prefixed token). Raw card data is not accepted.".to_string(),
                    connector: "billwerk",
                    context: IntegrationErrorContext {
                        suggested_action: Some("Ensure a payment method token is obtained via PaymentMethodService.Tokenize before initiating a Billwerk payment.".to_string()),
                        doc_url: Some("https://optimize.billwerk.com/reference/create-session".to_string()),
                        additional_context: Some("Billwerk requires a tokenized payment source (ct_ or ca_ prefixed token) in the source field. Raw card data is not accepted.".to_string()),
                    },
                }
                .into())
            }
        };
        let recurring = if item.router_data.request.setup_future_usage.is_some() {
            Some(true)
        } else {
            None
        };
        Ok(Self {
            handle: item
                .router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            amount: item.router_data.request.money.amount(),
            source,
            currency: item.router_data.request.currency,
            customer: BillwerkCustomerObject {
                handle: item.router_data.resource_common_data.customer_id.clone(),
                email: item.router_data.request.email.clone(),
                address: item
                    .router_data
                    .resource_common_data
                    .get_optional_billing_line1(),
                address2: item
                    .router_data
                    .resource_common_data
                    .get_optional_billing_line2(),
                city: item
                    .router_data
                    .resource_common_data
                    .get_optional_billing_city(),
                country: item
                    .router_data
                    .resource_common_data
                    .get_optional_billing_country(),
                first_name: item
                    .router_data
                    .resource_common_data
                    .get_optional_billing_first_name(),
                last_name: item
                    .router_data
                    .resource_common_data
                    .get_optional_billing_last_name(),
            },
            metadata: item.router_data.request.metadata.clone(),
            settle: item.router_data.request.is_auto_capture(),
            recurring,
        })
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<BillwerkTokenResponse, Self>>
    for RouterDataV2<
        PaymentMethodToken,
        PaymentFlowData,
        PaymentMethodTokenizationData<T>,
        PaymentMethodTokenResponse,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<BillwerkTokenResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            response: Ok(PaymentMethodTokenResponse {
                token: item.response.id.expose(),
                connector_payment_method_id: None,
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        BillwerkRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for BillwerkCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: BillwerkRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            amount: item.router_data.request.capture_money.amount(),
        })
    }
}

// SetupMandate (CIT) request transformer
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        BillwerkRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for BillwerkSetupMandateRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: BillwerkRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let source = match &item.router_data.request.payment_method_data {
            PaymentMethodData::PaymentMethodToken(t) => t.token.clone(),
            _ => {
                return Err(IntegrationError::NotSupported {
                    message: "Billwerk authorize only accepts a tokenized payment source (ct_ or ca_ prefixed token). Raw card data is not accepted.".to_string(),
                    connector: "billwerk",
                    context: IntegrationErrorContext {
                        suggested_action: Some("Ensure a payment method token is obtained via PaymentMethodService.Tokenize before initiating a Billwerk payment.".to_string()),
                        doc_url: Some("https://optimize.billwerk.com/reference/create-session".to_string()),
                        additional_context: Some("Billwerk requires a tokenized payment source (ct_ or ca_ prefixed token) in the source field. Raw card data is not accepted.".to_string()),
                    },
                }
                .into())
            }
        };
        let amount = item
            .router_data
            .request
            .money
            .as_ref()
            .map(|money| money.amount())
            .unwrap_or(MinorUnit::new(0));
        Ok(Self {
            handle: item
                .router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            amount,
            source,
            currency: item.router_data.request.currency,
            customer: BillwerkCustomerObject {
                handle: item.router_data.resource_common_data.customer_id.clone(),
                email: item.router_data.request.email.clone(),
                address: item
                    .router_data
                    .resource_common_data
                    .get_optional_billing_line1(),
                address2: item
                    .router_data
                    .resource_common_data
                    .get_optional_billing_line2(),
                city: item
                    .router_data
                    .resource_common_data
                    .get_optional_billing_city(),
                country: item
                    .router_data
                    .resource_common_data
                    .get_optional_billing_country(),
                first_name: item
                    .router_data
                    .resource_common_data
                    .get_optional_billing_first_name(),
                last_name: item
                    .router_data
                    .resource_common_data
                    .get_optional_billing_last_name(),
            },
            settle: false,
            recurring: true,
        })
    }
}

// RepeatPayment (MIT) request transformer
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        BillwerkRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for BillwerkRepeatPaymentRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: BillwerkRouterData<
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

        // Extract the stored card reference (ca_...) from mandate
        let source = match &router_data.request.mandate_reference {
            MandateReferenceId::ConnectorMandateId(connector_mandate_ids) => {
                let connector_mandate_id = connector_mandate_ids.get_connector_mandate_id().ok_or(
                    IntegrationError::MissingRequiredField {
                        field_name: "connector_mandate_id",
                        context: Default::default(),
                    },
                )?;
                Secret::new(connector_mandate_id)
            }
            MandateReferenceId::NetworkMandateId(_)
            | MandateReferenceId::NetworkTokenWithNTI(_) => {
                return Err(IntegrationError::NotImplemented(
                    ("Network mandate ID is not supported for Billwerk").into(),
                    Default::default(),
                )
                .into())
            }
        };

        Ok(Self {
            handle: router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            amount: router_data.request.money.amount(),
            source,
            currency: router_data.request.currency,
            customer_handle: router_data
                .resource_common_data
                .customer_id
                .as_ref()
                .map(|id| id.get_string_repr().to_owned()),
            settle: router_data.request.is_auto_capture(),
        })
    }
}

// ---- ClientAuthenticationToken flow types ----

/// Creates a Billwerk checkout session for client-side SDK initialization.
/// The session id is returned to the frontend for Billwerk Checkout window initialization.
#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
pub struct BillwerkClientAuthRequest {
    pub order: BillwerkSessionOrder,
    pub accept_url: Option<String>,
    pub cancel_url: Option<String>,
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
pub struct BillwerkSessionOrder {
    pub handle: String,
    pub amount: MinorUnit,
    pub currency: common_enums::Currency,
    pub customer: BillwerkSessionCustomer,
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
pub struct BillwerkSessionCustomer {
    pub handle: String,
    pub email: Option<Email>,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        BillwerkRouterData<
            RouterDataV2<
                ClientAuthenticationToken,
                MerchantAuthenticationFlowData,
                ClientAuthenticationTokenRequestData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for BillwerkClientAuthRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: BillwerkRouterData<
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

        let handle = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        let return_url = router_data
            .resource_common_data
            .return_url
            .clone()
            .unwrap_or_else(|| "https://hyperswitch.io".to_string());

        let customer_info = router_data.request.customer.as_ref().ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "customer",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Provide a `customer` when creating the client authentication \
                             token. Billwerk uses it as the customer handle for the checkout \
                             session."
                            .to_owned(),
                    ),
                    doc_url: Some(
                        "https://optimize.billwerk.com/reference/create-session".to_owned(),
                    ),
                    additional_context: Some(
                        "Billwerk checkout sessions require a customer handle to associate \
                             the session with a customer record."
                            .to_owned(),
                    ),
                },
            })
        })?;

        let customer_handle = customer_info
            .get_customer_id()
            .map(|id| id.get_string_repr().to_owned())?;

        let customer = BillwerkSessionCustomer {
            handle: customer_handle,
            email: customer_info.customer_email.clone(),
            first_name: customer_info
                .customer_name
                .as_ref()
                .map(|n| n.peek().to_string()),
            last_name: None,
        };

        Ok(Self {
            order: BillwerkSessionOrder {
                handle,
                amount: router_data.request.money.amount(),
                currency: router_data.request.currency,
                customer,
            },
            accept_url: Some(return_url.clone()),
            cancel_url: Some(return_url),
        })
    }
}

/// Billwerk checkout session response containing the session id for SDK initialization.
#[derive(Debug, Deserialize, Serialize)]
pub struct BillwerkClientAuthResponse {
    pub id: String,
    pub url: Option<String>,
}

impl TryFrom<ResponseRouterData<BillwerkClientAuthResponse, Self>>
    for RouterDataV2<
        ClientAuthenticationToken,
        MerchantAuthenticationFlowData,
        ClientAuthenticationTokenRequestData,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<BillwerkClientAuthResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;

        let session_data = ClientAuthenticationTokenData::ConnectorSpecific(Box::new(
            ConnectorSpecificClientAuthenticationResponse::Billwerk(
                BillwerkClientAuthenticationResponseDomain {
                    session_id: response.id,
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

mod common;
mod refund;
mod rsync;

pub use common::*;
pub use refund::*;
pub use rsync::*;

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: super::Billwerk<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Billwerk),
    flow: Authorize,
    source: BillwerkPaymentState,
    mapping: |_status| {
        BillwerkPaymentState::Created => non_terminal(Pending),
        BillwerkPaymentState::Authorized => success(Authorized),
        BillwerkPaymentState::Pending => non_terminal(Pending),
        BillwerkPaymentState::Settled => success(Charged),
        BillwerkPaymentState::Failed => failure(Failure),
        BillwerkPaymentState::Cancelled => non_terminal(Voided),
    },
    runtime: {
        request: PaymentsAuthorizeData<T>,
        response: BillwerkPaymentsResponse,
        source: |_resource_common_data, _request, response, _http_status_code| { Ok(response.state.clone()) },
    },
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: super::Billwerk<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Billwerk),
    flow: PSync,
    source: BillwerkPaymentState,
    mapping: |_status| {
        BillwerkPaymentState::Created => non_terminal(Pending),
        BillwerkPaymentState::Authorized => non_terminal(Authorized),
        BillwerkPaymentState::Pending => non_terminal(Pending),
        BillwerkPaymentState::Settled => success(Charged),
        BillwerkPaymentState::Failed => failure(Failure),
        BillwerkPaymentState::Cancelled => success(Voided),
    },
    runtime: {
        request: PaymentsSyncData,
        response: BillwerkPaymentsResponse,
        source: |_resource_common_data, _request, response, _http_status_code| { Ok(response.state.clone()) },
    },
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: super::Billwerk<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Billwerk),
    flow: RepeatPayment,
    source: BillwerkPaymentState,
    mapping: |_status| {
        BillwerkPaymentState::Created => non_terminal(Pending),
        BillwerkPaymentState::Authorized => non_terminal(Authorized),
        BillwerkPaymentState::Pending => non_terminal(Pending),
        BillwerkPaymentState::Settled => success(Charged),
        BillwerkPaymentState::Failed => failure(Failure),
        BillwerkPaymentState::Cancelled => non_terminal(Voided),
    },
    runtime: {
        request: RepeatPaymentData<T>,
        response: BillwerkPaymentsResponse,
        source: |_resource_common_data, _request, response, _http_status_code| { Ok(response.state.clone()) },
    },
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: super::Billwerk<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Billwerk),
    flow: SetupMandate,
    source: BillwerkPaymentState,
    mapping: |_status| {
        BillwerkPaymentState::Created => non_terminal(Pending),
        BillwerkPaymentState::Authorized => non_terminal(Pending),
        BillwerkPaymentState::Pending => non_terminal(Pending),
        BillwerkPaymentState::Settled => success(Charged),
        BillwerkPaymentState::Failed => failure(Failure),
        BillwerkPaymentState::Cancelled => failure(Failure),
    },
    runtime: {
        request: SetupMandateRequestData<T>,
        response: BillwerkPaymentsResponse,
        source: |_resource_common_data, _request, response, _http_status_code| { Ok(response.state.clone()) },
    },
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: super::Billwerk<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Billwerk),
    flow: Capture,
    source: BillwerkPaymentState,
    mapping: |_status| {
        BillwerkPaymentState::Created => non_terminal(Pending),
        BillwerkPaymentState::Authorized => non_terminal(Pending),
        BillwerkPaymentState::Pending => non_terminal(Pending),
        BillwerkPaymentState::Settled => success(Charged),
        BillwerkPaymentState::Failed => failure(Failure),
        BillwerkPaymentState::Cancelled => failure(CaptureFailed),
    },
    runtime: {
        request: PaymentsCaptureData,
        response: BillwerkPaymentsResponse,
        source: |_resource_common_data, _request, response, _http_status_code| { Ok(response.state.clone()) },
    },
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: super::Billwerk<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Billwerk),
    flow: Void,
    source: BillwerkPaymentState,
    mapping: |_status| {
        BillwerkPaymentState::Created => non_terminal(Pending),
        BillwerkPaymentState::Authorized => non_terminal(Pending),
        BillwerkPaymentState::Pending => non_terminal(Pending),
        BillwerkPaymentState::Settled => failure(VoidFailed),
        BillwerkPaymentState::Failed => failure(Failure),
        BillwerkPaymentState::Cancelled => success(Voided),
    },
    runtime: {
        request: PaymentVoidData,
        response: BillwerkPaymentsResponse,
        source: |_resource_common_data, _request, response, _http_status_code| { Ok(response.state.clone()) },
    },
}
