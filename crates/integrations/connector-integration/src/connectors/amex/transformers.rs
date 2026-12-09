//! Amex GCAG XML transformers.
//!
//! Flows: Authorize/Refund-credit `1100`, Capture `1220`, Void `1420`. Wire
//! format is a `<CardTransaction>` XML document; tags map from `snake_case` via
//! `rename_all = "PascalCase"`, with explicit renames for acronym tags.

use common_enums::{AttemptStatus, CaptureMethod, RefundStatus};
use domain_types::{
    connector_flow::{Authorize, Capture, Refund, Void},
    connector_types::{
        PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData, PaymentsCaptureData,
        PaymentsResponseData, RefundFlowData, RefundsData, RefundsResponseData, ResponseId,
    },
    errors,
    payment_method_data::{
        Card, GpayTokenizationData, PaymentMethodData, PaymentMethodDataTypes, WalletData,
    },
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use crate::types::ResponseRouterData;

// =============================================================================
// AUTH / CONFIG
// =============================================================================

/// Non-secret identifiers Amex assigns at certification (TLS server-cert auth only).
#[derive(Debug, Clone)]
pub struct AmexAuthType {
    pub origin: String,
    pub merchant_id: String,
    pub routing_indicator: String,
    pub country: String,
    pub region: String,
    pub merchant_category_code: String,
    pub message_reason_code: Option<String>,
    pub acquirer_institution_id: Option<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for AmexAuthType {
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Amex {
                origin,
                merchant_id,
                routing_indicator,
                country,
                region,
                merchant_category_code,
                message_reason_code,
                acquirer_institution_id,
                ..
            } => Ok(Self {
                origin: origin.clone(),
                merchant_id: merchant_id.clone(),
                routing_indicator: routing_indicator.clone(),
                country: country.clone(),
                region: region.clone(),
                merchant_category_code: merchant_category_code.clone(),
                message_reason_code: message_reason_code.clone(),
                acquirer_institution_id: acquirer_institution_id.clone(),
            }),
            _ => Err(error_stack::report!(
                errors::IntegrationError::FailedToObtainAuthType {
                    context: errors::IntegrationErrorContext::default()
                }
            )),
        }
    }
}

// =============================================================================
// CONNECTOR METADATA (stashed on Authorize, read back on Capture/Void/Refund)
// =============================================================================

/// Carries the original data elements Amex requires on `1220`/`1420` plus the
/// PAN/expiry that UCS does not thread into capture/void/refund. The full PAN is
/// stored here — an intentional trade-off required by Amex's data-echo model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AmexMeta {
    pub card_number: Secret<String>,
    pub card_expiry: Secret<String>,
    pub stan: String,
    pub trans_ts: String,
    pub amount: i64,
    pub currency: String,
    pub acq_inst_ctry_cd: String,
}

// =============================================================================
// SHARED XML CONTAINERS
// =============================================================================

/// `PointOfServiceData` (bit 22) — 12 mandatory 1-byte codes. The profiles below
/// are illustrative; Amex assigns the exact bit-22 values at certification (a
/// wrong profile is the likely cause of `TransActCd=181`).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct PointOfServiceData {
    pub card_data_inp_cpbl_cd: &'static str,
    #[serde(rename = "CMAuthnCpblCd")]
    pub cm_authn_cpbl_cd: &'static str,
    pub card_cptr_cpbl_cd: &'static str,
    pub opr_envir_cd: &'static str,
    #[serde(rename = "CMPresentCd")]
    pub cm_present_cd: &'static str,
    pub card_present_cd: &'static str,
    pub card_data_inp_mode_cd: &'static str,
    #[serde(rename = "CMAuthnMthdCd")]
    pub cm_authn_mthd_cd: &'static str,
    #[serde(rename = "CMAuthnEnttyCd")]
    pub cm_authn_entty_cd: &'static str,
    pub card_data_op_cpbl_cd: &'static str,
    pub trmnl_op_cpbl_cd: &'static str,
    #[serde(rename = "PINCptrCpblCd")]
    pub pin_cptr_cpbl_cd: &'static str,
}

impl PointOfServiceData {
    /// Card-not-present / e-commerce profile.
    fn ecommerce() -> Self {
        Self {
            card_data_inp_cpbl_cd: "1",
            cm_authn_cpbl_cd: "1",
            card_cptr_cpbl_cd: "0",
            opr_envir_cd: "5",
            cm_present_cd: "5",
            card_present_cd: "1",
            card_data_inp_mode_cd: "1",
            cm_authn_mthd_cd: "0",
            cm_authn_entty_cd: "0",
            card_data_op_cpbl_cd: "0",
            trmnl_op_cpbl_cd: "0",
            pin_cptr_cpbl_cd: "0",
        }
    }

    /// Digital-wallet / Payment Token profile (GCAG §6.1): `CardPresentCd=Z`
    /// makes Bit 61 `SecureAuthenticationSafeKey` mandatory.
    fn digital_wallet() -> Self {
        Self {
            card_present_cd: "Z",
            card_data_inp_mode_cd: "5",
            ..Self::ecommerce()
        }
    }
}

