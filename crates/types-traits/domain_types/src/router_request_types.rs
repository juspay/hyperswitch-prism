use std::str::FromStr;

use common_enums::{self, CaptureMethod, Currency};
use common_utils::{pii::IpAddress, types::SemanticVersion, Email, MinorUnit};
use error_stack::ResultExt;
use hyperswitch_masking::Secret;
use serde::Serialize;

use crate::utils::ForeignFrom;
use grpc_api_types::payments;

use crate::{
    connector_types::ConnectorWebhookSecrets,
    errors,
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes},
    utils,
};

pub type Error = error_stack::Report<errors::IntegrationError>;

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct BrowserInformation {
    pub challenge_window_size: Option<String>,
    pub color_depth: Option<u8>,
    pub java_enabled: Option<bool>,
    pub java_script_enabled: Option<bool>,
    pub language: Option<String>,
    pub screen_height: Option<u32>,
    pub screen_width: Option<u32>,
    pub time_zone: Option<i32>,
    pub ip_address: Option<std::net::IpAddr>,
    pub accept_header: Option<String>,
    pub user_agent: Option<String>,
    pub os_type: Option<String>,
    pub os_version: Option<String>,
    pub device_model: Option<String>,
    pub accept_language: Option<String>,
    pub referer: Option<String>,
}

impl BrowserInformation {
    pub fn get_ip_address(&self) -> Result<Secret<String, IpAddress>, Error> {
        let ip_address = self
            .ip_address
            .ok_or_else(utils::missing_field_err("browser_info.ip_address"))?;
        Ok(Secret::new(ip_address.to_string()))
    }
    pub fn get_accept_header(&self) -> Result<String, Error> {
        self.accept_header
            .clone()
            .ok_or_else(utils::missing_field_err("browser_info.accept_header"))
    }
    pub fn get_language(&self) -> Result<String, Error> {
        self.language
            .clone()
            .ok_or_else(utils::missing_field_err("browser_info.language"))
    }
    pub fn get_screen_height(&self) -> Result<u32, Error> {
        self.screen_height
            .ok_or_else(utils::missing_field_err("browser_info.screen_height"))
    }
    pub fn get_screen_width(&self) -> Result<u32, Error> {
        self.screen_width
            .ok_or_else(utils::missing_field_err("browser_info.screen_width"))
    }
    pub fn get_color_depth(&self) -> Result<u8, Error> {
        self.color_depth
            .ok_or_else(utils::missing_field_err("browser_info.color_depth"))
    }
    pub fn get_user_agent(&self) -> Result<String, Error> {
        self.user_agent
            .clone()
            .ok_or_else(utils::missing_field_err("browser_info.user_agent"))
    }
    pub fn get_time_zone(&self) -> Result<i32, Error> {
        self.time_zone
            .ok_or_else(utils::missing_field_err("browser_info.time_zone"))
    }
    pub fn get_java_enabled(&self) -> Result<bool, Error> {
        self.java_enabled
            .ok_or_else(utils::missing_field_err("browser_info.java_enabled"))
    }
    pub fn get_java_script_enabled(&self) -> Result<bool, Error> {
        self.java_script_enabled
            .ok_or_else(utils::missing_field_err("browser_info.java_script_enabled"))
    }
    pub fn get_referer(&self) -> Result<String, Error> {
        self.referer
            .clone()
            .ok_or_else(utils::missing_field_err("browser_info.referer"))
    }
    /// `"<width>x<height>"` when both screen dimensions are present.
    pub fn get_optional_screen_resolution(&self) -> Option<String> {
        self.screen_width
            .zip(self.screen_height)
            .map(|(width, height)| format!("{width}x{height}"))
    }
}

#[derive(Debug, Default, Clone)]
pub enum SyncRequestType {
    MultipleCaptureSync,
    #[default]
    SinglePaymentSync,
}

#[derive(Debug, Default, Clone)]
pub struct PaymentsCancelData {
    pub currency: Option<Currency>,
    pub connector_transaction_id: String,
    pub cancellation_reason: Option<String>,
    pub connector_meta: Option<serde_json::Value>,
    pub browser_info: Option<BrowserInformation>,
    pub metadata: Option<serde_json::Value>,
    // This metadata is used to store the metadata shared during the payment intent request.

