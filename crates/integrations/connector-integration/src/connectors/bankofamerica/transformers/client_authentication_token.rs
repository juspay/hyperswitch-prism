use super::*;
use domain_types::{
    connector_flow::ClientAuthenticationToken,
    connector_types::{
        BankOfAmericaClientAuthenticationResponse as BankOfAmericaClientAuthenticationResponseDomain,
        ClientAuthenticationTokenData, ClientAuthenticationTokenRequestData,
        ConnectorSpecificClientAuthenticationResponse,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    router_data_v2::RouterDataV2,
};
use hyperswitch_masking::Secret;
use serde::{Deserialize, Serialize};

/// Bank of America Flex Microform client version.
pub const FLEX_MICROFORM_CLIENT_VERSION: &str = "v2.0";

#[derive(Debug, Serialize)]
pub enum BankofamericaFlexCardNetwork {
    #[serde(rename = "VISA")]
    Visa,
    #[serde(rename = "MASTERCARD")]
    Mastercard,
    #[serde(rename = "AMEX")]
    AmericanExpress,
    #[serde(rename = "DISCOVER")]
    Discover,
}

/// Creates a Flex Microform session for client-side tokenization.
/// The capture_context JWT is returned to the frontend for SDK initialization.
#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankofamericaClientAuthRequest {
    pub target_origins: Vec<String>,
    pub client_version: String,
    pub allowed_card_networks: Option<Vec<BankofamericaFlexCardNetwork>>,
    pub fields: Value,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        BankofamericaRouterData<
            RouterDataV2<
                ClientAuthenticationToken,
                MerchantAuthenticationFlowData,
                ClientAuthenticationTokenRequestData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for BankofamericaClientAuthRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: BankofamericaRouterData<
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

        let return_url = router_data
            .resource_common_data
            .return_url
            .clone()
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "return_url",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Bank of America Flex Microform requires a return_url to set target_origins for the session"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })?;

        // Extract the full origin from the return_url for target_origins.
        // Flex Microform enforces this via CSP frame-ancestors, so a local dev
        // origin such as http://localhost:5173 must retain the explicit port.
        let target_origin = url::Url::parse(&return_url)
            .map(|u| u.origin().ascii_serialization())
            .unwrap_or(return_url);

        Ok(Self {
            target_origins: vec![target_origin],
            client_version: FLEX_MICROFORM_CLIENT_VERSION.to_string(),
            allowed_card_networks: Some(vec![
                BankofamericaFlexCardNetwork::Visa,
                BankofamericaFlexCardNetwork::Mastercard,
                BankofamericaFlexCardNetwork::AmericanExpress,
                BankofamericaFlexCardNetwork::Discover,
            ]),
            fields: serde_json::json!({
                "paymentInformation": {
                    "card": {
                        "number": {},
                        "securityCode": {}
                    }
                }
            }),
        })
    }
}

/// Flex session response — the capture context JWT for SDK initialization.
#[derive(Debug, Serialize, Deserialize)]
pub struct BankofamericaClientAuthResponse {
    pub capture_context: String,
    pub client_library: String,
    pub client_library_integrity: String,
}

impl TryFrom<ResponseRouterData<BankofamericaClientAuthResponse, Self>>
    for RouterDataV2<
        ClientAuthenticationToken,
        MerchantAuthenticationFlowData,
        ClientAuthenticationTokenRequestData,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<BankofamericaClientAuthResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;

        let capture_context = Secret::new(response.capture_context);

        let session_data = ClientAuthenticationTokenData::ConnectorSpecific(Box::new(
            ConnectorSpecificClientAuthenticationResponse::BankOfAmerica(
                BankOfAmericaClientAuthenticationResponseDomain { capture_context },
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