/// Bit 61 Payment Token container for digital wallets. The SafeKey (3DS) variant
/// of this container is not modelled.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct SecureAuthenticationSafeKey {
    pub scnd_id_cd: &'static str,
    pub elec_comrce_ind: &'static str,
    pub token_data_block_a: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token_data_block_b: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct CardAcceptorIdentification {
    pub mer_id: String,
}

/// Echoes the original `1100` so Amex can link an adjustment/reversal to its auth.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct OriginalDataElements {
    pub msg_typ_id: &'static str,
    pub mer_sys_trace_aud_nbr: String,
    pub trans_ts: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acq_inst_id_cd: Option<String>,
}

// =============================================================================
// REQUEST: 1100 (Authorize + Refund-as-credit)
// =============================================================================

/// `1100` request, shared by Authorize (`TransProcCd` 004000) and Refund-as-credit
/// (`TransProcCd` 200000).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct AmexCreditAuthRequest {
    pub msg_typ_id: &'static str,
    pub card_nbr: Secret<String>,
    pub trans_proc_cd: &'static str,
    pub trans_amt: i64,
    pub mer_sys_trace_aud_nbr: String,
    pub trans_ts: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_expr_dt: Option<Secret<String>>,
    pub acq_inst_ctry_cd: String,
    pub point_of_service_data: PointOfServiceData,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub msg_rsn_cd: Option<String>,
    pub mer_ctgy_cd: String,
    pub card_acceptor_identification: CardAcceptorIdentification,
    pub trans_curr_cd: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_id: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secure_authentication_safe_key: Option<SecureAuthenticationSafeKey>,
}

impl<T: PaymentMethodDataTypes>
    TryFrom<
        &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
    > for AmexCreditAuthRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: &RouterDataV2<
            Authorize,
            PaymentFlowData,
            PaymentsAuthorizeData<T>,
            PaymentsResponseData,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = AmexAuthType::try_from(&item.connector_config)?;
        let source = extract_payment_source(&item.request.payment_method_data)?;

        Ok(Self {
            msg_typ_id: "1100",
            card_nbr: source.card_nbr,
            trans_proc_cd: "004000",
            trans_amt: item.request.money.amount().get_amount_as_i64(),
            mer_sys_trace_aud_nbr: make_stan(
                &item.resource_common_data.connector_request_reference_id,
            ),
            trans_ts: current_trans_ts(),
            card_expr_dt: Some(source.card_expr_dt),
            acq_inst_ctry_cd: auth.country.clone(),
            point_of_service_data: source.point_of_service_data,
            msg_rsn_cd: auth.message_reason_code.clone(),
            mer_ctgy_cd: auth.merchant_category_code.clone(),
            card_acceptor_identification: CardAcceptorIdentification {
                mer_id: auth.merchant_id.clone(),
            },
            trans_curr_cd: item.request.currency.iso_4217().to_string(),
            card_id: source.card_id,
            secure_authentication_safe_key: source.secure_authentication_safe_key,
        })
    }
}

impl TryFrom<&RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>>
    for AmexCreditAuthRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
    ) -> Result<Self, Self::Error> {
        let auth = AmexAuthType::try_from(&item.connector_config)?;
        // PAN/expiry come from the Authorize metadata (refund flow carries no card).
        let meta = read_meta(item.request.refund_connector_metadata.clone())?;

        Ok(Self {
            msg_typ_id: "1100",
            card_nbr: meta.card_number,
            trans_proc_cd: "200000",
            trans_amt: item.request.refund_money.amount().get_amount_as_i64(),
            mer_sys_trace_aud_nbr: make_stan(
                &item.resource_common_data.connector_request_reference_id,
            ),
            trans_ts: current_trans_ts(),
            card_expr_dt: Some(meta.card_expiry),
            acq_inst_ctry_cd: auth.country.clone(),
            point_of_service_data: PointOfServiceData::ecommerce(),
            msg_rsn_cd: auth.message_reason_code.clone(),
            mer_ctgy_cd: auth.merchant_category_code.clone(),
            card_acceptor_identification: CardAcceptorIdentification {
                mer_id: auth.merchant_id.clone(),
            },
            trans_curr_cd: item.request.currency.iso_4217().to_string(),
            card_id: None,
            // The one-time wallet cryptogram cannot be reused for a credit.
            secure_authentication_safe_key: None,
        })
    }
}

// =============================================================================
// REQUEST: 1220 (Capture / adjustment)
// =============================================================================

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct AmexAdjustmentRequest {
    pub msg_typ_id: &'static str,
    pub card_nbr: Secret<String>,
    pub trans_proc_cd: &'static str,
    pub trans_amt: i64,
    pub mer_sys_trace_aud_nbr: String,
    pub trans_ts: String,
    pub acq_inst_ctry_cd: String,
    pub point_of_service_data: PointOfServiceData,
    pub func_cd: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub msg_rsn_cd: Option<String>,
    pub mer_ctgy_cd: String,
    pub orig_trans_amt: String,
    pub trans_id: String,
    pub card_acceptor_identification: CardAcceptorIdentification,
    pub trans_curr_cd: String,
    pub original_data_elements: OriginalDataElements,
}

