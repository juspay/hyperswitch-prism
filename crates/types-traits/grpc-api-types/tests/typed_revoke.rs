use grpc_api_types::payments::{
    RecurringPaymentServiceRevokeRequest, RecurringPaymentServiceRevokeRequestTyped,
};
use hyperswitch_masking::{masked_serialize, PeekInterface};
use prost::Message;

#[test]
fn typed_revoke_preserves_wire_values_and_masks_the_audit_payload() {
    for reference in [None, Some(""), Some("example-reference")] {
        let wire = RecurringPaymentServiceRevokeRequest {
            merchant_revoke_id: Some("example-request".to_owned()),
            mandate_id: "example-mandate".to_owned(),
            connector_mandate_id: reference.map(str::to_owned),
        };
        let bytes = wire.encode_to_vec();

        let typed = RecurringPaymentServiceRevokeRequestTyped::from(
            RecurringPaymentServiceRevokeRequest::decode(bytes.as_slice()).unwrap(),
        );
        assert_eq!(
            typed.connector_mandate_id.as_ref().map(PeekInterface::peek),
            wire.connector_mandate_id.as_ref()
        );
        let audit = masked_serialize(&typed).unwrap().to_string();
        assert!(audit.contains("example-request"));
        assert!(!audit.contains("example-mandate"));
        assert!(!audit.contains("example-reference"));
        assert_eq!(
            RecurringPaymentServiceRevokeRequest::from(typed).encode_to_vec(),
            bytes
        );
    }
}
