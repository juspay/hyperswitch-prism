use crate::types::ResponseRouterData;
use common_enums::{AttemptStatus, CountryAlpha2, CountryAlpha3, Currency, RefundStatus};
use common_utils::{
    consts,
    pii::{Email, SecretSerdeValue},
    types::MinorUnit,
};
use domain_types::{
    connector_flow::{
        Authorize, Capture, CreateConnectorCustomer, PSync, PaymentMethodToken, RSync, Refund,
        RepeatPayment, SetupMandate, Void,
    },
    connector_types::{
        ConnectorCustomerData, ConnectorCustomerResponse, MandateReference, MandateReferenceId,
        PaymentFlowData, PaymentMethodTokenResponse, PaymentMethodTokenizationData,
        PaymentVoidData, PaymentsAuthorizeData, PaymentsCaptureData, PaymentsResponseData,
        PaymentsSyncData, RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData,
        RepeatPaymentData, ResponseId, SetupMandateRequestData,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes},
    router_data::{
        AdditionalPaymentMethodConnectorResponse, ConnectorAuthType, ConnectorResponseData,
        ConnectorSpecificConfig, ErrorResponse, FlowStatus,
    },
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

mod common;
mod psync;
mod refund;
mod rsync;
mod utils;
mod void;
mod webhooks;

pub use common::*;
pub use psync::*;
pub use refund::*;
pub use rsync::*;
pub(super) use utils::*;
pub use void::*;
pub use webhooks::*;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct FinixErrorResponse {
    pub total: Option<i64>,
    #[serde(rename = "_embedded")]
    pub embedded: Option<FinixErrorEmbedded>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct FinixErrorEmbedded {
    pub errors: Option<Vec<FinixError>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct FinixError {
    pub logref: Option<String>,
    pub message: Option<String>,
    pub code: Option<String>,
}

impl FinixErrorResponse {
    /// Extract error code from the wrapped error format
    pub fn get_code(&self) -> String {
        self.embedded
            .as_ref()
            .and_then(|e| e.errors.as_ref())
            .and_then(|errors| errors.first())
            .and_then(|err| err.code.clone())
            .unwrap_or_else(|| "UNKNOWN".to_string())
    }

    /// Extract error message from the wrapped error format
    pub fn get_message(&self) -> String {
        self.embedded
            .as_ref()
            .and_then(|e| e.errors.as_ref())
            .and_then(|errors| errors.first())
            .and_then(|err| err.message.clone())
            .unwrap_or_else(|| "Unknown error".to_string())
    }
}

#[derive(Debug, Serialize)]
pub struct FinixCreateIdentityRequest {
    pub entity: FinixIdentityEntity,
    pub tags: Option<FinixTags>,
    #[serde(rename = "type")]
    pub identity_type: FinixIdentityType,
}

#[derive(Debug, Serialize)]
pub struct FinixIdentityEntity {
    pub phone: Option<Secret<String>>,
    pub first_name: Option<Secret<String>>,
    pub last_name: Option<Secret<String>>,
    pub email: Option<Email>,
    pub personal_address: Option<FinixAddress>,
}

#[derive(Debug, Serialize)]
pub enum FinixIdentityType {
    PERSONAL,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FinixIdentityResponse {
    pub id: String,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub application: Option<String>,
    pub entity: Option<HashMap<String, serde_json::Value>>,
    pub tags: Option<HashMap<String, String>>,
}

// Tag key used to round-trip the merchant's `connector_request_reference_id`
// through Finix so the response transformer can populate `connector_response_reference_id`
// only when Finix actually echoed the value back.
pub const FINIX_REFERENCE_TAG_KEY: &str = "merchant_reference";

fn build_reference_tags(reference: &str) -> FinixTags {
    let mut tags = HashMap::new();
    tags.insert(FINIX_REFERENCE_TAG_KEY.to_string(), reference.to_string());
    tags
}

// SetupMandate uses the same request/response structures as PaymentMethodToken
// Type aliases to satisfy macro system requirements (each flow needs distinct type names)
pub type FinixSetupMandateRequest = FinixCreatePaymentInstrumentRequest;
pub type FinixSetupMandateResponse = FinixInstrumentResponse;

// RepeatPayment (MIT) uses the same payment-create request shape as Authorize,
// matching HS's `FinixPaymentsRequest` serialization for both flows.
pub type FinixRepeatPaymentRequest = FinixAuthorizeRequest;
pub type FinixRepeatPaymentResponse = FinixAuthorizeResponse;

// TRYFROM IMPLEMENTATIONS - AUTHORIZE REQUEST

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::FinixRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for FinixAuthorizeRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::FinixRouterData<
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

        // Extract merchant ID from auth_type
        let auth = FinixAuthType::try_from(&router_data.connector_config)?;
        let merchant_id = auth.merchant_id.peek().to_string();

        // For Finix, we need a payment instrument ID (source)
        // First try to get token from payment_method_token, otherwise create instrument inline
        let source = match &router_data.request.payment_method_data {
            PaymentMethodData::PaymentMethodToken(t) => t.token.peek().to_string(),
            _ => return Err(IntegrationError::NotSupported {
                message: "Finix authorize only accepts a tokenized payment instrument ID as source. Raw card/wallet/bank data cannot be passed directly.".to_string(),
                connector: "finix",
                context: IntegrationErrorContext {
                    suggested_action: Some("Call CreateConnectorCustomer then PaymentMethodToken to obtain a Finix Payment Instrument ID (PI...) before authorizing.".to_string()),
                    doc_url: Some("https://docs.finix.com/api/authorizations".to_string()),
                    additional_context: Some("The Finix POST /authorizations `source` field only accepts a Payment Instrument ID. See https://docs.finix.com/api/payment-instruments to tokenize first.".to_string()),
                },
            }.into()),
        };

        let statement_descriptor = item
            .router_data
            .request
            .billing_descriptor
            .clone()
            .and_then(|billing_descriptor| billing_descriptor.statement_descriptor);
        let three_d_secure_authentication =
            get_finix_three_d_secure(router_data.request.authentication_data.as_ref())?;
        let fraud_session_id =
            get_finix_fraud_session_id(router_data.request.connector_feature_data.as_ref());

        Ok(Self {
            amount: router_data.request.money.amount(),
            currency: router_data.request.currency,
            source,
            merchant: merchant_id,
            tags: None,
            fraud_session_id,
            three_d_secure_authentication,
            idempotency_id: Some(
                router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
            statement_descriptor,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<FinixAuthorizeResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<FinixAuthorizeResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;

        let connector_response_data =
            convert_to_additional_payment_method_connector_response(&item.response)
                .map(ConnectorResponseData::with_additional_payment_method_data);

        // Determine status based on ID type, mirroring Hyperswitch's `get_attempt_status`:
        // - Transfer (TR*): Succeeded -> Charged, failure -> Failure
        // - Authorization (AU*): Succeeded -> Authorized, failure -> AuthorizationFailed
        let finix_id = FinixId::from(response.id.clone());
        let status = match (&finix_id, &response.state) {
            (FinixId::Transfer(_), FinixPaymentStatus::Succeeded) => AttemptStatus::Charged,
            (FinixId::Transfer(_), FinixPaymentStatus::Pending) => AttemptStatus::Pending,
            (FinixId::Transfer(_), _) => AttemptStatus::Failure,
            (FinixId::Auth(_), FinixPaymentStatus::Succeeded) => AttemptStatus::Authorized,
            (FinixId::Auth(_), FinixPaymentStatus::Pending) => AttemptStatus::AuthenticationPending,
            (FinixId::Auth(_), _) => AttemptStatus::AuthorizationFailed,
        };

        // Finix reports declines as an HTTP-2xx body with `state: FAILED` (soft decline).
        // Hyperswitch's Direct path maps any `state.is_failure()` (FAILED/CANCELED/UNKNOWN)
        // to `response: Err(ErrorResponse)` carrying the connector failure code/message, so
        // mirror that here for shadow parity (was previously `Ok` with status=Failure).
        let is_failure = domain_types::utils::is_payment_failure(status);

        let flow_response = if is_failure {
            Err(ErrorResponse {
                code: response
                    .failure_code
                    .clone()
                    .unwrap_or_else(|| consts::NO_ERROR_CODE.to_string()),
                message: response
                    .failure_message
                    .clone()
                    .unwrap_or_else(|| consts::NO_ERROR_MESSAGE.to_string()),
                reason: None,
                status_code: item.http_code,
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: Some(response.id.clone()),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        } else {
            // Determine connector_transaction_id:
            // - Transfer (TR*): Use the response ID directly (it's already a transfer ID)
            // - Authorization (AU*): Use transfer field if present (for refunds), else use ID
            let connector_transaction_id = match &finix_id {
                FinixId::Transfer(_) => response.id.clone(),
                FinixId::Auth(_) => response
                    .transfer
                    .clone()
                    .unwrap_or_else(|| response.id.clone()),
            };

            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(connector_transaction_id),
                redirection_data: None,
                mandate_reference: Some(Box::new(MandateReference {
                    connector_mandate_id: response
                        .source
                        .clone()
                        .map(|id| id.expose())
                        .map(Into::into),
                    payment_method_id: None,
                    connector_mandate_request_reference_id: None,
                    mandate_metadata: None,
                })),
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(response.id.clone()),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            })
        };

        // `connector_response` (AVS / network details) is set on BOTH success and failure
        // paths, matching Direct which always populates it from the Finix response body.
        Ok(Self {
            response: flow_response,
            resource_common_data: PaymentFlowData {
                status,
                connector_response: connector_response_data,
                ..item.router_data.resource_common_data.clone()
            },
            ..item.router_data
        })
    }
}

// CAPTURE FLOW - REQUEST/RESPONSE

#[derive(Debug, Serialize)]
pub struct FinixCaptureRequest {
    pub capture_amount: MinorUnit,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idempotency_id: Option<String>,
}

// Use common response struct for capture
pub type FinixCaptureResponse = FinixPaymentsResponse;

// TRYFROM IMPLEMENTATIONS - CAPTURE REQUEST

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::FinixRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for FinixCaptureRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::FinixRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            capture_amount: item.router_data.request.capture_money.amount(),
            idempotency_id: None,
        })
    }
}

// TRYFROM IMPLEMENTATIONS - CAPTURE RESPONSE

impl TryFrom<ResponseRouterData<FinixCaptureResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(item: ResponseRouterData<FinixCaptureResponse, Self>) -> Result<Self, Self::Error> {
        let response = item.response;

        // A SUCCEEDED capture only confirms the authorization update; the funds
        // movement (transfer) settles asynchronously, so the attempt stays Pending
        // until a PSync on the transfer id confirms the charge.
        let status = if response.is_void == Some(true) {
            match response.state {
                FinixPaymentStatus::Pending | FinixPaymentStatus::Succeeded => {
                    AttemptStatus::Voided
                }
                FinixPaymentStatus::Failed
                | FinixPaymentStatus::Canceled
                | FinixPaymentStatus::Unknown => AttemptStatus::VoidFailed,
            }
        } else {
            match response.state {
                FinixPaymentStatus::Pending | FinixPaymentStatus::Succeeded => {
                    AttemptStatus::Pending
                }
                FinixPaymentStatus::Failed
                | FinixPaymentStatus::Canceled
                | FinixPaymentStatus::Unknown => AttemptStatus::Failure,
            }
        };

        let connector_response = build_finix_connector_response(&response);

        let is_failure = domain_types::utils::is_payment_failure(status);

        let flow_response = if is_failure {
            Err(ErrorResponse {
                code: response
                    .failure_code
                    .clone()
                    .unwrap_or_else(|| consts::NO_ERROR_CODE.to_string()),
                message: response
                    .failure_message
                    .clone()
                    .or_else(|| response.messages.clone().map(|msg| msg.join(",")))
                    .unwrap_or_else(|| consts::NO_ERROR_MESSAGE.to_string()),
                reason: None,
                status_code: item.http_code,
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: Some(response.id.clone()),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        } else {
            Ok(PaymentsResponseData::TransactionResponse {
                // The transfer id (TR*) tracks the actual funds movement; fall back
                // to the authorization id when Finix has not created a transfer yet.
                resource_id: ResponseId::ConnectorTransactionId(
                    response
                        .transfer
                        .clone()
                        .unwrap_or_else(|| response.id.clone()),
                ),
                redirection_data: None,
                mandate_reference: Some(Box::new(MandateReference {
                    connector_mandate_id: response
                        .source
                        .clone()
                        .map(|id| id.expose())
                        .map(Into::into),
                    payment_method_id: None,
                    connector_mandate_request_reference_id: None,
                    mandate_metadata: None,
                })),
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(response.id.clone()),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            })
        };

        Ok(Self {
            response: flow_response,
            resource_common_data: PaymentFlowData {
                status,
                connector_response,
                ..item.router_data.resource_common_data.clone()
            },
            ..item.router_data
        })
    }
}

// TRYFROM IMPLEMENTATIONS - CREATE CONNECTOR CUSTOMER REQUEST

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::FinixRouterData<
            RouterDataV2<
                CreateConnectorCustomer,
                PaymentFlowData,
                ConnectorCustomerData,
                ConnectorCustomerResponse,
            >,
            T,
        >,
    > for FinixCreateIdentityRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::FinixRouterData<
            RouterDataV2<
                CreateConnectorCustomer,
                PaymentFlowData,
                ConnectorCustomerData,
                ConnectorCustomerResponse,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let personal_address =
            get_billing_address_as_finix_address(&item.router_data.resource_common_data);
        let customer_data = &item.router_data.request;

        let entity = FinixIdentityEntity {
            phone: customer_data.phone.clone(),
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
                .get_optional_billing_email(),
            personal_address,
        };

        Ok(Self {
            entity,
            tags: None,
            identity_type: FinixIdentityType::PERSONAL,
        })
    }
}

