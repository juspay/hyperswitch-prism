use super::*;

// =============================================================================
// CONSTANTS
// =============================================================================

/// Card type identifier as received in PaymentMethodData (case-insensitive comparison via eq_ignore_ascii_case).
pub(in crate::connectors::worldpayraft) const CARD_TYPE_DEBIT: &str = "debit";

pub(super) const RETURN_CODE_SUCCESS: &str = "0000";

pub(super) const RESPONSE_CODE_SUCCESS: &str = "000";

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum WorldpayraftEntryMode {
    #[serde(rename = "E-COMM")]
    Ecommerce,
    #[serde(rename = "KEYED")]
    Keyed,
    #[serde(rename = "CREDONFL")]
    CredentialOnFile,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum WorldpayraftPosConditionCode {
    #[serde(rename = "51")]
    VerificationOnly,
    #[serde(rename = "59")]
    Ecommerce,
    #[serde(rename = "08")]
    MailTelephoneOrder,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum WorldpayraftTerminalEntryCapability {
    #[serde(rename = "0")]
    Unspecified,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum WorldpayraftEcommerceIndicator {
    #[serde(rename = "07")]
    NonThreeDs,
    #[serde(rename = "02")]
    Recurring,
    #[serde(rename = "01")]
    Unscheduled,
    #[serde(rename = "03")]
    Installment,
    #[serde(untagged)]
    Cryptogram(#[serde(serialize_with = "serialize_ecommerce_indicator")] String),
}

fn serialize_ecommerce_indicator<S>(value: &str, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    // RAFT requires two digits even when the wallet or network token supplies one.
    if matches!(value.as_bytes(), [b'0'..=b'9']) {
        serializer.collect_str(&format_args!("0{value}"))
    } else {
        serializer.serialize_str(value)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum WorldpayraftCvvIndicator {
    #[serde(rename = "1")]
    Provided,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum WorldpayraftFlag {
    #[serde(rename = "Y")]
    Yes,
    #[serde(rename = "N")]
    No,
}

#[derive(Debug, Clone, Copy, strum::Display)]
pub enum WorldpayraftSubsequentTransactionReasonCode {
    #[strum(serialize = "40")]
    IncrementalAuthorization,
    #[strum(serialize = "41")]
    Resubmission,
}

// =============================================================================
// VOID ENUMS
// =============================================================================

/// `AuthorizationType` field values. Only "RV" (Reversal) is used for voids.
/// "FP" (Force Post) is used on completion/capture calls.
#[derive(Debug, Clone, Copy, Serialize)]
pub enum WorldpayraftAuthorizationType {
    #[serde(rename = "RV")]
    Reversal,
    #[serde(rename = "FP")]
    ForcePost,
}

// =============================================================================
// AUTH TYPE
// =============================================================================

/// Auth credentials for Worldpay Native RAFT.
///
/// - `license`     → sent in the `Authorization: VANTIV license="<license>"` header
/// - `merchant_id` → sent as `WorldPayMerchantID` in every request body
#[derive(Debug, Clone)]
pub struct WorldpayraftAuthType {
    pub license: Secret<String>,
    pub merchant_id: Secret<String>,
    pub stp_data: WorldpayraftStpData,
}

impl TryFrom<&ConnectorSpecificConfig> for WorldpayraftAuthType {
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Worldpayraft {
                license,
                merchant_id,
                stp_bank_id,
                stp_terminal_id,
                ..
            } => {
                let stp_bank_id = stp_bank_id.as_ref().ok_or_else(missing_field_err("stp_bank_id"))?;
                let stp_terminal_id = stp_terminal_id.as_ref().ok_or_else(missing_field_err("stp_terminal_id"))?;
                Ok(Self {
                    license: license.to_owned(),
                    merchant_id: merchant_id.to_owned(),
                    stp_data: WorldpayraftStpData {
                        stp_bank_id: stp_bank_id.clone(),
                        stp_terminal_id: stp_terminal_id.clone(),
                    },
                })
            },
            _ => Err(error_stack::report!(
                errors::IntegrationError::FailedToObtainAuthType {
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(
                            "Worldpay RAFT requires ConnectorSpecificConfig::Worldpayraft with license and merchant_id to authenticate requests".to_string(),
                        ),
                        ..Default::default()
                    }
                }
            )),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct WorldpayraftStpData {
    #[serde(rename = "STPBankId")]
    pub stp_bank_id: Secret<String>,
    #[serde(rename = "STPTerminalId")]
    pub stp_terminal_id: Secret<String>,
}

// =============================================================================
// ERROR RESPONSE
// =============================================================================

/// Field information returned when RAFT identifies an invalid request field.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftErrorInformation {
    pub field_in_error: Option<String>,
    pub error_text: Option<String>,
}

/// Worldpay RAFT error response body.
///
/// A transaction error can be returned with HTTP 200. To detect errors, check:
/// - `ReturnCode` != "0000" → operation-level failure
/// - `ResponseCode` != "000" → decline or non-approved outcome
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftErrorResponse {
    pub return_code: Option<String>,
    pub reason_code: Option<String>,
    pub return_text: Option<String>,
    pub response_code: Option<String>,
    pub error_information: Option<WorldpayraftErrorInformation>,
}

impl WorldpayraftErrorResponse {
    fn is_success(&self) -> bool {
        self.return_code.as_deref() == Some(RETURN_CODE_SUCCESS)
            && self.response_code.as_deref() == Some(RESPONSE_CODE_SUCCESS)
    }

    pub(in crate::connectors::worldpayraft) fn error_response_if_failed(
        &self,
        status_code: u16,
        attempt_status: Option<FlowStatus>,
        connector_transaction_id: Option<String>,
    ) -> Option<ErrorResponse> {
        if self.is_success() {
            return None;
        }

        let code = self
            .return_code
            .as_ref()
            .filter(|code| code.as_str() != RETURN_CODE_SUCCESS)
            .or_else(|| {
                self.response_code
                    .as_ref()
                    .filter(|code| code.as_str() != RESPONSE_CODE_SUCCESS)
            })
            .cloned()
            .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string());

        let response_code_message = self
            .response_code
            .as_deref()
            .filter(|code| *code != RESPONSE_CODE_SUCCESS)
            .and_then(worldpayraft_response_code_message);
        let message = self
            .return_text
            .as_deref()
            .filter(|text| !text.trim().is_empty())
            .map(str::to_owned)
            .or_else(|| response_code_message.map(str::to_owned))
            .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string());
        let message = self
            .error_information
            .as_ref()
            .and_then(|information| information.field_in_error.as_ref())
            .filter(|field| !field.trim().is_empty())
            .map(|field| format!("{message} (field in error: {field})"))
            .unwrap_or(message);

        let network_decline_code = self
            .response_code
            .as_ref()
            .filter(|code| code.as_str() != RESPONSE_CODE_SUCCESS)
            .cloned();
        let network_error_message = response_code_message.map(str::to_string);

        Some(ErrorResponse {
            status_code,
            code,
            message,
            reason: self
                .reason_code
                .as_ref()
                .filter(|reason| !reason.trim().is_empty())
                .cloned(),
            attempt_status,
            connector_transaction_id,
            network_decline_code,
            network_error_message,
            ..ErrorResponse::default()
        })
    }
}

/// Routing context retained separately from Worldpay's opaque RAFTTransactionID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorldpayraftTransactionType {
    Credit,
    Debit,
}

impl WorldpayraftTransactionType {
    pub(in crate::connectors::worldpayraft) fn is_debit(self) -> bool {
        self == Self::Debit
    }
}

/// Only the original trace fields consumed by follow-up requests. Card credentials
/// and the native transaction ID do not belong in this metadata.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WorldpayraftStoredTraceNumbers {
    pub authorization_number: String,
    pub retrieval_ref_number: String,
    pub system_trace_number: String,
}

// =============================================================================
// SHARED STRUCTS
// =============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftAmounts {
    pub transaction_amount: StringMajorUnit,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftCompletionAmounts {
    pub transaction_amount: StringMajorUnit,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preauthorized_amount: Option<StringMajorUnit>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct WorldpayraftCreditAccountData {
    pub(super) from_account_selected: WorldpayraftAccountType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct WorldpayraftRefundAccountData {
    pub(super) to_account_selected: WorldpayraftAccountType,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum WorldpayraftAccountType {
    #[serde(rename = "CC")]
    CreditCard,
    #[serde(rename = "CK")]
    Checking,
    #[serde(rename = "CS")]
    CashBenefits,
    #[serde(rename = "DE")]
    DefaultAccount,
    #[serde(rename = "FS")]
    FoodStamps,
    #[serde(rename = "GC")]
    GiftCard,
    #[serde(rename = "SV")]
    Savings,
    #[serde(rename = "WI")]
    Wic,
}

/// Non-EMD values. Subscription is explicitly signalled by MitCategory::Subscription.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorldpayraftPosEnvironment {
    #[serde(rename = "C")]
    CredentialOnFile,
    #[serde(rename = "R")]
    Recurring,
    #[serde(rename = "S")]
    Subscription,
    #[serde(rename = "I")]
    Installment,
    #[serde(rename = "F")]
    FinalAuthorization,
    #[serde(rename = "P")]
    Preauthorization,
    #[serde(rename = "U")]
    UnscheduledFinal,
}

/// Initiation and credential usage are independent of the recurring arrangement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WorldpayraftPaymentKind {
    OneOff,
    InitialStoredCredential,
    StoredCredentialCit,
    Mit,
}

impl WorldpayraftPaymentKind {
    pub(super) fn for_authorize<T: PaymentMethodDataTypes>(
        request: &PaymentsAuthorizeData<T>,
        was_stored: bool,
    ) -> Self {
        let has_mandate = request
            .mandate_id
            .as_ref()
            .and_then(|id| id.mandate_reference_id.as_ref())
            .is_some();
        if request.off_session.unwrap_or(has_mandate) {
            Self::Mit
        } else if was_stored || has_mandate {
            Self::StoredCredentialCit
        } else if request.mit_category.is_some()
            || (request.setup_future_usage == Some(FutureUsage::OffSession)
                && request.customer_acceptance.is_some())
        {
            Self::InitialStoredCredential
        } else {
            Self::OneOff
        }
    }
}

impl WorldpayraftPosEnvironment {
    fn for_payment(
        network: Option<&CardNetwork>,
        category: Option<&MitCategory>,
        kind: WorldpayraftPaymentKind,
        final_amount_known: bool,
    ) -> Option<Self> {
        match category {
            // Initial recurring ECOM authorization/purchase uses R for every brand,
            // including AMEX. Subsequent MIT category handling remains separate.
            Some(MitCategory::Recurring)
                if kind == WorldpayraftPaymentKind::InitialStoredCredential =>
            {
                Some(Self::Recurring)
            }
            Some(MitCategory::Recurring) => Some(Self::Recurring),
            Some(MitCategory::Subscription) => Some(Self::Subscription),
            Some(MitCategory::Installment) if network == Some(&CardNetwork::Visa) => {
                Some(Self::Installment)
            }
            // Unscheduled COF uses C for non-EMD settlement. U is reserved for EMD merchants.
            Some(
                MitCategory::Unscheduled | MitCategory::Installment | MitCategory::Resubmission,
            ) => Some(Self::CredentialOnFile),
            // Subsequent cardholder-initiated COF is identified by CREDONFL;
            // ECOM certification requires POSEnvironment to be absent.
            None if kind == WorldpayraftPaymentKind::StoredCredentialCit => None,
            None if kind != WorldpayraftPaymentKind::OneOff => Some(Self::CredentialOnFile),
            None if matches!(
                network,
                Some(CardNetwork::Mastercard | CardNetwork::Maestro)
            ) =>
            {
                Some(if final_amount_known {
                    Self::FinalAuthorization
                } else {
                    Self::Preauthorization
                })
            }
            None => None,
        }
    }
}

/// Only the POS fields shared by Authorize, RepeatPayment and completion.
pub(super) struct WorldpayraftPosData {
    pub(super) terminal_data: WorldpayraftTerminalData,
    pub(super) ecommerce_data: Option<WorldpayraftEcommerceData>,
    pub(super) proc_flags: Option<WorldpayraftProcFlags>,
}

impl WorldpayraftPosData {
    pub(super) fn for_wallet(wallet: &WorldpayraftWalletData) -> Self {
        Self {
            terminal_data: WorldpayraftTerminalData {
                entry_mode: WorldpayraftEntryMode::Ecommerce,
                pos_condition_code: WorldpayraftPosConditionCode::Ecommerce,
                terminal_entry_cap: WorldpayraftTerminalEntryCapability::Unspecified,
                pos_environment: None,
            },
            ecommerce_data: Some(WorldpayraftEcommerceData {
                ecommerce_indicator: WorldpayraftEcommerceIndicator::Cryptogram(
                    wallet.ecommerce_indicator.clone(),
                ),
                three_ds_secure_program_protocol: None,
                three_ds_secure_directory_server_transaction_id: None,
            }),
            proc_flags: matches!(
                wallet.network,
                CardNetwork::Mastercard | CardNetwork::Maestro
            )
            .then_some(WorldpayraftProcFlags {
                return_tran_link_id: Some(WorldpayraftReturnTranLinkId::M),
                ..Default::default()
            }),
        }
    }

    pub(super) fn for_initial_wallet_cof(
        wallet: &WorldpayraftWalletData,
        amount: MinorUnit,
        category: Option<&MitCategory>,
        kind: WorldpayraftPaymentKind,
    ) -> Self {
        let mut pos = Self::for_credit(amount, Some(&wallet.network), category, kind, false, true);
        // Initial wallet COF still uses the fresh, single-use wallet cryptogram. The
        // recurring COF indicator and POS environment come from `for_credit` above.
        pos.ecommerce_data = Some(WorldpayraftEcommerceData {
            ecommerce_indicator: WorldpayraftEcommerceIndicator::Cryptogram(
                wallet.ecommerce_indicator.clone(),
            ),
            three_ds_secure_program_protocol: None,
            three_ds_secure_directory_server_transaction_id: None,
        });
        pos
    }

    pub(super) fn for_credit(
        amount: MinorUnit,
        network: Option<&CardNetwork>,
        category: Option<&MitCategory>,
        kind: WorldpayraftPaymentKind,
        estimated_auth: bool,
        is_network_token: bool,
    ) -> Self {
        let is_mit = kind == WorldpayraftPaymentKind::Mit;
        let is_recurring = matches!(
            category,
            Some(MitCategory::Recurring | MitCategory::Subscription)
        );
        let is_installment = category == Some(&MitCategory::Installment);
        let request_tlid = matches!(
            network,
            Some(CardNetwork::Mastercard | CardNetwork::Maestro)
        );
        Self {
            terminal_data: WorldpayraftTerminalData {
                entry_mode: if is_network_token && !is_mit {
                    WorldpayraftEntryMode::Ecommerce
                } else if matches!(
                    kind,
                    WorldpayraftPaymentKind::Mit | WorldpayraftPaymentKind::StoredCredentialCit
                ) {
                    WorldpayraftEntryMode::CredentialOnFile
                } else {
                    WorldpayraftEntryMode::Keyed
                },
                // RAFT distinguishes zero-amount verification from ordinary e-commerce
                // authorization, even when both requests include AVS data.
                pos_condition_code: if amount == MinorUnit::zero() {
                    WorldpayraftPosConditionCode::VerificationOnly
                } else if is_mit && !is_installment {
                    WorldpayraftPosConditionCode::MailTelephoneOrder
                } else {
                    WorldpayraftPosConditionCode::Ecommerce
                },
                terminal_entry_cap: WorldpayraftTerminalEntryCapability::Unspecified,
                pos_environment: WorldpayraftPosEnvironment::for_payment(
                    network,
                    category,
                    kind,
                    !estimated_auth,
                ),
            },
            ecommerce_data: if kind == WorldpayraftPaymentKind::Mit
                && category == Some(&MitCategory::Unscheduled)
            {
                // The COF guide marks RAFT E-commerceIndicator as not applicable
                // for subsequent unscheduled COF transactions.
                None
            } else {
                Some(WorldpayraftEcommerceData {
                    ecommerce_indicator: if !is_mit {
                        WorldpayraftEcommerceIndicator::NonThreeDs
                    } else if is_recurring {
                        WorldpayraftEcommerceIndicator::Recurring
                    } else if is_installment {
                        WorldpayraftEcommerceIndicator::Installment
                    } else {
                        WorldpayraftEcommerceIndicator::Unscheduled
                    },
                    three_ds_secure_program_protocol: None,
                    three_ds_secure_directory_server_transaction_id: None,
                })
            },
            // COF is identified by the POS fields. Do not send optional CIT/MIT
            // or RecurringBillPay flags, and request TLID for Mastercard/Maestro.
            proc_flags: (estimated_auth || request_tlid).then_some(WorldpayraftProcFlags {
                estimated_auth: estimated_auth.then_some(WorldpayraftFlag::Yes),
                return_tran_link_id: request_tlid.then_some(WorldpayraftReturnTranLinkId::M),
                ..Default::default()
            }),
        }
    }

    pub(super) fn for_debit(auto_capture: bool) -> Self {
        Self {
            terminal_data: WorldpayraftTerminalData {
                entry_mode: if auto_capture {
                    WorldpayraftEntryMode::Keyed
                } else {
                    WorldpayraftEntryMode::Ecommerce
                },
                pos_condition_code: WorldpayraftPosConditionCode::Ecommerce,
                terminal_entry_cap: WorldpayraftTerminalEntryCapability::Unspecified,
                pos_environment: None,
            },
            ecommerce_data: Some(WorldpayraftEcommerceData {
                ecommerce_indicator: WorldpayraftEcommerceIndicator::NonThreeDs,
                three_ds_secure_program_protocol: None,
                three_ds_secure_directory_server_transaction_id: None,
            }),
            proc_flags: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftProcFlags {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prior_auth: Option<WorldpayraftFlag>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimated_auth: Option<WorldpayraftFlag>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub incremental_auth: Option<WorldpayraftFlag>,
    #[serde(rename = "ReturnTranLinkID", skip_serializing_if = "Option::is_none")]
    pub return_tran_link_id: Option<WorldpayraftReturnTranLinkId>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum WorldpayraftReturnTranLinkId {
    #[serde(rename = "M")]
    M,
}

/// Only flags supported by the creditcompletion request schema (0601).
/// HDC completions repeat IncrementalAuth, while PartialAllowed is omitted.
#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftCompletionProcFlags {
    #[serde(skip_serializing_if = "Option::is_none")]
    prior_auth: Option<WorldpayraftFlag>,
    #[serde(skip_serializing_if = "Option::is_none")]
    incremental_auth: Option<WorldpayraftFlag>,
}

impl WorldpayraftProcFlags {
    pub(super) fn into_completion(
        self,
        has_original_amount: bool,
    ) -> WorldpayraftCompletionProcFlags {
        WorldpayraftCompletionProcFlags {
            prior_auth: has_original_amount.then_some(WorldpayraftFlag::Yes),
            incremental_auth: matches!(self.estimated_auth, Some(WorldpayraftFlag::Yes))
                .then_some(WorldpayraftFlag::Yes),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorldpayraftVisaSpecificData {
    #[serde(rename = "VisaTransactionId", skip_serializing_if = "Option::is_none")]
    pub transaction_id: Option<String>,
    #[serde(
        rename = "VisaSubsequentTransactionReasonCode",
        skip_serializing_if = "Option::is_none"
    )]
    pub subsequent_transaction_reason_code: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorldpayraftMastercardSpecificData {
    #[serde(rename = "McrdBanknetREFNUM", skip_serializing_if = "Option::is_none")]
    pub transaction_id: Option<String>,
    #[serde(
        rename = "McrdBanknetSettleDate",
        skip_serializing_if = "Option::is_none"
    )]
    pub settle_date: Option<String>,
    #[serde(
        rename = "McrdSubsequentTransactionReasonCode",
        skip_serializing_if = "Option::is_none"
    )]
    pub subsequent_transaction_reason_code: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorldpayraftDiscoverSpecificData {
    #[serde(rename = "DiscTransactionId", skip_serializing_if = "Option::is_none")]
    pub transaction_id: Option<String>,
    #[serde(
        rename = "DiscSubsequentTransactionReasonCode",
        skip_serializing_if = "Option::is_none"
    )]
    pub subsequent_transaction_reason_code: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorldpayraftAmexSpecificData {
    #[serde(rename = "AmexTransactionId", skip_serializing_if = "Option::is_none")]
    pub transaction_id: Option<String>,
    #[serde(
        rename = "AmexSubsequentTransactionReasonCode",
        skip_serializing_if = "Option::is_none"
    )]
    pub subsequent_transaction_reason_code: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorldpayraftBrandSpecificData {
    #[serde(rename = "VisaSpecificData", skip_serializing_if = "Option::is_none")]
    pub visa: Option<WorldpayraftVisaSpecificData>,
    #[serde(rename = "McrdSpecificData", skip_serializing_if = "Option::is_none")]
    pub mastercard: Option<WorldpayraftMastercardSpecificData>,
    #[serde(rename = "DiscSpecificData", skip_serializing_if = "Option::is_none")]
    pub discover: Option<WorldpayraftDiscoverSpecificData>,
    #[serde(rename = "AmexSpecificData", skip_serializing_if = "Option::is_none")]
    pub amex: Option<WorldpayraftAmexSpecificData>,
}

impl WorldpayraftBrandSpecificData {
    pub(super) fn for_mit(
        network: Option<&CardNetwork>,
        transaction_id: Option<String>,
        category: Option<&MitCategory>,
    ) -> Self {
        let reason = (category == Some(&MitCategory::Resubmission))
            .then(|| WorldpayraftSubsequentTransactionReasonCode::Resubmission.to_string());
        Self::for_transaction(network, transaction_id, reason)
    }

    pub(super) fn for_transaction(
        network: Option<&CardNetwork>,
        transaction_id: Option<String>,
        reason: Option<String>,
    ) -> Self {
        match (network, transaction_id, reason) {
            // Omit every brand block when there is no ID or reason to send.
            (_, None, None) => Self::default(),
            (Some(CardNetwork::Visa), transaction_id, reason) => Self {
                visa: Some(WorldpayraftVisaSpecificData {
                    transaction_id,
                    subsequent_transaction_reason_code: reason,
                }),
                ..Self::default()
            },
            (Some(CardNetwork::Mastercard | CardNetwork::Maestro), transaction_id, reason) => {
                Self {
                    mastercard: Some(WorldpayraftMastercardSpecificData {
                        transaction_id,
                        settle_date: None,
                        subsequent_transaction_reason_code: reason,
                    }),
                    ..Self::default()
                }
            }
            (Some(CardNetwork::Discover), transaction_id, reason) => Self {
                discover: Some(WorldpayraftDiscoverSpecificData {
                    transaction_id,
                    subsequent_transaction_reason_code: reason,
                }),
                ..Self::default()
            },
            (Some(CardNetwork::AmericanExpress), transaction_id, reason) => Self {
                amex: Some(WorldpayraftAmexSpecificData {
                    transaction_id,
                    subsequent_transaction_reason_code: reason,
                }),
                ..Self::default()
            },
            _ => Self::default(),
        }
    }
}

impl WorldpayraftBrandSpecificData {
    pub(super) fn network_transaction_id(&self) -> Option<String> {
        self.visa
            .as_ref()
            .and_then(|data| data.transaction_id.clone())
            .or_else(|| {
                self.mastercard
                    .as_ref()
                    .and_then(|data| data.transaction_id.clone())
            })
            .or_else(|| {
                self.discover
                    .as_ref()
                    .and_then(|data| data.transaction_id.clone())
            })
            .or_else(|| {
                self.amex
                    .as_ref()
                    .and_then(|data| data.transaction_id.clone())
            })
    }
}

/// RAFT-specific values needed by follow-up requests.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WorldpayraftConnectorMetadata {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transaction_type: Option<WorldpayraftTransactionType>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference_trace_numbers: Option<WorldpayraftStoredTraceNumbers>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_authorized_amount: Option<Money>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal_data: Option<WorldpayraftTerminalData>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ecommerce_data: Option<WorldpayraftEcommerceData>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proc_flags_indicators: Option<WorldpayraftProcFlags>,
    /// TLID of this authorization, used by its capture or reversal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transaction_link_id: Option<String>,
    /// Original brand identifiers are needed again for HDC incremental auth and completion.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brand_specific_data: Option<WorldpayraftBrandSpecificData>,
}

pub(in crate::connectors::worldpayraft) fn initial_authorized_amount<'a>(
    original_authorization_data: Option<&'a OriginalAuthorizationData>,
    metadata_amount: Option<&'a Money>,
) -> Option<&'a Money> {
    original_authorization_data
        .and_then(|data| data.initial_authorized_money.as_ref())
        .or(metadata_amount)
}

