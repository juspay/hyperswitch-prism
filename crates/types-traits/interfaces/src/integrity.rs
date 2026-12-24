//! Integrity checking framework for payment flows
//!
//! This module provides a comprehensive integrity checking system for payment operations.
//! It ensures that request and response data remain consistent across connector interactions
//! by comparing critical fields like amounts, currencies, and transaction identifiers.
use common_utils::{errors::IntegrityCheckError, types::MinorUnit};
use domain_types::connector_types::GetPaymentMethodAccountDetailsData;
use domain_types::router_request_types::ClientAuthenticationTokenIntegrityObject;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
// Domain type imports
use domain_types::connector_types::{
    AcceptDisputeData, ClientAuthenticationTokenRequestData, ConnectorCustomerData,
    CreatePaymentMethodData, DisputeDefendData, DisputeSyncData, GetPaymentMethodData,
    IntegritySpecifications, MandateRevokeRequestData, MandateSyncRequestData,
    PaymentCreateOrderData, PaymentMethodEligibilityData, PaymentMethodTokenizationData,
    PaymentVoidData, PaymentsAuthenticateData, PaymentsAuthorizeData,
    PaymentsCancelPostCaptureData, PaymentsCaptureData, PaymentsIncrementalAuthorizationData,
    PaymentsPostAuthenticateData, PaymentsPreAuthenticateData, PaymentsSyncData,
    RechargeRequestData, RefreshPaymentMethodData, RefundSyncData, RefundVoidPostRefundData,
    RefundsData, RepeatPaymentData, ServerAuthenticationTokenRequestData,
    ServerSessionAuthenticationTokenRequestData, SetupMandateRequestData, SubmitEvidenceData,
};
use domain_types::frm::frm_types::{
    FrmChargebackReceivedRequest, FrmPaymentOutcomeRequest, FrmRefundProcessedRequest,
    PostRiskCheckRequest, PreRiskCheckRequest,
};
use domain_types::payouts::payouts_types::{
    PayoutCreateLinkRequest, PayoutCreateRecipientRequest, PayoutCreateRequest,
    PayoutEligibilityRequest, PayoutEnrollDisburseAccountRequest, PayoutGetRequest,
    PayoutStageRequest, PayoutTransferRequest, PayoutVoidRequest,
};
use domain_types::router_request_types::VerifyWebhookSourceRequestData;
use domain_types::surcharge::surcharge_types::{
    SurchargeCalculateIntegrityObject, SurchargeCalculateRequest,
    SurchargePaymentSucceededIntegrityObject, SurchargePaymentSucceededRequest,
    SurchargeRefundCompleteIntegrityObject, SurchargeRefundCompleteRequest,
    SurchargeRefundInitIntegrityObject, SurchargeRefundInitRequest,
    SurchargeRefundSucceededIntegrityObject, SurchargeRefundSucceededRequest,
};
use domain_types::{
    payment_method_data::PaymentMethodDataTypes,
    payouts::router_request_types::{
        PayoutCreateIntegrityObject, PayoutCreateLinkIntegrityObject,
        PayoutCreateRecipientIntegrityObject, PayoutEligibilityIntegrityObject,
        PayoutEnrollDisburseAccountIntegrityObject, PayoutGetIntegrityObject,
        PayoutStageIntegrityObject, PayoutTransferIntegrityObject, PayoutVoidIntegrityObject,
    },
    router_request_types::{
        AcceptDisputeIntegrityObject, AccessTokenIntegrityObject, AuthenticateIntegrityObject,
        AuthoriseIntegrityObject, CaptureIntegrityObject, CreateConnectorCustomerIntegrityObject,
        CreateOrderIntegrityObject, CreatePaymentMethodIntegrityObject,
        DefendDisputeIntegrityObject, DisputeSyncIntegrityObject,
        FrmChargebackReceivedIntegrityObject, FrmPaymentOutcomeIntegrityObject,
        FrmRefundProcessedIntegrityObject, GetPaymentMethodIntegrityObject,
        IncrementalAuthorizationIntegrityObject, MandateRevokeIntegrityObject,
        MandateSyncIntegrityObject, PaymentMethodEligibilityIntegrityObject,
        PaymentMethodTokenIntegrityObject, PaymentSynIntegrityObject, PaymentVoidIntegrityObject,
        PaymentVoidPostCaptureIntegrityObject, PostAuthenticateIntegrityObject,
        PostRiskCheckIntegrityObject, PreAuthenticateIntegrityObject, PreRiskCheckIntegrityObject,
        RechargeIntegrityObject, RefreshPaymentMethodIntegrityObject, RefundIntegrityObject,
        RefundSyncIntegrityObject, RepeatPaymentIntegrityObject, SessionTokenIntegrityObject,
        SetupMandateIntegrityObject, SubmitEvidenceIntegrityObject,
        VerifyWebhookSourceIntegrityObject,
    },
};

// ========================================================================
// AMOUNT TOLERANCE
// ========================================================================

/// How far the connector-reported amount may drift from the requested amount before the
/// integrity check flags it. The default (both `false`) requires an exact match.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AmountTolerance {
    /// Accept a connector-reported amount higher than the requested amount (overcapture).
    pub allow_higher_amount: bool,
    /// Accept a connector-reported amount lower than the requested amount (partial authorization).
    pub allow_lower_amount: bool,
}

impl AmountTolerance {
    /// Exact match required in both directions.
    pub const fn exact() -> Self {
        Self {
            allow_higher_amount: false,
            allow_lower_amount: false,
        }
    }

    /// `integrity_specifications.allow_amount_mismatch = Some(true)` accepts any amount. Otherwise a higher amount is
    /// accepted only when `allow_higher_amount` is `Some(true)` and a lower amount only when
    /// `allow_lower_amount` is `Some(true)`; a flag the flow doesn't collect is passed as `None`.
    pub fn new(
        integrity_specifications: Option<IntegritySpecifications>,
        allow_higher_amount: Option<bool>,
        allow_lower_amount: Option<bool>,
    ) -> Self {
        let allow_amount_mismatch =
            integrity_specifications.and_then(|spec| spec.allow_amount_mismatch);
        if allow_amount_mismatch == Some(true) {
            return Self {
                allow_higher_amount: true,
                allow_lower_amount: true,
            };
        }
        Self {
            allow_higher_amount: allow_higher_amount.unwrap_or(false),
            allow_lower_amount: allow_lower_amount.unwrap_or(false),
        }
    }

    /// Records a mismatch in `mismatched_fields` unless this tolerance permits it.
    fn check_amount(
        self,
        field: &str,
        requested: MinorUnit,
        reported: MinorUnit,
        mismatched_fields: &mut Vec<String>,
    ) {
        let permitted = (reported > requested && self.allow_higher_amount)
            || (reported < requested && self.allow_lower_amount);
        if requested != reported && !permitted {
            mismatched_fields.push(format_mismatch(
                field,
                &requested.to_string(),
                &reported.to_string(),
            ));
        }
    }
}

// ========================================================================
// CORE TRAITS
// ========================================================================

/// Trait for integrity objects that can perform field-by-field comparison
pub trait FlowIntegrity {
    /// The integrity object type for this flow
    type IntegrityObject;

