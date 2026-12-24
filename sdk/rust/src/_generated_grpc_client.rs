// AUTO-GENERATED — do not edit by hand.
// Source: services.proto  |  Regenerate: make generate  (or: python3 scripts/generators/code/generate.py --lang grpc)

use std::{collections::HashMap, sync::Arc};

use grpc_api_types::payments::{
    // tonic-generated client stubs (one module per service)
    customer_service_client::CustomerServiceClient,
    dispute_service_client::DisputeServiceClient,
    event_service_client::EventServiceClient,
    fraud_and_risk_management_service_client::FraudAndRiskManagementServiceClient,
    merchant_authentication_service_client::MerchantAuthenticationServiceClient,
    payment_method_authentication_service_client::PaymentMethodAuthenticationServiceClient,
    payment_method_service_client::PaymentMethodServiceClient,
    payment_service_client::PaymentServiceClient,
    payout_service_client::PayoutServiceClient,
    recurring_payment_service_client::RecurringPaymentServiceClient,
    refund_service_client::RefundServiceClient,
    surcharge_service_client::SurchargeServiceClient,
    // request / response types (all unique types across all services)
    CustomerServiceCreateRequest,
    CustomerServiceCreateResponse,
    CustomerServiceGetRequest,
    CustomerServiceGetResponse,
    DisputeResponse,
    DisputeServiceAcceptRequest,
    DisputeServiceAcceptResponse,
    DisputeServiceDefendRequest,
    DisputeServiceDefendResponse,
    DisputeServiceGetRequest,
    DisputeServiceSubmitEvidenceRequest,
    DisputeServiceSubmitEvidenceResponse,
    EventServiceHandleRequest,
    EventServiceHandleResponse,
    EventServiceParseRequest,
    EventServiceParseResponse,
    FrmServicePostRiskCheckRequest,
    FrmServicePostRiskCheckResponse,
    FrmServicePreRiskCheckRequest,
    FrmServicePreRiskCheckResponse,
    MerchantAuthenticationServiceCreateClientAuthenticationTokenRequest,
    MerchantAuthenticationServiceCreateClientAuthenticationTokenResponse,
    MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest,
    MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse,
    MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenRequest,
    MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenResponse,
    NotifyConnectorRequest,
    NotifyConnectorResponse,
    PaymentMethodAuthenticationServiceAuthenticateRequest,
    PaymentMethodAuthenticationServiceAuthenticateResponse,
    PaymentMethodAuthenticationServicePostAuthenticateRequest,
    PaymentMethodAuthenticationServicePostAuthenticateResponse,
    PaymentMethodAuthenticationServicePreAuthenticateRequest,
    PaymentMethodAuthenticationServicePreAuthenticateResponse,
    PaymentMethodServiceCreateRequest,
    PaymentMethodServiceCreateResponse,
    PaymentMethodServiceEligibilityRequest,
    PaymentMethodServiceEligibilityResponse,
    PaymentMethodServiceGetAccountDetailsRequest,
    PaymentMethodServiceGetAccountDetailsResponse,
    PaymentMethodServiceGetRequest,
    PaymentMethodServiceGetResponse,
    PaymentMethodServiceRechargeRequest,
    PaymentMethodServiceRechargeResponse,
    PaymentMethodServiceRefreshRequest,
    PaymentMethodServiceRefreshResponse,
    PaymentMethodServiceTokenizeRequest,
    PaymentMethodServiceTokenizeResponse,
    PaymentServiceAuthorizeRequest,
    PaymentServiceAuthorizeResponse,
    PaymentServiceCaptureRequest,
    PaymentServiceCaptureResponse,
    PaymentServiceCreateOrderRequest,
    PaymentServiceCreateOrderResponse,
    PaymentServiceGetRequest,
    PaymentServiceGetResponse,
    PaymentServiceIncrementalAuthorizationRequest,
    PaymentServiceIncrementalAuthorizationResponse,
    PaymentServiceProxyAuthorizeRequest,
    PaymentServiceProxySetupRecurringRequest,
    PaymentServiceRefundRequest,
    PaymentServiceReverseRequest,
    PaymentServiceReverseResponse,
    PaymentServiceSetupRecurringRequest,
    PaymentServiceSetupRecurringResponse,
    PaymentServiceTokenAuthorizeRequest,
    PaymentServiceTokenSetupRecurringRequest,
    PaymentServiceVerifyRedirectResponseRequest,
    PaymentServiceVerifyRedirectResponseResponse,
    PaymentServiceVoidRequest,
    PaymentServiceVoidResponse,
    PayoutMethodEligibilityRequest,
    PayoutMethodEligibilityResponse,
    PayoutServiceCreateLinkRequest,
    PayoutServiceCreateLinkResponse,
    PayoutServiceCreateRecipientRequest,
    PayoutServiceCreateRecipientResponse,
    PayoutServiceCreateRequest,
    PayoutServiceCreateResponse,
    PayoutServiceEnrollDisburseAccountRequest,
    PayoutServiceEnrollDisburseAccountResponse,
    PayoutServiceGetRequest,
    PayoutServiceGetResponse,
    PayoutServiceStageRequest,
    PayoutServiceStageResponse,
    PayoutServiceTransferRequest,
    PayoutServiceTransferResponse,
    PayoutServiceVoidRequest,
    PayoutServiceVoidResponse,
    RecurringPaymentServiceChargeRequest,
    RecurringPaymentServiceChargeResponse,
    RecurringPaymentServiceGetRequest,
    RecurringPaymentServiceGetResponse,
    RecurringPaymentServiceRevokeRequest,
    RecurringPaymentServiceRevokeResponse,
    RefundResponse,
    RefundServiceGetRequest,
    RefundServiceVoidPostRefundRequest,
    SurchargeServiceCalculateRequest,
    SurchargeServiceCalculateResponse,
    SurchargeServiceSurchargeRefundCompleteRequest,
    SurchargeServiceSurchargeRefundCompleteResponse,
    SurchargeServiceSurchargeRefundInitRequest,
    SurchargeServiceSurchargeRefundInitResponse,
};
use tonic::{
    metadata::{MetadataKey, MetadataValue},
    transport::Channel,
    Request, Status,
};