// TRYFROM IMPLEMENTATIONS - CREATE CONNECTOR CUSTOMER RESPONSE

impl TryFrom<ResponseRouterData<FinixIdentityResponse, Self>>
    for RouterDataV2<
        CreateConnectorCustomer,
        PaymentFlowData,
        ConnectorCustomerData,
        ConnectorCustomerResponse,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<FinixIdentityResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        Ok(Self {
            response: Ok(ConnectorCustomerResponse {
                connector_customer_id: response.id,
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}

// TRYFROM IMPLEMENTATIONS - PAYMENT METHOD TOKEN REQUEST

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::FinixRouterData<
            RouterDataV2<
                PaymentMethodToken,
                PaymentFlowData,
                PaymentMethodTokenizationData<T>,
                PaymentMethodTokenResponse,
            >,
            T,
        >,
    > for FinixCreatePaymentInstrumentRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::FinixRouterData<
            RouterDataV2<
                PaymentMethodToken,
                PaymentFlowData,
                PaymentMethodTokenizationData<T>,
                PaymentMethodTokenResponse,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let token_data = &item.router_data.request;

        // Get customer_id from connector metadata stored in resource_common_data
        let customer_id = item
            .router_data
            .resource_common_data
            .connector_customer
            .clone()
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "connector_customer_id",
                context: Default::default(),
            })?;

        match &token_data.payment_method_data {
            PaymentMethodData::Card(card) => Ok(Self {
                instrument_type: FinixPaymentInstrumentType::PaymentCard,
                name: card.card_holder_name.clone(),
                number: Some(Secret::new(card.card_number.peek().to_string())),
                security_code: Some(card.card_cvc.clone()),
                expiration_month: Some(card.get_expiry_month_as_i8()?),
                expiration_year: Some(card.get_expiry_year_as_i32()?),
                identity: customer_id,
                tags: None,
                address: get_billing_address_as_finix_address(
                    &item.router_data.resource_common_data,
                ),
                card_brand: None,
                card_type: None,
                additional_data: None,
                merchant_identity: None,
                third_party_token: None,
                account_number: None,
                bank_code: None,
                account_type: None,
            }),
            PaymentMethodData::BankDebit(bank_debit_data) => {
                match bank_debit_data {
                    domain_types::payment_method_data::BankDebitData::AchBankDebit {
                        account_number,
                        routing_number,
                        card_holder_name,
                        bank_account_holder_name,
                        bank_holder_type,
                        ..
                    } => {
                        // Determine account holder name: prefer bank_account_holder_name, fall back to card_holder_name
                        let name = bank_account_holder_name
                            .clone()
                            .or_else(|| card_holder_name.clone());

                        let account_type = bank_holder_type.as_ref().map(FinixAccountType::from);

                        Ok(Self {
                            instrument_type: FinixPaymentInstrumentType::BankAccount,
                            name,
                            number: None,
                            security_code: None,
                            expiration_month: None,
                            expiration_year: None,
                            identity: customer_id,
                            tags: None,
                            address: None,
                            card_brand: None,
                            card_type: None,
                            additional_data: None,
                            merchant_identity: None,
                            third_party_token: None,
                            account_number: Some(account_number.clone()),
                            bank_code: Some(routing_number.clone()),
                            account_type,
                        })
                    }
                    _ => Err(error_stack::report!(IntegrationError::NotSupported {
                        message: "Only ACH Bank Debit is supported".to_string(),
                        connector: "Finix",
                        context: Default::default(),
                    })),
                }
            }
            PaymentMethodData::Wallet(wallet_data) => {
                match wallet_data {
                    domain_types::payment_method_data::WalletData::GooglePay(google_pay_data) => {
                        // Get merchant_identity_id from auth
                        let auth = FinixAuthType::try_from(&item.router_data.connector_config)?;
                        let merchant_identity = auth.merchant_identity_id.peek().to_string();

                        // Extract the encrypted token from Google Pay
                        let third_party_token = google_pay_data
                            .tokenization_data
                            .get_encrypted_google_pay_payment_data_mandatory()
                            .change_context(IntegrationError::InvalidWalletToken {
                                wallet_name: "Google Pay".to_string(),
                                context: Default::default(),
                            })?;

                        Ok(Self {
                            instrument_type: FinixPaymentInstrumentType::GooglePay,
                            name: None, // Name is optional for Google Pay tokenization
                            number: None,
                            security_code: None,
                            expiration_month: None,
                            expiration_year: None,
                            identity: customer_id,
                            tags: None,
                            address: None,
                            card_brand: None,
                            card_type: None,
                            additional_data: None,
                            merchant_identity: Some(Secret::new(merchant_identity)),
                            third_party_token: Some(Secret::new(third_party_token.token.clone())),
                            account_number: None,
                            bank_code: None,
                            account_type: None,
                        })
                    }
                    _ => Err(IntegrationError::NotImplemented(
                        "Only Google Pay wallet tokenization is supported".into(),
                        Default::default(),
                    )
                    .into()),
                }
            }
            _ => Err(IntegrationError::NotImplemented(
                "Only card, bank debit, and Google Pay tokenization are supported".into(),
                Default::default(),
            )
            .into()),
        }
    }
}

