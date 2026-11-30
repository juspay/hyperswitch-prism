use crate::{connectors::cybersource::CybersourceRouterData, types::ResponseRouterData};
use domain_types::{
    connector_flow::ClientAuthenticationToken,
    connector_types::{
        ClientAuthenticationTokenData, ClientAuthenticationTokenRequestData,
        ConnectorSpecificClientAuthenticationResponse,
        CybersourceClientAuthenticationResponse as CybersourceClientAuthenticationResponseDomain,
        PaymentsResponseData,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    payment_method_data::PaymentMethodDataTypes,
    router_data_v2::RouterDataV2,
};
use hyperswitch_masking::Secret;
use serde::{Deserialize, Serialize};

/// Cybersource Flex Microform client version. The legacy "0.11" is rejected with
/// "Invalid Client Version"; "v2.0" is the current value.
pub const FLEX_MICROFORM_CLIENT_VERSION: &str = "v2.0";

#[derive(Debug, Serialize)]
pub enum CybersourceFlexCardNetwork {
    #[serde(rename = "VISA")]
    Visa,
    #[serde(rename = "MASTERCARD")]
    Mastercard,
    #[serde(rename = "AMEX")]
    AmericanExpress,
    #[serde(rename = "DISCOVER")]
    Discover,
}

/// Creates a Cybersource Flex Microform session for client-side tokenization.
/// The capture_context JWT is returned to the frontend for Flex Microform SDK initialization.
#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceClientAuthRequest {
    pub target_origins: Vec<String>,
    pub client_version: String,
    pub allowed_card_networks: Option<Vec<CybersourceFlexCardNetwork>>,
    pub fields: serde_json::Value,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        CybersourceRouterData<
            RouterDataV2<
                ClientAuthenticationToken,
                MerchantAuthenticationFlowData,
                ClientAuthenticationTokenRequestData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for CybersourceClientAuthRequest
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: CybersourceRouterData<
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
                        "Cybersource Flex Microform requires a return_url to set target_origins for the session"
                            .to_string(),
                    ),
                    doc_url: Some(
                        "https://developer.cybersource.com/docs/cybs/en-us/digital-accept-flex/developer/all/rest/digital-accept-flex/microform-integ-v2.html"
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
                CybersourceFlexCardNetwork::Visa,
                CybersourceFlexCardNetwork::Mastercard,
                CybersourceFlexCardNetwork::AmericanExpress,
                CybersourceFlexCardNetwork::Discover,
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

/// Cybersource Flex session response — the capture context JWT for SDK initialization.
/// The Flex v2 sessions endpoint returns a raw JWT string with content-type application/jwt,
/// so we implement a custom Deserialize that handles both raw strings and JSON objects.
#[derive(Debug, Serialize)]
pub struct CybersourceClientAuthResponse {
    pub capture_context: String,
    pub client_library: String,
    pub client_library_integrity: String,
}

impl<'de> Deserialize<'de> for CybersourceClientAuthResponse {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        // Try to deserialize as a raw string first (JWT response from /flex/v2/sessions)
        // If that fails, try as a JSON object with a keyId field
        struct CybersourceClientAuthVisitor;

        impl<'de> serde::de::Visitor<'de> for CybersourceClientAuthVisitor {
            type Value = CybersourceClientAuthResponse;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a JWT string or a JSON object with keyId")
            }

            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(CybersourceClientAuthResponse {
                    capture_context: v.to_string(),
                    client_library: String::new(),
                    client_library_integrity: String::new(),
                })
            }

            fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(CybersourceClientAuthResponse {
                    capture_context: v,
                    client_library: String::new(),
                    client_library_integrity: String::new(),
                })
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut key_id = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "keyId" => key_id = Some(map.next_value()?),
                        _ => {
                            let _: serde_json::Value = map.next_value()?;
                        }
                    }
                }
                let capture_context =
                    key_id.ok_or_else(|| serde::de::Error::missing_field("keyId"))?;
                Ok(CybersourceClientAuthResponse {
                    capture_context,
                    client_library: String::new(),
                    client_library_integrity: String::new(),
                })
            }
        }

        deserializer.deserialize_any(CybersourceClientAuthVisitor)
    }
}

impl TryFrom<ResponseRouterData<CybersourceClientAuthResponse, Self>>
    for RouterDataV2<
        ClientAuthenticationToken,
        MerchantAuthenticationFlowData,
        ClientAuthenticationTokenRequestData,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<CybersourceClientAuthResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;

        let capture_context = Secret::new(response.capture_context);
        let client_library = response.client_library;
        let client_library_integrity = response.client_library_integrity;

        let session_data = ClientAuthenticationTokenData::ConnectorSpecific(Box::new(
            ConnectorSpecificClientAuthenticationResponse::Cybersource(
                CybersourceClientAuthenticationResponseDomain {
                    capture_context,
                    client_library,
                    client_library_integrity,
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
