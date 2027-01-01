use crate::{types::ResponseRouterData, utils::missing_field_err};

use common_enums::{
    AttemptStatus, AuthorizationStatus, CardNetwork, CardType, FutureUsage, MitCategory,
    RefundStatus,
};

use common_utils::{
    consts::NO_ERROR_MESSAGE,
    ext_traits::Encode,
    pii::SecretSerdeValue,
    types::{MinorUnit, Money, StringMajorUnit},
};

use domain_types::{
    connector_flow::{
        Authorize, Capture, IncrementalAuthorization, PSync, Refund, RepeatPayment, SetupMandate,
        Void, VoidPC, VoidPostRefund,
    },
    connector_types::{
        AdditionalConnectorDetails, MandateReference, MandateReferenceId,
        OriginalAuthorizationData, PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData,
        PaymentsCancelPostCaptureData, PaymentsCaptureData, PaymentsIncrementalAuthorizationData,
        PaymentsResponseData, PaymentsSyncData, RefundFlowData, RefundVoidPostRefundData,
        RefundsData, RefundsResponseData, RepeatPaymentData, ResponseId, SetupMandateRequestData,
    },
    errors,
    payment_method_data::{
        ApplePayPaymentData, Card, CardDetailsForNetworkTransactionId, CardWithNoCvc,
        DecryptedWalletTokenDetailsForNetworkTransactionId, DefaultPCIHolder, GpayTokenizationData,
        NetworkTokenData, PaymentMethodData, PaymentMethodDataTypes, RawCardNumber, WalletData,
    },
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_request_types::{AuthenticationData, RefundSyncIntegrityObject},
    utils::{get_card_issuer, CardIssuer},
};

use error_stack::ResultExt;

use hyperswitch_masking::{PeekInterface, Secret};

use serde::{Deserialize, Serialize};

use crate::connectors::worldpayraft::WorldpayraftRouterData;

mod common;
mod psync;
mod refund;
mod utils;
mod void;

pub use common::*;
pub use psync::*;
pub use utils::*;
pub use void::*;

fn connector_mandate_reference(token: String) -> Box<MandateReference> {
    Box::new(MandateReference {
        connector_mandate_id: Some(token),
        payment_method_id: None,
        connector_mandate_request_reference_id: None,
        mandate_metadata: None,
    })
}

struct WorldpayraftExternalThreeDsData {
    ecommerce_data: WorldpayraftEcommerceData,
    cryptogram: Option<Secret<String>>,
}

fn build_external_three_ds_data(
    authentication_data: Option<&AuthenticationData>,
    network: Option<&CardNetwork>,
    wallet_ecommerce_indicator: Option<&str>,
) -> Result<Option<WorldpayraftExternalThreeDsData>, error_stack::Report<errors::IntegrationError>>
{
    let Some(authentication_data) =
        authentication_data.filter(|data| data.has_external_authentication())
    else {
        return Ok(None);
    };

    if !matches!(
        authentication_data.trans_status.as_ref(),
        None | Some(
            common_enums::TransactionStatus::Success | common_enums::TransactionStatus::NotVerified
        )
    ) {
        return Err(errors::IntegrationError::InvalidDataFormat {
            field_name: "authentication_data.trans_status",
            context: errors::IntegrationErrorContext {
                suggested_action: Some(
                    "Complete 3DS authentication successfully or with an attempted-authentication result before authorizing the payment.".to_string(),
                ),
                additional_context: Some(
                    "Worldpay RAFT pass-through 3DS does not authorize failed, rejected, or pending authentication results.".to_string(),
                ),
                ..Default::default()
            },
        }
        .into());
    }

    // Worldpay advises an ECI default for decrypted wallet transactions when
    // the wallet payload omits it. Card and network-token 3DS still require an
    // ECI from the external authentication result. Forward the supplied ECI
    // as-is; Mastercard adds its protocol and directory-server fields below.
    let wallet_ecommerce_indicator =
        wallet_ecommerce_indicator.filter(|indicator| !indicator.trim().is_empty());
    let ecommerce_indicator = required_ecommerce_indicator(
        authentication_data
            .eci
            .as_deref()
            .filter(|indicator| !indicator.trim().is_empty())
            .or(wallet_ecommerce_indicator),
        "authentication_data.eci",
    )?;
    let is_mastercard = matches!(
        network,
        Some(CardNetwork::Mastercard | CardNetwork::Maestro)
    );
    let (three_ds_secure_program_protocol, three_ds_secure_directory_server_transaction_id) =
        if is_mastercard {
            let version = authentication_data
                .message_version
                .as_ref()
                .map(|version| version.get_major().to_string())
                .ok_or_else(|| errors::IntegrationError::MissingRequiredField {
                    field_name: "authentication_data.version",
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(
                            "Worldpay RAFT requires the 3DS protocol major version for Mastercard transactions.".to_string(),
                        ),
                        ..Default::default()
                    },
                })?;
            let directory_server_transaction_id = authentication_data
                .ds_trans_id
                .as_deref()
                .filter(|transaction_id| !transaction_id.trim().is_empty())
                .map(str::to_owned)
                .ok_or_else(|| errors::IntegrationError::MissingRequiredField {
                    field_name: "authentication_data.ds_trans_id",
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(
                            "Worldpay RAFT requires the Directory Server Transaction ID for Mastercard pass-through 3DS.".to_string(),
                        ),
                        ..Default::default()
                    },
                })?;
            (Some(version), Some(directory_server_transaction_id))
        } else {
            (None, None)
        };

    Ok(Some(WorldpayraftExternalThreeDsData {
        ecommerce_data: WorldpayraftEcommerceData {
            ecommerce_indicator: WorldpayraftEcommerceIndicator::Cryptogram(ecommerce_indicator),
            three_ds_secure_program_protocol,
            three_ds_secure_directory_server_transaction_id,
        },
        cryptogram: authentication_data.cavv.clone(),
    }))
}

/// Outer wrapper for authorize requests.
///
/// Credit cards (manual capture): `{ "creditauth": { ... } }` → POST /credit/authorization
/// Debit cards (manual capture):  `{ "debitpreauth": { ... } }` → POST /debit/preauth
/// Credit cards (auto-capture):   `{ "creditpurchase": { ... } }` → POST /credit/purchase
/// Debit cards (auto-capture):    `{ "debitpurchase": { ... } }` → POST /debit/purchase
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum WorldpayraftAuthorizeRequest<T: PaymentMethodDataTypes> {
    Credit {
        creditauth: WorldpayraftCardAuthInner<T>,
    },
    Debit {
        debitpreauth: WorldpayraftCardAuthInner<T>,
    },
    CreditPurchase {
        creditpurchase: WorldpayraftCardAuthInner<T>,
    },
    DebitPurchase {
        debitpurchase: WorldpayraftCardAuthInner<T>,
    },
}

/// Outer wrapper for authorize responses.
#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WorldpayraftAuthorizeResponse {
    Credit {
        creditauthresponse: WorldpayraftCardAuthResponseInner,
    },
    Debit {
        debitpreauthresponse: WorldpayraftCardAuthResponseInner,
    },
    CreditPurchase {
        creditpurchaseresponse: WorldpayraftCardAuthResponseInner,
    },
    DebitPurchase {
        debitpurchaseresponse: WorldpayraftCardAuthResponseInner,
    },
}

fn required_ecommerce_indicator(
    eci: Option<&str>,
    field_name: &'static str,
) -> Result<String, error_stack::Report<errors::IntegrationError>> {
    let value = eci
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| errors::IntegrationError::MissingRequiredField {
            field_name,
            context: errors::IntegrationErrorContext {
                additional_context: Some(
                    "Worldpay RAFT requires an ECI when sending a payment cryptogram".to_string(),
                ),
                ..Default::default()
            },
        })?;

    Ok(value.to_string())
}

struct WorldpayraftAuthorizationData<'a, T: PaymentMethodDataTypes> {
    payment_method_data: &'a PaymentMethodData<T>,
    money: Money,
    auto_capture: bool,
    kind: WorldpayraftPaymentKind,
    mandate_reference: Option<&'a MandateReferenceId>,
    mit_category: Option<&'a MitCategory>,
    authentication_data: Option<&'a AuthenticationData>,
    additional_connector_details: Option<&'a AdditionalConnectorDetails>,
    enable_partial_authorization: Option<bool>,
    request_incremental_authorization: Option<bool>,
    enable_avs_check: Option<bool>,
    connector_feature_data: Option<&'a SecretSerdeValue>,
}

impl<'a, T: PaymentMethodDataTypes> From<&'a PaymentsAuthorizeData<T>>
    for WorldpayraftAuthorizationData<'a, T>
{
    fn from(request: &'a PaymentsAuthorizeData<T>) -> Self {
        Self {
            payment_method_data: &request.payment_method_data,
            money: request.money.clone(),
            auto_capture: request.is_auto_capture(),
            kind: WorldpayraftPaymentKind::for_authorize(
                request,
                request.is_stored_credential.unwrap_or(false),
            ),
            mandate_reference: request
                .mandate_id
                .as_ref()
                .and_then(|id| id.mandate_reference_id.as_ref()),
            mit_category: request.mit_category.as_ref(),
            authentication_data: request.authentication_data.as_ref(),
            additional_connector_details: request.additional_connector_details.as_ref(),
            enable_partial_authorization: request.enable_partial_authorization,
            request_incremental_authorization: request.request_incremental_authorization,
            enable_avs_check: request.enable_avs_check,
            connector_feature_data: request.connector_feature_data.as_ref(),
        }
    }
}