pub(super) fn original_transaction_link_id(
    original_authorization_data: Option<&OriginalAuthorizationData>,
    metadata_link_id: Option<String>,
) -> Option<String> {
    original_authorization_data
        .and_then(|data| data.network_transaction_link_id.as_ref())
        .filter(|link_id| !link_id.trim().is_empty())
        .cloned()
        .or(metadata_link_id)
}

impl WorldpayraftConnectorMetadata {
    pub(in crate::connectors::worldpayraft) fn transaction_type(
        &self,
    ) -> Result<WorldpayraftTransactionType, error_stack::Report<errors::IntegrationError>> {
        self.transaction_type.ok_or_else(|| {
            errors::IntegrationError::MissingRequiredField {
                field_name: "connector_feature_data.transaction_type",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT follow-up requests use the original transaction type to select the endpoint; RAFTTransactionID is an opaque identifier".into(),
                    ),
                    suggested_action: Some(
                        "Pass connector_feature_data returned by Authorize or payment sync".into(),
                    ),
                    ..Default::default()
                },
            }.into()
        })
    }

    pub(super) fn trace_numbers(
        &self,
    ) -> Result<WorldpayraftStoredTraceNumbers, error_stack::Report<errors::IntegrationError>> {
        self.reference_trace_numbers
            .clone()
            .filter(|trace| {
                !trace.authorization_number.trim().is_empty()
                    || !trace.retrieval_ref_number.trim().is_empty()
            })
            .ok_or_else(|| {
                errors::IntegrationError::MissingRequiredField {
                    field_name: "connector_feature_data.reference_trace_numbers",
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(
                            "Worldpay RAFT follow-up matching requires the original AuthorizationNumber or RetrievalREFNumber; these cannot be derived from RAFTTransactionID".into(),
                        ),
                        suggested_action: Some(
                            "Pass connector_feature_data returned by Authorize or payment sync with non-empty reference trace numbers".into(),
                        ),
                        ..Default::default()
                    },
                }.into()
            })
    }

    fn set_authorization(
        &mut self,
        amount: &Money,
        pos: WorldpayraftPosData,
        brand_data: &WorldpayraftBrandSpecificData,
        trace: Option<&WorldpayraftResponseTraceNumbers>,
    ) {
        self.reference_trace_numbers =
            trace.and_then(WorldpayraftResponseTraceNumbers::stored_trace_numbers);
        self.original_authorized_amount = Some(amount.clone());
        self.terminal_data = Some(pos.terminal_data);
        self.ecommerce_data = pos.ecommerce_data;
        self.proc_flags_indicators = pos.proc_flags;
        let response_link_id = trace.and_then(|trace| trace.transaction_link_id.clone());
        self.transaction_link_id = response_link_id.or(self.transaction_link_id.take());
        self.brand_specific_data = Some(brand_data.clone());
    }

    pub(super) fn from_authorize_response<T: PaymentMethodDataTypes>(
        request: &WorldpayraftAuthorizationData<'_, T>,
        brand_data: &WorldpayraftBrandSpecificData,
        trace: Option<&WorldpayraftResponseTraceNumbers>,
    ) -> Self {
        let mut metadata = Self::try_from(request.connector_feature_data).unwrap_or_default();
        let wallet = match request.payment_method_data {
            PaymentMethodData::Wallet(wallet) => WorldpayraftWalletData::try_from(wallet).ok(),
            _ => None,
        };
        let network = WorldpayraftCardNetwork::from(request.payment_method_data).0;
        let kind = request.kind;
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
        } else if is_debit_card(request.payment_method_data) {
            WorldpayraftPosData::for_debit(request.auto_capture)
        } else {
            WorldpayraftPosData::for_credit(
                request.money.amount(),
                network.as_ref(),
                request.mit_category,
                kind,
                request.request_incremental_authorization == Some(true),
                matches!(
                    request.payment_method_data,
                    PaymentMethodData::NetworkToken(_)
                ),
            )
        };
        if let PaymentMethodData::NetworkToken(token) = request.payment_method_data {
            if kind != WorldpayraftPaymentKind::Mit {
                pos.ecommerce_data = token.eci.as_ref().map(|eci| WorldpayraftEcommerceData {
                    ecommerce_indicator: WorldpayraftEcommerceIndicator::Cryptogram(eci.clone()),
                    three_ds_secure_program_protocol: None,
                    three_ds_secure_directory_server_transaction_id: None,
                });
            }
        }
        metadata.transaction_type = Some(if is_debit_card(request.payment_method_data) {
            WorldpayraftTransactionType::Debit
        } else {
            WorldpayraftTransactionType::Credit
        });
        metadata.set_authorization(&request.money, pos, brand_data, trace);
        metadata
    }

    pub(super) fn from_repeat_payment_response<T: PaymentMethodDataTypes>(
        request: &RepeatPaymentData<T>,
        brand_data: &WorldpayraftBrandSpecificData,
        trace: Option<&WorldpayraftResponseTraceNumbers>,
    ) -> Self {
        let mut metadata =
            Self::try_from(request.connector_feature_data.as_ref()).unwrap_or_default();
        let network = WorldpayraftCardNetwork::from(&request.payment_method_data).0;
        let pos = WorldpayraftPosData::for_credit(
            request.money.amount(),
            network.as_ref(),
            request.mit_category.as_ref(),
            WorldpayraftPaymentKind::Mit,
            false,
            false,
        );
        metadata.transaction_type = Some(WorldpayraftTransactionType::Credit);
        metadata.set_authorization(&request.money, pos, brand_data, trace);
        metadata
    }
}

