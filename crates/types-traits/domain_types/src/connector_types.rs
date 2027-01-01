use std::{collections::HashMap, sync::Arc};

use common_enums::{
    AttemptStatus, AuthenticationType, AuthorizationStatus, Currency, DisputeStatus, EventClass,
    PaymentChannel, PaymentMethod, PaymentMethodType,
};
use common_utils::{
    errors,
    ext_traits::{OptionExt, ValueExt},
    pii::{EmailStrategy, IpAddress},
    types::{MinorUnit, Money, StringMajorUnit, StringMinorUnit},
    CustomResult, CustomerId, Email, SecretSerdeValue,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};
use strum::{Display, EnumIter, EnumString};
use time::PrimitiveDateTime;

use crate::{
    errors::{IntegrationError, IntegrationErrorContext, WebhookError},
    mandates::{CustomerAcceptance, MandateData},
    payment_address::{self, Address, AddressDetails, PhoneDetails},
    payment_method_data::{
        self, Card, CustomerDocumentDetails, DefaultPCIHolder, PaymentMethodData,
        PaymentMethodDataTypes,
    },
    router_data::{self, ConnectorResponseData},
    router_request_types::{
        self, AcceptDisputeIntegrityObject, AuthoriseIntegrityObject, BrowserInformation,
        CaptureIntegrityObject, CreateOrderIntegrityObject, DefendDisputeIntegrityObject,
        PaymentMethodTokenIntegrityObject, PaymentSynIntegrityObject, PaymentVoidIntegrityObject,
        PaymentVoidPostCaptureIntegrityObject, RefundIntegrityObject, RefundSyncIntegrityObject,
        RepeatPaymentIntegrityObject, SetupMandateIntegrityObject, SubmitEvidenceIntegrityObject,
        SyncRequestType,
    },
    router_response_types::RedirectForm,
    types::{
        AdditionalPaymentData, ConnectorInfo, Connectors, PaymentMethodDataType,
        PaymentMethodDetails, PaymentMethodTypeMetadata, SupportedPaymentMethods,
    },
    utils::{missing_field_err, Error, ForeignTryFrom},
};
use grpc_api_types::payments::connector_specific_config::Config as AuthType;
use url::Url;

// snake case for enum variants
#[derive(
    Clone,
    Copy,
    Debug,
    Display,
    EnumIter,
    EnumString,
    serde::Deserialize,
    Eq,
    Hash,
    PartialEq,
    Serialize,
)]
#[strum(serialize_all = "snake_case")]
pub enum ConnectorEnum {
    Adyen,
    Forte,
    Razorpay,
    RazorpayV2,
    Fiserv,
    Elavon,
    Xendit,
    Checkout,
    Authorizedotnet,
    Bamboraapac,
    Mifinity,
    Phonepe,
    Cashfree,
    Paytm,
    Fiuu,
    Payu,
    Cashtocode,
    Novalnet,
    Nexinets,
    Noon,
    Braintree,
    Volt,
    Calida,
    Cryptopay,
    Helcim,
    Dlocal,
    Placetopay,
    Rapyd,
    Aci,
    Trustpay,
    Stripe,
    Cybersource,
    Worldpay,
    Worldpayvantiv,
    Worldpayxml,
    Multisafepay,
    Payload,
    Fiservemea,
    Paysafe,
    Datatrans,
    Bluesnap,
    Authipay,
    Silverflow,
    Celero,
    Paypal,
    Stax,
    Billwerk,
    Hipay,
    Trustpayments,
    Redsys,
    Globalpay,
    Nuvei,
    Iatapay,
    Imerchantsolutions,
    Nmi,
    Shift4,
    Paybox,
    Barclaycard,
    Nexixpay,
    Mollie,
    Moneris,
    Etisalat,
    Merchante,
    Airwallex,
    Tsys,
    Bankofamerica,
    Powertranz,
    Getnet,
    Jpmorgan,
    Bambora,
    Payme,
    Revolut,
    Gigadat,
    Loonio,
    Wellsfargo,
    Hyperpg,
    Zift,
    Revolv3,
    Ppro,
    Fiservcommercehub,
    Truelayer,
    Peachpayments,
    Finix,
    Trustly,
    Itaubank,
    AbsaSanlam,
    PinelabsOnline,
    Easebuzz,
    Axisbank,
    Maya,
    TsysTransit,
    TwocTwopPaco,
    Juspay,
    Glomopay,
    Payconex,
    Tamara,
    Hyperswitch,
    Qwikcilver,
    Flywire,
    Affirm,
    Reddot,
    Givepayments,
    Grabpay,
    Tesouro,
    Boost,
    Citigate,
    Ilixium,
    Worldpayraft,
    JpmorganOrbital,
    Saferpay,
    Travelhub,
    Paynearme,
    Eron,
    Paydotcom,
    ElavonPg,
    GlobalpaymentsRealex,
    GlobalpaymentsHeartland,
    Payhere,
    Betterpayment,
    Ecommpay,
    Payhound,
    Revpay,
    Asiapay,
    Fire,
    Kgp,
    PeachpaymentsV2,
    Ipay,
    Rapidconnect,
    Pingpong,
}

// snake case for enum variants
#[derive(
    Clone,
    Copy,
    Debug,
    Display,
    EnumIter,
    EnumString,
    serde::Deserialize,
    Eq,
    Hash,
    PartialEq,
    Serialize,
)]
#[strum(serialize_all = "snake_case")]
pub enum SurchargeConnectorEnum {
    Interpayments,
}

/// Enum representing connectors that support FRM flows
#[derive(
    Clone,
    Copy,
    Debug,
    Display,
    EnumIter,
    EnumString,
    serde::Deserialize,
    Eq,
    Hash,
    PartialEq,
    Serialize,
)]
#[strum(serialize_all = "snake_case")]
pub enum FrmConnectorEnum {
    Kount,
    Nsure,
    ClearsaleBr,
}

/// Enum representing connectors that support authenticator flows (3DS, account linking, identity verification)
#[derive(
    Clone,
    Copy,
    Debug,
    Display,
    EnumIter,
    EnumString,
    serde::Deserialize,
    Eq,
    Hash,
    PartialEq,
    Serialize,
)]
#[strum(serialize_all = "snake_case")]
pub enum AuthenticatorConnectorEnum {
    Netcetera,
    Plaid,
}

/// Enum representing connectors that support payout flows
#[derive(
    Clone,
    Copy,
    Debug,
    Display,
    EnumIter,
    EnumString,
    serde::Deserialize,
    Eq,
    Hash,
    PartialEq,
    Serialize,
)]
#[strum(serialize_all = "snake_case")]
pub enum PayoutConnectorEnum {
    Checkout,
    Nuvei,
    Eron,
    Loonio,
    Paypal,
    Itaubank,
    Stripe,
    Deutschebank,
    Worldpayxml,
    Cybersource,
    Gigadat,
    Santander,
    Truelayer,
    Trustly,
    GotymeSanlam,
    Mifinity,
    Paysafe,
}

impl TryFrom<ConnectorEnum> for PayoutConnectorEnum {
    type Error = IntegrationError;

    fn try_from(value: ConnectorEnum) -> Result<Self, Self::Error> {
        match value {
            ConnectorEnum::Eron => Ok(Self::Eron),
            ConnectorEnum::Nuvei => Ok(Self::Nuvei),
            ConnectorEnum::Checkout => Ok(Self::Checkout),
            ConnectorEnum::Loonio => Ok(Self::Loonio),
            ConnectorEnum::Paypal => Ok(Self::Paypal),
            ConnectorEnum::Itaubank => Ok(Self::Itaubank),
            ConnectorEnum::Stripe => Ok(Self::Stripe),
            ConnectorEnum::Worldpayxml => Ok(Self::Worldpayxml),
            ConnectorEnum::Cybersource => Ok(Self::Cybersource),
            ConnectorEnum::Gigadat => Ok(Self::Gigadat),
            ConnectorEnum::Truelayer => Ok(Self::Truelayer),
            ConnectorEnum::Trustly => Ok(Self::Trustly),
            ConnectorEnum::Mifinity => Ok(Self::Mifinity),
            ConnectorEnum::Paysafe => Ok(Self::Paysafe),
            _ => Err(IntegrationError::InvalidDataFormat {
                field_name: "connector",
                context: IntegrationErrorContext::default(),
            }),
        }
    }
}

impl ForeignTryFrom<AuthType> for SurchargeConnectorEnum {
    type Error = IntegrationError;

    fn foreign_try_from(config: AuthType) -> Result<Self, error_stack::Report<Self::Error>> {
        match config {
            AuthType::Interpayments(_) => Ok(Self::Interpayments),
            _ => Err(error_stack::Report::new(
                IntegrationError::InvalidDataFormat {
                    field_name: "connector",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Connector is not supported for surcharge flows".to_string(),
                        ),
                        ..Default::default()
                    },
                },
            )),
        }
    }
}

impl ForeignTryFrom<AuthType> for PayoutConnectorEnum {
    type Error = IntegrationError;

    fn foreign_try_from(config: AuthType) -> Result<Self, error_stack::Report<Self::Error>> {
        match config {
            AuthType::Eron(_) => Ok(Self::Eron),
            AuthType::Nuvei(_) => Ok(Self::Nuvei),
            AuthType::Checkout(_) => Ok(Self::Checkout),
            AuthType::Paypal(_) => Ok(Self::Paypal),
            AuthType::Loonio(_) => Ok(Self::Loonio),
            AuthType::Itaubank(_) => Ok(Self::Itaubank),
            AuthType::Stripe(_) => Ok(Self::Stripe),
            AuthType::Deutschebank(_) => Ok(Self::Deutschebank),
            AuthType::Worldpayxml(_) => Ok(Self::Worldpayxml),
            AuthType::Cybersource(_) => Ok(Self::Cybersource),
            AuthType::Gigadat(_) => Ok(Self::Gigadat),
            AuthType::Santander(_) => Ok(Self::Santander),
            AuthType::Truelayer(_) => Ok(Self::Truelayer),
            AuthType::Trustly(_) => Ok(Self::Trustly),
            AuthType::GotymeSanlam(_) => Ok(Self::GotymeSanlam),
            AuthType::Mifinity(_) => Ok(Self::Mifinity),
            AuthType::Paysafe(_) => Ok(Self::Paysafe),
            _ => Err(error_stack::Report::new(
                IntegrationError::InvalidDataFormat {
                    field_name: "connector",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Connector is not supported for payout flows".to_string(),
                        ),
                        ..Default::default()
                    },
                },
            )),
        }
    }
}

impl ForeignTryFrom<AuthType> for FrmConnectorEnum {
    type Error = IntegrationError;

    fn foreign_try_from(config: AuthType) -> Result<Self, error_stack::Report<Self::Error>> {
        match config {
            AuthType::Kount(_) => Ok(Self::Kount),
            AuthType::Nsure(_) => Ok(Self::Nsure),
            AuthType::ClearsaleBr(_) => Ok(Self::ClearsaleBr),
            _ => Err(error_stack::Report::new(
                IntegrationError::InvalidDataFormat {
                    field_name: "connector",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Connector is not supported for FRM flows".to_string(),
                        ),
                        ..Default::default()
                    },
                },
            )),
        }
    }
}

impl ForeignTryFrom<AuthType> for AuthenticatorConnectorEnum {
    type Error = IntegrationError;

    fn foreign_try_from(config: AuthType) -> Result<Self, error_stack::Report<Self::Error>> {
        match config {
            AuthType::Plaid(_) => Ok(Self::Plaid),
            AuthType::Netcetera(_) => Ok(Self::Netcetera),
            _ => Err(error_stack::Report::new(
                IntegrationError::InvalidDataFormat {
                    field_name: "connector",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Connector is not supported for authenticator flows".to_string(),
                        ),
                        ..Default::default()
                    },
                },
            )),
        }
    }
}

/// Unified connector enum that can represent either payment, surcharge, payout, FRM, or authenticator connectors
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectorVariant {
    Payment(ConnectorEnum),
    Surcharge(SurchargeConnectorEnum),
    Payout(PayoutConnectorEnum),
    Frm(FrmConnectorEnum),
    Authenticator(AuthenticatorConnectorEnum),
}

impl ConnectorVariant {
    /// Get the payment connector if this is a payment variant
    pub fn as_payment(&self) -> Option<ConnectorEnum> {
        match self {
            ConnectorVariant::Payment(conn) => Some(*conn),
            _ => None,
        }
    }

    /// Get the surcharge connector if this is a surcharge variant
    pub fn as_surcharge(&self) -> Option<SurchargeConnectorEnum> {
        match self {
            ConnectorVariant::Surcharge(conn) => Some(*conn),
            _ => None,
        }
    }

    /// Get the payout connector if this is a payout variant
    pub fn as_payout(&self) -> Option<PayoutConnectorEnum> {
        match self {
            ConnectorVariant::Payout(conn) => Some(*conn),
            _ => None,
        }
    }

    /// Get the FRM connector if this is a FRM variant
    pub fn as_frm(&self) -> Option<FrmConnectorEnum> {
        match self {
            ConnectorVariant::Frm(conn) => Some(*conn),
            _ => None,
        }
    }

    /// Get the authenticator connector if this is an authenticator variant
    pub fn as_authenticator(&self) -> Option<AuthenticatorConnectorEnum> {
        match self {
            ConnectorVariant::Authenticator(conn) => Some(*conn),
            _ => None,
        }
    }

    pub fn get_connector_name(&self) -> String {
        match self {
            ConnectorVariant::Payment(conn) => conn.to_string(),
            ConnectorVariant::Surcharge(conn) => conn.to_string(),
            ConnectorVariant::Payout(conn) => conn.to_string(),
            ConnectorVariant::Frm(conn) => conn.to_string(),
            ConnectorVariant::Authenticator(conn) => conn.to_string(),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Eq, PartialEq)]
pub struct PaymentId(pub String);

#[derive(Serialize, Deserialize, Debug, Clone, Eq, PartialEq)]
pub struct UpdateHistory {
    pub connector_mandate_id: Option<String>,
    pub payment_method_id: String,
    pub original_payment_id: Option<PaymentId>,
}

#[derive(Debug, serde::Deserialize, serde::Serialize, Clone, Eq, PartialEq)]
pub struct ConnectorMandateReferenceId {
    connector_mandate_id: Option<String>,
    payment_method_id: Option<String>,
    update_history: Option<Vec<UpdateHistory>>,
    mandate_metadata: Option<SecretSerdeValue>,
    connector_mandate_request_reference_id: Option<String>,
    network_transaction_id: Option<String>,
    transaction_link_id: Option<String>,
}

impl ConnectorMandateReferenceId {
    pub fn new(
        connector_mandate_id: Option<String>,
        payment_method_id: Option<String>,
        update_history: Option<Vec<UpdateHistory>>,
        mandate_metadata: Option<SecretSerdeValue>,
        connector_mandate_request_reference_id: Option<String>,
        network_transaction_id: Option<String>,
        transaction_link_id: Option<String>,
    ) -> Self {
        Self {
            connector_mandate_id,
            payment_method_id,
            update_history,
            mandate_metadata,
            connector_mandate_request_reference_id,
            network_transaction_id,
            transaction_link_id,
        }
    }

    pub fn get_connector_mandate_id(&self) -> Option<String> {
        self.connector_mandate_id.clone()
    }

    pub fn get_payment_method_id(&self) -> Option<&String> {
        self.payment_method_id.as_ref()
    }

    pub fn get_update_history(&self) -> Option<&Vec<UpdateHistory>> {
        self.update_history.as_ref()
    }

    pub fn get_mandate_metadata(&self) -> Option<SecretSerdeValue> {
        self.mandate_metadata.clone()
    }

    pub fn get_connector_mandate_request_reference_id(&self) -> Option<String> {
        self.connector_mandate_request_reference_id.clone()
    }

    pub fn get_network_transaction_id(&self) -> Option<String> {
        self.network_transaction_id.clone()
    }

