use std::collections::HashMap;

use common_enums::{AttemptStatus, CountryAlpha2, Currency, RefundStatus};
use common_utils::{pii::UpiVpaMaskingStrategy, types::FloatMajorUnit, Method};
use domain_types::{
    connector_flow::{Authorize, PSync, RSync, Refund},
    connector_types::{
        PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData, PaymentsSyncData,
        RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData, ResponseId,
    },
    errors::{ConnectorError, IntegrationError},
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    payment_method_data::{
        BankRedirectData, PaymentMethodData, PaymentMethodDataTypes, RealTimePaymentData, UpiData,
    },
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_response_types::RedirectForm,
};
use error_stack::{Report, ResultExt};
use hyperswitch_masking::{ExposeInterface, Secret};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::types::ResponseRouterData;

mod common;
mod psync;
mod refund;
mod rsync;

pub use common::*;
pub use psync::*;
pub use refund::*;
pub use rsync::*;

// ===== ERROR RESPONSE =====
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IatapayErrorResponse {
    pub status: Option<u16>,
    pub error: String,
    pub message: Option<String>,
    pub reason: Option<String>,
}

// ===== OAUTH 2.0 ACCESS TOKEN STRUCTURES =====
#[derive(Debug, Clone, Serialize)]
pub struct IatapayAuthUpdateRequest {
    pub grant_type: String,
    pub scope: String,
}

impl IatapayAuthUpdateRequest {
    pub fn new(grant_type: String) -> Self {
        Self {
            grant_type,
            scope: "payment".to_string(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct IatapayAuthUpdateResponse {
    pub access_token: Secret<String>,
    pub expires_in: i64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct IatapayAccessTokenErrorResponse {
    pub error: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

// ===== REQUEST STRUCTURES =====
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IatapayPaymentsRequest {
    pub merchant_id: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merchant_payment_id: Option<String>,
    pub amount: FloatMajorUnit,
    pub currency: Currency,
    pub country: CountryAlpha2,
    pub locale: String,
    pub redirect_urls: RedirectUrls,
    pub notification_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payer_info: Option<PayerInfo>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RedirectUrls {
    pub success_url: String,
    pub failure_url: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PayerInfo {
    pub token_id: Secret<String>,
}

// ===== HELPER FUNCTIONS =====

/// Determine country code from payment method data
fn get_country_from_payment_method<T>(
    payment_method_data: &PaymentMethodData<T>,
) -> Result<CountryAlpha2, Report<IntegrationError>>
where
    T: PaymentMethodDataTypes,
{
    match payment_method_data {
        // UPI methods → India
        PaymentMethodData::Upi(_) => Ok(CountryAlpha2::IN),

        // Bank Redirect methods
        PaymentMethodData::BankRedirect(redirect_data) => match redirect_data {
            // iDEAL → Netherlands
            BankRedirectData::Ideal { .. } => Ok(CountryAlpha2::NL),
            // LocalBankRedirect → Austria
            BankRedirectData::LocalBankRedirect { .. } => Ok(CountryAlpha2::AT),
            _ => Err(Report::new(IntegrationError::NotSupported {
                message: "Unsupported bank redirect type for Iatapay".to_string(),
                connector: "Iatapay",
                context: Default::default(),
            })),
        },

        // Real-time payment methods
        PaymentMethodData::RealTimePayment(rtp_data) => match &**rtp_data {
            // DuitNow → Malaysia
            RealTimePaymentData::DuitNow {} => Ok(CountryAlpha2::MY),
            // FPS → Hong Kong
            RealTimePaymentData::Fps {} => Ok(CountryAlpha2::HK),
            // PromptPay → Thailand
            RealTimePaymentData::PromptPay {} => Ok(CountryAlpha2::TH),
            // VietQR → Vietnam
            RealTimePaymentData::VietQr {} => Ok(CountryAlpha2::VN),
        },

        _ => Err(Report::new(IntegrationError::NotSupported {
            message: "Payment method not supported by Iatapay".to_string(),
            connector: "Iatapay",
            context: Default::default(),
        })),
    }
}

/// Extract VPA ID from UPI Collect payment method
fn get_vpa_id_from_upi(upi_data: &UpiData) -> Option<Secret<String, UpiVpaMaskingStrategy>> {
    match upi_data {
        UpiData::UpiCollect(collect_data) => collect_data.vpa_id.clone(),
        _ => None,
    }
}

// ===== REQUEST TRANSFORMER =====
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        crate::connectors::iatapay::IatapayRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for IatapayPaymentsRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: crate::connectors::iatapay::IatapayRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let payment_method_data = &item.router_data.request.payment_method_data;

        // Determine country from payment method
        let country = get_country_from_payment_method(payment_method_data)?;

        // Format locale as "en-{country}"
        let locale = format!("en-{country}");

        // Extract merchant ID from connector auth
        let auth = IatapayAuthType::try_from(&item.router_data.connector_config)?;
        let merchant_id = auth.merchant_id.clone();

        // Extract payer info (only for UPI Collect)
        let payer_info = match payment_method_data {
            PaymentMethodData::Upi(upi_data) => {
                get_vpa_id_from_upi(upi_data).map(|vpa_id| PayerInfo {
                    token_id: Secret::new(vpa_id.expose()),
                })
            }
            _ => None,
        };

        // Get return URL and webhook URL
        let return_url = item.router_data.request.router_return_url.clone().ok_or(
            IntegrationError::MissingRequiredField {
                field_name: "router_return_url",
                context: Default::default(),
            },
        )?;

        let webhook_url = item.router_data.request.webhook_url.clone().ok_or(
            IntegrationError::MissingRequiredField {
                field_name: "webhook_url",
                context: Default::default(),
            },
        )?;

        // Convert amount from MinorUnit to FloatMajorUnit
        let amount = domain_types::utils::convert_amount(
            item.connector.amount_converter,
            &item.router_data.request.money,
        )?;

        Ok(Self {
            merchant_id,
            merchant_payment_id: Some(
                item.router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
            amount,
            currency: item.router_data.request.currency,
            country,
            locale,
            redirect_urls: RedirectUrls {
                success_url: return_url.clone(),
                failure_url: return_url,
            },
            notification_url: webhook_url,
            payer_info,
        })
    }
}

// ===== RESPONSE TRANSFORMER =====
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<IatapayPaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<IatapayPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        let router_data = &item.router_data;

        // Map connector status to standard status
        let status = AttemptStatus::from(response.status.clone());

        // Handle failure cases
        if let Some(failure_code) = &response.failure_code {
            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status: AttemptStatus::Failure,
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    code: failure_code.clone(),
                    message: response.failure_details.clone().unwrap_or_default(),
                    reason: response.failure_details.clone(),
                    status_code: item.http_code,
                    attempt_status: Some(FlowStatus::Payment(AttemptStatus::Failure)),
                    connector_transaction_id: response.iata_payment_id.clone(),
                    network_decline_code: None,
                    network_advice_code: None,
                    network_error_message: None,
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..router_data.clone()
            });
        }

        // Build payment response data based on checkout methods
        let payments_response_data = match &response.checkout_methods {
            Some(checkout_methods) => {
                let form_fields = HashMap::new();
                let (connector_metadata, redirection_data) = match checkout_methods
                    .redirect
                    .redirect_url
                    .to_lowercase()
                    .ends_with("qr")
                {
                    true => {
                        // QR code flow - store in metadata
                        let mut metadata_map = HashMap::new();
                        metadata_map.insert(
                            "qr_code_url".to_string(),
                            Value::String(checkout_methods.redirect.redirect_url.clone()),
                        );
                        let metadata_value = serde_json::to_value(metadata_map).change_context(
                            crate::utils::response_handling_fail_for_connector(
                                item.http_code,
                                "iatapay",
                            ),
                        )?;
                        (Some(metadata_value), None)
                    }
                    false => {
                        // Standard redirect flow
                        (
                            None,
                            Some(Box::new(RedirectForm::Form {
                                endpoint: checkout_methods.redirect.redirect_url.clone(),
                                method: Method::Get,
                                form_fields,
                            })),
                        )
                    }
                };

                PaymentsResponseData::TransactionResponse {
                    resource_id: match response.iata_payment_id.clone() {
                        Some(id) => ResponseId::ConnectorTransactionId(id),
                        None => ResponseId::NoResponseId,
                    },
                    redirection_data,
                    mandate_reference: None,
                    connector_metadata,
                    network_txn_id: None,
                    network_txn_link_id: None,
                    connector_response_reference_id: response.merchant_payment_id.clone(),
                    incremental_authorization_allowed: None,
                    status_code: item.http_code,
                    splits: None,
                    payment_account_reference: None,
                }
            }
            None => PaymentsResponseData::TransactionResponse {
                resource_id: match response.iata_payment_id.clone() {
                    Some(id) => ResponseId::ConnectorTransactionId(id),
                    None => ResponseId::NoResponseId,
                },
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: response.merchant_payment_id.clone(),
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            },
        };

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data.clone()
            },
            response: Ok(payments_response_data),
            ..router_data.clone()
        })
    }
}