impl TryFrom<Option<&SecretSerdeValue>> for WorldpayraftConnectorMetadata {
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(data: Option<&SecretSerdeValue>) -> Result<Self, Self::Error> {
        data.map(|data| {
            Self::deserialize(data.peek()).change_context(
                errors::IntegrationError::InvalidDataFormat {
                    field_name: "connector_feature_data",
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(
                            "Expected Worldpay RAFT connector_feature_data containing authorization and capture context".to_string(),
                        ),
                        ..Default::default()
                    },
                },
            )
        })
        .transpose()
        .map(|metadata| metadata.unwrap_or_default())
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct WorldpayraftNetworkReference<'a> {
    pub(super) network_transaction_id: Option<&'a str>,
    pub(super) transaction_link_id: Option<&'a str>,
}

impl<'a> TryFrom<Option<&'a MandateReferenceId>> for WorldpayraftNetworkReference<'a> {
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(mandate: Option<&'a MandateReferenceId>) -> Result<Self, Self::Error> {
        match mandate {
            Some(MandateReferenceId::NetworkMandateId(data)) => Ok(Self {
                network_transaction_id: Some(&data.network_transaction_id),
                transaction_link_id: data.transaction_link_id.as_deref(),
            }),
            Some(MandateReferenceId::NetworkTokenWithNTI(data)) => Ok(Self {
                network_transaction_id: Some(&data.network_transaction_id),
                transaction_link_id: data.transaction_link_id.as_deref(),
            }),
            Some(MandateReferenceId::ConnectorMandateId(_)) => Ok(Self {
                network_transaction_id: None,
                transaction_link_id: None,
            }),
            None => Ok(Self {
                network_transaction_id: None,
                transaction_link_id: None,
            }),
        }
    }
}