impl TryFrom<&RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>>
    for AmexAdjustmentRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: &RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
    ) -> Result<Self, Self::Error> {
        let auth = AmexAuthType::try_from(&item.connector_config)?;
        let meta = read_meta(item.request.connector_feature_data.clone())?;
        let trans_id = item
            .request
            .connector_transaction_id
            .get_connector_transaction_id()
            .change_context(errors::IntegrationError::MissingConnectorTransactionID {
                context: errors::IntegrationErrorContext::default(),
            })?;

        Ok(Self {
            msg_typ_id: "1220",
            card_nbr: meta.card_number,
            trans_proc_cd: "220000",
            trans_amt: item.request.capture_money.amount().get_amount_as_i64(),
            mer_sys_trace_aud_nbr: make_stan(
                &item.resource_common_data.connector_request_reference_id,
            ),
            trans_ts: current_trans_ts(),
            acq_inst_ctry_cd: auth.country.clone(),
            point_of_service_data: PointOfServiceData::ecommerce(),
            func_cd: "202",
            msg_rsn_cd: auth.message_reason_code.clone(),
            mer_ctgy_cd: auth.merchant_category_code.clone(),
            orig_trans_amt: orig_trans_amt(meta.amount),
            trans_id,
            card_acceptor_identification: CardAcceptorIdentification {
                mer_id: auth.merchant_id.clone(),
            },
            trans_curr_cd: item.request.currency.iso_4217().to_string(),
            original_data_elements: OriginalDataElements {
                msg_typ_id: "1100",
                mer_sys_trace_aud_nbr: meta.stan,
                trans_ts: meta.trans_ts,
                acq_inst_id_cd: auth.acquirer_institution_id.clone(),
            },
        })
    }
}

// =============================================================================
// REQUEST: 1420 (Void / reversal)
// =============================================================================

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct AmexReversalRequest {
    pub msg_typ_id: &'static str,
    pub card_nbr: Secret<String>,
    pub trans_proc_cd: &'static str,
    pub trans_amt: i64,
    pub mer_sys_trace_aud_nbr: String,
    pub trans_ts: String,
    pub acq_inst_ctry_cd: String,
    pub point_of_service_data: PointOfServiceData,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub msg_rsn_cd: Option<String>,
    pub mer_ctgy_cd: String,
    pub trans_id: String,
    pub card_acceptor_identification: CardAcceptorIdentification,
    pub trans_curr_cd: String,
    pub original_data_elements: OriginalDataElements,
}

impl TryFrom<&RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>>
    for AmexReversalRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
    ) -> Result<Self, Self::Error> {
        let auth = AmexAuthType::try_from(&item.connector_config)?;
        let meta = read_meta(item.request.metadata.clone())?;

        Ok(Self {
            msg_typ_id: "1420",
            card_nbr: meta.card_number,
            // 024000 = merchant-initiated reversal.
            trans_proc_cd: "024000",
            trans_amt: meta.amount,
            mer_sys_trace_aud_nbr: make_stan(
                &item.resource_common_data.connector_request_reference_id,
            ),
            trans_ts: current_trans_ts(),
            acq_inst_ctry_cd: meta.acq_inst_ctry_cd.clone(),
            point_of_service_data: PointOfServiceData::ecommerce(),
            msg_rsn_cd: auth.message_reason_code.clone(),
            mer_ctgy_cd: auth.merchant_category_code.clone(),
            trans_id: item.request.connector_transaction_id.clone(),
            card_acceptor_identification: CardAcceptorIdentification {
                mer_id: auth.merchant_id.clone(),
            },
            trans_curr_cd: meta.currency.clone(),
            original_data_elements: OriginalDataElements {
                msg_typ_id: "1100",
                mer_sys_trace_aud_nbr: meta.stan,
                trans_ts: meta.trans_ts,
                acq_inst_id_cd: auth.acquirer_institution_id.clone(),
            },
        })
    }
}

// =============================================================================
// RESPONSE (1110 / 1230 / 1430)
// =============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AmexAdditionalResponseData {
    #[serde(default)]
    pub addr_cfm_resp_cd: Option<String>,
    #[serde(default, rename = "CIDVldRespCd")]
    pub cid_vld_resp_cd: Option<String>,
}

/// Parsed `<CardTransaction>` response; the same shape covers `1110`/`1230`/`1430`.
/// `CardNbr` is deliberately not modelled so the echoed PAN is never logged.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AmexCardTransactionResponse {
    pub msg_typ_id: String,
    pub trans_act_cd: String,
    #[serde(default)]
    pub trans_id: Option<String>,
    #[serde(default)]
    pub trans_aprv_cd: Option<String>,
    #[serde(default)]
    pub trans_proc_cd: Option<String>,
    #[serde(default)]
    pub trans_amt: Option<i64>,
    #[serde(default)]
    pub mer_sys_trace_aud_nbr: Option<String>,
    #[serde(default)]
    pub trans_ts: Option<String>,
    #[serde(default)]
    pub trans_curr_cd: Option<String>,
    #[serde(default)]
    pub additional_response_data: Option<AmexAdditionalResponseData>,
}

