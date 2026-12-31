use super::Calida;
use common_enums::{self, enums, AttemptStatus};
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    pii,
    request::Method,
    types::FloatMajorUnit,
};
use domain_types::{
    connector_flow::Authorize,
    connector_types::{
        PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData, PaymentsSyncData, ResponseId,
    },
    errors::{ConnectorError, IntegrationError},
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes, WalletData},
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, Secret};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::types::ResponseRouterData;

mod common;
mod psync;
mod webhooks;

pub use common::*;
pub use psync::*;
pub use webhooks::*;

// Auth
pub struct CalidaAuthType {
    pub(super) api_key: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for CalidaAuthType {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Calida { api_key, .. } => Ok(Self {
                api_key: api_key.to_owned(),
            }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            }
            .into()),
        }
    }
}

// Requests
#[derive(Debug, Serialize)]
pub struct CalidaPaymentsRequest {
    pub amount: FloatMajorUnit,
    pub currency: enums::Currency,
    pub payment_provider: String,
    pub shop_name: String,
    pub reference: String,
    pub ip_address: Option<Secret<String, pii::IpAddress>>,
    pub first_name: Secret<String>,
    pub last_name: Secret<String>,
    pub billing_address_country_code_iso: enums::CountryAlpha2,
    pub billing_address_city: Secret<String>,
    pub billing_address_line1: Secret<String>,
    pub billing_address_postal_code: Option<Secret<String>>,
    pub webhook_url: url::Url,
    pub success_url: url::Url,
    pub failure_url: url::Url,
}

#[derive(Debug, Serialize)]
pub struct CalidaCaptureRequest;

#[derive(Debug, Serialize)]
pub struct CalidaVoidRequest;

#[derive(Debug, Serialize)]
pub struct CalidaRefundRequest {
    pub amount: FloatMajorUnit,
}

// Request TryFrom implementations
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::CalidaRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for CalidaPaymentsRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: super::CalidaRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        if item.router_data.request.capture_method == Some(enums::CaptureMethod::Manual) {
            return Err(IntegrationError::CaptureMethodNotSupported {
                context: Default::default(),
            }
            .into());
        }
        match item.router_data.request.payment_method_data.clone() {
            PaymentMethodData::Wallet(WalletData::BluecodeRedirect {}) => {
                let amount = item
                    .connector
                    .amount_converter
                    .convert(&item.router_data.request.money)
                    .change_context(IntegrationError::RequestEncodingFailed {
                        context: Default::default(),
                    })?;
                let ConnectorSpecificConfig::Calida {
                    shop_name: Some(shop_name),
                    ..
                } = &item.router_data.connector_config
                else {
                    return Err(IntegrationError::MissingRequiredField {
                        field_name: "shop_name",
                        context: Default::default(),
                    }
                    .into());
                };
                let shop_name = shop_name.clone().expose().to_owned();

                Ok(Self {
                    amount,
                    currency: item.router_data.request.currency,
                    payment_provider: "bluecode_payment".to_string(),
                    shop_name,
                    reference: item
                        .router_data
                        .resource_common_data
                        .connector_request_reference_id
                        .clone(),
                    ip_address: item.router_data.request.get_ip_address_as_optional(),
                    first_name: item
                        .router_data
                        .resource_common_data
                        .get_billing_first_name()?,
                    last_name: item
                        .router_data
                        .resource_common_data
                        .get_billing_last_name()?,
                    billing_address_country_code_iso: item
                        .router_data
                        .resource_common_data
                        .get_billing_country()?,
                    billing_address_city: item
                        .router_data
                        .resource_common_data
                        .get_billing_city()?,
                    billing_address_line1: item
                        .router_data
                        .resource_common_data
                        .get_billing_line1()?,
                    billing_address_postal_code: item
                        .router_data
                        .resource_common_data
                        .get_optional_billing_zip(),
                    webhook_url: url::Url::parse(&item.router_data.request.get_webhook_url()?)
                        .change_context(IntegrationError::UrlParsingFailed {
                            context: Default::default(),
                        })?,
                    success_url: url::Url::parse(
                        &item.router_data.request.get_router_return_url()?,
                    )
                    .change_context(IntegrationError::UrlParsingFailed {
                        context: Default::default(),
                    })?,
                    failure_url: url::Url::parse(
                        &item.router_data.request.get_router_return_url()?,
                    )
                    .change_context(IntegrationError::UrlParsingFailed {
                        context: Default::default(),
                    })?,
                })
            }
            _ => Err(IntegrationError::NotImplemented(
                "Payment method".to_string(),
                Default::default(),
            )
            .into()),
        }
    }
}

// Responses
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalidaPaymentsResponse {
    pub id: i64,
    pub order_id: String,
    pub amount: FloatMajorUnit,
    pub currency: enums::Currency,
    pub charged_amount: FloatMajorUnit,
    pub charged_currency: enums::Currency,
    pub status: CalidaPaymentStatus,
    pub payment_link: url::Url,
    pub etoken: Secret<String>,
    pub payment_request_id: String,
}

// Response TryFrom implementations

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize],
    connector: Calida<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Calida),
    flow: Authorize,
    source: CalidaPaymentStatus,
    mapping: |status| {
        CalidaPaymentStatus::Completed => success(Charged),
        CalidaPaymentStatus::Failed => failure(Failure),
        CalidaPaymentStatus::Pending
        | CalidaPaymentStatus::PaymentInitiated => non_terminal(AuthenticationPending),
        CalidaPaymentStatus::ManualProcessing => non_terminal(Pending),
    },
    runtime: {
        request: PaymentsAuthorizeData<T>,
        response: CalidaPaymentsResponse,
        source: |_common_data, _request, response, _http_status_code| Ok(response.status),
    },
}

impl<F, T> TryFrom<ResponseRouterData<CalidaPaymentsResponse, Self>>
    for RouterDataV2<F, PaymentFlowData, T, PaymentsResponseData>
where
    T: Clone,
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<CalidaPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let redirection_data = Some(domain_types::router_response_types::RedirectForm::Form {
            endpoint: item.response.payment_link.to_string(),
            method: Method::Get,
            form_fields: Default::default(),
        });
        let response = Ok(PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(item.response.order_id),
            redirection_data: redirection_data.map(Box::new),
            mandate_reference: None,
            connector_metadata: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: Some(item.response.payment_request_id),
            incremental_authorization_allowed: None,
            status_code: item.http_code,
            splits: None,
            payment_account_reference: None,
        });

        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status: AttemptStatus::from(item.response.status),
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

// Error
#[derive(Debug, Serialize, Deserialize)]
pub struct CalidaErrorResponse {
    pub message: String,
    pub context_data: std::collections::HashMap<String, Value>,
}