use crate::grpc_config::GrpcConfig;

// ── Internal macro ────────────────────────────────────────────────────────────
//
// Generates a typed sub-client struct for one gRPC service.
// Each method:
//   - creates a fresh tonic stub (Channel is Arc-backed so clone is O(1))
//   - injects all auth headers from the shared header map
//   - returns the unwrapped inner response on success
macro_rules! impl_grpc_client {
    ($name:ident, $stub:ident, $( ($method:ident, $stub_method:ident, $req:ty, $res:ty) ),+ $(,)?) => {
        pub struct $name {
            channel: Channel,
            headers: Arc<HashMap<String, String>>,
        }

        impl $name {
            fn new(channel: Channel, headers: Arc<HashMap<String, String>>) -> Self {
                Self { channel, headers }
            }

            fn inject_headers<T>(&self, payload: T) -> Request<T> {
                let mut req = Request::new(payload);
                for (k, v) in self.headers.as_ref() {
                    if let (Ok(key), Ok(val)) = (
                        MetadataKey::from_bytes(k.as_bytes()),
                        MetadataValue::try_from(v.as_str()),
                    ) {
                        req.metadata_mut().insert(key, val);
                    }
                }
                req
            }

            $(
                pub async fn $method(&self, request: $req) -> Result<$res, Status> {
                    $stub::new(self.channel.clone())
                        .$stub_method(self.inject_headers(request))
                        .await
                        .map(|r| r.into_inner())
                }
            )+
        }
    };
}

// ── Sub-clients (one per proto service) ──────────────────────────────────────

// CustomerService
impl_grpc_client!(
    GrpcCustomerClient,
    CustomerServiceClient,
    (
        customer_create,
        create,
        CustomerServiceCreateRequest,
        CustomerServiceCreateResponse
    ),
    (
        customer_get,
        get,
        CustomerServiceGetRequest,
        CustomerServiceGetResponse
    ),
);

// DisputeService
impl_grpc_client!(
    GrpcDisputeClient,
    DisputeServiceClient,
    (
        submit_evidence,
        submit_evidence,
        DisputeServiceSubmitEvidenceRequest,
        DisputeServiceSubmitEvidenceResponse
    ),
    (dispute_get, get, DisputeServiceGetRequest, DisputeResponse),
    (
        defend,
        defend,
        DisputeServiceDefendRequest,
        DisputeServiceDefendResponse
    ),
    (
        accept,
        accept,
        DisputeServiceAcceptRequest,
        DisputeServiceAcceptResponse
    ),
);