impl AmexCardTransactionResponse {
    fn connector_transaction_id(&self, fallback: &str) -> String {
        self.trans_id
            .clone()
            .filter(|id| !id.is_empty())
            .unwrap_or_else(|| fallback.to_string())
    }

    fn to_error(&self, http_code: u16, status: Option<FlowStatus>) -> ErrorResponse {
        ErrorResponse {
            code: self.trans_act_cd.clone(),
            message: action_code_message(&self.trans_act_cd).to_string(),
            reason: Some(action_code_message(&self.trans_act_cd).to_string()),
            status_code: http_code,
            attempt_status: status,
            connector_transaction_id: self.trans_id.clone(),
            ..Default::default()
        }
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<AmexCardTransactionResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<AmexCardTransactionResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let approved = is_auth_approved(&item.response.trans_act_cd);
        // Auto-capture intent is reported Charged, manual as Authorized.
        let status = if approved {
            match item.router_data.request.capture_method {
                Some(CaptureMethod::Automatic)
                | Some(CaptureMethod::SequentialAutomatic)
                | None => AttemptStatus::Charged,
                _ => AttemptStatus::Authorized,
            }
        } else {
            AttemptStatus::Failure
        };

        let response = if approved {
            let fallback = item
                .router_data
                .resource_common_data
                .connector_request_reference_id
                .clone();
            let connector_metadata = build_amex_meta(&item)?;
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(
                    item.response.connector_transaction_id(&fallback),
                ),
                redirection_data: None,
                connector_metadata: Some(connector_metadata),
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: item.response.trans_id.clone(),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            })
        } else {
            Err(item
                .response
                .to_error(item.http_code, Some(FlowStatus::Payment(status))))
        };

        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

impl TryFrom<ResponseRouterData<AmexCardTransactionResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<AmexCardTransactionResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let accepted = is_adjust_accepted(&item.response.trans_act_cd);
        let status = if accepted {
            AttemptStatus::Charged
        } else {
            AttemptStatus::Failure
        };
        let response = build_payment_sync_response(&item, status, accepted);
        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

impl TryFrom<ResponseRouterData<AmexCardTransactionResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<AmexCardTransactionResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let accepted = is_reversal_accepted(&item.response.trans_act_cd);
        let status = if accepted {
            AttemptStatus::Voided
        } else {
            AttemptStatus::VoidFailed
        };
        let response = build_payment_sync_response(&item, status, accepted);
        Ok(Self {
            response,
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

impl TryFrom<ResponseRouterData<AmexCardTransactionResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<AmexCardTransactionResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let approved = is_auth_approved(&item.response.trans_act_cd);
        let refund_status = if approved {
            RefundStatus::Success
        } else {
            RefundStatus::Failure
        };
        let fallback = item.router_data.request.refund_id.clone();

        let response = if approved {
            Ok(RefundsResponseData {
                connector_refund_id: item.response.connector_transaction_id(&fallback),
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            })
        } else {
            Err(item
                .response
                .to_error(item.http_code, Some(FlowStatus::Refund(refund_status))))
        };

        Ok(Self {
            response,
            resource_common_data: RefundFlowData {
                status: refund_status,
                ..item.router_data.resource_common_data
            },
            ..item.router_data
        })
    }
}

// =============================================================================
// HELPERS
// =============================================================================

/// Card/token fields needed by Amex, from a card or a decrypted wallet.
struct AmexPaymentSource {
    card_nbr: Secret<String>,
    card_expr_dt: Secret<String>,
    card_id: Option<Secret<String>>,
    point_of_service_data: PointOfServiceData,
    secure_authentication_safe_key: Option<SecureAuthenticationSafeKey>,
}

