use connector_integration::types::{ConnectorData, ConnectorDataProvider};
use domain_types::connector_types::{
    ConnectorEnum, ConnectorVariant, ServerAuthenticationTokenResponseData,
};
use domain_types::utils::ForeignTryFrom as _;
use grpc_api_types::payments::{
    composite_payment_service_server::CompositePaymentService,
    composite_refund_service_server::CompositeRefundService,
    customer_service_server::CustomerService,
    merchant_authentication_service_server::MerchantAuthenticationService,
    payment_method_authentication_service_server::PaymentMethodAuthenticationService,
    payment_method_service_server::PaymentMethodService, payment_service_server::PaymentService,
    refund_service_server::RefundService, CompositeAuthorizeRequest, CompositeAuthorizeResponse,
    CompositeCaptureRequest, CompositeCaptureResponse, CompositeGetRequest, CompositeGetResponse,
    CompositePreAuthenticateRequest, CompositePreAuthenticateResponse, CompositeRefundGetRequest,
    CompositeRefundGetResponse, CompositeRefundRequest, CompositeRefundResponse,
    CompositeSetupRecurringRequest, CompositeSetupRecurringResponse, CompositeStatus,
    CompositeVoidRequest, CompositeVoidResponse, ConnectorState, CustomerServiceCreateResponse,
    CustomerServiceGetRequest, MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest,
    MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse,
    MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenRequest,
    MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenResponse, PaymentMethod,
    PaymentMethodAuthenticationServiceAuthenticateRequest,
    PaymentMethodAuthenticationServiceAuthenticateResponse,
    PaymentMethodAuthenticationServicePostAuthenticateRequest,
    PaymentMethodAuthenticationServicePostAuthenticateResponse,
    PaymentMethodAuthenticationServicePreAuthenticateRequest,
    PaymentMethodAuthenticationServicePreAuthenticateResponse, PaymentMethodServiceTokenizeRequest,
    PaymentMethodServiceTokenizeResponse, PaymentServiceAuthorizeRequest,
    PaymentServiceAuthorizeResponse, PaymentServiceCaptureRequest, PaymentServiceCaptureResponse,
    PaymentServiceCreateOrderRequest, PaymentServiceCreateOrderResponse, PaymentServiceGetResponse,
    PaymentServiceRefundRequest, PaymentServiceVoidRequest, PaymentServiceVoidResponse,
    RefundResponse, RefundServiceGetRequest,
};
use interfaces::connector_types::AuthenticationStep;

use crate::payment_methods::is_wallet_payload_decrypted_network_token;
use crate::transformers::{ForeignFrom, ForeignTryFrom};
use crate::utils::{
    connector_from_composite_authorize_metadata, connector_variant_from_composite_metadata,
    is_failure_payment_status, is_terminal_payment_status,
};

/// Decoded CRes (Challenge Response) from 3DS challenge completion.
/// Trait for abstracting access to common fields needed for access token creation.
pub trait CompositeAccessTokenRequest {
    fn payment_method(&self) -> Option<PaymentMethod>;
    fn state(&self) -> Option<&ConnectorState>;
    fn build_access_token_request(
        &self,
        connector: &ConnectorVariant,
    ) -> MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest;
}

/// Trait for abstracting access to common fields needed for session token creation.
pub trait CompositeSessionTokenRequest {
    fn build_session_token_request(
        &self,
        connector: &ConnectorEnum,
    ) -> MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenRequest;
    fn has_session_token(&self) -> bool;
    fn connector_feature_data(&self) -> Option<&hyperswitch_masking::Secret<String>>;
}

pub trait CompositeConnectorCustomerRequest {
    fn connector_customer_id(&self) -> Option<String>;
    fn build_create_customer_request(
        &self,
    ) -> grpc_api_types::payments::CustomerServiceCreateRequest;
    fn build_get_customer_request(&self) -> CustomerServiceGetRequest;
}

impl CompositeConnectorCustomerRequest for CompositeAuthorizeRequest {
    fn connector_customer_id(&self) -> Option<String> {
        self.state
            .as_ref()
            .and_then(|state| state.connector_customer_id.clone())
            .or_else(|| {
                self.customer
                    .as_ref()
                    .and_then(|c| c.connector_customer_id.clone())
            })
    }

    fn build_create_customer_request(
        &self,
    ) -> grpc_api_types::payments::CustomerServiceCreateRequest {
        grpc_api_types::payments::CustomerServiceCreateRequest::foreign_from(self)
    }

    fn build_get_customer_request(&self) -> CustomerServiceGetRequest {
        CustomerServiceGetRequest::foreign_from(self)
    }
}

impl CompositeConnectorCustomerRequest for CompositeSetupRecurringRequest {
    fn connector_customer_id(&self) -> Option<String> {
        self.state
            .as_ref()
            .and_then(|state| state.connector_customer_id.clone())
            .or_else(|| {
                self.customer
                    .as_ref()
                    .and_then(|c| c.connector_customer_id.clone())
            })
    }

    fn build_create_customer_request(
        &self,
    ) -> grpc_api_types::payments::CustomerServiceCreateRequest {
        grpc_api_types::payments::CustomerServiceCreateRequest::foreign_from(self)
    }

    fn build_get_customer_request(&self) -> CustomerServiceGetRequest {
        CustomerServiceGetRequest::foreign_from(self)
    }
}

impl CompositeAccessTokenRequest for CompositeSetupRecurringRequest {
    fn payment_method(&self) -> Option<PaymentMethod> {
        self.payment_method.clone()
    }

    fn state(&self) -> Option<&ConnectorState> {
        self.state.as_ref()
    }

    fn build_access_token_request(
        &self,
        connector: &ConnectorVariant,
    ) -> MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest {
        MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest::foreign_from((
            self, connector,
        ))
    }
}

impl CompositeSessionTokenRequest for CompositeSetupRecurringRequest {
    fn build_session_token_request(
        &self,
        connector: &ConnectorEnum,
    ) -> MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenRequest {
        MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenRequest::foreign_from((
            self, connector,
        ))
    }

    fn has_session_token(&self) -> bool {
        self.session_token.is_some()
    }

    fn connector_feature_data(&self) -> Option<&hyperswitch_masking::Secret<String>> {
        self.connector_feature_data.as_ref()
    }
}

/// Trait for abstracting request construction for composite pre-authenticate flows.
pub trait CompositePreAuthenticatePayload {
    fn build_pre_authenticate_request(
        &self,
        access_token_response: Option<
            &MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse,
        >,
        session_token_response: Option<
            &MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenResponse,
        >,
        create_order_response: Option<&PaymentServiceCreateOrderResponse>,
    ) -> PaymentMethodAuthenticationServicePreAuthenticateRequest;
}

impl CompositeAccessTokenRequest for CompositeAuthorizeRequest {
    fn payment_method(&self) -> Option<PaymentMethod> {
        self.payment_method.clone()
    }

    fn state(&self) -> Option<&ConnectorState> {
        self.state.as_ref()
    }

    fn build_access_token_request(
        &self,
        connector: &ConnectorVariant,
    ) -> MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest {
        MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest::foreign_from((
            self, connector,
        ))
    }
}

impl CompositeAccessTokenRequest for CompositePreAuthenticateRequest {
    fn payment_method(&self) -> Option<PaymentMethod> {
        self.payment_method.clone()
    }

    fn state(&self) -> Option<&ConnectorState> {
        self.state.as_ref()
    }

    fn build_access_token_request(
        &self,
        connector: &ConnectorVariant,
    ) -> MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest {
        MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest::foreign_from((
            self, connector,
        ))
    }
}

impl CompositeSessionTokenRequest for CompositeAuthorizeRequest {
    fn build_session_token_request(
        &self,
        connector: &ConnectorEnum,
    ) -> MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenRequest {
        MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenRequest::foreign_from((
            self, connector,
        ))
    }

    fn has_session_token(&self) -> bool {
        self.session_token.is_some()
    }

    fn connector_feature_data(&self) -> Option<&hyperswitch_masking::Secret<String>> {
        self.connector_feature_data.as_ref()
    }
}

impl CompositePreAuthenticatePayload for CompositeAuthorizeRequest {
    fn build_pre_authenticate_request(
        &self,
        access_token_response: Option<
            &MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse,
        >,
        session_token_response: Option<
            &MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenResponse,
        >,
        create_order_response: Option<&PaymentServiceCreateOrderResponse>,
    ) -> PaymentMethodAuthenticationServicePreAuthenticateRequest {
        PaymentMethodAuthenticationServicePreAuthenticateRequest::foreign_from((
            self,
            access_token_response,
            session_token_response,
            create_order_response,
        ))
    }
}

