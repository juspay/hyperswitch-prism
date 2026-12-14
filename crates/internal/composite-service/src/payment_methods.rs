use common_enums;
use connector_integration::types::{AuthenticatorConnectorData, ConnectorData};
use domain_types::{connector_types::ConnectorVariant, utils::ForeignTryFrom as _};
use grpc_api_types::payments::{
    apple_wallet, composite_payment_method_service_server::CompositePaymentMethodService,
    google_wallet, merchant_authentication_service_server::MerchantAuthenticationService,
    payment_method::PaymentMethod as GrpcPaymentMethod,
    payment_method_service_server::PaymentMethodService, CompositePaymentMethodCreateRequest,
    CompositePaymentMethodCreateResponse, CompositePaymentMethodEligibilityRequest,
    CompositePaymentMethodEligibilityResponse, CompositePaymentMethodGetRequest,
    CompositePaymentMethodGetResponse, CompositePaymentMethodRechargeRequest,
    CompositePaymentMethodRechargeResponse,
    MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse,
    PaymentMethodServiceCreateRequest, PaymentMethodServiceEligibilityRequest,
    PaymentMethodServiceGetAccountDetailsRequest, PaymentMethodServiceGetAccountDetailsResponse,
    PaymentMethodServiceGetRequest, PaymentMethodServiceRechargeRequest,
    PaymentMethodServiceTokenizeRequest,
};
use ucs_env::error::ResultExtGrpc;

use crate::payments::CompositeAccessTokenRequest;
use crate::transformers::ForeignFrom;
use crate::utils::{
    connector_from_composite_authorize_metadata, connector_variant_from_composite_metadata,
};

pub(crate) fn is_wallet_payload_decrypted_network_token(
    payment_method: Option<&grpc_api_types::payments::PaymentMethod>,
) -> bool {
    match payment_method.and_then(|pm| pm.payment_method.as_ref()) {
        Some(GrpcPaymentMethod::GooglePaySdk(google_wallet)) => matches!(
            google_wallet
                .tokenization_data
                .as_ref()
                .and_then(|data| data.tokenization_data.as_ref()),
            Some(google_wallet::tokenization_data::TokenizationData::DecryptedData(decrypted))
                if decrypted.cryptogram.is_some()
        ),
        Some(GrpcPaymentMethod::ApplePaySdk(apple_wallet)) => matches!(
            apple_wallet
                .payment_data
                .as_ref()
                .and_then(|data| data.payment_data.as_ref()),
            Some(apple_wallet::payment_data::PaymentData::DecryptedData(_))
        ),
        _ => false,
    }
}

/// Composite requests that can mint a payment-method token in a Tokenize
/// pre-call before the primary connector call (Get, Eligibility).
trait CompositeTokenizeRequest {
    /// Token already held by the caller; the Tokenize pre-call is skipped.
    fn payment_method_token(&self) -> Option<&str>;
    fn payment_method(&self) -> Option<&grpc_api_types::payments::PaymentMethod>;
    fn payment_method_type(&self) -> grpc_api_types::payments::PaymentMethodType;
    fn build_tokenize_request(&self) -> PaymentMethodServiceTokenizeRequest;
}

impl CompositeTokenizeRequest for CompositePaymentMethodGetRequest {
    fn payment_method_token(&self) -> Option<&str> {
        self.payment_method_token.as_deref()
    }

    fn payment_method(&self) -> Option<&grpc_api_types::payments::PaymentMethod> {
        self.payment_method.as_ref()
    }

    fn payment_method_type(&self) -> grpc_api_types::payments::PaymentMethodType {
        grpc_api_types::payments::PaymentMethodType::try_from(self.payment_method_type)
            .unwrap_or_default()
    }

    fn build_tokenize_request(&self) -> PaymentMethodServiceTokenizeRequest {
        PaymentMethodServiceTokenizeRequest::foreign_from(self)
    }
}

impl CompositeTokenizeRequest for CompositePaymentMethodEligibilityRequest {
    fn payment_method_token(&self) -> Option<&str> {
        self.payment_method_token.as_deref()
    }

    fn payment_method(&self) -> Option<&grpc_api_types::payments::PaymentMethod> {
        self.payment_method.as_ref()
    }