#[derive(Debug, Clone)]
struct WorldpayraftCardNetwork(Option<CardNetwork>);

impl<T: PaymentMethodDataTypes> From<&PaymentMethodData<T>> for WorldpayraftCardNetwork {
    fn from(payment_method: &PaymentMethodData<T>) -> Self {
        Self(match payment_method {
            PaymentMethodData::Card(card) => {
                resolve_card_network(card.card_network.clone(), card.card_number.peek())
            }
            PaymentMethodData::CardWithNoCvc(card) => {
                resolve_card_network(card.card_network.clone(), card.card_number.peek())
            }
            PaymentMethodData::CardDetailsForNetworkTransactionId(card) => {
                resolve_card_network(card.card_network.clone(), card.card_number.peek())
            }
            PaymentMethodData::NetworkToken(token) => token.card_network.clone(),
            PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(token) => {
                resolve_card_network(token.card_network.clone(), token.decrypted_token.peek())
            }
            _ => None,
        })
    }
}

/// Card numbers and network tokens retain their validated PCI types.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum WorldpayraftAuthorizePan<T: PaymentMethodDataTypes> {
    Card(RawCardNumber<T>),
    CardNumber(cards::CardNumber),
    NetworkToken(cards::NetworkToken),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftCardInfo<T: PaymentMethodDataTypes> {
    #[serde(rename = "PAN", skip_serializing_if = "Option::is_none")]
    pub pan: Option<WorldpayraftAuthorizePan<T>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expiration_date: Option<Secret<String>>,
}