    // minor amount data for amount framework
    pub minor_amount: Option<MinorUnit>,
    pub webhook_url: Option<String>,
    pub capture_method: Option<CaptureMethod>,
}

/// Represents additional network-level parameters for 3DS processing.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct NetworkParams {
    /// Parameters specific to Cartes Bancaires network, if applicable.
    pub cartes_bancaires: Option<CartesBancairesParams>,
}

/// Represents network-specific parameters for the Cartes Bancaires 3DS process.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CartesBancairesParams {
    /// The algorithm used to generate the CAVV value.
    pub cavv_algorithm: Option<common_enums::CavvAlgorithm>,
    /// Exemption indicator specific to Cartes Bancaires network (e.g., "low_value", "trusted_merchant")
    pub cb_exemption: String,
    /// Cartes Bancaires risk score assigned during 3DS authentication.
    pub cb_score: Option<i32>,
    /// Reason for the transaction status, if available.
    pub transaction_status_reason: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AuthenticationData {
    /// Forwarded from the previous connector response by the calling server.
    pub authentication_stage: Option<common_enums::AuthenticationStage>,
    pub trans_status: Option<common_enums::TransactionStatus>,
    pub eci: Option<String>,
    pub cavv: Option<Secret<String>>,
    // This is mastercard specific field
    pub ucaf_collection_indicator: Option<String>,
    pub threeds_server_transaction_id: Option<String>,
    pub message_version: Option<SemanticVersion>,
    pub ds_trans_id: Option<String>,
    pub acs_transaction_id: Option<String>,
    pub transaction_id: Option<String>,
    pub network_params: Option<NetworkParams>,
    pub exemption_indicator: Option<common_enums::ExemptionIndicator>,
    pub created_at: Option<time::PrimitiveDateTime>,
    pub challenge_code: Option<String>,
    pub challenge_cancel: Option<String>,
    pub challenge_code_reason: Option<String>,
    pub message_extension: Option<Secret<serde_json::Value>>,
    pub authentication_type: Option<common_enums::DecoupledAuthenticationType>,
    /// JWS-signed content from the ACS, validated by the 3DS SDK on an app-channel challenge.
    pub acs_signed_content: Option<Secret<String>>,
    /// ACS identifier assigned by the scheme.
    pub acs_reference_number: Option<String>,
    /// Directory Server identifier for the card range. Static per scheme, not a
    /// per-transaction value.
    pub directory_server_id: Option<String>,
    /// Card scheme resolved for this authentication (EMVCo schemeId).
    pub scheme_id: Option<String>,
}

impl AuthenticationData {
    /// Whether external authentication values were supplied; this does not establish success.
    pub fn has_external_authentication(&self) -> bool {
        self.cavv.is_some() || self.eci.is_some() || self.ds_trans_id.is_some()
    }

    /// Single-digit CAVV algorithm code (`"0".."4"`, `"A"`) from the Cartes Bancaires
    /// network params, as expected by connectors like Travelhub. Returns `None` when
    /// no Cartes Bancaires parameters are present.
    pub fn get_cavv_algorithm(&self) -> Option<&'static str> {
        self.network_params
            .as_ref()
            .and_then(|params| params.cartes_bancaires.as_ref())
            .map(|cb| cb.cavv_algorithm_code().unwrap_or("0"))
    }
}

impl CartesBancairesParams {
    pub fn cavv_algorithm_code(&self) -> Option<&'static str> {
        self.cavv_algorithm
            .as_ref()
            .map(|algorithm| match algorithm {
                common_enums::CavvAlgorithm::Zero => "0",
                common_enums::CavvAlgorithm::One => "1",
                common_enums::CavvAlgorithm::Two => "2",
                common_enums::CavvAlgorithm::Three => "3",
                common_enums::CavvAlgorithm::Four => "4",
                common_enums::CavvAlgorithm::A => "A",
            })
    }
}

