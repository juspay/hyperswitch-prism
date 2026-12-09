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
        Authorize, Capture, GetBatch, IncrementalAuthorization, PSync, Refund, RepeatPayment,
        SettleBatch, SetupMandate, Void, VoidPC, VoidPostRefund,
    },
    connector_types::{
        AdditionalConnectorDetails, MandateReference, MandateReferenceId, PaymentFlowData,
        PaymentVoidData, PaymentsAuthorizeData, PaymentsCancelPostCaptureData, PaymentsCaptureData,
        PaymentsIncrementalAuthorizationData, PaymentsResponseData, PaymentsSyncData,
        RefundFlowData, RefundVoidPostRefundData, RefundsData, RefundsResponseData,
        RepeatPaymentData, ResponseId, SetupMandateRequestData,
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
    settlement::settlement_types::{
        BatchSettlementStatus, BatchTotalsSummary, GetBatchRequest, GetBatchResponse,
        SettleBatchRequest, SettleBatchResponse, SettlementFlowData, SettlementTotals,
        SettlementTotalsEntry,
    },
    utils::{get_card_issuer, CardIssuer},
};
use error_stack::ResultExt;
use hyperswitch_masking::{PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use crate::connectors::worldpayraft::WorldpayraftRouterData;

// =============================================================================
// CONSTANTS
// =============================================================================

/// Card type identifier as received in PaymentMethodData (case-insensitive comparison via eq_ignore_ascii_case).
pub(super) const CARD_TYPE_DEBIT: &str = "debit";

const RETURN_CODE_SUCCESS: &str = "0000";
const RESPONSE_CODE_SUCCESS: &str = "000";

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
// SHARED HELPERS
// =============================================================================

fn resolve_card_network(network: Option<CardNetwork>, pan: &str) -> Option<CardNetwork> {
    network.or_else(|| match get_card_issuer(pan).ok()? {
        CardIssuer::Visa => Some(CardNetwork::Visa),
        CardIssuer::Master => Some(CardNetwork::Mastercard),
        CardIssuer::Discover => Some(CardNetwork::Discover),
        CardIssuer::AmericanExpress => Some(CardNetwork::AmericanExpress),
        _ => None,
    })
}

fn is_debit_card_type(card_type: Option<&str>) -> bool {
    card_type.is_some_and(|card_type| card_type.eq_ignore_ascii_case(CARD_TYPE_DEBIT))
}

/// Returns true when the payment method data indicates a debit card.
/// Includes raw cards, no-CVC cards, and cards carrying a network transaction reference.
pub fn is_debit_card<T: PaymentMethodDataTypes>(
    payment_method_data: &PaymentMethodData<T>,
) -> bool {
    match payment_method_data {
        PaymentMethodData::Card(c) => c
            .card_type
            .as_deref()
            .map(|t| t.eq_ignore_ascii_case(CARD_TYPE_DEBIT))
            .unwrap_or(false),
        PaymentMethodData::CardWithNoCvc(c) => c
            .card_type
            .as_deref()
            .map(|t| t.eq_ignore_ascii_case(CARD_TYPE_DEBIT))
            .unwrap_or(false),
        PaymentMethodData::CardDetailsForNetworkTransactionId(card) => {
            is_debit_card_type(card.card_type.as_deref())
        }
        _ => false,
    }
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

/// `ReversalAdviceReasonCd` values per the RAFT spec.
/// Use `NormalReversal` for merchant-initiated voids; `CustomerCancel` when
/// the cancellation_reason field is populated.
#[derive(Debug, Clone, Copy, Serialize)]
pub enum WorldpayraftReversalAdviceReasonCode {
    /// 000 — Normal Reversal (merchant void)
    #[serde(rename = "000")]
    NormalReversal,
    /// 006 — Customer Cancel
    #[serde(rename = "006")]
    CustomerCancel,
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
}

impl TryFrom<&ConnectorSpecificConfig> for WorldpayraftAuthType {
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Worldpayraft {
                license,
                merchant_id,
                ..
            } => Ok(Self {
                license: license.to_owned(),
                merchant_id: merchant_id.to_owned(),
            }),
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

    pub(super) fn error_response_if_failed(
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

/// Descriptions for the response codes documented by Worldpay RAFT.
/// Unknown codes remain declines, as required by the RAFT specification.
fn worldpayraft_response_code_message(code: &str) -> Option<&'static str> {
    const RESPONSE_CODES: &[(&str, &str)] = &[
        ("000", "APPROVE"),
        ("001", "REFER TO ISSUER"),
        ("002", "VOID UNSUCCESSFUL"),
        ("003", "HONOR WITH ID"),
        ("004", "CARD EXPIRED"),
        ("005", "DO NOT HONOR"),
        ("006", "PIN TRY LIMIT EXCEEDED"),
        ("007", "INVALID MERCHANT ID"),
        ("008", "INVALID AMOUNT"),
        ("009", "INVALID ACCOUNT"),
        ("010", "PARTIAL APPROVAL"),
        ("011", "INVALID TRANSACTION"),
        ("012", "INVALID PIN"),
        ("013", "INVALID CARD SECURITY CODE"),
        ("014", "NETWORK UNAVAILABLE"),
        ("015", "INVALID CURRENCY CODE"),
        ("016", "DECLINE - PICK UP CARD"),
        ("017", "DECLINE - PICK UP CARD - FRAUD"),
        ("018", "INVALID CARD NUMBER"),
        ("019", "SUSPECTED FRAUD - CALL CENTER"),
        ("020", "RESTRICTED CARD"),
        ("021", "DECLINE - PICK UP LOST CARD"),
        ("022", "DECLINE - PICK UP STOLEN CARD"),
        ("023", "DECLINED - OVER LIMIT - ACCOUNT"),
        ("024", "INVALID TERMINAL ID"),
        ("025", "DO NOT HONOR - SUSPECTED FRAUD"),
        ("026", "EXCEEDS WITHDRAWAL LIMIT"),
        ("027", "NO DATA AVAILABLE"),
        ("028", "SECURITY VIOLATION"),
        ("029", "ORIGINAL AMOUNT INCORRECT"),
        ("030", "FORMAT ERROR"),
        ("031", "EXCEEDS WITHDRAWAL COUNT LIMIT"),
        ("032", "HARD CAPTURE"),
        ("033", "RESPONSE RECEIVED TOO LATE"),
        ("034", "UNABLE TO ROUTE TRANSACTION"),
        ("035", "DECLINED - TRANSACTION IN VIOLATION OF LAW"),
        ("036", "DUPLICATE REQUEST"),
        ("037", "DUPLICATE REVERSAL"),
        ("038", "NO SUCH ISSUER"),
        ("039", "INSUFFICIENT FUNDS"),
        ("040", "EXCEEDS PURCHASE LIMITS"),
        ("041", "RE-ENTER"),
        ("042", "CALL CENTER"),
        ("043", "ENTER DOB AND RE-SEND"),
        ("044", "CAN'T CONVERT CHECK"),
        ("045", "INVALID DATE"),
        ("046", "CRYPTOGRAPHIC ERROR FOUND IN PIN OR CVV"),
        ("047", "TIME LIMIT FOR A PRE-AUTH IS TOO LONG"),
        ("048", "SYSTEM MALFUNCTION"),
        ("049", "PIN MISSING"),
        ("050", "SWITCH COMMUNICATION ERROR"),
        ("051", "UNABLE TO LOCATE A MATCHING ORIGINAL TRANSACTION"),
        ("052", "CARD NOT ACTIVATED YET"),
        ("053", "CARD ALREADY ACTIVATED"),
        ("054", "VELOCITY: EXCEEDS COUNT"),
        ("055", "VELOCITY: EXCEEDS AMOUNT"),
        ("056", "VELOCITY: EXCEEDS COUNT AND AMOUNT"),
        ("057", "VELOCITY: VELOCITY NEGATIVE"),
        ("058", "VELOCITY: VELOCITY FRAUD RECORD"),
        ("059", "VELOCITY: NO ZIP CODE MATCH"),
        ("060", "CARD ESCHEATED"),
        ("061", "MERCHANT DEPLETED"),
        ("062", "FRAUD SYSTEM DETECTED UNUSUAL ACTIVITY"),
        ("063", "EMV MISSING OR INVALID TAG DATA"),
        ("064", "LINE TYPE NOT VALID FOR THIS TERMINAL"),
        ("065", "DECRYPTION/TOKENIZATION ERROR"),
        ("066", "REGISTRATION EVENT"),
        ("067", "APPLICATION TRANSACTION COUNTER ERROR"),
        ("068", "CARDHOLDER VERIFICATION FAILURE - TVR"),
        ("069", "ERROR IDENTIFYING CHIP APPLICATION"),
        ("070", "MAC NOT DETECTED"),
        ("071", "INTERNAL MAC PROCESSING ERROR"),
        ("072", "INVALID MAC DETECTED"),
        ("073", "DECRYPTION NOT POSSIBLE - MERCHANT"),
        ("074", "DECRYPTION NOT POSSIBLE - WORLDPAY"),
        ("075", "PROBLEM CALLING ENCRYPTION"),
        ("076", "MALFORMED MESSAGE RECEIVED"),
        ("077", "POSSIBLE DECRYPTION FAILURE"),
        ("078", "DETOKENIZATION FAILED"),
        ("079", "LOW TOKEN CONVERSION ERROR"),
        ("080", "RESERVED"),
        (
            "100",
            "IDEMPOTENCY DETECTED A DUPLICATE REQUEST BUT THERE WAS A MESSAGE TYPE MISMATCH BETWEEN WHAT IT LOCATED AND WHAT WAS SENT IN.",
        ),
        (
            "101",
            "A REQUEST FOR PINLESS CONVERSION FAILED TO FIND A VALID ROUTING OPTION.",
        ),
        ("102", "ACCOUNT CLOSED"),
        ("103", "TRANSACTION FEE NOT PERMITTED OR INVALID"),
        ("104", "CASH BACK REQUEST EXCEEDS ISSUER LIMIT"),
        ("105", "UNABLE TO LOCATE PREVIOUS TRANSACTION"),
        ("106", "PREVIOUS TRANSACTION LOCATED, BUT DATA INCONSISTENT"),
        ("107", "DECLINED FIRST USE OF CARD"),
        ("108", "TRANSACTION AMOUNT EXCEEDS PREAUTHORIZED AMOUNT"),
        ("109", "STOP PAYMENT ORDER"),
        ("110", "EXPIRATION DATE MISMATCH"),
        ("111", "STALE DATED TRANSACTION"),
        ("112", "INVALID ADDRESS VERIFICATION INFORMATION"),
        ("113", "CUTOFF IS IN PROGRESS"),
        ("114", "REQUEST IN PROGRESS"),
        ("115", "INFORMATION NOT ON FILE"),
        ("116", "TOKEN LOOKUP FAILURE"),
        ("117", "CARDHOLDER DOES NOT PARTICIPATE IN ATTEMPTED PRODUCT"),
        ("118", "SPECIAL CONDITIONS"),
        ("550", "TRANSACTION DECLINED BY FRAUDSIGHT"),
    ];

    RESPONSE_CODES
        .iter()
        .find_map(|(response_code, message)| (*response_code == code).then_some(*message))
}

// =============================================================================
// SHARED HELPERS
// =============================================================================

/// Returns the current UTC datetime formatted as "YYYY-MM-DDTHH:MM:SS".
fn get_local_datetime() -> String {
    let now = common_utils::date_time::now().assume_utc();
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second(),
    )
}

/// Truncates a string to at most 16 characters (APITransactionID max length).
fn truncate_api_transaction_id(id: &str) -> String {
    id.chars().take(16).collect()
}

/// Routing context retained separately from Worldpay's opaque RAFTTransactionID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorldpayraftTransactionType {
    Credit,
    Debit,
}

impl WorldpayraftTransactionType {
    pub(super) fn is_debit(self) -> bool {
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

fn map_payment_status(return_code: &str, response_code: &str) -> bool {
    return_code == RETURN_CODE_SUCCESS && response_code == RESPONSE_CODE_SUCCESS
}

pub(super) fn psync_recovered_status(
    current_status: AttemptStatus,
    return_code: &str,
    response_code: &str,
    auto_capture: bool,
) -> Option<AttemptStatus> {
    let is_pre_authorization = matches!(
        current_status,
        AttemptStatus::Pending | AttemptStatus::Started | AttemptStatus::AuthenticationPending
    );
    (is_pre_authorization && map_payment_status(return_code, response_code))
        .then(|| payment_status(return_code, response_code, auto_capture))
}

fn payment_status(return_code: &str, response_code: &str, auto_capture: bool) -> AttemptStatus {
    match (return_code, response_code, auto_capture) {
        ("0000", "000", true) => AttemptStatus::Charged,
        ("0000", "000", false) => AttemptStatus::Authorized,
        _ => AttemptStatus::Failure,
    }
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
struct WorldpayraftCreditAccountData {
    from_account_selected: WorldpayraftAccountType,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct WorldpayraftRefundAccountData {
    to_account_selected: WorldpayraftAccountType,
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
enum WorldpayraftPaymentKind {
    OneOff,
    InitialStoredCredential,
    StoredCredentialCit,
    Mit,
}

impl WorldpayraftPaymentKind {
    fn for_authorize<T: PaymentMethodDataTypes>(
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
struct WorldpayraftPosData {
    terminal_data: WorldpayraftTerminalData,
    ecommerce_data: Option<WorldpayraftEcommerceData>,
    proc_flags: Option<WorldpayraftProcFlags>,
}

impl WorldpayraftPosData {
    fn for_wallet(wallet: &WorldpayraftWalletData) -> Self {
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

    fn for_initial_wallet_cof(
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

    fn for_credit(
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

    fn for_debit(auto_capture: bool) -> Self {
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

fn validate_stored_card_network(
    network: Option<&CardNetwork>,
    category: Option<&MitCategory>,
    network_transaction_id: Option<&str>,
) -> Result<(), error_stack::Report<errors::IntegrationError>> {
    // An old Worldpay token can still be charged as unscheduled COF without
    // metadata. A category or network reference needs an explicit brand.
    if network.is_none() && (category.is_some() || network_transaction_id.is_some()) {
        return Err(errors::IntegrationError::MissingRequiredField {
            field_name: "payment_method_data.card.card_network",
            context: errors::IntegrationErrorContext {
                additional_context: Some("Card network is required for the RAFT payment category or network transaction reference".to_string()),
                ..Default::default()
            },
        }.into());
    }
    Ok(())
}

fn validate_partial_approval(
    enabled: Option<bool>,
) -> Result<(), error_stack::Report<errors::IntegrationError>> {
    if enabled != Some(true) {
        return Ok(());
    }

    Err(errors::IntegrationError::NotSupported {
        message: "Partial approvals".to_string(),
        connector: "worldpayraft",
        context: errors::IntegrationErrorContext {
            additional_context: Some(
                "enable_partial_authorization is true, but the Worldpay RAFT connector does not handle partially approved amounts".to_string(),
            ),
            ..Default::default()
        },
    }
    .into())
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
    fn into_completion(self, has_original_amount: bool) -> WorldpayraftCompletionProcFlags {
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
    fn for_mit(
        network: Option<&CardNetwork>,
        transaction_id: Option<String>,
        category: Option<&MitCategory>,
    ) -> Self {
        let reason = (category == Some(&MitCategory::Resubmission))
            .then(|| WorldpayraftSubsequentTransactionReasonCode::Resubmission.to_string());
        Self::for_transaction(network, transaction_id, reason)
    }

    fn for_transaction(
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
    fn network_transaction_id(&self) -> Option<String> {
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

impl WorldpayraftConnectorMetadata {
    pub(super) fn transaction_type(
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

    fn trace_numbers(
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

    fn from_authorize_response<T: PaymentMethodDataTypes>(
        request: &PaymentsAuthorizeData<T>,
        brand_data: &WorldpayraftBrandSpecificData,
        trace: Option<&WorldpayraftResponseTraceNumbers>,
    ) -> Self {
        let mut metadata =
            Self::try_from(request.connector_feature_data.as_ref()).unwrap_or_default();
        let wallet = match &request.payment_method_data {
            PaymentMethodData::Wallet(wallet) => WorldpayraftWalletData::try_from(wallet).ok(),
            _ => None,
        };
        let network = WorldpayraftCardNetwork::from(&request.payment_method_data).0;
        let kind = WorldpayraftPaymentKind::for_authorize(
            request,
            request.is_stored_credential.unwrap_or(false),
        );
        let pos = if let Some(wallet) = &wallet {
            WorldpayraftPosData::for_wallet(wallet)
        } else if is_debit_card(&request.payment_method_data) {
            WorldpayraftPosData::for_debit(request.is_auto_capture())
        } else {
            WorldpayraftPosData::for_credit(
                request.money.amount(),
                network.as_ref(),
                request.mit_category.as_ref(),
                kind,
                request.request_incremental_authorization == Some(true),
                matches!(
                    &request.payment_method_data,
                    PaymentMethodData::NetworkToken(_)
                ),
            )
        };
        metadata.transaction_type = Some(if is_debit_card(&request.payment_method_data) {
            WorldpayraftTransactionType::Debit
        } else {
            WorldpayraftTransactionType::Credit
        });
        metadata.set_authorization(&request.money, pos, brand_data, trace);
        metadata
    }

    fn from_repeat_payment_response<T: PaymentMethodDataTypes>(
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
struct WorldpayraftNetworkReference<'a> {
    network_transaction_id: Option<&'a str>,
    transaction_link_id: Option<&'a str>,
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

fn connector_mandate_reference(token: String) -> Box<MandateReference> {
    Box::new(MandateReference {
        connector_mandate_id: Some(token),
        payment_method_id: None,
        connector_mandate_request_reference_id: None,
        mandate_metadata: None,
    })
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
    account_codes_and_data: Option<WorldpayraftCreditAccountData>,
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
    reference_trace_numbers: Option<WorldpayraftCardAuthTraceNumbers>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user_defined_data: Option<WorldpayraftUserDefinedData>,
    #[serde(flatten)]
    pub brand_specific_data: WorldpayraftBrandSpecificData,
    #[serde(rename = "WorldPayMerchantID")]
    pub world_pay_merchant_id: Secret<String>,
    #[serde(rename = "APITransactionID")]
    pub api_transaction_id: String,
    pub local_date_time: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct WorldpayraftUserDefinedData {
    #[serde(skip_serializing_if = "Option::is_none")]
    user_data1: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user_data2: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user_data3: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct WorldpayraftCardAuthTraceNumbers {
    #[serde(rename = "EconomicallyRelatedLinkID")]
    economically_related_link_id: String,
}

fn mastercard_cof_trace_numbers(
    network: Option<&CardNetwork>,
    is_mit: bool,
    transaction_link_id: Option<&str>,
) -> Result<Option<WorldpayraftCardAuthTraceNumbers>, error_stack::Report<errors::IntegrationError>>
{
    if !is_mit
        || !matches!(
            network,
            Some(CardNetwork::Mastercard | CardNetwork::Maestro)
        )
    {
        return Ok(None);
    }
    let link_id = transaction_link_id
        .filter(|id| !id.trim().is_empty())
        .ok_or_else(missing_field_err("mandate_reference.transaction_link_id"))?;
    Ok(Some(WorldpayraftCardAuthTraceNumbers {
        economically_related_link_id: link_id.to_owned(),
    }))
}

fn validate_worldpayraft_user_data(
    field_name: &str,
    value: Option<&str>,
    max_length: usize,
) -> Result<(), error_stack::Report<errors::IntegrationError>> {
    let Some(value) = value else {
        return Ok(());
    };
    let received_length = value.chars().count();
    if received_length > max_length {
        return Err(errors::IntegrationError::MaxFieldLengthViolated {
            connector: "worldpayraft".to_string(),
            field_name: field_name.to_string(),
            max_length,
            received_length,
            context: errors::IntegrationErrorContext {
                suggested_action: Some(format!(
                    "Shorten {field_name} to {max_length} characters or fewer."
                )),
                doc_url: Some(
                    "https://docs.worldpay.com/api-specification/native-raft/credit#/rest/api-endpoints/credit/credit-authorization"
                        .to_string(),
                ),
                additional_context: Some(format!(
                    "Worldpay RAFT limits {field_name} to {max_length} characters; the supplied value has {received_length}."
                )),
            },
        }
        .into());
    }
    Ok(())
}

fn get_worldpayraft_user_defined_data(
    additional_details: Option<&AdditionalConnectorDetails>,
) -> Result<Option<WorldpayraftUserDefinedData>, error_stack::Report<errors::IntegrationError>> {
    let Some(additional_details) = additional_details else {
        return Ok(None);
    };
    let user_data1 = additional_details.user_data1.as_deref();
    let user_data2 = additional_details.user_data2.as_deref();
    let user_data3 = additional_details.user_data3.as_deref();
    validate_worldpayraft_user_data("UserData1", user_data1, 35)?;
    validate_worldpayraft_user_data("UserData2", user_data2, 20)?;
    validate_worldpayraft_user_data("UserData3", user_data3, 20)?;

    let data = WorldpayraftUserDefinedData {
        user_data1: user_data1.map(str::to_owned),
        user_data2: user_data2.map(str::to_owned),
        user_data3: user_data3.map(str::to_owned),
    };
    Ok(
        (data.user_data1.is_some() || data.user_data2.is_some() || data.user_data3.is_some())
            .then_some(data),
    )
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
    fn connector_transaction_id(&self) -> Option<String> {
        self.raft_transaction_id
            .clone()
            .filter(|id| !id.trim().is_empty())
    }

    pub(super) fn stored_trace_numbers(&self) -> Option<WorldpayraftStoredTraceNumbers> {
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

// =============================================================================
// TryFrom: RouterDataV2 → WorldpayraftAuthorizeRequest<T>
// =============================================================================

/// Card credentials shared by Authorize and RepeatPayment; CVV is handled only for CITs.
struct CardFields<T: PaymentMethodDataTypes> {
    pan: WorldpayraftAuthorizePan<T>,
    expiration_date: Secret<String>,
    is_debit: bool,
    network: Option<CardNetwork>,
}

struct WorldpayraftWalletData {
    card_number: cards::CardNumber,
    expiration_date: Secret<String>,
    network: CardNetwork,
    ecommerce_indicator: String,
    cryptogram: Secret<String>,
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

fn wallet_decryption_required(wallet_name: &str) -> error_stack::Report<errors::IntegrationError> {
    errors::IntegrationError::InvalidWalletToken {
        wallet_name: wallet_name.to_string(),
        context: errors::IntegrationErrorContext {
            additional_context: Some(
                "Worldpay RAFT requires the decrypted DPAN, expiry, and cryptogram".to_string(),
            ),
            suggested_action: Some(
                "Enable Hyperswitch decryption for this wallet before calling Prism".to_string(),
            ),
            ..Default::default()
        },
    }
    .into()
}

/// Follow-up wallet transactions identify the original payment by its DPAN and
/// expiry. The authorization cryptogram is single-use and is not sent again.
fn wallet_card_fields_for_followup(
    wallet: &WalletData,
) -> Result<CardFields<DefaultPCIHolder>, error_stack::Report<errors::IntegrationError>> {
    let (card_number, expiry_year, expiry_month, card_type, network) = match wallet {
        WalletData::ApplePay(apple_pay) => match &apple_pay.payment_data {
            ApplePayPaymentData::Decrypted(data) => (
                &data.application_primary_account_number,
                &data.application_expiration_year,
                &data.application_expiration_month,
                Some(&apple_pay.payment_method.pm_type),
                apple_pay.payment_method.network.as_str(),
            ),
            ApplePayPaymentData::Encrypted(_) => {
                return Err(wallet_decryption_required_for_followup("Apple Pay"))
            }
        },
        WalletData::GooglePay(google_pay) => match &google_pay.tokenization_data {
            GpayTokenizationData::Decrypted(data) => (
                &data.application_primary_account_number,
                &data.card_exp_year,
                &data.card_exp_month,
                None,
                google_pay.info.card_network.as_str(),
            ),
            GpayTokenizationData::Encrypted(_) => {
                return Err(wallet_decryption_required_for_followup("Google Pay"))
            }
        },
        _ => {
            return Err(errors::IntegrationError::NotSupported {
                message: "Only decrypted Apple Pay and Google Pay wallets are supported for Worldpay RAFT follow-up transactions".to_string(),
                connector: "worldpayraft",
                context: Default::default(),
            }
            .into())
        }
    };
    let card = CardWithNoCvc {
        card_number: card_number.clone(),
        card_exp_year: expiry_year.clone(),
        card_exp_month: expiry_month.clone(),
        card_network: match network.to_ascii_lowercase().as_str() {
            "visa" => Some(CardNetwork::Visa),
            "mastercard" => Some(CardNetwork::Mastercard),
            "discover" => Some(CardNetwork::Discover),
            "amex" | "americanexpress" | "american express" => Some(CardNetwork::AmericanExpress),
            _ => None,
        },
        card_type: card_type.cloned(),
        ..Default::default()
    };
    CardFields::try_from(&card)
}

fn card_fields_for_followup(
    payment_method: &PaymentMethodData<DefaultPCIHolder>,
) -> Result<CardFields<DefaultPCIHolder>, error_stack::Report<errors::IntegrationError>> {
    match payment_method {
        PaymentMethodData::Wallet(wallet) => wallet_card_fields_for_followup(wallet),
        _ => CardFields::try_from(payment_method),
    }
}

fn wallet_decryption_required_for_followup(
    wallet_name: &str,
) -> error_stack::Report<errors::IntegrationError> {
    errors::IntegrationError::InvalidWalletToken {
        wallet_name: wallet_name.to_string(),
        context: errors::IntegrationErrorContext {
            additional_context: Some(
                "Worldpay RAFT follow-up transactions require the decrypted wallet DPAN and expiry"
                    .to_string(),
            ),
            suggested_action: Some(
                "Provide decrypted wallet card details for the follow-up request".to_string(),
            ),
            ..Default::default()
        },
    }
    .into()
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

fn network_token_expiry(
    token: &NetworkTokenData,
) -> Result<Secret<String>, error_stack::Report<errors::IntegrationError>> {
    let year = token.get_token_expiry_year_2_digit()?;
    let token_month = token.get_network_token_expiry_month();
    let invalid_month = || errors::IntegrationError::InvalidDataFormat {
        field_name: "payment_method_data.network_token.token_exp_month",
        context: errors::IntegrationErrorContext {
            additional_context: Some("Expected a month from 01 through 12".to_string()),
            ..Default::default()
        },
    };
    let month = token_month
        .peek()
        .parse::<u8>()
        .change_context(invalid_month())?;
    let month =
        cards::validate::CardExpirationMonth::try_from(month).change_context(invalid_month())?;
    Ok(Secret::new(format!(
        "{}{}",
        year.peek(),
        month.two_digits()
    )))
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
        let router_data = &item.router_data;

        let auth = WorldpayraftAuthType::try_from(&router_data.connector_config)?;

        let transaction_amount = item
            .connector
            .amount_converter
            .convert(&router_data.request.money)
            .change_context(errors::IntegrationError::AmountConversionFailed {
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT requires the payment amount in major currency units (e.g. USD dollars)".to_string(),
                    ),
                    ..Default::default()
                },
            })?;

        let request = &router_data.request;
        let network_token = match &request.payment_method_data {
            PaymentMethodData::NetworkToken(token) => Some(token),
            PaymentMethodData::Card(_)
            | PaymentMethodData::CardWithNoCvc(_)
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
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
        let wallet = match &request.payment_method_data {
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
            (None, None) => CardFields::try_from(&request.payment_method_data)?,
        };
        let is_debit = card.is_debit;
        let user_defined_data =
            get_worldpayraft_user_defined_data(request.additional_connector_details.as_ref())?;
        let is_auto_capture = request.is_auto_capture();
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
        let mandate = request
            .mandate_id
            .as_ref()
            .and_then(|id| id.mandate_reference_id.as_ref());
        let network_reference = WorldpayraftNetworkReference::try_from(mandate)?;
        let network_transaction_id = network_reference.network_transaction_id;
        let kind = WorldpayraftPaymentKind::for_authorize(
            request,
            request.is_stored_credential.unwrap_or(false),
        );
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
        let card_verification_data = match &request.payment_method_data {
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
                    request.mit_category.as_ref(),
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
                request.mit_category.as_ref(),
                network_transaction_id,
            )?;
            WorldpayraftPosData::for_credit(
                request.money.amount(),
                network.as_ref(),
                request.mit_category.as_ref(),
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
            request.authentication_data.as_ref(),
            network.as_ref(),
            wallet
                .as_ref()
                .map(|wallet| wallet.ecommerce_indicator.as_str()),
        )?;
        let card_payment_with_three_ds_auth_type = router_data.resource_common_data.is_three_ds()
            && matches!(
                &request.payment_method_data,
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
                request.mit_category.as_ref(),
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
            let billing = router_data
                .resource_common_data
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

        let payment_id = router_data
            .resource_common_data
            .connector_request_reference_id
            .as_str();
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
        let (is_debit, inner) = match &item.response {
            WorldpayraftAuthorizeResponse::Credit { creditauthresponse } => {
                (false, creditauthresponse)
            }
            WorldpayraftAuthorizeResponse::Debit {
                debitpreauthresponse,
            } => (true, debitpreauthresponse),
            WorldpayraftAuthorizeResponse::CreditPurchase {
                creditpurchaseresponse,
            } => (false, creditpurchaseresponse),
            WorldpayraftAuthorizeResponse::DebitPurchase {
                debitpurchaseresponse,
            } => (true, debitpurchaseresponse),
        };

        let status = payment_status(
            inner.return_code.as_str(),
            inner.response_code.as_str(),
            item.router_data.request.is_auto_capture(),
        );

        let connector_transaction_id = inner
            .reference_trace_numbers
            .as_ref()
            .and_then(WorldpayraftResponseTraceNumbers::connector_transaction_id);

        let metadata = WorldpayraftConnectorMetadata::from_authorize_response(
            &item.router_data.request,
            &inner.brand_specific_data,
            inner.reference_trace_numbers.as_ref(),
        );
        let connector_metadata = serde_json::to_value(&metadata).change_context(
            errors::ConnectorError::response_handling_failed(item.http_code),
        )?;
        let mandate_reference = inner
            .encryption_token_data
            .as_ref()
            .and_then(|data| data.tokenized_pan.clone())
            .map(connector_mandate_reference);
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
                mandate_reference,
                connector_metadata: Some(connector_metadata),
                network_txn_id: inner.brand_specific_data.network_transaction_id(),
                network_txn_link_id: inner
                    .reference_trace_numbers
                    .as_ref()
                    .and_then(|trace| trace.transaction_link_id.clone()),
                connector_response_reference_id: inner.api_transaction_id.clone(),
                incremental_authorization_allowed: item
                    .router_data
                    .request
                    .request_incremental_authorization
                    .filter(|requested| *requested)
                    .map(|_| !is_debit && status == AttemptStatus::Authorized),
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
// PAYMENT SYNC: REPLAY THE ORIGINAL CREDIT AUTHORIZATION OR PURCHASE
// =============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftSyncInner {
    misc_amounts_balances: WorldpayraftAmounts,
    #[serde(rename = "WorldPayMerchantID")]
    world_pay_merchant_id: Secret<String>,
    #[serde(rename = "APITransactionID")]
    api_transaction_id: String,
    local_date_time: String,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum WorldpayraftSyncRequest {
    Credit {
        creditauth: WorldpayraftSyncInner,
    },
    CreditPurchase {
        creditpurchase: WorldpayraftSyncInner,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WorldpayraftSyncResponse {
    Credit {
        creditauthresponse: WorldpayraftCardAuthResponseInner,
    },
    CreditPurchase {
        creditpurchaseresponse: WorldpayraftCardAuthResponseInner,
    },
}

pub(super) fn sync_api_transaction_id(
    original_reference: &str,
) -> Result<String, error_stack::Report<errors::IntegrationError>> {
    if original_reference.trim().is_empty() {
        return Err(errors::IntegrationError::MissingRequiredField {
            field_name: "merchant_transaction_id",
            context: errors::IntegrationErrorContext {
                additional_context: Some(
                    "Worldpay RAFT payment sync requires the original merchant_transaction_id to reconstruct APITransactionID".to_string(),
                ),
                ..Default::default()
            },
        }
        .into());
    }
    // Use the same original merchant reference and truncation as Authorize and RepeatPayment.
    Ok(truncate_api_transaction_id(original_reference))
}

pub(super) fn is_sync_debit(
    card_type: Option<&CardType>,
    transaction_type: Option<WorldpayraftTransactionType>,
) -> bool {
    matches!(card_type, Some(CardType::Debit))
        || transaction_type == Some(WorldpayraftTransactionType::Debit)
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayraftRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for WorldpayraftSyncRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: WorldpayraftRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let request = &item.router_data.request;
        let api_transaction_id = sync_api_transaction_id(
            &item
                .router_data
                .resource_common_data
                .connector_request_reference_id,
        )?;
        // The sync request carries the attempt's card type independently of response metadata,
        // so a timed-out debit authorization is rejected before a credit replay is constructed.
        let metadata =
            WorldpayraftConnectorMetadata::try_from(request.connector_feature_data.as_ref())?;
        let is_debit = is_sync_debit(request.card_type.as_ref(), metadata.transaction_type);
        if is_debit {
            return Err(errors::IntegrationError::NotSupported {
                message: "Payment sync for debit transactions is not supported".into(),
                connector: "worldpayraft",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT payment sync supports only credit authorization/purchase replay".into(),
                    ),
                    ..Default::default()
                },
            }
            .into());
        }
        let is_credit = matches!(request.card_type.as_ref(), Some(CardType::Credit))
            || metadata.transaction_type == Some(WorldpayraftTransactionType::Credit);
        if !is_credit {
            return Err(errors::IntegrationError::MissingRequiredField {
                field_name: "payment_method_type",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT cannot safely replay payment sync without knowing whether the original authorization was credit or debit".into(),
                    ),
                    ..Default::default()
                },
            }
            .into());
        }
        let auth = WorldpayraftAuthType::try_from(&item.router_data.connector_config)?;
        let transaction_amount = item
            .connector
            .amount_converter
            .convert(&request.money)
            .change_context(errors::IntegrationError::AmountConversionFailed {
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT payment sync requires the original transaction amount in major currency units".to_string(),
                    ),
                    ..Default::default()
                },
            })?;
        let inner = WorldpayraftSyncInner {
            misc_amounts_balances: WorldpayraftAmounts { transaction_amount },
            world_pay_merchant_id: auth.merchant_id,
            api_transaction_id,
            local_date_time: get_local_datetime(),
        };
        Ok(match request.is_auto_capture() {
            true => Self::CreditPurchase {
                creditpurchase: inner,
            },
            false => Self::Credit { creditauth: inner },
        })
    }
}

impl TryFrom<ResponseRouterData<WorldpayraftSyncResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<WorldpayraftSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let (auto_capture, inner) = match item.response {
            WorldpayraftSyncResponse::Credit { creditauthresponse } => (false, creditauthresponse),
            WorldpayraftSyncResponse::CreditPurchase {
                creditpurchaseresponse,
            } => (true, creditpurchaseresponse),
        };
        let mut router_data = item.router_data;
        let recovered_status = psync_recovered_status(
            router_data.resource_common_data.status,
            &inner.return_code,
            &inner.response_code,
            auto_capture,
        );
        let existing_connector_transaction_id = match &router_data.request.connector_transaction_id
        {
            ResponseId::ConnectorTransactionId(id) if !id.trim().is_empty() => Some(id.clone()),
            _ => None,
        };
        let Some(status) = recovered_status else {
            let metadata = WorldpayraftConnectorMetadata::try_from(
                router_data.request.connector_feature_data.as_ref(),
            )
            .change_context(errors::ConnectorError::response_handling_failed(
                item.http_code,
            ))?;
            let connector_metadata = router_data
                .request
                .connector_feature_data
                .as_ref()
                .map(|_| metadata.encode_to_value())
                .transpose()
                .change_context(errors::ConnectorError::response_handling_failed(
                    item.http_code,
                ))?;
            router_data.response = Ok(PaymentsResponseData::TransactionResponse {
                resource_id: existing_connector_transaction_id
                    .map(ResponseId::ConnectorTransactionId)
                    .unwrap_or(ResponseId::NoResponseId),
                redirection_data: None,
                connector_metadata,
                mandate_reference: router_data.request.mandate_reference.clone().map(Box::new),
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: None,
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            });
            return Ok(router_data);
        };
        let connector_transaction_id = existing_connector_transaction_id.or_else(|| {
            inner
                .reference_trace_numbers
                .as_ref()
                .and_then(WorldpayraftResponseTraceNumbers::connector_transaction_id)
        });
        router_data.resource_common_data.status = status;
        if let Some(error) = WorldpayraftErrorResponse::from(&inner).error_response_if_failed(
            item.http_code,
            Some(FlowStatus::Payment(status)),
            connector_transaction_id.clone(),
        ) {
            router_data.response = Err(error);
            return Ok(router_data);
        }

        let request = &router_data.request;
        let mut metadata =
            WorldpayraftConnectorMetadata::try_from(request.connector_feature_data.as_ref())
                .change_context(errors::ConnectorError::response_handling_failed(
                    item.http_code,
                ))?;
        let network_txn_id = inner
            .brand_specific_data
            .network_transaction_id()
            .filter(|id| !id.trim().is_empty());
        let network_txn_link_id = inner
            .reference_trace_numbers
            .as_ref()
            .and_then(|trace| trace.transaction_link_id.clone())
            .or_else(|| metadata.transaction_link_id.clone());

        // Keep only typed follow-up context; raw payloads, credentials and card
        // or token data never enter connector metadata.
        metadata.transaction_type = Some(WorldpayraftTransactionType::Credit);
        if let Some(trace) = inner
            .reference_trace_numbers
            .as_ref()
            .and_then(WorldpayraftResponseTraceNumbers::stored_trace_numbers)
        {
            metadata.reference_trace_numbers = Some(trace);
        }
        metadata
            .original_authorized_amount
            .get_or_insert_with(|| request.money.clone());
        metadata.transaction_link_id = metadata
            .transaction_link_id
            .or_else(|| network_txn_link_id.clone());
        if metadata.brand_specific_data.is_none() && network_txn_id.is_some() {
            metadata.brand_specific_data = Some(inner.brand_specific_data);
        }
        let connector_metadata = metadata.encode_to_value().change_context(
            errors::ConnectorError::response_handling_failed(item.http_code),
        )?;
        router_data.response = Ok(PaymentsResponseData::TransactionResponse {
            resource_id: connector_transaction_id
                .map(ResponseId::ConnectorTransactionId)
                .unwrap_or(ResponseId::NoResponseId),
            redirection_data: None,
            mandate_reference: inner
                .encryption_token_data
                .and_then(|data| data.tokenized_pan)
                .map(connector_mandate_reference),
            connector_metadata: Some(connector_metadata),
            network_txn_id,
            network_txn_link_id,
            connector_response_reference_id: inner.api_transaction_id,
            incremental_authorization_allowed: None,
            splits: None,
            status_code: item.http_code,
            payment_account_reference: None,
        });
        Ok(router_data)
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
            metadata
                .original_authorized_amount
                .as_ref()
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
                    .then_some(metadata.transaction_link_id)
                    .flatten(),
            },
            world_pay_merchant_id: auth.merchant_id,
            api_transaction_id,
            local_date_time,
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
        let metadata = WorldpayraftConnectorMetadata::try_from(
            item.router_data.request.connector_feature_data.as_ref(),
        )
        .change_context(errors::ConnectorError::response_handling_failed(
            item.http_code,
        ))?;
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
    account_codes_and_data: Option<WorldpayraftRefundAccountData>,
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

fn with_refund_authorization_number(
    refund_metadata: Option<&SecretSerdeValue>,
    authorization_number: &str,
    http_code: u16,
) -> Result<SecretSerdeValue, error_stack::Report<errors::ConnectorError>> {
    let mut metadata = refund_metadata
        .map(|metadata| metadata.peek().clone())
        .unwrap_or_else(|| serde_json::json!({}));
    let metadata_object = metadata
        .as_object_mut()
        .ok_or_else(|| errors::ConnectorError::response_handling_failed(http_code))?;
    metadata_object.insert(
        "authorization_number".to_string(),
        serde_json::Value::String(authorization_number.to_string()),
    );
    Ok(SecretSerdeValue::new(metadata))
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

// =============================================================================
// TryFrom: RouterDataV2 → WorldpayraftRefundRequest
// =============================================================================

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayraftRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    > for WorldpayraftRefundRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: WorldpayraftRouterData<
            RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;

        let auth = WorldpayraftAuthType::try_from(&router_data.connector_config)?;

        let transaction_amount = item
            .connector
            .amount_converter
            .convert(&router_data.request.refund_money)
            .change_context(errors::IntegrationError::AmountConversionFailed {
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT requires the refund amount in major currency units"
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
        let (retrieval_ref, sys_trace) = (&trace.retrieval_ref_number, &trace.system_trace_number);
        let payment_method = router_data
            .request
            .payment_method_data
            .as_ref()
            .ok_or_else(missing_field_err("payment_method"))?;
        let card_details = card_fields_for_followup(payment_method)?;
        let wallet_metadata =
            matches!(payment_method, PaymentMethodData::Wallet(_)).then_some(&metadata);
        let pos = (!is_debit).then(|| {
            let is_wallet = wallet_metadata.is_some();
            WorldpayraftPosData {
                terminal_data: WorldpayraftTerminalData {
                    entry_mode: if is_wallet {
                        WorldpayraftEntryMode::Ecommerce
                    } else {
                        WorldpayraftEntryMode::Keyed
                    },
                    pos_condition_code: WorldpayraftPosConditionCode::Ecommerce,
                    terminal_entry_cap: WorldpayraftTerminalEntryCapability::Unspecified,
                    pos_environment: None,
                },
                ecommerce_data: Some(
                    wallet_metadata
                        .as_ref()
                        .and_then(|metadata| metadata.ecommerce_data.clone())
                        .unwrap_or(WorldpayraftEcommerceData {
                            ecommerce_indicator: WorldpayraftEcommerceIndicator::NonThreeDs,
                            three_ds_secure_program_protocol: None,
                            three_ds_secure_directory_server_transaction_id: None,
                        }),
                ),
                proc_flags: None,
            }
        });
        let (terminal_data, ecommerce_data) = match pos {
            Some(pos) => (
                Some(pos.terminal_data),
                Some(WorldpayraftAuthorizeEcommerceData {
                    ecommerce_data: pos.ecommerce_data,
                    cryptogram: None,
                }),
            ),
            None => (None, None),
        };
        let api_transaction_id = truncate_api_transaction_id(&router_data.request.refund_id);
        let local_date_time = get_local_datetime();

        let inner = WorldpayraftRefundInner {
            misc_amounts_balances: WorldpayraftAmounts { transaction_amount },
            account_codes_and_data: (!is_debit).then_some(WorldpayraftRefundAccountData {
                to_account_selected: WorldpayraftAccountType::CreditCard,
            }),
            card_info: WorldpayraftCardInfo {
                pan: Some(card_details.pan),
                expiration_date: Some(card_details.expiration_date),
            },
            terminal_data,
            ecommerce_data,
            // A refund starts a new lifecycle and requests its own Mastercard TLID.
            proc_flags_indicators: (!is_debit
                && matches!(
                    card_details.network,
                    Some(CardNetwork::Mastercard | CardNetwork::Maestro)
                ))
            .then_some(WorldpayraftProcFlags {
                return_tran_link_id: Some(WorldpayraftReturnTranLinkId::M),
                ..Default::default()
            }),
            reference_trace_numbers: Some(WorldpayraftRefundTraceNumbers {
                authorization_number: None,
                retrieval_ref_number: Some(retrieval_ref.to_string()),
                // Credit refund requests do not accept SystemTraceNumber.
                system_trace_number: is_debit.then(|| sys_trace.to_string()),
            }),
            authorization_type: None,
            world_pay_merchant_id: auth.merchant_id,
            api_transaction_id,
            local_date_time,
        };

        if is_debit {
            Ok(Self::Debit { debitrefund: inner })
        } else {
            Ok(Self::Credit {
                creditrefund: inner,
            })
        }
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
        };

        Ok(Self::Credit {
            creditrefund: inner,
        })
    }
}

// =============================================================================
// TryFrom: WorldpayraftRefundResponse → RouterDataV2
// =============================================================================

impl TryFrom<ResponseRouterData<WorldpayraftRefundResponse, Self>>
    for RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>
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

        // A subsequent RAFT refund reversal must reuse the refund's
        // APITransactionID. Keep that as connector_refund_id and fall back to
        // the request ID when the response omits it.
        let request_api_transaction_id =
            truncate_api_transaction_id(&item.router_data.request.refund_id);
        let connector_refund_id = inner
            .api_transaction_id
            .as_ref()
            .filter(|id| !id.trim().is_empty())
            .cloned()
            .or_else(|| {
                (!request_api_transaction_id.is_empty()).then_some(request_api_transaction_id)
            })
            .or_else(|| {
                inner
                    .reference_trace_numbers
                    .as_ref()
                    .and_then(|trace| trace.authorization_number.clone())
            })
            .unwrap_or_default();

        let response = match WorldpayraftErrorResponse::from(inner).error_response_if_failed(
            item.http_code,
            Some(FlowStatus::Refund(refund_status)),
            Some(item.router_data.request.connector_transaction_id.clone()),
        ) {
            Some(error) => Err(error),
            None => Ok(RefundsResponseData {
                connector_refund_id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
        };

        let mut router_data = item.router_data;
        if let Some(authorization_number) = inner
            .reference_trace_numbers
            .as_ref()
            .and_then(|trace| trace.authorization_number.as_deref())
            .filter(|number| !number.trim().is_empty())
        {
            router_data.request.refund_connector_metadata = Some(with_refund_authorization_number(
                router_data.request.refund_connector_metadata.as_ref(),
                authorization_number,
                item.http_code,
            )?);
        }

        Ok(Self {
            response,
            resource_common_data: RefundFlowData {
                status: refund_status,
                ..router_data.resource_common_data
            },
            ..router_data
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

// =============================================================================
// SETUPMANDATE REQUEST
// =============================================================================
// Worldpay creates connector tokens through its tokenize endpoint.

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftSetupMandateCardInfo<T: PaymentMethodDataTypes> {
    #[serde(rename = "PAN")]
    pub pan: RawCardNumber<T>,
    pub expiration_date: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftSetupMandateInner<T: PaymentMethodDataTypes> {
    pub card_info: WorldpayraftSetupMandateCardInfo<T>,
    #[serde(rename = "WorldPayMerchantID")]
    pub world_pay_merchant_id: Secret<String>,
    #[serde(rename = "APITransactionID")]
    pub api_transaction_id: String,
    pub local_date_time: String,
}

/// Wrapper for the tokenize request body.
#[derive(Debug, Serialize)]
pub struct WorldpayraftSetupMandateRequest<T: PaymentMethodDataTypes> {
    pub tokenize: WorldpayraftSetupMandateInner<T>,
}

// =============================================================================
// SETUPMANDATE RESPONSE
// =============================================================================

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftSetupMandateTraceNumbers {
    #[serde(rename = "RAFTTransactionID")]
    pub raft_transaction_id: Option<String>,
    pub authorization_number: Option<String>,
    #[serde(rename = "RetrievalREFNumber")]
    pub retrieval_ref_number: Option<String>,
    pub system_trace_number: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftSetupMandateResponseInner {
    pub return_code: String,
    pub reason_code: Option<String>,
    pub response_code: String,
    pub reference_trace_numbers: Option<WorldpayraftSetupMandateTraceNumbers>,
    #[serde(rename = "APITransactionID")]
    pub api_transaction_id: Option<String>,
    #[serde(flatten)]
    pub brand_specific_data: WorldpayraftBrandSpecificData,
}

/// Wrapper for the tokenizeresponse body.
#[derive(Debug, Deserialize, Serialize)]
pub struct WorldpayraftSetupMandateResponse {
    pub tokenizeresponse: WorldpayraftSetupMandateResponseInner,
}

// =============================================================================
// TryFrom: RouterDataV2 → WorldpayraftSetupMandateRequest<T>
// =============================================================================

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
        let router_data = &item.router_data;
        let auth = WorldpayraftAuthType::try_from(&router_data.connector_config)?;

        let card: &Card<T> = match &router_data.request.payment_method_data {
            PaymentMethodData::Card(card) => card,
            _ => {
                return Err(error_stack::report!(
                    errors::IntegrationError::NotImplemented(
                        "Only Card payment method is supported for Worldpay RAFT SetupMandate"
                            .to_string(),
                        errors::IntegrationErrorContext {
                            additional_context: Some(
                                "Provide PaymentMethodData::Card with a PAN and expiry so Worldpay RAFT can create a TokenizedPAN for subsequent payments".to_string(),
                            ),
                            ..Default::default()
                        },
                    )
                ))
            }
        };

        let expiration_date = card.get_expiry_date_as_yymm()?;
        let payment_id = &router_data
            .resource_common_data
            .connector_request_reference_id;

        Ok(Self {
            tokenize: WorldpayraftSetupMandateInner {
                card_info: WorldpayraftSetupMandateCardInfo {
                    pan: card.card_number.clone(),
                    expiration_date,
                },
                world_pay_merchant_id: auth.merchant_id,
                api_transaction_id: truncate_api_transaction_id(payment_id),
                local_date_time: get_local_datetime(),
            },
        })
    }
}

// =============================================================================
// TryFrom: WorldpayraftSetupMandateResponse → RouterDataV2
// =============================================================================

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
        let response = &item.response.tokenizeresponse;

        let status = payment_status(
            response.return_code.as_str(),
            response.response_code.as_str(),
            true,
        );

        let connector_transaction_id = response
            .reference_trace_numbers
            .as_ref()
            .and_then(|trace| trace.raft_transaction_id.clone())
            .filter(|id| !id.trim().is_empty());

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: connector_transaction_id
                    .map(ResponseId::ConnectorTransactionId)
                    .unwrap_or(ResponseId::NoResponseId),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: response.brand_specific_data.network_transaction_id(),
                network_txn_link_id: None,
                connector_response_reference_id: response.api_transaction_id.clone(),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            }),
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
// VOID REQUEST
// =============================================================================
// A void is a reversal sent to the SAME endpoint as the original authorization:
//   - credit card auth   → POST /credit/authorization  (body key: "creditauth")
//   - debit card preauth → POST /debit/preauth          (body key: "debitpreauth")
// The reversal is distinguished from a normal auth by AuthorizationType: "RV".
// The original authorization is linked via ReferenceTraceNumbers.AuthorizationNumber.

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftVoidInner {
    pub misc_amounts_balances: WorldpayraftAmounts,
    account_codes_and_data: WorldpayraftCreditAccountData,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_info: Option<WorldpayraftCardInfo<DefaultPCIHolder>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal_data: Option<WorldpayraftTerminalData>,
    #[serde(rename = "E-commerceData", skip_serializing_if = "Option::is_none")]
    pub ecommerce_data: Option<WorldpayraftEcommerceData>,
    pub authorization_type: WorldpayraftAuthorizationType,
    pub reversal_advice_reason_cd: WorldpayraftReversalAdviceReasonCode,
    pub reference_trace_numbers: WorldpayraftCaptureTraceNumbers,
    #[serde(rename = "WorldPayMerchantID")]
    pub world_pay_merchant_id: Secret<String>,
    #[serde(rename = "APITransactionID")]
    pub api_transaction_id: String,
    pub local_date_time: String,
}

/// Outer wrapper for void/reversal requests.
///
/// `{ "creditauth": { "AuthorizationType": "RV", ... } }` → POST /credit/authorization
#[derive(Debug, Serialize)]
pub struct WorldpayraftVoidRequest {
    pub creditauth: WorldpayraftVoidInner,
}

// =============================================================================
// VOID RESPONSE
// =============================================================================

/// Outer wrapper for void/reversal response.
#[derive(Debug, Serialize, Deserialize)]
pub struct WorldpayraftVoidResponse {
    pub creditauthresponse: WorldpayraftCardAuthResponseInner,
}

// =============================================================================
// TryFrom: RouterDataV2 → WorldpayraftVoidRequest
// =============================================================================

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayraftRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    > for WorldpayraftVoidRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: WorldpayraftRouterData<
            RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = WorldpayraftAuthType::try_from(&router_data.connector_config)?;

        let amount = router_data.request.money.as_ref().ok_or_else(|| {
            error_stack::report!(errors::IntegrationError::MissingRequiredField {
                field_name: "amount",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT void requires the original authorized amount".to_string(),
                    ),
                    ..Default::default()
                },
            })
        })?;
        router_data.request.currency.ok_or_else(|| {
            error_stack::report!(errors::IntegrationError::MissingRequiredField {
                field_name: "currency",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT void requires currency to convert the amount".to_string(),
                    ),
                    ..Default::default()
                },
            })
        })?;

        let transaction_amount = item
            .connector
            .amount_converter
            .convert(amount)
            .change_context(errors::IntegrationError::AmountConversionFailed {
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT requires the void amount in major currency units"
                            .to_string(),
                    ),
                    ..Default::default()
                },
            })?;

        let metadata = WorldpayraftConnectorMetadata::try_from(
            router_data.request.connector_feature_data.as_ref(),
        )?;
        let trace = metadata.trace_numbers()?;
        let (auth_num, retrieval_ref) = (&trace.authorization_number, &trace.retrieval_ref_number);
        if auth_num.trim().is_empty() {
            return Err(missing_field_err(
                "connector_feature_data.reference_trace_numbers.authorization_number",
            )());
        }
        let card_info = router_data
            .request
            .payment_method_data
            .as_ref()
            .map(card_fields_for_followup)
            .transpose()?
            .map(|card| WorldpayraftCardInfo {
                pan: Some(card.pan),
                expiration_date: Some(card.expiration_date),
            });

        let reversal_advice_reason_cd = if router_data.request.cancellation_reason.is_some() {
            WorldpayraftReversalAdviceReasonCode::CustomerCancel
        } else {
            WorldpayraftReversalAdviceReasonCode::NormalReversal
        };

        let api_transaction_id = truncate_api_transaction_id(
            &router_data
                .resource_common_data
                .connector_request_reference_id,
        );
        let local_date_time = get_local_datetime();

        Ok(Self {
            creditauth: WorldpayraftVoidInner {
                misc_amounts_balances: WorldpayraftAmounts { transaction_amount },
                account_codes_and_data: WorldpayraftCreditAccountData {
                    from_account_selected: WorldpayraftAccountType::CreditCard,
                },
                card_info,
                terminal_data: metadata.terminal_data,
                ecommerce_data: metadata.ecommerce_data,
                authorization_type: WorldpayraftAuthorizationType::Reversal,
                reversal_advice_reason_cd,
                reference_trace_numbers: WorldpayraftCaptureTraceNumbers {
                    authorization_number: auth_num.to_string(),
                    retrieval_ref_number: retrieval_ref.to_string(),
                    // Credit authorization requests do not accept SystemTraceNumber.
                    system_trace_number: None,
                    transaction_link_id: metadata.transaction_link_id,
                },
                world_pay_merchant_id: auth.merchant_id,
                api_transaction_id,
                local_date_time,
            },
        })
    }
}

// =============================================================================
// TryFrom: WorldpayraftVoidResponse → RouterDataV2
// =============================================================================

impl TryFrom<ResponseRouterData<WorldpayraftVoidResponse, Self>>
    for RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<WorldpayraftVoidResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let inner = &item.response.creditauthresponse;

        let status = if map_payment_status(&inner.return_code, &inner.response_code) {
            AttemptStatus::Voided
        } else {
            AttemptStatus::VoidFailed
        };

        let connector_transaction_id = item.router_data.request.connector_transaction_id.clone();
        let response = match WorldpayraftErrorResponse::from(inner).error_response_if_failed(
            item.http_code,
            Some(FlowStatus::Payment(status)),
            Some(connector_transaction_id.clone()),
        ) {
            Some(error) => Err(error),
            None => Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(connector_transaction_id),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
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
            reference_trace_numbers: metadata.transaction_link_id.clone().map(|link_id| {
                WorldpayraftVoidPCTraceNumbers {
                    authorization_number: None,
                    transaction_link_id: Some(link_id),
                }
            }),
            authorization_type: WorldpayraftAuthorizationType::Reversal,
            world_pay_merchant_id: auth.merchant_id,
            api_transaction_id,
            local_date_time: get_local_datetime(),
        };
        if !is_completion {
            return Ok(Self::Purchase {
                creditpurchase: inner,
            });
        }

        if authorization_number.trim().is_empty() {
            return Err(missing_field_err(
                "connector_feature_data.reference_trace_numbers.authorization_number",
            )());
        }
        let original_amount =
            metadata
                .original_authorized_amount
                .as_ref()
                .ok_or_else(missing_field_err(
                    "connector_feature_data.original_authorized_amount",
                ))?;
        if original_amount.currency() != amount.currency() {
            return Err(errors::IntegrationError::InvalidDataFormat {
                field_name: "amount.currency",
                context: errors::IntegrationErrorContext {
                    additional_context: Some(format!(
                        "Worldpay RAFT completion reversal currency {} must match the original authorized currency {} from connector_feature_data.original_authorized_amount",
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
            transaction_link_id: metadata.transaction_link_id,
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
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftVoidPCResponseInner {
    return_code: String,
    reason_code: Option<String>,
    return_text: Option<String>,
    response_code: Option<String>,
    error_information: Option<WorldpayraftErrorInformation>,
    #[serde(rename = "APITransactionID")]
    api_transaction_id: Option<String>,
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

// =============================================================================
// SETTLEMENT (Store Close / Store Totals)
// =============================================================================
//
// RAFT exposes batch settlement through two endpoints that share one request
// shape and one response shape:
//   - POST /store/close  ({"storeclose": {...}})  -> SettleBatch
//   - POST /store/totals ({"storetotals": {...}}) -> GetBatch
//
// Only WorldPayMerchantID, APITransactionID and LocalDateTime are required.
// TerminalData.TerminalNumber is optional and defaults to the MID; it is sent
// only when the caller supplies a terminal_id.
//
// Status mapping (verified against cert on 2026-12-07):
//   Store Close  0000/000            -> Closed
//   Store Close  0004/000F/011       -> NoOpenBatch  ("UNABLE TO LOCATE ANY LANES TO SETTLE")
//   Store Close  other failure       -> Failed       (5xx -> Unknown, applied at the domain layer)
//   Store Totals 0000/000 + totals   -> Open
//   Store Totals 0000/000 no totals  -> NoOpenBatch  (empty batch)
//
// RAFT Store Close returns no BatchNumber, so connector_batch_id stays None and
// RAFTTransactionID is surfaced as connector_settlement_id.

/// "UNABLE TO LOCATE ANY LANES TO SETTLE": no open batch to close.
const SETTLEMENT_NO_OPEN_BATCH_REASON_CODE: &str = "000F";

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftTerminalNumber {
    #[serde(rename = "TerminalNumber")]
    pub terminal_number: String,
}

/// Shared inner body for Store Close and Store Totals.
#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftSettlementInner {
    #[serde(rename = "WorldPayMerchantID")]
    pub world_pay_merchant_id: Secret<String>,
    #[serde(rename = "APITransactionID")]
    pub api_transaction_id: String,
    pub local_date_time: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal_data: Option<WorldpayraftTerminalNumber>,
}

impl WorldpayraftSettlementInner {
    fn new(merchant_id: Secret<String>, reference_id: &str, terminal_id: Option<&str>) -> Self {
        Self {
            world_pay_merchant_id: merchant_id,
            api_transaction_id: truncate_api_transaction_id(reference_id),
            local_date_time: get_local_datetime(),
            terminal_data: terminal_id
                .map(str::trim)
                .filter(|terminal| !terminal.is_empty())
                .map(|terminal| WorldpayraftTerminalNumber {
                    terminal_number: terminal.to_string(),
                }),
        }
    }
}

/// `{ "storeclose": { ... } }` -> POST /store/close
#[derive(Debug, Serialize)]
pub struct WorldpayraftStoreCloseRequest {
    pub storeclose: WorldpayraftSettlementInner,
}

/// `{ "storetotals": { ... } }` -> POST /store/totals
#[derive(Debug, Serialize)]
pub struct WorldpayraftStoreTotalsRequest {
    pub storetotals: WorldpayraftSettlementInner,
}

/// SettlementData block; carries the business settlement date.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftSettlementData {
    pub settlement_date: Option<String>,
    pub settlement_network: Option<String>,
}

/// Inner fields shared by storecloseresponse and storetotalsresponse.
///
/// StoreTotalsData is a flat map of `AMT-<Product>` / `CTR-<Product>` string
/// pairs. It is absent when the batch is empty.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct WorldpayraftSettlementResponseInner {
    pub return_code: String,
    pub reason_code: Option<String>,
    pub return_text: Option<String>,
    pub response_code: String,
    pub error_information: Option<WorldpayraftErrorInformation>,
    pub reference_trace_numbers: Option<WorldpayraftResponseTraceNumbers>,
    pub settlement_data: Option<WorldpayraftSettlementData>,
    #[serde(rename = "StoreTotalsData")]
    pub store_totals_data: Option<std::collections::HashMap<String, String>>,
    #[serde(rename = "APITransactionID")]
    pub api_transaction_id: Option<String>,
}

impl From<&WorldpayraftSettlementResponseInner> for WorldpayraftErrorResponse {
    fn from(response: &WorldpayraftSettlementResponseInner) -> Self {
        Self {
            return_code: Some(response.return_code.clone()),
            reason_code: response.reason_code.clone(),
            return_text: response.return_text.clone(),
            response_code: Some(response.response_code.clone()),
            error_information: response.error_information.clone(),
        }
    }
}

impl WorldpayraftSettlementResponseInner {
    fn is_success(&self) -> bool {
        self.return_code == RETURN_CODE_SUCCESS && self.response_code == RESPONSE_CODE_SUCCESS
    }

    /// `0004` return + `000F` reason: RAFT found no open batch to settle.
    fn is_no_open_batch(&self) -> bool {
        self.reason_code.as_deref() == Some(SETTLEMENT_NO_OPEN_BATCH_REASON_CODE)
    }

    fn raft_transaction_id(&self) -> Option<String> {
        self.reference_trace_numbers
            .as_ref()
            .and_then(WorldpayraftResponseTraceNumbers::connector_transaction_id)
    }

    fn settlement_date(&self) -> Option<String> {
        self.settlement_data
            .as_ref()
            .and_then(|data| data.settlement_date.clone())
            .map(|date| normalize_settlement_date(&date))
    }

    fn totals(&self) -> Option<SettlementTotals> {
        let totals = self
            .store_totals_data
            .as_ref()
            .map(parse_store_totals)
            .unwrap_or_default();
        (totals.summary.is_some() || !totals.breakdown.is_empty()).then_some(totals)
    }
}

/// `YYYYMMDD` -> `YYYY-MM-DD`; pass anything else through unchanged.
fn normalize_settlement_date(date: &str) -> String {
    if date.len() == 8 && date.chars().all(|c| c.is_ascii_digit()) {
        format!("{}-{}-{}", &date[0..4], &date[4..6], &date[6..8])
    } else {
        date.to_string()
    }
}

/// Extract the card network from a product token, or None for an aggregate.
fn split_product_network(product: &str) -> Option<CardNetwork> {
    let network = match product {
        p if p.starts_with("Visa") => CardNetwork::Visa,
        p if p.starts_with("Mcrd") || p.starts_with("MasterCard") => CardNetwork::Mastercard,
        p if p.starts_with("Amex") => CardNetwork::AmericanExpress,
        p if p.starts_with("Discover") => CardNetwork::Discover,
        p if p.starts_with("Jcbc") || p.starts_with("Jcb") => CardNetwork::JCB,
        p if p.starts_with("Diners") => CardNetwork::DinersClub,
        _ => return None,
    };
    Some(network)
}

/// Strip the leading network prefix to find the metric (Sales / Refunds).
fn product_metric(product: &str) -> String {
    for prefix in [
        "VisaRefunds",
        "VisaSales",
        "McrdRefunds",
        "McrdSales",
        "AmexRefunds",
        "AmexSales",
        "DiscoverRefunds",
        "DiscoverSales",
        "JcbcRefunds",
        "JcbcSales",
        "CcRefunds",
        "CcSales",
        "DebitRefunds",
        "DebitSales",
    ] {
        if product == prefix {
            return if prefix.ends_with("Refunds") {
                "refunds".to_string()
            } else {
                "sales".to_string()
            };
        }
    }
    if product.ends_with("Refunds") {
        "refunds".to_string()
    } else if product.ends_with("Sales") {
        "sales".to_string()
    } else {
        product.to_string()
    }
}

/// Parse the flat `AMT-<Product>` / `CTR-<Product>` map into summary + breakdown.
///
/// The RAFT store-totals response carries no currency anywhere (verified against
/// the cert on 2026-12-08: the response has no `Currency` field and no ISO code
/// such as `840`/`USD`), so the connector must supply one. Native RAFT is
/// Worldpay's US acquiring product (served from the legacy `ws-cert.vantiv.com`
/// platform) and its documented default currency is USD with amounts in cents,
/// so USD is the correct default here. RAFT is not strictly USD-only (the sale
/// API exposes `AcquirerCurrencyCode`); if multi-currency settlement is ever
/// needed, derive this from the batch instead of hardcoding it. USD's two
/// decimal places drive the major -> minor conversion below.
const RAFT_SETTLEMENT_CURRENCY: common_enums::Currency = common_enums::Currency::USD;

/// Convert a RAFT major-unit amount string (e.g. "1992.25", "-2.00") into USD
/// minor units (199225, -200). Returns `None` if the string is not a decimal.
/// Values beyond two decimal places are truncated; RAFT always reports two.
fn major_string_to_minor_usd(amount: &str) -> Option<MinorUnit> {
    let amount = amount.trim();
    let (negative, digits) = match amount.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, amount.trim_start_matches('+')),
    };
    let (int_part, frac_part) = match digits.split_once('.') {
        Some((int_part, frac_part)) => (int_part, frac_part),
        None => (digits, ""),
    };
    if int_part.is_empty() && frac_part.is_empty() {
        return None;
    }
    if !int_part.chars().all(|c| c.is_ascii_digit())
        || !frac_part.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    // USD: two decimal places. Pad or truncate the fraction to exactly two.
    let mut frac = frac_part.to_string();
    frac.truncate(2);
    while frac.len() < 2 {
        frac.push('0');
    }
    let combined = format!("{int_part}{frac}");
    let magnitude = combined.parse::<i64>().ok()?;
    Some(MinorUnit::new(if negative {
        -magnitude
    } else {
        magnitude
    }))
}

/// The `Cc*` aggregate lines (all credit cards combined) become the headline
/// summary: `CcSales` -> gross sales, `CcRefunds` -> gross refunds. RAFT reports
/// no net amount; the connector stamps USD as the settlement currency. The
/// per-network lines (Visa, Mcrd, Amex, Discover, ...) become the breakdown.
/// Aggregate and per-network lines overlap, so the aggregate is NOT repeated in
/// the breakdown. Amounts are converted from RAFT's major-unit strings to USD
/// minor units; counts are passed through as RAFT reports them.
fn parse_store_totals(data: &std::collections::HashMap<String, String>) -> SettlementTotals {
    use std::collections::BTreeMap;

    // product token -> (raw major-unit amount string, count)
    let mut products: BTreeMap<String, (Option<String>, Option<i64>)> = BTreeMap::new();

    for (key, value) in data {
        if let Some(product) = key.strip_prefix("AMT-") {
            products.entry(product.to_string()).or_default().0 = Some(value.clone());
        } else if let Some(product) = key.strip_prefix("CTR-") {
            let count = value.trim().parse::<i64>().ok();
            products.entry(product.to_string()).or_default().1 = count;
        }
    }

    let to_minor = |amount: &Option<String>| amount.as_deref().and_then(major_string_to_minor_usd);

    let (sales_amount, sales_count) = products
        .get("CcSales")
        .map(|(amount, count)| (to_minor(amount), *count))
        .unwrap_or((None, None));
    let (refund_amount, refund_count) = products
        .get("CcRefunds")
        .map(|(amount, count)| (to_minor(amount), *count))
        .unwrap_or((None, None));

    let summary = if sales_amount.is_some()
        || sales_count.is_some()
        || refund_amount.is_some()
        || refund_count.is_some()
    {
        Some(BatchTotalsSummary {
            gross_sales_amount: sales_amount,
            gross_sales_count: sales_count,
            gross_refund_amount: refund_amount,
            gross_refund_count: refund_count,
            // RAFT reports no net amount. Worldpay RAFT settles in USD.
            net_amount: None,
            currency: Some(RAFT_SETTLEMENT_CURRENCY),
        })
    } else {
        None
    };

    // Per-network lines only; the Cc aggregate is already in the summary.
    let breakdown = products
        .into_iter()
        .filter_map(|(product, (amount, count))| {
            let card_network = split_product_network(&product)?;
            Some(SettlementTotalsEntry {
                // RAFT's breakdown is credit-card networks only.
                category: Some(CardType::Credit),
                card_network: Some(card_network),
                entry_type: product_metric(&product),
                total_amount: to_minor(&amount),
                transaction_count: count,
            })
        })
        .collect::<Vec<_>>();

    SettlementTotals { summary, breakdown }
}

// =============================================================================
// Store Close response wrapper + SettleBatch conversions
// =============================================================================

#[derive(Debug, Serialize, Deserialize)]
pub struct WorldpayraftStoreCloseResponse {
    pub storecloseresponse: WorldpayraftSettlementResponseInner,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct WorldpayraftStoreTotalsResponse {
    pub storetotalsresponse: WorldpayraftSettlementResponseInner,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayraftRouterData<
            RouterDataV2<SettleBatch, SettlementFlowData, SettleBatchRequest, SettleBatchResponse>,
            T,
        >,
    > for WorldpayraftStoreCloseRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: WorldpayraftRouterData<
            RouterDataV2<SettleBatch, SettlementFlowData, SettleBatchRequest, SettleBatchResponse>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = WorldpayraftAuthType::try_from(&router_data.connector_config)?;
        Ok(Self {
            storeclose: WorldpayraftSettlementInner::new(
                auth.merchant_id,
                &router_data
                    .resource_common_data
                    .connector_request_reference_id,
                router_data.request.terminal_id.as_deref(),
            ),
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        WorldpayraftRouterData<
            RouterDataV2<GetBatch, SettlementFlowData, GetBatchRequest, GetBatchResponse>,
            T,
        >,
    > for WorldpayraftStoreTotalsRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: WorldpayraftRouterData<
            RouterDataV2<GetBatch, SettlementFlowData, GetBatchRequest, GetBatchResponse>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = WorldpayraftAuthType::try_from(&router_data.connector_config)?;
        Ok(Self {
            storetotals: WorldpayraftSettlementInner::new(
                auth.merchant_id,
                &router_data
                    .resource_common_data
                    .connector_request_reference_id,
                router_data.request.terminal_id.as_deref(),
            ),
        })
    }
}

impl TryFrom<ResponseRouterData<WorldpayraftStoreCloseResponse, Self>>
    for RouterDataV2<SettleBatch, SettlementFlowData, SettleBatchRequest, SettleBatchResponse>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<WorldpayraftStoreCloseResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let inner = &item.response.storecloseresponse;

        let status = if inner.is_success() {
            BatchSettlementStatus::Closed
        } else if inner.is_no_open_batch() {
            BatchSettlementStatus::NoOpenBatch
        } else {
            BatchSettlementStatus::Failed
        };

        // Closed and NoOpenBatch are expected, non-error settlement outcomes.
        // Only a true failure (status Failed) surfaces an ErrorResponse so the
        // domain layer can attach it; the 5xx -> Unknown rule is applied there.
        let response = if matches!(status, BatchSettlementStatus::Failed) {
            match WorldpayraftErrorResponse::from(inner).error_response_if_failed(
                item.http_code,
                None,
                inner.raft_transaction_id(),
            ) {
                Some(error) => Err(error),
                None => Ok(settle_batch_response(status, inner)),
            }
        } else {
            Ok(settle_batch_response(status, inner))
        };

        Ok(Self {
            response,
            ..item.router_data
        })
    }
}

fn settle_batch_response(
    status: BatchSettlementStatus,
    inner: &WorldpayraftSettlementResponseInner,
) -> SettleBatchResponse {
    SettleBatchResponse {
        status,
        connector_settlement_id: inner.raft_transaction_id(),
        // RAFT Store Close returns no BatchNumber.
        connector_batch_id: None,
        settlement_date: inner.settlement_date(),
        totals: inner.totals(),
    }
}

impl TryFrom<ResponseRouterData<WorldpayraftStoreTotalsResponse, Self>>
    for RouterDataV2<GetBatch, SettlementFlowData, GetBatchRequest, GetBatchResponse>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<WorldpayraftStoreTotalsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let inner = &item.response.storetotalsresponse;
        let totals = inner.totals();

        let response = if inner.is_success() {
            // Totals present -> an open batch; absent -> nothing open to read.
            let status = if totals.is_some() {
                BatchSettlementStatus::Open
            } else {
                BatchSettlementStatus::NoOpenBatch
            };
            Ok(GetBatchResponse {
                status,
                connector_batch_id: None,
                settlement_date: inner.settlement_date(),
                totals,
            })
        } else if inner.is_no_open_batch() {
            Ok(GetBatchResponse {
                status: BatchSettlementStatus::NoOpenBatch,
                connector_batch_id: None,
                settlement_date: inner.settlement_date(),
                totals: None,
            })
        } else {
            match WorldpayraftErrorResponse::from(inner).error_response_if_failed(
                item.http_code,
                None,
                inner.raft_transaction_id(),
            ) {
                Some(error) => Err(error),
                None => Ok(GetBatchResponse {
                    status: BatchSettlementStatus::Failed,
                    connector_batch_id: None,
                    settlement_date: inner.settlement_date(),
                    totals: None,
                }),
            }
        };

        Ok(Self {
            response,
            ..item.router_data
        })
    }
}