/// Extract the Amex payment fields from a card or a decrypted Apple/Google Pay
/// wallet. Only decrypted wallets are supported (the gateway needs the token PAN
/// and cryptogram in the clear).
fn extract_payment_source<T: PaymentMethodDataTypes>(
    pmd: &PaymentMethodData<T>,
) -> Result<AmexPaymentSource, error_stack::Report<errors::IntegrationError>> {
    match pmd {
        PaymentMethodData::Card(card) => {
            let cvc = card.card_cvc.peek().to_string();
            Ok(AmexPaymentSource {
                card_nbr: Secret::new(card.card_number.peek().to_string()),
                card_expr_dt: card_expiry_yymm(card),
                card_id: (!cvc.is_empty()).then(|| Secret::new(cvc)),
                point_of_service_data: PointOfServiceData::ecommerce(),
                secure_authentication_safe_key: None,
            })
        }
        PaymentMethodData::Wallet(WalletData::ApplePay(apple)) => {
            let decrypted = apple
                .payment_data
                .get_decrypted_apple_pay_payment_data_optional()
                .ok_or_else(|| wallet_not_decrypted("Apple Pay"))?;
            let year = decrypted
                .get_two_digit_expiry_year()
                .change_context(invalid_wallet("Apple Pay", "expiry year"))?;
            let (block_a, block_b) =
                split_token_cryptogram(decrypted.payment_data.online_payment_cryptogram.peek());
            Ok(AmexPaymentSource {
                card_nbr: Secret::new(decrypted.application_primary_account_number.get_card_no()),
                card_expr_dt: yymm_from_parts(year.peek(), decrypted.get_expiry_month().peek()),
                card_id: None,
                point_of_service_data: PointOfServiceData::digital_wallet(),
                secure_authentication_safe_key: Some(payment_token_safe_key(block_a, block_b)),
            })
        }
        PaymentMethodData::Wallet(WalletData::GooglePay(google)) => {
            let decrypted = match &google.tokenization_data {
                GpayTokenizationData::Decrypted(data) => data,
                GpayTokenizationData::Encrypted(_) => {
                    return Err(wallet_not_decrypted("Google Pay"))
                }
            };
            let cryptogram = decrypted
                .cryptogram
                .as_ref()
                .ok_or_else(|| invalid_wallet("Google Pay", "cryptogram"))?;
            let year = decrypted
                .get_two_digit_expiry_year()
                .change_context(invalid_wallet("Google Pay", "expiry year"))?;
            let month = decrypted
                .get_expiry_month()
                .change_context(invalid_wallet("Google Pay", "expiry month"))?;
            let (block_a, block_b) = split_token_cryptogram(cryptogram.peek());
            Ok(AmexPaymentSource {
                card_nbr: Secret::new(decrypted.application_primary_account_number.get_card_no()),
                card_expr_dt: yymm_from_parts(year.peek(), month.peek()),
                card_id: None,
                point_of_service_data: PointOfServiceData::digital_wallet(),
                secure_authentication_safe_key: Some(payment_token_safe_key(block_a, block_b)),
            })
        }
        _ => Err(error_stack::report!(
            errors::IntegrationError::NotImplemented(
                "Amex GCAG supports card, Apple Pay and Google Pay payments only".to_string(),
                errors::IntegrationErrorContext::default(),
            )
        )),
    }
}

fn wallet_not_decrypted(wallet: &str) -> error_stack::Report<errors::IntegrationError> {
    error_stack::report!(errors::IntegrationError::NotImplemented(
        format!("Amex GCAG requires a decrypted {wallet} token (Hyperswitch/merchant decryption)"),
        errors::IntegrationErrorContext::default(),
    ))
}

fn invalid_wallet(wallet: &'static str, field: &str) -> errors::IntegrationError {
    errors::IntegrationError::MissingRequiredField {
        field_name: "wallet payment data",
        context: errors::IntegrationErrorContext {
            additional_context: Some(format!("Amex GCAG {wallet}: missing/invalid {field}")),
            ..Default::default()
        },
    }
}

fn payment_token_safe_key(block_a: String, block_b: Option<String>) -> SecureAuthenticationSafeKey {
    SecureAuthenticationSafeKey {
        scnd_id_cd: "TKN",
        elec_comrce_ind: "20",
        token_data_block_a: Secret::new(block_a),
        token_data_block_b: block_b.map(Secret::new),
    }
}

/// Split the wallet cryptogram into `TokenDataBlockA` (bytes 1-20) and
/// `TokenDataBlockB` (bytes 21-80). Amex expects a hex value, so a base64
/// cryptogram is decoded and upper-hex encoded (verbatim if not base64). The
/// exact encoding/split is a certification open item (`TransActCd=280` on error).
fn split_token_cryptogram(cryptogram: &str) -> (String, Option<String>) {
    use base64::Engine;
    let hex_value = common_utils::consts::BASE64_ENGINE
        .decode(cryptogram)
        .map(hex::encode_upper)
        .unwrap_or_else(|_| cryptogram.to_string());
    let block_a: String = hex_value.chars().take(20).collect();
    let block_b: String = hex_value.chars().skip(20).take(60).collect();
    (block_a, (!block_b.is_empty()).then_some(block_b))
}

/// `CardExprDt` in `YYMM` (confirm `YYMM` vs `MMYY` at certification).
fn card_expiry_yymm<T: PaymentMethodDataTypes>(card: &Card<T>) -> Secret<String> {
    yymm_from_parts(
        card.card_exp_year.peek().trim(),
        card.card_exp_month.peek().trim(),
    )
}

fn yymm_from_parts(year: &str, month: &str) -> Secret<String> {
    let year2 = if year.len() == 4 { &year[2..] } else { year };
    Secret::new(format!("{year2:0>2}{month:0>2}"))
}

/// `MerSysTraceAudNbr` (STAN): 6 chars, derived from the per-attempt reference id
/// so it is stable between the request and response builders.
fn make_stan(reference: &str) -> String {
    let sanitized: String = reference
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let tail: String = sanitized
        .chars()
        .rev()
        .take(6)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{tail:0>6}")
}