impl CompositePreAuthenticatePayload for CompositePreAuthenticateRequest {
    fn build_pre_authenticate_request(
        &self,
        access_token_response: Option<
            &MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse,
        >,
        // Standalone PreAuthenticate mints no session token; the caller's
        // request.session_token is copied by the builder.
        _session_token_response: Option<
            &MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenResponse,
        >,
        create_order_response: Option<&PaymentServiceCreateOrderResponse>,
    ) -> PaymentMethodAuthenticationServicePreAuthenticateRequest {
        PaymentMethodAuthenticationServicePreAuthenticateRequest::foreign_from((
            self,
            access_token_response,
            create_order_response,
        ))
    }
}

impl CompositeAccessTokenRequest for CompositeGetRequest {
    fn payment_method(&self) -> Option<PaymentMethod> {
        self.payment_method.clone()
    }

    fn state(&self) -> Option<&ConnectorState> {
        self.state.as_ref()
    }

    fn build_access_token_request(
        &self,
        connector: &ConnectorVariant,
    ) -> MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest {
        MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest::foreign_from((
            self, connector,
        ))
    }
}

impl CompositeAccessTokenRequest for CompositeRefundRequest {
    fn payment_method(&self) -> Option<PaymentMethod> {
        self.payment_method.clone()
    }

    fn state(&self) -> Option<&ConnectorState> {
        self.state.as_ref()
    }

    fn build_access_token_request(
        &self,
        connector: &ConnectorVariant,
    ) -> MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest {
        MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest::foreign_from((
            self, connector,
        ))
    }
}

impl CompositeAccessTokenRequest for CompositeRefundGetRequest {
    fn payment_method(&self) -> Option<PaymentMethod> {
        self.payment_method.clone()
    }

    fn state(&self) -> Option<&ConnectorState> {
        self.state.as_ref()
    }

    fn build_access_token_request(
        &self,
        connector: &ConnectorVariant,
    ) -> MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest {
        MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest::foreign_from((
            self, connector,
        ))
    }
}

impl CompositeAccessTokenRequest for CompositeVoidRequest {
    fn payment_method(&self) -> Option<PaymentMethod> {
        self.payment_method.clone()
    }

    fn state(&self) -> Option<&ConnectorState> {
        self.state.as_ref()
    }

    fn build_access_token_request(
        &self,
        connector: &ConnectorVariant,
    ) -> MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest {
        MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest::foreign_from((
            self, connector,
        ))
    }
}

impl CompositeAccessTokenRequest for CompositeCaptureRequest {
    fn payment_method(&self) -> Option<PaymentMethod> {
        self.payment_method.clone()
    }

    fn state(&self) -> Option<&ConnectorState> {
        self.state.as_ref()
    }

    fn build_access_token_request(
        &self,
        connector: &ConnectorVariant,
    ) -> MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest {
        MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest::foreign_from((
            self, connector,
        ))
    }
}

impl CompositeAccessTokenRequest
    for grpc_api_types::payments::CompositeVerifyRedirectResponseRequest
{
    fn payment_method(&self) -> Option<PaymentMethod> {
        self.payment_method.clone()
    }

    fn state(&self) -> Option<&ConnectorState> {
        self.state.as_ref()
    }

    fn build_access_token_request(
        &self,
        connector: &ConnectorVariant,
    ) -> MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest {
        MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest::foreign_from((
            self, connector,
        ))
    }
}

impl CompositeSessionTokenRequest
    for grpc_api_types::payments::CompositeVerifyRedirectResponseRequest
{
    fn build_session_token_request(
        &self,
        connector: &ConnectorEnum,
    ) -> MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenRequest {
        MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenRequest::foreign_from((
            self, connector,
        ))
    }

    fn has_session_token(&self) -> bool {
        self.session_token.is_some()
    }

    fn connector_feature_data(&self) -> Option<&hyperswitch_masking::Secret<String>> {
        self.connector_feature_data.as_ref()
    }
}

/// Holds the mutable state accumulated during composite authorize flow execution.
#[derive(Default)]
struct AuthorizeCompositeState {
    pre_auth_response_opt: Option<PaymentMethodAuthenticationServicePreAuthenticateResponse>,
    authn_response_opt: Option<PaymentMethodAuthenticationServiceAuthenticateResponse>,
    post_authn_response_opt: Option<PaymentMethodAuthenticationServicePostAuthenticateResponse>,
    authorize_response_opt: Option<PaymentServiceAuthorizeResponse>,
    completed_step: Option<AuthenticationStep>,
}

/// Outcome of a connector-side customer lookup. `Found` carries a create-shaped
/// response so the caller can reuse the ID without hitting CREATE; `NotFound`
/// covers both "connector returned no match" and "lookup call failed" — the
/// caller falls through to CREATE in either case.
enum ConnectorCustomerLookup {
    Found(Box<CustomerServiceCreateResponse>),
    NotFound,
}

#[derive(Clone)]
pub struct Payments<P, M, C, R, A, PM> {
    payment_service: P,
    merchant_authentication_service: M,
    customer_service: C,
    refund_service: R,
    authentication_service: A,
    payment_method_service: PM,
}

impl<P, M, C, R, A, PM> Payments<P, M, C, R, A, PM> {
    pub fn new(
        payment_service: P,
        merchant_authentication_service: M,
        customer_service: C,
        refund_service: R,
        authentication_service: A,
        payment_method_service: PM,
    ) -> Self {
        Self {
            payment_service,
            merchant_authentication_service,
            customer_service,
            refund_service,
            authentication_service,
            payment_method_service,
        }
    }
}