impl<'a, T: PaymentMethodDataTypes> TryFrom<&'a SetupMandateRequestData<T>>
    for WorldpayraftAuthorizationData<'a, T>
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(request: &'a SetupMandateRequestData<T>) -> Result<Self, Self::Error> {
        let money = request
            .money
            .clone()
            .unwrap_or_else(|| Money::zero(request.currency));
        if money.amount() != MinorUnit::zero() {
            return Err(errors::IntegrationError::InvalidDataFormat {
                field_name: "amount",
                context: errors::IntegrationErrorContext {
                    additional_context: Some("Worldpay RAFT SetupRecurring establishes initial COF with a zero-amount verification".into()),
                    suggested_action: Some("Use Authorize for an initial COF payment with a nonzero amount".into()),
                    ..Default::default()
                },
            }.into());
        }
        Ok(Self {
            payment_method_data: &request.payment_method_data,
            money,
            auto_capture: request.is_auto_capture(),
            kind: WorldpayraftPaymentKind::InitialStoredCredential,
            mandate_reference: None,
            mit_category: request.mit_category.as_ref(),
            authentication_data: request.authentication_data.as_ref(),
            additional_connector_details: request.additional_connector_details.as_ref(),
            enable_partial_authorization: request.enable_partial_authorization,
            request_incremental_authorization: Some(request.request_incremental_authorization),
            enable_avs_check: request.enable_avs_check,
            connector_feature_data: None,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayraftRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for WorldpayraftAuthorizeRequest<T>
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: WorldpayraftRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::build(
            &WorldpayraftAuthorizationData::from(&item.router_data.request),
            &item.router_data.resource_common_data,
            &item.router_data.connector_config,
            &item.connector,
        )
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    WorldpayraftAuthorizeRequest<T>
{
    fn build(
        request: &WorldpayraftAuthorizationData<'_, T>,
        flow_data: &PaymentFlowData,
        config: &ConnectorSpecificConfig,
        connector: &super::Worldpayraft<T>,
    ) -> Result<Self, error_stack::Report<errors::IntegrationError>> {
        let auth = WorldpayraftAuthType::try_from(config)?;

        let transaction_amount = connector
            .amount_converter
            .convert(&request.money)
            .change_context(errors::IntegrationError::AmountConversionFailed {
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT requires the payment amount in major currency units (e.g. USD dollars)".to_string(),
                    ),
                    ..Default::default()
                },
            })?;

        let network_token = match request.payment_method_data {
            PaymentMethodData::NetworkToken(token) => Some(token),
            PaymentMethodData::Card(_)
            | PaymentMethodData::CardWithNoCvc(_)
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
            | PaymentMethodData::WalletProxy(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
            | PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::Wallet(_)
            | PaymentMethodData::PayLater(_)
            | PaymentMethodData::BankRedirect(_)
            | PaymentMethodData::BankDebit(_)
            | PaymentMethodData::BankTransfer(_)
            | PaymentMethodData::Crypto(_)
            | PaymentMethodData::MandatePayment
            | PaymentMethodData::Reward
            | PaymentMethodData::RealTimePayment(_)
            | PaymentMethodData::Upi(_)
            | PaymentMethodData::Voucher(_)
            | PaymentMethodData::GiftCard(_)
            | PaymentMethodData::PaymentMethodToken(_)
            | PaymentMethodData::OpenBanking(_)
            | PaymentMethodData::MobilePayment(_) => None,
        };
        let wallet = match request.payment_method_data {
            PaymentMethodData::Wallet(wallet) => Some(WorldpayraftWalletData::try_from(wallet)?),
            _ => None,
        };
        let card = match (wallet.as_ref(), network_token) {
            (Some(wallet), _) => CardFields {
                pan: WorldpayraftAuthorizePan::CardNumber(wallet.card_number.clone()),
                expiration_date: wallet.expiration_date.clone(),
                network: Some(wallet.network.clone()),
                is_debit: false,
            },
            (None, Some(token)) => CardFields::try_from(token)?,
            (None, None) => CardFields::try_from(request.payment_method_data)?,
        };
        let is_debit = card.is_debit;
        let user_defined_data =
            get_worldpayraft_user_defined_data(request.additional_connector_details)?;
        let is_auto_capture = request.auto_capture;
        validate_partial_approval(request.enable_partial_authorization)?;
        let request_incremental_authorization =
            request.request_incremental_authorization == Some(true) && !is_debit;
        if request_incremental_authorization && is_auto_capture {
            return Err(errors::IntegrationError::NotSupported {
                message: "Incremental authorization requires manual capture".to_string(),
                connector: "worldpayraft",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Incremental authorization applies to an uncaptured authorization, but the request uses automatic capture".into(),
                    ),
                    suggested_action: Some(
                        "Use manual capture when requesting incremental authorization".into(),
                    ),
                    ..Default::default()
                },
            }
            .into());
        }
        let mandate = request.mandate_reference;
        let network_reference = WorldpayraftNetworkReference::try_from(mandate)?;
        let network_transaction_id = network_reference.network_transaction_id;
        let kind = request.kind;
        let network_token_cryptogram = match (network_token, kind) {
            (Some(_), WorldpayraftPaymentKind::Mit) => {
                if !matches!(mandate, Some(MandateReferenceId::NetworkTokenWithNTI(_))) {
                    return Err(missing_field_err(
                        "mandate_reference.network_token_with_nti",
                    )());
                }
                if network_transaction_id.is_none_or(|id| id.trim().is_empty()) {
                    return Err(missing_field_err(
                        "mandate_reference.network_transaction_id",
                    )());
                }
                None
            }
            (Some(token), _) => Some(
                token
                    .token_cryptogram
                    .as_ref()
                    .filter(|cryptogram| !cryptogram.peek().trim().is_empty())
                    .ok_or_else(missing_field_err(
                        "payment_method_data.network_token.token_cryptogram",
                    ))?
                    .clone(),
            ),
            (None, _) => None,
        };
        if matches!(mandate, Some(MandateReferenceId::NetworkTokenWithNTI(_)))
            && network_token.is_none()
        {
            return Err(missing_field_err("payment_method_data.network_token")());
        }
        if wallet.is_some()
            && !matches!(
                kind,
                WorldpayraftPaymentKind::OneOff | WorldpayraftPaymentKind::InitialStoredCredential
            )
        {
            return Err(errors::IntegrationError::NotSupported {
                message:
                    "This stored-credential Apple Pay or Google Pay flow is not supported"
                        .to_string(),
                connector: "worldpayraft",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT supports Apple Pay and Google Pay for one-off payments and initial COF setup; subsequent MITs must use the decrypted DPAN and expiry without a cryptogram"
                            .to_string(),
                    ),
                    suggested_action: Some(
                        "For MITs, send DecryptedWalletTokenDetailsForNetworkTransactionId with the original network transaction ID".to_string(),
                    ),
                    ..Default::default()
                },
            }
            .into());
        }
        let card_verification_data = match request.payment_method_data {
            PaymentMethodData::Card(card)
                if kind != WorldpayraftPaymentKind::Mit && (!is_debit || is_auto_capture) =>
            {
                Some(WorldpayraftCardVerificationData {
                    cvv_indicator: WorldpayraftCvvIndicator::Provided,
                    cvv2_cvc2: card.card_cvc.clone(),
                })
            }
            _ => None,
        };
        let network = card.network;
        let mut pos = if let Some(wallet) = &wallet {
            if kind == WorldpayraftPaymentKind::InitialStoredCredential {
                WorldpayraftPosData::for_initial_wallet_cof(
                    wallet,
                    request.money.amount(),
                    request.mit_category,
                    kind,
                )
            } else {
                WorldpayraftPosData::for_wallet(wallet)
            }
        } else if is_debit {
            WorldpayraftPosData::for_debit(is_auto_capture)
        } else {
            validate_stored_card_network(
                network.as_ref(),
                request.mit_category,
                network_transaction_id,
            )?;
            WorldpayraftPosData::for_credit(
                request.money.amount(),
                network.as_ref(),
                request.mit_category,
                kind,
                request_incremental_authorization,
                network_token.is_some(),
            )
        };
        if request_incremental_authorization && wallet.is_some() {
            pos.proc_flags
                .get_or_insert_with(WorldpayraftProcFlags::default)
                .estimated_auth = Some(WorldpayraftFlag::Yes);
        }
        if let Some(token) = network_token.filter(|_| kind != WorldpayraftPaymentKind::Mit) {
            pos.ecommerce_data = Some(WorldpayraftEcommerceData {
                ecommerce_indicator: WorldpayraftEcommerceIndicator::Cryptogram(
                    required_ecommerce_indicator(
                        token.eci.as_deref(),
                        "payment_method_data.network_token.eci",
                    )?,
                ),
                three_ds_secure_program_protocol: None,
                three_ds_secure_directory_server_transaction_id: None,
            });
        }
        let external_three_ds = build_external_three_ds_data(
            request.authentication_data,
            network.as_ref(),
            wallet
                .as_ref()
                .map(|wallet| wallet.ecommerce_indicator.as_str()),
        )?;
        let card_payment_with_three_ds_auth_type = flow_data.is_three_ds()
            && matches!(
                request.payment_method_data,
                PaymentMethodData::Card(_)
                    | PaymentMethodData::CardWithNoCvc(_)
                    | PaymentMethodData::NetworkToken(_)
            );
        if card_payment_with_three_ds_auth_type && external_three_ds.is_none() {
            return Err(errors::IntegrationError::MissingRequiredField {
                field_name: "authentication_data",
                context: errors::IntegrationErrorContext {
                    suggested_action: Some(
                        "Pass the completed external 3DS authentication data with the authorization request.".to_string(),
                    ),
                    additional_context: Some(
                        "Worldpay RAFT does not run a native 3DS authentication flow; the final authorization must include the external 3DS result.".to_string(),
                    ),
                    ..Default::default()
                },
            }
            .into());
        }
        if let Some(external_three_ds) = &external_three_ds {
            // Both /credit/authorization and /credit/purchase use this shared
            // request body, so this POS and 3DS data applies to manual and
            // automatic capture authorization requests alike.
            pos.terminal_data.entry_mode = WorldpayraftEntryMode::Ecommerce;
            pos.terminal_data.pos_condition_code = WorldpayraftPosConditionCode::Ecommerce;
            pos.ecommerce_data = Some(external_three_ds.ecommerce_data.clone());
        }
        let brand_specific_data = if !is_debit && kind == WorldpayraftPaymentKind::Mit {
            WorldpayraftBrandSpecificData::for_mit(
                network.as_ref(),
                network_transaction_id.map(str::to_owned),
                request.mit_category,
            )
        } else {
            WorldpayraftBrandSpecificData::default()
        };
        let reference_trace_numbers = mastercard_cof_trace_numbers(
            network.as_ref(),
            kind == WorldpayraftPaymentKind::Mit,
            network_reference.transaction_link_id,
        )?;

        let requires_avs = request.enable_avs_check == Some(true)
            || (wallet.is_some() && network == Some(CardNetwork::Visa));
        // Subsequent COF authorizations omit CVV, but still carry AVS when requested.
        let address_verification_data = if !is_debit && (requires_avs || wallet.is_some()) {
            let billing = flow_data
                .get_optional_billing()
                .and_then(|billing| billing.address.as_ref());
            let zip = billing
                .and_then(|billing| billing.zip.clone())
                .filter(|zip| !zip.peek().trim().is_empty());
            let address_line = billing
                .and_then(|billing| billing.line1.clone())
                .filter(|line| !line.peek().trim().is_empty());
            if requires_avs && (zip.is_none() || address_line.is_none()) {
                return Err(errors::IntegrationError::MissingRequiredField {
                        field_name: "billing.address.zip and billing.address.line1",
                        context: errors::IntegrationErrorContext {
                            additional_context: Some(
                                "Worldpay RAFT requires a billing postal code and address line 1 for Visa wallets or when enable_avs_check is true".to_string(),
                            ),
                            ..Default::default()
                        },
                    }
                    .into());
            }
            (zip.is_some() && address_line.is_some()).then_some(
                WorldpayraftAddressVerificationData {
                    avs_zip_code: zip,
                    avs_address: address_line,
                },
            )
        } else {
            None
        };

        let payment_id = flow_data.connector_request_reference_id.as_str();
        let inner = WorldpayraftCardAuthInner {
            misc_amounts_balances: WorldpayraftAmounts { transaction_amount },
            account_codes_and_data: (!is_debit).then_some(WorldpayraftCreditAccountData {
                from_account_selected: WorldpayraftAccountType::CreditCard,
            }),
            card_info: WorldpayraftCardInfo {
                pan: Some(card.pan),
                expiration_date: Some(card.expiration_date),
            },
            encryption_token_data: None,
            card_verification_data,
            address_verification_data,
            terminal_data: pos.terminal_data,
            ecommerce_data: {
                // RAFT wallet and network-token requests use their own
                // payment-method cryptograms. Keep this precedence local to
                // the Worldpay transformer; other connectors may choose differently.
                let cryptogram = wallet
                    .as_ref()
                    .map(|wallet| wallet.cryptogram.clone())
                    .or(network_token_cryptogram)
                    .or_else(|| {
                        external_three_ds
                            .as_ref()
                            .and_then(|three_ds| three_ds.cryptogram.clone())
                    });
                (pos.ecommerce_data.is_some() || cryptogram.is_some()).then_some(
                    WorldpayraftAuthorizeEcommerceData {
                        ecommerce_data: pos.ecommerce_data,
                        cryptogram,
                    },
                )
            },
            proc_flags_indicators: pos.proc_flags,
            reference_trace_numbers,
            user_defined_data,
            brand_specific_data,
            world_pay_merchant_id: auth.merchant_id,
            api_transaction_id: truncate_api_transaction_id(payment_id),
            local_date_time: get_local_datetime(),
            stp_data: auth.stp_data,
        };

        match (is_debit, is_auto_capture) {
            (true, true) => Ok(Self::DebitPurchase {
                debitpurchase: inner,
            }),
            (true, false) => Ok(Self::Debit {
                debitpreauth: inner,
            }),
            (false, true) => Ok(Self::CreditPurchase {
                creditpurchase: inner,
            }),
            (false, false) => Ok(Self::Credit { creditauth: inner }),
        }
    }
}