/// `TransTs` in local `YYMMDDhhmmss`.
fn current_trans_ts() -> String {
    let now = common_utils::date_time::now();
    format!(
        "{:02}{:02}{:02}{:02}{:02}{:02}",
        now.year() % 100,
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second(),
    )
}

/// `OrigTransAmt` — 24-byte composite; positions 1-12 carry the amount.
fn orig_trans_amt(amount: i64) -> String {
    format!("{amount:012}{:012}", 0)
}

fn read_meta(
    meta: Option<Secret<serde_json::Value>>,
) -> Result<AmexMeta, error_stack::Report<errors::IntegrationError>> {
    crate::utils::to_connector_meta(meta.map(|secret| secret.expose())).change_context(
        errors::IntegrationError::InvalidConnectorConfig {
            config: "amex: missing connector_metadata from the original authorization",
            context: errors::IntegrationErrorContext::default(),
        },
    )
}

fn build_amex_meta<T: PaymentMethodDataTypes>(
    item: &ResponseRouterData<
        AmexCardTransactionResponse,
        RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
    >,
) -> Result<serde_json::Value, error_stack::Report<errors::ConnectorError>> {
    let source = extract_payment_source(&item.router_data.request.payment_method_data)
        .change_context(errors::ConnectorError::response_handling_failed(
            item.http_code,
        ))?;
    let auth = AmexAuthType::try_from(&item.router_data.connector_config).change_context(
        errors::ConnectorError::response_handling_failed(item.http_code),
    )?;

    // Prefer the echoed-back values from the 1110; fall back if Amex omitted them.
    let stan = item
        .response
        .mer_sys_trace_aud_nbr
        .clone()
        .unwrap_or_else(|| {
            make_stan(
                &item
                    .router_data
                    .resource_common_data
                    .connector_request_reference_id,
            )
        });
    let trans_ts = item.response.trans_ts.clone().unwrap_or_default();
    let amount = item
        .response
        .trans_amt
        .unwrap_or_else(|| item.router_data.request.money.amount().get_amount_as_i64());

    let meta = AmexMeta {
        card_number: source.card_nbr,
        card_expiry: source.card_expr_dt,
        stan,
        trans_ts,
        amount,
        currency: item.router_data.request.currency.iso_4217().to_string(),
        acq_inst_ctry_cd: auth.country,
    };

    serde_json::to_value(meta).change_context(errors::ConnectorError::response_handling_failed(
        item.http_code,
    ))
}

fn build_payment_sync_response<F, Req>(
    item: &ResponseRouterData<
        AmexCardTransactionResponse,
        RouterDataV2<F, PaymentFlowData, Req, PaymentsResponseData>,
    >,
    status: AttemptStatus,
    accepted: bool,
) -> Result<PaymentsResponseData, ErrorResponse> {
    let fallback = item
        .router_data
        .resource_common_data
        .connector_request_reference_id
        .clone();
    if accepted {
        Ok(PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(
                item.response.connector_transaction_id(&fallback),
            ),
            redirection_data: None,
            connector_metadata: None,
            mandate_reference: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: item.response.trans_id.clone(),
            incremental_authorization_allowed: None,
            splits: None,
            status_code: item.http_code,
            payment_account_reference: None,
        })
    } else {
        Err(item
            .response
            .to_error(item.http_code, Some(FlowStatus::Payment(status))))
    }
}

// `TransActCd` (ISO bit 39) approved sets: auth 000/001/002/900, adjust 900, reversal 400.
fn is_auth_approved(code: &str) -> bool {
    matches!(code, "000" | "001" | "002" | "900")
}

fn is_adjust_accepted(code: &str) -> bool {
    code == "900"
}

fn is_reversal_accepted(code: &str) -> bool {
    code == "400"
}

pub(crate) fn action_code_message(code: &str) -> &'static str {
    match code {
        "000" => "Approved",
        "001" => "Approve with ID",
        "002" => "Partial approval",
        "100" => "Deny",
        "101" => "Expired card / invalid expiry",
        "106" => "Exceeded PIN attempts",
        "109" => "Invalid merchant",
        "110" => "Invalid amount",
        "111" => "Invalid account",
        "115" => "Requested function not supported / not certified",
        "116" => "Not sufficient funds",
        "117" => "Invalid PIN",
        "119" => "Cardmember not enrolled / not permitted",
        "121" => "Limit exceeded",
        "122" => "Invalid card security code (CID/CVV mismatch)",
        "125" => "Invalid effective date",
        "130" => "Additional customer identification required",
        "181" => "Format error",
        "183" => "Invalid currency code",
        "187" => "Deny — new card issued",
        "189" => "Deny — cancelled / closed merchant",
        "190" => "National ID mismatch",
        "193" => "Invalid country code",
        "194" => "Invalid region code",
        "200" => "Deny — pick up card",
        "280" => "E-commerce cryptogram failure",
        "400" => "Reversal accepted",
        "800" => "Network management accepted",
        "900" => "Advice accepted",
        "909" => "System malfunction (crypto error)",
        "912" => "Issuer not available",
        "941" => "Payment network control restriction",
        "977" => "Invalid payment plan",
        "978" => "Invalid payment times",
        _ => "Declined",
    }
}