    #[allow(deprecated)] // scalar fallback reads the deprecated payment_method_type field
    fn payment_method_type(&self) -> grpc_api_types::payments::PaymentMethodType {
        // `should_do_payment_method_token` takes a single payment method type;
        // mirror the domain fallback: first non-default repeated entry, else
        // the deprecated scalar (Unspecified when neither is set).
        self.payment_method_types
            .first()
            .copied()
            .or(self.payment_method_type)
            .map(|i| grpc_api_types::payments::PaymentMethodType::try_from(i).unwrap_or_default())
            .unwrap_or_default()
    }

    fn build_tokenize_request(&self) -> PaymentMethodServiceTokenizeRequest {
        PaymentMethodServiceTokenizeRequest::foreign_from(self)
    }
}

/// Implementation of CompositeAccessTokenRequest for payment method requests.
/// These requests don't have a specific payment_method field since payment-method-management
/// flows aren't gated on a specific payment method.
impl CompositeAccessTokenRequest for CompositePaymentMethodRechargeRequest {
    fn payment_method(&self) -> Option<grpc_api_types::payments::PaymentMethod> {
        None
    }

    fn state(&self) -> Option<&grpc_api_types::payments::ConnectorState> {
        self.state.as_ref()
    }

    fn build_access_token_request(
        &self,
        connector: &ConnectorVariant,
    ) -> grpc_api_types::payments::MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest
    {
        grpc_api_types::payments::MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest::foreign_from((
            self, connector,
        ))
    }
}

impl CompositeAccessTokenRequest for CompositePaymentMethodCreateRequest {
    fn payment_method(&self) -> Option<grpc_api_types::payments::PaymentMethod> {
        None
    }

    fn state(&self) -> Option<&grpc_api_types::payments::ConnectorState> {
        self.state.as_ref()
    }

    fn build_access_token_request(
        &self,
        connector: &ConnectorVariant,
    ) -> grpc_api_types::payments::MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest
    {
        grpc_api_types::payments::MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest::foreign_from((
            self, connector,
        ))
    }
}

impl CompositeAccessTokenRequest for CompositePaymentMethodGetRequest {
    fn payment_method(&self) -> Option<grpc_api_types::payments::PaymentMethod> {
        None
    }

    fn state(&self) -> Option<&grpc_api_types::payments::ConnectorState> {
        self.state.as_ref()
    }

    fn build_access_token_request(
        &self,
        connector: &ConnectorVariant,
    ) -> grpc_api_types::payments::MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest
    {
        grpc_api_types::payments::MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest::foreign_from((
            self, connector,
        ))
    }
}

impl CompositeAccessTokenRequest for CompositePaymentMethodEligibilityRequest {
    fn payment_method(&self) -> Option<grpc_api_types::payments::PaymentMethod> {
        None
    }

    fn state(&self) -> Option<&grpc_api_types::payments::ConnectorState> {
        self.state.as_ref()
    }

    fn build_access_token_request(
        &self,
        connector: &ConnectorVariant,
    ) -> grpc_api_types::payments::MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest
    {
        grpc_api_types::payments::MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest::foreign_from((
            self, connector,
        ))
    }
}

/// Composite Payment Method Service that combines payment-method operations
/// with the access-token bootstrap.
///
/// Each composite RPC (Create, Get, Recharge) auto-bootstraps the connector's
/// session token (only when the connector requires one AND the caller didn't
/// already supply one), splices the minted token into the inner request, and
/// forwards to the underlying `PaymentMethodService`.
#[derive(Clone)]
pub struct PaymentMethods<PM, MA>
where
    PM: PaymentMethodService + Clone + Send + Sync + 'static,
    MA: MerchantAuthenticationService + Clone + Send + Sync + 'static,
{
    payment_method_service: PM,
    merchant_authentication_service: MA,
}

