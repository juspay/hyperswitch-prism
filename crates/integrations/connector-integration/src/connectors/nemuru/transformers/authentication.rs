use crate::{connectors::nemuru::NemuruRouterData, types::ResponseRouterData};
use domain_types::{
    connector_flow::ServerAuthenticationToken,
    connector_types::{
        ServerAuthenticationTokenRequestData, ServerAuthenticationTokenResponseData,
    },
    errors,
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    payment_method_data::PaymentMethodDataTypes,
    router_data_v2::RouterDataV2,
};
use hyperswitch_masking::Secret;
use serde::{Deserialize, Serialize};

use super::common::NemuruAuthType;

#[derive(Debug, Serialize)]
pub struct NemuruServerAuthenticationTokenRequest {
    client_id: Secret<String>,
    client_secret: Secret<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        NemuruRouterData<
            RouterDataV2<
                ServerAuthenticationToken,
                MerchantAuthenticationFlowData,
                ServerAuthenticationTokenRequestData,
                ServerAuthenticationTokenResponseData,
            >,
            T,
        >,
    > for NemuruServerAuthenticationTokenRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: NemuruRouterData<
            RouterDataV2<
                ServerAuthenticationToken,
                MerchantAuthenticationFlowData,
                ServerAuthenticationTokenRequestData,
                ServerAuthenticationTokenResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = NemuruAuthType::try_from(&item.router_data.connector_config)?;
        Ok(Self {
            client_id: auth.client_id,
            client_secret: auth.client_secret,
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct NemuruServerAuthenticationTokenResponse {
    token_type: Option<String>,
    access_token: Secret<String>,
    expires_in: i64,
}

impl TryFrom<ResponseRouterData<NemuruServerAuthenticationTokenResponse, Self>>
    for RouterDataV2<
        ServerAuthenticationToken,
        MerchantAuthenticationFlowData,
        ServerAuthenticationTokenRequestData,
        ServerAuthenticationTokenResponseData,
    >
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<NemuruServerAuthenticationTokenResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            response: Ok(ServerAuthenticationTokenResponseData {
                access_token: item.response.access_token,
                token_type: item.response.token_type,
                // Nemuru does not document the unit, so preserve the wire value.
                expires_in: Some(item.response.expires_in),
            }),
            ..item.router_data
        })
    }
}