    /// Compare request and response integrity objects
    ///
    /// # Arguments
    /// * `req_integrity_object` - Integrity object derived from the request
    /// * `res_integrity_object` - Integrity object derived from the response
    /// * `connector_transaction_id` - Optional transaction ID for error context
    /// * `tolerance` - Which amount differences to accept; `AmountTolerance::exact()` accepts none
    ///
    /// # Returns
    /// * `Ok(())` if all fields match (amounts within `tolerance`)
    /// * `Err(IntegrityCheckError)` if there are mismatches
    fn compare(
        req_integrity_object: Self::IntegrityObject,
        res_integrity_object: Self::IntegrityObject,
        connector_transaction_id: Option<String>,
        tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError>;
}

/// Trait for data types that can provide integrity objects
pub trait GetIntegrityObject<T: FlowIntegrity> {
    /// Extract integrity object from response data
    fn get_response_integrity_object(&self) -> Option<T::IntegrityObject>;

    /// Generate integrity object from request data
    fn get_request_integrity_object(&self) -> T::IntegrityObject;

    /// Amount tolerance the integrity check applies for this request.
    /// Defaults to an exact match.
    fn amount_tolerance(&self) -> AmountTolerance {
        AmountTolerance::exact()
    }
}

/// Trait for data types that can perform integrity checks
pub trait CheckIntegrity<Request, T> {
    /// Perform integrity check between request and response
    ///
    /// # Arguments
    /// * `request` - The request object containing integrity data
    /// * `connector_transaction_id` - Optional transaction ID for error context
    ///
    /// # Returns
    /// * `Ok(())` if integrity check passes or no response integrity object exists
    /// * `Err(IntegrityCheckError)` if integrity check fails
    fn check_integrity(
        &self,
        request: &Request,
        connector_transaction_id: Option<String>,
    ) -> Result<(), IntegrityCheckError>;
}

// ========================================================================
// CHECK INTEGRITY IMPLEMENTATIONS
// ========================================================================

/// Generic implementation of CheckIntegrity that works for all payment flow types.
/// This implementation:
/// 1. Checks if response has an integrity object
/// 2. If yes, compares it with request integrity object
/// 3. If no, passes the check (no integrity validation needed)
macro_rules! impl_check_integrity {
    ($data_type:ident <$generic:ident>) => {
        impl<T, Request, $generic> CheckIntegrity<Request, T> for $data_type<$generic>
        where
            T: FlowIntegrity,
            Request: GetIntegrityObject<T>,
            $generic: PaymentMethodDataTypes,
        {
            fn check_integrity(
                &self,
                request: &Request,
                connector_transaction_id: Option<String>,
            ) -> Result<(), IntegrityCheckError> {
                match request.get_response_integrity_object() {
                    Some(res_integrity_object) => {
                        let req_integrity_object = request.get_request_integrity_object();
                        T::compare(
                            req_integrity_object,
                            res_integrity_object,
                            connector_transaction_id,
                            request.amount_tolerance(),
                        )
                    }
                    None => Ok(()),
                }
            }
        }
    };
    ($data_type:ty) => {
        impl<T, Request> CheckIntegrity<Request, T> for $data_type
        where
            T: FlowIntegrity,
            Request: GetIntegrityObject<T>,
        {
            fn check_integrity(
                &self,
                request: &Request,
                connector_transaction_id: Option<String>,
            ) -> Result<(), IntegrityCheckError> {
                match request.get_response_integrity_object() {
                    Some(res_integrity_object) => {
                        let req_integrity_object = request.get_request_integrity_object();
                        T::compare(
                            req_integrity_object,
                            res_integrity_object,
                            connector_transaction_id,
                            request.amount_tolerance(),
                        )
                    }
                    None => Ok(()),
                }
            }
        }
    };
}

// Apply the macro to all payment flow data types
impl_check_integrity!(PaymentsAuthorizeData<S>);
impl_check_integrity!(PaymentCreateOrderData);
impl_check_integrity!(SetupMandateRequestData<S>);
impl_check_integrity!(PaymentsSyncData);
impl_check_integrity!(PaymentVoidData);
impl_check_integrity!(PaymentsCancelPostCaptureData);
impl_check_integrity!(RefundsData);
impl_check_integrity!(PaymentsCaptureData);
impl_check_integrity!(AcceptDisputeData);
impl_check_integrity!(DisputeDefendData);
impl_check_integrity!(RefundSyncData);
impl_check_integrity!(RefundVoidPostRefundData);
impl_check_integrity!(ServerSessionAuthenticationTokenRequestData);
impl_check_integrity!(ServerAuthenticationTokenRequestData);
impl_check_integrity!(PaymentMethodTokenizationData<S>);
impl_check_integrity!(SubmitEvidenceData);
impl_check_integrity!(RepeatPaymentData<S>);
impl_check_integrity!(PaymentsAuthenticateData<S>);
impl_check_integrity!(PaymentsPostAuthenticateData<S>);
impl_check_integrity!(PaymentsPreAuthenticateData<S>);
impl_check_integrity!(ConnectorCustomerData);
impl_check_integrity!(ClientAuthenticationTokenRequestData);
impl_check_integrity!(PaymentsIncrementalAuthorizationData);
impl_check_integrity!(MandateRevokeRequestData);
impl_check_integrity!(VerifyWebhookSourceRequestData);
impl_check_integrity!(PayoutCreateRequest<S>);
impl_check_integrity!(PayoutTransferRequest<S>);
impl_check_integrity!(PayoutStageRequest<S>);
impl_check_integrity!(PayoutCreateLinkRequest<S>);
impl_check_integrity!(PayoutCreateRecipientRequest<S>);
impl_check_integrity!(PayoutEnrollDisburseAccountRequest<S>);
impl_check_integrity!(PayoutGetRequest);
impl_check_integrity!(PayoutVoidRequest);
impl_check_integrity!(PayoutEligibilityRequest<S>);
impl_check_integrity!(SurchargeCalculateRequest);
impl_check_integrity!(SurchargeRefundInitRequest);
impl_check_integrity!(SurchargeRefundCompleteRequest);
impl_check_integrity!(SurchargePaymentSucceededRequest);
impl_check_integrity!(SurchargeRefundSucceededRequest);
impl_check_integrity!(RechargeRequestData);
impl_check_integrity!(CreatePaymentMethodData);
impl_check_integrity!(GetPaymentMethodData);
impl_check_integrity!(GetPaymentMethodAccountDetailsData);
impl_check_integrity!(RefreshPaymentMethodData<S>);
impl_check_integrity!(PreRiskCheckRequest);
impl_check_integrity!(PostRiskCheckRequest);
impl_check_integrity!(FrmPaymentOutcomeRequest);
impl_check_integrity!(FrmRefundProcessedRequest);
impl_check_integrity!(FrmChargebackReceivedRequest);
impl_check_integrity!(PaymentMethodEligibilityData);
impl_check_integrity!(MandateSyncRequestData);
impl_check_integrity!(DisputeSyncData);

// ========================================================================
// GET INTEGRITY OBJECT IMPLEMENTATIONS
// ========================================================================

impl<T: PaymentMethodDataTypes> GetIntegrityObject<AuthoriseIntegrityObject>
    for PaymentsAuthorizeData<T>
{
    fn get_response_integrity_object(&self) -> Option<AuthoriseIntegrityObject> {
        self.integrity_object.clone()
    }

    fn get_request_integrity_object(&self) -> AuthoriseIntegrityObject {
        AuthoriseIntegrityObject {
            amount: self.money.amount(),
            currency: self.money.currency(),
        }
    }

    fn amount_tolerance(&self) -> AmountTolerance {
        // Overcapture is a capture-time concept, so it is not considered at authorization.
        AmountTolerance::new(
            self.integrity_specifications,
            None,
            self.enable_partial_authorization,
        )
    }
}

impl GetIntegrityObject<CreateOrderIntegrityObject> for PaymentCreateOrderData {
    fn get_response_integrity_object(&self) -> Option<CreateOrderIntegrityObject> {
        self.integrity_object.clone()
    }