// =============================================================================
// TryFrom: WorldpayraftAuthorizeResponse → RouterDataV2
// =============================================================================

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<WorldpayraftAuthorizeResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<WorldpayraftAuthorizeResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let (status, response) = item.response.payment_response(
            &WorldpayraftAuthorizationData::from(&item.router_data.request),
            item.http_code,
        )?;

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

impl WorldpayraftAuthorizeResponse {
    fn payment_response<T: PaymentMethodDataTypes>(
        &self,
        request: &WorldpayraftAuthorizationData<'_, T>,
        http_code: u16,
    ) -> Result<
        (AttemptStatus, Result<PaymentsResponseData, ErrorResponse>),
        error_stack::Report<errors::ConnectorError>,
    > {
        let (is_debit, inner) = match self {
            Self::Credit { creditauthresponse } => (false, creditauthresponse),
            Self::Debit {
                debitpreauthresponse,
            } => (true, debitpreauthresponse),
            Self::CreditPurchase {
                creditpurchaseresponse,
            } => (false, creditpurchaseresponse),
            Self::DebitPurchase {
                debitpurchaseresponse,
            } => (true, debitpurchaseresponse),
        };

        let status = payment_status(
            inner.return_code.as_str(),
            inner.response_code.as_str(),
            request.auto_capture,
        );

        let connector_transaction_id = inner
            .reference_trace_numbers
            .as_ref()
            .and_then(WorldpayraftResponseTraceNumbers::connector_transaction_id);

        let metadata = WorldpayraftConnectorMetadata::from_authorize_response(
            request,
            &inner.brand_specific_data,
            inner.reference_trace_numbers.as_ref(),
        );
        let connector_metadata = serde_json::to_value(&metadata)
            .change_context(errors::ConnectorError::response_handling_failed(http_code))?;
        let mandate_reference = inner
            .encryption_token_data
            .as_ref()
            .and_then(|data| data.tokenized_pan.clone())
            .map(connector_mandate_reference);
        let response = match WorldpayraftErrorResponse::from(inner).error_response_if_failed(
            http_code,
            Some(FlowStatus::Payment(status)),
            connector_transaction_id.clone(),
        ) {
            Some(error) => Err(error),
            None => Ok(PaymentsResponseData::TransactionResponse {
                resource_id: connector_transaction_id
                    .map(ResponseId::ConnectorTransactionId)
                    .unwrap_or(ResponseId::NoResponseId),
                redirection_data: None,
                mandate_reference,
                connector_metadata: Some(connector_metadata),
                network_txn_id: inner.brand_specific_data.network_transaction_id(),
                network_txn_link_id: inner
                    .reference_trace_numbers
                    .as_ref()
                    .and_then(|trace| trace.transaction_link_id.clone()),
                connector_response_reference_id: inner.api_transaction_id.clone(),
                incremental_authorization_allowed: request
                    .request_incremental_authorization
                    .filter(|requested| *requested)
                    .map(|_| !is_debit && status == AttemptStatus::Authorized),
                splits: None,
                status_code: http_code,
                payment_account_reference: None,
            }),
        };

        Ok((status, response))
    }
}