impl<P, M, C, R, A, PM> Payments<P, M, C, R, A, PM>
where
    P: PaymentService + Clone + Send + Sync + 'static,
    M: MerchantAuthenticationService + Clone + Send + Sync + 'static,
    C: CustomerService + Clone + Send + Sync + 'static,
    R: RefundService + Clone + Send + Sync + 'static,
    A: PaymentMethodAuthenticationService + Clone + Send + Sync + 'static,
    PM: PaymentMethodService + Clone + Send + Sync + 'static,
{
    async fn create_payment_method_token(
        &self,
        connector: &ConnectorEnum,
        payload: &CompositeAuthorizeRequest,
        metadata: &tonic::metadata::MetadataMap,
        extensions: &tonic::Extensions,
    ) -> Result<Option<PaymentMethodServiceTokenizeResponse>, tonic::Status> {
        let payment_method = payload
            .payment_method
            .clone()
            .map(common_enums::PaymentMethod::foreign_try_from)
            .transpose()
            .map_err(|err| {
                tonic::Status::invalid_argument(format!("invalid payment_method: {err}"))
            })?
            .unwrap_or_default();
        let payment_method_type = payload
            .payment_method
            .clone()
            .map(Option::<common_enums::PaymentMethodType>::foreign_try_from)
            .transpose()
            .map_err(|err| {
                tonic::Status::invalid_argument(format!("invalid payment_method_type: {err}"))
            })?
            .flatten();
        let is_wallet_decrypted_network_token =
            is_wallet_payload_decrypted_network_token(payload.payment_method.as_ref());
        let payment_method_data = payload
            .payment_method
            .clone()
            .map(
                domain_types::payment_method_data::PaymentMethodData::<
                    domain_types::payment_method_data::DefaultPCIHolder,
                >::foreign_try_from,
            )
            .transpose()
            .ok()
            .flatten();
        let should_tokenize = ConnectorData::<
            domain_types::payment_method_data::DefaultPCIHolder,
        >::get_connector_by_name(connector)
            .connector
            .should_do_payment_method_token(
                payment_method,
                payment_method_type,
                is_wallet_decrypted_network_token,
                payment_method_data.as_ref(),
            );

        match should_tokenize {
            true => {
                let tokenize_payload = PaymentMethodServiceTokenizeRequest::foreign_from(payload);
                let mut tokenize_request = tonic::Request::new(tokenize_payload);
                *tokenize_request.metadata_mut() = metadata.clone();
                *tokenize_request.extensions_mut() = extensions.clone();

                Ok(Some(
                    self.payment_method_service
                        .tokenize(tokenize_request)
                        .await?
                        .into_inner(),
                ))
            }
            false => Ok(None),
        }
    }
    async fn create_server_authentication_token<Req: CompositeAccessTokenRequest>(
        &self,
        connector: &ConnectorVariant,
        payload: &Req,
        metadata: &tonic::metadata::MetadataMap,
        extensions: &tonic::Extensions,
    ) -> Result<
        Option<MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse>,
        tonic::Status,
    > {
        let should_do_access_token = {
            let payment_method = payload
                .payment_method()
                .map(common_enums::PaymentMethod::foreign_try_from)
                .transpose()
                .map_err(|err| {
                    tonic::Status::invalid_argument(format!(
                        "invalid payment_method in request payload: {err}"
                    ))
                })?;
            // Resolve across every family this connector might be registered under
            // (a connector such as an FRM provider is looked up in the FRM
            // dispatch table, not the payment one) — same "try each family, no
            // hand-written match on `ConnectorVariant`" primitive used
            // elsewhere; `should_do_access_token` isn't a
            // `ConnectorIntegrationV2` flow, so it can't go through
            // `resolve_connector_integration!` directly, but the pattern is the same.
            ConnectorData::<domain_types::payment_method_data::DefaultPCIHolder>::from_connector_variant(connector)
                .map(|c| c.connector.should_do_access_token(payment_method))
                .or_else(|| {
                    connector_integration::types::FrmConnectorData::from_connector_variant(connector)
                        .map(|c| c.connector.should_do_access_token(payment_method))
                })
                .unwrap_or(false)
        };
        let payload_access_token = payload
            .state()
            .and_then(|state| state.access_token.as_ref())
            .and_then(|token| ServerAuthenticationTokenResponseData::foreign_try_from(token).ok());
        let should_create_access_token = should_do_access_token && payload_access_token.is_none();

        let access_token_response = match should_create_access_token {
            true => {
                let access_token_payload = payload.build_access_token_request(connector);
                let mut access_token_request = tonic::Request::new(access_token_payload);
                *access_token_request.metadata_mut() = metadata.clone();
                *access_token_request.extensions_mut() = extensions.clone();

                let access_token_response = self
                    .merchant_authentication_service
                    .create_server_authentication_token(access_token_request)
                    .await?
                    .into_inner();

                Some(access_token_response)
            }
            false => None,
        };

        Ok(access_token_response)
    }

    async fn create_server_session_authentication_token<Req: CompositeSessionTokenRequest>(
        &self,
        connector: &ConnectorEnum,
        payload: &Req,
        metadata: &tonic::metadata::MetadataMap,
        extensions: &tonic::Extensions,
    ) -> Result<
        Option<MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenResponse>,
        tonic::Status,
    > {
        let connector_data = ConnectorData::<domain_types::payment_method_data::DefaultPCIHolder>::get_connector_by_name(connector);
        let should_do_session_token = connector_data
            .connector
            .should_do_session_token(payload.connector_feature_data());

        let should_create_session_token = !payload.has_session_token() && should_do_session_token;

        let session_token_response = match should_create_session_token {
            true => {
                let session_token_payload = payload.build_session_token_request(connector);
                let mut session_token_request = tonic::Request::new(session_token_payload);
                *session_token_request.metadata_mut() = metadata.clone();
                *session_token_request.extensions_mut() = extensions.clone();

                let session_token_response = self
                    .merchant_authentication_service
                    .create_server_session_authentication_token(session_token_request)
                    .await?
                    .into_inner();

                Some(session_token_response)
            }
            false => None,
        };

        Ok(session_token_response)
    }

    /// For connectors that support lookup (e.g. Glomopay, which 4xxs on
    /// duplicate email), issue a GET to see if the customer already exists.
    /// Returns `Ok(Found(response))` when the connector confirms an existing
    /// customer with an ID, `Ok(NotFound)` when the lookup succeeded but
    /// returned no matching customer, and `Err(status)` on transient
    /// failures (network / connector / auth). Errors are propagated rather
    /// than treated as `NotFound` — swallowing them would silently fall
    /// through to CREATE and produce duplicate customers on the connector.
    async fn get_connector_customer<Req: CompositeConnectorCustomerRequest>(
        &self,
        payload: &Req,
        metadata: &tonic::metadata::MetadataMap,
        extensions: &tonic::Extensions,
    ) -> Result<ConnectorCustomerLookup, tonic::Status> {
        let get_payload = payload.build_get_customer_request();
        let mut get_request = tonic::Request::new(get_payload);
        *get_request.metadata_mut() = metadata.clone();
        *get_request.extensions_mut() = extensions.clone();

        let get_response = self.customer_service.get(get_request).await?.into_inner();

        // Consume the explicit lookup_status enum rather than inferring
        // found-vs-not-found from field presence. A malformed or partially
        // populated response no longer silently routes to a duplicate CREATE.
        match grpc_api_types::payments::CustomerLookupStatus::try_from(get_response.lookup_status) {
            Ok(grpc_api_types::payments::CustomerLookupStatus::Found) => {
                CustomerServiceCreateResponse::foreign_try_from(get_response)
                    .map(|r| ConnectorCustomerLookup::Found(Box::new(r)))
                    .map_err(|_| {
                        tonic::Status::internal(
                            "CustomerServiceGetResponse.lookup_status was CustomerFound \
                             but the response did not include a connector_customer_id — \
                             refusing to fall through to CREATE and risk duplicates",
                        )
                    })
            }
            Ok(grpc_api_types::payments::CustomerLookupStatus::NotFound) => {
                Ok(ConnectorCustomerLookup::NotFound)
            }
            Ok(grpc_api_types::payments::CustomerLookupStatus::Unspecified) => {
                Err(tonic::Status::internal(
                    "CustomerServiceGetResponse.lookup_status was unspecified — \
                     connector did not signal found/not-found explicitly",
                ))
            }
            Err(_) => Err(tonic::Status::internal(
                "CustomerServiceGetResponse.lookup_status contained an unknown value",
            )),
        }
    }

    async fn create_connector_customer<Req: CompositeConnectorCustomerRequest>(
        &self,
        connector: &ConnectorEnum,
        payload: &Req,
        metadata: &tonic::metadata::MetadataMap,
        extensions: &tonic::Extensions,
    ) -> Result<Option<CustomerServiceCreateResponse>, tonic::Status> {
        let connector_data = ConnectorData::<domain_types::payment_method_data::DefaultPCIHolder>::get_connector_by_name(connector);
        let connector_customer_id = payload.connector_customer_id();
        let should_create_connector_customer =
            connector_data.connector.should_create_connector_customer()
                && connector_customer_id.is_none();

        let create_customer_response = if should_create_connector_customer {
            // Try lookup first for connectors that support get-or-create
            // semantics (e.g. Glomopay). If the customer already exists on
            // the connector, reuse that ID instead of hitting CREATE.
            let existing_customer_response = if connector_data
                .connector
                .should_get_connector_customer()
            {
                match self
                    .get_connector_customer(payload, metadata, extensions)
                    .await?
                {
                    ConnectorCustomerLookup::Found(customer_response) => Some(customer_response),
                    ConnectorCustomerLookup::NotFound => None,
                }
            } else {
                None
            };

            let customer_response = match existing_customer_response {
                Some(customer_response) => customer_response,
                None => {
                    let create_customer_payload = payload.build_create_customer_request();
                    let mut create_customer_request = tonic::Request::new(create_customer_payload);
                    *create_customer_request.metadata_mut() = metadata.clone();
                    *create_customer_request.extensions_mut() = extensions.clone();

                    Box::new(
                        self.customer_service
                            .create(create_customer_request)
                            .await?
                            .into_inner(),
                    )
                }
            };
            Some(*customer_response)
        } else {
            None
        };

        Ok(create_customer_response)
    }

    async fn create_order(
        &self,
        connector: &ConnectorEnum,
        payload: &CompositeAuthorizeRequest,
        create_customer_response: Option<&CustomerServiceCreateResponse>,
        metadata: &tonic::metadata::MetadataMap,
        extensions: &tonic::Extensions,
    ) -> Result<Option<PaymentServiceCreateOrderResponse>, tonic::Status> {
        let connector_data =
            ConnectorData::<domain_types::payment_method_data::DefaultPCIHolder>::get_connector_by_name(
                connector,
            );

        let should_execute_create_order = connector_data.connector.should_do_order_create();
        let merchant_order_id_source = connector_data.connector.merchant_order_id_source();

        let create_order_response = match should_execute_create_order {
            true => {
                // Build PaymentServiceCreateOrderRequest from CompositeAuthorizeRequest,
                // threading in the freshly-created connector customer id (if any) so
                // connectors like Glomopay whose CreateOrder API requires customer_id
                // work correctly on first-time-customer flows.
                let create_order_payload = PaymentServiceCreateOrderRequest::foreign_from((
                    payload,
                    create_customer_response,
                    merchant_order_id_source,
                ));
                let mut create_order_request = tonic::Request::new(create_order_payload);
                *create_order_request.metadata_mut() = metadata.clone();
                *create_order_request.extensions_mut() = extensions.clone();

                let create_order_response = self
                    .payment_service
                    .create_order(create_order_request)
                    .await?
                    .into_inner();

                Some(create_order_response)
            }
            false => None,
        };

        Ok(create_order_response)
    }

    #[allow(clippy::too_many_arguments)]
    async fn authorize(
        &self,
        payload: &CompositeAuthorizeRequest,
        access_token_response: Option<
            &MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse,
        >,
        session_token_response: Option<
            &MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenResponse,
        >,
        payment_method_tokenize_response: Option<&PaymentMethodServiceTokenizeResponse>,
        create_customer_response: Option<&CustomerServiceCreateResponse>,
        create_order_response: Option<&PaymentServiceCreateOrderResponse>,
        pre_authenticate_response: Option<
            &PaymentMethodAuthenticationServicePreAuthenticateResponse,
        >,
        authenticate_response: Option<&PaymentMethodAuthenticationServiceAuthenticateResponse>,
        post_authenticate_response: Option<
            &PaymentMethodAuthenticationServicePostAuthenticateResponse,
        >,
        metadata: &tonic::metadata::MetadataMap,
        extensions: &tonic::Extensions,
    ) -> Result<PaymentServiceAuthorizeResponse, tonic::Status> {
        let authorize_payload = PaymentServiceAuthorizeRequest::foreign_from((
            payload,
            access_token_response,
            session_token_response,
            payment_method_tokenize_response,
            create_customer_response,
            create_order_response,
            pre_authenticate_response,
            authenticate_response,
            post_authenticate_response,
        ));

        let mut authorize_request = tonic::Request::new(authorize_payload);
        *authorize_request.metadata_mut() = metadata.clone();
        *authorize_request.extensions_mut() = extensions.clone();

        let authorize_response = self
            .payment_service
            .authorize(authorize_request)
            .await?
            .into_inner();

        Ok(authorize_response)
    }

    async fn pre_authenticate<Req>(
        &self,
        payload: &Req,
        access_token_response: Option<
            &MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse,
        >,
        session_token_response: Option<
            &MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenResponse,
        >,
        create_order_response: Option<&PaymentServiceCreateOrderResponse>,
        metadata: &tonic::metadata::MetadataMap,
        extensions: &tonic::Extensions,
    ) -> Result<PaymentMethodAuthenticationServicePreAuthenticateResponse, tonic::Status>
    where
        Req: CompositePreAuthenticatePayload,
    {
        let pre_auth_payload = payload.build_pre_authenticate_request(
            access_token_response,
            session_token_response,
            create_order_response,
        );
        let mut pre_auth_request = tonic::Request::new(pre_auth_payload);
        *pre_auth_request.metadata_mut() = metadata.clone();
        *pre_auth_request.extensions_mut() = extensions.clone();

        let pre_auth_response = self
            .authentication_service
            .pre_authenticate(pre_auth_request)
            .await?
            .into_inner();

        Ok(pre_auth_response)
    }

    async fn authenticate(
        &self,
        payload: &CompositeAuthorizeRequest,
        pre_auth_response: Option<&PaymentMethodAuthenticationServicePreAuthenticateResponse>,
        metadata: &tonic::metadata::MetadataMap,
        extensions: &tonic::Extensions,
    ) -> Result<PaymentMethodAuthenticationServiceAuthenticateResponse, tonic::Status> {
        let auth_payload = PaymentMethodAuthenticationServiceAuthenticateRequest::foreign_from((
            payload,
            pre_auth_response,
        ));
        let mut auth_request = tonic::Request::new(auth_payload);
        *auth_request.metadata_mut() = metadata.clone();
        *auth_request.extensions_mut() = extensions.clone();

        let auth_response = self
            .authentication_service
            .authenticate(auth_request)
            .await?
            .into_inner();

        Ok(auth_response)
    }

    async fn post_authenticate(
        &self,
        payload: &CompositeAuthorizeRequest,
        auth_response: Option<&PaymentMethodAuthenticationServiceAuthenticateResponse>,
        metadata: &tonic::metadata::MetadataMap,
        extensions: &tonic::Extensions,
    ) -> Result<PaymentMethodAuthenticationServicePostAuthenticateResponse, tonic::Status> {
        let post_auth_payload =
            PaymentMethodAuthenticationServicePostAuthenticateRequest::foreign_from((
                payload,
                auth_response,
            ));
        let mut post_auth_request = tonic::Request::new(post_auth_payload);
        *post_auth_request.metadata_mut() = metadata.clone();
        *post_auth_request.extensions_mut() = extensions.clone();

        let post_auth_response = self
            .authentication_service
            .post_authenticate(post_auth_request)
            .await?
            .into_inner();

        Ok(post_auth_response)
    }

    /// Extracts and validates authentication type from the request payload.
    fn get_auth_type(
        &self,
        payload: &CompositeAuthorizeRequest,
    ) -> Result<common_enums::AuthenticationType, tonic::Status> {
        common_enums::AuthenticationType::foreign_try_from(
            grpc_api_types::payments::AuthenticationType::try_from(payload.auth_type)
                .unwrap_or_default(),
        )
        .map_err(|err| tonic::Status::invalid_argument(format!("invalid auth_type: {err}")))
    }

    /// Extracts and validates payment method from the request payload.
    fn get_payment_method(
        &self,
        payload: &CompositeAuthorizeRequest,
    ) -> Result<common_enums::PaymentMethod, tonic::Status> {
        payload
            .payment_method()
            .map(common_enums::PaymentMethod::foreign_try_from)
            .transpose()
            .map_err(|err| {
                tonic::Status::invalid_argument(format!("invalid payment_method: {err}"))
            })?
            .ok_or_else(|| tonic::Status::invalid_argument("missing payment_method"))
    }

    /// Derives redirect state from the proto redirection_response field.
    fn get_redirect_state(
        &self,
        payload: &CompositeAuthorizeRequest,
    ) -> interfaces::connector_types::RedirectState {
        match payload.redirection_response.as_ref() {
            None => interfaces::connector_types::RedirectState::InitialRequest,
            Some(r) => {
                if r.params.as_ref().map(|p| !p.is_empty()).unwrap_or(false) {
                    interfaces::connector_types::RedirectState::RedirectWithParams
                } else {
                    interfaces::connector_types::RedirectState::RedirectWithoutParams
                }
            }
        }
    }

    async fn process_composite_authorize(
        &self,
        request: tonic::Request<CompositeAuthorizeRequest>,
    ) -> Result<tonic::Response<CompositeAuthorizeResponse>, tonic::Status> {
        let (metadata, extensions, payload) = request.into_parts();

        let connector =
            connector_from_composite_authorize_metadata(&metadata).map_err(|err| *err)?;
        let connector_data = ConnectorData::<domain_types::payment_method_data::DefaultPCIHolder>::get_connector_by_name(&connector);
        let access_token_response = self
            .create_server_authentication_token(
                &ConnectorVariant::Payment(connector),
                &payload,
                &metadata,
                &extensions,
            )
            .await?;
        let session_token_response = self
            .create_server_session_authentication_token(
                &connector,
                &payload,
                &metadata,
                &extensions,
            )
            .await?;
        let payment_method_tokenize_response = self
            .create_payment_method_token(&connector, &payload, &metadata, &extensions)
            .await?;
        let create_customer_response = self
            .create_connector_customer(&connector, &payload, &metadata, &extensions)
            .await?;

        let create_order_response = self
            .create_order(
                &connector,
                &payload,
                create_customer_response.as_ref(),
                &metadata,
                &extensions,
            )
            .await?;

        // Extract flow parameters from payload
        let auth_type = self.get_auth_type(&payload)?;
        let payment_method = self.get_payment_method(&payload)?;
        let redirect_state = self.get_redirect_state(&payload);

        // Decode routing inputs only when the connector requests them.
        // Raw-card and proxy conversion remains in the granular services.
        let routing_payment_method_data = if connector_data
            .connector
            .requires_authentication_payment_method_data(payment_method)
        {
            payload
                .payment_method
                .clone()
                .map(
                    domain_types::payment_method_data::PaymentMethodData::<
                        domain_types::payment_method_data::DefaultPCIHolder,
                    >::foreign_try_from,
                )
                .transpose()
                .map_err(|err| {
                    tonic::Status::invalid_argument(format!("invalid payment_method: {err}"))
                })?
        } else {
            None
        };
        let routing_authentication_data = if connector_data.connector.requires_authentication_data()
        {
            payload
                .authentication_data
                .clone()
                .map(domain_types::router_request_types::AuthenticationData::try_from)
                .transpose()
                .map_err(|err| {
                    tonic::Status::invalid_argument(format!("invalid authentication_data: {err}"))
                })?
        } else {
            None
        };

        let mut state = AuthorizeCompositeState::default();

        // Authentication loop - connector controls flow via next_authentication_step
        loop {
            let next_step = connector_data.connector.next_authentication_step(
                auth_type,
                payment_method,
                redirect_state,
                state.completed_step,
                routing_payment_method_data.as_ref(),
                routing_authentication_data.as_ref(),
            );

            match next_step {
                AuthenticationStep::PreAuthenticate => {
                    state.pre_auth_response_opt = Some(
                        self.pre_authenticate(
                            &payload,
                            access_token_response.as_ref(),
                            session_token_response.as_ref(),
                            create_order_response.as_ref(),
                            &metadata,
                            &extensions,
                        )
                        .await?,
                    );
                    state.completed_step = Some(AuthenticationStep::PreAuthenticate);

                    if state
                        .pre_auth_response_opt
                        .as_ref()
                        .map(|r| {
                            r.redirection_data.is_some() || is_failure_payment_status(r.status)
                        })
                        .unwrap_or(false)
                    {
                        break;
                    }
                }

                AuthenticationStep::Authenticate => {
                    state.authn_response_opt = Some(
                        self.authenticate(
                            &payload,
                            state.pre_auth_response_opt.as_ref(),
                            &metadata,
                            &extensions,
                        )
                        .await?,
                    );
                    state.completed_step = Some(AuthenticationStep::Authenticate);

                    if state
                        .authn_response_opt
                        .as_ref()
                        .map(|r| {
                            r.redirection_data.is_some() || is_terminal_payment_status(r.status)
                        })
                        .unwrap_or(false)
                    {
                        break;
                    }
                }

                AuthenticationStep::PostAuthenticate => {
                    state.post_authn_response_opt = Some(
                        self.post_authenticate(
                            &payload,
                            state.authn_response_opt.as_ref(),
                            &metadata,
                            &extensions,
                        )
                        .await?,
                    );
                    state.completed_step = Some(AuthenticationStep::PostAuthenticate);

                    if state
                        .post_authn_response_opt
                        .as_ref()
                        .is_some_and(|r| is_failure_payment_status(r.status))
                    {
                        break;
                    }
                }

                AuthenticationStep::Authorize => {
                    state.authorize_response_opt = Some(
                        self.authorize(
                            &payload,
                            access_token_response.as_ref(),
                            session_token_response.as_ref(),
                            payment_method_tokenize_response.as_ref(),
                            create_customer_response.as_ref(),
                            create_order_response.as_ref(),
                            state.pre_auth_response_opt.as_ref(),
                            state.authn_response_opt.as_ref(),
                            state.post_authn_response_opt.as_ref(),
                            &metadata,
                            &extensions,
                        )
                        .await?,
                    );
                    break;
                }
            }
        }

        // Response construction - check if redirect occurred
        let has_redirection = state
            .pre_auth_response_opt
            .as_ref()
            .map(|r| r.redirection_data.is_some())
            .unwrap_or(false)
            || state
                .authn_response_opt
                .as_ref()
                .map(|r| r.redirection_data.is_some())
                .unwrap_or(false)
            || state
                .authorize_response_opt
                .as_ref()
                .map(|r| r.redirection_data.is_some())
                .unwrap_or(false);

        let composite_status = if has_redirection {
            CompositeStatus::RedirectRequired
        } else {
            CompositeStatus::Completed
        };

        Ok(tonic::Response::new(CompositeAuthorizeResponse {
            access_token_response,
            session_token_response,
            create_customer_response,
            create_order_response,
            pre_authenticate_response: state.pre_auth_response_opt,
            authenticate_response: state.authn_response_opt,
            post_authenticate_response: state.post_authn_response_opt,
            authorize_response: state.authorize_response_opt,
            composite_status: composite_status.into(),
        }))
    }

    async fn setup_recurring(
        &self,
        payload: &CompositeSetupRecurringRequest,
        access_token_response: Option<
            &MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse,
        >,
        session_token_response: Option<
            &MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenResponse,
        >,
        create_customer_response: Option<&CustomerServiceCreateResponse>,
        metadata: &tonic::metadata::MetadataMap,
        extensions: &tonic::Extensions,
    ) -> Result<grpc_api_types::payments::PaymentServiceSetupRecurringResponse, tonic::Status> {
        let setup_recurring_payload =
            grpc_api_types::payments::PaymentServiceSetupRecurringRequest::foreign_from((
                payload,
                access_token_response,
                session_token_response,
                create_customer_response,
            ));

        let mut setup_recurring_request = tonic::Request::new(setup_recurring_payload);
        *setup_recurring_request.metadata_mut() = metadata.clone();
        *setup_recurring_request.extensions_mut() = extensions.clone();

        let setup_recurring_response = self
            .payment_service
            .setup_recurring(setup_recurring_request)
            .await?
            .into_inner();

        Ok(setup_recurring_response)
    }

    async fn process_composite_setup_recurring(
        &self,
        request: tonic::Request<CompositeSetupRecurringRequest>,
    ) -> Result<tonic::Response<CompositeSetupRecurringResponse>, tonic::Status> {
        let (metadata, extensions, payload) = request.into_parts();

        let connector =
            connector_from_composite_authorize_metadata(&metadata).map_err(|err| *err)?;
        let access_token_response = self
            .create_server_authentication_token(
                &ConnectorVariant::Payment(connector),
                &payload,
                &metadata,
                &extensions,
            )
            .await?;
        let session_token_response = self
            .create_server_session_authentication_token(
                &connector,
                &payload,
                &metadata,
                &extensions,
            )
            .await?;
        let create_customer_response = self
            .create_connector_customer(&connector, &payload, &metadata, &extensions)
            .await?;
        let setup_recurring_response = self
            .setup_recurring(
                &payload,
                access_token_response.as_ref(),
                session_token_response.as_ref(),
                create_customer_response.as_ref(),
                &metadata,
                &extensions,
            )
            .await?;

        Ok(tonic::Response::new(CompositeSetupRecurringResponse {
            access_token_response,
            session_token_response,
            create_customer_response,
            setup_recurring_response: Some(setup_recurring_response),
        }))
    }

    async fn get(
        &self,
        payload: &CompositeGetRequest,
        access_token_response: Option<
            &MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse,
        >,
        metadata: &tonic::metadata::MetadataMap,
        extensions: &tonic::Extensions,
    ) -> Result<PaymentServiceGetResponse, tonic::Status> {
        let get_payload = grpc_api_types::payments::PaymentServiceGetRequest::foreign_from((
            payload,
            access_token_response,
        ));

        let mut get_request = tonic::Request::new(get_payload);
        *get_request.metadata_mut() = metadata.clone();
        *get_request.extensions_mut() = extensions.clone();

        let get_response = self.payment_service.get(get_request).await?.into_inner();

        Ok(get_response)
    }

    async fn process_composite_get(
        &self,
        request: tonic::Request<CompositeGetRequest>,
    ) -> Result<tonic::Response<CompositeGetResponse>, tonic::Status> {
        let (metadata, extensions, payload) = request.into_parts();

        let connector =
            connector_from_composite_authorize_metadata(&metadata).map_err(|err| *err)?;
        let access_token_response = self
            .create_server_authentication_token(
                &ConnectorVariant::Payment(connector),
                &payload,
                &metadata,
                &extensions,
            )
            .await?;
        let get_response = self
            .get(
                &payload,
                access_token_response.as_ref(),
                &metadata,
                &extensions,
            )
            .await?;

        Ok(tonic::Response::new(CompositeGetResponse {
            access_token_response,
            get_response: Some(get_response),
        }))
    }

    async fn process_pre_authenticate(
        &self,
        request: tonic::Request<CompositePreAuthenticateRequest>,
    ) -> Result<tonic::Response<CompositePreAuthenticateResponse>, tonic::Status> {
        let (metadata, extensions, payload) = request.into_parts();

        // Unlike the other composite flows below, pre-authenticate can target
        // either a payment connector (`x-connector`) or an FRM connector
        // (`x-frm-connector`) — Kount, for one, is FRM-only and is reached only
        // through `x-frm-connector` — so this resolves the full
        // `ConnectorVariant` instead of requiring `x-connector`.
        let connector = connector_variant_from_composite_metadata(&metadata).map_err(|err| *err)?;
        let access_token_response = self
            .create_server_authentication_token(&connector, &payload, &metadata, &extensions)
            .await?;
        let pre_authenticate_response = self
            .pre_authenticate(
                &payload,
                access_token_response.as_ref(),
                // Standalone PreAuthenticate mints no session token (the caller's
                // request.session_token is forwarded by the request builder).
                None,
                // Standalone PreAuthenticate: no CreateOrder runs in this path, so the
                // order reference can only come from the caller's own request.
                None,
                &metadata,
                &extensions,
            )
            .await?;

        Ok(tonic::Response::new(CompositePreAuthenticateResponse {
            pre_authenticate_response: Some(pre_authenticate_response),
            access_token_response,
        }))
    }

    async fn refund(
        &self,
        payload: &CompositeRefundRequest,
        access_token_response: Option<
            &MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse,
        >,
        metadata: &tonic::metadata::MetadataMap,
        extensions: &tonic::Extensions,
    ) -> Result<RefundResponse, tonic::Status> {
        let refund_payload =
            PaymentServiceRefundRequest::foreign_from((payload, access_token_response));

        let mut refund_request = tonic::Request::new(refund_payload);
        *refund_request.metadata_mut() = metadata.clone();
        *refund_request.extensions_mut() = extensions.clone();

        let refund_response = self
            .payment_service
            .refund(refund_request)
            .await?
            .into_inner();

        Ok(refund_response)
    }

    async fn process_composite_refund(
        &self,
        request: tonic::Request<CompositeRefundRequest>,
    ) -> Result<tonic::Response<CompositeRefundResponse>, tonic::Status> {
        let (metadata, extensions, payload) = request.into_parts();

        let connector =
            connector_from_composite_authorize_metadata(&metadata).map_err(|err| *err)?;
        let access_token_response = self
            .create_server_authentication_token(
                &ConnectorVariant::Payment(connector),
                &payload,
                &metadata,
                &extensions,
            )
            .await?;
        let refund_response = self
            .refund(
                &payload,
                access_token_response.as_ref(),
                &metadata,
                &extensions,
            )
            .await?;

        Ok(tonic::Response::new(CompositeRefundResponse {
            access_token_response,
            refund_response: Some(refund_response),
        }))
    }

    async fn refund_get(
        &self,
        payload: &CompositeRefundGetRequest,
        access_token_response: Option<
            &MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse,
        >,
        metadata: &tonic::metadata::MetadataMap,
        extensions: &tonic::Extensions,
    ) -> Result<RefundResponse, tonic::Status> {
        let refund_get_payload =
            RefundServiceGetRequest::foreign_from((payload, access_token_response));

        let mut refund_get_request = tonic::Request::new(refund_get_payload);
        *refund_get_request.metadata_mut() = metadata.clone();
        *refund_get_request.extensions_mut() = extensions.clone();

        let refund_get_response = self
            .refund_service
            .get(refund_get_request)
            .await?
            .into_inner();

        Ok(refund_get_response)
    }

    async fn process_composite_refund_get(
        &self,
        request: tonic::Request<CompositeRefundGetRequest>,
    ) -> Result<tonic::Response<CompositeRefundGetResponse>, tonic::Status> {
        let (metadata, extensions, payload) = request.into_parts();

        let connector =
            connector_from_composite_authorize_metadata(&metadata).map_err(|err| *err)?;
        let access_token_response = self
            .create_server_authentication_token(
                &ConnectorVariant::Payment(connector),
                &payload,
                &metadata,
                &extensions,
            )
            .await?;
        let refund_get_response = self
            .refund_get(
                &payload,
                access_token_response.as_ref(),
                &metadata,
                &extensions,
            )
            .await?;

        Ok(tonic::Response::new(CompositeRefundGetResponse {
            access_token_response,
            refund_response: Some(refund_get_response),
        }))
    }

    async fn void(
        &self,
        payload: &CompositeVoidRequest,
        access_token_response: Option<
            &MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse,
        >,
        metadata: &tonic::metadata::MetadataMap,
        extensions: &tonic::Extensions,
    ) -> Result<PaymentServiceVoidResponse, tonic::Status> {
        let void_payload =
            PaymentServiceVoidRequest::foreign_from((payload, access_token_response));

        let mut void_request = tonic::Request::new(void_payload);
        *void_request.metadata_mut() = metadata.clone();
        *void_request.extensions_mut() = extensions.clone();

        let void_response = self.payment_service.void(void_request).await?.into_inner();

        Ok(void_response)
    }

    async fn process_composite_void(
        &self,
        request: tonic::Request<CompositeVoidRequest>,
    ) -> Result<tonic::Response<CompositeVoidResponse>, tonic::Status> {
        let (metadata, extensions, payload) = request.into_parts();

        let connector =
            connector_from_composite_authorize_metadata(&metadata).map_err(|err| *err)?;
        let access_token_response = self
            .create_server_authentication_token(
                &ConnectorVariant::Payment(connector),
                &payload,
                &metadata,
                &extensions,
            )
            .await?;
        let void_response = self
            .void(
                &payload,
                access_token_response.as_ref(),
                &metadata,
                &extensions,
            )
            .await?;

        Ok(tonic::Response::new(CompositeVoidResponse {
            access_token_response,
            void_response: Some(void_response),
        }))
    }

    async fn capture(
        &self,
        payload: &CompositeCaptureRequest,
        access_token_response: Option<
            &MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse,
        >,
        metadata: &tonic::metadata::MetadataMap,
        extensions: &tonic::Extensions,
    ) -> Result<PaymentServiceCaptureResponse, tonic::Status> {
        let capture_payload =
            PaymentServiceCaptureRequest::foreign_from((payload, access_token_response));

        let mut capture_request = tonic::Request::new(capture_payload);
        *capture_request.metadata_mut() = metadata.clone();
        *capture_request.extensions_mut() = extensions.clone();

        let capture_response = self
            .payment_service
            .capture(capture_request)
            .await?
            .into_inner();

        Ok(capture_response)
    }

    async fn process_composite_capture(
        &self,
        request: tonic::Request<CompositeCaptureRequest>,
    ) -> Result<tonic::Response<CompositeCaptureResponse>, tonic::Status> {
        let (metadata, extensions, payload) = request.into_parts();

        let connector =
            connector_from_composite_authorize_metadata(&metadata).map_err(|err| *err)?;
        let access_token_response = self
            .create_server_authentication_token(
                &ConnectorVariant::Payment(connector),
                &payload,
                &metadata,
                &extensions,
            )
            .await?;
        let capture_response = self
            .capture(
                &payload,
                access_token_response.as_ref(),
                &metadata,
                &extensions,
            )
            .await?;

        Ok(tonic::Response::new(CompositeCaptureResponse {
            access_token_response,
            capture_response: Some(capture_response),
        }))
    }
    /// Orchestrates access_token + session_token + authorize for post-redirect scenarios.
    async fn authorize_post_redirect(
        &self,
        connector: &ConnectorEnum,
        payload: &grpc_api_types::payments::CompositeVerifyRedirectResponseRequest,
        verify_response: &grpc_api_types::payments::PaymentServiceVerifyRedirectResponseResponse,
        metadata: &tonic::metadata::MetadataMap,
        extensions: &tonic::Extensions,
    ) -> Result<
        (
            Option<MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse>,
            Option<MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenResponse>,
            PaymentServiceAuthorizeResponse,
        ),
        tonic::Status,
    > {
        // `payload.connector_feature_data` already carries the redirect callback data
        // (folded in by the caller from the verify-redirect response), so the token
        // steps read it through the normal channel — no per-call payload mutation.
        let access_token_response = self
            .create_server_authentication_token(
                &ConnectorVariant::Payment(*connector),
                payload,
                metadata,
                extensions,
            )
            .await?;

        let session_token_response = self
            .create_server_session_authentication_token(connector, payload, metadata, extensions)
            .await?;

        let authorize_payload = PaymentServiceAuthorizeRequest::foreign_from((
            payload,
            verify_response,
            access_token_response.as_ref(),
            session_token_response.as_ref(),
        ));

        let mut authorize_request = tonic::Request::new(authorize_payload);
        *authorize_request.metadata_mut() = metadata.clone();
        *authorize_request.extensions_mut() = extensions.clone();

        let authorize_response = self
            .payment_service
            .authorize(authorize_request)
            .await?
            .into_inner();

        Ok((
            access_token_response,
            session_token_response,
            authorize_response,
        ))
    }

    /// Helper method to call VerifyRedirectResponse service
    async fn verify_redirect_response(
        &self,
        payload: &grpc_api_types::payments::CompositeVerifyRedirectResponseRequest,
        metadata: &tonic::metadata::MetadataMap,
        extensions: &tonic::Extensions,
    ) -> Result<grpc_api_types::payments::PaymentServiceVerifyRedirectResponseResponse, tonic::Status>
    {
        // Build verify request from composite request
        let verify_payload =
            grpc_api_types::payments::PaymentServiceVerifyRedirectResponseRequest {
                merchant_order_id: payload.merchant_order_id.clone(),
                request_details: payload.request_details.clone(),
                redirect_response_secrets: payload.redirect_response_secrets.clone(),
                connector_feature_data: payload.connector_feature_data.clone(),
            };

        // Create tonic request with metadata
        let mut verify_request = tonic::Request::new(verify_payload);
        *verify_request.metadata_mut() = metadata.clone();
        *verify_request.extensions_mut() = extensions.clone();

        // Call service and return
        let verify_response = self
            .payment_service
            .verify_redirect_response(verify_request)
            .await?
            .into_inner();

        Ok(verify_response)
    }

    /// Main composite flow: verify redirect response, then conditionally authorize
    async fn process_composite_verify_redirect_response(
        &self,
        request: tonic::Request<grpc_api_types::payments::CompositeVerifyRedirectResponseRequest>,
    ) -> Result<
        tonic::Response<grpc_api_types::payments::CompositeVerifyRedirectResponseResponse>,
        tonic::Status,
    > {
        let (metadata, extensions, mut payload) = request.into_parts();
        let connector =
            connector_from_composite_authorize_metadata(&metadata).map_err(|err| *err)?;

        let verify_response = self
            .verify_redirect_response(&payload, &metadata, &extensions)
            .await?;

        // `process_redirect_response` folds the redirect callback (e.g. the OAuth `code`)
        // into `connector_feature_data`. Carry that forward on the payload so the
        // post-redirect token/authorize steps see it via the normal
        // `connector_feature_data` channel — same as the initial authorize flow.
        if verify_response.connector_feature_data.is_some() {
            payload.connector_feature_data = verify_response.connector_feature_data.clone();
        }

        let connector_data = ConnectorData::<
            domain_types::payment_method_data::DefaultPCIHolder,
        >::get_connector_by_name(&connector);

        // A terminal verification failure must not trigger another authorization.
        // Return it through the payment response so callers can finalize the attempt.
        if connector_data.connector.requires_authorize_post_redirect() {
            if let Some(status) = verify_response
                .status
                .filter(|status| is_failure_payment_status(*status))
            {
                let raw_connector_status = verify_response
                    .error
                    .as_ref()
                    .and_then(|error| error.connector_details.as_ref())
                    .map(|error| grpc_api_types::payments::RawConnectorStatus {
                        code: error.code.clone(),
                        message: error.message.clone(),
                        reason: error.reason.clone(),
                    });
                let authorize_response = PaymentServiceAuthorizeResponse {
                    merchant_transaction_id: payload.merchant_transaction_id.clone(),
                    connector_transaction_id: verify_response.connector_transaction_id.clone(),
                    status,
                    error: verify_response.error.clone(),
                    status_code: 200,
                    // Request money is round-trip correlation data here, not an
                    // approved amount or independently reported provider money.
                    authorized_money: payload.amount,
                    raw_connector_response: verify_response.raw_connector_response.clone(),
                    typed_connector_response: verify_response.typed_connector_response.clone(),
                    connector_feature_data: verify_response.connector_feature_data.clone(),
                    raw_connector_status,
                    ..Default::default()
                };
                return Ok(tonic::Response::new(
                    grpc_api_types::payments::CompositeVerifyRedirectResponseResponse {
                        verify_redirect_response: Some(verify_response),
                        authorize_response: Some(authorize_response),
                        ..Default::default()
                    },
                ));
            }
        }

        let (access_token_response, session_token_response, authorize_response) =
            if connector_data.connector.requires_authorize_post_redirect() {
                let (access_token, session_token, authorize) = self
                    .authorize_post_redirect(
                        &connector,
                        &payload,
                        &verify_response,
                        &metadata,
                        &extensions,
                    )
                    .await?;
                (Some(access_token), Some(session_token), Some(authorize))
            } else {
                (None, None, None)
            };

        Ok(tonic::Response::new(
            grpc_api_types::payments::CompositeVerifyRedirectResponseResponse {
                verify_redirect_response: Some(verify_response),
                access_token_response: access_token_response.flatten(),
                session_token_response: session_token_response.flatten(),
                authorize_response,
            },
        ))
    }
}

