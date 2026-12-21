use common_enums::{AttemptStatus, CardType, Currency};
use common_utils::types::{Money, StringMajorUnitForConnector};

use super::transformers::{
    is_sync_debit, psync_recovered_status, sync_api_transaction_id, WorldpayraftRefundTraceNumbers,
    WorldpayraftResponseTraceNumbers, WorldpayraftReversalAmounts, WorldpayraftSyncResponse,
    WorldpayraftTransactionType,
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
fn reversal_amounts_preserve_partial_and_full_reversal_contracts() -> TestResult {
    for (reversal, original, expected) in [
        (
            10000,
            Some(13800),
            serde_json::json!({"TransactionAmount": "138.00", "DispensedAmount": "38.00"}),
        ),
        (
            13800,
            Some(13800),
            serde_json::json!({"TransactionAmount": "138.00"}),
        ),
        (
            17000,
            Some(7600),
            serde_json::json!({"TransactionAmount": "170.00"}),
        ),
        (200, None, serde_json::json!({"TransactionAmount": "2.00"})),
    ] {
        let reversal = serde_json::from_value::<Money>(
            serde_json::json!({"amount": reversal, "currency": "USD"}),
        )?;
        let original = original
            .map(|amount| {
                serde_json::from_value::<Money>(
                    serde_json::json!({"amount": amount, "currency": "USD"}),
                )
            })
            .transpose()?;
        let amounts = WorldpayraftReversalAmounts::new(
            &reversal,
            original.as_ref(),
            &StringMajorUnitForConnector,
        )?;
        check(
            serde_json::to_value(amounts)? == expected,
            "incorrect reversal amount payload",
        )?;
    }
    Ok(())
}

#[test]
fn reversal_amounts_reject_negative_amounts_and_mismatched_currency() -> TestResult {
    let original =
        serde_json::from_value::<Money>(serde_json::json!({"amount": 13800, "currency": "USD"}))?;
    for (amount, currency) in [(-10000, Currency::USD), (10000, Currency::EUR)] {
        let reversal = serde_json::from_value::<Money>(
            serde_json::json!({"amount": amount, "currency": currency}),
        )?;
        check(
            WorldpayraftReversalAmounts::new(
                &reversal,
                Some(&original),
                &StringMajorUnitForConnector,
            )
            .is_err(),
            "invalid reversal amount was accepted",
        )?;
    }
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