impl TryFrom<payments::AuthenticationData> for AuthenticationData {
    type Error = error_stack::Report<errors::IntegrationError>;
    fn try_from(value: payments::AuthenticationData) -> Result<Self, Self::Error> {
        let payments::AuthenticationData {
            authentication_stage,
            eci,
            cavv,
            threeds_server_transaction_id,
            message_version,
            ds_transaction_id,
            trans_status,
            acs_transaction_id,
            connector_transaction_id,
            ucaf_collection_indicator,
            exemption_indicator,
            network_params,
            created_at,
            challenge_code,
            challenge_cancel,
            challenge_code_reason,
            message_extension,
            authentication_type,
            acs_signed_content,
            acs_reference_number,
            directory_server_id,
            scheme_id,
        } = value;
        let authentication_stage = authentication_stage
            .map(|stage| {
                payments::AuthenticationStage::try_from(stage)
                    .change_context(errors::IntegrationError::InvalidDataFormat {
                        field_name: "authentication_data.authentication_stage",
                        context: errors::IntegrationErrorContext {
                            additional_context: Some("Unknown authentication stage.".to_string()),
                            ..Default::default()
                        },
                    })
                    .map(Option::<common_enums::AuthenticationStage>::foreign_from)
            })
            .transpose()?
            .flatten();
        let created_at = created_at
            .and_then(|ts| time::OffsetDateTime::from_unix_timestamp(ts).ok())
            .map(|odt| time::PrimitiveDateTime::new(odt.date(), odt.time()));
        let message_extension = message_extension
            .map(|message_extension| {
                serde_json::from_str::<serde_json::Value>(&message_extension).change_context(
                    errors::IntegrationError::InvalidDataFormat {
                        field_name: "message_extension",
                        context: errors::IntegrationErrorContext {
                            additional_context: Some(
                                "Expected JSON-serialized 3DS message extension attributes"
                                    .to_string(),
                            ),
                            ..Default::default()
                        },
                    },
                )
            })
            .transpose()?
            .map(Secret::new);
        let authentication_type = authentication_type
            .and_then(|authentication_type| {
                payments::DecoupledAuthenticationType::try_from(authentication_type).ok()
            })
            .and_then(Option::<common_enums::DecoupledAuthenticationType>::foreign_from);
        let message_version = message_version.map(|message_version|{
            SemanticVersion::from_str(&message_version).change_context(errors::IntegrationError::InvalidDataFormat {
                field_name: "message_version",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(format!(
                        "Invalid semantic version format. Expected format: 'major.minor.patch' (e.g., '2.1.0'). Provided: '{}'",
                        message_version
                    )),
                    ..Default::default()
                },
            })
        }).transpose()?;
        let trans_status = trans_status.map(|trans_status|{
            payments::TransactionStatus::try_from(trans_status).change_context(errors::IntegrationError::InvalidDataFormat {
                field_name: "transaction_status",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(format!(
                        "Invalid transaction status format. Expected one of: Y, N, U, A, R, C, D, I, S. Provided: '{}'",
                        trans_status
                    )),
                    ..Default::default()
                },
            })}).transpose()?
        .filter(|status| *status != payments::TransactionStatus::Unspecified)
        .map(common_enums::TransactionStatus::foreign_from);

        Ok(Self {
            ucaf_collection_indicator,
            authentication_stage,
            trans_status,
            eci,
            cavv: cavv.map(Secret::new),
            threeds_server_transaction_id,
            message_version,
            ds_trans_id: ds_transaction_id,
            acs_transaction_id,
            transaction_id: connector_transaction_id,
            network_params: network_params.map(NetworkParams::try_from).transpose()?,
            exemption_indicator: exemption_indicator
                .map(payments::ExemptionIndicator::try_from)
                .transpose()
                .ok()
                .flatten()
                .map(common_enums::ExemptionIndicator::foreign_from),
            created_at,
            challenge_code,
            challenge_cancel,
            challenge_code_reason,
            message_extension,
            authentication_type,
            acs_signed_content,
            acs_reference_number,
            directory_server_id,
            scheme_id,
        })
    }
}

impl TryFrom<payments::NetworkParams> for NetworkParams {
    type Error = error_stack::Report<errors::IntegrationError>;
    fn try_from(value: payments::NetworkParams) -> Result<Self, Self::Error> {
        Ok(Self {
            cartes_bancaires: value
                .cartes_bancaires
                .map(CartesBancairesParams::try_from)
                .transpose()?,
        })
    }
}