    fn get_request_integrity_object(&self) -> CreateOrderIntegrityObject {
        CreateOrderIntegrityObject {
            amount: self.money.amount(),
            currency: self.currency,
        }
    }
}

impl<T: PaymentMethodDataTypes> GetIntegrityObject<SetupMandateIntegrityObject>
    for SetupMandateRequestData<T>
{
    fn get_response_integrity_object(&self) -> Option<SetupMandateIntegrityObject> {
        self.integrity_object.clone()
    }

    fn get_request_integrity_object(&self) -> SetupMandateIntegrityObject {
        SetupMandateIntegrityObject {
            amount: self.money.as_ref().map(|amount| amount.amount()),
            currency: self.currency,
        }
    }
}

impl GetIntegrityObject<PaymentSynIntegrityObject> for PaymentsSyncData {
    fn get_response_integrity_object(&self) -> Option<PaymentSynIntegrityObject> {
        self.integrity_object.clone()
    }

    fn get_request_integrity_object(&self) -> PaymentSynIntegrityObject {
        PaymentSynIntegrityObject {
            amount: self.money.amount(),
            currency: self.money.currency(),
        }
    }

    fn amount_tolerance(&self) -> AmountTolerance {
        AmountTolerance::new(
            self.integrity_specifications,
            self.is_overcapture_enabled,
            self.enable_partial_authorization,
        )
    }
}

impl GetIntegrityObject<PaymentVoidIntegrityObject> for PaymentVoidData {
    fn get_response_integrity_object(&self) -> Option<PaymentVoidIntegrityObject> {
        self.integrity_object.clone()
    }

    fn get_request_integrity_object(&self) -> PaymentVoidIntegrityObject {
        PaymentVoidIntegrityObject {
            connector_transaction_id: self.connector_transaction_id.clone(),
        }
    }
}

impl GetIntegrityObject<PaymentVoidPostCaptureIntegrityObject> for PaymentsCancelPostCaptureData {
    fn get_response_integrity_object(&self) -> Option<PaymentVoidPostCaptureIntegrityObject> {
        self.integrity_object.clone()
    }

    fn get_request_integrity_object(&self) -> PaymentVoidPostCaptureIntegrityObject {
        PaymentVoidPostCaptureIntegrityObject {
            connector_transaction_id: self.connector_transaction_id.clone(),
        }
    }
}

impl GetIntegrityObject<RefundIntegrityObject> for RefundsData {
    fn get_response_integrity_object(&self) -> Option<RefundIntegrityObject> {
        self.integrity_object.clone()
    }

    fn get_request_integrity_object(&self) -> RefundIntegrityObject {
        RefundIntegrityObject {
            refund_amount: self.refund_money.amount(),
            currency: self.refund_money.currency(),
        }
    }
}

impl GetIntegrityObject<CaptureIntegrityObject> for PaymentsCaptureData {
    fn get_response_integrity_object(&self) -> Option<CaptureIntegrityObject> {
        self.integrity_object.clone()
    }

    fn get_request_integrity_object(&self) -> CaptureIntegrityObject {
        CaptureIntegrityObject {
            amount_to_capture: self.capture_money.amount(),
            currency: self.capture_money.currency(),
        }
    }

    fn amount_tolerance(&self) -> AmountTolerance {
        // Partial authorization is accepted only at authorization time.
        AmountTolerance::new(
            self.integrity_specifications,
            self.is_overcapture_enabled,
            None,
        )
    }
}

impl GetIntegrityObject<AcceptDisputeIntegrityObject> for AcceptDisputeData {
    fn get_response_integrity_object(&self) -> Option<AcceptDisputeIntegrityObject> {
        self.integrity_object.clone()
    }

    fn get_request_integrity_object(&self) -> AcceptDisputeIntegrityObject {
        AcceptDisputeIntegrityObject {
            connector_dispute_id: self.connector_dispute_id.clone(),
        }
    }
}

impl GetIntegrityObject<DefendDisputeIntegrityObject> for DisputeDefendData {
    fn get_response_integrity_object(&self) -> Option<DefendDisputeIntegrityObject> {
        self.integrity_object.clone()
    }

    fn get_request_integrity_object(&self) -> DefendDisputeIntegrityObject {
        DefendDisputeIntegrityObject {
            connector_dispute_id: self.connector_dispute_id.clone(),
            defense_reason_code: self.defense_reason_code.clone(),
        }
    }
}

impl GetIntegrityObject<RefundSyncIntegrityObject> for RefundSyncData {
    fn get_response_integrity_object(&self) -> Option<RefundSyncIntegrityObject> {
        self.integrity_object.clone()
    }

    fn get_request_integrity_object(&self) -> RefundSyncIntegrityObject {
        RefundSyncIntegrityObject {
            connector_transaction_id: self.connector_transaction_id.clone(),
            connector_refund_id: self.connector_refund_id.clone(),
        }
    }
}

impl GetIntegrityObject<RefundSyncIntegrityObject> for RefundVoidPostRefundData {
    fn get_response_integrity_object(&self) -> Option<RefundSyncIntegrityObject> {
        self.integrity_object.clone()
    }

    fn get_request_integrity_object(&self) -> RefundSyncIntegrityObject {
        RefundSyncIntegrityObject {
            connector_transaction_id: String::new(),
            connector_refund_id: self.connector_refund_id.clone(),
        }
    }
}

impl GetIntegrityObject<SubmitEvidenceIntegrityObject> for SubmitEvidenceData {
    fn get_response_integrity_object(&self) -> Option<SubmitEvidenceIntegrityObject> {
        self.integrity_object.clone()
    }

    fn get_request_integrity_object(&self) -> SubmitEvidenceIntegrityObject {
        SubmitEvidenceIntegrityObject {
            connector_dispute_id: self.connector_dispute_id.clone(),
        }
    }
}

impl<T: PaymentMethodDataTypes> GetIntegrityObject<RepeatPaymentIntegrityObject>
    for RepeatPaymentData<T>
{
    fn get_response_integrity_object(&self) -> Option<RepeatPaymentIntegrityObject> {
        self.integrity_object.clone()
    }

    fn get_request_integrity_object(&self) -> RepeatPaymentIntegrityObject {
        RepeatPaymentIntegrityObject {
            amount: self.money.amount(),
            currency: self.money.currency(),
            mandate_reference: match &self.mandate_reference {
                domain_types::connector_types::MandateReferenceId::ConnectorMandateId(
                    mandate_ref,
                ) => mandate_ref
                    .get_connector_mandate_id()
                    .unwrap_or_default()
                    .to_string(),
                domain_types::connector_types::MandateReferenceId::NetworkMandateId(
                    network_mandate,
                ) => network_mandate.network_transaction_id.clone(),
                domain_types::connector_types::MandateReferenceId::NetworkTokenWithNTI(_) => {
                    String::new()
                }
            },
        }
    }

    fn amount_tolerance(&self) -> AmountTolerance {
        // A recurring charge is an authorization: overcapture is not considered here.
        AmountTolerance::new(
            self.integrity_specifications,
            None,
            self.enable_partial_authorization,
        )
    }
}

impl GetIntegrityObject<MandateRevokeIntegrityObject> for MandateRevokeRequestData {
    fn get_response_integrity_object(&self) -> Option<MandateRevokeIntegrityObject> {
        None // Mandate revoke responses don't have integrity objects
    }