// EventService
impl_grpc_client!(
    GrpcEventClient,
    EventServiceClient,
    (
        parse_event,
        parse_event,
        EventServiceParseRequest,
        EventServiceParseResponse
    ),
    (
        handle_event,
        handle_event,
        EventServiceHandleRequest,
        EventServiceHandleResponse
    ),
    (
        notify_connector,
        notify_connector,
        NotifyConnectorRequest,
        NotifyConnectorResponse
    ),
);

// FraudAndRiskManagementService
impl_grpc_client!(
    GrpcFraudAndRiskManagementClient,
    FraudAndRiskManagementServiceClient,
    (
        pre_risk_check,
        pre_risk_check,
        FrmServicePreRiskCheckRequest,
        FrmServicePreRiskCheckResponse
    ),
    (
        post_risk_check,
        post_risk_check,
        FrmServicePostRiskCheckRequest,
        FrmServicePostRiskCheckResponse
    ),
);

// MerchantAuthenticationService
impl_grpc_client!(
    GrpcMerchantAuthenticationClient,
    MerchantAuthenticationServiceClient,
    (
        create_server_authentication_token,
        create_server_authentication_token,
        MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest,
        MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse
    ),
    (
        create_server_session_authentication_token,
        create_server_session_authentication_token,
        MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenRequest,
        MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenResponse
    ),
    (
        create_client_authentication_token,
        create_client_authentication_token,
        MerchantAuthenticationServiceCreateClientAuthenticationTokenRequest,
        MerchantAuthenticationServiceCreateClientAuthenticationTokenResponse
    ),
);

// PaymentMethodAuthenticationService
impl_grpc_client!(
    GrpcPaymentMethodAuthenticationClient,
    PaymentMethodAuthenticationServiceClient,
    (
        pre_authenticate,
        pre_authenticate,
        PaymentMethodAuthenticationServicePreAuthenticateRequest,
        PaymentMethodAuthenticationServicePreAuthenticateResponse
    ),
    (
        authenticate,
        authenticate,
        PaymentMethodAuthenticationServiceAuthenticateRequest,
        PaymentMethodAuthenticationServiceAuthenticateResponse
    ),
    (
        post_authenticate,
        post_authenticate,
        PaymentMethodAuthenticationServicePostAuthenticateRequest,
        PaymentMethodAuthenticationServicePostAuthenticateResponse
    ),
);

// PaymentMethodService
impl_grpc_client!(
    GrpcPaymentMethodClient,
    PaymentMethodServiceClient,
    (
        tokenize,
        tokenize,
        PaymentMethodServiceTokenizeRequest,
        PaymentMethodServiceTokenizeResponse
    ),
    (
        create,
        create,
        PaymentMethodServiceCreateRequest,
        PaymentMethodServiceCreateResponse
    ),
    (
        payment_method_get,
        get,
        PaymentMethodServiceGetRequest,
        PaymentMethodServiceGetResponse
    ),
    (
        get_account_details,
        get_account_details,
        PaymentMethodServiceGetAccountDetailsRequest,
        PaymentMethodServiceGetAccountDetailsResponse
    ),
    (
        refresh,
        refresh,
        PaymentMethodServiceRefreshRequest,
        PaymentMethodServiceRefreshResponse
    ),
    (
        recharge,
        recharge,
        PaymentMethodServiceRechargeRequest,
        PaymentMethodServiceRechargeResponse
    ),
    (
        eligibility,
        eligibility,
        PaymentMethodServiceEligibilityRequest,
        PaymentMethodServiceEligibilityResponse
    ),
);