#[tonic::async_trait]
impl<P, M, C, R, A, PM> CompositePaymentService for Payments<P, M, C, R, A, PM>
where
    P: PaymentService + Clone + Send + Sync + 'static,
    M: MerchantAuthenticationService + Clone + Send + Sync + 'static,
    C: CustomerService + Clone + Send + Sync + 'static,
    R: RefundService + Clone + Send + Sync + 'static,
    A: PaymentMethodAuthenticationService + Clone + Send + Sync + 'static,
    PM: PaymentMethodService + Clone + Send + Sync + 'static,
{
    #[tracing::instrument(name = "composite_payments_authorize", skip_all, fields(
        name = common_utils::consts::NAME,
        service_name = tracing::field::Empty,
        service_method = tracing::field::Empty,
        request_body = tracing::field::Empty,
        response_body = tracing::field::Empty,
        error_message = tracing::field::Empty,
        merchant_id = tracing::field::Empty,
        gateway = tracing::field::Empty,
        request_id = tracing::field::Empty,
        tenant_id = tracing::field::Empty,
        status_code = tracing::field::Empty,
        res_code = tracing::field::Empty,
        message_ = "Golden Log Line (incoming)",
        response_time = tracing::field::Empty,
        latency_ms = tracing::field::Empty,
        flow = tracing::field::Empty,
    ))]
    async fn authorize(
        &self,
        request: tonic::Request<CompositeAuthorizeRequest>,
    ) -> Result<tonic::Response<CompositeAuthorizeResponse>, tonic::Status> {
        Box::pin(crate::utils::composite_grpc_logging_wrapper(
            request,
            "CompositePaymentService",
            common_utils::events::FlowName::Authorize,
            |request| async move { Box::pin(self.process_composite_authorize(request)).await },
        ))
        .await
    }

    #[tracing::instrument(name = "composite_payments_pre_authenticate", skip_all, fields(
        name = common_utils::consts::NAME,
        service_name = tracing::field::Empty,
        service_method = tracing::field::Empty,
        request_body = tracing::field::Empty,
        response_body = tracing::field::Empty,
        error_message = tracing::field::Empty,
        merchant_id = tracing::field::Empty,
        gateway = tracing::field::Empty,
        request_id = tracing::field::Empty,
        tenant_id = tracing::field::Empty,
        status_code = tracing::field::Empty,
        res_code = tracing::field::Empty,
        message_ = "Golden Log Line (incoming)",
        response_time = tracing::field::Empty,
        latency_ms = tracing::field::Empty,
        flow = tracing::field::Empty,
    ))]
    async fn pre_authenticate(
        &self,
        request: tonic::Request<CompositePreAuthenticateRequest>,
    ) -> Result<tonic::Response<CompositePreAuthenticateResponse>, tonic::Status> {
        crate::utils::composite_grpc_logging_wrapper(
            request,
            "CompositePaymentService",
            common_utils::events::FlowName::PreAuthenticate,
            |request| async move { self.process_pre_authenticate(request).await },
        )
        .await
    }

    #[tracing::instrument(name = "composite_payments_get", skip_all, fields(
        name = common_utils::consts::NAME,
        service_name = tracing::field::Empty,
        service_method = tracing::field::Empty,
        request_body = tracing::field::Empty,
        response_body = tracing::field::Empty,
        error_message = tracing::field::Empty,
        merchant_id = tracing::field::Empty,
        gateway = tracing::field::Empty,
        request_id = tracing::field::Empty,
        tenant_id = tracing::field::Empty,
        status_code = tracing::field::Empty,
        res_code = tracing::field::Empty,
        message_ = "Golden Log Line (incoming)",
        response_time = tracing::field::Empty,
        latency_ms = tracing::field::Empty,
        flow = tracing::field::Empty,
    ))]
    async fn get(
        &self,
        request: tonic::Request<CompositeGetRequest>,
    ) -> Result<tonic::Response<CompositeGetResponse>, tonic::Status> {
        crate::utils::composite_grpc_logging_wrapper(
            request,
            "CompositePaymentService",
            common_utils::events::FlowName::Psync,
            |request| async move { self.process_composite_get(request).await },
        )
        .await
    }

    #[tracing::instrument(name = "composite_payments_refund", skip_all, fields(
        name = common_utils::consts::NAME,
        service_name = tracing::field::Empty,
        service_method = tracing::field::Empty,
        request_body = tracing::field::Empty,
        response_body = tracing::field::Empty,
        error_message = tracing::field::Empty,
        merchant_id = tracing::field::Empty,
        gateway = tracing::field::Empty,
        request_id = tracing::field::Empty,
        tenant_id = tracing::field::Empty,
        status_code = tracing::field::Empty,
        res_code = tracing::field::Empty,
        message_ = "Golden Log Line (incoming)",
        response_time = tracing::field::Empty,
        latency_ms = tracing::field::Empty,
        flow = tracing::field::Empty,
    ))]
    async fn refund(
        &self,
        request: tonic::Request<CompositeRefundRequest>,
    ) -> Result<tonic::Response<CompositeRefundResponse>, tonic::Status> {
        crate::utils::composite_grpc_logging_wrapper(
            request,
            "CompositePaymentService",
            common_utils::events::FlowName::Refund,
            |request| async move { self.process_composite_refund(request).await },
        )
        .await
    }

    #[tracing::instrument(name = "composite_payments_void", skip_all, fields(
        name = common_utils::consts::NAME,
        service_name = tracing::field::Empty,
        service_method = tracing::field::Empty,
        request_body = tracing::field::Empty,
        response_body = tracing::field::Empty,
        error_message = tracing::field::Empty,
        merchant_id = tracing::field::Empty,
        gateway = tracing::field::Empty,
        request_id = tracing::field::Empty,
        tenant_id = tracing::field::Empty,
        status_code = tracing::field::Empty,
        res_code = tracing::field::Empty,
        message_ = "Golden Log Line (incoming)",
        response_time = tracing::field::Empty,
        latency_ms = tracing::field::Empty,
        flow = tracing::field::Empty,
    ))]
    async fn void(
        &self,
        request: tonic::Request<CompositeVoidRequest>,
    ) -> Result<tonic::Response<CompositeVoidResponse>, tonic::Status> {
        crate::utils::composite_grpc_logging_wrapper(
            request,
            "CompositePaymentService",
            common_utils::events::FlowName::Void,
            |request| async move { self.process_composite_void(request).await },
        )
        .await
    }

    #[tracing::instrument(name = "composite_payments_capture", skip_all, fields(
        name = common_utils::consts::NAME,
        service_name = tracing::field::Empty,
        service_method = tracing::field::Empty,
        request_body = tracing::field::Empty,
        response_body = tracing::field::Empty,
        error_message = tracing::field::Empty,
        merchant_id = tracing::field::Empty,
        gateway = tracing::field::Empty,
        request_id = tracing::field::Empty,
        tenant_id = tracing::field::Empty,
        status_code = tracing::field::Empty,
        res_code = tracing::field::Empty,
        message_ = "Golden Log Line (incoming)",
        response_time = tracing::field::Empty,
        latency_ms = tracing::field::Empty,
        flow = tracing::field::Empty,
    ))]
    async fn capture(
        &self,
        request: tonic::Request<CompositeCaptureRequest>,
    ) -> Result<tonic::Response<CompositeCaptureResponse>, tonic::Status> {
        Box::pin(crate::utils::composite_grpc_logging_wrapper(
            request,
            "CompositePaymentService",
            common_utils::events::FlowName::Capture,
            |request| async move { Box::pin(self.process_composite_capture(request)).await },
        ))
        .await
    }

    #[tracing::instrument(name = "composite_payments_verify_redirect_response", skip_all, fields(
        name = common_utils::consts::NAME,
        service_name = tracing::field::Empty,
        service_method = tracing::field::Empty,
        request_body = tracing::field::Empty,
        response_body = tracing::field::Empty,
        error_message = tracing::field::Empty,
        merchant_id = tracing::field::Empty,
        gateway = tracing::field::Empty,
        request_id = tracing::field::Empty,
        tenant_id = tracing::field::Empty,
        status_code = tracing::field::Empty,
        res_code = tracing::field::Empty,
        message_ = "Golden Log Line (incoming)",
        response_time = tracing::field::Empty,
        latency_ms = tracing::field::Empty,
        flow = tracing::field::Empty,
    ))]
    async fn verify_redirect_response(
        &self,
        request: tonic::Request<grpc_api_types::payments::CompositeVerifyRedirectResponseRequest>,
    ) -> Result<
        tonic::Response<grpc_api_types::payments::CompositeVerifyRedirectResponseResponse>,
        tonic::Status,
    > {
        Box::pin(crate::utils::composite_grpc_logging_wrapper(
            request,
            "CompositePaymentService",
            common_utils::events::FlowName::VerifyRedirectResponse,
            |request| async move {
                Box::pin(self.process_composite_verify_redirect_response(request)).await
            },
        ))
        .await
    }

    #[tracing::instrument(name = "composite_payments_setup_recurring", skip_all, fields(
        name = common_utils::consts::NAME,
        service_name = tracing::field::Empty,
        service_method = tracing::field::Empty,
        request_body = tracing::field::Empty,
        response_body = tracing::field::Empty,
        error_message = tracing::field::Empty,
        merchant_id = tracing::field::Empty,
        gateway = tracing::field::Empty,
        request_id = tracing::field::Empty,
        tenant_id = tracing::field::Empty,
        status_code = tracing::field::Empty,
        res_code = tracing::field::Empty,
        message_ = "Golden Log Line (incoming)",
        response_time = tracing::field::Empty,
        latency_ms = tracing::field::Empty,
        flow = tracing::field::Empty,
    ))]
    async fn setup_recurring(
        &self,
        request: tonic::Request<CompositeSetupRecurringRequest>,
    ) -> Result<tonic::Response<CompositeSetupRecurringResponse>, tonic::Status> {
        Box::pin(crate::utils::composite_grpc_logging_wrapper(
            request,
            "CompositePaymentService",
            common_utils::events::FlowName::SetupMandate,
            |request| async move { Box::pin(self.process_composite_setup_recurring(request)).await },
        ))
        .await
    }
}