#[derive(Debug, Serialize)]
pub struct WorldpayraftStoredTokenData {
    #[serde(rename = "TokenizedPAN")]
    pub tokenized_pan: Secret<String>,
}

#[derive(Debug, Serialize)]
pub struct WorldpayraftCardVerificationData {
    #[serde(rename = "Cvv2Cvc2CIDIndicator")]
    pub cvv_indicator: WorldpayraftCvvIndicator,
    #[serde(rename = "Cvv2Cvc2CIDValue")]
    pub cvv2_cvc2: Secret<String>,
}

#[derive(Debug, Serialize)]
pub struct WorldpayraftAddressVerificationData {
    #[serde(skip_serializing_if = "Option::is_none", rename = "AVSZIPCode")]
    pub avs_zip_code: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none", rename = "AVSAddress")]
    pub avs_address: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftTerminalData {
    pub entry_mode: WorldpayraftEntryMode,
    #[serde(rename = "POSConditionCode")]
    pub pos_condition_code: WorldpayraftPosConditionCode,
    pub terminal_entry_cap: WorldpayraftTerminalEntryCapability,
    #[serde(rename = "POSEnvironment", skip_serializing_if = "Option::is_none")]
    pub pos_environment: Option<WorldpayraftPosEnvironment>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldpayraftEcommerceData {
    #[serde(rename = "E-commerceIndicator")]
    pub ecommerce_indicator: WorldpayraftEcommerceIndicator,
    #[serde(
        rename = "3DSecureProgramProtocol",
        skip_serializing_if = "Option::is_none"
    )]
    pub three_ds_secure_program_protocol: Option<String>,
    #[serde(
        rename = "3DSecureDirectoryServerTransactionID",
        skip_serializing_if = "Option::is_none"
    )]
    pub three_ds_secure_directory_server_transaction_id: Option<String>,
}