#[cfg(test)]
mod tests {
    use common_utils::ext_traits::XmlExt;

    use super::*;

    fn sample_auth_request() -> AmexCreditAuthRequest {
        AmexCreditAuthRequest {
            msg_typ_id: "1100",
            card_nbr: Secret::new("374245005741003".to_string()),
            trans_proc_cd: "004000",
            trans_amt: 500,
            mer_sys_trace_aud_nbr: "ABC123".to_string(),
            trans_ts: "260107133000".to_string(),
            card_expr_dt: Some(Secret::new("2812".to_string())),
            acq_inst_ctry_cd: "840".to_string(),
            point_of_service_data: PointOfServiceData::ecommerce(),
            msg_rsn_cd: None,
            mer_ctgy_cd: "5999".to_string(),
            card_acceptor_identification: CardAcceptorIdentification {
                mer_id: "1234567890".to_string(),
            },
            trans_curr_cd: "840".to_string(),
            card_id: Some(Secret::new("1234".to_string())),
            secure_authentication_safe_key: None,
        }
    }

    #[test]
    fn auth_request_serializes_to_gcag_xml() {
        let xml = crate::utils::serialize_to_xml_string_with_root(
            "CardTransaction",
            &sample_auth_request(),
        )
        .expect("serialize");

        assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
        assert!(xml.contains("<CardTransaction>"));
        assert!(xml.contains("</CardTransaction>"));
        assert!(xml.contains("<MsgTypId>1100</MsgTypId>"));
        assert!(xml.contains("<CardNbr>374245005741003</CardNbr>"));
        assert!(xml.contains("<TransProcCd>004000</TransProcCd>"));
        assert!(xml.contains("<TransAmt>500</TransAmt>"));
        assert!(xml.contains("<MerSysTraceAudNbr>ABC123</MerSysTraceAudNbr>"));
        assert!(xml.contains("<CardExprDt>2812</CardExprDt>"));
        assert!(xml.contains("<AcqInstCtryCd>840</AcqInstCtryCd>"));
        assert!(xml.contains("<MerCtgyCd>5999</MerCtgyCd>"));
        assert!(xml.contains("<TransCurrCd>840</TransCurrCd>"));
        assert!(xml.contains("<CardId>1234</CardId>"));
        assert!(xml.contains(
            "<CardAcceptorIdentification><MerId>1234567890</MerId></CardAcceptorIdentification>"
        ));
        assert!(xml.contains("<PointOfServiceData>"));
        // Acronym tags keep their exact Amex casing (not PascalCase).
        assert!(xml.contains("<CMAuthnCpblCd>1</CMAuthnCpblCd>"));
        assert!(xml.contains("<CMPresentCd>5</CMPresentCd>"));
        assert!(xml.contains("<PINCptrCpblCd>0</PINCptrCpblCd>"));
        // Absent optional elements are omitted.
        assert!(!xml.contains("MsgRsnCd"));
    }

    #[test]
    fn credit_request_uses_return_processing_code() {
        let mut req = sample_auth_request();
        req.trans_proc_cd = "200000";
        let xml = crate::utils::serialize_to_xml_string_with_root("CardTransaction", &req)
            .expect("serialize");
        assert!(xml.contains("<TransProcCd>200000</TransProcCd>"));
    }

    /// Live ATS response from the spec (§3.5.1): a real `1110` declined with `181`.
    #[test]
    fn parses_live_ats_response() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?><CardTransaction><MsgTypId>1110</MsgTypId><CardNbr>374245005741003</CardNbr><TransProcCd>004000</TransProcCd><TransAmt>500</TransAmt><MerSysTraceAudNbr>ABC123</MerSysTraceAudNbr><TransTs>260107133000</TransTs><TransId>000004673254230</TransId><CardAcceptorIdentification><MerId>1234567890</MerId></CardAcceptorIdentification><TransCurrCd>840</TransCurrCd><TransActCd>181</TransActCd></CardTransaction>"#;