    pub fn get_transaction_link_id(&self) -> Option<String> {
        self.transaction_link_id.clone()
    }
}

pub trait RawConnectorRequestResponse {
    fn set_raw_connector_response(&mut self, response: Option<Secret<String>>);
    fn get_raw_connector_response(&self) -> Option<Secret<String>>;
    fn set_raw_connector_request(&mut self, request: Option<Secret<String>>);
    fn get_raw_connector_request(&self) -> Option<Secret<String>>;
    fn set_typed_connector_response(
        &mut self,
        response: Option<common_utils::events::TypedConnectorResponse>,
    );
    fn get_typed_connector_response(&self)
        -> Option<&common_utils::events::TypedConnectorResponse>;
    fn set_typed_connector_request(&mut self, request: Option<String>);
    fn get_typed_connector_request(&self) -> Option<String>;
}

pub trait ConnectorResponseHeaders {
    fn set_connector_response_headers(&mut self, headers: Option<http::HeaderMap>);
    fn get_connector_response_headers(&self) -> Option<&http::HeaderMap>;
    fn get_connector_response_headers_as_map(&self) -> HashMap<String, String> {
        self.get_connector_response_headers()
            .map(|headers| {
                headers
                    .iter()
                    .filter_map(|(name, value)| {
                        value
                            .to_str()
                            .ok()
                            .map(|v| (name.to_string(), v.to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[derive(Debug, serde::Deserialize, serde::Serialize, Clone, Eq, PartialEq)]
pub struct NetworkTokenWithNTIRef {
    pub network_transaction_id: String,
    /// The Mastercard Transaction Link Identifier (TLID) provided by the card network during a CIT (Customer Initiated Transaction),
    /// when `setup_future_usage` is set to `off_session`.
    pub transaction_link_id: Option<String>,
    pub token_exp_month: Option<Secret<String>>,
    pub token_exp_year: Option<Secret<String>>,
}

#[derive(Eq, PartialEq, Debug, serde::Deserialize, serde::Serialize, Clone)]
pub enum MandateReferenceId {
    ConnectorMandateId(ConnectorMandateReferenceId), // mandate_id sent by connector
    NetworkMandateId(NetworkMandateIdRef), // network_txns_id sent by Issuer to connector, Used for PG agnostic mandate txns along with card data
    NetworkTokenWithNTI(NetworkTokenWithNTIRef), // network_txns_id sent by Issuer to connector, Used for PG agnostic mandate txns along with network token data
}

/// Scheme-level identifiers for PSP-agnostic MIT flows (raw card path).
#[derive(Debug, serde::Deserialize, serde::Serialize, Clone, Eq, PartialEq)]
pub struct NetworkMandateIdRef {
    pub network_transaction_id: String,
    /// The Mastercard Transaction Link Identifier (TLID) provided by the card network during a CIT (Customer Initiated Transaction),
    /// when `setup_future_usage` is set to `off_session`.
    pub transaction_link_id: Option<String>,
}

#[derive(Default, Eq, PartialEq, Debug, serde::Deserialize, serde::Serialize, Clone)]
pub struct MandateIds {
    pub mandate_id: Option<String>,
    pub mandate_reference_id: Option<MandateReferenceId>,
}

impl MandateIds {
    pub fn is_network_transaction_id_flow(&self) -> bool {
        matches!(
            self.mandate_reference_id,
            Some(MandateReferenceId::NetworkMandateId(_))
        )
    }

    pub fn new(mandate_id: String) -> Self {
        Self {
            mandate_id: Some(mandate_id),
            mandate_reference_id: None,
        }
    }

    pub fn get_connector_mandate_id(&self) -> Option<String> {
        match &self.mandate_reference_id {
            Some(MandateReferenceId::ConnectorMandateId(data)) => data.connector_mandate_id.clone(),
            Some(MandateReferenceId::NetworkMandateId(_))
            | Some(MandateReferenceId::NetworkTokenWithNTI(_))
            | None => None,
        }
    }

    pub fn get_connector_mandate_metadata(&self) -> Option<SecretSerdeValue> {
        match &self.mandate_reference_id {
            Some(MandateReferenceId::ConnectorMandateId(data)) => data.mandate_metadata.clone(),
            Some(MandateReferenceId::NetworkMandateId(_))
            | Some(MandateReferenceId::NetworkTokenWithNTI(_))
            | None => None,
        }
    }
}

/// Integrity-check settings applied when comparing the connector response with the request.
#[derive(Debug, Clone, Copy)]
pub struct IntegritySpecifications {
    /// When true, an amount mismatch between request and connector response is not treated
    /// as an integrity failure, in either direction. A currency mismatch still is.
    pub allow_amount_mismatch: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct PaymentsSyncData {
    pub connector_transaction_id: ResponseId,
    pub additional_connector_details: Option<AdditionalConnectorDetails>,
    /// Card funding type, preserved from the sync request for connectors that distinguish
    /// credit and debit transactions during recovery.
    pub card_type: Option<common_enums::CardType>,
    pub encoded_data: Option<String>,
    pub capture_method: Option<common_enums::CaptureMethod>,
    pub connector_feature_data: Option<SecretSerdeValue>,
    pub sync_type: SyncRequestType,
    pub mandate_id: Option<MandateIds>,
    pub payment_method_type: Option<PaymentMethodType>,
    pub payment_experience: Option<common_enums::PaymentExperience>,
    pub money: Money,
    pub all_keys_required: Option<bool>,
    pub integrity_object: Option<PaymentSynIntegrityObject>,
    /// When true, an amount mismatch between request and connector response is not an
    /// integrity failure, in either direction.
    pub integrity_specifications: Option<IntegritySpecifications>,
    /// Whether overcapture is enabled. When true, a connector-reported amount higher than
    /// the requested amount is not an integrity failure.
    pub is_overcapture_enabled: Option<bool>,
    /// Whether partial authorization is enabled. When true, a connector-reported amount lower
    /// than the requested amount is not an integrity failure.
    pub enable_partial_authorization: Option<bool>,
    pub split_payments: Option<SplitPaymentsDetails>,
    pub setup_future_usage: Option<common_enums::FutureUsage>,
    pub mandate_reference: Option<MandateReference>,
}

impl Default for PaymentsSyncData {
    fn default() -> Self {
        Self {
            connector_transaction_id: Default::default(),
            additional_connector_details: None,
            card_type: Default::default(),
            encoded_data: Default::default(),
            capture_method: Default::default(),
            connector_feature_data: Default::default(),
            sync_type: Default::default(),
            mandate_id: Default::default(),
            payment_method_type: Default::default(),
            payment_experience: Default::default(),
            money: common_utils::types::Money::from_minor_unit(
                MinorUnit::default(),
                Default::default(),
            ),
            all_keys_required: Default::default(),
            integrity_object: Default::default(),
            integrity_specifications: Default::default(),
            is_overcapture_enabled: Default::default(),
            enable_partial_authorization: Default::default(),
            split_payments: Default::default(),
            setup_future_usage: Default::default(),
            mandate_reference: Default::default(),
        }
    }
}

impl PaymentsSyncData {
    /// Returns true if payment should be automatically captured, false for manual capture.
    ///
    /// Maps capture methods to boolean intent:
    /// - Automatic/SequentialAutomatic/None → true (auto capture)
    /// - Manual/ManualMultiple/Scheduled → false (manual capture)
    ///
    /// Note: This is a pure getter, not a validation. Connectors that don't support
    /// specific capture methods should validate explicitly during request building.
    pub fn is_auto_capture(&self) -> bool {
        !matches!(
            self.capture_method,
            Some(common_enums::CaptureMethod::Manual)
                | Some(common_enums::CaptureMethod::ManualMultiple)
                | Some(common_enums::CaptureMethod::Scheduled)
        )
    }
    pub fn get_connector_transaction_id(&self) -> CustomResult<String, IntegrationError> {
        match self.connector_transaction_id.clone() {
            ResponseId::ConnectorTransactionId(txn_id) => Ok(txn_id),
            _ => Err(errors::ValidationError::IncorrectValueProvided {
                field_name: "connector_transaction_id",
            })
            .attach_printable("Expected connector transaction ID not found")
            .change_context(IntegrationError::MissingConnectorTransactionID {
                context: Default::default(),
            })?,
        }
    }
    pub fn is_mandate_payment(&self) -> bool {
        matches!(
            self.setup_future_usage,
            Some(common_enums::FutureUsage::OffSession)
        )
    }
}
/// Settlement phase reported by the connector on PSync. Mirrors the proto enum
/// `SettlementStatus`. Distinct from `AttemptStatus` which collapses
/// Authorized + Settled into `Charged`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettlementStatus {
    /// Connector emits the field but the txn is in neither Settled nor
    /// Not-Settled phase (e.g. PACO Voided / Refunded / Failed / Pending).
    Unspecified,
    /// Funds finalised — Refund is the valid reversal.
    Settled,
    /// Authorised only, settlement pending — Void is the valid reversal.
    NotSettled,
}

/// Connector's reported status: the raw code, message and reason as returned.
#[derive(Debug, Clone, Default)]
pub struct RawConnectorStatus {
    pub code: Option<String>,
    pub message: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PaymentFlowData {
    pub merchant_id: common_utils::id_type::MerchantId,
    pub customer_id: Option<CustomerId>,
    pub connector_customer: Option<String>,
    pub payment_id: String,
    pub attempt_id: String,
    pub status: AttemptStatus,
    pub payment_method: PaymentMethod,
    pub payment_method_type: Option<PaymentMethodType>,
    pub description: Option<String>,
    pub return_url: Option<String>,
    pub address: payment_address::PaymentAddress,
    pub auth_type: AuthenticationType,
    pub connector_feature_data: Option<SecretSerdeValue>,
    pub captured_money: Option<Money>,
    pub capturable_money: Option<Money>,
    pub money: Option<Money>,
    pub access_token: Option<ServerAuthenticationTokenResponseData>,
    pub session_token: Option<String>,
    pub reference_id: Option<String>,
    pub connector_order_id: Option<String>,
    pub preprocessing_id: Option<String>,
    ///for switching between two different versions of the same connector
    pub connector_api_version: Option<String>,
    /// Contains a reference ID that should be sent in the connector request
    pub connector_request_reference_id: String,
    pub test_mode: Option<bool>,
    pub connector_http_status_code: Option<u16>,
    pub connector_response_headers: Option<http::HeaderMap>,
    pub external_latency: Option<u128>,
    pub connectors: Arc<Connectors>,
    pub raw_connector_response: Option<Secret<String>>,
    pub typed_connector_response: Option<common_utils::events::TypedConnectorResponse>,
    pub raw_connector_request: Option<Secret<String>>,
    pub typed_connector_request: Option<String>,
    pub vault_headers: Option<HashMap<String, Secret<String>>>,
    /// This field is used to store various data regarding the response from connector
    pub connector_response: Option<ConnectorResponseData>,
    pub recurring_mandate_payment_data: Option<RecurringMandatePaymentData>,
    pub order_details: Option<Vec<payment_address::OrderDetailsWithAmount>>,
    /// Stores the authorized amount in case of partial authorization.
    pub authorized_money: Option<Money>,
    pub l2_l3_data: Option<Box<L2L3Data>>,
    /// Request ID generated by the caller system for the connector's API call.
    /// Required by connectors (e.g. 2C2P PACO) that demand a per-request
    /// idempotency token on their wire envelope.
    pub merchant_request_id: Option<String>,
    pub sender_payment_instrument_id: Option<String>,
    pub connector_returned_payment_method_details: Option<PaymentMethodData<DefaultPCIHolder>>,
    /// Settlement phase reported by the connector.
    /// Lives on PaymentFlowData (not PaymentsSyncData) so other flows can
    /// populate it in the future if a connector starts reporting settlement state on authorize, capture, etc.
    pub settlement_status: Option<SettlementStatus>,
    /// Raw status the connector returned (code/message/reason).
    pub raw_connector_status: Option<RawConnectorStatus>,
}

impl PaymentFlowData {
    pub fn set_status(&mut self, status: AttemptStatus) {
        self.status = status;
    }

    /// Set `status` for a specific flow, validating at runtime that the status is in
    /// the flow's `ALLOWED` set.  Prefer this over `set_status` in connector response
    /// handlers — it prevents cross-flow status leaks (e.g. Capture returning `Voided`).
    ///
    /// Returns `Err` if `status` is not allowed for `F`.
    pub fn set_status_for_flow<F: crate::flow_status::FlowStatusRules>(
        mut self,
        status: AttemptStatus,
    ) -> Result<Self, crate::ConnectorError> {
        if crate::flow_status::const_contains(F::ALLOWED, status) {
            self.status = status;
            Ok(self)
        } else {
            Err(
                crate::ConnectorError::response_handling_failed_http_status_unknown_with_context(
                    Some(format!(
                        "status {:?} is not allowed in flow {}",
                        status,
                        F::NAME,
                    )),
                ),
            )
        }
    }

    pub fn get_currency(&self) -> Option<common_enums::Currency> {
        self.money.as_ref().map(|money| money.currency())
    }

    pub fn get_merchant_request_id(&self) -> Result<String, Error> {
        self.merchant_request_id
            .clone()
            .ok_or_else(missing_field_err("merchant_request_id"))
    }

    pub fn get_billing(&self) -> Result<&Address, Error> {
        self.address
            .get_payment_method_billing()
            .ok_or_else(missing_field_err("billing"))
    }

    pub fn get_billing_country(&self) -> Result<common_enums::CountryAlpha2, Error> {
        self.address
            .get_payment_method_billing()
            .and_then(|a| a.address.as_ref())
            .and_then(|ad| ad.country)
            .ok_or_else(missing_field_err(
                "payment_method_data.billing.address.country",
            ))
    }

    pub fn get_billing_phone(&self) -> Result<&PhoneDetails, Error> {
        self.address
            .get_payment_method_billing()
            .and_then(|a| a.phone.as_ref())
            .ok_or_else(missing_field_err("billing.phone"))
    }

    pub fn get_optional_billing(&self) -> Option<&Address> {
        self.address.get_payment_method_billing()
    }

    pub fn get_optional_payment_billing(&self) -> Option<&Address> {
        self.address.get_payment_billing()
    }

    pub fn get_optional_shipping(&self) -> Option<&Address> {
        self.address.get_shipping()
    }

    pub fn get_optional_shipping_first_name(&self) -> Option<Secret<String>> {
        self.address.get_shipping().and_then(|shipping_address| {
            shipping_address
                .clone()
                .address
                .and_then(|shipping_details| shipping_details.first_name)
        })
    }

    pub fn get_optional_shipping_last_name(&self) -> Option<Secret<String>> {
        self.address.get_shipping().and_then(|shipping_address| {
            shipping_address
                .clone()
                .address
                .and_then(|shipping_details| shipping_details.last_name)
        })
    }

    pub fn get_optional_shipping_line1(&self) -> Option<Secret<String>> {
        self.address.get_shipping().and_then(|shipping_address| {
            shipping_address
                .clone()
                .address
                .and_then(|shipping_details| shipping_details.line1)
        })
    }

    pub fn get_optional_shipping_line2(&self) -> Option<Secret<String>> {
        self.address.get_shipping().and_then(|shipping_address| {
            shipping_address
                .clone()
                .address
                .and_then(|shipping_details| shipping_details.line2)
        })
    }

    pub fn get_optional_shipping_city(&self) -> Option<Secret<String>> {
        self.address.get_shipping().and_then(|shipping_address| {
            shipping_address
                .clone()
                .address
                .and_then(|shipping_details| shipping_details.city)
        })
    }

    pub fn get_optional_shipping_state(&self) -> Option<Secret<String>> {
        self.address.get_shipping().and_then(|shipping_address| {
            shipping_address
                .clone()
                .address
                .and_then(|shipping_details| shipping_details.get_optional_state())
        })
    }

    pub fn get_optional_shipping_full_name(&self) -> Option<Secret<String>> {
        self.get_optional_shipping()
            .and_then(|shipping_details| shipping_details.address.as_ref())
            .and_then(|shipping_address| shipping_address.get_optional_full_name())
    }

    pub fn get_optional_shipping_country(&self) -> Option<common_enums::CountryAlpha2> {
        self.address.get_shipping().and_then(|shipping_address| {
            shipping_address
                .clone()
                .address
                .and_then(|shipping_details| shipping_details.country)
        })
    }

    pub fn get_optional_shipping_zip(&self) -> Option<Secret<String>> {
        self.address.get_shipping().and_then(|shipping_address| {
            shipping_address
                .clone()
                .address
                .and_then(|shipping_details| shipping_details.zip)
        })
    }

    pub fn get_optional_shipping_email(&self) -> Option<Email> {
        self.address
            .get_shipping()
            .and_then(|shipping_address| shipping_address.clone().email)
    }

    pub fn get_optional_shipping_phone_number(&self) -> Option<Secret<String>> {
        self.address
            .get_shipping()
            .and_then(|shipping_address| shipping_address.clone().phone)
            .and_then(|phone_details| phone_details.get_number_with_country_code().ok())
    }

    pub fn get_optional_shipping_line3(&self) -> Option<Secret<String>> {
        self.address.get_shipping().and_then(|shipping_address| {
            shipping_address
                .clone()
                .address
                .and_then(|shipping_details| shipping_details.line3)
        })
    }

    pub fn get_description(&self) -> Result<String, Error> {
        self.description
            .clone()
            .ok_or_else(missing_field_err("description"))
    }
    pub fn get_billing_address(&self) -> Result<&AddressDetails, Error> {
        self.address
            .get_payment_method_billing()
            .as_ref()
            .and_then(|a| a.address.as_ref())
            .ok_or_else(missing_field_err("billing.address"))
    }

    pub fn get_billing_address_from_payment_address(&self) -> Result<&AddressDetails, Error> {
        self.address
            .get_payment_billing()
            .as_ref()
            .and_then(|a| a.address.as_ref())
            .ok_or_else(missing_field_err("billing.address"))
    }

    pub fn get_connector_feature_data(&self) -> Result<SecretSerdeValue, Error> {
        self.connector_feature_data
            .clone()
            .ok_or_else(missing_field_err("connector_feature_data"))
    }

    pub fn get_connector_meta(&self) -> Result<SecretSerdeValue, Error> {
        self.get_connector_feature_data()
    }

    pub fn get_session_token(&self) -> Result<String, Error> {
        self.session_token
            .clone()
            .ok_or_else(missing_field_err("session_token"))
    }

    pub fn get_access_token(&self) -> Result<String, Error> {
        self.access_token
            .as_ref()
            .map(|token_data| token_data.access_token.clone().expose())
            .ok_or_else(missing_field_err("access_token"))
    }

    pub fn get_access_token_data(&self) -> Result<ServerAuthenticationTokenResponseData, Error> {
        self.access_token
            .clone()
            .ok_or_else(missing_field_err("access_token"))
    }

    pub fn set_access_token(
        mut self,
        access_token: Option<ServerAuthenticationTokenResponseData>,
    ) -> Self {
        self.access_token = access_token;
        self
    }

    pub fn get_billing_first_name(&self) -> Result<Secret<String>, Error> {
        self.address
            .get_payment_method_billing()
            .and_then(|billing_address| {
                billing_address
                    .clone()
                    .address
                    .and_then(|billing_details| billing_details.first_name.clone())
            })
            .ok_or_else(missing_field_err(
                "payment_method_data.billing.address.first_name",
            ))
    }

    pub fn get_billing_full_name(&self) -> Result<Secret<String>, Error> {
        self.get_optional_billing()
            .and_then(|billing_details| billing_details.address.as_ref())
            .and_then(|billing_address| billing_address.get_optional_full_name())
            .ok_or_else(missing_field_err(
                "payment_method_data.billing.address.first_name",
            ))
    }

    pub fn get_billing_last_name(&self) -> Result<Secret<String>, Error> {
        self.address
            .get_payment_method_billing()
            .and_then(|billing_address| {
                billing_address
                    .clone()
                    .address
                    .and_then(|billing_details| billing_details.last_name.clone())
            })
            .ok_or_else(missing_field_err(
                "payment_method_data.billing.address.last_name",
            ))
    }

    pub fn get_billing_line1(&self) -> Result<Secret<String>, Error> {
        self.address
            .get_payment_method_billing()
            .and_then(|billing_address| {
                billing_address
                    .clone()
                    .address
                    .and_then(|billing_details| billing_details.line1.clone())
            })
            .ok_or_else(missing_field_err(
                "payment_method_data.billing.address.line1",
            ))
    }
    pub fn get_billing_city(&self) -> Result<Secret<String>, Error> {
        self.address
            .get_payment_method_billing()
            .and_then(|billing_address| {
                billing_address
                    .clone()
                    .address
                    .and_then(|billing_details| billing_details.city)
            })
            .ok_or_else(missing_field_err(
                "payment_method_data.billing.address.city",
            ))
    }

    pub fn get_billing_line2(&self) -> Result<Secret<String>, Error> {
        self.address
            .get_payment_method_billing()
            .and_then(|billing_address| {
                billing_address
                    .clone()
                    .address
                    .and_then(|billing_details| billing_details.line2)
            })
            .ok_or_else(missing_field_err(
                "payment_method_data.billing.address.line2",
            ))
    }

    pub fn get_billing_line3(&self) -> Result<Secret<String>, Error> {
        self.address
            .get_payment_method_billing()
            .and_then(|billing_address| {
                billing_address
                    .clone()
                    .address
                    .and_then(|billing_details| billing_details.line3)
            })
            .ok_or_else(missing_field_err(
                "payment_method_data.billing.address.line3",
            ))
    }

    pub fn get_billing_state(&self) -> Result<Secret<String>, Error> {
        self.address
            .get_payment_method_billing()
            .and_then(|billing_address| {
                billing_address
                    .clone()
                    .address
                    .and_then(|billing_details| billing_details.get_optional_state())
            })
            .ok_or_else(missing_field_err(
                "payment_method_data.billing.address.state",
            ))
    }

    pub fn get_billing_zip(&self) -> Result<Secret<String>, Error> {
        self.address
            .get_payment_method_billing()
            .and_then(|billing_address| {
                billing_address
                    .clone()
                    .address
                    .and_then(|billing_details| billing_details.zip)
            })
            .ok_or_else(missing_field_err("payment_method_data.billing.address.zip"))
    }

    pub fn get_billing_email(&self) -> Result<Email, Error> {
        self.address
            .get_payment_method_billing()
            .and_then(|billing_address| billing_address.email.clone())
            .ok_or_else(missing_field_err("payment_method_data.billing.email"))
    }

    pub fn get_billing_phone_number(&self) -> Result<Secret<String>, Error> {
        self.address
            .get_payment_method_billing()
            .and_then(|billing_address| billing_address.clone().phone)
            .map(|phone_details| phone_details.get_number_with_country_code())
            .transpose()?
            .ok_or_else(missing_field_err("payment_method_data.billing.phone"))
    }

    pub fn get_optional_billing_line1(&self) -> Option<Secret<String>> {
        self.address
            .get_payment_method_billing()
            .and_then(|billing_address| {
                billing_address
                    .clone()
                    .address
                    .and_then(|billing_details| billing_details.line1)
            })
    }

    pub fn get_optional_billing_line2(&self) -> Option<Secret<String>> {
        self.address
            .get_payment_method_billing()
            .and_then(|billing_address| {
                billing_address
                    .clone()
                    .address
                    .and_then(|billing_details| billing_details.line2)
            })
    }

    pub fn get_optional_billing_line3(&self) -> Option<Secret<String>> {
        self.address
            .get_payment_method_billing()
            .and_then(|billing_address| {
                billing_address
                    .clone()
                    .address
                    .and_then(|billing_details| billing_details.line3)
            })
    }

    pub fn get_optional_billing_city(&self) -> Option<Secret<String>> {
        self.address
            .get_payment_method_billing()
            .and_then(|billing_address| {
                billing_address
                    .clone()
                    .address
                    .and_then(|billing_details| billing_details.city)
            })
    }

    pub fn get_optional_billing_country(&self) -> Option<common_enums::CountryAlpha2> {
        self.address
            .get_payment_method_billing()
            .and_then(|billing_address| {
                billing_address
                    .clone()
                    .address
                    .and_then(|billing_details| billing_details.country)
            })
    }

    pub fn get_optional_billing_zip(&self) -> Option<Secret<String>> {
        self.address
            .get_payment_method_billing()
            .and_then(|billing_address| {
                billing_address
                    .clone()
                    .address
                    .and_then(|billing_details| billing_details.zip)
            })
    }

    pub fn get_optional_billing_state(&self) -> Option<Secret<String>> {
        self.address
            .get_payment_method_billing()
            .and_then(|billing_address| {
                billing_address
                    .clone()
                    .address
                    .and_then(|billing_details| billing_details.get_optional_state())
            })
    }

    pub fn get_optional_billing_state_code_or_name(&self) -> Option<Secret<String>> {
        self.address
            .get_payment_method_billing()
            .and_then(|billing_address| billing_address.address.as_ref())
            .and_then(|billing_details| billing_details.state.as_ref())
            .and_then(crate::payment_address::StateDetails::code_or_name)
            .cloned()
    }

    pub fn get_optional_billing_state_code_iso(&self) -> Option<Secret<String>> {
        self.address
            .get_payment_method_billing()
            .and_then(|billing_address| billing_address.address.as_ref())
            .and_then(|billing_details| billing_details.get_optional_state_code_iso())
    }

    pub fn get_optional_billing_first_name(&self) -> Option<Secret<String>> {
        self.address
            .get_payment_method_billing()
            .and_then(|billing_address| {
                billing_address
                    .clone()
                    .address
                    .and_then(|billing_details| billing_details.first_name)
            })
    }

    pub fn get_optional_billing_last_name(&self) -> Option<Secret<String>> {
        self.address
            .get_payment_method_billing()
            .and_then(|billing_address| {
                billing_address
                    .clone()
                    .address
                    .and_then(|billing_details| billing_details.last_name)
            })
    }

    pub fn get_optional_billing_phone_number(&self) -> Option<Secret<String>> {
        self.address
            .get_payment_method_billing()
            .and_then(|billing_address| {
                billing_address
                    .clone()
                    .phone
                    .and_then(|phone_data| phone_data.number)
            })
    }

    /// The dialling code on the payment-method billing phone.
    pub fn get_optional_billing_phone_country_code(&self) -> Option<String> {
        self.address
            .get_payment_method_billing()
            .and_then(|address| {
                address
                    .phone
                    .as_ref()
                    .and_then(|phone| phone.country_code.clone())
            })
    }

    pub fn get_optional_billing_email(&self) -> Option<Email> {
        self.address
            .get_payment_method_billing()
            .and_then(|billing_address| billing_address.clone().email)
    }

    // ── Shipping-with-billing-fallback helpers ──────────────────────────────
    // `get_optional_shipping_or_billing_*` → Option  (chain further fallbacks as needed)
    // `get_shipping_or_billing_*`          → Result  (error is owned here; callers just use `?`)

    pub fn get_optional_shipping_or_billing_country(&self) -> Option<common_enums::CountryAlpha2> {
        self.get_optional_shipping_country()
            .or_else(|| self.get_optional_billing_country())
    }

    pub fn get_shipping_or_billing_country(&self) -> Result<common_enums::CountryAlpha2, Error> {
        self.get_optional_shipping_or_billing_country()
            .ok_or_else(missing_field_err("shipping_or_billing.address.country"))
    }

    pub fn get_optional_shipping_or_billing_first_name(&self) -> Option<Secret<String>> {
        self.get_optional_shipping_first_name()
            .or_else(|| self.get_optional_billing_first_name())
    }

    pub fn get_shipping_or_billing_first_name(&self) -> Result<Secret<String>, Error> {
        self.get_optional_shipping_or_billing_first_name()
            .ok_or_else(missing_field_err("shipping_or_billing.address.first_name"))
    }

    pub fn get_optional_shipping_or_billing_last_name(&self) -> Option<Secret<String>> {
        self.get_optional_shipping_last_name()
            .or_else(|| self.get_optional_billing_last_name())
    }

    pub fn get_shipping_or_billing_last_name(&self) -> Result<Secret<String>, Error> {
        self.get_optional_shipping_or_billing_last_name()
            .ok_or_else(missing_field_err("shipping_or_billing.address.last_name"))
    }

    // Same as `get_shipping_or_billing_phone_number` but doesn't require country code.
    // Uses `phone.number` directly instead of `get_number_with_country_code()`.
    pub fn get_optional_shipping_phone_number_plain(&self) -> Option<Secret<String>> {
        self.address
            .get_shipping()
            .and_then(|shipping_address| shipping_address.clone().phone)
            .and_then(|phone_details| phone_details.number)
    }

    pub fn get_optional_shipping_or_billing_phone_number_plain(&self) -> Option<Secret<String>> {
        self.get_optional_shipping_phone_number_plain()
            .or_else(|| self.get_optional_billing_phone_number())
    }

    pub fn get_shipping_or_billing_phone_number_plain(&self) -> Result<Secret<String>, Error> {
        self.get_optional_shipping_or_billing_phone_number_plain()
            .ok_or_else(missing_field_err("shipping_or_billing.phone"))
    }

    pub fn get_optional_shipping_or_billing_line1(&self) -> Option<Secret<String>> {
        self.get_optional_shipping_line1()
            .or_else(|| self.get_optional_billing_line1())
    }

    pub fn get_optional_shipping_or_billing_city(&self) -> Option<Secret<String>> {
        self.get_optional_shipping_city()
            .or_else(|| self.get_optional_billing_city())
    }

    // ── String-converting helpers ───────────────────────────────────────────
    // For connector structs that store address fields as plain `String`
    // (not `Secret<String>`), these hide the `.peek().to_string()` /
    // `.to_string()` + `.unwrap_or_default()` at every call site.

    pub fn get_optional_shipping_or_billing_line1_string(&self) -> String {
        self.get_optional_shipping_or_billing_line1()
            .map(|l| l.expose())
            .unwrap_or_default()
    }

    pub fn get_optional_shipping_or_billing_city_string(&self) -> String {
        self.get_optional_shipping_or_billing_city()
            .map(|c| c.expose())
            .unwrap_or_default()
    }

    pub fn get_optional_shipping_or_billing_country_string(&self) -> String {
        self.get_optional_shipping_or_billing_country()
            .map(|c| c.to_string())
            .unwrap_or_default()
    }

    pub fn to_connector_meta<T>(&self) -> Result<T, Error>
    where
        T: serde::de::DeserializeOwned,
    {
        self.get_connector_meta()?
            .parse_value(std::any::type_name::<T>())
            .change_context(IntegrationError::NoConnectorMetaData {
                context: Default::default(),
            })
    }

    pub fn is_three_ds(&self) -> bool {
        matches!(self.auth_type, AuthenticationType::ThreeDs)
    }

    pub fn get_shipping_address(&self) -> Result<&AddressDetails, Error> {
        self.address
            .get_shipping()
            .and_then(|a| a.address.as_ref())
            .ok_or_else(missing_field_err("shipping.address"))
    }

    pub fn get_shipping_address_with_phone_number(&self) -> Result<&Address, Error> {
        self.address
            .get_shipping()
            .ok_or_else(missing_field_err("shipping"))
    }

    pub fn get_customer_id(&self) -> Result<CustomerId, Error> {
        self.customer_id
            .to_owned()
            .ok_or_else(missing_field_err("customer_id"))
    }
    pub fn get_connector_customer_id(&self) -> Result<String, Error> {
        self.connector_customer
            .to_owned()
            .ok_or_else(missing_field_err("connector_customer_id"))
    }
    pub fn get_preprocessing_id(&self) -> Result<String, Error> {
        self.preprocessing_id
            .to_owned()
            .ok_or_else(missing_field_err("preprocessing_id"))
    }

    pub fn get_reference_id(&self) -> Result<String, Error> {
        self.reference_id
            .to_owned()
            .ok_or_else(missing_field_err("merchant_order_id"))
    }

    pub fn get_optional_billing_full_name(&self) -> Option<Secret<String>> {
        self.get_optional_billing()
            .and_then(|billing_details| billing_details.address.as_ref())
            .and_then(|billing_address| billing_address.get_optional_full_name())
    }

    /// Resolves the cardholder name: the name on the card, else the billing full name.
    pub fn get_card_holder_name(
        &self,
        card_holder_name: Option<&Secret<String>>,
    ) -> Result<Secret<String>, Error> {
        card_holder_name
            .filter(|name| !name.peek().trim().is_empty())
            .cloned()
            .or_else(|| self.get_optional_billing_full_name())
            .ok_or_else(missing_field_err("card.card_holder_name"))
    }

    pub fn set_order_reference_id(mut self, reference_id: Option<String>) -> Self {
        if reference_id.is_some() && self.reference_id.is_none() {
            self.reference_id = reference_id;
        }
        self
    }
    pub fn set_session_token_id(mut self, session_token_id: Option<String>) -> Self {
        if session_token_id.is_some() && self.session_token.is_none() {
            self.session_token = session_token_id;
        }
        self
    }
    pub fn set_connector_customer_id(mut self, connector_customer_id: Option<String>) -> Self {
        if connector_customer_id.is_some() && self.connector_customer.is_none() {
            self.connector_customer = connector_customer_id;
        }
        self
    }

    pub fn set_access_token_id(mut self, access_token_id: Option<String>) -> Self {
        if let (Some(token_id), None) = (access_token_id, &self.access_token) {
            self.access_token = Some(ServerAuthenticationTokenResponseData {
                access_token: token_id.into(),
                token_type: None,
                expires_in: None,
            });
        }
        self
    }

    pub fn get_return_url(&self) -> Option<String> {
        self.return_url.clone()
    }

    // Helper methods for additional headers
    pub fn get_header(&self, key: &str) -> Option<&Secret<String>> {
        self.vault_headers.as_ref().and_then(|h| h.get(key))
    }

    pub fn get_optional_payment_billing_full_name(&self) -> Option<Secret<String>> {
        self.get_optional_payment_billing()
            .and_then(|billing_details| billing_details.address.as_ref())
            .and_then(|billing_address| billing_address.get_optional_full_name())
    }

    pub fn get_payment_billing_full_name(&self) -> Result<Secret<String>, Error> {
        self.get_optional_payment_billing()
            .and_then(|billing_details| billing_details.address.as_ref())
            .and_then(|billing_address| billing_address.get_optional_full_name())
            .ok_or_else(missing_field_err("address.billing first_name & last_name"))
    }

    pub fn get_recurring_mandate_payment_data(&self) -> Result<RecurringMandatePaymentData, Error> {
        self.recurring_mandate_payment_data
            .to_owned()
            .ok_or_else(missing_field_err("recurring_mandate_payment_data"))
    }
}

impl RawConnectorRequestResponse for PaymentFlowData {
    fn set_raw_connector_response(&mut self, response: Option<Secret<String>>) {
        self.raw_connector_response = response;
    }

    fn get_raw_connector_response(&self) -> Option<Secret<String>> {
        self.raw_connector_response.clone()
    }

    fn get_raw_connector_request(&self) -> Option<Secret<String>> {
        self.raw_connector_request.clone()
    }

    fn set_raw_connector_request(&mut self, request: Option<Secret<String>>) {
        self.raw_connector_request = request;
    }

    fn set_typed_connector_response(
        &mut self,
        response: Option<common_utils::events::TypedConnectorResponse>,
    ) {
        self.typed_connector_response = response;
    }

    fn get_typed_connector_response(
        &self,
    ) -> Option<&common_utils::events::TypedConnectorResponse> {
        self.typed_connector_response.as_ref()
    }

    fn set_typed_connector_request(&mut self, request: Option<String>) {
        self.typed_connector_request = request;
    }

    fn get_typed_connector_request(&self) -> Option<String> {
        self.typed_connector_request.clone()
    }
}

impl ConnectorResponseHeaders for PaymentFlowData {
    fn set_connector_response_headers(&mut self, headers: Option<http::HeaderMap>) {
        self.connector_response_headers = headers;
    }

    fn get_connector_response_headers(&self) -> Option<&http::HeaderMap> {
        self.connector_response_headers.as_ref()
    }
}

/// Data from the original authorization that a subsequent transaction (capture, void, reversal) must send back.
/// Named for the card network rule (Visa, Mastercard) that subsequent transactions repeat the original authorization's data.
#[derive(Debug, Clone, Default)]
pub struct OriginalAuthorizationData {
    /// Network transaction id returned on the authorization.
    pub network_transaction_id: Option<String>,
    /// Network transaction link id returned on the authorization (e.g. Mastercard TLID).
    pub network_transaction_link_id: Option<String>,
    /// Payment method details saved from the authorization (auth code, payment checks).
    pub additional_payment_data: Option<AdditionalPaymentData>,
    /// Future usage the authorization was sent with, to tell whether it was a customer-initiated mandate.
    pub setup_future_usage: Option<common_enums::FutureUsage>,
    /// Customer acceptance given on the authorization.
    pub customer_acceptance: Option<CustomerAcceptance>,
    /// MIT category the authorization declared, for card-on-file schedule indicators.
    pub mit_category: Option<common_enums::MitCategory>,
    /// Whether the authorization was a merchant-initiated charge on a stored credential.
    pub off_session: Option<bool>,
    /// Whether the authorization used a stored credential (e.g. a saved card).
    pub is_stored_credential: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct PaymentVoidData {
    pub payment_method_data:
        Option<payment_method_data::PaymentMethodData<payment_method_data::DefaultPCIHolder>>,
    pub connector_transaction_id: String,
    pub cancellation_reason: Option<String>,
    pub integrity_object: Option<PaymentVoidIntegrityObject>,
    pub raw_connector_response: Option<String>,
    pub browser_info: Option<BrowserInformation>,
    pub money: Option<Money>,
    pub currency: Option<Currency>,
    pub connector_feature_data: Option<SecretSerdeValue>,
    pub metadata: Option<SecretSerdeValue>,
    pub merchant_order_id: Option<String>,
    pub split_payments: Option<SplitPaymentsDetails>,
    /// Data from the original authorization this Void cancels.
    pub original_authorization_data: Option<OriginalAuthorizationData>,
}

impl PaymentVoidData {
    // fn get_amount(&self) -> Result<i64, Error> {
    //     self.amount.ok_or_else(missing_field_err("amount"))
    // }
    // fn get_currency(&self) -> Result<common_enums::Currency, Error> {
    //     self.currency.ok_or_else(missing_field_err("currency"))
    // }
    pub fn get_cancellation_reason(&self) -> Result<String, Error> {
        self.cancellation_reason
            .clone()
            .ok_or_else(missing_field_err("cancellation_reason"))
    }
    // fn get_browser_info(&self) -> Result<BrowserInformation, Error> {
    //     self.browser_info
    //         .clone()
    //         .ok_or_else(missing_field_err("browser_info"))
    // }
    pub fn get_optional_language_from_browser_info(&self) -> Option<String> {
        self.browser_info
            .clone()
            .and_then(|browser_info| browser_info.language)
    }
    pub fn get_ip_address_as_optional(&self) -> Option<Secret<String, IpAddress>> {
        self.browser_info.clone().and_then(|browser_info| {
            browser_info
                .ip_address
                .map(|ip| Secret::new(ip.to_string()))
        })
    }

    pub fn get_ip_address(&self) -> Result<Secret<String, IpAddress>, Error> {
        self.get_ip_address_as_optional()
            .ok_or_else(missing_field_err("browser_info.ip_address"))
    }
}

#[derive(Debug, Clone)]
pub struct PaymentMethodEligibilityData {
    /// Order amount and currency.
    pub money: common_utils::types::Money,
    /// Customer details (phone, email, name, etc.) for eligibility check.
    pub customer: Option<CustomerInfo>,
    /// Connector-issued payment method ID (e.g. wallet number) being checked,
    /// when known. Mirrors `GetPaymentMethodData`'s identifier so connectors
    /// can reuse the same lookup as `GetPaymentMethod`.
    pub connector_payment_method_id: Option<String>,
    /// Tokenized payment-method reference.
    pub payment_method_token: Option<String>,
    /// Market/country the eligibility check is for. BNPL eligibility is
    /// country-gated, so connectors operating per-market rely on this.
    /// (Billing/shipping address and order line items are carried on the
    /// flow-level `PaymentFlowData`, consistent with the Authorize flow.)
    pub country_code: Option<common_enums::CountryAlpha2>,
    /// Payment methods to check, as the wire enum echoed back verbatim (so
    /// `Credit`/`Debit` aren't collapsed as the domain enum would). Never empty.
    pub payment_method_types: Vec<grpc_api_types::payments::PaymentMethodType>,
    /// description/language hint for connector-rendered eligibility messaging.
    pub description: Option<String>,
    /// Connector-specific extras that don't have a first-class field.
    pub metadata: Option<SecretSerdeValue>,
    /// Connector-specific feature data (JSON blob) for the transaction.
    pub connector_feature_data: Option<SecretSerdeValue>,
    /// Sandbox/test mode flag (true for test environment).
    pub test_mode: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct PaymentMethodEligibilityResponse {
    /// Per-payment-method eligibility verdicts, one per requested payment
    /// method. Connectors that make a single PM-agnostic processor call fan the
    /// same verdict across every requested payment method.
    pub results: Vec<PMEligibility>,
    pub status_code: u32,
}

/// Eligibility verdict for a single payment method.
#[derive(Debug, Clone)]
pub struct PMEligibility {
    /// The payment method this verdict is for (wire enum, echoed verbatim).
    pub payment_method_type: grpc_api_types::payments::PaymentMethodType,
    /// Eligibility verdict for this payment method.
    pub eligibility: common_enums::EligibilityStatus,
    /// Reason/error details for this payment method (e.g. why it is
    /// ineligible). `None` when eligible or when the connector gives no reason.
    pub error_info: Option<EligibilityErrorInfo>,
    /// Payment method details resolved as part of the eligibility check (e.g.
    /// wallet/gift-card balance and items), when the connector call that
    /// determines eligibility also returns them.
    pub payment_method_details: Option<payment_method_data::PaymentMethodDetails>,
}

/// Lightweight per-payment-method error/reason, mapped to the proto
/// `ErrorInfo.connector_details` in the response generator.
#[derive(Debug, Clone)]
pub struct EligibilityErrorInfo {
    pub code: String,
    pub message: String,
    pub reason: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PaymentsCancelPostCaptureData {
    pub connector_transaction_id: String,
    pub money: Option<Money>,
    pub cancellation_reason: Option<String>,
    pub integrity_object: Option<PaymentVoidPostCaptureIntegrityObject>,
    pub raw_connector_response: Option<String>,
    pub browser_info: Option<BrowserInformation>,
    pub payment_method_data: Option<PaymentMethodData<DefaultPCIHolder>>,
    /// Capture method of the original payment being reversed.
    pub capture_method: Option<common_enums::CaptureMethod>,
    /// Data from the original authorization this reversal cancels.
    pub original_authorization_data: Option<OriginalAuthorizationData>,
}

impl PaymentsCancelPostCaptureData {
    pub fn get_cancellation_reason(&self) -> Result<String, Error> {
        self.cancellation_reason
            .clone()
            .ok_or_else(missing_field_err("cancellation_reason"))
    }

    pub fn get_optional_language_from_browser_info(&self) -> Option<String> {
        self.browser_info
            .clone()
            .and_then(|browser_info| browser_info.language)
    }
}

#[derive(Debug, Clone)]
pub struct PaymentsAuthorizeData<T: PaymentMethodDataTypes> {
    pub payment_method_data: PaymentMethodData<T>,
    /// total amount (original_amount + surcharge_amount + tax_on_surcharge_amount)
    /// If connector supports separate field for surcharge amount, consider using below functions defined on `PaymentsAuthorizeData` to fetch original amount and surcharge amount separately
    /// ```text
    /// get_original_amount()
    /// get_surcharge_amount()
    /// get_tax_on_surcharge_amount()
    /// get_total_surcharge_amount() // returns surcharge_amount + tax_on_surcharge_amount
    /// ```
    pub money: Money,
    pub order_tax_amount: Option<MinorUnit>,
    pub surcharge_money: Option<Money>,
    pub email: Option<Email>,
    pub customer_document_details: Option<CustomerDocumentDetails>,
    /// The customer's date of birth, from `Customer.date_of_birth` on the gRPC request.
    /// Connectors that need another shape (Ilixium's `ddmmyyyy`) reformat it themselves.
    pub customer_date_of_birth: Option<Secret<time::Date>>,
    pub customer_name: Option<String>,
    pub currency: Currency,
    pub confirm: bool,
    pub billing_descriptor: Option<BillingDescriptor>,
    pub capture_method: Option<common_enums::CaptureMethod>,
    pub router_return_url: Option<String>,
    pub webhook_url: Option<String>,
    pub complete_authorize_url: Option<String>,
    // Mandates
    pub mandate_id: Option<MandateIds>,
    pub setup_future_usage: Option<common_enums::FutureUsage>,
    pub off_session: Option<bool>,
    /// Whether this payment uses a previously stored credential.
    pub is_stored_credential: Option<bool>,
    pub browser_info: Option<BrowserInformation>,
    pub order_category: Option<String>,
    pub session_token: Option<String>,
    pub access_token: Option<ServerAuthenticationTokenResponseData>,
    pub customer_acceptance: Option<CustomerAcceptance>,
    pub enrolled_for_3ds: Option<bool>,
    pub related_transaction_id: Option<String>,
    pub payment_experience: Option<common_enums::PaymentExperience>,
    pub payment_method_type: Option<PaymentMethodType>,
    pub customer_id: Option<CustomerId>,
    pub request_incremental_authorization: Option<bool>,
    pub metadata: Option<SecretSerdeValue>,
    pub authentication_data: Option<router_request_types::AuthenticationData>,
    pub split_payments: Option<SplitPaymentsDetails>,
    /// Unified split settlement (supersedes split_payments). Boxed to keep the
    /// enclosing request (and its RouterDataV2 clones) small on the async stack.
    pub split_settlement: Option<Box<SplitSettlement>>,
    /// Merchant's identifier for the payment/invoice. This will be sent to the connector
    /// if the connector provides support to accept multiple reference ids.
    /// In case the connector supports only one reference id, Hyperswitch's Payment ID will be sent as reference.
    pub merchant_order_id: Option<String>,
    pub shipping_cost: Option<MinorUnit>,
    pub merchant_account_id: Option<String>,
    pub integrity_object: Option<AuthoriseIntegrityObject>,
    /// When true, an amount mismatch between request and connector response is not an
    /// integrity failure, in either direction.
    pub integrity_specifications: Option<IntegritySpecifications>,
    pub merchant_config_currency: Option<Currency>,
    pub all_keys_required: Option<bool>,
    pub request_extended_authorization: Option<bool>,
    pub enable_overcapture: Option<bool>,
    pub setup_mandate_details: Option<MandateData>,
    pub connector_feature_data: Option<SecretSerdeValue>,
    pub connector_testing_data: Option<SecretSerdeValue>,
    pub payment_channel: Option<PaymentChannel>,
    /// The platform the customer paid on (web or a mobile app), from the client's X-Client-Platform header.
    pub client_platform: Option<common_enums::ClientPlatform>,
    pub enable_partial_authorization: Option<bool>,
    pub locale: Option<String>,
    pub redirect_response: Option<ContinueRedirectionResponse>,
    pub threeds_method_comp_ind: Option<ThreeDsCompletionIndicator>,
    pub continue_redirection_url: Option<Url>,
    pub tokenization: Option<common_enums::Tokenization>,
    /// For CIT (no mandate_id), signals the future intended MIT type.
    /// For Authorize-as-MIT (mandate_id present), signals the actual MIT
    /// category being processed. Mirrors `RepeatPaymentData.mit_category`.
    pub mit_category: Option<common_enums::MitCategory>,
    /// Domain-specific data (e.g. airline itinerary) for connectors that need it.
    pub domain_data: Option<DomainData>,
    /// Merchant-supplied customer risk-assessment signals for connectors that
    /// factor customer risk into authorization / onboarding decisions.
    pub risk_assessment_data: Option<RiskAssessmentData>,
    /// Partner / merchant application identifiers (e.g. Adyen applicationInfo).
    pub partner_merchant_identifier_details: Option<PartnerMerchantIdentifierDetails>,
    /// Dynamic currency conversion decision and quote supplied for authorization.
    /// Connectors that support DCC can consume this when building their request.
    pub currency_conversion_data: Option<CurrencyConversionData>,
    /// Indicates whether this payment is an account funded transaction (AFT).
    pub is_account_funding_transaction: Option<bool>,
    /// Details about the recipient of funds for account-funded transactions.
    pub recipient_details: Option<RecipientDetails>,
    /// Details about the sender of funds for account-funded transactions.
    pub sender_details: Option<SenderDetails>,
    /// Purpose of payment for the selected connector.
    pub purpose_of_payment: Option<String>,
    /// Connector-specific additional details.
    pub additional_connector_details: Option<AdditionalConnectorDetails>,
    /// Full customer details including date of birth, name, phone, etc.
    pub customer: Option<CustomerInfo>,
    /// Merchant business country, used for country-specific connector rules.
    pub business_country: Option<common_enums::CountryAlpha2>,
    pub merchant_details: Option<crate::frm::frm_types::MerchantDetails>,
    /// Opt in to address verification when billing details are available.
    /// Only `Some(true)` requests AVS; connectors decide how to send it.
    pub enable_avs_check: Option<bool>,
    /// Opt in to account name verification for supported connectors.
    pub enable_account_name_verification: Option<bool>,
    /// Payment-request expiry, in Unix epoch seconds, for connectors that
    /// support an expiry on the payment request (e.g. Fire).
    pub payment_expiry: Option<u64>,
}

/// A request sets up a mandate with the customer present when the shopper has
/// consented — through an explicit acceptance, or through mandate details supplied
/// with the request — and the stated intent is to charge again off-session.
///
/// This lives in one place because every request type that asks the question has to
/// answer it the same way. They did not: one of the three omitted the
/// `setup_mandate_details` half, and a connector reading it would have treated a
/// mandate set up that way as merchant-initiated.
pub fn is_customer_initiated_mandate(
    customer_acceptance: Option<&CustomerAcceptance>,
    setup_mandate_details: Option<&MandateData>,
    setup_future_usage: Option<common_enums::FutureUsage>,
) -> bool {
    (customer_acceptance.is_some() || setup_mandate_details.is_some())
        && setup_future_usage == Some(common_enums::FutureUsage::OffSession)
}

impl<T: PaymentMethodDataTypes> PaymentsAuthorizeData<T> {
    pub fn get_shipping_money(&self) -> Option<Money> {
        self.shipping_cost.map(|amount| {
            common_utils::types::Money::from_minor_unit(amount, self.money.currency())
        })
    }

    pub fn get_order_tax_money(&self) -> Option<Money> {
        self.order_tax_amount.map(|amount| {
            common_utils::types::Money::from_minor_unit(amount, self.money.currency())
        })
    }

    /// Returns true if payment should be automatically captured, false for manual capture.
    ///
    /// Maps capture methods to boolean intent:
    /// - Automatic/SequentialAutomatic/None → true (auto capture)
    /// - Manual/ManualMultiple/Scheduled → false (manual capture)
    ///
    /// Note: This is a pure getter, not a validation. Connectors that don't support
    /// specific capture methods should validate explicitly during request building.
    pub fn is_auto_capture(&self) -> bool {
        !matches!(
            self.capture_method,
            Some(common_enums::CaptureMethod::Manual)
                | Some(common_enums::CaptureMethod::ManualMultiple)
                | Some(common_enums::CaptureMethod::Scheduled)
        )
    }
    pub fn get_email(&self) -> Result<Email, Error> {
        self.email.clone().ok_or_else(missing_field_err("email"))
    }
    pub fn get_optional_email(&self) -> Option<Email> {
        self.email.clone()
    }
    /// Customer name, masked. Errors with a missing-field error when absent.
    pub fn get_customer_name(&self) -> Result<Secret<String>, Error> {
        self.customer_name
            .clone()
            .map(Secret::new)
            .ok_or_else(missing_field_err("customer_name"))
    }
    /// Customer name if present, masked.
    pub fn get_optional_customer_name(&self) -> Option<Secret<String>> {
        self.customer_name.clone().map(Secret::new)
    }
    /// Customer phone number, without the country code.
    pub fn get_optional_customer_phone_number(&self) -> Option<Secret<String>> {
        self.customer
            .as_ref()
            .and_then(|customer| customer.customer_phone_number.clone())
    }
    /// Customer phone dialling code.
    pub fn get_optional_customer_phone_country_code(&self) -> Option<String> {
        self.customer
            .as_ref()
            .and_then(|customer| customer.customer_phone_country_code.clone())
    }
    pub fn get_optional_customer_document_details(&self) -> Option<CustomerDocumentDetails> {
        self.customer_document_details.clone()
    }
    pub fn get_customer_document_details(&self) -> Result<CustomerDocumentDetails, Error> {
        self.customer_document_details
            .clone()
            .ok_or_else(missing_field_err("customer_document_details"))
    }
    pub fn get_optional_customer_date_of_birth(&self) -> Option<Secret<time::Date>> {
        self.customer_date_of_birth.clone()
    }
    pub fn get_browser_info(&self) -> Result<BrowserInformation, Error> {
        self.browser_info
            .clone()
            .ok_or_else(missing_field_err("browser_info"))
    }
    pub fn get_optional_language_from_browser_info(&self) -> Option<String> {
        self.browser_info
            .clone()
            .and_then(|browser_info| browser_info.language)
    }

    pub fn get_customer_id(&self) -> Result<CustomerId, Error> {
        self.customer_id
            .to_owned()
            .ok_or_else(missing_field_err("customer_id"))
    }

    pub fn get_card(&self) -> Result<Card<T>, Error> {
        match &self.payment_method_data {
            PaymentMethodData::Card(card) => Ok(card.clone()),
            _ => Err(missing_field_err("card")()),
        }
    }

    pub fn get_complete_authorize_url(&self) -> Result<String, Error> {
        self.complete_authorize_url
            .clone()
            .ok_or_else(missing_field_err("complete_authorize_url"))
    }

    pub fn connector_mandate_id(&self) -> Option<String> {
        self.mandate_id
            .as_ref()
            .and_then(|mandate_ids| match &mandate_ids.mandate_reference_id {
                Some(MandateReferenceId::ConnectorMandateId(connector_mandate_ids)) => {
                    connector_mandate_ids.get_connector_mandate_id()
                }
                Some(MandateReferenceId::NetworkMandateId(_))
                | None
                | Some(MandateReferenceId::NetworkTokenWithNTI(_)) => None,
            })
    }

    pub fn get_optional_network_transaction_id(&self) -> Option<String> {
        self.mandate_id
            .as_ref()
            .and_then(|mandate_ids| match &mandate_ids.mandate_reference_id {
                Some(MandateReferenceId::NetworkMandateId(network_transaction_id)) => {
                    Some(network_transaction_id.network_transaction_id.clone())
                }
                Some(MandateReferenceId::ConnectorMandateId(_))
                | Some(MandateReferenceId::NetworkTokenWithNTI(_))
                | None => None,
            })
    }

    pub fn is_mandate_payment(&self) -> bool {
        self.is_customer_initiated_mandate_payment()
            || self
                .mandate_id
                .as_ref()
                .and_then(|mandate_ids| mandate_ids.mandate_reference_id.as_ref())
                .is_some()
    }
    // fn is_cit_mandate_payment(&self) -> bool {
    //     (self.customer_acceptance.is_some() || self.setup_mandate_details.is_some())
    //         && self.setup_future_usage == Some(storage_enums::FutureUsage::OffSession)
    // }
    pub fn get_webhook_url(&self) -> Result<String, Error> {
        self.webhook_url
            .clone()
            .ok_or_else(missing_field_err("webhook_url"))
    }
    pub fn get_router_return_url(&self) -> Result<String, Error> {
        self.router_return_url
            .clone()
            .ok_or_else(missing_field_err("return_url"))
    }
    pub fn is_wallet(&self) -> bool {
        matches!(self.payment_method_data, PaymentMethodData::Wallet(_))
    }
    pub fn is_card(&self) -> bool {
        matches!(self.payment_method_data, PaymentMethodData::Card(_))
    }

    pub fn get_payment_method_type(&self) -> Result<PaymentMethodType, Error> {
        self.payment_method_type
            .to_owned()
            .ok_or_else(missing_field_err("payment_method_type"))
    }

    pub fn get_connector_mandate_id(&self) -> Result<String, Error> {
        self.connector_mandate_id()
            .ok_or_else(missing_field_err("connector_mandate_id"))
    }
    pub fn get_ip_address_as_optional(&self) -> Option<Secret<String, IpAddress>> {
        self.browser_info.clone().and_then(|browser_info| {
            browser_info
                .ip_address
                .map(|ip| Secret::new(ip.to_string()))
        })
    }

    pub fn get_ip_address(&self) -> Result<Secret<String, IpAddress>, Error> {
        self.get_ip_address_as_optional()
            .ok_or_else(missing_field_err("browser_info.ip_address"))
    }
    // fn get_original_amount(&self) -> i64 {
    //     self.surcharge_details
    //         .as_ref()
    //         .map(|surcharge_details| surcharge_details.original_amount.get_amount_as_i64())
    //         .unwrap_or(self.amount)
    // }
    // fn get_surcharge_amount(&self) -> Option<i64> {
    //     self.surcharge_details
    //         .as_ref()
    //         .map(|surcharge_details| surcharge_details.surcharge_amount.get_amount_as_i64())
    // }
    // fn get_tax_on_surcharge_amount(&self) -> Option<i64> {
    //     self.surcharge_details.as_ref().map(|surcharge_details| {
    //         surcharge_details
    //             .tax_on_surcharge_amount
    //             .get_amount_as_i64()
    //     })
    // }
    // fn get_total_surcharge_amount(&self) -> Option<i64> {
    //     self.surcharge_details.as_ref().map(|surcharge_details| {
    //         surcharge_details
    //             .get_total_surcharge_amount()
    //             .get_amount_as_i64()
    //     })
    // }

    pub fn is_customer_initiated_mandate_payment(&self) -> bool {
        is_customer_initiated_mandate(
            self.customer_acceptance.as_ref(),
            self.setup_mandate_details.as_ref(),
            self.setup_future_usage,
        )
    }

    pub fn get_metadata_as_object(&self) -> Option<SecretSerdeValue> {
        self.metadata.clone().and_then(|meta_data| {
            let inner = meta_data.expose();
            match inner {
                serde_json::Value::Null
                | serde_json::Value::Bool(_)
                | serde_json::Value::Number(_)
                | serde_json::Value::String(_)
                | serde_json::Value::Array(_) => None,
                serde_json::Value::Object(_) => Some(SecretSerdeValue::new(inner)),
            }
        })
    }

    // fn get_authentication_data(&self) -> Result<AuthenticationData, Error> {
    //     self.authentication_data
    //         .clone()
    //         .ok_or_else(missing_field_err("authentication_data"))
    // }

    // fn get_connector_mandate_request_reference_id(&self) -> Result<String, Error> {
    //     self.mandate_id
    //         .as_ref()
    //         .and_then(|mandate_ids| match &mandate_ids.mandate_reference_id {
    //             Some(MandateReferenceId::ConnectorMandateId(connector_mandate_ids)) => {
    //                 connector_mandate_ids.get_connector_mandate_request_reference_id()
    //             }
    //             Some(MandateReferenceId::NetworkMandateId(_))
    //             | None
    //             | Some(MandateReferenceId::NetworkTokenWithNTI(_)) => None,
    //         })
    //         .ok_or_else(missing_field_err("connector_mandate_request_reference_id"))
    // }

    pub fn set_session_token(mut self, session_token: Option<String>) -> Self {
        self.session_token = session_token;
        self
    }

    pub fn set_access_token(mut self, access_token: Option<String>) -> Self {
        self.access_token = access_token.map(|token| ServerAuthenticationTokenResponseData {
            access_token: token.into(),
            token_type: None,
            expires_in: None,
        });
        self
    }

    pub fn get_access_token_optional(&self) -> Option<String> {
        self.access_token
            .as_ref()
            .map(|token_data| token_data.access_token.clone().expose())
    }

    pub fn get_connector_testing_data(&self) -> Option<SecretSerdeValue> {
        self.connector_testing_data.clone()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub enum ResponseId {
    ConnectorTransactionId(String),
    EncodedData(String),
    #[default]
    NoResponseId,
}
impl ResponseId {
    pub fn get_connector_transaction_id(&self) -> CustomResult<String, errors::ValidationError> {
        match self {
            Self::ConnectorTransactionId(txn_id) => Ok(txn_id.to_string()),
            _ => Err(errors::ValidationError::IncorrectValueProvided {
                field_name: "connector_transaction_id",
            })
            .attach_printable("Expected connector transaction ID not found"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum PaymentsResponseData {
    TransactionResponse {
        resource_id: ResponseId,
        redirection_data: Option<Box<RedirectForm>>,
        connector_metadata: Option<serde_json::Value>,
        mandate_reference: Option<Box<MandateReference>>,
        network_txn_id: Option<String>,
        /// Network-issued link/reference id (Adyen `transactionLinkId`, etc.) that
        /// chains related network transactions. Distinct from `network_txn_id`.
        network_txn_link_id: Option<String>,
        connector_response_reference_id: Option<String>,
        incremental_authorization_allowed: Option<bool>,
        splits: Option<ConnectorSplitResponseData>,
        status_code: u16,
        payment_account_reference: Option<String>,
    },
    ClientAuthenticationTokenResponse {
        session_data: ClientAuthenticationTokenData,
        status_code: u16,
    },
    PreAuthenticateResponse {
        resource_id: Option<ResponseId>,
        authentication_data: Option<router_request_types::AuthenticationData>,
        /// For Device Data Collection
        redirection_data: Option<Box<RedirectForm>>,
        connector_response_reference_id: Option<String>,
        status_code: u16,
    },
    AuthenticateResponse {
        resource_id: Option<ResponseId>,
        /// For friction flow
        redirection_data: Option<Box<RedirectForm>>,
        /// For frictionles flow
        authentication_data: Option<router_request_types::AuthenticationData>,
        /// Connector specific feature data (e.g. cybersource 3DS data) surfaced to HS RouterData
        connector_feature_data: Option<serde_json::Value>,
        connector_response_reference_id: Option<String>,
        status_code: u16,
        /// Set when the Authenticate leg itself charged the payment (e.g. frictionless 3DS)
        mandate_reference: Option<Box<MandateReference>>,
        network_txn_id: Option<String>,
        network_txn_link_id: Option<String>,
    },
    PostAuthenticateResponse {
        authentication_data: Option<router_request_types::AuthenticationData>,
        connector_response_reference_id: Option<String>,
        status_code: u16,
    },
    MultipleCaptureResponse {
        capture_sync_response_list: HashMap<String, CaptureSyncResponse>,
        status_code: u16,
    },
    IncrementalAuthorizationResponse {
        status: AuthorizationStatus,
        connector_authorization_id: Option<String>,
        status_code: u16,
    },
    PostCaptureVoidResponse {
        post_capture_void_status: common_enums::PostCaptureVoidStatus,
        connector_reference_id: Option<String>,
        status_code: u16,
    },
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct MandateReference {
    pub connector_mandate_id: Option<String>,
    pub payment_method_id: Option<String>,
    pub connector_mandate_request_reference_id: Option<String>,
    pub mandate_metadata: Option<SecretSerdeValue>,
}

#[derive(Debug, Clone)]
pub enum PaymentMethodUpdate {
    Card(CardDetailUpdate),
}

#[derive(Debug, Clone)]
pub struct CardDetailUpdate {
    pub card_exp_month: Option<String>,
    pub card_exp_year: Option<String>,
    pub last4_digits: Option<String>,
    pub issuer_country: Option<String>,
    pub card_issuer: Option<String>,
    pub card_network: Option<String>,
    pub card_holder_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum CaptureSyncResponse {
    Success {
        resource_id: ResponseId,
        status: common_enums::AttemptStatus,
        connector_response_reference_id: Option<String>,
        amount: Option<MinorUnit>,
    },
    Error {
        code: String,
        message: String,
        reason: Option<String>,
        status_code: u16,
        amount: Option<MinorUnit>,
    },
}

#[derive(Debug, Clone)]
pub struct PaymentCreateOrderData {
    pub money: Money,
    pub currency: Currency,
    pub integrity_object: Option<CreateOrderIntegrityObject>,
    pub metadata: Option<SecretSerdeValue>,
    pub webhook_url: Option<String>,
    pub payment_method_type: Option<common_enums::PaymentMethodType>,
    // Order line items, needed by some connectors (e.g. Airwallex PayLater/Klarna)
    // at order/intent creation time.
    pub order_details: Option<Vec<payment_address::OrderDetailsWithAmount>>,
    /// Store-for-later intent of the payment this order is created for, from
    /// `PaymentServiceCreateOrderRequest.setup_future_usage` (`None` when unset).
    /// Connectors that fix an order's reusability at creation time read it (e.g.
    /// PayNearMe creates a standing order for `OffSession`).
    pub setup_future_usage: Option<common_enums::FutureUsage>,
    /// Customer the order is created for, from
    /// `PaymentServiceCreateOrderRequest.customer.id` (`None` when unset).
    ///
    /// It is carried here rather than in `PaymentFlowData.customer_id`, which
    /// CreateOrder leaves `None`, so that connectors already reading
    /// `PaymentFlowData.customer_id` in their CreateOrder transformer keep seeing
    /// exactly what they saw before this field existed.
    pub customer_id: Option<CustomerId>,
}

#[derive(Debug, Clone)]
pub struct PaymentCreateOrderResponse {
    pub connector_order_id: String,
    /// Optional SDK session data for wallet flows (Apple Pay, Google Pay) and other SDK types
    pub session_data: Option<ClientAuthenticationTokenData>,
}

#[derive(Debug, Clone)]
pub struct PaymentMethodTokenizationData<T: PaymentMethodDataTypes> {
    pub payment_method_data: PaymentMethodData<T>,
    pub browser_info: Option<BrowserInformation>,
    pub currency: Currency,
    pub money: Money,
    pub capture_method: Option<common_enums::CaptureMethod>,
    pub customer_acceptance: Option<CustomerAcceptance>,
    pub setup_future_usage: Option<common_enums::FutureUsage>,
    pub setup_mandate_details: Option<MandateData>,
    pub mandate_id: Option<MandateIds>,
    pub integrity_object: Option<PaymentMethodTokenIntegrityObject>,
    /// When true, an amount mismatch between request and connector response is not an
    /// integrity failure, in either direction.
    pub integrity_specifications: Option<IntegritySpecifications>,
    pub split_payments: Option<SplitPaymentsDetails>,
    pub connector_feature_data: Option<common_utils::pii::SecretSerdeValue>,
    pub metadata: Option<Secret<String>>,
}

impl<T: PaymentMethodDataTypes> PaymentMethodTokenizationData<T> {
    pub fn is_customer_initiated_mandate_payment(&self) -> bool {
        is_customer_initiated_mandate(
            self.customer_acceptance.as_ref(),
            self.setup_mandate_details.as_ref(),
            self.setup_future_usage,
        )
    }
}

#[derive(Debug, Clone)]
pub struct PaymentMethodTokenResponse {
    pub token: String,
    pub connector_payment_method_id: Option<String>,
    pub status_code: u16,
}

#[derive(Debug, Clone)]
pub struct RechargeRequestData {
    pub merchant_payment_method_id: Option<String>,
    pub connector_payment_method_id: Option<String>,
    pub merchant_request_id: Option<String>,
    pub merchant_recharge_id: Option<String>,
    pub product_id: String,
    pub money: Money,
    pub currency: Currency,
    pub description: Option<String>,
    pub payment_method_type: PaymentMethodType,
}

#[derive(Debug, Clone)]
pub struct RechargeResponseData {
    pub merchant_payment_method_id: Option<String>,
    pub connector_payment_method_id: Option<String>,
    pub merchant_recharge_id: Option<String>,
    pub connector_recharge_id: Option<String>,
    pub status: common_enums::RechargeStatus,
    pub payment_method_details: Option<payment_method_data::PaymentMethodDetails>,
    pub status_code: u16,
}

/// Slimmed-down customer info used by the payment-method-management flows
/// (Create / Get). Fields are picked from the proto `Customer` message — only
/// the ones a connector actually needs to provision or look up a payment
/// method.
#[derive(Debug, Clone)]
pub struct CreatePaymentMethodData {
    pub merchant_payment_method_id: Option<String>,
    pub customer: Option<CustomerInfo>,
    pub description: Option<String>,
    pub payment_method_type: PaymentMethodType,
    pub product_id: Option<String>,
    pub connector_feature_data: Option<common_utils::pii::SecretSerdeValue>,
}

#[derive(Debug, Clone)]
pub struct CreatePaymentMethodResponseData {
    pub merchant_payment_method_id: Option<String>,
    pub connector_payment_method_id: Option<String>,
    pub payment_method_details: Option<payment_method_data::PaymentMethodDetails>,
    pub customer: Option<CustomerInfo>,
    pub status_code: u16,
}

#[derive(Debug, Clone)]
pub struct GetPaymentMethodData {
    pub merchant_payment_method_id: Option<String>,
    pub connector_payment_method_id: Option<String>,
    pub customer: Option<CustomerInfo>,
    pub payment_method_type: PaymentMethodType,
    pub connector_feature_data: Option<common_utils::pii::SecretSerdeValue>,
    pub payment_method_token: Option<Secret<String>>,
}

#[derive(Debug, Clone)]
pub struct GetPaymentMethodAccountDetailsData {
    pub merchant_payment_method_id: Option<String>,
    pub connector_payment_method_id: Option<String>,
    pub payment_method_type: PaymentMethodType,
    pub connector_feature_data: Option<common_utils::pii::SecretSerdeValue>,
    pub payment_method_token: Option<Secret<String>>,
}

#[derive(Debug, Clone)]
pub struct GetPaymentMethodResponseData {
    pub merchant_payment_method_id: Option<String>,
    pub connector_payment_method_id: Option<String>,
    pub customer: Option<CustomerInfo>,
    pub payment_method_details: Option<payment_method_data::PaymentMethodDetails>,
    pub status_code: u16,
}

#[derive(Debug, Clone)]
pub struct GetPaymentMethodAccountDetailsResponseData {
    pub merchant_payment_method_id: Option<String>,
    pub connector_payment_method_id: Option<String>,
    pub payment_method_details: Option<payment_method_data::PaymentMethodDetails>,
    pub status_code: u16,
}

#[derive(Debug, Clone)]
pub struct RefreshPaymentMethodData<T: PaymentMethodDataTypes> {
    pub payment_method_data: payment_method_data::PaymentMethodData<T>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardRefreshOutcome {
    Unrecognized,
    AccountUpdated,
    ExpiryUpdated,
    NoChange,
    Closed,
    NotFound,
    ContactIssuer,
}

impl CardRefreshOutcome {
    pub fn is_update_outcome(&self) -> bool {
        matches!(self, Self::AccountUpdated | Self::ExpiryUpdated)
    }
}

#[derive(Debug, Clone)]
pub struct CardRefreshResult {
    pub outcome: CardRefreshOutcome,
    pub card: payment_method_data::CardWithNoCvc,
}

#[derive(Debug, Clone)]
pub enum RefreshPaymentMethodResult {
    Card(CardRefreshResult),
}

#[derive(Debug, Clone)]
pub struct RefreshPaymentMethodResponseData {
    pub result: Option<RefreshPaymentMethodResult>,
    pub status_code: u16,
}

#[derive(Debug, Clone)]
pub struct PaymentsPreAuthenticateData<T: PaymentMethodDataTypes> {
    pub payment_method_data: Option<PaymentMethodData<T>>,
    pub money: Money,
    pub email: Option<Email>,
    pub currency: Option<Currency>,
    pub payment_method_type: Option<PaymentMethodType>,
    pub router_return_url: Option<Url>,
    pub continue_redirection_url: Option<Url>,
    pub browser_info: Option<BrowserInformation>,
    pub enrolled_for_3ds: bool,
    pub redirect_response: Option<ContinueRedirectionResponse>,
    pub capture_method: Option<common_enums::CaptureMethod>,
    pub mandate_reference: Option<MandateReferenceId>,
    /// Merchant transaction id, used to derive the FRM DDC sessionId (e.g. Kount).
    pub merchant_transaction_id: Option<String>,
    /// Merchant-supplied connector metadata, mirroring `PaymentsAuthorizeData::metadata`.
    ///
    /// The gRPC request has always carried this (`PaymentMethodAuthenticationService
    /// PreAuthenticateRequest.metadata`) but it was previously dropped on the floor here, so a
    /// connector whose PreAuthenticate leg sends a full authorisation could not reach
    /// merchant-supplied fields at all.
    pub metadata: Option<common_utils::pii::SecretSerdeValue>,
    /// The customer's date of birth, from `Customer.date_of_birth` on the gRPC request.
    /// Mirrors `PaymentsAuthorizeData::customer_date_of_birth` so a connector whose
    /// PreAuthenticate leg sends a full authorisation resolves it identically on both legs.
    pub customer_date_of_birth: Option<Secret<time::Date>>,
}

impl<T: PaymentMethodDataTypes> PaymentsPreAuthenticateData<T> {
    pub fn get_optional_customer_date_of_birth(&self) -> Option<Secret<time::Date>> {
        self.customer_date_of_birth.clone()
    }
    pub fn is_auto_capture(&self) -> Result<bool, Error> {
        match self.capture_method {
            Some(common_enums::CaptureMethod::Automatic)
            | None
            | Some(common_enums::CaptureMethod::SequentialAutomatic) => Ok(true),
            Some(common_enums::CaptureMethod::Manual) => Ok(false),
            Some(common_enums::CaptureMethod::ManualMultiple)
            | Some(common_enums::CaptureMethod::Scheduled) => {
                Err(IntegrationError::CaptureMethodNotSupported {
                    context: Default::default(),
                }
                .into())
            }
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SdkInformation {
    pub sdk_app_id: String,
    pub sdk_enc_data: Secret<String>,
    pub sdk_ephem_pub_key: std::collections::HashMap<String, String>,
    pub sdk_trans_id: String,
    pub sdk_reference_number: String,
    pub sdk_max_timeout: u8,
    pub sdk_type: Option<SdkType>,
    pub sdk_server_signed_content: Option<Secret<String>>,
    pub device_details: Option<DeviceDetails>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DeviceDetails {
    pub device_type: Option<String>,
    pub device_brand: Option<String>,
    pub device_os: Option<String>,
    pub device_display: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum SdkType {
    #[serde(rename = "01")]
    DefaultSdk,
    #[serde(rename = "02")]
    SplitSdk,
    #[serde(rename = "03")]
    LimitedSdk,
    #[serde(rename = "04")]
    BrowserSdk,
    #[serde(rename = "05")]
    ShellSdk,
}

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize, PartialEq)]
pub enum DeviceChannel {
    #[serde(rename = "APP")]
    App,
    #[serde(rename = "BRW")]
    Browser,
    /// 3DS Requestor Initiated (EMVCo deviceChannel "03").
    #[serde(rename = "3RI")]
    ThreeRi,
}

/// EMVCo `threeDSRequestorChallengeInd` (3DS 2.2 codes 01-09).
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize, PartialEq)]
pub enum ThreeDsRequestorChallengeIndicator {
    #[serde(rename = "01")]
    NoPreference,
    #[serde(rename = "02")]
    NoChallengeRequested,
    #[serde(rename = "03")]
    ChallengeRequested,
    #[serde(rename = "04")]
    ChallengeMandated,
    #[serde(rename = "05")]
    NoChallengeTransactionalRiskAnalysis,
    #[serde(rename = "06")]
    NoChallengeDataShareOnly,
    #[serde(rename = "07")]
    NoChallengeScaAlreadyPerformed,
    #[serde(rename = "08")]
    NoChallengeWhitelistExemption,
    #[serde(rename = "09")]
    ChallengeWhitelistPrompt,
}

/// EMVCo `threeDSRequestorAuthenticationInd` (codes 01-07).
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize, PartialEq)]
pub enum ThreeDsRequestorAuthenticationIndicator {
    #[serde(rename = "01")]
    Payment,
    #[serde(rename = "02")]
    Recurring,
    #[serde(rename = "03")]
    Installment,
    #[serde(rename = "04")]
    AddCard,
    #[serde(rename = "05")]
    MaintainCard,
    #[serde(rename = "06")]
    CardholderVerification,
    #[serde(rename = "07")]
    BillingAgreement,
}

/// EMVCo `messageCategory`.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize, PartialEq)]
pub enum ThreeDsMessageCategory {
    #[serde(rename = "01")]
    PaymentAuthentication,
    #[serde(rename = "02")]
    NonPaymentAuthentication,
}

/// EMVCo AReq `acquirer` object.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AcquirerDetails {
    pub acquirer_bin: Option<String>,
    pub acquirer_merchant_id: Option<String>,
    pub acquirer_country_code: Option<common_enums::CountryAlpha2>,
}

#[derive(Debug, Clone)]
pub struct PaymentsAuthenticateData<T: PaymentMethodDataTypes> {
    pub payment_method_data: Option<PaymentMethodData<T>>,
    pub money: Money,
    pub email: Option<Email>,
    pub currency: Option<Currency>,
    pub payment_method_type: Option<PaymentMethodType>,
    pub router_return_url: Option<Url>,
    pub continue_redirection_url: Option<Url>,
    pub browser_info: Option<BrowserInformation>,
    pub enrolled_for_3ds: bool,
    pub redirect_response: Option<ContinueRedirectionResponse>,
    pub capture_method: Option<common_enums::CaptureMethod>,
    pub authentication_data: Option<router_request_types::AuthenticationData>,
    pub webhook_url: Option<String>,
    /// Domain-specific data (e.g. student fields) for connectors that need it.
    pub domain_data: Option<DomainData>,
    pub sdk_information: Option<SdkInformation>,
    pub device_channel: Option<DeviceChannel>,
    /// EMVCo AReq `merchant` object (name, MCC, country).
    pub merchant_details: Option<crate::frm::frm_types::MerchantDetails>,
    /// EMVCo AReq `acquirer` object.
    pub acquirer_details: Option<AcquirerDetails>,
    /// EMVCo `threeDSRequestorChallengeInd`.
    pub three_ds_requestor_challenge_indicator: Option<ThreeDsRequestorChallengeIndicator>,
    /// EMVCo `threeDSRequestorAuthenticationInd`.
    pub three_ds_requestor_authentication_indicator:
        Option<ThreeDsRequestorAuthenticationIndicator>,
    /// EMVCo `messageCategory`.
    pub message_category: Option<ThreeDsMessageCategory>,
    /// EMVCo `threeDSCompInd`: outcome of the 3DS Method (DDC) step.
    pub threeds_completion_indicator: Option<ThreeDsCompletionIndicator>,
    /// Stored-credential intent, for connectors whose Authenticate leg can charge
    pub setup_future_usage: Option<common_enums::FutureUsage>,
    pub customer_acceptance: Option<CustomerAcceptance>,
    pub enable_partial_authorization: Option<bool>,
    pub payment_channel: Option<PaymentChannel>,
    pub billing_descriptor: Option<BillingDescriptor>,
}

impl<T: PaymentMethodDataTypes> PaymentsAuthenticateData<T> {
    pub fn is_customer_initiated_mandate_payment(&self) -> bool {
        // `PaymentsAuthenticateData` has no `setup_mandate_details`: the Authenticate
        // request contract carries `customer_acceptance` and `setup_future_usage` only
        // (`payment.proto`, `PaymentMethodAuthenticationServiceAuthenticateRequest`),
        // so there is no second source of consent to consider on this flow.
        is_customer_initiated_mandate(
            self.customer_acceptance.as_ref(),
            None,
            self.setup_future_usage,
        )
    }

    pub fn is_auto_capture(&self) -> Result<bool, Error> {
        match self.capture_method {
            Some(common_enums::CaptureMethod::Automatic)
            | None
            | Some(common_enums::CaptureMethod::SequentialAutomatic) => Ok(true),
            Some(common_enums::CaptureMethod::Manual) => Ok(false),
            Some(common_enums::CaptureMethod::ManualMultiple)
            | Some(common_enums::CaptureMethod::Scheduled) => {
                Err(IntegrationError::CaptureMethodNotSupported {
                    context: Default::default(),
                }
                .into())
            }
        }
    }

    pub fn get_browser_info(&self) -> Result<BrowserInformation, Error> {
        self.browser_info
            .clone()
            .ok_or_else(missing_field_err("browser_info"))
    }

    pub fn get_continue_redirection_url(&self) -> Result<Url, Error> {
        self.continue_redirection_url
            .clone()
            .ok_or_else(missing_field_err("continue_redirection_url"))
    }
}

#[derive(Debug, Clone)]
pub struct PaymentsIncrementalAuthorizationData {
    pub payment_method_data:
        Option<payment_method_data::PaymentMethodData<payment_method_data::DefaultPCIHolder>>,
    /// New total authorized amount, including this increase.
    pub money: Money,
    /// Increase over the current authorized total, in the same currency as amount.
    pub additional_money: Option<Money>,
    pub network_transaction_id: Option<String>,
    pub currency: Currency,
    pub reason: Option<String>,
    pub connector_transaction_id: ResponseId,
    pub connector_feature_data: Option<SecretSerdeValue>,
}

#[derive(Debug, Clone)]
pub struct ClientAuthenticationTokenRequestData {
    pub money: Money,
    pub currency: Currency,
    pub country: Option<common_enums::CountryAlpha2>,
    pub order_details: Option<Vec<payment_address::OrderDetailsWithAmount>>,
    pub customer: Option<CustomerInfo>,
    pub order_tax_amount: Option<MinorUnit>,
    pub shipping_cost: Option<MinorUnit>,
    /// The specific payment method type for which the session token is being generated
    pub payment_method_type: Option<PaymentMethodType>,
    pub webhook_url: Option<String>,
    pub country_codes: Vec<common_enums::CountryAlpha2>,
    pub locale: Option<String>,
    /// Connector-specific permissions for client authentication token
    /// e.g., ["PMT_POST_Create_Single"] for GlobalPay hosted fields
    pub permissions: Option<Vec<String>>,
    /// Native app identifier for returning to the client app after the hosted
    /// flow completes (e.g. an Android package name). Sent instead of a return
    /// URL when the merchant integrates from a native app.
    pub native_app_identifier: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
/// Indicates if 3DS method data was successfully completed or not
pub enum ThreeDsCompletionIndicator {
    /// 3DS method successfully completed
    #[serde(rename = "Y")]
    Success,
    /// 3DS method was not successful
    #[serde(rename = "N")]
    Failure,
    /// 3DS method URL was unavailable
    #[serde(rename = "U")]
    NotAvailable,
}

#[derive(Debug, Clone)]
pub struct PaymentsPostAuthenticateData<T: PaymentMethodDataTypes> {
    pub payment_method_data: Option<PaymentMethodData<T>>,
    pub money: Money,
    pub email: Option<Email>,
    pub currency: Option<Currency>,
    pub payment_method_type: Option<PaymentMethodType>,
    pub router_return_url: Option<Url>,
    pub continue_redirection_url: Option<Url>,
    pub browser_info: Option<BrowserInformation>,
    pub enrolled_for_3ds: bool,
    pub redirect_response: Option<ContinueRedirectionResponse>,
    pub capture_method: Option<common_enums::CaptureMethod>,
    pub authentication_data: Option<router_request_types::AuthenticationData>,
    pub connector_order_reference_id: Option<String>,
}

impl<T: PaymentMethodDataTypes> PaymentsPostAuthenticateData<T> {
    pub fn is_auto_capture(&self) -> Result<bool, Error> {
        match self.capture_method {
            Some(common_enums::CaptureMethod::Automatic)
            | None
            | Some(common_enums::CaptureMethod::SequentialAutomatic) => Ok(true),
            Some(common_enums::CaptureMethod::Manual) => Ok(false),
            Some(common_enums::CaptureMethod::ManualMultiple)
            | Some(common_enums::CaptureMethod::Scheduled) => {
                Err(IntegrationError::CaptureMethodNotSupported {
                    context: Default::default(),
                }
                .into())
            }
        }
    }
    pub fn get_redirect_response_payload(
        &self,
    ) -> Result<common_utils::pii::SecretSerdeValue, Error> {
        self.redirect_response
            .as_ref()
            .and_then(|res| res.payload.to_owned())
            .ok_or(
                IntegrationError::MissingRequiredField {
                    field_name: "request.redirect_response.payload",
                    context: Default::default(),
                }
                .into(),
            )
    }
}

#[derive(Debug, Clone)]
pub struct ContinueRedirectionResponse {
    pub params: Option<Secret<String>>,
    pub payload: Option<SecretSerdeValue>,
}

#[derive(Debug, Clone)]
pub struct ServerSessionAuthenticationTokenRequestData {
    pub money: Money,
    pub currency: Currency,
    pub browser_info: Option<BrowserInformation>,
    pub customer_id: Option<common_utils::id_type::CustomerId>,
    pub address: Option<payment_address::PaymentAddress>,
}

impl ServerSessionAuthenticationTokenRequestData {
    pub fn get_browser_info(&self) -> Result<BrowserInformation, Error> {
        self.browser_info
            .clone()
            .ok_or_else(missing_field_err("browser_info"))
    }

    pub fn get_customer_id(&self) -> Result<common_utils::id_type::CustomerId, Error> {
        self.customer_id
            .clone()
            .ok_or_else(missing_field_err("customer_id"))
    }

    pub fn get_optional_billing(&self) -> Option<&payment_address::Address> {
        self.address
            .as_ref()
            .and_then(|addr| addr.get_payment_method_billing())
    }

    pub fn get_optional_billing_first_name(&self) -> Option<Secret<String>> {
        self.get_optional_billing().and_then(|billing_address| {
            billing_address
                .clone()
                .address
                .and_then(|billing_details| billing_details.first_name)
        })
    }

    pub fn get_optional_billing_last_name(&self) -> Option<Secret<String>> {
        self.get_optional_billing().and_then(|billing_address| {
            billing_address
                .clone()
                .address
                .and_then(|billing_details| billing_details.last_name)
        })
    }

    pub fn get_optional_billing_phone_number(&self) -> Option<Secret<String>> {
        self.get_optional_billing().and_then(|billing_address| {
            billing_address
                .clone()
                .phone
                .and_then(|phone_data| phone_data.number)
        })
    }

    pub fn get_optional_billing_email(&self) -> Option<Email> {
        self.get_optional_billing()
            .and_then(|billing_address| billing_address.clone().email)
    }

    pub fn get_optional_shipping(&self) -> Option<&payment_address::Address> {
        self.address.as_ref().and_then(|addr| addr.get_shipping())
    }

    pub fn get_optional_shipping_first_name(&self) -> Option<Secret<String>> {
        self.get_optional_shipping().and_then(|shipping_address| {
            shipping_address
                .clone()
                .address
                .and_then(|shipping_details| shipping_details.first_name)
        })
    }

    pub fn get_optional_shipping_last_name(&self) -> Option<Secret<String>> {
        self.get_optional_shipping().and_then(|shipping_address| {
            shipping_address
                .clone()
                .address
                .and_then(|shipping_details| shipping_details.last_name)
        })
    }

    pub fn get_optional_shipping_line1(&self) -> Option<Secret<String>> {
        self.get_optional_shipping().and_then(|shipping_address| {
            shipping_address
                .clone()
                .address
                .and_then(|shipping_details| shipping_details.line1)
        })
    }

    pub fn get_optional_shipping_line2(&self) -> Option<Secret<String>> {
        self.get_optional_shipping().and_then(|shipping_address| {
            shipping_address
                .clone()
                .address
                .and_then(|shipping_details| shipping_details.line2)
        })
    }

    pub fn get_optional_shipping_city(&self) -> Option<Secret<String>> {
        self.get_optional_shipping().and_then(|shipping_address| {
            shipping_address
                .clone()
                .address
                .and_then(|shipping_details| shipping_details.city)
        })
    }

    pub fn get_optional_shipping_state(&self) -> Option<Secret<String>> {
        self.get_optional_shipping().and_then(|shipping_address| {
            shipping_address
                .clone()
                .address
                .and_then(|shipping_details| shipping_details.get_optional_state())
        })
    }

    pub fn get_optional_shipping_country(&self) -> Option<common_enums::CountryAlpha2> {
        self.get_optional_shipping().and_then(|shipping_address| {
            shipping_address
                .clone()
                .address
                .and_then(|shipping_details| shipping_details.country)
        })
    }

    pub fn get_optional_shipping_zip(&self) -> Option<Secret<String>> {
        self.get_optional_shipping().and_then(|shipping_address| {
            shipping_address
                .clone()
                .address
                .and_then(|shipping_details| shipping_details.zip)
        })
    }

    pub fn get_optional_shipping_phone_number(&self) -> Option<Secret<String>> {
        self.get_optional_shipping().and_then(|shipping_address| {
            shipping_address
                .clone()
                .phone
                .and_then(|phone_data| phone_data.number)
        })
    }

    pub fn get_optional_shipping_email(&self) -> Option<Email> {
        self.get_optional_shipping()
            .and_then(|shipping_address| shipping_address.clone().email)
    }
}

#[derive(Debug, Clone)]
pub struct ServerSessionAuthenticationTokenResponseData {
    pub session_token: String,
}

#[derive(Debug, Clone)]
pub struct ServerAuthenticationTokenRequestData {
    pub grant_type: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ServerAuthenticationTokenResponseData {
    pub access_token: Secret<String>,
    pub token_type: Option<String>,
    pub expires_in: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct ConnectorCustomerData {
    pub customer_id: Option<Secret<String>>,
    pub email: Option<Secret<Email>>,
    pub name: Option<Secret<String>>,
    pub description: Option<String>,
    pub phone: Option<Secret<String>>,
    pub preprocessing_id: Option<String>,
    pub split_payments: Option<SplitPaymentsDetails>,
}

impl ConnectorCustomerData {
    pub fn get_email(&self) -> Result<Email, Error> {
        self.email
            .as_ref()
            .map(|e| e.peek().clone())
            .ok_or_else(missing_field_err("email"))
    }

    pub fn get_name(&self) -> Result<Secret<String>, Error> {
        self.name.clone().ok_or_else(missing_field_err("name"))
    }
}

#[derive(Debug, Clone)]
pub struct ConnectorCustomerResponse {
    pub connector_customer_id: String,
    pub status_code: u16,
}

#[derive(Debug, Clone)]
pub struct MandateRevokeRequestData {
    pub mandate_id: Secret<String>,
    pub connector_mandate_id: Option<Secret<String>>,
    pub payment_method_type: Option<common_enums::PaymentMethodType>,
}

#[derive(Debug, Clone)]
pub struct MandateRevokeResponseData {
    pub mandate_status: common_enums::MandateStatus,
    pub status_code: u16,
}

#[derive(Debug, Default, Clone)]
pub struct RefundSyncData {
    pub connector_transaction_id: String,
    pub connector_refund_id: String,
    pub reason: Option<String>,
    pub refund_connector_metadata: Option<SecretSerdeValue>,
    pub refund_status: common_enums::RefundStatus,
    pub all_keys_required: Option<bool>,
    pub integrity_object: Option<RefundSyncIntegrityObject>,
    pub browser_info: Option<BrowserInformation>,
    /// Charges associated with the payment
    pub split_refunds: Option<SplitRefundsDetails>,
    pub connector_feature_data: Option<SecretSerdeValue>,
    pub refund_money: Option<common_utils::types::Money>,
    /// Connector-side identifier for the original payment that this refund sync targets.
    pub connector_order_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RefundVoidPostRefundData {
    pub connector_refund_id: String,
    pub payment_method_data: Option<PaymentMethodData<DefaultPCIHolder>>,
    pub cancellation_reason: Option<String>,
    pub refund_connector_metadata: Option<SecretSerdeValue>,
    pub refund_status: common_enums::RefundStatus,
    pub integrity_object: Option<RefundSyncIntegrityObject>,
    pub browser_info: Option<BrowserInformation>,
    pub connector_feature_data: Option<SecretSerdeValue>,
    pub refund_money: Option<common_utils::types::Money>,
    pub connector_order_id: Option<String>,
}

impl RefundSyncData {
    pub fn get_connector_order_id(&self) -> Result<String, Error> {
        self.connector_order_id
            .clone()
            .ok_or_else(missing_field_err("connector_order_id"))
    }

    pub fn get_optional_language_from_browser_info(&self) -> Option<String> {
        self.browser_info
            .clone()
            .and_then(|browser_info| browser_info.language)
    }
}

#[derive(Debug, Clone)]
pub struct RefundsResponseData {
    pub connector_refund_id: String,
    pub refund_status: common_enums::RefundStatus,
    pub status_code: u16,
    pub acquirer_reference_number: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RefundFlowData {
    pub merchant_id: common_utils::id_type::MerchantId,
    pub status: common_enums::RefundStatus,
    pub refund_id: Option<String>,
    pub connectors: Arc<Connectors>,
    pub connector_request_reference_id: String,
    pub raw_connector_response: Option<Secret<String>>,
    pub typed_connector_response: Option<common_utils::events::TypedConnectorResponse>,
    pub connector_response_headers: Option<http::HeaderMap>,
    pub raw_connector_request: Option<Secret<String>>,
    pub typed_connector_request: Option<String>,
    pub access_token: Option<ServerAuthenticationTokenResponseData>,
    pub connector_feature_data: Option<SecretSerdeValue>,
    pub test_mode: Option<bool>,
    pub payment_method: Option<PaymentMethod>,
    /// Request ID generated by the caller system for the connector's API call.
    /// Required by connectors (e.g. 2C2P PACO) that demand a per-request
    /// idempotency token on their wire envelope.
    pub merchant_request_id: Option<String>,
    /// Raw status the connector returned (code/message/reason) for the refund.
    pub raw_connector_status: Option<RawConnectorStatus>,
}

impl RawConnectorRequestResponse for RefundFlowData {
    fn set_raw_connector_response(&mut self, response: Option<Secret<String>>) {
        self.raw_connector_response = response;
    }

    fn get_raw_connector_response(&self) -> Option<Secret<String>> {
        self.raw_connector_response.clone()
    }

    fn get_raw_connector_request(&self) -> Option<Secret<String>> {
        self.raw_connector_request.clone()
    }

    fn set_raw_connector_request(&mut self, request: Option<Secret<String>>) {
        self.raw_connector_request = request;
    }

    fn set_typed_connector_response(
        &mut self,
        response: Option<common_utils::events::TypedConnectorResponse>,
    ) {
        self.typed_connector_response = response;
    }

    fn get_typed_connector_response(
        &self,
    ) -> Option<&common_utils::events::TypedConnectorResponse> {
        self.typed_connector_response.as_ref()
    }

    fn set_typed_connector_request(&mut self, request: Option<String>) {
        self.typed_connector_request = request;
    }

    fn get_typed_connector_request(&self) -> Option<String> {
        self.typed_connector_request.clone()
    }
}

impl ConnectorResponseHeaders for RefundFlowData {
    fn set_connector_response_headers(&mut self, headers: Option<http::HeaderMap>) {
        self.connector_response_headers = headers;
    }

    fn get_connector_response_headers(&self) -> Option<&http::HeaderMap> {
        self.connector_response_headers.as_ref()
    }
}

impl RefundFlowData {
    pub fn get_merchant_request_id(&self) -> Result<String, Error> {
        self.merchant_request_id
            .clone()
            .ok_or_else(missing_field_err("merchant_request_id"))
    }

    pub fn get_access_token(&self) -> Result<String, Error> {
        self.access_token
            .as_ref()
            .map(|token_data| token_data.access_token.clone().expose())
            .ok_or_else(missing_field_err("access_token"))
    }

    pub fn get_access_token_data(&self) -> Result<ServerAuthenticationTokenResponseData, Error> {
        self.access_token
            .clone()
            .ok_or_else(missing_field_err("access_token"))
    }

    pub fn set_access_token(
        mut self,
        access_token: Option<ServerAuthenticationTokenResponseData>,
    ) -> Self {
        self.access_token = access_token;
        self
    }
}

#[derive(Debug, Clone)]
pub struct RedirectDetailsResponse {
    pub resource_id: Option<ResponseId>,
    pub status: Option<AttemptStatus>,
    pub response_money: Option<Money>,
    pub connector_response_reference_id: Option<String>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub error_reason: Option<String>,
    pub raw_connector_response: Option<String>,
    pub connector_feature_data: Option<String>,
}

#[derive(Debug, Clone)]
pub struct WebhookDetailsResponse {
    pub raw_connector_status: Option<RawConnectorStatus>,
    /// Transaction amount and currency reported by the provider.
    pub amount: Option<Money>,
    pub resource_id: Option<ResponseId>,
    pub status: AttemptStatus,
    pub connector_response_reference_id: Option<String>,
    pub connector_request_reference_id: Option<String>,
    pub mandate_reference: Option<Box<MandateReference>>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub error_reason: Option<String>,
    pub raw_connector_response: Option<String>,
    pub status_code: u16,
    pub response_headers: Option<http::HeaderMap>,
    pub captured_money: Option<Money>,
    pub network_txn_id: Option<String>,
    pub payment_method_update: Option<PaymentMethodUpdate>,
    pub sender_payment_instrument_id: Option<String>,
    /// Payment method details reported by the connector mid-payment, intended for saving
    /// for the returning-customer flow. Mirrors the field of the same name on
    /// `PaymentFlowData`, which carries it on the PSync path.
    pub connector_returned_payment_method_details: Option<PaymentMethodData<DefaultPCIHolder>>,
}

/// Typed reference extracted from a webhook payload during the stateless ParseEvent phase.
///
/// Mirrors the proto `EventReference` oneof. Each variant carries only the IDs that are
/// meaningful for that resource type — no status, no credentials, no context.
/// Dimensions of a webhook payment response that Euler can verify for integrity.
///
/// Integrity dimensions a connector can verify in a webhook payload.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum WebhookIntegrityCheck {
    ConnectorTransactionId,
    Amount,
    Currency,
}

///
/// `connector_*_id` — the PSP-assigned identifier (always present when applicable).
/// `merchant_*_id` — the caller-assigned identifier (order ID, invoice ID, etc.) when
///                   the connector echoes it back in the webhook payload.
#[derive(Debug, Clone)]
pub enum WebhookResourceReference {
    Payment(PaymentWebhookReference),
    Refund(RefundWebhookReference),
    Dispute(DisputeWebhookReference),
    Mandate(MandateWebhookReference),
    Payout(PayoutWebhookReference),
}

#[derive(Debug, Clone)]
pub struct PaymentWebhookReference {
    /// PSP-assigned transaction ID.
    pub connector_transaction_id: Option<String>,
    /// Caller-assigned order / invoice ID echoed back by the connector.
    pub merchant_transaction_id: Option<String>,
    /// PSP-assigned ID from a preprocessing/source step.
    pub connector_preprocessing_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RefundWebhookReference {
    /// PSP-assigned refund ID.
    pub connector_refund_id: Option<String>,
    /// Caller-assigned refund reference echoed back by the connector.
    pub merchant_refund_id: Option<String>,
    /// PSP-assigned ID of the original payment this refund belongs to.
    pub connector_transaction_id: Option<String>,
    /// Caller-assigned order / invoice ID echoed back by the connector.
    pub merchant_transaction_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DisputeWebhookReference {
    /// PSP-assigned dispute / chargeback ID.
    pub connector_dispute_id: Option<String>,
    /// PSP-assigned ID of the original payment this dispute belongs to.
    pub connector_transaction_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct MandateWebhookReference {
    /// PSP-assigned mandate ID.
    pub connector_mandate_id: Option<String>,
    /// Caller-assigned order / invoice ID echoed back by the connector.
    pub merchant_transaction_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PayoutWebhookReference {
    /// PSP-assigned payout ID.
    pub connector_payout_id: Option<String>,
    /// Caller-assigned payout reference echoed back by the connector.
    pub merchant_payout_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RefundWebhookDetailsResponse {
    pub raw_connector_status: Option<RawConnectorStatus>,
    pub connector_refund_id: Option<String>,
    pub merchant_transaction_id: Option<String>,
    pub status: common_enums::RefundStatus,
    pub connector_response_reference_id: Option<String>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub raw_connector_response: Option<String>,
    pub status_code: u16,
    pub response_headers: Option<http::HeaderMap>,
}

/// Details extracted from a payout webhook.
///
/// Mirrors [`RefundWebhookDetailsResponse`]: the connector maps the webhook
/// event type to a terminal status and returns it alongside the identifiers, so
/// the caller consumes this exactly as it consumes a `PayoutService.Get`
/// response instead of re-deriving the status from the event type.
#[derive(Debug, Clone)]
pub struct PayoutWebhookDetailsResponse {
    pub connector_payout_id: Option<String>,
    pub merchant_payout_id: Option<String>,
    pub status: common_enums::PayoutStatus,
    /// Connector error code. Populated only for failure events.
    pub error_code: Option<String>,
    /// Connector error message. Populated only for failure events.
    pub error_message: Option<String>,
    pub status_code: u16,
}

#[derive(Debug, Clone)]
pub struct DisputeWebhookDetailsResponse {
    pub amount: StringMinorUnit,
    pub currency: Currency,
    pub dispute_id: String,
    pub status: DisputeStatus,
    pub stage: common_enums::DisputeStage,
    pub connector_response_reference_id: Option<String>,
    pub dispute_message: Option<String>,
    pub raw_connector_response: Option<String>,
    pub status_code: u16,
    pub response_headers: Option<http::HeaderMap>,
    /// connector_reason
    pub connector_reason_code: Option<String>,
    /// Card-network specific details of the dispute
    pub additional_details: Option<DisputeAdditionalDetails>,
}

/// Additional details of a dispute, such as card network specific details.
#[derive(Debug, Clone)]
pub struct DisputeAdditionalDetails {
    /// Card network specific details of the dispute.
    pub network_details: Option<DisputeNetworkDetails>,
}

/// Card network specific details of a dispute.
#[derive(Debug, Clone)]
pub enum DisputeNetworkDetails {
    /// Visa specific dispute details.
    Visa {
        /// Rapid Dispute Resolution details.
        rapid_dispute_resolution: Option<RapidDisputeResolution>,
    },
}

/// Visa Rapid Dispute Resolution details.
#[derive(Debug, Clone)]
pub struct RapidDisputeResolution {
    /// Whether Rapid Dispute Resolution has been applied.
    pub applied: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpMethod {
    Options,
    Get,
    Post,
    Put,
    Delete,
    Head,
    Trace,
    Connect,
    Patch,
}

#[derive(Debug, Clone)]
pub struct RequestDetails {
    pub method: HttpMethod,
    pub uri: Option<String>,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
    pub query_params: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ConnectorWebhookSecrets {
    pub secret: Vec<u8>,
    pub additional_secret: Option<Secret<String>>,
}

#[derive(Debug, Clone, Default)]
pub struct EventContext {
    pub capture_method: Option<common_enums::CaptureMethod>,
}

#[derive(Debug, Clone)]
pub struct ConnectorRedirectResponseSecrets {
    pub secret: Vec<u8>,
    pub additional_secret: Option<Secret<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EventType {
    // Payment intent events
    PaymentIntentFailure,
    PaymentIntentSuccess,
    PaymentIntentProcessing,
    PaymentIntentPartiallyFunded,
    PaymentIntentCancelled,
    PaymentIntentCancelFailure,
    PaymentIntentAuthorizationSuccess,
    PaymentIntentAuthorizationFailure,
    PaymentIntentExtendAuthorizationSuccess,
    PaymentIntentExtendAuthorizationFailure,
    PaymentIntentCaptureSuccess,
    PaymentIntentCaptureFailure,
    PaymentIntentExpired,
    PaymentActionRequired,

    // Source events
    SourceChargeable,
    SourceTransactionCreated,

    // Refund events
    RefundFailure,
    RefundSuccess,
    RefundProcessing,
    RefundReview,

    // Dispute events
    DisputeOpened,
    DisputeExpired,
    DisputeAccepted,
    DisputeCancelled,
    DisputeChallenged,
    DisputeWon,
    DisputeLost,

    // Mandate events
    MandateActive,
    MandateFailed,
    MandateRevoked,

    // Associated Data events
    PaymentAssociatedDataUpdate,

    // Misc events
    EndpointVerification,
    ExternalAuthenticationAres,
    FrmApproved,
    FrmRejected,

    // Payout events
    PayoutSuccess,
    PayoutFailure,
    PayoutProcessing,
    PayoutCancelled,
    PayoutCreated,
    PayoutExpired,
    PayoutReversed,
    PayoutReviewRequired,

    // Recovery events
    RecoveryPaymentFailure,
    RecoveryPaymentSuccess,
    RecoveryPaymentPending,
    RecoveryInvoiceCancel,
    IncomingWebhookEventUnspecified,

    // Legacy broad categories (for backward compatibility)
    Payment,
    Refund,
    Dispute,
}

impl EventType {
    /// Returns true if this event type is payment-related
    pub fn is_payment_event(&self) -> bool {
        matches!(
            self,
            Self::PaymentIntentFailure
                | Self::PaymentIntentSuccess
                | Self::PaymentIntentProcessing
                | Self::PaymentIntentPartiallyFunded
                | Self::PaymentIntentCancelled
                | Self::PaymentIntentCancelFailure
                | Self::PaymentIntentAuthorizationSuccess
                | Self::PaymentIntentAuthorizationFailure
                | Self::PaymentIntentExtendAuthorizationSuccess
                | Self::PaymentIntentExtendAuthorizationFailure
                | Self::PaymentIntentCaptureSuccess
                | Self::PaymentIntentCaptureFailure
                | Self::PaymentIntentExpired
                | Self::PaymentActionRequired
                | Self::SourceChargeable
                | Self::SourceTransactionCreated
                | Self::PaymentAssociatedDataUpdate
                | Self::Payment
        )
    }

    /// Returns true if this event type is refund-related
    pub fn is_refund_event(&self) -> bool {
        matches!(
            self,
            Self::RefundFailure
                | Self::RefundSuccess
                | Self::RefundProcessing
                | Self::RefundReview
                | Self::Refund
        )
    }

    /// Returns true if this event type is dispute-related
    pub fn is_dispute_event(&self) -> bool {
        matches!(
            self,
            Self::DisputeOpened
                | Self::DisputeExpired
                | Self::DisputeAccepted
                | Self::DisputeCancelled
                | Self::DisputeChallenged
                | Self::DisputeWon
                | Self::DisputeLost
                | Self::Dispute
        )
    }

    /// Returns true if this event type is mandate-related
    pub fn is_mandate_event(&self) -> bool {
        matches!(
            self,
            Self::MandateActive | Self::MandateFailed | Self::MandateRevoked
        )
    }

    /// Returns true if this event type is payout-related
    pub fn is_payout_event(&self) -> bool {
        matches!(
            self,
            Self::PayoutSuccess
                | Self::PayoutFailure
                | Self::PayoutProcessing
                | Self::PayoutCancelled
                | Self::PayoutCreated
                | Self::PayoutExpired
                | Self::PayoutReversed
                | Self::PayoutReviewRequired
        )
    }

    /// Returns true if this event type is recovery-related
    pub fn is_recovery_event(&self) -> bool {
        matches!(
            self,
            Self::RecoveryPaymentFailure
                | Self::RecoveryPaymentSuccess
                | Self::RecoveryPaymentPending
                | Self::RecoveryInvoiceCancel
        )
    }

    /// Returns true if this event type is miscellaneous
    pub fn is_misc_event(&self) -> bool {
        matches!(
            self,
            Self::EndpointVerification
                | Self::ExternalAuthenticationAres
                | Self::FrmApproved
                | Self::FrmRejected
                | Self::IncomingWebhookEventUnspecified
        )
    }
}

impl ForeignTryFrom<grpc_api_types::payments::WebhookEventType> for EventType {
    type Error = WebhookError;

    fn foreign_try_from(
        value: grpc_api_types::payments::WebhookEventType,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        match value {
            grpc_api_types::payments::WebhookEventType::PaymentIntentFailure => {
                Ok(Self::PaymentIntentFailure)
            }
            grpc_api_types::payments::WebhookEventType::PaymentIntentSuccess => {
                Ok(Self::PaymentIntentSuccess)
            }
            grpc_api_types::payments::WebhookEventType::PaymentIntentProcessing => {
                Ok(Self::PaymentIntentProcessing)
            }
            grpc_api_types::payments::WebhookEventType::PaymentIntentPartiallyFunded => {
                Ok(Self::PaymentIntentPartiallyFunded)
            }
            grpc_api_types::payments::WebhookEventType::PaymentIntentCancelled => {
                Ok(Self::PaymentIntentCancelled)
            }
            grpc_api_types::payments::WebhookEventType::PaymentIntentCancelFailure => {
                Ok(Self::PaymentIntentCancelFailure)
            }
            grpc_api_types::payments::WebhookEventType::PaymentIntentAuthorizationSuccess => {
                Ok(Self::PaymentIntentAuthorizationSuccess)
            }
            grpc_api_types::payments::WebhookEventType::PaymentIntentAuthorizationFailure => {
                Ok(Self::PaymentIntentAuthorizationFailure)
            }
            grpc_api_types::payments::WebhookEventType::PaymentIntentExtendAuthorizationSuccess => {
                Ok(Self::PaymentIntentExtendAuthorizationSuccess)
            }
            grpc_api_types::payments::WebhookEventType::PaymentIntentExtendAuthorizationFailure => {
                Ok(Self::PaymentIntentExtendAuthorizationFailure)
            }
            grpc_api_types::payments::WebhookEventType::PaymentIntentCaptureSuccess => {
                Ok(Self::PaymentIntentCaptureSuccess)
            }
            grpc_api_types::payments::WebhookEventType::PaymentIntentCaptureFailure => {
                Ok(Self::PaymentIntentCaptureFailure)
            }
            grpc_api_types::payments::WebhookEventType::PaymentIntentExpired => {
                Ok(Self::PaymentIntentExpired)
            }
            grpc_api_types::payments::WebhookEventType::PaymentActionRequired => {
                Ok(Self::PaymentActionRequired)
            }
            grpc_api_types::payments::WebhookEventType::SourceChargeable => {
                Ok(Self::SourceChargeable)
            }
            grpc_api_types::payments::WebhookEventType::SourceTransactionCreated => {
                Ok(Self::SourceTransactionCreated)
            }
            grpc_api_types::payments::WebhookEventType::WebhookRefundFailure => {
                Ok(Self::RefundFailure)
            }
            grpc_api_types::payments::WebhookEventType::WebhookRefundSuccess => {
                Ok(Self::RefundSuccess)
            }
            grpc_api_types::payments::WebhookEventType::WebhookRefundProcessing => {
                Ok(Self::RefundProcessing)
            }
            grpc_api_types::payments::WebhookEventType::WebhookRefundReview => {
                Ok(Self::RefundReview)
            }
            grpc_api_types::payments::WebhookEventType::WebhookDisputeOpened => {
                Ok(Self::DisputeOpened)
            }
            grpc_api_types::payments::WebhookEventType::WebhookDisputeExpired => {
                Ok(Self::DisputeExpired)
            }
            grpc_api_types::payments::WebhookEventType::WebhookDisputeAccepted => {
                Ok(Self::DisputeAccepted)
            }
            grpc_api_types::payments::WebhookEventType::WebhookDisputeCancelled => {
                Ok(Self::DisputeCancelled)
            }
            grpc_api_types::payments::WebhookEventType::WebhookDisputeChallenged => {
                Ok(Self::DisputeChallenged)
            }
            grpc_api_types::payments::WebhookEventType::WebhookDisputeWon => Ok(Self::DisputeWon),
            grpc_api_types::payments::WebhookEventType::WebhookDisputeLost => Ok(Self::DisputeLost),
            grpc_api_types::payments::WebhookEventType::MandateActive => Ok(Self::MandateActive),
            grpc_api_types::payments::WebhookEventType::MandateFailed => Ok(Self::MandateFailed),
            grpc_api_types::payments::WebhookEventType::MandateRevoked => Ok(Self::MandateRevoked),
            grpc_api_types::payments::WebhookEventType::PaymentAssociatedDataUpdate => {
                Ok(Self::PaymentAssociatedDataUpdate)
            }
            grpc_api_types::payments::WebhookEventType::EndpointVerification => {
                Ok(Self::EndpointVerification)
            }
            grpc_api_types::payments::WebhookEventType::ExternalAuthenticationAres => {
                Ok(Self::ExternalAuthenticationAres)
            }
            grpc_api_types::payments::WebhookEventType::FrmApproved => Ok(Self::FrmApproved),
            grpc_api_types::payments::WebhookEventType::FrmRejected => Ok(Self::FrmRejected),
            grpc_api_types::payments::WebhookEventType::PayoutSuccess => Ok(Self::PayoutSuccess),
            grpc_api_types::payments::WebhookEventType::PayoutFailure => Ok(Self::PayoutFailure),
            grpc_api_types::payments::WebhookEventType::PayoutProcessing => {
                Ok(Self::PayoutProcessing)
            }
            grpc_api_types::payments::WebhookEventType::PayoutCancelled => {
                Ok(Self::PayoutCancelled)
            }
            grpc_api_types::payments::WebhookEventType::PayoutCreated => Ok(Self::PayoutCreated),
            grpc_api_types::payments::WebhookEventType::PayoutExpired => Ok(Self::PayoutExpired),
            grpc_api_types::payments::WebhookEventType::PayoutReversed => Ok(Self::PayoutReversed),
            grpc_api_types::payments::WebhookEventType::PayoutReviewRequired => {
                Ok(Self::PayoutReviewRequired)
            }
            grpc_api_types::payments::WebhookEventType::RecoveryPaymentFailure => {
                Ok(Self::RecoveryPaymentFailure)
            }
            grpc_api_types::payments::WebhookEventType::RecoveryPaymentSuccess => {
                Ok(Self::RecoveryPaymentSuccess)
            }
            grpc_api_types::payments::WebhookEventType::RecoveryPaymentPending => {
                Ok(Self::RecoveryPaymentPending)
            }
            grpc_api_types::payments::WebhookEventType::RecoveryInvoiceCancel => {
                Ok(Self::RecoveryInvoiceCancel)
            }
            grpc_api_types::payments::WebhookEventType::Unspecified => {
                Ok(Self::IncomingWebhookEventUnspecified)
            }
        }
    }
}

impl ForeignTryFrom<EventType> for grpc_api_types::payments::WebhookEventType {
    type Error = IntegrationError;

    fn foreign_try_from(value: EventType) -> Result<Self, error_stack::Report<Self::Error>> {
        match value {
            EventType::PaymentIntentFailure => Ok(Self::PaymentIntentFailure),
            EventType::PaymentIntentSuccess => Ok(Self::PaymentIntentSuccess),
            EventType::PaymentIntentProcessing => Ok(Self::PaymentIntentProcessing),
            EventType::PaymentIntentPartiallyFunded => Ok(Self::PaymentIntentPartiallyFunded),
            EventType::PaymentIntentCancelled => Ok(Self::PaymentIntentCancelled),
            EventType::PaymentIntentCancelFailure => Ok(Self::PaymentIntentCancelFailure),
            EventType::PaymentIntentAuthorizationSuccess => {
                Ok(Self::PaymentIntentAuthorizationSuccess)
            }
            EventType::PaymentIntentAuthorizationFailure => {
                Ok(Self::PaymentIntentAuthorizationFailure)
            }
            EventType::PaymentIntentExtendAuthorizationSuccess => {
                Ok(Self::PaymentIntentExtendAuthorizationSuccess)
            }
            EventType::PaymentIntentExtendAuthorizationFailure => {
                Ok(Self::PaymentIntentExtendAuthorizationFailure)
            }
            EventType::PaymentIntentCaptureSuccess => Ok(Self::PaymentIntentCaptureSuccess),
            EventType::PaymentIntentCaptureFailure => Ok(Self::PaymentIntentCaptureFailure),
            EventType::PaymentIntentExpired => Ok(Self::PaymentIntentExpired),
            EventType::PaymentActionRequired => Ok(Self::PaymentActionRequired),
            EventType::SourceChargeable => Ok(Self::SourceChargeable),
            EventType::SourceTransactionCreated => Ok(Self::SourceTransactionCreated),
            EventType::RefundFailure => Ok(Self::WebhookRefundFailure),
            EventType::RefundSuccess => Ok(Self::WebhookRefundSuccess),
            EventType::RefundProcessing => Ok(Self::WebhookRefundProcessing),
            EventType::RefundReview => Ok(Self::WebhookRefundReview),
            EventType::DisputeOpened => Ok(Self::WebhookDisputeOpened),
            EventType::DisputeExpired => Ok(Self::WebhookDisputeExpired),
            EventType::DisputeAccepted => Ok(Self::WebhookDisputeAccepted),
            EventType::DisputeCancelled => Ok(Self::WebhookDisputeCancelled),
            EventType::DisputeChallenged => Ok(Self::WebhookDisputeChallenged),
            EventType::DisputeWon => Ok(Self::WebhookDisputeWon),
            EventType::DisputeLost => Ok(Self::WebhookDisputeLost),
            EventType::MandateActive => Ok(Self::MandateActive),
            EventType::MandateFailed => Ok(Self::MandateFailed),
            EventType::MandateRevoked => Ok(Self::MandateRevoked),
            EventType::PaymentAssociatedDataUpdate => Ok(Self::PaymentAssociatedDataUpdate),
            EventType::EndpointVerification => Ok(Self::EndpointVerification),
            EventType::ExternalAuthenticationAres => Ok(Self::ExternalAuthenticationAres),
            EventType::FrmApproved => Ok(Self::FrmApproved),
            EventType::FrmRejected => Ok(Self::FrmRejected),
            EventType::PayoutSuccess => Ok(Self::PayoutSuccess),
            EventType::PayoutFailure => Ok(Self::PayoutFailure),
            EventType::PayoutProcessing => Ok(Self::PayoutProcessing),
            EventType::PayoutCancelled => Ok(Self::PayoutCancelled),
            EventType::PayoutCreated => Ok(Self::PayoutCreated),
            EventType::PayoutExpired => Ok(Self::PayoutExpired),
            EventType::PayoutReversed => Ok(Self::PayoutReversed),
            EventType::PayoutReviewRequired => Ok(Self::PayoutReviewRequired),
            EventType::RecoveryPaymentFailure => Ok(Self::RecoveryPaymentFailure),
            EventType::RecoveryPaymentSuccess => Ok(Self::RecoveryPaymentSuccess),
            EventType::RecoveryPaymentPending => Ok(Self::RecoveryPaymentPending),
            EventType::RecoveryInvoiceCancel => Ok(Self::RecoveryInvoiceCancel),
            EventType::IncomingWebhookEventUnspecified => Ok(Self::Unspecified),

            // Legacy broad categories (for backward compatibility)
            EventType::Payment => Ok(Self::PaymentIntentSuccess), // Map broad Payment to PaymentIntentSuccess
            EventType::Refund => Ok(Self::WebhookRefundSuccess), // Map broad Refund to WebhookRefundSuccess
            EventType::Dispute => Ok(Self::WebhookDisputeOpened), // Map broad Dispute to WebhookDisputeOpened
        }
    }
}

impl ForeignTryFrom<grpc_api_types::payments::HttpMethod> for HttpMethod {
    type Error = WebhookError;

    fn foreign_try_from(
        value: grpc_api_types::payments::HttpMethod,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        match value {
            grpc_api_types::payments::HttpMethod::Unspecified => Ok(Self::Get), // Default
            grpc_api_types::payments::HttpMethod::Get => Ok(Self::Get),
            grpc_api_types::payments::HttpMethod::Post => Ok(Self::Post),
            grpc_api_types::payments::HttpMethod::Put => Ok(Self::Put),
            grpc_api_types::payments::HttpMethod::Delete => Ok(Self::Delete),
        }
    }
}

impl ForeignTryFrom<grpc_api_types::payments::RequestDetails> for RequestDetails {
    type Error = WebhookError;

    fn foreign_try_from(
        value: grpc_api_types::payments::RequestDetails,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let method = HttpMethod::foreign_try_from(value.method())?;

        Ok(Self {
            method,
            uri: value.uri,
            // HTTP header names are case-insensitive. Callers forward them in whatever case
            // they received (`Cko-Signature`, `x-signature`), so normalise once here and
            // connectors look them up in lowercase.
            headers: value
                .headers
                .into_iter()
                .map(|(name, value)| (name.to_ascii_lowercase(), value))
                .collect(),
            body: value.body,
            query_params: value.query_params,
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payments::WebhookSecrets> for ConnectorWebhookSecrets {
    type Error = WebhookError;

    fn foreign_try_from(
        value: grpc_api_types::payments::WebhookSecrets,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        Ok(Self {
            secret: value.secret.into(),
            additional_secret: value.additional_secret.map(Secret::new),
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payments::EventContext> for EventContext {
    type Error = WebhookError;

    fn foreign_try_from(
        value: grpc_api_types::payments::EventContext,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        use grpc_api_types::payments::event_context::EventContext as EventContextOneof;

        let capture_method = match value.event_context {
            Some(EventContextOneof::Payment(payment_ctx)) => payment_ctx
                .capture_method
                .map(|cm| {
                    grpc_api_types::payments::CaptureMethod::try_from(cm)
                        .change_context(WebhookError::WebhookBodyDecodingFailed)
                        .and_then(|cm| {
                            common_enums::CaptureMethod::foreign_try_from(cm)
                                .change_context(WebhookError::WebhookBodyDecodingFailed)
                        })
                })
                .transpose()?,
            // Other resource contexts carry no fields that map to domain EventContext today.
            Some(EventContextOneof::Refund(_))
            | Some(EventContextOneof::Dispute(_))
            | Some(EventContextOneof::Mandate(_))
            | Some(EventContextOneof::Payout(_))
            | None => None,
        };

        Ok(Self { capture_method })
    }
}

impl ForeignTryFrom<grpc_api_types::payments::RedirectResponseSecrets>
    for ConnectorRedirectResponseSecrets
{
    type Error = IntegrationError;

    fn foreign_try_from(
        value: grpc_api_types::payments::RedirectResponseSecrets,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        Ok(Self {
            secret: value.secret.into(),
            additional_secret: value.additional_secret.map(Secret::new),
        })
    }
}

#[derive(Debug, Clone)]
pub struct RefundsData {
    pub refund_id: String,
    pub connector_transaction_id: String,
    pub connector_refund_id: Option<String>,
    pub customer_id: Option<String>,
    pub currency: Currency,
    pub reason: Option<String>,
    pub webhook_url: Option<String>,
    pub connector_feature_data: Option<SecretSerdeValue>,
    pub refund_connector_metadata: Option<SecretSerdeValue>,
    pub payment_money: Money,
    pub refund_money: Money,
    pub refund_status: common_enums::RefundStatus,
    pub merchant_account_id: Option<String>,
    pub capture_method: Option<common_enums::CaptureMethod>,
    pub integrity_object: Option<RefundIntegrityObject>,
    pub browser_info: Option<BrowserInformation>,
    /// Charges associated with the payment
    pub split_refunds: Option<SplitRefundsDetails>,
    /// Unified split settlement for the refund (supersedes split_refunds). Boxed to keep
    /// the enclosing request (and its RouterDataV2 clones) small on the async stack.
    pub split_settlement_refund: Option<Box<SplitSettlementRefund>>,
    /// Connector-side identifier for the original payment that this refund targets.
    pub connector_order_id: Option<String>,
    pub payment_method_data:
        Option<payment_method_data::PaymentMethodData<payment_method_data::DefaultPCIHolder>>,
    /// Merchant-supplied settlement quote for this operation.
    pub currency_conversion_data: Option<CurrencyConversionData>,
    /// How the refunded payment was authorized.
    pub original_authorization_data: Option<OriginalAuthorizationData>,
}

impl Default for RefundsData {
    fn default() -> Self {
        Self {
            refund_id: Default::default(),
            connector_transaction_id: Default::default(),
            connector_refund_id: Default::default(),
            customer_id: Default::default(),
            currency: Default::default(),
            reason: Default::default(),
            webhook_url: Default::default(),
            connector_feature_data: Default::default(),
            refund_connector_metadata: Default::default(),
            payment_money: common_utils::types::Money::from_minor_unit(
                MinorUnit::default(),
                Default::default(),
            ),
            refund_money: common_utils::types::Money::from_minor_unit(
                MinorUnit::default(),
                Default::default(),
            ),
            refund_status: Default::default(),
            merchant_account_id: Default::default(),
            capture_method: Default::default(),
            integrity_object: Default::default(),
            browser_info: Default::default(),
            split_refunds: Default::default(),
            split_settlement_refund: Default::default(),
            connector_order_id: Default::default(),
            payment_method_data: Default::default(),
            currency_conversion_data: Default::default(),
            original_authorization_data: Default::default(),
        }
    }
}

impl RefundsData {
    #[track_caller]
    pub fn get_connector_refund_id(&self) -> Result<String, Error> {
        self.connector_refund_id
            .clone()
            .get_required_value("connector_refund_id")
            .change_context(IntegrationError::MissingConnectorTransactionID {
                context: Default::default(),
            })
    }

    /// The connector's id for the payment being refunded; errors when the
    /// caller sent none (the proto field defaults to an empty string).
    pub fn get_connector_transaction_id(&self) -> Result<String, Error> {
        if self.connector_transaction_id.is_empty() {
            return Err(IntegrationError::MissingConnectorTransactionID {
                context: Default::default(),
            }
            .into());
        }
        Ok(self.connector_transaction_id.clone())
    }

    pub fn get_connector_order_id(&self) -> Result<String, Error> {
        self.connector_order_id
            .clone()
            .ok_or_else(missing_field_err("connector_order_id"))
    }
    pub fn get_webhook_url(&self) -> Result<String, Error> {
        self.webhook_url
            .clone()
            .ok_or_else(missing_field_err("webhook_url"))
    }
    pub fn get_connector_feature_data(&self) -> Result<SecretSerdeValue, Error> {
        self.connector_feature_data
            .clone()
            .ok_or_else(missing_field_err("connector_feature_data"))
    }
    pub fn get_optional_language_from_browser_info(&self) -> Option<String> {
        self.browser_info
            .clone()
            .and_then(|browser_info| browser_info.language)
    }
    pub fn get_ip_address_as_optional(&self) -> Option<Secret<String, IpAddress>> {
        self.browser_info.clone().and_then(|browser_info| {
            browser_info
                .ip_address
                .map(|ip| Secret::new(ip.to_string()))
        })
    }

    pub fn get_ip_address(&self) -> Result<Secret<String, IpAddress>, Error> {
        self.get_ip_address_as_optional()
            .ok_or_else(missing_field_err("browser_info.ip_address"))
    }
}

#[derive(Debug, Clone, Default)]
pub struct MultipleCaptureRequestData {
    pub capture_sequence: i64,
    pub capture_reference: String,
}

#[derive(Debug, Clone)]
pub struct PaymentsCaptureData {
    pub payment_method_data:
        Option<payment_method_data::PaymentMethodData<payment_method_data::DefaultPCIHolder>>,
    pub capture_money: Money,
    /// Total amount authorized so far: the initial authorization plus any incremental authorizations.
    pub total_authorized_money: Option<Money>,
    pub currency: Currency,
    pub connector_transaction_id: ResponseId,
    pub multiple_capture_data: Option<MultipleCaptureRequestData>,
    pub connector_feature_data: Option<SecretSerdeValue>,
    pub integrity_object: Option<CaptureIntegrityObject>,
    /// When true, an amount mismatch between request and connector response is not an
    /// integrity failure, in either direction.
    pub integrity_specifications: Option<IntegritySpecifications>,
    /// Whether overcapture is enabled. When true, a connector-reported amount higher than
    /// the requested amount is not an integrity failure.
    pub is_overcapture_enabled: Option<bool>,
    pub browser_info: Option<BrowserInformation>,
    pub capture_method: Option<common_enums::CaptureMethod>,
    pub metadata: Option<SecretSerdeValue>,
    pub domain_data: Option<DomainData>,
    pub order_tax_money: Option<Money>,
    pub merchant_order_id: Option<String>,
    pub split_payments: Option<SplitPaymentsDetails>,
    /// Unified split settlement (supersedes split_payments). Boxed to keep the
    /// enclosing request (and its RouterDataV2 clones) small on the async stack.
    pub split_settlement: Option<Box<SplitSettlement>>,
    /// Merchant-supplied settlement quote for this operation.
    pub currency_conversion_data: Option<CurrencyConversionData>,
    /// Data from the original authorization this Capture settles.
    pub original_authorization_data: Option<OriginalAuthorizationData>,
}

impl Default for PaymentsCaptureData {
    fn default() -> Self {
        Self {
            domain_data: Default::default(),
            payment_method_data: Default::default(),
            capture_money: common_utils::types::Money::from_minor_unit(
                MinorUnit::default(),
                Default::default(),
            ),
            total_authorized_money: Default::default(),
            original_authorization_data: Default::default(),
            currency: Default::default(),
            connector_transaction_id: Default::default(),
            multiple_capture_data: Default::default(),
            connector_feature_data: Default::default(),
            integrity_object: Default::default(),
            integrity_specifications: Default::default(),
            is_overcapture_enabled: Default::default(),
            browser_info: Default::default(),
            capture_method: Default::default(),
            metadata: Default::default(),
            order_tax_money: Default::default(),
            merchant_order_id: Default::default(),
            split_payments: Default::default(),
            split_settlement: Default::default(),
            currency_conversion_data: Default::default(),
        }
    }
}

impl PaymentsCaptureData {
    pub fn is_multiple_capture(&self) -> bool {
        self.multiple_capture_data.is_some()
    }
    pub fn get_connector_transaction_id(&self) -> CustomResult<String, IntegrationError> {
        match self.connector_transaction_id.clone() {
            ResponseId::ConnectorTransactionId(txn_id) => Ok(txn_id),
            _ => Err(errors::ValidationError::IncorrectValueProvided {
                field_name: "connector_transaction_id",
            })
            .attach_printable("Expected connector transaction ID not found")
            .change_context(IntegrationError::MissingConnectorTransactionID {
                context: Default::default(),
            })?,
        }
    }
    pub fn get_optional_language_from_browser_info(&self) -> Option<String> {
        self.browser_info
            .clone()
            .and_then(|browser_info| browser_info.language)
    }
    pub fn get_ip_address_as_optional(&self) -> Option<Secret<String, IpAddress>> {
        self.browser_info.clone().and_then(|browser_info| {
            browser_info
                .ip_address
                .map(|ip| Secret::new(ip.to_string()))
        })
    }

    pub fn get_ip_address(&self) -> Result<Secret<String, IpAddress>, Error> {
        self.get_ip_address_as_optional()
            .ok_or_else(missing_field_err("browser_info.ip_address"))
    }
}

#[derive(Debug, Clone)]
pub struct SetupMandateRequestData<T: PaymentMethodDataTypes> {
    pub currency: Currency,
    pub payment_method_data: PaymentMethodData<T>,
    pub confirm: bool,
    pub billing_descriptor: Option<BillingDescriptor>,
    pub customer_acceptance: Option<CustomerAcceptance>,
    pub mandate_id: Option<MandateIds>,
    pub setup_future_usage: Option<common_enums::FutureUsage>,
    pub off_session: Option<bool>,
    /// Whether this payment uses a previously stored credential.
    pub is_stored_credential: Option<bool>,
    pub setup_mandate_details: Option<MandateData>,
    pub router_return_url: Option<String>,
    pub webhook_url: Option<String>,
    pub browser_info: Option<BrowserInformation>,
    pub email: Option<Email>,
    pub customer_document_details: Option<CustomerDocumentDetails>,
    pub customer_name: Option<String>,
    pub return_url: Option<String>,
    pub payment_method_type: Option<PaymentMethodType>,
    pub request_incremental_authorization: bool,
    pub metadata: Option<SecretSerdeValue>,
    pub complete_authorize_url: Option<String>,
    pub capture_method: Option<common_enums::CaptureMethod>,
    pub merchant_order_id: Option<String>,
    pub money: Option<Money>,
    pub shipping_cost: Option<MinorUnit>,
    pub customer_id: Option<CustomerId>,
    pub integrity_object: Option<SetupMandateIntegrityObject>,
    pub payment_channel: Option<PaymentChannel>,
    /// The platform the customer paid on (web or a mobile app), from the client's X-Client-Platform header.
    pub client_platform: Option<common_enums::ClientPlatform>,
    pub enable_partial_authorization: Option<bool>,
    /// Opt in to account name verification for supported connectors.
    pub enable_account_name_verification: Option<bool>,
    pub locale: Option<String>,
    pub connector_testing_data: Option<SecretSerdeValue>,
    /// Signals the future intended MIT type for this CIT setup (e.g.
    /// `Recurring`, `Installment`). Mirrors `RepeatPaymentData.mit_category`.
    pub mit_category: Option<common_enums::MitCategory>,
    pub split_payments: Option<SplitPaymentsDetails>,
    pub authentication_data: Option<router_request_types::AuthenticationData>,
    /// Partner / merchant application identifiers (e.g. Checkout metadata udf5).
    pub partner_merchant_identifier_details: Option<PartnerMerchantIdentifierDetails>,
    /// Indicates whether this payment is an account funded transaction (AFT).
    pub is_account_funding_transaction: Option<bool>,
    /// Details about the recipient of funds for account-funded transactions.
    pub recipient_details: Option<RecipientDetails>,
    /// Details about the sender of funds for account-funded transactions.
    pub sender_details: Option<SenderDetails>,
    /// Purpose of payment for the selected connector.
    pub purpose_of_payment: Option<String>,
    /// Connector-specific additional details.
    pub additional_connector_details: Option<AdditionalConnectorDetails>,
    /// Full customer details including date of birth, name, phone, etc.
    pub customer: Option<CustomerInfo>,
    /// Category of the order/service (proto `order_category`), for connectors that
    /// require it on the mandate-setup order.
    pub order_category: Option<String>,
    pub enable_avs_check: Option<bool>,
}

impl<T: PaymentMethodDataTypes> SetupMandateRequestData<T> {
    pub fn get_shipping_money(&self) -> Option<Money> {
        self.shipping_cost.map(|amount| {
            common_utils::types::Money::from_minor_unit(
                amount,
                self.money.as_ref().map_or(self.currency, Money::currency),
            )
        })
    }

    pub fn is_auto_capture(&self) -> bool {
        !matches!(
            self.capture_method,
            Some(common_enums::CaptureMethod::Manual)
                | Some(common_enums::CaptureMethod::ManualMultiple)
        )
    }

    pub fn get_connector_testing_data(&self) -> Option<SecretSerdeValue> {
        self.connector_testing_data.clone()
    }

    pub fn get_browser_info(&self) -> Result<BrowserInformation, Error> {
        self.browser_info
            .clone()
            .ok_or_else(missing_field_err("browser_info"))
    }
    pub fn get_email(&self) -> Result<Email, Error> {
        self.email.clone().ok_or_else(missing_field_err("email"))
    }
    pub fn get_optional_customer_document_details(&self) -> Option<CustomerDocumentDetails> {
        self.customer_document_details.clone()
    }
    pub fn get_customer_document_details(&self) -> Result<CustomerDocumentDetails, Error> {
        self.customer_document_details
            .clone()
            .ok_or_else(missing_field_err("customer_document_details"))
    }
    pub fn is_card(&self) -> bool {
        matches!(self.payment_method_data, PaymentMethodData::Card(_))
    }
    pub fn get_optional_language_from_browser_info(&self) -> Option<String> {
        self.browser_info
            .clone()
            .and_then(|browser_info| browser_info.language)
    }
    pub fn get_webhook_url(&self) -> Result<String, Error> {
        self.webhook_url
            .clone()
            .ok_or_else(missing_field_err("webhook_url"))
    }
    pub fn get_router_return_url(&self) -> Result<String, Error> {
        self.router_return_url
            .clone()
            .ok_or_else(missing_field_err("return_url"))
    }
    pub fn get_ip_address_as_optional(&self) -> Option<Secret<String, IpAddress>> {
        self.browser_info.clone().and_then(|browser_info| {
            browser_info
                .ip_address
                .map(|ip| Secret::new(ip.to_string()))
        })
    }

    pub fn get_ip_address(&self) -> Result<Secret<String, IpAddress>, Error> {
        self.get_ip_address_as_optional()
            .ok_or_else(missing_field_err("browser_info.ip_address"))
    }
}

#[derive(Debug, Clone)]
pub struct RepeatPaymentData<T: PaymentMethodDataTypes> {
    pub mandate_reference: MandateReferenceId,
    pub money: Money,
    pub currency: Currency,
    pub merchant_order_id: Option<String>,
    pub metadata: Option<SecretSerdeValue>,
    pub webhook_url: Option<String>,
    pub integrity_object: Option<RepeatPaymentIntegrityObject>,
    /// When true, an amount mismatch between request and connector response is not an
    /// integrity failure, in either direction.
    pub integrity_specifications: Option<IntegritySpecifications>,
    pub capture_method: Option<common_enums::CaptureMethod>,
    pub browser_info: Option<BrowserInformation>,
    pub email: Option<Email>,
    pub customer_document_details: Option<CustomerDocumentDetails>,
    pub payment_method_type: Option<PaymentMethodType>,
    pub connector_feature_data: Option<SecretSerdeValue>,
    pub off_session: Option<bool>,
    pub router_return_url: Option<String>,
    /// Hyperswitch complete-authorize URL, used as the PayPal return target when a
    /// wallet MIT requires buyer re-approval so the buyer returns to HS for completion.
    pub complete_authorize_url: Option<String>,
    pub split_payments: Option<SplitPaymentsDetails>,
    /// Unified split settlement (supersedes split_payments). Boxed to keep the
    /// enclosing request (and its RouterDataV2 clones) small on the async stack.
    pub split_settlement: Option<Box<SplitSettlement>>,
    pub recurring_mandate_payment_data: Option<router_data::RecurringMandatePaymentData>,
    pub shipping_cost: Option<MinorUnit>,
    pub payment_channel: Option<PaymentChannel>,
    pub mit_category: Option<common_enums::MitCategory>,
    pub enable_partial_authorization: Option<bool>,
    pub billing_descriptor: Option<BillingDescriptor>,
    pub payment_method_data: PaymentMethodData<T>,
    pub authentication_data: Option<router_request_types::AuthenticationData>,
    pub locale: Option<String>,
    pub connector_testing_data: Option<SecretSerdeValue>,
    pub merchant_account_id: Option<Secret<String>>,
    pub merchant_configured_currency: Option<Currency>,
    pub additional_payment_data: Option<AdditionalPaymentData>,
    /// Partner / merchant application identifiers (e.g. Adyen applicationInfo).
    pub partner_merchant_identifier_details: Option<PartnerMerchantIdentifierDetails>,
    /// Indicates whether this payment is an account funded transaction (AFT).
    pub is_account_funding_transaction: Option<bool>,
    /// Details about the recipient of funds for account-funded transactions.
    pub recipient_details: Option<RecipientDetails>,
    /// Details about the sender of funds for account-funded transactions.
    pub sender_details: Option<SenderDetails>,
    /// Purpose of payment for the selected connector.
    pub purpose_of_payment: Option<String>,
    /// Connector-specific additional details.
    pub additional_connector_details: Option<AdditionalConnectorDetails>,
    /// Full customer details including date of birth, name, phone, etc.
    pub customer: Option<CustomerInfo>,
    /// Merchant-supplied settlement quote for this operation.
    pub currency_conversion_data: Option<CurrencyConversionData>,
}

impl<T: PaymentMethodDataTypes> RepeatPaymentData<T> {
    pub fn get_shipping_money(&self) -> Option<Money> {
        self.shipping_cost.map(|amount| {
            common_utils::types::Money::from_minor_unit(amount, self.money.currency())
        })
    }

    pub fn get_connector_testing_data(&self) -> Option<SecretSerdeValue> {
        self.connector_testing_data.clone()
    }

    pub fn get_mandate_reference(&self) -> &MandateReferenceId {
        &self.mandate_reference
    }
    /// Returns true if payment should be automatically captured, false for manual capture.
    ///
    /// Maps capture methods to boolean intent:
    /// - Automatic/SequentialAutomatic/None → true (auto capture)
    /// - Manual/ManualMultiple/Scheduled → false (manual capture)
    ///
    /// Note: This is a pure getter, not a validation. Connectors that don't support
    /// specific capture methods should validate explicitly during request building.
    pub fn is_auto_capture(&self) -> bool {
        !matches!(
            self.capture_method,
            Some(common_enums::CaptureMethod::Manual)
                | Some(common_enums::CaptureMethod::ManualMultiple)
                | Some(common_enums::CaptureMethod::Scheduled)
        )
    }
    pub fn get_optional_language_from_browser_info(&self) -> Option<String> {
        self.browser_info
            .clone()
            .and_then(|browser_info| browser_info.language)
    }
    pub fn get_webhook_url(&self) -> Result<String, Error> {
        self.webhook_url
            .clone()
            .ok_or_else(missing_field_err("webhook_url"))
    }
    pub fn get_router_return_url(&self) -> Result<String, Error> {
        self.router_return_url
            .clone()
            .ok_or_else(missing_field_err("return_url"))
    }
    pub fn get_email(&self) -> Result<Email, Error> {
        self.email.clone().ok_or_else(missing_field_err("email"))
    }
    pub fn get_optional_customer_document_details(&self) -> Option<CustomerDocumentDetails> {
        self.customer_document_details.clone()
    }
    pub fn get_customer_document_details(&self) -> Result<CustomerDocumentDetails, Error> {
        self.customer_document_details
            .clone()
            .ok_or_else(missing_field_err("customer_document_details"))
    }
    pub fn get_recurring_mandate_payment_data(
        &self,
    ) -> Result<router_data::RecurringMandatePaymentData, Error> {
        self.recurring_mandate_payment_data
            .to_owned()
            .ok_or_else(missing_field_err("recurring_mandate_payment_data"))
    }
    pub fn get_ip_address_as_optional(&self) -> Option<Secret<String, IpAddress>> {
        self.browser_info.clone().and_then(|browser_info| {
            browser_info
                .ip_address
                .map(|ip| Secret::new(ip.to_string()))
        })
    }
    pub fn connector_mandate_id(&self) -> Option<String> {
        match &self.mandate_reference {
            MandateReferenceId::ConnectorMandateId(connector_mandate_ids) => {
                connector_mandate_ids.get_connector_mandate_id()
            }
            MandateReferenceId::NetworkMandateId(_)
            | MandateReferenceId::NetworkTokenWithNTI(_) => None,
        }
    }
    pub fn get_optional_email(&self) -> Option<Email> {
        self.email.clone()
    }

    pub fn get_network_mandate_id(&self) -> Option<String> {
        match &self.mandate_reference {
            MandateReferenceId::NetworkMandateId(network_mandate_id) => {
                Some(network_mandate_id.network_transaction_id.clone())
            }
            MandateReferenceId::ConnectorMandateId(_)
            | MandateReferenceId::NetworkTokenWithNTI(_) => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AcceptDisputeData {
    pub connector_dispute_id: String,
    pub integrity_object: Option<AcceptDisputeIntegrityObject>,
}

#[derive(Debug, Clone)]
pub struct DisputeFlowData {
    pub dispute_id: Option<String>,
    pub connector_dispute_id: String,
    pub connectors: Arc<Connectors>,
    pub defense_reason_code: Option<String>,
    pub connector_request_reference_id: String,
    pub raw_connector_response: Option<Secret<String>>,
    pub typed_connector_response: Option<common_utils::events::TypedConnectorResponse>,
    pub raw_connector_request: Option<Secret<String>>,
    pub typed_connector_request: Option<String>,
    pub connector_response_headers: Option<http::HeaderMap>,
}

impl RawConnectorRequestResponse for DisputeFlowData {
    fn set_raw_connector_response(&mut self, response: Option<Secret<String>>) {
        self.raw_connector_response = response;
    }

    fn get_raw_connector_response(&self) -> Option<Secret<String>> {
        self.raw_connector_response.clone()
    }

    fn set_raw_connector_request(&mut self, request: Option<Secret<String>>) {
        self.raw_connector_request = request;
    }

    fn get_raw_connector_request(&self) -> Option<Secret<String>> {
        self.raw_connector_request.clone()
    }

    fn set_typed_connector_response(
        &mut self,
        response: Option<common_utils::events::TypedConnectorResponse>,
    ) {
        self.typed_connector_response = response;
    }

    fn get_typed_connector_response(
        &self,
    ) -> Option<&common_utils::events::TypedConnectorResponse> {
        self.typed_connector_response.as_ref()
    }

    fn set_typed_connector_request(&mut self, request: Option<String>) {
        self.typed_connector_request = request;
    }

    fn get_typed_connector_request(&self) -> Option<String> {
        self.typed_connector_request.clone()
    }
}

impl ConnectorResponseHeaders for DisputeFlowData {
    fn set_connector_response_headers(&mut self, headers: Option<http::HeaderMap>) {
        self.connector_response_headers = headers;
    }

    fn get_connector_response_headers(&self) -> Option<&http::HeaderMap> {
        self.connector_response_headers.as_ref()
    }
}

#[derive(Debug, Clone)]
pub struct VerifyWebhookSourceFlowData {
    pub connectors: Arc<Connectors>,
    pub connector_request_reference_id: String,
    pub raw_connector_response: Option<Secret<String>>,
    pub typed_connector_response: Option<common_utils::events::TypedConnectorResponse>,
    pub raw_connector_request: Option<Secret<String>>,
    pub typed_connector_request: Option<String>,
    pub connector_response_headers: Option<http::HeaderMap>,
}

impl RawConnectorRequestResponse for VerifyWebhookSourceFlowData {
    fn set_raw_connector_response(&mut self, response: Option<Secret<String>>) {
        self.raw_connector_response = response;
    }

    fn get_raw_connector_response(&self) -> Option<Secret<String>> {
        self.raw_connector_response.clone()
    }

    fn get_raw_connector_request(&self) -> Option<Secret<String>> {
        self.raw_connector_request.clone()
    }

    fn set_raw_connector_request(&mut self, request: Option<Secret<String>>) {
        self.raw_connector_request = request;
    }

    fn set_typed_connector_response(
        &mut self,
        response: Option<common_utils::events::TypedConnectorResponse>,
    ) {
        self.typed_connector_response = response;
    }

    fn get_typed_connector_response(
        &self,
    ) -> Option<&common_utils::events::TypedConnectorResponse> {
        self.typed_connector_response.as_ref()
    }

    fn set_typed_connector_request(&mut self, request: Option<String>) {
        self.typed_connector_request = request;
    }

    fn get_typed_connector_request(&self) -> Option<String> {
        self.typed_connector_request.clone()
    }
}

impl ConnectorResponseHeaders for VerifyWebhookSourceFlowData {
    fn set_connector_response_headers(&mut self, headers: Option<http::HeaderMap>) {
        self.connector_response_headers = headers;
    }

    fn get_connector_response_headers(&self) -> Option<&http::HeaderMap> {
        self.connector_response_headers.as_ref()
    }
}

#[derive(Debug, Clone)]
pub struct RefreshPaymentMethodFlowData {
    pub connectors: Arc<Connectors>,
    pub connector_request_reference_id: String,
    /// Provider's encrypted form only — never decrypted payment method data.
    pub raw_connector_response: Option<Secret<String>>,
    pub typed_connector_response: Option<common_utils::events::TypedConnectorResponse>,
    pub raw_connector_request: Option<Secret<String>>,
    pub typed_connector_request: Option<String>,
    pub connector_response_headers: Option<http::HeaderMap>,
}

impl RawConnectorRequestResponse for RefreshPaymentMethodFlowData {
    fn set_raw_connector_response(&mut self, response: Option<Secret<String>>) {
        self.raw_connector_response = response;
    }

    fn get_raw_connector_response(&self) -> Option<Secret<String>> {
        self.raw_connector_response.clone()
    }

    fn get_raw_connector_request(&self) -> Option<Secret<String>> {
        self.raw_connector_request.clone()
    }

    fn set_raw_connector_request(&mut self, request: Option<Secret<String>>) {
        self.raw_connector_request = request;
    }

    fn set_typed_connector_response(
        &mut self,
        response: Option<common_utils::events::TypedConnectorResponse>,
    ) {
        self.typed_connector_response = response;
    }

    fn get_typed_connector_response(
        &self,
    ) -> Option<&common_utils::events::TypedConnectorResponse> {
        self.typed_connector_response.as_ref()
    }

    fn set_typed_connector_request(&mut self, request: Option<String>) {
        self.typed_connector_request = request;
    }

    fn get_typed_connector_request(&self) -> Option<String> {
        self.typed_connector_request.clone()
    }
}

impl ConnectorResponseHeaders for RefreshPaymentMethodFlowData {
    fn set_connector_response_headers(&mut self, headers: Option<http::HeaderMap>) {
        self.connector_response_headers = headers;
    }

    fn get_connector_response_headers(&self) -> Option<&http::HeaderMap> {
        self.connector_response_headers.as_ref()
    }
}

#[derive(Debug, Clone)]
pub struct DisputeResponseData {
    pub connector_dispute_id: String,
    pub dispute_status: DisputeStatus,
    pub connector_dispute_status: Option<String>,
    pub status_code: u16,
}

#[derive(Debug, Clone, Default)]
pub struct SubmitEvidenceData {
    pub dispute_id: Option<String>,
    pub connector_dispute_id: String,
    pub integrity_object: Option<SubmitEvidenceIntegrityObject>,
    pub access_activity_log: Option<String>,
    pub billing_address: Option<String>,

    pub cancellation_policy: Option<Vec<u8>>,
    pub cancellation_policy_file_type: Option<String>,
    pub cancellation_policy_provider_file_id: Option<String>,
    pub cancellation_policy_disclosure: Option<String>,
    pub cancellation_rebuttal: Option<String>,

    pub customer_communication: Option<Vec<u8>>,
    pub customer_communication_file_type: Option<String>,
    pub customer_communication_provider_file_id: Option<String>,
    pub customer_email_address: Option<Secret<String, EmailStrategy>>,
    pub customer_name: Option<String>,
    pub customer_purchase_ip: Option<String>,

    pub customer_signature: Option<Vec<u8>>,
    pub customer_signature_file_type: Option<String>,
    pub customer_signature_provider_file_id: Option<String>,

    pub product_description: Option<String>,

    pub receipt: Option<Vec<u8>>,
    pub receipt_file_type: Option<String>,
    pub receipt_provider_file_id: Option<String>,

    pub refund_policy: Option<Vec<u8>>,
    pub refund_policy_file_type: Option<String>,
    pub refund_policy_provider_file_id: Option<String>,
    pub refund_policy_disclosure: Option<String>,
    pub refund_refusal_explanation: Option<String>,

    pub service_date: Option<String>,
    pub service_documentation: Option<Vec<u8>>,
    pub service_documentation_file_type: Option<String>,
    pub service_documentation_provider_file_id: Option<String>,

    pub shipping_address: Option<String>,
    pub shipping_carrier: Option<String>,
    pub shipping_date: Option<String>,
    pub shipping_documentation: Option<Vec<u8>>,
    pub shipping_documentation_file_type: Option<String>,
    pub shipping_documentation_provider_file_id: Option<String>,
    pub shipping_tracking_number: Option<String>,

    pub invoice_showing_distinct_transactions: Option<Vec<u8>>,
    pub invoice_showing_distinct_transactions_file_type: Option<String>,
    pub invoice_showing_distinct_transactions_provider_file_id: Option<String>,

    pub recurring_transaction_agreement: Option<Vec<u8>>,
    pub recurring_transaction_agreement_file_type: Option<String>,
    pub recurring_transaction_agreement_provider_file_id: Option<String>,

    pub uncategorized_file: Option<Vec<u8>>,
    pub uncategorized_file_type: Option<String>,
    pub uncategorized_file_provider_file_id: Option<String>,
    pub uncategorized_text: Option<String>,
}

/// The trait that provides specifications about the connector
pub trait ConnectorSpecifications {
    /// Details related to payment method supported by the connector
    fn get_supported_payment_methods(&self) -> Option<&'static SupportedPaymentMethods> {
        None
    }

    /// Supported webhooks flows
    fn get_supported_webhook_flows(&self) -> Option<&'static [EventClass]> {
        None
    }

    /// About the connector
    fn get_connector_about(&self) -> Option<&'static ConnectorInfo> {
        None
    }
}

#[macro_export]
macro_rules! capture_method_not_supported {
    ($connector:expr, $capture_method:expr) => {
        Err(errors::IntegrationError::NotSupported {
            message: format!("{} for selected payment method", $capture_method),
            connector: $connector,
            context: Default::default(),
        }
        .into())
    };
    ($connector:expr, $capture_method:expr, $payment_method_type:expr) => {
        Err(errors::IntegrationError::NotSupported {
            message: format!("{} for {}", $capture_method, $payment_method_type),
            connector: $connector,
            context: Default::default(),
        }
        .into())
    };
}

#[macro_export]
macro_rules! payment_method_not_supported {
    ($connector:expr, $payment_method:expr, $payment_method_type:expr) => {
        Err(errors::IntegrationError::NotSupported {
            message: format!(
                "Payment method {} with type {} is not supported",
                $payment_method, $payment_method_type
            ),
            connector: $connector,
            context: Default::default(),
        }
        .into())
    };
}

impl<T: PaymentMethodDataTypes> From<PaymentMethodData<T>> for PaymentMethodDataType {
    fn from(pm_data: PaymentMethodData<T>) -> Self {
        match pm_data {
            PaymentMethodData::Card(_) => Self::Card,
            PaymentMethodData::CardWithNoCvc(_) => Self::CardWithNoCvc,
            PaymentMethodData::CardRedirect(card_redirect_data) => match card_redirect_data {
                payment_method_data::CardRedirectData::Knet {} => Self::Knet,
                payment_method_data::CardRedirectData::Benefit {} => Self::Benefit,
                payment_method_data::CardRedirectData::MomoAtm {} => Self::MomoAtm,
                payment_method_data::CardRedirectData::CardRedirect {} => Self::CardRedirect,
                // `PaymentMethodDataType` is only a `HashSet` key for
                // `is_mandate_supported`; WebPay has no mandate support, so it
                // shares the generic card-redirect key rather than needing one
                // of its own.
                payment_method_data::CardRedirectData::Webpay {} => Self::CardRedirect,
            },
            PaymentMethodData::Wallet(wallet_data) => match wallet_data {
                payment_method_data::WalletData::BluecodeRedirect { .. } => Self::Bluecode,
                payment_method_data::WalletData::AliPayQr(_) => Self::AliPayQr,
                payment_method_data::WalletData::AliPayRedirect(_) => Self::AliPayRedirect,
                payment_method_data::WalletData::AliPayHkRedirect(_) => Self::AliPayHkRedirect,
                payment_method_data::WalletData::AliPayHkQr(_) => Self::AliPayHkQr,
                payment_method_data::WalletData::MomoRedirect(_) => Self::MomoRedirect,
                payment_method_data::WalletData::KakaoPayRedirect(_) => Self::KakaoPayRedirect,
                payment_method_data::WalletData::GoPayRedirect(_) => Self::GoPayRedirect,
                payment_method_data::WalletData::GcashRedirect(_) => Self::GcashRedirect,
                payment_method_data::WalletData::ApplePay(_) => Self::ApplePay,
                payment_method_data::WalletData::ApplePayRedirect(_) => Self::ApplePayRedirect,
                payment_method_data::WalletData::ApplePayThirdPartySdk(_) => {
                    Self::ApplePayThirdPartySdk
                }
                payment_method_data::WalletData::DanaRedirect {} => Self::DanaRedirect,
                payment_method_data::WalletData::LinePayRedirect {} => Self::LinePayRedirect,
                payment_method_data::WalletData::GrabpayRedirect {} => Self::GrabpayRedirect,
                payment_method_data::WalletData::GooglePay(_) => Self::GooglePay,
                payment_method_data::WalletData::GooglePayRedirect(_) => Self::GooglePayRedirect,
                payment_method_data::WalletData::GooglePayThirdPartySdk(_) => {
                    Self::GooglePayThirdPartySdk
                }
                payment_method_data::WalletData::MbWayRedirect(_) => Self::MbWayRedirect,
                payment_method_data::WalletData::MobilePayRedirect(_) => Self::MobilePayRedirect,
                payment_method_data::WalletData::PaypalRedirect(_) => Self::PaypalRedirect,
                payment_method_data::WalletData::PaypalSdk(_) => Self::PaypalSdk,
                payment_method_data::WalletData::SamsungPay(_) => Self::SamsungPay,
                payment_method_data::WalletData::TwintRedirect {} => Self::TwintRedirect,
                payment_method_data::WalletData::VippsRedirect {} => Self::VippsRedirect,
                payment_method_data::WalletData::TouchNGoRedirect(_) => Self::TouchNGoRedirect,
                payment_method_data::WalletData::WeChatPayRedirect(_) => Self::WeChatPayRedirect,
                payment_method_data::WalletData::WeChatPayQr(_) => Self::WeChatPayQr,
                payment_method_data::WalletData::CashappQr(_) => Self::CashappQr,
                payment_method_data::WalletData::SwishQr(_) => Self::SwishQr,
                payment_method_data::WalletData::Mifinity(_) => Self::Mifinity,
                payment_method_data::WalletData::AmazonPayRedirect(_) => Self::AmazonPayRedirect,
                payment_method_data::WalletData::Paze(_) => Self::Paze,
                payment_method_data::WalletData::RevolutPay(_) => Self::RevolutPay,
                payment_method_data::WalletData::MbWay(_) => Self::MbWay,
                payment_method_data::WalletData::Satispay(_) => Self::Satispay,
                payment_method_data::WalletData::SatispayIntent(_) => Self::Satispay,
                payment_method_data::WalletData::SatispayQr(_) => Self::Satispay,
                payment_method_data::WalletData::Wero(_) => Self::Wero,
                payment_method_data::WalletData::LazyPayRedirect(_) => Self::LazyPayRedirect,
                payment_method_data::WalletData::Masterpass {} => Self::Masterpass,
                payment_method_data::WalletData::PhonePeRedirect(_) => Self::PhonePeRedirect,
                payment_method_data::WalletData::BillDeskRedirect(_) => Self::BillDeskRedirect,
                payment_method_data::WalletData::CashfreeRedirect(_) => Self::CashfreeRedirect,
                payment_method_data::WalletData::PayURedirect(_) => Self::PayURedirect,
                payment_method_data::WalletData::EaseBuzzRedirect(_) => Self::EaseBuzzRedirect,
                payment_method_data::WalletData::PaymayaRedirect(_) => Self::PaymayaRedirect,
                payment_method_data::WalletData::PayhereRedirect {} => Self::PayhereRedirect,
                payment_method_data::WalletData::BoostRedirect {} => Self::BoostRedirect,
                payment_method_data::WalletData::AliPayPlusRedirect {} => Self::AliPayPlusRedirect,
                payment_method_data::WalletData::QwikcilverWalletDirect(_) => {
                    Self::QwikcilverWalletDirect
                }
                payment_method_data::WalletData::Skrill(_) => Self::Skrill,
                payment_method_data::WalletData::Neteller(_) => Self::Neteller,
                payment_method_data::WalletData::PaypayRedirect(_) => Self::PaypayRedirect,
                payment_method_data::WalletData::NaverpayRedirect(_) => Self::NaverpayRedirect,
                payment_method_data::WalletData::TruemoneyWalletRedirect(_) => {
                    Self::TruemoneyWalletRedirect
                }
                payment_method_data::WalletData::RabbitLinePayRedirect(_) => {
                    Self::RabbitLinePayRedirect
                }
                payment_method_data::WalletData::TruemoneyWalletQr(_) => Self::TruemoneyWalletQr,
                payment_method_data::WalletData::RabbitLinePayQr(_) => Self::RabbitLinePayQr,
            },
            PaymentMethodData::PayLater(pay_later_data) => match pay_later_data {
                payment_method_data::PayLaterData::KlarnaRedirect { .. } => Self::KlarnaRedirect,
                payment_method_data::PayLaterData::KlarnaSdk { .. } => Self::KlarnaSdk,
                payment_method_data::PayLaterData::AffirmRedirect {} => Self::AffirmRedirect,
                payment_method_data::PayLaterData::AfterpayClearpayRedirect { .. } => {
                    Self::AfterpayClearpayRedirect
                }
                payment_method_data::PayLaterData::PayBrightRedirect {} => Self::PayBrightRedirect,
                payment_method_data::PayLaterData::WalleyRedirect {} => Self::WalleyRedirect,
                payment_method_data::PayLaterData::AlmaRedirect {} => Self::AlmaRedirect,
                payment_method_data::PayLaterData::TamaraRedirect {} => Self::TamaraRedirect,
                payment_method_data::PayLaterData::AtomeRedirect {} => Self::AtomeRedirect,
                payment_method_data::PayLaterData::FloatRedirect {} => Self::FloatRedirect,
                payment_method_data::PayLaterData::PayflexRedirect {} => Self::PayflexRedirect,
                payment_method_data::PayLaterData::HappyPayRedirect {} => Self::HappyPayRedirect,
                payment_method_data::PayLaterData::PayjustnowRedirect {} => {
                    Self::PayjustnowRedirect
                }
            },
            PaymentMethodData::BankRedirect(bank_redirect_data) => match bank_redirect_data {
                payment_method_data::BankRedirectData::BancontactCard { .. } => {
                    Self::BancontactCard
                }
                payment_method_data::BankRedirectData::BancontactIntent { .. } => {
                    Self::BancontactCard
                }
                payment_method_data::BankRedirectData::BancontactQr { .. } => Self::BancontactCard,
                payment_method_data::BankRedirectData::Bizum {} => Self::Bizum,
                payment_method_data::BankRedirectData::Blik { .. } => Self::Blik,
                payment_method_data::BankRedirectData::Eps { .. } => Self::Eps,
                payment_method_data::BankRedirectData::Giropay { .. } => Self::Giropay,
                payment_method_data::BankRedirectData::Ideal { .. } => Self::Ideal,
                payment_method_data::BankRedirectData::Interac { .. } => Self::Interac,
                payment_method_data::BankRedirectData::OnlineBankingCzechRepublic { .. } => {
                    Self::OnlineBankingCzechRepublic
                }
                payment_method_data::BankRedirectData::OnlineBankingFinland { .. } => {
                    Self::OnlineBankingFinland
                }
                payment_method_data::BankRedirectData::OnlineBankingPoland { .. } => {
                    Self::OnlineBankingPoland
                }
                payment_method_data::BankRedirectData::OnlineBankingSlovakia { .. } => {
                    Self::OnlineBankingSlovakia
                }
                payment_method_data::BankRedirectData::OpenBankingUk { .. } => Self::OpenBankingUk,
                payment_method_data::BankRedirectData::Przelewy24 { .. } => Self::Przelewy24,
                payment_method_data::BankRedirectData::Sofort { .. } => Self::Sofort,
                payment_method_data::BankRedirectData::Trustly { .. } => Self::Trustly,
                payment_method_data::BankRedirectData::OnlineBankingFpx { .. } => {
                    Self::OnlineBankingFpx
                }
                payment_method_data::BankRedirectData::OnlineBankingThailand { .. } => {
                    Self::OnlineBankingThailand
                }
                payment_method_data::BankRedirectData::LocalBankRedirect {} => {
                    Self::LocalBankRedirect
                }
                payment_method_data::BankRedirectData::Eft { .. } => Self::Eft,
                payment_method_data::BankRedirectData::OpenBanking { .. } => Self::OpenBanking,
                payment_method_data::BankRedirectData::Netbanking { .. } => Self::Netbanking,
            },
            PaymentMethodData::BankDebit(bank_debit_data) => match bank_debit_data {
                payment_method_data::BankDebitData::AchBankDebit { .. } => Self::AchBankDebit,
                payment_method_data::BankDebitData::SepaBankDebit { .. } => Self::SepaBankDebit,
                payment_method_data::BankDebitData::BecsBankDebit { .. } => Self::BecsBankDebit,
                payment_method_data::BankDebitData::BacsBankDebit { .. } => Self::BacsBankDebit,
                payment_method_data::BankDebitData::SepaGuaranteedBankDebit { .. } => {
                    Self::SepaGuaranteedBankDebit
                }
                payment_method_data::BankDebitData::EftBankDebit { .. } => Self::EftBankDebit,
            },
            PaymentMethodData::BankTransfer(bank_transfer_data) => match *bank_transfer_data {
                payment_method_data::BankTransferData::AchBankTransfer { .. } => {
                    Self::AchBankTransfer
                }
                payment_method_data::BankTransferData::SepaBankTransfer { .. } => {
                    Self::SepaBankTransfer
                }
                payment_method_data::BankTransferData::BacsBankTransfer { .. } => {
                    Self::BacsBankTransfer
                }
                payment_method_data::BankTransferData::MultibancoBankTransfer { .. } => {
                    Self::MultibancoBankTransfer
                }
                payment_method_data::BankTransferData::PermataBankTransfer { .. } => {
                    Self::PermataBankTransfer
                }
                payment_method_data::BankTransferData::BcaBankTransfer { .. } => {
                    Self::BcaBankTransfer
                }
                payment_method_data::BankTransferData::BniVaBankTransfer { .. } => {
                    Self::BniVaBankTransfer
                }
                payment_method_data::BankTransferData::BriVaBankTransfer { .. } => {
                    Self::BriVaBankTransfer
                }
                payment_method_data::BankTransferData::CimbVaBankTransfer { .. } => {
                    Self::CimbVaBankTransfer
                }
                payment_method_data::BankTransferData::DanamonVaBankTransfer { .. } => {
                    Self::DanamonVaBankTransfer
                }
                payment_method_data::BankTransferData::MandiriVaBankTransfer { .. } => {
                    Self::MandiriVaBankTransfer
                }
                payment_method_data::BankTransferData::Pix { .. } => Self::Pix,
                payment_method_data::BankTransferData::Pse {} => Self::Pse,
                payment_method_data::BankTransferData::LocalBankTransfer { .. } => {
                    Self::LocalBankTransfer
                }
                payment_method_data::BankTransferData::InstantBankTransfer { .. } => {
                    Self::InstantBankTransfer
                }
                payment_method_data::BankTransferData::InstantBankTransferFinland { .. } => {
                    Self::InstantBankTransferFinland
                }
                payment_method_data::BankTransferData::InstantBankTransferPoland { .. } => {
                    Self::InstantBankTransferPoland
                }
                payment_method_data::BankTransferData::IndonesianBankTransfer { .. } => {
                    Self::IndonesianBankTransfer
                }
                payment_method_data::BankTransferData::PeachEft {} => Self::PeachEft,
            },
            PaymentMethodData::Crypto(_) => Self::Crypto,
            PaymentMethodData::MandatePayment => Self::MandatePayment,
            PaymentMethodData::Reward => Self::Reward,
            PaymentMethodData::Upi(_) => Self::Upi,
            PaymentMethodData::Voucher(voucher_data) => match voucher_data {
                payment_method_data::VoucherData::Boleto(_) => Self::Boleto,
                payment_method_data::VoucherData::Efecty => Self::Efecty,
                payment_method_data::VoucherData::PagoEfectivo => Self::PagoEfectivo,
                payment_method_data::VoucherData::RedCompra => Self::RedCompra,
                payment_method_data::VoucherData::RedPagos => Self::RedPagos,
                payment_method_data::VoucherData::Alfamart(_) => Self::Alfamart,
                payment_method_data::VoucherData::Indomaret(_) => Self::Indomaret,
                payment_method_data::VoucherData::Oxxo => Self::Oxxo,
                payment_method_data::VoucherData::SevenEleven(_) => Self::SevenEleven,
                payment_method_data::VoucherData::Lawson(_) => Self::Lawson,
                payment_method_data::VoucherData::MiniStop(_) => Self::MiniStop,
                payment_method_data::VoucherData::FamilyMart(_) => Self::FamilyMart,
                payment_method_data::VoucherData::Seicomart(_) => Self::Seicomart,
                payment_method_data::VoucherData::PayEasy(_) => Self::PayEasy,
            },
            PaymentMethodData::RealTimePayment(real_time_payment_data) => {
                match *real_time_payment_data {
                    payment_method_data::RealTimePaymentData::DuitNow {} => Self::DuitNow,
                    payment_method_data::RealTimePaymentData::Fps {} => Self::Fps,
                    payment_method_data::RealTimePaymentData::PromptPay {} => Self::PromptPay,
                    payment_method_data::RealTimePaymentData::VietQr {} => Self::VietQr,
                }
            }
            PaymentMethodData::GiftCard(gift_card_data) => match *gift_card_data {
                payment_method_data::GiftCardData::Givex(_) => Self::Givex,
                payment_method_data::GiftCardData::PaySafeCard {} => Self::PaySafeCar,
            },
            PaymentMethodData::PaymentMethodToken(_) => Self::PaymentMethodToken,
            PaymentMethodData::OpenBanking(data) => match data {
                payment_method_data::OpenBankingData::OpenBankingPIS {} => Self::OpenBanking,
            },
            PaymentMethodData::CardDetailsForNetworkTransactionId(_) => {
                Self::CardDetailsForNetworkTransactionId
            }
            PaymentMethodData::NetworkToken(_) => Self::NetworkToken,
            PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_) => {
                Self::NetworkToken
            }
            PaymentMethodData::WalletProxy(wallet_proxy) => match wallet_proxy {
                payment_method_data::WalletProxyData::ApplePay(_) => Self::ApplePay,
                payment_method_data::WalletProxyData::GooglePay(_) => Self::GooglePay,
            },
            PaymentMethodData::MobilePayment(mobile_payment_data) => match mobile_payment_data {
                payment_method_data::MobilePaymentData::DirectCarrierBilling { .. } => {
                    Self::DirectCarrierBilling
                }
            },
        }
    }
}

#[derive(Debug, Clone)]
pub struct DisputeDefendData {
    pub dispute_id: String,
    pub connector_dispute_id: String,
    pub defense_reason_code: String,
    pub integrity_object: Option<DefendDisputeIntegrityObject>,
}

pub trait SupportedPaymentMethodsExt {
    fn add(
        &mut self,
        payment_method: PaymentMethod,
        payment_method_type: PaymentMethodType,
        payment_method_details: PaymentMethodDetails,
    );
}

impl SupportedPaymentMethodsExt for SupportedPaymentMethods {
    fn add(
        &mut self,
        payment_method: PaymentMethod,
        payment_method_type: PaymentMethodType,
        payment_method_details: PaymentMethodDetails,
    ) {
        if let Some(payment_method_data) = self.get_mut(&payment_method) {
            payment_method_data.insert(payment_method_type, payment_method_details);
        } else {
            let mut payment_method_type_metadata = PaymentMethodTypeMetadata::new();
            payment_method_type_metadata.insert(payment_method_type, payment_method_details);

            self.insert(payment_method, payment_method_type_metadata);
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[serde(deny_unknown_fields)]
/// Fee information for Split Payments to be charged on the payment being collected
pub enum SplitPaymentsDetails {
    /// StripeSplitPayment
    StripeSplitPayment(StripeSplitPaymentData),
    /// AdyenSplitPayment
    AdyenSplitPayment(AdyenSplitData),
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
/// Fee information for Split Payments to be charged on the payment being collected for Stripe
pub struct StripeSplitPaymentData {
    /// Stripe's charge type
    pub charge_type: common_enums::PaymentChargeType,

    /// Platform fees to be collected on the payment
    pub application_fees: Option<MinorUnit>,

    /// Identifier for the reseller's account where the funds were transferred
    pub transfer_account_id: String,

    /// The Stripe account ID that these funds are intended for
    pub on_behalf_of: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[serde(deny_unknown_fields)]
pub enum ConnectorSplitResponseData {
    /// StripeSplitResponseData
    StripeSplitPayment(StripeSplitResponseData),
    /// AdyenSplitResponseData
    AdyenSplitPayment(AdyenSplitData),
}

/// Fee information to be charged on the payment being collected via Stripe
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct StripeSplitResponseData {
    /// Identifier for charge created for the payment
    pub charge_id: Option<String>,

    /// Type of charge (connector specific)
    pub charge_type: common_enums::PaymentChargeType,

    /// Platform fees collected on the payment
    pub application_fees: Option<MinorUnit>,

    /// Identifier for the reseller's account where the funds were transferred
    pub transfer_account_id: String,

    /// The Stripe account ID that these funds are intended for
    pub on_behalf_of: Option<String>,
}

#[derive(Debug, serde::Deserialize, Clone)]
pub enum SplitRefundsDetails {
    StripeSplitRefund(StripeSplitRefundData),
    AdyenSplitRefund(AdyenSplitData),
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
/// Fee information for Split Payments to be charged on the payment being collected for Adyen
pub struct AdyenSplitData {
    /// The store identifier
    pub store: Option<String>,
    /// Data for the split items
    pub split_items: Vec<AdyenSplitItem>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
/// Data for the split items
pub struct AdyenSplitItem {
    /// The amount of the split item
    pub amount: Option<MinorUnit>,
    /// Defines type of split item
    pub split_type: common_enums::AdyenSplitType,
    /// The unique identifier of the account to which the split amount is allocated.
    pub account: Option<String>,
    /// Unique Identifier for the split item
    pub reference: String,
    /// Description for the part of the payment that will be allocated to the specified account.
    pub description: Option<String>,
}

#[derive(Debug, serde::Deserialize, Clone)]
pub struct StripeSplitRefundData {
    /// `None` when the charge id is unknown; the refund is issued against the payment intent.
    pub charge_id: Option<String>,
    pub transfer_account_id: String,
    pub charge_type: common_enums::PaymentChargeType,
    pub options: ChargeRefundsOptions,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub enum ChargeRefundsOptions {
    Destination(DestinationChargeRefund),
    Direct(DirectChargeRefund),
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct DirectChargeRefund {
    pub revert_platform_fee: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct DestinationChargeRefund {
    pub revert_platform_fee: bool,
    pub revert_transfer: bool,
}

// ============================================================================
// SPLIT SETTLEMENT — unified, connector-agnostic split contract (domain mirror
// of proto SplitSettlement / SplitSettlementRefund). Supersedes SplitPaymentsDetails.
// ============================================================================

/// A split share expressed as an absolute amount OR a percentage (exactly one).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum SplitValue {
    /// Absolute amount (with currency) for this split line. Mirrors the proto `Money`
    /// so the currency travels with the amount and the type stays consistent across
    /// the proto and domain contracts.
    Amount(Money),
    /// Percentage of the payment for this split line.
    Percentage(f64),
}

/// Split settlement across a marketplace (the platform's own cut) + N vendors (request).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct SplitSettlement {
    pub marketplace_split_details: Option<SplitSettlementMarketplace>,
    pub vendor_split_details: Vec<SplitSettlementVendor>,
}

/// Marketplace / platform share (the merchant's own cut).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct SplitSettlementMarketplace {
    pub split_value: SplitValue,
    /// Connector's own id for the marketplace/platform account this settles to.
    pub connector_sub_account_id: Option<String>,
}

/// Per-vendor split line.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct SplitSettlementVendor {
    pub split_value: SplitValue,
    /// Connector's own id for the payee (vendor) account this line settles to.
    pub connector_sub_account_id: Option<String>,
    /// Commission retained by the merchant from this vendor's share.
    pub merchant_commission: Option<MinorUnit>,
    /// Per-split description forwarded to the connector.
    pub description: Option<String>,
    /// Merchant's own per-split reference; forwarded to the connector as its per-split
    /// reference (e.g. Adyen split item `reference`) and echoed on the response.
    pub merchant_reference_id: Option<String>,
    /// Connector-specific per-split attributes (typed inside the connector), e.g. Adyen split_type.
    /// Opaque to us, so it is masked as a secret to keep any caller-supplied data out of logs.
    pub split_metadata: Option<Secret<String>>,
}

/// Split settlement (refund request).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct SplitSettlementRefund {
    pub marketplace_split_details: Option<SplitSettlementRefundMarketplace>,
    pub vendor_split_details: Vec<SplitSettlementRefundVendor>,
}

/// Marketplace / platform refund share.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct SplitSettlementRefundMarketplace {
    pub split_value: SplitValue,
    pub connector_sub_account_id: Option<String>,
}

/// Per-vendor refund split line.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct SplitSettlementRefundVendor {
    pub split_value: SplitValue,
    pub connector_sub_account_id: Option<String>,
    pub merchant_commission: Option<MinorUnit>,
    /// The merchant's OWN reference for this refund split.
    pub merchant_reference_id: Option<String>,
    /// Connector-specific per-split attributes (typed inside the connector), e.g. Adyen split_type.
    /// Opaque to us, so it is masked as a secret to keep any caller-supplied data out of logs.
    pub split_metadata: Option<Secret<String>>,
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct RecurringMandatePaymentData {
    // Required for recurring payment using a saved payment method through Stripe.
    pub payment_method_type: Option<PaymentMethodType>,
    #[serde(rename = "original_payment_authorized_amount")]
    pub original_payment_authorized_money: Option<Money>,
    pub mandate_metadata: Option<SecretSerdeValue>,
}

pub trait RecurringMandateData {
    fn get_original_payment_amount(&self) -> Result<MinorUnit, Error>;
    fn get_original_payment_currency(&self) -> Result<Currency, Error>;
}

impl RecurringMandateData for RecurringMandatePaymentData {
    fn get_original_payment_amount(&self) -> Result<MinorUnit, Error> {
        self.original_payment_authorized_money
            .as_ref()
            .map(|money| money.amount())
            .ok_or_else(missing_field_err("original_payment_authorized_amount"))
    }
    fn get_original_payment_currency(&self) -> Result<Currency, Error> {
        self.original_payment_authorized_money
            .as_ref()
            .map(|money| money.currency())
            .ok_or_else(missing_field_err("original_payment_authorized_currency"))
    }
}

/// Partner / external-platform application details (domain mirror of the proto
/// `PartnerApplicationDetails`).
#[derive(Debug, Clone, Default)]
pub struct PartnerApplicationDetails {
    pub name: Option<String>,
    pub version: Option<String>,
    pub integrator: Option<String>,
}

/// Merchant application details (domain mirror of the proto
/// `MerchantApplicationDetails`).
#[derive(Debug, Clone, Default)]
pub struct MerchantApplicationDetails {
    pub name: Option<String>,
    pub version: Option<String>,
}

/// Partner and merchant application identifiers initiating the request (domain
/// mirror of the proto `PartnerMerchantIdentifierDetails`; e.g. Adyen
/// `applicationInfo`).
#[derive(Debug, Clone, Default)]
pub struct PartnerMerchantIdentifierDetails {
    pub partner_details: Option<PartnerApplicationDetails>,
    pub merchant_details: Option<MerchantApplicationDetails>,
}

/// A cardholder's decision for a currency conversion offer.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum CurrencyConversionDecision {
    Accepted,
    Declined,
    NotApplicable,
}

/// The currency conversion model used for a conversion quote.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum CurrencyConversionType {
    Dcc,
    Mcp,
    Mcc,
}

/// Connector-agnostic details of a currency conversion quote.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct CurrencyConversionQuote {
    pub merchant_order_money: Option<Money>,
    pub exchange_rate: Option<String>,
    pub connector_quote_id: Option<String>,
    pub exchange_rate_id: Option<String>,
    pub provider: Option<String>,
    pub rate_source: Option<String>,
    pub markup_percentage: Option<String>,
    pub markup_money: Option<Money>,
    pub currency_conversion_type: Option<CurrencyConversionType>,
    pub quoted_at: Option<i64>,
    pub expires_at: Option<i64>,
    pub conversion_reason_code: Option<String>,
    pub user_id: Option<String>,
}

/// A validated currency conversion decision and the quote presented to the cardholder.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct CurrencyConversionData {
    pub decision: CurrencyConversionDecision,
    pub quote: Option<CurrencyConversionQuote>,
}

/// Domain-specific data supplied by the merchant. Mirrors the proto
/// `DomainData`: one optional payload per industry vertical.
#[derive(Debug, Clone, Default)]
pub struct DomainData {
    pub airline_data: Option<AirlineData>,
    pub education_data: Option<EducationData>,
    pub hotel_data: Option<HotelData>,
    pub travel_data: Option<TravelData>,
    pub sales_data: Option<SalesData>,
    pub rental_data: Option<RentalData>,
}

/// Connector-agnostic education data (e.g. Flywire tuition payments).
#[derive(Debug, Clone, Default)]
pub struct EducationData {
    pub student_details: Option<StudentDetails>,
    /// Course / workshop / tutoring.
    pub education_type: Option<common_enums::EducationType>,
    /// Course start date (yyyy-MM-dd).
    pub start_date: Option<String>,
    /// Course end date (yyyy-MM-dd).
    pub end_date: Option<String>,
    /// Delivered online or in person.
    pub is_online: Option<common_enums::OnlineStatus>,
    /// How the purchase was made.
    pub purchase_type: Option<common_enums::PurchaseType>,
}

/// Student details for education payments (e.g. Flywire recipient fields).
#[derive(Debug, Clone, Default)]
pub struct StudentDetails {
    pub student_id: Option<String>,
    pub student_first_name: Option<String>,
    pub student_last_name: Option<String>,
    pub student_email: Option<Secret<String>>,
}

/// Connector-agnostic airline / travel itinerary data — the union of fields
/// across processors. Every field is optional; each connector enforces its own
/// required subset. Amounts are minor units as strings; dates are strings.
#[derive(Debug, Clone, Default)]
pub struct AirlineData {
    // Booking / ticket level
    pub pnr_code: Option<String>,
    pub booking_reference: Option<String>,
    pub ticket_number: Option<String>,
    pub ticket_issue_date: Option<String>,
    pub booking_date_time: Option<String>,
    pub flight_date: Option<String>,
    pub issuing_carrier_code: Option<String>,
    pub airline_code: Option<String>,
    pub passenger_name: Option<String>,
    pub number_of_passengers: Option<u32>,
    pub document_type: Option<String>,
    pub refundability: Option<common_enums::TicketRefundability>,
    pub ticket_delivery_type: Option<common_enums::TicketDeliveryType>,
    pub cardholder_travel_status: Option<common_enums::CardholderTravelStatus>,
    pub ticket_issue_address: Option<AddressDetails>,
    pub booking_system_unique_id: Option<String>,
    /// One-way / return / multi-destination.
    pub trip_type: Option<common_enums::TripType>,
    // Travel agency
    pub agency_code: Option<String>,
    pub agency_name: Option<String>,
    pub agency_invoice_number: Option<String>,
    pub agency_plan_name: Option<String>,
    // Ticket-level amounts (each carries its own currency)
    pub total_fare_money: Option<common_utils::types::Money>,
    pub total_taxes_money: Option<common_utils::types::Money>,
    pub total_fee_money: Option<common_utils::types::Money>,
    pub boarding_fee_money: Option<common_utils::types::Money>,
    pub flight_segments: Vec<AirlineSegment>,
    pub flight_journeys: Vec<AirlineJourneyDetails>,
    pub passengers: Vec<AirlinePassenger>,
}

/// Airline journey endpoints and optional UTC departure timestamp.
#[derive(Debug, Clone, Default)]
pub struct AirlineJourneyDetails {
    pub journey_no: Option<u32>,
    pub departure: Option<AirlineLocation>,
    pub arrival: Option<AirlineLocation>,
    pub utc_departure: Option<String>,
}

/// One flight leg. `departure`/`arrival` reuse the shared [`AirlineLocation`].
#[derive(Debug, Clone, Default)]
pub struct AirlineSegment {
    pub sequence_no: Option<u32>,
    pub journey_no: Option<u32>,
    pub marketing_carrier_code: Option<String>,
    pub flight_number: Option<String>,
    pub flight_type: Option<String>,
    pub class_of_service: Option<String>,
    pub fare_basis_code: Option<String>,
    pub stopover_code: Option<String>,
    pub departure: Option<AirlineLocation>,
    pub arrival: Option<AirlineLocation>,
    // Per-leg amounts (each carries its own currency)
    pub fare_money: Option<common_utils::types::Money>,
    pub fee_money: Option<common_utils::types::Money>,
    pub tax_money: Option<common_utils::types::Money>,
    // Exchange / coupon details
    pub exchange_ticket_number: Option<String>,
    pub conjunction_ticket: Option<String>,
    pub coupon_number: Option<String>,
    pub endorsements_restrictions: Option<String>,
    pub operating_carrier_code: Option<String>,
    pub operating_flight_number: Option<String>,
    /// Marketing carrier name, e.g. "Emirates".
    pub marketing_carrier_name: Option<String>,
    /// Ticket recipient, email or phone.
    pub ticket_delivery_recipient: Option<TicketDeliveryContact>,
}

/// Contact used for delivering a ticket (email or phone).
#[derive(Debug, Clone, Default)]
pub struct TicketDeliveryContact {
    pub email: Option<Secret<String>>,
    pub phone_number: Option<Secret<String>>,
}

/// A flight endpoint, reused for both departure and arrival.
#[derive(Debug, Clone, Default)]
pub struct AirlineLocation {
    pub airport_code: Option<String>,
    pub city_code: Option<String>,
    pub city_name: Option<String>,
    pub country_code: Option<String>,
    pub country_name: Option<String>,
    pub date_time: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct AirlinePassenger {
    pub sequence_no: Option<u32>,
    /// Identity fields shared with the payer model — salutation, first_name,
    /// last_name, email and phone_number are read off here.
    pub customer: Option<CustomerInfo>,
    pub middle_name: Option<String>,
    pub gender: Option<String>,
    pub date_of_birth: Option<String>,
    pub passenger_type: Option<String>,
    pub frequent_flyer_number: Option<String>,
    pub loyalty_tier: Option<String>,
    pub passport_number: Option<Secret<String>>,
    pub nationality: Option<String>,
    pub ticket_number: Option<Secret<String>>,
}

/// Connector-agnostic hotel / accommodation booking data. Every field is
/// optional; each connector enforces its own required subset. Booking-level
/// fields stay here; per-property stay details live on [`HotelSegment`].
#[derive(Debug, Clone, Default)]
pub struct HotelData {
    /// Merchant's booking reference.
    pub booking_id: Option<String>,
    /// Guest count across the booking.
    pub number_of_guests: Option<u32>,
    /// Customer can request a refund.
    pub refundability: Option<common_enums::TicketRefundability>,
    /// Ticket recipient, email or phone.
    pub ticket_delivery_recipient: Option<TicketDeliveryContact>,
    /// Insurance bought with the booking.
    pub insurances: Vec<InsuranceDetails>,
    /// Booking total, excluding tax and fees.
    pub booking_money: Option<common_utils::types::Money>,
    /// Itemised taxes.
    pub tax_items: Vec<TaxItem>,
    /// Extra charges, e.g. restaurant, mini bar.
    pub extra_charges: Vec<ExtraCharge>,
    /// Guest did not arrive, no-show fee charged.
    pub no_show: Option<bool>,
    /// Amount paid in advance (deposit).
    pub prepaid_money: Option<common_utils::types::Money>,
    /// Cash advanced to guest during the stay.
    pub cash_advances_money: Option<common_utils::types::Money>,
    /// Corporate client / discount programme code.
    pub discount_code: Option<String>,
    /// Property stays, in itinerary order.
    pub hotel_segments: Vec<HotelSegment>,
}

/// One property stay (property identity, stay dates, room, guest and host
/// details). One segment with several `guests` covers one hotel for multiple
/// people; several segments cover a multi-hotel itinerary in one payment.
#[derive(Debug, Clone, Default)]
pub struct HotelSegment {
    /// 1-based stay order.
    pub sequence_no: Option<u32>,
    /// Hotel or property name.
    pub hotel_name: Option<String>,
    /// City IATA code, e.g. RUH.
    pub hotel_city: Option<String>,
    /// ISO 3166-1 alpha-2, e.g. SA.
    pub hotel_country: Option<String>,
    /// Check-in date/time (RFC 3339).
    pub checkin: Option<String>,
    /// Check-out date/time (RFC 3339).
    pub checkout: Option<String>,
    /// Number of nights (derivable from check-in/out).
    pub number_of_night_stay: Option<u32>,
    /// Guests at this property.
    pub number_of_guests: Option<u32>,
    /// Guest details for this property.
    pub guests: Vec<CustomerInfo>,
    /// Rooms booked at this property.
    pub number_of_rooms: Option<u32>,
    /// Standard / Suite / Deluxe.
    pub room_class: Option<common_enums::RoomClass>,
    /// room / apartment / villa / suite.
    pub accommodation_type: Option<common_enums::AccommodationType>,
    /// Host of this property.
    pub host: Option<HostDetails>,
    /// Room rate per night, excluding tax.
    pub daily_rate_money: Option<common_utils::types::Money>,
    /// State / province of the property (UF for BR).
    pub hotel_state: Option<String>,
    /// Reservation creation timestamp (RFC 3339).
    pub reservation_date_time: Option<String>,
    /// Reservation hold expiry timestamp (RFC 3339).
    pub reservation_expires_date_time: Option<String>,
}

/// Host details for hosted accommodations (rental / homestay platforms).
#[derive(Debug, Clone, Default)]
pub struct HostDetails {
    pub name: Option<Secret<String>>,
    /// Unique host ID on the merchant platform.
    pub host_id: Option<String>,
    /// rental_agency / owner / hotel / hostel.
    pub host_type: Option<common_enums::HostType>,
    /// Host's country, ISO 3166-1 alpha-2.
    pub host_country_of_domicile: Option<String>,
    /// Date host registered (yyyy-MM-dd).
    pub registered_at: Option<String>,
    /// Reservations fulfilled by this host with the merchant.
    pub number_of_reservations: Option<u32>,
}

/// Connector-agnostic ground / sea travel data (train, bus, ferry).
#[derive(Debug, Clone, Default)]
pub struct TravelData {
    /// Mode of transport (train, bus, ferry).
    pub mode: Option<common_enums::TravelMode>,
    /// Carrier name, e.g. "Amtrak".
    pub carrier_name: Option<String>,
    /// Number of passengers on the booking.
    pub number_of_passengers: Option<u32>,
    /// Travel date (yyyy-MM-dd).
    pub travel_date: Option<String>,
    /// Refundable / non-refundable.
    pub refundability: Option<common_enums::TicketRefundability>,
    /// Travel legs, in itinerary order.
    pub travel_segments: Vec<TravelSegment>,
}

/// One travel leg (origin/destination/travel class and the leg's passengers).
#[derive(Debug, Clone, Default)]
pub struct TravelSegment {
    /// Origin station / port.
    pub origin: Option<String>,
    /// Destination station / port.
    pub destination: Option<String>,
    /// Cabin / service class (free-form, e.g. "ECONOMY", "semi-leito").
    pub travel_class: Option<String>,
    /// Passenger details for this leg.
    pub passengers: Vec<Traveller>,
    /// Arrival timestamp (RFC 3339).
    pub arrival_date_time: Option<String>,
    /// Boarding gate opening timestamp (RFC 3339).
    pub boarding_date_time: Option<String>,
    /// Departure timestamp (RFC 3339).
    pub departure_date_time: Option<String>,
    /// Trip / service / coach / flight number.
    pub identification_number: Option<String>,

    /// Trip type (one-way, return, multi-destination).
    pub trip_type: Option<String>,
}

/// A passenger on a ground / sea travel booking.
#[derive(Debug, Clone, Default)]
pub struct Traveller {
    /// Passenger's first name.
    pub first_name: Option<Secret<String>>,
    /// Passenger's last name.
    pub last_name: Option<Secret<String>>,
    /// Passenger's phone number.
    pub phone_number: Option<Secret<String>>,
    /// Passenger's date of birth.
    pub date_of_birth: Option<Secret<String>>,
    /// Passenger identity document, when collected per-traveller rather than
    /// at order level.
    pub document: Option<crate::payment_method_data::CustomerDocumentDetails>,
    /// Passenger gender.
    pub gender: Option<common_enums::Gender>,
    /// Passenger loyalty / frequent-traveller card number.
    pub loyalty_card: Option<Secret<String>>,
    /// Issuer of the loyalty card.
    pub loyalty_card_issuer: Option<String>,
}

/// Connector-agnostic vehicle sales data.
#[derive(Debug, Clone, Default)]
pub struct SalesData {
    /// Year of manufacture of the vehicle, e.g. 2019.
    pub year: Option<u32>,
    /// Brand of the vehicle manufacturer, e.g. "Honda".
    pub make: Option<String>,
    /// Specific nameplate of the car, e.g. "Accord".
    pub model: Option<String>,
    /// Specific equipment and feature package of the model, e.g. "EX".
    pub trim: Option<String>,
    /// Current total distance driven, in km.
    pub odometer_km: Option<u32>,
    /// Number of past registered owners of the vehicle.
    pub number_of_previous_owners: Option<u32>,
    /// Regional build standard of the vehicle.
    pub market_spec: Option<String>,
}

/// Connector-agnostic vehicle rental data.
#[derive(Debug, Clone, Default)]
pub struct RentalData {
    /// Merchant's booking reference.
    pub booking_id: Option<String>,
    /// Name of the rental car company, e.g. "Hertz".
    pub rental_company: Option<String>,
    /// Where the car is picked up.
    pub pickup: Option<AddressDetails>,
    /// Where the car is returned.
    pub dropoff: Option<AddressDetails>,
    /// Total number of days the car is rented for.
    pub days_rented: Option<u32>,
    /// Name of the person who made the booking.
    pub renter_name: Option<Secret<String>>,
    /// The drivers on the booking.
    pub drivers: Vec<Driver>,
    /// Total count of drivers on the booking.
    pub number_of_drivers: Option<u32>,
    /// Details of the rented vehicle.
    pub vehicle: Option<Vehicle>,
    /// Insurance bought with the rental.
    pub insurances: Vec<InsuranceDetails>,
    /// How the deposit is funded.
    pub deposit_payment_type: Option<common_enums::DepositPaymentType>,
    /// Total rental amount.
    pub rental_money: Option<common_utils::types::Money>,
    /// Price for one `rate_unit`, e.g. price per day.
    pub rate_per_unit_money: Option<common_utils::types::Money>,
    /// Unit the rate is charged in: days, weeks, miles, kilometers.
    pub rate_unit: Option<String>,
    /// Breakdown of the taxes charged on the rental.
    pub tax_items: Vec<TaxItem>,
    /// Charges on top of the rate, e.g. fuel, GPS, exchange fee.
    pub extra_charges: Vec<ExtraCharge>,
    /// Whether the renter did not turn up for pick-up.
    pub no_show: Option<bool>,
    /// Distance driven during the rental.
    pub distance: Option<TotalDistance>,
    /// Coupon or promo code applied to the booking.
    pub coupon: Option<String>,
}

/// A driver on a vehicle rental booking.
#[derive(Debug, Clone, Default)]
pub struct Driver {
    /// Driver's name and contact details.
    pub driver: Option<CustomerInfo>,
    /// Driver's licence or ID.
    pub identification_number: Option<Secret<String>>,
    /// Driver's tax number.
    pub tax_number: Option<Secret<String>>,
}

/// Details of a rented vehicle.
#[derive(Debug, Clone, Default)]
pub struct Vehicle {
    /// Rental class, e.g. economy, luxury, SUV.
    pub car_class: Option<String>,
    /// Body type or category code, e.g. compact, midsize.
    pub vehicle_type: Option<String>,
    /// Manufacturer, e.g. "Toyota".
    pub make: Option<String>,
    /// Model name, e.g. "Corolla".
    pub model: Option<String>,
    /// Vehicle identification number.
    pub vin: Option<Secret<String>>,
    /// Odometer reading at rental.
    pub odometer: Option<u32>,
}

/// Distance driven, with unit.
#[derive(Debug, Clone, Default)]
pub struct TotalDistance {
    pub amount: Option<u32>,
    pub unit: Option<common_enums::DistanceUnit>,
}

/// Insurance bought with a booking / rental.
#[derive(Debug, Clone, Default)]
pub struct InsuranceDetails {
    /// Cover, e.g. damage, cancellation, travel.
    pub insurance_type: Option<String>,
    /// Insurance provider name.
    pub company: Option<String>,
    /// Price paid for the insurance.
    pub price_money: Option<common_utils::types::Money>,
}

/// An itemised tax on a booking.
#[derive(Debug, Clone, Default)]
pub struct TaxItem {
    /// Kind of tax, e.g. VAT, sales tax.
    pub tax_type: Option<String>,
    /// Tax rate applied.
    pub rate: Option<u32>,
    /// Tax amount charged.
    pub money: Option<common_utils::types::Money>,
    /// Whether the booking is exempt from this tax.
    pub tax_exempt: Option<bool>,
}

/// An extra charge on top of the base price.
#[derive(Debug, Clone, Default)]
pub struct ExtraCharge {
    /// Kind of extra charge, e.g. fuel, GPS, exchange fee.
    pub charge_type: Option<String>,
    /// Amount charged.
    pub money: Option<common_utils::types::Money>,
}

/// Customer risk-assessment signals supplied by the merchant, used by
/// connectors that factor account history into risk decisions.
#[derive(Debug, Clone, Default)]
pub struct RiskAssessmentData {
    pub is_premium_customer: Option<common_enums::PremiumCustomerStatus>,
    pub customer_account_creation_date: Option<String>,
    pub number_of_orders: Option<u32>,
    pub risk_score: Option<u32>,
    pub date_first_paid: Option<String>,
    pub date_last_paid: Option<String>,
    pub number_of_orders_in_past_24h: Option<u32>,
    pub customer_reference: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct L2L3Data {
    pub order_info: Option<OrderInfo>,
    pub tax_info: Option<TaxInfo>,
    pub customer_info: Option<CustomerInfo>,
    pub shipping_details: Option<AddressDetails>,
    pub billing_details: Option<AddressDetails>,
}
#[derive(Debug, Clone)]
pub struct OrderInfo {
    pub order_date: Option<time::PrimitiveDateTime>,
    pub order_details: Option<Vec<payment_address::OrderDetailsWithAmount>>,
    pub merchant_order_reference_id: Option<String>,
    pub discount_amount: Option<MinorUnit>,
    pub shipping_cost: Option<MinorUnit>,
    pub duty_amount: Option<MinorUnit>,
    pub order_commodity_code: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TaxInfo {
    pub tax_status: Option<common_enums::TaxStatus>,
    pub customer_tax_registration_id: Option<Secret<String>>,
    pub merchant_tax_registration_id: Option<Secret<String>>,
    pub merchant_vat_registration_id: Option<Secret<String>>,
    pub shipping_amount_tax: Option<MinorUnit>,
    pub order_tax_amount: Option<MinorUnit>,
    pub value_added_tax_amount: Option<MinorUnit>,
    /// A percentage between 0 and 100 — 2.5 means 2.5%.
    pub value_added_tax_percent: Option<f64>,
    pub vat_invoice_reference_number: Option<String>,
}

impl OrderInfo {
    pub fn get_discount_money(&self, payment: &Money) -> Option<Money> {
        self.discount_amount
            .map(|amount| common_utils::types::Money::from_minor_unit(amount, payment.currency()))
    }

    pub fn get_shipping_money(&self, payment: &Money) -> Option<Money> {
        self.shipping_cost
            .map(|amount| common_utils::types::Money::from_minor_unit(amount, payment.currency()))
    }

    pub fn get_duty_money(&self, payment: &Money) -> Option<Money> {
        self.duty_amount
            .map(|amount| common_utils::types::Money::from_minor_unit(amount, payment.currency()))
    }
}

impl TaxInfo {
    pub fn get_order_tax_money(&self, payment: &Money) -> Option<Money> {
        self.order_tax_amount
            .map(|amount| common_utils::types::Money::from_minor_unit(amount, payment.currency()))
    }
}

impl ClientAuthenticationTokenRequestData {
    pub fn get_order_tax_money(&self) -> Option<Money> {
        self.order_tax_amount.map(|amount| {
            common_utils::types::Money::from_minor_unit(amount, self.money.currency())
        })
    }

    pub fn get_shipping_money(&self) -> Option<Money> {
        self.shipping_cost.map(|amount| {
            common_utils::types::Money::from_minor_unit(amount, self.money.currency())
        })
    }
}

#[derive(Debug, Clone, Default)]
pub struct CustomerInfo {
    pub customer_id: Option<CustomerId>,
    pub customer_email: Option<common_utils::pii::Email>,
    pub customer_name: Option<Secret<String>>,
    pub first_name: Option<Secret<String>>,
    pub last_name: Option<Secret<String>>,
    pub customer_phone_number: Option<Secret<String>>,
    pub customer_phone_country_code: Option<String>,
    pub salutation: Option<String>,
    pub date_of_birth: Option<Secret<time::Date>>,
}

impl CustomerInfo {
    pub fn get_customer_id(&self) -> Result<&CustomerId, Error> {
        self.customer_id
            .as_ref()
            .ok_or_else(missing_field_err("customer.customer_id"))
    }

    pub fn get_phone_number(&self) -> Result<Secret<String>, Error> {
        self.customer_phone_number
            .clone()
            .ok_or_else(missing_field_err("customer.phone_number"))
    }

    /// Best-effort full name: the explicit `customer_name` when present, else the
    /// first/last names joined with a space. `None` when no name is available.
    pub fn get_full_name(&self) -> Option<Secret<String>> {
        if let Some(name) = self.customer_name.clone() {
            return Some(name);
        }
        let parts: Vec<String> = [self.first_name.as_ref(), self.last_name.as_ref()]
            .into_iter()
            .flatten()
            .map(|part| part.peek().to_string())
            .collect();
        (!parts.is_empty()).then(|| Secret::new(parts.join(" ")))
    }

    pub fn get_first_name(&self) -> Result<Secret<String>, Error> {
        self.first_name
            .clone()
            .ok_or_else(missing_field_err("customer.first_name"))
    }

    pub fn get_last_name(&self) -> Result<Secret<String>, Error> {
        self.last_name
            .clone()
            .ok_or_else(missing_field_err("customer.last_name"))
    }

    pub fn get_email(&self) -> Result<common_utils::pii::Email, Error> {
        self.customer_email
            .clone()
            .ok_or_else(missing_field_err("customer.email"))
    }

    pub fn get_date_of_birth(&self) -> Result<Secret<time::Date>, Error> {
        self.date_of_birth
            .clone()
            .ok_or_else(missing_field_err("customer.date_of_birth"))
    }

    /// Format a phone number in E.123 international notation (`+<country><number>`).
    /// `None` when the customer has no phone number.
    pub fn get_e123_phone_number(&self) -> Option<Secret<String>> {
        PhoneDetails {
            number: self.customer_phone_number.clone(),
            country_code: self.customer_phone_country_code.clone(),
        }
        .get_e123_phone_number()
    }
}

impl L2L3Data {
    pub fn get_shipping_country(&self) -> Option<common_enums::enums::CountryAlpha2> {
        self.shipping_details
            .as_ref()
            .and_then(|address| address.country)
    }

    pub fn get_shipping_city(&self) -> Option<Secret<String>> {
        self.shipping_details
            .as_ref()
            .and_then(|address| address.city.clone())
    }

    pub fn get_shipping_state(&self) -> Option<Secret<String>> {
        self.shipping_details
            .as_ref()
            .and_then(|address| address.get_optional_state())
    }

    pub fn get_shipping_origin_zip(&self) -> Option<Secret<String>> {
        self.shipping_details
            .as_ref()
            .and_then(|address| address.origin_zip.clone())
    }

    pub fn get_shipping_zip(&self) -> Option<Secret<String>> {
        self.shipping_details
            .as_ref()
            .and_then(|address| address.zip.clone())
    }

    pub fn get_shipping_address_line1(&self) -> Option<Secret<String>> {
        self.shipping_details
            .as_ref()
            .and_then(|address| address.line1.clone())
    }

    pub fn get_shipping_address_line2(&self) -> Option<Secret<String>> {
        self.shipping_details
            .as_ref()
            .and_then(|address| address.line2.clone())
    }

    pub fn get_order_date(&self) -> Option<time::PrimitiveDateTime> {
        self.order_info.as_ref().and_then(|order| order.order_date)
    }

    pub fn get_order_date_mmddyyyy(
        &self,
    ) -> Result<Option<String>, error_stack::Report<IntegrationError>> {
        self.get_order_date()
            .map(|date| {
                common_utils::date_time::format_date(
                    date,
                    common_utils::date_time::DateFormat::MMDDYYYY,
                )
                .change_context(IntegrationError::InvalidDataFormat {
                    field_name: "order_date",
                    context: IntegrationErrorContext {
                        suggested_action: Some(
                            "Ensure order_details.order_date is a valid date".to_string(),
                        ),
                        additional_context: Some(format!(
                            "failed to format order_date {date:?} as MMDDYYYY"
                        )),
                        doc_url: None,
                    },
                })
            })
            .transpose()
    }

    pub fn get_order_details(&self) -> Option<Vec<payment_address::OrderDetailsWithAmount>> {
        self.order_info
            .as_ref()
            .and_then(|order| order.order_details.clone())
    }

    pub fn get_merchant_order_reference_id(&self) -> Option<String> {
        self.order_info
            .as_ref()
            .and_then(|order| order.merchant_order_reference_id.clone())
    }

    pub fn get_discount_amount(&self) -> Option<MinorUnit> {
        self.order_info
            .as_ref()
            .and_then(|order| order.discount_amount)
    }

    pub fn get_shipping_cost(&self) -> Option<MinorUnit> {
        self.order_info
            .as_ref()
            .and_then(|order| order.shipping_cost)
    }

    pub fn get_duty_amount(&self) -> Option<MinorUnit> {
        self.order_info.as_ref().and_then(|order| order.duty_amount)
    }

    pub fn get_order_commodity_code(&self) -> Option<String> {
        self.order_info
            .as_ref()
            .and_then(|order| order.order_commodity_code.clone())
    }

    pub fn get_value_added_tax_amount(&self) -> Option<MinorUnit> {
        self.tax_info
            .as_ref()
            .and_then(|tax| tax.value_added_tax_amount)
    }

    pub fn get_value_added_tax_percent(&self) -> Option<f64> {
        self.tax_info
            .as_ref()
            .and_then(|tax| tax.value_added_tax_percent)
    }

    pub fn get_vat_invoice_reference_number(&self) -> Option<String> {
        self.tax_info
            .as_ref()
            .and_then(|tax| tax.vat_invoice_reference_number.clone())
    }

    pub fn get_tax_status(&self) -> Option<common_enums::TaxStatus> {
        self.tax_info.as_ref().and_then(|tax| tax.tax_status)
    }

    pub fn get_customer_tax_registration_id(&self) -> Option<Secret<String>> {
        self.tax_info
            .as_ref()
            .and_then(|tax| tax.customer_tax_registration_id.clone())
    }

    pub fn get_merchant_tax_registration_id(&self) -> Option<Secret<String>> {
        self.tax_info
            .as_ref()
            .and_then(|tax| tax.merchant_tax_registration_id.clone())
    }

    pub fn get_merchant_vat_registration_id(&self) -> Option<Secret<String>> {
        self.tax_info
            .as_ref()
            .and_then(|tax| tax.merchant_vat_registration_id.clone())
    }

    pub fn get_shipping_amount_tax(&self) -> Option<MinorUnit> {
        self.tax_info
            .as_ref()
            .and_then(|tax| tax.shipping_amount_tax)
    }

    pub fn get_order_tax_amount(&self) -> Option<MinorUnit> {
        self.tax_info.as_ref().and_then(|tax| tax.order_tax_amount)
    }

    pub fn get_customer_id(&self) -> Option<CustomerId> {
        self.customer_info
            .as_ref()
            .and_then(|customer| customer.customer_id.clone())
    }

    pub fn get_customer_email(&self) -> Option<common_utils::pii::Email> {
        self.customer_info
            .as_ref()
            .and_then(|customer| customer.customer_email.clone())
    }

    pub fn get_customer_name(&self) -> Option<Secret<String>> {
        self.customer_info
            .as_ref()
            .and_then(|customer| customer.customer_name.clone())
    }

    pub fn get_customer_phone_number(&self) -> Option<Secret<String>> {
        self.customer_info
            .as_ref()
            .and_then(|customer| customer.customer_phone_number.clone())
    }

    pub fn get_customer_phone_country_code(&self) -> Option<String> {
        self.customer_info
            .as_ref()
            .and_then(|customer| customer.customer_phone_country_code.clone())
    }
    pub fn get_billing_city(&self) -> Option<Secret<String>> {
        self.billing_details
            .as_ref()
            .and_then(|billing| billing.city.clone())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaymentRequestMetadata {
    pub supported_networks: Vec<String>,
    pub merchant_capabilities: Vec<String>,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SdkNextAction {
    /// The type of next action
    pub next_action: NextActionCall,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NextActionCall {
    /// The next action call is Post Session Tokens
    PostSessionTokens,
    /// The next action call is confirm
    Confirm,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ApplePaySessionResponse {
    ///  We get this session response, when third party sdk is involved
    ThirdPartySdk(ThirdPartySdkSessionResponse),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThirdPartySdkSessionResponse {
    pub secrets: SecretInfoToInitiateSdk,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SecretInfoToInitiateSdk {
    // Authorization secrets used by client to initiate sdk
    pub display: Secret<String>,
    // Authorization secrets used by client for payment
    pub payment: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "sdk_type")]
#[serde(rename_all = "snake_case")]
pub enum ClientAuthenticationTokenData {
    /// The session response structure for Google Pay
    GooglePay(Box<GpayClientAuthenticationResponse>),
    /// The session response structure for PayPal
    Paypal(Box<PaypalClientAuthenticationResponse>),
    /// The session response structure for Apple Pay
    ApplePay(Box<ApplepayClientAuthenticationResponse>),
    /// Generic connector-specific SDK initialization data
    ConnectorSpecific(Box<ConnectorSpecificClientAuthenticationResponse>),
    /// Plaid Link token for bank account linking via Plaid Link SDK
    Plaid(Box<PlaidClientAuthenticationResponse>),
}

/// Per-connector SDK initialization data — discriminated by connector
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "connector")]
#[serde(rename_all = "snake_case")]
pub enum ConnectorSpecificClientAuthenticationResponse {
    /// Stripe SDK initialization data
    Stripe(StripeClientAuthenticationResponse),
    /// Adyen SDK initialization data — session_id + session_data for Adyen Drop-in/Components
    Adyen(AdyenClientAuthenticationResponse),
    /// Checkout.com SDK initialization data — payment_session_token + payment_session_secret for Frames/Flow
    Checkout(CheckoutClientAuthenticationResponse),
    /// Cybersource SDK initialization data — capture_context JWT for Flex Microform SDK
    Cybersource(CybersourceClientAuthenticationResponse),
    /// Nuvei SDK initialization data — session_token for client-side SDK operations
    Nuvei(NuveiClientAuthenticationResponse),
    /// Mollie SDK initialization data — checkout_url for client-side redirect/components
    Mollie(MollieClientAuthenticationResponse),
    /// Globalpay SDK initialization data — access_token for client-side SDK operations
    Globalpay(GlobalpayClientAuthenticationResponse),
    /// Bluesnap SDK initialization data — pfToken for Hosted Payment Fields initialization
    Bluesnap(BluesnapClientAuthenticationResponse),
    /// Rapyd SDK initialization data — checkout_id and redirect_url for client-side checkout
    Rapyd(RapydClientAuthenticationResponse),
    /// Shift4 SDK initialization data — client_secret for client-side SDK
    Shift4(Shift4ClientAuthenticationResponse),
    /// Bank of America SDK initialization data — capture_context JWT for Flex Microform
    BankOfAmerica(BankOfAmericaClientAuthenticationResponse),
    /// Wellsfargo SDK initialization data — capture_context JWT for Flex Microform
    Wellsfargo(WellsfargoClientAuthenticationResponse),
    /// Fiserv SDK initialization data — session_id for client-side SDK
    Fiserv(FiservClientAuthenticationResponse),
    /// Elavon SDK initialization data — session_token for Converge Hosted Payments Lightbox
    Elavon(ElavonClientAuthenticationResponse),
    /// Noon SDK initialization data — order_id + checkout_url
    Noon(NoonClientAuthenticationResponse),
    /// Paysafe SDK initialization data — payment_handle_token for client-side SDK
    Paysafe(PaysafeClientAuthenticationResponse),
    /// Bamboraapac SDK initialization data — token for client-side SDK
    Bamboraapac(BamboraapacClientAuthenticationResponse),
    /// Jpmorgan SDK initialization data — transaction_id + request_id
    Jpmorgan(JpmorganClientAuthenticationResponse),
    /// Billwerk SDK initialization data — session_id for checkout session
    Billwerk(BillwerkClientAuthenticationResponse),
    /// Datatrans SDK initialization data — transaction_id for Secure Fields initialization
    Datatrans(DatatransClientAuthenticationResponse),
    /// Bambora SDK initialization data — token for Custom Checkout initialization
    Bambora(BamboraClientAuthenticationResponse),
    /// Payload SDK initialization data — client_token for Payload.js Checkout/Secure Input SDK
    Payload(PayloadClientAuthenticationResponse),
    /// Multisafepay SDK initialization data — api_token for Payment Components initialization
    Multisafepay(MultisafepayClientAuthenticationResponse),
    /// Nexinets SDK initialization data — order_id for client-side hosted payment page initialization
    Nexinets(NexinetsClientAuthenticationResponse),
    /// Nexixpay SDK initialization data — security_token and hosted_page URL for HPP initialization
    Nexixpay(NexixpayClientAuthenticationResponse),
    /// Revolut SDK initialization data — order_id and token for Revolut Pay widget initialization
    Revolut(RevolutClientAuthenticationResponse),
}

/// Plaid Link token for client-side bank account linking via Plaid Link SDK
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaidClientAuthenticationResponse {
    /// The Plaid Link token used to initialize Plaid Link
    pub link_token: Secret<String>,
    /// Seconds until the link_token expires (relative to when it was issued)
    pub expires_in_seconds: Option<i64>,
    /// Hosted Link URL if Plaid hosted Link is enabled
    pub hosted_link_url: Option<String>,
}

/// Stripe's client_secret for browser-side stripe.confirmPayment()
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StripeClientAuthenticationResponse {
    pub client_secret: Secret<String>,
}

/// Adyen's session_id and session_data for browser-side Adyen Drop-in/Components
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdyenClientAuthenticationResponse {
    /// The unique identifier of the session
    pub session_id: String,
    /// The session data required to initialize the Adyen SDK
    pub session_data: Secret<String>,
}

/// Checkout.com's payment_session_token and payment_session_secret for Frames/Flow SDK
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckoutClientAuthenticationResponse {
    /// The payment session identifier
    pub payment_session_id: String,
    /// The base64-encoded token for client-side SDK initialization
    pub payment_session_token: Secret<String>,
    /// The secret for secure client-side operations
    pub payment_session_secret: Secret<String>,
}

/// Cybersource's capture_context JWT for Flex Microform SDK initialization
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CybersourceClientAuthenticationResponse {
    /// The capture context JWT token for client-side Flex Microform SDK
    pub capture_context: Secret<String>,
    /// URL to the Flex Microform JavaScript library (extracted from JWT payload)
    pub client_library: String,
    /// Subresource Integrity hash for the client library (extracted from JWT payload)
    pub client_library_integrity: String,
}

/// Nuvei's session_token for client-side SDK operations
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NuveiClientAuthenticationResponse {
    /// The session token for Nuvei client-side SDK
    pub session_token: Secret<String>,
}

/// Mollie's checkout_url for client-side redirect or Mollie Components initialization
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MollieClientAuthenticationResponse {
    /// The payment ID created on Mollie's side
    pub payment_id: String,
    /// The checkout URL for client-side redirect to complete payment
    pub checkout_url: Secret<String>,
}

/// Globalpay's access_token for client-side SDK initialization
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GlobalpayClientAuthenticationResponse {
    /// The OAuth access token for client-side operations
    pub access_token: Secret<String>,
    /// The token type (e.g., "Bearer")
    pub token_type: Option<String>,
    /// The number of seconds until the token expires
    pub expires_in: Option<i64>,
}

/// Bluesnap's pfToken for client-side Hosted Payment Fields initialization
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BluesnapClientAuthenticationResponse {
    /// The Hosted Payment Fields token for client-side SDK initialization
    pub pf_token: Secret<String>,
}

/// Rapyd's checkout_id and redirect_url for client-side checkout page initialization
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RapydClientAuthenticationResponse {
    /// The checkout page identifier
    pub checkout_id: String,
    /// The redirect URL for the client-side checkout experience
    pub redirect_url: String,
}

/// Shift4's client_secret for client-side SDK initialization
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Shift4ClientAuthenticationResponse {
    /// The client secret for Shift4 SDK
    pub client_secret: Secret<String>,
}

/// Bank of America's capture_context JWT for Flex Microform SDK
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BankOfAmericaClientAuthenticationResponse {
    /// The capture context JWT token
    pub capture_context: Secret<String>,
}

/// Wellsfargo's capture_context JWT for Flex Microform SDK
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WellsfargoClientAuthenticationResponse {
    /// The capture context JWT token
    pub capture_context: Secret<String>,
}

/// Fiserv's session_id for client-side SDK
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FiservClientAuthenticationResponse {
    /// The session ID for Fiserv client-side SDK
    pub session_id: Secret<String>,
}

/// Elavon's session_token for Converge Hosted Payments Lightbox initialization
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ElavonClientAuthenticationResponse {
    /// The transaction auth token for Converge Lightbox
    pub session_token: Secret<String>,
}

/// Noon's order_id and checkout_url for client-side checkout
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoonClientAuthenticationResponse {
    /// The Noon order identifier
    pub order_id: u64,
    /// The checkout URL for client-side redirect
    pub checkout_url: Secret<String>,
}

/// Paysafe's payment_handle_token for client-side SDK
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaysafeClientAuthenticationResponse {
    /// The payment handle token for Paysafe client-side SDK
    pub payment_handle_token: Secret<String>,
}

/// Bamboraapac's token for client-side SDK
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BamboraapacClientAuthenticationResponse {
    /// The tokenization token for client-side SDK
    pub token: Secret<String>,
}

/// Jpmorgan's transaction_id and request_id for client-side SDK initialization
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JpmorganClientAuthenticationResponse {
    /// The transaction identifier
    pub transaction_id: String,
    /// The request identifier
    pub request_id: String,
}

/// Billwerk's session_id for checkout session initialization
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BillwerkClientAuthenticationResponse {
    /// The checkout session identifier
    pub session_id: String,
}

/// Datatrans's transaction_id for client-side Secure Fields initialization
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatatransClientAuthenticationResponse {
    /// The transaction ID returned from Secure Fields init, used as a client auth token
    pub transaction_id: Secret<String>,
}

/// Bambora's token for client-side Custom Checkout SDK initialization
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BamboraClientAuthenticationResponse {
    /// The tokenization token returned from Bambora's tokenization API
    pub token: Secret<String>,
}

/// Payload's client_token for Payload.js Checkout/Secure Input SDK initialization
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PayloadClientAuthenticationResponse {
    /// The client token ID returned from POST /access_tokens for client-side SDK initialization
    pub client_token: Secret<String>,
}

/// Multisafepay's api_token for client-side Payment Components initialization
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultisafepayClientAuthenticationResponse {
    /// The API token for encrypting sensitive payment details (valid for 600 seconds)
    pub api_token: Secret<String>,
}

/// Nexinets' order_id for client-side hosted payment page initialization
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NexinetsClientAuthenticationResponse {
    /// The order ID that serves as the client authentication token for hosted checkout
    pub order_id: String,
}

/// Nexixpay's security_token and hosted_page URL for HPP (Hosted Payment Page) initialization
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NexixpayClientAuthenticationResponse {
    /// The security token for authenticating client-side hosted payment page requests
    pub security_token: Secret<String>,
    /// The hosted payment page URL for client-side redirect
    pub hosted_page: String,
}

/// Revolut's order_id and token for client-side Revolut Pay widget initialization
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RevolutClientAuthenticationResponse {
    /// The order ID created on Revolut
    pub order_id: String,
    /// The client authentication token for SDK initialization
    pub token: Secret<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum GpayClientAuthenticationResponse {
    /// Google pay session response for non third party sdk
    GooglePaySession(GooglePaySessionResponse),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub struct GooglePaySessionResponse {
    /// The merchant info
    pub merchant_info: GpayMerchantInfo,
    /// Is shipping address required
    pub shipping_address_required: bool,
    /// Is email required
    pub email_required: bool,
    /// Shipping address parameters
    pub shipping_address_parameters: GpayShippingAddressParameters,
    /// List of the allowed payment methods
    pub allowed_payment_methods: Vec<GpayAllowedPaymentMethods>,
    /// The transaction info Google Pay requires
    pub transaction_info: GpayTransactionInfo,
    /// Identifier for the delayed session response
    pub delayed_session_token: bool,
    /// The name of the connector
    pub connector: String,
    /// The next action for the sdk (ex: calling confirm or sync call)
    pub sdk_next_action: SdkNextAction,
    /// Secrets for sdk display and payment
    pub secrets: Option<SecretInfoToInitiateSdk>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpayTransactionInfo {
    /// The country code
    pub country_code: common_enums::CountryAlpha2,
    /// The currency code
    pub currency_code: Currency,
    /// The total price status (ex: 'FINAL')
    pub total_price_status: String,
    /// The total price
    pub total_price: MinorUnit,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub struct GpayShippingAddressParameters {
    /// Is shipping phone number required
    pub phone_number_required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpayAllowedPaymentMethods {
    /// The type of payment method
    #[serde(rename = "type")]
    pub payment_method_type: String,
    /// The parameters Google Pay requires
    pub parameters: GpayAllowedMethodsParameters,
    /// The tokenization specification for Google Pay
    pub tokenization_specification: GpayTokenizationSpecification,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpayTokenizationSpecification {
    /// The token specification type(ex: PAYMENT_GATEWAY)
    #[serde(rename = "type")]
    pub token_specification_type: String,
    /// The parameters for the token specification Google Pay
    pub parameters: GpayTokenParameters,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpayTokenParameters {
    /// The name of the connector
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gateway: Option<String>,
    /// The merchant ID registered in the connector associated
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gateway_merchant_id: Option<String>,
    /// The protocol version for encryption
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protocol_version: Option<String>,
    /// The public key provided by the merchant
    #[serde(skip_serializing_if = "Option::is_none")]
    pub public_key: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpayAllowedMethodsParameters {
    /// The list of allowed auth methods (ex: 3DS, No3DS, PAN_ONLY etc)
    pub allowed_auth_methods: Vec<String>,
    /// The list of allowed card networks (ex: AMEX,JCB etc)
    pub allowed_card_networks: Vec<String>,
    /// Is billing address required
    #[serde(skip_serializing_if = "Option::is_none")]
    pub billing_address_required: Option<bool>,
    /// Billing address parameters
    #[serde(skip_serializing_if = "Option::is_none")]
    pub billing_address_parameters: Option<GpayBillingAddressParameters>,
    /// Whether assurance details are required
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assurance_details_required: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpayBillingAddressParameters {
    /// Is billing phone number required
    pub phone_number_required: bool,
    /// Billing address format
    pub format: GpayBillingAddressFormat,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum GpayBillingAddressFormat {
    FULL,
    MIN,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpayMerchantInfo {
    /// The merchant Identifier that needs to be passed while invoking Gpay SDK
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merchant_id: Option<String>,
    /// The name of the merchant that needs to be displayed on Gpay PopUp
    pub merchant_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpayMetaData {
    pub merchant_info: GpayMerchantInfo,
    pub allowed_payment_methods: Vec<GpayAllowedPaymentMethods>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpaySessionTokenData {
    #[serde(rename = "google_pay")]
    pub data: GpayMetaData,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub struct ApplepayClientAuthenticationResponse {
    /// Session object for Apple Pay
    /// The session_response will be null for iOS devices because the Apple Pay session call is skipped, as there is no web domain involved
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_response: Option<ApplePaySessionResponse>,
    /// Payment request object for Apple Pay
    pub payment_request_data: Option<ApplePayPaymentRequest>,
    /// The session token is w.r.t this connector
    pub connector: String,
    /// Identifier for the delayed session response
    pub delayed_session_token: bool,
    /// The next action for the sdk (ex: calling confirm or sync call)
    pub sdk_next_action: SdkNextAction,
    /// The connector transaction id
    pub connector_reference_id: Option<String>,
    /// The public key id is to invoke third party sdk
    pub connector_sdk_public_key: Option<String>,
    /// The connector merchant id
    pub connector_merchant_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplePayPaymentRequest {
    /// The code for country
    pub country_code: common_enums::CountryAlpha2,
    /// The code for currency
    pub currency_code: Currency,
    /// Represents the total for the payment.
    pub total: AmountInfo,
    /// The list of merchant capabilities(ex: whether capable of 3ds or no-3ds)
    pub merchant_capabilities: Option<Vec<String>>,
    /// The list of supported networks
    pub supported_networks: Option<Vec<String>>,
    pub merchant_identifier: Option<String>,
    /// The required billing contact fields for connector
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required_billing_contact_fields: Option<ApplePayBillingContactFields>,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// The required shipping contacht fields for connector
    pub required_shipping_contact_fields: Option<ApplePayShippingContactFields>,
    /// Recurring payment request for apple pay Merchant Token
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recurring_payment_request: Option<ApplePayRecurringPaymentRequest>,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct ApplePayRecurringPaymentRequest {
    /// A description of the recurring payment that Apple Pay displays to the user in the payment sheet
    pub payment_description: String,
    /// The regular billing cycle for the recurring payment, including start and end dates, an interval, and an interval count
    pub regular_billing: ApplePayRegularBillingRequest,
    /// A localized billing agreement that the payment sheet displays to the user before the user authorizes the payment
    #[serde(skip_serializing_if = "Option::is_none")]
    pub billing_agreement: Option<String>,
    /// A URL to a web page where the user can update or delete the payment method for the recurring payment
    pub management_u_r_l: Url,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct ApplePayRegularBillingRequest {
    /// The amount of the recurring payment
    pub amount: StringMajorUnit,
    /// The label that Apple Pay displays to the user in the payment sheet with the recurring details
    pub label: String,
    /// The time that the payment occurs as part of a successful transaction
    pub payment_timing: ApplePayPaymentTiming,
    /// The date of the first payment
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(with = "common_utils::custom_serde::iso8601::option")]
    pub recurring_payment_start_date: Option<PrimitiveDateTime>,
    /// The date of the final payment
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(with = "common_utils::custom_serde::iso8601::option")]
    pub recurring_payment_end_date: Option<PrimitiveDateTime>,
    /// The amount of time — in calendar units, such as day, month, or year — that represents a fraction of the total payment interval
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recurring_payment_interval_unit: Option<RecurringPaymentIntervalUnit>,
    /// The number of interval units that make up the total payment interval
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recurring_payment_interval_count: Option<i32>,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RecurringPaymentIntervalUnit {
    Year,
    Month,
    Day,
    Hour,
    Minute,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplePayPaymentTiming {
    /// A value that specifies that the payment occurs when the transaction is complete
    Immediate,
    /// A value that specifies that the payment occurs on a regular basis
    Recurring,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplePayBillingContactFields(pub Vec<ApplePayAddressParameters>);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplePayShippingContactFields(pub Vec<ApplePayAddressParameters>);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ApplePayAddressParameters {
    PostalAddress,
    Phone,
    Email,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AmountInfo {
    /// The label must be the name of the merchant.
    pub label: String,
    /// A value that indicates whether the line item(Ex: total, tax, discount, or grand total) is final or pending.
    #[serde(rename = "type")]
    pub total_type: Option<String>,
    /// The total amount
    pub amount: MinorUnit,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub struct PaypalClientAuthenticationResponse {
    /// Name of the connector
    pub connector: String,
    /// The session token for PayPal
    pub session_token: String,
    /// The next action for the sdk (ex: calling confirm or sync call)
    pub sdk_next_action: SdkNextAction,
    /// Authorization token used by client to initiate sdk
    pub client_token: Option<String>,
    /// The transaction info Paypal requires
    pub transaction_info: Option<PaypalTransactionInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaypalTransactionInfo {
    /// Paypal flow type
    pub flow: PaypalFlow,
    /// Currency code
    pub currency_code: Currency,
    /// Total price
    pub total_price: MinorUnit,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaypalFlow {
    Checkout,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaypalSdkMetaData {
    pub client_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaypalClientAuthenticationTokenData {
    #[serde(rename = "paypal_sdk")]
    pub data: PaypalSdkMetaData,
}

/// Billing Descriptor information to be sent to the payment gateway
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BillingDescriptor {
    /// name to be put in billing description
    pub name: Option<Secret<String>>,
    /// city to be put in billing description
    pub city: Option<Secret<String>>,
    /// phone to be put in billing description
    pub phone: Option<Secret<String>>,
    /// a short description for the payment
    pub statement_descriptor: Option<String>,
    /// Concatenated with the prefix (shortened descriptor) or statement descriptor that’s set on the account to form the complete statement descriptor.
    pub statement_descriptor_suffix: Option<String>,
    /// A reference to be shown on billing description
    pub reference: Option<String>,
}

impl ForeignTryFrom<grpc_api_types::payments::connector_specific_config::Config>
    for ConnectorVariant
{
    type Error = IntegrationError;
    fn foreign_try_from(
        auth_type: grpc_api_types::payments::connector_specific_config::Config,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        match auth_type {
            AuthType::Aci(_) => Ok(Self::Payment(ConnectorEnum::Aci)),
            AuthType::Adyen(_) => Ok(Self::Payment(ConnectorEnum::Adyen)),
            AuthType::Airwallex(_) => Ok(Self::Payment(ConnectorEnum::Airwallex)),
            AuthType::Bambora(_) => Ok(Self::Payment(ConnectorEnum::Bambora)),
            AuthType::Bankofamerica(_) => Ok(Self::Payment(ConnectorEnum::Bankofamerica)),
            AuthType::Billwerk(_) => Ok(Self::Payment(ConnectorEnum::Billwerk)),
            AuthType::Bluesnap(_) => Ok(Self::Payment(ConnectorEnum::Bluesnap)),
            AuthType::Braintree(_) => Ok(Self::Payment(ConnectorEnum::Braintree)),
            AuthType::Cashtocode(_) => Ok(Self::Payment(ConnectorEnum::Cashtocode)),
            AuthType::Checkout(_) => Ok(Self::Payment(ConnectorEnum::Checkout)),
            AuthType::Cryptopay(_) => Ok(Self::Payment(ConnectorEnum::Cryptopay)),
            AuthType::Cybersource(_) => Ok(Self::Payment(ConnectorEnum::Cybersource)),
            AuthType::Datatrans(_) => Ok(Self::Payment(ConnectorEnum::Datatrans)),
            AuthType::Dlocal(_) => Ok(Self::Payment(ConnectorEnum::Dlocal)),
            AuthType::Elavon(_) => Ok(Self::Payment(ConnectorEnum::Elavon)),
            AuthType::Fiserv(_) => Ok(Self::Payment(ConnectorEnum::Fiserv)),
            AuthType::Fiservemea(_) => Ok(Self::Payment(ConnectorEnum::Fiservemea)),
            AuthType::AbsaSanlam(_) => Ok(Self::Payment(ConnectorEnum::AbsaSanlam)),
            AuthType::GotymeSanlam(_) => Ok(Self::Payout(PayoutConnectorEnum::GotymeSanlam)),
            AuthType::Forte(_) => Ok(Self::Payment(ConnectorEnum::Forte)),
            AuthType::Getnet(_) => Ok(Self::Payment(ConnectorEnum::Getnet)),
            AuthType::Globalpay(_) => Ok(Self::Payment(ConnectorEnum::Globalpay)),
            AuthType::Hipay(_) => Ok(Self::Payment(ConnectorEnum::Hipay)),
            AuthType::Helcim(_) => Ok(Self::Payment(ConnectorEnum::Helcim)),
            AuthType::Iatapay(_) => Ok(Self::Payment(ConnectorEnum::Iatapay)),
            AuthType::Jpmorgan(_) => Ok(Self::Payment(ConnectorEnum::Jpmorgan)),
            AuthType::Mifinity(_) => Ok(Self::Payment(ConnectorEnum::Mifinity)),
            AuthType::Mollie(_) => Ok(Self::Payment(ConnectorEnum::Mollie)),
            AuthType::Multisafepay(_) => Ok(Self::Payment(ConnectorEnum::Multisafepay)),
            AuthType::Nexinets(_) => Ok(Self::Payment(ConnectorEnum::Nexinets)),
            AuthType::Nexixpay(_) => Ok(Self::Payment(ConnectorEnum::Nexixpay)),
            AuthType::Nmi(_) => Ok(Self::Payment(ConnectorEnum::Nmi)),
            AuthType::Noon(_) => Ok(Self::Payment(ConnectorEnum::Noon)),
            AuthType::Novalnet(_) => Ok(Self::Payment(ConnectorEnum::Novalnet)),
            AuthType::Nuvei(_) => Ok(Self::Payment(ConnectorEnum::Nuvei)),
            AuthType::Paybox(_) => Ok(Self::Payment(ConnectorEnum::Paybox)),
            AuthType::Payme(_) => Ok(Self::Payment(ConnectorEnum::Payme)),
            AuthType::Payu(_) => Ok(Self::Payment(ConnectorEnum::Payu)),
            AuthType::Powertranz(_) => Ok(Self::Payment(ConnectorEnum::Powertranz)),
            AuthType::Rapyd(_) => Ok(Self::Payment(ConnectorEnum::Rapyd)),
            AuthType::Redsys(_) => Ok(Self::Payment(ConnectorEnum::Redsys)),
            AuthType::Shift4(_) => Ok(Self::Payment(ConnectorEnum::Shift4)),
            AuthType::Stax(_) => Ok(Self::Payment(ConnectorEnum::Stax)),
            AuthType::Stripe(_) => Ok(Self::Payment(ConnectorEnum::Stripe)),
            AuthType::Trustpay(_) => Ok(Self::Payment(ConnectorEnum::Trustpay)),
            AuthType::Tsys(_) => Ok(Self::Payment(ConnectorEnum::Tsys)),
            AuthType::Volt(_) => Ok(Self::Payment(ConnectorEnum::Volt)),
            AuthType::Wellsfargo(_) => Ok(Self::Payment(ConnectorEnum::Wellsfargo)),
            AuthType::Worldpay(_) => Ok(Self::Payment(ConnectorEnum::Worldpay)),
            AuthType::Worldpayvantiv(_) => Ok(Self::Payment(ConnectorEnum::Worldpayvantiv)),
            AuthType::Xendit(_) => Ok(Self::Payment(ConnectorEnum::Xendit)),
            AuthType::Phonepe(_) => Ok(Self::Payment(ConnectorEnum::Phonepe)),
            AuthType::Cashfree(_) => Ok(Self::Payment(ConnectorEnum::Cashfree)),
            AuthType::Paytm(_) => Ok(Self::Payment(ConnectorEnum::Paytm)),
            AuthType::Calida(_) => Ok(Self::Payment(ConnectorEnum::Calida)),
            AuthType::Payload(_) => Ok(Self::Payment(ConnectorEnum::Payload)),
            AuthType::Paypal(_) => Ok(Self::Payment(ConnectorEnum::Paypal)),
            AuthType::Authipay(_) => Ok(Self::Payment(ConnectorEnum::Authipay)),
            AuthType::Silverflow(_) => Ok(Self::Payment(ConnectorEnum::Silverflow)),
            AuthType::Celero(_) => Ok(Self::Payment(ConnectorEnum::Celero)),
            AuthType::Trustpayments(_) => Ok(Self::Payment(ConnectorEnum::Trustpayments)),
            AuthType::Paysafe(_) => Ok(Self::Payment(ConnectorEnum::Paysafe)),
            AuthType::Barclaycard(_) => Ok(Self::Payment(ConnectorEnum::Barclaycard)),
            AuthType::Worldpayxml(_) => Ok(Self::Payment(ConnectorEnum::Worldpayxml)),
            AuthType::Revolut(_) => Ok(Self::Payment(ConnectorEnum::Revolut)),
            AuthType::Loonio(_) => Ok(Self::Payment(ConnectorEnum::Loonio)),
            AuthType::Gigadat(_) => Ok(Self::Payment(ConnectorEnum::Gigadat)),
            AuthType::Hyperpg(_) => Ok(Self::Payment(ConnectorEnum::Hyperpg)),
            AuthType::Peachpayments(_) => Ok(Self::Payment(ConnectorEnum::Peachpayments)),
            AuthType::Zift(_) => Ok(Self::Payment(ConnectorEnum::Zift)),
            AuthType::Trustly(_) => Ok(Self::Payment(ConnectorEnum::Trustly)),
            AuthType::Truelayer(_) => Ok(Self::Payment(ConnectorEnum::Truelayer)),
            AuthType::Fiservcommercehub(_) => Ok(Self::Payment(ConnectorEnum::Fiservcommercehub)),
            AuthType::Itaubank(_) => Ok(Self::Payment(ConnectorEnum::Itaubank)),
            AuthType::Axisbank(_) => Ok(Self::Payment(ConnectorEnum::Axisbank)),
            AuthType::Screenstream(_) => Err(error_stack::Report::new(
                IntegrationError::InvalidDataFormat {
                    field_name: "connector",
                    context: IntegrationErrorContext::default(),
                },
            )),
            AuthType::Ebanx(_) => Err(error_stack::Report::new(
                IntegrationError::InvalidDataFormat {
                    field_name: "connector",
                    context: IntegrationErrorContext::default(),
                },
            )),
            AuthType::Fiuu(_) => Ok(Self::Payment(ConnectorEnum::Fiuu)),
            AuthType::Globepay(_) => Err(error_stack::Report::new(
                IntegrationError::InvalidDataFormat {
                    field_name: "connector",
                    context: IntegrationErrorContext::default(),
                },
            )),
            AuthType::Coinbase(_) => Err(error_stack::Report::new(
                IntegrationError::InvalidDataFormat {
                    field_name: "connector",
                    context: IntegrationErrorContext::default(),
                },
            )),
            AuthType::Coingate(_) => Err(error_stack::Report::new(
                IntegrationError::InvalidDataFormat {
                    field_name: "connector",
                    context: IntegrationErrorContext::default(),
                },
            )),
            AuthType::Revolv3(_) => Ok(Self::Payment(ConnectorEnum::Revolv3)),
            AuthType::Authorizedotnet(_) => Ok(Self::Payment(ConnectorEnum::Authorizedotnet)),
            AuthType::Ppro(_) => Ok(Self::Payment(ConnectorEnum::Ppro)),
            AuthType::PinelabsOnline(_) => Ok(Self::Payment(ConnectorEnum::PinelabsOnline)),
            AuthType::Moneris(_) => Ok(Self::Payment(ConnectorEnum::Moneris)),
            AuthType::Etisalat(_) => Ok(Self::Payment(ConnectorEnum::Etisalat)),
            AuthType::Merchante(_) => Ok(Self::Payment(ConnectorEnum::Merchante)),
            AuthType::Easebuzz(_) => Ok(Self::Payment(ConnectorEnum::Easebuzz)),
            AuthType::Juspay(_) => Ok(Self::Payment(ConnectorEnum::Juspay)),
            AuthType::Glomopay(_) => Ok(Self::Payment(ConnectorEnum::Glomopay)),
            AuthType::Qwikcilver(_) => Ok(Self::Payment(ConnectorEnum::Qwikcilver)),
            AuthType::Payconex(_) => Ok(Self::Payment(ConnectorEnum::Payconex)),
            AuthType::Kount(_) => Ok(Self::Frm(FrmConnectorEnum::Kount)),
            AuthType::Hyperswitch(_) => Ok(Self::Payment(ConnectorEnum::Hyperswitch)),
            AuthType::Grabpay(_) => Ok(Self::Payment(ConnectorEnum::Grabpay)),
            AuthType::Maya(_) => Ok(Self::Payment(ConnectorEnum::Maya)),
            AuthType::Reddot(_) => Ok(Self::Payment(ConnectorEnum::Reddot)),
            AuthType::Tesouro(_) => Ok(Self::Payment(ConnectorEnum::Tesouro)),
            AuthType::Boost(_) => Ok(Self::Payment(ConnectorEnum::Boost)),
            AuthType::Citigate(_) => Ok(Self::Payment(ConnectorEnum::Citigate)),
            AuthType::Ilixium(_) => Ok(Self::Payment(ConnectorEnum::Ilixium)),
            AuthType::GlobalpaymentsHeartland(_) => {
                Ok(Self::Payment(ConnectorEnum::GlobalpaymentsHeartland))
            }
            AuthType::Worldpayraft(_) => Ok(Self::Payment(ConnectorEnum::Worldpayraft)),
            AuthType::JpmorganOrbital(_) => Ok(Self::Payment(ConnectorEnum::JpmorganOrbital)),
            AuthType::Saferpay(_) => Ok(Self::Payment(ConnectorEnum::Saferpay)),
            AuthType::Travelhub(_) => Ok(Self::Payment(ConnectorEnum::Travelhub)),
            AuthType::Paynearme(_) => Ok(Self::Payment(ConnectorEnum::Paynearme)),
            AuthType::Eron(_) => Ok(Self::Payment(ConnectorEnum::Eron)),
            AuthType::Paydotcom(_) => Ok(Self::Payment(ConnectorEnum::Paydotcom)),
            AuthType::ElavonPg(_) => Ok(Self::Payment(ConnectorEnum::ElavonPg)),
            AuthType::Payhere(_) => Ok(Self::Payment(ConnectorEnum::Payhere)),
            AuthType::Betterpayment(_) => Ok(Self::Payment(ConnectorEnum::Betterpayment)),
            AuthType::Ecommpay(_) => Ok(Self::Payment(ConnectorEnum::Ecommpay)),
            AuthType::Payhound(_) => Ok(Self::Payment(ConnectorEnum::Payhound)),
            AuthType::Revpay(_) => Ok(Self::Payment(ConnectorEnum::Revpay)),
            AuthType::Asiapay(_) => Ok(Self::Payment(ConnectorEnum::Asiapay)),
            AuthType::Fire(_) => Ok(Self::Payment(ConnectorEnum::Fire)),
            AuthType::Kgp(_) => Ok(Self::Payment(ConnectorEnum::Kgp)),
            AuthType::PeachpaymentsV2(_) => Ok(Self::Payment(ConnectorEnum::PeachpaymentsV2)),
            AuthType::Ipay(_) => Ok(Self::Payment(ConnectorEnum::Ipay)),
            AuthType::Rapidconnect(_) => Ok(Self::Payment(ConnectorEnum::Rapidconnect)),
            AuthType::Pingpong(_) => Ok(Self::Payment(ConnectorEnum::Pingpong)),
            AuthType::Imerchantsolutions(_) => Ok(Self::Payment(ConnectorEnum::Imerchantsolutions)),
            AuthType::TsysTransit(_) => Ok(Self::Payment(ConnectorEnum::TsysTransit)),
            AuthType::GlobalpaymentsRealex(_) => {
                Ok(Self::Payment(ConnectorEnum::GlobalpaymentsRealex))
            }
            AuthType::TwocTwopPaco(_) => Ok(Self::Payment(ConnectorEnum::TwocTwopPaco)),
            AuthType::Interpayments(_) => {
                Ok(Self::Surcharge(SurchargeConnectorEnum::Interpayments))
            }
            AuthType::Bamboraapac(_) => Ok(Self::Payment(ConnectorEnum::Bamboraapac)),
            AuthType::Placetopay(_) => Ok(Self::Payment(ConnectorEnum::Placetopay)),
            AuthType::Finix(_) => Ok(Self::Payment(ConnectorEnum::Finix)),
            AuthType::Deutschebank(_) => Ok(Self::Payout(PayoutConnectorEnum::Deutschebank)),
            AuthType::Tamara(_) => Ok(Self::Payment(ConnectorEnum::Tamara)),
            AuthType::Flywire(_) => Ok(Self::Payment(ConnectorEnum::Flywire)),
            AuthType::Affirm(_) => Ok(Self::Payment(ConnectorEnum::Affirm)),
            AuthType::Plaid(_) => Ok(Self::Authenticator(AuthenticatorConnectorEnum::Plaid)),
            AuthType::Nsure(_) => Ok(Self::Frm(FrmConnectorEnum::Nsure)),
            AuthType::ClearsaleBr(_) => Ok(Self::Frm(FrmConnectorEnum::ClearsaleBr)),
            AuthType::Givepayments(_) => Ok(Self::Payment(ConnectorEnum::Givepayments)),
            AuthType::Santander(_) => Ok(Self::Payout(PayoutConnectorEnum::Santander)),
            AuthType::Netcetera(_) => {
                Ok(Self::Authenticator(AuthenticatorConnectorEnum::Netcetera))
            }
        }
    }
}

// ============================================================================
// RECIPIENT / ACCOUNT-FUNDED TRANSACTION TYPES
// ============================================================================

/// A bank account that receives funds — discriminated by the identifying scheme.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "bank_account_type", rename_all = "snake_case")]
pub enum RecipientBankAccount {
    Iban {
        iban: Secret<String>,
    },
    RoutingNumber {
        account_number: Secret<String>,
        routing_number: Secret<String>,
    },
    Bic {
        account_number: Secret<String>,
        bic: Secret<String>,
    },
    AccountNumber {
        account_number: Secret<String>,
    },
    TruncatedPan {
        card_isin: Secret<String>,
        last4: Secret<String>,
    },
}

/// The account that receives the funds in an account-funded transaction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RecipientAccount {
    BankAccount(RecipientBankAccount),
    Card { card_number: cards::CardNumber },
    Wallet { wallet_id: Secret<String> },
    Email { email: Email },
    Phone { phone_number: Secret<String> },
    SocialNetwork { social_network_id: Secret<String> },
}

/// Details about the recipient of funds in an account-funded transaction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecipientDetails {
    pub account: Option<RecipientAccount>,
    pub phone_number: Option<Secret<String>>,
    pub tax_id: Option<Secret<String>>,
    pub address: Option<AddressDetails>,
}

/// Address of the party providing the funds in an account-funded transaction.
#[derive(Debug, Clone, PartialEq)]
pub struct SenderAddress {
    pub line1: Option<Secret<String>>,
    pub line2: Option<Secret<String>>,
    pub line3: Option<Secret<String>>,
    pub city: Option<Secret<String>>,
    pub state: Option<Secret<String>>,
    pub zip: Option<Secret<String>>,
    pub country: Option<common_enums::CountryAlpha2>,
}

/// An individual (natural person) providing the funds in an account-funded transaction.
#[derive(Debug, Clone, PartialEq)]
pub struct IndividualSenderDetails {
    /// Required by connectors only when the payment is an AFT; validated there, not at parse time.
    pub first_name: Option<Secret<String>>,
    pub last_name: Option<Secret<String>>,
    pub date_of_birth: Option<Secret<time::Date>>,
    pub address: Option<SenderAddress>,
    pub email: Option<Email>,
    pub phone_number: Option<Secret<String>>,
    pub phone_country_code: Option<String>,
}

/// A company (legal entity) providing the funds in an account-funded transaction.
#[derive(Debug, Clone, PartialEq)]
pub struct CorporateSenderDetails {
    /// Required by connectors only when the payment is an AFT; validated there, not at parse time.
    pub company_name: Option<Secret<String>>,
    pub address: Option<SenderAddress>,
    pub email: Option<Email>,
    pub phone_number: Option<Secret<String>>,
    pub phone_country_code: Option<String>,
}

/// Details about the sender of funds in an account-funded transaction.
#[derive(Debug, Clone, PartialEq)]
pub enum SenderDetails {
    Individual(IndividualSenderDetails),
    Corporate(CorporateSenderDetails),
}

impl SenderDetails {
    pub fn get_address(&self) -> Option<&SenderAddress> {
        match self {
            Self::Individual(individual) => individual.address.as_ref(),
            Self::Corporate(corporate) => corporate.address.as_ref(),
        }
    }

    pub fn get_email(&self) -> Option<&Email> {
        match self {
            Self::Individual(individual) => individual.email.as_ref(),
            Self::Corporate(corporate) => corporate.email.as_ref(),
        }
    }
}

/// Connector-specific additional details passed through the payment request.
#[derive(Debug, Clone)]
pub struct AdditionalConnectorDetails {
    /// Checkout.com-specific additional information retained for legacy payloads.
    pub checkout: Option<CheckoutAdditionalInformation>,
    /// Worldpayxml-specific additional information retained for legacy payloads.
    pub worldpayxml: Option<WorldpayxmlAdditionalInformation>,
    /// Stripe-specific additional information retained for legacy payloads.
    pub stripe: Option<StripeAdditionalInformation>,
    /// Request an SCA exemption when the initial CIT completed 3D Secure.
    pub request_sca_exemption: Option<bool>,
    /// Worldpayxml account funding transaction type.
    pub funding_transaction_type: Option<String>,
    /// Stripe MIT: fail instead of requesting additional customer authentication.
    pub error_on_requires_action: Option<bool>,
    /// Merchant-supplied connector-specific user-defined data (e.g. Worldpay RAFT UserData1).
    pub user_data1: Option<String>,
    /// Merchant-supplied connector-specific user-defined data (e.g. Worldpay RAFT UserData2).
    pub user_data2: Option<String>,
    /// Merchant-supplied connector-specific user-defined data (e.g. Worldpay RAFT UserData3).
    pub user_data3: Option<String>,
    /// Destination wallet to include in the connector payment request.
    pub ewallet: Option<Secret<String>>,
}

/// Stripe-specific additional information.
#[derive(Debug, Clone)]
pub struct StripeAdditionalInformation {
    pub error_on_requires_action: Option<bool>,
}

/// Worldpayxml-specific additional information.
#[derive(Debug, Clone)]
pub struct WorldpayxmlAdditionalInformation {
    pub funding_transaction_type: Option<String>,
    pub payment_purpose: Option<String>,
}

/// Checkout.com-specific additional information.
#[derive(Debug, Clone)]
pub struct CheckoutAdditionalInformation {
    pub purpose_of_payment: Option<String>,
}