// Keep the single-use cryptogram out of the ECI data persisted in connector metadata.
#[derive(Debug, Serialize)]
pub struct WorldpayraftAuthorizeEcommerceData {
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub ecommerce_data: Option<WorldpayraftEcommerceData>,
    #[serde(rename = "3dSecureData", skip_serializing_if = "Option::is_none")]
    pub cryptogram: Option<Secret<String>>,
}

// =============================================================================
// AUTHORIZE REQUEST
// =============================================================================

/// Fields shared by credit auth/purchase and debit preauth/purchase requests.
/// Credit-only fields are omitted when constructing debit requests.
#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftCardAuthInner<T: PaymentMethodDataTypes> {
    pub misc_amounts_balances: WorldpayraftAmounts,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) account_codes_and_data: Option<WorldpayraftCreditAccountData>,
    pub card_info: WorldpayraftCardInfo<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encryption_token_data: Option<WorldpayraftStoredTokenData>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_verification_data: Option<WorldpayraftCardVerificationData>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address_verification_data: Option<WorldpayraftAddressVerificationData>,
    pub terminal_data: WorldpayraftTerminalData,
    #[serde(rename = "E-commerceData", skip_serializing_if = "Option::is_none")]
    pub ecommerce_data: Option<WorldpayraftAuthorizeEcommerceData>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proc_flags_indicators: Option<WorldpayraftProcFlags>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) reference_trace_numbers: Option<WorldpayraftCardAuthTraceNumbers>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) user_defined_data: Option<WorldpayraftUserDefinedData>,
    #[serde(flatten)]
    pub brand_specific_data: WorldpayraftBrandSpecificData,
    #[serde(rename = "WorldPayMerchantID")]
    pub world_pay_merchant_id: Secret<String>,
    #[serde(rename = "APITransactionID")]
    pub api_transaction_id: String,
    pub local_date_time: String,
    #[serde(rename = "STPData")]
    pub stp_data: WorldpayraftStpData,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct WorldpayraftUserDefinedData {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) user_data1: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) user_data2: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) user_data3: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct WorldpayraftCardAuthTraceNumbers {
    #[serde(rename = "EconomicallyRelatedLinkID")]
    pub(super) economically_related_link_id: String,
}

// =============================================================================
// AUTHORIZE RESPONSE
// =============================================================================

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftResponseTraceNumbers {
    #[serde(rename = "RAFTTransactionID")]
    pub raft_transaction_id: Option<String>,
    pub authorization_number: Option<String>,
    #[serde(rename = "RetrievalREFNumber", skip_serializing_if = "Option::is_none")]
    pub retrieval_ref_number: Option<String>,
    pub system_trace_number: Option<String>,
    pub network_ref_number: Option<String>,
    #[serde(rename = "TransactionLinkID")]
    pub transaction_link_id: Option<String>,
}

impl WorldpayraftResponseTraceNumbers {
    /// Expose the connector-generated ID unchanged. Follow-ups use typed metadata
    /// for their trace fields and the original merchant reference for APITransactionID.
    pub(super) fn connector_transaction_id(&self) -> Option<String> {
        self.raft_transaction_id
            .clone()
            .filter(|id| !id.trim().is_empty())
    }

