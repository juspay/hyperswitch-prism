use grpc_api_types::payments::{MandateReferenceDetails, RecurringPaymentServiceRevokeRequest};
use hyperswitch_masking::{masked_serialize, PeekInterface, Secret};
use prost::Message;

const REFERENCE: &str = "synthetic-mandate";
const OPTIONAL_VALUES: [Option<&str>; 3] = [None, Some(""), Some(REFERENCE)];

#[derive(PartialEq, Message)]
struct LegacyRevokeRequest {
    #[prost(string, optional, tag = "1")]
    merchant_revoke_id: Option<String>,
    #[prost(string, tag = "2")]
    mandate_id: String,
    #[prost(string, optional, tag = "3")]
    connector_mandate_id: Option<String>,
}

#[derive(PartialEq, Message)]
struct LegacyMandateDetails {
    #[prost(string, optional, tag = "1")]
    connector_mandate_id: Option<String>,
    #[prost(string, optional, tag = "2")]
    payment_method_id: Option<String>,
    #[prost(string, optional, tag = "3")]
    connector_mandate_request_reference_id: Option<String>,
    #[prost(message, optional, tag = "4")]
    mandate_metadata: Option<Secret<String>>,
}

#[test]
fn revoke_request_preserves_scalar_encoding_and_presence() {
    for value in OPTIONAL_VALUES {
        for mandate_id in ["", REFERENCE] {
            let legacy = LegacyRevokeRequest {
                merchant_revoke_id: Some("synthetic-request".to_owned()),
                mandate_id: mandate_id.to_owned(),
                connector_mandate_id: value.map(str::to_owned),
            };

            let bytes = legacy.encode_to_vec();
            let current = RecurringPaymentServiceRevokeRequest::decode(bytes.as_slice()).unwrap();
            assert_eq!(current.mandate_id.peek(), &legacy.mandate_id);
            assert_eq!(
                current
                    .connector_mandate_id
                    .as_ref()
                    .map(PeekInterface::peek),
                legacy.connector_mandate_id.as_ref()
            );
            assert_eq!(current.encode_to_vec(), bytes);
            assert_eq!(
                LegacyRevokeRequest::decode(current.encode_to_vec().as_slice()).unwrap(),
                legacy
            );
        }
    }
}

#[test]
fn mandate_response_details_preserve_scalar_and_nested_message_encoding() {
    for value in OPTIONAL_VALUES {
        let legacy = LegacyMandateDetails {
            connector_mandate_id: value.map(str::to_owned),
            payment_method_id: value.map(str::to_owned),
            connector_mandate_request_reference_id: value.map(str::to_owned),
            mandate_metadata: Some(Secret::new("{}".to_owned())),
        };

        let bytes = legacy.encode_to_vec();
        let current = MandateReferenceDetails::decode(bytes.as_slice()).unwrap();
        assert_eq!(
            current
                .connector_mandate_id
                .as_ref()
                .map(PeekInterface::peek),
            legacy.connector_mandate_id.as_ref()
        );
        assert_eq!(current.encode_to_vec(), bytes);
        assert_eq!(
            LegacyMandateDetails::decode(current.encode_to_vec().as_slice()).unwrap(),
            legacy
        );
    }
}

#[test]
fn secret_fields_mask_debug_and_log_serialization() {
    let current = MandateReferenceDetails {
        connector_mandate_id: Some(Secret::new(REFERENCE.to_owned())),
        ..Default::default()
    };

    assert!(!format!("{current:?}").contains(REFERENCE));
    assert!(!masked_serialize(&current)
        .unwrap()
        .to_string()
        .contains(REFERENCE));
    assert_eq!(
        serde_json::to_value(current).unwrap()["connector_mandate_id"],
        REFERENCE
    );
}
