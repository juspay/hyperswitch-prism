use crate::{connectors::hyperpg::HyperpgRouterData, types::ResponseRouterData};
use common_enums::{AttemptStatus, RefundStatus};
use common_utils::{request::Method, AmountConvertor, FloatMajorUnit, FloatMajorUnitForConnector};
use domain_types::errors::{ConnectorError, IntegrationError};
use domain_types::router_response_types::RedirectForm;
use domain_types::{
    connector_flow::{Authorize, PSync, RSync, Refund},
    connector_types::{
        PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData, PaymentsSyncData,
        RefundFlowData, RefundSyncData, RefundsData, RefundsResponseData, ResponseId,
    },
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes},
    router_data::ConnectorSpecificConfig,
    router_data_v2::RouterDataV2,
    utils,
};
use error_stack::ResultExt;
use hyperswitch_masking::{PeekInterface, Secret};
use serde::{Deserialize, Serialize};
use std::fmt;

mod common;
mod psync;
mod refund;
mod rsync;

pub use common::*;
pub use psync::*;
pub use refund::*;
pub use rsync::*;

pub const JSON: &str = "json";

// ===== ERROR RESPONSE =====
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HyperpgErrorResponse {
    pub error_message: Option<String>,
    pub status: Option<String>,
    pub error_code: Option<String>,
    pub error_info: Option<HyperpgErrorInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HyperpgErrorInfo {
    pub user_message: Option<String>,
    pub fields: Option<Vec<HyperpgErrorField>>,
    pub request_id: Option<String>,
    pub developer_message: Option<String>,
    pub code: Option<String>,
    pub category: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HyperpgErrorField {
    pub field_name: Option<String>,
    pub reason: Option<String>,
}

// ===== REQUEST TYPES =====

#[derive(Debug, Serialize)]
pub struct HyperpgAuthorizeRequest {
    pub merchant_id: String,
    pub payment_method_type: HyperpgPaymentMethodType,
    pub card_number: Option<Secret<String>>,
    pub card_security_code: Option<Secret<String>>,
    pub card_exp_month: Option<String>,
    pub card_exp_year: Option<String>,
    pub name_on_card: Option<String>,
    pub format: String,
    pub redirect_after_payment: bool,
    pub order: HyperpgOrderData,
}

#[derive(Debug, Serialize)]
pub enum HyperpgPaymentMethodType {
    CARD,
}

#[derive(Debug, Serialize)]
pub struct HyperpgOrderData {
    pub order_id: String,
    pub amount: FloatMajorUnit,
    pub currency: String,
    pub return_url: Option<String>,
}

impl<T: PaymentMethodDataTypes + fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        HyperpgRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for HyperpgAuthorizeRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        wrapper: HyperpgRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = wrapper.router_data;

        let payment_method_data = router_data.request.payment_method_data.clone();

        let (
            payment_method_type,
            card_number,
            name_on_card,
            card_exp_month,
            card_exp_year,
            card_security_code,
        ) = match payment_method_data {
            PaymentMethodData::Card(card) => {
                let card_number = Some(Secret::new(card.card_number.peek().to_string()));
                let card_exp_month = Some(card.card_exp_month.peek().clone());
                let card_exp_year = Some(card.card_exp_year.peek().clone());
                let card_security_code = Some(card.card_cvc.clone());
                let name_on_card = card.card_holder_name.as_ref().map(|n| n.peek().clone());

                (
                    HyperpgPaymentMethodType::CARD,
                    card_number,
                    name_on_card,
                    card_exp_month,
                    card_exp_year,
                    card_security_code,
                )
            }
            PaymentMethodData::Wallet(_wallet) => {
                return Err(error_stack::report!(IntegrationError::NotImplemented(
                    "Wallet payment method support is not yet implemented".to_string(),
                    Default::default()
                )));
            }
            PaymentMethodData::PayLater(_paylater) => {
                return Err(error_stack::report!(IntegrationError::NotSupported {
                    message: "PayLater payment method is not supported".to_string(),
                    connector: "hyperpg",
                    context: Default::default()
                }));
            }
            PaymentMethodData::Voucher(_voucher) => {
                return Err(error_stack::report!(IntegrationError::NotImplemented(
                    "Voucher payment method support is not yet implemented".to_string(),
                    Default::default()
                )));
            }
            _ => {
                return Err(error_stack::report!(IntegrationError::NotImplemented(
                    "This payment method is not implemented".to_string(),
                    Default::default()
                )));
            }
        };

        // Convert amount using the connector's amount_converter
        let amount = utils::convert_amount(
            wrapper.connector.amount_converter,
            &router_data.request.money,
        )?;

        let auth_type = HyperpgAuthType::try_from(&router_data.connector_config)?;

        Ok(Self {
            merchant_id: auth_type.merchant_id.peek().to_string(),
            payment_method_type,
            card_number,
            card_security_code,
            card_exp_month,
            card_exp_year,
            name_on_card,
            format: JSON.to_string(),
            redirect_after_payment: true,
            order: HyperpgOrderData {
                order_id: router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
                amount,
                currency: router_data.request.currency.to_string(),
                return_url: router_data.request.router_return_url.clone(),
            },
        })
    }
}

#[derive(Debug, Serialize)]
pub struct HyperpgVoidRequest {
    pub unique_request_id: String,
    pub amount: FloatMajorUnit,
}

// ===== RESPONSE TYPES =====

#[derive(Debug, Deserialize, Serialize)]
pub struct HyperpgAuthorizeResponse {
    pub order_id: String,
    pub status: HyperpgPaymentStatus,
    pub txn_id: String,
    pub payment: Option<PaymentResponse>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PaymentResponse {
    pub authentication: Option<Authentication>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Authentication {
    pub url: String,
}

// ===== RESPONSE TRANSFORMERS =====

impl<T: PaymentMethodDataTypes + fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<HyperpgAuthorizeResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<HyperpgAuthorizeResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        let router_data = item.router_data;

        let status = AttemptStatus::from(&response.status);

        let connector_metadata = serde_json::json!(HyperpgMeta {
            order_id: Some(response.order_id.clone())
        });

        let redirection_data = response.payment.as_ref().and_then(|links| {
            links.authentication.as_ref().map(|authentication| {
                Box::new(RedirectForm::Form {
                    endpoint: authentication.url.clone(),
                    method: Method::Get,
                    form_fields: Default::default(),
                })
            })
        });

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(response.txn_id.clone()),
                connector_response_reference_id: Some(response.order_id.clone()),
                redirection_data,
                mandate_reference: None,
                connector_metadata: Some(connector_metadata),
                network_txn_id: None,
                network_txn_link_id: None,
                incremental_authorization_allowed: None,
                status_code: item.http_code,
                splits: None,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status,
                ..router_data.resource_common_data.clone()
            },
            ..router_data
        })
    }
}