// PaymentService
impl_grpc_client!(
    GrpcPaymentClient,
    PaymentServiceClient,
    (
        authorize,
        authorize,
        PaymentServiceAuthorizeRequest,
        PaymentServiceAuthorizeResponse
    ),
    (
        get,
        get,
        PaymentServiceGetRequest,
        PaymentServiceGetResponse
    ),
    (
        void,
        void,
        PaymentServiceVoidRequest,
        PaymentServiceVoidResponse
    ),
    (
        reverse,
        reverse,
        PaymentServiceReverseRequest,
        PaymentServiceReverseResponse
    ),
    (
        capture,
        capture,
        PaymentServiceCaptureRequest,
        PaymentServiceCaptureResponse
    ),
    (
        create_order,
        create_order,
        PaymentServiceCreateOrderRequest,
        PaymentServiceCreateOrderResponse
    ),
    (refund, refund, PaymentServiceRefundRequest, RefundResponse),
    (
        incremental_authorization,
        incremental_authorization,
        PaymentServiceIncrementalAuthorizationRequest,
        PaymentServiceIncrementalAuthorizationResponse
    ),
    (
        verify_redirect_response,
        verify_redirect_response,
        PaymentServiceVerifyRedirectResponseRequest,
        PaymentServiceVerifyRedirectResponseResponse
    ),
    (
        setup_recurring,
        setup_recurring,
        PaymentServiceSetupRecurringRequest,
        PaymentServiceSetupRecurringResponse
    ),
    (
        token_authorize,
        token_authorize,
        PaymentServiceTokenAuthorizeRequest,
        PaymentServiceAuthorizeResponse
    ),
    (
        token_setup_recurring,
        token_setup_recurring,
        PaymentServiceTokenSetupRecurringRequest,
        PaymentServiceSetupRecurringResponse
    ),
    (
        proxy_authorize,
        proxy_authorize,
        PaymentServiceProxyAuthorizeRequest,
        PaymentServiceAuthorizeResponse
    ),
    (
        proxy_setup_recurring,
        proxy_setup_recurring,
        PaymentServiceProxySetupRecurringRequest,
        PaymentServiceSetupRecurringResponse
    ),
);

// PayoutService
impl_grpc_client!(
    GrpcPayoutClient,
    PayoutServiceClient,
    (
        payout_create,
        create,
        PayoutServiceCreateRequest,
        PayoutServiceCreateResponse
    ),
    (
        transfer,
        transfer,
        PayoutServiceTransferRequest,
        PayoutServiceTransferResponse
    ),
    (
        payout_get,
        get,
        PayoutServiceGetRequest,
        PayoutServiceGetResponse
    ),
    (
        payout_void,
        void,
        PayoutServiceVoidRequest,
        PayoutServiceVoidResponse
    ),
    (
        stage,
        stage,
        PayoutServiceStageRequest,
        PayoutServiceStageResponse
    ),
    (
        create_link,
        create_link,
        PayoutServiceCreateLinkRequest,
        PayoutServiceCreateLinkResponse
    ),
    (
        create_recipient,
        create_recipient,
        PayoutServiceCreateRecipientRequest,
        PayoutServiceCreateRecipientResponse
    ),
    (
        enroll_disburse_account,
        enroll_disburse_account,
        PayoutServiceEnrollDisburseAccountRequest,
        PayoutServiceEnrollDisburseAccountResponse
    ),
    (
        payout_eligibility,
        eligibility,
        PayoutMethodEligibilityRequest,
        PayoutMethodEligibilityResponse
    ),
);

// RecurringPaymentService
impl_grpc_client!(
    GrpcRecurringPaymentClient,
    RecurringPaymentServiceClient,
    (
        charge,
        charge,
        RecurringPaymentServiceChargeRequest,
        RecurringPaymentServiceChargeResponse
    ),
    (
        revoke,
        revoke,
        RecurringPaymentServiceRevokeRequest,
        RecurringPaymentServiceRevokeResponse
    ),
    (
        recurring_get,
        get,
        RecurringPaymentServiceGetRequest,
        RecurringPaymentServiceGetResponse
    ),
);

// RefundService
impl_grpc_client!(
    GrpcRefundClient,
    RefundServiceClient,
    (refund_get, get, RefundServiceGetRequest, RefundResponse),
    (
        void_post_refund,
        void_post_refund,
        RefundServiceVoidPostRefundRequest,
        RefundResponse
    ),
);