#[tonic::async_trait]
impl<P, M, C, R, A, PM> CompositeRefundService for Payments<P, M, C, R, A, PM>
where
    P: PaymentService + Clone + Send + Sync + 'static,
    M: MerchantAuthenticationService + Clone + Send + Sync + 'static,
    C: CustomerService + Clone + Send + Sync + 'static,
    R: RefundService + Clone + Send + Sync + 'static,
    A: PaymentMethodAuthenticationService + Clone + Send + Sync + 'static,
    PM: PaymentMethodService + Clone + Send + Sync + 'static,
{
    #[tracing::instrument(name = "composite_payments_get", skip_all, fields(
        name = common_utils::consts::NAME,
        service_name = tracing::field::Empty,
        service_method = tracing::field::Empty,
        request_body = tracing::field::Empty,
        response_body = tracing::field::Empty,
        error_message = tracing::field::Empty,
        merchant_id = tracing::field::Empty,
        gateway = tracing::field::Empty,
        request_id = tracing::field::Empty,
        tenant_id = tracing::field::Empty,
        status_code = tracing::field::Empty,
        res_code = tracing::field::Empty,
        message_ = "Golden Log Line (incoming)",
        response_time = tracing::field::Empty,
        latency_ms = tracing::field::Empty,
        flow = tracing::field::Empty,
    ))]
    async fn get(
        &self,
        request: tonic::Request<CompositeRefundGetRequest>,
    ) -> Result<tonic::Response<CompositeRefundGetResponse>, tonic::Status> {
        crate::utils::composite_grpc_logging_wrapper(
            request,
            "CompositeRefundService",
            common_utils::events::FlowName::Rsync,
            |request| async move { self.process_composite_refund_get(request).await },
        )
        .await
    }
}