// ===== OAUTH 2.0 ACCESS TOKEN TRANSFORMERS =====
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        crate::connectors::iatapay::IatapayRouterData<
            RouterDataV2<
                domain_types::connector_flow::ServerAuthenticationToken,
                MerchantAuthenticationFlowData,
                domain_types::connector_types::ServerAuthenticationTokenRequestData,
                domain_types::connector_types::ServerAuthenticationTokenResponseData,
            >,
            T,
        >,
    > for IatapayAuthUpdateRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: crate::connectors::iatapay::IatapayRouterData<
            RouterDataV2<
                domain_types::connector_flow::ServerAuthenticationToken,
                MerchantAuthenticationFlowData,
                domain_types::connector_types::ServerAuthenticationTokenRequestData,
                domain_types::connector_types::ServerAuthenticationTokenResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self::new(item.router_data.request.grant_type.clone()))
    }
}

impl TryFrom<ResponseRouterData<IatapayAuthUpdateResponse, Self>>
    for RouterDataV2<
        domain_types::connector_flow::ServerAuthenticationToken,
        MerchantAuthenticationFlowData,
        domain_types::connector_types::ServerAuthenticationTokenRequestData,
        domain_types::connector_types::ServerAuthenticationTokenResponseData,
    >
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<IatapayAuthUpdateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let mut router_data = item.router_data;

        router_data.response = Ok(
            domain_types::connector_types::ServerAuthenticationTokenResponseData {
                access_token: response.access_token,
                token_type: Some("Bearer".to_string()),
                expires_in: Some(response.expires_in),
            },
        );

        Ok(router_data)
    }
}