/// Inner fields shared by creditcompletion and debitcompletion requests.
#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftCompletionInner {
    pub misc_amounts_balances: WorldpayraftCompletionAmounts,
    #[serde(skip_serializing_if = "Option::is_none")]
    account_codes_and_data: Option<WorldpayraftCreditAccountData>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_info: Option<WorldpayraftCardInfo<DefaultPCIHolder>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal_data: Option<WorldpayraftTerminalData>,
    #[serde(rename = "E-commerceData", skip_serializing_if = "Option::is_none")]
    pub ecommerce_data: Option<WorldpayraftEcommerceData>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proc_flags_indicators: Option<WorldpayraftCompletionProcFlags>,
    #[serde(flatten)]
    pub brand_specific_data: WorldpayraftBrandSpecificData,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authorization_type: Option<WorldpayraftAuthorizationType>,
    pub reference_trace_numbers: WorldpayraftCaptureTraceNumbers,
    #[serde(rename = "WorldPayMerchantID")]
    pub world_pay_merchant_id: Secret<String>,
    #[serde(rename = "APITransactionID")]
    pub api_transaction_id: String,
    pub local_date_time: String,
    #[serde(rename = "STPData")]
    pub stp_data: WorldpayraftStpData,
}

/// Outer wrapper for capture requests.
///
/// Credit: `{ "creditcompletion": { ... } }` → POST /credit/completion
/// Debit:  `{ "debitcompletion": { ... } }` → POST /debit/completion
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum WorldpayraftCaptureRequest {
    Credit {
        creditcompletion: WorldpayraftCompletionInner,
    },
    Debit {
        debitcompletion: WorldpayraftCompletionInner,
    },
}

/// Outer wrapper for capture responses.
#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WorldpayraftCaptureResponse {
    Credit {
        creditcompletionresponse: WorldpayraftCompletionResponseInner,
    },
    Debit {
        debitcompletionresponse: WorldpayraftCompletionResponseInner,
    },
}

// =============================================================================
// TryFrom: RouterDataV2 → WorldpayraftCaptureRequest
// =============================================================================

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayraftRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    > for WorldpayraftCaptureRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: WorldpayraftRouterData<
            RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        let auth = WorldpayraftAuthType::try_from(&router_data.connector_config)?;

        let transaction_amount = item
            .connector
            .amount_converter
            .convert(&router_data.request.capture_money)
            .change_context(errors::IntegrationError::AmountConversionFailed {
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT requires the capture amount in major currency units"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })?;

        let metadata = WorldpayraftConnectorMetadata::try_from(
            router_data.request.connector_feature_data.as_ref(),
        )?;
        let is_debit = metadata.transaction_type()?.is_debit();
        let trace = metadata.trace_numbers()?;
        let (auth_num, retrieval_ref, sys_trace) = (
            &trace.authorization_number,
            &trace.retrieval_ref_number,
            &trace.system_trace_number,
        );
        let card = router_data
            .request
            .payment_method_data
            .as_ref()
            .map(card_fields_for_followup)
            .transpose()?;
        let card_info = card.map(|card| WorldpayraftCardInfo {
            pan: Some(card.pan),
            expiration_date: Some(card.expiration_date),
        });
        let preauthorized_amount = if is_debit {
            None
        } else {
            let original_amount = initial_authorized_amount(
                router_data.request.original_authorization_data.as_ref(),
                metadata.original_authorized_amount.as_ref(),
            );
            original_amount
                .or(router_data.resource_common_data.authorized_money.as_ref())
                .or(router_data.resource_common_data.money.as_ref())
                .map(|original_amount| {
                    item.connector
                        .amount_converter
                        .convert(original_amount)
                        .change_context(errors::IntegrationError::AmountConversionFailed {
                            context: errors::IntegrationErrorContext {
                                additional_context: Some(
                                    "Worldpay RAFT credit completion requires the original authorized amount in major currency units for MiscAmountsBalances.PreauthorizedAmount".to_string(),
                                ),
                                ..Default::default()
                            },
                        })
                })
                .transpose()?
        };
        // Older authorizations may not include the original authorized amount.
        let has_original_amount = preauthorized_amount.is_some();
        let api_transaction_id = truncate_api_transaction_id(
            &router_data
                .resource_common_data
                .connector_request_reference_id,
        );
        let local_date_time = get_local_datetime();

        let proc_flags_indicators = if is_debit {
            None
        } else {
            metadata
                .proc_flags_indicators
                .or_else(|| has_original_amount.then(WorldpayraftProcFlags::default))
                .map(|flags| flags.into_completion(has_original_amount))
        };
        // Credit completion reuses brand identifiers returned for its authorization.
        let brand_specific_data = if is_debit {
            WorldpayraftBrandSpecificData::default()
        } else {
            metadata.brand_specific_data.unwrap_or_default()
        };
        let inner = WorldpayraftCompletionInner {
            misc_amounts_balances: WorldpayraftCompletionAmounts {
                transaction_amount,
                preauthorized_amount,
            },
            account_codes_and_data: (!is_debit).then_some(WorldpayraftCreditAccountData {
                from_account_selected: WorldpayraftAccountType::CreditCard,
            }),
            card_info,
            terminal_data: metadata.terminal_data,
            ecommerce_data: metadata.ecommerce_data,
            proc_flags_indicators,
            brand_specific_data,
            authorization_type: has_original_amount
                .then_some(WorldpayraftAuthorizationType::ForcePost),
            reference_trace_numbers: WorldpayraftCaptureTraceNumbers {
                authorization_number: auth_num.to_string(),
                retrieval_ref_number: retrieval_ref.to_string(),
                // Credit completion rejects SystemTraceNumber in the request body.
                system_trace_number: is_debit.then(|| sys_trace.to_string()),
                transaction_link_id: (!is_debit)
                    .then(|| {
                        original_transaction_link_id(
                            router_data.request.original_authorization_data.as_ref(),
                            metadata.transaction_link_id,
                        )
                    })
                    .flatten(),
            },
            world_pay_merchant_id: auth.merchant_id,
            api_transaction_id,
            local_date_time,
            stp_data: auth.stp_data,
        };

        if is_debit {
            Ok(Self::Debit {
                debitcompletion: inner,
            })
        } else {
            Ok(Self::Credit {
                creditcompletion: inner,
            })
        }
    }
}

// =============================================================================
// TryFrom: WorldpayraftCaptureResponse → RouterDataV2
// =============================================================================

