use crate::types::ResponseRouterData;
use common_enums::{AttemptStatus, RefundStatus};
use common_utils::consts;
use domain_types::errors::{ConnectorError, IntegrationError};
use domain_types::payment_method_data::Card as DomainCard;
use domain_types::payment_method_data::RawCardNumber;
use domain_types::{
    connector_flow::{Authorize, Capture, RSync, Refund, SetupMandate, Void},
    connector_types::{
        PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData, PaymentsCaptureData,
        PaymentsResponseData, RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData,
        ResponseId, SetupMandateRequestData,
    },
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes},
    router_data::{
        AdditionalPaymentMethodConnectorResponse, ConnectorResponseData, ErrorResponse, FlowStatus,
    },
    router_data_v2::RouterDataV2,
    utils::{get_card_issuer, CardIssuer},
};
use error_stack::{Report, ResultExt};
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};
use std::fmt::Debug;

// Re-export from common utils for use in this connector
use crate::utils::CardTypeCode;
pub use crate::utils::{convert_metadata_to_merchant_defined_info, MerchantDefinedInformation};

mod common;
mod psync;
mod refund;
mod rsync;
mod utils;
mod void;

pub use common::*;
pub use refund::*;
pub use rsync::*;
use utils::*;
pub use void::*;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WellsfargoPaymentsRequest<T: PaymentMethodDataTypes> {
    processing_information: ProcessingInformation,
    payment_information: PaymentInformation<T>,
    order_information: OrderInformationWithBill,
    client_reference_information: ClientReferenceInformation,
    #[serde(skip_serializing_if = "Option::is_none")]
    merchant_defined_information: Option<Vec<MerchantDefinedInformation>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WellsfargoCaptureRequest {
    processing_information: Option<ProcessingInformation>,
    order_information: OrderInformationWithBill,
    client_reference_information: ClientReferenceInformation,
    merchant_defined_information: Option<Vec<MerchantDefinedInformation>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WellsfargoZeroMandateRequest<T: PaymentMethodDataTypes> {
    processing_information: ProcessingInformation,
    payment_information: PaymentInformation<T>,
    order_information: OrderInformationWithBill,
    client_reference_information: ClientReferenceInformation,
}

// ERROR RESPONSE STRUCTURES

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum WellsfargoErrorResponse {
    AuthenticationError(Box<WellsfargoAuthenticationErrorResponse>),
    NotAvailableError(NotAvailableErrorResponse),
    StandardError(StandardErrorResponse),
}

#[derive(Debug, Deserialize, Serialize)]
pub struct WellsfargoAuthenticationErrorResponse {
    pub response: AuthenticationErrorInformation,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct AuthenticationErrorInformation {
    pub rmsg: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StandardErrorResponse {
    pub id: Option<String>, // Transaction ID if available in error response
    pub error_information: Option<WellsfargoErrorInformation>,
    pub status: Option<String>,
    pub message: Option<String>,
    pub reason: Option<String>,
    pub details: Option<Vec<ErrorInfo>>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct NotAvailableErrorResponse {
    pub id: Option<String>, // Transaction ID if available in error response
    pub errors: Vec<NotAvailableErrorObject>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct NotAvailableErrorObject {
    #[serde(rename = "type")]
    pub error_type: Option<String>,
    pub message: Option<String>,
}

// AUTH TYPE

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WellsfargoAuthType {
    pub api_key: Secret<String>,
    pub merchant_account: Secret<String>,
    pub api_secret: Secret<String>,
}

impl TryFrom<&domain_types::router_data::ConnectorSpecificConfig> for WellsfargoAuthType {
    type Error = Report<IntegrationError>;

    fn try_from(
        auth_type: &domain_types::router_data::ConnectorSpecificConfig,
    ) -> Result<Self, Self::Error> {
        use domain_types::router_data::ConnectorSpecificConfig;
        match auth_type {
            ConnectorSpecificConfig::Wellsfargo {
                api_key,
                merchant_account,
                api_secret,
                ..
            } => Ok(Self {
                api_key: api_key.clone(),
                merchant_account: merchant_account.clone(),
                api_secret: api_secret.clone(),
            }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            }
            .into()),
        }
    }
}

// REQUEST CONVERSION - TryFrom RouterDataV2 to WellsfargoPaymentsRequest

// Specific implementation for Authorize flow
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WellsFargoRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for WellsfargoPaymentsRequest<T>
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: WellsFargoRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        // Access the router_data directly
        let router_data = &item.router_data;
        let request = &router_data.request;
        let common_data = &router_data.resource_common_data;

        // Get payment method data
        let payment_information = match &request.payment_method_data {
            PaymentMethodData::Card(card_data) => {
                let card_type = get_card_type_code(card_data)?;

                let card = Card {
                    number: card_data.card_number.clone(),
                    expiration_month: card_data.card_exp_month.clone(),
                    expiration_year: card_data.card_exp_year.clone(),
                    security_code: Some(card_data.card_cvc.clone()),
                    card_type: Some(card_type),
                };
                PaymentInformation::Cards(Box::new(CardPaymentInformation { card }))
            }
            // Connector supports these but not yet implemented
            PaymentMethodData::Wallet(_)
            | PaymentMethodData::PaymentMethodToken(_)
            | PaymentMethodData::NetworkToken(_) => Err(IntegrationError::NotImplemented(
                "Payment method supported by connector but not yet implemented".to_string(),
                Default::default(),
            ))?,
            // Connector does not support these payment methods
            PaymentMethodData::CardDetailsForNetworkTransactionId(_)
            | PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::PayLater(_)
            | PaymentMethodData::BankRedirect(_)
            | PaymentMethodData::BankDebit(_)
            | PaymentMethodData::BankTransfer(_)
            | PaymentMethodData::Crypto(_)
            | PaymentMethodData::MandatePayment
            | PaymentMethodData::Reward
            | PaymentMethodData::RealTimePayment(_)
            | PaymentMethodData::Upi(_)
            | PaymentMethodData::Voucher(_)
            | PaymentMethodData::GiftCard(_)
            | PaymentMethodData::OpenBanking(_)
            | PaymentMethodData::WalletProxy(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
            | PaymentMethodData::CardWithNoCvc(_)
            | PaymentMethodData::MobilePayment(_) => Err(IntegrationError::NotSupported {
                message: "Payment method".to_string(),
                connector: "Wellsfargo",
                context: Default::default(),
            })?,
        };

        // Get amount and currency - amount is in minor units (cents)
        let currency = request.currency;

        // Convert amount using the framework's amount converter
        let total_amount = item
            .connector
            .amount_converter
            .convert(&request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })
            .attach_printable("Failed to convert amount for Wells Fargo payment")?;

        let amount_details = Amount {
            total_amount,
            currency,
        };

        // Build billing information if available
        let billing = common_data.address.get_payment_billing();
        let email = request
            .email
            .clone()
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "email",
                context: Default::default(),
            })?;

        // Convert Email type to Secret<String>
        // Email wraps Secret<String, EmailStrategy>, we need to extract and re-wrap
        let email_inner = email.expose();
        let email_secret = Secret::new(email_inner.expose());

        let bill_to = billing
            .map(|addr| {
                let phone_number = addr.get_phone_with_country_code().ok();
                addr.address
                    .as_ref()
                    .map(|details| BillTo {
                        first_name: details.first_name.clone(),
                        last_name: details.last_name.clone(),
                        address1: details.line1.clone(),
                        locality: details.city.clone(),
                        administrative_area: details.to_state_code_as_optional().ok().flatten(),
                        postal_code: details.zip.clone(),
                        country: details.country,
                        email: email_secret.clone(),
                        phone_number: phone_number.clone(),
                    })
                    .unwrap_or_else(|| BillTo {
                        first_name: None,
                        last_name: None,
                        address1: None,
                        locality: None,
                        administrative_area: None,
                        postal_code: None,
                        country: None,
                        email: email_secret.clone(),
                        phone_number,
                    })
            })
            .or_else(|| {
                Some(BillTo {
                    first_name: None,
                    last_name: None,
                    address1: None,
                    locality: None,
                    administrative_area: None,
                    postal_code: None,
                    country: None,
                    email: email_secret.clone(),
                    phone_number: None,
                })
            });

        let order_information = OrderInformationWithBill {
            amount_details,
            bill_to,
        };

        // Processing information
        let processing_information = ProcessingInformation {
            commerce_indicator: CommerceIndicator::Internet,
            capture: request
                .capture_method
                .map(|method| matches!(method, common_enums::CaptureMethod::Automatic)),
            action_list: None,
            action_token_types: None,
            authorization_options: None,
            capture_options: None,
            payment_solution: None,
        };

        // Client reference - use payment_id from common data
        let client_reference_information = ClientReferenceInformation {
            code: Some(common_data.connector_request_reference_id.clone()),
        };

        // Merchant defined information from metadata
        let merchant_defined_information = request
            .metadata
            .clone()
            .map(|metadata| convert_metadata_to_merchant_defined_info(metadata.expose()));

        Ok(Self {
            processing_information,
            payment_information,
            order_information,
            client_reference_information,
            merchant_defined_information,
        })
    }
}

// CAPTURE REQUEST CONVERSION - TryFrom RouterDataV2 to WellsfargoCaptureRequest

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WellsFargoRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for WellsfargoCaptureRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: WellsFargoRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        let common_data = &router_data.resource_common_data;

        // Amount information
        let currency = request.currency;

        // Convert amount using the framework's amount converter
        let total_amount = item
            .connector
            .amount_converter
            .convert(&request.capture_money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })
            .attach_printable("Failed to convert amount for Wells Fargo payment")?;

        let amount_details = Amount {
            total_amount,
            currency,
        };

        // Build bill_to if billing information is available
        let billing = common_data.address.get_payment_billing();
        let bill_to = billing.map(|addr| {
            let phone_number = addr.get_phone_with_country_code().ok();
            let email_secret = addr
                .email
                .clone()
                .map(|e| Secret::new(e.expose().expose()))
                .unwrap_or_else(|| Secret::new(String::new()));
            addr.address
                .as_ref()
                .map(|details| BillTo {
                    first_name: details.first_name.clone(),
                    last_name: details.last_name.clone(),
                    address1: details.line1.clone(),
                    locality: details.city.clone(),
                    administrative_area: details.to_state_code_as_optional().ok().flatten(),
                    postal_code: details.zip.clone(),
                    country: details.country,
                    email: email_secret.clone(),
                    phone_number: phone_number.clone(),
                })
                .unwrap_or_else(|| BillTo {
                    first_name: None,
                    last_name: None,
                    address1: None,
                    locality: None,
                    administrative_area: None,
                    postal_code: None,
                    country: None,
                    email: email_secret,
                    phone_number,
                })
        });

        let order_information = OrderInformationWithBill {
            amount_details,
            bill_to,
        };

        // Client reference - use connector_request_reference_id from common data
        let client_reference_information = ClientReferenceInformation {
            code: Some(common_data.connector_request_reference_id.clone()),
        };

        // Processing information with capture options
        let processing_information = ProcessingInformation {
            commerce_indicator: CommerceIndicator::Internet,
            capture: None,
            action_list: None,
            action_token_types: None,
            authorization_options: None,
            capture_options: Some(WellsfargoCaptureOptions {
                capture_sequence_number: 1,
                total_capture_count: 1,
            }),
            payment_solution: None,
        };

        // Merchant defined information from metadata
        let merchant_defined_information = request
            .metadata
            .clone()
            .map(|m| convert_metadata_to_merchant_defined_info(m.expose()));

        Ok(Self {
            processing_information: Some(processing_information),
            order_information,
            client_reference_information,
            merchant_defined_information,
        })
    }
}