    fn get_request_integrity_object(&self) -> MandateRevokeIntegrityObject {
        MandateRevokeIntegrityObject {
            mandate_id: self.mandate_id.clone(),
        }
    }
}

impl GetIntegrityObject<PaymentMethodEligibilityIntegrityObject> for PaymentMethodEligibilityData {
    fn get_response_integrity_object(&self) -> Option<PaymentMethodEligibilityIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> PaymentMethodEligibilityIntegrityObject {
        PaymentMethodEligibilityIntegrityObject {}
    }
}

impl GetIntegrityObject<MandateSyncIntegrityObject> for MandateSyncRequestData {
    fn get_response_integrity_object(&self) -> Option<MandateSyncIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> MandateSyncIntegrityObject {
        MandateSyncIntegrityObject {}
    }
}

impl GetIntegrityObject<DisputeSyncIntegrityObject> for DisputeSyncData {
    fn get_response_integrity_object(&self) -> Option<DisputeSyncIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> DisputeSyncIntegrityObject {
        DisputeSyncIntegrityObject {}
    }
}

impl<T: PaymentMethodDataTypes> GetIntegrityObject<RefreshPaymentMethodIntegrityObject>
    for RefreshPaymentMethodData<T>
{
    fn get_response_integrity_object(&self) -> Option<RefreshPaymentMethodIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> RefreshPaymentMethodIntegrityObject {
        RefreshPaymentMethodIntegrityObject {}
    }
}

impl GetIntegrityObject<VerifyWebhookSourceIntegrityObject> for VerifyWebhookSourceRequestData {
    fn get_response_integrity_object(&self) -> Option<VerifyWebhookSourceIntegrityObject> {
        None // Webhook verification responses don't have integrity objects
    }

    fn get_request_integrity_object(&self) -> VerifyWebhookSourceIntegrityObject {
        // Extract webhook_id from merchant_secret (for PayPal, webhook_id is stored in secret)
        let webhook_id = self
            .merchant_secret
            .as_ref()
            .and_then(|secrets| std::str::from_utf8(&secrets.secret).ok())
            .unwrap_or_default()
            .to_string();
        VerifyWebhookSourceIntegrityObject { webhook_id }
    }
}

impl GetIntegrityObject<SessionTokenIntegrityObject>
    for ServerSessionAuthenticationTokenRequestData
{
    fn get_response_integrity_object(&self) -> Option<SessionTokenIntegrityObject> {
        None // Session token responses don't have integrity objects
    }

    fn get_request_integrity_object(&self) -> SessionTokenIntegrityObject {
        SessionTokenIntegrityObject {
            amount: self.money.amount(),
            currency: self.currency,
        }
    }
}

impl GetIntegrityObject<AccessTokenIntegrityObject> for ServerAuthenticationTokenRequestData {
    fn get_response_integrity_object(&self) -> Option<AccessTokenIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> AccessTokenIntegrityObject {
        AccessTokenIntegrityObject {
            grant_type: self.grant_type.clone(),
        }
    }
}

impl GetIntegrityObject<ClientAuthenticationTokenIntegrityObject>
    for ClientAuthenticationTokenRequestData
{
    fn get_response_integrity_object(&self) -> Option<ClientAuthenticationTokenIntegrityObject> {
        None // Sdk session token responses don't have integrity objects
    }

    fn get_request_integrity_object(&self) -> ClientAuthenticationTokenIntegrityObject {
        ClientAuthenticationTokenIntegrityObject {}
    }
}

impl GetIntegrityObject<IncrementalAuthorizationIntegrityObject>
    for PaymentsIncrementalAuthorizationData
{
    fn get_response_integrity_object(&self) -> Option<IncrementalAuthorizationIntegrityObject> {
        None // Incremental authorization responses don't have integrity objects
    }

    fn get_request_integrity_object(&self) -> IncrementalAuthorizationIntegrityObject {
        IncrementalAuthorizationIntegrityObject {}
    }
}

impl<T: PaymentMethodDataTypes> GetIntegrityObject<PaymentMethodTokenIntegrityObject>
    for PaymentMethodTokenizationData<T>
{
    fn get_response_integrity_object(&self) -> Option<PaymentMethodTokenIntegrityObject> {
        self.integrity_object.clone()
    }

    fn get_request_integrity_object(&self) -> PaymentMethodTokenIntegrityObject {
        PaymentMethodTokenIntegrityObject {
            amount: self.money.amount(),
            currency: self.currency,
        }
    }

    fn amount_tolerance(&self) -> AmountTolerance {
        // Tokenization neither authorizes nor captures, so only the explicit flag applies.
        AmountTolerance::new(self.integrity_specifications, None, None)
    }
}

impl<T: PaymentMethodDataTypes> GetIntegrityObject<PreAuthenticateIntegrityObject>
    for PaymentsPreAuthenticateData<T>
{
    fn get_response_integrity_object(&self) -> Option<PreAuthenticateIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> PreAuthenticateIntegrityObject {
        PreAuthenticateIntegrityObject {
            amount: self.money.amount(),
            currency: self.currency.unwrap_or_default(),
        }
    }
}

impl<T: PaymentMethodDataTypes> GetIntegrityObject<AuthenticateIntegrityObject>
    for PaymentsAuthenticateData<T>
{
    fn get_response_integrity_object(&self) -> Option<AuthenticateIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> AuthenticateIntegrityObject {
        AuthenticateIntegrityObject {
            amount: self.money.amount(),
            currency: self.currency.unwrap_or_default(),
        }
    }
}

impl<T: PaymentMethodDataTypes> GetIntegrityObject<PostAuthenticateIntegrityObject>
    for PaymentsPostAuthenticateData<T>
{
    fn get_response_integrity_object(&self) -> Option<PostAuthenticateIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> PostAuthenticateIntegrityObject {
        PostAuthenticateIntegrityObject {
            amount: self.money.amount(),
            currency: self.currency.unwrap_or_default(),
        }
    }
}

impl GetIntegrityObject<CreateConnectorCustomerIntegrityObject> for ConnectorCustomerData {
    fn get_response_integrity_object(&self) -> Option<CreateConnectorCustomerIntegrityObject> {
        None // Customer creation responses don't have integrity objects
    }