impl TryFrom<ResponseRouterData<WorldpayraftCaptureResponse, Self>>
    for RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<WorldpayraftCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let inner = match &item.response {
            WorldpayraftCaptureResponse::Credit {
                creditcompletionresponse,
            } => creditcompletionresponse,
            WorldpayraftCaptureResponse::Debit {
                debitcompletionresponse,
            } => debitcompletionresponse,
        };

        let status = payment_status(
            inner.return_code.as_str(),
            inner.response_code.as_str(),
            true,
        );

        // Preserve the original payment RAFTTransactionID across completion.
        // Follow-up trace fields remain in connector metadata.
        let connector_transaction_id = match &item.router_data.request.connector_transaction_id {
            ResponseId::ConnectorTransactionId(txn_id) if !txn_id.trim().is_empty() => {
                Some(txn_id.clone())
            }
            _ => None,
        };
        let mut metadata = WorldpayraftConnectorMetadata::try_from(
            item.router_data.request.connector_feature_data.as_ref(),
        )
        .change_context(errors::ConnectorError::response_handling_failed(
            item.http_code,
        ))?;
        if !matches!(&item.response, WorldpayraftCaptureResponse::Debit { .. }) {
            metadata.transaction_link_id = original_transaction_link_id(
                item.router_data
                    .request
                    .original_authorization_data
                    .as_ref(),
                metadata.transaction_link_id,
            );
        }
        // Serialize the non-sensitive schema instead of echoing legacy metadata.
        let connector_metadata = item
            .router_data
            .request
            .connector_feature_data
            .as_ref()
            .map(|_| serde_json::to_value(&metadata))
            .transpose()
            .change_context(errors::ConnectorError::response_handling_failed(
                item.http_code,
            ))?;

        let response = match WorldpayraftErrorResponse::from(inner).error_response_if_failed(
            item.http_code,
            Some(FlowStatus::Payment(status)),
            connector_transaction_id.clone(),
        ) {
            Some(error) => Err(error),
            None => Ok(PaymentsResponseData::TransactionResponse {
                resource_id: connector_transaction_id
                    .map(ResponseId::ConnectorTransactionId)
                    .unwrap_or(ResponseId::NoResponseId),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata,
                network_txn_id: None,
                network_txn_link_id: metadata.transaction_link_id.clone(),
                connector_response_reference_id: inner.api_transaction_id.clone(),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            }),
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

// =============================================================================
// TryFrom: RouterDataV2 → WorldpayraftRefundRequest for refund reversal
// =============================================================================

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayraftRouterData<
            RouterDataV2<
                VoidPostRefund,
                RefundFlowData,
                RefundVoidPostRefundData,
                RefundsResponseData,
            >,
            T,
        >,
    > for WorldpayraftRefundRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: WorldpayraftRouterData<
            RouterDataV2<
                VoidPostRefund,
                RefundFlowData,
                RefundVoidPostRefundData,
                RefundsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        let auth = WorldpayraftAuthType::try_from(&router_data.connector_config)?;

        let refund_money = request.refund_money.as_ref().ok_or_else(|| {
            errors::IntegrationError::MissingRequiredField {
                field_name: "refund_amount",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT refund reversal requires the original refund amount for MiscAmountsBalances.TransactionAmount".to_string(),
                    ),
                    ..Default::default()
                },
            }
        })?;
        let transaction_amount = item
            .connector
            .amount_converter
            .convert(refund_money)
            .change_context(errors::IntegrationError::AmountConversionFailed {
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT refund reversal requires the refund amount in major currency units".to_string(),
                    ),
                    ..Default::default()
                },
            })?;

        let payment_method = request.payment_method_data.as_ref().ok_or_else(|| {
            errors::IntegrationError::MissingRequiredField {
                field_name: "payment_method",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT refund reversal requires the original card or decrypted wallet payment data; do not store it in connector metadata".to_string(),
                    ),
                    ..Default::default()
                },
            }
        })?;
        let card_details = card_fields_for_followup(payment_method)?;
        let metadata =
            WorldpayraftConnectorMetadata::try_from(request.connector_feature_data.as_ref())?;
        let transaction_type = metadata.transaction_type()?;
        if transaction_type.is_debit() {
            return Err(errors::IntegrationError::NotSupported {
                message: "Worldpay RAFT refund reversal is currently supported for credit transactions only".to_string(),
                connector: "worldpayraft",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "The original connector metadata identifies a debit transaction, but the RAFT refund reversal flow uses POST /credit/refund with ToAccountSelected=CC; debit refund reversals require a separately verified debit/refund contract".to_string(),
                    ),
                    ..Default::default()
                },
            }
            .into());
        }

        let (terminal_data, ecommerce_data) = match payment_method {
            PaymentMethodData::Wallet(wallet) => {
                let wallet_details = WorldpayraftWalletData::try_from(wallet)?;
                let pos = WorldpayraftPosData::for_wallet(&wallet_details);
                (
                    pos.terminal_data,
                    Some(WorldpayraftAuthorizeEcommerceData {
                        ecommerce_data: pos.ecommerce_data,
                        // The RAFT test suite includes the wallet cryptogram on refund reversal.
                        cryptogram: Some(wallet_details.cryptogram),
                    }),
                )
            }
            _ => (
                WorldpayraftTerminalData {
                    entry_mode: WorldpayraftEntryMode::Keyed,
                    pos_condition_code: WorldpayraftPosConditionCode::Ecommerce,
                    terminal_entry_cap: WorldpayraftTerminalEntryCapability::Unspecified,
                    pos_environment: None,
                },
                Some(WorldpayraftAuthorizeEcommerceData {
                    ecommerce_data: Some(WorldpayraftEcommerceData {
                        ecommerce_indicator: WorldpayraftEcommerceIndicator::NonThreeDs,
                        three_ds_secure_program_protocol: None,
                        three_ds_secure_directory_server_transaction_id: None,
                    }),
                    cryptogram: None,
                }),
            ),
        };

        let api_transaction_id = request.connector_refund_id.as_str();
        let refund_authorization_number = request
            .refund_connector_metadata
            .as_ref()
            .and_then(|metadata| metadata.peek().get("authorization_number"))
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned)
            .ok_or_else(missing_field_err("refund_metadata.authorization_number"))?;

        let inner = WorldpayraftRefundInner {
            misc_amounts_balances: WorldpayraftAmounts { transaction_amount },
            account_codes_and_data: Some(WorldpayraftRefundAccountData {
                to_account_selected: WorldpayraftAccountType::CreditCard,
            }),
            card_info: WorldpayraftCardInfo {
                pan: Some(card_details.pan),
                expiration_date: Some(card_details.expiration_date),
            },
            terminal_data: Some(terminal_data),
            ecommerce_data,
            proc_flags_indicators: None,
            reference_trace_numbers: Some(WorldpayraftRefundTraceNumbers {
                authorization_number: Some(refund_authorization_number),
                retrieval_ref_number: None,
                system_trace_number: None,
            }),
            authorization_type: Some(WorldpayraftAuthorizationType::Reversal),
            world_pay_merchant_id: auth.merchant_id,
            api_transaction_id: api_transaction_id.to_string(),
            local_date_time: get_local_datetime(),
            stp_data: auth.stp_data,
        };

        Ok(Self::Credit {
            creditrefund: inner,
        })
    }
}

impl TryFrom<ResponseRouterData<WorldpayraftRefundResponse, Self>>
    for RouterDataV2<VoidPostRefund, RefundFlowData, RefundVoidPostRefundData, RefundsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<WorldpayraftRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let inner = match &item.response {
            WorldpayraftRefundResponse::Credit {
                creditrefundresponse,
            } => creditrefundresponse,
            WorldpayraftRefundResponse::Debit {
                debitrefundresponse,
            } => debitrefundresponse,
        };
        let refund_status = if inner.return_code == RETURN_CODE_SUCCESS
            && inner.response_code == RESPONSE_CODE_SUCCESS
        {
            RefundStatus::Success
        } else {
            RefundStatus::Failure
        };
        let connector_refund_id = inner
            .api_transaction_id
            .as_ref()
            .filter(|id| !id.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| item.router_data.request.connector_refund_id.clone());

        let response = match WorldpayraftErrorResponse::from(inner).error_response_if_failed(
            item.http_code,
            Some(FlowStatus::Refund(refund_status)),
            None,
        ) {
            Some(mut error) => {
                error.message = format!("Worldpay RAFT refund reversal failed: {}", error.message);
                Err(error)
            }
            None => Ok(RefundsResponseData {
                connector_refund_id: connector_refund_id.clone(),
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
        };

        Ok(Self {
            resource_common_data: RefundFlowData {
                // VoidPostRefund returns the underlying refund state separately
                // in RefundsResponseData and state_metadata.
                status: RefundStatus::Success,
                ..item.router_data.resource_common_data.clone()
            },
            response,
            request: RefundVoidPostRefundData {
                integrity_object: Some(RefundSyncIntegrityObject {
                    connector_transaction_id: String::new(),
                    connector_refund_id,
                }),
                ..item.router_data.request.clone()
            },
            ..item.router_data
        })
    }
}