// SETUPMANDATE REQUEST CONVERSION

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WellsFargoRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for WellsfargoZeroMandateRequest<T>
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: WellsFargoRouterData<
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
        let request = &router_data.request;
        let common_data = &router_data.resource_common_data;

        // Get email - required for mandate setup
        let email = request
            .email
            .clone()
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "email",
                context: Default::default(),
            })?;
        let email_secret = Secret::new(email.peek().to_string());

        // Create billing information from address data
        let billing_address = common_data.address.get_payment_method_billing();

        let bill_to = billing_address
            .map(|addr| {
                let phone_number = addr.get_phone_with_country_code().ok();
                addr.address
                    .as_ref()
                    .map(|addr_details| BillTo {
                        first_name: addr_details.first_name.clone(),
                        last_name: addr_details.last_name.clone(),
                        address1: addr_details.line1.clone(),
                        locality: addr_details.city.clone(),
                        administrative_area: addr_details
                            .to_state_code_as_optional()
                            .ok()
                            .flatten(),
                        postal_code: addr_details.zip.clone(),
                        country: addr_details.country,
                        email: email_secret.clone(),
                        phone_number: phone_number.clone(),
                    })
                    .unwrap_or_else(|| BillTo {
                        first_name: request.customer_name.clone().map(Secret::new),
                        last_name: None,
                        address1: None,
                        locality: None,
                        administrative_area: None,
                        postal_code: None,
                        country: None,
                        email: email_secret.clone(),
                        phone_number,
                    })
            })
            .or_else(|| {
                // Fallback to minimal billing info if no address
                Some(BillTo {
                    first_name: request.customer_name.clone().map(Secret::new),
                    last_name: None,
                    address1: None,
                    locality: None,
                    administrative_area: None,
                    postal_code: None,
                    country: None,
                    email: email_secret.clone(),
                    phone_number: None,
                })
            });

        // Zero amount for mandate setup
        let order_information = OrderInformationWithBill {
            amount_details: Amount {
                total_amount: common_utils::types::StringMajorUnit::zero(),
                currency: request.currency,
            },
            bill_to,
        };

        // Processing information for mandate
        let processing_information = ProcessingInformation {
            commerce_indicator: CommerceIndicator::Internet,
            capture: Some(false),
            action_list: Some(vec![WellsfargoActionsList::TokenCreate]),
            action_token_types: Some(vec![
                WellsfargoActionsTokenType::PaymentInstrument,
                WellsfargoActionsTokenType::Customer,
            ]),
            authorization_options: Some(WellsfargoAuthorizationOptions {
                initiator: Some(WellsfargoPaymentInitiator {
                    initiator_type: Some(WellsfargoPaymentInitiatorTypes::Customer),
                    credential_stored_on_file: Some(true),
                    stored_credential_used: None,
                }),
                merchant_initiated_transaction: None,
            }),
            capture_options: None,
            payment_solution: None,
        };

        // Payment information from card
        let payment_information = match &request.payment_method_data {
            PaymentMethodData::Card(card_data) => {
                let card_type = get_card_type_code(card_data)?;
                PaymentInformation::Cards(Box::new(CardPaymentInformation {
                    card: Card {
                        number: card_data.card_number.clone(),
                        expiration_month: card_data.card_exp_month.clone(),
                        expiration_year: card_data.card_exp_year.clone(),
                        security_code: Some(card_data.card_cvc.clone()),
                        card_type: Some(card_type),
                    },
                }))
            }
            _ => {
                return Err(error_stack::report!(IntegrationError::NotSupported {
                    message: "Payment method not supported for SetupMandate".to_string(),
                    connector: "Wellsfargo",
                    context: Default::default(),
                }));
            }
        };

        // Client reference - use payment_id
        let client_reference_information = ClientReferenceInformation {
            code: Some(common_data.connector_request_reference_id.clone()),
        };

        Ok(Self {
            processing_information,
            payment_information,
            order_information,
            client_reference_information,
        })
    }
}

