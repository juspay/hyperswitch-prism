use common_enums::{self};
use domain_types::{
    connector_flow::ClientAuthenticationToken,
    connector_types::{
        AdyenClientAuthenticationResponse as AdyenClientAuthenticationResponseDomain,
        ClientAuthenticationTokenData, ClientAuthenticationTokenRequestData,
        ConnectorSpecificClientAuthenticationResponse, PaymentsResponseData,
    },
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    payment_method_data::PaymentMethodDataTypes,
    router_data_v2::RouterDataV2,
};
use hyperswitch_masking::Secret;
use serde::{Deserialize, Serialize};

use crate::connectors::adyen::AdyenRouterData;
use crate::types::ResponseRouterData;
use domain_types::errors::ConnectorError;
use domain_types::errors::IntegrationError;

use super::*;

/// Creates an Adyen session for client-side SDK initialization.
/// The session_id and session_data are returned to the frontend for
/// Adyen Drop-in/Components initialization.
#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenClientAuthRequest {
    pub amount: Amount,
    pub merchant_account: Secret<String>,
    pub reference: String,
    pub return_url: String,
    pub country_code: Option<common_enums::CountryAlpha2>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        AdyenRouterData<
            RouterDataV2<
                ClientAuthenticationToken,
                MerchantAuthenticationFlowData,
                ClientAuthenticationTokenRequestData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for AdyenClientAuthRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: AdyenRouterData<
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
        let auth_type = AdyenAuthType::try_from(&router_data.connector_config)?;

        let amount = Amount {
            currency: router_data.request.currency,
            value: router_data.request.money.amount(),
        };

        let reference = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();
        validate_checkout_v72_field_length(
            &reference,
            CHECKOUT_V72_REFERENCE_FIELD,
            CHECKOUT_V72_REFERENCE_MAX_LENGTH,
        )?;

        let return_url = router_data
            .resource_common_data
            .return_url
            .clone()
            .filter(|url| !url.is_empty())
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "return_url",
                context: Default::default(),
            })?;
        validate_checkout_v72_return_url(&return_url)?;

        Ok(Self {
            amount,
            merchant_account: auth_type.merchant_account,
            reference,
            return_url,
            country_code: router_data.request.country,
        })
    }
}

/// Adyen session response containing session_id and sessionData for SDK initialization.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdyenClientAuthResponse {
    pub id: String,
    pub session_data: Secret<String>,
}

impl TryFrom<ResponseRouterData<AdyenClientAuthResponse, Self>>
    for RouterDataV2<
        ClientAuthenticationToken,
        MerchantAuthenticationFlowData,
        ClientAuthenticationTokenRequestData,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<AdyenClientAuthResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;

        let session_data = ClientAuthenticationTokenData::ConnectorSpecific(Box::new(
            ConnectorSpecificClientAuthenticationResponse::Adyen(
                AdyenClientAuthenticationResponseDomain {
                    session_id: response.id,
                    session_data: response.session_data,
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