pub type WorldpayraftSetupMandateRequest<T> = WorldpayraftAuthorizeRequest<T>;
pub type WorldpayraftSetupMandateResponse = WorldpayraftAuthorizeResponse;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayraftRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for WorldpayraftSetupMandateRequest<T>
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: WorldpayraftRouterData<
            RouterDataV2<
                SetupMandate,
                PaymentFlowData,
                SetupMandateRequestData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::build(
            &WorldpayraftAuthorizationData::try_from(&item.router_data.request)?,
            &item.router_data.resource_common_data,
            &item.router_data.connector_config,
            &item.connector,
        )
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<WorldpayraftSetupMandateResponse, Self>>
    for RouterDataV2<
        SetupMandate,
        PaymentFlowData,
        SetupMandateRequestData<T>,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<WorldpayraftSetupMandateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let request = WorldpayraftAuthorizationData::try_from(&item.router_data.request)
            .change_context(errors::ConnectorError::response_handling_failed(
                item.http_code,
            ))?;
        let (status, response) = item.response.payment_response(&request, item.http_code)?;
        // A successful zero-amount verification completes mandate setup.
        let status = match status {
            AttemptStatus::Authorized => AttemptStatus::Charged,
            status => status,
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

// =============================================================================
// REPEAT PAYMENT REQUEST
// =============================================================================
// Stored credentials use authorization for manual capture and purchase for auto capture.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum WorldpayraftRepeatPaymentRequest<T: PaymentMethodDataTypes> {
    Credit {
        creditauth: WorldpayraftCardAuthInner<T>,
    },
    CreditPurchase {
        creditpurchase: WorldpayraftCardAuthInner<T>,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WorldpayraftRepeatPaymentResponse {
    Credit {
        creditauthresponse: WorldpayraftCardAuthResponseInner,
    },
    CreditPurchase {
        creditpurchaseresponse: WorldpayraftCardAuthResponseInner,
    },
}

// =============================================================================
// TryFrom: RouterDataV2 → WorldpayraftRepeatPaymentRequest
// =============================================================================

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayraftRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for WorldpayraftRepeatPaymentRequest<T>
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: WorldpayraftRouterData<
            RouterDataV2<
                RepeatPayment,
                PaymentFlowData,
                RepeatPaymentData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        let auth = WorldpayraftAuthType::try_from(&router_data.connector_config)?;

        let transaction_amount = item
            .connector
            .amount_converter
            .convert(&router_data.request.money)
            .change_context(errors::IntegrationError::AmountConversionFailed {
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT requires the repeat payment amount in major currency units"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })?;

        let request = &router_data.request;
        validate_partial_approval(request.enable_partial_authorization)?;
        let user_defined_data =
            get_worldpayraft_user_defined_data(request.additional_connector_details.as_ref())?;
        let reference = WorldpayraftNetworkReference::try_from(Some(&request.mandate_reference))?;
        let network_transaction_id = reference.network_transaction_id;
        let transaction_link_id = reference.transaction_link_id;
        // MITs use the credential and its expiry, without a CIT CVV or cryptogram.
        let is_network_token = matches!(
            &request.payment_method_data,
            PaymentMethodData::NetworkToken(_)
        );
        let is_decrypted_wallet_token = matches!(
            &request.payment_method_data,
            PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
        );
        if is_network_token
            != matches!(
                &request.mandate_reference,
                MandateReferenceId::NetworkTokenWithNTI(_)
            )
        {
            return Err(errors::IntegrationError::InvalidDataFormat {
                field_name: "mandate_reference",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "NetworkToken payment methods require NetworkTokenWithNTI, and NetworkTokenWithNTI requires a NetworkToken payment method".to_string(),
                    ),
                    ..Default::default()
                },
            }
            .into());
        }
        if is_decrypted_wallet_token
            && !matches!(
                &request.mandate_reference,
                MandateReferenceId::NetworkMandateId(_)
            )
        {
            return Err(errors::IntegrationError::InvalidDataFormat {
                field_name: "mandate_reference",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Decrypted Apple Pay and Google Pay network tokens require a network mandate reference with the original network transaction ID".to_string(),
                    ),
                    suggested_action: Some(
                        "Provide the network_transaction_id from the original CIT or zero-authorization transaction".to_string(),
                    ),
                    ..Default::default()
                },
            }
            .into());
        }
        let card = match &request.payment_method_data {
            PaymentMethodData::Card(_)
            | PaymentMethodData::CardWithNoCvc(_)
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_) => {
                Some(CardFields::try_from(&request.payment_method_data)?)
            }
            PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(token) => {
                Some(CardFields::try_from(token)?)
            }
            PaymentMethodData::NetworkToken(token) => Some(CardFields::try_from(token)?),
            _ => None,
        };
        let wallet_card = match &request.payment_method_data {
            PaymentMethodData::Wallet(wallet) => Some(wallet_card_fields_for_followup(wallet)?),
            _ => None,
        };
        let network = card
            .as_ref()
            .and_then(|card| card.network.clone())
            .or_else(|| {
                wallet_card
                    .as_ref()
                    .and_then(|wallet_card| wallet_card.network.clone())
            });
        let (card_info, encryption_token_data) = match &request.mandate_reference {
            MandateReferenceId::ConnectorMandateId(reference) => {
                let token = reference.get_connector_mandate_id().ok_or_else(|| {
                    errors::IntegrationError::MissingRequiredField {
                        field_name: "connector_mandate_id",
                        context: errors::IntegrationErrorContext {
                            additional_context: Some(
                                "Worldpay token charges require a TokenizedPAN connector mandate ID".to_string(),
                            ),
                            ..Default::default()
                        },
                    }
                })?;
                let expiration_date = card
                    .as_ref()
                    .map(|card| card.expiration_date.clone())
                    .or_else(|| {
                        wallet_card
                            .as_ref()
                            .map(|wallet_card| wallet_card.expiration_date.clone())
                    });
                (
                    WorldpayraftCardInfo {
                        pan: None,
                        expiration_date,
                    },
                    Some(WorldpayraftStoredTokenData {
                        tokenized_pan: Secret::new(token),
                    }),
                )
            }
            MandateReferenceId::NetworkMandateId(_) => {
                let card = card.ok_or_else(|| errors::IntegrationError::MissingRequiredField {
                    field_name: "payment_method_data.card",
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(
                            "Network-reference MITs require the card PAN and expiry".to_string(),
                        ),
                        ..Default::default()
                    },
                })?;
                (
                    WorldpayraftCardInfo {
                        pan: Some(card.pan),
                        expiration_date: Some(card.expiration_date),
                    },
                    None,
                )
            }
            MandateReferenceId::NetworkTokenWithNTI(_) => {
                let token =
                    card.ok_or_else(missing_field_err("payment_method_data.network_token"))?;
                (
                    WorldpayraftCardInfo {
                        pan: Some(token.pan),
                        expiration_date: Some(token.expiration_date),
                    },
                    None,
                )
            }
        };
        if (is_network_token || is_decrypted_wallet_token)
            && network_transaction_id.is_none_or(|id| id.trim().is_empty())
        {
            return Err(missing_field_err(
                "mandate_reference.network_transaction_id",
            )());
        }
        validate_stored_card_network(
            network.as_ref(),
            request.mit_category.as_ref(),
            network_transaction_id,
        )?;
        let pos = WorldpayraftPosData::for_credit(
            request.money.amount(),
            network.as_ref(),
            request.mit_category.as_ref(),
            WorldpayraftPaymentKind::Mit,
            false,
            false,
        );
        let reference_trace_numbers =
            mastercard_cof_trace_numbers(network.as_ref(), true, transaction_link_id)?;
        let billing = router_data
            .resource_common_data
            .get_optional_billing()
            .and_then(|billing| billing.address.as_ref());
        let address_verification_data = billing.and_then(|billing| {
            let avs_zip_code = billing
                .zip
                .clone()
                .filter(|zip| !zip.peek().trim().is_empty());
            let avs_address = billing
                .line1
                .clone()
                .filter(|line| !line.peek().trim().is_empty());
            (avs_zip_code.is_some() || avs_address.is_some()).then_some(
                WorldpayraftAddressVerificationData {
                    avs_zip_code,
                    avs_address,
                },
            )
        });
        let inner = WorldpayraftCardAuthInner {
            misc_amounts_balances: WorldpayraftAmounts { transaction_amount },
            account_codes_and_data: Some(WorldpayraftCreditAccountData {
                from_account_selected: WorldpayraftAccountType::CreditCard,
            }),
            card_info,
            encryption_token_data,
            card_verification_data: None,
            address_verification_data,
            terminal_data: pos.terminal_data,
            ecommerce_data: pos.ecommerce_data.map(|ecommerce_data| {
                WorldpayraftAuthorizeEcommerceData {
                    ecommerce_data: Some(ecommerce_data),
                    cryptogram: None,
                }
            }),
            proc_flags_indicators: pos.proc_flags,
            reference_trace_numbers,
            user_defined_data,
            brand_specific_data: WorldpayraftBrandSpecificData::for_mit(
                network.as_ref(),
                network_transaction_id.map(str::to_owned),
                request.mit_category.as_ref(),
            ),
            world_pay_merchant_id: auth.merchant_id,
            api_transaction_id: truncate_api_transaction_id(
                &router_data
                    .resource_common_data
                    .connector_request_reference_id,
            ),
            local_date_time: get_local_datetime(),
            stp_data: auth.stp_data,
        };
        if router_data.request.is_auto_capture() {
            Ok(Self::CreditPurchase {
                creditpurchase: inner,
            })
        } else {
            Ok(Self::Credit { creditauth: inner })
        }
    }
}

// =============================================================================
// TryFrom: WorldpayraftRepeatPaymentResponse → RouterDataV2
// =============================================================================

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<WorldpayraftRepeatPaymentResponse, Self>>
    for RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<WorldpayraftRepeatPaymentResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = match &item.response {
            WorldpayraftRepeatPaymentResponse::Credit { creditauthresponse } => creditauthresponse,
            WorldpayraftRepeatPaymentResponse::CreditPurchase {
                creditpurchaseresponse,
            } => creditpurchaseresponse,
        };

        let status = payment_status(
            response.return_code.as_str(),
            response.response_code.as_str(),
            item.router_data.request.is_auto_capture(),
        );

        let connector_transaction_id = response
            .reference_trace_numbers
            .as_ref()
            .and_then(WorldpayraftResponseTraceNumbers::connector_transaction_id);

        let metadata = WorldpayraftConnectorMetadata::from_repeat_payment_response(
            &item.router_data.request,
            &response.brand_specific_data,
            response.reference_trace_numbers.as_ref(),
        );
        let connector_metadata = metadata.encode_to_value().change_context(
            errors::ConnectorError::response_handling_failed(item.http_code),
        )?;
        let response = match WorldpayraftErrorResponse::from(response).error_response_if_failed(
            item.http_code,
            Some(FlowStatus::Payment(status)),
            connector_transaction_id.clone(),
        ) {
            Some(error) => Err(error),
            None => Ok(PaymentsResponseData::TransactionResponse {
                resource_id: connector_transaction_id
                    .map(ResponseId::ConnectorTransactionId)
                    .unwrap_or(ResponseId::NoResponseId),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: Some(connector_metadata),
                network_txn_id: response.brand_specific_data.network_transaction_id(),
                network_txn_link_id: response
                    .reference_trace_numbers
                    .as_ref()
                    .and_then(|trace| trace.transaction_link_id.clone()),
                connector_response_reference_id: response.api_transaction_id.clone(),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            }),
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

// =============================================================================
// POST-CAPTURE REVERSAL
// =============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftVoidPCTraceNumbers {
    #[serde(skip_serializing_if = "Option::is_none")]
    authorization_number: Option<String>,
    #[serde(rename = "TransactionLinkID", skip_serializing_if = "Option::is_none")]
    transaction_link_id: Option<String>,
}