    fn get_request_integrity_object(&self) -> CreateConnectorCustomerIntegrityObject {
        CreateConnectorCustomerIntegrityObject {
            customer_id: self.customer_id.clone(),
            email: self.email.as_ref().map(|e| {
                let email_inner = e.peek().clone().expose();
                Secret::new(email_inner.expose())
            }),
        }
    }
}

impl<T: PaymentMethodDataTypes> GetIntegrityObject<PayoutCreateIntegrityObject>
    for PayoutCreateRequest<T>
{
    fn get_response_integrity_object(&self) -> Option<PayoutCreateIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> PayoutCreateIntegrityObject {
        PayoutCreateIntegrityObject {
            amount: self.money.amount(),
            currency: self.money.currency(),
        }
    }
}

// ========================================================================
// FLOW INTEGRITY IMPLEMENTATIONS
// ========================================================================

impl FlowIntegrity for AuthoriseIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        tolerance.check_amount(
            "amount",
            req_integrity_object.amount,
            res_integrity_object.amount,
            &mut mismatched_fields,
        );

        if req_integrity_object.currency != res_integrity_object.currency {
            mismatched_fields.push(format_mismatch(
                "currency",
                &req_integrity_object.currency.to_string(),
                &res_integrity_object.currency.to_string(),
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for CreateOrderIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        tolerance.check_amount(
            "amount",
            req_integrity_object.amount,
            res_integrity_object.amount,
            &mut mismatched_fields,
        );

        if req_integrity_object.currency != res_integrity_object.currency {
            mismatched_fields.push(format_mismatch(
                "currency",
                &req_integrity_object.currency.to_string(),
                &res_integrity_object.currency.to_string(),
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for SetupMandateIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        // Handle optional amount field
        match (req_integrity_object.amount, res_integrity_object.amount) {
            (Some(req_amount), Some(res_amount)) => {
                tolerance.check_amount("amount", req_amount, res_amount, &mut mismatched_fields);
            }
            (None, Some(_)) | (Some(_), None) => {
                mismatched_fields.push("amount is missing in request or response".to_string());
            }
            _ => {}
        }

        if req_integrity_object.currency != res_integrity_object.currency {
            mismatched_fields.push(format_mismatch(
                "currency",
                &req_integrity_object.currency.to_string(),
                &res_integrity_object.currency.to_string(),
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for PaymentSynIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        tolerance.check_amount(
            "amount",
            req_integrity_object.amount,
            res_integrity_object.amount,
            &mut mismatched_fields,
        );

        if req_integrity_object.currency != res_integrity_object.currency {
            mismatched_fields.push(format_mismatch(
                "currency",
                &req_integrity_object.currency.to_string(),
                &res_integrity_object.currency.to_string(),
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for PaymentVoidIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        if req_integrity_object.connector_transaction_id
            != res_integrity_object.connector_transaction_id
        {
            mismatched_fields.push(format_mismatch(
                "connector_transaction_id",
                &req_integrity_object.connector_transaction_id,
                &res_integrity_object.connector_transaction_id,
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for PaymentVoidPostCaptureIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        if req_integrity_object.connector_transaction_id
            != res_integrity_object.connector_transaction_id
        {
            mismatched_fields.push(format_mismatch(
                "connector_transaction_id",
                &req_integrity_object.connector_transaction_id,
                &res_integrity_object.connector_transaction_id,
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for RefundIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        tolerance.check_amount(
            "refund_amount",
            req_integrity_object.refund_amount,
            res_integrity_object.refund_amount,
            &mut mismatched_fields,
        );

        if req_integrity_object.currency != res_integrity_object.currency {
            mismatched_fields.push(format_mismatch(
                "currency",
                &req_integrity_object.currency.to_string(),
                &res_integrity_object.currency.to_string(),
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for CaptureIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        tolerance.check_amount(
            "amount_to_capture",
            req_integrity_object.amount_to_capture,
            res_integrity_object.amount_to_capture,
            &mut mismatched_fields,
        );

        if req_integrity_object.currency != res_integrity_object.currency {
            mismatched_fields.push(format_mismatch(
                "currency",
                &req_integrity_object.currency.to_string(),
                &res_integrity_object.currency.to_string(),
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for AcceptDisputeIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        if req_integrity_object.connector_dispute_id != res_integrity_object.connector_dispute_id {
            mismatched_fields.push(format_mismatch(
                "connector_dispute_id",
                &req_integrity_object.connector_dispute_id,
                &res_integrity_object.connector_dispute_id,
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for DefendDisputeIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        if req_integrity_object.connector_dispute_id != res_integrity_object.connector_dispute_id {
            mismatched_fields.push(format_mismatch(
                "connector_dispute_id",
                &req_integrity_object.connector_dispute_id,
                &res_integrity_object.connector_dispute_id,
            ));
        }

        if req_integrity_object.defense_reason_code != res_integrity_object.defense_reason_code {
            mismatched_fields.push(format_mismatch(
                "defense_reason_code",
                &req_integrity_object.defense_reason_code,
                &res_integrity_object.defense_reason_code,
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for RefundSyncIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        if req_integrity_object.connector_transaction_id
            != res_integrity_object.connector_transaction_id
        {
            mismatched_fields.push(format_mismatch(
                "connector_transaction_id",
                &req_integrity_object.connector_transaction_id,
                &res_integrity_object.connector_transaction_id,
            ));
        }

        if req_integrity_object.connector_refund_id != res_integrity_object.connector_refund_id {
            mismatched_fields.push(format_mismatch(
                "connector_refund_id",
                &req_integrity_object.connector_refund_id,
                &res_integrity_object.connector_refund_id,
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for SubmitEvidenceIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        if req_integrity_object.connector_dispute_id != res_integrity_object.connector_dispute_id {
            mismatched_fields.push(format_mismatch(
                "connector_dispute_id",
                &req_integrity_object.connector_dispute_id,
                &res_integrity_object.connector_dispute_id,
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for RepeatPaymentIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        tolerance.check_amount(
            "amount",
            req_integrity_object.amount,
            res_integrity_object.amount,
            &mut mismatched_fields,
        );

        if req_integrity_object.currency != res_integrity_object.currency {
            mismatched_fields.push(format_mismatch(
                "currency",
                &req_integrity_object.currency.to_string(),
                &res_integrity_object.currency.to_string(),
            ));
        }

        if req_integrity_object.mandate_reference != res_integrity_object.mandate_reference {
            mismatched_fields.push(format_mismatch(
                "mandate_reference",
                &req_integrity_object.mandate_reference,
                &res_integrity_object.mandate_reference,
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for MandateRevokeIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        if req_integrity_object.mandate_id != res_integrity_object.mandate_id {
            mismatched_fields.push(format_mismatch(
                "mandate_id",
                &req_integrity_object.mandate_id.expose(),
                &res_integrity_object.mandate_id.expose(),
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for PaymentMethodEligibilityIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        _req_integrity_object: Self,
        _res_integrity_object: Self,
        _connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        Ok(())
    }
}

impl FlowIntegrity for MandateSyncIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        _req_integrity_object: Self,
        _res_integrity_object: Self,
        _connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        Ok(())
    }
}

impl FlowIntegrity for DisputeSyncIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        _req_integrity_object: Self,
        _res_integrity_object: Self,
        _connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        Ok(())
    }
}

impl FlowIntegrity for RefreshPaymentMethodIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        _req_integrity_object: Self,
        _res_integrity_object: Self,
        _connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        Ok(())
    }
}

impl FlowIntegrity for VerifyWebhookSourceIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        if req_integrity_object.webhook_id != res_integrity_object.webhook_id {
            mismatched_fields.push(format_mismatch(
                "webhook_id",
                &req_integrity_object.webhook_id,
                &res_integrity_object.webhook_id,
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for SessionTokenIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        tolerance.check_amount(
            "amount",
            req_integrity_object.amount,
            res_integrity_object.amount,
            &mut mismatched_fields,
        );

        if req_integrity_object.currency != res_integrity_object.currency {
            mismatched_fields.push(format_mismatch(
                "currency",
                &req_integrity_object.currency.to_string(),
                &res_integrity_object.currency.to_string(),
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for ClientAuthenticationTokenIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        _req_integrity_object: Self,
        _res_integrity_object: Self,
        _connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        Ok(())
    }
}

impl FlowIntegrity for AccessTokenIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        if req_integrity_object.grant_type != res_integrity_object.grant_type {
            mismatched_fields.push(format_mismatch(
                "grant_type",
                &req_integrity_object.grant_type,
                &res_integrity_object.grant_type,
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for PaymentMethodTokenIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        tolerance.check_amount(
            "amount",
            req_integrity_object.amount,
            res_integrity_object.amount,
            &mut mismatched_fields,
        );

        if req_integrity_object.currency != res_integrity_object.currency {
            mismatched_fields.push(format_mismatch(
                "currency",
                &req_integrity_object.currency.to_string(),
                &res_integrity_object.currency.to_string(),
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for PreAuthenticateIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        tolerance.check_amount(
            "amount",
            req_integrity_object.amount,
            res_integrity_object.amount,
            &mut mismatched_fields,
        );

        if req_integrity_object.currency != res_integrity_object.currency {
            mismatched_fields.push(format_mismatch(
                "currency",
                &req_integrity_object.currency.to_string(),
                &res_integrity_object.currency.to_string(),
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for AuthenticateIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        tolerance.check_amount(
            "amount",
            req_integrity_object.amount,
            res_integrity_object.amount,
            &mut mismatched_fields,
        );

        if req_integrity_object.currency != res_integrity_object.currency {
            mismatched_fields.push(format_mismatch(
                "currency",
                &req_integrity_object.currency.to_string(),
                &res_integrity_object.currency.to_string(),
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for PostAuthenticateIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        tolerance.check_amount(
            "amount",
            req_integrity_object.amount,
            res_integrity_object.amount,
            &mut mismatched_fields,
        );

        if req_integrity_object.currency != res_integrity_object.currency {
            mismatched_fields.push(format_mismatch(
                "currency",
                &req_integrity_object.currency.to_string(),
                &res_integrity_object.currency.to_string(),
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for IncrementalAuthorizationIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        _req_integrity_object: Self,
        _res_integrity_object: Self,
        _connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        Ok(())
    }
}

impl FlowIntegrity for CreateConnectorCustomerIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        // Check customer_id
        if req_integrity_object.customer_id != res_integrity_object.customer_id {
            let req_customer_id = req_integrity_object
                .customer_id
                .as_ref()
                .map(|s| s.clone().expose())
                .unwrap_or_else(|| "None".to_string());
            let res_customer_id = res_integrity_object
                .customer_id
                .as_ref()
                .map(|s| s.clone().expose())
                .unwrap_or_else(|| "None".to_string());
            mismatched_fields.push(format_mismatch(
                "customer_id",
                &req_customer_id,
                &res_customer_id,
            ));
        }

        // Check email
        if req_integrity_object.email != res_integrity_object.email {
            let req_email = req_integrity_object
                .email
                .as_ref()
                .map(|s| s.clone().expose())
                .unwrap_or_else(|| "None".to_string());
            let res_email = res_integrity_object
                .email
                .as_ref()
                .map(|s| s.clone().expose())
                .unwrap_or_else(|| "None".to_string());
            mismatched_fields.push(format_mismatch("email", &req_email, &res_email));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

// ========================================================================
// UTILITY FUNCTIONS
// ========================================================================

/// Helper function to format field mismatch messages
#[inline]
fn format_mismatch(field: &str, expected: &str, found: &str) -> String {
    format!("{field} expected {expected} but found {found}")
}

/// Helper function to generate integrity check result
#[inline]
fn check_integrity_result(
    mismatched_fields: Vec<String>,
    connector_transaction_id: Option<String>,
) -> Result<(), IntegrityCheckError> {
    if mismatched_fields.is_empty() {
        tracing::info!("Integrity check passed");
        Ok(())
    } else {
        let field_names = mismatched_fields.join(", ");
        Err(IntegrityCheckError {
            field_names,
            connector_transaction_id,
        })
    }
}

impl FlowIntegrity for PayoutCreateIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        tolerance.check_amount(
            "amount",
            req_integrity_object.amount,
            res_integrity_object.amount,
            &mut mismatched_fields,
        );

        if req_integrity_object.currency != res_integrity_object.currency {
            mismatched_fields.push(format_mismatch(
                "currency",
                &req_integrity_object.currency.to_string(),
                &res_integrity_object.currency.to_string(),
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

// --- GENERATED GET INTEGRITY IMPLEMENTATIONS ---

impl<T: PaymentMethodDataTypes> GetIntegrityObject<PayoutTransferIntegrityObject>
    for PayoutTransferRequest<T>
{
    fn get_response_integrity_object(&self) -> Option<PayoutTransferIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> PayoutTransferIntegrityObject {
        PayoutTransferIntegrityObject {
            amount: self.money.amount(),
            currency: self.money.currency(),
        }
    }
}

impl<T: PaymentMethodDataTypes> GetIntegrityObject<PayoutStageIntegrityObject>
    for PayoutStageRequest<T>
{
    fn get_response_integrity_object(&self) -> Option<PayoutStageIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> PayoutStageIntegrityObject {
        PayoutStageIntegrityObject {
            amount: self.amount,
            currency: self.source_currency,
        }
    }
}

impl<T: PaymentMethodDataTypes> GetIntegrityObject<PayoutCreateLinkIntegrityObject>
    for PayoutCreateLinkRequest<T>
{
    fn get_response_integrity_object(&self) -> Option<PayoutCreateLinkIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> PayoutCreateLinkIntegrityObject {
        PayoutCreateLinkIntegrityObject {
            amount: self.amount,
            currency: self.source_currency,
        }
    }
}

impl<T: PaymentMethodDataTypes> GetIntegrityObject<PayoutCreateRecipientIntegrityObject>
    for PayoutCreateRecipientRequest<T>
{
    fn get_response_integrity_object(&self) -> Option<PayoutCreateRecipientIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> PayoutCreateRecipientIntegrityObject {
        PayoutCreateRecipientIntegrityObject {
            amount: self.amount,
            currency: self.source_currency,
        }
    }
}

impl<T: PaymentMethodDataTypes> GetIntegrityObject<PayoutEnrollDisburseAccountIntegrityObject>
    for PayoutEnrollDisburseAccountRequest<T>
{
    fn get_response_integrity_object(&self) -> Option<PayoutEnrollDisburseAccountIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> PayoutEnrollDisburseAccountIntegrityObject {
        PayoutEnrollDisburseAccountIntegrityObject {
            amount: self.amount,
            currency: self.source_currency,
        }
    }
}

impl GetIntegrityObject<PayoutGetIntegrityObject> for PayoutGetRequest {
    fn get_response_integrity_object(&self) -> Option<PayoutGetIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> PayoutGetIntegrityObject {
        PayoutGetIntegrityObject {
            merchant_payout_id: self.merchant_payout_id.clone(),
            connector_payout_id: self.connector_payout_id.clone(),
        }
    }
}

impl GetIntegrityObject<PayoutVoidIntegrityObject> for PayoutVoidRequest {
    fn get_response_integrity_object(&self) -> Option<PayoutVoidIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> PayoutVoidIntegrityObject {
        PayoutVoidIntegrityObject {
            merchant_payout_id: self.merchant_payout_id.clone(),
            connector_payout_id: self.connector_payout_id.clone(),
        }
    }
}

impl<T: PaymentMethodDataTypes> GetIntegrityObject<PayoutEligibilityIntegrityObject>
    for PayoutEligibilityRequest<T>
{
    fn get_response_integrity_object(&self) -> Option<PayoutEligibilityIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> PayoutEligibilityIntegrityObject {
        PayoutEligibilityIntegrityObject {
            amount: self.money.amount(),
            currency: self.money.currency(),
        }
    }
}

impl GetIntegrityObject<SurchargeCalculateIntegrityObject> for SurchargeCalculateRequest {
    fn get_response_integrity_object(&self) -> Option<SurchargeCalculateIntegrityObject> {
        None // Surcharge calculation responses don't have integrity objects
    }

    fn get_request_integrity_object(&self) -> SurchargeCalculateIntegrityObject {
        SurchargeCalculateIntegrityObject {
            amount: self.money.amount(),
            currency: self.money.currency(),
        }
    }
}

impl GetIntegrityObject<SurchargeRefundInitIntegrityObject> for SurchargeRefundInitRequest {
    fn get_response_integrity_object(&self) -> Option<SurchargeRefundInitIntegrityObject> {
        None
    }
    fn get_request_integrity_object(&self) -> SurchargeRefundInitIntegrityObject {
        SurchargeRefundInitIntegrityObject {
            connector_surcharge_id: self.connector_surcharge_id.clone(),
            amount: self.money.amount(),
            currency: self.money.currency(),
        }
    }
}

impl GetIntegrityObject<SurchargeRefundCompleteIntegrityObject> for SurchargeRefundCompleteRequest {
    fn get_response_integrity_object(&self) -> Option<SurchargeRefundCompleteIntegrityObject> {
        None
    }
    fn get_request_integrity_object(&self) -> SurchargeRefundCompleteIntegrityObject {
        SurchargeRefundCompleteIntegrityObject {
            connector_surcharge_refund_id: self.connector_surcharge_refund_id.clone(),
        }
    }
}

impl GetIntegrityObject<SurchargePaymentSucceededIntegrityObject>
    for SurchargePaymentSucceededRequest
{
    fn get_response_integrity_object(&self) -> Option<SurchargePaymentSucceededIntegrityObject> {
        None // Surcharge payment succeeded responses don't have integrity objects
    }

    fn get_request_integrity_object(&self) -> SurchargePaymentSucceededIntegrityObject {
        SurchargePaymentSucceededIntegrityObject {
            connector_surcharge_id: self.connector_surcharge_id.clone(),
        }
    }
}

impl GetIntegrityObject<SurchargeRefundSucceededIntegrityObject>
    for SurchargeRefundSucceededRequest
{
    fn get_response_integrity_object(&self) -> Option<SurchargeRefundSucceededIntegrityObject> {
        None // Surcharge refund succeeded responses don't have integrity objects
    }

    fn get_request_integrity_object(&self) -> SurchargeRefundSucceededIntegrityObject {
        SurchargeRefundSucceededIntegrityObject {
            connector_surcharge_id: self.connector_surcharge_id.clone(),
        }
    }
}

impl GetIntegrityObject<RechargeIntegrityObject> for RechargeRequestData {
    fn get_response_integrity_object(&self) -> Option<RechargeIntegrityObject> {
        None // Recharge responses don't have integrity objects
    }

    fn get_request_integrity_object(&self) -> RechargeIntegrityObject {
        RechargeIntegrityObject {
            amount: self.money.amount(),
            currency: self.currency,
        }
    }
}

impl GetIntegrityObject<CreatePaymentMethodIntegrityObject> for CreatePaymentMethodData {
    fn get_response_integrity_object(&self) -> Option<CreatePaymentMethodIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> CreatePaymentMethodIntegrityObject {
        CreatePaymentMethodIntegrityObject {}
    }
}

impl GetIntegrityObject<GetPaymentMethodIntegrityObject> for GetPaymentMethodData {
    fn get_response_integrity_object(&self) -> Option<GetPaymentMethodIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> GetPaymentMethodIntegrityObject {
        GetPaymentMethodIntegrityObject {}
    }
}

impl GetIntegrityObject<GetPaymentMethodIntegrityObject> for GetPaymentMethodAccountDetailsData {
    fn get_response_integrity_object(&self) -> Option<GetPaymentMethodIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> GetPaymentMethodIntegrityObject {
        GetPaymentMethodIntegrityObject {}
    }
}

impl GetIntegrityObject<PreRiskCheckIntegrityObject> for PreRiskCheckRequest {
    fn get_response_integrity_object(&self) -> Option<PreRiskCheckIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> PreRiskCheckIntegrityObject {
        PreRiskCheckIntegrityObject {}
    }
}

impl GetIntegrityObject<PostRiskCheckIntegrityObject> for PostRiskCheckRequest {
    fn get_response_integrity_object(&self) -> Option<PostRiskCheckIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> PostRiskCheckIntegrityObject {
        PostRiskCheckIntegrityObject {}
    }
}

impl GetIntegrityObject<FrmPaymentOutcomeIntegrityObject> for FrmPaymentOutcomeRequest {
    fn get_response_integrity_object(&self) -> Option<FrmPaymentOutcomeIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> FrmPaymentOutcomeIntegrityObject {
        FrmPaymentOutcomeIntegrityObject {}
    }
}

impl GetIntegrityObject<FrmRefundProcessedIntegrityObject> for FrmRefundProcessedRequest {
    fn get_response_integrity_object(&self) -> Option<FrmRefundProcessedIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> FrmRefundProcessedIntegrityObject {
        FrmRefundProcessedIntegrityObject {}
    }
}

impl GetIntegrityObject<FrmChargebackReceivedIntegrityObject> for FrmChargebackReceivedRequest {
    fn get_response_integrity_object(&self) -> Option<FrmChargebackReceivedIntegrityObject> {
        None
    }

    fn get_request_integrity_object(&self) -> FrmChargebackReceivedIntegrityObject {
        FrmChargebackReceivedIntegrityObject {}
    }
}

// --- GENERATED FLOW INTEGRITY IMPLEMENTATIONS ---

impl FlowIntegrity for PayoutTransferIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        tolerance.check_amount(
            "amount",
            req_integrity_object.amount,
            res_integrity_object.amount,
            &mut mismatched_fields,
        );

        if req_integrity_object.currency != res_integrity_object.currency {
            mismatched_fields.push(format_mismatch(
                "currency",
                &req_integrity_object.currency.to_string(),
                &res_integrity_object.currency.to_string(),
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for PayoutStageIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        tolerance.check_amount(
            "amount",
            req_integrity_object.amount,
            res_integrity_object.amount,
            &mut mismatched_fields,
        );

        if req_integrity_object.currency != res_integrity_object.currency {
            mismatched_fields.push(format_mismatch(
                "currency",
                &req_integrity_object.currency.to_string(),
                &res_integrity_object.currency.to_string(),
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for PayoutCreateLinkIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        tolerance.check_amount(
            "amount",
            req_integrity_object.amount,
            res_integrity_object.amount,
            &mut mismatched_fields,
        );

        if req_integrity_object.currency != res_integrity_object.currency {
            mismatched_fields.push(format_mismatch(
                "currency",
                &req_integrity_object.currency.to_string(),
                &res_integrity_object.currency.to_string(),
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for PayoutCreateRecipientIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        tolerance.check_amount(
            "amount",
            req_integrity_object.amount,
            res_integrity_object.amount,
            &mut mismatched_fields,
        );

        if req_integrity_object.currency != res_integrity_object.currency {
            mismatched_fields.push(format_mismatch(
                "currency",
                &req_integrity_object.currency.to_string(),
                &res_integrity_object.currency.to_string(),
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for PayoutEnrollDisburseAccountIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        tolerance.check_amount(
            "amount",
            req_integrity_object.amount,
            res_integrity_object.amount,
            &mut mismatched_fields,
        );

        if req_integrity_object.currency != res_integrity_object.currency {
            mismatched_fields.push(format_mismatch(
                "currency",
                &req_integrity_object.currency.to_string(),
                &res_integrity_object.currency.to_string(),
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for PayoutGetIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        if req_integrity_object.merchant_payout_id != res_integrity_object.merchant_payout_id {
            mismatched_fields.push(format_mismatch(
                "merchant_payout_id",
                &req_integrity_object
                    .merchant_payout_id
                    .clone()
                    .unwrap_or_default(),
                &res_integrity_object.merchant_payout_id.unwrap_or_default(),
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for PayoutVoidIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        if req_integrity_object.merchant_payout_id != res_integrity_object.merchant_payout_id {
            mismatched_fields.push(format_mismatch(
                "merchant_payout_id",
                &req_integrity_object
                    .merchant_payout_id
                    .clone()
                    .unwrap_or_default(),
                &res_integrity_object.merchant_payout_id.unwrap_or_default(),
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for PayoutEligibilityIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        tolerance.check_amount(
            "amount",
            req_integrity_object.amount,
            res_integrity_object.amount,
            &mut mismatched_fields,
        );

        if req_integrity_object.currency != res_integrity_object.currency {
            mismatched_fields.push(format_mismatch(
                "currency",
                &req_integrity_object.currency.to_string(),
                &res_integrity_object.currency.to_string(),
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for SurchargeCalculateIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        tolerance.check_amount(
            "amount",
            req_integrity_object.amount,
            res_integrity_object.amount,
            &mut mismatched_fields,
        );

        if req_integrity_object.currency != res_integrity_object.currency {
            mismatched_fields.push(format_mismatch(
                "currency",
                &req_integrity_object.currency.to_string(),
                &res_integrity_object.currency.to_string(),
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for SurchargeRefundInitIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req: Self,
        res: Self,
        connector_transaction_id: Option<String>,
        tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();
        tolerance.check_amount("amount", req.amount, res.amount, &mut mismatched_fields);
        if req.currency != res.currency {
            mismatched_fields.push(format_mismatch(
                "currency",
                &req.currency.to_string(),
                &res.currency.to_string(),
            ));
        }
        if req.connector_surcharge_id != res.connector_surcharge_id {
            mismatched_fields.push(format_mismatch(
                "connector_surcharge_id",
                &req.connector_surcharge_id,
                &res.connector_surcharge_id,
            ));
        }
        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for SurchargeRefundCompleteIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req: Self,
        res: Self,
        connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();
        if req.connector_surcharge_refund_id != res.connector_surcharge_refund_id {
            mismatched_fields.push(format_mismatch(
                "connector_surcharge_refund_id",
                &req.connector_surcharge_refund_id,
                &res.connector_surcharge_refund_id,
            ));
        }
        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for SurchargePaymentSucceededIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        if req_integrity_object.connector_surcharge_id
            != res_integrity_object.connector_surcharge_id
        {
            mismatched_fields.push(format_mismatch(
                "connector_surcharge_id",
                &req_integrity_object.connector_surcharge_id,
                &res_integrity_object.connector_surcharge_id,
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for SurchargeRefundSucceededIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        if req_integrity_object.connector_surcharge_id
            != res_integrity_object.connector_surcharge_id
        {
            mismatched_fields.push(format_mismatch(
                "connector_surcharge_id",
                &req_integrity_object.connector_surcharge_id,
                &res_integrity_object.connector_surcharge_id,
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for RechargeIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        req_integrity_object: Self,
        res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        tolerance: AmountTolerance,
    ) -> Result<(), IntegrityCheckError> {
        let mut mismatched_fields = Vec::new();

        // Check amount
        tolerance.check_amount(
            "amount",
            req_integrity_object.amount,
            res_integrity_object.amount,
            &mut mismatched_fields,
        );

        // Check currency
        if req_integrity_object.currency != res_integrity_object.currency {
            mismatched_fields.push(format_mismatch(
                "currency",
                &req_integrity_object.currency.to_string(),
                &res_integrity_object.currency.to_string(),
            ));
        }

        check_integrity_result(mismatched_fields, connector_transaction_id)
    }
}

impl FlowIntegrity for CreatePaymentMethodIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        _req_integrity_object: Self,
        _res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        // CreatePaymentMethod has no amount/currency invariants to check.
        check_integrity_result(Vec::new(), connector_transaction_id)
    }
}

impl FlowIntegrity for GetPaymentMethodIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        _req_integrity_object: Self,
        _res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        // GetPaymentMethod has no payment-attempt invariants to check.
        check_integrity_result(Vec::new(), connector_transaction_id)
    }
}

impl FlowIntegrity for PreRiskCheckIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        _req_integrity_object: Self,
        _res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        // PreRiskCheck has no invariants to check.
        check_integrity_result(Vec::new(), connector_transaction_id)
    }
}

impl FlowIntegrity for PostRiskCheckIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        _req_integrity_object: Self,
        _res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        // PostRiskCheck has no invariants to check.
        check_integrity_result(Vec::new(), connector_transaction_id)
    }
}

impl FlowIntegrity for FrmPaymentOutcomeIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        _req_integrity_object: Self,
        _res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        // FRM payment outcome has no invariants to check.
        check_integrity_result(Vec::new(), connector_transaction_id)
    }
}

impl FlowIntegrity for FrmRefundProcessedIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        _req_integrity_object: Self,
        _res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        // FRM refund processed has no invariants to check.
        check_integrity_result(Vec::new(), connector_transaction_id)
    }
}

impl FlowIntegrity for FrmChargebackReceivedIntegrityObject {
    type IntegrityObject = Self;

    fn compare(
        _req_integrity_object: Self,
        _res_integrity_object: Self,
        connector_transaction_id: Option<String>,
        _tolerance: AmountTolerance, // no amount field for the tolerance to apply to
    ) -> Result<(), IntegrityCheckError> {
        // FRM chargeback received has no invariants to check.
        check_integrity_result(Vec::new(), connector_transaction_id)
    }
}
