use common_utils::types::MinorUnit;
use domain_types::{
    connector_flow::{Authorize, Capture, PSync, RSync, Void, VoidPC},
    connector_types::{
        PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData, PaymentsCancelPostCaptureData,
        PaymentsCaptureData, PaymentsResponseData, PaymentsSyncData, RefundFlowData,
        RefundSyncData, RefundsData, RefundsResponseData, ResponseId,
    },
    errors::{ConnectorError, IntegrationError},
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes, RawCardNumber},
    router_data::{ConnectorSpecificConfig, ErrorResponse},
    router_data_v2::RouterDataV2,
    utils,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};
use std::fmt::Debug;

use crate::{
    connectors::placetopay::{Placetopay, PlacetopayRouterData},
    types::ResponseRouterData,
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

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacetopayPaymentsRequest<
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
> {
    auth: PlacetopayAuth,
    payment: PlacetopayPayment,
    instrument: PlacetopayInstrument<T>,
    ip_address: Secret<String, common_utils::pii::IpAddress>,
    user_agent: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacetopayPayment {
    reference: String,
    description: String,
    amount: PlacetopayAmount,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacetopayAmount {
    currency: common_enums::Currency,
    total: MinorUnit,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacetopayInstrument<
    T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize,
> {
    card: PlacetopayCard<T>,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PlacetopayCard<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> {
    number: RawCardNumber<T>,
    expiration: Secret<String>,
    cvv: Secret<String>,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PlacetopayRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PlacetopayPaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: PlacetopayRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let browser_info = item.router_data.request.get_browser_info()?;
        let ip_address = browser_info.get_ip_address()?;
        let user_agent = browser_info.get_user_agent()?;
        let auth = PlacetopayAuth::try_from(&item.router_data.connector_config)?;
        let payment = PlacetopayPayment {
            reference: item
                .router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            description: item.router_data.resource_common_data.get_description()?,
            amount: PlacetopayAmount {
                currency: item.router_data.request.currency,
                total: item.router_data.request.money.amount(),
            },
        };

        match item.router_data.request.payment_method_data.clone() {
            PaymentMethodData::Card(req_card) => {
                let card = PlacetopayCard {
                    number: req_card.card_number.clone(),
                    expiration: req_card
                        .clone()
                        .get_card_expiry_month_year_2_digit_with_delimiter("/".to_owned())?,
                    cvv: req_card.card_cvc.clone(),
                };
                Ok(Self {
                    ip_address,
                    user_agent,
                    auth,
                    payment,
                    instrument: PlacetopayInstrument {
                        card: card.to_owned(),
                    },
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
                    utils::get_unimplemented_payment_method_error_message("Placetopay"),
                    Default::default(),
                )
                .into())
            }
        }
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PlacetopayRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PlacetopayNextActionRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: PlacetopayRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = PlacetopayAuth::try_from(&item.router_data.connector_config)?;
        let internal_reference = item
            .router_data
            .request
            .connector_transaction_id
            .parse::<u64>()
            .change_context(IntegrationError::RequestEncodingFailed {
                context: Default::default(),
            })?;
        let action = PlacetopayNextAction::Reverse;
        // Extract the authorization code stored during the original payment
        let authorization = match item
            .router_data
            .resource_common_data
            .connector_feature_data
            .clone()
        {
            Some(metadata) => metadata.expose().as_str().map(|auth| auth.to_string()),
            None => None,
        };
        Ok(Self {
            auth,
            internal_reference,
            action,
            authorization: authorization.map(Secret::new),
        })
    }
}

/// Dedicated response type for the VoidPC (Reverse) flow so it can have its own
/// `TryFrom` that returns `PaymentsResponseData::PostCaptureVoidResponse` instead
/// of the generic `TransactionResponse`.
#[derive(Debug, Deserialize, Serialize)]
#[serde(transparent)]
pub struct PlacetopayVoidPcResponse(PlacetopayPaymentsResponse);

impl TryFrom<ResponseRouterData<PlacetopayVoidPcResponse, Self>>
    for RouterDataV2<VoidPC, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<PlacetopayVoidPcResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let inner = item.response.0;
        let post_capture_void_status = match inner.status.status {
            PlacetopayTransactionStatus::Approved | PlacetopayTransactionStatus::Ok => {
                common_enums::PostCaptureVoidStatus::Succeeded
            }
            PlacetopayTransactionStatus::Failed
            | PlacetopayTransactionStatus::Rejected
            | PlacetopayTransactionStatus::Error => common_enums::PostCaptureVoidStatus::Failed,
            PlacetopayTransactionStatus::Pending
            | PlacetopayTransactionStatus::PendingValidation
            | PlacetopayTransactionStatus::PendingProcess => {
                common_enums::PostCaptureVoidStatus::Pending
            }
        };
        let connector_reference_id = inner.internal_reference.to_string();
        let response = if post_capture_void_status.is_post_capture_void_failure() {
            let message = inner.status.message.clone();
            Err(ErrorResponse {
                code: inner
                    .status
                    .reason
                    .clone()
                    .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string()),
                message: message
                    .clone()
                    .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string()),
                reason: message,
                status_code: item.http_code,
                attempt_status: None,
                connector_transaction_id: Some(connector_reference_id),
                network_decline_code: None,
                network_advice_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        } else {
            Ok(PaymentsResponseData::PostCaptureVoidResponse {
                post_capture_void_status,
                connector_reference_id: Some(connector_reference_id),
                status_code: item.http_code,
            })
        };
        Ok(Self {
            response,
            ..item.router_data
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PlacetopayRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for PlacetopayNextActionRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: PlacetopayRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = PlacetopayAuth::try_from(&item.router_data.connector_config)?;
        let internal_reference = item
            .router_data
            .request
            .get_connector_transaction_id()?
            .parse::<u64>()
            .change_context(IntegrationError::RequestEncodingFailed {
                context: Default::default(),
            })?;
        let action = PlacetopayNextAction::Checkout;
        Ok(Self {
            auth,
            internal_reference,
            action,
            authorization: None,
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacetopayErrorResponse {
    pub status: PlacetopayError,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacetopayError {
    pub status: PlacetopayErrorStatus,
    pub message: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PlacetopayErrorStatus {
    Failed,
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    connector: Placetopay<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Placetopay),
    flow: Authorize,
    source: PlacetopayTransactionStatus,
    mapping: |_status| {
        PlacetopayTransactionStatus::Approved | PlacetopayTransactionStatus::Ok => success(Charged),
        PlacetopayTransactionStatus::Failed
        | PlacetopayTransactionStatus::Rejected
        | PlacetopayTransactionStatus::Error => failure(Failure),
        PlacetopayTransactionStatus::Pending
        | PlacetopayTransactionStatus::PendingValidation
        | PlacetopayTransactionStatus::PendingProcess => non_terminal(Pending),
    },
    runtime: {
        request: PaymentsAuthorizeData<T>,
        response: PlacetopayPaymentsResponse,
        source: |_common_data, _request, response, _http_code| { Ok(response.status.status.clone()) },
    },
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    connector: Placetopay<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Placetopay),
    flow: Capture,
    source: PlacetopayTransactionStatus,
    mapping: |_status| {
        PlacetopayTransactionStatus::Approved | PlacetopayTransactionStatus::Ok => success(Charged),
        PlacetopayTransactionStatus::Failed
        | PlacetopayTransactionStatus::Rejected
        | PlacetopayTransactionStatus::Error => failure(Failure),
        PlacetopayTransactionStatus::Pending
        | PlacetopayTransactionStatus::PendingValidation
        | PlacetopayTransactionStatus::PendingProcess => non_terminal(Pending),
    },
    runtime: {
        request: PaymentsCaptureData,
        response: PlacetopayPaymentsResponse,
        source: |_common_data, _request, response, _http_code| { Ok(response.status.status.clone()) },
    },
}

domain_types::impl_flow_status_mapping! {
    generics: [T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    connector: Placetopay<T>,
    connector_id: domain_types::connector_types::ConnectorVariant::Payment(domain_types::connector_types::ConnectorEnum::Placetopay),
    flow: VoidPC,
    source: (),
    mapping: |_status| {
        () => no_attempt_status_update(),
    },
    runtime: {
        request: PaymentsCancelPostCaptureData,
        response: PlacetopayVoidPcResponse,
        source: |_common_data, _request, _response, _http_code| { Ok(()) },
    },
}