    pub(in crate::connectors::worldpayraft) fn stored_trace_numbers(
        &self,
    ) -> Option<WorldpayraftStoredTraceNumbers> {
        let trace = WorldpayraftStoredTraceNumbers {
            authorization_number: self.authorization_number.clone().unwrap_or_default(),
            retrieval_ref_number: self.retrieval_ref_number.clone().unwrap_or_default(),
            system_trace_number: self.system_trace_number.clone().unwrap_or_default(),
        };
        (!trace.authorization_number.trim().is_empty()
            || !trace.retrieval_ref_number.trim().is_empty())
        .then_some(trace)
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct WorldpayraftEncryptionTokenData {
    #[serde(rename = "TokenizedPAN")]
    pub tokenized_pan: Option<String>,
    #[serde(rename = "PAN-Last4")]
    pub pan_last4: Option<String>,
}

/// Inner fields shared by creditauthresponse and debitpreauthresponse.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftCardAuthResponseInner {
    pub return_code: String,
    pub reason_code: Option<String>,
    pub return_text: Option<String>,
    pub response_code: String,
    pub error_information: Option<WorldpayraftErrorInformation>,
    pub reference_trace_numbers: Option<WorldpayraftResponseTraceNumbers>,
    #[serde(rename = "APITransactionID")]
    pub api_transaction_id: Option<String>,
    pub encryption_token_data: Option<WorldpayraftEncryptionTokenData>,
    #[serde(flatten)]
    pub brand_specific_data: WorldpayraftBrandSpecificData,
}

impl From<&WorldpayraftCardAuthResponseInner> for WorldpayraftErrorResponse {
    fn from(response: &WorldpayraftCardAuthResponseInner) -> Self {
        Self {
            return_code: Some(response.return_code.clone()),
            reason_code: response.reason_code.clone(),
            return_text: response.return_text.clone(),
            response_code: Some(response.response_code.clone()),
            error_information: response.error_information.clone(),
        }
    }
}

// =============================================================================
// TryFrom: RouterDataV2 → WorldpayraftAuthorizeRequest<T>
// =============================================================================

/// Card credentials shared by Authorize and RepeatPayment; CVV is handled only for CITs.
pub(super) struct CardFields<T: PaymentMethodDataTypes> {
    pub(super) pan: WorldpayraftAuthorizePan<T>,
    pub(super) expiration_date: Secret<String>,
    pub(super) is_debit: bool,
    pub(super) network: Option<CardNetwork>,
}

pub(super) struct WorldpayraftWalletData {
    pub(super) card_number: cards::CardNumber,
    pub(super) expiration_date: Secret<String>,
    pub(super) network: CardNetwork,
    pub(super) ecommerce_indicator: String,
    pub(super) cryptogram: Secret<String>,
}

impl TryFrom<&WalletData> for WorldpayraftWalletData {
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(wallet: &WalletData) -> Result<Self, Self::Error> {
        let (card_number, expiry_year, expiry_month, network, cryptogram, eci) = match wallet {
            WalletData::ApplePay(apple_pay) => match &apple_pay.payment_data {
                ApplePayPaymentData::Decrypted(data) => (
                    &data.application_primary_account_number,
                    &data.application_expiration_year,
                    &data.application_expiration_month,
                    apple_pay.payment_method.network.as_str(),
                    Some(&data.payment_data.online_payment_cryptogram),
                    data.payment_data.eci_indicator.as_deref(),
                ),
                ApplePayPaymentData::Encrypted(_) => {
                    return Err(wallet_decryption_required("Apple Pay"))
                }
            },
            WalletData::GooglePay(google_pay) => match &google_pay.tokenization_data {
                GpayTokenizationData::Decrypted(data) => (
                    &data.application_primary_account_number,
                    &data.card_exp_year,
                    &data.card_exp_month,
                    google_pay.info.card_network.as_str(),
                    data.cryptogram.as_ref(),
                    data.eci_indicator.as_deref(),
                ),
                GpayTokenizationData::Encrypted(_) => {
                    return Err(wallet_decryption_required("Google Pay"))
                }
            },
            _ => {
                return Err(errors::IntegrationError::NotSupported {
                    message: "Only decrypted Apple Pay and Google Pay wallets are supported"
                        .to_string(),
                    connector: "worldpayraft",
                    context: Default::default(),
                }
                .into())
            }
        };
        let (network, default_eci) = match network.to_ascii_lowercase().as_str() {
            "visa" => (CardNetwork::Visa, "05"),
            "mastercard" => (CardNetwork::Mastercard, "05"),
            "discover" => (CardNetwork::Discover, "05"),
            "amex" | "americanexpress" | "american express" => (CardNetwork::AmericanExpress, "20"),
            _ => {
                return Err(errors::IntegrationError::NotSupported {
                    message: "Wallet payments require Visa, Mastercard, Discover, or Amex"
                        .to_string(),
                    connector: "worldpayraft",
                    context: Default::default(),
                }
                .into())
            }
        };
        let cryptogram = cryptogram.filter(|value| !value.peek().trim().is_empty()).ok_or_else(|| {
            errors::IntegrationError::MissingRequiredField {
                field_name: "wallet.cryptogram",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT mobile wallet authorization requires a decrypted payment cryptogram; Google Pay PAN_ONLY is not supported".to_string(),
                    ),
                    ..Default::default()
                },
            }
        })?;
        // Preserve the wallet's ECI as received; Worldpay permits a brand default
        // only when Apple Pay or Google Pay does not provide one.
        let ecommerce_indicator = eci
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| default_eci.to_owned());
        let card = CardWithNoCvc {
            card_number: card_number.clone(),
            card_exp_year: expiry_year.clone(),
            card_exp_month: expiry_month.clone(),
            ..Default::default()
        };
        let expiration_date = card.get_expiry_date_as_yymm()?;
        Ok(Self {
            card_number: card.card_number,
            expiration_date,
            network,
            ecommerce_indicator,
            cryptogram: cryptogram.clone(),
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<&PaymentMethodData<T>> for CardFields<T>
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(payment_method: &PaymentMethodData<T>) -> Result<Self, Self::Error> {
        match payment_method {
            PaymentMethodData::Card(card) => Self::try_from(card),
            PaymentMethodData::CardWithNoCvc(card) => Self::try_from(card),
            PaymentMethodData::CardDetailsForNetworkTransactionId(card) => Self::try_from(card),
            PaymentMethodData::NetworkToken(token) => Self::try_from(token),
            PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(token) => {
                Self::try_from(token)
            }
            _ => Err(error_stack::report!(
                errors::IntegrationError::NotImplemented(
                    "Only card and network token payment methods are supported for Worldpay RAFT"
                        .to_string(),
                    errors::IntegrationErrorContext {
                        additional_context: Some(
                            "Worldpay RAFT authorization requires a card PAN or network token and its expiry".to_string(),
                        ),
                        ..Default::default()
                    },
                )
            )),
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<&Card<T>> for CardFields<T>
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(card: &Card<T>) -> Result<Self, Self::Error> {
        let pan = WorldpayraftAuthorizePan::Card(card.card_number.clone());
        let expiration_date = card.get_expiry_date_as_yymm()?;
        let is_debit = is_debit_card_type(card.card_type.as_deref());
        Ok(Self {
            pan,
            expiration_date,
            is_debit,
            network: resolve_card_network(card.card_network.clone(), card.card_number.peek()),
        })
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<&CardWithNoCvc> for CardFields<T> {
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(card: &CardWithNoCvc) -> Result<Self, Self::Error> {
        let pan = WorldpayraftAuthorizePan::CardNumber(card.card_number.clone());
        let expiration_date = card.get_expiry_date_as_yymm()?;
        let is_debit = is_debit_card_type(card.card_type.as_deref());
        Ok(Self {
            pan,
            expiration_date,
            is_debit,
            network: resolve_card_network(card.card_network.clone(), card.card_number.peek()),
        })
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<&CardDetailsForNetworkTransactionId<T>> for CardFields<T> {
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(card: &CardDetailsForNetworkTransactionId<T>) -> Result<Self, Self::Error> {
        let expiration_date = card.get_expiry_date_as_yymm()?;
        Ok(Self {
            pan: WorldpayraftAuthorizePan::Card(card.card_number.clone()),
            expiration_date,
            is_debit: is_debit_card_type(card.card_type.as_deref()),
            network: resolve_card_network(card.card_network.clone(), card.card_number.peek()),
        })
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<&NetworkTokenData> for CardFields<T> {
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(token: &NetworkTokenData) -> Result<Self, Self::Error> {
        let network = token.card_network.clone().ok_or_else(missing_field_err(
            "payment_method_data.network_token.card_network",
        ))?;
        let is_debit = is_debit_card_type(token.card_type.as_deref());
        if is_debit {
            return Err(errors::IntegrationError::NotSupported {
                message: "Debit network tokens are not supported by Worldpay RAFT credit flows"
                    .to_string(),
                connector: "worldpayraft",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Debit network tokens require the debit preauth or purchase path, which Worldpay RAFT does not support for tokens".to_string(),
                    ),
                    ..Default::default()
                },
            }
            .into());
        }
        Ok(Self {
            pan: WorldpayraftAuthorizePan::NetworkToken(token.token_number.clone()),
            expiration_date: network_token_expiry(token)?,
            is_debit,
            network: Some(network),
        })
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<&DecryptedWalletTokenDetailsForNetworkTransactionId>
    for CardFields<T>
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        token: &DecryptedWalletTokenDetailsForNetworkTransactionId,
    ) -> Result<Self, Self::Error> {
        let expiration_date = token.get_expiry_date_as_yymm()?;
        let pan = token.decrypted_token.clone();
        let network = resolve_card_network(token.card_network.clone(), pan.peek());

        Ok(Self {
            pan: WorldpayraftAuthorizePan::NetworkToken(pan),
            expiration_date,
            // Decrypted wallet tokens are DPANs and follow the credit COF path.
            is_debit: false,
            network,
        })
    }
}

// =============================================================================
// CAPTURE REQUEST
// =============================================================================

/// Trace numbers carried in the Capture request body.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftCaptureTraceNumbers {
    pub authorization_number: String,
    #[serde(rename = "RetrievalREFNumber")]
    pub retrieval_ref_number: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_trace_number: Option<String>,
    #[serde(rename = "TransactionLinkID", skip_serializing_if = "Option::is_none")]
    pub transaction_link_id: Option<String>,
}

// =============================================================================
// CAPTURE RESPONSE
// =============================================================================

/// Inner fields shared by creditcompletionresponse and debitcompletionresponse.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftCompletionResponseInner {
    pub return_code: String,
    pub reason_code: Option<String>,
    pub return_text: Option<String>,
    pub response_code: String,
    pub error_information: Option<WorldpayraftErrorInformation>,
    pub reference_trace_numbers: Option<WorldpayraftResponseTraceNumbers>,
    #[serde(rename = "APITransactionID")]
    pub api_transaction_id: Option<String>,
}

impl From<&WorldpayraftCompletionResponseInner> for WorldpayraftErrorResponse {
    fn from(response: &WorldpayraftCompletionResponseInner) -> Self {
        Self {
            return_code: Some(response.return_code.clone()),
            reason_code: response.reason_code.clone(),
            return_text: response.return_text.clone(),
            response_code: Some(response.response_code.clone()),
            error_information: response.error_information.clone(),
        }
    }
}

// =============================================================================
// REFUND REQUEST
// =============================================================================

/// Trace numbers carried in the Refund request body.
#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftRefundTraceNumbers {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authorization_number: Option<String>,
    #[serde(rename = "RetrievalREFNumber", skip_serializing_if = "Option::is_none")]
    pub retrieval_ref_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_trace_number: Option<String>,
}

/// Inner fields shared by creditrefund and debitrefund requests.
#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftRefundInner {
    pub misc_amounts_balances: WorldpayraftAmounts,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) account_codes_and_data: Option<WorldpayraftRefundAccountData>,
    pub card_info: WorldpayraftCardInfo<DefaultPCIHolder>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal_data: Option<WorldpayraftTerminalData>,
    #[serde(rename = "E-commerceData", skip_serializing_if = "Option::is_none")]
    pub ecommerce_data: Option<WorldpayraftAuthorizeEcommerceData>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proc_flags_indicators: Option<WorldpayraftProcFlags>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference_trace_numbers: Option<WorldpayraftRefundTraceNumbers>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authorization_type: Option<WorldpayraftAuthorizationType>,
    #[serde(rename = "WorldPayMerchantID")]
    pub world_pay_merchant_id: Secret<String>,
    #[serde(rename = "APITransactionID")]
    pub api_transaction_id: String,
    pub local_date_time: String,
    #[serde(rename = "STPData")]
    pub stp_data: WorldpayraftStpData,
}

/// Outer wrapper for refund requests.
///
/// Credit: `{ "creditrefund": { ... } }` → POST /credit/refund
/// Debit:  `{ "debitrefund": { ... } }` → POST /debit/refund
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum WorldpayraftRefundRequest {
    Credit {
        creditrefund: WorldpayraftRefundInner,
    },
    Debit {
        debitrefund: WorldpayraftRefundInner,
    },
}

// =============================================================================
// REFUND RESPONSE
// =============================================================================

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftRefundResponseTraceNumbers {
    pub authorization_number: Option<String>,
    #[serde(rename = "RetrievalREFNumber")]
    pub retrieval_ref_number: Option<String>,
    #[serde(rename = "TransactionLinkID")]
    pub transaction_link_id: Option<String>,
}

/// Inner fields shared by creditrefundresponse and debitrefundresponse.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftRefundResponseInner {
    pub return_code: String,
    pub reason_code: Option<String>,
    pub return_text: Option<String>,
    pub response_code: String,
    pub error_information: Option<WorldpayraftErrorInformation>,
    #[serde(rename = "APITransactionID")]
    pub api_transaction_id: Option<String>,
    pub reference_trace_numbers: Option<WorldpayraftRefundResponseTraceNumbers>,
}

impl From<&WorldpayraftRefundResponseInner> for WorldpayraftErrorResponse {
    fn from(response: &WorldpayraftRefundResponseInner) -> Self {
        Self {
            return_code: Some(response.return_code.clone()),
            reason_code: response.reason_code.clone(),
            return_text: response.return_text.clone(),
            response_code: Some(response.response_code.clone()),
            error_information: response.error_information.clone(),
        }
    }
}

/// Outer wrapper for refund responses.
#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WorldpayraftRefundResponse {
    Credit {
        creditrefundresponse: WorldpayraftRefundResponseInner,
    },
    Debit {
        debitrefundresponse: WorldpayraftRefundResponseInner,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftVoidPCResponseInner {
    pub(super) return_code: String,
    reason_code: Option<String>,
    return_text: Option<String>,
    pub(super) response_code: Option<String>,
    error_information: Option<WorldpayraftErrorInformation>,
    #[serde(rename = "APITransactionID")]
    pub(super) api_transaction_id: Option<String>,
}

impl From<&WorldpayraftVoidPCResponseInner> for WorldpayraftErrorResponse {
    fn from(response: &WorldpayraftVoidPCResponseInner) -> Self {
        Self {
            return_code: Some(response.return_code.clone()),
            reason_code: response.reason_code.clone(),
            return_text: response.return_text.clone(),
            response_code: response.response_code.clone(),
            error_information: response.error_information.clone(),
        }
    }
}