// TRYFROM IMPLEMENTATIONS - PAYMENT METHOD TOKEN RESPONSE

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<FinixInstrumentResponse, Self>>
    for RouterDataV2<
        PaymentMethodToken,
        PaymentFlowData,
        PaymentMethodTokenizationData<T>,
        PaymentMethodTokenResponse,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<FinixInstrumentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let http_code = item.http_code;
        let response = item.response;
        let mut router_data = item.router_data;
        // Finix `/payment_instruments` returns HTTP 201. Preserve the real status code so
        // the proto response reports it (was hardcoded 200 → connector_http_status_code diff).
        router_data.resource_common_data.connector_http_status_code = Some(http_code);
        Ok(Self {
            response: match (response.id.clone(), response.enabled) {
                (Some(id), true) => Ok(PaymentMethodTokenResponse {
                    token: id,
                    connector_payment_method_id: None,
                    status_code: http_code,
                }),
                _ => Err(disabled_instrument_error(&response, http_code)),
            },
            ..router_data
        })
    }
}

// =============================================================================
// SETUP MANDATE FLOW - REQUEST/RESPONSE TRANSFORMERS
// =============================================================================
// SetupMandate creates a payment instrument in Finix that can be used for future
// recurring payments. The connector_mandate_id returned is the Finix Payment
// Instrument ID (PI...) which can be passed as `source` in future authorizations.
//
// Prerequisites:
// - CreateConnectorCustomer must be called first to create a Finix identity
// - The identity ID is stored in resource_common_data.connector_customer
//
// Flow:
// 1. SetupMandate receives payment method data (card, bank, wallet)
// 2. Transformer creates FinixCreatePaymentInstrumentRequest with identity
// 3. POST /payment_instruments creates the instrument
// 4. Response contains the Payment Instrument ID as connector_mandate_id

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::FinixRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for FinixCreatePaymentInstrumentRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::FinixRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let mandate_data = &item.router_data.request;

        // Get customer_id (Finix identity) from connector metadata stored in resource_common_data
        // This is set by the CreateConnectorCustomer flow which must run before SetupMandate
        let customer_id = item
            .router_data
            .resource_common_data
            .connector_customer
            .clone()
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "connector_customer_id",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Call CreateConnectorCustomer flow first to create a Finix identity"
                            .to_string(),
                    ),
                    doc_url: Some("https://docs.finix.com/api/identities".to_string()),
                    additional_context: Some(
                        "Finix requires an identity (connector customer) to create a payment instrument. \
                         The identity ID (ID...) must be provided in the 'identity' field."
                            .to_string(),
                    ),
                },
            })?;

        let tags = Some(build_reference_tags(
            &item
                .router_data
                .resource_common_data
                .connector_request_reference_id,
        ));

        match &mandate_data.payment_method_data {
            PaymentMethodData::Card(card) => Ok(Self {
                instrument_type: FinixPaymentInstrumentType::PaymentCard,
                name: card.card_holder_name.clone(),
                number: Some(Secret::new(card.card_number.peek().to_string())),
                security_code: Some(card.card_cvc.clone()),
                expiration_month: Some(card.get_expiry_month_as_i8()?),
                expiration_year: Some(card.get_expiry_year_as_i32()?),
                identity: customer_id,
                tags,
                address: get_billing_address_as_finix_address(
                    &item.router_data.resource_common_data,
                ),
                card_brand: None,
                card_type: None,
                additional_data: None,
                merchant_identity: None,
                third_party_token: None,
                account_number: None,
                bank_code: None,
                account_type: None,
            }),
            PaymentMethodData::BankDebit(bank_debit_data) => {
                match bank_debit_data {
                    domain_types::payment_method_data::BankDebitData::AchBankDebit {
                        account_number,
                        routing_number,
                        card_holder_name,
                        bank_account_holder_name,
                        bank_holder_type,
                        ..
                    } => {
                        // Determine account holder name: prefer bank_account_holder_name, fall back to card_holder_name
                        let name = bank_account_holder_name
                            .clone()
                            .or_else(|| card_holder_name.clone());

                        let account_type = bank_holder_type.as_ref().map(FinixAccountType::from);

                        Ok(Self {
                            instrument_type: FinixPaymentInstrumentType::BankAccount,
                            name,
                            number: None,
                            security_code: None,
                            expiration_month: None,
                            expiration_year: None,
                            identity: customer_id,
                            tags,
                            address: None,
                            card_brand: None,
                            card_type: None,
                            additional_data: None,
                            merchant_identity: None,
                            third_party_token: None,
                            account_number: Some(account_number.clone()),
                            bank_code: Some(routing_number.clone()),
                            account_type,
                        })
                    }
                    _ => Err(error_stack::report!(IntegrationError::NotSupported {
                        message: "Only ACH Bank Debit is supported for SetupMandate".to_string(),
                        connector: "Finix",
                        context: Default::default(),
                    })),
                }
            }
            PaymentMethodData::Wallet(wallet_data) => {
                match wallet_data {
                    domain_types::payment_method_data::WalletData::GooglePay(google_pay_data) => {
                        // Get merchant_identity_id from auth for wallet tokenization
                        let auth = FinixAuthType::try_from(&item.router_data.connector_config)?;
                        let merchant_identity = auth.merchant_identity_id.peek().to_string();

                        // Extract the encrypted token from Google Pay
                        let third_party_token = google_pay_data
                            .tokenization_data
                            .get_encrypted_google_pay_payment_data_mandatory()
                            .change_context(IntegrationError::InvalidWalletToken {
                                wallet_name: "Google Pay".to_string(),
                                context: Default::default(),
                            })?;

                        Ok(Self {
                            instrument_type: FinixPaymentInstrumentType::GooglePay,
                            name: None,
                            number: None,
                            security_code: None,
                            expiration_month: None,
                            expiration_year: None,
                            identity: customer_id,
                            tags,
                            address: None,
                            card_brand: None,
                            card_type: None,
                            additional_data: None,
                            merchant_identity: Some(Secret::new(merchant_identity)),
                            third_party_token: Some(Secret::new(third_party_token.token.clone())),
                            account_number: None,
                            bank_code: None,
                            account_type: None,
                        })
                    }
                    _ => Err(IntegrationError::NotImplemented(
                        "Only Google Pay wallet is supported for SetupMandate".into(),
                        Default::default(),
                    )
                    .into()),
                }
            }
            _ => Err(IntegrationError::NotImplemented(
                "Only card, bank debit (ACH), and Google Pay are supported for SetupMandate".into(),
                Default::default(),
            )
            .into()),
        }
    }
}