        let resp: AmexCardTransactionResponse = xml.parse_xml().expect("parse");
        assert_eq!(resp.msg_typ_id, "1110");
        assert_eq!(resp.trans_act_cd, "181");
        assert_eq!(resp.trans_id.as_deref(), Some("000004673254230"));
        assert_eq!(resp.trans_amt, Some(500));
        assert_eq!(resp.mer_sys_trace_aud_nbr.as_deref(), Some("ABC123"));
        assert_eq!(resp.trans_ts.as_deref(), Some("260107133000"));
        assert!(!is_auth_approved(&resp.trans_act_cd));
        assert_eq!(action_code_message(&resp.trans_act_cd), "Format error");
    }

    #[test]
    fn parses_approved_response() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?><CardTransaction><MsgTypId>1110</MsgTypId><TransId>000004673254231</TransId><TransAprvCd>123456</TransAprvCd><TransActCd>000</TransActCd></CardTransaction>"#;
        let resp: AmexCardTransactionResponse = xml.parse_xml().expect("parse");
        assert!(is_auth_approved(&resp.trans_act_cd));
        assert_eq!(resp.trans_aprv_cd.as_deref(), Some("123456"));
    }

    #[test]
    fn action_code_classification() {
        assert!(is_auth_approved("000"));
        assert!(is_auth_approved("002"));
        assert!(!is_auth_approved("100"));
        assert!(is_adjust_accepted("900"));
        assert!(!is_adjust_accepted("000"));
        assert!(is_reversal_accepted("400"));
        assert!(!is_reversal_accepted("900"));
    }

    #[test]
    fn orig_trans_amt_is_24_byte_composite() {
        assert_eq!(orig_trans_amt(500), "000000000500000000000000");
        assert_eq!(orig_trans_amt(500).len(), 24);
    }

    #[test]
    fn stan_is_six_chars() {
        assert_eq!(make_stan("ref_payment_ABC123"), "ABC123");
        assert_eq!(make_stan("x").len(), 6);
        assert_eq!(make_stan(""), "000000");
    }

    #[test]
    fn yymm_from_parts_formats() {
        assert_eq!(yymm_from_parts("2028", "12").expose(), "2812");
        assert_eq!(yymm_from_parts("28", "9").expose(), "2809");
        assert_eq!(yymm_from_parts("2030", "01").expose(), "3001");
    }

    #[test]
    fn cryptogram_split_hex_and_blocks() {
        let (a, b) = split_token_cryptogram("qgAB"); // base64 of [0xAA,0x00,0x01]
        assert_eq!(a, "AA0001");
        assert!(b.is_none());

        let long = "A".repeat(50);
        let (a, b) = split_token_cryptogram(&long);
        assert_eq!(a.len(), 20);
        assert_eq!(b.as_deref(), Some("A".repeat(30).as_str()));
    }

    #[test]
    fn wallet_request_serializes_bit61() {
        let mut req = sample_auth_request();
        req.card_id = None;
        req.point_of_service_data = PointOfServiceData::digital_wallet();
        req.secure_authentication_safe_key = Some(payment_token_safe_key(
            "0123456789ABCDEF0123".to_string(),
            Some("4567".to_string()),
        ));
        let xml = crate::utils::serialize_to_xml_string_with_root("CardTransaction", &req)
            .expect("serialize");

        assert!(xml.contains("<CardPresentCd>Z</CardPresentCd>"));
        assert!(xml.contains("<CardDataInpModeCd>5</CardDataInpModeCd>"));
        assert!(xml.contains("<SecureAuthenticationSafeKey>"));
        assert!(xml.contains("<ScndIdCd>TKN</ScndIdCd>"));
        assert!(xml.contains("<ElecComrceInd>20</ElecComrceInd>"));
        assert!(xml.contains("<TokenDataBlockA>0123456789ABCDEF0123</TokenDataBlockA>"));
        assert!(xml.contains("<TokenDataBlockB>4567</TokenDataBlockB>"));
        assert!(!xml.contains("CardId"));
    }

    #[test]
    fn extract_google_pay_decrypted() {
        use std::str::FromStr;

        use domain_types::payment_method_data::{
            GooglePayDecryptedData, GooglePayPaymentMethodInfo, GooglePayWalletData,
        };

        let google = WalletData::GooglePay(Box::new(GooglePayWalletData {
            pm_type: "CARD".to_string(),
            description: "Amex ****1003".to_string(),
            info: GooglePayPaymentMethodInfo {
                card_network: "AMEX".to_string(),
                card_details: "1003".to_string(),
                assurance_details: None,
            },
            tokenization_data: GpayTokenizationData::Decrypted(GooglePayDecryptedData {
                card_exp_month: Secret::new("12".to_string()),
                card_exp_year: Secret::new("2028".to_string()),
                application_primary_account_number: cards::CardNumber::from_str("374245005741003")
                    .expect("valid test PAN"),
                cryptogram: Some(Secret::new("qgAB".to_string())),
                eci_indicator: Some("07".to_string()),
            }),
        }));

        let source = extract_payment_source::<domain_types::payment_method_data::DefaultPCIHolder>(
            &PaymentMethodData::Wallet(google),
        )
        .expect("extract");

        assert_eq!(source.card_nbr.peek(), "374245005741003");
        assert_eq!(source.card_expr_dt.peek(), "2812");
        assert!(source.card_id.is_none());
        let safe_key = source.secure_authentication_safe_key.expect("bit61");
        assert_eq!(safe_key.scnd_id_cd, "TKN");
        assert_eq!(safe_key.elec_comrce_ind, "20");
        assert_eq!(safe_key.token_data_block_a.peek(), "AA0001");
        assert_eq!(source.point_of_service_data.card_present_cd, "Z");
        assert_eq!(source.point_of_service_data.card_data_inp_mode_cd, "5");
    }
}