impl TryFrom<payments::CartesBancairesParams> for CartesBancairesParams {
    type Error = error_stack::Report<errors::IntegrationError>;
    fn try_from(value: payments::CartesBancairesParams) -> Result<Self, Self::Error> {
        let cavv_algorithm = payments::CavvAlgorithm::try_from(value.cavv_algorithm)
            .ok()
            .ok_or_else(|| errors::IntegrationError::InvalidDataFormat {
                field_name: "cavv_algorithm",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(format!(
                        "Invalid CAVV algorithm value: {}",
                        value.cavv_algorithm
                    )),
                    ..Default::default()
                },
            })?;
        Ok(Self {
            cavv_algorithm: (cavv_algorithm != payments::CavvAlgorithm::Unspecified)
                .then(|| common_enums::CavvAlgorithm::foreign_from(cavv_algorithm)),
            cb_exemption: value.cb_exemption,
            cb_score: value.cb_score,
            transaction_status_reason: value.transaction_status_reason,
        })
    }
}

impl ForeignFrom<AuthenticationData> for payments::AuthenticationData {
    fn foreign_from(value: AuthenticationData) -> Self {
        use hyperswitch_masking::ExposeInterface;
        Self {
            authentication_stage: value
                .authentication_stage
                .map(payments::AuthenticationStage::foreign_from)
                .map(i32::from),
            ucaf_collection_indicator: value.ucaf_collection_indicator,
            eci: value.eci,
            cavv: value.cavv.map(|cavv| cavv.expose()),
            threeds_server_transaction_id: value.threeds_server_transaction_id,
            message_version: value.message_version.map(|v| v.to_string()),
            ds_transaction_id: value.ds_trans_id,
            trans_status: value
                .trans_status
                .map(payments::TransactionStatus::foreign_from)
                .map(i32::from),
            acs_transaction_id: value.acs_transaction_id,
            connector_transaction_id: value.transaction_id,
            exemption_indicator: value
                .exemption_indicator
                .map(payments::ExemptionIndicator::foreign_from)
                .map(i32::from),
            network_params: value
                .network_params
                .map(payments::NetworkParams::foreign_from),
            created_at: value
                .created_at
                .map(|created_at| created_at.assume_utc().unix_timestamp()),
            challenge_code: value.challenge_code,
            challenge_cancel: value.challenge_cancel,
            challenge_code_reason: value.challenge_code_reason,
            message_extension: value
                .message_extension
                .map(|message_extension| message_extension.expose().to_string()),
            authentication_type: value.authentication_type.map(|authentication_type| {
                payments::DecoupledAuthenticationType::foreign_from(authentication_type).into()
            }),
            acs_signed_content: value.acs_signed_content,
            acs_reference_number: value.acs_reference_number,
            directory_server_id: value.directory_server_id,
            scheme_id: value.scheme_id,
        }
    }
}

impl ForeignFrom<NetworkParams> for payments::NetworkParams {
    fn foreign_from(value: NetworkParams) -> Self {
        Self {
            cartes_bancaires: value
                .cartes_bancaires
                .map(payments::CartesBancairesParams::foreign_from),
        }
    }
}