impl<PM, MA> PaymentMethods<PM, MA>
where
    PM: PaymentMethodService + Clone + Send + Sync + 'static,
    MA: MerchantAuthenticationService + Clone + Send + Sync + 'static,
{
    pub fn new(payment_method_service: PM, merchant_authentication_service: MA) -> Self {
        Self {
            payment_method_service,
            merchant_authentication_service,
        }
    }

    /// Bootstrap the connector's session token if (a) the connector requires
    /// one and (b) the caller didn't already pass one via
    /// `state.access_token`. Returns `None` otherwise so the response's
    /// `access_token_response` slot stays unset.
    async fn create_server_authentication_token<R: CompositeAccessTokenRequest>(
        &self,
        connector: &ConnectorVariant,
        payload: &R,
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
                .into_grpc_status()?;
            match connector {
                ConnectorVariant::Payment(c) => ConnectorData::<
                    domain_types::payment_method_data::DefaultPCIHolder,
                >::get_connector_by_name(c)
                .connector
                .should_do_access_token(payment_method),
                ConnectorVariant::Authenticator(c) => AuthenticatorConnectorData::<
                    domain_types::payment_method_data::DefaultPCIHolder,
                >::get_connector_by_name(c)
                .connector
                .should_do_access_token(payment_method),
                _ => false,
            }
        };
        let payload_access_token = payload
            .state()
            .and_then(|state| state.access_token.as_ref())
            .and_then(|token| {
                domain_types::connector_types::ServerAuthenticationTokenResponseData::foreign_try_from(
                    token,
                )
                .ok()
            });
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

    async fn create_payment_method_token<R: CompositeTokenizeRequest>(
        &self,
        connector: &ConnectorVariant,
        payload: &R,
        metadata: &tonic::metadata::MetadataMap,
        extensions: &tonic::Extensions,
    ) -> Result<Option<grpc_api_types::payments::PaymentMethodServiceTokenizeResponse>, tonic::Status>
    {
        // Skip if the caller already has a token (e.g. a previously obtained access_token).
        if payload.payment_method_token().is_none() {
            let should_do_payment_method_token = {
                let payment_method = payload
                    .payment_method()
                    .map(|pm| common_enums::PaymentMethod::foreign_try_from(pm.clone()))
                    .transpose()
                    .into_grpc_status()?
                    .unwrap_or_default();
                let payment_method_type = common_enums::PaymentMethodType::foreign_try_from(
                    payload.payment_method_type(),
                )
                .ok();
                let is_wallet_decrypted_network_token =
                    is_wallet_payload_decrypted_network_token(payload.payment_method());
                let payment_method_data = payload
                    .payment_method()
                    .cloned()
                    .map(
                        domain_types::payment_method_data::PaymentMethodData::<
                            domain_types::payment_method_data::DefaultPCIHolder,
                        >::foreign_try_from,
                    )
                    .transpose()
                    .ok()
                    .flatten();
                match connector {
                    ConnectorVariant::Payment(c) => ConnectorData::<
                        domain_types::payment_method_data::DefaultPCIHolder,
                    >::get_connector_by_name(c)
                    .connector
                    .should_do_payment_method_token(
                        payment_method,
                        payment_method_type,
                        is_wallet_decrypted_network_token,
                        payment_method_data.as_ref(),
                    ),
                    ConnectorVariant::Authenticator(c) => {
                        AuthenticatorConnectorData::<
                            domain_types::payment_method_data::DefaultPCIHolder,
                        >::get_connector_by_name(c)
                        .connector
                        .should_do_payment_method_token(
                            payment_method,
                            payment_method_type,
                            is_wallet_decrypted_network_token,
                            payment_method_data.as_ref(),
                        )
                    }
                    _ => false,
                }
            };

            match should_do_payment_method_token {
                true => {
                    let tokenize_inner = payload.build_tokenize_request();
                    let mut tokenize_request = tonic::Request::new(tokenize_inner);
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
        } else {
            Ok(None)
        }
    }

    /// Fetch associated account details when enabled; return them separately from Get.
    async fn get_account_details(
        &self,
        connector: &ConnectorVariant,
        payload: &CompositePaymentMethodGetRequest,
        tokenize_response: Option<&grpc_api_types::payments::PaymentMethodServiceTokenizeResponse>,
        metadata: &tonic::metadata::MetadataMap,
        extensions: &tonic::Extensions,
    ) -> Result<Option<PaymentMethodServiceGetAccountDetailsResponse>, tonic::Status> {
        let should_do_get_account_details = match connector {
            ConnectorVariant::Payment(c) => ConnectorData::<
                domain_types::payment_method_data::DefaultPCIHolder,
            >::get_connector_by_name(c)
            .connector
            .should_do_get_account_details(),
            ConnectorVariant::Authenticator(c) => AuthenticatorConnectorData::<
                domain_types::payment_method_data::DefaultPCIHolder,
            >::get_connector_by_name(c)
            .connector
            .should_do_get_account_details(),
            _ => false,
        };

        match should_do_get_account_details {
            true => {
                let account_details = PaymentMethodServiceGetAccountDetailsRequest::foreign_from((
                    payload,
                    tokenize_response,
                ));
                let mut account_details_request = tonic::Request::new(account_details);
                *account_details_request.metadata_mut() = metadata.clone();
                *account_details_request.extensions_mut() = extensions.clone();

                Ok(Some(
                    self.payment_method_service
                        .get_account_details(account_details_request)
                        .await?
                        .into_inner(),
                ))
            }
            false => Ok(None),
        }
    }

    async fn process_recharge(
        &self,
        request: tonic::Request<CompositePaymentMethodRechargeRequest>,
    ) -> Result<tonic::Response<CompositePaymentMethodRechargeResponse>, tonic::Status> {
        let (metadata, extensions, payload) = request.into_parts();
        let connector = ConnectorVariant::Payment(
            connector_from_composite_authorize_metadata(&metadata).map_err(|err| *err)?,
        );
        let access_token_response = self
            .create_server_authentication_token(&connector, &payload, &metadata, &extensions)
            .await?;

        let inner = PaymentMethodServiceRechargeRequest::foreign_from((
            &payload,
            access_token_response.as_ref(),
        ));
        let mut inner_request = tonic::Request::new(inner);
        *inner_request.metadata_mut() = metadata;
        *inner_request.extensions_mut() = extensions;

        let recharge_response = self
            .payment_method_service
            .recharge(inner_request)
            .await?
            .into_inner();

        Ok(tonic::Response::new(
            CompositePaymentMethodRechargeResponse {
                access_token_response,
                recharge_response: Some(recharge_response),
            },
        ))
    }

    async fn process_create(
        &self,
        request: tonic::Request<CompositePaymentMethodCreateRequest>,
    ) -> Result<tonic::Response<CompositePaymentMethodCreateResponse>, tonic::Status> {
        let (metadata, extensions, payload) = request.into_parts();
        let connector = ConnectorVariant::Payment(
            connector_from_composite_authorize_metadata(&metadata).map_err(|err| *err)?,
        );
        let access_token_response = self
            .create_server_authentication_token(&connector, &payload, &metadata, &extensions)
            .await?;

        let inner = PaymentMethodServiceCreateRequest::foreign_from((
            &payload,
            access_token_response.as_ref(),
        ));
        let mut inner_request = tonic::Request::new(inner);
        *inner_request.metadata_mut() = metadata;
        *inner_request.extensions_mut() = extensions;

        let create_response = self
            .payment_method_service
            .create(inner_request)
            .await?
            .into_inner();

        Ok(tonic::Response::new(CompositePaymentMethodCreateResponse {
            access_token_response,
            create_response: Some(create_response),
        }))
    }

    async fn process_get(
        &self,
        request: tonic::Request<CompositePaymentMethodGetRequest>,
    ) -> Result<tonic::Response<CompositePaymentMethodGetResponse>, tonic::Status> {
        let (metadata, extensions, payload) = request.into_parts();
        let connector = connector_variant_from_composite_metadata(&metadata).map_err(|err| *err)?;
        let access_token_response = self
            .create_server_authentication_token(&connector, &payload, &metadata, &extensions)
            .await?;
        let tokenize_response = self
            .create_payment_method_token(&connector, &payload, &metadata, &extensions)
            .await?;

        let inner = PaymentMethodServiceGetRequest::foreign_from((
            &payload,
            access_token_response.as_ref(),
            tokenize_response.as_ref(),
        ));
        let mut inner_request = tonic::Request::new(inner);
        *inner_request.metadata_mut() = metadata.clone();
        *inner_request.extensions_mut() = extensions.clone();

        let get_response = self
            .payment_method_service
            .get(inner_request)
            .await?
            .into_inner();

        let get_account_details_response = if get_response.error.is_none() {
            match self
                .get_account_details(
                    &connector,
                    &payload,
                    tokenize_response.as_ref(),
                    &metadata,
                    &extensions,
                )
                .await
            {
                Ok(response) => response,
                Err(status) => {
                    // Avoid logging status messages that may contain connector payloads.
                    tracing::warn!(
                        status_code = ?status.code(),
                        "Optional account-details lookup failed; preserving Get response"
                    );
                    None
                }
            }
        } else {
            None
        };

        Ok(tonic::Response::new(CompositePaymentMethodGetResponse {
            access_token_response,
            get_response: Some(get_response),
            tokenize_response,
            get_account_details_response,
        }))
    }

    async fn process_eligibility(
        &self,
        request: tonic::Request<CompositePaymentMethodEligibilityRequest>,
    ) -> Result<tonic::Response<CompositePaymentMethodEligibilityResponse>, tonic::Status> {
        let (metadata, extensions, payload) = request.into_parts();
        let connector = connector_variant_from_composite_metadata(&metadata).map_err(|err| *err)?;
        let access_token_response = self
            .create_server_authentication_token(&connector, &payload, &metadata, &extensions)
            .await?;
        let tokenize_response = self
            .create_payment_method_token(&connector, &payload, &metadata, &extensions)
            .await?;

        let inner = PaymentMethodServiceEligibilityRequest::foreign_from((
            &payload,
            access_token_response.as_ref(),
            tokenize_response.as_ref(),
        ));
        let mut inner_request = tonic::Request::new(inner);
        *inner_request.metadata_mut() = metadata;
        *inner_request.extensions_mut() = extensions;

        let eligibility_response = self
            .payment_method_service
            .eligibility(inner_request)
            .await?
            .into_inner();

        Ok(tonic::Response::new(
            CompositePaymentMethodEligibilityResponse {
                access_token_response,
                eligibility_response: Some(eligibility_response),
                tokenize_response,
            },
        ))
    }
}

#[tonic::async_trait]
impl<PM, MA> CompositePaymentMethodService for PaymentMethods<PM, MA>
where
    PM: PaymentMethodService + Clone + Send + Sync + 'static,
    MA: MerchantAuthenticationService + Clone + Send + Sync + 'static,
{
    /// Create a payment method (e.g. provision a wallet). Bootstraps the
    /// connector session token when needed, then forwards to the underlying
    /// `PaymentMethodService.Create`.
    #[tracing::instrument(name = "composite_payment_methods_create", skip_all, fields(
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
    async fn create(
        &self,
        request: tonic::Request<CompositePaymentMethodCreateRequest>,
    ) -> Result<tonic::Response<CompositePaymentMethodCreateResponse>, tonic::Status> {
        crate::utils::composite_grpc_logging_wrapper(
            request,
            "CompositePaymentMethodService",
            common_utils::events::FlowName::CreatePaymentMethod,
            |request| async move { self.process_create(request).await },
        )
        .await
    }

    /// Look up a payment method (e.g. fetch wallet details). Same bootstrap +
    /// forward pattern.
    #[tracing::instrument(name = "composite_payment_methods_get", skip_all, fields(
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
        request: tonic::Request<CompositePaymentMethodGetRequest>,
    ) -> Result<tonic::Response<CompositePaymentMethodGetResponse>, tonic::Status> {
        Box::pin(crate::utils::composite_grpc_logging_wrapper(
            request,
            "CompositePaymentMethodService",
            common_utils::events::FlowName::GetPaymentMethod,
            |request| async move { Box::pin(self.process_get(request)).await },
        ))
        .await
    }

    /// Recharge a payment method (e.g. credit value to a wallet).
    #[tracing::instrument(name = "composite_payment_methods_recharge", skip_all, fields(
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
    async fn recharge(
        &self,
        request: tonic::Request<CompositePaymentMethodRechargeRequest>,
    ) -> Result<tonic::Response<CompositePaymentMethodRechargeResponse>, tonic::Status> {
        crate::utils::composite_grpc_logging_wrapper(
            request,
            "CompositePaymentMethodService",
            common_utils::events::FlowName::Recharge,
            |request| async move { self.process_recharge(request).await },
        )
        .await
    }

    /// Check payment method eligibility (e.g. gift-card/wallet status, performing the same
    /// connector call as `get`). Same bootstrap + forward pattern.
    #[tracing::instrument(name = "composite_payment_methods_eligibility", skip_all, fields(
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
    async fn eligibility(
        &self,
        request: tonic::Request<CompositePaymentMethodEligibilityRequest>,
    ) -> Result<tonic::Response<CompositePaymentMethodEligibilityResponse>, tonic::Status> {
        Box::pin(crate::utils::composite_grpc_logging_wrapper(
            request,
            "CompositePaymentMethodService",
            common_utils::events::FlowName::PaymentMethodEligibility,
            |request| async move { Box::pin(self.process_eligibility(request)).await },
        ))
        .await
    }
}
