use super::*;

// =============================================================================
// SHARED HELPERS
// =============================================================================

pub(super) fn resolve_card_network(network: Option<CardNetwork>, pan: &str) -> Option<CardNetwork> {
    network.or_else(|| match get_card_issuer(pan).ok()? {
        CardIssuer::Visa => Some(CardNetwork::Visa),
        CardIssuer::Master => Some(CardNetwork::Mastercard),
        CardIssuer::Discover => Some(CardNetwork::Discover),
        CardIssuer::AmericanExpress => Some(CardNetwork::AmericanExpress),
        _ => None,
    })
}

pub(super) fn is_debit_card_type(card_type: Option<&str>) -> bool {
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

/// Descriptions for the response codes documented by Worldpay RAFT.
/// Unknown codes remain declines, as required by the RAFT specification.
pub(super) fn worldpayraft_response_code_message(code: &str) -> Option<&'static str> {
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
pub(super) fn get_local_datetime() -> String {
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
pub(super) fn truncate_api_transaction_id(id: &str) -> String {
    id.chars().take(16).collect()
}

/// Parse a connector_transaction_id that encodes card type + auth trace numbers.
///
/// New format: `"{prefix}|{AuthorizationNumber}|{RetrievalREFNumber}|{SystemTraceNumber}"`
/// where prefix is `TXN_TYPE_CREDIT` ("C") or `TXN_TYPE_DEBIT` ("D").
///
/// Legacy format (backwards compat, treated as credit):
/// `"{AuthorizationNumber}|{RetrievalREFNumber}|{SystemTraceNumber}"`
///
/// Returns the transaction type and trace numbers, rejecting malformed IDs.
pub(in crate::connectors::worldpayraft) fn parse_connector_transaction_id(
    id: &str,
) -> Result<
    (WorldpayraftTransactionType, &str, &str, &str),
    error_stack::Report<errors::IntegrationError>,
> {
    let mut iter = id.split('|');
    match (iter.next(), iter.next(), iter.next(), iter.next(), iter.next()) {
        (Some(TXN_TYPE_CREDIT), Some(auth), Some(reference), Some(trace), None) => {
            Ok((WorldpayraftTransactionType::Credit, auth, reference, trace))
        }
        (Some(TXN_TYPE_DEBIT), Some(auth), Some(reference), Some(trace), None) => {
            Ok((WorldpayraftTransactionType::Debit, auth, reference, trace))
        }
        (Some(auth), Some(reference), Some(trace), None, None) => {
            Ok((WorldpayraftTransactionType::Legacy, auth, reference, trace))
        }
        _ => Err(errors::IntegrationError::InvalidDataFormat {
            field_name: "connector_transaction_id",
            context: errors::IntegrationErrorContext {
                additional_context: Some(
                    "Expected C|AuthorizationNumber|RetrievalREFNumber|SystemTraceNumber or D|AuthorizationNumber|RetrievalREFNumber|SystemTraceNumber; legacy IDs omit the C| prefix".to_string(),
                ),
                ..Default::default()
            },
        }.into()),
    }
}

pub(super) fn map_payment_status(return_code: &str, response_code: &str) -> bool {
    return_code == RETURN_CODE_SUCCESS && response_code == RESPONSE_CODE_SUCCESS
}

pub(super) fn payment_status(
    return_code: &str,
    response_code: &str,
    auto_capture: bool,
) -> AttemptStatus {
    match (return_code, response_code, auto_capture) {
        ("0000", "000", true) => AttemptStatus::Charged,
        ("0000", "000", false) => AttemptStatus::Authorized,
        _ => AttemptStatus::Failure,
    }
}

pub(super) fn validate_stored_card_network(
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

pub(super) fn validate_partial_approval(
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

pub(super) fn mastercard_cof_trace_numbers(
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

pub(super) fn get_worldpayraft_user_defined_data(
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

pub(super) fn wallet_decryption_required(
    wallet_name: &str,
) -> error_stack::Report<errors::IntegrationError> {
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
pub(super) fn wallet_card_fields_for_followup(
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

pub(super) fn card_fields_for_followup(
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

pub(super) fn network_token_expiry(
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