// SetupMandate Response Transformer
// Treats the response as success only when Finix returns an `id` and `enabled: true`.
// A `disabled_code` / `disabled_message` returned alongside `enabled: false` is surfaced
// as a payment failure with the disabled details propagated into the ErrorResponse.
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<FinixInstrumentResponse, Self>>
    for RouterDataV2<
        SetupMandate,
        PaymentFlowData,
        SetupMandateRequestData<T>,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<FinixInstrumentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let sent_reference = item
            .router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();

        match (response.id.clone(), response.enabled) {
            (Some(id), true) => {
                // Only echo `connector_response_reference_id` when Finix returned the
                // merchant_reference tag we sent on the request — otherwise we cannot
                // assert any link between our reference and the connector resource.
                let echoed = response
                    .tags
                    .as_ref()
                    .and_then(|t| t.get(FINIX_REFERENCE_TAG_KEY))
                    .filter(|v| **v == sent_reference)
                    .map(|_| id.clone());

                let mandate_reference = Some(Box::new(MandateReference {
                    connector_mandate_id: Some(id.clone().into()),
                    payment_method_id: None,
                    connector_mandate_request_reference_id: None,
                    mandate_metadata: None,
                }));

                Ok(Self {
                    resource_common_data: PaymentFlowData {
                        status: AttemptStatus::Charged,
                        ..item.router_data.resource_common_data.clone()
                    },
                    response: Ok(PaymentsResponseData::TransactionResponse {
                        resource_id: ResponseId::ConnectorTransactionId(id),
                        redirection_data: None,
                        mandate_reference,
                        connector_metadata: None,
                        network_txn_id: None,
                        network_txn_link_id: None,
                        connector_response_reference_id: echoed,
                        incremental_authorization_allowed: None,
                        status_code: item.http_code,
                        splits: None,
                        payment_account_reference: None,
                    }),
                    ..item.router_data
                })
            }
            _ => Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::Failure,
                    ..item.router_data.resource_common_data.clone()
                },
                response: Err(disabled_instrument_error(&response, item.http_code)),
                ..item.router_data
            }),
        }
    }
}