// RESPONSE CONVERSION - TryFrom ResponseRouterData to RouterDataV2

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<WellsfargoPaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<WellsfargoPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        // For Authorize flow, determine if it's auto-capture or manual based on capture_method
        let is_auto_capture = item
            .router_data
            .request
            .capture_method
            .map(|method| matches!(method, common_enums::CaptureMethod::Automatic))
            .unwrap_or(false);
        let status = map_attempt_status(
            &response.status,
            is_auto_capture,
            &response.error_information,
        );

        // Check if the payment was successful
        let response_data = if is_payment_successful(&response.status, &response.status_information)
        {
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(response.id.clone()),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: response
                    .processor_information
                    .as_ref()
                    .and_then(|info| info.network_transaction_id.clone()),
                network_txn_link_id: None,
                connector_response_reference_id: response
                    .client_reference_information
                    .as_ref()
                    .and_then(|info| info.code.clone()),
                incremental_authorization_allowed: Some(status == AttemptStatus::Authorized),
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            })
        } else {
            // Build error response using helper function
            Err(build_error_response(
                response,
                item.http_code,
                Some(status),
                consts::NO_ERROR_MESSAGE,
            ))
        };

        // Build connector response with additional payment method data
        let connector_response = response
            .processor_information
            .as_ref()
            .map(AdditionalPaymentMethodConnectorResponse::from)
            .map(ConnectorResponseData::with_additional_payment_method_data);

        Ok(Self {
            response: response_data,
            resource_common_data: PaymentFlowData {
                status,
                connector_response,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

// Capture Response Conversion - Reuses same response structure as Authorize
impl TryFrom<ResponseRouterData<WellsfargoPaymentsResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<WellsfargoPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        // For Capture flow, capture=true
        let status = map_attempt_status(&response.status, true, &response.error_information);

        // Check if the capture was successful
        let response_data = if is_payment_successful(&response.status, &response.status_information)
        {
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(response.id.clone()),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: response
                    .processor_information
                    .as_ref()
                    .and_then(|info| info.network_transaction_id.clone()),
                network_txn_link_id: None,
                connector_response_reference_id: response
                    .client_reference_information
                    .as_ref()
                    .and_then(|info| info.code.clone()),
                incremental_authorization_allowed: Some(status == AttemptStatus::Authorized),
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            })
        } else {
            // Build error response using helper function
            Err(build_error_response(
                response,
                item.http_code,
                Some(status),
                consts::NO_ERROR_MESSAGE,
            ))
        };

        Ok(Self {
            response: response_data,
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

// SETUPMANDATE RESPONSE CONVERSION

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<WellsfargoPaymentsResponse, Self>>
    for RouterDataV2<
        SetupMandate,
        PaymentFlowData,
        SetupMandateRequestData<T>,
        PaymentsResponseData,
    >
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<WellsfargoPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        // For SetupMandate flow, capture=false (zero-dollar auth)
        let mut status = map_attempt_status(&response.status, false, &response.error_information);

        // Check if the mandate setup was successful
        let response_data = if is_payment_successful(&response.status, &response.status_information)
        {
            // Extract mandate reference from token information
            // Wells Fargo returns both payment_instrument.id and customer.id in token_information
            // We store payment_instrument.id as the connector_mandate_id for future recurring payments
            let mandate_reference = response
                .token_information
                .as_ref()
                .and_then(|token_info| token_info.payment_instrument.as_ref())
                .map(|instrument| {
                    domain_types::connector_types::MandateReference {
                        connector_mandate_id: Some(instrument.id.clone().expose()),
                        payment_method_id: None, // Could potentially use token_information.customer.id here if needed
                        connector_mandate_request_reference_id: None,
                        mandate_metadata: None,
                    }
                });

            // In case of zero auth mandates we want to make the payment reach the terminal status
            // so we are converting the authorized status to charged as well.
            if status == AttemptStatus::Authorized {
                status = AttemptStatus::Charged;
            }

            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(response.id.clone()),
                redirection_data: None,
                mandate_reference: mandate_reference.map(Box::new),
                connector_metadata: None,
                network_txn_id: response
                    .processor_information
                    .as_ref()
                    .and_then(|info| info.network_transaction_id.clone()),
                network_txn_link_id: None,
                connector_response_reference_id: response
                    .client_reference_information
                    .as_ref()
                    .and_then(|info| info.code.clone())
                    .or_else(|| Some(response.id.clone())),
                incremental_authorization_allowed: Some(status == AttemptStatus::Authorized),
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            })
        } else {
            // Build error response using helper function
            Err(build_error_response(
                response,
                item.http_code,
                Some(status),
                consts::NO_ERROR_MESSAGE,
            ))
        };

        // Build connector response with additional payment method data
        let connector_response = response
            .processor_information
            .as_ref()
            .map(AdditionalPaymentMethodConnectorResponse::from)
            .map(ConnectorResponseData::with_additional_payment_method_data);

        Ok(Self {
            response: response_data,
            resource_common_data: PaymentFlowData {
                status,
                connector_response,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

/// Combines error information into a formatted error message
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