impl ForeignFrom<CartesBancairesParams> for payments::CartesBancairesParams {
    fn foreign_from(value: CartesBancairesParams) -> Self {
        Self {
            cavv_algorithm: value
                .cavv_algorithm
                .map(payments::CavvAlgorithm::foreign_from)
                .unwrap_or(payments::CavvAlgorithm::Unspecified)
                .into(),
            cb_exemption: value.cb_exemption,
            cb_score: value.cb_score,
            transaction_status_reason: value.transaction_status_reason,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ConnectorCustomerData<T: PaymentMethodDataTypes> {
    pub description: Option<String>,
    pub email: Option<Email>,
    pub phone: Option<Secret<String>>,
    pub name: Option<Secret<String>>,
    pub preprocessing_id: Option<String>,
    pub payment_method_data: Option<PaymentMethodData<T>>,
    // pub split_payments: Option<SplitPaymentsRequest>,
}

impl<T: PaymentMethodDataTypes> ConnectorCustomerData<T> {
    pub fn get_email(&self) -> Result<Email, Error> {
        self.email
            .clone()
            .ok_or_else(utils::missing_field_err("email"))
    }
}
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AuthoriseIntegrityObject {
    /// Authorise amount
    pub amount: MinorUnit,
    /// Authorise currency
    pub currency: Currency,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CreateOrderIntegrityObject {
    /// Authorise amount
    pub amount: MinorUnit,
    /// Authorise currency
    pub currency: Currency,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SetupMandateIntegrityObject {
    /// Authorise amount
    pub amount: Option<MinorUnit>,
    /// Authorise currency
    pub currency: Currency,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RepeatPaymentIntegrityObject {
    /// Payment amount
    pub amount: MinorUnit,
    /// Payment currency
    pub currency: Currency,
    /// Mandate reference
    pub mandate_reference: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PaymentSynIntegrityObject {
    /// Authorise amount
    pub amount: MinorUnit,
    /// Authorise currency
    pub currency: Currency,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PaymentVoidIntegrityObject {
    pub connector_transaction_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PaymentVoidPostCaptureIntegrityObject {
    pub connector_transaction_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RefundIntegrityObject {
    pub refund_amount: MinorUnit,
    pub currency: Currency,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CaptureIntegrityObject {
    pub amount_to_capture: MinorUnit,
    pub currency: Currency,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AcceptDisputeIntegrityObject {
    pub connector_dispute_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DefendDisputeIntegrityObject {
    pub connector_dispute_id: String,
    pub defense_reason_code: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RefundSyncIntegrityObject {
    pub connector_transaction_id: String,
    pub connector_refund_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SubmitEvidenceIntegrityObject {
    pub connector_dispute_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionTokenIntegrityObject {
    pub amount: MinorUnit,
    pub currency: Currency,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AccessTokenIntegrityObject {
    pub grant_type: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CreateConnectorCustomerIntegrityObject {
    pub customer_id: Option<Secret<String>>,
    pub email: Option<Secret<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PaymentMethodTokenIntegrityObject {
    pub amount: MinorUnit,
    pub currency: Currency,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PreAuthenticateIntegrityObject {
    pub amount: MinorUnit,
    pub currency: Currency,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AuthenticateIntegrityObject {
    pub amount: MinorUnit,
    pub currency: Currency,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PostAuthenticateIntegrityObject {
    pub amount: MinorUnit,
    pub currency: Currency,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ClientAuthenticationTokenIntegrityObject {}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct IncrementalAuthorizationIntegrityObject {}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MandateRevokeIntegrityObject {
    pub mandate_id: Secret<String>,
}

#[derive(Debug, Clone)]
pub struct VerifyWebhookSourceRequestData {
    pub webhook_headers: std::collections::HashMap<String, String>,
    pub webhook_body: Vec<u8>,
    /// Optional because public-key verification connectors do not require a shared secret.
    pub merchant_secret: Option<ConnectorWebhookSecrets>,
    pub webhook_uri: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VerifyWebhookSourceIntegrityObject {
    pub webhook_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RechargeIntegrityObject {
    pub amount: common_utils::types::MinorUnit,
    pub currency: common_enums::Currency,
}

/// Create-payment-method has no payment-attempt invariants worth verifying;
/// the integrity machinery is a no-op stub. Kept as a marker so the flow
/// can participate in the framework's CheckIntegrity bound.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CreatePaymentMethodIntegrityObject {}

/// See `CreatePaymentMethodIntegrityObject`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GetPaymentMethodIntegrityObject {}

/// FRM pre-risk-check integrity object (no-op; kept for framework compatibility).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PreRiskCheckIntegrityObject {}

/// FRM post-risk-check integrity object (no-op; kept for framework compatibility).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PostRiskCheckIntegrityObject {}

/// FRM payment outcome integrity object (no-op; kept for framework compatibility).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FrmPaymentOutcomeIntegrityObject {}

/// FRM refund processed integrity object (no-op; kept for framework compatibility).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FrmRefundProcessedIntegrityObject {}

/// FRM chargeback received integrity object (no-op; kept for framework compatibility).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FrmChargebackReceivedIntegrityObject {}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PaymentMethodEligibilityIntegrityObject {}

/// Refresh integrity object (no-op; kept for framework compatibility).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RefreshPaymentMethodIntegrityObject {}
