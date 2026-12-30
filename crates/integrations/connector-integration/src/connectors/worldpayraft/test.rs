use common_enums::{AttemptStatus, CardType};
use domain_types::connector_types::OriginalAuthorizationData;

use super::transformers::{
    initial_authorized_amount, is_sync_debit, psync_recovered_status, sync_api_transaction_id,
    WorldpayraftConnectorMetadata, WorldpayraftRefundTraceNumbers,
    WorldpayraftResponseTraceNumbers, WorldpayraftSyncResponse, WorldpayraftTransactionType,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn check(condition: bool, message: &str) -> TestResult {
    if condition {
        Ok(())
    } else {
        Err(std::io::Error::other(message).into())
    }
}

#[test]
fn initial_authorized_amount_prefers_explicit_context_and_falls_back_to_metadata() -> TestResult {
    let metadata = WorldpayraftConnectorMetadata {
        original_authorized_amount: Some(serde_json::from_value(
            serde_json::json!({ "amount": 12000, "currency": "USD" }),
        )?),
        ..Default::default()
    };
    let original_authorization_data = OriginalAuthorizationData {
        original_authorized_money: Some(serde_json::from_value(
            serde_json::json!({ "amount": 7500, "currency": "USD" }),
        )?),
        ..Default::default()
    };

    check(
        initial_authorized_amount(
            Some(&original_authorization_data),
            metadata.original_authorized_amount.as_ref(),
        )
        .is_some_and(|money| money.amount().get_amount_as_i64() == 7500),
        "expected the explicit initial amount",
    )?;
    check(
        initial_authorized_amount(
            Some(&OriginalAuthorizationData::default()),
            metadata.original_authorized_amount.as_ref(),
        )
        .is_some_and(|money| money.amount().get_amount_as_i64() == 12000),
        "expected the metadata amount when the explicit field is absent",
    )?;
    Ok(())
}

#[test]
fn approved_authorization_replay_resolves_pending_payment() {
    assert_eq!(
        psync_recovered_status(AttemptStatus::Pending, "0000", "000", false),
        Some(AttemptStatus::Authorized)
    );
    assert_eq!(
        psync_recovered_status(AttemptStatus::Pending, "0000", "000", true),
        Some(AttemptStatus::Charged)
    );
    assert_eq!(
        psync_recovered_status(AttemptStatus::CaptureInitiated, "0000", "000", false),
        None
    );
}

#[test]
fn processed_decline_does_not_resolve_pending_payment() {
    assert_eq!(
        psync_recovered_status(AttemptStatus::Pending, "0000", "018", false),
        None
    );
}

#[test]
fn debit_sync_is_rejected_from_request_or_saved_transaction_type() {
    assert!(is_sync_debit(Some(&CardType::Debit), None));
    assert!(is_sync_debit(
        None,
        Some(WorldpayraftTransactionType::Debit)
    ));
    assert!(!is_sync_debit(Some(&CardType::Credit), None));
}

#[test]
fn missing_reference_trace_numbers_do_not_create_connector_transaction_id() -> TestResult {
    let response: WorldpayraftSyncResponse = serde_json::from_str(
        r#"{"creditauthresponse":{"ReturnCode":"0000","ResponseCode":"000"}}"#,
    )?;
    let creditauthresponse = match response {
        WorldpayraftSyncResponse::Credit { creditauthresponse } => creditauthresponse,
        WorldpayraftSyncResponse::CreditPurchase { .. } => {
            return Err(std::io::Error::other("expected authorization response").into());
        }
    };
    check(
        creditauthresponse.reference_trace_numbers.is_none(),
        "expected response without trace numbers",
    )?;
    Ok(())
}

#[test]
fn missing_merchant_transaction_id_is_rejected() {
    assert!(sync_api_transaction_id("").is_err());
    assert!(sync_api_transaction_id("  ").is_err());
}

#[test]
fn response_without_raft_transaction_id_does_not_synthesize_one() -> TestResult {
    let response: WorldpayraftSyncResponse = serde_json::from_str(
        r#"{"creditauthresponse":{"ReturnCode":"0000","ResponseCode":"000","ReferenceTraceNumbers":{"AuthorizationNumber":"123456","RetrievalREFNumber":"123456789012"}}}"#,
    )?;

    let trace_numbers = match response {
        WorldpayraftSyncResponse::Credit { creditauthresponse } => {
            creditauthresponse.reference_trace_numbers
        }
        WorldpayraftSyncResponse::CreditPurchase { .. } => {
            return Err(std::io::Error::other("expected authorization response").into());
        }
    };
    let stored_trace_numbers = trace_numbers
        .as_ref()
        .and_then(WorldpayraftResponseTraceNumbers::stored_trace_numbers)
        .ok_or_else(|| std::io::Error::other("expected stored trace numbers"))?;
    check(
        stored_trace_numbers.authorization_number == "123456"
            && stored_trace_numbers.retrieval_ref_number == "123456789012",
        "expected original trace values in follow-up metadata",
    )?;
    check(
        trace_numbers
            .as_ref()
            .and_then(|trace| trace.raft_transaction_id.as_ref())
            .is_none(),
        "expected no RAFTTransactionID",
    )?;

    let explicit_raft_id: WorldpayraftResponseTraceNumbers =
        serde_json::from_str(r#"{"RAFTTransactionID":"28123456789012345678"}"#)?;
    check(
        explicit_raft_id.raft_transaction_id.as_deref() == Some("28123456789012345678"),
        "expected explicit RAFTTransactionID to be preserved",
    )?;
    Ok(())
}

#[test]
fn refund_trace_fields_match_refund_and_reversal_contracts() -> TestResult {
    let refund = serde_json::to_value(WorldpayraftRefundTraceNumbers {
        authorization_number: None,
        retrieval_ref_number: Some("123456789012".to_string()),
        system_trace_number: None,
    })?;
    check(
        refund.get("AuthorizationNumber").is_none()
            && refund
                .get("RetrievalREFNumber")
                .and_then(serde_json::Value::as_str)
                == Some("123456789012"),
        "refund should include RetrievalREFNumber and omit AuthorizationNumber",
    )?;

    let reversal = serde_json::to_value(WorldpayraftRefundTraceNumbers {
        authorization_number: Some("123456".to_string()),
        retrieval_ref_number: None,
        system_trace_number: None,
    })?;
    check(
        reversal
            .get("AuthorizationNumber")
            .and_then(serde_json::Value::as_str)
            == Some("123456")
            && reversal.get("RetrievalREFNumber").is_none(),
        "refund reversal should include AuthorizationNumber and omit RetrievalREFNumber",
    )?;
    Ok(())
}