// SurchargeService
impl_grpc_client!(
    GrpcSurchargeClient,
    SurchargeServiceClient,
    (
        calculate,
        calculate,
        SurchargeServiceCalculateRequest,
        SurchargeServiceCalculateResponse
    ),
    (
        surcharge_refund_init,
        surcharge_refund_init,
        SurchargeServiceSurchargeRefundInitRequest,
        SurchargeServiceSurchargeRefundInitResponse
    ),
    (
        surcharge_refund_complete,
        surcharge_refund_complete,
        SurchargeServiceSurchargeRefundCompleteRequest,
        SurchargeServiceSurchargeRefundCompleteResponse
    ),
);

// ── GrpcClient ────────────────────────────────────────────────────────────────

/// Top-level gRPC client for the connector-service.
///
/// All sub-clients share a single underlying connection pool ([`Channel`]).
/// Auth headers from [`GrpcConfig`] are injected automatically on every call.
///
/// # Example
/// ```rust,no_run
/// # use hyperswitch_payments_client::{GrpcClient, GrpcConfig, build_connector_config, ConnectorSpecificConfig};
/// # #[tokio::main] async fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let client = GrpcClient::new(GrpcConfig {
///     endpoint: "http://localhost:8000".into(),
///     connector: "stripe".into(),
///     connector_config: build_connector_config("Stripe", ConnectorSpecificConfig::new("sk_test_...")),
/// }).await?;
///
/// let _ = client.customer.customer_create(Default::default()).await;
/// let _ = client.dispute.submit_evidence(Default::default()).await;
/// let _ = client.event.parse_event(Default::default()).await;
/// let _ = client.fraud_and_risk_management.pre_risk_check(Default::default()).await;
/// # Ok(()) }
/// ```
pub struct GrpcClient {
    pub customer: GrpcCustomerClient,
    pub dispute: GrpcDisputeClient,
    pub event: GrpcEventClient,
    pub fraud_and_risk_management: GrpcFraudAndRiskManagementClient,
    pub merchant_authentication: GrpcMerchantAuthenticationClient,
    pub payment_method_authentication: GrpcPaymentMethodAuthenticationClient,
    pub payment_method: GrpcPaymentMethodClient,
    pub payment: GrpcPaymentClient,
    pub payout: GrpcPayoutClient,
    pub recurring_payment: GrpcRecurringPaymentClient,
    pub refund: GrpcRefundClient,
    pub surcharge: GrpcSurchargeClient,
}

impl GrpcClient {
    /// Connect to the server eagerly — fails fast if the endpoint is unreachable.
    ///
    /// # Errors
    /// Returns [`tonic::transport::Error`] if the URI is invalid or the TCP
    /// connection cannot be established.
    pub async fn new(config: GrpcConfig) -> Result<Self, tonic::transport::Error> {
        let endpoint = config.endpoint.clone();
        let headers = Arc::new(config.into_headers());

        let channel = Channel::from_shared(endpoint)
            .expect("invalid endpoint URI")
            .connect()
            .await?;

        Ok(Self {
            customer: GrpcCustomerClient::new(channel.clone(), Arc::clone(&headers)),
            dispute: GrpcDisputeClient::new(channel.clone(), Arc::clone(&headers)),
            event: GrpcEventClient::new(channel.clone(), Arc::clone(&headers)),
            fraud_and_risk_management: GrpcFraudAndRiskManagementClient::new(
                channel.clone(),
                Arc::clone(&headers),
            ),
            merchant_authentication: GrpcMerchantAuthenticationClient::new(
                channel.clone(),
                Arc::clone(&headers),
            ),
            payment_method_authentication: GrpcPaymentMethodAuthenticationClient::new(
                channel.clone(),
                Arc::clone(&headers),
            ),
            payment_method: GrpcPaymentMethodClient::new(channel.clone(), Arc::clone(&headers)),
            payment: GrpcPaymentClient::new(channel.clone(), Arc::clone(&headers)),
            payout: GrpcPayoutClient::new(channel.clone(), Arc::clone(&headers)),
            recurring_payment: GrpcRecurringPaymentClient::new(
                channel.clone(),
                Arc::clone(&headers),
            ),
            refund: GrpcRefundClient::new(channel.clone(), Arc::clone(&headers)),
            surcharge: GrpcSurchargeClient::new(channel.clone(), Arc::clone(&headers)),
        })
    }
}