/// Completion reversals use schema 0601; purchase reversals use schema 0301.
/// Only completion reversals include the prior authorization amount and trace.
#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftVoidPCInner {
    misc_amounts_balances: WorldpayraftCompletionAmounts,
    account_codes_and_data: WorldpayraftCreditAccountData,
    card_info: WorldpayraftCardInfo<DefaultPCIHolder>,
    terminal_data: WorldpayraftTerminalData,
    #[serde(rename = "E-commerceData")]
    ecommerce_data: WorldpayraftEcommerceData,
    #[serde(skip_serializing_if = "Option::is_none")]
    proc_flags_indicators: Option<WorldpayraftCompletionProcFlags>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reference_trace_numbers: Option<WorldpayraftVoidPCTraceNumbers>,
    authorization_type: WorldpayraftAuthorizationType,
    #[serde(rename = "WorldPayMerchantID")]
    world_pay_merchant_id: Secret<String>,
    #[serde(rename = "APITransactionID")]
    api_transaction_id: String,
    local_date_time: String,
    #[serde(rename = "STPData")]
    stp_data: WorldpayraftStpData,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum WorldpayraftVoidPCRequest {
    Completion {
        creditcompletion: WorldpayraftVoidPCInner,
    },
    Purchase {
        creditpurchase: WorldpayraftVoidPCInner,
    },
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayraftRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for WorldpayraftVoidPCRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: WorldpayraftRouterData<
            RouterDataV2<
                VoidPC,
                PaymentFlowData,
                PaymentsCancelPostCaptureData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        let auth = WorldpayraftAuthType::try_from(&router_data.connector_config)?;
        let is_completion = match request.capture_method {
            Some(common_enums::CaptureMethod::Manual) => true,
            Some(
                common_enums::CaptureMethod::Automatic
                | common_enums::CaptureMethod::SequentialAutomatic,
            ) => false,
            None => return Err(missing_field_err("capture_method")()),
            Some(capture_method) => {
                return Err(errors::IntegrationError::CaptureMethodNotSupported {
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(format!(
                            "Worldpay RAFT cannot build a post-capture reversal for capture method {capture_method:?}; use the original payment's MANUAL, AUTOMATIC, or SEQUENTIAL_AUTOMATIC capture method"
                        )),
                        ..Default::default()
                    },
                }
                .into())
            }
        };
        let metadata = WorldpayraftConnectorMetadata::try_from(
            router_data
                .resource_common_data
                .connector_feature_data
                .as_ref(),
        )?;
        let transaction_type = metadata.transaction_type()?;
        let payment_method = request
            .payment_method_data
            .as_ref()
            .ok_or_else(missing_field_err("payment_method"))?;
        let card = card_fields_for_followup(payment_method)?;
        if transaction_type.is_debit() || card.is_debit {
            return Err(errors::IntegrationError::NotSupported {
                message: "Post-capture reversal is supported only for credit transactions"
                    .to_string(),
                connector: "worldpayraft",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "The connector metadata or supplied card identifies a debit payment; credit/completion and credit/purchase reversals cannot reverse debit transactions".to_string(),
                    ),
                    ..Default::default()
                },
            }
            .into());
        }
        let amount = request
            .money
            .as_ref()
            .ok_or_else(missing_field_err("amount"))?;
        let transaction_amount = item
            .connector
            .amount_converter
            .convert(amount)
            .change_context(errors::IntegrationError::AmountConversionFailed {
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT post-capture reversal requires the captured amount in major currency units for MiscAmountsBalances.TransactionAmount".to_string(),
                    ),
                    ..Default::default()
                },
            })?;
        // RAFT matches this reversal to the original transaction. A new reverse ID
        // must never replace the APITransactionID from that transaction.
        let api_transaction_id = truncate_api_transaction_id(
            &item
                .router_data
                .resource_common_data
                .connector_request_reference_id,
        );
        let authorization_number = if is_completion {
            metadata.trace_numbers()?.authorization_number
        } else {
            String::new()
        };
        let terminal_data = metadata
            .terminal_data
            .ok_or_else(missing_field_err("connector_feature_data.terminal_data"))?;
        let ecommerce_data = metadata
            .ecommerce_data
            .ok_or_else(missing_field_err("connector_feature_data.ecommerce_data"))?;

        let transaction_link_id = original_transaction_link_id(
            request.original_authorization_data.as_ref(),
            metadata.transaction_link_id,
        );
        let mut inner = WorldpayraftVoidPCInner {
            misc_amounts_balances: WorldpayraftCompletionAmounts {
                transaction_amount,
                preauthorized_amount: None,
            },
            account_codes_and_data: WorldpayraftCreditAccountData {
                from_account_selected: WorldpayraftAccountType::CreditCard,
            },
            card_info: WorldpayraftCardInfo {
                pan: Some(card.pan),
                expiration_date: Some(card.expiration_date),
            },
            terminal_data,
            ecommerce_data,
            proc_flags_indicators: None,
            reference_trace_numbers: None,
            authorization_type: WorldpayraftAuthorizationType::Reversal,
            world_pay_merchant_id: auth.merchant_id,
            api_transaction_id,
            local_date_time: get_local_datetime(),
            stp_data: auth.stp_data,
        };
        if !is_completion {
            inner.reference_trace_numbers =
                transaction_link_id.map(|link_id| WorldpayraftVoidPCTraceNumbers {
                    authorization_number: None,
                    transaction_link_id: Some(link_id),
                });
            return Ok(Self::Purchase {
                creditpurchase: inner,
            });
        }

        if authorization_number.trim().is_empty() {
            return Err(missing_field_err(
                "connector_feature_data.reference_trace_numbers.authorization_number",
            )());
        }
        let original_amount = initial_authorized_amount(
            request.original_authorization_data.as_ref(),
            metadata.original_authorized_amount.as_ref(),
        )
        .ok_or_else(missing_field_err(
            "original_authorization_data.initial_authorized_amount",
        ))?;
        if original_amount.currency() != amount.currency() {
            return Err(errors::IntegrationError::InvalidDataFormat {
                field_name: "amount.currency",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(format!(
                        "Worldpay RAFT completion reversal currency {} must match the original authorized currency {}",
                        amount.currency(), original_amount.currency()
                    )),
                    ..Default::default()
                },
            }
            .into());
        }
        let preauthorized_amount = item
            .connector
            .amount_converter
            .convert(original_amount)
            .change_context(errors::IntegrationError::AmountConversionFailed {
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT completion reversal requires the original authorized amount in major currency units for MiscAmountsBalances.PreauthorizedAmount".to_string(),
                    ),
                    ..Default::default()
                },
            })?;
        inner.misc_amounts_balances.preauthorized_amount = Some(preauthorized_amount);
        inner.reference_trace_numbers = Some(WorldpayraftVoidPCTraceNumbers {
            authorization_number: Some(authorization_number.to_string()),
            transaction_link_id,
        });
        inner.proc_flags_indicators = Some(
            metadata
                .proc_flags_indicators
                .unwrap_or_default()
                .into_completion(true),
        );
        Ok(Self::Completion {
            creditcompletion: inner,
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WorldpayraftVoidPCResponse {
    Completion {
        creditcompletionresponse: WorldpayraftVoidPCResponseInner,
    },
    Purchase {
        creditpurchaseresponse: WorldpayraftVoidPCResponseInner,
    },
}

impl TryFrom<ResponseRouterData<WorldpayraftVoidPCResponse, Self>>
    for RouterDataV2<VoidPC, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<WorldpayraftVoidPCResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let inner = match item.response {
            WorldpayraftVoidPCResponse::Completion {
                creditcompletionresponse,
            } => creditcompletionresponse,
            WorldpayraftVoidPCResponse::Purchase {
                creditpurchaseresponse,
            } => creditpurchaseresponse,
        };
        let succeeded = map_payment_status(
            &inner.return_code,
            inner.response_code.as_deref().unwrap_or_default(),
        );
        let status = if succeeded {
            AttemptStatus::VoidedPostCapture
        } else {
            AttemptStatus::VoidFailed
        };
        let response = if succeeded {
            Ok(PaymentsResponseData::PostCaptureVoidResponse {
                post_capture_void_status: common_enums::PostCaptureVoidStatus::Succeeded,
                connector_reference_id: inner.api_transaction_id,
                status_code: item.http_code,
            })
        } else {
            Err(WorldpayraftErrorResponse::from(&inner)
                .error_response_if_failed(
                    item.http_code,
                    Some(FlowStatus::Payment(status)),
                    Some(item.router_data.request.connector_transaction_id.clone()),
                )
                .unwrap_or_default())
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

// =============================================================================
// INCREMENTAL AUTHORIZATION
// =============================================================================

#[derive(Debug, Serialize)]
pub struct WorldpayraftIncrementalAuthorizationRequest {
    creditauth: WorldpayraftIncrementalAuthorizationInner,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct WorldpayraftIncrementalAuthorizationInner {
    misc_amounts_balances: WorldpayraftIncrementalAuthorizationAmounts,
    account_codes_and_data: WorldpayraftCreditAccountData,
    card_info: WorldpayraftCardInfo<DefaultPCIHolder>,
    terminal_data: WorldpayraftTerminalData,
    #[serde(rename = "E-commerceData")]
    ecommerce_data: WorldpayraftEcommerceData,
    proc_flags_indicators: WorldpayraftProcFlags,
    #[serde(flatten)]
    brand_specific_data: WorldpayraftBrandSpecificData,
    #[serde(skip_serializing_if = "Option::is_none")]
    reference_trace_numbers: Option<WorldpayraftIncrementalAuthorizationTraceNumbers>,
    #[serde(rename = "WorldPayMerchantID")]
    world_pay_merchant_id: Secret<String>,
    #[serde(rename = "APITransactionID")]
    api_transaction_id: String,
    local_date_time: String,
    #[serde(rename = "STPData")]
    stp_data: WorldpayraftStpData,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct WorldpayraftIncrementalAuthorizationAmounts {
    transaction_amount: StringMajorUnit,
    cumulative_amount: StringMajorUnit,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct WorldpayraftIncrementalAuthorizationTraceNumbers {
    #[serde(rename = "TransactionLinkID")]
    transaction_link_id: String,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayraftRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
                PaymentsResponseData,
            >,
            T,
        >,
    > for WorldpayraftIncrementalAuthorizationRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: WorldpayraftRouterData<
            RouterDataV2<
                IncrementalAuthorization,
                PaymentFlowData,
                PaymentsIncrementalAuthorizationData,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        let payment_method = request
            .payment_method_data
            .as_ref()
            .ok_or_else(missing_field_err("payment_method"))?;
        let auth = WorldpayraftAuthType::try_from(&router_data.connector_config)?;
        let additional_amount = request
            .additional_money
            .as_ref()
            .ok_or_else(missing_field_err("additional_amount"))?;
        if additional_amount.currency() != request.money.currency()
            || additional_amount.amount() <= MinorUnit::zero()
            || additional_amount.amount() > request.money.amount()
        {
            return Err(errors::IntegrationError::InvalidDataFormat {
                field_name: "additional_amount",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "additional_amount must be positive, no greater than the new total amount, and in the same currency".to_string(),
                    ),
                    ..Default::default()
                },
            }.into());
        }
        let convert_amount = |amount: &Money, field_name: &str| {
            item.connector
                .amount_converter
                .convert(amount)
                .change_context(errors::IntegrationError::AmountConversionFailed {
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(format!(
                            "Worldpay RAFT {field_name} must be in major currency units"
                        )),
                        ..Default::default()
                    },
                })
        };
        // The caller supplies both values from its current authorization state.
        // The original authorized amount cannot be used to calculate later increases.
        let misc_amounts_balances = WorldpayraftIncrementalAuthorizationAmounts {
            transaction_amount: convert_amount(additional_amount, "TransactionAmount")?,
            cumulative_amount: convert_amount(&request.money, "CumulativeAmount")?,
        };

        let metadata =
            WorldpayraftConnectorMetadata::try_from(request.connector_feature_data.as_ref())?;
        if metadata.transaction_type()?.is_debit() {
            return Err(errors::IntegrationError::NotSupported {
                message: "Incremental authorization for debit cards".into(),
                connector: "worldpayraft",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "connector_feature_data.transaction_type identifies a debit transaction; incremental authorization requires an original credit authorization".into(),
                    ),
                    ..Default::default()
                },
            }
            .into());
        }
        let card = card_fields_for_followup(payment_method)?;
        if card.is_debit {
            return Err(errors::IntegrationError::NotSupported {
                message: "Incremental authorization for debit cards".to_string(),
                connector: "worldpayraft",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "payment_method_data identifies a debit card; incremental authorization is supported only for credit cards".into(),
                    ),
                    ..Default::default()
                },
            }
            .into());
        }
        let network = card.network;
        if !matches!(
            network,
            Some(
                CardNetwork::Visa
                    | CardNetwork::Mastercard
                    | CardNetwork::Maestro
                    | CardNetwork::Discover
                    | CardNetwork::AmericanExpress
            )
        ) {
            return Err(errors::IntegrationError::NotSupported {
                message: "Incremental authorization requires a Visa, Mastercard, Maestro, Discover, or American Express card".to_string(),
                connector: "worldpayraft",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "The card network could not be resolved to a supported scheme for Worldpay RAFT incremental authorization".into(),
                    ),
                    suggested_action: Some(
                        "Provide the supported card network used for the original authorization".into(),
                    ),
                    ..Default::default()
                },
            }.into());
        }
        // The same original scheme identifier must be used for every increase.
        let network_transaction_id = metadata
            .brand_specific_data
            .as_ref()
            .and_then(WorldpayraftBrandSpecificData::network_transaction_id)
            .filter(|id| !id.trim().is_empty())
            .ok_or_else(missing_field_err(
                "connector_feature_data.brand_specific_data.transaction_id",
            ))?;
        let api_transaction_id = truncate_api_transaction_id(
            &item
                .router_data
                .resource_common_data
                .connector_request_reference_id,
        );
        let is_mastercard = matches!(
            network,
            Some(CardNetwork::Mastercard | CardNetwork::Maestro)
        );
        let reference_trace_numbers = if is_mastercard {
            Some(WorldpayraftIncrementalAuthorizationTraceNumbers {
                transaction_link_id: metadata
                    .transaction_link_id
                    .as_deref()
                    .filter(|id| !id.trim().is_empty())
                    .ok_or_else(missing_field_err(
                        "connector_feature_data.transaction_link_id",
                    ))?
                    .to_owned(),
            })
        } else {
            None
        };
        let mut brand_specific_data = WorldpayraftBrandSpecificData::for_transaction(
            network.as_ref(),
            Some(network_transaction_id),
            None,
        );
        if is_mastercard {
            let settle_date = metadata
                .brand_specific_data
                .as_ref()
                .and_then(|data| data.mastercard.as_ref())
                .and_then(|data| data.settle_date.as_deref())
                .filter(|date| !date.trim().is_empty())
                .ok_or_else(missing_field_err(
                    "connector_feature_data.brand_specific_data.mastercard.settle_date",
                ))?;
            if let Some(mastercard) = &mut brand_specific_data.mastercard {
                mastercard.settle_date = Some(settle_date.to_owned());
            }
        }
        let terminal_data = metadata
            .terminal_data
            .ok_or_else(missing_field_err("connector_feature_data.terminal_data"))?;
        let ecommerce_data = metadata
            .ecommerce_data
            .ok_or_else(missing_field_err("connector_feature_data.ecommerce_data"))?;

        Ok(Self {
            creditauth: WorldpayraftIncrementalAuthorizationInner {
                misc_amounts_balances,
                account_codes_and_data: WorldpayraftCreditAccountData {
                    from_account_selected: WorldpayraftAccountType::CreditCard,
                },
                card_info: WorldpayraftCardInfo {
                    pan: Some(card.pan),
                    expiration_date: Some(card.expiration_date),
                },
                terminal_data,
                ecommerce_data,
                proc_flags_indicators: WorldpayraftProcFlags {
                    incremental_auth: Some(WorldpayraftFlag::Yes),
                    ..WorldpayraftProcFlags::default()
                },
                brand_specific_data,
                reference_trace_numbers,
                world_pay_merchant_id: auth.merchant_id,
                api_transaction_id,
                local_date_time: get_local_datetime(),
                stp_data: auth.stp_data,
            },
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct WorldpayraftIncrementalAuthorizationResponse {
    creditauthresponse: WorldpayraftCardAuthResponseInner,
}

impl TryFrom<ResponseRouterData<WorldpayraftIncrementalAuthorizationResponse, Self>>
    for RouterDataV2<
        IncrementalAuthorization,
        PaymentFlowData,
        PaymentsIncrementalAuthorizationData,
        PaymentsResponseData,
    >
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<WorldpayraftIncrementalAuthorizationResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response.creditauthresponse;
        let is_success = map_payment_status(&response.return_code, &response.response_code);
        let result = if is_success {
            Ok(PaymentsResponseData::IncrementalAuthorizationResponse {
                status: AuthorizationStatus::Success,
                connector_authorization_id: response
                    .reference_trace_numbers
                    .and_then(|trace| trace.authorization_number),
                status_code: item.http_code,
            })
        } else {
            Err(WorldpayraftErrorResponse::from(&response)
                .error_response_if_failed(
                    item.http_code,
                    Some(FlowStatus::Payment(
                        item.router_data.resource_common_data.status,
                    )),
                    item.router_data
                        .request
                        .connector_transaction_id
                        .get_connector_transaction_id()
                        .ok(),
                )
                .unwrap_or_default())
        };
        // A failed increase leaves the original authorization in place.
        Ok(Self {
            response: result,
            ..item.router_data
        })
    }
}