// =============================================================================
// REPEAT PAYMENT FLOW - REQUEST/RESPONSE TRANSFORMERS
// =============================================================================
// RepeatPayment is the MIT (merchant-initiated) charge against a previously stored
// Payment Instrument (PI...) returned by SetupRecurring. Finix accepts the stored
// PI directly as the `source` field of POST /transfers (auto-capture) or
// POST /authorizations (manual capture). No MIT-specific fields are required —
// possession of the PI plus a customer_acceptance recorded at SetupRecurring time
// is the merchant-initiated authorization.

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::FinixRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for FinixRepeatPaymentRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::FinixRouterData<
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

        let auth = FinixAuthType::try_from(&router_data.connector_config)?;
        let merchant_id = auth.merchant_id.peek().to_string();

        // Extract the stored Payment Instrument ID (PI...) returned by SetupRecurring.
        // Network-mandate variants are rejected — Finix MIT requires its own stored PI.
        let source = match &router_data.request.mandate_reference {
            MandateReferenceId::ConnectorMandateId(connector_mandate_ids) => connector_mandate_ids
                .get_connector_mandate_id()
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: "connector_mandate_id",
                    context: IntegrationErrorContext {
                        suggested_action: Some(
                            "Call SetupRecurring first to obtain a Finix Payment Instrument ID."
                                .to_string(),
                        ),
                        doc_url: Some("https://docs.finix.com/api/payment-instruments".to_string()),
                        additional_context: Some(
                            "Finix RepeatPayment requires the Payment Instrument ID (PI...) \
                             returned by SetupRecurring as the `source` of the new transfer."
                                .to_string(),
                        ),
                    },
                })?,
            MandateReferenceId::NetworkMandateId(_)
            | MandateReferenceId::NetworkTokenWithNTI(_) => {
                return Err(IntegrationError::NotSupported {
                    message: "Finix RepeatPayment only supports connector-mandate references; \
                         network mandate id / network token NTI flows are not supported."
                        .to_string(),
                    connector: "finix",
                    context: Default::default(),
                }
                .into());
            }
        };

        let statement_descriptor = router_data
            .request
            .billing_descriptor
            .clone()
            .and_then(|billing_descriptor| billing_descriptor.statement_descriptor);
        let three_d_secure_authentication =
            get_finix_three_d_secure(router_data.request.authentication_data.as_ref())?;
        let fraud_session_id =
            get_finix_fraud_session_id(router_data.request.connector_feature_data.as_ref());

        Ok(Self {
            amount: router_data.request.money.amount(),
            currency: router_data.request.currency,
            source,
            merchant: merchant_id,
            tags: None,
            fraud_session_id,
            three_d_secure_authentication,
            idempotency_id: Some(
                router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
            statement_descriptor,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<FinixRepeatPaymentResponse, Self>>
    for RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<FinixRepeatPaymentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;

        // Finix echoes AVS / network details on failed charges too, and hyperswitch's
        // `get_finix_response` attaches them outside its success/failure split, so this
        // must be computed before the failure branch to stay at parity.
        let connector_response_data =
            convert_to_additional_payment_method_connector_response(&item.response)
                .map(ConnectorResponseData::with_additional_payment_method_data);
        // Reuse Authorize's ID-aware status mapping: TR* → Charged, AU* → Authorized.
        let finix_id = FinixId::from(response.id.clone());
        let status = match (&finix_id, &response.state) {
            (FinixId::Transfer(_), FinixPaymentStatus::Succeeded) => AttemptStatus::Charged,
            (FinixId::Transfer(_), FinixPaymentStatus::Pending) => AttemptStatus::Pending,
            (FinixId::Auth(_), FinixPaymentStatus::Succeeded) => AttemptStatus::Authorized,
            (FinixId::Auth(_), FinixPaymentStatus::Pending) => AttemptStatus::AuthenticationPending,
            (_, FinixPaymentStatus::Failed) => AttemptStatus::Failure,
            (_, FinixPaymentStatus::Canceled) => AttemptStatus::Voided,
            (_, FinixPaymentStatus::Unknown) => AttemptStatus::Pending,
        };

        // Mirror HS `get_finix_response` (which every finix MIT/repeat charge is routed
        // through on the HS side, via the Authorize flow): any FAILED/CANCELED/UNKNOWN
        // state is a failure, not only when Finix happens to echo a failure_message.
        let is_failure = matches!(
            response.state,
            FinixPaymentStatus::Failed | FinixPaymentStatus::Canceled | FinixPaymentStatus::Unknown
        );

        let flow_response = if is_failure {
            Err(ErrorResponse {
                code: response
                    .failure_code
                    .clone()
                    .unwrap_or_else(|| consts::NO_ERROR_CODE.to_string()),
                message: response
                    .failure_message
                    .clone()
                    .unwrap_or_else(|| consts::NO_ERROR_MESSAGE.to_string()),
                reason: None,
                status_code: item.http_code,
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: Some(response.id.clone()),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        } else {
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(response.id.clone()),
                redirection_data: None,
                mandate_reference: Some(Box::new(MandateReference {
                    connector_mandate_id: response
                        .source
                        .clone()
                        .map(|id| id.expose())
                        .map(Into::into),
                    payment_method_id: None,
                    connector_mandate_request_reference_id: None,
                    mandate_metadata: None,
                })),
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(response.id.clone()),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            })
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                connector_response: connector_response_data,
                ..item.router_data.resource_common_data.clone()
            },
            response: flow_response,
            ..item.router_data
        })
    }
}

// =============================================================================
// INCOMING WEBHOOKS
// Ported 1:1 from hyperswitch `crates/hyperswitch_connectors/src/connectors/finix.rs`
// (`impl IncomingWebhook for Finix`) and `finix/transformers/response.rs`
// (`FinixWebhookBody::{get_webhook_object_reference_id, get_webhook_event_type,
// get_dispute_details}`). Hyperswitch (Direct gateway) is the source of truth.
// =============================================================================

use domain_types::connector_types::{
    DisputeWebhookDetailsResponse, DisputeWebhookReference, EventType, PaymentWebhookReference,
    RefundWebhookDetailsResponse, RefundWebhookReference, WebhookDetailsResponse,
    WebhookResourceReference,
};
use domain_types::errors::WebhookError;
use time::PrimitiveDateTime;
