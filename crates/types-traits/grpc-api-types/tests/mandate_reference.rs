use grpc_api_types::payments::{
    event_reference, mandate_reference, ConnectorMandateReferenceId, EventReference,
    MandateEventReference, MandateReference, MandateReferenceDetails,
    RecurringPaymentServiceRevokeRequest, SetupMandateDetails,
};
use prost::Message;

const REFERENCE: &str = "example-reference";

fn assert_serialization<T: serde::Serialize>(message: &T, fields: &[&str]) {
    let plain = serde_json::to_value(message).expect("serialize API value");
    let masked = hyperswitch_masking::masked_serialize(message).expect("serialize log value");
    for field in fields {
        assert_eq!(plain[*field].as_str(), Some(REFERENCE));
        assert!(masked[*field]
            .as_str()
            .is_some_and(|value| !value.contains(REFERENCE)));
    }
}

#[test]
fn mandate_reference_values_round_trip_through_protobuf() {
    let message = RecurringPaymentServiceRevokeRequest {
        mandate_id: REFERENCE.into(),
        connector_mandate_id: Some(REFERENCE.into()),
        ..Default::default()
    };
    let decoded = RecurringPaymentServiceRevokeRequest::decode(message.encode_to_vec().as_slice())
        .expect("decode mandate revoke request");
    assert_eq!(decoded, message);
    assert_serialization(&decoded, &["mandate_id", "connector_mandate_id"]);
    let missing = serde_json::from_str::<RecurringPaymentServiceRevokeRequest>(
        r#"{"mandate_id":"example-reference"}"#,
    )
    .expect("parse request without connector reference");
    assert_eq!(missing.connector_mandate_id, None);
}

#[test]
fn mandate_references_in_nested_messages_use_masked_serialization() {
    let request = MandateReference {
        mandate_id_type: Some(mandate_reference::MandateIdType::ConnectorMandateId(
            ConnectorMandateReferenceId {
                connector_mandate_id: Some(REFERENCE.into()),
                payment_method_id: Some(REFERENCE.into()),
                connector_mandate_request_reference_id: Some(REFERENCE.into()),
                ..Default::default()
            },
        )),
    };
    let response = MandateReferenceDetails {
        connector_mandate_id: Some(REFERENCE.into()),
        payment_method_id: Some(REFERENCE.into()),
        connector_mandate_request_reference_id: Some(REFERENCE.into()),
        ..Default::default()
    };
    let event = EventReference {
        resource: Some(event_reference::Resource::Mandate(MandateEventReference {
            connector_mandate_id: Some(REFERENCE.into()),
            merchant_transaction_id: None,
        })),
    };
    let update = SetupMandateDetails {
        update_mandate_id: Some(REFERENCE.into()),
        ..Default::default()
    };

    for (plain, masked) in [
        (
            serde_json::to_value(&request),
            hyperswitch_masking::masked_serialize(&request),
        ),
        (
            serde_json::to_value(&event),
            hyperswitch_masking::masked_serialize(&event),
        ),
    ] {
        assert!(plain
            .expect("serialize API value")
            .to_string()
            .contains(REFERENCE));
        assert!(!masked
            .expect("serialize log value")
            .to_string()
            .contains(REFERENCE));
    }
    assert_serialization(
        &response,
        &[
            "connector_mandate_id",
            "payment_method_id",
            "connector_mandate_request_reference_id",
        ],
    );
    assert_serialization(&update, &["update_mandate_id"]);
}
